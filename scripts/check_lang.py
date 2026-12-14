#!/usr/bin/env python3
"""Checks a language pack against lang/en.json: same keys, nothing empty, and
every pattern keeps its {} places (in order, or all numbered {0} {1} ...).
Usage: python3 scripts/check_lang.py de [fr ...]   (no arguments = all packs)"""
import json, re, sys, pathlib

root = pathlib.Path(__file__).resolve().parent.parent / "crates" / "gbackup-app" / "lang"
en = json.load(open(root / "en.json", encoding="utf-8"))
codes = sys.argv[1:] or sorted(p.stem for p in root.glob("*.json") if p.stem != "en")
bad = 0
for code in codes:
    try:
        pack = json.load(open(root / f"{code}.json", encoding="utf-8"))
    except Exception as e:
        print(f"{code}: not valid JSON: {e}"); bad += 1; continue
    problems = []
    for key in en:
        if key not in pack:
            problems.append(f"missing: {key!r}"); continue
        value = pack[key]
        if not isinstance(value, str) or not value.strip():
            problems.append(f"empty: {key!r}"); continue
        want = key.count("{}")
        plain = value.count("{}")
        numbered = {int(n) for n in re.findall(r"\{(\d+)\}", value)}
        if not (plain == want and not numbered) and not (plain == 0 and numbered == set(range(want))):
            problems.append(f"places differ: {key!r} -> {value!r}")
        if key[:1] == " " and value[:1] != " " or key[:1] == "," and value[:1] not in ",，、":
            problems.append(f"leading punctuation or space changed: {key!r} -> {value!r}")
    for key in pack:
        if key not in en:
            problems.append(f"extra key: {key!r}")
    print(f"{code}: {len(pack)} entries, {len(problems)} problems")
    for p in problems[:40]:
        print("   ", p)
    bad += len(problems)
sys.exit(1 if bad else 0)
