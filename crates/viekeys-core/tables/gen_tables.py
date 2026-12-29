#!/usr/bin/env python3
"""Generate `src/tables.rs` from the legacy engine's `Vietnamese.cpp`.

The legacy tables are the engine's vocabulary: vowel clusters, allowed end
consonants, the quick-telex rewrites and the five output code tables. Retyping
them by hand silently changes output, so they are parsed from the C++ source
that produced `docs/harness/golden.json` and emitted as `static` slices.

Usage (from the repository root):

    python3 crates/viekeys-core/tables/gen_tables.py ../../OpenKey/Sources/OpenKey/engine/Vietnamese.cpp
    rustfmt --edition 2021 crates/viekeys-core/src/tables.rs
"""

import re
import sys

# `KEY_*` in the legacy engine are macOS virtual keycodes; the port uses the
# character each key types instead, so the value is the ASCII code point.
KEYS = {
    **{chr(c): f"KEY_{chr(c).upper()}" for c in range(ord('a'), ord('z') + 1)},
    **{d: f"KEY_{d}" for d in "0123456789"},
    ' ': 'KEY_SPACE',
    '`': 'KEY_BACKQUOTE',
    '-': 'KEY_MINUS',
    '=': 'KEY_EQUALS',
    '[': 'KEY_LEFT_BRACKET',
    ']': 'KEY_RIGHT_BRACKET',
    '\\': 'KEY_BACK_SLASH',
    ';': 'KEY_SEMICOLON',
    "'": 'KEY_QUOTE',
    ',': 'KEY_COMMA',
    '.': 'KEY_DOT',
    '/': 'KEY_SLASH',
}
VALUE_OF_KEY = {v: k for k, v in KEYS.items()}


def strip_comments(src):
    src = re.sub(r'/\*.*?\*/', '', src, flags=re.S)
    return re.sub(r'//[^\n]*', '', src)


def slice_of(src, decl):
    """The balanced `{...}` initializer that follows `decl`."""
    start = src.index(decl)
    open_at = src.index('{', start)
    depth = 0
    for i in range(open_at, len(src)):
        if src[i] == '{':
            depth += 1
        elif src[i] == '}':
            depth -= 1
            if depth == 0:
                return src[open_at:i + 1]
    raise ValueError(f"unterminated initializer for {decl}")


TOKEN = re.compile(r"'(\\.|[^'])'|(KEY_[A-Z_0-9]+)|(0[xX][0-9A-Fa-f]+|\d+)|([A-Z_][A-Z_0-9]*)|([{}\[\],])")


def tokens(text):
    for m in TOKEN.finditer(text):
        lit, key, num, ident, punct = m.groups()
        if lit is not None:
            ch = lit[1] if lit[0] == '\\' else lit
            ch = {'n': '\n', 't': '\t', '\\': '\\', "'": "'", '0': '\0'}.get(ch, ch)
            if ch not in VALUE_OF_KEY:
                raise ValueError(f"unknown character literal {m.group(0)}")
            yield ('atom', ord(ch))
        elif key is not None:
            yield ('atom', ord(VALUE_OF_KEY[key]))
        elif num is not None:
            yield ('atom', int(num, 0))
        elif ident is not None:
            yield ('atom', ident)
        else:
            yield (punct, punct)


def parse(text):
    """Parse one initializer into nested lists; leaves are `atom` strings."""
    trees = []
    stack = [[]]
    for kind, value in tokens(text):
        if kind == '{':
            stack.append([])
        elif kind == '}':
            done = stack.pop()
            stack[-1].append(done)
        elif kind == '[':
            stack.append([])
        elif kind == ']':
            done = stack.pop()
            stack[-1].append(done)
        elif kind == ',':
            continue
        else:
            stack[-1].append(value)
    return stack[0]


def rust_expr(value, mask_fixup=True):
    if isinstance(value, int):
        return f'0x{value:X}'
    text = value
    if text.isdigit():
        return text
    if text[:2].lower() == '0x':
        return '0x' + text[2:].upper()
    return text


def is_masked(atom):
    return isinstance(atom, str) and '|' in atom


def num(atom):
    """Value of a leaf, for tables that need the number (keys, counts)."""
    if isinstance(atom, int):
        return atom
    return eval(atom, {}, {k: v for k, v in MASKS.items() if k in atom})


MASKS = {
    'CAPS_MASK': 0x10000,
    'TONE_MASK': 0x20000,
    'TONEW_MASK': 0x40000,
    'MARK1_MASK': 0x80000,
    'MARK2_MASK': 0x100000,
    'MARK3_MASK': 0x200000,
    'MARK4_MASK': 0x400000,
    'MARK5_MASK': 0x800000,
    'END_CONSONANT_MASK': 0x4000,
    'CONSONANT_ALLOW_MASK': 0x8000,
}


def split_top(text):
    """Top-level expressions of an initializer body (comma separated)."""
    out, depth, cur = [], 0, ''
    for ch in text:
        if ch in '{[':
            depth += 1
        elif ch in '}]':
            depth -= 1
        if ch == ',' and depth == 0:
            out.append(cur.strip())
            cur = ''
        else:
            cur += ch
    if cur.strip():
        out.append(cur.strip())
    return out


def flat_list(body, ty):
    items = [narrow(norm(rust_expr(x))) for x in split_top(body)]
    if ty == 'u32':
        items = [re.sub(r'\bKEY_[A-Z_0-9]+\b', r'(\g<0> as u32)', x) for x in items]
    return ', '.join(items)


def narrow(expr):
    """The two table-only masks belong to the cell's low half, which is u16."""
    return expr.replace('END_CONSONANT_MASK', 'END_CONSONANT').replace(
        'CONSONANT_ALLOW_MASK', 'CONSONANT_ALLOW')


def emit_list(w, name, body, ty, doc):
    w(f"/// {doc}\npub(crate) static {name}: &[{ty}] = &[\n")
    for item in split_top(body):
        item = item.strip()
        assert item[0] == '{' and item[-1] == '}', item
        w(f"    &[{flat_list(item[1:-1], ty)}],\n")
    w("];\n\n")


def emit_flat(w, name, body, ty, doc):
    w(f"/// {doc}\npub(crate) static {name}: &[{ty}] = &[\n")
    for item in split_top(body):
        w(f"    {norm(item)},\n")
    w("];\n\n")


def norm(text):
    """One line, single spaces around `|`."""
    text = ' '.join(text.split())
    return re.sub(r'\s*\|\s*', ' | ', text)


def emit_map_vec_vec(w, name, body, inner_ty, doc):
    w(f"/// {doc}\npub(crate) static {name}: &[(u16, &[&[{inner_ty}]])] = &[\n")
    for entry in split_top(body):
        entry = entry.strip()[1:-1].strip()
        key, rest = entry.split(',', 1)
        rest = rest.strip()
        assert rest[0] == '{' and rest[-1] == '}', rest[:30]
        w(f"    ({key.strip()}, &[\n")
        for row in split_top(rest[1:-1]):
            assert row[0] == '{' and row[-1] == '}', row
            w(f"        &[{flat_list(row[1:-1], inner_ty)}],\n")
        w("    ]),\n")
    w("];\n\n")


def emit_map_vec(w, name, body, key_ty, value_ty, doc):
    w(f"/// {doc}\npub(crate) static {name}: &[({key_ty}, &[{value_ty}])] = &[\n")
    for entry in split_top(body):
        entry = entry.strip()[1:-1].strip()
        key, rest = entry.split(',', 1)
        rest = rest.strip()
        assert rest[0] == '{' and rest[-1] == '}', rest[:30]
        if key_ty == 'u32':
            key = re.sub(r'\bKEY_[A-Z_0-9]+\b', r'(\g<0> as u32)', key.strip())
        w(f"    ({key.strip()}, &[{flat_list(rest[1:-1], value_ty)}]),\n")
    w("];\n\n")


def main(path):
    src = strip_comments(open(path).read())
    out = []
    w = out.append

    w("//! The legacy engine's word tables, generated from `Vietnamese.cpp`.")
    w("//!")
    w("//! Generated by `tables/gen_tables.py`; do not edit by hand. Every")
    w("//! golden vector depends on these values, so they are parsed from the C++")
    w("//! that produced the corpus:")
    w("//!")
    w("//! ```text")
    w("//! python3 crates/viekeys-core/tables/gen_tables.py \\")
    w("//!     ../../OpenKey/Sources/OpenKey/engine/Vietnamese.cpp")
    w("//! rustfmt --edition 2021 crates/viekeys-core/src/tables.rs")
    w("//! ```")
    w("")
    w("// `KEY_*` are the characters the keys type: the legacy engine used macOS")
    w("// virtual keycodes, but every table compares against the cell's low half,")
    w("// so the port's own key numbering works as long as it is consistent.")
    for ch, name in KEYS.items():
        w(f"pub const {name}: u16 = {hex(ord(ch))};")
    w("")
    w("use crate::cell::{TONE_MASK, TONEW_MASK};")
    w("")
    w("/// `END_CONSONANT_MASK`, narrowed to the half-cell the tables compare.")
    w("const END_CONSONANT: u16 = crate::cell::END_CONSONANT_MASK as u16;")
    w("/// `CONSONANT_ALLOW_MASK`, narrowed to the half-cell the tables compare.")
    w("const CONSONANT_ALLOW: u16 = crate::cell::CONSONANT_ALLOW_MASK as u16;")
    w("")

    emit_map_vec_vec(w, 'VOWEL', slice_of(src, '_vowel =')[1:-1], 'u16',
                     "`_vowel`: for each vowel key, the letter sequences that make it spellable.")
    emit_map_vec_vec(w, 'VOWEL_COMBINE', slice_of(src, '_vowelCombine =')[1:-1], 'u32',
                     "`_vowelCombine`: the legal vowel clusters; the first element says whether an end consonant may follow.")
    emit_map_vec_vec(w, 'VOWEL_FOR_MARK', slice_of(src, '_vowelForMark =')[1:-1], 'u16',
                     "`_vowelForMark`: the vowel/closing-consonant patterns a mark key accepts.")
    emit_list(w, 'CONSONANT_D', slice_of(src, '_consonantD =')[1:-1], '&[u16]',
              "`_consonantD`: words a `d` key may close (`đ`).")
    emit_list(w, 'CONSONANT_TABLE', slice_of(src, '_consonantTable =')[1:-1], '&[u16]',
              "`_consonantTable`: spellable opening consonants.")
    emit_list(w, 'END_CONSONANT_TABLE', slice_of(src, '_endConsonantTable =')[1:-1], '&[u16]',
              "`_endConsonantTable`: spellable closing consonants.")
    emit_flat(w, 'STANDALONE_W_BAD', slice_of(src, '_standaloneWbad =')[1:-1], 'u16',
              "`_standaloneWbad`: letters after which `w` is not a standalone `ư`.")
    emit_list(w, 'DOUBLE_W_ALLOWED', slice_of(src, '_doubleWAllowed =')[1:-1], '&[u16]',
              "`_doubleWAllowed`: two-letter openings that may take a standalone `w`.")
    emit_map_vec(w, 'QUICK_START_CONSONANT', slice_of(src, '_quickStartConsonant =')[1:-1], 'u16', 'u16',
                 "`_quickStartConsonant`: the `vQuickStartConsonant` rewrites.")
    emit_map_vec(w, 'QUICK_END_CONSONANT', slice_of(src, '_quickEndConsonant =')[1:-1], 'u16', 'u16',
                 "`_quickEndConsonant`: the `vQuickEndConsonant` rewrites.")
    emit_map_vec(w, 'QUICK_TELEX', slice_of(src, '_quickTelex =')[1:-1], 'u32', 'u16',
                 "`_quickTelex`: the `vQuickTelex` doubled-letter rewrites.")
    tables = split_top(slice_of(src, '_codeTable[] =')[1:-1])
    w("/// `_codeTable`: the five output charsets, each `key -> code units`.")
    w("pub(crate) static CODE_TABLE: [&[(u32, &[u16])]; 5] = [")
    for table in tables:
        w("    &[")
        for row in split_top(table[1:-1]):
            row = row.strip()[1:-1]
            key, rest = row.split(',', 1)
            rest = rest.strip()
            assert rest[0] == '{' and rest[-1] == '}', rest[:30]
            key = re.sub(r'\bKEY_[A-Z_0-9]+\b', r'(\g<0> as u32)', norm(key))
            w(f"        ({key}, &[{flat_list(rest[1:-1], 'u16')}]),")
        w("    ],")
    w("];")
    w("")
    open('crates/viekeys-core/src/tables.rs', 'w').write('\n'.join(x.rstrip('\n') for x in out) + '\n')
    print(f"wrote crates/viekeys-core/src/tables.rs ({len(out)} lines)")


if __name__ == '__main__':
    main(sys.argv[1])
