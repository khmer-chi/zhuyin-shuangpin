"""Generate pinyin-shuangpin presets (小鶴, 自然碼, 微軟) as Zhuyin key schemes.

The spelling rules below restate the public layouts as used by RIME's
rime-double-pinyin schemas (double_pinyin_flypy / double_pinyin / double_pinyin_mspy).
Each Zhuyin syllable is spelled in standard pinyin, the rules are applied, and the
resulting two-key code(s) go into the scheme's "syllables" table. The first code is
the canonical one; the rest are accepted aliases.

Run:  python3 tools/gen_pinyin_schemes.py   (writes schemes/*.json)
"""
import json, re, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

GKH = "a e ai ei ao ou an en ang eng u ua uo uai ui uan un uang ong"
JQX = "i ia ie iao iu ian in iang ing v ve van vn iong"
INV = [
    ("b", "a o ai ei ao an en ang eng i ie iao ian in ing u"),
    ("p", "a o ai ei ao ou an en ang eng i ie iao ian in ing u"),
    ("m", "a o e ai ei ao ou an en ang eng i ie iao iu ian in ing u"),
    ("f", "a o ei ou an en ang eng u"),
    ("d", "a e ai ei ao ou an en ang eng i ia ie iao iu ian ing u uo ui uan un ong"),
    ("t", "a e ai ao ou an ang eng i ie iao ian ing u uo ui uan un ong"),
    ("n", "a e ai ei ao ou an en ang eng i ie iao iu ian in iang ing u uo uan ong v ve"),
    ("l", "a o e ai ei ao ou an ang eng i ia ie iao iu ian in iang ing u uo uan un ong v ve"),
    ("g", GKH), ("k", GKH), ("h", GKH), ("j", JQX), ("q", JQX), ("x", JQX),
    ("zh", "a e ai ei ao ou an en ang eng - u ua uo uai ui uan un uang ong"),
    ("ch", "a e ai ao ou an en ang eng - u ua uo uai ui uan un uang ong"),
    ("sh", "a e ai ei ao ou an en ang eng - u ua uo uai ui uan un uang"),
    ("r", "e ao ou an en ang eng - u ua uo ui uan un ong"),
    ("z", "a e ai ei ao ou an en ang eng - u uo ui uan un ong"),
    ("c", "a e ai ao ou an en ang eng - u uo ui uan un ong"),
    ("s", "a e ai ao ou an en ang eng - u uo ui uan un ong"),
    ("", "a o e ê ai ei ao ou an en ang er i ia io ie iai iao iu ian in iang ing u ua uo uai ui uan un uang ong v ve van vn iong"),
]
ZY_INIT = dict(b="ㄅ", p="ㄆ", m="ㄇ", f="ㄈ", d="ㄉ", t="ㄊ", n="ㄋ", l="ㄌ", g="ㄍ", k="ㄎ", h="ㄏ", j="ㄐ", q="ㄑ", x="ㄒ",
               zh="ㄓ", ch="ㄔ", sh="ㄕ", r="ㄖ", z="ㄗ", c="ㄘ", s="ㄙ")
ZY_INIT[""] = ""
ZY_FIN = {"a": "ㄚ", "o": "ㄛ", "e": "ㄜ", "ê": "ㄝ", "ai": "ㄞ", "ei": "ㄟ", "ao": "ㄠ", "ou": "ㄡ", "an": "ㄢ", "en": "ㄣ",
          "ang": "ㄤ", "eng": "ㄥ", "er": "ㄦ", "i": "ㄧ", "ia": "ㄧㄚ", "io": "ㄧㄛ", "ie": "ㄧㄝ", "iai": "ㄧㄞ", "iao": "ㄧㄠ",
          "iu": "ㄧㄡ", "ian": "ㄧㄢ", "in": "ㄧㄣ", "iang": "ㄧㄤ", "ing": "ㄧㄥ", "u": "ㄨ", "ua": "ㄨㄚ", "uo": "ㄨㄛ",
          "uai": "ㄨㄞ", "ui": "ㄨㄟ", "uan": "ㄨㄢ", "un": "ㄨㄣ", "uang": "ㄨㄤ", "ong": "ㄨㄥ", "v": "ㄩ", "ve": "ㄩㄝ",
          "van": "ㄩㄢ", "vn": "ㄩㄣ", "iong": "ㄩㄥ", "-": ""}
ZERO_SPELL = {"i": "yi", "in": "yin", "ing": "ying", "ia": "ya", "io": "yo", "ie": "ye", "iai": "yai", "iao": "yao", "iu": "you",
              "ian": "yan", "iang": "yang", "u": "wu", "ua": "wa", "uo": "wo", "uai": "wai", "ui": "wei", "uan": "wan",
              "un": "wen", "uang": "wang", "ong": "weng", "v": "yu", "ve": "yue", "van": "yuan", "vn": "yun", "iong": "yong"}


def spell(i, f):
    """Standard pinyin spelling, with ü written v after n/l and u after j/q/x/y."""
    if i == "":
        return ZERO_SPELL.get(f, f)
    if f == "-":
        return i + "i"
    if i in ("j", "q", "x") and f.startswith("v"):
        return i + "u" + f[1:]
    return i + f


# (kind, pattern, replacement) — RIME algebra; replacements use \1 instead of $1.
COMMON_HEAD = [("erase", r"^xx$", ""), ("derive", r"^([jqxy])u$", r"\1v")]
RULES = {
    "xiaohe": COMMON_HEAD + [
        ("derive", r"^([aoe])([ioun])$", r"\1\1\2"), ("xform", r"^([aoe])(ng)?$", r"\1\1\2"),
        ("xform", r"iu$", "Q"), ("xform", r"(.)ei$", r"\1W"), ("xform", r"uan$", "R"), ("xform", r"[uv]e$", "T"),
        ("xform", r"un$", "Y"), ("xform", r"^sh", "U"), ("xform", r"^ch", "I"), ("xform", r"^zh", "V"),
        ("xform", r"uo$", "O"), ("xform", r"ie$", "P"), ("xform", r"i?ong$", "S"), ("xform", r"ing$|uai$", "K"),
        ("xform", r"(.)ai$", r"\1D"), ("xform", r"(.)en$", r"\1F"), ("xform", r"(.)eng$", r"\1G"),
        ("xform", r"[iu]ang$", "L"), ("xform", r"(.)ang$", r"\1H"), ("xform", r"ian$", "M"), ("xform", r"(.)an$", r"\1J"),
        ("xform", r"(.)ou$", r"\1Z"), ("xform", r"[iu]a$", "X"), ("xform", r"iao$", "N"), ("xform", r"(.)ao$", r"\1C"),
        ("xform", r"ui$", "V"), ("xform", r"in$", "B"),
    ],
    "ziranma": COMMON_HEAD + [
        ("derive", r"^([aoe])([ioun])$", r"\1\1\2"), ("xform", r"^([aoe])(ng)?$", r"\1\1\2"),
        ("xform", r"iu$", "Q"), ("xform", r"[iu]a$", "W"), ("xform", r"[uv]an$", "R"), ("xform", r"[uv]e$", "T"),
        ("xform", r"ing$|uai$", "Y"), ("xform", r"^sh", "U"), ("xform", r"^ch", "I"), ("xform", r"^zh", "V"),
        ("xform", r"uo$", "O"), ("xform", r"[uv]n$", "P"), ("xform", r"i?ong$", "S"), ("xform", r"[iu]ang$", "D"),
        ("xform", r"(.)en$", r"\1F"), ("xform", r"(.)eng$", r"\1G"), ("xform", r"(.)ang$", r"\1H"), ("xform", r"ian$", "M"),
        ("xform", r"(.)an$", r"\1J"), ("xform", r"iao$", "C"), ("xform", r"(.)ao$", r"\1K"), ("xform", r"(.)ai$", r"\1L"),
        ("xform", r"(.)ei$", r"\1Z"), ("xform", r"ie$", "X"), ("xform", r"ui$", "V"), ("xform", r"(.)ou$", r"\1B"),
        ("xform", r"in$", "N"),
    ],
    "mspy": COMMON_HEAD + [
        ("derive", r"^([aoe].*)$", r"o\1"), ("xform", r"^([ae])(.*)$", r"\1\1\2"),
        ("xform", r"iu$", "Q"), ("xform", r"[iu]a$", "W"), ("xform", r"er$|[uv]an$", "R"), ("xform", r"[uv]e$", "T"),
        ("xform", r"v$|uai$", "Y"), ("xform", r"^sh", "U"), ("xform", r"^ch", "I"), ("xform", r"^zh", "V"),
        ("xform", r"uo$", "O"), ("xform", r"[uv]n$", "P"), ("xform", r"i?ong$", "S"), ("xform", r"[iu]ang$", "D"),
        ("xform", r"(.)en$", r"\1F"), ("xform", r"(.)eng$", r"\1G"), ("xform", r"(.)ang$", r"\1H"), ("xform", r"ian$", "M"),
        ("xform", r"(.)an$", r"\1J"), ("xform", r"iao$", "C"), ("xform", r"(.)ao$", r"\1K"), ("xform", r"(.)ai$", r"\1L"),
        ("xform", r"(.)ei$", r"\1Z"), ("xform", r"ie$", "X"), ("xform", r"ui$", "V"), ("derive", r"T$", "V"),
        ("xform", r"(.)ou$", r"\1B"), ("xform", r"in$", "N"), ("xform", r"ing$", ";"),
    ],
}
NAMES = {"xiaohe": "小鶴雙拼", "ziranma": "自然碼雙拼", "mspy": "微軟雙拼"}
# 欸 ㄝ has no standard shuangpin code; give it an unused pair per scheme.
E_CODE = {"xiaohe": "ea", "ziranma": "ea", "mspy": "ox"}


def apply(rules, s):
    """Return list of spellings: [canonical, *aliases]. Derived branches are aliases."""
    forms = [(s, False)]  # (spelling, is_derived)
    for kind, pat, rep in rules:
        nxt = []
        for f, d in forms:
            if kind == "erase":
                if not re.search(pat, f):
                    nxt.append((f, d))
            elif kind == "xform":
                nxt.append((re.sub(pat, rep, f), d))
            else:  # derive keeps the original and adds a variant
                nxt.append((f, d))
                v = re.sub(pat, rep, f)
                if v != f:
                    nxt.append((v, True))
        forms = nxt
    out = []
    for f, d in forms:
        f = f.lower()
        if len(f) == 2 and f not in [x for x, _ in out]:
            out.append((f, d))
    return out


def build(key):
    rules = RULES[key]
    syllables, invalid = {}, []
    for i, finals in INV:
        for f in finals.split():
            zy = ZY_INIT[i] + ZY_FIN[f]
            if f == "ê":
                syllables[zy] = [E_CODE[key]]
                continue
            forms = apply(rules, spell(i, f))
            if not forms:
                invalid.append((zy, spell(i, f)))
                continue
            # Microsoft's zero initial is the "o" prefix: make that canonical.
            if key == "mspy" and i == "":
                forms.sort(key=lambda x: not x[1])
            syllables[zy] = [c for c, _ in forms]
    if invalid:
        sys.exit(f"{key}: no 2-key code for {invalid}")
    # display maps for keyboards / editors
    init = {}
    for i, _ in INV:
        if i:
            init[ZY_INIT[i]] = apply(rules, spell(i, "u" if i not in "jqx" else "i"))[0][0][0]
    zero = {"ㄧ": "y", "ㄨ": "w", "ㄩ": "y"}
    for f in ("a", "o", "e", "ai", "ei", "ao", "ou", "an", "en", "ang", "er"):
        zero[ZY_FIN[f]] = syllables[ZY_FIN[f]][0][0]
    fin = {}
    for i, finals in INV:
        if not i:
            continue
        for f in finals.split():
            F = ZY_FIN[f]
            code = syllables[ZY_INIT[i] + F][0]
            if i in ("j", "q", "x") and f == "v":
                continue  # ju/qu/xu reuse the u key; show ㄩ on the n/l key (v)
            fin.setdefault(F, code[1])
    # pinyin-style number tones: 1–4, 5 = light tone (space stays "commit")
    tone = {"1": "1", "2": "2", "3": "3", "4": "4", "5": "5"}
    return {"name": NAMES[key], "init": init, "zero": zero, "fin": fin, "tone": tone, "syllables": syllables}


# Rare syllables whose pinyin spelling collides with a common one in these layouts
# (e.g. lo 咯 vs luo 羅 are both "lo" in 小鶴). They are left out of the preset.
DROPPABLE = {"ㄌㄛ", "ㄧㄛ", "ㄧㄞ"}


def check(scheme):
    seen, dropped = {}, set()
    for zy, codes in scheme["syllables"].items():
        for c in codes:
            if c in seen and seen[c] != zy:
                other = seen[c]
                loser = zy if zy in DROPPABLE else other if other in DROPPABLE else None
                if loser is None:
                    sys.exit(f"{scheme['name']}: {c} used by {other} and {zy}")
                dropped.add(loser)
            seen.setdefault(c, zy)
    for zy in dropped:
        del scheme["syllables"][zy]
    # aliases that pointed at a dropped syllable are fine to keep on the survivor
    return sorted(dropped)


if __name__ == "__main__":
    for key in RULES:
        s = build(key)
        dropped = check(s)
        if dropped:
            s["dropped"] = dropped
        out = ROOT / "schemes" / f"{key}.json"
        out.write_text(json.dumps(s, ensure_ascii=False, indent=1) + "\n")
        print(f"{out.name}: {len(s['syllables'])} syllables, dropped {s.get('dropped', [])}")
