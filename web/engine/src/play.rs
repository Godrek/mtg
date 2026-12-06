use mtg_gto::{
    action::Action,
    card::ObjectId,
    game::{GameState, Target},
    session::{self, App},
};
use serde::Serialize;
mod decks;
mod decision;
mod saves;
#[cfg(test)]
mod r4_replay;
use wasm_bindgen::prelude::*;

#[derive(Serialize)]
struct CardView {
    id: ObjectId,
    name: String,
    kind: String,
    cost: String,
    oracle: String,
    stats: String,
    tapped: bool,
    sick: bool,
    damage: u32,
    counters: i32,
    loyalty: Option<u32>,
    attached_to: Option<ObjectId>,
    token: bool,
}

#[derive(Serialize)]
struct ActionView {
    id: usize,
    label: String,
    kind: String,
    objects: Vec<ObjectId>,
}

#[derive(Serialize)]
struct GameView {
    revision: u32,
    decision_chooser: Option<usize>,
    action_chooser: usize,
    turn: u32,
    phase: String,
    active_player: usize,
    priority_player: usize,
    life: i32,
    opponent_life: i32,
    mana: String,
    land_plays: u32,
    commander_tax: u32,
    library: usize,
    hand: Vec<CardView>,
    battlefield: Vec<CardView>,
    opponent_battlefield: Vec<CardView>,
    command: Vec<CardView>,
    graveyard: Vec<CardView>,
    exile: Vec<CardView>,
    stack: Vec<String>,
    actions: Vec<ActionView>,
    log: Vec<String>,
    can_undo: bool,
    finished: bool,
    outcome: String,
}

fn card(state: &GameState, id: ObjectId, on_board: bool) -> Option<CardView> {
    let inst = state.objects.get(&id)?;
    let def = state.card_db().get(inst.card_def_id)?;
    let stats = if def.is_creature() {
        if on_board {
            format!("{}/{}", state.effective_power(id), state.effective_toughness(id))
        } else {
            format!("{}/{}", def.power.unwrap_or(0), def.toughness.unwrap_or(0))
        }
    } else { String::new() };
    Some(CardView {
        id, name: def.name.clone(), kind: session::format_card_type(def),
        cost: def.mana_cost.as_ref().map(ToString::to_string).unwrap_or_default(),
        oracle: def.oracle_text.clone(), stats,
        tapped: on_board && inst.tapped,
        sick: on_board && def.is_creature() && inst.summoning_sick,
        damage: if on_board { inst.damage_marked } else { 0 },
        counters: if on_board { inst.plus_counters - inst.minus_counters } else { 0 },
        loyalty: if on_board && def.card_types.contains(&mtg_gto::card::CardType::Planeswalker) {
            Some(inst.loyalty_counters)
        } else { None },
        attached_to: inst.attached_to, token: inst.is_token,
    })
}

fn cards(state: &GameState, ids: &[ObjectId], on_board: bool) -> Vec<CardView> {
    ids.iter().filter_map(|&id| card(state, id, on_board)).collect()
}

fn object_label(state: &GameState, id: ObjectId) -> String {
    format!("{} #{}", session::card_name(state, id, state.card_db()), id)
}

fn targets_label(state: &GameState, targets: &[Target]) -> String {
    targets.iter().map(|t| match t {
        Target::Object(id) => object_label(state, *id),
        Target::Player(0) => "You".into(),
        Target::Player(_) => "Opponent".into(),
    }).collect::<Vec<_>>().join(", ")
}

fn action_view(state: &GameState, id: usize, action: &Action) -> ActionView {
    let mut objects = Vec::new();
    let kind = match action {
        Action::PassPriority => "pass",
        Action::EndTurn => "end_turn",
        Action::MulliganKeep => "keep",
        Action::MulliganMulligan => "mulligan",
        Action::Concede => "concede",
        Action::PlayLand { object_id } | Action::PlayLandFromGraveyard { object_id } => {
            objects.push(*object_id); "land"
        }
        Action::CastSpell { object_id, targets } | Action::CastCommander { object_id, targets }
        | Action::CastFromGraveyard { object_id, targets } => {
            objects.push(*object_id);
            for target in targets { if let Target::Object(id) = target { objects.push(*id); } }
            "cast"
        }
        Action::ActivateAbility { object_id, targets, .. } => {
            objects.push(*object_id);
            for target in targets { if let Target::Object(id) = target { objects.push(*id); } }
            "ability"
        }
        Action::ActivateManaAbility { object_id, .. } | Action::ActivateLoyalty { object_id, .. } => {
            objects.push(*object_id); "ability"
        }
        Action::Discard { object_id } | Action::MulliganBottomCard { object_id } => {
            objects.push(*object_id); "choose_card"
        }
        Action::DeclareAttackers { attackers } => { objects.extend(attackers); "attack" }
        Action::DeclareBlockers { blocks } => {
            for (blocker, attacker) in blocks { objects.extend([*blocker, *attacker]); }
            "block"
        }
        Action::Equip { equipment_id, target_id } => {
            objects.extend([*equipment_id, *target_id]); "ability"
        }
        Action::OrderDamageAssignment { attacker, assignment } => {
            objects.push(*attacker);
            for (target, _) in assignment { objects.push(*target); }
            "choice"
        }
        Action::OrderTriggers { ordering } | Action::ChooseReplacementOrder { ordering } => {
            for (source, _) in ordering { objects.push(*source); }
            "choice"
        }
        Action::ChooseTutorTarget { .. } | Action::ActivateMacro { .. } => "choice",
    };
    // Fully specify every target and ordering; duplicate copies remain distinguishable.
    let base = session::format_action_rich(state, action, state.card_db());
    let label = match action {
        Action::CastSpell { object_id, targets } | Action::CastCommander { object_id, targets }
        | Action::CastFromGraveyard { object_id, targets } => {
            let verb = match action {
                Action::CastCommander { .. } => "Cast commander",
                Action::CastFromGraveyard { .. } => "Cast from graveyard",
                _ => "Cast",
            };
            format!("{}: {}{}", verb, object_label(state, *object_id),
                if targets.is_empty() { String::new() } else { format!(" → {}", targets_label(state, targets)) })
        }
        Action::ActivateAbility { object_id, ability_index, targets } => {
            format!("Activate {} ability #{}{}", object_label(state, *object_id), ability_index + 1,
                if targets.is_empty() { String::new() } else { format!(" → {}", targets_label(state, targets)) })
        }
        Action::DeclareAttackers { attackers } => {
            if attackers.is_empty() { "Attack with none".into() } else {
                format!("Attack with {}", attackers.iter().map(|id| object_label(state,*id)).collect::<Vec<_>>().join(", "))
            }
        }
        Action::DeclareBlockers { blocks } => {
            if blocks.is_empty() { "Block with none".into() } else {
                blocks.iter().map(|(b,a)| format!("{} blocks {}",object_label(state,*b),object_label(state,*a))).collect::<Vec<_>>().join("; ")
            }
        }
        Action::OrderTriggers { ordering } | Action::ChooseReplacementOrder { ordering } => {
            format!("{}: {}", base, ordering.iter().map(|(s,i)| format!("{} #{}",object_label(state,*s),i+1)).collect::<Vec<_>>().join(" → "))
        }
        Action::OrderDamageAssignment { attacker, assignment } => {
            format!("{}: {}", object_label(state,*attacker), assignment.iter().map(|(t,n)|format!("{} damage to {}",n,object_label(state,*t))).collect::<Vec<_>>().join(", "))
        }
        Action::Equip { equipment_id, target_id } => format!("Equip {} → {}",object_label(state,*equipment_id),object_label(state,*target_id)),
        _ if !objects.is_empty() => format!("{} [#{}]", base, objects[0]),
        _ => base,
    };
    let needs_auto_pay=mtg_gto::rules::action_payment_cost(state,action)
        .is_some_and(|cost|!state.players[state.priority_player].mana_pool.can_pay(&cost));
    let label=if needs_auto_pay {format!("Auto-pay & {}",label)} else {label};
    ActionView { id, label, kind: kind.into(), objects }
}

#[wasm_bindgen]
pub struct WebSession {
    app: App,
    revision: u32,
}

impl WebSession {
    fn ended(&self) -> bool {
        self.app.state.game_over || self.app.state.turn_number > 20 || self.app.actions_taken >= 10_000
    }

    fn game_view(&self) -> GameView {
        let app = &self.app;
        let state = &app.state;
        let p = &state.players[0];
        let finished = self.ended();
        let outcome = if state.game_over {
            match state.winner { Some(0) => "You win", Some(_) => "You lose", None => "Draw" }
        } else if finished { "Session limit reached" } else { "" };
        GameView {
            action_chooser: app.action_chooser(),
            decision_chooser: state.rules_v2.as_ref().filter(|e| e.is_pending()).map(|e| e.chooser()),
            revision: self.revision, turn: state.turn_number, phase: format!("{:?}",state.phase),
            active_player: state.active_player, priority_player: state.priority_player,
            life: p.life, opponent_life: state.players[1].life, mana: session::format_mana_pool(&p.mana_pool),
            land_plays: state.land_plays_available(0), commander_tax: p.commander_tax, library: p.library.len(),
            hand: cards(state, &p.hand, false), battlefield: cards(state,&state.permanents_controlled_by(0),true),
            opponent_battlefield: cards(state,&state.permanents_controlled_by(1),true),
            command: cards(state,&p.command_zone,false), graveyard: cards(state,&p.graveyard,false),
            exile: cards(state,&p.exile,false),
            stack: state.stack.iter().map(|entry| {
                let label = session::format_stack_entry(state,entry,state.card_db());
                if entry.targets.is_empty() { label } else { format!("{} → {}",label,targets_label(state,&entry.targets)) }
            }).collect(),
            actions: if finished || app.action_chooser() != 0 || state.rules_v2.as_ref().is_some_and(|e| e.is_pending()) { Vec::new() } else {
                app.cached_actions.iter().enumerate().map(|(id,a)|action_view(state,id,a)).collect()
            },
            log: app.action_log.iter().rev().take(100).cloned().collect(),
            can_undo: !app.undo_stack.is_empty(), finished, outcome: outcome.into(),
        }
    }
    fn apply_checked(&mut self, revision: u32, id: usize) -> Result<(), &'static str> {
        self.apply_for_actor_checked(revision, 0, id)
    }
    fn apply_for_actor_checked(&mut self, revision: u32, actor: usize, id: usize) -> Result<(), &'static str> {
        if revision != self.revision { return Err("Stale action; refresh state"); }
        if self.ended() || self.app.action_chooser() != actor { return Err("No player action available"); }
        if self.app.state.rules_v2.as_ref().is_some_and(|e| e.is_pending()) { return Err("Resolution decision pending"); }
        if id >= self.app.cached_actions.len() { return Err("Invalid action"); }
        let next = self.revision.checked_add(1).ok_or("Session revision exhausted")?;
        self.app.execute_action(id);
        self.revision = next;
        Ok(())
    }
    fn undo_checked(&mut self, revision: u32) -> Result<(), &'static str> {
        if revision != self.revision { return Err("Stale undo; refresh state"); }
        if self.app.undo_stack.is_empty() { return Err("Nothing to undo"); }
        let next = self.revision.checked_add(1).ok_or("Session revision exhausted")?;
        self.app.undo();
        self.revision = next;
        Ok(())
    }
}

#[wasm_bindgen]
impl WebSession {
    #[wasm_bindgen(constructor)]
    pub fn new(preset: &str) -> Result<WebSession, JsValue> {
        if !session::DECK_OPTIONS.iter().any(|d|d.key == preset) {
            return Err(JsValue::from_str("Unknown deck"));
        }
        let (state, db) = session::load_preset(preset);
        let mut app = App::new(state, db);
        app.auto_advance();
        Ok(Self { app, revision: 0 })
    }
    pub fn view(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.game_view()).map_err(|err| JsValue::from_str(&err.to_string()))
    }
    pub fn apply(&mut self, revision: u32, id: usize) -> Result<String, JsValue> {
        self.apply_checked(revision,id).map_err(JsValue::from_str)?;
        self.view()
    }
    pub fn undo(&mut self, revision: u32) -> Result<String, JsValue> {
        self.undo_checked(revision).map_err(JsValue::from_str)?;
        self.view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mtg_gto::{card::{sample, ZoneType}, game::Phase};
    use std::sync::Arc;

    #[test]
    fn all_presets_start_with_legal_opening() {
        for deck in session::DECK_OPTIONS {
            let game = WebSession::new(deck.key).unwrap();
            let view = game.game_view();
            assert_eq!(view.hand.len(), 7, "{}",deck.key);
            assert_eq!(view.command.len(), 1, "{}: player command zone", deck.key);
            assert_eq!(view.library, 92, "{}: player library after drawing seven", deck.key);
            assert_eq!(game.app.state.players[1].command_zone.len(), 1, "{}: opponent command zone", deck.key);
            assert_eq!(game.app.state.players[1].library.len(), 92, "{}: opponent library", deck.key);
            assert!(view.actions.iter().any(|a|a.kind=="keep"), "{}: keep action", deck.key);
        }
    }
    #[test]
    fn commander_auto_pay_uses_untapped_lands_and_undo_restores_them() {
        let db=sample::build_sample_db();
        let mut state=GameState::new_commander(2);
        state.card_db=Some(Arc::new(db.clone()));
        state.phase=Phase::Draw;
        let commander=state.create_card_in_zone(sample::ids::FLUBS_THE_FOOL,0,ZoneType::Command);
        state.players[0].commander_card_id=Some(sample::ids::FLUBS_THE_FOOL);
        state.players[0].commander_object_id=Some(commander);
        let sources=[
            state.create_card_in_zone(sample::ids::TROPICAL_ISLAND,0,ZoneType::Battlefield),
            state.create_card_in_zone(sample::ids::MOUNTAIN,0,ZoneType::Battlefield),
            state.create_card_in_zone(sample::ids::FOREST,0,ZoneType::Battlefield),
        ];
        let spare=state.create_card_in_zone(sample::ids::PLAINS,0,ZoneType::Battlefield);
        let mut game=WebSession {app:App::new(state,db),revision:0};
        assert!(!game.game_view().actions.iter().any(|a|a.kind=="cast"&&a.objects.contains(&commander)));
        let pass=game.game_view().actions.iter().find(|a|a.kind=="pass").unwrap().id;
        game.apply_checked(0,pass).unwrap();
        let view=game.game_view();
        assert_eq!(view.phase,"PreCombatMain");
        let cast=view.actions.iter().find(|a|a.kind=="cast"&&a.objects.contains(&commander)).expect("commander can be auto-paid");
        assert!(cast.label.starts_with("Auto-pay & Cast commander"));
        assert_eq!(game.app.state.players[0].mana_pool.total(),0);
        game.apply_checked(view.revision,cast.id).unwrap();
        assert!(game.app.state.players[0].command_zone.is_empty());
        assert!(sources.iter().all(|id|game.app.state.objects[id].tapped));
        assert!(!game.app.state.objects[&spare].tapped);
        let revision=game.revision;
        game.undo_checked(revision).unwrap();
        assert!(game.app.state.players[0].command_zone.contains(&commander));
        assert!(sources.iter().all(|id|!game.app.state.objects[id].tapped));
        assert_eq!(game.app.state.players[0].mana_pool.total(),0);
        assert!(game.game_view().actions.iter().any(|a|a.kind=="cast"&&a.objects.contains(&commander)));
    }
    #[test]
    fn exploration_updates_web_action_list_and_undo() {
        let db=sample::build_sample_db();
        let mut state=GameState::new_commander(2);
        state.card_db=Some(Arc::new(db.clone()));
        state.phase=Phase::PreCombatMain;
        let first=state.create_card_in_zone(sample::ids::FOREST,0,ZoneType::Hand);
        let second=state.create_card_in_zone(sample::ids::FOREST,0,ZoneType::Hand);
        let exploration=state.create_card_in_zone(sample::ids::EXPLORATION,0,ZoneType::Hand);
        let mut game=WebSession {app:App::new(state,db),revision:0};
        fn execute(game: &mut WebSession, action: Action) {
            let index=game.app.cached_actions.iter().position(|a|*a==action).expect("legal action");
            let revision=game.revision;
            game.apply_checked(revision,index).unwrap();
        }
        execute(&mut game,Action::PlayLand {object_id:first});
        assert_eq!(game.game_view().land_plays,0);
        execute(&mut game,Action::CastSpell {object_id:exploration,targets:vec![]});
        for _ in 0..8 {
            if game.app.state.battlefield.contains(&exploration) {break;}
            execute(&mut game,Action::PassPriority);
        }
        let view=game.game_view();
        assert!(view.battlefield.iter().any(|c|c.id==exploration));
        assert_eq!(view.land_plays,1);
        assert!(view.actions.iter().any(|a|a.kind=="land"&&a.objects.contains(&second)));
        execute(&mut game,Action::PlayLand {object_id:second});
        assert_eq!(game.game_view().land_plays,0);
        let revision=game.revision;
        game.undo_checked(revision).unwrap();
        assert_eq!(game.game_view().land_plays,1);
        assert!(game.game_view().actions.iter().any(|a|a.kind=="land"&&a.objects.contains(&second)));
    }
    #[test]
    fn action_and_undo_restore_exact_state_and_reject_stale_action() {
        let db=sample::build_sample_db();
        let mut state=GameState::new_commander(2);
        state.card_db=Some(Arc::new(db.clone()));
        state.phase=Phase::PreCombatMain;
        state.players[0].land_plays_remaining=1;
        let forest=state.create_card_in_zone(sample::ids::FOREST,0,ZoneType::Hand);
        let mut game=WebSession { app:App::new(state,db),revision:0 };
        let before=game.game_view();
        let id=before.actions.iter().find(|a|a.kind=="land").unwrap().id;
        game.apply_checked(0,id).unwrap();
        assert!(game.game_view().battlefield.iter().any(|c|c.id==forest));
        assert_eq!(game.game_view().land_plays,0);
        assert!(game.apply_checked(0,id).is_err());
        game.undo_checked(1).unwrap();
        let after=game.game_view();
        assert_eq!(after.land_plays,1);
        assert!(after.hand.iter().any(|c|c.id==forest));
        assert!(after.battlefield.is_empty());
        assert!(after.log.is_empty());
        assert_eq!(game.app.actions_taken,0);
    }
}
