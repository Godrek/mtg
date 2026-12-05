# R3 Oracle coverage

The pinned sample is the union of the five Commander presets exposed by the session menu. The analyzer measures 269 faces across 258 Oracle identities. The presets contain 500 card slots and 259 distinct legacy names, including one original legacy card with no Oracle record.

## Provenance and reproduction

[The pin](../../data/rules-v2/pins.json) records the download URLs and SHA-256 digests. The Scryfall Oracle Cards bulk file was updated December 4, 2026 at 22:02:02 UTC and retrieved December 5, 2026. The Wizards Comprehensive Rules text was retrieved the same day. Its effective date is November 6, 2026. The rules edition is a reference for the profile and does not affect report execution. [Scryfall bulk data](https://scryfall.com/docs/api/bulk-data) · [Wizards Comprehensive Rules](https://media.wizards.com/2026/downloads/MagicCompRules%2020261106.txt)

The Oracle projection retains only the card name, Oracle ID, source printing ID, layout and source face characteristics required by the compiler. Face indices start at zero in Scryfall's order. The projection resolves the repository's four alternate printing names through explicit aliases in the pin and matches abbreviated multi-face names against the front face. Each retained Oracle identity is counted once. Rancor Beast remains missing in the Thrun roster.

Card and rules text come from the named sources and are separate from the engine's code. Keep the downloaded files and local projection with the private development inputs. The repository contains original smoke examples, the provenance record, the extractor and report code. [Wizards Fan Content Policy](https://company.wizards.com/en/legal/fancontentpolicy)

Obtain the exact compressed Scryfall source at the timestamped URL in the pin. Retain those bytes locally for replay if the historical URL expires. From the repository root, project the pinned source and run the analyzer offline.

```sh
cargo run --locked --offline --bin oracle_coverage -- --preset-names |
  python3 data/rules-v2/project.py /path/to/oracle-cards-20261204220202.jsonl.gz data/rules-v2/preset-oracle.json

cargo run --locked --offline --bin oracle_coverage > /tmp/r3-coverage.json
cargo run --locked --offline --release --bin oracle_coverage -- --benchmark > /tmp/r3-coverage-release.json
cmp /tmp/r3-coverage.json /tmp/r3-coverage-release.json
gzip -dc data/rules-v2/coverage.json.gz | cmp - /tmp/r3-coverage.json
```

The Python extractor checks both the upstream compressed file and the projection against their SHA-256 digests. The analyzer verifies the projection before compiling. The first benchmark number includes load, hash verification and roster construction. The second covers compilation, scenario execution and ledger aggregation. Both timings go to stderr. The JSON on stdout omits run times and source text. A clean checkout can exercise the analyzer with the original fixture corpus even if the historical Oracle file is unavailable.

```sh
cargo run --locked --offline --bin oracle_coverage -- --fixture
cargo test --locked --offline --bin oracle_coverage
```

## Measured coverage

| Denominator | Total | Expressible | Compiled | Behavior-tested |
|---|---:|---:|---:|---:|
| Oracle faces | 269 | 23 | 22 | 1 |
| Unique Oracle identities | 258 | 23 | 22 | 1 |
| Kinnan distinct cards | 100 | 6 | 6 | 0 |
| Ashcoat distinct cards | 72 | 3 | 3 | 0 |
| Brimaz distinct cards | 26 | 6 | 6 | 0 |
| Flubs distinct cards | 56 | 8 | 7 | 1 |
| Thrun distinct cards | 22 | 8 | 8 | 0 |
| Kinnan copies | 100 | 6 | 6 | 0 |
| Ashcoat copies | 100 | 31 | 31 | 0 |
| Brimaz copies | 100 | 80 | 80 | 0 |
| Flubs copies | 100 | 52 | 51 | 1 |
| Thrun copies | 100 | 86 | 86 | 0 |

The per-face ledger records expressibility when there is validated compiler IR or a validated manual witness for the complete face. Azusa, Lost but Seeking, used in the Flubs roster as Miku, Lost but Singing, has a manual witness tied to the exact source fields by SHA-256. The witness uses a typed additional-land allowance of two and exercises legal land plays, source removal and reentry under rule 305.2. Its Oracle wording remains an automated compiler gap.

Compilation requires complete automated translation. An entire card also needs a supported layout. The compiler can translate an individual face even when the enclosing multi-face layout is unsupported. In this sample, 14 cards have unsupported layouts, including 11 multi-face cards.

Behavior-tested means the analyzer ran and passed the declared scenarios against the definition compiled from the pinned face. Tireless Provisioner passed three scenarios covering Food, Treasure and an opposing player's land play, with zero failed or blocked scenarios. Its scenarios exercise actual land actions, stack resolution and the token choice under rules 305, 603, 608 and 111.10. The manual witness is expressibility evidence. The other faces have no declared behavior suite in this ledger.

## Capability gaps

The report ranks by distinct affected cards, then the number of distinct affected preset decks, then capability name. Repeated card copies and repeated diagnostics on the same card do not increase a capability count. The full JSON includes each diagnostic's source field, UTF-8 byte span, kind and reason, plus the affected preset names for every ranked capability.

The report also scans diagnostic spans for phrases associated with named mechanics. `effect_mechanic_signals` restricts that count to diagnostics tagged as generic effect gaps. These overlapping lexical counts describe where to inspect the source. They can include references to related mechanics and can miss synonyms.

| Capability | Affected cards | Affected presets |
|---|---:|---:|
| Generic effect | 96 | 5 |
| Static ability | 57 | 5 |
| Trigger | 57 | 5 |
| Targeting | 55 | 5 |
| Activation | 45 | 4 |
| Replacement | 44 | 4 |
| Keyword | 41 | 5 |

Within generic effect diagnostics, the highest signals were opponent scope on 12 cards, top-of-library handling on eight, putting counters on objects on seven, and battlefield entry, exile and damage on six each.

## Reproduction receipt

The reproduced projection matched the pinned SHA-256 `d22403d9b8447d426b3bea89f5ad3a4bd95cd95287f69099b1d0fad01eb53165`. The analyzer rejected the same file with an extra trailing newline. Independent debug and optimized runs produced byte-identical JSON with SHA-256 `09b6db2bee77caf8f1f4acd4d4e22432bee34ab8c62b6db9e899f821b4ee5ad2`. The checked-in report contains that JSON compressed with gzip. [Coverage report](../../data/rules-v2/coverage.json.gz)

Across five optimized runs on the shared development instance, median load and verification time was 7.2 ms (2.9–31.4 ms), and median compilation, scenarios and aggregation time was 7.8 ms (4.2–8.1 ms). These timings cover this 269-face sample and exclude JSON output.
