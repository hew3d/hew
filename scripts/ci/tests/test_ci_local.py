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
* HEW_CI_LIMIT_SECONDS, when set, replaces the per-instance limit in every
  mode (120 minutes in both the default run and --like-runner).
* HEW_CI_LOADAVG, when set, is the one-minute load average the script reads
  at the start and at the end (else the first field of /proc/loadavg). The
  tests set it, so the busy notice and the load line are deterministic.
* HEW_CI_THREADS, when set, is the host's thread count (else nproc). The
  fixture sets 24.
* The per-instance deadline is measured with bash's SECONDS and polled with
  `sleep`; the two tests of the default limits advance SECONDS from a `sleep`
  function loaded through BASH_ENV.
* $RUN/summary.tsv is tab separated: instance, class, state, start, duration,
  cpus. Start is whole seconds since T0 and duration is the instance's end
  offset minus its start offset, both taken from the same clock, so an
  instance started after another finished never overlaps it. `-` stands for
  a time that does not exist yet. A header line is optional.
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
           "matrix", "reads", "writes", "options", "checkout", "cpus"]


def row(job, cls="gate", needs="-", matrix="-", reads="-", writes="-",
        platforms="linux", options="--user 1001", checkout="-", cpus=1):
    workflow = {"cargo-deny": "audit.yml", "js-audit": "audit.yml",
                "regen-visual-goldens": "regen-visual-goldens.yml"}.get(job, "ci.yml")
    yaml_job = "regen" if job == "regen-visual-goldens" else job
    return [job, workflow, yaml_job, cls, platforms, needs, matrix, reads,
            writes, options, checkout, str(cpus)]


FLAVORS = "wasm-flavors:target/wasm-flavors"
WEB_DIST = "web-dist:app/dist"
SHM = "--shm-size=2g --user 1001"

ROWS = [
    row("wasm", writes=FLAVORS, cpus=8),
    row("rust", cpus=8),
    row("release-gate", checkout="tags", cpus=4),
    row("determinism-platforms", platforms="macos,windows", options="-"),
    row("web", needs="wasm", reads=FLAVORS,
        writes=WEB_DIST + ",site-dist:site/dist", cpus=4),
    row("tauri", needs="web", reads=WEB_DIST, cpus=6),
    row("e2e-chromium-preview", needs="wasm", matrix="shard=1,2",
        reads=FLAVORS, options=SHM, cpus=2),
    row("e2e-chromium-production", needs="wasm", matrix="shard=1,2",
        reads=FLAVORS, options=SHM, cpus=2),
    row("e2e-wall", needs="wasm", matrix="build=preview,production",
        reads=FLAVORS, options=SHM, cpus=2),
    row("cargo-deny", cls="advisory", matrix="name=workspace,tauri-shell"),
    row("js-audit", cls="advisory"),
    row("regen-visual-goldens", cls="manual", needs="wasm", reads=FLAVORS),
]

E2E = ["e2e-chromium-preview[1]", "e2e-chromium-preview[2]",
       "e2e-chromium-production[1]", "e2e-chromium-production[2]",
       "e2e-wall[preview]", "e2e-wall[production]"]
GATE_LINUX = ["wasm", "rust", "release-gate", "web", "tauri"] + E2E
MAC = "determinism-platforms[macos]"
WINDOWS = "determinism-platforms[windows]"
ADVISORY = ["cargo-deny[workspace]", "cargo-deny[tauri-shell]", "js-audit"]
MANUAL = "regen-visual-goldens"
EVERY = ["wasm", "rust", "release-gate", MAC, WINDOWS, "web", "tauri"] + E2E \
    + ADVISORY + [MANUAL]
# The `cpus` of each Linux instance in ROWS.
CPUS = {inst: int(r[-1]) for r in ROWS for inst in GATE_LINUX + ADVISORY + [MANUAL]
        if inst.split("[")[0] == r[0]}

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
            CONTAINER_ENGINE=str(engine), HEW_CI_THREADS="24",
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


def cpus_of(argv):
    """The --cpus of an engine call, as a number."""
    value, = flag_values(argv, "--cpus")
    return float(value)


def seconds(text):
    """The first duration of a line, as the report writes them: 45m00s, 7s."""
    match = re.search(r"(?<![\w.])(?:(\d+)m)?(\d+)s\b", text)
    if not match:
        raise AssertionError(f"no duration in {text!r}")
    return int(match.group(1) or 0) * 60 + int(match.group(2))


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
        for inst in ("rust", "e2e-chromium-preview[2]"):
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
        self.assertEqual(self.run_of("e2e-chromium-production[2]")["args"],
                         ["2"])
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
                self.assertEqual(cpus_of(argv), CPUS[inst])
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
        self.behave(**{"rust": {"exit": 1}, "e2e-chromium-production[1]": {"exit": 1},
                       "js-audit": {"exit": 1}})
        r = self.ci()
        self.assertExit(r, 1)
        verdict = r.verdict()
        self.assertTrue(verdict.startswith("would not land:"), verdict)
        self.assertIn("rust", verdict)
        self.assertIn("e2e-chromium-production[1]", verdict)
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
            "e2e-chromium-preview[2]": {"report": report(
                ("draws a rectangle", ["passed"]),
                ("snaps to the midpoint", ["failed", "passed"]),
                ("is skipped", ["skipped"]))},
            "e2e-wall[preview]": {"report": report(
                ("wall refuses the arc", ["timedOut", "passed"]))},
            "rust": {"report": report(("not a browser row", ["failed", "passed"]))},
        })
        r = self.ci()
        self.assertExit(r, 0)
        self.assertStates(r, ["e2e-chromium-preview[2]", "e2e-wall[preview]"], "pass")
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
        r = self.ci("--job", "e2e-chromium-production[1]", "--job", "rust")
        self.assertExit(r, 0)
        self.assertEqual(self.ran(),
                         ["e2e-chromium-production[1]", "rust", "wasm"])
        self.assertStates(r, ["e2e-chromium-preview[1]"], "not run (not selected)")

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
                          "e2e-chromium-preview", "e2e-chromium-production",
                          "e2e-wall", "cargo-deny", "js-audit")}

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

    def test_like_runner_is_four_at_once_with_advisory_after_gates(self):
        self.assertExit(self.ci("--like-runner"), 0)
        self.assertEqual(self.peak(), 4)
        self.assert_advisory_last()
        calls = self.job_calls()
        self.assertEqual(sorted(calls), sorted(GATE_LINUX + ADVISORY))
        for inst, argv in calls.items():
            with self.subTest(inst=inst):
                self.assertEqual(flag_values(argv, "--cpus"), ["4"])
                self.assertEqual(
                    [v.lower() for v in flag_values(argv, "--memory", "-m")], ["16g"])

    def test_like_runner_jobs_1_starts_in_manifest_order(self):
        self.assertExit(self.ci("--like-runner", "--jobs", "1"), 0)
        self.assertEqual(self.peak(), 1)
        self.assertEqual([x["inst"] for x in self.runs()], GATE_LINUX + ADVISORY)

    def test_like_runner_jobs_6_before_the_mode_flag(self):
        self.assertExit(self.ci("--jobs", "6", "--like-runner"), 0)
        self.assertGreater(self.peak(), 4)
        self.assertLessEqual(self.peak(), 6)


class Stage(Fixture):
    """Helpers for the stage S schedule."""

    def use_rows(self, rows, columns=COLUMNS):
        self.write("scripts/ci/jobs.tsv", "".join(
            "\t".join(r[:len(columns)]) + "\n" for r in [columns] + rows))
        self.sha = self.commit()

    def hold(self, *ids):
        self.behave(**{i: {"hold": True} for i in ids})

    def release(self):
        (self.records / "release").touch()

    def started(self, *ids):
        return set(ids) <= set(self.ran())

    def summary(self):
        """instance -> (class, state, start, duration, cpus); None for `-`."""
        found = self.files_named("summary.tsv")
        self.assertEqual(len(found), 1, found)
        rows = {}
        for n, line in enumerate(found[0].read_text().splitlines()):
            fields = line.split("\t")
            self.assertEqual(len(fields), 6, f"summary.tsv line {line!r}")
            if n == 0 and not fields[5].isdigit() and fields[5] != "-":
                continue  # header
            inst, cls, state, start, dur, cpus = fields
            self.assertNotIn(inst, rows, "one line per instance")
            rows[inst] = (cls, state,
                          None if start == "-" else float(start),
                          None if dur == "-" else float(dur),
                          None if cpus == "-" else float(cpus))
        return rows

    def replay_peak(self):
        """The highest CPU sum of Linux instances running at once, from
        summary.tsv. An instance covers [start, start + duration)."""
        spans = [(start, start + dur, cpus)
                 for inst, (_, _, start, dur, cpus) in self.summary().items()
                 if inst not in (MAC, WINDOWS) and start is not None]
        return max(sum(c for a, b, c in spans if a <= at < b)
                   for at, _, _ in spans)

    def engine_peak(self):
        """The same from the job processes' own times and the --cpus given."""
        calls = self.job_calls()
        spans = [(r["start"], r["end"], cpus_of(calls[r["inst"]]))
                 for r in self.runs()]
        return max(sum(c for a, b, c in spans if a <= at < b)
                   for at, _, _ in spans)


SLOW = {k: {**BEHAVIOR.get(k, {}), "sleep": 2.2}
        for k in ("wasm", "rust", "release-gate", "web", "tauri",
                  "e2e-chromium-preview", "e2e-chromium-production",
                  "e2e-wall", "cargo-deny", "js-audit")}


class BudgetReplayTest(Stage):
    behavior = SLOW

    def check(self, budget, *args, **env):
        r = self.ci(*args, **env)
        self.assertExit(r, 0)
        summary = self.summary()
        for inst in GATE_LINUX + ADVISORY:
            with self.subTest(inst=inst):
                cls, state, start, dur, cpus = summary[inst]
                self.assertEqual(cls, "advisory" if inst in ADVISORY else "gate")
                self.assertEqual(state, "pass")
                self.assertIsNotNone(start)
                self.assertGreaterEqual(dur, 1)
                self.assertEqual(cpus, min(CPUS[inst], budget))
                self.assertEqual(cpus_of(self.job_calls()[inst]), cpus)
        self.assertLessEqual(self.replay_peak(), budget)
        self.assertLessEqual(self.engine_peak(), budget)

    def test_the_running_cpu_sum_never_exceeds_the_budget(self):
        self.check(12, "--budget", "12")
        # A budget, not a slot count: the sum is used, not left at one job.
        self.assertGreater(self.replay_peak(), 8)

    def test_the_default_budget_is_the_thread_count(self):
        self.check(24)
        self.assertGreater(self.replay_peak(), 16)

    def test_more_than_four_instances_run_at_once(self):
        self.check(24)
        spans = [(r["start"], r["end"]) for r in self.runs()]
        self.assertGreater(
            max(sum(a <= at < b for a, b in spans) for at, _ in spans), 4)


class BudgetScheduleTest(Stage):
    # Three gate rows without needs: 6, 4 and 2 CPUs.
    THREE = [row("wasm", cpus=6), row("rust", cpus=4), row("release-gate", cpus=2)]

    def settle(self):
        """Time for anything that is going to start to do so."""
        time.sleep(2)

    def test_an_instance_that_does_not_fit_is_passed_over_and_tried_again(self):
        self.use_rows(self.THREE)
        self.hold("wasm", "rust", "release-gate")
        proc = self.start("--budget", "8")
        self.wait_until(lambda: self.started("wasm", "release-gate"),
                        "the two that fit", proc)
        self.settle()
        self.assertNotIn("rust", self.ran())
        self.release()
        self.assertExit(self.finish(proc), 0)
        self.assertIn("rust", self.ran())

    def test_manifest_order_is_start_priority(self):
        self.use_rows([row("release-gate", cpus=8), row("wasm", cpus=8),
                       row("rust", cpus=8)])
        self.assertExit(self.ci("--budget", "8"), 0)
        self.assertEqual([x["inst"] for x in self.runs()],
                         ["release-gate", "wasm", "rust"])

    def test_the_budget_defaults_to_hew_ci_threads(self):
        self.use_rows([row("wasm", cpus=6), row("rust", cpus=6),
                       row("release-gate", cpus=6)])
        self.hold("wasm", "rust", "release-gate")
        proc = self.start(HEW_CI_THREADS="12")
        self.wait_until(lambda: self.started("wasm", "rust"), "two jobs", proc)
        self.settle()
        self.assertEqual(sorted(self.ran()), ["rust", "wasm"])
        self.release()
        self.assertExit(self.finish(proc), 0)

    def test_the_thread_count_is_the_affinity_without_the_hook(self):
        # Narrow this process's affinity, which the script inherits, to fewer
        # CPUs than the host has: only an affinity count gives that number.
        mine = os.sched_getaffinity(0)
        if len(mine) < 3:
            self.skipTest(f"needs 3 or more CPUs in the affinity, has {len(mine)}")
        narrow = set(sorted(mine)[:2])
        del self.env["HEW_CI_THREADS"]
        os.sched_setaffinity(0, narrow)
        try:
            r = self.ci("--budget", "100000")
        finally:
            os.sched_setaffinity(0, mine)
        self.assertExit(r, 2)
        self.assertRegex(r.err, rf"\bto {len(narrow)} on this machine\b")

    def test_a_host_with_fewer_than_8_threads_clips_larger_instances(self):
        r = self.ci("--job", "rust", "--job", "wasm", HEW_CI_THREADS="4")
        self.assertExit(r, 0)
        calls = self.job_calls()
        self.assertEqual(cpus_of(calls["wasm"]), 4)
        self.assertEqual(cpus_of(calls["rust"]), 4)
        runs = self.runs()
        self.assertGreaterEqual(runs[1]["start"], runs[0]["end"])

    def test_an_instance_larger_than_the_budget_is_clipped_to_it(self):
        self.use_rows([row("rust", cpus=16)])
        self.assertExit(self.ci("--budget", "8"), 0)
        self.assertEqual(cpus_of(self.job_calls()["rust"]), 8)

    def test_a_clipped_instance_is_named_once_with_both_counts(self):
        self.use_rows([row("rust", cpus=16), row("wasm", cpus=8),
                       row("release-gate", cpus=4)])
        r = self.ci("--budget", "8")
        self.assertExit(r, 0)
        clipped = [ln for ln in r.err.splitlines() if "clipped" in ln]
        self.assertEqual(len(clipped), 1, r.dump())
        self.assertRegex(clipped[0], r"\brust\b.*\b16\b.*\b8\b")
        r = self.ci("--like-runner")
        self.assertExit(r, 0)
        self.assertNotIn("clipped", r.err)

    def test_budget_bounds_are_accepted(self):
        for budget, env in (("8", {}), ("24", {}),
                            ("4", {"HEW_CI_THREADS": "4"})):
            with self.subTest(budget=budget):
                self.assertExit(
                    self.ci("--budget", budget, "--job", "release-gate", **env), 0)

    def test_the_run_names_the_budget_at_the_start(self):
        for args, budget in (((), 24), (("--budget", "12"), 12)):
            with self.subTest(args=args):
                r = self.ci(*args, "--job", "rust")
                self.assertExit(r, 0)
                self.assertRegex(r.both, rf"(?i)budget\b[^\n]*\b{budget}\b")
                self.assertIn("started rust", r.err)
                self.assertRegex(r.err, r"(?i)budget")
                self.assertLess(r.err.lower().index("budget"),
                                r.err.index("started rust"))


class AdvisoryStartTest(Stage):
    """D72: advisory instances start once every selected gate instance has
    started or has a result, when the budget has room."""

    def test_advisory_runs_while_a_gate_is_still_running(self):
        self.hold("rust")
        proc = self.start()
        self.wait_until(lambda: self.started(*ADVISORY), "the advisory jobs", proc)
        self.assertIsNone(self.run_of("rust")["end"])
        self.release()
        self.assertExit(self.finish(proc), 0)

    def test_advisory_waits_for_a_gate_that_has_not_started(self):
        self.hold("wasm")
        proc = self.start()
        self.wait_until(lambda: self.started("wasm", "rust"), "the gates", proc)
        time.sleep(2)
        self.assertFalse(set(ADVISORY) & set(self.ran()), self.ran())
        self.release()
        self.assertExit(self.finish(proc), 0)
        self.assertTrue(self.started(*ADVISORY))

    def test_advisory_does_not_jump_a_gate_that_waits_for_the_budget(self):
        self.use_rows([row("rust", cpus=8), row("release-gate", cpus=8),
                       row("js-audit", cls="advisory", cpus=1)])
        self.hold("rust", "release-gate")
        proc = self.start("--budget", "10")
        self.wait_until(lambda: self.started("rust"), "rust", proc)
        time.sleep(2)
        self.assertEqual(self.ran(), ["rust"])
        self.release()
        self.assertExit(self.finish(proc), 0)

    def test_running_advisory_and_gate_cpus_share_the_budget(self):
        self.use_rows([row("rust", cpus=6),
                       row("js-audit", cls="advisory", cpus=4),
                       row("cargo-deny", cls="advisory", cpus=2)])
        self.hold("rust", "cargo-deny")
        proc = self.start("--budget", "8")
        self.wait_until(lambda: self.started("rust", "cargo-deny"),
                        "the two that fit", proc)
        time.sleep(2)
        self.assertNotIn("js-audit", self.ran())
        self.release()
        self.assertExit(self.finish(proc), 0)
        self.assertIn("js-audit", self.ran())

    def test_advisory_still_starts_after_a_failed_need(self):
        self.behave(wasm={"exit": 1})
        self.hold("rust")
        proc = self.start()
        self.wait_until(lambda: self.started(*ADVISORY), "the advisory jobs", proc)
        self.assertIsNone(self.run_of("rust")["end"])
        self.release()
        r = self.finish(proc)
        self.assertExit(r, 1)
        self.assertStates(r, ["web"] + E2E, "not run (needs wasm)")
        summary = self.summary()
        for inst in ["web"] + E2E:
            self.assertEqual(summary.get(inst, ("", "", None, None))[2:4],
                             (None, None), inst)

    def test_a_named_advisory_job_alone_starts_at_once(self):
        for args in ((), ("--like-runner",)):
            with self.subTest(args=args):
                self.clear_records()
                self.assertExit(self.ci(*args, "--job", "js-audit"), 0)
                self.assertEqual(self.ran(), ["js-audit"])


class ModeTest(Stage):
    def assert_refused(self, args, *needles, **env):
        r = self.ci(*args, **env)
        self.assertExit(r, 2)
        for needle in needles:
            self.assertRegex(r.err, needle)
        self.assertNotIn("unknown option", r.err)
        self.assertEqual(self.ran(), [])
        self.assertFalse([c for c in self.calls() if c[:1] == ["run"]])
        return r

    def test_jobs_needs_like_runner(self):
        # 4 is the default number, and naming it is still an error.
        for n in ("4", "6"):
            with self.subTest(n=n):
                self.assert_refused(["--jobs", n], "--jobs", "--like-runner")

    def test_budget_out_of_range_names_the_range(self):
        for value in ("7", "25"):
            with self.subTest(value=value):
                self.assert_refused(["--budget", value], "--budget",
                                    r"\b8\b", r"\b24\b")

    def test_budget_range_on_a_small_host(self):
        for value in ("3", "8"):
            with self.subTest(value=value):
                self.assert_refused(["--budget", value], "--budget", r"\b4\b",
                                    HEW_CI_THREADS="4")

    def test_budget_and_like_runner(self):
        for args in (["--budget", "12", "--like-runner"],
                     ["--like-runner", "--budget", "12"]):
            with self.subTest(args=args):
                self.assert_refused(args, "--budget", "--like-runner")

    def test_fast_was_removed(self):
        self.assert_refused(["--fast"], "--fast", "removed", "--like-runner")

    def test_a_mode_error_wins_over_list(self):
        for args, needle in ((["--jobs", "2"], "--like-runner"),
                             (["--fast"], "removed"),
                             (["--budget", "99"], r"\b24\b"),
                             (["--budget", "12", "--like-runner"], "--budget")):
            for order in ([*args, "--list"], ["--list", *args]):
                with self.subTest(args=order):
                    r = self.assert_refused(order, needle)
                    self.assertNotIn("release-gate", r.out)

    def test_a_mode_error_wins_over_prune(self):
        self.assertExit(self.ci("--job", "rust"), 0)
        before = self.volumes()
        self.assertTrue(before)
        for args in (["--jobs", "2"], ["--fast"], ["--budget", "99"],
                     ["--budget", "12", "--like-runner"]):
            with self.subTest(args=args):
                r = self.ci("--prune", *args)
                self.assertExit(r, 2)
                self.assertEqual(self.volumes(), before)

    def test_help_names_the_modes(self):
        r = self.ci("--help")
        self.assertExit(r, 0)
        for needle in ("--budget", "--like-runner"):
            self.assertIn(needle, r.out)
        self.assertRegex(r.out, "(?i)thread")

    def test_list_has_a_cpus_column_in_both_modes(self):
        # The column shows what the run gives: the manifest's cpus, or 4
        # each under --like-runner.
        self.assertNotEqual(set(CPUS.values()), {4})
        for args in (["--list"], ["--list", "--like-runner"]):
            r = self.ci(*args)
            self.assertExit(r, 0)
            for inst in GATE_LINUX + ADVISORY:
                with self.subTest(args=args, inst=inst):
                    lines = r.lines(inst)
                    self.assertEqual(len(lines), 1, r.dump())
                    cpus = 4 if "--like-runner" in args else CPUS[inst]
                    self.assertRegex(lines[0][len(inst):],
                                     rf"(?<!\S){cpus}(?!\S)")
        self.assertEqual(self.ran(), [])

    def test_an_unknown_job_lists_the_valid_ids(self):
        r = self.ci("--job", "e2e-chromium")
        self.assertExit(r, 2)
        for name in ("e2e-chromium-preview", "e2e-chromium-production"):
            self.assertIn(name, r.err)
        self.assertEqual(self.ran(), [])

    def test_named_rows_and_their_needs_under_each_mode(self):
        for args, cpus in (((), (2, 8)), (("--like-runner",), (4, 4))):
            with self.subTest(args=args):
                self.clear_records()
                r = self.ci(*args, "--job", "e2e-chromium-preview[1]")
                self.assertExit(r, 0)
                self.assertEqual(self.ran(), ["e2e-chromium-preview[1]", "wasm"])
                calls = self.job_calls()
                self.assertEqual((cpus_of(calls["e2e-chromium-preview[1]"]),
                                  cpus_of(calls["wasm"])), cpus)
                self.assertEqual(r.verdict(), "partial run: no land verdict")

    def test_no_advisory_no_mac_and_commit_work_like_runner(self):
        first = self.sha
        self.write("tracked.txt", "later\n")
        self.commit()
        r = self.ci("--like-runner", "--no-advisory", "--no-mac", first)
        self.assertExit(r, 0)
        self.assertStates(r, ADVISORY, "not run (--no-advisory)")
        self.assertStates(r, [MAC], "not run (--no-mac)")
        self.assertEqual({x["head"] for x in self.runs()}, {first})


class OldManifestTest(Stage):
    """A commit before stage S has no cpus column: 4 for every row."""

    def setUp(self):
        super().setUp()
        self.use_rows(ROWS, COLUMNS[:-1])

    def test_it_runs_with_4_cpus_each(self):
        for args in ((), ("--like-runner",)):
            with self.subTest(args=args):
                (self.engine_state / "calls.jsonl").unlink(missing_ok=True)
                self.assertExit(self.ci(*args), 0)
                calls = self.job_calls()
                self.assertEqual(sorted(calls), sorted(GATE_LINUX + ADVISORY))
                self.assertEqual({cpus_of(a) for a in calls.values()}, {4})

    def test_the_budget_counts_4_each(self):
        self.hold("wasm", "rust", "release-gate")
        proc = self.start("--budget", "8")
        self.wait_until(lambda: self.started("wasm", "rust"), "two jobs", proc)
        time.sleep(2)
        self.assertEqual(sorted(self.ran()), ["rust", "wasm"])
        self.release()
        self.assertExit(self.finish(proc), 0)

    def test_list_shows_4(self):
        r = self.ci("--list")
        self.assertExit(r, 0)
        self.assertRegex(r.lines("rust")[0][len("rust"):], r"(?<!\S)4(?!\S)")


class TimeReportTest(Stage):
    """D74."""

    def time_lines(self, r):
        """The image, gate and total lines above the verdict, in seconds."""
        lines = [ln for ln in r.out.splitlines() if ln.strip()]
        self.assertEqual(lines[-1], r.verdict(), "the verdict stays last")
        found = lines[-4:-1]
        for line, word in zip(found, ("image", "gate", "total")):
            self.assertRegex(line, rf"(?i)^\W*{word}\b")
        return [seconds(line) for line in found]

    def test_gate_time_and_total(self):
        self.behave(**{"js-audit": {"sleep": 5}})
        for args in ((), ("--like-runner",)):
            with self.subTest(args=args):
                shutil.rmtree(self.root, ignore_errors=True)
                r = self.ci(*args)
                self.assertExit(r, 0)
                _, gate, total = self.time_lines(r)
                self.assertGreaterEqual(total, 5)
                if args:
                    # Advisory after the gates: the total holds its 5 s more.
                    self.assertGreaterEqual(total - gate, 4)
                else:
                    self.assertGreater(total, gate)
                summary = self.summary()
                ends = {inst: (start + dur, cls) for inst, (cls, _, start, dur, _)
                        in summary.items() if start is not None}
                self.assertAlmostEqual(
                    total, max(e for e, _ in ends.values()), delta=1)
                self.assertAlmostEqual(
                    gate, max(e for e, c in ends.values() if c == "gate"), delta=1)

    def test_the_image_time_is_not_in_the_run_time(self):
        self.faults(pull_delay=8)
        r = self.ci("--job", "rust")
        self.assertExit(r, 0)
        image, gate, total = self.time_lines(r)
        self.assertGreaterEqual(image, 7)
        self.assertLess(total, 8)
        self.assertLess(self.summary()["rust"][2], 4, "offsets count from T0")

    def test_summary_is_rewritten_at_every_start_and_finish(self):
        self.hold("wasm")
        proc = self.start()

        def state():
            if not self.files_named("summary.tsv"):
                return False
            s = self.summary()
            return ("wasm" in s and s["wasm"][2] is not None
                    and s.get("rust", (0, 0, 0, None))[3] is not None)

        self.wait_until(state, "wasm running and rust finished in summary.tsv",
                        proc)
        summary = self.summary()
        for inst in ["web", "tauri"] + E2E:
            self.assertEqual(summary[inst][2:4], (None, None), inst)
        self.assertEqual(summary["rust"][1], "pass")
        self.release()
        self.assertExit(self.finish(proc), 0)
        self.assertIsNotNone(self.summary()["wasm"][3])


class CpusTextTest(Stage):
    """The cpus text expand_manifest accepts is the one check-workflows.py
    accepts: 1 to 64, digits only, no leading zero."""

    def test_bad_cpus_text_is_refused_by_name(self):
        for value in ("0", "65", "08", "064", "-1", "2.5", "four", ""):
            with self.subTest(value=value):
                self.clear_records()
                self.use_rows([row("rust", cpus=value)])
                r = self.ci("--job", "rust")
                self.assertExit(r, 5)
                self.assertIn(f"bad cpus {value!r}", r.err)
                self.assertEqual(self.ran(), [])

    def test_bounds_are_accepted(self):
        for value in ("1", "64"):
            with self.subTest(value=value):
                self.use_rows([row("rust", cpus=value)])
                self.assertExit(self.ci("--list"), 0)


class InterruptSummaryTest(Stage):
    def test_an_interrupt_leaves_nothing_running_in_the_summary(self):
        self.hold("wasm")
        proc = self.start()
        self.wait_until(lambda: self.started("wasm"), "wasm starts", proc)
        os.killpg(proc.pid, signal.SIGINT)
        r = self.finish(proc, timeout=20)
        self.assertIn(r.code, (130, -signal.SIGINT), r.dump())
        summary = self.summary()
        self.assertEqual(summary["wasm"][1], "interrupted")
        self.assertIsNotNone(summary["wasm"][3], "a killed instance has an end")
        for inst, (_, state, _, _, _) in summary.items():
            with self.subTest(inst=inst):
                self.assertNotIn(state, ("running", "waiting"))
        self.assertEqual(summary["web"][1], "not run (interrupted)")


class InstanceLimitTest(Stage):
    """D75. A `sleep` function, loaded into ci-local.sh through BASH_ENV, makes
    every poll of the deadline advance bash's clock by 200 s."""

    def fast_clock(self):
        path = self.tmp / "clock.sh"
        path.write_text('sleep() { SECONDS=$((SECONDS + 200)); command sleep "$@"; }\n')
        return {"BASH_ENV": str(path)}

    def limited(self, inst, r):
        self.assertExit(r, 1)
        self.assertStates(r, [inst], "fail (timeout)")
        line = r.lines(inst)[0]
        return seconds(line.split("fail (timeout)", 1)[1])

    def test_default_limit_is_120_minutes(self):
        self.behave(rust={"sleep": 50})
        took = self.limited("rust", self.ci("--job", "rust", **self.fast_clock()))
        self.assertGreaterEqual(took, 120 * 60)
        self.assertLess(took, 135 * 60)

    def test_the_override_applies_by_default(self):
        self.behave(rust={"sleep": 30})
        r = self.ci("--job", "rust", HEW_CI_LIMIT_SECONDS="3")
        self.assertLess(self.limited("rust", r), 60)

    def test_a_bad_limit_falls_back_to_120_minutes_with_a_warning(self):
        for value in ("0", "12345678", "9223372036854775808", "abc"):
            with self.subTest(value=value):
                r = self.ci("--job", "rust", HEW_CI_LIMIT_SECONDS=value)
                self.assertExit(r, 0)
                self.assertStates(r, ["rust"], "pass")
                self.assertRegex(r.err, r"HEW_CI_LIMIT_SECONDS.*7200", r.dump())

    def test_no_load_source_prints_no_busy_notice_and_no_load_line(self):
        r = self.ci("--job", "rust", HEW_CI_LOADAVG="abc", HEW_CI_THREADS="24")
        self.assertExit(r, 0)
        self.assertNotIn("this machine is busy", r.both, r.dump())
        self.assertFalse([ln for ln in r.out.splitlines() if ln.startswith("load:")],
                         r.dump())
        lines = [ln for ln in r.out.splitlines() if ln.strip()]
        self.assertEqual(lines[-1], r.verdict(), r.dump())

    def test_busy_notice_text_is_exact(self):
        for load, shown in (("20", "20.0"), ("12.5", "12.5")):
            with self.subTest(load=load):
                r = self.ci("--job", "rust", HEW_CI_LOADAVG=load, HEW_CI_THREADS="24")
                self.assertExit(r, 0)
                expected = ("ci-local: this machine is busy (load " + shown +
                            " on 24 threads); instances will run slow and may reach "
                            "the 120-minute limit")
                self.assertIn(expected, r.err.splitlines(), r.dump())

    def test_busy_host_prints_the_notice_after_the_budget_line(self):
        for args in ((), ("--like-runner",)):
            with self.subTest(args=args):
                r = self.ci(*args, "--job", "rust", HEW_CI_LOADAVG="20",
                            HEW_CI_THREADS="24")
                self.assertExit(r, 0)
                notices = [ln for ln in r.err.splitlines() if "this machine is busy" in ln]
                self.assertEqual(len(notices), 1, r.dump())
                notice = notices[0]
                self.assertRegex(notice, r"load 20(\.0)? on 24 threads")
                self.assertRegex(notice, r"\b120-minute limit\b")
                self.assertRegex(r.err, r"(?i)budget")
                self.assertLess(r.err.lower().index("budget"), r.err.index(notice))
                self.assertLess(r.err.index(notice), r.err.index("started rust"))

    def test_half_the_threads_of_load_prints_no_notice(self):
        r = self.ci("--job", "rust", HEW_CI_LOADAVG="12", HEW_CI_THREADS="24")
        self.assertExit(r, 0)
        self.assertNotIn("this machine is busy", r.both, r.dump())

    def test_report_has_the_load_line_above_the_verdict(self):
        r = self.ci(HEW_CI_LOADAVG="20")
        self.assertExit(r, 0)
        load = [ln for ln in r.out.splitlines()
                if re.search(r"load: 20\.0 at the start, 20\.0 at the end", ln)]
        self.assertEqual(len(load), 1, r.dump())
        verdict = r.verdict()
        lines = r.out.splitlines()
        self.assertLess(lines.index(load[0]), lines.index(verdict), r.dump())
        self.assertEqual([ln for ln in lines if ln.strip()][-1], verdict, r.dump())

    def test_like_runner_limit_is_120_minutes(self):
        self.behave(rust={"sleep": 50})
        took = self.limited("rust", self.ci("--like-runner", "--job", "rust",
                                            **self.fast_clock()))
        self.assertGreaterEqual(took, 120 * 60)
        self.assertLess(took, 135 * 60)

    def test_the_override_applies_under_like_runner(self):
        self.behave(rust={"sleep": 30})
        r = self.ci("--like-runner", "--job", "rust", HEW_CI_LIMIT_SECONDS="3")
        self.assertLess(self.limited("rust", r), 60)

    def test_the_mac_leg_keeps_120_minutes(self):
        bin_dir = self.tmp / "bin"
        bin_dir.mkdir()
        ssh = bin_dir / "ssh"
        # The job's connection hangs; the call that stops the job returns.
        ssh.write_text('#!/bin/sh\ncase "$*" in *ci-local-started*) '
                       'echo ci-local-started; exec sleep 50 ;; esac\n')
        ssh.chmod(0o755)
        env = {"PATH": f"{bin_dir}:{self.env['PATH']}", "HEW_CI_MAC": "mac",
               **self.fast_clock()}
        for args in ((), ("--like-runner",)):
            with self.subTest(args=args):
                took = self.limited(MAC, self.ci(
                    *args, "--job", "determinism-platforms", **env))
                self.assertGreaterEqual(took, 120 * 60)
                self.assertLess(took, 135 * 60)

    def test_the_mac_leg_takes_no_budget(self):
        ssh_dir = self.tmp / "bin"
        ssh_dir.mkdir()
        ssh = ssh_dir / "ssh"
        ssh.write_text('#!/bin/sh\ncase "$*" in *ci-local-started*) '
                       'cat >/dev/null; echo ci-local-started; '
                       f'while [ ! -e "{self.records}/release" ]; do sleep 0.1; done; '
                       'echo ci-local-exit:0 ;; esac\n')
        ssh.chmod(0o755)
        self.use_rows([row("determinism-platforms", platforms="macos,windows",
                           options="-", cpus=8),
                       row("rust", cpus=8)])
        proc = self.start("--budget", "8", PATH=f"{ssh_dir}:{self.env['PATH']}",
                          HEW_CI_MAC="mac")
        self.wait_until(lambda: self.started("rust"),
                        "rust, beside the Mac leg", proc)
        self.release()
        r = self.finish(proc)
        self.assertExit(r, 0)
        self.assertStates(r, [MAC, "rust"], "pass")


class UsageTest(Fixture):
    def test_usage_errors(self):
        cases = [
            ["--no-such-flag"],
            ["--like-runner", "--jobs", "0"], ["--like-runner", "--jobs", "7"],
            ["--like-runner", "--jobs", "two"], ["--like-runner", "--jobs"],
            ["--budget"], ["--budget", "twelve"], ["--budget", "0"],
            ["--job"], ["--job", "no-such-job"], ["--job", "e2e-chromium-preview[9]"],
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
