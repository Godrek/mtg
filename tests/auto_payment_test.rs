use std::sync::Arc;
use mtg_gto::{action::{legal_actions, Action}, card::{sample::{self, ids}, ZoneType}, game::{GameState, Phase}, mana::ManaCost, rules};

fn main_phase()->GameState {
    let mut state=GameState::new_commander(2);
    state.card_db=Some(Arc::new(sample::build_sample_db()));
    state.phase=Phase::PreCombatMain;
    state
}

#[test]
fn flubs_can_cast_with_three_untapped_sources_and_no_floating_mana() {
    let mut state=main_phase();
    let cmd=state.create_card_in_zone(ids::FLUBS_THE_FOOL,0,ZoneType::Command);
    state.players[0].commander_card_id=Some(ids::FLUBS_THE_FOOL);
    state.players[0].commander_object_id=Some(cmd);
    let lands=[
        state.create_card_in_zone(ids::TROPICAL_ISLAND,0,ZoneType::Battlefield),
        state.create_card_in_zone(ids::COMMAND_TOWER,0,ZoneType::Battlefield),
        state.create_card_in_zone(ids::FOREST,0,ZoneType::Battlefield),
    ];
    let action=Action::CastCommander{object_id:cmd,targets:vec![]};
    assert_eq!(state.players[0].mana_pool.total(),0);
    assert!(legal_actions(&state).contains(&action));
    rules::apply_action(&mut state,&action);
    assert!(state.players[0].command_zone.is_empty());
    assert_eq!(state.stack.len(),1);
    assert!(lands.iter().all(|id|state.objects[id].tapped));
    assert_eq!(state.players[0].mana_pool.total(),0);
    assert_eq!(state.players[0].commander_tax,1);
    rules::apply_action(&mut state,&Action::PassPriority);
    rules::apply_action(&mut state,&Action::PassPriority);
    assert!(state.battlefield.contains(&cmd));
}

#[test]
fn impossible_colored_cost_is_not_offered_or_partially_paid() {
    let mut state=main_phase();
    let spell=state.create_card_in_zone(ids::COUNTERSPELL,0,ZoneType::Hand);
    let dual=state.create_card_in_zone(ids::TROPICAL_ISLAND,0,ZoneType::Battlefield);
    let forest=state.create_card_in_zone(ids::FOREST,0,ZoneType::Battlefield);
    let cost=ManaCost::parse("{U}{U}").unwrap();
    assert!(!rules::can_auto_pay(&state,0,&cost,None));
    let action=Action::CastSpell{object_id:spell,targets:vec![]};
    assert!(!legal_actions(&state).contains(&action));
    // Direct invalid execution must not spend resources either.
    rules::apply_action(&mut state,&action);
    assert!(state.players[0].hand.contains(&spell));
    assert!(state.stack.is_empty());
    assert_eq!(state.players[0].mana_pool.total(),0);
    assert!(!state.objects[&dual].tapped && !state.objects[&forest].tapped);
}

#[test]
fn floating_mana_is_used_before_tapping_additional_sources() {
    let mut state=main_phase();
    let spell=state.create_card_in_zone(ids::EXPLORATION,0,ZoneType::Hand);
    let forest=state.create_card_in_zone(ids::FOREST,0,ZoneType::Battlefield);
    state.players[0].mana_pool.green=1;
    let action=Action::CastSpell{object_id:spell,targets:vec![]};
    assert!(legal_actions(&state).contains(&action));
    rules::apply_action(&mut state,&action);
    assert_eq!(state.stack.len(),1);
    assert_eq!(state.players[0].mana_pool.green,0);
    assert!(!state.objects[&forest].tapped);
}

#[test]
fn summoning_sick_mana_creatures_do_not_fund_auto_payment() {
    let mut state=main_phase();
    let bird=state.create_card_in_zone(ids::BIRDS_OF_PARADISE,0,ZoneType::Battlefield);
    let cost=ManaCost::parse("{G}").unwrap();
    assert!(state.objects[&bird].summoning_sick);
    assert!(!rules::can_auto_pay(&state,0,&cost,None));
    assert!(!legal_actions(&state).contains(&Action::ActivateManaAbility{object_id:bird,ability_index:0}));
    state.objects.get_mut(&bird).unwrap().summoning_sick=false;
    assert!(rules::can_auto_pay(&state,0,&cost,None));
}

#[test]
fn a_required_tap_source_cannot_also_pay_its_own_activation() {
    let mut state=main_phase();
    let forest=state.create_card_in_zone(ids::FOREST,0,ZoneType::Battlefield);
    let cost=ManaCost::parse("{1}").unwrap();
    assert!(rules::can_auto_pay(&state,0,&cost,None));
    assert!(!rules::can_auto_pay(&state,0,&cost,Some(forest)));
}
