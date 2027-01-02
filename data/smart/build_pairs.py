#!/usr/bin/env python3
"""Build lexicon/pairs-vi.tsv, pairs-en.tsv (which word follows which),
borrowed.tsv (how often a Vietnamese line holds an English word) and names.tsv
(the clashing words that are names inside a Vietnamese sentence).

    cargo run --release -p gokeys-smart --example smart_eval -- --clashes > clashes.tsv
    python3 -I data/smart/build_pairs.py clashes.tsv OpenSubtitles.en-vi.vi OpenSubtitles.en-vi.en

`clashes.tsv` holds the English words whose Telex keys compose a Vietnamese word
(`car` -> `cả`); only those need a neighbour to be told apart. The two corpus
files are OPUS OpenSubtitles v2018, en-vi, Moses format.

A row is `previous word <TAB> value`: 100 * ln(P(word | previous) / P(word)), for
the pairs whose neighbour makes the word likelier. A pair that is missing says
nothing: chat uses words the subtitles never put together.
Every 200th line
is left out of the counts and is the held-out set (see README.md).
"""

import collections
import math
import multiprocessing
import os
import re
import sys
import unicodedata

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "lexicon")
HELD_OUT = 200
# A pair seen less often is noise, and a neighbour seen less often says nothing.
MIN_PAIR = 4
MIN_PREVIOUS = 200
# Absolute discounting: what each seen pair gives up to the unseen ones.
DISCOUNT = 0.75
# A pair that says less than this is not worth its bytes.
WORTH = 40
# Nobody borrows a word this frequent in English (per million): `is`, `of`, `here`.
FUNCTION_WORD = 500
# Words chat and offices borrow and film subtitles hardly know, and what they count
# for (per million). Only words whose Vietnamese twin is rare or keeps to a few
# neighbours: `quest` and `ref` are not here, because `quét` and `rè` are everyday words.
CHAT = (
    "air asap aura best boost bots box burst chest cost docs dorm gems hero host kits list "
    "lose mana meme mics mix nerf pair photos refer reset row seen sos sus trust visa"
).split()
CHAT_FREQUENCY = 20
# The mangrove `sú`, which subtitles do not know and chat's `sus` would take.
BY_HAND = {"cây sú": 500, "rễ sú": 500, "rừng sú": 500, "trái sú": 500}
# A name: seen this often with a capital after a lower-case word in Vietnamese lines
# (`ở Los Angeles`), and this many times as often as its Vietnamese twin is (`Ló`).
MIN_NAME = 4
NAME_ODDS = 4
# Films hardly know the Vietnamese names and dishes these keys also type: Ân, Dân, Hân,
# Lân, Lẩu, Lê, Mây, Bôn, Dê, Vê.
VIETNAMESE_NAMES = set("ana dana hana lana laura lee maya boo dee vee".split())
TOKEN = re.compile(r"[^\W\d_]+(?:['’-][^\W\d_]+)*|[.!?,;:…\"()\[\]]|\d+")


def lexicon(name):
    with open(os.path.join(HERE, name), encoding="utf-8") as fh:
        return {form: float(value) for form, value, *_ in (line.split("\t") for line in fh)}


def lines(path):
    """The tokens of every line not held out, and whether it is Vietnamese: its
    words mostly carry marks (not an English line left untranslated)."""
    with open(path, encoding="utf-8", errors="ignore") as fh:
        for number, line in enumerate(fh):
            if number % HELD_OUT == 0:
                continue
            tokens = TOKEN.findall(unicodedata.normalize("NFC", line))
            letters = [token for token in tokens if token[0].isalpha()]
            marked = sum(not token.isascii() for token in letters)
            yield tokens, 2 * marked >= len(letters) - 1


def count(path, borrowed):
    """Words and neighbours. An English word of `borrowed` counts only where a
    Vietnamese line really uses it: in lower case (not the name `Queen`), in a line
    whose other words mostly carry marks (not an English line left untranslated).
    """
    words, pairs = collections.Counter(), collections.Counter()
    for tokens, vietnamese in lines(path):
        previous = None
        for token in tokens:
            if not token[0].isalpha():
                previous = None
                continue
            name = not token.islower()
            token = token.lower().replace("’", "'")
            if token in borrowed and (name or not vietnamese):
                previous = None
                continue
            words[token] += 1
            if previous:
                pairs[previous, token] += 1
            previous = token
    return words, pairs


def names(path, clash):
    """The English words of `clash` that a capital marks as a name."""
    seen = collections.Counter()
    for tokens, vietnamese in lines(path):
        for previous, token in zip(tokens, tokens[1:]):
            if vietnamese and previous.islower() and token[0].isupper() and token[1:].islower():
                seen[token.lower()] += 1
    rows = {
        keys: seen[keys]
        for keys, composed in clash
        if len(composed) > 1  # `Á` alone (`châu Á`) could be in capitals as well
        and keys not in VIETNAMESE_NAMES
        and seen[keys] >= max(MIN_NAME, NAME_ODDS * seen[composed])
    }
    with open(os.path.join(HERE, "names.tsv"), "w", encoding="utf-8") as fh:
        for keys in sorted(rows):
            fh.write(f"{keys}\t{rows[keys]}\n")
    return f"names.tsv: {len(rows)} rows"


def build(job):
    path, known, wanted, borrowed, out = job
    words, pairs = count(path, borrowed)
    total = sum(words.values())
    follows, kinds = collections.Counter(), collections.Counter()
    for (previous, _), n in pairs.items():
        follows[previous] += n
        kinds[previous] += 1
    rows = {}
    for (previous, word), n in pairs.items():
        if n < MIN_PAIR or follows[previous] < MIN_PREVIOUS:
            continue
        if word not in known or previous not in known:
            continue
        if word not in wanted and previous not in wanted:
            continue
        unseen = DISCOUNT * kinds[previous] / follows[previous]
        chance = (n - DISCOUNT) / follows[previous] + unseen * words[word] / total
        value = round(100 * math.log(chance * total / words[word]))
        if value >= WORTH:
            rows[f"{previous} {word}"] = value
    if borrowed:
        rows.update(BY_HAND)
    with open(os.path.join(HERE, out), "w", encoding="utf-8") as fh:
        for form in sorted(rows):
            fh.write(f"{form}\t{rows[form]}\n")
    if borrowed:
        with open(os.path.join(HERE, "borrowed.tsv"), "w", encoding="utf-8") as fh:
            for word in sorted(borrowed):
                frequency = words[word] * 1e6 / total
                if word in CHAT:
                    frequency = max(frequency, CHAT_FREQUENCY)
                elif words[word] < MIN_PAIR:
                    continue
                fh.write(f"{word}\t{frequency:.4f}\n")
    return f"{out}: {len(rows)} rows from {total} words"


def main():
    clashes, vi_path, en_path = sys.argv[1:4]
    vi, en = lexicon("vi.tsv"), lexicon("en.tsv")
    with open(clashes, encoding="utf-8") as fh:
        clash = [line.rstrip("\n").split("\t") for line in fh]
    english = {keys for keys, _ in clash}
    loans = {word for word in english if en[word] < FUNCTION_WORD}
    jobs = [
        # Vietnamese lines hold English words too (`quán bar`): both readings of a
        # clash are counted there, against the same neighbours.
        (vi_path, set(vi) | loans, {composed for _, composed in clash} | loans, loans, "pairs-vi.tsv"),
        (en_path, en, english, set(), "pairs-en.tsv"),
    ]
    with multiprocessing.Pool(2) as pool:
        pairs = pool.map_async(build, jobs)
        print(names(vi_path, clash))
        print("\n".join(pairs.get()))


if __name__ == "__main__":
    main()
