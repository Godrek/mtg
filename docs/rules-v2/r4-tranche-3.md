# R4 third implementation tranche

The pinned Lightning Greaves and Swiftfoot Boots definitions now compile and pass strict gameplay. The original Flubs deck compiles 59/100 slots, with 41 unsupported identities. R4 remains open pending original-deck admission, its declared behavioral scenarios and seeded games. Work started at fcd8354877fa219d61de4c2b10763fdeeea23b2f on rules-v2/r4.

## Activation and attachment

The typed single-target battlefield activation path supports two operations. Equip targets a creature controlled by the activating player. Untap targets any creature and runs independently of whether its source survives. Selection checks effective creature type, current controller, shroud and hexproof. Activation captures both objects' zone-change generations, pays the cost, pushes a public stack entry and leaves priority available for responses.

Resolution rechecks target generation and current legality against the original activating player. Attach also requires the original equipment incarnation to be present and legally attachable. An illegal target leaves the prior attachment in place and the activation cost spent. The shared attach and detach operations maintain forward and reverse relationships and invalidate computed characteristics. Leaving the battlefield immediately breaks those relationships. The existing layer engine grants keywords from the current attachment. Both equipment cards execute the compiled rules.

Strict scenarios cast each equipment, reject an opponent's creature, check the equip cost and pre-resolution state, and put the opponent's independently compiled targeted untap ability above Equip on the stack. Resolving both entries grants haste plus the appropriate targeting restriction. Focused tests also cover wrong timing, insufficient resources, target control change, new shroud, source and target departure/reentry, preservation of a previous attachment, retargeting, snapshot restoration and a source-independent ability resolving after source departure.

Blackblade Reforged still requires restricted legendary equip and dynamic power/toughness based on land count. Its ordinary equip cost now translates. Broader target counts, other target zones and general targeted spells remain outside this implementation.

## Coverage on the original rosters

Each card total gives expressible / compiled / scenario-tested. Copy counts retain each original 100-slot deck.

| Preset | Distinct identities | Copies | Unsupported Oracle spans, before → after | Identity/capability pairs, before → after |
|---|---|---|---|---|
| Kinnan | 8 / 8 / 2 of 100 | 8 / 8 / 2 | 233 → 233 | 220 → 220 |
| Ashcoat | 3 / 3 / 0 of 72 | 31 / 31 / 0 | 196 → 192 | 189 → 183 |
| Brimaz | 6 / 6 / 0 of 26 | 80 / 80 / 0 | 41 → 41 | 35 → 35 |
| Flubs | **15 / 15 / 9 of 56** | **59 / 59 / 9** | **115 → 110** | **108 → 101** |
| Thrun | 8 / 8 / 0 of 22 | 86 / 86 / 0 | 28 → 28 | 29 → 29 |

Across 258 identities and 269 faces, the respective numerators rose from 28 / 28 / 7 to 30 / 30 / 9. Only Flubs gained complete cards. The union removed ten old unsupported spans and added one narrower span on Thornbite Staff, moving from 594 to 585. Fourteen old identity/capability pairs disappeared and one newly classified Blackblade activation blocker appeared, moving from 564 to 551. Eleven declared scenarios passed on the verified projection. [Coverage ledger](../../data/rules-v2/r4-tranche-3-coverage.json.gz)

## Shared dependencies across the five presets

The table ranks planning candidates by number of presets reached, then number of distinct outstanding unsupported Oracle-text spans. The preset columns count distinct identities. The union counts each shared identity once. Phrase matches identify candidate dependencies, can overlap and cover only the text localized by current diagnostics. Some spans contain multiple clauses or reminder text. These counts estimate opportunities to reuse primitives. Whole-card certification still requires clearing every blocker and exercising the compiled definition.

| Candidate primitive | Union spans | Union identities | Kinnan | Ashcoat | Brimaz | Flubs | Thrun |
|---|---:|---:|---:|---:|---:|---:|---:|
| Zone movement and destination selection | 128 | 94 | 48 | 26 | 3 | 16 | 4 |
| Object and event predicates | 127 | 94 | 32 | 40 | 5 | 14 | 4 |
| Optional or alternative choices | 96 | 69 | 29 | 22 | 1 | 17 | 1 |
| Target filters and revalidation | 69 | 62 | 28 | 16 | 5 | 13 | 3 |
| Library selection and ordering | 68 | 39 | 22 | 7 | 1 | 9 | 1 |
| Player and controller scope | 63 | 51 | 17 | 25 | 3 | 6 | 1 |
| Quantities and variable values | 50 | 42 | 16 | 17 | 1 | 9 | 1 |
| Counters on objects | 20 | 11 | 5 | 3 | 1 | 1 | 2 |
| Alternative or additional costs | 30 | 29 | 15 | 12 | 0 | 5 | 0 |

For the next bounded tranche, extend target references with source-zone filters and add a typed move-to-owner's-hand operation with zone-event emission. Oboro is a small self-return case; Codex Shredder adds graveyard selection and sacrifice cost, and Otawara adds filtered permanent targeting and other costs. Track each dependency independently. A later tranche can reuse the same movement facts for entry/departure predicates and optional choices. Generalizing all 128 movement spans in one pass would exceed the evidence for a bounded implementation.

To reproduce against the pinned projection:

```sh
cargo run --locked --release --bin oracle_coverage > /tmp/tranche3.json
gzip -dc data/rules-v2/r4-tranche-3-coverage.json.gz | cmp - /tmp/tranche3.json
python3 data/rules-v2/coverage_delta.py data/rules-v2/r4-tranche-2-coverage.json.gz /tmp/tranche3.json
python3 data/rules-v2/dependency_leverage.py /tmp/tranche3.json data/rules-v2/preset-oracle.json
```

## Routing and validation

The 10–20 planning-credit allocation covered the targeted activation contract, compiler templates, cross-preset analysis and validation. The routing policy requests standard speed, Astra High for cross-module rules and Sol Medium or Low–Medium for templates and local regression work. A single lead completed the work. The interface exposed no primary routing switch, verified speed or metered credits.

Before the full gate, ten compiler/runtime tests, five strict-session tests with the projection and two analyzer tests passed. The original-preset admission test still rejects full Flubs. Both debug and release coverage runs are checked against the committed ledger.

The full native release suite ran once and passed 403 tests, with three ignored by default. The stochastic convergence assertion passed on this run. Its reproducibility concern remains unresolved. The release ledger SHA-256 is 6c219d8b920733fc09712290cc9fe7d773e3a84126198e7a4efcb46ad44ca4a8. All 13 native web tests passed, as did the release WASM build, both native/WASM parity checks and the probe, play, M2, M3 and simulated Duo Chromium suites.

The optional Scryfall integration suite passed 17 offline tests with four live tests ignored. Both release TUI binaries built.
