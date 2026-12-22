#!/usr/bin/env python3
"""A stand-in for rootless podman, for the self-test of scripts/ci-local.sh.

Containers are host processes. The test writes a small wrapper that sets
FAKE_ENGINE_STATE and execs this file; CONTAINER_ENGINE points at the
wrapper. Only the Python standard library is used.

Supported subcommands (leading global flags are ignored):

  run      --name --rm --replace -d/--detach -v/--volume --mount -e/--env
           --env-file -w/--workdir --entrypoint --timeout --cidfile --pull
           --cpus --memory --userns --user --shm-size and the other common
           podman flags (accepted and ignored); combined -it style flags
  create, start [-a], wait, logs [-f], exec
  pull, push, tag, build (-t/--tag, -f, --build-arg ...), images, rmi
  image    exists | inspect | ls | rm | pull | push | tag | build
  volume   create [--ignore --label] | exists | inspect | ls | rm | prune
  container exists | inspect | ls | rm | kill | stop | wait | logs
  ps [-a] [-q] [--filter name=|label=] [--format]
  kill, stop, rm [-f], inspect [--format], version, info, unshare

--format understands {{.A.B}} and {{json .A.B}}, not the rest of Go templates.

Fidelity to podman that a caller can rely on, or trip over:

* Container and volume names must match [a-zA-Z0-9][a-zA-Z0-9_.-]*.
* A name in use is refused (exit 125) unless --replace is given.
* `run --rm` removes the record, so a later `inspect` of it fails.
* The container's environment is PATH plus what -e names; nothing else of
  the caller's environment leaks in. HOME is an empty directory.
* A bind source that does not exist is refused; a named volume is created on
  first use and persists until removed.
* A mount inside another mount (a volume at <workspace>/target) hides what
  the outer directory holds there, for as long as the container runs. It is
  emulated with a symlink, removed afterwards. Files written there are in the
  volume (`volume inspect --format '{{.Mountpoint}}'`), not in the host
  workspace.
* `run` ignores SIGINT and SIGTERM, as a client that forwards them to a
  PID 1 that ignores them. Only kill, stop, rm -f or --timeout end a
  container. A killed container exits 137.

Emulation limits: command arguments, environment values and the workdir
have container paths of mounts replaced by host paths (files a command reads
are not rewritten); `chown` inside a container does nothing.

Every invocation is appended to <state>/calls.jsonl as {"argv": [...]}.

Faults, from <state>/config.json:
  pull_fail   true: `pull` fails, and `run` of an absent image fails
  pull_delay  seconds `pull` takes
  build_fail  true: `build` fails
  oom         list of job ids: a `run` whose command names
              scripts/ci/jobs/<id>.sh exits 137 without running it, and
              `inspect` reports State.OOMKilled true
  hang_before_create
              list of job ids: a `run` whose command names
              scripts/ci/jobs/<id>.sh sleeps before it creates the container,
              as a client still pulling the image; SIGTERM ends it there
"""

import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

NAME_RE = re.compile(r"^[a-zA-Z0-9][a-zA-Z0-9_.-]*$")

VALUE_FLAGS = {
    "--name", "-v", "--volume", "--mount", "-e", "--env", "--env-file", "-w",
    "--workdir", "--entrypoint", "--timeout", "--cidfile", "--pull", "--cpus",
    "--memory", "-m", "--userns", "--user", "-u", "--shm-size", "--network",
    "--net", "--security-opt", "--tmpfs", "--memory-swap", "--pids-limit",
    "--ulimit", "--hostname", "-h", "--platform", "--device", "--cap-add",
    "--cap-drop", "--group-add", "--log-driver", "--log-level",
    "--stop-timeout", "--stop-signal", "--label", "-l", "--annotation",
    "--cgroups", "--ipc", "--pid", "--uts", "--cpuset-cpus", "--detach-keys",
    "--authfile", "--creds", "--http-proxy-env", "--unsetenv", "--arch",
}


class Refused(Exception):
    def __init__(self, message, code=125):
        super().__init__(message)
        self.code = code


STATE = Path(os.environ.get("FAKE_ENGINE_STATE", "/nonexistent"))


def config():
    try:
        return json.loads((STATE / "config.json").read_text())
    except FileNotFoundError:
        return {}


def log_call(argv):
    STATE.mkdir(parents=True, exist_ok=True)
    line = (json.dumps({"argv": argv}) + "\n").encode()
    fd = os.open(STATE / "calls.jsonl", os.O_WRONLY | os.O_APPEND | os.O_CREAT)
    try:
        os.write(fd, line)
    finally:
        os.close(fd)


# ---- state ----------------------------------------------------------------

def check_name(name):
    if not NAME_RE.match(name):
        raise Refused(f"invalid name {name!r}: names must match {NAME_RE.pattern}")


def container_file(name):
    return STATE / "containers" / f"{name}.json"


def save_container(rec):
    path = container_file(rec["Name"])
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(f".{os.getpid()}.tmp")
    tmp.write_text(json.dumps(rec))
    os.replace(tmp, path)


def load_container(name):
    try:
        return json.loads(container_file(name).read_text())
    except (FileNotFoundError, NotADirectoryError):
        pass
    for rec in all_containers():
        if rec["Id"].startswith(name):
            return rec
    raise Refused(f"no such container {name}")


def all_containers():
    out = []
    for path in sorted((STATE / "containers").glob("*.json")):
        try:
            out.append(json.loads(path.read_text()))
        except (FileNotFoundError, ValueError):
            continue
    return out


def image_file(ref):
    return STATE / "images" / hashlib.sha256(ref.encode()).hexdigest()


def add_image(ref):
    image_file(ref).parent.mkdir(parents=True, exist_ok=True)
    image_file(ref).write_text(ref)


def volume_dir(name):
    return STATE / "volumes" / name / "_data"


def create_volume(name, labels=None):
    check_name(name)
    volume_dir(name).mkdir(parents=True, exist_ok=True)
    meta = STATE / "volumes" / name / "meta.json"
    if not meta.exists():
        meta.write_text(json.dumps({"Labels": labels or {}}))


def volume_record(name):
    if not volume_dir(name).is_dir():
        raise Refused(f"no such volume {name}")
    try:
        meta = json.loads((STATE / "volumes" / name / "meta.json").read_text())
    except (FileNotFoundError, ValueError):
        meta = {"Labels": {}}
    return {"Name": name, "Mountpoint": str(volume_dir(name)), "Labels": meta["Labels"]}


def all_volumes():
    root = STATE / "volumes"
    return sorted(p.name for p in root.iterdir()) if root.is_dir() else []


# ---- argument handling ----------------------------------------------------

def parse_flags(args, value_flags=VALUE_FLAGS, stop_at_positional=True):
    """Return (flags as (name, value) pairs, remaining positionals)."""
    flags, rest, i = [], [], 0
    while i < len(args):
        arg = args[i]
        if arg == "--":
            rest += args[i + 1:]
            break
        if arg.startswith("--"):
            if "=" in arg:
                flags.append(tuple(arg.split("=", 1)))
            elif arg in value_flags:
                flags.append((arg, args[i + 1]))
                i += 1
            else:
                flags.append((arg, None))
        elif arg.startswith("-") and len(arg) > 1:
            if arg[:2] in value_flags and len(arg) > 2:
                flags.append((arg[:2], arg[2:].lstrip("=")))
            elif arg in value_flags:
                flags.append((arg, args[i + 1]))
                i += 1
            elif len(arg) > 2 and "=" not in arg:
                for n, ch in enumerate(arg[1:], 1):
                    short = "-" + ch
                    if short in value_flags:
                        value = arg[n + 1:] or args[i + 1]
                        if not arg[n + 1:]:
                            i += 1
                        flags.append((short, value))
                        break
                    flags.append((short, None))
            else:
                flags.append((arg, None))
        elif stop_at_positional:
            rest = args[i:]
            break
        else:
            rest.append(arg)
        i += 1
    return flags, rest


def values(flags, *names):
    return [v for n, v in flags if n in names]


def has(flags, *names):
    return any(n in names for n, _ in flags)


def render(record, template):
    def sub(match):
        value = record
        for key in match.group(2).strip(".").split("."):
            if not key:
                continue
            value = value.get(key, "<no value>") if isinstance(value, dict) else "<no value>"
        if match.group(1) or isinstance(value, (dict, list)):
            return json.dumps(value)
        if isinstance(value, bool):
            return "true" if value else "false"
        return str(value)

    template = template.replace("\\t", "\t").replace("\\n", "\n")
    return re.sub(r"\{\{\s*(json\s+)?(\.[\w.]*)\s*\}\}", sub, template)


def show(records, flags):
    fmt = (values(flags, "--format", "-f") or [None])[0]
    if fmt and fmt != "json":
        for rec in records:
            print(render(rec, fmt))
    else:
        print(json.dumps(records, indent=1))


# ---- containers -----------------------------------------------------------

def parse_mounts(flags):
    mounts = []
    for spec in values(flags, "-v", "--volume"):
        parts = spec.split(":")
        if len(parts) > 1:
            mounts.append((parts[0], parts[1].rstrip("/")))
    for spec in values(flags, "--mount"):
        kv = dict(p.split("=", 1) for p in spec.split(",") if "=" in p)
        src = kv.get("source") or kv.get("src")
        dst = kv.get("target") or kv.get("destination") or kv.get("dst")
        if src and dst:
            mounts.append((src, dst.rstrip("/")))
    out = []
    for src, dst in mounts:
        if src.startswith("/") or src.startswith("."):
            host = Path(src).resolve()
            if not host.exists():
                raise Refused(f"statfs {src}: no such file or directory")
        else:
            create_volume(src)
            host = volume_dir(src)
        out.append((str(host), dst))
    return out


def translate(text, mounts):
    table = {dst: host for host, dst in mounts}
    if not table:
        return text
    pattern = "|".join(re.escape(d) for d in sorted(table, key=len, reverse=True))
    return re.sub(rf"(?<![\w.\-/])({pattern})(?=$|[/\s'\":;)=,])",
                  lambda m: table[m.group(1)], text)


def overlay(mounts):
    """Put symlinks where one mount sits inside another. Returns an undo list."""
    undo = []
    for host, dst in sorted(mounts, key=lambda m: len(m[1])):
        parents = [(h, d) for h, d in mounts if dst.startswith(d + "/")]
        if not parents:
            continue
        parent_host, parent_dst = max(parents, key=lambda m: len(m[1]))
        at = Path(parent_host) / dst[len(parent_dst) + 1:]
        at.parent.mkdir(parents=True, exist_ok=True)
        aside = None
        if at.is_symlink():
            at.unlink()
        elif at.exists():
            aside = at.with_name(f".{at.name}.hidden-{os.getpid()}")
            os.rename(at, aside)
        os.symlink(host, at)
        undo.append((at, aside))
    return undo


def restore(undo):
    for at, aside in reversed(undo):
        try:
            if at.is_symlink():
                at.unlink()
                if aside is None:
                    at.mkdir()
            if aside is not None and aside.exists():
                os.rename(aside, at)
        except OSError:
            pass  # the workspace was removed under us


def container_env(flags, name):
    env = {"PATH": f"{STATE / 'shims'}:{os.environ.get('PATH', '/usr/bin:/bin')}"}
    home = STATE / "homes" / name
    home.mkdir(parents=True, exist_ok=True)
    pairs = []
    for path in values(flags, "--env-file"):
        pairs += [ln for ln in Path(path).read_text().splitlines()
                  if ln.strip() and not ln.startswith("#")]
    pairs += values(flags, "-e", "--env")
    for pair in pairs:
        if "=" in pair:
            key, value = pair.split("=", 1)
            env[key] = value
        elif pair in os.environ:
            env[pair] = os.environ[pair]
    if env.get("HOME", "/github/home") in ("/github/home", "/root"):
        env["HOME"] = str(home)
    return env


def make_container(args):
    flags, rest = parse_flags(args)
    if not rest:
        raise Refused("requires at least an image name")
    image, command = rest[0], rest[1:]
    entry = values(flags, "--entrypoint")
    if entry:
        command = entry + command
    rid = hashlib.sha256(f"{os.getpid()}-{time.time_ns()}".encode()).hexdigest()
    name = (values(flags, "--name") or [f"anon-{rid[:12]}"])[0]
    check_name(name)
    if container_file(name).exists():
        if not has(flags, "--replace"):
            raise Refused(f"the container name {name!r} is already in use")
        remove_container(name, force=True)
    pull = (values(flags, "--pull") or ["missing"])[0]
    if not image_file(image).exists():
        if pull == "never" or config().get("pull_fail"):
            raise Refused(f"{image}: image not known")
        add_image(image)
    mounts = parse_mounts(flags)
    rec = {
        "Name": name, "Names": name, "Id": rid, "Image": image,
        "command": command, "mounts": mounts, "rm": has(flags, "--rm"),
        "env": container_env(flags, name),
        "workdir": (values(flags, "-w", "--workdir") or [""])[0],
        "timeout": float((values(flags, "--timeout") or [0])[0]),
        "State": {"Status": "created", "Running": False, "ExitCode": 0,
                  "OOMKilled": False, "Pid": 0},
    }
    save_container(rec)
    for path in values(flags, "--cidfile"):
        Path(path).write_text(rid)
    return rec, flags


def execute(rec, out=None):
    """Run the container's command to completion and return its status."""
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    state = rec["State"]
    command = rec["command"]
    oom = any(f"scripts/ci/jobs/{job}.sh" in " ".join(command)
              for job in config().get("oom", []))
    undo = []
    try:
        if oom:
            state["OOMKilled"] = True
            code = 137
        else:
            mounts = [tuple(m) for m in rec["mounts"]]
            undo = overlay(mounts)
            argv = [translate(a, mounts) for a in command] or ["true"]
            env = {k: translate(v, mounts) for k, v in rec["env"].items()}
            cwd = translate(rec["workdir"], mounts) or env["HOME"]

            def child_setup():
                signal.signal(signal.SIGINT, signal.SIG_DFL)
                signal.signal(signal.SIGTERM, signal.SIG_DFL)

            try:
                proc = subprocess.Popen(
                    argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                    stdout=out, stderr=out, start_new_session=True,
                    preexec_fn=child_setup)
            except OSError as err:
                print(f"fake engine: {err}", file=sys.stderr)
                code = 127
            else:
                state.update(Status="running", Running=True, Pid=proc.pid)
                save_container(rec)
                try:
                    code = proc.wait(timeout=rec["timeout"] or None)
                except subprocess.TimeoutExpired:
                    kill_group(proc.pid)
                    code = proc.wait()
                if code < 0:
                    code = 128 - code
    finally:
        restore(undo)
    state.update(Status="exited", Running=False, ExitCode=code)
    if rec["rm"]:
        container_file(rec["Name"]).unlink(missing_ok=True)
    elif container_file(rec["Name"]).exists():
        save_container(rec)
    (STATE / "exits").mkdir(parents=True, exist_ok=True)
    (STATE / "exits" / rec["Id"]).write_text(str(code))
    return code


def kill_group(pid):
    try:
        os.killpg(pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass


def kill_container(name):
    rec = load_container(name)
    if rec["State"]["Running"]:
        kill_group(rec["State"]["Pid"])
        deadline = time.time() + 10
        while time.time() < deadline:
            try:
                if not load_container(rec["Name"])["State"]["Running"]:
                    break
            except Refused:
                break
            time.sleep(0.02)


def remove_container(name, force):
    rec = load_container(name)
    if rec["State"]["Running"]:
        if not force:
            raise Refused(f"container {name} is running", 2)
        kill_container(name)
    container_file(rec["Name"]).unlink(missing_ok=True)


def detach(rec):
    logs = STATE / "logs"
    logs.mkdir(parents=True, exist_ok=True)
    with open(logs / rec["Id"], "wb") as out:
        subprocess.Popen([sys.executable, __file__, "__supervise", rec["Name"]],
                         stdout=out, stderr=out, stdin=subprocess.DEVNULL,
                         start_new_session=True)
    deadline = time.time() + 10
    while time.time() < deadline:
        try:
            if load_container(rec["Name"])["State"]["Status"] != "created":
                return
        except Refused:
            return
        time.sleep(0.02)


def wait_exit(rid):
    path = STATE / "exits" / rid
    while True:
        if path.exists() and path.read_text():
            return int(path.read_text())
        time.sleep(0.05)


def cmd_logs(args):
    flags, rest = parse_flags(args, {"--tail", "--since"}, False)
    rec = load_container(rest[-1])
    path = STATE / "logs" / rec["Id"]
    if has(flags, "-f", "--follow"):
        wait_exit(rec["Id"])
    if path.exists():
        sys.stdout.write(path.read_text(errors="replace"))


def cmd_ps(args):
    flags, _ = parse_flags(args, {"--filter", "-f", "--format"}, False)
    records = all_containers()
    if not has(flags, "-a", "--all"):
        records = [r for r in records if r["State"]["Running"]]
    for spec in values(flags, "--filter", "-f"):
        key, _, value = spec.partition("=")
        if key == "name":
            records = [r for r in records if re.search(value, r["Name"])]
    fmt = (values(flags, "--format") or [None])[0]
    if has(flags, "-q", "--quiet"):
        for r in records:
            print(r["Id"][:12])
    elif fmt == "json":
        print(json.dumps(records))
    elif fmt:
        for r in records:
            print(render(r, fmt))
    else:
        print("CONTAINER ID  IMAGE  NAMES")
        for r in records:
            print(r["Id"][:12], r["Image"], r["Name"])


# ---- images and volumes ---------------------------------------------------

def cmd_image(sub, args):
    flags, rest = parse_flags(
        args, {"--format", "-t", "--tag", "-f", "--file", "--build-arg",
               "--label", "--authfile", "--creds", "--platform", "--pull"}, False)
    if sub == "exists":
        return 0 if image_file(rest[0]).exists() else 1
    if sub == "pull":
        time.sleep(config().get("pull_delay", 0))
        if config().get("pull_fail"):
            raise Refused(f"pulling {rest[-1]}: unauthorized")
        add_image(rest[-1])
        print(hashlib.sha256(rest[-1].encode()).hexdigest())
    elif sub == "build":
        if config().get("build_fail"):
            raise Refused("building at STEP \"RUN false\": exit status 1", 1)
        for ref in values(flags, "-t", "--tag"):
            add_image(ref)
    elif sub in ("push", "tag"):
        if not image_file(rest[0]).exists():
            raise Refused(f"{rest[0]}: image not known")
        if sub == "tag":
            add_image(rest[1])
    elif sub == "inspect":
        records = []
        for ref in rest:
            if not image_file(ref).exists():
                raise Refused(f"{ref}: image not known")
            digest = hashlib.sha256(ref.encode()).hexdigest()
            records.append({"Id": digest, "Digest": "sha256:" + digest,
                            "RepoTags": [ref], "Labels": {}})
        show(records, flags)
    elif sub in ("ls", "images"):
        for path in (STATE / "images").glob("*"):
            print(path.read_text())
    elif sub in ("rm", "rmi"):
        for ref in rest:
            image_file(ref).unlink(missing_ok=True)
    else:
        raise Refused(f"unsupported image command {sub}")
    return 0


def cmd_volume(sub, args):
    flags, rest = parse_flags(
        args, {"--format", "--filter", "--label", "-l", "--opt", "-o",
               "--driver", "-d", "--uid", "--gid"}, False)
    if sub == "create":
        name = rest[0] if rest else "anon" + hashlib.sha256(
            str(time.time_ns()).encode()).hexdigest()[:12]
        if volume_dir(name).is_dir() and not has(flags, "--ignore"):
            raise Refused(f"volume with name {name} already exists")
        labels = dict(v.partition("=")[::2] for v in values(flags, "--label", "-l"))
        create_volume(name, labels)
        print(name)
    elif sub == "exists":
        return 0 if volume_dir(rest[0]).is_dir() else 1
    elif sub == "inspect":
        names = all_volumes() if has(flags, "-a", "--all") else rest
        show([volume_record(n) for n in names], flags)
    elif sub in ("ls", "list"):
        records = [volume_record(n) for n in all_volumes()]
        for spec in values(flags, "--filter"):
            key, _, value = spec.partition("=")
            if key == "name":
                records = [r for r in records if re.search(value, r["Name"])]
            elif key == "label":
                k, eq, v = value.partition("=")
                records = [r for r in records
                           if k in r["Labels"] and (not eq or r["Labels"][k] == v)]
        fmt = (values(flags, "--format") or [None])[0]
        for r in records:
            print(r["Name"] if has(flags, "-q", "--quiet") or not fmt
                  else render(r, fmt))
    elif sub in ("rm", "remove"):
        names = all_volumes() if has(flags, "-a", "--all") else rest
        for name in names:
            if not volume_dir(name).is_dir():
                if has(flags, "-f", "--force"):
                    continue
                raise Refused(f"no such volume {name}", 1)
            shutil.rmtree(STATE / "volumes" / name)
            print(name)
    elif sub == "prune":
        for name in all_volumes():
            shutil.rmtree(STATE / "volumes" / name)
            print(name)
    else:
        raise Refused(f"unsupported volume command {sub}")
    return 0


# ---- dispatch -------------------------------------------------------------

def dispatch(argv):
    while argv and argv[0].startswith("-"):
        if argv[0] in ("--version", "-v"):
            print("podman version 6.2.1 (fake)")
            return 0
        argv = argv[2:] if argv[0] == "--log-level" else argv[1:]
    if not argv:
        raise Refused("missing command")
    cmd, args = argv[0], argv[1:]

    if cmd == "image":
        return cmd_image(args[0], args[1:])
    if cmd in ("pull", "push", "tag", "build", "images", "rmi"):
        return cmd_image(cmd, args)
    if cmd == "volume":
        return cmd_volume(args[0], args[1:])
    if cmd == "container":
        cmd, args = args[0], args[1:]
        if cmd == "exists":
            return 0 if container_file(args[-1]).exists() else 1
        if cmd in ("ls", "list"):
            cmd = "ps"

    if cmd == "run":
        if any(f"scripts/ci/jobs/{job}.sh" in " ".join(args)
               for job in config().get("hang_before_create", [])):
            time.sleep(300)
        rec, flags = make_container(args)
        if has(flags, "-d", "--detach"):
            detach(rec)
            print(rec["Id"])
            return 0
        sys.stdout.flush()
        return execute(rec)
    if cmd == "create":
        rec, _ = make_container(args)
        print(rec["Id"])
    elif cmd == "start":
        flags, rest = parse_flags(args, set(), False)
        rec = load_container(rest[-1])
        if has(flags, "-a", "--attach"):
            return execute(rec)
        detach(rec)
        print(rest[-1])
    elif cmd == "__supervise":
        execute(load_container(args[0]))
    elif cmd == "exec":
        _, rest = parse_flags(args)
        rec = load_container(rest[0])
        if not rec["State"]["Running"]:
            raise Refused("container is not running")
        mounts = [tuple(m) for m in rec["mounts"]]
        return subprocess.call([translate(a, mounts) for a in rest[1:]],
                               env=rec["env"],
                               cwd=translate(rec["workdir"], mounts) or None)
    elif cmd == "wait":
        _, rest = parse_flags(args, {"--condition", "--interval"}, False)
        for name in rest:
            print(wait_exit(load_container(name)["Id"]))
    elif cmd == "logs":
        cmd_logs(args)
    elif cmd == "ps":
        cmd_ps(args)
    elif cmd in ("kill", "stop", "rm"):
        flags, rest = parse_flags(
            args, {"-s", "--signal", "-t", "--time", "--cidfile"}, False)
        if has(flags, "-a", "--all"):
            rest = [r["Name"] for r in all_containers()]
        status = 0
        for name in rest:
            try:
                if cmd == "rm":
                    remove_container(name, has(flags, "-f", "--force"))
                else:
                    if cmd == "kill" and not load_container(name)["State"]["Running"]:
                        raise Refused(f"container {name} is not running")
                    kill_container(name)
                print(name)
            except Refused as err:
                if has(flags, "-i", "--ignore") or (cmd == "rm" and has(flags, "-f", "--force")):
                    continue
                print(f"Error: {err}", file=sys.stderr)
                status = err.code
        return status
    elif cmd == "inspect":
        flags, rest = parse_flags(args, {"--format", "-f", "--type", "-t"}, False)
        records = []
        for name in rest:
            if volume_dir(name).is_dir() and not container_file(name).exists():
                records.append(volume_record(name))
            elif image_file(name).exists():
                records.append({"Id": name, "RepoTags": [name]})
            else:
                records.append(load_container(name))
        show(records, flags)
    elif cmd == "version":
        print("6.2.1")
    elif cmd == "info":
        print("host:\n  security:\n    rootless: true")
    elif cmd == "unshare":
        return subprocess.call(args)
    else:
        raise Refused(f"fake engine: unsupported command {cmd}")
    return 0


def main():
    argv = sys.argv[1:]
    if argv[:1] != ["__supervise"]:
        log_call(argv)
    shims = STATE / "shims"
    if not shims.exists():
        shims.mkdir(parents=True, exist_ok=True)
    chown = shims / "chown"
    if not chown.exists():
        tmp = shims / f".chown.{os.getpid()}"
        tmp.write_text("#!/bin/sh\nexit 0\n")
        tmp.chmod(0o755)
        os.replace(tmp, chown)
    try:
        return dispatch(argv)
    except Refused as err:
        print(f"Error: {err}", file=sys.stderr)
        return err.code


if __name__ == "__main__":
    sys.exit(main())
