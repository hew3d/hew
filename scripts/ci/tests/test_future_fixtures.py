#!/usr/bin/env python3
"""Self-test of the future-proof fixtures in CI (design D81).

Run: python3 -m unittest discover -s scripts/ci/tests -p 'test_*.py'

Three shapes are covered, each on copies in a temp directory, so the
repository is never written:

  app/e2e/helpers/futureFixtures.ts   ensureFutureFixtures() with
      HEW_FUTURE_FIXTURES=prebuilt (never spawns cargo; returns the directory
      when all ten files exist; throws naming the missing file) and unset
      (spawns cargo as before).
  scripts/ci/jobs/future-fixtures.sh  the ten files it checks are the helper's
      FUTURE_FIXTURES, checked by behaviour: with all of them written it
      passes, and with any one missing it fails naming that file.
  scripts/ci/e2e-run-shard.sh         exports HEW_FUTURE_FIXTURES=prebuilt and
      fails before Playwright starts when the directory is incomplete.

The TypeScript helper runs under node's type stripping
(`node --experimental-strip-types`): no Playwright, no build. cargo, pnpm,
npx and node on PATH are fakes that append their argv and environment to a
log file. A node driver imports the helper and prints JSON.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from functools import lru_cache
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
CI_DIR = ROOT / "scripts" / "ci"
HELPER = ROOT / "app" / "e2e" / "helpers" / "futureFixtures.ts"
JOB = CI_DIR / "jobs" / "future-fixtures.sh"
SHARD = CI_DIR / "e2e-run-shard.sh"
FIXTURE_REL = Path("app/e2e/.generated/future-fixtures")
NODE = shutil.which("node")

DRIVER = """\
const mod = await import(process.argv[2]);
const op = process.argv[3];
if (op === 'list') {
  console.log(JSON.stringify(mod.FUTURE_FIXTURES));
} else {
  try {
    const dir = mod.ensureFutureFixtures();
    console.log(JSON.stringify({ ok: true, dir }));
  } catch (e) {
    console.log(JSON.stringify({ ok: false, error: String(e.message) }));
  }
}
"""

# A fake tool: the shebang is this interpreter, and every call is logged.
FAKE_HEAD = """\
import os, sys
LOG = os.environ["FAKE_LOG"]
def log(line):
    with open(LOG, "a") as f:
        f.write(line + "\\n")
"""

FAKE_CARGO = FAKE_HEAD + """\
out = os.environ.get("HEW_FIXTURE_OUT", "unset")
log("cargo " + " ".join(sys.argv[1:]) + "|HEW_FIXTURE_OUT=" + out)
if os.environ.get("FAKE_CARGO_RESET") and out != "unset":
    import shutil
    shutil.rmtree(out, ignore_errors=True)
if os.environ.get("FAKE_CARGO_WRITE"):
    os.makedirs(out, exist_ok=True)
    for name in os.environ["FAKE_CARGO_WRITE"].split():
        open(os.path.join(out, name + ".hew"), "w").close()
sys.exit(0)
"""

FAKE_PNPM = FAKE_HEAD + """\
import json, re
args = sys.argv[1:]
log("pnpm " + " ".join(args) + "|HEW_FUTURE_FIXTURES="
    + os.environ.get("HEW_FUTURE_FIXTURES", "unset"))
out = os.environ.get("PLAYWRIGHT_JSON_OUTPUT_FILE")
if "playwright" in args and out:
    specs = ["spec-%02d.spec.ts" % i for i in range(1, 13)]
    if "--list" not in args:
        # The shard's pattern is "e2e/<escaped path>$"; run only those files.
        wanted = [re.sub(r"\\\\(.)", r"\\1", a[len("e2e/"):-1])
                  for a in args if a.startswith("e2e/") and a.endswith("$")]
        specs = [s for s in specs if s in wanted]
    def entry(name):
        return {"title": name, "file": name, "line": 1, "column": 1,
                "tests": [{"projectName": "chromium", "results": [
                    {"status": "passed", "duration": 1000, "retry": 0}]}]}
    report = {"suites": [{"title": "root", "suites": [
        {"title": s, "file": s, "specs": [entry(s)]} for s in specs]}]}
    with open(out, "w") as f:
        json.dump(report, f)
sys.exit(0)
"""

FAKE_NPX = FAKE_HEAD + """\
log("npx " + " ".join(sys.argv[1:]))
sys.exit(0)
"""

# Its own node: e2e-shard.mjs runs for real, anything else is logged and passes.
FAKE_NODE = FAKE_HEAD + """\
args = sys.argv[1:]
log("node " + " ".join(args))
if args and args[0].endswith("e2e-shard.mjs"):
    os.execv(os.environ["REAL_NODE"], [os.environ["REAL_NODE"]] + args)
sys.exit(0)
"""


@lru_cache(maxsize=1)
def helper_names():
    """FUTURE_FIXTURES of the repository's helper, read by the helper itself."""
    result = run_driver(HELPER, "list", {})
    names = json.loads(result.stdout.strip().splitlines()[-1])
    assert len(names) == 10, names
    return tuple(names)


def run_driver(helper, op, env):
    """Runs the helper under node's type stripping; `helper` is a path."""
    driver = Path(tempfile.mkdtemp(prefix="driver-")) / "driver.mjs"
    driver.write_text(DRIVER, encoding="utf-8")
    try:
        return subprocess.run(
            [NODE, "--experimental-strip-types", str(driver),
             Path(helper).as_uri(), op],
            capture_output=True, text=True, env=env, timeout=120)
    finally:
        shutil.rmtree(driver.parent, ignore_errors=True)


class Tree(unittest.TestCase):
    """A temp repository with the helper copied to where it lives in the repo."""

    def setUp(self):
        if NODE is None:
            self.fail("node is not on PATH")
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.log = self.root / "calls.log"
        self.names = helper_names()
        self.out = self.root / FIXTURE_REL
        self.env = {k: v for k, v in os.environ.items()
                    if k != "HEW_FUTURE_FIXTURES"}
        self.env["PATH"] = os.pathsep.join([str(self.bin), os.environ["PATH"]])
        self.env["FAKE_LOG"] = str(self.log)
        self.env["REAL_NODE"] = NODE
        helper = self.root / "app" / "e2e" / "helpers" / "futureFixtures.ts"
        helper.parent.mkdir(parents=True)
        shutil.copy(HELPER, helper)
        (self.root / "app" / "package.json").write_text('{"type": "module"}')
        self.helper = helper

    def fake(self, name, body):
        path = self.bin / name
        path.write_text("#!%s\n%s" % (sys.executable, body), encoding="utf-8")
        path.chmod(0o755)

    def fake_cargo(self):
        self.fake("cargo", FAKE_CARGO)

    def cargo_calls(self):
        if not self.log.exists():
            return []
        return [ln for ln in self.log.read_text().splitlines()
                if ln.startswith("cargo ")]

    def write_fixtures(self, skip=()):
        self.out.mkdir(parents=True, exist_ok=True)
        for name in self.names:
            if name not in skip:
                (self.out / (name + ".hew")).write_bytes(b"fixture")


class PrebuiltHelper(Tree):
    """HEW_FUTURE_FIXTURES=prebuilt: the helper only reads what is on disk."""

    def setUp(self):
        super().setUp()
        self.fake_cargo()
        self.env["HEW_FUTURE_FIXTURES"] = "prebuilt"

    def ensure(self):
        result = run_driver(self.helper, "ensure", self.env)
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout.strip().splitlines()[-1])

    def test_complete_directory_is_returned_without_cargo(self):
        self.write_fixtures()
        got = self.ensure()
        self.assertTrue(got["ok"], got)
        self.assertEqual(Path(got["dir"]).resolve(), self.out.resolve())
        self.assertEqual(self.cargo_calls(), [])

    def test_each_missing_file_throws_naming_it(self):
        for missing in self.names:
            with self.subTest(missing=missing):
                shutil.rmtree(self.out, ignore_errors=True)
                self.log.unlink(missing_ok=True)
                self.write_fixtures(skip=(missing,))
                got = self.ensure()
                self.assertFalse(got["ok"], got)
                self.assertIn(missing + ".hew", got["error"])
                self.assertEqual(self.cargo_calls(), [])

    def test_missing_directory_throws_without_cargo(self):
        got = self.ensure()
        self.assertFalse(got["ok"], got)
        self.assertEqual(self.cargo_calls(), [])


class DefaultHelper(Tree):
    """Without the variable the helper spawns cargo, as it does today."""

    def setUp(self):
        super().setUp()
        self.fake_cargo()
        self.env.pop("HEW_FUTURE_FIXTURES", None)

    def test_unset_spawns_cargo_for_the_fixture_write(self):
        for label, skip in (("complete", ()), ("incomplete", (self.names[-1],))):
            with self.subTest(directory=label):
                shutil.rmtree(self.out, ignore_errors=True)
                self.log.unlink(missing_ok=True)
                self.write_fixtures(skip=skip)
                result = run_driver(self.helper, "ensure", self.env)
                self.assertEqual(result.returncode, 0, result.stderr)
                calls = self.cargo_calls()
                self.assertEqual(len(calls), 1, calls)
                self.assertIn("write_fixtures", calls[0])
                self.assertIn("kernel", calls[0])
                out = calls[0].split("|HEW_FIXTURE_OUT=", 1)[1]
                self.assertEqual(Path(out).resolve(), self.out.resolve())


class FixtureJobMatchesHelper(Tree):
    """scripts/ci/jobs/future-fixtures.sh checks exactly the helper's ten files."""

    def setUp(self):
        super().setUp()
        shutil.copytree(CI_DIR, self.root / "scripts" / "ci",
                        ignore=shutil.ignore_patterns("tests", "__pycache__"))
        self.fake_cargo()
        self.env["FAKE_CARGO_RESET"] = "1"

    def run_job(self, written):
        env = dict(self.env, FAKE_CARGO_WRITE=" ".join(written))
        return subprocess.run(
            ["bash", str(self.root / "scripts" / "ci" / "jobs" / "future-fixtures.sh")],
            cwd=self.root, capture_output=True, text=True, env=env, timeout=120)

    def test_all_ten_helper_files_pass(self):
        result = self.run_job(self.names)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_each_helper_file_is_required(self):
        for missing in self.names:
            with self.subTest(missing=missing):
                result = self.run_job([n for n in self.names if n != missing])
                self.assertNotEqual(result.returncode, 0,
                                    result.stdout + result.stderr)
                text = result.stdout + result.stderr
                self.assertRegex(text, r"(?<![\w-])%s(?![\w-])" % re.escape(missing))


class ShardHelper(Tree):
    """e2e-run-shard.sh runs in a copy of scripts/ci with fake pnpm, npx, node."""

    def setUp(self):
        super().setUp()
        shutil.copytree(CI_DIR, self.root / "scripts" / "ci",
                        ignore=shutil.ignore_patterns("tests", "__pycache__"))
        wasm = self.root / "scripts" / "wasm-flavors.sh"
        wasm.write_text("#!/usr/bin/env bash\nexit 0\n")
        wasm.chmod(0o755)
        self.fake("pnpm", FAKE_PNPM)
        self.fake("npx", FAKE_NPX)
        self.fake("node", FAKE_NODE)
        self.env.pop("HEW_FUTURE_FIXTURES", None)
        self.env["HEW_CI_OUT"] = str(self.root / "ci-out")

    def run_shard(self):
        return subprocess.run(
            ["bash", "scripts/ci/e2e-run-shard.sh", "preview", "1"],
            cwd=self.root, capture_output=True, text=True, env=self.env,
            timeout=120)

    def playwright_lines(self):
        if not self.log.exists():
            return []
        return [ln for ln in self.log.read_text().splitlines()
                if ln.startswith("pnpm ") and "playwright" in ln]

    def test_complete_directory_runs_playwright_with_prebuilt(self):
        self.write_fixtures()
        result = self.run_shard()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        lines = self.playwright_lines()
        self.assertTrue(lines, "Playwright was never run")
        for line in lines:
            with self.subTest(call=line):
                self.assertTrue(line.endswith("HEW_FUTURE_FIXTURES=prebuilt"), line)

    def test_incomplete_directory_fails_before_playwright(self):
        cases = {
            "one file missing": lambda: self.write_fixtures(skip=("leftover",)),
            "directory absent": lambda: None,
        }
        for label, prepare in cases.items():
            with self.subTest(case=label):
                shutil.rmtree(self.root / "app" / "e2e" / ".generated",
                              ignore_errors=True)
                self.log.unlink(missing_ok=True)
                prepare()
                result = self.run_shard()
                self.assertNotEqual(result.returncode, 0,
                                    result.stdout + result.stderr)
                self.assertEqual(self.playwright_lines(), [])
                self.assertRegex(
                    result.stdout + result.stderr,
                    "the future-fixtures job's output is incomplete")
                if label == "one file missing":
                    self.assertRegex(result.stdout + result.stderr, "leftover")


def shard_fixture_names(text):
    """The names in the `for name in ...; do` loop of e2e-run-shard.sh."""
    match = re.search(r"for name in(.*?);\s*do", text, re.S)
    if match is None:
        raise AssertionError("no `for name in ...; do` loop in e2e-run-shard.sh")
    return tuple(match.group(1).replace("\\\n", " ").split())


def helper_fixture_names(text):
    """The names in FUTURE_FIXTURES of futureFixtures.ts, in source order."""
    match = re.search(r"export const FUTURE_FIXTURES = \[(.*?)\]\s*as const",
                      text, re.S)
    if match is None:
        raise AssertionError("no FUTURE_FIXTURES array in futureFixtures.ts")
    return tuple(re.findall(r"'([^']+)'", match.group(1)))


class ShardNamesMatchHelper(unittest.TestCase):
    """e2e-run-shard.sh checks the same ten names as the helper lists."""

    def check(self, shard_text, helper_text):
        shard = shard_fixture_names(shard_text)
        helper = helper_fixture_names(helper_text)
        if shard != helper:
            only_shard = sorted(set(shard) - set(helper))
            only_helper = sorted(set(helper) - set(shard))
            self.fail(
                "e2e-run-shard.sh and futureFixtures.ts disagree on the "
                "fixture names. Only in the shard script: %s. Only in the "
                "helper: %s. Shard order: %s. Helper order: %s."
                % (only_shard or "none", only_helper or "none",
                   ", ".join(shard), ", ".join(helper)))

    def test_ten_names_match(self):
        shard_text = SHARD.read_text(encoding="utf-8")
        helper_text = HELPER.read_text(encoding="utf-8")
        self.assertEqual(len(helper_fixture_names(helper_text)), 10)
        self.check(shard_text, helper_text)

    def test_a_renamed_name_is_reported(self):
        shard_text = SHARD.read_text(encoding="utf-8")
        helper_text = HELPER.read_text(encoding="utf-8")
        mutated = shard_text.replace("container-35", "container-36", 1)
        self.assertNotEqual(mutated, shard_text)
        with self.assertRaises(AssertionError) as ctx:
            self.check(mutated, helper_text)
        self.assertIn("container-36", str(ctx.exception))
        self.assertIn("container-35", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()
