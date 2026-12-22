#!/usr/bin/env python3
"""Self-test of the macOS leg of scripts/ci-local.sh (design D34).

Run: python3 -m unittest discover -s scripts/ci/tests -p 'test_*.py'

The fixture repository and the fake engine are those of test_ci_local.py. A
fake `ssh` on PATH plays the Mac: it runs the remote command on this machine,
in a session of its own as sshd does, with HOME and TMPDIR in the test's temp
directory. Killing the fake client leaves that session running, as closing a
real connection does.
"""

import os
import shutil
import signal
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import test_ci_local as base  # noqa: E402

MAC = base.MAC
ONLY = ("--job", "determinism-platforms")

FAKE_SSH = '''#!@PYTHON@
import os, subprocess, sys
from pathlib import Path

STATE = Path(@STATE@)
args = sys.argv[1:]
options = []
while args[0] == "-o":
    options.append(args[1])
    args = args[2:]
assert args[0] == "--", args
dest, command = args[1], args[2]
assert len(args) == 3, args
with open(STATE / "calls", "a") as f:
    f.write(dest + "\\t" + " ".join(options) + "\\n")
mode = (STATE / "mode").read_text() if (STATE / "mode").exists() else ""
if mode == "unreachable":
    print("Warning: something harmless", file=sys.stderr)
    print("ssh: connect to host mac port 22: Connection timed out", file=sys.stderr)
    sys.exit(255)
if mode == "lost":
    sys.stdin.buffer.read()
    print("ci-local-started\\nhalf of the output", flush=True)
    print("Connection to mac closed by remote host.", file=sys.stderr)
    sys.exit(255)
env = dict(os.environ, HOME=str(STATE / "home"), TMPDIR=str(STATE / "tmp") + "/")
if mode == "drop":
    # Once: the job starts on the Mac, then the connection drops and leaves
    # it running there.
    (STATE / "mode").unlink()
    p = subprocess.Popen(["sh", "-c", command], env=env, start_new_session=True,
                         stdout=subprocess.PIPE)
    for line in p.stdout:
        sys.stdout.buffer.write(line)
        sys.stdout.flush()
        if line.strip() == b"ci-local-started":
            break
    import time
    deadline = time.time() + 30
    while not (STATE / "pids").exists() and time.time() < deadline:
        time.sleep(0.05)
    print("Connection to mac closed by remote host.", file=sys.stderr)
    sys.stderr.flush()
    os._exit(255)
sys.exit(subprocess.run(["sh", "-c", command], env=env,
                        start_new_session=True).returncode)
'''

JOB = r'''#!/usr/bin/env bash
set -euo pipefail
out=@STATE@
env >"$out/env"
pwd >"$out/pwd"
git rev-parse --is-shallow-repository >"$out/shallow"
git rev-parse HEAD >"$out/head"
echo "output-of determinism on the Mac"
if [ -f "$out/hold" ]; then
  sleep 300 &
  echo "$$ $!" >"$out/pids.tmp"
  mv "$out/pids.tmp" "$out/pids"
  wait
fi
exit "$(cat scripts/ci/mac-exit)"
'''


class MacFixture(base.Fixture):
    def setUp(self):
        super().setUp()
        self.mac = self.tmp / "mac"
        for d in (self.mac / "home", self.mac / "tmp", self.tmp / "bin"):
            d.mkdir(parents=True)
        ssh = self.tmp / "bin" / "ssh"
        ssh.write_text(FAKE_SSH.replace("@PYTHON@", sys.executable)
                       .replace("@STATE@", repr(str(self.mac))))
        ssh.chmod(0o755)
        self.env["PATH"] = f"{self.tmp / 'bin'}:{self.env['PATH']}"
        self.write("scripts/ci/jobs/determinism-platforms.sh",
                   JOB.replace("@STATE@", f"'{self.mac}'"))
        self.job_exits(0)
        self.env["HEW_CI_MAC"] = "env-mac"

    def job_exits(self, status):
        self.write("scripts/ci/mac-exit", f"{status}\n")
        self.sha = self.commit()

    def mode(self, name):
        (self.mac / "mode").write_text(name)

    def settings(self, text):
        path = self.tmp / "xdg-config" / "hew" / "ci-local.env"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def destinations(self):
        path = self.mac / "calls"
        if not path.exists():
            return []
        return [ln.split("\t")[0] for ln in path.read_text().splitlines()]

    def mac_log(self):
        logs = self.files_named("determinism-platforms_macos.log")
        self.assertEqual(len(logs), 1, logs)
        return logs[0].read_text()

    def assertNoTemp(self):
        self.assertEqual(os.listdir(self.mac / "tmp"), [])


class MacLegTest(MacFixture):
    def test_pass(self):
        r = self.ci(*ONLY)
        self.assertExit(r, 0)
        self.assertStates(r, [MAC], "pass")
        self.assertIn("output-of determinism on the Mac", self.mac_log())
        self.assertEqual((self.mac / "shallow").read_text(), "true\n")
        self.assertEqual((self.mac / "head").read_text().strip(), self.sha)
        self.assertIn("hew-ci-local.", (self.mac / "pwd").read_text())
        self.assertNoTemp()
        self.assertEqual(self.workspaces(), [])
        options = (self.mac / "calls").read_text()
        for option in ("BatchMode=yes", "ConnectTimeout=10",
                       "StrictHostKeyChecking=accept-new"):
            self.assertIn(option, options)

    def test_log_records_the_shallow_checkout(self):
        r = self.ci(*ONLY)
        self.assertExit(r, 0)
        self.assertIn("shallow checkout: true\n", self.mac_log())

    def test_fail_keeps_the_workspace_and_the_verdict_names_it(self):
        self.job_exits(3)
        r = self.ci()
        self.assertExit(r, 1)
        self.assertStates(r, [MAC], "fail")
        self.assertEqual(r.verdict(), f"would not land: {MAC}")
        self.assertIn(f"kept workspace: {MAC} ", r.out)
        self.assertNoTemp()

    def test_connection_lost_without_the_exit_line(self):
        self.mode("lost")
        r = self.ci(*ONLY)
        self.assertExit(r, 3)
        self.assertStates(r, [MAC], "not run (ssh: connection lost)")
        self.assertEqual(self.workspaces(), [])

    def test_cannot_connect_is_not_run_and_never_fail(self):
        self.mode("unreachable")
        r = self.ci()
        self.assertExit(r, 0)
        self.assertStates(
            r, [MAC],
            "not run (ssh: connect to host mac port 22: Connection timed out)")
        self.assertIn(MAC, r.verdict())
        self.assertTrue(r.verdict().startswith("would land, unverified: "))

    def test_pipeline_variables_are_unset_on_the_mac(self):
        r = self.ci(*ONLY, CI="true", RUSTFLAGS="-Dwarnings", CARGO_HOME="/x",
                    CARGO_TARGET_DIR="/y", CARGO_INCREMENTAL="0", HEW_PREVIEW="1")
        self.assertExit(r, 0)
        env = dict(ln.split("=", 1) for ln in
                   (self.mac / "env").read_text().splitlines() if "=" in ln)
        self.assertEqual(
            sorted(k for k in env if k.startswith(("HEW_", "CARGO_"))
                   or k in ("CI", "RUSTFLAGS")),
            ["CARGO_TARGET_DIR"])
        self.assertEqual(env["CARGO_TARGET_DIR"],
                         f"{self.mac}/home/Library/Caches/hew-ci-local/target")

    def test_time_limit(self):
        (self.mac / "hold").touch()
        r = self.ci(*ONLY, HEW_CI_LIMIT_SECONDS="3")
        self.assertExit(r, 1)
        self.assertStates(r, [MAC], "fail (timeout)")
        for pid in (self.mac / "pids").read_text().split():
            self.wait_until(lambda: not base.alive(int(pid)), "the job to end")
        self.assertNoTemp()

    def test_interrupt_stops_the_job_and_removes_the_temp_directory(self):
        (self.mac / "hold").touch()
        proc = self.start(*ONLY)
        pids = self.mac / "pids"
        self.wait_until(pids.exists, "the job on the Mac", proc)
        os.killpg(proc.pid, signal.SIGINT)
        r = self.finish(proc)
        self.assertExit(r, 130)
        self.assertNotIn("would ", r.out)
        for pid in pids.read_text().split():
            self.wait_until(lambda: not base.alive(int(pid)), "the job to end")
        self.wait_until(lambda: not os.listdir(self.mac / "tmp"), "cleanup")
        self.assertEqual(self.workspaces(), [])

    def test_prune_deletes_the_cache_directory_only(self):
        cache = self.mac / "home" / "Library" / "Caches"
        (cache / "hew-ci-local" / "target").mkdir(parents=True)
        (cache / "other").mkdir()
        r = self.ci("--prune")
        self.assertExit(r, 0)
        self.assertEqual(os.listdir(cache), ["other"])

    def test_prune_reports_a_mac_that_does_not_answer(self):
        self.mode("unreachable")
        r = self.ci("--prune")
        self.assertExit(r, 5)
        self.assertIn("could not delete the cache directory on the Mac", r.err)


class MacCleanupTest(MacFixture):
    def test_recorded_client_is_the_ssh_process(self):
        (self.mac / "hold").touch()
        proc = self.start(*ONLY)
        self.wait_until((self.mac / "pids").exists, "the job on the Mac", proc)
        found = self.files_named("client.pid")
        self.assertEqual(len(found), 1, found)
        pid = int(found[0].read_text())
        cmdline = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
        self.assertIn(str(self.tmp / "bin" / "ssh").encode(), cmdline)
        os.killpg(proc.pid, signal.SIGINT)
        self.assertExit(self.finish(proc), 130)

    def test_connection_lost_after_the_start_stops_the_job(self):
        (self.mac / "hold").touch()
        self.mode("drop")
        r = self.ci(*ONLY)
        self.assertExit(r, 3)
        self.assertStates(r, [MAC], "not run (ssh: connection lost)")
        for pid in (self.mac / "pids").read_text().split():
            self.wait_until(lambda: not base.alive(int(pid)), "the job to end")
        self.assertNoTemp()

    def test_a_failing_local_tar_is_not_a_pass(self):
        real = shutil.which("tar")
        tar = self.tmp / "bin" / "tar"
        tar.write_text("#!/bin/sh\n"
                       'case " $* " in *" -cf "*) "%s" "$@"; exit 2 ;; esac\n'
                       'exec "%s" "$@"\n' % (real, real))
        tar.chmod(0o755)
        r = self.ci(*ONLY)
        self.assertExit(r, 3)
        state = r.state(MAC)
        self.assertTrue(state.startswith("not run (ssh: "), r.dump())
        self.assertIn("tar", state)


class DestinationTest(MacFixture):
    def test_nothing_set(self):
        del self.env["HEW_CI_MAC"]
        r = self.ci(*ONLY)
        self.assertExit(r, 3)
        self.assertStates(r, [MAC], "not run (HEW_CI_MAC not set)")
        self.assertEqual(self.destinations(), [])

    def test_the_settings_file_is_read_and_not_sourced(self):
        del self.env["HEW_CI_MAC"]
        marker = self.tmp / "sourced"
        self.settings(f"# comment\ntouch {marker}\n"
                      "HEW_CI_MAC=file-mac\nHEW_CI_MAC=second\n")
        self.assertExit(self.ci(*ONLY), 0)
        self.assertEqual(self.destinations(), ["file-mac"])
        self.assertFalse(marker.exists())

    def test_the_environment_wins(self):
        self.settings("HEW_CI_MAC=file-mac\n")
        self.assertExit(self.ci(*ONLY), 0)
        self.assertEqual(self.destinations(), ["env-mac"])

    def test_an_empty_variable_counts_as_unset(self):
        self.env["HEW_CI_MAC"] = ""
        self.settings("HEW_CI_MAC=file-mac\n")
        self.assertExit(self.ci(*ONLY), 0)
        self.assertEqual(self.destinations(), ["file-mac"])


if __name__ == "__main__":
    unittest.main()
