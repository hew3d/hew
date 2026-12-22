#!/usr/bin/env python3
"""Self-test of scripts/ci/e2e-shard.mjs (design D58, D60).

Run: python3 -m unittest discover -s scripts/ci/tests -p 'test_*.py'

The CLI is driven as a subprocess under node. Two shapes:

  node scripts/ci/e2e-shard.mjs --build preview|production --count N \
      --shard K [--durations FILE] -- spec...
      prints the specs of shard K (1-based), one per line.

  node scripts/ci/e2e-shard.mjs --update --build B REPORT.json... \
      [--durations FILE]
      rewrites column B of FILE from Playwright JSON reports.

Durations file: header "spec\\tpreview\\tproduction", spec paths relative to
app/e2e, seconds per build, "-" for no value.
"""

import json
import random
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
CLI = ROOT / "scripts" / "ci" / "e2e-shard.mjs"
DURATIONS = ROOT / "scripts" / "ci" / "e2e-durations.tsv"
JOBS = ROOT / "scripts" / "ci" / "jobs.tsv"
HEADER = "spec\tpreview\tproduction"
FOURTEEN_MINUTES = 14 * 60
BUILDS = {"preview": 1, "production": 2}  # column index in the durations file


def median(values):
    s = sorted(values)
    n = len(s)
    if n % 2:
        return s[n // 2]
    return (s[n // 2 - 1] + s[n // 2]) / 2


def reference_assignment(durations, count):
    """D58, written out plainly: longest first, each to the least-loaded shard."""
    order = sorted(durations, key=lambda p: (-durations[p], p))
    loads = [0.0] * count
    shards = [[] for _ in range(count)]
    for spec in order:
        i = min(range(count), key=lambda k: (loads[k], k))
        shards[i].append(spec)
        loads[i] += durations[spec]
    return shards


def resolve(rows, build, specs):
    """Durations the CLI should use: rows whose spec is in `specs`, median for the rest."""
    col = BUILDS[build]
    wanted = set(specs)
    known = {}
    for row in rows:
        spec, value = row[0], row[col]
        if spec in wanted and value != "-":
            known[spec] = float(value)
    med = median(list(known.values()))
    return {s: known.get(s, med) for s in specs}


class ShardTestCase(unittest.TestCase):
    maxDiff = None

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="e2e-shard-test-"))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)

    def write_durations(self, rows, name="durations.tsv"):
        path = self.tmp / name
        lines = [HEADER] + ["\t".join(r) for r in rows]
        path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        return path

    def run_cli(self, *args, check=True):
        proc = subprocess.run(
            ["node", str(CLI), *args],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            timeout=120,
        )
        if check and proc.returncode != 0:
            self.fail(
                f"e2e-shard.mjs {' '.join(args)} exited {proc.returncode}\n"
                f"stdout: {proc.stdout}\nstderr: {proc.stderr}"
            )
        return proc

    def shard(self, build, count, k, specs, durations=None):
        args = ["--build", build, "--count", str(count), "--shard", str(k)]
        if durations is not None:
            args += ["--durations", str(durations)]
        args += ["--", *specs]
        out = self.run_cli(*args).stdout
        return [line for line in out.splitlines() if line.strip()]

    def all_shards(self, build, count, specs, durations=None):
        return [self.shard(build, count, k, specs, durations) for k in range(1, count + 1)]


class TestCoverage(ShardTestCase):
    def specs_fixture(self):
        rng = random.Random(7)
        specs = [f"group-{i // 5}/spec-{i:02d}.spec.ts" for i in range(30)]
        rows = []
        for i, spec in enumerate(specs):
            if i % 7 == 3:
                continue  # no row: gets the median
            rows.append((spec, str(rng.randint(1, 300)), str(rng.randint(1, 300))))
        rows.append(("ties/a.spec.ts", "10", "10"))  # ties on purpose
        rows.append(("ties/b.spec.ts", "10", "10"))
        specs = specs + ["ties/a.spec.ts", "ties/b.spec.ts"]
        return specs, rows

    def test_counts_one_to_nine_are_disjoint_and_cover_input(self):
        specs, rows = self.specs_fixture()
        durations = self.write_durations(rows)
        for build in BUILDS:
            for count in range(1, 10):
                with self.subTest(build=build, count=count):
                    shards = self.all_shards(build, count, specs, durations)
                    flat = [s for shard in shards for s in shard]
                    self.assertEqual(len(flat), len(set(flat)), "a spec was in two shards")
                    self.assertEqual(sorted(flat), sorted(specs), "specs dropped or invented")

    def test_more_shards_than_specs_leaves_some_empty_and_covers_all(self):
        specs = ["a.spec.ts", "b.spec.ts", "c.spec.ts"]
        durations = self.write_durations([("a.spec.ts", "5", "5")])
        shards = self.all_shards("preview", 9, specs, durations)
        flat = sorted(s for shard in shards for s in shard)
        self.assertEqual(flat, sorted(specs))
        self.assertEqual(sum(1 for shard in shards if not shard), 6)

    def test_stale_rows_never_drop_a_spec(self):
        specs = ["a.spec.ts", "b.spec.ts"]
        rows = [("a.spec.ts", "1", "1"), ("gone.spec.ts", "99", "99"), ("b.spec.ts", "2", "2")]
        durations = self.write_durations(rows)
        for count in range(1, 10):
            with self.subTest(count=count):
                flat = sorted(
                    s for shard in self.all_shards("preview", count, specs, durations) for s in shard
                )
                self.assertEqual(flat, specs)


class TestAssignment(ShardTestCase):
    def test_hand_worked_example_two_shards(self):
        # Sorted: 10, 9, 8, 7, 6, 5. Loads: s1 gets 10, s2 gets 9, s2 gets 8 (17),
        # s1 gets 7 (17), tie at 17 goes to shard 1 for 6 (23), s2 gets 5 (22).
        values = {"a": 10, "b": 9, "c": 8, "d": 7, "e": 6, "f": 5}
        specs = [f"{k}.spec.ts" for k in "abcdef"]
        rows = [(f"{k}.spec.ts", str(v), "1") for k, v in values.items()]
        rows.reverse()  # file order must not matter
        durations = self.write_durations(rows)
        s1, s2 = self.all_shards("preview", 2, specs, durations)
        self.assertEqual(sorted(s1), ["a.spec.ts", "d.spec.ts", "e.spec.ts"])
        self.assertEqual(sorted(s2), ["b.spec.ts", "c.spec.ts", "f.spec.ts"])

    def test_ties_break_by_path_then_lowest_shard(self):
        specs = ["p4.spec.ts", "p2.spec.ts", "p1.spec.ts", "p3.spec.ts"]
        durations = self.write_durations([(s, "5", "5") for s in specs])
        s1, s2 = self.all_shards("preview", 2, specs, durations)
        self.assertEqual(sorted(s1), ["p1.spec.ts", "p3.spec.ts"])
        self.assertEqual(sorted(s2), ["p2.spec.ts", "p4.spec.ts"])
        s1, s2, s3 = self.all_shards("preview", 3, specs, durations)
        self.assertEqual(sorted(s1), ["p1.spec.ts", "p4.spec.ts"])
        self.assertEqual(s2, ["p2.spec.ts"])
        self.assertEqual(s3, ["p3.spec.ts"])

    def test_matches_reference_for_several_counts(self):
        rng = random.Random(42)
        specs = [f"s/{i:03d}.spec.ts" for i in range(40)]
        rows = [(s, str(rng.choice([1, 2, 5, 5, 8, 13, 40, 120])), "3") for s in specs]
        durations_path = self.write_durations(rows)
        expected_durations = resolve(rows, "preview", specs)
        for count in range(1, 10):
            with self.subTest(count=count):
                expected = reference_assignment(expected_durations, count)
                actual = self.all_shards("preview", count, specs, durations_path)
                self.assertEqual([sorted(x) for x in actual], [sorted(x) for x in expected])

    def test_determinism_same_inputs_same_output(self):
        specs = [f"d/{i:02d}.spec.ts" for i in range(12)]
        rows = [(s, str((i * 37) % 11 + 1), "2") for i, s in enumerate(specs)]
        durations = self.write_durations(rows)
        first = self.all_shards("preview", 5, specs, durations)
        second = self.all_shards("preview", 5, specs, durations)
        self.assertEqual(first, second)

    def test_determinism_independent_of_argument_and_row_order(self):
        specs = [f"d/{i:02d}.spec.ts" for i in range(12)]
        rows = [(s, str((i * 37) % 11 + 1), "2") for i, s in enumerate(specs)]
        durations = self.write_durations(rows)
        baseline = [sorted(x) for x in self.all_shards("preview", 4, specs, durations)]
        shuffled_specs = list(reversed(specs))
        self.assertEqual(
            [sorted(x) for x in self.all_shards("preview", 4, shuffled_specs, durations)],
            baseline,
        )
        shuffled_rows = list(reversed(rows))
        other = self.write_durations(shuffled_rows, name="shuffled.tsv")
        self.assertEqual(
            [sorted(x) for x in self.all_shards("preview", 4, specs, other)],
            baseline,
        )

    def test_each_build_reads_its_own_column(self):
        specs = ["x.spec.ts", "y.spec.ts"]
        rows = [("x.spec.ts", "100", "1"), ("y.spec.ts", "1", "100")]
        durations = self.write_durations(rows)
        preview = self.all_shards("preview", 2, specs, durations)
        production = self.all_shards("production", 2, specs, durations)
        self.assertEqual(preview, [["x.spec.ts"], ["y.spec.ts"]])
        self.assertEqual(production, [["y.spec.ts"], ["x.spec.ts"]])


class TestMissingAndExtraRows(ShardTestCase):
    def test_spec_without_row_gets_build_median(self):
        # Preview median over the three known rows is 20. Unknown spec "u" must be
        # assigned as the reference with 20 says, for several counts.
        specs = ["a.spec.ts", "b.spec.ts", "c.spec.ts", "u.spec.ts"]
        rows = [("a.spec.ts", "10", "1"), ("b.spec.ts", "20", "1"), ("c.spec.ts", "60", "1")]
        durations = self.write_durations(rows)
        expected_durations = resolve(rows, "preview", specs)
        self.assertEqual(expected_durations["u.spec.ts"], 20)
        for count in (2, 3):
            with self.subTest(count=count):
                expected = reference_assignment(expected_durations, count)
                actual = self.all_shards("preview", count, specs, durations)
                self.assertEqual([sorted(x) for x in actual], [sorted(x) for x in expected])

    def test_dash_value_counts_as_missing(self):
        specs = ["a.spec.ts", "b.spec.ts", "c.spec.ts", "u.spec.ts"]
        rows = [("a.spec.ts", "10", "1"), ("b.spec.ts", "20", "1"), ("c.spec.ts", "-", "1")]
        durations = self.write_durations(rows)
        expected_durations = resolve(rows, "preview", specs)
        self.assertEqual(expected_durations["c.spec.ts"], 15)
        expected = reference_assignment(expected_durations, 2)
        actual = self.all_shards("preview", 2, specs, durations)
        self.assertEqual([sorted(x) for x in actual], [sorted(x) for x in expected])

    def test_row_without_spec_is_ignored(self):
        specs = ["a.spec.ts", "b.spec.ts", "u.spec.ts"]
        base_rows = [("a.spec.ts", "10", "1"), ("b.spec.ts", "20", "1")]
        without = self.write_durations(base_rows, name="without.tsv")
        # A huge ghost row would move the median of the build if it counted.
        with_ghost = self.write_durations(
            base_rows + [("ghost.spec.ts", "1000000", "1000000")], name="with.tsv"
        )
        for count in range(1, 6):
            with self.subTest(count=count):
                self.assertEqual(
                    self.all_shards("preview", count, specs, with_ghost),
                    self.all_shards("preview", count, specs, without),
                )

    def test_default_durations_file_is_the_checked_in_one(self):
        self.assertTrue(DURATIONS.is_file(), f"missing {DURATIONS}")
        with open(DURATIONS, encoding="utf-8") as f:
            specs = [line.split("\t")[0] for line in f.read().splitlines()[1:] if line.strip()]
        self.assertTrue(specs)
        implicit = self.shard("preview", 3, 2, specs)
        explicit = self.shard("preview", 3, 2, specs, durations=DURATIONS)
        self.assertEqual(implicit, explicit)


class TestUpdate(ShardTestCase):
    def playwright_report(self, file_specs):
        """file_specs: {file: [(title, [attempt durations ms as (status, ms)...]), ...]}"""
        suites = []
        for file, specs in file_specs.items():
            spec_entries = []
            for title, attempts in specs:
                results = [
                    {"status": status, "duration": ms, "retry": i}
                    for i, (status, ms) in enumerate(attempts)
                ]
                spec_entries.append(
                    {
                        "title": title,
                        "file": file,
                        "line": 1,
                        "column": 1,
                        "tests": [{"projectName": "chromium", "results": results}],
                    }
                )
            suites.append({"title": file, "file": file, "specs": spec_entries})
        return {"suites": [{"title": "root", "suites": suites}]}

    def write_report(self, name, data):
        path = self.tmp / name
        path.write_text(json.dumps(data), encoding="utf-8")
        return path

    def read_rows(self, path):
        lines = path.read_text(encoding="utf-8").splitlines()
        self.assertEqual(lines[0], HEADER, "header changed")
        out = {}
        for line in lines[1:]:
            if not line.strip():
                continue
            spec, prev, prod = line.split("\t")
            out[spec] = (prev, prod)
        return out

    def test_update_rewrites_only_the_named_build_column(self):
        durations = self.write_durations(
            [
                ("a.spec.ts", "10", "5"),
                ("b.spec.ts", "-", "-"),
                ("c.spec.ts", "3", "9"),
            ]
        )
        report = self.write_report(
            "preview-1.json",
            self.playwright_report(
                {
                    "a.spec.ts": [
                        ("first", [("passed", 4000)]),
                        ("second", [("failed", 9000), ("passed", 2500)]),
                    ],
                }
            ),
        )
        self.run_cli("--update", "--build", "preview", str(report), "--durations", str(durations))
        rows = self.read_rows(durations)
        # a: 4 s + 2.5 s (the passing attempt of "second", not the failed 9 s).
        self.assertAlmostEqual(float(rows["a.spec.ts"][0]), 6.5, places=2)
        self.assertEqual(rows["a.spec.ts"][1], "5", "production column changed")
        self.assertEqual(rows["b.spec.ts"], ("-", "-"), "row not in the report changed")
        self.assertEqual(rows["c.spec.ts"], ("3", "9"), "row not in the report changed")

    def test_update_sums_nested_suites_and_several_reports(self):
        durations = self.write_durations([("a.spec.ts", "1", "1")])
        first = self.write_report(
            "r1.json", self.playwright_report({"a.spec.ts": [("x", [("passed", 2000)])]})
        )
        second = self.write_report(
            "r2.json",
            {
                "suites": [
                    {
                        "title": "root",
                        "suites": [
                            {
                                "title": "group",
                                "suites": [
                                    {
                                        "title": "inner",
                                        "specs": [
                                            {
                                                "title": "y",
                                                "file": "dir/d.spec.ts",
                                                "tests": [
                                                    {
                                                        "projectName": "chromium",
                                                        "results": [
                                                            {"status": "passed", "duration": 1000, "retry": 0}
                                                        ],
                                                    }
                                                ],
                                            }
                                        ],
                                    }
                                ],
                            }
                        ],
                    }
                ]
            },
        )
        self.run_cli(
            "--update", "--build", "production", str(first), str(second), "--durations", str(durations)
        )
        rows = self.read_rows(durations)
        self.assertEqual(rows["a.spec.ts"][0], "1", "preview column changed")
        self.assertAlmostEqual(float(rows["a.spec.ts"][1]), 2.0, places=2)
        self.assertIn("dir/d.spec.ts", rows, "spec from a nested suite not recorded")
        self.assertAlmostEqual(float(rows["dir/d.spec.ts"][1]), 1.0, places=2)
        self.assertEqual(rows["dir/d.spec.ts"][0], "-")

    def test_update_is_idempotent(self):
        durations = self.write_durations([("a.spec.ts", "1", "1")])
        report = self.write_report(
            "r.json", self.playwright_report({"a.spec.ts": [("x", [("passed", 7000)])]})
        )
        self.run_cli("--update", "--build", "preview", str(report), "--durations", str(durations))
        once = durations.read_text(encoding="utf-8")
        self.run_cli("--update", "--build", "preview", str(report), "--durations", str(durations))
        self.assertEqual(durations.read_text(encoding="utf-8"), once)


class TestFourteenMinuteRule(ShardTestCase):
    """D60: with the checked-in durations and the shard counts of jobs.tsv, the
    heaviest shard's recorded total is at most 14 minutes."""

    def job_count(self, job_id):
        self.assertTrue(JOBS.is_file(), f"missing {JOBS}")
        for line in JOBS.read_text(encoding="utf-8").splitlines():
            cols = line.split("\t")
            if cols and cols[0] == job_id:
                matrix = cols[6]
                for part in matrix.split(";"):
                    key, _, value = part.partition("=")
                    if key == "shard":
                        return len(value.split(","))
                self.fail(f"row {job_id} has no shard values in matrix {matrix!r}")
        self.fail(f"no row {job_id} in {JOBS}")

    def test_heaviest_shard_is_within_fourteen_minutes(self):
        self.assertTrue(DURATIONS.is_file(), f"missing {DURATIONS}")
        lines = DURATIONS.read_text(encoding="utf-8").splitlines()
        self.assertEqual(lines[0], HEADER)
        rows = [line.split("\t") for line in lines[1:] if line.strip()]
        specs = [r[0] for r in rows]
        for build, job in (("preview", "e2e-chromium-preview"), ("production", "e2e-chromium-production")):
            with self.subTest(build=build):
                count = self.job_count(job)
                col = BUILDS[build]
                recorded = {r[0]: (float(r[col]) if r[col] != "-" else 0.0) for r in rows}
                shards = self.all_shards(build, count, specs, DURATIONS)
                self.assertEqual(sorted(s for sh in shards for s in sh), sorted(specs))
                totals = [sum(recorded[s] for s in sh) for sh in shards]
                heaviest = max(totals)
                self.assertLessEqual(
                    heaviest,
                    FOURTEEN_MINUTES,
                    f"{build}: heaviest of {count} shards is {heaviest / 60:.1f} min "
                    f"(totals in minutes: {[round(t / 60, 1) for t in totals]})",
                )


class TestBadDurationCells(ShardTestCase):
    """A cell that is blank, negative or not finite is a malformed line."""

    def assert_rejected(self, rows):
        durations = self.write_durations(rows)
        proc = self.run_cli(
            "--build", "preview", "--count", "2", "--shard", "1",
            "--durations", str(durations), "--", "a.spec.ts", "b.spec.ts",
            check=False,
        )
        self.assertEqual(proc.returncode, 2, proc.stderr)
        self.assertIn("bad line", proc.stderr)

    def test_blank_preview_cell_is_rejected(self):
        self.assert_rejected([("a.spec.ts", "", "5")])

    def test_blank_production_cell_is_rejected(self):
        self.assert_rejected([("a.spec.ts", "5", "")])

    def test_negative_cell_is_rejected(self):
        self.assert_rejected([("b.spec.ts", "-1", "5")])

    def test_infinite_cell_is_rejected(self):
        self.assert_rejected([("b.spec.ts", "Infinity", "5")])

    def test_non_numeric_cell_is_still_rejected(self):
        self.assert_rejected([("b.spec.ts", "abc", "5")])


if __name__ == "__main__":
    unittest.main()
