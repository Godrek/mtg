use std::sync::Arc;
use mtg_gto::{action::{legal_actions,Action},card::{sample::{self,ids},ZoneType},game::{GameState,Phase},rules};

fn state() -> GameState {
    let mut state=GameState::new_commander(2);
    state.card_db=Some(Arc::new(sample::build_sample_db()));
    state.phase=Phase::PreCombatMain;
    state
}
fn resolve_top(state:&mut GameState) {
    for _ in 0..2 { rules::apply_action(state,&Action::PassPriority); }
}
fn treasures(state:&GameState, player:usize)->Vec<u64> {
    state.permanents_controlled_by(player).into_iter().filter(|id|{
        let inst=&state.objects[id];
        inst.is_token && state.card_db().get(inst.card_def_id).is_some_and(|d|d.name=="Treasure")
    }).collect()
}

#[test]
fn flubs_and_provisioner_resolve_landfall_and_allow_second_land() {
    let mut state=state();
    state.create_card_in_zone(ids::FLUBS_THE_FOOL,0,ZoneType::Battlefield);
    state.create_card_in_zone(ids::TIRELESS_PROVISIONER,0,ZoneType::Battlefield);
    state.create_card_in_zone(ids::TIRELESS_PROVISIONER,1,ZoneType::Battlefield);
    let next=state.create_card_in_zone(ids::FOREST,0,ZoneType::Library);
    let first=state.create_card_in_zone(ids::FOREST,0,ZoneType::Hand);
    assert_eq!(state.land_plays_available(0),2);
    rules::apply_action(&mut state,&Action::PlayLand {object_id:first});
    assert_eq!(state.land_plays_available(0),1);
    assert_eq!(state.pending_triggers.len(),2,"only your landfall and Flubs trigger");
    let order=legal_actions(&state).into_iter().find(|a|matches!(a,Action::OrderTriggers {..})).unwrap();
    rules::apply_action(&mut state,&order);
    assert_eq!(state.stack.len(),2);
    assert!(!legal_actions(&state).iter().any(|a|matches!(a,Action::PlayLand {..})));
    resolve_top(&mut state);
    resolve_top(&mut state);
    assert!(state.stack.is_empty());
    assert_eq!(state.phase,Phase::PreCombatMain);
    assert!(state.players[0].hand.contains(&next),"Flubs draws when your hand is empty");
    let tokens=treasures(&state,0);
    assert_eq!(tokens.len(),1);
    assert!(treasures(&state,1).is_empty());
    let def=state.card_db().get(state.objects[&tokens[0]].card_def_id).unwrap();
    assert!(def.is_artifact()&&!def.is_creature());
    assert_eq!(def.toughness,None);
    assert!(legal_actions(&state).contains(&Action::PlayLand {object_id:next}));
    rules::apply_action(&mut state,&Action::PlayLand {object_id:next});
    assert_eq!(state.land_plays_available(0),0);
}

fn provisioner_treasure() -> (GameState,u64,u64) {
    let mut state=state();
    state.create_card_in_zone(ids::TIRELESS_PROVISIONER,0,ZoneType::Battlefield);
    let land=state.create_card_in_zone(ids::FOREST,0,ZoneType::Hand);
    rules::apply_action(&mut state,&Action::PlayLand {object_id:land});
    resolve_top(&mut state);
    let token=treasures(&state,0)[0];
    (state,token,land)
}

#[test]
fn treasure_sacrifices_immediately_for_chosen_color() {
    let (mut state,token,_)=provisioner_treasure();
    let mana=legal_actions(&state).into_iter().filter(|a|matches!(a,Action::ActivateManaAbility {object_id,..} if *object_id==token)).collect::<Vec<_>>();
    assert_eq!(mana.len(),5);
    let red=Action::ActivateManaAbility {object_id:token,ability_index:3};
    assert!(mana.contains(&red));
    rules::apply_action(&mut state,&red);
    assert_eq!(state.players[0].mana_pool.red,1);
    assert!(state.stack.is_empty());
    assert!(!state.objects.contains_key(&token));
    rules::apply_action(&mut state,&red);
    assert_eq!(state.players[0].mana_pool.red,1);
}

#[test]
fn auto_pay_uses_treasure_only_if_needed_and_consumes_it() {
    let (mut state,token,land)=provisioner_treasure();
    let exploration=state.create_card_in_zone(ids::EXPLORATION,0,ZoneType::Hand);
    let spell=Action::CastSpell {object_id:exploration,targets:vec![]};
    let mut spare=state.clone();
    rules::apply_action(&mut spare,&spell);
    assert!(spare.objects[&land].tapped);
    assert!(spare.battlefield.contains(&token),"prefer renewable mana to Treasure");
    state.objects.get_mut(&land).unwrap().tapped=true;
    assert!(legal_actions(&state).contains(&spell));
    rules::apply_action(&mut state,&spell);
    assert!(!state.objects.contains_key(&token));
    assert!(state.stack.iter().any(|e|matches!(&e.source,mtg_gto::game::StackSource::Spell(id) if *id==exploration)));
    assert_eq!(state.players[0].mana_pool.total(),0);
}
