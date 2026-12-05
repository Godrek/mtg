# R4 second implementation tranche

Compiler version 3 adds basic land subtypes and their intrinsic tap abilities to the effective characteristics of battlefield lands. The original Flubs preset gains three complete compiled identities and three passing scenarios. It still has 43 unsupported identities across 43 slots. The base is 37a85338a6407ebc9fbc43fd1068bc8063313c33.

## Execution contract

A typed static ability carries the granted colors (one basic land subtype per color) and whether the grant applies only to the source controller's lands. The characteristics query reads live battlefield sources, adds subtypes to existing characteristics, and derives one tap ability per missing basic output. Existing serialized definitions using the earlier static variants feed the same calculation. Derived abilities are transient. Moving a source, changing control or restoring a snapshot invalidates the characteristics cache.

Printed mana abilities keep their indices. A derived output uses the printed ability count plus its fixed W/U/B/R/G offset. Gaps are intentional. Losing the Island grant cannot turn an old blue activation into a green one. Action enumeration, action descriptions, manual activation, mana-source discovery and the payment planner read the same effective ability list.

## Pinned coverage

Each triple is expressible / compiled / scenario-tested. The five rosters and the Oracle projection are the same as tranche 1. Each preset has 100 slots.

| Preset | Distinct identities | Slots | Change in each triple |
|---|---|---|---|
| Kinnan | 8 / 8 / 2 of 100 | 8 / 8 / 2 | 0 / 0 / 0 |
| Ashcoat | 3 / 3 / 0 of 72 | 31 / 31 / 0 | 0 / 0 / 0 |
| Brimaz | 6 / 6 / 0 of 26 | 80 / 80 / 0 | 0 / 0 / 0 |
| Flubs | **13 / 13 / 7 of 56** | **57 / 57 / 7** | **+3 / +3 / +3** |
| Thrun | 8 / 8 / 0 of 22 | 86 / 86 / 0 | 0 / 0 / 0 |

The union moved from 25 / 25 / 4 to 28 / 28 / 7 across 258 identities and 269 faces. All three additions are the requested pinned faces. Dryad of the Ilysian Grove and Prismatic Omen each enable payment for a blue-green commander from a Forest-only land base. Yavimaya, Cradle of Growth taps itself for green with no printed mana ability.

## Clause and dependency changes

The comparison tool measures distinct Oracle-text spans diagnosed as unsupported, distinct identity/capability pairs across diagnostics (including unavailable layouts), and whole compiled identities. It reports both additions and removals with identity keys. These are compiler observations. A broad capability such as static ability support can cover several engineering dependencies in the planning matrix.

| Scope | Unsupported spans | Identity/capability pairs | Complete compiled identities |
|---|---|---|---|
| Flubs | 118 → 115 | 111 → 108 | 10 → 13 |
| Pinned union | 597 → 594 | 567 → 564 | 25 → 28 |

The three removed spans are each a complete additive land-type clause, one per target. All three removed dependencies are in the static capability category. The other four presets had zero changes to each measure. The comparison rejects mismatched pins or rosters. From the repository root, run:

```sh
python3 data/rules-v2/coverage_delta.py data/rules-v2/r4-coverage.json.gz data/rules-v2/r4-tranche-2-coverage.json.gz
```

## Remaining priorities

| Candidate | Complete Flubs identities projected | Blocked identities with at least one dependency addressed |
|---|---:|---:|
| Equip, attach and grant combat and targeting keywords | 2 | 3 |
| Graveyard land play | 1 | 4 |
| Turn-limited land allowance | 1 | 1 |
| Colored activation cost | 0 | 4 |
| Conditional tapped entry | 0 | 3 |

Equipment would unlock Lightning Greaves and Swiftfoot Boots. Blackblade Reforged would still require restricted equip and land-count power/toughness. Graveyard land play would unlock Crucible of Worlds and remove one blocker each from Conduit of Worlds, Glacierwood Siege and Walk-In Closet. These estimates use the original all-blockers matrix. Explore and Crucible remain candidates for a later tranche. Full strict admission, full-deck behavioral scenarios and seeded gameplay remain open. [Flubs matrix](r4-flubs.md)

## Routing and validation

The lead handled cross-module characteristics and action semantics, compiler templates, evidence and validation. The routing policy prefers Astra High for the semantic contract, Sol Medium for templates and Sol Low–Medium for localized tests and documentation, at standard speed. The planning target was 10–20 credits. The interface exposed no selectable primary model, verified effort, speed or metered usage. No delegation or routing escalation occurred.

Nine focused compiler/runtime tests passed before the full gate. The initial focused test fixture omitted the enchantment's mana cost and correctly failed compiler admission. After correcting the fixture, the test exercised printed colorless mana and the Gate subtype, a newly played land with no printed mana, global and controller-only grants, overlap, source and recipient control changes, removal, reentry, stale activation rejection, snapshot restore and source exclusion during automatic payment.

The full locked native release suite ran once and passed 402 tests with three ignored by default. All five strict-session tests passed when explicitly run against the pin, including original-preset rejection. The previously reported stochastic convergence assertion passed on this run. Its reproducibility remains unresolved.

All nine declared corpus scenarios passed. Debug and release analyzer JSON matched byte for byte with SHA-256 bdeacd79575fc8357c32de40677aa467c94f00b74276ae42940810f8b9edd45b. All 13 native web tests, the release WASM build, R1 and R2 native/WASM parity scripts and the probe, play, M2, M3 and simulated Duo Chromium suites passed. [Tranche 2 ledger](../../data/rules-v2/r4-tranche-2-coverage.json.gz)

The optional Scryfall suite passed 17 offline tests with four live tests ignored. Both release TUI binaries built.
