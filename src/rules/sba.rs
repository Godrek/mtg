use crate::card::{CardDef, CardType, ObjectId, TriggerCondition, ZoneType};
use crate::game::{GameState, PendingTrigger, PlayerIndex};

/// Find duplicate permanents to remove based on a predicate.
/// Used by both the legendary rule (CR 704.5j) and planeswalker uniqueness
/// rule (CR 704.5i). For each (controller, name) group with >1 match, keeps
/// the newest (highest ObjectId) and returns the rest.
fn find_duplicates_to_remove(
    state: &GameState,
    predicate: impl Fn(&CardDef) -> bool,
) -> Vec<ObjectId> {
    let db = state.card_db();
    let mut name_map: std::collections::HashMap<(usize, String), Vec<ObjectId>> =
        std::collections::HashMap::new();
    for &id in &state.battlefield {
        let inst = &state.objects[&id];
        if let Some(def) = db.get(inst.card_def_id) {
            if predicate(def) {
                name_map
                    .entry((inst.controller, def.name.clone()))
                    .or_default()
                    .push(id);
            }
        }
    }
    let mut to_remove = Vec::new();
    for (_, ids) in name_map {
        if ids.len() > 1 {
            let keep = *ids.iter().max().unwrap();
            for &id in &ids {
                if id != keep {
                    to_remove.push(id);
                }
            }
        }
    }
    to_remove
}

/// Within one SBA check, every destination and death trigger observes the same battlefield.
#[derive(Default)]
struct Departures {
    simultaneous: Vec<(ObjectId, ZoneType)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DepartureReason {
    Rule,
    UnattachedAura,
    Lethal,
}

impl Departures {
    fn add_group(
        &mut self,
        state: &mut GameState,
        objects: Vec<ObjectId>,
        reason: DepartureReason,
        died: &mut Vec<ObjectId>,
    ) -> bool {
        if objects.is_empty() {
            return false;
        }
        let mut moved = false;
        for id in objects {
            let destination = if reason == DepartureReason::Lethal
                || (state.rules_v2.is_some() && state.is_creature(id))
            {
                state.death_replacement_zone(id)
            } else {
                ZoneType::Graveyard
            };
            if state.rules_v2.is_some() {
                if destination != ZoneType::Battlefield {
                    self.simultaneous.push((id, destination));
                }
            } else {
                if destination != ZoneType::Battlefield {
                    state.move_object(id, ZoneType::Battlefield, destination);
                    moved = true;
                }
                if reason != DepartureReason::UnattachedAura {
                    died.push(id);
                }
            }
        }
        if state.rules_v2.is_none() {
            state.refresh_continuous_effects();
            if reason != DepartureReason::UnattachedAura {
                state.refresh_replacement_effects();
            }
        }
        moved
    }

    fn commit(mut self, state: &mut GameState, died: &mut Vec<ObjectId>) -> bool {
        if self.simultaneous.is_empty() {
            return false;
        }
        // A creature can satisfy more than one SBA. Commit exactly one move per object.
        self.simultaneous.sort_by_key(|(id, _)| *id);
        self.simultaneous.dedup_by_key(|(id, _)| *id);
        let deaths: Vec<_> = self
            .simultaneous
            .iter()
            .filter_map(|&(id, to)| {
                if to != ZoneType::Graveyard
                    || (state.is_commander_format() && state.is_commander(id))
                {
                    return None;
                }
                let characteristics = state.get_characteristics(id)?;
                characteristics
                    .card_types
                    .contains(&CardType::Creature)
                    .then_some((id, characteristics.controller))
            })
            .collect();
        let triggers = death_triggers(state, &deaths);
        for (id, destination) in self.simultaneous {
            state.move_object(id, ZoneType::Battlefield, destination);
        }
        state.pending_triggers.extend(triggers);
        died.extend(deaths.into_iter().map(|(id, _)| id));
        state.refresh_continuous_effects();
        state.refresh_replacement_effects();
        true
    }
}

fn death_triggers(state: &GameState, deaths: &[(ObjectId, PlayerIndex)]) -> Vec<PendingTrigger> {
    let mut found = Vec::new();
    if deaths.is_empty() {
        return found;
    }
    for &source_id in &state.battlefield {
        let source = &state.objects[&source_id];
        let Some(def) = state.card_db().get(source.card_def_id) else {
            continue;
        };
        if def.triggered_abilities.is_empty() {
            continue;
        }
        let Some(characteristics) = state.get_characteristics(source_id) else {
            continue;
        };
        if characteristics.abilities_removed {
            continue;
        }
        let controller = characteristics.controller;
        for (ability_index, ability) in def.triggered_abilities.iter().enumerate() {
            for &(dying_id, dying_controller) in deaths {
                let matches = match ability.trigger {
                    TriggerCondition::Dies => source_id == dying_id,
                    TriggerCondition::ACreatureDies => true,
                    TriggerCondition::ACreatureYouControlDies => controller == dying_controller,
                    _ => false,
                };
                if matches {
                    found.push(PendingTrigger {
                        source_id,
                        ability_index,
                        controller,
                        effect: Some(ability.effect.clone()),
                        targets: vec![],
                    });
                }
            }
        }
    }
    found
}

/// Check and apply state-based actions, implementing the CR 704.3 loop.
///
/// The loop structure interleaves SBA checks with trigger checking:
///
/// ```text
/// loop {
///     perform_all_SBAs()         // inner loop until no more SBAs apply
///     check_and_queue_triggers() // queue triggers for events that happened
///     if no_SBAs_performed && no_triggers_queued { break }
///     put_triggers_on_stack()    // may pause for OrderTriggers
/// }
/// // only now grant priority
/// ```
pub fn check_state_based_actions(state: &mut GameState) {
    let _ = stabilize(state);
}

/// Report whether any state-based action occurred for the cleanup exception (CR 514.3a).
pub(super) fn stabilize(state: &mut GameState) -> bool {
    let v2 = state.rules_v2.is_some();
    if v2 && (state.resolving_v2 || state.pending_tutor.is_some()) {
        return false;
    }
    let mut performed = false;
    // Outer CR 704.3 loop: interleave SBA checks with trigger checks
    loop {
        // --- Inner SBA loop: perform all SBAs until stable ---
        let mut died_this_round: Vec<ObjectId> = Vec::new();
        let mut any_sba = false;

        loop {
            let mut any_action = false;
            // CR 704.5d: tokens reach their destination before the next SBA.
            if v2 {
                for player in &mut state.players {
                    for zone in [&mut player.hand, &mut player.graveyard, &mut player.exile, &mut player.library, &mut player.command_zone] {
                        zone.retain(|id| {
                            if state.objects.get(id).is_some_and(|o| o.is_token) {
                                state.objects.remove(id);
                                any_action = true;
                                false
                            } else { true }
                        });
                    }
                }
            }
            let mut departures = Departures::default();

            // CR 704.5a: Player with 0 or less life loses
            for i in 0..state.players.len() {
                if state.players[i].life <= 0 && !state.players[i].has_lost {
                    state.players[i].has_lost = true;
                    any_action = true;
                }
            }

            // CR 704.5c: Player with 10+ poison counters loses
            for i in 0..state.players.len() {
                if state.players[i].poison_counters >= 10 && !state.players[i].has_lost {
                    state.players[i].has_lost = true;
                    any_action = true;
                }
            }

            // CR 903.10a (Commander): Player with 21+ commander damage from
            // a single commander loses the game.
            if state.is_commander_format() {
                for i in 0..state.players.len() {
                    if state.players[i].has_lost {
                        continue;
                    }
                    for dmg in &state.players[i].commander_damage_received {
                        if *dmg >= 21 {
                            state.players[i].has_lost = true;
                            any_action = true;
                            break;
                        }
                    }
                }
            }

            // Player elimination: remove eliminated players' permanents and stack entries
            {
                let eliminated: Vec<usize> = (0..state.players.len())
                    .filter(|&i| state.players[i].has_lost)
                    .collect();
                let mut removed_any = false;
                for &elim in &eliminated {
                    // Remove their permanents from the battlefield
                    let their_perms: Vec<ObjectId> = state
                        .battlefield
                        .iter()
                        .copied()
                        .filter(|&id| {
                            state
                                .objects
                                .get(&id)
                                .map_or(false, |inst| inst.controller == elim)
                        })
                        .collect();
                    for &id in &their_perms {
                        if state.battlefield.contains(&id) {
                            state.move_object(id, ZoneType::Battlefield, ZoneType::Exile);
                            any_action = true;
                            removed_any = true;
                        }
                    }
                    // Remove their spells/abilities from the stack
                    state.stack.retain(|entry| {
                        if entry.controller == elim {
                            state.stack_effects.remove(&entry.id);
                            false
                        } else {
                            true
                        }
                    });
                    // Remove their pending triggers
                    state.pending_triggers.retain(|t| t.controller != elim);
                }
                if removed_any {
                    state.refresh_continuous_effects();
                    state.refresh_replacement_effects();
                }
            }

            // CR 704.5d: +1/+1 and -1/-1 counter cancellation
            for &obj_id in &state.battlefield.clone() {
                if let Some(inst) = state.objects.get_mut(&obj_id) {
                    if inst.plus_counters > 0 && inst.minus_counters > 0 {
                        let cancel = inst.plus_counters.min(inst.minus_counters);
                        inst.plus_counters -= cancel;
                        inst.minus_counters -= cancel;
                        any_action = true;
                    }
                }
            }
            if any_action {
                state.invalidate_characteristics_cache();
            }

            // CR 704.5j: Legendary rule — if a player controls two or more
            // legendary permanents with the same name, keep the newest.
            let legendary_dupes: Vec<ObjectId> = find_duplicates_to_remove(state, |def| {
                def.supertypes.contains(&crate::card::Supertype::Legendary)
            });
            any_action |= departures.add_group(
                state,
                legendary_dupes,
                DepartureReason::Rule,
                &mut died_this_round,
            );

            // CR 704.5i: Planeswalker uniqueness rule — keep newest per name.
            let pw_dupes: Vec<ObjectId> = find_duplicates_to_remove(state, |def| {
                def.card_types.contains(&CardType::Planeswalker)
            });
            any_action |=
                departures.add_group(state, pw_dupes, DepartureReason::Rule, &mut died_this_round);

            // CR 704.5i: Planeswalker with 0 or fewer loyalty counters is put
            // into its owner's graveyard.
            {
                let db = state.card_db();
                let pw_zero_loyalty: Vec<ObjectId> = state
                    .battlefield
                    .iter()
                    .copied()
                    .filter(|&id| {
                        let inst = match state.objects.get(&id) {
                            Some(i) => i,
                            None => return false,
                        };
                        let def = match db.get(inst.card_def_id) {
                            Some(d) => d,
                            None => return false,
                        };
                        def.card_types.contains(&CardType::Planeswalker)
                            && inst.loyalty_counters == 0
                    })
                    .collect();
                any_action |= departures.add_group(
                    state,
                    pw_zero_loyalty,
                    DepartureReason::Rule,
                    &mut died_this_round,
                );
            }

            // CR 704.5n: Aura not attached to a legal permanent goes to graveyard
            {
                let db = state.card_db();
                let aura_to_remove: Vec<ObjectId> = state
                    .battlefield
                    .iter()
                    .copied()
                    .filter(|&id| {
                        let inst = match state.objects.get(&id) {
                            Some(i) => i,
                            None => return false,
                        };
                        let def = match db.get(inst.card_def_id) {
                            Some(d) => d,
                            None => return false,
                        };
                        if !def.is_aura() {
                            return false;
                        }
                        // Aura must be attached to something on the battlefield
                        match inst.attached_to {
                            None => true,                                               // not attached → remove
                            Some(target_id) => !state.battlefield.contains(&target_id), // target left → remove
                        }
                    })
                    .collect();
                any_action |= departures.add_group(
                    state,
                    aura_to_remove,
                    DepartureReason::UnattachedAura,
                    &mut died_this_round,
                );
            }

            // Equipment that loses its equipped creature stays on the battlefield (unattached)
            {
                let db = state.card_db();
                let orphaned_equipment: Vec<ObjectId> = state
                    .battlefield
                    .iter()
                    .copied()
                    .filter(|&id| {
                        let inst = match state.objects.get(&id) {
                            Some(i) => i,
                            None => return false,
                        };
                        let def = match db.get(inst.card_def_id) {
                            Some(d) => d,
                            None => return false,
                        };
                        if !def.is_equipment() {
                            return false;
                        }
                        match inst.attached_to {
                            None => false,
                            Some(target_id) => !state.can_equip_creature(id, target_id),
                        }
                    })
                    .collect();
                for &id in &orphaned_equipment {
                    state.detach(id);
                    any_action = true;
                }
            }

            // CR 704.5f/g: Creature with toughness <= 0 or lethal damage
            let to_die: Vec<ObjectId> = {
                state
                    .battlefield
                    .iter()
                    .copied()
                    .filter(|&id| {
                        if state.is_creature(id) {
                            let toughness = state.effective_toughness(id);
                            let damage = state.objects[&id].damage_marked as i32;
                            if toughness <= 0 {
                                return true;
                            }
                            if damage >= toughness {
                                return true;
                            }
                        }
                        false
                    })
                    .collect()
            };

            any_action |=
                departures.add_group(state, to_die, DepartureReason::Lethal, &mut died_this_round);
            any_action |= departures.commit(state, &mut died_this_round);

            // Check for game end
            let losers: Vec<usize> = (0..state.players.len())
                .filter(|&i| state.players[i].has_lost)
                .collect();

            if losers.len() >= state.players.len() - 1 {
                state.game_over = true;
                state.winner = (0..state.players.len()).find(|&i| !state.players[i].has_lost);
            }

            if !any_action {
                break;
            }
            any_sba = true;
            performed = true;
        }

        // --- Queue triggers for SBA events ---
        let triggers_before = state.pending_triggers.len();
        if !v2 {
            for &obj_id in &died_this_round {
                // Check the dying creature's own "when ~ dies" triggers.
                super::triggers::check_triggers(state, TriggerCondition::Dies, Some(obj_id));
            }
            // Check "whenever a creature dies" watcher triggers on surviving permanents.
            if !died_this_round.is_empty() {
                super::triggers::check_triggers(state, TriggerCondition::ACreatureDies, None);
                // Check controller-filtered "whenever a creature you control dies" triggers.
                let dying_controllers: Vec<PlayerIndex> = died_this_round
                    .iter()
                    .filter_map(|&id| state.objects.get(&id).map(|inst| inst.controller))
                    .collect();
                super::triggers::check_your_creature_dies_triggers(state, &dying_controllers);
            }
        }
        // Check Undying/Persist for creatures that died this round
        super::triggers::check_undying_persist(state, &died_this_round);

        if v2 {
            // Undying/Persist currently return permanents directly. Recheck SBAs
            // for those entries before offering a trigger-ordering choice.
            if any_sba {
                continue;
            }
            let _ = super::triggers::flush_stable_triggers(state);
            return performed;
        }

        let triggers_queued = state.pending_triggers.len() > triggers_before;

        // --- CR 704.3 exit condition ---
        if !any_sba && !triggers_queued {
            break;
        }

        // --- Flush triggers to stack ---
        if !state.pending_triggers.is_empty() {
            let flushed = super::triggers::flush_triggers(state);
            if !flushed {
                // Paused for OrderTriggers — return to game loop
                return performed;
            }
        }
    }
    performed
}
