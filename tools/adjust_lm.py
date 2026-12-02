"""Apply data/lm_adjust.tsv to an ARPA bigram model.

Usage: python3 -I tools/adjust_lm.py data/raw/static_lm.arpa data/lm_adjust.tsv > data/generated/lm.arpa
Each rule "<word>\t<log10 delta>" shifts every bigram that ends in <word>.
"""
import sys

arpa, rules_path = sys.argv[1:3]
rules = {}
for line in open(rules_path, encoding="utf-8"):
    if line.strip() and not line.startswith("#"):
        w, d = line.rstrip("\n").split("\t")
        rules[w] = float(d)
section, changed = None, 0
out = sys.stdout
for line in open(arpa, encoding="utf-8"):
    s = line.rstrip("\n")
    if s.startswith("\\"):
        section = s
    elif section == "\\2-grams:" and s:
        parts = s.split()
        if len(parts) >= 3 and parts[2] in rules:
            parts[0] = f"{float(parts[0]) + rules[parts[2]]:.4f}"
            s = " ".join(parts)
            changed += 1
    out.write(s + "\n")
print(f"adjusted {changed} bigrams", file=sys.stderr)
