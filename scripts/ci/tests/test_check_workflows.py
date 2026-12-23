"""Specs for scripts/ci/check-workflows.py (design decisions D9 and D10).

Run: python3 -m unittest discover -s scripts/ci/tests

Interface under test
  check-workflows.py [--root DIR]
      DIR defaults to the repository that contains the script.
  Reads DIR/scripts/ci/jobs.tsv, the workflows under DIR/.github/workflows/
  that it names, and DIR/scripts/ci/provisioning-allowlist.tsv (tab
  separated, header `job<TAB>step`; job is a manifest id, step is the
  step's `name`).
  Exit 0 when consistent. Exit 1 with one stderr line per failure, each
  naming the job (manifest id or YAML job key). Other problems, such as an
  unreadable file, also exit non-zero.

  Manifest columns, with a header row, in this order:
      id workflow yaml_job class platforms needs matrix reads writes
      options checkout cpus
  `cpus` is an integer from 1 to 64 (D68).
  The `workflow` column holds the file name, for example `ci.yml`.

  The only accepted `run:` form, ignoring surrounding whitespace, is
      bash scripts/ci/jobs/<id>.sh
  followed by `${{ matrix.<key> }}` for each key of the `matrix` column, in
  column order, separated by single spaces.

  `matrix` is compared with the list form `strategy.matrix.<key>`; a matrix
  made only of `include:` is a mismatch. The `os` matrix of
  determinism-platforms is described by `platforms` (`macos,windows`), with
  `matrix` `-` and no script arguments.

  Jobs `image`, `land` and `deploy-beta` need no row, their steps are not
  checked, and `image` is ignored in every `needs` comparison.

  A `needs` entry of a row that names a job in another workflow cannot be
  written in YAML (`needs` does not cross workflows), so it is not compared.
"""

import copy
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

import yaml

CHECKER = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
    "check-workflows.py",
)

COLUMNS = (
    "id", "workflow", "yaml_job", "class", "platforms", "needs", "matrix",
    "reads", "writes", "options", "checkout", "cpus",
)

USER = "--user 1001"
CHROMIUM = "--shm-size=2g --user 1001"


def row(job_id, workflow="ci.yml", yaml_job=None, cls="gate",
        platforms="linux", needs="-", matrix="-", reads="-", writes="-",
        options=USER, checkout="-", cpus="1"):
    return dict(zip(COLUMNS, (
        job_id, workflow, yaml_job or job_id, cls, platforms, needs, matrix,
        reads, writes, options, checkout, cpus)))


# D81: one gate job writes the future-proof fixtures; the chromium rows read them.
FUTURE_PATH = "app/e2e/.generated/future-fixtures"
FUTURE_WRITES = "future-fixtures:" + FUTURE_PATH


def base_rows():
    flavors = "wasm-flavors:target/wasm-flavors"
    return [
        row("wasm", writes=flavors),
        row("future-fixtures", writes=FUTURE_WRITES),
        row("rust", matrix=RUST_PARTS_SPEC),
        row("release-gate", checkout="tags"),
        row("determinism-platforms", platforms="macos,windows", options="-"),
        row("web", needs="wasm", reads=flavors, writes="web-dist:app/dist"),
        row("tauri", needs="wasm", reads=flavors),
        row("e2e-chromium", needs="wasm,future-fixtures",
            matrix="build=preview,production;shard=1,2,3,4",
            reads=flavors + "," + FUTURE_WRITES, options=CHROMIUM),
        row("cargo-deny", "audit.yml", cls="advisory",
            matrix="name=workspace,tauri-shell"),
        row("js-audit", "audit.yml", cls="advisory"),
        row("desktop-e2e", "desktop-e2e.yml", cls="advisory", options="-"),
        row("regen-visual-goldens", "regen-visual-goldens.yml",
            yaml_job="regen", cls="manual", needs="wasm",
            writes="visual-goldens:app/e2e/visual"),
    ]


# D51: the `rust` row is one matrix row, one job per part.
RUST_PARTS = ["workspace", "skp", "kernel", "preview", "plugin-host"]
RUST_PARTS_SPEC = "part=" + ",".join(RUST_PARTS)


def rust_job():
    rust = job("rust", "part")
    rust["strategy"] = {"fail-fast": False,
                        "matrix": {"part": list(RUST_PARTS)}}
    return rust


GATE = ["wasm", "rust", "release-gate", "determinism-platforms", "web",
        "tauri", "e2e-chromium", "future-fixtures"]
# The cross-platform row reaches deploy-beta through land.
LINUX_GATE = [j for j in GATE if j != "determinism-platforms"]


def deploy_clauses(skip=None):
    """deploy-beta's `if` clauses; `skip` drops one linux gate row (D66)."""
    clauses = ["!cancelled()", "github.event_name == 'push'"]
    clauses += ["needs.%s.result == 'success'" % j
                for j in LINUX_GATE if j != skip]
    clauses.append("needs.land.result == 'success'")
    return clauses


def checkout_step():
    return {"name": "Checkout",
            "uses": "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1"}


def script(job_id, *keys, name="Run job"):
    command = "bash scripts/ci/jobs/%s.sh" % job_id
    for key in keys:
        command += " ${{ matrix.%s }}" % key
    return {"name": name, "run": command}


def job(job_id, *keys, **extra):
    out = {"runs-on": "ubuntu-latest",
           "steps": [checkout_step(), script(job_id, *keys)]}
    out.update(extra)
    return out


def image_job():
    return {"uses": "./.github/workflows/ci-image.yml"}


def base_workflows():
    determinism = job("determinism-platforms")
    determinism.update({
        "if": "github.event_name == 'push'",
        "strategy": {"fail-fast": False,
                     "matrix": {"os": ["macos-latest", "windows-latest"]}},
        "runs-on": "${{ matrix.os }}",
        "defaults": {"run": {"shell": "bash"}},
    })

    e2e = job("e2e-chromium", "build", "shard",
              needs=["image", "wasm", "future-fixtures"])
    e2e["strategy"] = {"fail-fast": False,
                       "matrix": {"build": ["preview", "production"],
                                  "shard": [1, 2, 3, 4]}}
    e2e["container"] = {"image": "${{ needs.image.outputs.ref }}",
                        "options": CHROMIUM}
    e2e["steps"].append({
        "name": "Upload Playwright report on failure",
        "if": "failure()",
        "uses": "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9",
        "with": {"name": "report-${{ matrix.shard }}", "path": "app/report"},
    })

    web = job("web", needs="wasm")
    web["steps"].insert(1, {"name": "Set up JS toolchain",
                            "uses": "./.github/actions/setup-js"})

    tauri = job("tauri", needs="wasm")
    tauri["steps"].insert(1, {
        "name": "System libs (Tauri)",
        "run": "sudo apt-get update\nsudo apt-get install -y pkg-config\n",
    })

    land = {
        "needs": ["image"] + GATE,
        "runs-on": "ubuntu-latest",
        "steps": [{
            "name": "Fast-forward main to this run's commit",
            "env": {"GH_TOKEN": "${{ secrets.GITHUB_TOKEN }}"},
            "run": "set -u\necho landing\n",
        }],
    }
    deploy = {
        "needs": ["image"] + LINUX_GATE + ["land"],
        "if": " && ".join(deploy_clauses()),
        "runs-on": "ubuntu-latest",
        "env": {"CI": "1"},
        "steps": [checkout_step(), {
            "name": "Deploy",
            "env": {"TOKEN": "${{ secrets.CF }}"},
            "run": "pnpm build\npnpm deploy\n",
        }],
    }

    cargo_deny = job("cargo-deny", "name", needs="image")
    cargo_deny["strategy"] = {
        "fail-fast": False,
        "matrix": {"name": ["workspace", "tauri-shell"]}}

    desktop = job("desktop-e2e")
    desktop["steps"].insert(1, {"name": "Install WebKitWebDriver",
                                "run": "sudo apt-get install -y x\n"})

    regen = job("regen-visual-goldens", needs="image")

    return {
        "ci.yml": {"name": "CI", "on": {"push": None}, "jobs": {
            "image": image_job(),
            "wasm": job("wasm", needs="image"),
            "future-fixtures": job("future-fixtures", needs="image"),
            "rust": rust_job(),
            "release-gate": job("release-gate"),
            "determinism-platforms": determinism,
            "web": web,
            "tauri": tauri,
            "e2e-chromium": e2e,
            "land": land,
            "deploy-beta": deploy,
        }},
        "audit.yml": {"name": "Audit", "on": {"push": None}, "jobs": {
            "image": image_job(),
            "cargo-deny": cargo_deny,
            "js-audit": job("js-audit", needs=["image"]),
        }},
        "desktop-e2e.yml": {"name": "Desktop E2E", "on": {"push": None},
                            "jobs": {"desktop-e2e": desktop}},
        "regen-visual-goldens.yml": {
            "name": "Regen Visual Goldens",
            "on": {"workflow_dispatch": None},
            "jobs": {"image": image_job(), "regen": regen}},
    }


def base_allowlist():
    return [
        ("tauri", "System libs (Tauri)"),
        ("desktop-e2e", "Install WebKitWebDriver"),
    ]


class Fixture:
    """A consistent tree, mutated by a test before check() writes it."""

    def __init__(self):
        self.rows = base_rows()
        self.workflows = base_workflows()
        self.allowlist = base_allowlist()
        for r in self.rows:  # D65: every gate job has a 45-minute bound
            if r["class"] == "gate":
                self.job(r["yaml_job"], r["workflow"])["timeout-minutes"] = 45

    def row(self, job_id):
        return next(r for r in self.rows if r["id"] == job_id)

    def job(self, key, workflow="ci.yml"):
        return self.workflows[workflow]["jobs"][key]

    def script_step(self, key, workflow="ci.yml"):
        return next(s for s in self.job(key, workflow)["steps"]
                    if s.get("name") == "Run job")

    def write(self, root):
        ci = os.path.join(root, "scripts", "ci")
        flows = os.path.join(root, ".github", "workflows")
        os.makedirs(ci, exist_ok=True)
        os.makedirs(flows, exist_ok=True)
        with open(os.path.join(ci, "jobs.tsv"), "w") as f:
            f.write("\t".join(COLUMNS) + "\n")
            for r in self.rows:
                f.write("\t".join(r[c] for c in COLUMNS) + "\n")
        with open(os.path.join(ci, "provisioning-allowlist.tsv"), "w") as f:
            f.write("job\tstep\n")
            for entry in self.allowlist:
                f.write("\t".join(entry) + "\n")
        for name, doc in self.workflows.items():
            text = yaml.safe_dump(copy.deepcopy(doc), sort_keys=False,
                                  width=10000)
            # Real workflows write a bare `on:`, which loads as boolean True.
            text = text.replace("\n'on':", "\non:")
            with open(os.path.join(flows, name), "w") as f:
                f.write(text)


class CheckerTestCase(unittest.TestCase):
    def setUp(self):
        # Without this, "python3 missing-file" exits 2 and the tests that
        # only expect a non-zero status would pass with no checker.
        if not os.path.isfile(CHECKER):
            self.fail("checker is missing: " + CHECKER)
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = tmp.name
        self.fx = Fixture()

    def run_checker(self):
        return subprocess.run(
            [sys.executable, CHECKER, "--root", self.root],
            capture_output=True, text=True, timeout=60, cwd=self.root)

    def check(self):
        self.fx.write(self.root)
        return self.run_checker()

    def assert_passes(self):
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr.strip(), "")

    def assert_fails(self, *names, lines=1):
        """Exit 1, and some stderr line names one of `names` as a whole word.

        `lines` is the exact number of failure lines, or None when the
        mutation may legitimately trip more than one rule.
        """
        result = self.check()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        found = [ln for ln in result.stderr.splitlines() if ln.strip()]
        pattern = r"(?<![\w-])(%s)(?![\w-])" % "|".join(map(re.escape, names))
        self.assertTrue(any(re.search(pattern, ln) for ln in found),
                        "no line names %s in: %r" % (names, result.stderr))
        if lines is not None:
            self.assertEqual(len(found), lines, result.stderr)


class Consistent(CheckerTestCase):
    def test_full_fixture_passes(self):
        self.assert_passes()

    def test_root_defaults_to_the_repository_holding_the_script(self):
        self.fx.write(self.root)
        local = os.path.join(self.root, "scripts", "ci", "check-workflows.py")
        shutil.copy(CHECKER, local)
        elsewhere = tempfile.TemporaryDirectory()
        self.addCleanup(elsewhere.cleanup)

        def run():
            return subprocess.run(
                [sys.executable, local], capture_output=True, text=True,
                timeout=60, cwd=elsewhere.name)

        result = run()
        self.assertEqual(result.returncode, 0, result.stderr)
        # And it really reads that tree.
        self.fx.job("rust")["env"] = {"A": "1"}
        self.fx.write(self.root)
        result = run()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("rust", result.stderr)

    def test_surrounding_whitespace_and_newline_are_ignored(self):
        step = self.fx.script_step("e2e-chromium")
        step["run"] = "  " + step["run"] + "  \n\n"
        self.assert_passes()

    def test_workflow_not_in_scope_is_ignored(self):
        self.fx.workflows["release.yml"] = {
            "name": "Release", "on": {"push": None},
            "jobs": {"publish": {"runs-on": "ubuntu-latest",
                                 "env": {"A": "1"},
                                 "steps": [{"name": "x", "run": "make"}]}}}
        self.assert_passes()

    def test_yaml_matrix_key_order_does_not_matter(self):
        matrix = self.fx.job("e2e-chromium")["strategy"]["matrix"]
        matrix["build"] = matrix.pop("build")
        self.assert_passes()

    def test_container_without_options_matches_a_dash(self):
        self.fx.row("rust")["options"] = "-"
        self.fx.job("rust")["container"] = {"image": "x"}
        self.assert_passes()


class UnreadableInput(CheckerTestCase):
    def test_missing_manifest(self):
        self.fx.write(self.root)
        os.remove(os.path.join(self.root, "scripts", "ci", "jobs.tsv"))
        self.assertNotEqual(self.run_checker().returncode, 0)

    def test_missing_workflow_named_by_the_manifest(self):
        self.fx.write(self.root)
        os.remove(os.path.join(self.root, ".github", "workflows", "ci.yml"))
        self.assertNotEqual(self.run_checker().returncode, 0)

    def test_workflow_that_is_not_yaml(self):
        self.fx.write(self.root)
        path = os.path.join(self.root, ".github", "workflows", "ci.yml")
        with open(path, "w") as f:
            f.write("jobs: [unclosed\n")
        self.assertNotEqual(self.run_checker().returncode, 0)


class JobsAndRows(CheckerTestCase):
    """D10 failure 1."""

    def test_job_without_a_row(self):
        self.fx.workflows["ci.yml"]["jobs"]["extra-lane"] = job("extra-lane")
        self.assert_fails("extra-lane", lines=None)

    def test_row_removed_for_an_advisory_job(self):
        self.fx.rows.remove(self.fx.row("js-audit"))
        self.assert_fails("js-audit")

    def test_only_row_of_a_covered_workflow_removed(self):
        # The four workflows are covered even when no row names one of them.
        self.fx.rows.remove(self.fx.row("desktop-e2e"))
        self.fx.allowlist.remove(("desktop-e2e", "Install WebKitWebDriver"))
        self.assert_fails("desktop-e2e", lines=None)

    def test_row_without_a_job(self):
        self.fx.rows.append(row("ghost", "audit.yml", cls="advisory"))
        self.assert_fails("ghost")

    def test_row_pointing_at_the_wrong_yaml_job(self):
        self.fx.row("regen-visual-goldens")["yaml_job"] = "regenerate"
        self.assert_fails("regen", "regenerate", "regen-visual-goldens",
                          lines=None)


class NeedsAndMatrix(CheckerTestCase):
    """D10 failure 2."""

    def test_yaml_lacks_a_need(self):
        del self.fx.job("tauri")["needs"]
        self.assert_fails("tauri")

    def test_yaml_has_an_extra_need(self):
        self.fx.job("rust")["needs"] = ["wasm"]
        self.assert_fails("rust")

    def test_yaml_needs_a_different_job(self):
        self.fx.job("tauri")["needs"] = "rust"
        self.assert_fails("tauri")

    def test_matrix_value_missing(self):
        self.fx.job("e2e-chromium")["strategy"]["matrix"]["shard"] = [1, 2, 3]
        self.assert_fails("e2e-chromium")

    def test_matrix_value_added(self):
        self.fx.job("cargo-deny", "audit.yml")["strategy"]["matrix"][
            "name"].append("third")
        self.assert_fails("cargo-deny")

    def test_matrix_key_added(self):
        self.fx.job("e2e-chromium")["strategy"]["matrix"]["gpu"] = ["a", "b"]
        self.assert_fails("e2e-chromium")

    def test_matrix_in_yaml_but_not_in_row(self):
        self.fx.job("rust")["strategy"] = {"matrix": {"toolchain": ["a", "b"]}}
        self.assert_fails("rust")

    def test_matrix_in_row_but_not_in_yaml(self):
        del self.fx.job("cargo-deny", "audit.yml")["strategy"]
        self.assert_fails("cargo-deny")

    def test_include_only_matrix_is_a_mismatch(self):
        self.fx.job("cargo-deny", "audit.yml")["strategy"]["matrix"] = {
            "include": [
                {"name": "workspace", "manifest": "./Cargo.toml"},
                {"name": "tauri-shell", "manifest": "./t/Cargo.toml"},
            ]}
        self.assert_fails("cargo-deny")

    def test_determinism_platform_dropped_from_yaml(self):
        self.fx.job("determinism-platforms")["strategy"]["matrix"]["os"] = [
            "macos-latest"]
        self.assert_fails("determinism-platforms")


class RunSteps(CheckerTestCase):
    """D10 failure 3."""

    def set_run(self, key, run, workflow="ci.yml"):
        self.fx.script_step(key, workflow)["run"] = run

    def test_rust_run_line_passes_the_part(self):
        self.set_run("rust", "bash scripts/ci/jobs/rust.sh ${{ matrix.part }}")
        self.assert_passes()

    def test_rust_run_line_without_the_part_fails(self):
        self.set_run("rust", "bash scripts/ci/jobs/rust.sh")
        self.assert_fails("rust")

    def test_rust_run_line_with_a_literal_part_fails(self):
        self.set_run("rust", "bash scripts/ci/jobs/rust.sh kernel")
        self.assert_fails("rust")

    def test_inline_command(self):
        self.set_run("rust", "scripts/verify.sh rust")
        self.assert_fails("rust")

    def test_extra_step_not_allowlisted(self):
        self.fx.job("rust")["steps"].append(
            {"name": "Extra", "run": "cargo test"})
        self.assert_fails("rust")

    def test_unnamed_run_step(self):
        self.fx.job("rust")["steps"].append({"run": "cargo test"})
        self.assert_fails("rust")

    def test_second_command_on_a_new_line(self):
        self.set_run("rust",
                     "bash scripts/ci/jobs/rust.sh\ncargo test\n")
        self.assert_fails("rust")

    def test_second_command_chained(self):
        self.set_run("rust", "bash scripts/ci/jobs/rust.sh && cargo test")
        self.assert_fails("rust")

    def test_failure_swallowed(self):
        self.set_run("rust", "bash scripts/ci/jobs/rust.sh || true")
        self.assert_fails("rust")

    def test_script_called_without_bash(self):
        self.set_run("rust", "scripts/ci/jobs/rust.sh")
        self.assert_fails("rust")

    def test_another_jobs_script(self):
        self.set_run("rust", "bash scripts/ci/jobs/web.sh")
        self.assert_fails("rust")

    def test_script_named_after_yaml_key_instead_of_id(self):
        self.set_run("regen", "bash scripts/ci/jobs/regen.sh",
                     "regen-visual-goldens.yml")
        self.assert_fails("regen", "regen-visual-goldens")

    def test_wrong_argument_order(self):
        self.set_run("e2e-chromium",
                     "bash scripts/ci/jobs/e2e-chromium.sh "
                     "${{ matrix.shard }} ${{ matrix.build }}")
        self.assert_fails("e2e-chromium")

    def test_missing_argument(self):
        self.set_run("e2e-chromium",
                     "bash scripts/ci/jobs/e2e-chromium.sh "
                     "${{ matrix.build }}")
        self.assert_fails("e2e-chromium")

    def test_extra_argument(self):
        self.set_run("rust", "bash scripts/ci/jobs/rust.sh --fast")
        self.assert_fails("rust")

    def test_literal_argument_instead_of_expression(self):
        self.set_run("cargo-deny",
                     "bash scripts/ci/jobs/cargo-deny.sh workspace",
                     "audit.yml")
        self.assert_fails("cargo-deny")

    def test_double_space(self):
        self.set_run("cargo-deny",
                     "bash scripts/ci/jobs/cargo-deny.sh  ${{ matrix.name }}",
                     "audit.yml")
        self.assert_fails("cargo-deny")

    def test_os_argument_on_determinism_platforms(self):
        self.set_run("determinism-platforms",
                     "bash scripts/ci/jobs/determinism-platforms.sh "
                     "${{ matrix.os }}")
        self.assert_fails("determinism-platforms")

    def test_allowlist_entry_covers_only_its_own_job(self):
        self.fx.job("rust")["steps"].append(
            {"name": "System libs (Tauri)", "run": "sudo apt-get update"})
        self.assert_fails("rust")

    def test_allowlist_uses_manifest_id_not_yaml_key(self):
        self.fx.job("regen", "regen-visual-goldens.yml")["steps"].insert(
            1, {"name": "Install browsers", "run": "pnpm x"})
        self.fx.allowlist.append(("regen-visual-goldens", "Install browsers"))
        self.assert_passes()

    def test_every_failure_gets_its_own_line(self):
        self.set_run("rust", "cargo test")
        self.set_run("web", "pnpm test")
        self.assert_fails("rust", lines=2)
        self.assert_fails("web", lines=2)


class Allowlist(CheckerTestCase):
    """D10 failure 4."""

    def test_allowlisted_step_absent(self):
        self.fx.allowlist.append(("rust", "Install python3-yaml"))
        self.assert_fails("rust")

    def test_allowlisted_step_removed_from_yaml(self):
        del self.fx.job("tauri")["steps"][1]
        self.assert_fails("tauri")

    def test_allowlisted_step_renamed(self):
        self.fx.job("tauri")["steps"][1]["name"] = "System libraries"
        self.assert_fails("tauri", lines=None)


class Env(CheckerTestCase):
    """D10 failure 5."""

    def test_step_env(self):
        self.fx.script_step("web")["env"] = {"HEW_UNOPTIMIZED_WASM": "1"}
        self.assert_fails("web")

    def test_job_env(self):
        self.fx.job("e2e-chromium")["env"] = {"CI": "1"}
        self.assert_fails("e2e-chromium")

    def test_env_on_a_uses_step(self):
        self.fx.job("rust")["steps"][0]["env"] = {"A": "1"}
        self.assert_fails("rust")

    def test_env_on_an_allowlisted_step(self):
        self.fx.job("tauri")["steps"][1]["env"] = {"A": "1"}
        self.assert_fails("tauri")

    def test_env_outside_ci_yml(self):
        self.fx.job("desktop-e2e", "desktop-e2e.yml")["env"] = {"A": "1"}
        self.assert_fails("desktop-e2e")


class ContainerOptions(CheckerTestCase):
    """D10 failure 6."""

    def test_options_differ(self):
        self.fx.job("e2e-chromium")["container"]["options"] = USER
        self.assert_fails("e2e-chromium")

    def test_container_lacks_the_rows_options(self):
        del self.fx.job("e2e-chromium")["container"]["options"]
        self.assert_fails("e2e-chromium")

    def test_container_sets_options_the_row_lacks(self):
        self.fx.row("rust")["options"] = "-"
        self.fx.job("rust")["container"] = {"image": "x",
                                            "options": "--privileged"}
        self.assert_fails("rust")


class LandAndDeploy(CheckerTestCase):
    """D10 failure 7."""

    def test_land_misses_a_gate_job(self):
        self.fx.job("land")["needs"].remove("tauri")
        self.assert_fails("land")

    def test_land_needs_a_job_that_is_not_gate(self):
        self.fx.row("release-gate")["class"] = "advisory"
        self.fx.job("deploy-beta")["needs"].remove("release-gate")
        self.assert_fails("land")

    def test_deploy_beta_omits_the_cross_platform_gate_row(self):
        self.assertNotIn("determinism-platforms",
                         self.fx.job("deploy-beta")["needs"])
        self.assertIn("determinism-platforms", self.fx.job("land")["needs"])
        self.assert_passes()

    def test_deploy_beta_needs_the_cross_platform_gate_row(self):
        self.fx.job("deploy-beta")["needs"].append("determinism-platforms")
        self.assert_fails("deploy-beta")

    def test_deploy_beta_misses_a_gate_job(self):
        self.fx.job("deploy-beta")["needs"].remove("rust")
        self.assert_fails("deploy-beta")

    def test_deploy_beta_misses_land(self):
        self.fx.job("deploy-beta")["needs"].remove("land")
        self.assert_fails("deploy-beta")

    def test_deploy_beta_has_an_unknown_need(self):
        self.fx.job("deploy-beta")["needs"].append("nothing")
        self.assert_fails("deploy-beta")


def _with_release_gate_tags(build):
    """The `tags` row's checkout fetches tags, as in the real ci.yml."""
    def workflows():
        out = build()
        out["ci.yml"]["jobs"]["release-gate"]["steps"][0]["with"] = {
            "fetch-tags": True}
        return out
    return workflows


base_workflows = _with_release_gate_tags(base_workflows)


class ScriptStepConditions(CheckerTestCase):
    """The script step always runs and its failure always counts."""

    def test_if_on_the_script_step(self):
        self.fx.script_step("rust")["if"] = "false"
        self.assert_fails("rust")

    def test_continue_on_error_on_the_script_step(self):
        self.fx.script_step("js-audit", "audit.yml")[
            "continue-on-error"] = True
        self.assert_fails("js-audit")

    def test_continue_on_error_on_a_gate_job(self):
        self.fx.job("rust")["continue-on-error"] = True
        self.assert_fails("rust")

    def test_if_on_a_linux_gate_job(self):
        self.fx.job("rust")["if"] = "github.event_name == 'push'"
        self.assert_fails("rust")

    def test_job_conditions_on_an_advisory_job(self):
        self.fx.job("js-audit", "audit.yml")["if"] = "always()"
        self.fx.job("js-audit", "audit.yml")["continue-on-error"] = True
        self.assert_passes()

    def test_if_on_other_steps(self):
        self.fx.job("rust")["steps"][0]["if"] = "failure()"
        self.assert_passes()


class Defaults(CheckerTestCase):
    def test_workflow_env(self):
        self.fx.workflows["audit.yml"]["env"] = {"A": "1"}
        self.assert_fails("audit.yml")

    def test_workflow_defaults(self):
        self.fx.workflows["ci.yml"]["defaults"] = {"run": {"shell": "bash"}}
        self.assert_fails("ci.yml")

    def test_job_working_directory_default(self):
        self.fx.job("rust")["defaults"] = {
            "run": {"working-directory": "app"}}
        self.assert_fails("rust")

    def test_job_default_outside_run(self):
        self.fx.job("rust")["defaults"] = {"other": {"shell": "bash"}}
        self.assert_fails("rust")


class Runners(CheckerTestCase):
    def test_linux_row_on_another_runner(self):
        self.fx.job("rust")["runs-on"] = "macos-latest"
        self.assert_fails("rust")

    def test_two_platform_row_with_an_extra_platform(self):
        self.fx.job("determinism-platforms")["strategy"]["matrix"][
            "os"].append("ubuntu-latest")
        self.assert_fails("determinism-platforms")


class CheckoutColumn(CheckerTestCase):
    def test_tags_row_without_fetch_tags(self):
        del self.fx.job("release-gate")["steps"][0]["with"]
        self.assert_fails("release-gate")

    def test_tags_row_with_fetch_tags_false(self):
        self.fx.job("release-gate")["steps"][0]["with"]["fetch-tags"] = False
        self.assert_fails("release-gate")

    def test_dash_row_with_fetch_tags(self):
        self.fx.job("rust")["steps"][0]["with"] = {"fetch-tags": True}
        self.assert_fails("rust")

    def test_dash_row_with_full_history(self):
        self.fx.job("rust")["steps"][0]["with"] = {"fetch-depth": 0}
        self.assert_fails("rust")


if __name__ == "__main__":
    unittest.main()


class RustParts(CheckerTestCase):
    """D51: the `rust` row is a matrix over part."""

    def test_row_part_list_missing_a_part_fails(self):
        self.fx.row("rust")["matrix"] = "part=workspace,skp,kernel,preview"
        self.assert_fails("rust")

    def test_row_part_list_with_an_extra_part_fails(self):
        self.fx.row("rust")["matrix"] = "part=workspace,skp,kernel,preview,plugin-host,wasm"
        self.assert_fails("rust")

    def test_row_part_list_without_skp_fails(self):
        self.fx.row("rust")["matrix"] = "part=workspace,kernel,preview,plugin-host"
        self.assert_fails("rust")

    def test_yaml_part_list_missing_a_part_fails(self):
        self.fx.job("rust")["strategy"]["matrix"]["part"] = [
            "workspace", "skp", "kernel", "preview"]
        self.assert_fails("rust")

    def test_yaml_part_list_with_a_renamed_part_fails(self):
        self.fx.job("rust")["strategy"]["matrix"]["part"] = [
            "workspace", "skp", "kernel", "preview", "plugin_host"]
        self.assert_fails("rust")

    def test_matrix_only_include_is_a_mismatch(self):
        self.fx.job("rust")["strategy"] = {
            "matrix": {"include": [{"part": p} for p in RUST_PARTS]}}
        self.assert_fails("rust")

    def test_rust_without_a_matrix_fails(self):
        del self.fx.job("rust")["strategy"]
        self.assert_fails("rust")

    def test_rust_row_without_a_matrix_fails(self):
        self.fx.row("rust")["matrix"] = "-"
        self.assert_fails("rust")


class GateTimeouts(CheckerTestCase):
    """D65: every gate job sets timeout-minutes: 45."""

    def gate_rows(self):
        return [r for r in self.fx.rows if r["class"] == "gate"]

    def gate_job(self, r):
        return self.fx.job(r["yaml_job"], r["workflow"])

    def test_gate_job_without_a_timeout_fails(self):
        for r in self.gate_rows():
            with self.subTest(job=r["id"]):
                self.fx = Fixture()
                del self.gate_job(r)["timeout-minutes"]
                self.assert_fails(r["id"])

    def test_gate_job_with_another_timeout_fails(self):
        for r in self.gate_rows():
            with self.subTest(job=r["id"]):
                self.fx = Fixture()
                self.gate_job(r)["timeout-minutes"] = 30
                self.assert_fails(r["id"])


class DeployBetaIf(CheckerTestCase):
    """D66: deploy-beta's `if` names every linux gate row's success."""

    def linux_gate_rows(self):
        return [r for r in self.fx.rows
                if r["class"] == "gate" and r["platforms"] == "linux"]

    def test_linux_gate_row_missing_from_the_if_fails(self):
        for r in self.linux_gate_rows():
            with self.subTest(row=r["id"]):
                self.fx = Fixture()
                self.fx.job("deploy-beta")["if"] = " && ".join(
                    deploy_clauses(skip=r["yaml_job"]))
                self.assert_fails(r["id"], "deploy-beta")


class CpusColumn(CheckerTestCase):
    """D68: `cpus` is an integer from 1 to 64, written without a leading
    zero, the same text ci-local.sh expand_manifest accepts."""

    def test_bounds_pass(self):
        for value in ("1", "24", "64"):
            with self.subTest(value=value):
                self.fx = Fixture()
                self.fx.row("rust")["cpus"] = value
                self.assert_passes()

    def test_bad_value_fails(self):
        for value in ("0", "65", "-1", "2.5", "four", "-", "",
                      "08", "064", "0000000000008", "100", " 8"):
            with self.subTest(value=value):
                self.fx = Fixture()
                self.fx.row("rust")["cpus"] = value
                result = self.check()
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn("Traceback", result.stderr)
                self.assertRegex(result.stderr, "rust|cpus")


class FutureFixtures(CheckerTestCase):
    """D81: both chromium rows need the future-fixtures row, land names it,
    and deploy-beta's `if` names its success."""

    def test_consistent_fixture_passes(self):
        self.assert_passes()

    def test_chromium_job_without_future_fixtures_need_fails(self):
        self.fx.job("e2e-chromium")["needs"].remove("future-fixtures")
        self.assert_fails("e2e-chromium", "future-fixtures", lines=None)

    def test_chromium_row_without_future_fixtures_need_fails(self):
        self.fx.row("e2e-chromium")["needs"] = "wasm"
        self.assert_fails("e2e-chromium", "future-fixtures", lines=None)

    def test_land_without_future_fixtures_fails(self):
        self.fx.job("land")["needs"].remove("future-fixtures")
        self.assert_fails("land", "future-fixtures", lines=None)

    def test_deploy_beta_if_without_future_fixtures_fails(self):
        self.fx.job("deploy-beta")["if"] = " && ".join(
            deploy_clauses(skip="future-fixtures"))
        self.assert_fails("future-fixtures", "deploy-beta", lines=None)


class RealManifests(unittest.TestCase):
    """D51, D64, D65, D66 and D81 on the repository's own files, not the fixture."""

    ROOT = os.path.dirname(os.path.dirname(os.path.dirname(
        os.path.dirname(os.path.abspath(__file__)))))

    def real_rows(self):
        path = os.path.join(self.ROOT, "scripts", "ci", "jobs.tsv")
        with open(path) as f:
            lines = f.read().splitlines()
        header = lines[0].split("\t")
        return [dict(zip(header, ln.split("\t")))
                for ln in lines[1:] if ln.strip()]

    def real_doc(self, name):
        path = os.path.join(self.ROOT, ".github", "workflows", name)
        with open(path) as f:
            return yaml.safe_load(f)

    def test_real_rows_have_cpus_from_1_to_64(self):
        for r in self.real_rows():
            with self.subTest(job=r["id"]):
                self.assertRegex(r.get("cpus", ""), r"^[0-9]+$")
                self.assertIn(int(r["cpus"]), range(1, 65))

    def test_real_tauri_row_needs_wasm_and_reads_wasm_flavors(self):
        tauri = next(r for r in self.real_rows() if r["id"] == "tauri")
        self.assertEqual(tauri["needs"], "wasm")
        self.assertEqual(tauri["reads"], "wasm-flavors:target/wasm-flavors")

    def test_real_tauri_job_needs_wasm_and_downloads_wasm_flavors(self):
        job_doc = self.real_doc("ci.yml")["jobs"]["tauri"]
        needs = job_doc["needs"]
        needs = [needs] if isinstance(needs, str) else needs
        self.assertEqual(needs, ["wasm"])
        downloads = [s.get("with", {}).get("name") for s in job_doc["steps"]
                     if str(s.get("uses", "")).startswith(
                         "actions/download-artifact@")]
        self.assertEqual(downloads, ["wasm-flavors"])

    def test_real_gate_jobs_set_timeout_minutes_45(self):
        for r in self.real_rows():
            if r["class"] != "gate":
                continue
            with self.subTest(job=r["id"]):
                doc = self.real_doc(r["workflow"])
                job_doc = doc["jobs"][r["yaml_job"]]
                self.assertEqual(job_doc.get("timeout-minutes"), 45)

    def test_real_deploy_beta_names_every_linux_gate_row(self):
        ci = self.real_doc("ci.yml")["jobs"]
        condition = str(ci["deploy-beta"]["if"])
        for r in self.real_rows():
            if r["class"] == "gate" and r["platforms"] == "linux":
                with self.subTest(job=r["id"]):
                    self.assertIn(
                        "needs.%s.result == 'success'" % r["yaml_job"],
                        condition)

    def test_real_rust_row_is_the_part_matrix(self):
        path = os.path.join(self.ROOT, "scripts", "ci", "jobs.tsv")
        with open(path) as f:
            rows = [ln.split("\t") for ln in f.read().splitlines()]
        header = rows[0]
        rust = next(r for r in rows[1:] if r[header.index("id")] == "rust")
        self.assertEqual(rust[header.index("matrix")], RUST_PARTS_SPEC)

    def test_real_rust_job_is_the_part_matrix(self):
        path = os.path.join(self.ROOT, ".github", "workflows", "ci.yml")
        with open(path) as f:
            doc = yaml.safe_load(f)
        job_doc = doc["jobs"]["rust"]
        matrix = job_doc["strategy"]["matrix"]
        self.assertEqual(sorted(matrix), ["part"])
        self.assertEqual(sorted(matrix["part"]), sorted(RUST_PARTS))
        runs = [s.get("run", "") for s in job_doc["steps"]]
        self.assertIn("bash scripts/ci/jobs/rust.sh ${{ matrix.part }}",
                      [r.strip() for r in runs])

    def test_real_future_fixtures_row(self):
        rows = [r for r in self.real_rows() if r["id"] == "future-fixtures"]
        self.assertEqual(len(rows), 1)
        row_doc = rows[0]
        self.assertEqual(row_doc["workflow"], "ci.yml")
        self.assertEqual(row_doc["yaml_job"], "future-fixtures")
        self.assertEqual(row_doc["class"], "gate")
        self.assertEqual(row_doc["platforms"], "linux")
        self.assertEqual(row_doc["needs"], "-")
        self.assertEqual(row_doc["matrix"], "-")
        self.assertEqual(row_doc["reads"], "-")
        self.assertEqual(row_doc["writes"],
                         "future-fixtures:app/e2e/.generated/future-fixtures")

    def test_real_chromium_rows_need_and_read_future_fixtures(self):
        for job_id in ("e2e-chromium-preview", "e2e-chromium-production"):
            with self.subTest(job=job_id):
                row_doc = next(r for r in self.real_rows() if r["id"] == job_id)
                self.assertEqual(row_doc["needs"], "wasm,future-fixtures")
                self.assertIn("future-fixtures:app/e2e/.generated/future-fixtures",
                              row_doc["reads"].split(","))

    def test_real_chromium_jobs_need_and_download_future_fixtures(self):
        ci = self.real_doc("ci.yml")["jobs"]
        for key in ("e2e-chromium-preview", "e2e-chromium-production"):
            with self.subTest(job=key):
                needs = ci[key]["needs"]
                needs = [needs] if isinstance(needs, str) else needs
                self.assertIn("future-fixtures", needs)
                downloads = [
                    (s.get("with", {}).get("name"), s.get("with", {}).get("path"))
                    for s in ci[key]["steps"]
                    if str(s.get("uses", "")).startswith("actions/download-artifact@")]
                self.assertIn(("future-fixtures",
                               "app/e2e/.generated/future-fixtures"), downloads)

    def test_real_future_fixtures_job_uploads_the_directory(self):
        steps = self.real_doc("ci.yml")["jobs"]["future-fixtures"]["steps"]
        uploads = [s.get("with", {}) for s in steps
                   if str(s.get("uses", "")).startswith("actions/upload-artifact@")]
        self.assertTrue(any(
            u.get("name") == "future-fixtures"
            and u.get("path") == "app/e2e/.generated/future-fixtures"
            and u.get("if-no-files-found") == "error" for u in uploads), uploads)

    def test_real_land_names_future_fixtures(self):
        needs = self.real_doc("ci.yml")["jobs"]["land"]["needs"]
        self.assertIn("future-fixtures", needs)
