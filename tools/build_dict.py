"""Build the engine dictionary (word<TAB>zhuyin<TAB>freq) from:

- readings: McBopomofo BPMFBase.txt (characters) and BPMFMappings.txt (phrases), MIT
- frequencies: 國家教育研究院〈通用詞頻表〉2025-12-08 (CC BY), column 每百萬詞頻(平均)
- polyphone primary readings: McBopomofo heterophony1.list (MIT)

McBopomofo's own frequency data (phrase.occ) is NOT used: its corpus source is undisclosed.

Usage: python3 -I tools/build_dict.py data/raw data/generated/dict.tsv
"""
import re
import sys
import zipfile
import xml.etree.ElementTree as ET
from collections import defaultdict
from pathlib import Path

NS = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
BOPOMOFO = re.compile(r"^[ㄅ-ㄯ˙ˊˇˋ]+$")
HAN = re.compile(r"^[㐀-鿿豈-﫿\U00020000-\U0003134F]+$")
SCALE = 100          # freq unit = 0.01 occurrence per million words
FLOOR_PHRASE = 3     # McBopomofo phrase that NAER doesn't list
FLOOR_CHAR = 1
PRIMARY_SHARE = 0.99    # share of a listed polyphone's frequency given to its primary reading
SECONDARY_SHARE = 0.001  # each other reading of a listed polyphone (rare readings stay rare)


def read_naer(path):
    """word -> average per-million frequency"""
    z = zipfile.ZipFile(path)
    strings = ["".join(t.text or "" for t in si.iter(NS + "t"))
               for si in ET.fromstring(z.read("xl/sharedStrings.xml")).iter(NS + "si")]
    freq, header = {}, True
    for _, el in ET.iterparse(z.open("xl/worksheets/sheet1.xml")):
        if el.tag != NS + "row":
            continue
        vals = []
        for c in el.iter(NS + "c"):
            v = c.find(NS + "v")
            vals.append(strings[int(v.text)] if c.get("t") == "s" and v is not None else (v.text if v is not None else ""))
        el.clear()
        if header:
            header = False
            assert "詞" in vals[1] and "平均" in vals[11], vals
            continue
        if len(vals) > 11 and vals[1]:
            try:
                freq[vals[1].strip()] = max(freq.get(vals[1].strip(), 0.0), float(vals[11]))
            except ValueError:
                pass
    return freq


def norm(reading):
    """McBopomofo writes the light tone after the syllable (ㄉㄜ˙); keep it as is —
    the engine strips tone marks wherever they are."""
    return reading


def main(raw, out):
    raw, out = Path(raw), Path(out)
    naer = read_naer(raw / "naer_freq.xlsx")
    print(f"NAER words: {len(naer)}", file=sys.stderr)

    char_readings = defaultdict(list)
    for line in (raw / "BPMFBase.txt").read_text(encoding="utf-8").splitlines():
        cols = line.split()
        if len(cols) < 2 or not HAN.match(cols[0]) or len(cols[0]) != 1 or not BOPOMOFO.match(cols[1]):
            continue
        if cols[1] not in char_readings[cols[0]]:
            char_readings[cols[0]].append(cols[1])

    primary = {}
    for line in (raw / "heterophony1.list").read_text(encoding="utf-8").splitlines():
        cols = line.split()
        if len(cols) == 2:
            primary[cols[0]] = cols[1]

    phrase_readings = defaultdict(list)
    for line in (raw / "BPMFMappings.txt").read_text(encoding="utf-8").splitlines():
        cols = line.split()
        if len(cols) < 3 or not HAN.match(cols[0]) or len(cols) - 1 != len(cols[0]):
            continue
        if not all(BOPOMOFO.match(c) for c in cols[1:]):
            continue
        r = " ".join(cols[1:])
        if r not in phrase_readings[cols[0]]:
            phrase_readings[cols[0]].append(r)

    def toneless(r):
        return r.rstrip("ˊˇˋ˙").lstrip("˙")

    def char_reading(c):
        """The reading a character most likely has inside a word McBopomofo doesn't list:
        its only reading, its primary reading (heterophony1.list), or the first one when
        the readings differ only in tone (化 ㄏㄨㄚ / ㄏㄨㄚˋ). None when it really is
        ambiguous: those words are left out rather than given a wrong syllable."""
        rs = char_readings.get(c, [])
        if len(rs) == 1:
            return rs[0]
        if c in primary:
            return primary[c]
        if rs and len({toneless(r) for r in rs}) == 1:
            return rs[0]
        return None

    # NAER words McBopomofo lacks (優化, 文創, 長照 …): derive the reading from the characters
    derived = 0
    for w in naer:
        if len(w) < 2 or w in phrase_readings or not HAN.match(w):
            continue
        rs = [char_reading(c) for c in w]
        if all(rs):
            phrase_readings[w].append(" ".join(rs))
            derived += 1

    rows = []
    for c, readings in char_readings.items():
        total = naer.get(c, 0.0) * SCALE
        p = primary.get(c)
        for r in readings:
            if len(readings) == 1:
                share = 1.0
            elif p is not None:
                share = PRIMARY_SHARE if r == p else SECONDARY_SHARE
            else:
                share = 1.0 / len(readings)
            rows.append((c, r, max(FLOOR_CHAR, round(total * share))))
    for w, readings in phrase_readings.items():
        total = naer.get(w, 0.0) * SCALE
        for r in readings:
            rows.append((w, r, max(FLOOR_PHRASE, round(total / len(readings)))))

    out.parent.mkdir(parents=True, exist_ok=True)
    with out.open("w", encoding="utf-8") as f:
        f.write("# 由 tools/build_dict.py 產生。讀音：小麥注音（MIT）；詞頻：國家教育研究院〈通用詞頻表〉2025-12-08（CC BY）。\n")
        for w, r, fq in sorted(rows, key=lambda x: (-x[2], x[0])):
            f.write(f"{w}\t{r}\t{fq}\n")
    in_naer = sum(1 for w in phrase_readings if w in naer)
    print(f"chars: {len(char_readings)}, phrases: {len(phrase_readings)} "
          f"({in_naer} with NAER freq, {derived} derived from NAER), rows: {len(rows)}", file=sys.stderr)


if __name__ == "__main__":
    main(*sys.argv[1:3])
