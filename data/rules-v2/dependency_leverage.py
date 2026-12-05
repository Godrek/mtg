"""Rank candidate primitives by distinct outstanding Oracle-text diagnostic spans."""
import argparse
from collections import defaultdict
import hashlib
import json
from pathlib import Path
import re

from coverage_delta import load


# These expressions identify evidence for planning. Only compilation plus
# gameplay evidence can establish that all blockers on a card are covered.
PRIMITIVES = {
    "Zone movement and destination selection": r"\b(?:exile|return|sacrifice|discard|mill|draw)\b|\bput\b.*?\b(?:hand|library|battlefield|graveyard)\b",
    "Target filters and revalidation": r"\btarget(?:s)?\b",
    "Player and controller scope": r"\b(?:opponents?|each player|target player|that player|its controller|their controllers?)\b",
    "Quantities and variable values": r"\b(?:for each|equal to|the number of|twice|double|that many|that much|x)\b",
    "Optional or alternative choices": r"\b(?:may|choose|chosen)\b",
    "Object and event predicates": r"\b(?:when|whenever|at the beginning|if)\b",
    "Library selection and ordering": r"\b(?:search|shuffle|surveil|scry|reveal)\b|\b(?:top|bottom)\b.*?\blibrary\b",
    "Counters on objects": r"\b(?:counter|counters)\b.*?\bon\b|\bwith\b.*?\bcounters? on\b",
    "Alternative or additional costs": r"\b(?:additional cost|rather than pay|costs? .*? less|sacrifice|discard .*?:)\b",
}


def measure(ledger, projection):
    source_hash = ledger["provenance"]["projection"]["sha256"]
    payload = projection.read_bytes()
    if hashlib.sha256(payload).hexdigest() != source_hash:
        raise ValueError("Oracle projection differs from ledger pin")
    cards = {c["oracle_id"]: c for c in json.loads(payload)["cards"]}
    scopes = {p["preset"]: {e["oracle_id"] for e in p["entries"]} for p in ledger["presets"]}
    spans = defaultdict(set)
    patterns = {k: re.compile(v, re.I | re.S) for k, v in PRIMITIVES.items()}
    for card in ledger["cards"]:
        identity = card["oracle_id"]
        for face in card["faces"]:
            index = face["face_index"]
            text = cards[identity]["faces"][index]["oracle_text"].encode()
            for d in face["diagnostics"]:
                if d["source"] != "oracle_text" or d["kind"] != "unsupported":
                    continue
                start, end = d["span"]["start"], d["span"]["end"]
                clause = text[start:end].decode()
                for primitive, pattern in patterns.items():
                    if pattern.search(clause):
                        spans[primitive].add((identity, index, start, end))
    rows = []
    for name, hits in spans.items():
        identities = {identity for identity, *_ in hits}
        counts = {preset: len(identities & ids) for preset, ids in scopes.items()}
        rows.append({"primitive": name, "spans": len(hits), "identities": len(identities),
                     "presets": counts})
    return sorted(rows, key=lambda r: (-sum(v > 0 for v in r["presets"].values()),
                                       -r["spans"], -r["identities"], r["primitive"]))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ledger", type=Path)
    parser.add_argument("projection", type=Path)
    args = parser.parse_args()
    print(json.dumps(measure(load(args.ledger), args.projection), indent=2))
