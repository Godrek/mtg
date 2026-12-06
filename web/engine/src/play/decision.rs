//! An isolated resolution branch. Only the local pilot can answer its requests.
use super::{saves, WebSession};
use mtg_gto::{
    game::GameState,
    rules::decision::{Answer, Execution, Program},
    session::App,
};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct DecisionBranch {
    fork: WebSession,
    execution: Execution,
    history: Vec<(GameState, Execution)>,
}

#[wasm_bindgen]
impl WebSession {
    pub fn decision_branch(&self, revision: u32) -> Result<DecisionBranch, JsValue> {
        if revision != self.revision || self.ended() || self.app.state.rules_v2.is_some() {
            return Err("Unavailable session revision".into());
        }
        let game = self.app.state.clone();
        let db = game.card_db().clone();
        Ok(DecisionBranch {
            fork: WebSession {
                app: App::new(game, db),
                revision: 0,
            },
            execution: Execution::default(),
            history: Vec::new(),
        })
    }
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    fingerprint: String,
    game: String,
    execution: Execution,
}

// The built-in corpus and resolution schema are shared on both targets.
pub(super) fn fingerprint() -> String {
    env!("RULES_FINGERPRINT").to_owned()
}

#[wasm_bindgen]
impl DecisionBranch {
    pub fn revision(&self) -> u32 {
        self.execution.revision()
    }
    pub fn start(&mut self, revision: u32, fixture: u32) -> Result<(), JsValue> {
        let program = Program::fixture(fixture).ok_or("Unknown fixture")?;
        let previous = (self.fork.app.state.clone(), self.execution.clone());
        self.execution
            .start(&mut self.fork.app.state, revision, 0, program)
            .map_err(|e| format!("{e:?}"))?;
        self.history.push(previous);
        Ok(())
    }
    pub fn request(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.execution.view(&self.fork.app.state, 0))
            .map_err(|e| e.to_string().into())
    }
    pub fn respond(&mut self, revision: u32, answer: &str) -> Result<(), JsValue> {
        let answer: Answer = serde_json::from_str(answer).map_err(|e| e.to_string())?;
        let previous = (self.fork.app.state.clone(), self.execution.clone());
        self.execution
            .respond(&mut self.fork.app.state, revision, 0, answer)
            .map_err(|e| format!("{e:?}"))?;
        self.history.push(previous);
        Ok(())
    }
    pub fn undo(&mut self, revision: u32) -> Result<(), JsValue> {
        if revision != self.revision() {
            return Err("Stale revision".into());
        }
        let (game, execution) = self.history.last().ok_or("No checkpoint")?;
        self.execution
            .restore_checkpoint(revision, execution.clone())
            .map_err(|e| format!("{e:?}"))?;
        self.fork.app.state = game.clone();
        self.history.pop();
        Ok(())
    }
    pub fn snapshot(&self) -> Result<String, JsValue> {
        serde_json::to_string(&Snapshot {
            version: 1,
            fingerprint: fingerprint(),
            game: saves::encode(&self.fork)?,
            execution: self.execution.clone(),
        })
        .map_err(|e| e.to_string().into())
    }
    pub fn restore(raw: &str) -> Result<DecisionBranch, JsValue> {
        if raw.len() > 4 * 1024 * 1024 {
            return Err("Snapshot too large".into());
        }
        let saved: Snapshot = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        if saved.version != 1 || saved.fingerprint != fingerprint() {
            return Err("Unknown decision snapshot".into());
        }
        let fork = saves::decode(&saved.game)?;
        if fork.app.state.rules_v2.is_some() || !saved.execution.is_fixture_boundary(0) {
            return Err("Invalid continuation".into());
        }
        Ok(Self {
            fork,
            execution: saved.execution,
            history: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r1_branch_checkpoint_and_replay() {
        let session = WebSession::new("brimaz").unwrap();
        let mut branch = session.decision_branch(0).unwrap();
        let initial = branch.snapshot().unwrap();
        for (fixture, pick) in [(1, 0), (2, 1), (3, 4)] {
            branch.start(branch.revision(), fixture).unwrap();
            let pending = branch.snapshot().unwrap();
            let request = branch.execution.view(&branch.fork.app.state, 0).unwrap();
            let answer = serde_json::to_string(&request.options[pick]).unwrap();
            let mut restored = DecisionBranch::restore(&pending).unwrap();
            assert_eq!(branch.request().unwrap(), restored.request().unwrap());
            restored.respond(restored.revision(), &answer).unwrap();
            branch.respond(branch.revision(), &answer).unwrap();
            assert_eq!(
                serde_json::to_value(&branch.fork.app.state).unwrap(),
                serde_json::to_value(&restored.fork.app.state).unwrap()
            );
            let before = branch.revision();
            branch.undo(before).unwrap();
            assert_eq!(branch.revision(), before + 1);
            assert_eq!(
                branch
                    .execution
                    .view(&branch.fork.app.state, 0)
                    .unwrap()
                    .options,
                request.options
            );
            branch.respond(branch.revision(), &answer).unwrap();
        }
        let game = &branch.fork.app.state;
        assert_eq!(game.players[0].mana_pool.green, 1);
        assert_eq!(
            session.app.state.players[0].hand.len(),
            game.players[0].hand.len() + 1
        );
        if let Ok(dir) = std::env::var("MTG_R1_PARITY_DIR") {
            std::fs::write(std::path::Path::new(&dir).join("initial.json"), initial).unwrap();
            std::fs::write(
                std::path::Path::new(&dir).join("native.json"),
                branch.snapshot().unwrap(),
            )
            .unwrap();
        }
    }
}

#[wasm_bindgen]
impl WebSession {
    /// Opt in at game creation. The regular worker and constructor keep legacy play.
    #[wasm_bindgen(js_name = newRulesV2)]
    pub fn new_rules_v2(preset: &str, seed: u32) -> Result<WebSession, JsValue> {
        let (state, db) =
            mtg_gto::session::load_rules_v2_preset(preset, seed).ok_or("Unknown Commander deck")?;
        let mut app = App::new(state, db);
        app.auto_advance();
        Ok(Self { app, revision: 0 })
    }

    #[wasm_bindgen(js_name = fromRulesV2Save)]
    pub fn from_rules_v2_save(raw: &str) -> Result<WebSession, JsValue> {
        let game = saves::decode(raw)?;
        if game.app.state.rules_v2.is_none() {
            return Err("Expected a Rules V2 save".into());
        }
        Ok(game)
    }

    #[wasm_bindgen(js_name = decisionRequest)]
    pub fn decision_request(&self, viewer: usize) -> Result<String, JsValue> {
        let state = &self.app.state;
        let request = state.rules_v2.as_ref().and_then(|e| e.view(state, viewer));
        serde_json::to_string(&request).map_err(|e| e.to_string().into())
    }

    /// Some choices (trigger ordering and library searches) use the action interface.
    #[wasm_bindgen(js_name = actionRequest)]
    pub fn action_request(&self, actor: usize) -> Result<String, JsValue> {
        let state = &self.app.state;
        let actions: Vec<_> = if state.rules_v2.is_some()
            && !self.ended()
            && self.app.action_chooser() == actor
            && !state.rules_v2.as_ref().is_some_and(|e| e.is_pending())
        {
            self.app
                .cached_actions
                .iter()
                .enumerate()
                .map(|(id, a)| super::action_view(state, id, a))
                .collect()
        } else {
            Vec::new()
        };
        serde_json::to_string(&actions).map_err(|e| e.to_string().into())
    }

    #[wasm_bindgen(js_name = applyForActor)]
    pub fn apply_for_actor(
        &mut self,
        revision: u32,
        actor: usize,
        id: usize,
    ) -> Result<String, JsValue> {
        if self.app.state.rules_v2.is_none() {
            return Err("Expected a Rules V2 session".into());
        }
        self.apply_for_actor_checked(revision, actor, id)
            .map_err(JsValue::from_str)?;
        self.view()
    }

    /// Accept the index into this actor's displayed options, keeping object IDs in Rust.
    #[wasm_bindgen(js_name = respondDecision)]
    pub fn respond_decision(
        &mut self,
        session_revision: u32,
        decision_revision: u32,
        actor: usize,
        index: usize,
    ) -> Result<String, JsValue> {
        self.answer_checked(session_revision, decision_revision, actor, index)
            .map_err(JsValue::from_str)?;
        self.view()
    }
}

impl WebSession {
    pub(super) fn answer_checked(
        &mut self,
        session_revision: u32,
        decision_revision: u32,
        actor: usize,
        index: usize,
    ) -> Result<(), &'static str> {
        if session_revision != self.revision {
            return Err("Stale session");
        }
        let next_revision = self
            .revision
            .checked_add(1)
            .ok_or("Session revision exhausted")?;
        let state = &self.app.state;
        let request = state
            .rules_v2
            .as_ref()
            .and_then(|e| e.view(state, actor))
            .ok_or("No decision available to this actor")?;
        if request.revision != decision_revision {
            return Err("Stale decision");
        }
        let answer = request
            .options
            .get(index)
            .ok_or("Invalid decision option")?
            .clone();
        self.app
            .respond_decision(decision_revision, actor, answer)
            .map_err(|_| "Decision rejected")?;
        self.revision = next_revision;
        Ok(())
    }
}

#[cfg(test)]
mod gameplay_tests {
    use super::*;
    use crate::play::saves;
    use mtg_gto::{
        card::{sample, ZoneType},
        game::Phase,
    };

    #[test]
    fn r2_gameplay_checkpoint_and_replay() {
        let db = sample::build_sample_db();
        let mut state = GameState::new_commander(2);
        state.card_db = Some(std::sync::Arc::new(db.clone()));
        state.phase = Phase::PreCombatMain;
        state.rules_v2 = Some(Execution::default());
        state.create_card_in_zone(sample::ids::TIRELESS_PROVISIONER, 0, ZoneType::Battlefield);
        state.create_card_in_zone(sample::ids::FOREST, 0, ZoneType::Hand);
        let mut game = WebSession {
            app: App::new(state, db),
            revision: 0,
        };
        let save = |game: &WebSession| saves::encode(game).unwrap();
        let initial = save(&game);
        let land = game
            .game_view()
            .actions
            .into_iter()
            .find(|a| a.kind == "land")
            .unwrap();
        game.apply_checked(0, land.id).unwrap();
        for _ in 0..4 {
            if game.game_view().decision_chooser.is_some() {
                break;
            }
            let pass = game
                .game_view()
                .actions
                .into_iter()
                .find(|a| a.kind == "pass")
                .unwrap();
            game.apply_checked(game.revision, pass.id).unwrap();
        }
        let pending = save(&game);
        let denied = game.decision_request(1).unwrap();
        assert_eq!(denied, "null");
        assert_eq!(game.game_view().decision_chooser, Some(0));
        let mut tampered: serde_json::Value = serde_json::from_str(&pending).unwrap();
        tampered["state"]["rules_events"][0]["actor"] = 99.into();
        assert!(saves::decode(&tampered.to_string()).is_err());
        let mut tampered: serde_json::Value = serde_json::from_str(&pending).unwrap();
        let captured = tampered["state"]["stack_effects"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .next()
            .unwrap();
        *captured = serde_json::json!({"DrawCards":{"count":1}});
        assert!(saves::decode(&tampered.to_string()).is_err());
        assert!(game.game_view().actions.is_empty());
        let mut game = saves::decode(&pending).unwrap();
        let request = game
            .app
            .state
            .rules_v2
            .as_ref()
            .unwrap()
            .view(&game.app.state, 0)
            .unwrap();
        let choice = request
            .labels
            .iter()
            .position(|label| label == "Treasure")
            .unwrap();
        let revision = game.revision;
        let before_invalid = save(&game);
        assert!(game.apply_checked(revision, 0).is_err());
        assert!(game
            .answer_checked(revision, request.revision, 1, choice)
            .is_err());
        assert!(game
            .answer_checked(revision, request.revision, 0, usize::MAX)
            .is_err());
        assert_eq!(save(&game), before_invalid);
        game.answer_checked(revision, request.revision, 0, choice)
            .unwrap();
        assert!(game
            .game_view()
            .battlefield
            .iter()
            .any(|c| c.name == "Treasure"));
        let mut tampered: serde_json::Value = serde_json::from_str(&save(&game)).unwrap();
        tampered["generated_cards"][0]["mana_abilities"] = serde_json::json!([]);
        assert!(saves::decode(&tampered.to_string()).is_err());
        game.undo_checked(game.revision).unwrap();
        let replay = game
            .app
            .state
            .rules_v2
            .as_ref()
            .unwrap()
            .view(&game.app.state, 0)
            .unwrap();
        assert_eq!(replay.options, request.options);
        assert!(replay.revision > request.revision);
        assert!(game
            .answer_checked(revision, request.revision, 0, choice)
            .is_err());
        game.answer_checked(game.revision, replay.revision, 0, choice)
            .unwrap();
        if let Ok(dir) = std::env::var("MTG_R2_PARITY_DIR") {
            let opening = WebSession::new_rules_v2("flubs", 431).unwrap();
            for (name, value) in [
                ("opening.json", save(&opening)),
                ("initial.json", initial),
                ("pending.json", pending),
                ("native.json", save(&game)),
            ] {
                std::fs::write(std::path::Path::new(&dir).join(name), value).unwrap();
            }
        }
    }
}
