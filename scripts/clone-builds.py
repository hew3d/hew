#!/usr/bin/env python3
"""Give a new worktree the finished build folders of another checkout.

    git worktree add ../hew-thing -b fix/thing
    cd ../hew-thing && scripts/clone-builds.py [--from <checkout>]

Run it once in a new worktree, before its first build. It clones every cargo
build folder of the other checkout (default: the main checkout, the first in
`git worktree list`), so cargo recompiles only what differs between the two.
scripts/warm-builds.sh fills the folders of the checkout to clone from.

The clone is copy-on-write: it takes a moment and no space until one side
changes. That needs a file system that can do it (XFS, Btrfs, APFS) with both
checkouts on the same volume. Anywhere else the script says so and copies
nothing, because a build folder is too large to copy for real.

How cargo is kept honest: it recompiles a file whose modification time is
later than the last build. A new worktree's files are all new, so each one
whose content is the same in both checkouts is given the other's time, and
every other file keeps its own, later one. Cargo also records which files each
crate was built from, by absolute path for one outside the crate's own folder
(a fixture, the refusal ledger); those records are pointed at this worktree,
or it would watch the other's files and miss an edit here. Compiled test
programs must not hold their worktree's path, so tests read CARGO_MANIFEST_DIR
and CARGO_BIN_EXE_* when they run, never through `env!`
(docs/dev/DEVELOPMENT.md, "Worktrees").
"""

import argparse
import contextlib
import fcntl
import os
import shutil
import struct
import subprocess
import sys
from pathlib import Path

# Every cargo build folder a checkout can hold.
BUILD_DIRS = ["target", "shells/tauri/src-tauri/target", "crates/release-gate/target"]

# Packages whose build scripts stamp the version derived from git into the
# program (crates/build-version). Cargo watches the git files of the checkout
# that compiled them, so a cloned stamp would not follow this worktree's
# commits: those packages are dropped from the clone. Debug builds are kept:
# cargo alone gives them no such stamp, and the desktop wrapper exports its own,
# which cargo compares.
STAMPED = ["api", "hew", "hew-cli", "hew-relay"]


def die(message):
    sys.exit(f"clone-builds: {message}")


def git(checkout, *args):
    return subprocess.run(
        ["git", "-C", str(checkout), *args], check=True, capture_output=True, text=True
    ).stdout


def worktrees(checkout):
    out = git(checkout, "worktree", "list", "--porcelain", "-z")
    return [Path(l[len("worktree ") :]) for l in out.split("\0") if l.startswith("worktree ")]


def contents(checkout):
    """Tracked path -> blob id, for files whose content on disk is that blob."""
    entries = {}
    for line in git(checkout, "ls-files", "--stage", "-z").split("\0"):
        if line:
            meta, path = line.split("\t", 1)
            mode, blob, _stage = meta.split(" ")
            if mode in ("100644", "100755"):
                entries[path] = blob
    # Against the index: staged content is what `ls-files --stage` names.
    # (`git diff` compares contents; `diff-files` would also list a file whose
    # time alone changed.)
    for path in git(checkout, "diff", "--name-only", "--no-ext-diff", "-z").split("\0"):
        entries.pop(path, None)
    return entries


def locks(checkout):
    """The lock files cargo has made in the build folders, one a profile."""
    return {
        lock
        for build in BUILD_DIRS
        for depth in ("", "*/", "*/*/", "*/*/*/")
        for lock in (checkout / build).glob(f"{depth}.cargo*lock")
    }


@contextlib.contextmanager
def no_build_running(checkout):
    """Hold cargo's locks on every build folder, so none changes under us. A
    build of a profile that had no lock yet shows as a new lock at the end."""
    held = []
    try:
        before = locks(checkout)
        for lock in before:
            handle = open(lock, "rb")
            held.append(handle)
            try:
                fcntl.flock(handle, fcntl.LOCK_SH | fcntl.LOCK_NB)
            except BlockingIOError:
                die(f"a build is running in {checkout}; run this again when it ends")

        def undisturbed():
            if locks(checkout) != before:
                die(f"a build started in {checkout} meanwhile; run this again when it ends")

        yield undisturbed
    finally:
        for handle in held:
            handle.close()


def clone(source, dest):
    """A copy-on-write copy of the folder `source` as `dest`, or an error."""
    if sys.platform == "darwin":
        command = ["cp", "-Rpc", str(source), str(dest)]
    else:
        command = ["cp", "-a", "--reflink=always", str(source), str(dest)]
    return subprocess.run(command, capture_output=True, text=True)


def can_clone(source_dir, dest_dir):
    """Whether one small file can be cloned between the two folders. (`cp -c`
    on macOS silently falls back to a real copy, so there the volume and its
    file system are compared instead.)"""
    if sys.platform == "darwin":
        if os.stat(source_dir).st_dev != os.stat(dest_dir).st_dev:
            return False
        kind = subprocess.run(
            ["diskutil", "info", subprocess.run(["df", str(dest_dir)], capture_output=True, text=True)
             .stdout.splitlines()[-1].split()[0]],
            capture_output=True, text=True,
        ).stdout
        return "APFS" in kind
    probe = dest_dir / ".clone-builds-probe"
    try:
        return clone(source_dir / "Cargo.toml", probe).returncode == 0
    finally:
        probe.unlink(missing_ok=True)


def drop_stamped(part):
    """Drop the version-stamped packages from the cloned build folder `part`.
    Cargo's folders are [<nested target dir>/][<triple>/]<profile>/build."""
    for depth in ("*", "*/*", "*/*/*"):
        for build in part.glob(f"{depth}/build"):
            if build.parent.name == "debug":
                continue
            for package in STAMPED:
                shutil.rmtree(build / package, ignore_errors=True)


def repoint(part, source, here):
    """Point cargo's records of what each crate was built from at this worktree.

    A record holds each path after its length, as a little-endian u32. One that
    does not read that way is dropped, and cargo recompiles that crate."""
    old, new = os.fsencode(source) + b"/", os.fsencode(here) + b"/"
    for folder, _subfolders, names in os.walk(part):
        for name in names:
            if not name.startswith("dep-") or "fingerprint" not in folder:
                continue
            path = os.path.join(folder, name)
            with open(path, "rb") as record:
                data = record.read()
            if old not in data:
                continue
            out, done, at = [], 0, data.find(old)
            while at != -1:
                length = struct.unpack_from("<I", data, at - 4)[0] if at >= 4 else 0
                if not len(old) <= length <= min(4096, len(data) - at) or b"\0" in data[at : at + length]:
                    break
                moved = new + data[at + len(old) : at + length]
                out += [data[done : at - 4], struct.pack("<I", len(moved)), moved]
                done = at + length
                at = data.find(old, done)
            if at != -1:
                shutil.rmtree(folder)
                break
            # Cargo compares the files' times with the record's own.
            times = os.stat(path)
            with open(path, "wb") as record:
                record.write(b"".join(out) + data[done:])
            os.utime(path, ns=(times.st_atime_ns, times.st_mtime_ns))


def main():
    parser = argparse.ArgumentParser(
        description="Give this new worktree the finished build folders of another checkout."
    )
    parser.add_argument("--from", dest="source", type=Path, help="default: the main checkout")
    args = parser.parse_args()

    here = Path(git(Path(__file__).resolve().parent, "rev-parse", "--show-toplevel").strip())
    known = worktrees(here)
    source = (args.source or known[0]).resolve()
    if source not in [w.resolve() for w in known]:
        die(f"{source} is not a checkout of this repository")
    if source == here.resolve():
        die("run this in the new worktree, not in the checkout it clones from")
    found = [b for b in BUILD_DIRS if (source / b).is_dir()]
    if not found:
        die(f"{source} has no build folders; run scripts/warm-builds.sh there first")
    linked = [b for b in found if (source / b).is_symlink()]
    if linked:
        die(f"{', '.join(linked)} in {source} is a link; cloning it would share one folder")
    present = [b for b in BUILD_DIRS if os.path.lexists(here / b)]
    if present:
        die(f"this worktree already has {', '.join(present)}; nothing was changed")
    if not can_clone(source, here):
        die(f"the file system cannot clone from {source} to {here}; build as usual")

    with no_build_running(source) as undisturbed:
        theirs, ours = contents(source), contents(here)
        same = [p for p, blob in ours.items() if theirs.get(p) == blob]
        times = {p: os.stat(source / p).st_mtime_ns for p in same}
        parts = []
        try:
            for build in found:
                part = here / f"{build}.cloning"
                part.parent.mkdir(parents=True, exist_ok=True)
                if part.exists():  # left by a run that was killed
                    shutil.rmtree(part)
                parts.append(part)
                result = clone(source / build, part)
                if result.returncode != 0:
                    die(f"cloning {source / build} failed: {result.stderr.strip()[:500]}")
                drop_stamped(part)
                repoint(part, source, here.resolve())
            undisturbed()
            for path, mtime in times.items():
                os.utime(here / path, ns=(mtime, mtime))
            for build, part in zip(found, parts):
                part.rename(here / build)
        finally:
            for part in parts:
                shutil.rmtree(part, ignore_errors=True)
    print(
        f"Cloned {', '.join(found)} from {source}. "
        f"{len(ours) - len(same)} of {len(ours)} files differ and will be recompiled."
    )


if __name__ == "__main__":
    main()
