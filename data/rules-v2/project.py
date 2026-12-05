#!/usr/bin/env python3
"""Project only the pinned preset rows from a local Scryfall Oracle snapshot."""

import argparse
import gzip
import hashlib
import json
from pathlib import Path
import sys


HERE = Path(__file__).resolve().parent
PINS = json.loads((HERE / "pins.json").read_text(encoding="utf-8"))
NON_PLAYABLE_LAYOUTS = {"art_series", "double_faced_token", "emblem", "token"}


def digest(path):
    sha256 = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            sha256.update(chunk)
    return sha256.hexdigest()


def oracle_faces(card):
    fields = ("name", "type_line", "oracle_text", "mana_cost", "power", "toughness")
    return [
        {field: face.get(field) for field in fields}
        for face in card.get("card_faces", [card])
    ]


def project(source, names):
    aliases = PINS["aliases"]
    missing = PINS["without_oracle_record"]
    targets = {name: aliases.get(name, name) for name in names if name not in missing}
    expected = set(targets.values())
    exact = {}
    fronts = {}
    with gzip.open(source, "rt", encoding="utf-8") as rows:
        for line in rows:
            card = json.loads(line)
            if card["layout"] in NON_PLAYABLE_LAYOUTS:
                continue
            if card["name"] in expected:
                exact.setdefault(card["name"], []).append(card)
            faces = card.get("card_faces", [])
            if faces and faces[0]["name"] in expected:
                fronts.setdefault(faces[0]["name"], []).append(card)

    cards = {}
    for legacy_name, name in sorted(targets.items()):
        candidates = exact.get(name) or fronts.get(name, [])
        if len(candidates) != 1:
            raise ValueError(f"{legacy_name}: expected one Oracle card, found {len(candidates)}")
        source_card = candidates[0]
        oracle_id = source_card["oracle_id"]
        if oracle_id not in cards:
            cards[oracle_id] = {
                "oracle_id": oracle_id,
                "printing_id": source_card["id"],
                "name": source_card["name"],
                "layout": source_card["layout"],
                "legacy_names": [],
                "faces": oracle_faces(source_card),
            }
        cards[oracle_id]["legacy_names"].append(legacy_name)
    return {
        "schema_version": PINS["schema_version"],
        "corpus_version": PINS["corpus_version"],
        "cards": sorted(cards.values(), key=lambda card: card["oracle_id"]),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="locally downloaded Oracle .jsonl.gz")
    parser.add_argument("output", type=Path, help="destination for the Oracle projection")
    args = parser.parse_args()
    expected_source = PINS["card_source"]["sha256"]
    if digest(args.source) != expected_source:
        parser.error(f"Oracle source SHA-256 differs from the pin {expected_source}")

    names = json.load(sys.stdin)
    if not isinstance(names, list) or not names or any(not isinstance(name, str) for name in names):
        parser.error("stdin must contain the nonempty JSON list from oracle_coverage --preset-names")
    projected = project(args.source, set(names))
    payload = (json.dumps(projected, ensure_ascii=False, indent=2) + "\n").encode()
    expected_projection = PINS["projection"]["sha256"]
    if hashlib.sha256(payload).hexdigest() != expected_projection:
        parser.error(f"projected SHA-256 differs from the pin {expected_projection}")
    args.output.write_bytes(payload)


if __name__ == "__main__":
    main()
