#!/usr/bin/env python3
"""Self-test of scripts/ci-local.sh on a fixture repository and a fake engine.

Run: python3 -m unittest discover -s scripts/ci/tests -p 'test_*.py'

Each test builds a git repository in a temp directory holding a copy of the
real scripts/ci-local.sh, a small jobs.tsv, trivial job scripts, stubs for
check-workflows.py and image.sh, and the pin files. HOME, XDG_STATE_HOME and
XDG_CONFIG_HOME are temp directories, HEW_CI_MAC is unset, and
CONTAINER_ENGINE is fake_engine.py (its header says what it supports). The
Mac leg and real image builds are not covered.

What the script is assumed to do, beyond the design's own text:

* It is one self-contained file, run as `bash scripts/ci-local.sh` with the
  repository root as the current directory. Everything else it uses comes
  from the commit under test.
* It calls the engine only through $CONTAINER_ENGINE, and runs a job as a
  command naming scripts/ci/jobs/<id>.sh followed by the matrix values.
* HEW_CI_LIMIT_SECONDS, when set, replaces the 7200 s per-instance limit.
* Container names are valid podman names, so the brackets and commas of an
  instance id cannot appear in them.
* A volume mounted at a cargo target path hides the workspace's directory, as
  in podman: artifacts under target/ must be copied from and into the volume.
* `inspect` of a container run with --rm fails, as in podman, so telling an
  OOM kill apart needs a container that outlives its run (and is removed
  afterwards). No container is left behind after a run.
* image.sh is called from a checkout of the commit, with CONTAINER_ENGINE in
  its environment.
* Every instance in the manifest gets a line, also those not selected
  (`not run (not selected)`), and every instance line starts in column one,
  before the `retried:` line. The verdict line starts in column one.
* After a run no git checkout stays under the state root except the kept
  workspaces of failed and manual instances (a checkout made to read the
  commit's tree is removed too).
* The first token of previous-release.txt is the tag.
* The dirty-tree warning contains the word "uncommitted".
"""

import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

TESTS = Path(__file__).resolve().parent
SCRIPT = TESTS.parent.parent / "ci-local.sh"
FAKE = TESTS / "fake_engine.py"
TAG = "v0.0.1"
REF = "ghcr.io/hew3d/hew-ci:0123456789abcdef"
NOTICE = "image: built locally, not the published image"
WS = "/__w/hew/hew"

COLUMNS = ["id", "workflow", "yaml_job", "class", "platforms", "needs",
           "matrix", "reads", "writes", "options", "checkout"]


def row(job, cls="gate", needs="-", matrix="-", reads="-", writes="-",
        platforms="linux", options="--user 1001", checkout="-"):
    workflow = {"cargo-deny": "audit.yml", "js-audit": "audit.yml",
                "regen-visual-goldens": "regen-visual-goldens.yml"}.get(job, "ci.yml")
    yaml_job = "regen" if job == "regen-visual-goldens" else job
    return [job, workflow, yaml_job, cls, platforms, needs, matrix, reads,
            writes, options, checkout]


FLAVORS = "wasm-flavors:target/wasm-flavors"
WEB_DIST = "web-dist:app/dist"
SHM = "--shm-size=2g --user 1001"

ROWS = [
    row("wasm", writes=FLAVORS),
    row("rust"),
    row("release-gate", checkout="tags"),
    row("determinism-platforms", platforms="macos,windows", options="-"),
    row("web", needs="wasm", reads=FLAVORS,
        writes=WEB_DIST + ",site-dist:site/dist"),
    row("tauri", needs="web", reads=WEB_DIST),
    row("e2e-chromium", needs="wasm", matrix="build=preview,production;shard=1,2",
        reads=FLAVORS, options=SHM),
    row("e2e-wall", needs="wasm", matrix="build=preview,production",
        reads=FLAVORS, options=SHM),
    row("cargo-deny", cls="advisory", matrix="name=workspace,tauri-shell"),
    row("js-audit", cls="advisory"),
    row("regen-visual-goldens", cls="manual", needs="wasm", reads=FLAVORS),
]

E2E = ["e2e-chromium[preview,1]", "e2e-chromium[preview,2]",
       "e2e-chromium[production,1]", "e2e-chromium[production,2]",
       "e2e-wall[preview]", "e2e-wall[production]"]
GATE_LINUX = ["wasm", "rust", "release-gate", "web", "tauri"] + E2E
MAC = "determinism-platforms[macos]"
WINDOWS = "determinism-platforms[windows]"
ADVISORY = ["cargo-deny[workspace]", "cargo-deny[tauri-shell]", "js-audit"]
MANUAL = "regen-visual-goldens"
EVERY = ["wasm", "rust", "release-gate", MAC, WINDOWS, "web", "tauri"] + E2E \
    + ADVISORY + [MANUAL]

BEHAVIOR = {
    "wasm": {"write": {"target/wasm-flavors/flavor.txt": "one"}},
    "web": {"observe": ["target/wasm-flavors"],
            "replace": "app/dist",
            "write": {"app/dist/index.html": "web",
                      "site/dist/site-marker.html": "site"}},
    "tauri": {"observe": ["app/dist"]},
}

FIXTURE_JOB = r'''
import json, os, shutil, subprocess, sys, time
from pathlib import Path

RECORD = Path(@RECORD@)
job, args = sys.argv[1], sys.argv[2:]
inst = f"{job}[{','.join(args)}]" if args else job
behavior = json.loads(Path("scripts/ci/behavior.json").read_text())
spec = dict(behavior.get(job, {}))
spec.update(behavior.get(inst, {}))


def git(*a):
    return subprocess.run(["git", *a], capture_output=True, text=True).stdout.strip()


rec = {"inst": inst, "args": args, "pid": os.getpid(), "cwd": os.getcwd(),
       "start": time.time(), "end": None,
       "shallow": git("rev-parse", "--is-shallow-repository"),
       "head": git("rev-parse", "HEAD"),
       "tag": git("rev-parse", "-q", "--verify", "refs/tags/@TAG@^{commit}"),
       "tracked": Path("tracked.txt").read_text(),
       "env": {k: os.environ.get(k) for k in
               ("CI", "HEW_CI_OUT", "GITHUB_ACTIONS", "HOME")},
       "seen": {}}
for top in spec.get("observe", []):
    rec["seen"][top] = {
        str(p.relative_to(top)): {"text": p.read_text(), "mtime": p.stat().st_mtime}
        for p in sorted(Path(top).rglob("*")) if p.is_file()}
record = RECORD / f"{time.time_ns()}-{os.getpid()}.json"


def save():
    tmp = record.with_suffix(".tmp")
    tmp.write_text(json.dumps(rec))
    os.replace(tmp, record)


save()
print(f"output-of {inst}", flush=True)
out = Path(os.environ["HEW_CI_OUT"])
if spec.get("replace"):
    shutil.rmtree(spec["replace"], ignore_errors=True)
for name, text in spec.get("write", {}).items():
    path = Path(name)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    os.utime(path, (946684800, 946684800))
if spec.get("notes"):
    with open(out / "notes.txt", "a") as f:
        f.writelines(n + "\n" for n in spec["notes"])
if "report" in spec:
    (out / "e2e-report.json").write_text(json.dumps(spec["report"]))
time.sleep(spec.get("sleep", 0))
if spec.get("hold"):
    deadline = time.time() + 60
    while not (RECORD / "release").exists() and time.time() < deadline:
        time.sleep(0.05)
rec["end"] = time.time()
save()
sys.exit(spec.get("exit", 0))
'''

CHECK_STUB = '''#!/usr/bin/env python3
import sys
from pathlib import Path

if (Path(__file__).resolve().parent / "FAIL_CHECK").exists():
    print("check-workflows: job 'ghost-job' in ci.yml has no row", file=sys.stderr)
    sys.exit(1)
'''

IMAGE_STUB = f'''#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${{BASH_SOURCE[0]}}")/../.." && pwd)"
engine="${{CONTAINER_ENGINE:-podman}}"
ref='{REF}'
case "${{1:-}}" in
  tag) echo "${{ref##*:}}" ;;
  ref) echo "$ref" ;;
  exists) "$engine" image exists "$ref" ;;
  build) "$engine" build -t "$ref" -f "$root/scripts/ci/Containerfile" "$root" ;;
  push) "$engine" push "$ref" ;;
  *) echo "usage: image.sh tag|ref|exists|build|push" >&2; exit 2 ;;
esac
'''


def report(*specs):
    """A Playwright JSON report; each spec is (title, [result statuses])."""
    out = []
    for title, statuses in specs:
        final = statuses[-1]
        status = ("skipped" if final == "skipped" else
                  "flaky" if len(statuses) > 1 and final == "passed" else
                  "expected" if final == "passed" else "unexpected")
        out.append({"title": title, "ok": status != "unexpected",
                    "file": "draw.spec.ts", "line": 3, "column": 1,
                    "tests": [{"projectName": "chromium", "status": status,
                               "expectedStatus": "passed",
                               "results": [{"retry": i, "status": s}
                                           for i, s in enumerate(statuses)]}]})
    return {"config": {}, "errors": [], "stats": {},
            "suites": [{"title": "draw.spec.ts", "file": "draw.spec.ts",
                        "specs": [],
                        "suites": [{"title": "Draw", "file": "draw.spec.ts",
                                    "specs": out}]}]}


STATE_RE = re.compile(
    r"\s+(pass \(note: .*\)|pass|fail \([^)]*\)|fail|not run \(.*\))(?=\s|$)")


class Result:
    def __init__(self, code, out, err):
        self.code, self.out, self.err = code, out, err
        self.both = out + err

    def lines(self, inst):
        body = []
        for line in self.out.splitlines():
            if line.startswith("retried:"):
                break
            body.append(line)
        return [ln for ln in body
                if ln.startswith(inst) and ln[len(inst):len(inst) + 1] in (" ", "\t")]

    def state(self, inst):
        lines = self.lines(inst)
        if len(lines) != 1:
            raise AssertionError(
                f"want one line for {inst}, got {lines}\n{self.dump()}")
        match = STATE_RE.match(lines[0][len(inst):])
        if not match:
            raise AssertionError(f"no state in line {lines[0]!r}\n{self.dump()}")
        return match.group(1)

    def verdict(self):
        found = [ln.rstrip() for ln in self.out.splitlines()
                 if ln.startswith(("would ", "partial run"))]
        if len(found) != 1:
            raise AssertionError(f"want one verdict line, got {found}\n{self.dump()}")
        return found[0]

    def dump(self):
        return f"--- exit {self.code}\n--- stdout\n{self.out}\n--- stderr\n{self.err}"


class Fixture(unittest.TestCase):
    rows = ROWS
    behavior = BEHAVIOR

    def setUp(self):
        if not SCRIPT.exists():
            self.fail(f"{SCRIPT} does not exist")
        self.tmp = Path(tempfile.mkdtemp(prefix="ci-local-test-")).resolve()
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.repo = self.tmp / "repo"
        self.records = self.tmp / "record"
        self.engine_state = self.tmp / "engine-state"
        self.state_home = self.tmp / "xdg-state"
        for d in (self.records, self.engine_state, self.state_home,
                  self.tmp / "home", self.tmp / "xdg-config"):
            d.mkdir()
        self.root = self.state_home / "hew" / "ci-local"
        engine = self.tmp / "engine"
        engine.write_text(
            f"#!/bin/sh\nFAKE_ENGINE_STATE='{self.engine_state}' "
            f"exec '{sys.executable}' '{FAKE}' \"$@\"\n")
        engine.chmod(0o755)
        self.env = {k: v for k, v in os.environ.items()
                    if not k.startswith(("HEW_", "GIT_", "GITHUB_", "XDG_"))
                    and k != "CI"}
        self.env.update(
            HOME=str(self.tmp / "home"), XDG_STATE_HOME=str(self.state_home),
            XDG_CONFIG_HOME=str(self.tmp / "xdg-config"),
            CONTAINER_ENGINE=str(engine),
            GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1",
            GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.invalid",
            GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.invalid")
        self.procs = []
        self.addCleanup(self.reap)
        self.build_repo()

    def reap(self):
        for proc in self.procs:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.wait()
        for path in (self.engine_state / "containers").glob("*.json"):
            state = json.loads(path.read_text())["State"]
            if state["Running"]:
                try:
                    os.killpg(state["Pid"], signal.SIGKILL)
                except ProcessLookupError:
                    pass

    # ---- repository ----

    def git(self, *args, cwd=None):
        return subprocess.run(["git", *args], cwd=cwd or self.repo, env=self.env,
                              check=True, capture_output=True, text=True).stdout.strip()

    def write(self, name, text):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def write_manifest(self, rows):
        self.write("scripts/ci/jobs.tsv",
                   "".join("\t".join(r) + "\n" for r in [COLUMNS] + rows))

    def commit(self, message="change"):
        self.git("add", "-A", "-f")
        self.git("commit", "-q", "--allow-empty", "-m", message)
        return self.git("rev-parse", "HEAD")

    def build_repo(self):
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        self.write("tracked.txt", "committed\n")
        self.write(".gitignore", "target\nci-out\n")
        self.old = self.commit("previous release")
        self.git("tag", TAG)

        shutil.copy(SCRIPT, self.mkparent("scripts/ci-local.sh"))
        os.chmod(self.repo / "scripts/ci-local.sh", 0o755)
        self.write_manifest(self.rows)
        for job in {r[0] for r in self.rows}:
            self.write(f"scripts/ci/jobs/{job}.sh",
                       "#!/usr/bin/env bash\nset -euo pipefail\n"
                       f'exec python3 scripts/ci/fixture_job.py {job} "$@"\n')
        self.write("scripts/ci/fixture_job.py",
                   FIXTURE_JOB.replace("@RECORD@", repr(str(self.records)))
                   .replace("@TAG@", TAG))
        self.write("scripts/ci/behavior.json", json.dumps(self.behavior))
        self.write("scripts/ci/check-workflows.py", CHECK_STUB)
        self.write("scripts/ci/image.sh", IMAGE_STUB)
        os.chmod(self.repo / "scripts/ci/image.sh", 0o755)
        self.write("scripts/ci/Containerfile", "FROM scratch\n")
        self.write("scripts/ci/pins.env",
                   "CARGO_DENY_VERSION=0.22.2\nTAURI_DRIVER_VERSION=2.2.0\n")
        self.write("scripts/ci/provisioning-allowlist.tsv", "job\tstep\n")
        self.write("scripts/install-wasm-pack.sh", "#!/bin/sh\n")
        self.write(".node-version", "24\n")
        self.write("rust-toolchain.toml", '[toolchain]\nchannel = "1.0.0"\n')
        self.write("crates/release-gate/rust-toolchain.toml",
                   '[toolchain]\nchannel = "1.0.0"\n')
        self.write("crates/release-gate/previous-release.txt", f"{TAG} 34\n")
        self.write("package.json", '{"packageManager": "pnpm@10.0.0"}\n')
        self.write("pnpm-lock.yaml",
                   "importers:\n  app:\n    devDependencies:\n"
                   "      '@playwright/test':\n        specifier: ^1.0.0\n"
                   "        version: 1.0.0\n")
        # Tracked leftovers under a path that a later job reads.
        self.write("app/dist/stale-tracked.txt", "stale\n")
        self.sha = self.commit("pipeline")

    def mkparent(self, name):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        return path

    def behave(self, **changes):
        """Commit a change of job behavior. Keys are ids or instance ids."""
        behavior = json.loads((self.repo / "scripts/ci/behavior.json").read_text())
        for key, spec in changes.items():
            behavior[key] = {**behavior.get(key, {}), **spec}
        self.write("scripts/ci/behavior.json", json.dumps(behavior))
        self.sha = self.commit()
        return self.sha

    def faults(self, **config):
        (self.engine_state / "config.json").write_text(json.dumps(config))

    # ---- running ----

    def start(self, *args, cwd=None, **env):
        out = tempfile.NamedTemporaryFile(dir=self.tmp, delete=False)
        err = tempfile.NamedTemporaryFile(dir=self.tmp, delete=False)
        cwd = cwd or self.repo
        proc = subprocess.Popen(
            ["bash", "scripts/ci-local.sh", *args], cwd=cwd,
            env={**self.env, **env}, stdin=subprocess.DEVNULL,
            stdout=out, stderr=err, start_new_session=True,
            preexec_fn=lambda: signal.signal(signal.SIGINT, signal.SIG_DFL))
        out.close()
        err.close()
        proc.files = (Path(out.name), Path(err.name))
        self.procs.append(proc)
        return proc

    def finish(self, proc, timeout=45):
        try:
            code = proc.wait(timeout)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()
            self.fail(f"ci-local.sh did not finish in {timeout} s\n"
                      f"{proc.files[0].read_text()}\n{proc.files[1].read_text()}")
        return Result(code, *(f.read_text(errors="replace") for f in proc.files))

    def ci(self, *args, **kw):
        return self.finish(self.start(*args, **kw))

    def assertExit(self, result, code):
        self.assertEqual(result.code, code, result.dump())

    def assertStates(self, result, instances, state):
        for inst in instances:
            self.assertEqual(result.state(inst), state, f"{inst}\n{result.dump()}")

    # ---- observations ----

    def runs(self):
        found = [json.loads(p.read_text()) for p in self.records.glob("*.json")]
        return sorted(found, key=lambda r: r["start"])

    def ran(self):
        return sorted(r["inst"] for r in self.runs())

    def run_of(self, inst):
        found = [r for r in self.runs() if r["inst"] == inst]
        self.assertEqual(len(found), 1, f"runs of {inst}: {found}")
        return found[0]

    def clear_records(self):
        for path in self.records.glob("*.json"):
            path.unlink()

    def calls(self):
        path = self.engine_state / "calls.jsonl"
        if not path.exists():
            return []
        return [json.loads(ln)["argv"] for ln in path.read_text().splitlines()]

    def job_calls(self):
        """instance id -> argv of the engine call that ran its job script."""
        found = {}
        for argv in self.calls():
            for i, arg in enumerate(argv):
                match = re.search(r"scripts/ci/jobs/([\w-]+)\.sh(.*)", arg)
                if match and argv[0] in ("run", "create"):
                    values = match.group(2).split() + argv[i + 1:]
                    inst = match.group(1)
                    if values:
                        inst += f"[{','.join(values)}]"
                    found[inst] = argv
        return found

    def volumes(self):
        root = self.engine_state / "volumes"
        return sorted(p.name for p in root.iterdir()) if root.is_dir() else []

    def containers(self):
        return sorted(p.stem for p in (self.engine_state / "containers").glob("*.json"))

    def workspaces(self):
        """Git checkouts left under the state root."""
        return sorted(Path(d) for d, dirs, _ in os.walk(self.root) if ".git" in dirs)

    def files_named(self, name):
        return [Path(d) / name for d, _, files in os.walk(self.root) if name in files]

    def wait_until(self, condition, what, proc=None, timeout=30):
        deadline = time.time() + timeout
        while not condition():
            if proc is not None and proc.poll() is not None:
                self.fail(f"ci-local.sh ended before {what}\n{self.finish(proc).dump()}")
            if time.time() > deadline:
                self.fail(f"timed out waiting for {what}")
            time.sleep(0.05)


def alive(pid):
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
    except (FileNotFoundError, ProcessLookupError):
        return False
    return stat.rsplit(")", 1)[1].split()[0] != "Z"


def flag_values(argv, *names):
    out = []
    for i, arg in enumerate(argv):
        if arg in names and i + 1 < len(argv):
            out.append(argv[i + 1])
        elif arg.startswith("--") and arg.split("=", 1)[0] in names and "=" in arg:
            out.append(arg.split("=", 1)[1])
    return out


def mounts(argv):
    return {spec.split(":")[1]: spec.split(":")[0]
            for spec in flag_values(argv, "-v", "--volume") if ":" in spec}


class GreenRunTest(Fixture):
    def test_every_instance_line_verdict_and_exit(self):
        r = self.ci()
        self.assertExit(r, 0)
        self.assertStates(r, GATE_LINUX + ADVISORY, "pass")
        self.assertStates(r, [MAC], "not run (HEW_CI_MAC not set)")
        self.assertStates(r, [WINDOWS], "not run (no Windows machine)")
        self.assertStates(r, [MANUAL], "not run (not selected)")
        verdict = r.verdict()
        self.assertTrue(verdict.startswith("would land, unverified:"), r.dump())
        self.assertIn(MAC, verdict)
        self.assertIn(WINDOWS, verdict)
        for inst in ADVISORY + [MANUAL] + GATE_LINUX:
            self.assertNotIn(inst, verdict.split(":", 1)[1].replace(MAC, "")
                             .replace(WINDOWS, ""))
        self.assertNotIn(NOTICE, r.out)
        self.assertNotIn("uncommitted", r.err.lower())
        self.assertEqual(self.ran(), sorted(GATE_LINUX + ADVISORY))

    def test_logs_state_directory_and_cleanup(self):
        r = self.ci()
        self.assertExit(r, 0)
        runs = [p for p in self.root.iterdir()
                if p.is_dir() and p.name.startswith(self.sha[:7])]
        self.assertEqual(len(runs), 1, list(self.root.iterdir()))
        for inst in ("rust", "e2e-chromium[preview,2]"):
            line = r.lines(inst)[0]
            at = line.find(str(self.root))
            self.assertGreaterEqual(at, 0, f"no log path in {line!r}")
            log = Path(line[at:].rstrip())
            files = [log] if log.is_file() else list(log.rglob("*"))
            self.assertTrue(
                any(f"output-of {inst}" in f.read_text(errors="replace")
                    for f in files if f.is_file()), f"{inst}: {log}")
        self.assertEqual(self.workspaces(), [], "passing workspaces are removed")
        self.assertEqual(self.containers(), [], "no container is left behind")

    def test_each_instance_has_its_own_shallow_clone_of_the_commit(self):
        r = self.ci()
        self.assertExit(r, 0)
        runs = self.runs()
        self.assertEqual({x["shallow"] for x in runs}, {"true"})
        self.assertEqual({x["head"] for x in runs}, {self.sha})
        self.assertEqual({x["env"]["CI"] for x in runs}, {"true"})
        self.assertEqual(len({x["cwd"] for x in runs}), len(runs))
        self.assertEqual(self.run_of("e2e-chromium[production,2]")["args"],
                         ["production", "2"])
        self.assertEqual(self.run_of("cargo-deny[tauri-shell]")["args"],
                         ["tauri-shell"])

    def test_runs_from_a_linked_worktree(self):
        tree = self.tmp / "linked"
        self.git("worktree", "add", "-q", "-b", "side", str(tree))
        r = self.ci("--job", "rust", cwd=tree)
        self.assertExit(r, 0)
        self.assertEqual(self.run_of("rust")["shallow"], "true")

    def test_verdict_is_would_land_when_every_gate_instance_ran(self):
        self.write_manifest([x for x in ROWS if x[0] != "determinism-platforms"])
        self.commit()
        r = self.ci()
        self.assertExit(r, 0)
        self.assertEqual(r.verdict(), "would land")

    def test_no_mac(self):
        r = self.ci("--no-mac")
        self.assertExit(r, 0)
        self.assertStates(r, [MAC], "not run (--no-mac)")
        self.assertStates(r, [WINDOWS], "not run (no Windows machine)")
        self.assertIn(MAC, r.verdict())


class ContainerTest(Fixture):
    def test_job_container_flags(self):
        r = self.ci()
        self.assertExit(r, 0)
        calls = self.job_calls()
        self.assertEqual(sorted(calls), sorted(GATE_LINUX + ADVISORY))
        names = []
        for inst, argv in calls.items():
            with self.subTest(inst=inst):
                self.assertEqual(flag_values(argv, "--userns"),
                                 ["keep-id:uid=1001,gid=1001"])
                self.assertIn("1001:1001", flag_values(argv, "--user", "-u"))
                self.assertEqual(flag_values(argv, "--cpus"), ["4"])
                self.assertEqual(
                    [v.lower() for v in flag_values(argv, "--memory", "-m")], ["16g"])
                env = flag_values(argv, "-e", "--env")
                for pair in ("CI=true", "HOME=/github/home", "HEW_CI_OUT=/__w/out"):
                    self.assertIn(pair, env)
                self.assertFalse([e for e in env if e.startswith("GITHUB_")])
                specs = flag_values(argv, "-v", "--volume")
                self.assertTrue([s for s in specs if s.endswith(f":{WS}:Z")], specs)
                self.assertTrue([s for s in specs if s.endswith(":/__w/out:Z")], specs)
                self.assertEqual(flag_values(argv, "-w", "--workdir"), [WS])
                self.assertIn(REF, argv)
                self.assertEqual(flag_values(argv, "--shm-size"),
                                 ["2g"] if inst.startswith("e2e-") else [])
                name, = flag_values(argv, "--name")
                self.assertTrue(name.startswith("hew-ci-"), name)
                names.append(name)
        self.assertEqual(len(set(names)), len(names), names)

    def test_fast_removes_only_the_limits(self):
        r = self.ci("--fast", "--job", "e2e-wall[preview]")
        self.assertExit(r, 0)
        argv = self.job_calls()["e2e-wall[preview]"]
        self.assertEqual(flag_values(argv, "--cpus"), [])
        self.assertEqual(flag_values(argv, "--memory", "-m"), [])
        self.assertEqual(flag_values(argv, "--shm-size"), ["2g"])
        self.assertIn("1001:1001", flag_values(argv, "--user", "-u"))

    def test_cache_volumes_persist_and_target_volumes_are_per_instance(self):
        self.assertExit(self.ci(), 0)
        first = self.job_calls()
        target = f"{WS}/target"
        for inst in ("wasm", "rust"):
            self.assertIn(target, mounts(first[inst]), first[inst])
            self.assertFalse(mounts(first[inst])[target].startswith("/"))
        used = [mounts(a)[target] for a in first.values() if target in mounts(a)]
        self.assertEqual(len(used), len(set(used)), "a target volume is shared")
        self.assertTrue(set(used) <= set(self.volumes()), "volumes are kept")
        (self.engine_state / "calls.jsonl").unlink()
        self.assertExit(self.ci("--job", "rust"), 0)
        self.assertEqual(mounts(self.job_calls()["rust"])[target],
                         mounts(first["rust"])[target])


class FailureTest(Fixture):
    def test_failed_gate_keeps_its_workspace(self):
        self.behave(rust={"exit": 1})
        r = self.ci()
        self.assertExit(r, 1)
        self.assertStates(r, ["rust"], "fail")
        self.assertStates(r, [x for x in GATE_LINUX if x != "rust"], "pass")
        self.assertEqual(r.verdict(), "would not land: rust")
        kept = self.workspaces()
        self.assertEqual(len(kept), 1, kept)
        self.assertIn(str(kept[0]), r.both)
        self.assertEqual(self.containers(), [])

    def test_dependents_of_a_failed_job_do_not_run(self):
        self.behave(wasm={"exit": 3})
        r = self.ci()
        self.assertExit(r, 1)
        self.assertStates(r, ["wasm"], "fail")
        self.assertStates(r, ["web"] + E2E, "not run (needs wasm)")
        self.assertStates(r, ["tauri"], "not run (needs web)")
        self.assertStates(r, ["rust", "release-gate"], "pass")
        self.assertEqual(r.verdict(), "would not land: wasm")
        self.assertEqual(self.ran(),
                         sorted(["wasm", "rust", "release-gate"] + ADVISORY))

    def test_verdict_names_every_failed_gate_instance(self):
        self.behave(**{"rust": {"exit": 1}, "e2e-chromium[production,1]": {"exit": 1},
                       "js-audit": {"exit": 1}})
        r = self.ci()
        self.assertExit(r, 1)
        verdict = r.verdict()
        self.assertTrue(verdict.startswith("would not land:"), verdict)
        self.assertIn("rust", verdict)
        self.assertIn("e2e-chromium[production,1]", verdict)
        for inst in ("js-audit", "preview", WINDOWS, MAC, "tauri"):
            self.assertNotIn(inst, verdict)

    def test_advisory_failure_changes_neither_verdict_nor_exit(self):
        self.behave(**{"cargo-deny[workspace]": {"exit": 1}})
        r = self.ci()
        self.assertExit(r, 0)
        self.assertStates(r, ["cargo-deny[workspace]"], "fail")
        self.assertStates(r, ["cargo-deny[tauri-shell]", "js-audit"], "pass")
        self.assertTrue(r.verdict().startswith("would land, unverified:"), r.dump())
        self.assertNotIn("cargo-deny", r.verdict())

    def test_memory_kill_is_reported_as_oom(self):
        self.faults(oom=["rust"])
        r = self.ci("--job", "rust")
        self.assertExit(r, 1)
        self.assertStates(r, ["rust"], "fail (oom)")
        self.assertEqual(self.containers(), [])

    def test_status_137_without_an_oom_kill_is_not_oom(self):
        self.behave(rust={"exit": 137})
        r = self.ci("--job", "rust")
        self.assertExit(r, 1)
        self.assertStates(r, ["rust"], "fail")

    def test_time_limit(self):
        self.behave(rust={"sleep": 30})
        started = time.time()
        r = self.ci("--job", "rust", HEW_CI_LIMIT_SECONDS="3")
        self.assertExit(r, 1)
        self.assertStates(r, ["rust"], "fail (timeout)")
        self.assertLess(time.time() - started, 25)
        self.assertFalse(alive(self.run_of("rust")["pid"]), "container still runs")
        self.assertEqual(self.containers(), [])

    def test_note(self):
        self.behave(**{"js-audit": {"notes": ["two dev advisories", "second line"]}})
        r = self.ci()
        self.assertExit(r, 0)
        self.assertStates(r, ["js-audit"], "pass (note: two dev advisories)")
        self.assertStates(r, ["rust", "cargo-deny[workspace]"], "pass")

    def test_note_on_a_gate_row_still_passes(self):
        self.behave(rust={"notes": ["slow test"]})
        r = self.ci("--job", "rust")
        self.assertExit(r, 0)
        self.assertStates(r, ["rust"], "pass (note: slow test)")


class RetryTest(Fixture):
    def test_tests_that_passed_only_on_retry_are_named(self):
        self.behave(**{
            "e2e-chromium[preview,2]": {"report": report(
                ("draws a rectangle", ["passed"]),
                ("snaps to the midpoint", ["failed", "passed"]),
                ("is skipped", ["skipped"]))},
            "e2e-wall[preview]": {"report": report(
                ("wall refuses the arc", ["timedOut", "passed"]))},
            "rust": {"report": report(("not a browser row", ["failed", "passed"]))},
        })
        r = self.ci()
        self.assertExit(r, 0)
        self.assertStates(r, ["e2e-chromium[preview,2]", "e2e-wall[preview]"], "pass")
        lines = r.out.splitlines()
        heads = [i for i, ln in enumerate(lines) if ln.startswith("retried:")]
        self.assertEqual(len(heads), 1, r.dump())
        end = next(i for i, ln in enumerate(lines)
                   if ln.startswith(("would ", "partial run")))
        self.assertGreater(end, heads[0], "retried: comes before the verdict")
        section = "\n".join(lines[heads[0]:end])
        self.assertIn("snaps to the midpoint", section)
        self.assertIn("wall refuses the arc", section)
        for absent in ("draws a rectangle", "is skipped", "not a browser row"):
            self.assertNotIn(absent, section)


class ArtifactTest(Fixture):
    def test_artifacts_reach_readers_with_fresh_times(self):
        started = time.time()
        r = self.ci()
        self.assertExit(r, 0)
        flavors = self.run_of("web")["seen"]["target/wasm-flavors"]
        self.assertEqual(flavors["flavor.txt"]["text"], "one")
        self.assertGreater(flavors["flavor.txt"]["mtime"], started - 5)
        dist = self.run_of("tauri")["seen"]["app/dist"]
        self.assertEqual(sorted(dist), ["index.html"],
                         "the reads path is deleted before the artifact is copied in")
        self.assertGreater(dist["index.html"]["mtime"], started - 5)

    def test_artifact_with_no_reader_is_copied_out(self):
        self.assertExit(self.ci(), 0)
        found = self.files_named("site-marker.html")
        self.assertTrue(found, "site-dist is not in the run directory")
        self.assertEqual(found[0].read_text(), "site")

    def test_a_target_volume_does_not_leak_old_artifacts_into_a_reader(self):
        self.assertExit(self.ci("--job", "web"), 0)
        self.clear_records()
        self.behave(wasm={"write": {"target/wasm-flavors/second.txt": "two"}})
        self.assertExit(self.ci("--job", "web"), 0)
        self.assertEqual(sorted(self.run_of("web")["seen"]["target/wasm-flavors"]),
                         ["second.txt"])

    def test_missing_artifact_fails_even_with_one_left_in_the_volume(self):
        self.assertExit(self.ci("--job", "wasm"), 0)
        self.behave(wasm={"write": {}})
        r = self.ci("--job", "web")
        self.assertExit(r, 1)
        self.assertStates(r, ["wasm"], "fail (missing artifact wasm-flavors)")
        self.assertStates(r, ["web"], "not run (needs wasm)")

    def test_missing_second_artifact(self):
        self.behave(web={"write": {"app/dist/index.html": "web"}})
        r = self.ci()
        self.assertExit(r, 1)
        self.assertStates(r, ["web"], "fail (missing artifact site-dist)")
        self.assertStates(r, ["tauri"], "not run (needs web)")

    def test_failed_job_writes_nothing(self):
        self.behave(web={"exit": 1})
        r = self.ci("--job", "web")
        self.assertExit(r, 1)
        kept = self.workspaces()
        copies = [p for p in self.files_named("site-marker.html")
                  if not any(ws in p.parents for ws in kept)]
        self.assertEqual(copies, [])


class CommitTest(Fixture):
    def test_dirty_tree_warns_and_tests_the_commit(self):
        self.write("tracked.txt", "edited\n")
        self.write("scripts/ci/jobs.tsv", "garbage\n")
        self.write("untracked.txt", "new\n")
        r = self.ci()
        self.assertExit(r, 0)
        self.assertIn("uncommitted", r.err.lower())
        self.assertNotIn("uncommitted", r.out.lower())
        self.assertStates(r, GATE_LINUX, "pass")
        self.assertEqual({x["tracked"] for x in self.runs()}, {"committed\n"})

    def test_manifest_and_scripts_come_from_the_named_commit(self):
        first = self.sha
        self.write_manifest(ROWS + [row("late")])
        self.write("scripts/ci/jobs/late.sh", "exit 1\n")
        self.write("tracked.txt", "later\n")
        self.commit()
        r = self.ci(first[:10])
        self.assertExit(r, 0)
        self.assertEqual(r.lines("late"), [])
        self.assertEqual({x["head"] for x in self.runs()}, {first})
        self.assertEqual({x["tracked"] for x in self.runs()}, {"committed\n"})

    def test_commit_that_does_not_resolve(self):
        r = self.ci("no-such-commit")
        self.assertExit(r, 2)
        self.assertEqual(self.ran(), [])

    def test_commit_without_the_manifest(self):
        r = self.ci(self.old)
        self.assertExit(r, 2)
        self.assertIn("scripts/ci/jobs.tsv", r.both)
        self.assertEqual(self.ran(), [])


class ReleaseTagTest(Fixture):
    def add_origin(self, with_tag):
        origin = self.tmp / "origin.git"
        self.git("clone", "-q", "--bare", str(self.repo), str(origin))
        if not with_tag:
            self.git("tag", "-d", TAG, cwd=origin)
        self.git("remote", "add", "origin", str(origin))

    def test_tag_from_the_local_repository(self):
        r = self.ci("--job", "release-gate")
        self.assertExit(r, 0)
        run = self.run_of("release-gate")
        self.assertEqual(run["tag"], self.old)
        self.assertEqual(run["shallow"], "true")

    def test_tag_from_origin(self):
        self.add_origin(with_tag=True)
        self.git("tag", "-d", TAG)
        r = self.ci("--job", "release-gate")
        self.assertExit(r, 0)
        self.assertEqual(self.run_of("release-gate")["tag"], self.old)

    def test_tag_found_nowhere(self):
        self.add_origin(with_tag=False)
        self.git("tag", "-d", TAG)
        r = self.ci()
        self.assertExit(r, 0)
        self.assertStates(r, ["release-gate"],
                          f"not run (previous-release tag {TAG} not found)")
        self.assertTrue(r.verdict().startswith("would land, unverified:"), r.dump())
        self.assertIn("release-gate", r.verdict())
        self.assertNotIn("release-gate", self.ran())

    def test_no_selected_gate_instance_ran(self):
        self.git("tag", "-d", TAG)
        r = self.ci("--job", "release-gate")
        self.assertExit(r, 3)
        self.assertEqual(r.verdict(), "partial run: no land verdict")


class SelectionTest(Fixture):
    def test_list_runs_nothing(self):
        r = self.ci("--list")
        self.assertExit(r, 0)
        for inst in EVERY:
            with self.subTest(inst=inst):
                lines = r.lines(inst)
                self.assertEqual(len(lines), 1, r.dump())
                rest = lines[0][len(inst):]
                cls = ("advisory" if inst in ADVISORY else
                       "manual" if inst == MANUAL else "gate")
                platform = {MAC: "macos", WINDOWS: "windows"}.get(inst, "linux")
                self.assertIn(cls, rest)
                self.assertIn(platform, rest)
        self.assertEqual(self.ran(), [])
        self.assertFalse([c for c in self.calls() if c[:1] in (["run"], ["build"])])

    def test_job_adds_what_it_needs(self):
        r = self.ci("--job", "tauri")
        self.assertExit(r, 0)
        self.assertEqual(self.ran(), ["tauri", "wasm", "web"])
        self.assertStates(r, ["tauri", "wasm", "web"], "pass")
        self.assertStates(r, ["rust", "js-audit"], "not run (not selected)")
        self.assertEqual(r.verdict(), "partial run: no land verdict")

    def test_job_with_an_instance_id_and_repeated(self):
        r = self.ci("--job", "e2e-chromium[production,1]", "--job", "rust")
        self.assertExit(r, 0)
        self.assertEqual(self.ran(),
                         ["e2e-chromium[production,1]", "rust", "wasm"])
        self.assertStates(r, ["e2e-chromium[preview,1]"], "not run (not selected)")

    def test_job_with_a_family_id(self):
        r = self.ci("--job", "e2e-wall")
        self.assertExit(r, 0)
        self.assertEqual(self.ran(),
                         ["e2e-wall[preview]", "e2e-wall[production]", "wasm"])

    def test_job_that_fails(self):
        self.behave(rust={"exit": 1})
        r = self.ci("--job", "rust")
        self.assertExit(r, 1)
        self.assertEqual(r.verdict(), "partial run: no land verdict")

    def test_advisory_job_alone_decides_the_exit(self):
        r = self.ci("--job", "js-audit")
        self.assertExit(r, 0)
        self.assertEqual(self.ran(), ["js-audit"])
        self.assertEqual(r.verdict(), "partial run: no land verdict")
        self.behave(**{"js-audit": {"exit": 1}})
        self.assertExit(self.ci("--job", "js-audit"), 1)

    def test_manual_job_runs_when_named_and_keeps_its_workspace(self):
        r = self.ci("--job", MANUAL)
        self.assertExit(r, 0)
        self.assertEqual(self.ran(), [MANUAL, "wasm"])
        self.assertStates(r, [MANUAL], "pass")
        kept = self.workspaces()
        self.assertEqual(len(kept), 1, kept)
        self.assertIn(str(kept[0]), r.both)

    def test_manual_job_failure_decides_the_exit(self):
        self.behave(**{MANUAL: {"exit": 1}})
        self.assertExit(self.ci("--job", MANUAL), 1)

    def test_no_selected_gate_instance_ran_on_the_mac_row(self):
        r = self.ci("--job", "determinism-platforms", "--no-mac")
        self.assertExit(r, 3)
        self.assertStates(r, [MAC], "not run (--no-mac)")
        self.assertStates(r, [WINDOWS], "not run (no Windows machine)")

    def test_no_advisory(self):
        r = self.ci("--no-advisory")
        self.assertExit(r, 0)
        self.assertStates(r, ADVISORY, "not run (--no-advisory)")
        self.assertStates(r, GATE_LINUX, "pass")
        self.assertEqual(self.ran(), sorted(GATE_LINUX))


class SchedulingTest(Fixture):
    behavior = {k: {**BEHAVIOR.get(k, {}), "sleep": 0.8}
                for k in ("wasm", "rust", "release-gate", "web", "tauri",
                          "e2e-chromium", "e2e-wall", "cargo-deny", "js-audit")}

    def peak(self):
        events = []
        for run in self.runs():
            events += [(run["start"], 1), (run["end"], -1)]
        level = peak = 0
        for _, step in sorted(events):
            level += step
            peak = max(peak, level)
        return peak

    def assert_advisory_last(self):
        runs = self.runs()
        last_gate = max(x["end"] for x in runs if x["inst"] not in ADVISORY)
        for x in runs:
            if x["inst"] in ADVISORY:
                self.assertGreaterEqual(x["start"], last_gate, x["inst"])

    def test_four_at_once_by_default_and_advisory_after_gates(self):
        self.assertExit(self.ci(), 0)
        self.assertEqual(self.peak(), 4)
        self.assert_advisory_last()

    def test_jobs_1_starts_in_manifest_order(self):
        self.assertExit(self.ci("--jobs", "1"), 0)
        self.assertEqual(self.peak(), 1)
        self.assertEqual([x["inst"] for x in self.runs()], GATE_LINUX + ADVISORY)

    def test_jobs_6(self):
        self.assertExit(self.ci("--jobs", "6"), 0)
        self.assertGreater(self.peak(), 4)
        self.assertLessEqual(self.peak(), 6)


class UsageTest(Fixture):
    def test_usage_errors(self):
        cases = [
            ["--no-such-flag"],
            ["--jobs", "0"], ["--jobs", "7"], ["--jobs", "two"], ["--jobs"],
            ["--job"], ["--job", "no-such-job"], ["--job", "e2e-chromium[preview,9]"],
            ["--job", "js-audit", "--no-advisory"],
            ["--job", "cargo-deny[workspace]", "--no-advisory"],
            ["--prune", "--fast"], ["--prune", "HEAD"], ["--no-mac", "--prune"],
            ["--prune", "--job", "rust"],
            ["HEAD", "HEAD"],
        ]
        for args in cases:
            with self.subTest(args=args):
                r = self.ci(*args)
                self.assertExit(r, 2)
                self.assertEqual(self.ran(), [])


class SetupFailureTest(Fixture):
    def assert_setup_failure(self, r):
        self.assertExit(r, 5)
        self.assertEqual(self.ran(), [])
        self.assertNotRegex(r.out, r"(?m)^(would |partial run)")

    def test_unpullable_image_is_built(self):
        self.faults(pull_fail=True)
        r = self.ci("--job", "rust")
        self.assertExit(r, 0)
        self.assertIn(NOTICE, r.out.splitlines())
        self.assertTrue([c for c in self.calls() if c[0] == "pull" or
                         c[:2] == ["image", "pull"]], "no pull was tried")
        self.assertTrue([c for c in self.calls() if "build" in c[:2]])
        self.assertStates(r, ["rust"], "pass")

    def test_pulled_image_is_not_built(self):
        r = self.ci("--job", "rust")
        self.assertExit(r, 0)
        self.assertNotIn(NOTICE, r.out)
        self.assertFalse([c for c in self.calls() if "build" in c[:2]])

    def test_image_neither_pulled_nor_built(self):
        self.faults(pull_fail=True, build_fail=True)
        r = self.ci()
        self.assert_setup_failure(r)
        self.assertIn("build", r.err, "the failing command is named")

    def test_no_container_engine(self):
        r = self.ci(CONTAINER_ENGINE=str(self.tmp / "no-such-engine"))
        self.assert_setup_failure(r)

    def test_workflow_check_fails(self):
        self.write("scripts/ci/FAIL_CHECK", "")
        self.commit()
        for args in ([], ["--job", "js-audit"]):
            with self.subTest(args=args):
                r = self.ci(*args)
                self.assert_setup_failure(r)
                self.assertIn("ghost-job", r.both)

    def test_workflow_check_is_the_commits_own(self):
        self.write("scripts/ci/FAIL_CHECK", "")
        self.assertExit(self.ci("--job", "rust"), 0)


class LockAndInterruptTest(Fixture):
    behavior = {**BEHAVIOR, "rust": {"hold": True}}

    def held_run(self):
        proc = self.start("--job", "rust")
        self.wait_until(lambda: "rust" in self.ran(), "the job starts", proc)
        return proc

    def release(self):
        (self.records / "release").touch()

    def descendants(self, pid):
        found = {pid}
        for child in Path(f"/proc/{pid}/task/{pid}/children").read_text().split():
            found |= self.descendants(int(child))
        return found

    def test_second_run_and_prune_are_refused(self):
        first = self.held_run()
        pids = self.descendants(first.pid)
        for args in ([], ["--job", "wasm"], ["--prune"]):
            with self.subTest(args=args):
                r = self.ci(*args)
                self.assertExit(r, 4)
                self.assertIn(self.sha[:7], r.both)
                self.assertTrue(
                    any(re.search(rf"\b{p}\b", r.both) for p in pids),
                    f"the first run's pid {first.pid} is not named\n{r.dump()}")
        self.assertEqual(self.ran(), ["rust"])
        self.release()
        self.assertExit(self.finish(first), 0)
        self.assertExit(self.ci("--job", "wasm"), 0)

    def test_killed_run_releases_the_lock(self):
        first = self.held_run()
        os.killpg(first.pid, signal.SIGKILL)
        first.wait()
        self.assertExit(self.ci("--job", "wasm"), 0)

    def test_interrupt_stops_containers_and_exits_130(self):
        proc = self.held_run()
        pid = self.run_of("rust")["pid"]
        os.killpg(proc.pid, signal.SIGINT)
        r = self.finish(proc, timeout=20)
        self.assertIn(r.code, (130, -signal.SIGINT), r.dump())
        self.assertNotRegex(r.out, r"(?m)^(would |partial run)")
        self.wait_until(lambda: not alive(pid), "the container to stop", timeout=5)
        stops = [c for c in self.calls()
                 if c[0] in ("kill", "stop", "rm", "container")
                 and any("hew-ci-" in a for a in c)]
        self.assertTrue(stops, "containers are stopped by name")
        self.assertEqual(self.containers(), [])
        self.clear_records()
        self.release()
        self.assertExit(self.ci("--job", "rust"), 0)


class PruneTest(Fixture):
    def test_prune_removes_volumes_and_kept_workspaces_only(self):
        other = self.engine_state / "volumes" / "somebody-elses" / "_data"
        other.mkdir(parents=True)
        self.behave(rust={"exit": 1})
        first = self.ci()
        self.assertExit(first, 1)
        self.assertTrue(self.workspaces())
        self.assertGreater(len(self.volumes()), 1)
        logs = [p for p in self.root.rglob("*") if p.is_file()
                and not any(ws in p.parents for ws in self.workspaces())
                and "output-of rust" in p.read_text(errors="replace")]
        self.assertTrue(logs)
        self.clear_records()
        r = self.ci("--prune")
        self.assertExit(r, 0)
        self.assertEqual(self.volumes(), ["somebody-elses"])
        self.assertEqual(self.workspaces(), [])
        self.assertTrue(all(p.exists() for p in logs), "logs are kept")
        self.assertEqual(self.ran(), [])


class EmptyCommitTest(Fixture):
    def test_an_empty_commit_argument_is_a_usage_error(self):
        r = self.ci("")
        self.assertExit(r, 2)
        self.assertEqual(self.ran(), [])


class ClientWithoutContainerTest(Fixture):
    def test_time_limit_ends_a_client_that_never_made_its_container(self):
        self.faults(hang_before_create=["rust"])
        r = self.finish(self.start("--job", "rust", HEW_CI_LIMIT_SECONDS="3"),
                        timeout=25)
        self.assertExit(r, 1)
        self.assertStates(r, ["rust"], "fail (timeout)")
        self.assertEqual(self.containers(), [])


class ClosedOutputTest(Fixture):
    """stdout and stderr are a pipe whose reader goes away, as with
    `2>&1 | tee` after Ctrl-C or a closed terminal."""

    behavior = {**BEHAVIOR, "rust": {"hold": True}}

    def release(self):
        (self.records / "release").touch()

    def start_piped(self, *args):
        proc = subprocess.Popen(
            ["bash", "scripts/ci-local.sh", *args], cwd=self.repo, env=self.env,
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, start_new_session=True,
            preexec_fn=lambda: signal.signal(signal.SIGINT, signal.SIG_DFL))
        self.procs.append(proc)
        return proc

    def wait_exit(self, proc, timeout=20):
        try:
            return proc.wait(timeout)
        except subprocess.TimeoutExpired:
            self.fail(f"ci-local.sh did not finish in {timeout} s")

    def test_interrupt_with_the_reader_gone_still_stops_containers(self):
        proc = self.start_piped("--job", "rust")
        self.wait_until(lambda: "rust" in self.ran(), "the job starts", proc)
        pid = self.run_of("rust")["pid"]
        proc.stdout.close()
        os.killpg(proc.pid, signal.SIGINT)
        code = self.wait_exit(proc)
        self.assertEqual(code, 130)
        self.wait_until(lambda: not alive(pid), "the container to stop", timeout=5)
        self.assertEqual(self.containers(), [])
        self.clear_records()
        self.release()
        self.assertExit(self.ci("--job", "rust"), 0)

    def test_reader_gone_mid_run_does_not_orphan_containers(self):
        proc = self.start_piped("--job", "rust", "--job", "wasm")
        self.wait_until(lambda: "rust" in self.ran(), "the job starts", proc)
        self.wait_until(lambda: any(x["inst"] == "wasm" and x["end"]
                                    for x in self.runs()), "wasm to end", proc)
        proc.stdout.close()
        # The harvest of wasm writes a line to the closed pipe.
        time.sleep(2)
        self.assertIsNone(proc.poll(), "ci-local.sh died with rust still running")
        busy = self.ci("--job", "wasm")
        self.assertExit(busy, 4)
        self.release()
        self.wait_exit(proc)
        self.assertEqual(self.containers(), [])


class ClosedStdoutTest(Fixture):
    def test_exit_status_follows_the_verdict_with_stdout_closed(self):
        for behavior, want in (({}, 0), ({"exit": 1}, 1)):
            with self.subTest(want=want):
                self.behave(rust=behavior)
                err = tempfile.NamedTemporaryFile(dir=self.tmp, delete=False)
                proc = subprocess.Popen(
                    ["bash", "scripts/ci-local.sh", "--job", "rust"],
                    cwd=self.repo, env=self.env, stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE, stderr=err, start_new_session=True)
                err.close()
                self.procs.append(proc)
                proc.stdout.close()
                try:
                    code = proc.wait(45)
                except subprocess.TimeoutExpired:
                    self.fail("ci-local.sh did not finish")
                self.assertEqual(code, want, Path(err.name).read_text())


class FakeEngineTest(unittest.TestCase):
    """The harness itself; this class does not need ci-local.sh."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="fake-engine-test-")).resolve()
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.state = self.tmp / "state"
        self.state.mkdir()
        self.ws = self.tmp / "ws"
        self.out = self.tmp / "out"
        self.ws.mkdir()
        self.out.mkdir()
        self.env = {**os.environ, "FAKE_ENGINE_STATE": str(self.state),
                    "LEAK": "leaked"}

    def engine(self, *args, code=0):
        p = subprocess.run([sys.executable, str(FAKE), *args], env=self.env,
                           capture_output=True, text=True, timeout=30)
        self.assertEqual(p.returncode, code, f"{args}: {p.stdout}{p.stderr}")
        return p.stdout

    def run_args(self, *extra, script="true", name="hew-ci-x"):
        return ["run", "--name", name, "--userns=keep-id:uid=1001,gid=1001",
                "--user", "1001:1001", "--cpus", "4", "--memory", "16g",
                "--shm-size=2g", "-e", "HOME=/github/home",
                "-e", "HEW_CI_OUT=/__w/out", "-v", f"{self.ws}:{WS}:Z",
                "-v", f"{self.out}:/__w/out:Z", "-v", f"vol1:{WS}/target",
                "-w", WS, *extra, "img", "bash", "-c", script]

    def test_run_maps_paths_volumes_and_environment(self):
        (self.ws / "target").mkdir()
        (self.ws / "target" / "host-only").touch()
        script = ('test ! -e target/host-only && echo v > target/f && '
                  'echo "o ${LEAK-unset}" > "$HEW_CI_OUT/o" && ls "$HOME" | wc -l')
        self.assertEqual(self.engine(*self.run_args("--rm", script=script)).strip(), "0")
        self.assertEqual((self.out / "o").read_text(), "o unset\n")
        self.assertFalse((self.ws / "target" / "f").exists())
        self.assertTrue((self.ws / "target" / "host-only").exists())
        mount = self.engine("volume", "inspect", "--format", "{{.Mountpoint}}", "vol1")
        self.assertEqual((Path(mount.strip()) / "f").read_text(), "v\n")
        self.engine("inspect", "hew-ci-x", code=125)

    def test_exit_status_inspect_names_and_oom(self):
        self.engine(*self.run_args(script="exit 7"), code=7)
        fmt = "{{.State.OOMKilled}} {{.State.ExitCode}}"
        self.assertEqual(self.engine("inspect", "--format", fmt, "hew-ci-x"),
                         "false 7\n")
        self.engine(*self.run_args(), code=125)
        self.engine(*self.run_args(name="bad[1]"), code=125)
        self.engine("rm", "hew-ci-x")
        (self.state / "config.json").write_text(json.dumps({"oom": ["rust"]}))
        self.engine(*self.run_args(script="bash scripts/ci/jobs/rust.sh"), code=137)
        self.assertEqual(self.engine("inspect", "-f", fmt, "hew-ci-x"), "true 137\n")

    def test_pull_and_build_faults(self):
        self.engine("pull", "a/b:c")
        self.engine("image", "exists", "a/b:c")
        (self.state / "config.json").write_text(
            json.dumps({"pull_fail": True, "build_fail": True}))
        self.engine("pull", "x", code=125)
        self.engine("build", "-t", "x", ".", code=1)
        self.engine("image", "exists", "x", code=1)

    def test_kill_by_name_ends_a_container_that_ignores_the_client_signals(self):
        proc = subprocess.Popen(
            [sys.executable, str(FAKE), *self.run_args(script="sleep 30")],
            env=self.env)
        self.addCleanup(proc.kill)
        deadline = time.time() + 10
        while "hew-ci-x" not in self.engine("ps", "--format", "{{.Names}}"):
            self.assertLess(time.time(), deadline)
        proc.send_signal(signal.SIGINT)
        proc.send_signal(signal.SIGTERM)
        self.assertIsNone(proc.poll())
        self.engine("kill", "hew-ci-x")
        self.assertEqual(proc.wait(10), 137)
        self.assertEqual(self.engine("ps", "-q"), "")

    def test_detached_run_wait_and_logs(self):
        args = self.run_args("-d", script="echo hi; exit 3")
        self.engine(*args)
        self.assertEqual(self.engine("wait", "hew-ci-x"), "3\n")
        self.assertEqual(self.engine("logs", "hew-ci-x"), "hi\n")


if __name__ == "__main__":
    unittest.main()
