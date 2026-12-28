#!/usr/bin/env bash
# The checks CI runs, in one command. Run it before every push: bash scripts/check.sh
# It runs everything, then lists what failed. "--quick" skips the Rust tests.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
quick=; [ "${1:-}" = --quick ] && quick=1
failed=()
step() { local name=$1; shift; echo "== $name"; "$@" || failed+=("$name"); }
# Type-checks the Windows-only code from Linux. It does not link or run anything; WindowsCI still builds and tests it.
windows_target() { rustup target list --installed 2>/dev/null | grep -qx x86_64-pc-windows-msvc; }

step format cargo fmt --all --check
step clippy cargo clippy --locked --workspace --exclude hush-installer --all-targets -- -D warnings
[ -n "$quick" ] || step "Rust tests" cargo test --locked --workspace --exclude hush-installer
# tract-linalg's build script assembles Linux objects here, which a Windows archiver rejects. A type check never
# reads that archive, so an empty placeholder is enough.
windows_check() {
  local stub status
  stub=$(mktemp -d)
  # shellcheck disable=SC2016  # written literally into the placeholder script
  printf '%s\n' '#!/bin/sh' 'for a; do case $a in -out:*) : > "${a#-out:}" ;; esac; done' > "$stub/ar"
  chmod +x "$stub/ar"
  AR_x86_64_pc_windows_msvc="$stub/ar" cargo check --locked --workspace --exclude hush-installer --all-targets --target x86_64-pc-windows-msvc
  status=$?
  rm -rf "$stub"
  return "$status"
}
if windows_target; then step "Windows check" windows_check
else echo "Skipped the Windows check: run 'rustup target add x86_64-pc-windows-msvc'"; fi

if [ ${#failed[@]} -gt 0 ]; then printf "FAILED: %s\n" "${failed[@]}"; exit 1; fi
echo "All checks passed."
