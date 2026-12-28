"""Specs for `scripts/verify.sh rust [part]` and `scripts/ci/jobs/rust.sh`
(design local-pipeline-speed: D51 to D53, section 5 verify.sh table).

Run: python3 -m unittest discover -s scripts/ci/tests

Interface under test
  scripts/verify.sh rust <part>
      part is one of workspace, skp, kernel, preview, plugin-host (D52).
      With no part, the five run in that order. An unknown part, or a second
      argument on any other lane, is a usage error (exit 2, nothing run).
      `rust` alone runs neither check-workflows.py nor the scripts/ci/tests
      unit tests (D53).
  scripts/ci/jobs/rust.sh <part>
      Runs scripts/verify.sh rust <part>. With part plugin-host it also runs
      check-workflows.py and the unit tests under scripts/ci/tests (D53).

Nothing here builds. `cargo`, `node` and `python3` are fakes first on PATH that
append one JSON line per call to a log and exit 0. HOME is a fresh empty
directory, so verify.sh's `$HOME/.cargo/bin` prefix finds no real cargo.
`cargo tree` (the preview_crates() query) is not a build; the fake answers
it with two crates, `api` and `kernel`, and the comparisons ignore it.
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

TESTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(os.path.dirname(TESTS)))
VERIFY = os.path.join(REPO, "scripts", "verify.sh")
RUST_JOB = os.path.join(REPO, "scripts", "ci", "jobs", "rust.sh")

PARTS = ["workspace", "skp", "kernel", "preview", "plugin-host"]
OTHER_LANES = ["wasm", "web", "tauri", "gate", "wall"]

FAKE_TEMPLATE = '''#!{python}
import json, os, sys
argv = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(json.dumps({{
        "tool": "{tool}",
        "argv": argv,
        "HEW_PREVIEW": os.environ.get("HEW_PREVIEW"),
        "CARGO_TARGET_DIR": os.environ.get("CARGO_TARGET_DIR"),
    }}) + "\\n")
{extra}
sys.exit(0)
'''

CARGO_EXTRA = '''if argv[:1] == ["tree"]:
    sys.stdout.write("api v0.1.0\\nkernel v0.1.0\\n")'''


def cargo(argv, preview=False):
    return {"tool": "cargo", "argv": argv, "preview": preview}


def py(argv):
    return {"tool": "python3", "argv": argv, "preview": False}


def node(argv):
    return {"tool": "node", "argv": argv, "preview": False}


CLIPPY_WS = ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]
CLIPPY_PH = ["clippy", "-p", "plugin-host", "--all-features", "--all-targets",
             "--", "-D", "warnings"]
PREVIEW_CLIPPY = ["clippy", "-p", "api", "-p", "kernel", "--all-targets",
                  "--", "-D", "warnings"]
PREVIEW_TEST = ["test", "-p", "api", "-p", "kernel"]
UNITTEST_PACKAGING = ["-B", "-m", "unittest", "discover", "-s",
                      "packaging/tests", "-v"]

# D52's table, one list per part, in the order the lane runs them.
PART_COMMANDS = {
    "workspace": [
        py(UNITTEST_PACKAGING),
        cargo(["fmt", "--check"]),
        cargo(CLIPPY_WS),
        cargo(["test", "--workspace", "--exclude", "kernel", "--exclude", "skp-export"]),
        cargo(["build", "-p", "hew-cli"]),
        node(["scripts/check-format-probe.mjs", "--cli", "target/debug/hew-cli"]),
    ],
    "skp": [
        cargo(["test", "-p", "skp-export", "--features", "kernel/format-probe"]),
        cargo(["clippy", "-p", "wasm-viewer", "--features", "skp", "--all-targets",
               "--", "-D", "warnings"]),
        cargo(["test", "-p", "wasm-viewer", "--features", "skp"]),
    ],
    "kernel": [
        cargo(["test", "-p", "kernel"]),
    ],
    "preview": [
        cargo(PREVIEW_CLIPPY, preview=True),
        cargo(PREVIEW_TEST, preview=True),
    ],
    "plugin-host": [
        cargo(CLIPPY_PH),
        cargo(["test", "-p", "plugin-host", "--all-features"]),
        cargo(CLIPPY_PH, preview=True),
        cargo(["test", "-p", "plugin-host", "--all-features"], preview=True),
    ],
}


class FakeToolchain(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.bin = os.path.join(tmp.name, "bin")
        self.home = os.path.join(tmp.name, "home")
        os.makedirs(self.bin)
        os.makedirs(self.home)
        self.log = os.path.join(tmp.name, "calls.jsonl")
        self._fake("cargo", CARGO_EXTRA)
        self._fake("node", "")
        self._fake("python3", "")

    def _fake(self, tool, extra):
        path = os.path.join(self.bin, tool)
        with open(path, "w") as f:
            f.write(FAKE_TEMPLATE.format(python=sys.executable, tool=tool,
                                         extra=extra))
        os.chmod(path, 0o755)

    def run_cmd(self, argv, extra_env=None):
        env = {"PATH": self.bin + os.pathsep + os.environ.get("PATH", ""),
               "HOME": self.home, "FAKE_LOG": self.log}
        env.update(extra_env or {})
        return subprocess.run(["bash"] + argv, cwd=REPO, env=env,
                              capture_output=True, text=True, timeout=120)

    def calls(self):
        if not os.path.exists(self.log):
            return []
        with open(self.log) as f:
            return [json.loads(line) for line in f if line.strip()]

    def commands(self):
        """The calls a part owns: `cargo tree` is a query, not a command."""
        out = []
        for c in self.calls():
            if c["tool"] == "cargo" and c["argv"][:1] == ["tree"]:
                continue
            preview = c["tool"] == "cargo" and c["HEW_PREVIEW"] == "1"
            if c["tool"] == "cargo":
                # Preview builds go to their own target directory (D52's
                # verify.sh); production builds never set one here.
                target = c["CARGO_TARGET_DIR"]
                self.assertEqual(preview, bool(target),
                                 "preview build without its target dir, or "
                                 "production build with one: %r" % c)
                if preview:
                    self.assertTrue(target.endswith("/preview"), target)
                else:
                    self.assertIsNone(target)
                    self.assertIsNone(c["HEW_PREVIEW"],
                                      "production command ran with HEW_PREVIEW")
            out.append({"tool": c["tool"], "argv": c["argv"],
                        "preview": preview})
        return out

    def verify(self, *args, extra_env=None):
        return self.run_cmd([VERIFY] + list(args), extra_env)

    def assert_usage_error(self, result):
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertEqual(self.calls(), [], "usage error still ran something")


class RustParts(FakeToolchain):
    """D52: `verify.sh rust <part>` runs exactly that part's commands."""

    def test_each_part_runs_exactly_its_commands(self):
        for part in PARTS:
            with self.subTest(part=part):
                result = self.verify("rust", part)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(self.commands(), PART_COMMANDS[part])
                os.remove(self.log)

    def test_no_part_runs_the_five_parts_in_order(self):
        result = self.verify("rust")
        self.assertEqual(result.returncode, 0, result.stderr)
        expected = []
        for part in PARTS:
            expected += PART_COMMANDS[part]
        self.assertEqual(self.commands(), expected)

    def test_production_commands_ignore_a_preview_flag_in_the_caller(self):
        for part in ["workspace", "skp", "plugin-host"]:
            with self.subTest(part=part):
                result = self.verify("rust", part,
                                     extra_env={"HEW_PREVIEW": "1"})
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(self.commands(), PART_COMMANDS[part])
                os.remove(self.log)

    def test_rust_lane_alone_runs_neither_checker_nor_unit_tests(self):
        for args in (["rust"], ["rust", "skp"], ["rust", "plugin-host"]):
            with self.subTest(args=args):
                self.verify(*args)
                for c in self.calls():
                    self.assertFalse(
                        c["tool"] == "python3"
                        and "check-workflows.py" in c["argv"],
                        "checker ran from verify.sh: %r" % c)
                    self.assertFalse(
                        c["tool"] == "python3" and "scripts/ci/tests" in c["argv"],
                        "unit tests ran from verify.sh: %r" % c)
                if os.path.exists(self.log):
                    os.remove(self.log)


class UsageErrors(FakeToolchain):
    def test_unknown_part_is_a_usage_error_that_lists_the_five(self):
        for bad in ["bogus", "Workspace", "plugin_host", ""]:
            with self.subTest(part=bad):
                result = self.verify("rust", bad)
                self.assert_usage_error(result)
                for part in PARTS:
                    self.assertIn(part, result.stderr)

    def test_second_argument_on_another_lane_is_a_usage_error(self):
        for lane in OTHER_LANES:
            with self.subTest(lane=lane):
                result = self.verify(lane, "workspace")
                self.assert_usage_error(result)


class RustJob(FakeToolchain):
    """D53: rust.sh takes the part; plugin-host also checks the checker
    and the unit tests."""

    def test_rust_job_runs_the_part_through_verify(self):
        for part in PARTS:
            with self.subTest(part=part):
                result = self.run_cmd([RUST_JOB, part])
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(
                    [c for c in self.commands()
                     if c["tool"] == "cargo"], [c for c in PART_COMMANDS[part]
                                               if c["tool"] == "cargo"])
                os.remove(self.log)

    def test_plugin_host_also_runs_checker_and_unit_tests(self):
        result = self.run_cmd([RUST_JOB, "plugin-host"])
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.calls()
        checker = [c for c in calls if c["tool"] == "python3"
                   and any(a.endswith("check-workflows.py") for a in c["argv"])]
        unit = [c for c in calls if c["tool"] == "python3"
                and "unittest" in c["argv"] and "scripts/ci/tests" in c["argv"]]
        self.assertEqual(len(checker), 1, calls)
        self.assertEqual(len(unit), 1, calls)
        cargo_only = [c for c in self.commands() if c["tool"] == "cargo"]
        self.assertEqual(cargo_only,
                         [c for c in PART_COMMANDS["plugin-host"]
                          if c["tool"] == "cargo"])

    def test_workspace_part_does_not_run_the_unit_tests_of_scripts_ci(self):
        result = self.run_cmd([RUST_JOB, "workspace"])
        self.assertEqual(result.returncode, 0, result.stderr)
        for c in self.calls():
            self.assertFalse(c["tool"] == "python3"
                             and "scripts/ci/tests" in c["argv"], c)

    def test_rust_job_without_a_part_is_a_usage_error(self):
        result = self.run_cmd([RUST_JOB])
        self.assertNotEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.commands(), [])


if __name__ == "__main__":
    unittest.main()
