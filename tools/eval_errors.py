"""Classify the wrong characters in `zsp --eval` output.

Usage: python3 -I tools/eval_errors.py data/generated/dict.tsv eval.out
For each wrong character: would a tone have told them apart (same syllable, other
tone), or not (same syllable and tone = true homophone), or other (different syllable,
e.g. word split / polyphone).
"""
import re, sys
from collections import Counter

readings = {}
for line in open(sys.argv[1], encoding="utf-8"):
    if line.startswith("#"):
        continue
    w, r, f = line.rstrip("\n").split("\t")
    if len(w) == 1:
        readings.setdefault(w, set()).add(r)

def bare(r):
    return re.sub("[˙ˊˇˋ]", "", r)

lines = open(sys.argv[2], encoding="utf-8").read().splitlines()
kinds, pairs = Counter(), Counter()
for i, l in enumerate(lines):
    if not l.startswith("  ✗ "):
        continue
    exp, got = l[4:], lines[i + 1].strip()[2:]
    for a, b in zip(exp, got):
        if a == b:
            continue
        ra, rb = readings.get(a, set()), readings.get(b, set())
        if ra & rb:
            k = "同音同調（聲調救不了）"
        elif {bare(x) for x in ra} & {bare(x) for x in rb}:
            k = "同音不同調（聲調能救）"
        else:
            k = "其他（斷詞、破音字）"
        kinds[k] += 1
        pairs[f"{a}→{b}"] += 1
total = sum(kinds.values())
for k, n in kinds.most_common():
    print(f"{k}: {n}（{100 * n / max(total, 1):.0f}%）")
print("常見錯字:", "、".join(f"{p}×{n}" if n > 1 else p for p, n in pairs.most_common(25)))
