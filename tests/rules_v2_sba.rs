use mtg_gto::action::Action;
use mtg_gto::card::{
    sample::{self, ids},
    CardDef, CardType, Effect, TriggerCondition, TriggeredAbility, ZoneType,
};
use mtg_gto::game::{GameState, Phase};
use mtg_gto::layers::{
    AffectedObjects, ContinuousEffect, Duration, LayerModification, StaticAbility,
};
use mtg_gto::replacement::{ReplacementAction, ReplacementEffect, ReplacementEventKind};
use mtg_gto::rules::{self, check_state_based_actions};
use std::sync::Arc;

fn game(cards: Vec<CardDef>) -> GameState {
    let mut db = sample::build_sample_db();
    for card in cards {
        db.insert(card);
    }
    let mut state = GameState::new(2);
    state.card_db = Some(Arc::new(db));
    state.rules_v2 = Some(Default::default());
    state.phase = Phase::PreCombatMain;
    state
}

fn watcher(id: u64, condition: TriggerCondition) -> CardDef {
    CardDef {
        id,
        name: format!("Death watcher {id}"),
        card_types: vec![CardType::Creature],
        power: Some(1),
        toughness: Some(1),
        triggered_abilities: vec![TriggeredAbility {
            trigger: condition,
            effect: Effect::GainLife { amount: 1 },
            description: "Gain 1 life.".into(),
        }],
        ..Default::default()
    }
}

#[test]
fn simultaneous_deaths_use_pre_move_controller_and_token_abilities() {
    let mut state = game(vec![
        watcher(90001, TriggerCondition::ACreatureYouControlDies),
        watcher(90002, TriggerCondition::ACreatureDies),
    ]);
    // Player 1 controls both a token watcher and a creature owned by player 0.
    let token = state.create_card_in_zone(90001, 1, ZoneType::Battlefield);
    state.objects.get_mut(&token).unwrap().is_token = true;
    let stolen = state.create_card_in_zone(ids::GRIZZLY_BEARS, 0, ZoneType::Battlefield);
    state.continuous_effects.push(ContinuousEffect {
        source_id: token,
        controller: 1,
        timestamp: 1,
        duration: Duration::WhileSourceOnBattlefield,
        affected: AffectedObjects::Specific(stolen),
        modification: LayerModification::ChangeController(1),
    });
    let opponent = state.create_card_in_zone(90002, 0, ZoneType::Battlefield);
    for id in [token, stolen, opponent] {
        state.objects.get_mut(&id).unwrap().damage_marked = 3;
    }
    state.resolving_v2 = true;
    check_state_based_actions(&mut state);
    assert_eq!(state.battlefield.len(), 3);
    assert!(state.pending_triggers.is_empty());

    state.resolving_v2 = false;
    check_state_based_actions(&mut state);
    assert!(state.battlefield.is_empty());
    assert!(!state.objects.contains_key(&token));
    assert!(state.players[0].graveyard.contains(&stolen));
    assert_eq!(state.pending_triggers.len(), 5);
    assert!(state.stack.is_empty());
    assert_eq!(state.priority_player, 0);
    rules::apply_action(
        &mut state,
        &Action::OrderTriggers {
            ordering: vec![(opponent, 0); 3],
        },
    );
    assert_eq!(state.stack.len(), 3);
    assert_eq!(state.priority_player, 1);
    rules::apply_action(
        &mut state,
        &Action::OrderTriggers {
            ordering: vec![(token, 0); 2],
        },
    );
    assert_eq!(
        state
            .stack
            .iter()
            .map(|entry| entry.controller)
            .collect::<Vec<_>>(),
        [0, 0, 0, 1, 1]
    );
    let life = state.players[1].life;
    rules::apply_action(&mut state, &Action::PassPriority);
    rules::apply_action(&mut state, &Action::PassPriority);
    assert_eq!(state.players[1].life, life + 1);
}

#[test]
fn surviving_watchers_see_later_sba_waves_after_a_toughness_bonus_ends() {
    let mut lord = watcher(90003, TriggerCondition::ACreatureDies);
    lord.static_abilities.push(StaticAbility::Anthem {
        power: 1,
        toughness: 1,
        affected: AffectedObjects::OtherCreaturesControlledBy(0),
    });
    let mut state = game(vec![lord, watcher(90004, TriggerCondition::ACreatureDies)]);
    let lord = state.create_card_in_zone(90003, 0, ZoneType::Battlefield);
    let bear = state.create_card_in_zone(ids::GRIZZLY_BEARS, 0, ZoneType::Battlefield);
    let survivor = state.create_card_in_zone(90004, 1, ZoneType::Battlefield);
    state.refresh_continuous_effects();
    assert_eq!(state.effective_toughness(bear), 3);
    state.objects.get_mut(&lord).unwrap().damage_marked = 1;
    state.objects.get_mut(&bear).unwrap().damage_marked = 2;

    check_state_based_actions(&mut state);
    assert_eq!(state.battlefield, [survivor]);
    assert_eq!(state.stack.len(), 1);
    assert_eq!(state.stack[0].controller, 0);
    assert_eq!(state.pending_triggers.len(), 2);
    assert!(state
        .pending_triggers
        .iter()
        .all(|t| t.source_id == survivor));
    assert_eq!(state.priority_player, 1);
}

#[test]
fn exile_replacement_produces_no_death_trigger() {
    let mut state = game(vec![watcher(90005, TriggerCondition::Dies)]);
    let dying = state.create_card_in_zone(90005, 0, ZoneType::Battlefield);
    state.objects.get_mut(&dying).unwrap().damage_marked = 1;
    state.replacement_effects.push(ReplacementEffect {
        source_id: dying,
        controller: 0,
        applies_to: ReplacementEventKind::WouldDie,
        action: ReplacementAction::RedirectToZone(ZoneType::Exile),
        is_self_replacement: true,
        description: "Exile instead.".into(),
    });
    check_state_based_actions(&mut state);
    assert!(state.players[0].exile.contains(&dying));
    assert!(state.pending_triggers.is_empty());
    assert!(state.stack.is_empty());
}
