"""Compare two oracle_coverage ledgers over the same pinned faces and preset slots."""
import argparse
import gzip
import json
from pathlib import Path


def load(path):
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt", encoding="utf-8") as stream:
        return json.load(stream)


def measures(cards):
    clauses, dependencies, compiled = set(), set(), set()
    for card in cards:
        identity = card["oracle_id"]
        if card["status"]["compiled"]:
            compiled.add(identity)
        if not card["layout_supported"]:
            dependencies.add((identity, "card_layout"))
        for face in card["faces"]:
            for issue in face["diagnostics"]:
                dependencies.add((identity, issue["capability"]))
                if issue["kind"] == "unsupported" and issue["source"] == "oracle_text":
                    span = issue["span"]
                    clauses.add((identity, face["face_index"], span["start"], span["end"]))
    return clauses, dependencies, compiled


def compare(before, after):
    def roster(ledger):
        return {p["preset"]: sorted((e["name"], e["oracle_id"], e["quantity"], e["commander"])
                                    for e in p["entries"]) for p in ledger["presets"]}

    decks = roster(before)
    if (before["provenance"] != after["provenance"] or
            before["corpus_version"] != after["corpus_version"] or decks != roster(after)):
        raise ValueError("Coverage comparison requires matching pins and rosters")
    old = {c["oracle_id"]: c for c in before["cards"]}
    new = {c["oracle_id"]: c for c in after["cards"]}
    if old.keys() != new.keys():
        raise ValueError("Coverage comparison requires matching identity sets")

    def scope(ids):
        a = measures(old[i] for i in ids)
        b = measures(new[i] for i in ids)
        result = {}
        for label, previous, current in zip(("unsupported_spans", "card_capabilities", "compiled_cards"), a, b):
            result[label] = {
                "before": len(previous), "after": len(current),
                "removed": sorted(previous - current), "added": sorted(current - previous),
            }
        return result

    return {"corpus_version": before["corpus_version"],
            "from_compiler": before["compiler_version"], "to_compiler": after["compiler_version"],
            "union": scope(old),
            "presets": {name: scope({i for _, i, _, _ in entries if i is not None})
                        for name, entries in decks.items()}}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(load(args.before), load(args.after)), indent=2))
