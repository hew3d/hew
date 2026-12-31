#!/usr/bin/env bash
#
# Set this machine up so that every new worktree starts with finished build
# folders. Run it once, in any checkout; running it again updates the setup.
#
#   scripts/setup-warm-builds.sh [--at HH:MM]    default 05:00
#   scripts/setup-warm-builds.sh --remove
#
# It installs two things, both on this machine only:
#
#   a git hook     `git worktree add` runs scripts/clone-builds.py in the new
#                  worktree. When that refuses (a build is running, nothing to
#                  clone, no copy-on-write), it says why and the worktree is
#                  made all the same, without build folders.
#   a nightly job  scripts/warm-builds.sh in the main checkout, as it stands:
#                  the job moves no branch and changes no source file. A
#                  systemd user timer on Linux, a launchd agent on macOS.
set -euo pipefail

die() { echo "setup-warm-builds: $*" >&2; exit 1; }

AT=05:00
REMOVE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --at) AT="${2:-}"; shift; shift || true ;;
    --remove) REMOVE=1; shift ;;
    *) die "usage: scripts/setup-warm-builds.sh [--at HH:MM] | --remove" ;;
  esac
done
[[ "$AT" =~ ^([01][0-9]|2[0-3]):[0-5][0-9]$ ]] || die "--at takes a time such as 05:00"

cd "$(dirname "$0")/.."
MAIN="$(git worktree list --porcelain | sed -n '1s/^worktree //p')"
case "$MAIN" in *[!A-Za-z0-9_./-]*) die "the path $MAIN has a character this script does not handle" ;; esac
HOOK="$(cd "$MAIN" && cd "$(git rev-parse --git-path hooks 2>/dev/null || echo .)" 2>/dev/null && pwd)/post-checkout" \
  || die "no hooks folder in $MAIN"
MARK="Installed by scripts/setup-warm-builds.sh"
UNITS="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
AGENT="$HOME/Library/LaunchAgents/org.hew3d.warm-builds.plist"

if [ -e "$HOOK" ] && ! grep -qF "$MARK" "$HOOK"; then
  die "$HOOK exists and is not from this script; nothing was changed"
fi

if [ "$REMOVE" = 1 ]; then
  rm -f "$HOOK"
  if [ "$(uname)" = Darwin ]; then
    launchctl bootout "gui/$(id -u)" "$AGENT" 2>/dev/null || true
    rm -f "$AGENT"
  else
    systemctl --user disable --now hew-warm-builds.timer 2>/dev/null || true
    rm -f "$UNITS/hew-warm-builds.service" "$UNITS/hew-warm-builds.timer"
    systemctl --user daemon-reload
  fi
  echo "Removed the hook and the nightly job."
  exit 0
fi

for tool in cargo node python3; do
  command -v "$tool" > /dev/null || die "$tool is not on PATH"
done

if [ "$(uname)" != Darwin ]; then
  systemctl --user show-environment > /dev/null \
    || die "systemd does not answer for this user; log in normally and run this again"
fi

cat > "$HOOK.new" <<'HOOK_END'
#!/bin/sh
# Installed by scripts/setup-warm-builds.sh. Git runs this after every
# checkout; the old commit is all zeros only for a new worktree or clone.
case "$1" in *[!0]*) exit 0 ;; esac
[ "$(git rev-parse --git-dir)" != "$(git rev-parse --git-common-dir)" ] || exit 0
[ -x scripts/clone-builds.py ] || exit 0
scripts/clone-builds.py >&2 || echo "This worktree has no build folders yet." >&2
exit 0
HOOK_END
chmod +x "$HOOK.new"
mv "$HOOK.new" "$HOOK"

if [ "$(uname)" = Darwin ]; then
  # Half the cores: the job shares the machine with whatever else runs.
  JOBS=$(( ($(sysctl -n hw.ncpu) + 1) / 2 ))
  LOG="$HOME/Library/Logs/hew-warm-builds.log"
  mkdir -p "$(dirname "$AGENT")" "$(dirname "$LOG")"
  python3 - "$AGENT" "$MAIN" "$AT" "$JOBS" "$PATH" "$LOG" <<'PLIST_END'
import plistlib, sys
agent, main, at, jobs, path, log = sys.argv[1:]
hour, minute = map(int, at.split(":"))
with open(agent, "wb") as f:
    plistlib.dump({
        "Label": "org.hew3d.warm-builds",
        "ProgramArguments": ["/bin/bash", f"{main}/scripts/warm-builds.sh"],
        "WorkingDirectory": main,
        "EnvironmentVariables": {"PATH": path, "CARGO_BUILD_JOBS": jobs},
        "StartCalendarInterval": {"Hour": hour, "Minute": minute},
        "Nice": 10,
        "LowPriorityIO": True,
        "StandardOutPath": log,
        "StandardErrorPath": log,
    }, f)
PLIST_END
  launchctl bootout "gui/$(id -u)" "$AGENT" 2>/dev/null || true
  launchctl bootstrap "gui/$(id -u)" "$AGENT"
  echo "Nightly log: $LOG"
else
  JOBS=$(( ($(nproc) + 1) / 2 ))
  mkdir -p "$UNITS"
  cat > "$UNITS/hew-warm-builds.service" <<UNIT_END
[Unit]
Description=Build Hew's main checkout for new worktrees to clone
ConditionPathExists=$MAIN/scripts/warm-builds.sh

[Service]
Type=oneshot
WorkingDirectory=$MAIN
Environment="PATH=${PATH//%/%%}" CARGO_BUILD_JOBS=$JOBS
ExecStart=/usr/bin/env bash scripts/warm-builds.sh
Nice=10
IOSchedulingClass=idle
UNIT_END
  cat > "$UNITS/hew-warm-builds.timer" <<UNIT_END
[Unit]
Description=Nightly build of Hew's main checkout

[Timer]
OnCalendar=*-*-* $AT:00
Persistent=true

[Install]
WantedBy=timers.target
UNIT_END
  systemctl --user daemon-reload
  systemctl --user enable --quiet hew-warm-builds.timer
  systemctl --user restart hew-warm-builds.timer
  loginctl enable-linger 2>/dev/null \
    || echo "Could not turn on lingering: the job runs only while you are logged in."
  echo "Nightly log: journalctl --user -u hew-warm-builds"
fi
echo "New worktrees of $MAIN now clone its build folders; it is rebuilt every night at $AT."
