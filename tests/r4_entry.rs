use mtg_gto::card::{
    CardDef, CardType, Effect, ObjectId, Subtype, TriggerCondition, TriggeredAbility, ZoneType,
};
use mtg_gto::events::RulesEventKind;
use mtg_gto::game::GameState;
use mtg_gto::replacement::{ReplacementAction, ReplacementEffect, ReplacementEventKind};
use mtg_gto::rules::movement::{enter_batch, transition, Destination, MoveError, ZoneRef};
use std::sync::Arc;

fn card(id: u64, ty: CardType, triggers: &[TriggerCondition]) -> CardDef {
    CardDef {
        id,
        name: format!("Entry fixture {id}"),
        card_types: vec![ty],
        power: Some(2),
        toughness: Some(2),
        triggered_abilities: triggers
            .iter()
            .map(|trigger| TriggeredAbility {
                trigger: trigger.clone(),
                effect: Effect::GainLife { amount: 1 },
                description: "Gain 1 life.".into(),
            })
            .collect(),
        ..Default::default()
    }
}

fn game(cards: Vec<CardDef>) -> GameState {
    let mut db = mtg_gto::card::CardDatabase::new();
    for card in cards {
        db.insert(card);
    }
    let mut game = GameState::new(2);
    game.card_db = Some(Arc::new(db));
    game.rules_v2 = Some(Default::default());
    game
}

fn grave(game: &mut GameState, def: u64, owner: usize) -> ZoneRef {
    let id = game.create_card_in_zone(def, owner, ZoneType::Graveyard);
    ZoneRef {
        id,
        generation: 0,
        zone: ZoneType::Graveyard,
    }
}

fn replacement(
    source_id: ObjectId,
    self_only: bool,
    action: ReplacementAction,
) -> ReplacementEffect {
    ReplacementEffect {
        source_id,
        controller: 0,
        applies_to: ReplacementEventKind::EntersBattlefield,
        is_self_replacement: self_only,
        action,
        description: "Entry fixture".into(),
    }
}

#[test]
fn fresh_incarnation_records_controller_and_final_tap_status() {
    let mut walker = card(1, CardType::Planeswalker, &[]);
    walker.enters_tapped = true;
    walker.starting_loyalty = Some(4);
    let mut game = game(vec![walker]);
    let source = grave(&mut game, 1, 0);
    let old = game.objects.get_mut(&source.id).unwrap();
    old.damage_marked = 5;
    old.minus_counters = 1;
    old.temp_power_mod = 7;
    old.loyalty_activated_this_turn = true;
    game.replacement_effects.push(replacement(
        source.id,
        true,
        ReplacementAction::EntersModified {
            enters_tapped: false,
            extra_counters: 2,
        },
    ));
    let snapshot = game.snapshot();
    let destination = Destination::Battlefield {
        controller: 1,
        tapped: false,
    };
    transition(&mut game, 0, source, destination).unwrap();
    assert!(!source.current(&game));
    let new = &game.objects[&source.id];
    assert!(new.tapped && new.summoning_sick);
    assert!(!new.loyalty_activated_this_turn);
    assert_eq!(
        (new.zone_change_count, new.owner, new.controller),
        (1, 0, 1)
    );
    assert_eq!(
        (new.damage_marked, new.minus_counters, new.temp_power_mod),
        (0, 0, 0)
    );
    assert_eq!((new.loyalty_counters, new.plus_counters), (4, 2));
    assert!(game.players[0].graveyard.is_empty());
    assert_eq!(game.battlefield, [source.id]);
    let [event] = &game.rules_events[..] else {
        panic!("expected one committed move")
    };
    assert_eq!(event.actor, 0);
    let RulesEventKind::ZoneTransition { before, after } = event.kind else {
        panic!("expected transition")
    };
    assert_eq!((before.object, before.controller), (source, 0));
    assert_eq!((after.controller, after.tapped), (1, true));
    assert!(after.object.current(&game));
    assert_eq!(
        transition(&mut game, 0, source, destination),
        Err(MoveError::StaleSource)
    );
    game.restore(snapshot);
    assert!(source.current(&game));
    assert!(game.rules_events.is_empty() && game.battlefield.is_empty());
    transition(&mut game, 0, source, destination).unwrap();
    assert_eq!(game.objects[&source.id].plus_counters, 2);
}

#[test]
fn simultaneous_entrants_see_each_other_and_landfall_uses_destination_controller() {
    use TriggerCondition::*;
    let mut game = game(vec![
        card(1, CardType::Land, &[EntersBattlefield]),
        card(
            2,
            CardType::Creature,
            &[ACreatureEnters, ALandYouControlEnters, YouPlayALand],
        ),
        card(3, CardType::Enchantment, &[ALandYouControlEnters]),
    ]);
    let opponent = game.create_card_in_zone(3, 0, ZoneType::Battlefield);
    let land = grave(&mut game, 1, 0);
    let watcher = grave(&mut game, 2, 0);
    let other_land = grave(&mut game, 1, 1);
    let plays = game.players[0].land_plays_remaining;
    enter_batch(
        &mut game,
        0,
        &[(land, 1, true), (watcher, 1, false), (other_land, 0, false)],
    )
    .unwrap();
    assert_eq!(game.players[0].land_plays_remaining, plays);
    assert!(game.objects[&land.id].tapped);
    assert!(!game.objects[&other_land.id].tapped);
    assert_eq!(game.rules_events.len(), 5);
    assert_eq!(
        game.rules_events
            .iter()
            .filter(|e| e.kind == RulesEventKind::LandEntered)
            .count(),
        2
    );
    assert!(!game
        .rules_events
        .iter()
        .any(|e| e.kind == RulesEventKind::LandPlayed));
    assert!(game
        .rules_events
        .iter()
        .all(|e| e.batch == 1 && e.actor == 0 && e.generation == 1));
    let mut triggers: Vec<_> = game
        .pending_triggers
        .iter()
        .map(|t| (t.source_id, t.ability_index, t.controller))
        .collect();
    triggers.sort_unstable();
    let mut expected = vec![
        (land.id, 0, 1),
        (other_land.id, 0, 0),
        (watcher.id, 0, 1),
        (watcher.id, 1, 1),
        (opponent, 0, 0),
    ];
    expected.sort_unstable();
    assert_eq!(triggers, expected);
    assert!(game.stack.is_empty());
    mtg_gto::rules::check_state_based_actions(&mut game);
    assert_eq!(game.priority_player, 0);
    assert!(game.stack.is_empty() && game.pending_triggers.len() == 5);
}

fn reject(game: &mut GameState, entries: &[(ZoneRef, usize, bool)], reason: MoveError) {
    let before = serde_json::to_value(&*game).unwrap();
    assert_eq!(enter_batch(game, 0, entries), Err(reason));
    assert_eq!(serde_json::to_value(&*game).unwrap(), before);
    assert!(game.drain_events().is_empty());
}

#[test]
fn preflight_rejects_whole_batch_for_invalid_second_source() {
    let mut aura = card(3, CardType::Enchantment, &[]);
    aura.subtypes.push(Subtype("Aura".into()));
    let mut game = game(vec![
        card(1, CardType::Land, &[]),
        card(2, CardType::Sorcery, &[]),
        aura,
    ]);
    let first = grave(&mut game, 1, 0);
    let second = grave(&mut game, 1, 1);
    let spell = grave(&mut game, 2, 0);
    let aura = grave(&mut game, 3, 0);
    for (source, controller, reason) in [
        (first, 0, MoveError::DuplicateSource),
        (
            ZoneRef {
                generation: 1,
                ..second
            },
            0,
            MoveError::StaleSource,
        ),
        (second, 99, MoveError::InvalidPlayer),
        (spell, 0, MoveError::IneligiblePermanent),
        (aura, 0, MoveError::AttachmentChoice),
    ] {
        reject(
            &mut game,
            &[(first, 0, false), (source, controller, false)],
            reason,
        );
    }
    let entries = [(first, 0, false), (second, 1, false)];
    game.objects.get_mut(&second.id).unwrap().is_token = true;
    reject(&mut game, &entries, MoveError::IneligiblePermanent);
    game.objects.get_mut(&second.id).unwrap().is_token = false;
    game.objects.get_mut(&second.id).unwrap().exiled_by = Some(first.id);
    reject(&mut game, &entries, MoveError::LinkedExile);
    game.objects.get_mut(&second.id).unwrap().exiled_by = None;
    game.objects.get_mut(&second.id).unwrap().zone_change_count = u32::MAX;
    reject(
        &mut game,
        &[
            (first, 0, false),
            (
                ZoneRef {
                    generation: u32::MAX,
                    ..second
                },
                1,
                false,
            ),
        ],
        MoveError::GenerationExhausted,
    );
}

#[test]
fn replacement_scope_and_unsupported_rewrites_are_checked_before_entry() {
    let mut game = game(vec![card(1, CardType::Land, &[])]);
    let existing = game.create_card_in_zone(1, 0, ZoneType::Battlefield);
    let first = grave(&mut game, 1, 0);
    let second = grave(&mut game, 1, 0);
    let entries = [(first, 0, false), (second, 0, false)];
    game.replacement_effects
        .push(replacement(second.id, true, ReplacementAction::Prevent));
    reject(&mut game, &entries, MoveError::UnsupportedEntryReplacement);
    game.replacement_effects.clear();
    game.replacement_effects
        .push(replacement(existing, false, ReplacementAction::Prevent));
    reject(&mut game, &entries, MoveError::UnsupportedEntryReplacement);
    game.replacement_effects.clear();
    game.replacement_effects.push(replacement(
        second.id,
        true,
        ReplacementAction::EntersModified {
            enters_tapped: true,
            extra_counters: 3,
        },
    ));
    let mut counter_replacement = replacement(existing, false, ReplacementAction::Prevent);
    counter_replacement.applies_to = ReplacementEventKind::CounterPlacement;
    game.replacement_effects.push(counter_replacement);
    reject(&mut game, &entries, MoveError::UnsupportedEntryReplacement);
    game.replacement_effects.pop();
    enter_batch(&mut game, 0, &entries).unwrap();
    assert!(!game.objects[&first.id].tapped);
    assert_eq!(game.objects[&first.id].plus_counters, 0);
    assert!(game.objects[&second.id].tapped);
    assert_eq!(game.objects[&second.id].plus_counters, 3);
}

#[test]
fn play_from_hand_and_put_from_library_record_distinct_facts() {
    use mtg_gto::rules::movement::play_land;
    use TriggerCondition::*;
    let mut game = game(vec![
        card(1, CardType::Land, &[EntersBattlefield]),
        card(
            2,
            CardType::Creature,
            &[ALandYouControlEnters, YouPlayALand],
        ),
    ]);
    let watcher = game.create_card_in_zone(2, 0, ZoneType::Battlefield);
    let land = game.create_card_in_zone(1, 0, ZoneType::Hand);
    let source = ZoneRef {
        id: land,
        generation: 0,
        zone: ZoneType::Hand,
    };
    play_land(&mut game, 0, source).unwrap();
    assert!(game.players[0].hand.is_empty());
    assert_eq!(game.rules_events.len(), 3);
    assert!(game
        .rules_events
        .iter()
        .all(|e| e.batch == 1 && e.from == ZoneType::Hand));
    assert_eq!(game.rules_events[1].kind, RulesEventKind::LandPlayed);
    assert_eq!(game.rules_events[2].kind, RulesEventKind::LandEntered);
    assert_eq!(game.pending_triggers.len(), 3);

    let from_library = game.create_card_in_zone(1, 0, ZoneType::Library);
    let source = ZoneRef {
        id: from_library,
        generation: 0,
        zone: ZoneType::Library,
    };
    assert_eq!(
        play_land(&mut game, 0, source),
        Err(MoveError::UnsupportedSourceZone)
    );
    transition(
        &mut game,
        0,
        source,
        Destination::Battlefield {
            controller: 0,
            tapped: true,
        },
    )
    .unwrap();
    assert!(game.players[0].library.is_empty());
    assert_eq!(game.rules_events.len(), 5);
    assert_eq!(game.rules_events[3].batch, 4);
    assert_eq!(game.rules_events[4].batch, 4);
    assert_eq!(game.rules_events[4].kind, RulesEventKind::LandEntered);
    assert_eq!(game.pending_triggers.len(), 5);
    let plays = game
        .pending_triggers
        .iter()
        .filter(|t| t.source_id == watcher && t.ability_index == 1)
        .count();
    assert_eq!(plays, 1);
}

#[test]
fn stack_entry_consumes_only_the_resolving_spell() {
    use mtg_gto::game::{StackEntry, StackSource};
    let mut game = game(vec![card(
        1,
        CardType::Creature,
        &[TriggerCondition::EntersBattlefield],
    )]);
    let id = game.create_card_in_zone(1, 1, ZoneType::Stack);
    let source = ZoneRef {
        id,
        generation: 0,
        zone: ZoneType::Stack,
    };
    let destination = Destination::Battlefield {
        controller: 0,
        tapped: false,
    };
    game.stack.push(StackEntry {
        id: 42,
        controller: 0,
        source: StackSource::Spell(id),
        targets: vec![],
    });
    assert!(source.current(&game));
    assert_eq!(
        transition(&mut game, 0, source, destination),
        Err(MoveError::UnsupportedSourceZone)
    );
    game.resolving_entry = game.stack.pop();
    game.resolving_v2 = true;
    assert!(source.current(&game));
    assert_eq!(
        transition(
            &mut game,
            0,
            ZoneRef {
                generation: 1,
                ..source
            },
            destination
        ),
        Err(MoveError::StaleSource)
    );
    assert!(game.resolving_entry.is_some());
    transition(&mut game, 0, source, destination).unwrap();
    assert!(game.resolving_entry.is_none());
    assert!(!source.current(&game));
    let RulesEventKind::ZoneTransition { before, after } = game.rules_events[0].kind else {
        panic!("expected stack entry")
    };
    assert_eq!(
        (before.controller, before.owner, before.object.zone),
        (0, 1, ZoneType::Stack)
    );
    assert_eq!((after.controller, after.object.generation), (0, 1));
    assert_eq!(game.pending_triggers.len(), 1);
    assert!(game.stack.is_empty());
}
