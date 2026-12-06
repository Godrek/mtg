//! Versioned browser-local snapshots. Keep the JSON opaque to JavaScript so
//! 64-bit card IDs (including generated tokens) are never rounded.
use super::WebSession;
use mtg_gto::{card::{sample, CardDef, ZoneType}, game::{GameState, GameFormat, Phase, StackSource}, session::App};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};
use wasm_bindgen::prelude::*;

const VERSION: u32 = 1;
const MAX_SAVE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fingerprint: Option<String>,
    #[serde(default)]
    revision: u32,
    state: GameState,
    generated_cards: Vec<CardDef>,
    actions_taken: u32,
    action_log: Vec<String>,
}

pub(super) fn encode(game: &WebSession) -> Result<String,String> {
    let state = &game.app.state;
    if state.combo_registry.is_some() { return Err("Combo registry saves are not supported in M2.".into()); }
    let base = sample::build_sample_db();
    let mut generated_cards: Vec<_> = state.card_db().cards.values().filter(|def|base.get(def.id).is_none()).cloned().collect();
    generated_cards.sort_by_key(|card| card.id);
    let v2 = state.rules_v2.is_some();
    let snapshot=Snapshot {
        version: if v2 { 2 } else { VERSION },
        fingerprint: v2.then(super::decision::fingerprint),
        revision: game.revision, state:state.clone(),generated_cards,
        actions_taken:game.app.actions_taken,action_log:game.app.action_log.clone()};
    let encoded=serde_json::to_string(&snapshot).map_err(|e|e.to_string())?;
    if encoded.len()>MAX_SAVE_BYTES { return Err("Game snapshot exceeds 2 MiB.".into()); }
    Ok(encoded)
}

pub(super) fn decode(raw: &str) -> Result<WebSession,String> {
    if raw.len()>MAX_SAVE_BYTES { return Err("Save exceeds 2 MiB.".into()); }
    let snapshot:Snapshot=serde_json::from_str(raw).map_err(|e|format!("Invalid save: {}",e))?;
    let v2 = snapshot.state.rules_v2.is_some();
    match (snapshot.version, v2, snapshot.fingerprint.as_deref()) {
        (VERSION, false, None) => {}
        (2, true, Some(hash)) if hash == super::decision::fingerprint() => {}
        _ => return Err("Unsupported save version or rules fingerprint.".into()),
    }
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
        if v2 {
            if let Some(expected) = mtg_gto::rules::predefined_artifact_definition(def.id) {
                if serde_json::to_value(&def).ok() != serde_json::to_value(expected).ok() {
                    return Err("Invalid saved artifact token definition.".into());
                }
            }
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
    if v2 && !valid_rules_records(&state) {
        return Err("Invalid saved event or stack payload.".into());
    }
    if !mtg_gto::rules::valid_decision_boundary(&state) {
        return Err("Invalid saved decision continuation.".into());
    }
    let mut app=App::new(state,db);
    app.actions_taken=snapshot.actions_taken;
    app.action_log=snapshot.action_log;
    if app.state.game_over { app.mode=mtg_gto::session::UiMode::GameOver; }
    // Undo history is intentionally session-local in M2.
    Ok(WebSession {app,revision: if v2 { snapshot.revision } else { 0 }})
}

fn valid_rules_records(state: &GameState) -> bool {
    let players = state.players.len();
    if state.rules_order_return.is_some_and(|p| p >= players)
        || state.rules_events.iter().enumerate().any(|(index, event)| {
            if let mtg_gto::events::RulesEventKind::ZoneTransition { before, after } = event.kind {
                let valid_destination = match (event.from, event.to) {
                    (ZoneType::Battlefield, ZoneType::Hand) => {
                        after.controller == after.owner && !after.tapped && before.token == after.token
                    }
                    (ZoneType::Graveyard | ZoneType::Hand | ZoneType::Library | ZoneType::Stack, ZoneType::Battlefield) => {
                        after.controller < players && !before.token && !after.token
                    }
                    _ => false,
                };
                if !valid_destination || before.object.id != event.object || after.object.id != event.object
                    || before.object.generation.checked_add(1) != Some(after.object.generation)
                    || after.object.generation != event.generation || before.object.zone != event.from
                    || after.object.zone != event.to || before.controller >= players || before.owner >= players
                    || after.owner != before.owner { return true; }
            }
            event.id != index as u64 + 1 || event.actor >= players
                || event.batch == 0 || event.batch > event.id || event.object >= state.next_object_id
        }) {
        return false;
    }
    let valid_targets = |targets: &[mtg_gto::game::Target]| targets.iter().all(|target| match target {
        mtg_gto::game::Target::Player(p) => *p < players,
        mtg_gto::game::Target::Object(id) => *id < state.next_object_id,
    });
    // A token can cease to exist before its ability resolves. Its definition stays
    // in the immutable database and the stack retains the ability's effect.
    let valid_ability = |source, index: usize, triggered, captured: Option<&mtg_gto::card::Effect>| {
        let matches = |def: &CardDef| {
            let effect = if triggered {
                def.triggered_abilities.get(index).map(|a| &a.effect)
            } else {
                def.activated_abilities.get(index).map(|a| &a.effect)
                    .or_else(|| def.loyalty_abilities.get(index).map(|a| &a.effect))
            };
            effect.is_some_and(|effect| captured.is_none_or(|saved| saved == effect))
        };
        if let Some(object) = state.objects.get(&source) {
            state.card_db().get(object.card_def_id).is_some_and(matches)
        } else {
            source < state.next_object_id && captured.is_some() && state.card_db().cards.values().any(matches)
        }
    };
    if state.pending_triggers.iter().any(|t| !valid_targets(&t.targets)
        || !valid_ability(t.source_id, t.ability_index, true, t.effect.as_ref())) {
        return false;
    }
    let mut ids = HashSet::new();
    for entry in state.stack.iter().chain(state.resolving_entry.iter()) {
        if entry.id >= state.next_stack_id || !ids.insert(entry.id) || entry.controller >= players
            || !valid_targets(&entry.targets) {
            return false;
        }
        let captured = state.stack_effects.get(&entry.id);
        let valid = match entry.source {
            StackSource::TargetedActivation { source, target, operation } => {
                use mtg_gto::rules::targeting::TargetedOperation;
                let provides = |def: &CardDef| match operation {
                    TargetedOperation::AttachEquipment => def.equip_cost.is_some(),
                    op => def.activated_abilities.iter().any(|a| TargetedOperation::from_effect(&a.effect) == Some(op)),
                };
                captured.is_none() && source.id < state.next_object_id && target.id < state.next_object_id
                    && target.zone == operation.target_zone()
                    && (if operation == TargetedOperation::ReturnSource {
                        entry.targets.is_empty() && source.id == target.id && source.generation == target.generation
                    } else { entry.targets == [mtg_gto::game::Target::Object(target.id)] })
                    && state.objects.get(&target.id).is_none_or(|o| o.zone_change_count >= target.generation)
                    && state.objects.get(&source.id).map_or_else(
                        || state.card_db().cards.values().any(provides),
                        |o| o.zone_change_count >= source.generation && state.card_db().get(o.card_def_id).is_some_and(provides))
            }
            StackSource::Spell(id) => captured.is_none() && state.objects.contains_key(&id),
            StackSource::ActivatedAbility { source_id, ability_index } =>
                valid_ability(source_id, ability_index, false, captured),
            StackSource::TriggeredAbility { source_id, ability_index } =>
                valid_ability(source_id, ability_index, true, captured),
        };
        if !valid { return false; }
    }
    state.stack_effects.keys().all(|id| ids.contains(id))
}

#[wasm_bindgen]
impl WebSession {
    #[wasm_bindgen(js_name = exportSave)]
    pub fn export_save(&self) -> Result<String,JsValue> {
        encode(self).map_err(|e|JsValue::from_str(&e))
    }
    #[wasm_bindgen(js_name = fromSave)]
    pub fn from_save(raw: &str) -> Result<WebSession,JsValue> {
        let session = decode(raw).map_err(|e|JsValue::from_str(&e))?;
        if session.app.state.rules_v2.is_some() {
            return Err("Use fromRulesV2Save for a Rules V2 session".into());
        }
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mtg_gto::card::CardType;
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
