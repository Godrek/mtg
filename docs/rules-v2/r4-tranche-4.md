# R4 tranche 4 — zone movement and destination selection

Pinned Oboro, Palace in the Clouds (Bucklebury Ferry in the original Flubs roster) compiles and returns to its owner's hand through strict gameplay. Flubs now compiles 16/56 identities and 60/100 slots. The other 40 identities still block strict admission, original-deck behavioral scenarios and seeded games. R4 remains open. The implementation starts from 1117805a5dc671632a94d681e338b65cfbe05aa3 on rules-v2/r4.

## Movement contract and audit

A zone reference identifies an object, its generation and its expected zone. The return operation accepts a current battlefield incarnation and selects its owner's private hand, even if another player controlled the permanent. Selection and resolution share the live targeting predicate for creature or permanent targets. A self return takes zero targets and binds the source incarnation. The stack preserves an independent targeted activation if its source leaves. An illegal target or a departed self does nothing on resolution. Costs remain spent.

The transition validates membership, generation, destination rules and generation overflow before writes. It creates a fresh incarnation, detaches equipment and other attachments in both directions, clears combat participation and object-specific effects, restores ownership-based control and refreshes static characteristics. A committed event records actor, object, zones, generations, owner, controller, tap status and token status on both sides. A token reaches its destination and then ceases to exist at the state-based action check. Removing the last blocker leaves the attacker blocked for damage assignment.

| Audited shortcut | Strict boundary |
|---|---|
| Forced commander redirection | A return requiring the owner's optional replacement reports CommanderChoice. A strict session rejects the entire resolving command, preserving priority, stack, costs already paid on earlier commands and revision. The older mover also marks strict candidate actions involving an unsupported commander destination for rejection. |
| Source departure moves linked exiled cards to a graveyard | LinkedExile rejects moves involving a linked card or a departing source with linked cards. A new link needs both incarnations, an explicit destination and the printed duration or trigger. |
| Immediate token deletion | The return records the new incarnation before SBA removal. Existing certified battlefield departures also preserve the token until SBA. |
| Partial reset or unrestricted removal from zones | The return removes only from its validated battlefield source. Certified battlefield departures share its fresh-instance, combat and effect cleanup. Stack entries survive. Older casting, draw, tutor and discard paths retain their individual contracts. |
| Other replacements | The current replacement registry has no ordinary battlefield-to-hand event. Commander choice is the applicable special rule here. Compiler diagnostics continue to block replacement text and linked-zone abilities outside the admitted templates. A future destination must define its replacement event and decision timing before admission. |

Compiler version 5 recognizes complete fixed-cost activated return clauses for the source, target creature or target permanent. It uses the typed bounce effect and the shared activation stack. Channel, targeted spells, additional costs, library placement, reanimation, sacrifice as a new compiler capability, and general exile remain open.

## Coverage

Each cell reports distinct cards or copies on the original rosters. All five decks have 100 slots. Unsupported spans count distinct pinned Oracle byte ranges. Dependencies count distinct identity/compiler-capability pairs.

| Preset | Compiled identities | Compiled slots | Scenario-tested identities | Unsupported spans | Dependencies |
|---|---:|---:|---:|---:|---:|
| Kinnan | 8/100 | 8 | 2 | 233 → 232 | 220 → 220 |
| Ashcoat | 3/72 | 31 | 0 | 192 → 192 | 183 → 183 |
| Brimaz | 6/26 | 80 | 0 | 41 → 41 | 35 → 35 |
| Flubs | 15 → 16/56 | 59 → 60 | 9 → 10 | 110 → 109 | 101 → 100 |
| Thrun | 8/22 | 86 | 0 | 28 → 28 | 29 → 29 |
| Deduplicated union | 30 → 31/258 | — | 9 → 10 | 585 → 583 | 551 → 550 |

Expressible and compiled counts coincide in this ledger. All 12 declared corpus scenarios passed. Colossal Skyturtle lost one unsupported return span and still requires channel. Only Oboro gained a complete certificate. The projection SHA-256 is d22403d9b8447d426b3bea89f5ad3a4bd95cd95287f69099b1d0fad01eb53165. The uncompressed ledger SHA-256 is 153d5015466444d53682d1d49074cc07e495f18fe19c77710efa550553db33a7. [Coverage ledger](../../data/rules-v2/r4-tranche-4-coverage.json.gz)

## Next dependencies

The movement analysis matches operation signatures against pinned Oracle lines and counts only overlapping outstanding diagnostics. It ranks by presets reached, then by distinct spans and identities. Counts overlap and may omit wording outside the signatures. Each match estimates work on a clause. Whole-card unlocks require eliminating all blockers.

| Implementation boundary | Spans | Cards | Kinnan | Ashcoat | Brimaz | Flubs | Thrun |
|---|---:|---:|---:|---:|---:|---:|---:|
| Enter the battlefield from another zone | 23 | 23 | 17 | 3 | 2 | 1 | 1 |
| Search a private library for a filtered card | 19 | 19 | 17 | 1 | 1 | 1 | 0 |
| Select a card in a graveyard | 14 | 13 | 4 | 5 | 0 | 4 | 1 |
| Inspect and order a bounded library segment | 14 | 11 | 2 | 4 | 0 | 4 | 1 |
| Link an exiled incarnation to its source | 5 | 4 | 1 | 1 | 1 | 1 | 0 |
| Pay a sacrifice cost with a filtered battlefield object | 15 | 15 | 8 | 6 | 0 | 2 | 0 |
| Pay a discard cost from hand | 8 | 7 | 4 | 1 | 0 | 4 | 0 |
| Replace a proposed zone move | 3 | 3 | 1 | 0 | 0 | 1 | 1 |
| Return a targeted battlefield permanent to hand | 7 | 6 | 6 | 0 | 0 | 1 | 0 |

The next bounded tranche should add battlefield entry with explicit destination controller, tapped status, entry replacements and batched enter triggers. A focused graveyard-to-battlefield case would exercise both entry and generation-aware graveyard selection. Private-library search then adds hidden-zone selection, failure to find, reveal and shuffle sequencing. For a narrower Flubs tranche, channel requires capturing an ability activated from hand and paying its discard cost before placing it on the stack.

Reproduction uses the locally materialized pinned projection.

```sh
cargo run --locked --release --bin oracle_coverage > /tmp/r4-tranche4.json
gzip -dc data/rules-v2/r4-tranche-4-coverage.json.gz | cmp - /tmp/r4-tranche4.json
python3 data/rules-v2/coverage_delta.py data/rules-v2/r4-tranche-3-coverage.json.gz /tmp/r4-tranche4.json
python3 data/rules-v2/dependency_leverage.py --movement /tmp/r4-tranche4.json data/rules-v2/preset-oracle.json
```

## Routing and validation

The 10–20 planning-credit allocation covered the movement contract, compiler templates, strict scenarios and five-preset analysis. The routing policy requests Astra High for cross-module semantics, Sol Medium for compiler work and Sol Low–Medium for regression and evidence, at standard speed. One lead completed the work. Primary model selection, speed and metered credits were unavailable.

Focused validation passed 12 compiler/runtime tests, six strict-session tests including the pinned preset rejection, and two analyzer tests. The new tests exercise owner versus controller, illegal and stale targets, source departure, attachment cleanup, snapshot restoration, token lifecycle, linked exile and atomic commander-choice rejection. The pinned Oboro scenario also rejects an invented target before running the legal self return through the priority window.

One full native release run passed 406 tests, with three ignored by default. The stochastic convergence test passed on its first run; the reproducibility concern remains open. All 13 native web tests passed. The release WASM build, R1 and R2 native/WASM parity checks, and the probe, play, M2, M3 and simulated Duo Chromium suites passed. The optional Scryfall suite passed 17 offline tests with four live tests ignored. Both TUI binaries built. Debug and release coverage output matched the committed ledger byte for byte.
