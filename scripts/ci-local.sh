#!/usr/bin/env bash
#
# Run the gate's Linux jobs for one commit on this machine, each in its own
# container and its own shallow clone, and say whether the commit would land.
# Run it only when the maintainer asks.
#
#   scripts/ci-local.sh [options] [commit]      commit defaults to HEAD
#
#   --job <id>       run a job family or one instance, and what it needs
#                    (repeatable; no land verdict)
#   --list           print every instance with its class, platform and cpus
#   --no-mac         skip the macOS instance
#   --no-advisory    skip the advisory jobs
#   --budget N       CPUs the Linux instances may use together, from 8 (or the
#                    thread count, if lower) to the thread count, the default
#   --like-runner    imitate the pipeline's runners: a few instances at once,
#                    4 CPUs each, advisory jobs after the last gate instance
#   --jobs N         with --like-runner: instances at once, 1 to 6 (default 4)
#   --prune          delete the cache volumes and kept workspaces; alone
#
# A default run takes every thread of this machine: it is the machine's whole
# allowance of builds, and the script does not look for other builds. With
# nothing else building and warm build caches, a run on 24 threads took about
# 75 minutes for the gate jobs and 86 minutes in total; from empty caches it
# has not been measured. Expect much longer on a busy machine, which the run
# names at its start.
#
# Each instance gets the CPUs in its row's cpus column (4 if the commit's
# manifest has none), and starts when they fit in the budget, in manifest
# order. Advisory jobs start once every gate instance has started. One
# instance may run for 120 minutes, on the Mac too. That limit ends a hang;
# on a busy machine "fail (timeout)" does not mean a check failed.
#
# Exit: 0 passed, 1 a job failed, 2 usage or commit error, 3 no selected gate
# instance ran, 4 another run holds the lock, 5 setup failed, 130 interrupted.
#
# The manifest (scripts/ci/jobs.tsv), the job scripts, check-workflows.py and
# image.sh come from the commit under test; only this file is taken from the
# working tree. Uncommitted changes are never tested.
#
# CONTAINER_ENGINE picks the engine (default: podman). State lives under
# ${XDG_STATE_HOME:-$HOME/.local/state}/hew/ci-local. Needs bash 5, git,
# flock and python3 with PyYAML.
set -euo pipefail
# Caught rather than ignored, so that the programs this script starts get the
# default action back.
trap : PIPE
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE

ENGINE="${CONTAINER_ENGINE:-podman}"
STATE_ROOT="${XDG_STATE_HOME:-$HOME/.local/state}/hew/ci-local"
WS_PATH=/__w/hew/hew
# Cargo target directories a job may build into. Each instance gets a volume
# of its own on every one of them: "<volume prefix>:<path in the checkout>".
TARGETS=(
  target:target
  tauri-target:shells/tauri/src-tauri/target
  gate-target:crates/release-gate/target
)

# A message that cannot be written (the reader of a pipe went away, or the
# terminal closed) is lost, and never ends the run: containers would outlive it.
say() { printf 'ci-local: %s\n' "$*" >&2 2>/dev/null || :; }
die() { # <status> <message>
  local status="$1"
  shift
  say "$*"
  exit "$status"
}
usage_error() { die 2 "$* (see scripts/ci-local.sh --help)"; }
# Every engine call drops the lock's descriptor: a container monitor that
# outlives this script must not keep the lock.
engine() { "$ENGINE" "$@" 9>&-; }
# The host's thread count. The override exists for the self-test.
# Counted from the process's CPU affinity, as nproc does; unlike nproc in a
# container, it does not shrink to the container's own --cpus quota.
host_threads() {
  echo "${HEW_CI_THREADS:-$(python3 -c 'import os; print(len(os.sched_getaffinity(0)))')}"
}
# The one-minute load average, to one decimal place: HEW_CI_LOADAVG overrides
# the first field of /proc/loadavg. Prints nothing when neither is a number,
# and always succeeds, so a missing or odd value never ends the run.
host_load() {
  local value="${HEW_CI_LOADAVG:-}"
  if [ -z "$value" ]; then
    value="$(cut -d' ' -f1 /proc/loadavg 2>/dev/null || true)"
  fi
  if [[ $value =~ ^[0-9]+(\.[0-9]+)?$ ]]; then
    printf '%.1f\n' "$value"
  fi
  return 0
}

# ---- arguments -------------------------------------------------------------

LIST=0 NO_MAC=0 NO_ADVISORY=0 PRUNE=0 COMMIT="" COMMIT_SET=0
# An empty JOBS or BUDGET means the option was not given.
LIKE_RUNNER=0 FAST=0 JOBS="" BUDGET=""
NAMED=()
ARG_COUNT=$#
while [ $# -gt 0 ]; do
  case "$1" in
    --list) LIST=1 ;;
    --no-mac) NO_MAC=1 ;;
    --no-advisory) NO_ADVISORY=1 ;;
    --like-runner) LIKE_RUNNER=1 ;;
    --fast) FAST=1 ;;
    --budget)
      [ $# -ge 2 ] && [[ $2 =~ ^[0-9]{1,9}$ ]] || usage_error "--budget takes a number of CPUs"
      BUDGET=$((10#$2))
      shift
      ;;
    --prune) PRUNE=1 ;;
    --jobs)
      [ $# -ge 2 ] && [[ $2 =~ ^[1-6]$ ]] || usage_error "--jobs takes 1 to 6"
      JOBS="$2"
      shift
      ;;
    --job)
      [ $# -ge 2 ] || usage_error "--job takes a job id"
      NAMED+=("$2")
      shift
      ;;
    -h | --help)
      sed -n '2,/^set -/{/^#/s/^# \{0,1\}//p}' "${BASH_SOURCE[0]}"
      exit 0
      ;;
    -*) usage_error "unknown option $1" ;;
    *)
      [ "$COMMIT_SET" = 0 ] || usage_error "only one commit"
      [ -n "$1" ] || usage_error "the commit is an empty string"
      COMMIT="$1" COMMIT_SET=1
      ;;
  esac
  shift
done

# Errors in the mode come before --list and --prune act.
[ "$FAST" = 0 ] || usage_error "--fast was removed; the default run is unlimited by slots." \
  "Use --like-runner for 4-CPU jobs"
[ -z "$BUDGET" ] || [ "$LIKE_RUNNER" = 0 ] \
  || usage_error "--budget and --like-runner cannot be combined"
[ -z "$JOBS" ] || [ "$LIKE_RUNNER" = 1 ] || usage_error "--jobs needs --like-runner"
THREADS="$(host_threads)"
if [ -n "$BUDGET" ]; then
  lowest=$((THREADS < 8 ? THREADS : 8))
  [ "$BUDGET" -ge "$lowest" ] && [ "$BUDGET" -le "$THREADS" ] \
    || usage_error "--budget takes $lowest to $THREADS on this machine"
fi
BUDGET="${BUDGET:-$THREADS}"
JOBS="${JOBS:-4}"
# Seconds one instance may run, in every mode. The override exists for the
# self-test. A value that is not 1 to 7 digits of seconds, or is zero, warns
# and falls back to the 120-minute default.
LIMIT_SECONDS=7200
case "${HEW_CI_LIMIT_SECONDS:-}" in
  "") ;;
  *)
    if [[ $HEW_CI_LIMIT_SECONDS =~ ^[0-9]{1,7}$ ]] && [ $((10#$HEW_CI_LIMIT_SECONDS)) -gt 0 ]; then
      LIMIT_SECONDS=$((10#$HEW_CI_LIMIT_SECONDS))
    else
      say "HEW_CI_LIMIT_SECONDS must be 1 to 9999999 seconds; using 7200"
    fi
    ;;
esac
[ "$PRUNE" = 0 ] || [ "$ARG_COUNT" = 1 ] || usage_error "--prune takes no other argument"

# ---- lock ------------------------------------------------------------------

take_lock() { # <what this run is testing>
  mkdir -p "$STATE_ROOT" || die 5 "cannot create $STATE_ROOT"
  exec 9>>"$STATE_ROOT/lock"
  if ! flock -n 9; then
    die 4 "another run holds the lock: $(cat "$STATE_ROOT/lock")"
  fi
  printf '%s, pid %s\n' "$1" "$$" >"$STATE_ROOT/lock"
}

# Remove a directory this script made. Job output may hold read-only folders.
remove_tree() {
  [ -e "$1" ] || return 0
  chmod -R u+w "$1" 2>/dev/null || true
  rm -rf -- "${1:?}" || say "could not remove $1"
}

# ---- Mac leg (package A5) --------------------------------------------------

# The ssh destination: the environment, else the settings file, which is read
# and never sourced.
mac_destination() {
  if [ -n "${HEW_CI_MAC:-}" ]; then
    printf '%s\n' "$HEW_CI_MAC"
    return 0
  fi
  local file="${XDG_CONFIG_HOME:-$HOME/.config}/hew/ci-local.env"
  [ -f "$file" ] || return 0
  sed -n '/^HEW_CI_MAC=/{s/^HEW_CI_MAC=//;s/[[:space:]]*$//;s/^"\(.*\)"$/\1/;p;q}' "$file"
}

# Every ssh call. A dead connection is noticed by the keep-alives, so the leg
# ends as "connection lost" and does not hang.
MAC_SSH=(ssh -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=accept-new
  -o ServerAliveInterval=15 -o ServerAliveCountMax=4)
mac_ssh() { # <remote command>
  "${MAC_SSH[@]}" -- "$MAC_DEST" "$1" 9>&-
}

# A script as one command for the Mac's login shell, whatever shell ssh starts.
mac_command() { # <bash script>
  local quoted
  quoted="$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
  printf "exec bash -l -c '%s'" "$quoted"
}

# The run's temp directory on the Mac. Its name is chosen here, so that an
# interrupt can find it.
mac_temp() { # <index>
  printf 'd="${TMPDIR:-/tmp}"; d="${d%%/}/hew-ci-local.%s-%s"\n' "$RUN_ID" "${SAFE[$1]}"
}

# Stop the leg of instance $1 on the Mac and delete its temp directory. Closing
# the connection alone leaves the job running there.
mac_stop() {
  local script
  script="$(mac_temp "$1")"'
[ -d "$d" ] || exit 0
if [ -f "$d/job.pid" ]; then
  job="$(cat "$d/job.pid")"
  kill -TERM -- "-$job" 2>/dev/null
  for ((i = 0; i < 50; i++)); do
    kill -0 -- "-$job" 2>/dev/null || break
    sleep 0.1
  done
  kill -KILL -- "-$job" 2>/dev/null
fi
if [ -f "$d/shell.pid" ]; then kill -TERM "$(cat "$d/shell.pid")" 2>/dev/null; fi
rm -rf "$d"'
  mac_ssh "$(mac_command "$script")" </dev/null >/dev/null 2>&1 \
    || say "could not stop the job on the Mac"
}

# The macOS leg (design D34), for instance $1, with the destination in
# MAC_DEST. Runs in the background beside the Linux jobs and reports with
# finish_instance, like run_instance.
mac_leg() {
  local i="$1" start=$SECONDS
  local ws="$RUN/ws/${SAFE[$1]}" dir="$RUN/inst/${SAFE[$1]}" log="$RUN/logs/${SAFE[$1]}.log"
  local script args="" client deadline status code timed_out=0 error state tar_status
  mkdir -p "$dir"
  : >"$log"

  if ! clone_commit "$ws" >>"$log" 2>&1; then
    finish_instance "$i" "fail (checkout)" $((SECONDS - start))
    return
  fi
  echo "shallow checkout: $(git -C "$ws" rev-parse --is-shallow-repository)" >>"$log"
  if [ "${ARGS[i]}" != - ]; then args=" ${ARGS[i]}"; fi

  # The job gets a process group of its own (set -m), so mac_stop can end all
  # of it. tar -m stamps the files with the Mac's clock, which is the one the
  # kept build cache was stamped with.
  script="$(mac_temp "$i")"'
for name in $(compgen -e); do
  case "$name" in HEW_* | CARGO_* | CI | RUSTFLAGS) unset "$name" ;; esac
done
export CARGO_TARGET_DIR="$HOME/Library/Caches/hew-ci-local/target"
exec 2>&1
mkdir "$d" || exit 1
finish() {
  status=$?
  trap - EXIT
  cd /
  rm -rf "$d"
  printf "\nci-local-exit:%s\n" "$status"
}
trap finish EXIT
trap "exit 130" HUP INT TERM
echo "$$" >"$d/shell.pid"
echo ci-local-started
mkdir "$d/src" && tar -xmf - -C "$d/src" && cd "$d/src" || exit 1
set -m
bash scripts/ci/jobs/'"${FAM[i]}.sh$args"' </dev/null &
echo "$!" >"$d/job.pid"
wait "$!"'

  : >"$dir/ssh.err"
  rm -f "$dir/tar.failed"
  # ssh is the pipeline's last command, not a function, so that $! is ssh
  # itself and killing it closes the connection.
  { tar -C "$ws" -cf - . 2>>"$log" || echo "$?" >"$dir/tar.failed"; } \
    | "${MAC_SSH[@]}" -- "$MAC_DEST" "$(mac_command "$script")" >>"$log" 2>"$dir/ssh.err" 9>&- &
  client=$!
  echo "$client" >"$dir/client.pid"
  deadline=$((SECONDS + LIMIT_SECONDS))
  while kill -0 "$client" 2>/dev/null; do
    if [ "$SECONDS" -ge "$deadline" ]; then
      timed_out=1
      kill -TERM "$client" 2>/dev/null || true
      mac_stop "$i" 2>>"$log"
      break
    fi
    sleep 0.2
  done
  status=0
  wait "$client" || status=$?
  cat "$dir/ssh.err" >>"$log"

  code="$(sed -n 's/^ci-local-exit:\([0-9][0-9]*\)$/\1/p' "$log" | tail -n 1)"
  tar_status="$(cat "$dir/tar.failed" 2>/dev/null || true)"
  if [ "$timed_out" = 1 ]; then
    state="fail (timeout)"
  elif [ -n "$code" ] && [ -n "$tar_status" ]; then
    # The job ran on an incomplete checkout: its result says nothing.
    state="not run (ssh: could not send the checkout, tar exit status $tar_status)"
  elif [ "$code" = 0 ]; then
    state="pass"
  elif [ -n "$code" ]; then
    state="fail"
  elif grep -q '^ci-local-started$' "$log"; then
    state="not run (ssh: connection lost)"
    # The job may still run on the Mac, and its temp directory is there.
    mac_stop "$i" 2>>"$log"
  else
    error="$(grep -v -e '^Warning:' -e '^[[:space:]]*$' "$dir/ssh.err" | tail -n 1 | tr -d '\r' | tr '\t' ' ' || true)"
    state="not run (ssh: ${error#ssh: })"
    [ -n "$error" ] || state="not run (ssh: exit status $status)"
  fi
  finish_instance "$i" "$state" $((SECONDS - start))
}

# --prune deletes the Mac's cache directory. Without a destination there is
# none to delete.
mac_prune() {
  MAC_DEST="$(mac_destination)"
  [ -n "$MAC_DEST" ] || return 0
  if ! mac_ssh "$(mac_command 'rm -rf "$HOME/Library/Caches/hew-ci-local"')" </dev/null >/dev/null; then
    say "could not delete the cache directory on the Mac"
    return 1
  fi
}

# ---- prune -----------------------------------------------------------------

if [ "$PRUNE" = 1 ]; then
  command -v "$ENGINE" >/dev/null 2>&1 || die 5 "no container engine: $ENGINE"
  take_lock "--prune"
  volumes="$(engine volume ls --format '{{.Name}}')" || die 5 "$ENGINE volume ls failed"
  status=0
  for volume in $volumes; do
    case "$volume" in
      hew-ci-*) engine volume rm -f "$volume" >/dev/null || status=5 ;;
    esac
  done
  for dir in "$STATE_ROOT"/*/ws "$STATE_ROOT"/*/tree "$STATE_ROOT"/*/inst/*/home; do
    remove_tree "$dir"
  done
  mac_prune || status=5
  exit "$status"
fi

# ---- commit and manifest ---------------------------------------------------

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SHA="$(git -C "$REPO" rev-parse -q --verify "${COMMIT:-HEAD}^{commit}")" \
  || die 2 "not a commit in this repository: ${COMMIT:-HEAD}"
COMMON="$(git -C "$REPO" rev-parse --path-format=absolute --git-common-dir)" \
  || die 2 "cannot find the git directory of $REPO"
git -C "$REPO" cat-file -e "$SHA:scripts/ci/jobs.tsv" 2>/dev/null \
  || die 2 "commit ${SHA:0:12} has no scripts/ci/jobs.tsv"

# One line per instance, fields separated by tabs, "-" for none:
# family, instance, class, platform, needs, arguments, reads, writes,
# options, checkout, cpus. A manifest with no cpus column has 4 for every row.
expand_manifest() {
  git -C "$REPO" show "$SHA:scripts/ci/jobs.tsv" | python3 -c '
import csv, itertools, re, sys
targets = sys.argv[1:]
rows = list(csv.DictReader(sys.stdin, delimiter="\t", quoting=csv.QUOTE_NONE))
word = re.compile(r"^[A-Za-z0-9_.-]+$")
for row in rows:
    family = row["id"]
    matrix = []
    if row["matrix"] != "-":
        matrix = [part.split("=", 1)[1].split(",") for part in row["matrix"].split(";")]
    for spec in (row["reads"], row["writes"]):
        for item in ([] if spec == "-" else spec.split(",")):
            name, path = item.split(":", 1)
            parts = path.split("/")
            if not word.match(name) or path.startswith("/") or ".." in parts \
                    or "" in parts or "." in parts or path in targets:
                sys.exit(f"jobs.tsv: {family}: bad artifact {item!r}")
    platforms = row["platforms"].split(",")
    cpus = row.get("cpus", "4")
    # The same rule as check-workflows.py: 1 to 64, no leading zero.
    if not (re.fullmatch(r"[1-9][0-9]?", cpus or "") and int(cpus) <= 64):
        sys.exit(f"jobs.tsv: {family}: bad cpus {cpus!r}")
    for values in itertools.product(*matrix):
        for value in (family,) + values:
            if not word.match(value):
                sys.exit(f"jobs.tsv: {family}: bad id or matrix value {value!r}")
        for platform in platforms:
            shown = list(values) + ([platform] if len(platforms) > 1 else [])
            instance = family + (f"[{chr(44).join(shown)}]" if shown else "")
            print(family, instance, row["class"], platform, row["needs"],
                  " ".join(values) or "-", row["reads"], row["writes"],
                  row["options"], row["checkout"], int(cpus), sep="\t")
' "${TARGETS[@]#*:}"
}

MANIFEST="$(expand_manifest)" || die 5 "cannot read scripts/ci/jobs.tsv of ${SHA:0:12}"

FAM=() ID=() CLS=() PLAT=() NEEDS=() ARGS=() READS=() WRITES=() OPTS=() CHK=()
SAFE=() CPUS=()
while IFS=$'\t' read -r f id cls plat needs args reads writes opts chk cpus; do
  [ -n "$f" ] || continue
  FAM+=("$f") ID+=("$id") CLS+=("$cls") PLAT+=("$plat") NEEDS+=("$needs")
  ARGS+=("$args") READS+=("$reads") WRITES+=("$writes") OPTS+=("$opts") CHK+=("$chk")
  CPUS+=("$cpus")
  # Container and volume names cannot hold the brackets and commas of an id.
  safe="${id//[^a-zA-Z0-9_.-]/_}"
  SAFE+=("${safe%_}")
done <<<"$MANIFEST"
COUNT=${#ID[@]}

# Under --like-runner every container gets 4 CPUs, as on the runners; --list
# shows what the run gives.
if [ "$LIKE_RUNNER" = 1 ]; then
  for ((i = 0; i < COUNT; i++)); do CPUS[i]=4; done
fi

if [ "$LIST" = 1 ]; then
  for ((i = 0; i < COUNT; i++)); do
    printf '%-36s %-9s %-8s %s\n' "${ID[i]}" "${CLS[i]}" "${PLAT[i]}" "${CPUS[i]}"
  done
  exit 0
fi

# ---- selection -------------------------------------------------------------

SEL=() RES=()
for ((i = 0; i < COUNT; i++)); do
  SEL[i]=0 RES[i]=""
  if [ ${#NAMED[@]} = 0 ] && [ "${CLS[i]}" != manual ]; then SEL[i]=1; fi
done

# NAMED_GATE: whether --job named a gate instance.
NAMED_IDX=() NAMED_GATE=0
for name in ${NAMED[@]+"${NAMED[@]}"}; do
  found=0
  for ((i = 0; i < COUNT; i++)); do
    [ "$name" = "${ID[i]}" ] || [ "$name" = "${FAM[i]}" ] || continue
    found=1
    SEL[i]=1
    NAMED_IDX+=("$i")
    [ "${CLS[i]}" != gate ] || NAMED_GATE=1
    if [ "${CLS[i]}" = advisory ] && [ "$NO_ADVISORY" = 1 ]; then
      usage_error "--job $name is advisory, and --no-advisory skips it"
    fi
  done
  [ "$found" = 1 ] || usage_error "no job $name in scripts/ci/jobs.tsv; the ids are ${ID[*]}"
done

# Add what the selected rows need.
changed=1
while [ "$changed" = 1 ]; do
  changed=0
  for ((i = 0; i < COUNT; i++)); do
    [ "${SEL[i]}" = 1 ] && [ "${NEEDS[i]}" != - ] || continue
    for ((j = 0; j < COUNT; j++)); do
      [ "${SEL[j]}" = 0 ] && [[ ",${NEEDS[i]}," == *",${FAM[j]},"* ]] || continue
      SEL[j]=1
      changed=1
    done
  done
done

# What can be decided before anything runs.
MAC_DEST="$(mac_destination)"
for ((i = 0; i < COUNT; i++)); do
  if [ "${PLAT[i]}" = windows ]; then
    RES[i]="not run (no Windows machine)"
  elif [ "${CLS[i]}" = advisory ] && [ "$NO_ADVISORY" = 1 ]; then
    RES[i]="not run (--no-advisory)"
  elif [ "${SEL[i]}" = 0 ]; then
    RES[i]="not run (not selected)"
  elif [ "${PLAT[i]}" = macos ] && [ "$NO_MAC" = 1 ]; then
    RES[i]="not run (--no-mac)"
  elif [ "${PLAT[i]}" = macos ] && [ -z "$MAC_DEST" ]; then
    RES[i]="not run (HEW_CI_MAC not set)"
  fi
done

# ---- setup -----------------------------------------------------------------

take_lock "commit $SHA"

if [ -n "$(git -C "$REPO" status --porcelain)" ]; then
  say "warning: uncommitted changes are not tested; testing commit ${SHA:0:12}"
fi

RUN="$STATE_ROOT/${SHA:0:7}-$(date +%Y%m%d-%H%M%S)-$$"
RUN_ID="${SHA:0:7}-$(date +%H%M%S)-$$"
TREE="$RUN/tree"
mkdir -p "$RUN/logs" "$RUN/artifacts" "$RUN/inst" "$RUN/ws" \
  || die 5 "cannot create $RUN"

RUNNING=() PIDS=()

container_name() { echo "hew-ci-$RUN_ID-${SAFE[$1]}"; }

# Stop every container by name and the job on the Mac, remove what an unfinished instance left, and
# leave without a verdict.
on_signal() {
  trap '' INT TERM HUP
  local i name client tries state
  for i in ${RUNNING[@]+"${RUNNING[@]}"}; do
    kill -TERM "${PIDS[i]}" 2>/dev/null || true
  done
  for i in ${RUNNING[@]+"${RUNNING[@]}"}; do
    if [ "${PLAT[i]}" = macos ]; then
      client="$(cat "$RUN/inst/${SAFE[i]}/client.pid" 2>/dev/null || true)"
      [ -z "$client" ] || kill -TERM "$client" 2>/dev/null || true
      mac_stop "$i"
      remove_tree "$RUN/ws/${SAFE[i]}"
      continue
    fi
    name="$(container_name "$i")"
    engine kill "$name" >/dev/null 2>&1 || true
    engine rm -f -t 0 --ignore "$name" >/dev/null 2>&1 || true
    # A client that had not created its container yet can still do so.
    client="$(cat "$RUN/inst/${SAFE[i]}/client.pid" 2>/dev/null || true)"
    if [ -n "$client" ]; then
      for ((tries = 0; tries < 30; tries++)); do
        kill -0 "$client" 2>/dev/null || break
        sleep 0.1
      done
      kill -KILL "$client" 2>/dev/null || true
      engine rm -f -t 0 --ignore "$name" >/dev/null 2>&1 || true
    fi
    remove_tree "$RUN/ws/${SAFE[i]}"
  done
  # summary.tsv must not show a killed instance as running.
  for i in ${RUNNING[@]+"${RUNNING[@]}"}; do
    state=""
    if [ -f "$RUN/inst/${SAFE[i]}/result" ]; then
      IFS=$'\t' read -r state _ <"$RUN/inst/${SAFE[i]}/result" || true
    fi
    RES[i]="${state:-interrupted}"
    ENDED[i]=$SECONDS
  done
  for ((i = 0; i < COUNT; i++)); do
    [ -n "${RES[i]}" ] || RES[i]="not run (interrupted)"
  done
  # Not defined yet when the signal comes before the schedule starts.
  if declare -F write_summary >/dev/null; then write_summary; fi
  say "interrupted"
  exit 130
}
trap on_signal INT TERM HUP
trap 'remove_tree "$TREE"' EXIT

clone_commit() { # <directory>
  git init -q "$1" \
    && git -C "$1" fetch -q --depth 1 "file://$COMMON" "$SHA" \
    && git -C "$1" -c advice.detachedHead=false checkout -q FETCH_HEAD
}

command -v "$ENGINE" >/dev/null 2>&1 || die 5 "no container engine: $ENGINE"
clone_commit "$TREE" 9>&- || die 5 "cannot check out ${SHA:0:12}"

# The workflows and the manifest must agree, whatever --job names.
(cd "$TREE" && python3 -B scripts/ci/check-workflows.py) >&2 9>&- \
  || die 5 "scripts/ci/check-workflows.py failed on ${SHA:0:12}"

# An instance larger than the budget gets the whole budget. Each one that
# will run is named, so a run on fewer CPUs than its manifest says is plain.
if [ "$LIKE_RUNNER" = 0 ]; then
  for ((i = 0; i < COUNT; i++)); do
    [ "${CPUS[i]}" -gt "$BUDGET" ] || continue
    if [ -z "${RES[i]}" ] && [ "${PLAT[i]}" = linux ]; then
      say "${ID[i]}: ${CPUS[i]} CPUs in the manifest, clipped to $BUDGET by the budget"
    fi
    CPUS[i]=$BUDGET
  done
fi

REF=""
NEEDS_IMAGE=0 IMAGE_SECONDS=0
for ((i = 0; i < COUNT; i++)); do
  if [ -z "${RES[i]}" ] && [ "${PLAT[i]}" = linux ]; then NEEDS_IMAGE=1; fi
done
if [ "$NEEDS_IMAGE" = 1 ]; then
  image_start=$SECONDS
  REF="$(CONTAINER_ENGINE="$ENGINE" bash "$TREE/scripts/ci/image.sh" ref 9>&-)" \
    || die 5 "scripts/ci/image.sh ref failed"
  # An empty auth file: the pull is anonymous whatever this user is logged
  # in to.
  echo '{}' >"$RUN/auth.json"
  if ! engine pull --authfile "$RUN/auth.json" -q "$REF" >"$RUN/logs/image-pull.log" 2>&1; then
    say "cannot pull $REF; building it (log: $RUN/logs/image-build.log)"
    if ! CONTAINER_ENGINE="$ENGINE" bash "$TREE/scripts/ci/image.sh" build \
      >"$RUN/logs/image-build.log" 2>&1 9>&-; then
      tail -n 20 "$RUN/logs/image-build.log" >&2
      die 5 "scripts/ci/image.sh build failed; log: $RUN/logs/image-build.log"
    fi
    echo "image: built locally, not the published image" 2>/dev/null || :
  fi
  IMAGE_SECONDS=$((SECONDS - image_start))
fi
# The run's clock starts here: the lock is held and the image is ready.
T0=$SECONDS

PREVIOUS_TAG="$(git -C "$REPO" show "$SHA:crates/release-gate/previous-release.txt" 2>/dev/null \
  | awk 'NR == 1 { print $1 }' || true)"
remove_tree "$TREE"

# Cargo locks its shared registry with files beside it, not inside it. One
# file on the host, mounted into every container, keeps that lock shared.
CARGO_LOCKS=(.package-cache .package-cache-mutate)
mkdir -p "$STATE_ROOT/cargo-locks"
for lock in "${CARGO_LOCKS[@]}"; do : >>"$STATE_ROOT/cargo-locks/$lock"; done

# The shared caches exist before several containers ask for them at once.
SHARED_VOLUMES=(
  cargo-registry:/opt/cargo/registry
  cargo-git:/opt/cargo/git
  pnpm-store:/opt/pnpm-store
  npm-cache:/opt/npm-cache
)
if [ "$NEEDS_IMAGE" = 1 ]; then
  for volume in "${SHARED_VOLUMES[@]}"; do
    engine volume create --ignore "hew-ci-${volume%%:*}" >/dev/null \
      || die 5 "$ENGINE volume create hew-ci-${volume%%:*} failed"
  done
fi

# Every artifact path any job writes under a cargo target directory: a
# volume keeps it from one run to the next, so it is deleted before each job.
VOLUME_ARTIFACTS=()
for ((i = 0; i < COUNT; i++)); do
  [ "${WRITES[i]}" != - ] || continue
  IFS=, read -ra items <<<"${WRITES[i]}"
  for item in "${items[@]}"; do
    for target in "${TARGETS[@]}"; do
      if [[ ${item#*:} == "${target#*:}"/* ]]; then VOLUME_ARTIFACTS+=("${item#*:}"); fi
    done
  done
done

# ---- one instance ----------------------------------------------------------

finish_instance() { # <index> <state> [seconds]
  local dir="$RUN/inst/${SAFE[$1]}"
  mkdir -p "$dir"
  printf '%s\t%s\n' "$2" "${3:-}" >"$dir/result.tmp"
  mv "$dir/result.tmp" "$dir/result"
}

# Where a path of the checkout really is: in the workspace, or in the volume
# mounted over it. Reads MOUNTS, set by run_instance.
host_path() { # <workspace> <path in the checkout>
  local t path
  for t in "${!TARGETS[@]}"; do
    path="${TARGETS[t]#*:}"
    if [[ $2 == "$path"/* ]]; then
      echo "${MOUNTS[t]}/${2#"$path"/}"
      return
    fi
  done
  echo "$1/$2"
}

fetch_previous_tag() { # <workspace>
  local spec="refs/tags/$PREVIOUS_TAG:refs/tags/$PREVIOUS_TAG" url
  [ -n "$PREVIOUS_TAG" ] || return 1
  git -C "$1" fetch -q --depth 1 "file://$COMMON" "$spec" && return 0
  url="$(git -C "$REPO" remote get-url origin)" || return 1
  # A path gets file://, without which git ignores --depth.
  if [[ $url != *:* ]] && [ -d "$(cd "$REPO" && realpath -m "$url")" ]; then
    url="file://$(cd "$REPO" && realpath -m "$url")"
  fi
  GIT_TERMINAL_PROMPT=0 git -C "$1" fetch -q --depth 1 "$url" "$spec"
}

run_instance() { # <index>; runs in a background subshell
  local i="$1" start=$SECONDS safe="${SAFE[$1]}"
  local ws="$RUN/ws/${SAFE[$1]}" dir="$RUN/inst/${SAFE[$1]}" log="$RUN/logs/${SAFE[$1]}.log"
  local name item path dest t volume state status timed_out oom client deadline note
  local items=() cmd=() extra=()
  MOUNTS=()
  name="$(container_name "$i")"
  mkdir -p "$dir/out" "$dir/home"
  : >"$log"

  if ! clone_commit "$ws" >>"$log" 2>&1; then
    finish_instance "$i" "fail (checkout)" $((SECONDS - start))
    return
  fi
  echo "shallow checkout: $(git -C "$ws" rev-parse --is-shallow-repository)" >>"$log"
  if [ "${CHK[i]}" = tags ] && ! fetch_previous_tag "$ws" >>"$log" 2>&1; then
    finish_instance "$i" "not run (previous-release tag ${PREVIOUS_TAG:-unnamed} not found)"
    return
  fi

  for t in "${!TARGETS[@]}"; do
    volume="hew-ci-${TARGETS[t]%%:*}-$safe"
    # The mount point must exist in the checkout: the volume then belongs to
    # the job's user, and the directory to the host user.
    mkdir -p "$ws/${TARGETS[t]#*:}"
    engine volume create --ignore "$volume" >>"$log" 2>&1
    MOUNTS[t]="$(engine volume inspect --format '{{.Mountpoint}}' "$volume" 2>>"$log")"
    [ -d "${MOUNTS[t]}" ]
    extra+=(-v "$volume:$WS_PATH/${TARGETS[t]#*:}")
  done
  for path in ${VOLUME_ARTIFACTS[@]+"${VOLUME_ARTIFACTS[@]}"}; do
    dest="$(host_path "$ws" "$path")"
    rm -rf -- "${dest:?}"
  done
  if [ "${READS[i]}" != - ]; then
    IFS=, read -ra items <<<"${READS[i]}"
    for item in "${items[@]}"; do
      if [ ! -e "$RUN/artifacts/${item%%:*}" ]; then
        finish_instance "$i" "fail (missing artifact ${item%%:*})" $((SECONDS - start))
        return
      fi
      dest="$(host_path "$ws" "${item#*:}")"
      rm -rf -- "${dest:?}"
      mkdir -p "$(dirname "$dest")"
      # Without -p: fresh modification times, as download-artifact gives.
      cp -R "$RUN/artifacts/${item%%:*}" "$dest"
    done
  fi

  cmd=("$ENGINE" run --name "$name"
    --userns=keep-id:uid=1001,gid=1001 --user 1001:1001)
  cmd+=(--cpus "${CPUS[i]}" --memory 16g)
  if [ "${OPTS[i]}" != - ]; then
    read -ra items <<<"${OPTS[i]}"
    cmd+=("${items[@]}")
  fi
  cmd+=(-e CI=true -e HOME=/github/home -e HEW_CI_OUT=/__w/out
    -v "$ws:$WS_PATH:Z" -v "$dir/out:/__w/out:Z" -v "$dir/home:/github/home:Z")
  for item in "${SHARED_VOLUMES[@]}"; do cmd+=(-v "hew-ci-$item"); done
  for item in "${CARGO_LOCKS[@]}"; do
    cmd+=(-v "$STATE_ROOT/cargo-locks/$item:/opt/cargo/$item:z")
  done
  cmd+=("${extra[@]}" -w "$WS_PATH" "$REF" bash "scripts/ci/jobs/${FAM[i]}.sh")
  if [ "${ARGS[i]}" != - ]; then
    read -ra items <<<"${ARGS[i]}"
    cmd+=("${items[@]}")
  fi

  "${cmd[@]}" >>"$log" 2>&1 &
  client=$!
  echo "$client" >"$dir/client.pid"
  timed_out=0
  deadline=$((SECONDS + LIMIT_SECONDS))
  while kill -0 "$client" 2>/dev/null; do
    if [ "$SECONDS" -ge "$deadline" ]; then
      timed_out=1
      engine kill "$name" >>"$log" 2>&1 || true
      # A client that has no container yet (still pulling, say) ends only by
      # its own signal, as in on_signal.
      if [ "$SECONDS" -ge $((deadline + 3)) ]; then
        kill -KILL "$client" 2>/dev/null || true
      else
        kill -TERM "$client" 2>/dev/null || true
      fi
      sleep 1
    else
      sleep 0.2
    fi
  done
  status=0
  wait "$client" || status=$?

  oom="$(engine inspect --format '{{.State.OOMKilled}}' "$name" 2>/dev/null || echo gone)"
  engine rm -f --ignore "$name" >>"$log" 2>&1 || true

  if [ "$timed_out" = 1 ]; then
    state="fail (timeout)"
  elif [ "$oom" = true ]; then
    state="fail (oom)"
  elif [ "$status" != 0 ] && [ "$oom" = gone ]; then
    state="fail (container did not start)"
  elif [ "$status" != 0 ]; then
    state="fail"
  else
    state="pass"
    if [ "${WRITES[i]}" != - ]; then
      IFS=, read -ra items <<<"${WRITES[i]}"
      for item in "${items[@]}"; do
        path="$(host_path "$ws" "${item#*:}")"
        if [ ! -e "$path" ] || [ -z "$(find "$path" ! -type d -print -quit)" ]; then
          state="fail (missing artifact ${item%%:*})"
          break
        fi
      done
      if [ "$state" = pass ]; then
        for item in "${items[@]}"; do
          path="$(host_path "$ws" "${item#*:}")"
          rm -rf -- "${RUN:?}/artifacts/${item%%:*}"
          cp -a "$path" "$RUN/artifacts/${item%%:*}"
        done
      fi
    fi
    note=""
    if [ -f "$dir/out/notes.txt" ]; then note="$(head -n 1 "$dir/out/notes.txt" | tr '\t' ' ')"; fi
    if [ "$state" = pass ] && [ -n "$note" ]; then state="pass (note: $note)"; fi
  fi
  finish_instance "$i" "$state" $((SECONDS - start))
}

# ---- scheduling ------------------------------------------------------------

duration() { # <seconds>
  if [ "$1" -ge 60 ]; then
    printf '%dm%02ds' $(($1 / 60)) $(($1 % 60))
  else
    printf '%ds' "$1"
  fi
}

# Whether instance $1 can start: "ready", "wait", or the instance it needs
# that did not pass.
readiness() {
  local i="$1" j waiting=0
  if [ "${NEEDS[i]}" != - ]; then
    for ((j = 0; j < COUNT; j++)); do
      [[ ",${NEEDS[i]}," == *",${FAM[j]},"* ]] || continue
      case "${RES[j]}" in
        pass*) ;;
        "") waiting=1 ;;
        *)
          echo "${ID[j]}"
          return
          ;;
      esac
    done
  fi
  # Advisory rows start once every gate row has a result or has started;
  # like the runners, only once every one has a result.
  if [ "${CLS[i]}" = advisory ]; then
    for ((j = 0; j < COUNT; j++)); do
      [ "${CLS[j]}" = gate ] && [ -z "${RES[j]}" ] || continue
      if [ "$LIKE_RUNNER" = 1 ] || [ -z "${STARTED[j]:-}" ]; then waiting=1; fi
    done
  fi
  if [ "$waiting" = 1 ]; then echo wait; else echo ready; fi
}

DUR=() STARTED=()
# Start and end of each instance on this shell's clock, for summary.tsv.
BEGAN=() ENDED=()
# Running Linux instances and the CPUs they hold. The Mac leg counts toward
# neither --jobs nor the budget.
BUSY=0 USED=0

# One line per instance, "-" for what does not exist yet. Times are whole
# seconds since T0.
write_summary() {
  local i state began ran cpus
  {
    printf 'instance\tclass\tstate\tstart\tduration\tcpus\n'
    for ((i = 0; i < COUNT; i++)); do
      state="${RES[i]}" began=- ran=- cpus=-
      if [ -n "${BEGAN[i]:-}" ]; then
        began=$((BEGAN[i] - T0))
        [ -z "${ENDED[i]:-}" ] || ran=$((ENDED[i] - BEGAN[i]))
        state="${state:-running}"
      fi
      [ "${PLAT[i]}" != linux ] || cpus="${CPUS[i]}"
      printf '%s\t%s\t%s\t%s\t%s\t%s\n' \
        "${ID[i]}" "${CLS[i]}" "${state:-waiting}" "$began" "$ran" "$cpus"
    done
  } >"$RUN/summary.tmp" && mv "$RUN/summary.tmp" "$RUN/summary.tsv" \
    || say "could not write $RUN/summary.tsv"
}

# Instances are tried in manifest order; one that does not fit is passed over.
start_ready() {
  local i ready progress=1
  while [ "$progress" = 1 ]; do
    progress=0
    for ((i = 0; i < COUNT; i++)); do
      [ -z "${RES[i]}" ] && [ -z "${STARTED[i]:-}" ] || continue
      ready="$(readiness "$i")"
      case "$ready" in
        wait) continue ;;
        ready) ;;
        *)
          RES[i]="not run (needs $ready)"
          progress=1
          continue
          ;;
      esac
      if [ "${PLAT[i]}" = macos ]; then
        BEGAN[i]=$SECONDS
        (trap : PIPE && mac_leg "$i") 9>&- &
      else
        if [ "$LIKE_RUNNER" = 1 ]; then
          [ "$BUSY" -lt "$JOBS" ] || continue
        else
          [ $((USED + CPUS[i])) -le "$BUDGET" ] || continue
        fi
        BUSY=$((BUSY + 1))
        USED=$((USED + CPUS[i]))
        BEGAN[i]=$SECONDS
        (trap : PIPE && run_instance "$i") 9>&- &
      fi
      PIDS[i]=$!
      STARTED[i]=1
      # An advisory row earlier in the manifest may have waited for this one.
      progress=1
      RUNNING+=("$i")
      say "started ${ID[i]}"
    done
  done
  write_summary
}

harvest() {
  local i still=() result state seconds
  for i in ${RUNNING[@]+"${RUNNING[@]}"}; do
    result="$RUN/inst/${SAFE[i]}/result"
    if [ ! -f "$result" ] && kill -0 "${PIDS[i]}" 2>/dev/null; then
      still+=("$i")
      continue
    fi
    wait "${PIDS[i]}" 2>/dev/null || true
    state="fail (ci-local error)" seconds=""
    if [ -f "$result" ]; then IFS=$'\t' read -r state seconds <"$result" || true; fi
    RES[i]="$state"
    DUR[i]="$seconds"
    ENDED[i]=$SECONDS
    if [ "${PLAT[i]}" = linux ]; then
      BUSY=$((BUSY - 1))
      USED=$((USED - CPUS[i]))
      engine rm -f --ignore "$(container_name "$i")" >/dev/null 2>&1 || true
    fi
    # A failed instance and a manual one keep their workspace.
    if [ "${CLS[i]}" != manual ] && [[ $state != fail* ]]; then
      remove_tree "$RUN/ws/${SAFE[i]}"
      remove_tree "$RUN/inst/${SAFE[i]}/home"
    fi
    say "${ID[i]}: $state${seconds:+ ($(duration "$seconds"))}"
  done
  RUNNING=(${still[@]+"${still[@]}"})
  write_summary
}

LOAD_START="$(host_load)"
if [ "$LIKE_RUNNER" = 1 ]; then
  say "like the runners: $JOBS at once, 4 CPUs each"
fi
say "budget $BUDGET threads"
if [ -n "$LOAD_START" ] \
  && awk -v l="$LOAD_START" -v t="$THREADS" 'BEGIN { exit !(l > t / 2) }'; then
  say "this machine is busy (load $LOAD_START on $THREADS threads); instances will run slow and may reach the $((LIMIT_SECONDS / 60))-minute limit"
fi
while true; do
  start_ready
  [ ${#RUNNING[@]} -gt 0 ] || break
  wait -n 2>/dev/null || true
  harvest
done
# Left over only when the manifest's needs form a cycle.
for ((i = 0; i < COUNT; i++)); do
  [ -n "${RES[i]}" ] || RES[i]="not run (needs ${NEEDS[i]})"
done
write_summary

# Seconds from T0 to the last end of a gate instance, and of any instance.
GATE_SECONDS=0 TOTAL_SECONDS=0
for ((i = 0; i < COUNT; i++)); do
  [ -n "${ENDED[i]:-}" ] || continue
  ran=$((ENDED[i] - T0))
  [ "$ran" -le "$TOTAL_SECONDS" ] || TOTAL_SECONDS=$ran
  if [ "${CLS[i]}" = gate ] && [ "$ran" -gt "$GATE_SECONDS" ]; then GATE_SECONDS=$ran; fi
done

# ---- report ----------------------------------------------------------------

FAILED=() UNVERIFIED=() PASSED_GATES=0
for ((i = 0; i < COUNT; i++)); do
  [ "${CLS[i]}" = gate ] || continue
  case "${RES[i]}" in
    pass*) PASSED_GATES=$((PASSED_GATES + 1)) ;;
    fail*) FAILED+=("${ID[i]}") ;;
    *) UNVERIFIED+=("${ID[i]}") ;;
  esac
done

joined() { # <name...>: comma and space between
  local out="$1" name
  shift
  for name in "$@"; do out+=", $name"; done
  echo "$out"
}

# The report is written as far as stdout takes it: a reader that went away
# (ci-local.sh | head) must not change the exit status, which the verdict
# decides below.
{
for ((i = 0; i < COUNT; i++)); do
  if [ -n "${DUR[i]:-}" ]; then
    printf '%-36s %s  %s  %s\n' "${ID[i]}" "${RES[i]}" "$(duration "${DUR[i]}")" \
      "$RUN/logs/${SAFE[i]}.log"
  else
    printf '%-36s %s\n' "${ID[i]}" "${RES[i]}"
  fi
done

for ((i = 0; i < COUNT; i++)); do
  if [ -d "$RUN/ws/${SAFE[i]}" ]; then
    echo "kept workspace: ${ID[i]} $RUN/ws/${SAFE[i]}"
  fi
done

# Tests that passed only on Playwright's retry, from the browser rows.
reports=()
for ((i = 0; i < COUNT; i++)); do
  report="$RUN/inst/${SAFE[i]}/out/e2e-report.json"
  case "${FAM[i]}" in
    e2e-chromium-* | e2e-wall) if [ -f "$report" ]; then reports+=("${ID[i]}" "$report"); fi ;;
  esac
done
python3 -c '
import json, sys

def walk(suite, titles):
    for spec in suite.get("specs", []):
        for test in spec.get("tests", []):
            states = [r.get("status") for r in test.get("results", [])]
            if test.get("status") == "flaky" or (
                    len(states) > 1 and states[-1] == "passed"
                    and any(s != "passed" for s in states[:-1])):
                yield " > ".join(titles + [spec.get("title", "?")])
    for child in suite.get("suites", []):
        yield from walk(child, titles + [child.get("title", "?")])

print("retried:")
found = False
args = sys.argv[1:]
for instance, path in zip(args[::2], args[1::2]):
    try:
        with open(path, encoding="utf-8") as f:
            report = json.load(f)
        for suite in report.get("suites", []):
            for title in walk(suite, [suite.get("title", "?")]):
                found = True
                print(f"  {instance}: {title}")
    except (OSError, ValueError) as error:
        found = True
        print(f"  {instance}: unreadable report ({error})")
if not found:
    print("  none")
' ${reports[@]+"${reports[@]}"}

LOAD_END="$(host_load)"
if [ -n "$LOAD_START" ] && [ -n "$LOAD_END" ]; then
  echo "load: $LOAD_START at the start, $LOAD_END at the end"
fi
echo "image time: $(duration "$IMAGE_SECONDS")"
echo "gate time: $(duration "$GATE_SECONDS")"
echo "total time: $(duration "$TOTAL_SECONDS")"

if [ ${#NAMED[@]} -gt 0 ]; then
  echo "partial run: no land verdict"
elif [ ${#FAILED[@]} -gt 0 ]; then
  echo "would not land: $(joined "${FAILED[@]}")"
elif [ ${#UNVERIFIED[@]} -gt 0 ]; then
  echo "would land, unverified: $(joined "${UNVERIFIED[@]}")"
else
  echo "would land"
fi
} 2>/dev/null || :

if [ ${#NAMED[@]} -gt 0 ] && [ "$NAMED_GATE" = 0 ]; then
  # Only advisory or manual rows were named: they decide, with what they need.
  for ((i = 0; i < COUNT; i++)); do
    if [ "${SEL[i]}" = 1 ] && [[ ${RES[i]} == fail* ]]; then exit 1; fi
  done
  for i in "${NAMED_IDX[@]}"; do
    if [[ ${RES[i]} == pass* ]]; then exit 0; fi
  done
  exit 3
fi
[ ${#FAILED[@]} = 0 ] || exit 1
[ "$PASSED_GATES" -gt 0 ] || exit 3
exit 0
