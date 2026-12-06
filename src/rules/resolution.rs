use super::decision::{Answer, Error, Program};
use crate::card::{CardType, ObjectId, TriggerCondition, ZoneType};
use crate::game::{GameState, PlayerIndex, StackEntry, StackSource, Target};

fn stack_effect(state: &GameState, entry: &StackEntry) -> Option<crate::card::Effect> {
    if let Some(effect) = state.stack_effects.get(&entry.id) {
        return Some(effect.clone());
    }
    let (object, index) = match entry.source {
        StackSource::TargetedActivation { .. } => return None,
        StackSource::Spell(id) => (id, 0),
        StackSource::ActivatedAbility {
            source_id,
            ability_index,
        }
        | StackSource::TriggeredAbility {
            source_id,
            ability_index,
        } => (source_id, ability_index),
    };
    let def = state
        .card_db()
        .get(state.objects.get(&object)?.card_def_id)?;
    match entry.source {
        StackSource::Spell(_)
            if !def.is_creature()
                && !def.card_types.iter().any(|t| {
                    matches!(
                        t,
                        CardType::Artifact | CardType::Enchantment | CardType::Planeswalker
                    )
                }) =>
        {
            def.spell_effect.clone()
        }
        StackSource::Spell(_) | StackSource::TargetedActivation { .. } => None,
        StackSource::ActivatedAbility { .. } => def
            .activated_abilities
            .get(index)
            .map(|a| a.effect.clone())
            .or_else(|| def.loyalty_abilities.get(index).map(|a| a.effect.clone())),
        StackSource::TriggeredAbility { .. } => {
            def.triggered_abilities.get(index).map(|a| a.effect.clone())
        }
    }
}

fn program_for(state: &GameState, entry: &StackEntry) -> Option<Program> {
    lower_decision_program(entry.id as u32, &stack_effect(state, entry)?).ok()
}

pub fn valid_decision_boundary(state: &GameState) -> bool {
    let Some(exec) = &state.rules_v2 else {
        return !state.resolving_v2 && state.resolving_entry.is_none();
    };
    if exec.revision() == u32::MAX {
        return false;
    }
    if !exec.is_pending() {
        return !state.resolving_v2 && state.resolving_entry.is_none();
    }
    let Some(entry) = &state.resolving_entry else {
        return false;
    };
    state.resolving_v2
        && entry.controller < state.players.len()
        && entry.controller == exec.chooser()
        && exec
            .view(state, entry.controller)
            .is_some_and(|request| !request.options.is_empty())
        && program_for(state, entry).is_some_and(|p| exec.matches_program(&p))
}

pub fn respond_decision(
    state: &mut GameState,
    revision: u32,
    actor: PlayerIndex,
    answer: Answer,
) -> Result<(), Error> {
    let Some(mut exec) = state.rules_v2.replace(Default::default()) else {
        state.rules_v2 = None;
        return Err(Error::NoDecision);
    };
    state.rules_v2.as_mut().unwrap().strict = exec.strict;
    let result = exec.respond(state, revision, actor, answer);
    exec.rejected_move = state.rules_v2.as_ref().and_then(|e| e.rejected_move);
    let pending = exec.is_pending();
    state.rules_v2 = Some(exec);
    result?;
    if !pending {
        finish_program(state);
    }
    Ok(())
}

fn finish_program(state: &mut GameState) {
    let entry = state.resolving_entry.take().expect("running stack program");
    state.stack_effects.remove(&entry.id);
    if let StackSource::Spell(id) = entry.source {
        finish_spell(state, id);
    }
    finish_resolution(state);
}

fn finish_resolution(state: &mut GameState) {
    state.resolving_v2 = false;
    state.priority_player = state.active_player;
    if state.pending_tutor.is_none() {
        super::sba::check_state_based_actions(state);
    }
    state.reconcile_land_plays(state.active_player);
}

/// Resolve the top entry on the stack.
pub(super) fn resolve_top_of_stack(state: &mut GameState) {
    let entry = match state.stack.pop() {
        Some(e) => e,
        None => return,
    };

    if let StackSource::TargetedActivation { source, target, operation } = entry.source {
        operation.resolve(state, entry.controller, source, target);
        finish_resolution(state);
        return;
    }
    if let Some(execution) = &state.rules_v2 {
        let strict = execution.strict;
        state.resolving_v2 = true;
        if let Some(program) = program_for(state, &entry) {
            let mut exec = state.rules_v2.replace(Default::default()).unwrap();
            state.rules_v2.as_mut().unwrap().strict = strict;
            let controller = entry.controller;
            state.resolving_entry = Some(entry);
            if let Err(error) = exec.start(state, exec.revision(), controller, program) {
                if strict {
                    exec.rejected_stack_entry =
                        state.resolving_entry.as_ref().map(|entry| entry.id);
                    state.rules_v2 = Some(exec);
                    return;
                }
                panic!("invalid stack program: {error:?}");
            }
            exec.rejected_move = state.rules_v2.as_ref().and_then(|e| e.rejected_move);
            let pending = exec.is_pending();
            state.rules_v2 = Some(exec);
            if !pending {
                finish_program(state);
            }
            return;
        }
        if strict {
            // A permanent spell enters through the shared battlefield operation.
            // Every other stack entry must have run an interpreter program above.
            if let StackSource::Spell(id) = entry.source {
                let supported = state.objects.get(&id)
                    .and_then(|object| state.card_db().get(object.card_def_id))
                    .is_some_and(|def| is_permanent_spell(def) && def.spell_effect.is_none())
                    && !state.stack_effects.contains_key(&entry.id);
                if supported {
                    let controller = entry.controller;
                    let source = super::movement::ZoneRef {
                        id,
                        generation: state.objects[&id].zone_change_count,
                        zone: ZoneType::Stack,
                    };
                    // The popped entry still identifies the resolving spell until it moves.
                    state.resolving_entry = Some(entry);
                    let destination = super::movement::Destination::Battlefield { controller, tapped: false };
                    let result = super::movement::transition(state, controller, source, destination);
                    state.resolving_entry = None;
                    if let Err(reason) = result {
                        state.rules_v2.as_mut().unwrap().rejected_move = Some(reason);
                        return;
                    }
                    finish_resolution(state);
                    return;
                }
            }
            state.rules_v2.as_mut().unwrap().rejected_stack_entry = Some(entry.id);
            return;
        }
    }
    if let Some(effect) = state.stack_effects.remove(&entry.id) {
        let source = match entry.source {
            StackSource::ActivatedAbility { source_id, .. }
            | StackSource::TriggeredAbility { source_id, .. } => source_id,
            StackSource::TargetedActivation { .. } => unreachable!(),
            StackSource::Spell(id) => id,
        };
        super::effects::resolve_effect(
            state,
            &effect,
            entry.controller,
            &entry.targets,
            Some(source),
        );
    } else {
        match entry.source {
            StackSource::TargetedActivation { .. } => unreachable!(),
            StackSource::Spell(obj_id) => {
                resolve_spell(state, obj_id, &entry.targets, entry.controller);
            }
            StackSource::ActivatedAbility {
                source_id,
                ability_index,
            } => {
                resolve_activated_ability(state, source_id, ability_index, &entry.targets);
            }
            StackSource::TriggeredAbility {
                source_id,
                ability_index,
            } => {
                resolve_triggered_ability(state, source_id, ability_index, &entry.targets);
            }
        }
    }
    if state.rules_v2.is_some() {
        finish_resolution(state);
        return;
    }
    // Check state-based actions after resolution
    super::sba::check_state_based_actions(state);
    state.reconcile_land_plays(state.active_player);
}

/// Resolve a spell.
fn resolve_spell(
    state: &mut GameState,
    obj_id: ObjectId,
    targets: &[Target],
    controller: PlayerIndex,
) {
    // Clone the card definition to avoid borrow conflict
    let def = {
        let db = state.card_db();
        let inst = &state.objects[&obj_id];
        db.get(inst.card_def_id).unwrap().clone()
    };

    if is_permanent_spell(&def) {
        enter_permanent(state, obj_id, targets, controller, &def);
    } else {
        if let Some(ref effect) = def.spell_effect {
            super::effects::resolve_effect(state, effect, controller, targets, Some(obj_id));
        }
        finish_spell(state, obj_id);
    }
}

fn is_permanent_spell(def: &crate::card::CardDef) -> bool {
    def.is_creature()
        || def.is_artifact()
        || def.is_enchantment()
        || def.card_types.contains(&CardType::Planeswalker)
}

fn enter_permanent(
    state: &mut GameState,
    obj_id: ObjectId,
    targets: &[Target],
    controller: PlayerIndex,
    def: &crate::card::CardDef,
) {
    state.move_object(obj_id, ZoneType::Stack, ZoneType::Battlefield);
    if let Some(inst) = state.objects.get_mut(&obj_id) {
        inst.controller = controller;
    }

    // Planeswalker: enter with starting loyalty counters
    if def.card_types.contains(&CardType::Planeswalker) {
        if let Some(loyalty) = def.starting_loyalty {
            if let Some(inst) = state.objects.get_mut(&obj_id) {
                inst.loyalty_counters = loyalty;
            }
        }
    }

    // Aura attachment: when an aura spell resolves, attach it to its target
    if def.is_aura() {
        if let Some(Target::Object(target_id)) = targets.first() {
            state.attach(obj_id, *target_id);
        }
    }

    // Apply ETB replacement effects (CR 614): enters tapped, enters with counters, etc.
    state.apply_etb_replacements(obj_id);

    // Refresh continuous effects when a permanent enters the battlefield.
    state.refresh_continuous_effects();

    // Queue ETB triggered abilities
    let _ =
        super::triggers::fire_triggers(state, TriggerCondition::EntersBattlefield, Some(obj_id));
    // Fire "whenever a creature enters" watcher triggers on other permanents
    if def.is_creature() {
        super::triggers::check_triggers(state, TriggerCondition::ACreatureEnters, None);
        let _ = super::triggers::flush_triggers(state);
    }
}

fn finish_spell(state: &mut GameState, id: ObjectId) {
    let def = state.card_db().get(state.objects[&id].card_def_id).unwrap();
    let destination = if state.is_commander(id) {
        ZoneType::Command
    } else if def.flashback_cost.is_some() || def.escape_exile_count.is_some() {
        ZoneType::Exile
    } else {
        ZoneType::Graveyard
    };
    state.move_object(id, ZoneType::Stack, destination);
}

/// Resolve an activated ability.
fn resolve_activated_ability(
    state: &mut GameState,
    source_id: ObjectId,
    ability_index: usize,
    targets: &[Target],
) {
    let (effect, controller) = {
        let db = state.card_db();
        let inst = &state.objects[&source_id];
        let def = db.get(inst.card_def_id).unwrap();
        // Check activated abilities first, then loyalty abilities
        let effect = def
            .activated_abilities
            .get(ability_index)
            .map(|a| a.effect.clone())
            .or_else(|| {
                def.loyalty_abilities
                    .get(ability_index)
                    .map(|a| a.effect.clone())
            });
        (effect, inst.controller)
    };

    if let Some(effect) = effect {
        super::effects::resolve_effect(state, &effect, controller, targets, Some(source_id));
    }
}

/// Resolve a triggered ability.
fn resolve_triggered_ability(
    state: &mut GameState,
    source_id: ObjectId,
    ability_index: usize,
    targets: &[Target],
) {
    let info = {
        let db = state.card_db();
        state.objects.get(&source_id).and_then(|inst| {
            let def = db.get(inst.card_def_id)?;
            let effect = def
                .triggered_abilities
                .get(ability_index)
                .map(|a| a.effect.clone())?;
            Some((effect, inst.controller))
        })
    };

    if let Some((effect, controller)) = info {
        super::effects::resolve_effect(state, &effect, controller, targets, Some(source_id));
    }
}

/// Lower the supported resolution effects into the opt-in decision interpreter.
pub fn lower_decision_program(
    id: u32,
    effect: &crate::card::Effect,
) -> Result<super::decision::Program, super::decision::Error> {
    use super::decision::{
        Artifact, CardOperation, ColorOperation, Error, Instruction, Mode, Program,
    };
    use crate::card::{
        effects::{Condition, PredefinedToken},
        Effect, TargetSpec,
    };
    fn describe(body: &[Instruction]) -> String {
        body.iter()
            .map(|instruction| match instruction {
                Instruction::Sequence(body) => describe(body),
                Instruction::ChooseMode(modes) => format!(
                    "Choose one ({})",
                    modes
                        .iter()
                        .map(|m| describe(&m.body))
                        .collect::<Vec<_>>()
                        .join(" or ")
                ),
                Instruction::IfHandEmpty { empty, otherwise } => {
                    let then = describe(empty);
                    if otherwise.is_empty() {
                        format!("If your hand is empty, {then}")
                    } else {
                        format!(
                            "If your hand is empty, {then}. Otherwise, {}",
                            describe(otherwise)
                        )
                    }
                }
                Instruction::Create(artifact) => format!("Create a {artifact:?} token"),
                Instruction::Draw => "Draw a card".into(),
                Instruction::DrawCards(count) => format!("Draw {count} cards"),
                Instruction::GrantLandPlay => "You may play an additional land this turn".into(),
                Instruction::GainLife(amount) => format!("Gain {amount} life"),
                Instruction::ChooseHandCard {
                    then: CardOperation::Discard,
                } => "Discard a card".into(),
                Instruction::ChooseColor {
                    then: ColorOperation::AddMana { amount: 1 },
                } => "Add one mana of any color".into(),
                Instruction::ChooseColor {
                    then: ColorOperation::AddMana { amount },
                } => {
                    format!("Add {amount} mana of any color")
                }
            })
            .collect::<Vec<_>>()
            .join(", then ")
    }

    fn lower(effect: &Effect, depth: usize, left: &mut usize) -> Result<Instruction, Error> {
        if depth > 16 || *left == 0 {
            return Err(Error::InvalidProgram);
        }
        *left -= 1;
        Ok(match effect {
            Effect::Multiple(effects) => Instruction::Sequence(
                effects
                    .iter()
                    .map(|e| lower(e, depth + 1, left))
                    .collect::<Result<_, _>>()?,
            ),
            Effect::Modal {
                choices,
                choose_count: 1,
            } if (1..=32).contains(&choices.len()) => {
                let mut modes = Vec::new();
                for effect in choices {
                    let op = lower(effect, depth + 1, left)?;
                    let label = match &op {
                        Instruction::Create(a) => format!("{a:?}"),
                        _ => describe(std::slice::from_ref(&op)),
                    };
                    modes.push(Mode {
                        label,
                        body: vec![op],
                    });
                }
                Instruction::ChooseMode(modes)
            }
            Effect::Conditional {
                condition: Condition::HandIsEmpty,
                if_true,
                if_false,
            } => Instruction::IfHandEmpty {
                empty: vec![lower(if_true, depth + 1, left)?],
                otherwise: if_false
                    .as_ref()
                    .map(|e| lower(e, depth + 1, left))
                    .transpose()?
                    .into_iter()
                    .collect(),
            },
            Effect::GainLife { amount: 3 } => Instruction::GainLife(3),
            Effect::DrawCards { count: 1 } => Instruction::Draw,
            Effect::DrawCards { count } => Instruction::DrawCards(*count),
            Effect::ExtraLandDrop => Instruction::GrantLandPlay,
            Effect::DiscardCards {
                count: 1,
                target: TargetSpec::Controller,
            } => Instruction::ChooseHandCard {
                then: CardOperation::Discard,
            },
            Effect::CreatePredefinedToken {
                token_type: PredefinedToken::Food,
                count: 1,
            } => Instruction::Create(Artifact::Food),
            Effect::CreatePredefinedToken {
                token_type: PredefinedToken::Treasure,
                count: 1,
            } => Instruction::Create(Artifact::Treasure),
            Effect::AddManaOfAnyColor { amount: 1 } => Instruction::ChooseColor {
                then: ColorOperation::AddMana { amount: 1 },
            },
            _ => return Err(Error::InvalidProgram),
        })
    }
    let mut remaining = 256;
    Ok(Program {
        id,
        body: vec![lower(effect, 0, &mut remaining)?],
    })
}
