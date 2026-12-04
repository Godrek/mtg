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
        if revision != self.revision || self.ended() {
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
fn fingerprint() -> String {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| {
        let mut hash = 0xcbf29ce484222325u64;
        for bytes in [
            include_bytes!("../../../../src/card/sample.rs").as_slice(),
            include_bytes!("../../../../src/rules/decision.rs").as_slice(),
            include_bytes!("../../../../src/rules/resolution.rs").as_slice(),
        ] {
            for byte in bytes {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
            }
        }
        format!("r1-{hash:016x}")
    })
    .clone()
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
        if !saved.execution.is_fixture_boundary(0) {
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
