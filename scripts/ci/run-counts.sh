#!/usr/bin/env bash
# Print what a ci-local run actually checked, as TSV: check, metric, value.
# Two runs of one commit must print the same lines, however the jobs were
# split into instances, so this is the proof that a change to the pipeline
# drops no test: run it on both and diff.
#
# Usage: scripts/ci/run-counts.sh <run dir>
#
# <run dir> holds logs/<instance>.log and inst/<instance>/out/
# e2e-report.json, as scripts/ci-local.sh leaves them (a copy of just those
# files works too). Rows are summed over every instance of a check, so the
# instance ids do not appear. A check with no log in the run prints nothing;
# a log whose expected line is absent prints MISSING.
#
# Playwright: "listed" is every test in the JSON reports, "run" is all but
# the skipped ones (failed and retried tests included). The "excl-wall" rows
# leave out preview-wall.spec.ts, which the e2e-wall rows cover, so a run
# that shards it with the rest compares with one that does not.
#
# Left out: the advisory audits (cargo-deny, js-audit, worker-audit), whose
# findings follow the advisory database of the day rather than the commit;
# and the unit tests under scripts/ci/tests.
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: scripts/ci/run-counts.sh <run dir>" >&2; exit 2; }
[ -d "$1/logs" ] || { echo "run-counts: no logs directory in $1" >&2; exit 2; }

exec python3 -I - "$1" <<'PY'
import collections, glob, json, os, re, sys

run = sys.argv[1]
ANSI = re.compile(r"\x1b\[[0-9;]*m")
MISSING = "MISSING"

logs = {}
for path in sorted(glob.glob(os.path.join(glob.escape(run), "logs", "*.log"))):
    with open(path, encoding="utf-8", errors="replace") as f:
        logs[os.path.basename(path)[:-4]] = [ANSI.sub("", l.rstrip("\r\n")) for l in f]


def instances(pattern):
    return [name for name in logs if re.match(pattern, name)]


def row(check, metric, value):
    print(f"{check}\t{metric}\t{value}")


def first(lines, pattern):
    for line in lines:
        m = re.search(pattern, line)
        if m:
            return m
    return None


def number(lines, check, metric, pattern, group=1):
    m = first(lines, pattern)
    row(check, metric, m.group(group) if m else MISSING)


def sections(lines, header=r"^=== (.*?) ===$"):
    """(title, lines) for each "=== title ===" block."""
    out = [("", [])]
    for line in lines:
        m = re.match(header, line)
        if m:
            out.append((m.group(1), []))
        else:
            out[-1][1].append(line)
    return out


def cargo(lines):
    total = collections.Counter()
    for line in lines:
        if line.startswith("test result:"):
            total["binaries"] += 1
            for count, what in re.findall(r"(\d+) (passed|failed|ignored)", line):
                total[what] += int(count)
    return total


def cargo_rows(check, lines):
    total = cargo(lines)
    for metric in ("binaries", "passed", "ignored"):
        row(check, metric, total[metric] if total["binaries"] else MISSING)


# Rust: one instance, or one per part.
names = instances(r"rust($|[_\[])")
if names:
    lines = [l for n in names for l in logs[n]]
    cargo_rows("rust", lines)
    # The packaging suite only: the next "Ran N tests" after its header.
    ran = None
    for n in names:
        for title, body in sections(logs[n]):
            if title.startswith("Flatpak packaging"):
                ran = first(body, r"^Ran (\d+) tests? in")
    if ran or any(re.match(r"rust($|_workspace|\[workspace)", n) for n in names):
        row("packaging-tests", "ran", ran.group(1) if ran else MISSING)

# Playwright chromium and wall, from the JSON reports.
def report_tests(name):
    path = os.path.join(run, "inst", name, "out", "e2e-report.json")
    try:
        with open(path, encoding="utf-8") as f:
            report = json.load(f)
    except (OSError, ValueError) as e:
        print(f"run-counts: {name}: no readable report: {e}", file=sys.stderr)
        return None
    tests = []

    def walk(suite):
        for spec in suite.get("specs", []):
            for test in spec["tests"]:
                tests.append((spec["file"], test["status"]))
        for child in suite.get("suites", []):
            walk(child)

    for suite in report["suites"]:
        walk(suite)
    return tests


def playwright_rows(check, tests):
    skipped = sum(1 for _, status in tests if status == "skipped")
    row(check, "listed", len(tests))
    row(check, "run", len(tests) - skipped)
    row(check, "skipped", skipped)


for family in ("e2e-chromium", "e2e-wall"):
    for build in ("preview", "production"):
        names = instances(rf"{family}[-_\[]{build}($|[_\[\]])")
        if not names:
            continue
        reports = [report_tests(n) for n in names]
        check = f"{family}[{build}]"
        if any(r is None for r in reports):
            row(check, "listed", MISSING)
            continue
        tests = [t for r in reports for t in r]
        playwright_rows(check, tests)
        if family == "e2e-chromium":
            playwright_rows(f"{family}-excl-wall[{build}]",
                            [t for t in tests if os.path.basename(t[0]) != "preview-wall.spec.ts"])

for n in instances(r"e2e-visual($|[_\[])"):
    number(logs[n], "e2e-visual", "listed", r"^Running (\d+) tests? using")
    number(logs[n], "e2e-visual", "passed", r"^\s+(\d+) passed \(")

# Vitest (in the web log) per build, then the web lane's other counts.
for n in instances(r"web($|[_\[])"):
    lines = logs[n]
    build = None
    seen = {}
    for line in lines:
        m = re.match(r"^=== HEW_PREVIEW=\d vitest run \((\w+)\) ===", line)
        if m:
            build = m.group(1)
            seen[build] = {}
        elif line.startswith("==="):
            build = None
        elif build:
            m = re.match(r"^\s*(Test Files|Tests)\s+(\d.*)$", line)
            if m:
                seen[build][m.group(1)] = dict(
                    (what, count) for count, what in
                    re.findall(r"(\d+) (passed|failed|skipped|todo)", m.group(2)))
    for build in ("preview", "production"):
        got = seen.get(build, {})
        check = f"vitest[{build}]"
        row(check, "files", got.get("Test Files", {}).get("passed", MISSING))
        row(check, "passed", got.get("Tests", {}).get("passed", MISSING))
        row(check, "skipped", got.get("Tests", {}).get("skipped", "0" if "Tests" in got else MISSING))
    number(lines, "web-lint", "files", r" on (\d+) files with \d+ rules")
    number(lines, "web-lint", "rules", r" on \d+ files with (\d+) rules")
    for line in lines:
        m = re.match(r"^i18n-check: (\S+) (\d+) of (\d+) messages translated", line)
        if m:
            row(f"i18n[{m.group(1)}]", "translated", m.group(2))
            row(f"i18n[{m.group(1)}]", "messages", m.group(3))
    number(lines, "site-check", "files", r"^Result \((\d+) files?\)")
    number(lines, "site-build", "pages", r"(\d+) page\(s\) built")
    number(lines, "production-artifacts", "markers", r"markers: (\d+) names found")
    number(lines, "production-artifacts", "source-files", r"names found in (\d+) source files")
    number(lines, "production-artifacts", "bundle-files", r"bundle: (\d+) files")
    number(lines, "production-artifacts", "viewer-files", r"viewer: (\d+) files")
    number(lines, "production-artifacts", "plugin-exports", r"exports: (\d+) plugin names")
    number(lines, "production-artifacts", "gated-exports", r"plugin names, (\d+) gated names")
    number(lines, "production-artifacts", "probe-builds", r"probe-build: (\d+) builds")
    number(lines, "production-artifacts", "probe-artifacts", r"probe: (\d+) artifacts")

# Tauri host crate: cargo test once per build.
for n in instances(r"tauri($|[_\[])"):
    builds = {"production": [], "preview": []}
    for title, body in sections(logs[n]):
        m = re.search(r"cargo test \(tauri shell, (\w+)\)", title)
        if m:
            builds[m.group(1)] += body
    for build, body in builds.items():
        cargo_rows(f"tauri[{build}]", body)

for n in instances(r"desktop-e2e($|[_\[])"):
    # Three WebdriverIO runs in one log: the specs, the plugin probe, then the
    # production smoke set.
    lines, start = logs[n], 0
    ends = [i for i, l in enumerate(lines) if l.startswith("Spec Files:")]
    for index, check in enumerate(("desktop-e2e", "desktop-e2e-probe", "desktop-e2e-production")):
        if index >= len(ends):
            row(check, "spec-files-passed", MISSING)
            continue
        block = lines[start:ends[index] + 1]
        start = ends[index] + 1
        number(block, check, "spec-files-passed", r"^Spec Files:\s+(\d+) passed")
        passing = [int(m.group(1)) for m in
                   (re.search(r"\] (\d+) passing \(", l) for l in block) if m]
        row(check, "passed", sum(passing) if passing else MISSING)

for n in instances(r"relay-contract($|[_\[])"):
    for title, body in sections(logs[n]):
        if first(body, r"^ℹ tests "):
            for metric in ("tests", "pass", "skipped"):
                number(body, f"relay-contract: {title}", metric, rf"^ℹ {metric} (\d+)")

for n in instances(r"bug-intake-tests($|[_\[])"):
    for metric in ("tests", "pass", "skipped"):
        number(logs[n], "bug-intake-tests", metric, rf"^ℹ {metric} (\d+)")

for n in instances(r"release-gate($|[_\[])"):
    cargo_rows("release-gate", logs[n])
    number(logs[n], "release-gate", "files", r"^release-gate: (\d+) files, containers")
    number(logs[n], "release-gate", "byte-compared", r"byte-compare of carried data ran on (\d+) files")
    number(logs[n], "release-gate", "carry-files", r"carry stream, (\d+) files")

for n in instances(r"replay($|[_\[])"):
    flavor, passed = None, collections.Counter()
    for line in logs[n]:
        m = re.match(r"^wasm-flavors: \S+ is the (\w+) module", line)
        if m:
            flavor = m.group(1)
        elif line.startswith("PASS "):
            passed[flavor] += 1
    for flavor in ("production", "preview"):
        check = f"replay[{flavor}]"
        row(check, "passed", passed[flavor] or MISSING)
        table = rf"^determinism \(wasm, {flavor}\): (\d+) rows, (\d+) differ.*, (\d+) unavailable"
        for group, metric in enumerate(("determinism-rows", "differ", "unavailable"), 1):
            number(logs[n], check, metric, table, group)

for n in instances(r"determinism-platforms($|[_\[])"):
    platform = n.rsplit("_", 1)[-1].rstrip("]")
    cargo_rows(f"determinism-platforms[{platform}]", logs[n])

for family in ("wasm", "wasm-release"):
    for n in instances(rf"{family}($|[_\[])"):
        built = sum(1 for l in logs[n] if l.startswith("wasm-flavors: built "))
        row(family, "builds", built or MISSING)
PY
