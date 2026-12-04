use crate::card::{CardType, ObjectId, TriggerCondition, ZoneType};
use crate::game::{GameState, PlayerIndex, StackSource, Target};

/// Resolve the top entry on the stack.
pub(super) fn resolve_top_of_stack(state: &mut GameState) {
    let entry = match state.stack.pop() {
        Some(e) => e,
        None => return,
    };

    match entry.source {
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

    if def.is_creature() || def.card_types.contains(&CardType::Artifact)
        || def.card_types.contains(&CardType::Enchantment)
        || def.card_types.contains(&CardType::Planeswalker)
    {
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
                // Set attachment relationship
                if let Some(aura_inst) = state.objects.get_mut(&obj_id) {
                    aura_inst.attached_to = Some(*target_id);
                }
                if let Some(target_inst) = state.objects.get_mut(target_id) {
                    if !target_inst.attachments.contains(&obj_id) {
                        target_inst.attachments.push(obj_id);
                    }
                }
            }
        }

        // Apply ETB replacement effects (CR 614): enters tapped, enters with counters, etc.
        state.apply_etb_replacements(obj_id);

        // Refresh continuous effects when a permanent enters the battlefield.
        state.refresh_continuous_effects();

        // Queue ETB triggered abilities
        let _ = super::triggers::fire_triggers(state, TriggerCondition::EntersBattlefield, Some(obj_id));
        // Fire "whenever a creature enters" watcher triggers on other permanents
        if def.is_creature() {
            super::triggers::check_triggers(state, TriggerCondition::ACreatureEnters, None);
            let _ = super::triggers::flush_triggers(state);
        }
    } else {
        if let Some(ref effect) = def.spell_effect {
            super::effects::resolve_effect(state, effect, controller, targets, Some(obj_id));
        }
        // Commander redirect: non-permanent commander spells go to command zone
        if state.is_commander(obj_id) {
            state.move_object(obj_id, ZoneType::Stack, ZoneType::Command);
        } else if def.flashback_cost.is_some() || def.escape_exile_count.is_some() {
            // Flashback/Escape: exile after resolution instead of graveyard
            state.move_object(obj_id, ZoneType::Stack, ZoneType::Exile);
        } else {
            state.move_object(obj_id, ZoneType::Stack, ZoneType::Graveyard);
        }
    }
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
        let effect = def.activated_abilities.get(ability_index)
            .map(|a| a.effect.clone())
            .or_else(|| def.loyalty_abilities.get(ability_index).map(|a| a.effect.clone()));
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
            let effect = def.triggered_abilities.get(ability_index).map(|a| a.effect.clone())?;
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
    fn lower(effect: &Effect, depth: usize, left: &mut usize) -> Result<Instruction, Error> {
        if depth > 16 || *left == 0 {
            return Err(Error::InvalidProgram);
        }
        *left -= 1;
        Ok(match effect {
            Effect::Modal {
                choices,
                choose_count: 1,
            } if (1..=32).contains(&choices.len()) => {
                let mut modes = Vec::new();
                for (i, effect) in choices.iter().enumerate() {
                    let op = lower(effect, depth + 1, left)?;
                    let label = match &op {
                        Instruction::Create(a) => format!("{a:?}"),
                        _ => format!("Mode {}", i + 1),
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
            Effect::DrawCards { count: 1 } => Instruction::Draw,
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
