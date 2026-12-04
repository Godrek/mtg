# Rules Engine V2 — R0 architecture and implementation gates

Status: R0 specification, December 4, 2026. R1 implementation not started.
Baseline: `ddecedf38c355a754e0b3394f767a535173e7240`, verified green [web CI run 47270595896](https://github.com/Godrek/mtg/actions/runs/47270595896).
Work in an isolated rules-v2 branch; do not publish or change the existing Sites deployment.
The newer M3 tip d1e1fad7c84f571e61710e95781892f7baa9d50e failed [CI run 47278677167](https://github.com/Godrek/mtg/actions/runs/47278677167) at test_commander_goldfish_deep_training_convergence. Treat as a separate regression requiring diagnosis, not proof that Treasure logic is wrong. Reconcile that work before integrating V2. Existing M4/M5 work remains deferred (#69); Flubs fidelity (#70) is the first validation workload.

## 1. Objective and scope

Build independently authored reusable mechanics and an Oracle-to-IR compiler. Preserve current native and WASM clients and future game-tree exploration. Use a vertical slice to validate semantics before catalog-scale compilation. No claim of 90% card correctness until measured. Distinguish expressibility, compilation and behavior. Goldfish with two players and Commander remains the first supported profile; design player/decision interfaces without assuming exactly two players. No solver feature work, public distribution or license selection in this venture.

## 2. Repository audit and reuse

| Existing module | Plan |
|---|---|
| src/game/mod.rs | Preserve object/zone/turn model, Arc card DB and snapshot APIs; add canonical execution continuation, RNG and decision state; audit move_object and zone identity. |
| src/card/mod.rs, effects.rs, keywords.rs | Existing typed Effect/Condition/TargetSpec and ability definitions are valuable; audit semantics. Lower supported definitions to new IR; avoid a second competing runtime representation. |
| src/rules/mod.rs, phases.rs, resolution.rs, sba.rs | Reuse tested phase, priority, SBA and resolution behavior through an adapter; gradually route migrated abilities through new execution path. |
| src/rules/mana.rs | Reuse shared payment planner for legality/execution; audit special costs and choices; preserve atomicity. |
| src/rules/triggers.rs, src/events/mod.rs | Current event log is transient; triggers separately scanned and dispatched. Introduce rules-critical event envelopes at mutation boundaries, not a UI event subscriber with side effects. |
| src/layers/mod.rs, src/replacement/mod.rs | Reuse typed layers and replacement primitives, add dependency/order and event-instance semantics as needed. Existing behavior is not proof of full CR compliance. |
| src/scryfall.rs | Already has keyword, type, mana, spell, triggered, activated and static parsing. Extract pure parsing from optional HTTP; audit each output and reject unmatched text. |
| src/card/catalog.rs | Replace definition-presence heuristic with per-clause compile and test status. |
| src/session.rs, web/engine/src/play.rs, web/play/ | Preserve existing playable UI, revision-checked worker and undo. Add decision DTO adapter; no independent rules in JS. |
| web/engine/src/play/saves.rs | Version new snapshots and retain old-reader compatibility explicitly; reject incompatible content/rules fingerprints rather than silently approximating. |
| src/action/canonical.rs, strategy, info_set, solver | Preserve existing interfaces where practical; V2 decisions require deliberate adapters. No search/training expansion. |

Current shortcuts observed in code include transient event records, manually dispatched triggers, first-N modal choices, random discard, and thread_rng calls in rules/setup/effects. Existing documentation describes broader features than some actual implementations. Source and behavior tests take precedence.

## 3. Typed IR (proposed, not shipped)

Use stable numeric DefinitionId, AbilityId, ProgramId, ObjectRef (object ID plus zone-change generation), PlayerId and typed binding slots. Definition storage is immutable and shared. Authoring syntax is independent from runtime representation; use Rust serde enums initially, JSON for generated artifacts. No arbitrary executable scripts or dynamic evaluation. Validation at load/compile time checks operand types, binding scope, supported capabilities, control flow, resource limits, and reference integrity. Reject unknown operations rather than silently treating them as no-ops.

Conceptual structures:
- CardProgram: characteristics, ability list, provenance, supported-profile marker.
- Ability: Activated {cost, timing, targets, program}; Triggered {event predicate, intervening_if, targets, program}; Static {scope, grant/layer modification}; Replacement {event pattern, applicability, rewrite}. Keywords expand to these where meaningful; intrinsic rules such as flying/combat remain tested engine rules.
- Expression: typed quantities, predicates, references (controller, source, event subject, chosen object, last known information); selectors distinguish objects, players, zones and visibility.
- Program: sequence, conditional, bounded iteration, primitive operation, request decision with binding, optional operation. Cost and target choices are explicit, distinct from resolution choices. No card-name checks in generic executor.
- Primitive families: zone movement, draw, discard, damage/life, counters, tokens, mana, search/reveal, tap/untap, continuous modifications, permissions, stack operations. Implement incrementally, advertise only supported behavior.

Use a stable schema version, normalized semantic IDs, rules version and content hash. Start with typed IR interpreter; consider bytecode only after benchmarks. No broad grammar rewrite before vertical-slice evidence.

## 4. Resumable execution contract

Engine owns GameState and serializable ExecutionState. Caller submits typed command or decision response and receives a stable boundary: AwaitAction, AwaitDecision, GameOver or typed error. Proposed interface: step(command), respond(decision_id, response), view(viewer), snapshot(), restore(snapshot). Every accepted command/response is revision checked; invalid/stale input leaves state unchanged. Human and policy use the same choice validation; policy defaults are explicitly chosen responses, never hidden in engine.

DecisionRequest: id, revision, chooser, visibility, kind, legal domain/options, min/max cardinality, context/ability reference, cancellation policy. Support choose cards, modes, colors, targets, numbers, order, optional cost. Use compact domains for large selections, not enumeration of all subsets. Decision continuation stores program ID, instruction position, typed bindings, remaining frames and any pending event/replacement state. No closures, process addresses or host callbacks in snapshots. A decision during resolution does not grant priority or allow unrelated actions. Only current authorized chooser receives private options. Resume exactly once, validate legal options against snapshot/revision. Explicit end-of-resolution and priority boundaries; stop at forced choices.

R1 initial executable slice: choose Food/Treasure, select discard from hand, choose a mana color. Implement as composable sequence/conditional/request-choice/effect operations with simple state adapters, not card-specific dispatch. Initially run opt-in alongside legacy; default live behavior unchanged. Add bridge from WebSession for revision-checked decision display; no separate JS legality logic. R1 need not migrate all triggers; fixture-driven entry through existing resolution boundary is sufficient for the slice. R2 moves events and permissions onto unified dispatch.

Undo semantics: define a checkpoint before each external command or decision response; preserve RNG, execution continuation, pending requests, event cursor and immutable definitions. Restore exact state, not a replay with new random choices. Distinguish user-facing undo grouping (e.g. one cast plus automatic payment) from internal transitions. Legacy state snapshots omit some semantic information; document migration and test compatibility.

## 5. Event and rules execution (R2)

A proposed game operation is a typed event with identity, actor/controller, subject, before/after zone and characteristics as needed, cause, batch and event-instance IDs. Pipeline: propose → apply applicable replacements (with explicit ordering choice and per-event applied set) → commit mutation atomically → record resulting event and collect trigger matches → finish resolving current instruction/ability → at priority boundary perform SBAs until stable and place waiting triggers APNAP with ordering choices. Distinguish replacement from trigger; prevention is not an event that occurred. Distinguish land play action from land entry; a fetch creates entry but not a play. Do not flush triggers mid-resolution in a way that grants priority. Use last known information when source leaves, zone generations for target identity. Batch simultaneous changes and preserve relevant pre-state for death triggers. Preserve command-zone semantics and allow choice where required.

Use one mutation gateway, with explicit semantic event generation for all migrated paths. Retain diagnostic/UI log as derived output rather than the rules source of truth. Start with a readable scan of subscriptions; index by event kind when semantics established. Layers and replacement effects query current computed characteristics; avoid stale caches across mutation and restore. Track extra land permissions against plays spent, not reset on permanent entry. Treat mana abilities specially (immediate, no stack where rules require); validate costs and payment plan before mutation. Never silently auto-select discard, modes or color for human.

## 6. Determinism and correctness

State-owned versioned seeded RNG; all random draws/shuffles use it. No thread_rng in V2 semantic path. Avoid hash-map iteration order determining behavior; canonical sort of legal options, events and serialization; stable IDs. Snapshot plus same commands and choices must give same canonical state hash and visible trace on native and WASM, including after a suspended decision. Snapshot stores state that affects future behavior; derived caches/logs are reconstructible. Hash excludes observer-only fields but includes RNG, hidden zones, pending execution and rules/content fingerprint. Benchmark before optimizing state cloning, indexing or bytecode. No unsupported action can mutate state. Bound pathological loops with explicit diagnostic, not silent success.

## 7. Compiler and coverage (R3–R5)

Pin card corpus snapshot and official rules edition; record fetch date, source/rights, hashes and card/face identifiers. Separate MTG assets/data from owned engine. Parse reminder text, keywords, ability clauses, costs, trigger/event predicates, references and selectors, then typecheck/lower. Reuse audited parts of existing parser where sound. Every semantic clause either maps to IR or gets a diagnostic with source span, mechanic capability and reason. Do not treat an unknown clause as empty effect. Template grammar first, compositional parser second, optional development-only LLM translation behind validation for unmatched cases. Cache by normalized text, schema/rules/compiler version. Human review and independent behavior tests required for new primitives; no model in runtime.

Coverage ledger per card face and ruleset profile: expressible (validated IR can represent all clauses); compiled (automated complete translation); behavior-tested (defined scenario suite passed); unsupported/ambiguous. Track counts for all corpus and unique cards, deck coverage for five presets, missing capability frequency, and test failures. Card-level tested means declared scenarios passed, not all possible interactions proven. Rank gaps by affected cards/decks, not anecdotal discoveries. Report denominator and corpus version. Do not claim arbitrary deck legality or 90% until measured. Unknown/unsupported cards cannot start strict V2 games; legacy remains separately labeled.

## 8. Acceptance gates and tests

| Gate | Required evidence |
|---|---|
| R0 | This spec, module inventory, baseline and provenance policy, scope and acceptance criteria. Review before code. |
| R1 | Typed serializable IR and decision/resume runtime; tests for mode/discard/color choice, bad/stale input atomicity, snapshot mid-choice, independent branches, undo and native/WASM parity; existing CI stays green; opt-in only. |
| R2 | Unified land-entry/play event, scoped triggers, priority/SBA and APNAP, extra land allowance, replacement/continuous effect adapters; no double trigger or hidden default. Test fetch, opponent land, simultaneous triggers and source leaving. |
| R3 | Offline reproducible compiler, keyword expansion, typed diagnostics, pinned corpus and coverage report; unsupported clauses rejected; benchmark/measure before scaling. |
| R4 | Complete Flubs preset ledger, end-to-end deterministic gameplay and negative scenarios (below); remaining unsupported mechanics explicitly block strict mode. |
| R5 | Incremental catalog batches ranked by capability; measure coverage, compile cost and regressions each batch. |

Initial scenario matrix:
- Exploration: play land, cast/resolve, immediately gain second play; remove/reenter doesn't refund used plays.
- Flubs: draw if hand empty at resolution; choose discard otherwise; cast vs resolve and play vs entry distinction. Opponent events do not trigger yours.
- Provisioner: choose Food or Treasure on resolution; correct noncreature tokens, Treasure immediate colored sacrifice, Food cost/effect; decline not allowed. Fetchland entry triggers Provisioner but not Flubs's play trigger.
- Lotus Cobra: any color selected, mana generated at proper resolution; simultaneous ordering changes outcome; no hidden default.
- Auto-pay: exact costs/tax, constrained/flexible sources, no double use, no mutation on impossible payment.
- Mid-resolution save/restore and undo: pending mode/target/discard choices, RNG and events identical across native/WASM; malformed/stale decisions rejected.
- Regression: existing tests, focused new tests, web build + Playwright, physical phone smoke before private deployment. Run focused tests before broad suite where possible. Never weaken existing assertions without documented correctness reason. Record exact commit and test receipt.

## 9. Licensing and provenance policy

Independent implementation; study architectural ideas, not copy/translate third-party implementation expression. No imported simulator source, scripts, test suites, generated card definitions or binaries absent explicit compatible-license approval. Keep original designs and test provenance recorded. Use official rules as behavioral reference, cite rule numbers and edition, don't redistribute unnecessary text. Maintain dependency license inventory (including transitive dependencies) and distinguish code, card data, and art. Scryfall API/data use and Wizards rights are separate from engine ownership. Public repository has no detected license; not a declaration of exclusive rights or open-source grant. No permanent license decision or distribution authorization here. Seek qualified review before commercialization; if clean-room evidentiary process is needed, agree on stronger separation and records first.

## 10. Execution and budget

R0 5–10 planning credits; R1 15–30; R2 20–40; R3 20–40; R4 10–20; R5 reassess. Not measured usage or authorization to spend all. Prefer standard-speed low-cost agents with bounded file scopes if available; reuse CI, avoid speculative work and repeated full-context exploration. Each gate reports branch, SHA, net diff, evidence, blockers, budget actual/estimate, next action. R1 starts only after R0 gate review. Keep production M3 and mainline untouched until explicitly approved integration.
