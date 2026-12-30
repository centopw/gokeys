#!/usr/bin/env python3
"""Validate the smart-mode corpus and lexicons in data/smart.

Standard library only. Run from anywhere:

    python3 -I data/smart/check.py

Exits 0 only when every invariant holds; prints a summary table first.
"""

import os
import re
import sys
import unicodedata
from collections import Counter

ROOT = os.path.dirname(os.path.abspath(__file__))
MIN_TOTAL = 1500
MIN_CATEGORY = 100
MIN_PURE_VI = 250
MIN_PURE_EN = 200
MIN_AMBIGUOUS = 150
MIN_EN = 30000
MIN_VI = 5000
MIN_TEENCODE = 300
MIN_DERIVED_PAIRS = 30

# Teencode abbreviations that are not syllables in any reading; they belong to
# teencode.tsv only and must not leak into the syllable inventory.
ABBREVIATIONS_NOT_SYLLABLES = {"ko", "k", "kh", "khum", "hem", "hơm", "lun", "iu", "ny", "rep"}

# Forms the brief names explicitly; every one must appear inside {tc:...}.
REQUIRED_TEENCODE = ["k", "kh", "hông", "dc", "ntn", "z", "v", "bth", "ng", "nma", "cmt",
                     "stt", "gato", "uk", "ukm", "oke", "okela", "zui", "zô", "wên", "kó",
                     "bít", "thik", "hihi", "haha", "kkk", "nhữg"]
# The test split must be new material, not the dev split reworded.
MAX_FOUR_GRAM_SHARE = 0.05          # of test sentences
MAX_CLAUSE_REPEAT = 2               # dev sentences sharing a 3+ word clause
MIN_TEENCODE_FORMS_USED = 120
MAX_SINGLE_TEENCODE_SHARE = 0.05

CATEGORIES = ["ambiguous", "casual_chat", "gaming", "office_dev", "pure_en",
              "pure_vi", "shopping", "social_media", "study", "teencode_heavy"]
CATEGORY_MIN = {"pure_vi": MIN_PURE_VI, "pure_en": MIN_PURE_EN, "ambiguous": MIN_AMBIGUOUS}

# Pairs named in the brief: English word <-> the Vietnamese syllable its Telex
# keys produce.
REQUIRED_PAIRS = [
    ("his", "hí"), ("this", "thí"), ("as", "á"), ("is", "í"), ("car", "cả"),
    ("bar", "bả"), ("max", "mã"), ("box", "bõ"), ("been", "bên"), ("moon", "môn"),
    ("soon", "sôn"), ("room", "rôm"), ("see", "sê"), ("too", "tô"), ("how", "hơ"),
    ("test", "tét"), ("gas", "gá"), ("bus", "bú"),
]

# ---------------------------------------------------------------- Vietnamese

_VOWELS = {
    "a": ("a", None), "à": ("a", "huyen"), "á": ("a", "sac"), "ả": ("a", "hoi"), "ã": ("a", "nga"), "ạ": ("a", "nang"),
    "ă": ("ă", None), "ằ": ("ă", "huyen"), "ắ": ("ă", "sac"), "ẳ": ("ă", "hoi"), "ẵ": ("ă", "nga"), "ặ": ("ă", "nang"),
    "â": ("â", None), "ầ": ("â", "huyen"), "ấ": ("â", "sac"), "ẩ": ("â", "hoi"), "ẫ": ("â", "nga"), "ậ": ("â", "nang"),
    "e": ("e", None), "è": ("e", "huyen"), "é": ("e", "sac"), "ẻ": ("e", "hoi"), "ẽ": ("e", "nga"), "ẹ": ("e", "nang"),
    "ê": ("ê", None), "ề": ("ê", "huyen"), "ế": ("ê", "sac"), "ể": ("ê", "hoi"), "ễ": ("ê", "nga"), "ệ": ("ê", "nang"),
    "i": ("i", None), "ì": ("i", "huyen"), "í": ("i", "sac"), "ỉ": ("i", "hoi"), "ĩ": ("i", "nga"), "ị": ("i", "nang"),
    "o": ("o", None), "ò": ("o", "huyen"), "ó": ("o", "sac"), "ỏ": ("o", "hoi"), "õ": ("o", "nga"), "ọ": ("o", "nang"),
    "ô": ("ô", None), "ồ": ("ô", "huyen"), "ố": ("ô", "sac"), "ổ": ("ô", "hoi"), "ỗ": ("ô", "nga"), "ộ": ("ô", "nang"),
    "ơ": ("ơ", None), "ờ": ("ơ", "huyen"), "ớ": ("ơ", "sac"), "ở": ("ơ", "hoi"), "ỡ": ("ơ", "nga"), "ợ": ("ơ", "nang"),
    "u": ("u", None), "ù": ("u", "huyen"), "ú": ("u", "sac"), "ủ": ("u", "hoi"), "ũ": ("u", "nga"), "ụ": ("u", "nang"),
    "ư": ("ư", None), "ừ": ("ư", "huyen"), "ứ": ("ư", "sac"), "ử": ("ư", "hoi"), "ữ": ("ư", "nga"), "ự": ("ư", "nang"),
    "y": ("y", None), "ỳ": ("y", "huyen"), "ý": ("y", "sac"), "ỷ": ("y", "hoi"), "ỹ": ("y", "nga"), "ỵ": ("y", "nang"),
}
TONE_CHARS = set("àáảãạằắẳẵặầấẩẫậèéẻẽẹềếểễệìíỉĩịòóỏõọồốổỗộờớởỡợùúủũụừứửữựỳýỷỹỵ")
ONSETS = ["ngh", "ng", "nh", "ch", "gh", "gi", "kh", "ph", "qu", "th", "tr",
          "b", "c", "d", "đ", "g", "h", "k", "l", "m", "n", "p", "q", "r", "s", "t", "v", "x", ""]
NUCLEI = {"a", "ă", "â", "e", "ê", "i", "o", "ô", "ơ", "u", "ư", "y",
          "ai", "ao", "au", "ay", "âu", "ây", "eo", "êu", "ia", "iê", "iêu", "iu",
          "oa", "oă", "oe", "oi", "ôi", "ơi", "ua", "uâ", "uê", "ui", "uô", "uơ", "uy",
          "ưa", "ưi", "ưu", "ươ", "yê", "yêu",
          "oai", "oao", "oay", "oeo", "uây", "uôi", "uya", "uyê", "uyu", "ươi", "ươu", "uyp"}
NUCLEI_LONGEST = sorted(NUCLEI, key=len, reverse=True)
CODAS = {"c", "ch", "m", "n", "ng", "nh", "p", "t"}
OPEN_ONLY = {"ai", "ao", "au", "ay", "âu", "ây", "eo", "êu", "ia", "iêu", "iu", "oi", "ôi", "ơi",
             "ua", "uây", "ui", "uôi", "uya", "uyu", "ưa", "ưi", "ưu", "ươi", "ươu", "yêu",
             "oai", "oao", "oay", "oeo"}
STOP_CODAS = {"c", "ch", "p", "t"}
CONSONANTS = set("bcdđghklmnpqrstvx")


def _split_nucleus(rest, tone):
    for nuc in NUCLEI_LONGEST:
        if not rest.startswith(nuc):
            continue
        coda = rest[len(nuc):]
        if not coda:
            if nuc in ("ă", "â"):
                continue
            return (nuc, "", tone)
        if coda not in CODAS or nuc in OPEN_ONLY:
            continue
        if coda in STOP_CODAS and tone not in ("sac", "nang"):
            continue
        return (nuc, coda, tone)
    return None


def parse_syllable(word):
    if not word:
        return None
    word = unicodedata.normalize("NFC", word).lower()
    letters = []
    tone = None
    for ch in word:
        if ch in _VOWELS:
            base, mark = _VOWELS[ch]
            if mark is not None:
                if tone is not None:
                    return None
                tone = mark
            letters.append(base)
        elif ch in CONSONANTS:
            letters.append(ch)
        else:
            return None
    s = "".join(letters)
    for onset in ONSETS:
        if onset and not s.startswith(onset):
            continue
        rest = s[len(onset):]
        if not rest:
            continue
        got = _split_nucleus(rest, tone)
        if got is not None:
            return (onset, got[0], got[1], got[2])
    return None


def is_syllable(word):
    return parse_syllable(word) is not None


# --------------------------------------------------------------------- Telex

_MARKS = {"huyen": "\u0300", "sac": "\u0301", "hoi": "\u0309", "nga": "\u0303", "nang": "\u0323"}
_TONE_KEYS = {"s": "sac", "f": "huyen", "r": "hoi", "x": "nga", "j": "nang"}
_VOWEL_LETTERS = set("aăâeêioôơuưy")


def telex(keys):
    """Render Telex keystrokes to the Vietnamese spelling they produce."""
    out = []
    tone = None
    for ch in keys:
        if ch in _TONE_KEYS:
            if any(c in _VOWEL_LETTERS for c in out):
                if tone is not None:
                    return None
                tone = _TONE_KEYS[ch]
            else:
                out.append(ch)
            continue
        if ch == "z":
            if tone is not None:
                tone = None
            else:
                out.append(ch)
            continue
        if ch == "w":
            if out and out[-1] == "a":
                out[-1] = "ă"
            elif out and out[-1] == "o":
                out[-1] = "ơ"
            elif out and out[-1] == "u":
                out[-1] = "ư"
            else:
                out.append("ư")
            continue
        if ch == "d" and out and out[-1] == "d":
            out[-1] = "đ"
            continue
        if ch in "aeo" and out and out[-1] == ch:
            out[-1] = {"a": "â", "e": "ê", "o": "ô"}[ch]
            continue
        out.append(ch)
    s = "".join(out)
    if tone is None:
        return s
    idx = None
    for i, c in enumerate(s):
        if c in "ăâêôơư":
            idx = i
            break
    if idx is None:
        vpos = [i for i, c in enumerate(s) if c in _VOWEL_LETTERS]
        if not vpos:
            return None
        if len(vpos) == 1:
            idx = vpos[0]
        else:
            idx = vpos[-2] if s[vpos[-1]] in "ioyu" else vpos[-1]
    marked = unicodedata.normalize("NFC", s[idx] + _MARKS[tone])
    if len(marked) != 1:
        return None
    return s[:idx] + marked + s[idx + 1:]


# ------------------------------------------------------------------ helpers

TOKEN_RE = re.compile(r"\{([a-z]+):([^{}\s]+)\}")
PUNCT = ",.!?;:\"'()[]…-–—*“”‘’"
PUNCT_MAP = dict.fromkeys(map(ord, PUNCT + "/"), " ")


def strip_punct(token):
    return token.strip(PUNCT)


def dedup_key(sentence):
    """Markup, case, punctuation and spacing do not distinguish two sentences."""
    text = TOKEN_RE.sub(lambda m: m.group(2), sentence)
    text = unicodedata.normalize("NFC", text).casefold().translate(PUNCT_MAP)
    return re.sub(r"\s+", " ", text).strip()


def ngrams(sentence, n):
    tokens = dedup_key(sentence).split()
    return {tuple(tokens[i:i + n]) for i in range(len(tokens) - n + 1)}


def clauses(sentence):
    """Punctuation-delimited clauses of three or more words."""
    out = []
    for part in re.split(r"[,.!?;:…]+", dedup_key(sentence)):
        tokens = part.split()
        if len(tokens) >= 3:
            out.append(" ".join(tokens))
    return out


def is_number(token):
    return re.fullmatch(r"\d+([.,]\d+)*(?:[kKmM%])?|\d+[hm]|\d+[a-zA-Z]+", token) is not None


def read_text(path):
    with open(path, "rb") as f:
        raw = f.read()
    text = raw.decode("utf-8")
    return text


class Report:
    def __init__(self):
        self.problems = []
        self.tables = []

    def fail(self, where, message):
        self.problems.append((where, message))

    def table(self, title, rows):
        self.tables.append((title, rows))


# ----------------------------------------------------------------- lexicons

def load_lexicons(rep):
    lex = {}
    en_path = os.path.join(ROOT, "lexicon", "en.tsv")
    vi_path = os.path.join(ROOT, "lexicon", "vi.tsv")
    tc_path = os.path.join(ROOT, "lexicon", "teencode.tsv")

    for name, path in (("en", en_path), ("vi", vi_path), ("teencode", tc_path)):
        if not os.path.exists(path):
            rep.fail(name, "missing file " + path)
            return None

    def rows(path, ncols, name):
        text = read_text(path)
        if unicodedata.normalize("NFC", text) != text:
            rep.fail(name, "file is not NFC")
        out = []
        for lineno, line in enumerate(text.splitlines(), 1):
            if not line:
                rep.fail(name, "line %d: empty line" % lineno)
                continue
            cols = line.split("\t")
            if len(cols) != ncols:
                rep.fail(name, "line %d: %d columns, expected %d" % (lineno, len(cols), ncols))
                continue
            if any(c != c.strip() or not c for c in cols):
                rep.fail(name, "line %d: empty or padded column" % lineno)
                continue
            out.append((lineno, cols))
        return out

    en_rows = rows(en_path, 2, "en")
    vi_rows = rows(vi_path, 2, "vi")
    tc_rows = rows(tc_path, 3, "teencode")

    en = {}
    prev = None
    for lineno, (form, freq) in en_rows:
        if not re.fullmatch(r"[a-z][a-z'\-]*", form):
            rep.fail("en", "line %d: not a lowercase English form: %r" % (lineno, form))
        if form in en:
            rep.fail("en", "line %d: duplicate form %r" % (lineno, form))
        try:
            value = float(freq)
        except ValueError:
            rep.fail("en", "line %d: frequency is not a number: %r" % (lineno, freq))
            continue
        if value <= 0:
            rep.fail("en", "line %d: frequency must be positive" % lineno)
        if prev is not None and value > prev:
            rep.fail("en", "line %d: frequencies are not sorted" % lineno)
        prev = value
        if any(ch in TONE_CHARS for ch in form):
            rep.fail("en", "line %d: Vietnamese word in English list: %r" % (lineno, form))
        en[form] = value

    vi = {}
    prev = None
    for lineno, (form, freq) in vi_rows:
        if not is_syllable(form):
            rep.fail("vi", "line %d: not a well formed syllable: %r" % (lineno, form))
        if form in ABBREVIATIONS_NOT_SYLLABLES:
            rep.fail("vi", "line %d: teencode abbreviation in the syllable inventory: %r" % (lineno, form))
        if form != form.lower():
            rep.fail("vi", "line %d: form is not lowercase" % lineno)
        if form in vi:
            rep.fail("vi", "line %d: duplicate form %r" % (lineno, form))
        try:
            value = float(freq)
        except ValueError:
            rep.fail("vi", "line %d: frequency is not a number: %r" % (lineno, freq))
            continue
        if value <= 0:
            rep.fail("vi", "line %d: frequency must be positive" % lineno)
        if prev is not None and value > prev:
            rep.fail("vi", "line %d: frequencies are not sorted" % lineno)
        prev = value
        vi[form] = value

    teencode = {}
    kinds = Counter()
    for lineno, (form, meaning, kind) in tc_rows:
        if kind not in ("literal", "accented", "stretched"):
            rep.fail("teencode", "line %d: unknown kind %r" % (lineno, kind))
            continue
        if form in teencode:
            rep.fail("teencode", "line %d: duplicate form %r" % (lineno, form))
        if not is_syllable(meaning) and not all(is_syllable(w) for w in meaning.split()):
            rep.fail("teencode", "line %d: meaning is not standard Vietnamese: %r" % (lineno, meaning))
        has_marks = any(ch in TONE_CHARS for ch in form)
        if kind == "literal" and has_marks:
            rep.fail("teencode", "line %d: literal form carries tone marks: %r" % (lineno, form))
        if kind == "accented" and not has_marks:
            rep.fail("teencode", "line %d: accented form has no tone marks: %r" % (lineno, form))
        if kind == "stretched" and not re.search(r"(.)\1\1", form):
            rep.fail("teencode", "line %d: stretched form has no triple letter: %r" % (lineno, form))
        teencode[form] = (meaning, kind)
        kinds[kind] += 1

    if len(en) < MIN_EN:
        rep.fail("en", "only %d words, need %d" % (len(en), MIN_EN))
    if len(vi) < MIN_VI:
        rep.fail("vi", "only %d syllables, need %d" % (len(vi), MIN_VI))
    if len(teencode) < MIN_TEENCODE:
        rep.fail("teencode", "only %d entries, need %d" % (len(teencode), MIN_TEENCODE))
    for kind in ("literal", "accented", "stretched"):
        if kinds[kind] < 10:
            rep.fail("teencode", "kind %r has only %d entries" % (kind, kinds[kind]))

    rep.table("lexicons", [
        ("en.tsv", "words", len(en)),
        ("vi.tsv", "syllables", len(vi)),
        ("teencode.tsv", "entries", len(teencode)),
        ("teencode.tsv", "literal", kinds["literal"]),
        ("teencode.tsv", "accented", kinds["accented"]),
        ("teencode.tsv", "stretched", kinds["stretched"]),
    ])
    return en, vi, teencode


# ------------------------------------------------------------------- corpus

def load_corpus(rep):
    files = {}
    for name in ("dev", "test"):
        path = os.path.join(ROOT, "eval", name + ".tsv")
        if not os.path.exists(path):
            rep.fail("corpus", "missing file " + path)
            return None
        files[name] = path

    rows = []
    seen_ids = set()
    for name, path in files.items():
        text = read_text(path)
        if unicodedata.normalize("NFC", text) != text:
            rep.fail("corpus", "%s is not NFC" % path)
        for lineno, line in enumerate(text.splitlines(), 1):
            if not line:
                rep.fail("corpus", "%s:%d empty line" % (path, lineno))
                continue
            cols = line.split("\t")
            if len(cols) != 3:
                rep.fail("corpus", "%s:%d %d columns, expected 3" % (path, lineno, len(cols)))
                continue
            sid, cat, sentence = cols
            if not re.fullmatch(r"(dev|test)-\d{4}", sid):
                rep.fail("corpus", "%s:%d bad id %r" % (path, lineno, sid))
            if sid in seen_ids:
                rep.fail("corpus", "duplicate id %r" % sid)
            seen_ids.add(sid)
            if sid.split("-")[0] != name:
                rep.fail("corpus", "%s:%d id %r does not match the file" % (path, lineno, sid))
            if cat not in CATEGORIES:
                rep.fail("corpus", "%s:%d unknown category %r" % (path, lineno, cat))
            if not sentence or sentence != sentence.strip():
                rep.fail("corpus", "%s:%d sentence is empty or padded" % (path, lineno))
            rows.append((name, lineno, sid, cat, sentence))
    return rows


def check_sentence(rep, split, cat, sentence, en, vi, teencode):
    if sentence.count("{") != sentence.count("}"):
        rep.fail(cat, "%s unbalanced markup: %s" % (split, sentence))
        return ([], [])
    marked = [(m.group(1), m.group(2)) for m in TOKEN_RE.finditer(sentence)]
    leftover = TOKEN_RE.sub("", sentence)
    if "{" in leftover or "}" in leftover:
        rep.fail(cat, "%s malformed markup: %s" % (split, sentence))
    plain_text = TOKEN_RE.sub("\x00", sentence)
    plain_tokens = [t for t in (strip_punct(x) for x in plain_text.replace("\x00", " ").split()) if t]

    for tag, word in marked:
        if tag == "en":
            if any(ch in TONE_CHARS for ch in word):
                rep.fail(cat, "%s Vietnamese word marked as English: %s" % (split, sentence))
            elif word.lower() not in en:
                abbreviated = word.isupper() and len(word) >= 2 and word.isalpha()
                coded = not word.replace("'", "").isalpha()
                named = word[:1].isupper() and not is_syllable(word)
                if not (abbreviated or coded or named):
                    rep.fail(cat, "%s English token not in lexicon: %r in %s" % (split, word, sentence))
        elif tag == "tc":
            if word not in teencode:
                rep.fail(cat, "%s teencode token not in lexicon: %r in %s" % (split, word, sentence))
        else:
            rep.fail(cat, "%s unknown markup tag %r in %s" % (split, tag, sentence))

    if cat == "pure_vi" and marked:
        rep.fail(cat, "%s markup in pure Vietnamese sentence: %s" % (split, sentence))
    if cat == "pure_en" and plain_tokens:
        rep.fail(cat, "%s unmarked English token %r in %s" % (split, plain_tokens[0], sentence))

    for token in plain_tokens:
        if is_number(token):
            continue
        if not is_syllable(token):
            rep.fail(cat, "%s token is not a Vietnamese syllable: %r in %s" % (split, token, sentence))
        elif token.lower() not in vi:
            rep.fail(cat, "%s syllable missing from vi.tsv: %r in %s" % (split, token, sentence))
    return marked, plain_tokens


def check_corpus(rep, rows, en, vi, teencode):
    counts = Counter()
    split_counts = Counter()
    for split, lineno, sid, cat, sentence in rows:
        counts[cat] += 1
        split_counts[(split, cat)] += 1
        check_sentence(rep, split, cat, sentence, en, vi, teencode)

    total = len(rows)
    dev = sum(1 for r in rows if r[0] == "dev")
    if total < MIN_TOTAL:
        rep.fail("corpus", "only %d sentences, need %d" % (total, MIN_TOTAL))
    if not 0.55 <= dev / max(total, 1) <= 0.65:
        rep.fail("corpus", "split is %d/%d, not about 60/40" % (dev, total - dev))
    for cat in CATEGORIES:
        if counts[cat] < CATEGORY_MIN.get(cat, MIN_CATEGORY):
            rep.fail("corpus", "category %r has %d sentences, need %d"
                     % (cat, counts[cat], CATEGORY_MIN.get(cat, MIN_CATEGORY)))
        for split in ("dev", "test"):
            if split_counts[(split, cat)] == 0:
                rep.fail("corpus", "category %r has no %s sentence" % (cat, split))

    seen = {}
    for split, lineno, sid, cat, sentence in rows:
        key = dedup_key(sentence)
        if not key:
            rep.fail("corpus", "%s is empty once markup is removed" % sid)
        if key in seen:
            rep.fail("corpus", "duplicate sentence %r (%s and %s)" % (sentence, seen[key], sid))
        seen[key] = sid

    # Split leakage: the test half must be new material, not dev phrasing.
    dev_four = set()
    dev_rows = [r for r in rows if r[0] == "dev"]
    for split, lineno, sid, cat, sentence in dev_rows:
        dev_four.update(ngrams(sentence, 4))
    test_rows = [r for r in rows if r[0] == "test"]
    leak = Counter()
    for split, lineno, sid, cat, sentence in test_rows:
        if ngrams(sentence, 4) & dev_four:
            leak[cat] += 1
    if len(test_rows) and sum(leak.values()) > len(test_rows) * MAX_FOUR_GRAM_SHARE:
        rep.fail("corpus", "%d/%d test sentences share a 4-word run with dev (cap %.0f%%) %s"
                 % (sum(leak.values()), len(test_rows), 100 * MAX_FOUR_GRAM_SHARE, dict(leak)))

    # No clause of three or more words may appear in more than two dev sentences.
    clause_use = {}
    for split, lineno, sid, cat, sentence in dev_rows:
        for clause in clauses(sentence):
            clause_use.setdefault(clause, set()).add(sid)
    repeated = {c: sorted(ids) for c, ids in clause_use.items() if len(ids) > MAX_CLAUSE_REPEAT}
    for clause, ids in list(repeated.items())[:10]:
        rep.fail("corpus", "dev clause in %d sentences: %r" % (len(ids), clause))

    rep.table("split leakage", [
        ("test sentences sharing a dev 4-word run", "of %d" % len(test_rows), "%.1f%%"
         % (100.0 * sum(leak.values()) / max(1, len(test_rows)))),
        ("dev clauses (3+ words) above the cap", "cap %d sentences" % MAX_CLAUSE_REPEAT, len(repeated)),
    ] + [(cat, "4-word", "%d/%d" % (leak[cat], sum(1 for r in test_rows if r[3] == cat)))
         for cat in CATEGORIES])

    # the syllable inventory must cover every unmarked corpus token
    used_vi = Counter()
    for split, lineno, sid, cat, sentence in rows:
        for token in (strip_punct(x) for x in TOKEN_RE.sub("\x00", sentence).replace("\x00", " ").split()):
            if token and not is_number(token) and is_syllable(token):
                used_vi[token.lower()] += 1
    covered = sum(n for w, n in used_vi.items() if w in vi)
    total_vi = sum(used_vi.values()) or 1
    missing = sorted(w for w in used_vi if w not in vi)
    if missing:
        rep.fail("vi", "corpus syllables absent from vi.tsv: %s" % ", ".join(missing[:20]))
    if covered < total_vi:
        rep.fail("vi", "vi.tsv covers %d of %d unmarked corpus tokens" % (covered, total_vi))
    rep.table("vi coverage", [
        ("distinct unmarked tokens", "count", len(used_vi)),
        ("tokens found in vi.tsv", "share", "%.2f%%" % (100.0 * covered / total_vi)),
        ("missing forms", "count", len(missing)),
    ])

    rep.table("corpus", [
        ("total sentences", "", total),
        ("dev", "share", "%.1f%%" % (100.0 * dev / max(total, 1))),
        ("test", "share", "%.1f%%" % (100.0 * (total - dev) / max(total, 1))),
    ] + [(cat, "dev/test", "%d/%d" % (split_counts[("dev", cat)], split_counts[("test", cat)]))
         for cat in CATEGORIES])
    return counts


# --------------------------------------------------------------- ambiguity

def derived_pairs(en, vi):
    pairs = []
    for word in en:
        rendered = telex(word)
        if rendered and rendered != word and is_syllable(rendered) and rendered in vi:
            pairs.append((word, rendered))
    pairs.sort()
    return pairs


def check_ambiguity(rep, rows, en, vi, teencode):
    amb = [(split, s) for split, _, _, cat, s in rows if cat == "ambiguous"]
    if not amb:
        rep.fail("ambiguous", "no ambiguous sentences")
        return
    present_en = set()
    present_vi = set()
    for split, sentence in amb:
        for m in TOKEN_RE.finditer(sentence):
            if m.group(1) == "en":
                present_en.add(m.group(2).lower())
        plain = TOKEN_RE.sub("\x00", sentence)
        for token in (strip_punct(x) for x in plain.replace("\x00", " ").split()):
            if token:
                present_vi.add(token.lower())

    def senses(word, syl):
        return (word in present_en, syl in present_vi)

    missing = []
    for word, syl in REQUIRED_PAIRS:
        rendered = telex(word)
        if rendered != syl:
            rep.fail("ambiguous", "Telex(%r) is %r, pair says %r" % (word, rendered, syl))
        en_ok, vi_ok = senses(word, syl)
        if not (en_ok and vi_ok):
            missing.append("%s/%s%s%s" % (word, syl,
                                          "" if en_ok else " [no English sense]",
                                          "" if vi_ok else " [no Vietnamese sense]"))
    derived = derived_pairs(en, vi)
    covered = [p for p in derived if p[0] in present_en and p[1] in present_vi]
    if len(covered) < MIN_DERIVED_PAIRS:
        rep.fail("ambiguous", "only %d mechanically derived pairs appear in both senses, need %d"
                 % (len(covered), MIN_DERIVED_PAIRS))
    for item in missing:
        rep.fail("ambiguous", "pair missing a sense: " + item)
    rep.table("ambiguous", [
        ("required pairs", "present", "%d/%d" % (len(REQUIRED_PAIRS) - len(missing), len(REQUIRED_PAIRS))),
        ("derived pairs", "found", len(derived)),
        ("derived pairs", "used in both senses", len(covered)),
    ])


def check_teencode_usage(rep, rows, teencode):
    used = Counter()
    for split, lineno, sid, cat, sentence in rows:
        for m in TOKEN_RE.finditer(sentence):
            if m.group(1) == "tc":
                used[m.group(2)] += 1
    total = sum(used.values()) or 1
    if len(used) < MIN_TEENCODE_FORMS_USED:
        rep.fail("teencode", "only %d distinct forms used, need %d" % (len(used), MIN_TEENCODE_FORMS_USED))
    missing = [form for form in REQUIRED_TEENCODE if not used[form]]
    absent = [form for form in REQUIRED_TEENCODE if form not in teencode]
    for form in missing:
        rep.fail("teencode", "form named in the brief never appears in the corpus: %r" % form)
    for form in absent:
        rep.fail("teencode", "form named in the brief is missing from teencode.tsv: %r" % form)
    if used:
        form, count = used.most_common(1)[0]
        if count > total * MAX_SINGLE_TEENCODE_SHARE:
            rep.fail("teencode", "form %r is %d/%d of all teencode uses (cap %.0f%%)"
                     % (form, count, total, 100 * MAX_SINGLE_TEENCODE_SHARE))
    top4 = sum(n for _, n in used.most_common(4))
    rep.table("teencode usage", [
        ("distinct forms used", "count", len(used)),
        ("total uses", "count", total),
        ("brief forms present", "count", "%d/%d" % (len(REQUIRED_TEENCODE) - len(missing), len(REQUIRED_TEENCODE))),
        ("most used form", "share", "%.1f%%" % (100.0 * used.most_common(1)[0][1] / total) if used else "0"),
        ("four most used", "share", "%.1f%%" % (100.0 * top4 / total)),
        ("top forms", "", ", ".join("%s x%d" % (f, n) for f, n in used.most_common(6))),
    ])


# --------------------------------------------------------------------- main

def main():
    rep = Report()
    lexicons = load_lexicons(rep)
    if lexicons is None:
        print_report(rep)
        return 1
    en, vi, teencode = lexicons
    rows = load_corpus(rep)
    if rows is None:
        print_report(rep)
        return 1
    check_corpus(rep, rows, en, vi, teencode)
    check_teencode_usage(rep, rows, teencode)
    check_ambiguity(rep, rows, en, vi, teencode)
    print_report(rep)
    return 0 if not rep.problems else 1


def print_report(rep):
    for title, table in rep.tables:
        print("== %s ==" % title)
        width_a = max([len(str(row[0])) for row in table] + [4])
        width_b = max([len(str(row[1])) for row in table] + [4])
        for row in table:
            a, b = str(row[0]), str(row[1])
            rest = "  ".join(str(x) for x in row[2:])
            if rest:
                print("  %-*s  %-*s  %s" % (width_a, a, width_b, b, rest))
            elif b:
                print("  %-*s  %s" % (width_a, a, b))
            else:
                print("  %-*s" % (width_a, a))
        print()
    if rep.problems:
        print("FAILED: %d problem(s)" % len(rep.problems))
        shown = Counter()
        for where, message in rep.problems:
            shown[where] += 1
        print("by area:", dict(shown))
        for where, message in rep.problems[:40]:
            print("  [%s] %s" % (where, message))
        if len(rep.problems) > 40:
            print("  ... %d more" % (len(rep.problems) - 40))
    else:
        print("OK: all checks passed")


if __name__ == "__main__":
    sys.exit(main())
