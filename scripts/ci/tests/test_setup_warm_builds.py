"""Specs for scripts/setup-warm-builds.sh, with the service manager faked."""

import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
CLONE = """#!/bin/sh
echo "cloned $(pwd)" >> "$CLONE_LOG"
exit ${CLONE_EXIT:-0}
"""


@unittest.skipIf(sys.platform == "win32", "Linux and macOS only")
class SetupWarmBuilds(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp()).resolve()
        self.addCleanup(shutil.rmtree, self.root)
        self.main = self.root / "hew"
        self.log = self.root / "clones"
        fakes = self.root / "bin"
        fakes.mkdir()
        for tool in ("systemctl", "launchctl", "loginctl", "cargo", "node"):
            self.program(fakes / tool, f'#!/bin/sh\necho "{tool} $*" >> "{self.root}/calls"\n')
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "XDG_"))}
        self.env.update(
            HOME=str(self.root / "home"),
            PATH=f"{fakes}{os.pathsep}{os.environ['PATH']}",
            CLONE_LOG=str(self.log),
            GIT_CONFIG_GLOBAL=os.devnull,
        )
        (self.root / "home").mkdir()
        self.program(self.main / "scripts/clone-builds.py", CLONE)
        shutil.copy2(REPO / "scripts/setup-warm-builds.sh", self.main / "scripts")
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "t")
        self.git("config", "user.email", "t@example.com")
        self.git("add", "-A")
        self.git("commit", "-qm", "one")
        self.hook = self.main / ".git/hooks/post-checkout"

    def program(self, path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        path.chmod(0o755)

    def git(self, *args, env=None):
        return subprocess.run(
            ["git", *args], cwd=self.main, env=env or self.env, check=True,
            capture_output=True, text=True,
        )

    def setup_script(self, *args, where=None):
        return subprocess.run(
            ["bash", str((where or self.main) / "scripts/setup-warm-builds.sh"), *args],
            env=self.env, capture_output=True, text=True,
        )

    def installed(self, *args):
        done = self.setup_script(*args)
        self.assertEqual(done.returncode, 0, done.stderr)

    def clones(self):
        return self.log.read_text().splitlines() if self.log.exists() else []

    def test_a_new_worktree_clones_and_nothing_else_does(self):
        self.installed()
        self.git("worktree", "add", "-q", "../new", "-b", "new")
        self.assertEqual(self.clones(), [f"cloned {self.root}/new"])
        self.git("switch", "-q", "-c", "other")
        self.git("-C", "../new", "switch", "-q", "-c", "another")
        self.assertEqual(len(self.clones()), 1)

    def test_a_refused_clone_still_makes_the_worktree(self):
        self.installed()
        done = self.git("worktree", "add", "-q", "../new", "-b", "new", env={**self.env, "CLONE_EXIT": "1"})
        self.assertIn("no build folders", done.stderr)
        self.assertTrue((self.root / "new/scripts").is_dir())

    def test_a_commit_older_than_the_script_is_left_alone(self):
        self.installed()
        self.git("rm", "-q", "scripts/clone-builds.py")
        self.git("commit", "-qm", "two")
        self.git("worktree", "add", "-q", "../new", "-b", "new")
        self.assertEqual(self.clones(), [])

    def test_the_job_builds_the_main_checkout_whichever_ran_the_script(self):
        self.git("worktree", "add", "-q", "../new", "-b", "new")
        self.assertEqual(self.setup_script("--at", "02:30", where=self.root / "new").returncode, 0)
        home = self.root / "home"
        if sys.platform == "darwin":
            job = plistlib.loads((home / "Library/LaunchAgents/org.hew3d.warm-builds.plist").read_bytes())
            self.assertEqual(job["WorkingDirectory"], str(self.main))
            self.assertEqual(job["StartCalendarInterval"], {"Hour": 2, "Minute": 30})
        else:
            units = home / ".config/systemd/user"
            self.assertIn(f"WorkingDirectory={self.main}\n", (units / "hew-warm-builds.service").read_text())
            self.assertIn("OnCalendar=*-*-* 02:30:00\n", (units / "hew-warm-builds.timer").read_text())
        self.assertTrue(self.hook.exists())

    def test_another_hook_is_not_replaced(self):
        self.program(self.hook, "#!/bin/sh\n")
        for args in ((), ("--remove",)):
            self.assertNotEqual(self.setup_script(*args).returncode, 0)
            self.assertEqual(self.hook.read_text(), "#!/bin/sh\n")
        self.assertEqual(list((self.root / "home").iterdir()), [])

    def test_remove_takes_back_what_was_installed(self):
        self.installed()
        self.installed("--remove")
        self.assertFalse(self.hook.exists())
        left = [p for p in (self.root / "home").rglob("*") if p.is_file()]
        self.assertEqual(left, [])

    @unittest.skipIf(sys.platform == "darwin", "systemd only")
    def test_nothing_is_installed_when_systemd_does_not_answer(self):
        self.program(self.root / "bin/systemctl", "#!/bin/sh\nexit 1\n")
        self.assertNotEqual(self.setup_script().returncode, 0)
        self.assertFalse(self.hook.exists())
        self.assertEqual(list((self.root / "home").iterdir()), [])

    def test_a_warm_build_refuses_a_disk_that_is_nearly_full(self):
        shutil.copy2(REPO / "scripts/warm-builds.sh", self.main / "scripts")
        df = "#!/bin/sh\necho head\necho x x x $((%d * 1048576)) x x\n"
        for free, folders, refused in ((160, [], True), (160, ["target/debug", "target/preview/debug"], False),
                                       (40, [], True)):
            for folder in folders:
                (self.main / folder).mkdir(parents=True)
            self.program(self.root / "bin/df", df % free)
            done = subprocess.run(["bash", str(self.main / "scripts/warm-builds.sh")],
                                  env=self.env, capture_output=True, text=True)
            self.assertEqual("not building" in done.stderr, refused, done.stderr)

    def test_a_time_that_is_none_is_refused(self):
        for at in ("5", "25:00", ""):
            self.assertNotEqual(self.setup_script("--at", at).returncode, 0)
        self.assertFalse(self.hook.exists())


if __name__ == "__main__":
    unittest.main()
