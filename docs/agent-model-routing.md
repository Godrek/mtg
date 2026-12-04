# Agent model routing and reasoning policy

Approved project preference: use the least expensive suitable model and reasoning effort, with standard speed. Apply to the primary implementation session and to every delegated subagent. This is routing guidance, not a claim that every client exposes these settings or that usage is measurable.

## Defaults

| Task | Preferred model family | Reasoning effort |
|---|---|---|
| New architecture, IR schema, execution/decision contracts | Astra | High |
| Bounded core engine implementation (R1/R2) | Astra | Medium |
| Subtle rules interactions, cross-module semantics, difficult debugging | Astra | High |
| Routine mechanic primitives against an established contract | Sol | Medium |
| Oracle compiler templates and keyword expansion | Sol | Medium |
| Routine regression tests, localized fixes, documentation | Sol | Low–Medium |
| Independent review of difficult architectural or correctness changes | Astra | High; Extra High only if justified |

Use the corresponding current model names exposed by the execution environment. The names above express preferences, not hard-coded model IDs. Standard speed for all tasks; do not select premium/fast speed or maximum effort by default.

## Delegation

The lead agent owns architecture, interfaces, integration, and final validation. Before spawning a subagent, classify its task using the table, choose the least expensive suitable settings if the tool supports them, and specify bounded scope, inputs, acceptance criteria, and permitted writes. Include a reference to this file in the handoff; tell the agent to read it. Prefer read-only exploration/review or independent disjoint work when useful. Do not delegate merely to increase parallelism; avoid overlapping writes, duplicated research, redundant reviews, and running the same full suite in each worker. Subagents inherit the same budget and escalation rules; no recursive delegation without a concrete benefit and lead approval. A single independent read-only reviewer can review the final candidate when warranted; no mandatory external review infrastructure.

If a client cannot set the subagent model/effort, use the available default or a suitable supported equivalent and report that limitation. Do not claim a setting was applied unless the tool or session actually confirms it. Do not invent model IDs, assume model-switching capabilities, or claim credits saved. If only the user can change settings, recommend the choice rather than pretending to change it.

## Escalation and stopping rules

- Start with the table default. Increase reasoning or move from Sol to Astra only for a specific unresolved ambiguity, correctness risk, or failed focused test that needs deeper analysis. Avoid repeated identical attempts.
- Reserve Extra High for hard, bounded decisions or reviews where High has proven insufficient and the expected value justifies the additional effort. Do not use maximum effort or premium speed routinely. Return to the cheaper default once the blocker is resolved.
- Separate architecture decisions from mechanical implementation. Supply explicit contracts and small tasks to cheaper agents rather than asking them to independently re-design the engine.
- Use focused local tests during iteration, then the repository's required validation gate before committing code. Do not weaken existing test requirements or trigger remote CI merely to compensate for missing local tools without approval. Report inability to run required gates.
- Remain within the authorized milestone and planning budget. Prior estimates are not actual metered usage. Stop at milestone boundaries or when an escalation would exceed the authorized scope/budget; record the blocker and evidence.

## Handoff / receipt

For each meaningful work package, record task classification, requested model/effort/speed, actual settings when observable, any escalation reason or unsupported settings, files/branch/commit, tests and results, and remaining blockers. Distinguish planning estimates from measured usage; mark unavailable measurements unknown. Read the current Rules Engine V2 architecture and master plan before beginning a new milestone.

This policy does not override user directions, execution-environment limitations, or repository test and licensing requirements.
