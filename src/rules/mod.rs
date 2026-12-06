pub mod decision;
mod combat;
mod effects;
mod mana;
mod phases;
mod resolution;
pub use resolution::{lower_decision_program, respond_decision, valid_decision_boundary};
mod sba;
mod setup;
mod tokens;
pub mod targeting;
pub mod movement;
use targeting::TargetedOperation;
mod triggers;

use rand::Rng;

use crate::action::Action;
use crate::card::{CardType, KeywordAbility, ManaAbility, ObjectId, SacrificeCost, TriggerCondition, ZoneType};
use crate::events::{GameEvent, RulesEvent, RulesEventKind, Zone};
use crate::game::{GameState, Phase, PlayerIndex, StackEntry, StackSource};
use crate::mana::Color;

// Public API re-exports
pub use mana::{total_cost_reduction, apply_cost_reduction, auto_tap_lands, spell_cost_reduction, total_cost_increase, can_auto_pay, spell_payment_cost, action_payment_cost};
pub use sba::check_state_based_actions;
pub use triggers::fire_triggers;
pub use setup::{setup_game, setup_game_seeded, setup_commander_game, setup_commander_game_seeded, setup_commander_game_with_partners, set_tutor_targets, reshuffle_opening_hand, validate_commander_deck, validate_commander_deck_with_partner};
pub(crate) use tokens::create_token_from_combo;
pub use tokens::predefined_artifact_definition;

/// Apply an action to the game state, advancing it.
pub fn apply_action(state: &mut GameState, action: &Action) {
    if state.rules_v2.is_some() && !crate::action::legal_actions(state).contains(action) {
        return;
    }
    // Legacy snapshots must establish a baseline before any battlefield change.
    if state.players[state.active_player].land_plays_static_bonus.is_none() {
        state.reconcile_land_plays(state.active_player);
    }
    match action {
        Action::PassPriority => {
            // If there's a pending tutor, passing means "fail to find" —
            // clear it and return without advancing priority normally.
            if let Some(pending) = state.pending_tutor.take() {
                if state.rules_v2.is_some() && !pending.subtype_filter.is_empty() {
                    shuffle_library(state, pending.controller);
                }
                if state.rules_v2.is_some() {
                    sba::check_state_based_actions(state);
                }
                return;
            }

            if state.phase == Phase::Cleanup && !state.rules_cleanup_priority
                && state.players[state.active_player].hand.len() > 7
            {
                debug_assert!(
                    false,
                    "PassPriority during cleanup discard is illegal; choose a Discard action."
                );
                return;
            }
            state.consecutive_passes += 1;
            phases::handle_priority_pass(state);
        }

        Action::Discard { object_id } => {
            if state.phase != Phase::Cleanup {
                return;
            }
            if state.priority_player != state.active_player {
                return;
            }
            let player = state.active_player;
            if !state.players[player].hand.contains(object_id) {
                return;
            }
            if state.players[player].hand.len() <= 7 {
                return;
            }

            state.consecutive_passes = 0;
            state.priority_player = player;
            discard_chosen(state, player, *object_id);
            let finished_discarding = state.players[player].hand.len() <= 7;
            if state.rules_v2.is_none() {
                let _ = triggers::flush_triggers(state);
            }
            if finished_discarding {
                phases::finalize_cleanup(state);
            }
        }

        Action::PlayLand { object_id } | Action::PlayLandFromGraveyard { object_id } => {
            let id = *object_id;
            let player = state.priority_player;
            let from = if matches!(action, Action::PlayLandFromGraveyard { .. }) {
                ZoneType::Graveyard
            } else {
                ZoneType::Hand
            };
            if player != state.active_player || !state.phase.is_main_phase()
                || !state.stack.is_empty() || !state.spend_land_play(player) {
                return;
            }
            if state.rules_v2.is_some() {
                enter_land(state, player, id, from, true);
            } else {
                state.move_object(id, from, ZoneType::Battlefield);
                if let Some(inst) = state.objects.get_mut(&id) {
                    inst.tapped = false;
                    inst.summoning_sick = false;
                }
                state.refresh_continuous_effects();
                let _ = triggers::fire_triggers(state, TriggerCondition::EntersBattlefield, Some(id));
                triggers::check_triggers(state, TriggerCondition::ALandYouControlEnters, None);
                triggers::check_triggers(state, TriggerCondition::YouPlayALand, None);
            }
            let _ = triggers::flush_triggers(state);
            state.consecutive_passes = 0;
        }

        Action::CastSpell { object_id, targets } => {
            let obj_id = *object_id;
            let player = state.priority_player;
            let db = state.card_db();
            let inst = &state.objects[&obj_id];
            let def = db.get(inst.card_def_id).unwrap().clone();
            let is_creature = def.is_creature();

            if let Some(cost) = mana::spell_payment_cost(state, player, obj_id, false) {
                if !mana::pay_with_auto_tap(state, player, &cost, None) {return;}
            }

            // Move to stack
            commit_cast(state, player, obj_id, ZoneType::Hand, targets, is_creature);
            state.consecutive_passes = 0;
        }

        Action::ActivateManaAbility {
            object_id,
            ability_index,
        } => {
            let obj_id = *object_id;
            let idx = *ability_index;
            let player = state.priority_player;

            // Only controlled, untapped sources with legal tap timing can produce mana.
            if !state.battlefield.contains(&obj_id) { return; }
            let Some(inst) = state.objects.get(&obj_id) else { return; };
            if state.permanent_controller(obj_id) != player || inst.tapped { return; }
            if inst.summoning_sick && state.is_creature(obj_id)
                && !state.has_keyword(obj_id, KeywordAbility::Haste) { return; }

            // Read mana ability and source properties in one borrow scope
            let (ma, source_is_nonland, source_is_swamp) = {
                let db = state.card_db();
                let inst = &state.objects[&obj_id];
                let Some(def) = db.get(inst.card_def_id) else { return; };
                (
                    state.effective_mana_abilities(obj_id).into_iter().find(|(i, _)| *i == idx).map(|(_, ability)| ability),
                    !def.card_types.contains(&CardType::Land),
                    state.has_subtype(obj_id, "Swamp"),
                )
            };

            if let Some(ma) = ma {
                if let ManaAbility::TapForCommanderColor(choice) = ma {
                    if !state.commander_mana_choice(player, choice) { return; }
                }
                tap_mana_source(state, player, obj_id);
                if matches!(ma, ManaAbility::TapSacrificeForColor(_)) {
                    state.move_object(obj_id, ZoneType::Battlefield, ZoneType::Graveyard);
                    state.refresh_continuous_effects();
                    state.consecutive_passes = 0;
                }
                match &ma {
                    ManaAbility::TapForCommanderColor(None) => {}
                    ManaAbility::TapForCommanderColor(Some(color)) | ManaAbility::TapForColor(color) | ManaAbility::TapSacrificeForColor(color) => {
                        state.players[player].mana_pool.add_color(*color, 1);
                    }
                    ManaAbility::TapForColorless => {
                        state.players[player].mana_pool.colorless += 1;
                    }
                    ManaAbility::TapForAny => {
                        state.players[player].mana_pool.colorless += 1;
                    }
                    ManaAbility::TapForLegendaryColors => {
                        // Mox Amber: add one mana of any color among
                        // legendary creatures/planeswalkers you control.
                        let leg_colors = mana::legendary_colors(state, player);
                        if let Some(&c) = leg_colors.first() {
                            state.players[player].mana_pool.add_color(c, 1);
                        }
                        // If no legendary creature/planeswalker, produces nothing
                    }
                    ManaAbility::TapForChoice(colors) => {
                        if let Some(&color) = colors.first() {
                            state.players[player].mana_pool.add_color(color, 1);
                        }
                    }
                    ManaAbility::TapForColorlessAmount(n) => {
                        state.players[player].mana_pool.colorless += n;
                    }
                }

                // Check for ManaFromNonlandBonus (e.g., Kinnan, Bonder Prodigy)
                if source_is_nonland {
                    let bonus = triggers::mana_from_nonland_bonus_count(state, player);
                    if bonus > 0 {
                        state.players[player].mana_pool.colorless += bonus;
                    }
                }

                // Check for ManaFromSwampBonus (e.g., Nirkana Revenant, Crypt Ghast)
                if source_is_swamp {
                    let bonus = triggers::mana_from_swamp_bonus_count(state, player);
                    if bonus > 0 {
                        state.players[player].mana_pool.add_color(Color::Black, bonus);
                    }
                }
            }
        }

        Action::ActivateAbility {
            object_id,
            ability_index,
            targets,
        } => {
            let obj_id = *object_id;
            let idx = *ability_index;
            let player = state.priority_player;

            // Clone ability info to avoid borrow conflict
            let ability = {
                if !state.battlefield.contains(&obj_id) { return; }
                let Some(inst) = state.objects.get(&obj_id) else { return; };
                if state.permanent_controller(obj_id) != player { return; }
                let db = state.card_db();
                let Some(def) = db.get(inst.card_def_id) else { return; };
                def.activated_abilities.get(idx).cloned()
            };

            if let Some(ability) = ability {
                let inst = &state.objects[&obj_id];
                if ability.requires_tap && (inst.tapped || (inst.summoning_sick
                    && state.is_creature(obj_id) && !state.has_keyword(obj_id, KeywordAbility::Haste))) {
                    return;
                }
                let source_is_token = inst.is_token;
                let targeted = if let Some(op) = TargetedOperation::for_activation(state, &ability.effect) {
                    let Some((source, target)) = op.select(state, player, obj_id, targets) else { return };
                    Some((op, source, target))
                } else { None };

                // Pay mana cost
                let excluded=if ability.requires_tap {Some(obj_id)} else {None};
                if !mana::pay_with_auto_tap(state, player, &ability.cost, excluded) {
                    return;
                }

                // Pay life cost (e.g., fetch lands pay 1 life)
                if ability.life_cost > 0 {
                    state.players[player].life -= ability.life_cost as i32;
                }

                // Tap if required
                if ability.requires_tap {
                    if let Some(inst) = state.objects.get_mut(&obj_id) {
                        inst.tapped = true;
                    }
                }

                // Pay sacrifice cost
                match &ability.sacrifice_cost {
                    Some(SacrificeCost::SelfSacrifice) => {
                        // Sacrifice the source permanent itself (e.g., fetch lands)
                        state.move_object(obj_id, ZoneType::Battlefield, ZoneType::Graveyard);
                    }
                    Some(SacrificeCost::AnyCreature) | Some(SacrificeCost::CreatureWithSubtype(_)) => {
                        // Sacrifice another creature — for now, this is handled
                        // by the combo discovery engine. Full implementation would
                        // require choosing a sacrifice target from legal_actions.
                    }
                    None => {}
                }

                if let Some((op, source, target)) = targeted {
                    op.place(state, player, source, target);
                    return;
                }
                let stack_id = state.new_stack_id();
                let sacrificed_token = source_is_token && ability.sacrifice_cost == Some(SacrificeCost::SelfSacrifice);
                if state.rules_v2.is_some() || sacrificed_token {
                    state.stack_effects.insert(stack_id, ability.effect);
                }
                if sacrificed_token { state.refresh_continuous_effects(); }
                state.stack.push(StackEntry {
                    id: stack_id,
                    source: StackSource::ActivatedAbility {
                        source_id: obj_id,
                        ability_index: idx,
                    },
                    controller: player,
                    targets: targets.clone(),
                });
            }
            state.consecutive_passes = 0;
        }

        Action::DeclareAttackers { attackers } => {
            state.combat.clear();
            state.combat.attackers = attackers.clone();

            // Collect which attackers need tapping (those without vigilance)
            let to_tap: Vec<ObjectId> = attackers
                .iter()
                .filter(|&&id| !state.has_keyword(id, KeywordAbility::Vigilance))
                .copied()
                .collect();
            for id in to_tap {
                if let Some(inst) = state.objects.get_mut(&id) {
                    inst.tapped = true;
                }
            }

            state.consecutive_passes = 0;
            if attackers.is_empty() {
                // No attackers — skip combat entirely
                state.phase = Phase::EndOfCombat;
                state.priority_player = state.active_player;
            } else {
                // Exalted: if exactly one creature attacks, each permanent with
                // Exalted gives it +1/+1 until EOT.
                if attackers.len() == 1 {
                    triggers::apply_exalted(state, attackers[0]);
                }

                // Annihilator: for each attacker with Annihilator N, the defending
                // player sacrifices N permanents (simplified: random selection).
                triggers::apply_annihilator(state, attackers);

                // Batch-check attack triggers for all attackers before flushing
                for &attacker_id in attackers {
                    triggers::check_triggers(state, TriggerCondition::Attacks, Some(attacker_id));
                }
                let flushed = triggers::flush_triggers(state);

                if flushed {
                    state.phase = Phase::DeclareBlockers;
                    state.priority_player = state.next_player(state.active_player);
                }
            }
        }

        Action::DeclareBlockers { blocks } => {
            state.combat.blockers.clear();
            state.combat.attacker_blockers.clear();

            for &(blocker, attacker) in blocks {
                state.combat.blockers.insert(blocker, attacker);
                state
                    .combat
                    .attacker_blockers
                    .entry(attacker)
                    .or_default()
                    .push(blocker);
            }

            // Advance to combat damage (skip first strike if not applicable)
            state.consecutive_passes = 0;
            state.phase = Phase::FirstStrikeDamage;
            // Execute the first strike damage step entry (which may skip to CombatDamage)
            phases::execute_phase_entry_public(state);
        }

        Action::OrderDamageAssignment {
            attacker,
            assignment,
        } => {
            state
                .combat
                .damage_assignment
                .insert(*attacker, assignment.clone());
            state.consecutive_passes = 0;
        }

        Action::OrderTriggers { ordering } => {
            let player = state.priority_player;

            // Place this player's triggers on the stack in the chosen order.
            for &(source_id, ability_index) in ordering {
                if let Some(pos) = state.pending_triggers.iter().position(|t| {
                    t.controller == player
                        && t.source_id == source_id
                        && t.ability_index == ability_index
                }) {
                    let trigger = state.pending_triggers.remove(pos);
                    triggers::push_trigger_to_stack(state, &trigger);
                }
            }

            // The SBA pass preceding this ordering decision has already finished.
            let _ = triggers::flush_stable_triggers(state);
        }

        Action::CastCommander { object_id, targets } => {
            let obj_id = *object_id;
            let player = state.priority_player;
            let db = state.card_db();
            let inst = &state.objects[&obj_id];
            let def = db.get(inst.card_def_id).unwrap().clone();
            let is_creature = def.is_creature();

            // Determine if this is the partner commander (separate tax tracking)
            let is_partner = state.players[player].partner_commander_object_id == Some(obj_id);

            if let Some(cost) = mana::spell_payment_cost(state, player, obj_id, true) {
                if !mana::pay_with_auto_tap(state, player, &cost, None) {return;}
            }

            // Increment commander tax for next cast (separate tracking per partner)
            if is_partner {
                state.players[player].partner_commander_tax += 1;
            } else {
                state.players[player].commander_tax += 1;
            }

            // Move to stack
            commit_cast(state, player, obj_id, ZoneType::Command, targets, is_creature);
            state.consecutive_passes = 0;
        }

        Action::Equip { equipment_id, target_id } => {
            let actor = state.priority_player;
            if actor != state.active_player || !state.phase.is_main_phase() || !state.stack.is_empty()
                || !state.battlefield.contains(equipment_id) || state.permanent_controller(*equipment_id) != actor { return; }
            let Some(cost) = state.card_db().get(state.objects[equipment_id].card_def_id)
                .and_then(|def| def.equip_cost.clone()) else { return };
            let op = TargetedOperation::AttachEquipment;
            let Some((source, target)) = op.select(state, actor, *equipment_id, &[crate::game::Target::Object(*target_id)]) else { return };
            if mana::pay_with_auto_tap(state, actor, &cost, None) {
                op.place(state, actor, source, target);
            }
        }

        Action::ActivateLoyalty { object_id, ability_index } => {
            let obj_id = *object_id;
            let ab_idx = *ability_index;

            // Read the loyalty ability info
            let (loyalty_cost, _effect, controller) = {
                let db = state.card_db();
                let inst = &state.objects[&obj_id];
                let def = db.get(inst.card_def_id).unwrap();
                let la = &def.loyalty_abilities[ab_idx];
                (la.cost, la.effect.clone(), inst.controller)
            };

            // Adjust loyalty counters
            if loyalty_cost >= 0 {
                // +N: add counters
                if let Some(inst) = state.objects.get_mut(&obj_id) {
                    inst.loyalty_counters += loyalty_cost as u32;
                    inst.loyalty_activated_this_turn = true;
                }
            } else {
                // -N: remove counters
                if let Some(inst) = state.objects.get_mut(&obj_id) {
                    inst.loyalty_counters = inst.loyalty_counters.saturating_sub((-loyalty_cost) as u32);
                    inst.loyalty_activated_this_turn = true;
                }
            }

            // Put the ability on the stack
            let stack_id = state.new_stack_id();
            state.stack.push(crate::game::StackEntry {
                id: stack_id,
                source: crate::game::StackSource::ActivatedAbility {
                    source_id: obj_id,
                    ability_index: ab_idx,
                },
                controller,
                targets: Vec::new(),
            });
            state.consecutive_passes = 0;
        }

        Action::CastFromGraveyard { object_id, targets } => {
            let obj_id = *object_id;
            let player = state.priority_player;
            let (def, is_flashback, escape_exile_count) = {
                let db = state.card_db();
                let inst = &state.objects[&obj_id];
                let def = db.get(inst.card_def_id).unwrap().clone();
                let is_flashback = def.flashback_cost.is_some();
                let escape_count = def.escape_exile_count;
                (def, is_flashback, escape_count)
            };
            let is_creature = def.is_creature();

            // Pay the appropriate cost
            if is_flashback {
                if let Some(ref fb_cost) = def.flashback_cost {
                    let reduction = mana::total_cost_reduction(state, player, is_creature);
                    let reduced_cost = mana::apply_cost_reduction(fb_cost, reduction);
                    if !mana::pay_with_auto_tap(state, player, &reduced_cost, None) {
                        return;
                    }
                }
            } else if let Some(exile_count) = escape_exile_count {
                // Escape: pay regular mana cost + exile N cards from graveyard
                if let Some(ref cost) = def.mana_cost {
                    let reduction = mana::total_cost_reduction(state, player, is_creature);
                    let reduced_cost = mana::apply_cost_reduction(cost, reduction);
                    if !mana::pay_with_auto_tap(state, player, &reduced_cost, None) {
                        return;
                    }
                }
                // Exile N other cards from graveyard as additional cost
                let mut exiled = 0u32;
                let gy: Vec<ObjectId> = state.players[player].graveyard.clone();
                for &gy_id in &gy {
                    if exiled >= exile_count {
                        break;
                    }
                    if gy_id != obj_id {
                        state.move_object(gy_id, ZoneType::Graveyard, ZoneType::Exile);
                        exiled += 1;
                    }
                }
            }

            // Move to stack from graveyard
            commit_cast(state, player, obj_id, ZoneType::Graveyard, targets, is_creature);
            state.consecutive_passes = 0;
        }

        Action::ChooseReplacementOrder { ordering } => {
            let _ = ordering;
            state.consecutive_passes = 0;
        }

        Action::MulliganKeep => {
            let player = state.priority_player;
            state.players[player].mulligan_decided = true;
            setup::advance_mulligan(state);
        }

        Action::MulliganMulligan => {
            let player = state.priority_player;
            debug_assert!(
                state.players[player].mulligan_count < crate::action::MAX_MULLIGANS,
                "MulliganMulligan applied but player {} already at max mulligans ({})",
                player,
                state.players[player].mulligan_count,
            );
            // Shuffle hand back into library
            let hand: Vec<crate::card::ObjectId> = state.players[player].hand.drain(..).collect();
            for obj_id in hand {
                state.players[player].library.push(obj_id);
            }
            shuffle_library(state, player);
            // Draw 7 new cards
            draw_cards(state, player, 7);
            state.players[player].mulligan_count += 1;
            // Stay on the same player for another keep/mulligan decision
        }

        Action::MulliganBottomCard { object_id } => {
            let player = state.priority_player;
            // Move the card from hand to bottom of library
            if let Some(pos) = state.players[player].hand.iter().position(|&id| id == *object_id) {
                state.players[player].hand.remove(pos);
                state.players[player].library.push(*object_id);
            }
            setup::advance_mulligan(state);
        }

        Action::ChooseTutorTarget { card_id } => {
            if let Some(pending) = state.pending_tutor.take() {
                let player = pending.controller;
                let destination = pending.destination;
                // Find the first instance of this card in the library
                if let Some(pos) = state.players[player]
                    .library
                    .iter()
                    .position(|&obj_id| state.objects[&obj_id].card_def_id == *card_id)
                {
                    let obj_id = state.players[player].library[pos];
                    move_search_result(state, player, obj_id, destination);
                    if state.rules_v2.is_some() && !pending.subtype_filter.is_empty() {
                        shuffle_library(state, player);
                    }
                    if state.rules_v2.is_some() {
                        let _ = triggers::flush_triggers(state);
                    }
                }
            }
        }

        Action::Concede => {
            let player = state.priority_player;
            state.players[player].has_lost = true;
            // Check if game ends: only 1 active player left = game over
            let active_count = state.active_player_count();
            if active_count <= 1 {
                state.game_over = true;
                state.winner = (0..state.players.len()).find(|&i| !state.players[i].has_lost);
            }
        }

        Action::ActivateMacro { combo_id } => {
            let player = state.priority_player;
            // Look up the combo from the registry and apply its effect.
            let combo = state
                .combo_registry
                .as_ref()
                .and_then(|reg| reg.get(*combo_id).cloned());
            if let Some(combo) = combo {
                crate::combo::apply_combo_effect(state, player, &combo);
                state.consecutive_passes = 0;
                // Immediately check if the combo ended the game (e.g., infinite
                // damage killed the opponent). Without this, the game would keep
                // offering actions until the next scheduled SBA check.
                sba::check_state_based_actions(state);
            }
        }

        Action::EndTurn => {
            fast_forward_end_of_turn(state);
        }

    }
}

fn is_land_card(state: &GameState, object: ObjectId) -> bool {
    state.objects.get(&object)
        .and_then(|inst| state.card_db().get(inst.card_def_id))
        .is_some_and(|def| def.is_land())
}

fn record_event(
    state: &mut GameState, kind: RulesEventKind, actor: PlayerIndex, object: ObjectId,
    from: ZoneType, to: ZoneType, batch: Option<u64>,
) -> u64 {
    let id = state.rules_events.len() as u64 + 1;
    let event = RulesEvent {
        id,
        batch: batch.unwrap_or(id),
        kind,
        actor,
        object,
        generation: state.objects[&object].zone_change_count,
        from,
        to,
    };
    triggers::dispatch(state, event);
    id
}

fn tap_mana_source(state: &mut GameState, player: PlayerIndex, source: ObjectId) {
    state.objects.get_mut(&source).expect("checked mana source").tapped = true;
    if state.rules_v2.is_some() {
        record_event(state, RulesEventKind::TappedForMana, player, source,
            ZoneType::Battlefield, ZoneType::Battlefield, None);
    }
}

fn enter_land(state: &mut GameState, player: PlayerIndex, id: ObjectId, from: ZoneType, played: bool) {
    if state.rules_v2.as_ref().is_some_and(|exec| exec.strict) {
        let source = movement::ZoneRef { id, generation: state.objects[&id].zone_change_count, zone: from };
        let result = if played {
            movement::play_land(state, player, source)
        } else {
            movement::transition(state, player, source, movement::Destination::Battlefield {
                controller: player, tapped: false,
            })
        };
        if let Err(reason) = result {
            state.rules_v2.as_mut().unwrap().rejected_move = Some(reason);
        }
        return;
    }
    state.move_object(id, from, ZoneType::Battlefield);
    state.objects.get_mut(&id).unwrap().controller = player;
    state.apply_etb_replacements(id);
    state.refresh_continuous_effects();
    let batch = played.then(|| record_event(state, RulesEventKind::LandPlayed, player, id, from, ZoneType::Battlefield, None));
    record_event(state, RulesEventKind::LandEntered, player, id, from, ZoneType::Battlefield, batch);
}

fn move_search_result(state: &mut GameState, player: PlayerIndex, id: ObjectId, destination: ZoneType) {
    if state.rules_v2.is_some() && destination == ZoneType::Battlefield && is_land_card(state, id) {
        enter_land(state, player, id, ZoneType::Library, false);
    } else {
        state.move_object(id, ZoneType::Library, destination);
    }
}

fn shuffle_library(state: &mut GameState, player: PlayerIndex) {
    use rand::{seq::SliceRandom, RngCore, SeedableRng};
    if state.rules_v2.is_none() {
        state.players[player].library.shuffle(&mut rand::thread_rng());
        return;
    }
    let mut rng = rand::rngs::StdRng::seed_from_u64(state.rules_rng);
    let library = &mut state.players[player].library;
    // Fixed-width sampling gives native and WASM the same permutation.
    for end in (1..library.len()).rev() {
        let pick = rng.gen_range(0..=end as u32);
        library.swap(end, pick as usize);
    }
    state.rules_rng = rng.next_u64();
}

fn commit_cast(
    state: &mut GameState, player: PlayerIndex, object: ObjectId, from: ZoneType,
    targets: &[crate::game::Target], is_creature: bool,
) {
    if state.rules_v2.is_some() {
        state.move_object(object, from, ZoneType::Stack);
    } else {
        let zone = match from {
            ZoneType::Hand => &mut state.players[player].hand,
            ZoneType::Command => &mut state.players[player].command_zone,
            ZoneType::Graveyard => &mut state.players[player].graveyard,
            _ => unreachable!("unsupported casting zone"),
        };
        zone.retain(|&id| id != object);
    }
    let id = state.new_stack_id();
    state.stack.push(StackEntry {
        id,
        source: StackSource::Spell(object),
        controller: player,
        targets: targets.to_vec(),
    });
    state.emit_event(GameEvent::SpellCast { object, controller: player });
    if state.rules_v2.is_some() {
        record_event(state, RulesEventKind::SpellCast, player, object, from, ZoneType::Stack, None);
    } else {
        state.emit_event(GameEvent::ZoneChange { object, from: from.into(), to: Zone::Stack });
    }
    triggers::finish_cast(state, player, is_creature);
}

/// Commit a previously validated discard and collect its watchers.
pub(super) fn discard_chosen(state: &mut GameState, player: PlayerIndex, object: ObjectId) {
    state.move_object(object, ZoneType::Hand, ZoneType::Graveyard);
    if state.rules_v2.is_some() {
        let to = if state.players[state.objects[&object].owner].command_zone.contains(&object) {
            ZoneType::Command
        } else {
            ZoneType::Graveyard
        };
        record_event(state, RulesEventKind::CardDiscarded, player, object, ZoneType::Hand, to, None);
    } else {
        triggers::check_triggers(state, TriggerCondition::YouDiscardACard, None);
    }
}

/// Check if a player controls a permanent with a given static ability.
fn has_static_ability_on_battlefield(
    state: &GameState,
    player: PlayerIndex,
    target_ability: &crate::layers::StaticAbility,
) -> bool {
    let db = state.card_db();
    state.battlefield.iter().any(|&obj_id| {
        state.objects.get(&obj_id).map_or(false, |inst| {
            if inst.controller != player {
                return false;
            }
            db.get(inst.card_def_id).map_or(false, |def| {
                def.static_abilities.iter().any(|sa| {
                    std::mem::discriminant(sa) == std::mem::discriminant(target_ability)
                })
            })
        })
    })
}

fn gain_life(state: &mut GameState, player: PlayerIndex, amount: u32) {
    let old = state.players[player].life;
    state.players[player].life += amount as i32;
    state.emit_event(GameEvent::LifeChanged { player, old, new: state.players[player].life });
}

/// Draw cards for a player, applying draw replacement effects.
///
/// Replacement effect priority (only one applies per would-draw):
/// 1. Renfield/Eruth: exile top 2 instead of drawing (simplified as put 2 in hand)
/// 2. Abundance: reveal until land, put in hand, rest on bottom
/// 3. Phial of Galadriel: draw 2 instead of 1 when hand is empty
/// If none apply, normal draw.
pub fn draw_cards(state: &mut GameState, player: PlayerIndex, count: usize) {
    // Check for draw replacement effects on the battlefield
    let has_renfield = has_static_ability_on_battlefield(
        state, player, &crate::layers::StaticAbility::RenfieldDrawReplacement,
    );
    let has_abundance = has_static_ability_on_battlefield(
        state, player, &crate::layers::StaticAbility::AbundanceReplacement,
    );
    let has_phial = has_static_ability_on_battlefield(
        state, player, &crate::layers::StaticAbility::PhialDrawDoubler,
    );

    for _ in 0..count {
        if state.players[player].library.is_empty() {
            // Player loses for drawing from empty library
            state.players[player].has_lost = true;
            return;
        }

        let hand_was_empty = state.players[player].hand.is_empty();

        // Determine how many actual cards to put in hand for this single draw.
        // Phial doubles the draw (draw 2 instead of 1) as a true replacement
        // when hand was empty. It does NOT stack with other replacements --
        // only one replacement effect applies per would-draw event.
        if has_renfield {
            // Renfield replacement: exile top 2 to hand instead of drawing 1.
            // Simplified: put 2 cards in hand (in practice they'd be exiled and
            // playable this turn). This is a replacement, so no CardDrawn event.
            for _ in 0..2 {
                if state.players[player].library.is_empty() {
                    break;
                }
                let card_id = state.players[player].library.remove(0);
                state.players[player].hand.push(card_id);
                state.emit_event(GameEvent::ZoneChange {
                    object: card_id,
                    from: Zone::Library,
                    to: Zone::Hand,
                });
            }
        } else if has_abundance {
            // Abundance replacement: reveal cards from the top until you find a land,
            // put it in hand, then put the revealed non-land cards on the bottom
            // in any order. This is a draw replacement, so no CardDrawn event.
            let land_idx = {
                let db = state.card_db();
                state.players[player].library.iter().position(|&id| {
                    state.objects.get(&id)
                        .and_then(|inst| db.get(inst.card_def_id))
                        .map_or(false, |def| def.is_land())
                })
            };
            if let Some(idx) = land_idx {
                // Remove revealed non-land cards (indices 0..idx) and put on bottom
                let revealed: Vec<ObjectId> = state.players[player].library.drain(0..idx).collect();
                // Now the land is at index 0; remove it and put in hand
                let card_id = state.players[player].library.remove(0);
                state.players[player].hand.push(card_id);
                // Put revealed non-lands on the bottom of the library
                state.players[player].library.extend(revealed);
                state.emit_event(GameEvent::ZoneChange {
                    object: card_id,
                    from: Zone::Library,
                    to: Zone::Hand,
                });
            } else {
                // No lands left: reveal entire library, put all on bottom (no card drawn).
                // Abundance still replaces the draw even if nothing is found.
            }
        } else {
            // Normal draw, possibly doubled by Phial
            let draws = if has_phial && hand_was_empty { 2 } else { 1 };
            for _ in 0..draws {
                if state.players[player].library.is_empty() {
                    break;
                }
                let card_id = state.players[player].library.remove(0);
                state.players[player].hand.push(card_id);
                state.emit_event(GameEvent::CardDrawn {
                    player,
                    object: card_id,
                });
                state.emit_event(GameEvent::ZoneChange {
                    object: card_id,
                    from: Zone::Library,
                    to: Zone::Hand,
                });
            }
        }

        // Fire OpponentDrawsCard triggers (e.g. Consecrated Sphinx)
        triggers::fire_card_draw_triggers(state, player);
    }
}

/// Discard random cards from a player's hand.
fn discard_random(state: &mut GameState, player: PlayerIndex, count: usize) {
    use rand::{RngCore, SeedableRng};
    for _ in 0..count {
        if state.players[player].hand.is_empty() {
            break;
        }
        if state.rules_v2.is_some() {
            let mut rng = rand::rngs::StdRng::seed_from_u64(state.rules_rng);
            let idx = rng.gen_range(0..state.players[player].hand.len() as u32) as usize;
            state.rules_rng = rng.next_u64();
            discard_chosen(state, player, state.players[player].hand[idx]);
        } else {
            let idx = rand::thread_rng().gen_range(0..state.players[player].hand.len());
            let obj_id = state.players[player].hand.remove(idx);
            state.players[player].graveyard.push(obj_id);
            triggers::check_triggers(state, TriggerCondition::YouDiscardACard, None);
        }
        let _ = triggers::flush_triggers(state);
    }
}

/// Fast-forward the active player's turn from the current phase to completion.
///
/// Called when a player chooses `Action::EndTurn`. Advances through all
/// remaining phases without calling `legal_actions()`, executing phase
/// entries (triggers, combat damage, SBA) along the way. The stack is
/// auto-resolved and cleanup discard is handled randomly.
///
/// This collapses O(remaining_phases) priority passes into a single action,
/// cutting search depth when the optimal play is "do nothing more this turn."
fn fast_forward_end_of_turn(state: &mut GameState) {
    let turn_player = state.active_player;
    let initial_turn = state.turn_number;
    let mut safety = 0u32;
    const MAX_SAFETY: u32 = 200;

    while state.active_player == turn_player
        && state.turn_number == initial_turn
        && !state.game_over
        && safety < MAX_SAFETY
    {
        safety += 1;

        // Auto-order pending triggers (push in existing order)
        if !state.pending_triggers.is_empty() {
            let pending: Vec<_> = state.pending_triggers.drain(..).collect();
            for trigger in pending {
                triggers::push_trigger_to_stack(state, &trigger);
            }
        }

        // Auto fail-to-find any pending tutor
        if state.pending_tutor.is_some() {
            state.pending_tutor = None;
            continue;
        }

        // Resolve stack items
        if !state.stack.is_empty() {
            resolution::resolve_top_of_stack(state);
            sba::check_state_based_actions(state);
            continue;
        }

        // Handle phases with mandatory actions
        match state.phase {
            Phase::DeclareAttackers => {
                // Skip combat — declare no attackers
                state.combat.clear();
                state.consecutive_passes = 0;
                phases::advance_phase(state);
            }
            Phase::DeclareBlockers => {
                state.consecutive_passes = 0;
                phases::advance_phase(state);
            }
            Phase::Cleanup => {
                let hand_size = state.players[turn_player].hand.len();
                if hand_size > 7 {
                    let to_discard = hand_size - 7;
                    discard_random(state, turn_player, to_discard);
                }
                phases::finalize_cleanup(state);
            }
            _ => {
                // Normal phase — pass priority to advance
                state.consecutive_passes += 1;
                phases::handle_priority_pass(state);
            }
        }
    }
}

/// Fast-forward through the goldfish player's entire turn.
///
/// In goldfish mode, the opponent (player 1) never casts spells, attacks,
/// or blocks. This function advances through all phases of their turn
/// without calling `legal_actions()` — a significant performance win since
/// `legal_actions()` is the most expensive function in the game loop.
///
/// Phase entries (untap, draw, upkeep/end-step triggers) are still executed
/// so the pilot's cards that trigger during the opponent's turn work correctly.
/// If triggers put items on the stack, they are auto-resolved (both players
/// pass priority). If the goldfish needs to discard in cleanup, random cards
/// are discarded.
///
/// Returns the number of internal actions taken (for action-count tracking).
pub fn fast_forward_goldfish_turn(state: &mut GameState) -> u32 {
    if state.rules_v2.is_some() { return 0; }
    let goldfish_player = state.active_player;
    let mut actions = 0u32;
    let mut safety = 0u32;
    const MAX_SAFETY: u32 = 200;

    while state.active_player == goldfish_player && !state.game_over && safety < MAX_SAFETY {
        safety += 1;

        // Handle pending triggers that need ordering — auto-order them
        if !state.pending_triggers.is_empty() {
            // For each player's pending triggers, auto-push in existing order
            let triggers: Vec<_> = state.pending_triggers.drain(..).collect();
            for trigger in triggers {
                triggers::push_trigger_to_stack(state, &trigger);
            }
        }

        // Handle pending tutor — auto fail-to-find (goldfish doesn't search)
        if state.pending_tutor.is_some() {
            state.pending_tutor = None;
            actions += 1;
            continue;
        }

        // Resolve stack items (both players auto-pass)
        if !state.stack.is_empty() {
            resolution::resolve_top_of_stack(state);
            sba::check_state_based_actions(state);
            actions += 1;
            continue;
        }

        // Handle phases that need mandatory actions
        match state.phase {
            Phase::DeclareAttackers if state.priority_player == goldfish_player => {
                // Goldfish never attacks — declare empty attackers and advance
                state.combat.clear();
                state.consecutive_passes = 0;
                phases::advance_phase(state);
                actions += 1;
            }
            Phase::DeclareBlockers if state.priority_player != goldfish_player => {
                // Goldfish as defender never blocks — this shouldn't happen in
                // goldfish mode (pilot is attacking), but handle it gracefully
                state.consecutive_passes = 0;
                phases::advance_phase(state);
                actions += 1;
            }
            Phase::Cleanup => {
                // If goldfish needs to discard, do it randomly
                let hand_size = state.players[goldfish_player].hand.len();
                if hand_size > 7 {
                    let to_discard = hand_size - 7;
                    discard_random(state, goldfish_player, to_discard);
                }
                phases::finalize_cleanup(state);
                actions += 1;
            }
            _ => {
                // Normal phase — just pass priority to advance
                state.consecutive_passes += 1;
                phases::handle_priority_pass(state);
                actions += 1;
            }
        }
    }

    actions
}
