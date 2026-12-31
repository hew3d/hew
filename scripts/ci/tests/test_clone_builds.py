"""Specs for `scripts/clone-builds.py`, and for the rule it rests on: no
compiled program holds the path of the worktree that built it.

Run: python3 -m unittest discover -s scripts/ci/tests

The clone specs build small repositories in a temporary folder beside this
checkout's own files and skip where that file system cannot clone.
"""

import fcntl
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
SCRIPT = REPO / "scripts" / "clone-builds.py"
DAY = 86_400 * 10**9


def can_clone(folder):
    """A probe of our own, so a broken check in the script is not hidden."""
    if sys.platform == "darwin":
        return True
    source, dest = folder / "probe-a", folder / "probe-b"
    source.write_text("x")
    done = subprocess.run(
        ["cp", "--reflink=always", str(source), str(dest)], capture_output=True
    )
    return done.returncode == 0


class CloneBuilds(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp(prefix=".clone-builds-test.", dir=REPO)).resolve()
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        if not can_clone(self.root):
            self.skipTest("this file system cannot clone files")
        self.seed = self.root / "seed"
        self.new = self.root / "new"
        files = {
            ".gitignore": "target/\n",
            "Cargo.toml": "[workspace]\n",
            "src/same.rs": "same\n",
            "src/edited.rs": "before\n",
            "src/dirty.rs": "clean\n",
            "scripts/clone-builds.py": SCRIPT.read_text(),
        }
        for name, text in files.items():
            self.write(self.seed / name, text)
        self.git(self.seed, "init", "-q", "-b", "main")
        self.commit("one")
        self.old = os.stat(self.seed / "src/same.rs").st_mtime_ns - DAY
        for name in files:
            os.utime(self.seed / name, ns=(self.old, self.old))
        for path in [
            "target/debug/build/api/1/out/libapi.rlib",
            "target/debug/build/kernel/1/out/libkernel.rlib",
            "target/dev-app/build/api/1/out/libapi.rlib",
            "target/dev-app/build/kernel/1/out/libkernel.rlib",
            "target/wasm32-unknown-unknown/dev-app/build/api/1/out/libapi.rlib",
            "target/preview/debug/build/api/1/out/libapi.rlib",
            "shells/tauri/src-tauri/target/release/build/hew/1/out/hew",
            "shells/tauri/src-tauri/target/debug/build/hew/1/out/hew",
        ]:
            self.write(self.seed / path, "built")
        (self.seed / "target/debug/.cargo-lock").touch()

    def write(self, path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def git(self, where, *args):
        who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]
        subprocess.run(["git", "-C", str(where), *who, *args], check=True, capture_output=True)

    def commit(self, message):
        self.git(self.seed, "add", "-A")
        self.git(self.seed, "commit", "-q", "-m", message)

    def add_worktree(self):
        self.git(self.seed, "worktree", "add", "-q", str(self.new), "-b", "work")

    def run_script(self, *args):
        return subprocess.run(
            [sys.executable, str(self.new / "scripts/clone-builds.py"), *args],
            capture_output=True, text=True,
        )

    def mtime(self, name):
        return os.stat(self.new / name).st_mtime_ns

    def test_clones_the_folders_and_dates_only_what_is_the_same(self):
        self.add_worktree()
        # The new worktree's own change, an uncommitted edit in each checkout.
        self.write(self.new / "src/edited.rs", "after\n")
        self.git(self.new, "commit", "-aqm", "two")
        self.write(self.seed / "src/dirty.rs", "being edited\n")
        os.utime(self.seed / "src/dirty.rs", ns=(self.old, self.old))
        done = self.run_script()
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertTrue((self.new / "target/debug/build/api/1/out/libapi.rlib").is_file())
        self.assertEqual(self.mtime("src/same.rs"), self.old)
        self.assertGreater(self.mtime("src/edited.rs"), self.old + DAY // 2)
        self.assertGreater(self.mtime("src/dirty.rs"), self.old + DAY // 2)
        self.assertEqual([p.name for p in self.new.glob("**/*.cloning")], [])

    def test_an_uncommitted_edit_in_the_new_worktree_keeps_its_time(self):
        self.add_worktree()
        self.write(self.new / "src/same.rs", "mine\n")
        self.assertEqual(self.run_script().returncode, 0)
        self.assertGreater(self.mtime("src/same.rs"), self.old + DAY // 2)

    def test_version_stamped_packages_are_dropped_except_from_debug_builds(self):
        self.add_worktree()
        self.assertEqual(self.run_script().returncode, 0)
        for gone in [
            "target/dev-app/build/api",
            "target/wasm32-unknown-unknown/dev-app/build/api",
            "shells/tauri/src-tauri/target/release/build/hew",
        ]:
            self.assertFalse((self.new / gone).exists(), gone)
            self.assertTrue((self.seed / gone).exists(), f"the original's {gone}")
        self.assertTrue((self.new / "target/debug/build/api").exists())
        self.assertTrue((self.new / "target/preview/debug/build/api").exists())
        shell = self.new / "shells/tauri/src-tauri/target"
        self.assertTrue((shell / "debug/build/hew").exists())
        self.assertTrue((self.new / "target/dev-app/build/kernel").exists())

    def test_refuses_while_the_other_checkout_is_building(self):
        self.add_worktree()
        with open(self.seed / "target/debug/.cargo-lock", "rb") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            done = self.run_script()
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("a build is running", done.stderr)
        self.assertFalse((self.new / "target").exists())

    def test_refuses_to_replace_a_build_folder(self):
        self.add_worktree()
        self.write(self.new / "target/mine", "keep")
        done = self.run_script()
        self.assertNotEqual(done.returncode, 0)
        self.assertEqual((self.new / "target/mine").read_text(), "keep")
        self.assertGreater(self.mtime("src/same.rs"), self.old + DAY // 2)

    def test_refuses_a_folder_of_another_repository_and_its_own(self):
        self.add_worktree()
        for source in [self.root, self.new]:
            done = self.run_script("--from", str(source))
            self.assertNotEqual(done.returncode, 0)
            self.assertFalse((self.new / "target").exists())


    def test_leftovers_of_a_killed_run_are_replaced(self):
        self.add_worktree()
        self.write(self.new / "target.cloning/junk", "x")
        self.assertEqual(self.run_script().returncode, 0)
        self.assertTrue((self.new / "target/debug").is_dir())
        self.assertFalse((self.new / "target/target").exists())
        self.assertFalse((self.new / "target/junk").exists())

    def test_refuses_a_build_folder_that_is_a_link(self):
        self.add_worktree()
        (self.seed / "target").rename(self.root / "elsewhere")
        (self.seed / "target").symlink_to(self.root / "elsewhere")
        done = self.run_script()
        self.assertNotEqual(done.returncode, 0)
        self.assertFalse(os.path.lexists(self.new / "target"))
        self.assertTrue((self.root / "elsewhere/dev-app/build/api").exists())

    def test_a_record_that_does_not_read_as_expected_is_dropped(self):
        record = self.seed / "target/debug/build/kernel/1/fingerprint/dep-lib-kernel"
        self.write(record, f"????{self.seed}/corpus/x.tsv")
        self.add_worktree()
        self.assertEqual(self.run_script().returncode, 0)
        self.assertFalse((self.new / "target/debug/build/kernel/1/fingerprint").exists())
        self.assertTrue(record.exists())


@unittest.skipUnless(shutil.which("cargo"), "needs cargo")
class RealCargo(CloneBuilds):
    """What cargo itself makes of a clone. (The specs above do not run again.)"""

    def setUp(self):
        super().setUp()
        shutil.rmtree(self.seed / "target")
        shutil.rmtree(self.seed / "shells/tauri/src-tauri/target")
        for name, text in {
            "Cargo.toml": '[workspace]\nmembers = ["crates/a"]\nresolver = "2"\n',
            "rust-toolchain.toml": (REPO / "rust-toolchain.toml").read_text(),
            "ledger.tsv": "one\n",
            "crates/a/Cargo.toml": '[package]\nname = "a"\nversion = "0.1.0"\nedition = "2021"\n',
            "crates/a/src/lib.rs": 'pub const L: &str = include_str!("../../../ledger.tsv");\npub mod m;\n',
            "crates/a/src/m.rs": "pub fn f() -> u32 { 1 }\n",
        }.items():
            self.write(self.seed / name, text)
        self.cargo(self.seed)
        self.commit("crate")
        self.add_worktree()
        done = self.run_script()
        self.assertEqual(done.returncode, 0, done.stderr)

    def cargo(self, where):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("CARGO_", "RUSTC"))}
        done = subprocess.run(
            ["cargo", "test", "--offline", "--no-run"],
            cwd=where, env=env, capture_output=True, text=True,
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        return "Compiling a " in done.stderr

    def test_nothing_changed_compiles_nothing(self):
        self.assertFalse(self.cargo(self.new))

    def test_an_edit_inside_the_crate_is_seen(self):
        self.write(self.new / "crates/a/src/m.rs", "pub fn f() -> u32 { 2 }\n")
        self.assertTrue(self.cargo(self.new))

    def test_an_edit_outside_the_crate_is_seen(self):
        self.write(self.new / "ledger.tsv", "two\n")
        self.assertTrue(self.cargo(self.new))

    def test_the_other_checkouts_edits_do_not_reach_the_clone(self):
        self.write(self.seed / "ledger.tsv", "two\n")
        self.write(self.seed / "crates/a/src/m.rs", "pub fn f() -> u32 { 2 }\n")
        self.assertFalse(self.cargo(self.new))


# RealCargo borrows CloneBuilds' helpers, not its specs.
for _name in [n for n in dir(CloneBuilds) if n.startswith("test_")]:
    setattr(RealCargo, _name, None)


# Not in a cloned folder: scripts/fuzz-plugin-package.sh builds this tool in a
# folder of its own and runs it without cargo.
BUILT_ELSEWHERE = {"crates/plugin-host/fuzz/src/bin/seeds.rs"}


class NoCompiledInPaths(unittest.TestCase):
    def test_every_package_with_a_version_stamp_is_dropped(self):
        manifests = subprocess.run(
            ["git", "-C", str(REPO), "grep", "-l", "^build-version", "--", "*/Cargo.toml"],
            capture_output=True, text=True,
        ).stdout.split()
        names = {
            re.search(r'(?m)^name = "(.+)"', (REPO / m).read_text()).group(1) for m in manifests
        }
        stamped = re.search(r"(?m)^STAMPED = \[(.*)\]", SCRIPT.read_text()).group(1)
        self.assertEqual(names, set(re.findall(r'"(.+?)"', stamped)))

    def test_sources_read_cargo_paths_when_they_run(self):
        """A cloned test program would read and write the other worktree.
        Compile-time includes are fine: cargo follows the files they name."""
        paths = subprocess.run(
            ["git", "-C", str(REPO), "grep", "-l", "CARGO_", "--", "*.rs"],
            capture_output=True, text=True,
        ).stdout.split()
        include = re.compile(r"include(?:_str|_bytes)?!\s*\(\s*concat!\s*\([^;]*?\)\s*\)", re.S)
        use = re.compile(r"(?<!option_)env!\(\s*\"CARGO_(?:MANIFEST_DIR|BIN_EXE_[\w-]+|TARGET_TMPDIR)\"")
        found = []
        for path in paths:
            if path in BUILT_ELSEWHERE:
                continue
            text = include.sub(lambda m: "\n" * m.group().count("\n"), (REPO / path).read_text())
            text = re.sub(r"(?m)^\s*//.*$", "", text)
            for match in use.finditer(text):
                found.append(f"{path}:{text.count(chr(10), 0, match.start()) + 1}")
        self.assertEqual(found, [], "read these with std::env::var_os when the test runs")


if __name__ == "__main__":
    unittest.main()
