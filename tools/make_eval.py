"""Turn plain sentences into an eval file: <keys><TAB><sentence>.

Readings come from the generated dictionary by forward longest match (most frequent
reading wins), then each syllable is encoded with the chosen key scheme.
Usage: python3 -I tools/make_eval.py data/generated/dict.tsv schemes/ziranma.json data/eval_sentences.txt > data/generated/eval.tsv
"""
import json, re, sys

dict_path, scheme_path, sent_path = sys.argv[1:4]
best = {}
for line in open(dict_path, encoding="utf-8"):
    if line.startswith("#"):
        continue
    w, r, f = line.rstrip("\n").split("\t")
    if w not in best or int(f) > best[w][1]:
        best[w] = (r, int(f))
maxlen = max(len(w) for w in best)
scheme = json.load(open(scheme_path, encoding="utf-8"))
codes = {zy: c[0] for zy, c in scheme["syllables"].items()}
for sent in open(sent_path, encoding="utf-8"):
    sent = sent.strip()
    if not sent or sent.startswith("#"):
        continue
    i, syls = 0, []
    while i < len(sent):
        for L in range(min(maxlen, len(sent) - i), 0, -1):
            if sent[i:i + L] in best:
                syls += best[sent[i:i + L]][0].split()
                i += L
                break
        else:
            sys.exit(f"no reading for {sent[i]} in {sent}")
    keys = "".join(codes[re.sub("[˙ˊˇˋ]", "", s)] for s in syls)
    print(f"{keys}\t{sent}")
