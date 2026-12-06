use mtg_gto::action::{legal_actions, Action};
use mtg_gto::card::{
    sample::{self, ids},
    ActivatedAbility, CardDef, CardType, Effect, ObjectId, TargetSpec, ZoneType,
};
use mtg_gto::game::{GameState, Phase, StackSource, Target};
use mtg_gto::mana::ManaCost;
use mtg_gto::rules::{apply_action, movement::ZoneRef, targeting::TargetedOperation};
use std::sync::Arc;
use ZoneType::{Battlefield, Exile, Graveyard, Hand};

const SOURCE_DEF: u64 = 90_101;

fn setup() -> (GameState, ObjectId) {
    let mut db = sample::build_sample_db();
    db.insert(CardDef {
        id: SOURCE_DEF,
        name: "Reanimation fixture".into(),
        card_types: vec![CardType::Artifact],
        activated_abilities: vec![ActivatedAbility {
            cost: ManaCost::new(1, 0, 0, 0, 0, 0),
            requires_tap: true,
            sacrifice_cost: None,
            life_cost: 0,
            effect: Effect::ReturnFromGraveyardToBattlefield {
                target: TargetSpec::CreatureCardInOwnGraveyard,
                tapped: true,
            },
            description: "Return target creature card from your graveyard to the battlefield tapped."
                .into(),
        }],
        ..Default::default()
    });
    let mut state = GameState::new(2);
    state.card_db = Some(Arc::new(db));
    state.rules_v2 = Some(Default::default());
    state.phase = Phase::PreCombatMain;
    state.players[0].mana_pool.colorless = 1;
    let source = state.create_card_in_zone(SOURCE_DEF, 0, Battlefield);
    (state, source)
}

fn activate(source: ObjectId, targets: Vec<Target>) -> Action {
    Action::ActivateAbility {
        object_id: source,
        ability_index: 0,
        targets,
    }
}

fn resolve(state: &mut GameState) {
    apply_action(state, &Action::PassPriority);
    apply_action(state, &Action::PassPriority);
}

#[test]
fn activation_enumerates_only_creature_cards_in_the_actors_graveyard() {
    let (mut state, source) = setup();
    let opponent = state.create_card_in_zone(ids::GRIZZLY_BEARS, 1, Graveyard);
    let noncreature = state.create_card_in_zone(ids::FOREST, 0, Graveyard);
    let hand = state.create_card_in_zone(ids::GRIZZLY_BEARS, 0, Hand);
    let field = state.create_card_in_zone(ids::GRIZZLY_BEARS, 0, Battlefield);
    let token = state.create_card_in_zone(ids::GRIZZLY_BEARS, 0, Graveyard);
    state.objects.get_mut(&token).unwrap().is_token = true;

    assert!(legal_actions(&state)
        .iter()
        .all(|action| !matches!(action, Action::ActivateAbility { .. })));

    let target = state.create_card_in_zone(ids::GRIZZLY_BEARS, 0, Graveyard);
    for targets in [
        vec![],
        vec![Target::Player(0)],
        vec![Target::Object(opponent)],
        vec![Target::Object(noncreature)],
        vec![Target::Object(hand)],
        vec![Target::Object(field)],
        vec![Target::Object(token)],
        vec![Target::Object(target), Target::Object(target)],
    ] {
        let invalid = activate(source, targets);
        assert!(!legal_actions(&state).contains(&invalid));
        apply_action(&mut state, &invalid);
        assert!(state.stack.is_empty());
        assert_eq!(state.players[0].mana_pool.colorless, 1);
        assert!(!state.objects[&source].tapped);
    }

    let valid = activate(source, vec![Target::Object(target)]);
    assert!(legal_actions(&state).contains(&valid));
    apply_action(&mut state, &valid);
    assert_eq!(state.players[0].mana_pool.colorless, 0);
    assert!(state.objects[&source].tapped);
    let StackSource::TargetedActivation {
        target: captured,
        operation,
        ..
    } = &state.stack[0].source
    else {
        panic!("expected a targeted activation");
    };
    assert_eq!(
        *operation,
        TargetedOperation::ReanimateCreature { tapped: true }
    );
    assert_eq!(
        *captured,
        ZoneRef {
            id: target,
            generation: state.objects[&target].zone_change_count,
            zone: Graveyard,
        }
    );
}

#[test]
fn reanimation_uses_the_captured_incarnation_through_the_response_window() {
    let (mut state, source) = setup();
    let target = state.create_card_in_zone(ids::GRIZZLY_BEARS, 0, Graveyard);
    apply_action(&mut state, &activate(source, vec![Target::Object(target)]));
    let pending = state.snapshot();
    let generation = state.objects[&target].zone_change_count;

    state.move_object(target, Graveyard, Exile);
    resolve(&mut state);
    assert!(state.players[0].exile.contains(&target));
    assert!(state.stack.is_empty());
    assert_eq!(state.players[0].mana_pool.colorless, 0);
    assert!(state.objects[&source].tapped);

    state.restore(pending.clone());
    state.move_object(target, Graveyard, Exile);
    state.move_object(target, Exile, Graveyard);
    resolve(&mut state);
    assert!(state.players[0].graveyard.contains(&target));
    assert!(state.stack.is_empty());
    assert_eq!(state.objects[&target].zone_change_count, generation + 2);

    state.restore(pending);
    state.move_object(source, Battlefield, Exile);
    resolve(&mut state);
    assert!(state.battlefield.contains(&target));
    assert!(!state.players[0].graveyard.contains(&target));
    assert_eq!(state.objects[&target].zone_change_count, generation + 1);
    assert_eq!(state.permanent_controller(target), 0);
    assert!(state.objects[&target].tapped);
}

#[test]
fn older_battlefield_activation_targets_restore_with_their_zone() {
    let source = serde_json::from_value::<StackSource>(serde_json::json!({
        "TargetedActivation": {
            "source": { "id": 1, "generation": 0 },
            "target": { "id": 2, "generation": 4 },
            "operation": "ReturnCreature"
        }
    }))
    .unwrap();
    let StackSource::TargetedActivation { target, .. } = source else {
        panic!("expected a targeted activation");
    };
    assert_eq!(
        target,
        ZoneRef {
            id: 2,
            generation: 4,
            zone: Battlefield,
        }
    );
}
