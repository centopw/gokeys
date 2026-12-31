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
# the expansion, Return is an end, and a trigger may hold punctuation or start
# a line with a digit. Tab is a `\t` inside the line, which the line format
# (`keys<TAB>field`) cannot hold twice, so its one case (a shortcut ending on
# Tab) is pinned by the golden vector `macro.tab` and the engine's own test. They are their own file so the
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
# A bracket word closed by a bracket: the legacy keeps the `]` as typed, so a
# port that drops it (the word behind the mark cannot use the key as a letter)
# is a failure the sweep has to hold. `[here]` is the shape, at every length.
python3 - > "$BUILD/seqbracket" <<'PY'
import itertools
al = "aeiouwsfrjn"
for n in range(1, 4):
    for t in itertools.product(al, repeat=n):
        w = "".join(t)
        for line in (f"[{w}] ", f"{{{w}}} ", f"b [{w}] ", f"b {{{w}}} "):
            print(line)
PY
for m in 0 4 2 1; do
    echo "$m seqbracket" >> "$JOBS"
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

echo "== sequences: $(wc -l < "$BUILD/seq3" | tr -d ' ') of 1-3 keys, $(wc -l < "$BUILD/seq4" | tr -d ' ') of 4 keys, $(wc -l < "$BUILD/seqwords" | tr -d ' ') multi-word, $(wc -l < "$BUILD/seqmacro" | tr -d ' ') shortcut, $(wc -l < "$BUILD/seqbracket" | tr -d ' ') bracket, $(wc -l < "$BUILD/seqlong" | tr -d ' ') long-word cases" >&2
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

python3 - "$BUILD" "$RUST" <<'PY'
import pathlib, subprocess, sys, unicodedata


def eats_before_the_word(legacy, port):
    """True when `legacy` is `port` with 1-2 contiguous characters deleted.

    A wider rule (any run at the start) would also forgive a port that leaves
    text it failed to delete on the field, so the one line where the legacy
    deletes a whole word is listed by its exact text below.
    """
    if len(port) - len(legacy) not in (1, 2):
        return False
    k = len(port) - len(legacy)
    return any(port[:i] + port[i + k:] == legacy for i in range(len(port) - k + 1))


# The legacy deletes a whole word taken back over a word break when the restore
# is on; the port puts its raw keys back (`dayx x<<e` is `e ` there, `dayxe`
# here). Exact text: no wider rule, or a port that leaves old text on the field
# would pass.
WHOLE_WORD_EATEN = {("4-seqwords", "dayx x<<e "): ("XYe ", "XYdayxe ")}


def letters(field):
    """The base letters of a field, without the Vietnamese marks."""
    stripped = unicodedata.normalize("NFD", field)
    return "".join(c for c in stripped if not unicodedata.combining(c))


def marks(field):
    """How many combining marks a field carries."""
    stripped = unicodedata.normalize("NFD", field)
    return sum(1 for c in stripped if unicodedata.combining(c))


def keeps_a_stretched_tone(keys, legacy, port):
    """True when the port keeps the tone a repeated tone key took off.

    A1: a closed syllable takes a repeat of its tone key as a letter —
    `dungsss` is `dúngss` — where the legacy undoes the tone at the second `s`
    and then rests on the raw keys (`dungs`, `dungss`). The two fields must have
    the same letters with the port carrying a mark the legacy dropped, and the
    line must end in a tone key.
    """
    if keys.rstrip()[-1:] not in ("s", "f", "r", "x", "j"):
        return False
    return letters(legacy) == letters(port) and marks(port) > marks(legacy)


def keeps_a_stretched_a(keys, legacy, port):
    """True when the port typed the `a` the legacy made a circumflex.

    A5: `ư` + `â` is not a cluster, so `chưa` + `a` is the stretched `chưaa`,
    where the legacy types the unspellable `chưâ`. The port's field must be the
    legacy's with that `â` written `aa`.
    """
    if not keys.rstrip().endswith("aa"):
        return False
    i = port.rfind("aa")
    return i > 0 and port[:i] + "â" + port[i + 2 :] == legacy


def completes_on_an_end(keys, legacy, port):
    """True when a shortcut the legacy typed raw completed on a new end.

    A2: Return and Tab end a shortcut, and so do the punctuation keys the
    legacy never completed on. The legacy left the keys (`ko` Return typed `ko`
    and a line break); the port types the expansion and the end key.
    """
    ends = ("\r ", "\t ", "! ", "? ", ") ", "] ", "} ", '" ', "' ")
    return keys.endswith(ends) and legacy == "XY" + keys and port != legacy


def mark_position(keys):
    """Where the `[`/`{` of this line is, or -1.

    A bracket is a word's mark at the start of the text and after any break
    (a space, a comma, a quote, a Return), and the port gives the bracket back
    and types the keys after it as a word of their own in both places (docs/05
    10a A3). A second bracket in the keys is a bracket of its own (`[false`).
    """
    i = next((i for i, c in enumerate(keys) if c in "[{"), -1)
    if i < 0 or any(c in keys[i + 1 :] for c in "[{"):
        return -1
    return i


def worth_checking_as_a_bracket(keys, port):
    """Is this line one the A3 reading applies to: text, a mark, then keys, then
    a break the word keeps beside it (`[tooi,`, `[tooi]`, `b [tooi,`)?

    `[` is the `ơ` key, so the legacy turns the mark into `ơ` and, when what
    follows cannot be a word starting with it, loses the bracket, the word or
    both (`[tooi` -> `toi`, `[nhaf` -> `[nhaf`). The port gives the bracket
    back and types the keys after it as a word of their own, so the answer for
    `a [X` must be `a [` + the port's answer for `a X` (docs/05 10a A3). These
    lines are checked against that in a second pass, with the port itself asked
    for the keys without the mark.
    """
    p = mark_position(keys)
    if p < 0 or keys[-1:] != " ":
        return False
    # The mark itself must be the word's first character: a `[` inside a word
    # (`fa[se`) is a bracket the legacy kept, not a mark that became `ơ`.
    body = keys.rstrip()
    if p == 0:
        head = ""
    else:
        head = keys[:p]
        if not head.rstrip() or head[-1] not in " ,.;:!?\"'(\t\r\n-":
            return False
    after = keys[p + 1 :]
    # `]` and `}` are the letter `ư` as much as an end, so the same keys below
    # do not type the same word there (`[a}` is `aƯ`, `[w}` is `ư`); those
    # lines cannot be checked this way and are counted apart.
    if any(c in keys for c in "]},"):
        return False
    # A first key that rewrites the `ơ` cell (`w`, a bracket) makes the word
    # behind the mark a different word than the same keys type alone.
    if after[0:1] in ("w", "[", "{", "]"):
        return False
    # A first key that is a tone key types a different word behind the `ơ`
    # (`[sss` is `[ss`, the `s` having marked the `ơ`), so it is not asked.
    if after[0:1] in ("s", "f", "r", "x", "j"):
        return False
    # A digit marks the `ơ` too (`[a7` is `[a7` and `a7` is `a7`), and the
    # word behind the mark is not the same word.
    if after[0:1].isdigit():
        return False
    # A digit anywhere marks the `ơ` (`[tooi7`, `[bieen6`): those wait for the
    # VNI sweep, whose lines the same rule checks.
    if any(c.isdigit() for c in keys):
        return False
    # A running `[` or a `[`+digit then a `[`: the keys hold a bracket of their
    # own (`[false`), which is a word of its own behind the mark.
    if len(body) > p + 2 and body[-1] in "[{":
        return False
    # A run of one repeated letter (`[aaa`, `[sss`) is a stretch the mark's
    # word reads differently: the sweep's own A1 lines cover it.
    if len(body) > p + 2 and len(set(body[p + 1 :])) == 1:
        return False
    # The head and the mark are typed as they are: the bracket is given back.
    return port.startswith("XY" + keys[: p + 1])


def lost_a_closing_bracket(keys, legacy, port):
    """True when the legacy kept a closing `]`/`}` and the port lost it.

    The port must never lose a character the person typed: a `]` the legacy
    kept is punctuation the port has to type too (`[here]` is `[hể]`). Where
    the port reads the key as the `ư` letter instead (`[a]` is `[aư`), the
    character is still there, as a different one.
    """
    body = keys.rstrip()
    if not body.endswith(("]", "}")):
        return False
    c = body[-1]
    if c not in legacy or c in port:
        return False
    return not any(h in port for h in "ưƯ")
build = pathlib.Path(sys.argv[1])
rust_dump = sys.argv[2]
ok = allowed = allowed_stretch = 0
allowed_end = 0
allowed_bracket_strict = 0
allowed_bracket_loose = 0
bracket_lines = {}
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
        # The bracket class (docs/05 10a A3) comes first: a word the legacy
        # typed without the `[`/`{` it started with looks exactly like the
        # "legacy ate text" difference with the mark put back, so the ate-text
        # allowance would swallow it. These are held and checked strictly
        # against the port itself, in a second pass.
        if ka == kb and worth_checking_as_a_bracket(ka, vb):
            bracket_lines.setdefault(leg.stem, []).append((ka, vb, mark_position(ka)))
            continue
        # A character the person typed is never lost: a closing bracket the
        # legacy kept stays on the field (`[here]` was `[hể`). This is a real
        # regression, so it is listed before any allowance can take the line.
        if ka == kb and lost_a_closing_bracket(ka, va, vb):
            failures.append(f"{leg.stem} {ka!r}: legacy {va!r} port {vb!r} (a closing bracket lost)")
            if len(failures) > 20:
                break
            continue
        # The one allowed difference: the port's field is the legacy field plus
        # a run of one or two characters that the legacy deleted from before
        # the word (its `backspaceCount` counted the character it was about to
        # type). Anything else — a missing letter, a different word, a character
        # deleted the other way round — is a regression.
        # A shortcut line has no allowance: a trigger that leaves 1-2 characters
        # behind is the #304 fault and must be listed (`/tks ` -> `/thanks`).
        if ka == kb and WHOLE_WORD_EATEN.get((leg.stem, ka)) == (va, vb):
            allowed += 1
            continue
        if not leg.stem.endswith("seqmacro") and ka == kb and eats_before_the_word(va, vb):
            allowed += 1
            continue
        # The same reading where the keys end on `]`/`}` or hold `,`, or where
        # the word behind the mark reads differently (`[a}` is `aƯ`): the mark
        # comes back and the word behind it is typed again. At the start of the
        # text and after a break alike (`b [a} ` is `b [aƯ `).
        mark = mark_position(ka)
        if (
            ka == kb
            and mark >= 0
            and ka[-1:] == " "
            and vb.startswith("XY" + ka[: mark + 1])
        ):
            allowed_bracket_loose += 1
            continue
        # A shortcut that ends on a key the legacy never ended on (docs/05 10a
        # A2): the port expands it, the legacy types the keys.
        if ka == kb and completes_on_an_end(ka, va, vb):
            allowed_end += 1
            continue
        # The stretched-word class (docs/05 10a A1): a repeat of a tone key on
        # a closed syllable is a letter, not the undo.
        if ka == kb and keeps_a_stretched_tone(ka, va, vb):
            allowed_stretch += 1
            continue
        # `ư` + `â` is not a cluster (A5): the second `a` is a letter. With the
        # restore on, the legacy throws the word back to raw keys instead.
        if ka == kb and (
            keeps_a_stretched_a(ka, va, vb)
            or (ka.rstrip().endswith("aa") and va == "XY" + ka and vb != va and "ư" in vb)
        ):
            allowed_stretch += 1
            continue
        failures.append(f"{leg.stem} {ka!r}: legacy {va!r} port {vb!r}")
        if len(failures) > 20:
            break
# The bracket class (docs/05 10a A3), checked strictly: for `[X` the port must
# type `[` + what it types for `X` alone. One run of the port per mask answers
# every line of that mask.
for stem, lines in sorted(bracket_lines.items()):
    mask = stem.split("-", 1)[0]
    # The keys of each line without the mark.
    keys = [k[:p] + k[p + 1 :] for k, _, p in lines]
    payload = "".join(k + "\n" for k in keys)
    out = subprocess.run([rust_dump, mask], input=payload, capture_output=True, text=True)
    if out.returncode != 0:
        failures.append(f"{stem}: asking the port for the bracket-less keys failed: {out.stderr[-200:]}")
        continue
    refs = [l.split("\t", 1)[1] for l in out.stdout.splitlines()]
    if len(refs) != len(lines):
        failures.append(f"{stem}: {len(refs)} answers for {len(lines)} bracket lines")
        continue
    for (k, shown, p), ref in zip(lines, refs):
        mark = k[p]
        want = ref[: p + 2] + mark + ref[p + 2 :]
        if shown == want:
            allowed_bracket_strict += 1
        else:
            failures.append(f"{stem} {k!r}: port {shown!r}, `{mark}` + its own {ref!r} is {want!r}")
print(f"identical lines: {ok}")
print(f"allowed BUG B lines (legacy ate text before the word): {allowed}")
print(
    f"allowed A3 lines (a bracket the legacy lost): {allowed_bracket_strict} checked"
    f" against the mark-less port, {allowed_bracket_loose} whose keys read differently"
)
print(f"allowed A1 lines (a repeated tone key kept its tone): {allowed_stretch}")
print(f"allowed A2 lines (a shortcut ended on a new key): {allowed_end}")
if failures:
    print(f"DIFFERENCES: {len(failures)}")
    for f in failures[:20]:
        print("  " + f)
    sys.exit(1)
print("OK: the two engines agree")
PY
