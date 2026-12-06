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


# Operation signatures deliberately require an action and its operand or zone.
# The paired requirements describe the next implementation and test boundary.
MOVEMENT = {
    "Pay a sacrifice cost with a filtered battlefield object": (
        r"(?:^|, |cost to cast this spell, )sacrifice (?:this |another |a |ten |[A-Z][^ ]*'s )",
        "Choose a legal cost object at activation/casting, then commit payment before priority"),
    "Search a private library for a filtered card": (
        r"search (?:your|their) library(?: and/or graveyard)? for ",
        "Owner-scoped candidates, hidden-zone failure to find, reveal and shuffle sequencing"),
    "Inspect and order a bounded library segment": (
        r"(?:look at|reveal|exile) the top |put the rest on the bottom ",
        "Preserve top/bottom orientation and track the inspected group through ordering"),
    "Select a card in a graveyard": (
        r"target (?:[^.\n]*? )?cards? (?:in|from) (?:a|an opponent's|your|that player's) graveyard",
        "Select by zone owner and characteristics, then revalidate the card generation"),
    "Pay a discard cost from hand": (
        r"(?:channel — [^:]*?, |^|, )discard (?:this card|a card|three cards|your hand)(?=:|$)",
        "Separate a hand-source activation from its payment object and capture the ability before departure"),
    "Enter the battlefield from another zone": (
        r"(?:put|return) [^.\n]*? (?:on)?to the battlefield",
        "Select destination controller, apply entry modifications, then collect simultaneous entry triggers"),
    "Return a targeted battlefield permanent to hand": (
        r"return target (?:artifact|creature(?! card)|nonland permanent|permanent|spell or nonland permanent)[^.\n]*?to its owner's hand",
        "Combine the return operation with spell, channel or trigger timing and the printed type/controller filter"),
    "Link an exiled incarnation to its source": (
        r"exiled with this |return the exiled card |imprint — ",
        "Record source and exiled generations, visibility, expiry and the printed leave instruction"),
    "Replace a proposed zone move": (
        r"would be put into [^.\n]*?exile it instead|exile it instead of putting it",
        "Evaluate replacements before mutation and support affected-player choices"),
}


def measure(ledger, projection, movement=False):
    source_hash = ledger["provenance"]["projection"]["sha256"]
    payload = projection.read_bytes()
    if hashlib.sha256(payload).hexdigest() != source_hash:
        raise ValueError("Oracle projection differs from ledger pin")
    cards = {c["oracle_id"]: c for c in json.loads(payload)["cards"]}
    scopes = {p["preset"]: {e["oracle_id"] for e in p["entries"]} for p in ledger["presets"]}
    spans = defaultdict(set)
    signatures = {k: v[0] for k, v in MOVEMENT.items()} if movement else PRIMITIVES
    patterns = {k: re.compile(v, re.I | re.S) for k, v in signatures.items()}
    for card in ledger["cards"]:
        identity = card["oracle_id"]
        for face in card["faces"]:
            index = face["face_index"]
            text = cards[identity]["faces"][index]["oracle_text"].encode()
            for d in face["diagnostics"]:
                if d["source"] != "oracle_text" or d["kind"] != "unsupported":
                    continue
                start, end = d["span"]["start"], d["span"]["end"]
                # Some diagnostics cover only a prefix of an operation. Match
                # against its full Oracle line, but count only overlapping spans.
                left = text.rfind(b"\n", 0, start) + 1 if movement else start
                newline = text.find(b"\n", end)
                right = (len(text) if newline < 0 else newline) if movement else end
                clause = text[left:right].decode()
                for primitive, pattern in patterns.items():
                    if any(left + len(clause[:m.start()].encode()) < end and
                           left + len(clause[:m.end()].encode()) > start for m in pattern.finditer(clause)):
                        spans[primitive].add((identity, index, start, end))
    rows = []
    for name, hits in spans.items():
        identities = {identity for identity, *_ in hits}
        counts = {preset: len(identities & ids) for preset, ids in scopes.items()}
        rows.append({"primitive": name, "spans": len(hits), "identities": len(identities),
                     "presets": counts})
        if movement:
            rows[-1]["implementation_boundary"] = MOVEMENT[name][1]
    return sorted(rows, key=lambda r: (-sum(v > 0 for v in r["presets"].values()),
                                       -r["spans"], -r["identities"], r["primitive"]))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ledger", type=Path)
    parser.add_argument("projection", type=Path)
    parser.add_argument("--movement", action="store_true", help="rank zone-operation signatures and implementation boundaries")
    args = parser.parse_args()
    print(json.dumps(measure(load(args.ledger), args.projection, args.movement), indent=2))
