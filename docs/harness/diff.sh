#!/usr/bin/env bash
#
# goKeys differential harness: this engine against the legacy C++ engine.
#
#   bash docs/harness/diff.sh                           # the full sweep (~35 s)
#   OPENKEY=/path/to/OpenKey bash docs/harness/diff.sh  # another checkout
#
# Builds the legacy engine (sibling checkout `../OpenKey`, or `$OPENKEY`) and
# the Rust dump into a temp directory, then feeds both every 1-3 key sequence
# of a fixed alphabet under the default settings and under every single engine
# setting, for all four input methods, every 4-key sequence of a smaller
# alphabet under the settings that change the word length or take it back, and
# a set of 31-64 character words at the buffer's edge. The temp directory is
# removed on exit. It also fails if the engine crate prints anything.
#
# One class of difference is expected and allowed: the legacy engine counts the
# character it is about to type in `backspaceCount`, so a bare horn key after a
# one-letter word that already has a tone deletes one character of text BEFORE
# the word (`oj}`, `as[`, `isw`, `if{`). This port never deletes past the start
# of the word, which is the one deliberate difference from legacy (listed in
# `docs/05-feature-parity.md` §10a). A line agrees when the legacy text is the
# port's text with a run of one or two characters removed (the ones the legacy
# ate), and nothing else differs. Anything else is a regression and fails.
#
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
OPENKEY="${OPENKEY:-$(cd "$HERE/../../../OpenKey" 2>/dev/null && pwd || true)}"
ENGINE="${OPENKEY:+$OPENKEY/Sources/OpenKey/engine}"
CXX="${CXX:-clang++}"
PARALLEL="${PARALLEL:-$(nproc 2>/dev/null || echo 8)}"

if [[ -z "$ENGINE" || ! -f "$ENGINE/Engine.cpp" ]]; then
    echo "diff.sh: the legacy engine is not at ../OpenKey/Sources/OpenKey/engine" >&2
    echo "         set OPENKEY=/path/to/OpenKey to point at a checkout" >&2
    exit 2
fi

BUILD="$(mktemp -d "${TMPDIR:-/tmp}/gokeys-diff.XXXXXX")"
trap 'rm -rf "$BUILD"' EXIT
mkdir -p "$BUILD/out"

echo "== build legacy ($CXX) from $ENGINE" >&2
"$CXX" -std=c++17 -O1 -w -I "$ENGINE" \
    "$ENGINE/Engine.cpp" "$ENGINE/Vietnamese.cpp" "$ENGINE/ConvertTool.cpp" \
    "$ENGINE/Macro.cpp" "$ENGINE/SmartSwitchKey.cpp" \
    "$HERE/shim.cpp" "$HERE/diff_legacy.cpp" -o "$BUILD/legacy"

echo "== build the Rust dump" >&2
(cd "$ROOT" && cargo build -q -p gokeys-core --example harness_dump)
RUST="$ROOT/target/debug/examples/harness_dump"

# A macro table for both sides, so the macro path (including Return as a break)
# is swept too. The punctuation and digit triggers cover the paths where the
# trigger's keys never join the word (`/tks`, `2fa`); the sequences that use
# them are added to `seqwords` below.
# No single-letter trigger: OpenKey compares key codes there and expands `w `
# to `anh ` (the documented difference), which would fire on every line.
export DIF_MACROS="ko=không;btw=by the way;/tks=thanks;2fa=two factor auth"
# The alphabets: every vowel, every tone key, the modifiers, a spread of
# consonants, the horn keys and the VNI digits. Return is `\r` and Tab is `\t`
# in a line, so the word-break keys are part of the sweep. The 4-key run uses a smaller
# alphabet (double letters dropped: `oo`, `ee` and `aa` are their own families
# and are covered at 1-3 keys) so the whole sweep stays under a minute; it
# keeps the horn keys, because the delete-before-the-word class lives there.
AL3="aeiouywsfrxjdnc[}178"
AL4="aeiouwsfrjn[}"

gen() { # gen <alphabet> <max length>
    python3 - "$1" "$2" <<'PY'
import itertools, sys
al, top = sys.argv[1], int(sys.argv[2])
out = sys.stdout
for n in range(1, top + 1):
    for t in itertools.product(al, repeat=n):
        out.write("".join(t) + " \n")
PY
}

gen "$AL3" 3 > "$BUILD/seq3"
# 1-3 keys over a small alphabet that includes Return (`\r`) and Tab (`\t`).
gen "aksr\r\t" 3 > "$BUILD/seqbrk"
gen "$AL4" 4 > "$BUILD/seq4"
# The same sequences again as the *second* word: a count that is only right for
# the first word of a text hid the space-eating bug, so every sequence runs both
# ways.
for f in seq3 seq4; do
    sed 's/^/b /' "$BUILD/$f" > "$BUILD/${f}b"
done
# Long words: the buffer is 32 cells, and a quick-consonant rewrite of a full
# word used to read past it.
{
    printf 'ffffffffffffffffffffffffffffffff \n'
    printf 'fffffffffffffffffffffffffffffffff \n'
    printf 'ffffffffffffffffffffffffffffffff sp \n'
    printf 'jjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjj \n'
    printf 'f47ac10b58cc4372a5670e02b2c3d479 \n'
    printf 'f47ac10b58cc4372a5670e02b2c3d4790 \n'
    printf 'f47ac10b58cc4372a5670e02b2c3d4790f47ac10b58cc4372a5670e02b2c3d4790 \n'
    printf 'wskdjfhgqpwoeirutyalskdjfhgzmxncbvqpwoeirutng \n'
} > "$BUILD/seqlong"
# Two words: a space is a key of its own in these lines, so `b isw` crosses the
# word boundary. The count of characters a word has on the field has to start
# again at the space, or the second word's edit deletes the space and the first
# word with it.
{
    for first in b toi aas d; do
        for second in isw "as[" "oj}" if aw uos aaw; do
            printf '%s %s \n' "$first" "$second"
        done
    done
    printf 'toi la isw \n'
    printf 'b a isw \n'
    printf 'a b as[ \n'
    # A backspace over a space takes the previous word back, and typing there
    # must edit the word the person sees (`mus k<<is` -> `muis`).
    printf 'mus k<<is \n'
    printf 'umf s<<s \n'
    printf 'bau r<<rir \n'
    printf 'dayx x<<e \n'
    printf 'oi3 i2<<2 \n'
    printf 'b <us[ \n'
    printf 'b i<s w \n'
    printf 'toi la<sp<is\n'
} | sort -u > "$BUILD/seqwords"
# Shortcuts, which only the macro table reaches: the break key replays after
# the expansion, Return is a break and Tab is not, and a trigger may hold
# punctuation or start a line with a digit. They are their own file so the
# 1-2 character allowance for "OpenKey ate text before the word" cannot excuse
# a shortcut that leaves part of its trigger behind (an engine typing
# `/thanks` for `/tks` looked the same as the allowed difference). `mo,<ko `
# is a trigger that must not expand inside the word the backspace took back.
# The Rust dump reads lines with `lines()`, which drops a trailing CR, so a
# Return is never the last character of a line: every line ends with the same
# ` ` the generators add.
{
    printf 'ko \n'
    printf 'ko\r \n'
    printf 'ko\t \n'
    printf 'ko, \n'
    printf 'btw \n'
    printf 'btw, \n'
    printf '/tks \n'
    printf '/tks\r \n'
    printf '2fa \n'
    printf '2fa\r \n'
    printf 'anh 2fa \n'
    printf 'ko btw \n'
    printf 'mo,<ko \n'
} | sort -u > "$BUILD/seqmacro"
echo "== sequences: $(wc -l < "$BUILD/seq3" | tr -d ' ') of 1-3 keys, $(wc -l < "$BUILD/seq4" | tr -d ' ') of 4 keys, $(wc -l < "$BUILD/seqwords" | tr -d ' ') multi-word, $(wc -l < "$BUILD/seqmacro" | tr -d ' ') shortcut, $(wc -l < "$BUILD/seqlong" | tr -d ' ') long-word cases" >&2

# mask 0 is the legacy default; then each engine setting on its own.
MASKS="0 1 2 4 8 16 32 64 128"
JOBS="$BUILD/jobs"
: > "$JOBS"
for mask in $MASKS; do
    for method in 0 1 2 3; do
        m=$((mask | (method << 8)))
        echo "$m seq3" >> "$JOBS"
    done
done
# The same 1-3 key sequences as the second word: a fresh engine per word hid
# every fault that needs a space before the word.
for mask in 0 1 2 4 16 64 128; do
    echo "$mask seq3b" >> "$JOBS"
done
for mask in 256 257 260; do
    echo "$mask seq3b" >> "$JOBS"
done
# 4 keys under the settings that change the word length or take it back:
# default, VNI, modern orthography, restore-if-wrong-spelling, spell off.
for m in 0 256 2 4 1; do
    echo "$m seq4" >> "$JOBS"
    echo "$m seq4b" >> "$JOBS"
done
# The long words under the settings that rewrite them (quick consonant), the
# restore path and the defaults, for both methods. A long word whose tail is
# rewritten is at the buffer's edge, which is where the old panic lived.
for m in 0 1 2 4 64 128 192 4 256 320 384 260 257 258; do
    echo "$m seqlong" >> "$JOBS"
done
# Two-word sequences under the settings that decide where a word starts and
# whether it is taken back.
for m in 0 2 256 4 5 258; do
    echo "$m seqwords" >> "$JOBS"
    echo "$m seqmacro" >> "$JOBS"
done
# Enter and Tab in the 4-key alphabet too, so a break key shows up in every
# position.
for m in 0 4 256; do
    echo "$m seqbrk" >> "$JOBS"
done

run_job() { # run_job <mask> <sequence file> <name>
    # A failing job records itself instead of taking the whole run down: with
    # `set -e` the script would exit, the EXIT trap would remove the temp
    # directory, and every other job would then fail on the missing file.
    "$BUILD/legacy" "$1" < "$2" > "$BUILD/out/$3.leg" 2>"$BUILD/out/$3.leg.err" \
        || echo "$3 (mask $1): the legacy engine failed" >> "$BUILD/failed"
    "$RUST" "$1" < "$2" > "$BUILD/out/$3.rust" 2>"$BUILD/out/$3.rust.err" \
        || echo "$3 (mask $1): the port failed" >> "$BUILD/failed"
}

export -f run_job
export BUILD RUST

echo "== run $(( $(wc -l < "$JOBS") )) comparisons, $PARALLEL at a time" >&2
# shellcheck disable=SC2016
xargs -P "$PARALLEL" -L 1 bash -c 'run_job "$0" "$BUILD/$1" "$0-$1"' < "$JOBS" || true

if [[ -s "$BUILD/failed" ]]; then
    echo "diff.sh: a run failed:" >&2
    sort -u "$BUILD/failed" | head -10 >&2
    for err in "$BUILD"/out/*.err; do
        [[ -s "$err" ]] && { echo "--- $err" >&2; head -5 "$err" >&2; }
    done
    exit 1
fi

# The engine must never write anything but its edit: a stray print would put
# what people type into the daemon's log. `tests/hygiene.rs` checks this too;
# the grep makes the failure visible even when only this script was run.
if grep -rnE '(^|[^a-zA-Z_])(println|eprintln|dbg|print)!' "$ROOT/crates/gokeys-core/src"; then
    echo "diff.sh: the engine crate prints; that would log what people type" >&2
    exit 1
fi

python3 - "$BUILD" <<'PY'
import pathlib, sys


def eats_before_the_word(legacy, port):
    """True when `legacy` is `port` with 1-2 contiguous characters deleted."""
    if len(port) - len(legacy) not in (1, 2):
        return False
    k = len(port) - len(legacy)
    return any(port[:i] + port[i + k:] == legacy for i in range(len(port) - k + 1))


build = pathlib.Path(sys.argv[1])
ok = allowed = 0
failures = []
for leg in sorted((build / "out").glob("*.leg")):
    rust = leg.with_suffix(".rust")
    a = leg.read_text().splitlines()
    b = rust.read_text().splitlines()
    if len(a) != len(b):
        failures.append(f"{leg.stem}: {len(a)} lines vs {len(b)}")
        continue
    for la, lb in zip(a, b):
        if la == lb:
            ok += 1
            continue
        ka, va = la.split("\t", 1)
        kb, vb = lb.split("\t", 1)
        # The one allowed difference: the port's field is the legacy field plus
        # a run of one or two characters that the legacy deleted from before
        # the word (its `backspaceCount` counted the character it was about to
        # type). Anything else — a missing letter, a different word, a character
        # deleted the other way round — is a regression.
        # A shortcut line has no allowance: a trigger that leaves 1-2 characters
        # behind is the #304 fault and must be listed (`/tks ` -> `/thanks`).
        if not leg.stem.endswith("seqmacro") and ka == kb and eats_before_the_word(va, vb):
            allowed += 1
            continue
        failures.append(f"{leg.stem} {ka!r}: legacy {va!r} port {vb!r}")
        if len(failures) > 20:
            break
print(f"identical lines: {ok}")
print(f"allowed BUG B lines (legacy ate text before the word): {allowed}")
if failures:
    print(f"DIFFERENCES: {len(failures)}")
    for f in failures[:20]:
        print("  " + f)
    sys.exit(1)
print("OK: the two engines agree")
PY
