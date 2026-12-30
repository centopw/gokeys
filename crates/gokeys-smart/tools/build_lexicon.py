#!/usr/bin/env python3
"""Build crates/gokeys-smart/data/lexicon.bin from data/smart/lexicon/*.tsv.

Run from anywhere:

    python3 -I crates/gokeys-smart/tools/build_lexicon.py

Deterministic: the same inputs produce the same bytes, sorted by form bytes.
The format is read by `src/lexicon.rs`.

    magic  b"VKLX01\\0\\0"
    u32    table count
    Then, for each table (en, vi, teencode, syllable), in that order:
      u32 count
      u32 blob_len
      u8[blob_len]      forms, concatenated, sorted by bytes
      u32[count + 1]    offsets into the blob
      i16[count]        log-frequency, 100 * ln(freq)
"""

import math
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
CRATE = os.path.dirname(HERE)
ROOT = os.path.dirname(os.path.dirname(CRATE))
SRC = os.path.join(ROOT, "data", "smart", "lexicon")
OUT = os.path.join(CRATE, "data", "lexicon.bin")

def base_of(form):
    """The form with its tone marks removed (the tone lives on the vowel)."""
    table = {}
    for base, group in (
        ("a", "aàáảãạ"), ("ă", "ăằắẳẵặ"), ("â", "âầấẩẫậ"), ("e", "eèéẻẽẹ"),
        ("ê", "êềếểễệ"), ("i", "iìíỉĩị"), ("o", "oòóỏõọ"), ("ô", "ôồốổỗộ"),
        ("ơ", "ơờớởỡợ"), ("u", "uùúủũụ"), ("ư", "ưừứửữự"), ("y", "yỳýỷỹỵ"),
    ):
        for ch in group:
            table[ch] = base
    return "".join(table.get(ch, ch) for ch in form)


def log_freq(freq):
    v = 0 if freq <= 0 else round(100 * math.log(freq))
    return max(-32768, min(32767, v))


def read_tsv(name):
    path = os.path.join(SRC, name)
    rows = []
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            line = line.rstrip("\n")
            if not line:
                continue
            cols = line.split("\t")
            rows.append(cols)
    return rows


def build_table(entries, raw=False):
    """entries: list of (form, value) -> table bytes.

    `raw` stores the value as it stands instead of 100 * ln(value); the teencode
    table stores its kind that way.
    """
    entries = sorted(entries, key=lambda e: e[0].encode("utf-8"))
    blob = bytearray()
    offsets = [0]
    freqs = []
    for form, freq in entries:
        blob.extend(form.encode("utf-8"))
        offsets.append(len(blob))
        freqs.append(int(freq) if raw else log_freq(freq))
    out = bytearray()
    out.extend(struct.pack("<II", len(entries), len(blob)))
    out.extend(blob)
    out.extend(struct.pack("<%dI" % len(offsets), *offsets))
    out.extend(struct.pack("<%dh" % len(freqs), *freqs))
    return bytes(out)


def main():
    en = [(r[0], float(r[1])) for r in read_tsv("en.tsv")]
    vi_raw = [(r[0], float(r[1])) for r in read_tsv("vi.tsv")]
    tc = [(r[0], {"literal": 1, "accented": 2, "stretched": 3}[r[2]])
          for r in read_tsv("teencode.tsv")]

    # One entry per toned spelling, plus, per tone stripped base, the
    # frequency a single toned variant of that base can expect.
    families = {}
    for form, freq in vi_raw:
        base = base_of(form)
        agg, n = families.get(base, (0.0, 0))
        families[base] = (agg + freq, n + 1)
    vi = vi_raw
    syll = [(base, agg / (n + 1)) for base, (agg, n) in families.items()]

    tables = [build_table(en), build_table(vi), build_table(tc, raw=True), build_table(syll)]
    blob = bytearray(b"VKLX01\0\0")
    blob.extend(struct.pack("<I", len(tables)))
    for t in tables:
        blob.extend(t)

    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "wb") as fh:
        fh.write(blob)
    print("en %d  vi %d  teencode %d  syllable %d  bytes %d"
          % (len(en), len(vi), len(tc), len(syll), len(blob)))


if __name__ == "__main__":
    sys.exit(main())
