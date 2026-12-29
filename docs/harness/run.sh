#!/usr/bin/env bash
#
# VieKeys input-engine harness.
#
#   bash docs/harness/run.sh            # rebuild + verify golden.json
#   bash docs/harness/run.sh --regen    # rebuild + rewrite golden.json
#   bash docs/harness/run.sh --print    # dump the live vectors as JSON
#   bash docs/harness/run.sh --only as  # only vectors whose id matches
#
# Builds the real OpenKey C++ engine (Sources/OpenKey/engine) with a shim for
# the app-layer globals, then drives vKeyHandleEvent and compares the result
# with the committed golden vectors. Exits non-zero on any mismatch.
# Binaries go to a temp dir: nothing is written inside the repository except
# golden.json, and only with --regen.
#
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
ENGINE="$ROOT/Sources/OpenKey/engine"
GOLDEN="$HERE/golden.json"

BUILD="$(mktemp -d "${TMPDIR:-/tmp}/viekeys-harness.XXXXXX")"
trap 'rm -rf "$BUILD"' EXIT

CXX="${CXX:-clang++}"
FLAGS=(-std=c++17 -O1 -w -I "$ENGINE")

SRC=(
    "$ENGINE/Engine.cpp"
    "$ENGINE/Vietnamese.cpp"
    "$ENGINE/ConvertTool.cpp"
    "$ENGINE/Macro.cpp"
    "$ENGINE/SmartSwitchKey.cpp"
    "$HERE/shim.cpp"
    "$HERE/driver.cpp"
)

echo "== build ($CXX) from $ENGINE" >&2
"$CXX" "${FLAGS[@]}" "${SRC[@]}" -o "$BUILD/viekeys-harness"

# pass-through arguments, with the golden path always pinned to this directory
ARGS=("$@")
if [[ ${#ARGS[@]} -eq 0 ]]; then
    ARGS=(--verify)
fi
if [[ " ${ARGS[*]} " != *" --golden "* ]]; then
    ARGS+=(--golden "$GOLDEN")
fi

echo "== run: ${ARGS[*]}" >&2
"$BUILD/viekeys-harness" "${ARGS[@]}"
