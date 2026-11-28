#!/usr/bin/env python3
"""Writes crates/app/locales/<lang>.json from crates/app/locales/source.jsonl.

Each line of source.jsonl is a JSON array: the English text, then the
French, Spanish, German, Simplified Chinese, and Korean translations. A key
can have placeholders in braces ({0}, {name}): see crates/app/src/i18n.rs.
Edit source.jsonl, then run this script.
"""
import json
import pathlib

LANGS = ["fr", "es", "de", "zh", "ko"]
root = pathlib.Path(__file__).resolve().parent.parent / "crates/app/locales"
catalogs = {lang: {} for lang in LANGS}
for n, line in enumerate((root / "source.jsonl").read_text().splitlines(), 1):
    if not line.strip():
        continue
    row = json.loads(line)
    if len(row) != 1 + len(LANGS):
        raise SystemExit(f"source.jsonl:{n}: {len(row)} columns, expected {1 + len(LANGS)}")
    key, *values = row
    for lang, value in zip(LANGS, values):
        catalogs[lang][key] = value
for lang, catalog in catalogs.items():
    text = json.dumps(dict(sorted(catalog.items())), ensure_ascii=False, indent=1)
    (root / f"{lang}.json").write_text(text + "\n")
    print(f"{lang}: {len(catalog)} texts")
