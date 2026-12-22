#!/usr/bin/env python3
"""Keep the workflow YAML and the job manifest in step (design D10).

Usage: check-workflows.py [--root DIR]
  DIR defaults to the repository that contains this script.

Reads DIR/scripts/ci/jobs.tsv, the four covered workflows under
DIR/.github/workflows/ (ci.yml, audit.yml, desktop-e2e.yml,
regen-visual-goldens.yml) and DIR/scripts/ci/provisioning-allowlist.tsv.

Exit 0 when consistent and silent. Exit 1 with one stderr line per failing
job (manifest id or YAML key). Exit 2 when an input cannot be read or parsed.

Besides the manifest and the steps, it holds every gate job to
timeout-minutes: 45 (D65), and deploy-beta's `if` to the success of every
linux gate row (D66).
"""

import argparse
import os
import re
import sys

try:
    import yaml
except ImportError:  # pragma: no cover - reported as an input problem
    yaml = None

COLUMNS = (
    "id", "workflow", "yaml_job", "class", "platforms", "needs", "matrix",
    "reads", "writes", "options", "checkout", "cpus",
)
COVERED = ("ci.yml", "audit.yml", "desktop-e2e.yml", "regen-visual-goldens.yml")
EXEMPT = ("image", "land", "deploy-beta")
CLASSES = ("gate", "advisory", "manual")
PLATFORM_RUNNERS = {"macos": "macos-latest", "windows": "windows-latest"}
DEFAULT_ROOT = os.path.dirname(os.path.dirname(os.path.dirname(
    os.path.abspath(__file__))))


class InputError(Exception):
    pass


class Row:
    def __init__(self, fields):
        for name, value in zip(COLUMNS, fields):
            setattr(self, "cls" if name == "class" else name, value)
        self.needs = [] if self.needs == "-" else [
            n.strip() for n in self.needs.split(",") if n.strip()]
        self.matrix = parse_matrix(self, self.matrix)
        if self.platforms == "linux":
            self.runners = {}
        else:
            names = self.platforms.split(",")
            bad = [p for p in names if p not in PLATFORM_RUNNERS]
            if bad:
                raise InputError("row %s: unknown platform %s"
                                 % (self.id, ",".join(bad)))
            self.runners = {PLATFORM_RUNNERS[p] for p in names}


def parse_matrix(row, spec):
    if spec == "-":
        return []
    keys = []
    for part in spec.split(";"):
        key, sep, values = part.partition("=")
        items = values.split(",") if sep else []
        if not key or not items or "" in items:
            raise InputError("row %s: bad matrix %r" % (row.id, spec))
        keys.append((key, items))
    return keys


def load_manifest(root):
    path = os.path.join(root, "scripts", "ci", "jobs.tsv")
    try:
        with open(path, encoding="utf-8") as f:
            lines = [ln.rstrip("\r\n") for ln in f]
    except OSError as e:
        raise InputError("cannot read %s: %s" % (path, e))
    if not lines or lines[0].split("\t") != list(COLUMNS):
        raise InputError("%s: header must be %s" % (path, "\\t".join(COLUMNS)))
    rows = []
    for ln in lines[1:]:
        if not ln.strip():
            continue
        fields = ln.split("\t")
        if len(fields) != len(COLUMNS):
            raise InputError("%s: row %r has %d columns"
                             % (path, fields[0], len(fields)))
        rows.append(Row(fields))
    ids = [r.id for r in rows]
    for r in rows:
        if ids.count(r.id) > 1:
            raise InputError("duplicate row id %s" % r.id)
        if r.workflow not in COVERED:
            raise InputError("row %s: workflow %s is not covered"
                             % (r.id, r.workflow))
        if r.cls not in CLASSES:
            raise InputError("row %s: unknown class %s" % (r.id, r.cls))
        # The same rule as ci-local.sh expand_manifest: no leading zero.
        if not (re.fullmatch("[1-9][0-9]?", r.cpus) and int(r.cpus) <= 64):
            raise InputError("row %s: cpus %r is not an integer from 1 to 64"
                             " without a leading zero"
                             % (r.id, r.cpus))
    return rows


def load_allowlist(root):
    path = os.path.join(root, "scripts", "ci", "provisioning-allowlist.tsv")
    try:
        with open(path, encoding="utf-8") as f:
            lines = [ln.rstrip("\r\n") for ln in f]
    except OSError as e:
        raise InputError("cannot read %s: %s" % (path, e))
    if not lines or lines[0].split("\t") != ["job", "step"]:
        raise InputError("%s: header must be job<TAB>step" % path)
    allow = {}
    for ln in lines[1:]:
        if not ln.strip():
            continue
        parts = ln.split("\t")
        if len(parts) != 2:
            raise InputError("%s: bad line %r" % (path, ln))
        allow.setdefault(parts[0], set()).add(parts[1])
    return allow


def load_workflows(root):
    docs = {}
    for name in COVERED:
        path = os.path.join(root, ".github", "workflows", name)
        try:
            with open(path, encoding="utf-8") as f:
                doc = yaml.safe_load(f)
        except OSError as e:
            raise InputError("cannot read %s: %s" % (path, e))
        except yaml.YAMLError as e:
            raise InputError("%s is not valid YAML: %s" % (path, e))
        if not isinstance(doc, dict) or not isinstance(doc.get("jobs"), dict):
            raise InputError("%s has no jobs mapping" % path)
        docs[name] = doc
    return docs


def yaml_needs(job):
    needs = job.get("needs")
    if needs is None:
        return set()
    if isinstance(needs, str):
        return {needs}
    if isinstance(needs, list):
        return {str(n) for n in needs}
    return {"<unparsed needs>"}


def expected_call(row):
    command = "bash scripts/ci/jobs/%s.sh" % row.id
    for key, _ in row.matrix:
        command += " ${{ matrix.%s }}" % key
    return command


def check(root):
    if yaml is None:
        raise InputError("PyYAML is required (python3-yaml)")
    rows = load_manifest(root)
    allow = load_allowlist(root)
    workflows = load_workflows(root)
    docs = {name: doc["jobs"] for name, doc in workflows.items()}
    by_id = {r.id: r for r in rows}
    problems = {}

    def add(name, message):
        problems.setdefault(name, []).append(message)

    for wf in COVERED:
        for key in ("env", "defaults"):
            if key in workflows[wf]:
                add(wf, "workflow sets %s" % key)
        jobs = docs[wf]
        wf_rows = [r for r in rows if r.workflow == wf]
        row_yaml = {r.yaml_job: r for r in wf_rows}
        if len(row_yaml) != len(wf_rows):
            raise InputError("%s: two rows name the same yaml_job" % wf)
        for key in jobs:
            if key not in EXEMPT and key not in row_yaml:
                add(key, "job in %s has no row in jobs.tsv" % wf)
        for r in wf_rows:
            if r.yaml_job not in jobs:
                add(r.id, "row names job %r, not found in %s"
                    % (r.yaml_job, wf))

    for r in rows:
        jobs = docs[r.workflow]
        if r.yaml_job not in jobs:
            continue
        job = jobs[r.yaml_job]
        if not isinstance(job, dict):
            add(r.id, "job is not a mapping")
            continue
        check_needs(r, job, by_id, add)
        check_matrix(r, job, add)
        check_env_and_container(r, job, add)
        check_conditions(r, job, add)
        check_runner(r, job, add)
        check_checkout(r, job, add)
        check_steps(r, job, allow.get(r.id, set()), add)

    for name in sorted(set(allow) - {r.id for r in rows}):
        add(name, "allowlist names a job with no row")

    gate = {r.id for r in rows if r.cls == "gate"}
    # The cross-platform gate rows reach deploy-beta through land.
    gate_linux = {r.id for r in rows
                  if r.cls == "gate" and r.platforms == "linux"}
    ci = docs["ci.yml"]
    for job_key, expected in (("land", gate),
                              ("deploy-beta", gate_linux | {"land"})):
        if job_key not in ci or not isinstance(ci[job_key], dict):
            add(job_key, "job missing from ci.yml")
            continue
        found = yaml_needs(ci[job_key]) - {"image"}
        if found != expected:
            add(job_key, "needs %s, expected the gate rows%s: %s"
                % (sorted(found), " plus land" if job_key != "land" else "",
                   sorted(expected)))
    # D66: deploy-beta's `if` names the success of every linux gate row. The
    # needs list alone does not stop a new row from being needed and not
    # required to pass.
    if "deploy-beta" in ci and isinstance(ci["deploy-beta"], dict):
        condition = " ".join(str(ci["deploy-beta"].get("if", "")).split())
        for r in rows:
            if r.cls == "gate" and r.platforms == "linux":
                needle = "needs.%s.result == 'success'" % r.yaml_job
                if needle not in condition:
                    add("deploy-beta", "if does not name %s (row %s)"
                        % (needle, r.id))
    return problems


def check_needs(r, job, by_id, add):
    for need in r.needs:
        if need != "image" and need not in by_id:
            add(r.id, "row needs unknown job %s" % need)
    expected = {n for n in r.needs
                if n != "image" and n in by_id
                and by_id[n].workflow == r.workflow}
    found = yaml_needs(job) - {"image"}
    if found != expected:
        add(r.id, "needs %s in YAML, jobs.tsv says %s"
            % (sorted(found), sorted(expected)))


def check_matrix(r, job, add):
    expected = {k: set(v) for k, v in r.matrix}
    if r.runners:
        expected["os"] = set(r.runners)
    strategy = job.get("strategy") or {}
    if not isinstance(strategy, dict):
        add(r.id, "strategy is not a mapping")
        return
    matrix = strategy.get("matrix") or {}
    if not isinstance(matrix, dict):
        add(r.id, "strategy.matrix is not a list form mapping")
        return
    found = {}
    for key, values in matrix.items():
        if not isinstance(values, list):
            add(r.id, "matrix %s is not a list" % key)
            return
        found[str(key)] = {str(v) for v in values}
    if found != expected:
        add(r.id, "matrix in YAML is %s, jobs.tsv says %s"
            % (_show(found), _show(expected)))


def _show(mapping):
    return ";".join("%s=%s" % (k, ",".join(sorted(v)))
                    for k, v in sorted(mapping.items())) or "-"


def check_conditions(r, job, add):
    if r.cls == "gate":
        if "continue-on-error" in job:
            add(r.id, "gate job sets continue-on-error")
        # A cross-platform row may limit the events it runs on.
        if "if" in job and r.platforms == "linux":
            add(r.id, "gate job sets if")
        # D65: a hung gate job fails in 45 minutes, not the platform default.
        if job.get("timeout-minutes") != 45:
            add(r.id, "gate job timeout-minutes is %r, expected 45"
                % job.get("timeout-minutes"))
    if "defaults" in job:
        defaults = job["defaults"]
        run = defaults.get("run") if isinstance(defaults, dict) else None
        if not (isinstance(run, dict) and set(defaults) == {"run"}
                and set(run) <= {"shell"}):
            add(r.id, "job defaults may only set run.shell")


def check_runner(r, job, add):
    # Other platforms are held to the os matrix by check_matrix.
    if r.platforms == "linux":
        runner = job.get("runs-on")
        if not (isinstance(runner, str) and runner.startswith("ubuntu")):
            add(r.id, "runs-on %r, jobs.tsv says linux" % runner)


def check_checkout(r, job, add):
    tags = full = False
    for step in job.get("steps") or []:
        if not (isinstance(step, dict)
                and str(step.get("uses", "")).startswith("actions/checkout@")):
            continue
        options = step.get("with") or {}
        tags = tags or str(options.get("fetch-tags", "")).lower() == "true"
        full = full or str(options.get("fetch-depth", "")) == "0"
    if r.checkout == "tags":
        if not tags:
            add(r.id, "checkout does not set fetch-tags, jobs.tsv says tags")
    elif tags or full:
        add(r.id, "checkout fetches tags or full history, jobs.tsv does not"
            " say tags")


def check_env_and_container(r, job, add):
    if "env" in job:
        add(r.id, "job sets env")
    for step in job.get("steps") or []:
        if isinstance(step, dict) and "env" in step:
            add(r.id, "step %r sets env" % step.get("name"))
    if "container" in job:
        container = job["container"]
        options = "-"
        if isinstance(container, dict) and "options" in container:
            options = str(container["options"])
        if " ".join(options.split()) != " ".join(r.options.split()):
            add(r.id, "container options %r, jobs.tsv says %r"
                % (options, r.options))


def check_steps(r, job, allowed, add):
    steps = job.get("steps")
    if not isinstance(steps, list):
        add(r.id, "no steps list")
        return
    call = expected_call(r)
    calls = 0
    for step in steps:
        if not isinstance(step, dict) or "run" not in step:
            continue
        name = step.get("name")
        run = step["run"]
        if isinstance(run, str) and run.strip() == call:
            calls += 1
            for key in ("if", "continue-on-error"):
                if key in step:
                    add(r.id, "script step sets %s" % key)
        elif name is not None and name in allowed:
            continue
        else:
            add(r.id, "run step %r is neither %r nor allowlisted"
                % (name, call))
    if calls != 1:
        add(r.id, "%d steps call its script, expected one: %r"
            % (calls, call))
    names = [s.get("name") for s in steps if isinstance(s, dict)]
    for name in sorted(allowed):
        if name not in names:
            add(r.id, "allowlisted step %r is absent" % name)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--root", default=DEFAULT_ROOT)
    args = parser.parse_args(argv)
    try:
        problems = check(args.root)
    except InputError as e:
        print("check-workflows: %s" % e, file=sys.stderr)
        return 2
    for name, messages in problems.items():
        print("check-workflows: %s: %s" % (name, "; ".join(messages)),
              file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
