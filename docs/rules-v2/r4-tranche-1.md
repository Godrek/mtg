# R4 first implementation tranche

R4 remains open. The base is rules-v2/r3 at 756749c9adb8e446b2dd830f520d25c05769b555. Compiler version 2 uses the R3 corpus pin, five unmodified preset lists and the same face, identity and slot denominators. The compiler now rejects explicit modes selected during casting, activation or trigger stack placement. Food versus Treasure remains a choice during resolution. General early mode selection, mode-specific targets and per-turn choice history remain open.

## Bounded mechanics

Arcane Signet and Command Tower share the commander-identity mana template. The choice is determined by the activating player's commander designation, including when the commander is outside the command zone. Explicit activation and automatic payment consult the same color constraint. A colorless identity can tap the source for zero mana. Committed manual and automatic source taps enter the V2 semantic event ledger. Numeric static land allowances reuse the existing typed count and live permission calculation. This admits the pinned Azusa face under the Miku alias.

The largest projected cluster requires derived land subtypes and intrinsic abilities throughout the characteristics, action and payment paths. The existing layer variants generate no effects. This tranche selected the next bounded mana cluster and the numeric land template with an existing independent IR witness. The full matrix counts all blockers on each card. [Flubs planning matrix](r4-flubs.md)

## Coverage

Each cell gives expressible / compiled / scenario-tested. Deltas apply independently to identities and slots. Flubs still has 46 unsupported identities spanning 46 slots. The three new strict scenarios use isolated seeded Commander games with the pinned subject. The original preset remains subject to full strict admission.

| Preset | Identities | Slots | Change in each measure |
|---|---|---|---|
| Kinnan | 8 / 8 / 2 of 100 | 8 / 8 / 2 of 100 | +2 / +2 / +2 |
| Ashcoat | 3 / 3 / 0 of 72 | 31 / 31 / 0 of 100 | 0 / 0 / 0 |
| Brimaz | 6 / 6 / 0 of 26 | 80 / 80 / 0 of 100 | 0 / 0 / 0 |
| Flubs | 10 / 10 / 4 of 56 | 54 / 54 / 4 of 100 | +2 / +3 / +3 |
| Thrun | 8 / 8 / 0 of 22 | 86 / 86 / 0 of 100 | 0 / 0 / 0 |

The union rose from 23 / 22 / 1 to 25 / 25 / 4 among 258 identities. The same numerators apply to 269 faces. Azusa already counted toward R3 expressibility. R3 reproduction instructions describe materializing the private pinned projection. Run the R4 analyzer with that projection and compare stdout to the decompressed R4 ledger. [R3 pin and reproduction](r3-coverage.md)

## Next tranche

Implement additive basic land types for controller-only and global scopes. Verify derived subtype queries and intrinsic mana actions, payment planning, multiple sources, controller changes and removal. This could unlock Dryad of the Ilysian Grove, Prismatic Omen and Yavimaya, Cradle of Growth. Equipment attachment and granted targeting and combat keywords are the next two-card cluster. Full-deck admission, declared scenarios and seeded runs remain the R4 completion gate.

## Routing

The authorized planning allocation was 10–20 credits. The lead handled choice timing and cross-module semantics (policy preference Astra High), compiler templates (Sol Medium), and localized testing and documentation (Sol Low–Medium). The policy requests standard speed. This session exposed no primary routing switch, applied speed or metered credit count. No delegation or model escalation occurred.

## Validation receipt

The locked native release suite passed 401 tests with three ignored by default. All five strict-session tests passed with the verified projection, including full-preset rejection. All eight compiler tests passed. An earlier native run failed the existing stochastic convergence assertion at 227 versus 243 information sets. The final full run passed it with the same test and solver code.

Two release analyzer executions produced identical JSON, SHA-256 3f205ba15bbe0fdb030705a2f35e568f659ff6485c61c386b53e2d2ada3b8c41. Six declared scenarios passed with zero blocked. The new strict scenarios check color choices and atomic rejection of off-identity mana, committed mana-source events, three land plays and rejection of a fourth. [Compressed R4 ledger](../../data/rules-v2/r4-coverage.json.gz)

All 13 native web tests passed. The locked release WASM build and matching wasm-bindgen 0.2.130 bindings passed both native/WASM snapshot parity scripts. Chromium passed probe, playable, M2, M3 and Duo regression scripts, including the three simulated Duo viewports.

The optional Scryfall integration suite passed all 17 offline tests with four live tests ignored. Both release TUI binaries built successfully.
