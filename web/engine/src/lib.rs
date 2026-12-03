//! Browser bindings and compatibility probe for the existing Rust engine.
mod play;
pub use play::WebSession;
use mtg_gto::{
    action::{legal_actions, Action},
    card::{sample, ZoneType},
    game::{GameState, Phase},
    rules,
};
use serde::Serialize;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

#[derive(Debug, Serialize)]
struct ProbeResult {
    opening_hand: usize,
    commander_count: usize,
    kept_hand: bool,
    phase_after_keeps: String,
    land_moved_to_battlefield: bool,
    remaining_land_plays: u32,
}

fn run_probe() -> Result<ProbeResult, String> {
    let db = Arc::new(sample::build_sample_db());
    let (deck, commander, _) = sample::kinnan_commander_deck();
    let mut state = GameState::new_commander(2);
    state.card_db = Some(Arc::clone(&db));

    // Use the normal (unseeded) setup to exercise browser entropy as well.
    rules::setup_commander_game(&mut state, &deck, &deck, commander, commander);
    let opening_hand = state.players[0].hand.len();
    let commander_count = state.players[0].command_zone.len();
    if opening_hand != 7 || commander_count != 1 || state.phase != Phase::Mulligan {
        return Err("unexpected Commander opening state".into());
    }

    for player in 0..2 {
        if state.priority_player != player || !legal_actions(&state).contains(&Action::MulliganKeep) {
            return Err("keep-hand action unavailable".into());
        }
        rules::apply_action(&mut state, &Action::MulliganKeep);
        if !state.players[player].mulligan_decided {
            return Err("keep-hand action did not change game state".into());
        }
    }
    if state.phase == Phase::Mulligan || state.players[0].hand.len() != opening_hand {
        return Err("game did not advance correctly after both keeps".into());
    }

    // A separate deterministic rules fixture checks a real zone-changing action.
    let mut fixture = GameState::new_commander(2);
    fixture.card_db = Some(db);
    fixture.phase = Phase::PreCombatMain;
    fixture.players[0].land_plays_remaining = 1;
    let forest = fixture.create_card_in_zone(sample::ids::FOREST, 0, ZoneType::Hand);
    let play = Action::PlayLand { object_id: forest };
    if !legal_actions(&fixture).contains(&play) {
        return Err("Forest was not a legal land play".into());
    }
    rules::apply_action(&mut fixture, &play);
    rules::check_state_based_actions(&mut fixture);
    let land_moved_to_battlefield =
        fixture.battlefield.contains(&forest) && !fixture.players[0].hand.contains(&forest);
    let remaining_land_plays = fixture.players[0].land_plays_remaining;
    if !land_moved_to_battlefield || remaining_land_plays != 0 {
        return Err("land play did not update zones and land allowance".into());
    }

    Ok(ProbeResult {
        opening_hand,
        commander_count,
        kept_hand: state.players[0].mulligan_decided,
        phase_after_keeps: format!("{:?}", state.phase),
        land_moved_to_battlefield,
        remaining_land_plays,
    })
}

#[wasm_bindgen]
pub fn smoke_test() -> Result<String, JsValue> {
    let result = run_probe().map_err(|err| JsValue::from_str(&err))?;
    serde_json::to_string(&result).map_err(|err| JsValue::from_str(&err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_engine_supports_probe() {
        let result = run_probe().expect("engine probe failed");
        assert_eq!(result.opening_hand, 7);
        assert_eq!(result.commander_count, 1);
        assert!(result.kept_hand);
        assert!(result.land_moved_to_battlefield);
        assert_eq!(result.remaining_land_plays, 0);
    }
}
