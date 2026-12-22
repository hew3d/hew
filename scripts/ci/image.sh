#!/usr/bin/env bash
#
# The CI image: name it, find it, build it, publish it, check it.
#
#   scripts/ci/image.sh tag     the tag, a hash of everything that goes in
#   scripts/ci/image.sh ref     ghcr.io/hew3d/hew-ci:<tag>
#   scripts/ci/image.sh exists  exit 0 if the registry has the ref, 1 if it
#                               does not, 3 if the registry could not say
#   scripts/ci/image.sh build   build the ref locally
#   scripts/ci/image.sh push    push the ref
#   scripts/ci/image.sh smoke   run every tool in the image as uid 1001 and
#                               compare its version with its pin
#
# CONTAINER_ENGINE picks the engine (default: podman). Everything is read
# from the tree this script sits in, so a clone of any commit names and
# builds that commit's image.
#
# The tag changes when the Containerfile, this script, a tool pin, a
# toolchain, the pnpm version or the resolved Playwright version changes,
# and not on an ordinary dependency bump. Needs python3 with PyYAML.
set -euo pipefail

ENGINE="${CONTAINER_ENGINE:-podman}"
REPOSITORY="ghcr.io/hew3d/hew-ci"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

# The files hashed into the tag, in order.
TAG_FILES=(
  scripts/ci/Containerfile
  scripts/ci/pins.env
  .node-version
  rust-toolchain.toml
  crates/release-gate/rust-toolchain.toml
  scripts/install-wasm-pack.sh
  scripts/ci/image.sh
)
# The files the Containerfile copies; nothing else enters the build context.
CONTEXT_FILES=(
  scripts/ci/pins.env
  .node-version
  rust-toolchain.toml
  crates/release-gate/rust-toolchain.toml
  scripts/install-wasm-pack.sh
)

pnpm_version() {
  python3 -c '
import json
value = json.load(open("package.json"))["packageManager"]
name, _, version = value.partition("@")
assert name == "pnpm", value
print(version.split("+")[0])'
}

# The version of @playwright/test that pnpm-lock.yaml resolves for app/. The
# lockfile may hold more than one YAML document.
playwright_version() {
  python3 -c '
import sys, yaml
loader = getattr(yaml, "CSafeLoader", yaml.SafeLoader)
with open("pnpm-lock.yaml", encoding="utf-8") as f:
    for doc in yaml.load_all(f, Loader=loader):
        app = (doc or {}).get("importers", {}).get("app", {})
        for section in ("dependencies", "devDependencies"):
            entry = app.get(section, {}).get("@playwright/test")
            if entry:
                print(str(entry["version"]).split("(")[0])
                sys.exit(0)
sys.exit("image.sh: no @playwright/test for app in pnpm-lock.yaml")'
}

tag() {
  local playwright
  # A caller's $(...) does not inherit errexit, so fail by hand.
  playwright="$(playwright_version)" || return 1
  python3 -c '
import hashlib, json, sys
playwright, paths = sys.argv[1], sys.argv[2:]
h = hashlib.sha256()
for path in paths:
    with open(path, "rb") as f:
        h.update(path.encode() + b"\n" + f.read())
package_manager = json.load(open("package.json"))["packageManager"]
h.update((package_manager + "\n" + playwright + "\n").encode())
print(h.hexdigest()[:16])' "$playwright" "${TAG_FILES[@]}"
}

ref() {
  local t
  t="$(tag)" || return 1
  echo "$REPOSITORY:$t"
}

exists() {
  local r err
  local -a probe
  r="$(ref)" || return 3
  # `manifest inspect` is no use here: docker reports a refused login or a
  # broken response as "no such manifest", and podman refuses a
  # single-platform image. skopeo and pull pass the registry's error on.
  if command -v skopeo >/dev/null 2>&1; then
    probe=(skopeo inspect --raw "docker://$r")
  else
    probe=("$ENGINE" pull -q "$r")
  fi
  err="$("${probe[@]}" 2>&1 >/dev/null)" && return 0
  printf '%s\n' "$err" >&2
  # Absent is only what the registry says about a missing tag or package.
  # ghcr.io answers "denied" (403) for a package never published, so that
  # counts too; if it was a real refusal, the push is refused as well.
  if grep -qiE 'manifest unknown|name unknown|repository name not known|requested access to the resource is denied|403 \(?forbidden|(registry|daemon): denied' <<<"$err" \
    || grep -qF "$r: not found" <<<"$err"; then
    return 1
  fi
  echo "image.sh: cannot tell whether $r exists" >&2
  return 3
}

build() {
  local r pnpm playwright context file
  r="$(ref)" || return 1
  pnpm="$(pnpm_version)"
  playwright="$(playwright_version)"
  context="$(mktemp -d)"
  # shellcheck disable=SC2064 # expand now: the local is gone at exit
  trap "rm -rf -- '$context'" EXIT
  for file in "${CONTEXT_FILES[@]}"; do
    mkdir -p "$context/$(dirname "$file")"
    cp "$file" "$context/$file"
  done
  # mktemp makes a 0700 directory, and COPY would carry that into the image.
  chmod -R a+rX "$context"
  "$ENGINE" build \
    --build-arg "PNPM_VERSION=$pnpm" \
    --build-arg "PLAYWRIGHT_VERSION=$playwright" \
    -f scripts/ci/Containerfile \
    -t "$r" \
    "$context"
}

push() {
  local r
  r="$(ref)" || return 1
  "$ENGINE" push "$r"
}

smoke() {
  local r node pnpm playwright rust wasm_pack
  r="$(ref)" || return 1
  node="$(tr -d 'v[:space:]' <.node-version)"
  pnpm="$(pnpm_version)"
  playwright="$(playwright_version)"
  rust="$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)"
  wasm_pack="$(sed -n 's/^WASM_PACK_VERSION="\(.*\)"/\1/p' scripts/install-wasm-pack.sh)"
  # shellcheck source=pins.env
  . scripts/ci/pins.env
  "$ENGINE" run --rm -i --user 1001:1001 -e HOME=/tmp/smoke-home \
    -e "PIN_NODE=$node" -e "PIN_PNPM=$pnpm" -e "PIN_PLAYWRIGHT=$playwright" \
    -e "PIN_RUST=$rust" -e "PIN_WASM_PACK=$wasm_pack" \
    -e "PIN_CARGO_DENY=$CARGO_DENY_VERSION" \
    -e "PIN_TAURI_DRIVER=$TAURI_DRIVER_VERSION" \
    "$r" bash -s <<'SMOKE'
set -uo pipefail
mkdir -p "$HOME"
cd /tmp
failed=0

# check <name> <pin or "-"> <command...>: print the first line of output that
# carries a version, and fail when the command fails or the pin is absent.
check() {
  local name="$1" pin="$2" out line
  shift 2
  if ! out="$("$@" 2>&1)"; then
    printf '%-22s FAILED: %s\n' "$name" "$(head -n1 <<<"$out")"
    failed=1
    return
  fi
  line="$(grep -m1 -E '[0-9]+\.[0-9]+' <<<"$out" || head -n1 <<<"$out")"
  if [ "$pin" = "-" ]; then
    printf '%-22s %s\n' "$name" "$line"
  elif grep -qE "(^|[^0-9.])${pin//./\\.}([^0-9.]|$)" <<<"$line"; then
    printf '%-22s %s (pin %s)\n' "$name" "$line" "$pin"
  else
    printf '%-22s %s MISMATCH (pin %s)\n' "$name" "$line" "$pin"
    failed=1
  fi
}
installed_crate() { cargo install --list | grep "^$1 "; }
dpkg_version() { dpkg-query -W -f='${Package} ${Version}\n' "$1"; }
chromium() { find /opt/ms-playwright -type f \( -name chrome-headless-shell -o -name headless_shell \) | head -n1; }

check rustc "$PIN_RUST" rustc --version
check cargo "$PIN_RUST" cargo --version
check rustfmt - cargo fmt --version
check clippy - cargo clippy --version
check wasm32-target - bash -c 'rustup target list --installed | grep -x wasm32-unknown-unknown'
check rustup - rustup --version
check node "$PIN_NODE" node --version
check npm - npm --version
check pnpm "$PIN_PNPM" pnpm --version
check pnpm-store - pnpm store path
check wasm-pack "$PIN_WASM_PACK" wasm-pack --version
check cargo-deny "$PIN_CARGO_DENY" cargo deny --version
check tauri-driver "$PIN_TAURI_DRIVER" installed_crate tauri-driver
check playwright "$PIN_PLAYWRIGHT" cat /opt/ms-playwright/version
check chromium - "$(chromium)" --version
check webkit-webdriver - dpkg_version webkitgtk-webdriver
check webkit-webdriver-bin - bash -c 'command -v WebKitWebDriver'
check webkit2gtk - pkg-config --modversion webkit2gtk-4.1
check gtk - pkg-config --modversion gtk+-3.0
check appindicator - pkg-config --modversion ayatana-appindicator3-0.1
check librsvg - pkg-config --modversion librsvg-2.0
check libxdo - dpkg_version libxdo-dev
check openssl - pkg-config --modversion openssl
check git - git --version
check curl - curl --version
check python3 - python3 --version
check pyyaml - python3 -c 'import yaml; print(yaml.__version__)'
check gcc - gcc --version
check make - make --version
check pkg-config - pkg-config --version
check pdftoppm - pdftoppm -v
check pdftotext - pdftotext -v
check xvfb - dpkg_version xvfb
check xvfb-run - xvfb-run -a sh -c 'echo display $DISPLAY 1.0'
check xauth - xauth -V
check tar - tar --version
check zstd - zstd --version
check xz - xz --version
check unzip - unzip -v
check pkill - pkill --version
check fc-list - fc-list --version
exit "$failed"
SMOKE
}

case "${1:-}" in
  tag | ref | exists | build | push | smoke) "$1" ;;
  *)
    echo "usage: scripts/ci/image.sh tag|ref|exists|build|push|smoke" >&2
    exit 2
    ;;
esac
