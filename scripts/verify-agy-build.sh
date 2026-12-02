#!/usr/bin/env bash
# Check that one AGY executable honors the two switches rtr uses to isolate a
# profile, then print the fingerprint entry to add to AGY_VERIFIED_BUILDS in
# src/tool_specs.rs. rtr starts an AGY build isolated only if its SHA-256 is in
# that list, so this is how a new AGY release becomes supported.
#
# The executable is copied into a scratch directory, and only that copy is
# hashed and run, so the printed fingerprint is the file that was exercised. It
# runs only inside sandbox-exec with a throwaway HOME: no IP network beyond
# loopback, no keychain tool or security services, no launchctl, and no writes
# anywhere under your real home.
#
# What this does NOT check: a completed Google sign-in. It never signs in, so
# what AGY does with a real token stays unverified. Helper programs AGY places
# in its own app-data directory are also outside the fingerprint.
#
# Usage: scripts/verify-agy-build.sh [path/to/agy]     (default: agy on PATH)
#        KEEP=1 keeps the scratch directory for inspection.
set -u
# Job control gives every background run its own process group, so the whole
# tree agy starts can be ended together.
set -m

agy_input=${1:-$(command -v agy || true)}
if [ -z "$agy_input" ] || [ ! -f "$agy_input" ] || [ ! -x "$agy_input" ]; then
  echo "usage: $0 [path/to/agy]  (no executable agy found)" >&2
  exit 2
fi
if [ "$(uname -s)" != "Darwin" ] || ! command -v sandbox-exec >/dev/null; then
  echo "this check needs macOS sandbox-exec; it cannot run on this platform" >&2
  exit 2
fi
real_home=$(cd "$HOME" && pwd -P)
root=$(mktemp -d "${TMPDIR:-/tmp}/rtr-agy-verify.XXXXXX")
root=$(cd "$root" && pwd -P)
case "$root/" in
  "$real_home"/*) echo "scratch directory $root is inside your home; set TMPDIR elsewhere" >&2; exit 2 ;;
esac

# End every process that still mentions the scratch directory: agy passes its
# log path to the helpers it starts, so stragglers are found by that path.
stop_leftovers() {
  pkill -TERM -f "$root" 2>/dev/null
  sleep 0.3
  pkill -KILL -f "$root" 2>/dev/null
}
cleanup() {
  stop_leftovers
  if [ "${KEEP:-0}" = 1 ]; then echo "kept: $root"; else rm -rf "$root"; fi
}
trap cleanup EXIT

# A clone is instant on APFS; fall back to a plain copy elsewhere.
agy=$root/agy
cp -c "$agy_input" "$agy" 2>/dev/null || cp "$agy_input" "$agy"
chmod 755 "$agy"
sha256=$(shasum -a 256 "$agy" | cut -d' ' -f1)

profile='(version 1)
(allow default)
(deny network*)
(allow network-bind (local ip "localhost:*"))
(allow network-inbound (local ip "localhost:*"))
(allow network-outbound (remote ip "localhost:*"))
(deny mach-lookup (global-name-regex #"^com\.apple\.(SecurityServer|securityd|security\.)"))
(deny file-write* (subpath (param "REAL_HOME")))
(deny process-exec (literal "/bin/launchctl") (literal "/usr/bin/security") (literal "/usr/bin/open"))'

# Start a sandboxed command in its own process group and end the whole group
# when `done_when` succeeds, the command exits, or the time limit passes.
sandboxed() { # <seconds> <done_when command or ''> <home> <stdout file> <KEY=VALUE or ''> <command...>
  local limit=$1 done_when=$2 home=$3 out=$4 extra=$5 ticks=0; shift 5
  mkdir -p "$home"
  (
    cd "$home" || exit 1
    # shellcheck disable=SC2086
    exec env -i PATH=/usr/bin:/bin HOME="$home" TERM=dumb LANG=en_US.UTF-8 $extra \
      sandbox-exec -D REAL_HOME="$real_home" -p "$profile" "$@" </dev/null >"$out" 2>&1
  ) &
  local pid=$!
  while kill -0 "$pid" 2>/dev/null && [ "$ticks" -lt $((limit * 2)) ]; do
    if [ -n "$done_when" ] && $done_when; then sleep 1; break; fi
    sleep 0.5
    ticks=$((ticks + 1))
  done
  kill -TERM -- "-$pid" 2>/dev/null
  sleep 0.5
  kill -KILL -- "-$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
}

# Run agy in print mode with a throwaway HOME. Not signed in, it starts its
# backend, logs where its state and sign-in live, then asks for authentication
# and waits. That request is the last evidence needed, so the run ends there.
run_agy() { # <name> <KEY=VALUE or ''> <agy args...>
  local name=$1 extra=$2; shift 2
  local dir=$root/$name
  mkdir -p "$dir"
  asked_for_authentication() { grep -qiF "authentication required" "$dir/out.txt" 2>/dev/null; }
  sandboxed 45 asked_for_authentication "$dir/home" "$dir/out.txt" "$extra" \
    "$agy" "$@" --log-file "$dir/agy.log" --print-timeout 15s -p hi
  touch "$dir/agy.log"
}

pass=0; fail=0
check() { # <description> <command...>
  local description=$1; shift
  if "$@" >/dev/null 2>&1; then echo "PASS  $description"; pass=$((pass + 1))
  else echo "FAIL  $description"; fail=$((fail + 1)); fi
}
absent() { ! grep -qF -- "$1" "$2"; }
forced='Using file-based token storage because AGY_CLI_FORCE_FILE_TOKEN_STORAGE is set'
keyring='Failed to load stored token from keyring'

sandboxed 20 '' "$root/version-home" "$root/version.txt" '' "$agy" --version
version=$(head -1 "$root/version.txt" 2>/dev/null | tr -cd '[:alnum:]._ -')
echo "agy      $agy_input"
echo "version  ${version:-unknown}"
echo "sha256   $sha256"
echo

echo "## isolated: --app_data_dir plus AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true"
run_agy isolated AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true --app_data_dir=../rtr-profile
home=$root/isolated/home
check "agy used the given directory as its app data dir" \
  grep -qF "CLI app data directory: $home/rtr-profile" "$root/isolated/agy.log"
check "agy reported file-based token storage forced by the variable" \
  grep -qF "$forced" "$root/isolated/agy.log"
check "agy made no keyring attempt for its sign-in token" \
  absent "$keyring" "$root/isolated/agy.log"
check "agy wrote its state into that directory" test -f "$home/rtr-profile/installation_id"
check "agy created no default app dir under HOME" test ! -e "$home/.gemini/antigravity-cli"
check "agy asked for authentication (the profile holds no sign-in)" \
  grep -qiF "authentication required" "$root/isolated/out.txt"

echo "## credential file: a planted token file is what agy reads"
mkdir -p "$root/credential/home/rtr-profile"
printf 'not a token' >"$root/credential/home/rtr-profile/antigravity-oauth-token"
run_agy credential AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true --app_data_dir=../rtr-profile
check "agy failed to parse the planted <app data dir>/antigravity-oauth-token" \
  grep -qF "failed to load stored token: failed to unmarshal token" "$root/credential/agy.log"
check "agy still made no keyring attempt in that run" \
  absent "$keyring" "$root/credential/agy.log"
check "agy did not overwrite or remove the planted file" \
  grep -qxF "not a token" "$root/credential/home/rtr-profile/antigravity-oauth-token"

echo "## control: without the switches agy uses its default home and the keyring"
run_agy control ''
home=$root/control/home
check "control used the default app data dir" \
  grep -qF "CLI app data directory: $home/.gemini/antigravity-cli" "$root/control/agy.log"
check "control did not force file-based token storage" absent "$forced" "$root/control/agy.log"
check "control tried the keyring (blocked by the sandbox)" \
  grep -qF "$keyring" "$root/control/agy.log"

stop_leftovers
check "no process from these runs is still alive" bash -c "! pgrep -f '$root' >/dev/null"

echo
echo "RESULT: $pass passed, $fail failed"
if [ "$fail" -ne 0 ]; then
  echo "This build is NOT verified. Do not add its fingerprint; use rtr bypass for it."
  exit 1
fi
arch=$(uname -m)
cat <<ENTRY

Without a sign-in, this build keeps its state and its sign-in file in the given
directory and leaves the keyring alone. A completed Google sign-in was not
tested. To support it, add this entry to AGY_VERIFIED_BUILDS in src/tool_specs.rs:

    VerifiedBuild {
        sha256: "$sha256",
        label: "AGY ${version:-unknown} (macOS $arch)",
    },
ENTRY
