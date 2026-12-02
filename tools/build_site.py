"""Generate the promo site's data files from the repo.

Writes site/public/data/schemes.json (the four presets) and practice.json (common
characters and words with their Zhuyin, from the NAER-frequency dictionary), plus
icons. Run from the repo root: python3 tools/build_site.py
"""
import json, os
from PIL import Image

OUT = "site/public"
os.makedirs(f"{OUT}/data", exist_ok=True)

schemes = {}
for sid in ["ziranma", "xiaohe", "mspy", "daqian"]:
    with open(f"schemes/{sid}.json", encoding="utf-8") as f:
        schemes[sid] = json.load(f)
with open(f"{OUT}/data/schemes.json", "w", encoding="utf-8") as f:
    json.dump(schemes, f, ensure_ascii=False, separators=(",", ":"))

TONES = "ˊˇˋ˙"
def bare(z):
    return "".join(c for c in z if c not in TONES + "ˉ")

chars, words = {}, {}
with open("data/generated/dict.tsv", encoding="utf-8") as f:
    for line in f:
        if line.startswith("#") or not line.strip():
            continue
        w, z, fr = line.rstrip("\n").split("\t")
        fr = int(fr)
        syl = z.split()
        if not all(0x4E00 <= ord(c) <= 0x9FFF for c in w):
            continue
        if len(w) == 1:
            if fr > chars.get(w, ("", 0))[1]:
                chars[w] = (z, fr)
        elif len(w) == 2 and fr > words.get(w, ("", 0))[1]:
            words[w] = (z, fr)

top_chars = sorted(chars.items(), key=lambda kv: -kv[1][1])[:800]
top_words = sorted(words.items(), key=lambda kv: -kv[1][1])[:600]
practice = {
    "source": "常用字詞與頻率：國家教育研究院〈通用詞頻表〉(CC BY)；讀音：McBopomofo (MIT)",
    "chars": [[w, z] for w, (z, _) in top_chars],
    "words": [[w, z] for w, (z, _) in top_words],
}
with open(f"{OUT}/data/practice.json", "w", encoding="utf-8") as f:
    json.dump(practice, f, ensure_ascii=False, separators=(",", ":"))

icon = Image.open("macos/AppIcon.png").convert("RGBA")
icon.resize((512, 512), Image.LANCZOS).save(f"{OUT}/icon.webp", quality=90, method=6)
icon.resize((180, 180), Image.LANCZOS).save(f"{OUT}/apple-touch-icon.png")
icon.resize((64, 64), Image.LANCZOS).save(f"{OUT}/favicon.png")
print(len(top_chars), "chars", len(top_words), "words")
