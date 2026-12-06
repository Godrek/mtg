# R4 coordinated mechanics batch

Base commit `a3dcdc483e08e2809890481fa9c4906818bc113b` on `rules-v2/r4`. Compiler version 6 admits Explore. The original Flubs roster still has 39 unsupported identities across 39 slots. Full-deck strict admission, behavioral validation and seeded games remain open.

## Runtime and compiler boundary

Strict land plays, resolving permanent spells and targeted reanimation share the battlefield entry operation. Each input binds an object, source zone and generation. Destinations specify the new controller and tapped status. The gateway can read an owner's hand, library or graveyard, or a spell held in the current resolution frame after its stack entry was popped. The caller supplies the card selection and permission. The gateway grants neither a library search nor permission to play from a graveyard.

A batch checks all members, owners, controllers, duplicate identities, generation increments and applicable entry modifications before committing any member. Each entrant gets a fresh incarnation. The gateway installs all entrants and refreshes characteristics before collecting triggers. Before/after records share one batch ID. A land produces one LandEntered event and an actual play also produces LandPlayed. A watcher entering alongside another permanent can observe it. Captured triggers proceed through the existing state-based action, ordering and priority boundaries.

Supported modifications include printed tapped entry, an instruction to enter tapped, starting loyalty, and deterministic source-specific tap and positive counter modifications. Aura attachment choices, linked exile and external entry replacements requiring a broader applicability or decision model report typed errors. A rejected strict command preserves its revision and state. A legal game can still encounter a strict boundary.

Fixed-cost activations can target a creature card in the activating player's graveyard, including tapped return. The public action and resolution check the same eligibility predicate. The stack retains the chosen zone and generation, plus the original controller. Removing the ability source leaves the activation on the stack. Moving the target away and back invalidates it.

Counted draws and additional land plays lower through the existing effect interpreter. Each grant adds a play for its controller through cleanup. Multiple grants stack with live permanent permissions and track plays already spent. New snapshots preserve the temporary portion of the allowance. Explore composes the permission and draw in printed order. Its pinned scenarios spend the normal play before casting, verify the response window and test both spending the extra play and letting it expire.

## Coverage and efficiency

The input projection SHA-256 is `d22403d9b8447d426b3bea89f5ad3a4bd95cd95287f69099b1d0fad01eb53165`. All five 100-slot rosters retain their tranche 4 identities and quantities. The uncompressed compiler 6 ledger SHA-256 is `d1404f0bc10efc3d5a70113d7080eebe977d20b745e6c93e86907a16d8cb5752`. [Coverage ledger](../../data/rules-v2/r4-tranche-5-coverage.json.gz)

| Preset | Compiled identities | Compiled slots | Tested identities | Unsupported spans | Identity/capability pairs |
|---|---:|---:|---:|---:|---:|
| Kinnan | 8/100 | 8 | 2 | 232 → 231 | 220 |
| Ashcoat | 3/72 | 31 | 0 | 192 → 191 | 183 → 182 |
| Brimaz | 6/26 | 80 | 0 | 41 | 35 |
| Flubs | 16 → 17/56 | 60 → 61 | 10 → 11 | 109 → 107 | 100 → 98 |
| Thrun | 8/22 | 86 | 0 | 28 | 29 |
| Deduplicated union | 31 → 32/258 | — | 10 → 11 | 583 → 579 | 550 → 547 |

Expressible and compiled counts coincide. All 14 declared scenarios pass. Brainstorm, Faerie Mastermind and Skullclamp each lose a draw-clause diagnostic and retain other blockers. Phyrexian Arena's generic diagnostic becomes draw-specific. The measured ledger gives no additional whole-card credit for the reusable entry and targeting work. The 23 prior entry candidates still require surrounding selection, cost, timing or linked-effect capabilities.

Tranches 1–4 added 3, 3, 2 and 1 complete identities respectively. This batch adds one. It removes four unsupported spans and three net identity/capability pairs, versus two and one in tranche 4, and nine and thirteen in tranche 3. The larger batch delivers a shared entry path and its own cross-target replay, with a modest immediate increase in compiler coverage.

## Routing and reproduction

Aggregate planning allocation was 36 credits: 10 for shared contracts, movement and integration, 5 for selection, 5 for effect execution, 5 for compiler templates, 6 for scenarios and native/WASM replay, and 5 for the regression gate and receipt. These are estimates. Metered consumption, execution speed and savings per credit are unknown.

The lead owned integration, shared schema and the final gate. Bounded workers received Astra High for entry/replacement interactions and Sol Medium for selection, effects, compiler, corpus evidence and replay. Handoffs specified disjoint write scopes. The API accepted the model and reasoning requests. Primary model controls and independent verification of service speed were unavailable.

With the pinned projection materialized, the following commands reproduce the measured ledger and comparison.

```sh
cargo run --locked --release --bin oracle_coverage > /tmp/r4-batch.json
gzip -dc data/rules-v2/r4-tranche-5-coverage.json.gz | cmp - /tmp/r4-batch.json
python3 data/rules-v2/coverage_delta.py data/rules-v2/r4-tranche-4-coverage.json.gz /tmp/r4-batch.json
```

Dedicated replay uses Node 22 or later, the wasm32-unknown-unknown target and wasm-bindgen matching the web lockfile. The native WebSession fixture compiles three definitions and records 11 checkpoints. WASM executes the commands independently and compares full saves and public views, including the targeted stack entry, ETB choice, restore, rejected answers, undo and replay.

```sh
parity_dir=$(mktemp -d)
MTG_R4_PARITY_DIR="$parity_dir" cargo test --locked --manifest-path web/engine/Cargo.toml r4_gameplay_checkpoint_and_replay
cargo build --locked --release --target wasm32-unknown-unknown --manifest-path web/engine/Cargo.toml
wasm-bindgen --target nodejs --out-dir "$parity_dir/pkg" web/engine/target/wasm32-unknown-unknown/release/mtg_web_probe.wasm
node web/test-r4.cjs "$parity_dir/pkg/mtg_web_probe.js" "$parity_dir"
```

## Local validation

Focused runs passed 6 entry tests, 3 selection tests, 2 permission and counted-draw tests, 15 Oracle tests, 2 analyzer tests, and 6 strict-session tests including the pinned original-preset rejection. Debug and release analyzers produced identical ledgers.

The single full native release run (`cargo test --locked --release --no-fail-fast`) finished with **419 passed, 1 failed and 3 ignored**. The existing stochastic test `test_commander_goldfish_deep_training_convergence` observed 311 information sets after 10 iterations and 295 after 30 in a separate training run. Its assertion requires the second count to be at least the first. This is the convergence risk recorded in the master plan and earlier receipts. This run does not establish causality. The assertion was left intact and the failure was not rerun.

All 14 native web tests passed. The release WASM build, dedicated R4 replay, R1/R2 parity and the five Chromium suites passed. Packaging initially encountered a missing wasm-opt executable. Installing Binaryen 126 in the temporary toolchain completed the optimized release build.

The optional Scryfall suite passed 17 offline tests with 4 live tests ignored. Both release TUI binaries built successfully.

The original gate blocked commit. Before recovery, a complete binary Git patch including the seven new files was verified against the working tree and backed up off-workspace. It applies to the base SHA above and has SHA-256 `13dd6e536a5b863d3ac03918bc71a1fa8dfd7181903ff04330d895334df4e198`.

## Training test recovery

The unchanged test on the accepted base ran five times in a detached worktree using the release profile. The trial count was fixed before execution. Each row shows two independently initialized tables. The candidate row is the original failed gate recorded above.

| Source | Trial | Pilot information sets after 10 iterations | Pilot information sets after 30 iterations |
|---|---:|---:|---:|
| Accepted base | 1 | 227 | 281 |
| Accepted base | 2 | 196 | 294 |
| Accepted base | 3 | 118 | 278 |
| Accepted base | 4 | 131 | 227 |
| Accepted base | 5 | 264 | 280 |
| Preserved candidate | 1 | 311 | 295 |

The baseline sample had zero failures. The training implementation in both versions starts each call with fresh tables and reshuffles opening hands on every iteration. The independent samples can visit different keys. Their cardinalities have no required ordering.

Within one invocation, `train_goldfish_with_progress` allocates the tables once and calls back after each traversal. The pilot uses `get_or_create` and accumulates visit counts. Pruning is an explicit, separate operation that this training path never invokes. The corrected test snapshots iteration 10, then checks every key and its accumulated visits against the returned iteration-30 table. It requires a nonempty checkpoint and finite approximate exploitability at both checkpoints. Retention is the invariant under test. Strategy convergence would require separate evidence.

Both checkpoint policies play the Brimaz matchup on the same 50 starting deals, with consecutive seeds 0 through 49. Every simulation must take an action and produce a winner or reach the simulator's turn or action budget. The seeded evaluation helper starts at untap with the opening hand kept. Iteration reshuffles and policy sampling remain stochastic. No results depend on a particular win rate or information-set count.

An independent read-only reviewer checked the unpruned table updates, callback timing, seed scope and simulation exit conditions. Review identified that a positive action count alone could accept a premature return. The final assertion also checks the winner or budget, and the reviewer signed off. The test mirrors the simulator's private limits of 20 turns and 10,000 actions. Revisit both if the simulator changes its budgets.

The corrected test passed in isolation. One subsequent full native release gate passed 420 tests with 3 ignored by default. The pinned original-preset rejection also passed when explicitly selected. All 14 native web tests, release WASM, R1/R2/R4 parity, five Chromium suites, 17 offline Scryfall tests and both TUI builds passed. The release coverage output matched the archived compiler 6 ledger byte for byte. R4 remains open.
