#!/usr/bin/env bash
#
# Redirect check for a hosted origin: does any fixed request get a Location
# header that sends the person to another host?
#
# The hosted origins redirect through rules kept in the host's dashboard, not
# in this repository (the app has no rules file; the only _redirects belongs
# to the marketing site), so the only way to see them is to ask. Each request
# is sent without following redirects, and its Location is resolved against
# the request URL the way a browser would resolve it. A Location whose host
# differs from the request's host fails the check. A redirect that stays on
# the same host passes.
#
# Requests, for each origin:
#   1. http://<host>/           the plain-http form of the origin
#   2. <origin>/index.html
#   3. <origin>/<unknown path>
#   4. <origin>//example.com    a path that begins with two slashes
#   5. <origin>/relay
#
# Usage: scripts/check-origin-redirects.sh <origin> [origin ...]
#   e.g. scripts/check-origin-redirects.sh https://app.hew3d.com
# An origin is scheme://host[:port] with no path. Exit status is non-zero if
# any request fails to connect or any Location points at another host; the
# output names the request and the Location it got.
set -uo pipefail

if [ $# -eq 0 ]; then
  echo "usage: $0 <origin> [origin ...]" >&2
  exit 2
fi

fail=0
note() { printf '  %s\n' "$*"; }
bad() { printf '  FAIL: %s\n' "$*"; fail=1; }

# The host (with port, lowercased) of a URL.
host_of() {
  local u="$1"
  u="${u#*://}"
  u="${u%%[/?#]*}"
  u="${u##*@}"
  printf '%s' "$u" | tr 'A-Z' 'a-z'
}

# The host a Location names, resolved against the request URL.
location_host() {
  local loc="$1" req="$2"
  loc="${loc//\\//}"
  case "$loc" in
    //*) host_of "https:$loc" ;;
    *://*) host_of "$loc" ;;
    *) host_of "$req" ;;
  esac
}

# A host with its port removed, for comparison.
bare() {
  local h="$1"
  printf '%s' "${h%%:*}"
}

tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT

for origin in "$@"; do
  origin="${origin%/}"
  case "$origin" in
    http://*|https://*) ;;
    *) echo "not an origin (need http:// or https://): $origin" >&2; exit 2 ;;
  esac
  hostport="${origin#*://}"
  if [ "$hostport" != "${hostport%%/*}" ]; then
    echo "an origin has no path: $origin" >&2
    exit 2
  fi

  echo "== $origin"
  plain="http://$hostport"
  requests=(
    "plain-http|$plain/"
    "index|$origin/index.html"
    "unknown|$origin/no-such-page-for-redirect-check"
    "double-slash|$origin//example.com"
    "relay|$origin/relay"
  )

  for entry in "${requests[@]}"; do
    label="${entry%%|*}"
    req="${entry#*|}"
    if ! code=$(curl -sS -m 20 -o /dev/null -D "$tmp" -w '%{http_code}' "$req" 2>&1); then
      bad "$label: $req did not answer ($code)"
      continue
    fi
    loc=$(grep -i '^location:' "$tmp" | tail -1 | tr -d '\r' | sed 's/^[Ll][Oo][Cc][Aa][Tt][Ii][Oo][Nn]:[[:space:]]*//')
    if [ -z "$loc" ]; then
      note "$label: $req -> HTTP $code, no Location"
      continue
    fi
    req_host=$(bare "$(host_of "$req")")
    loc_host=$(bare "$(location_host "$loc" "$req")")
    if [ "$loc_host" != "$req_host" ]; then
      bad "$label: $req -> HTTP $code, Location $loc (host $loc_host, not $req_host)"
    else
      note "$label: $req -> HTTP $code, Location $loc (same host)"
    fi
  done
done

if [ "$fail" -ne 0 ]; then
  echo "redirect check FAILED: a Location points at another host, or a request did not answer" >&2
  exit 1
fi
echo "redirect check passed: no Location points at another host"
