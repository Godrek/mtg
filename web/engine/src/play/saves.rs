//! Versioned browser-local snapshots. Keep the JSON opaque to JavaScript so
//! 64-bit card IDs (including generated tokens) are never rounded.
use super::WebSession;
use mtg_gto::{card::{sample, CardDef}, game::{GameState, GameFormat, Phase}, session::App};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};
use wasm_bindgen::prelude::*;

const VERSION: u32 = 1;
const MAX_SAVE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    state: GameState,
    generated_cards: Vec<CardDef>,
    actions_taken: u32,
    action_log: Vec<String>,
}

pub(super) fn encode(game: &WebSession) -> Result<String,String> {
    let state = &game.app.state;
    if state.combo_registry.is_some() { return Err("Combo registry saves are not supported in M2.".into()); }
    let base = sample::build_sample_db();
    let generated_cards = state.card_db().cards.values().filter(|def|base.get(def.id).is_none()).cloned().collect();
    let snapshot=Snapshot {version:VERSION,state:state.clone(),generated_cards,
        actions_taken:game.app.actions_taken,action_log:game.app.action_log.clone()};
    let encoded=serde_json::to_string(&snapshot).map_err(|e|e.to_string())?;
    if encoded.len()>MAX_SAVE_BYTES { return Err("Game snapshot exceeds 2 MiB.".into()); }
    Ok(encoded)
}

pub(super) fn decode(raw: &str) -> Result<WebSession,String> {
    if raw.len()>MAX_SAVE_BYTES { return Err("Save exceeds 2 MiB.".into()); }
    let snapshot:Snapshot=serde_json::from_str(raw).map_err(|e|format!("Invalid save: {}",e))?;
    if snapshot.version!=VERSION { return Err("Unsupported save version.".into()); }
    let mut state=snapshot.state;
    if state.format!=GameFormat::Commander || state.players.len()!=2
        || state.active_player>=2 || state.priority_player>=2 || state.turn_number==0
        || state.winner.is_some_and(|p|p>=2) || state.extra_turns.iter().any(|&p|p>=2)
        || state.pending_tutor.as_ref().is_some_and(|p|p.controller>=2)
        || state.pending_triggers.iter().any(|p|p.controller>=2)
        || state.stack.iter().any(|p|p.controller>=2) {
        return Err("Invalid Commander game or player references.".into());
    }
    let mut db=sample::build_sample_db();
    for def in snapshot.generated_cards {
        if def.id & (1u64<<63)==0 || db.get(def.id).is_some() {
            return Err("Invalid or duplicate generated card definition.".into());
        }
        db.insert(def);
    }
    for (&id,obj) in &state.objects {
        if id!=obj.object_id || id>=state.next_object_id || obj.owner>=2 || obj.controller>=2 || db.get(obj.card_def_id).is_none() {
            return Err("Save has invalid object or missing card definition.".into());
        }
    }
    let mut seen=HashSet::new();
    for id in state.battlefield.iter().chain(state.players.iter().flat_map(|p|
        p.library.iter().chain(&p.hand).chain(&p.graveyard).chain(&p.exile).chain(&p.command_zone))) {
        if !state.objects.contains_key(id) || !seen.insert(*id) {
            return Err("Save has a missing or duplicated zone object.".into());
        }
    }
    for p in &state.players {
        if p.commander_damage_received.len()!=2 ||
            p.commander_card_id.is_some_and(|id|db.get(id).is_none()) ||
            p.partner_commander_card_id.is_some_and(|id|db.get(id).is_none()) ||
            p.tutor_targets.iter().any(|&id|db.get(id).is_none()) {
            return Err("Invalid saved commander or tutor data.".into());
        }
    }
    if state.phase==Phase::Mulligan && !state.game_over {
        let p=&state.players[state.priority_player];
        if p.mulligan_decided && p.hand.len()<=7u32.saturating_sub(p.mulligan_count) as usize {
            return Err("Invalid saved mulligan state.".into());
        }
    }
    // Reattach the immutable database and generated token definitions. Serde
    // reconstructs the transient cache; do not advance phases or replay actions.
    state.card_db=Some(Arc::new(db.clone()));
    for player in 0..state.players.len() { state.reconcile_land_plays(player); }
    let mut app=App::new(state,db);
    app.actions_taken=snapshot.actions_taken;
    app.action_log=snapshot.action_log;
    if app.state.game_over { app.mode=mtg_gto::session::UiMode::GameOver; }
    // Undo history is intentionally session-local in M2.
    Ok(WebSession {app,revision:0})
}

#[wasm_bindgen]
impl WebSession {
    #[wasm_bindgen(js_name = exportSave)]
    pub fn export_save(&self) -> Result<String,JsValue> {
        encode(self).map_err(|e|JsValue::from_str(&e))
    }
    #[wasm_bindgen(js_name = fromSave)]
    pub fn from_save(raw: &str) -> Result<WebSession,JsValue> {
        decode(raw).map_err(|e|JsValue::from_str(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mtg_gto::card::{CardType, ZoneType};
    #[test]
    fn save_restores_state_and_generated_card_exactly() {
        let mut game=WebSession::new("brimaz").unwrap();
        let id=(1u64<<63)+17;
        Arc::make_mut(game.app.state.card_db.as_mut().unwrap()).insert(CardDef {
            id,name:"Test Token".into(),card_types:vec![CardType::Creature],
            power:Some(1),toughness:Some(1),..Default::default()
        });
        let object=game.app.state.create_card_in_zone(id,0,ZoneType::Battlefield);
        game.app.state.objects.get_mut(&object).unwrap().is_token=true;
        game.app.state.players[0].life=37;
        game.app.actions_taken=12;
        game.app.action_log.push("Test action".into());
        let raw=encode(&game).unwrap();
        let restored=decode(&raw).unwrap();
        assert_eq!(restored.app.state.objects[&object].card_def_id,id);
        assert_eq!(restored.app.state.card_db().get(id).unwrap().name,"Test Token");
        assert_eq!(restored.app.state.players[0].hand,game.app.state.players[0].hand);
        assert_eq!(restored.app.state.players[0].library,game.app.state.players[0].library);
        assert_eq!(restored.app.state.players[0].life,37);
        assert_eq!(restored.app.actions_taken,12);
        assert_eq!(restored.app.action_log,game.app.action_log);
        assert!(restored.app.undo_stack.is_empty());
    }
    #[test]
    fn land_permission_debt_survives_save_and_legacy_json_loads() {
        let mut game=WebSession::new("flubs").unwrap();
        game.app.state.phase=Phase::PreCombatMain;
        let state=&mut game.app.state;
        let exploration=state.create_card_in_zone(sample::ids::EXPLORATION,0,ZoneType::Battlefield);
        assert!(state.spend_land_play(0));
        assert!(state.spend_land_play(0));
        state.move_object(exploration,ZoneType::Battlefield,ZoneType::Graveyard);
        state.reconcile_land_plays(0);
        let mut restored=decode(&encode(&game).unwrap()).unwrap();
        assert_eq!(restored.app.state.land_play_balance(0),-1);
        restored.app.state.move_object(exploration,ZoneType::Graveyard,ZoneType::Battlefield);
        assert_eq!(restored.app.state.land_plays_available(0),0);
        let mut legacy:serde_json::Value=serde_json::from_str(&encode(&game).unwrap()).unwrap();
        for player in legacy["state"]["players"].as_array_mut().unwrap() {
            player.as_object_mut().unwrap().remove("land_plays_static_bonus");
            player.as_object_mut().unwrap().remove("land_plays_deficit");
        }
        let restored=decode(&legacy.to_string()).unwrap();
        assert_eq!(restored.app.state.land_plays_available(0),0);
    }
    #[test]
    fn rejects_malformed_incompatible_and_missing_objects() {
        assert!(decode("not JSON").is_err());
        let game=WebSession::new("kinnan").unwrap();
        let raw=encode(&game).unwrap();
        let mut snapshot:Snapshot=serde_json::from_str(&raw).unwrap();
        snapshot.version=VERSION+1;
        assert!(decode(&serde_json::to_string(&snapshot).unwrap()).is_err());
        snapshot.version=VERSION;
        snapshot.state.players[0].hand.push(u64::MAX);
        assert!(decode(&serde_json::to_string(&snapshot).unwrap()).is_err());
    }
}
