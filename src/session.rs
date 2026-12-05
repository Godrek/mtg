//! Shared goldfish session, independent of terminal rendering.
mod strict;
pub use strict::{StrictError, StrictSession};

use std::collections::HashMap;
use std::sync::Arc;

use crate::action::{legal_actions, Action};
use crate::card::{sample, CardDef, CardType, ObjectId};
use crate::game::{CardDatabase, GameState, Target};
use crate::rules;
use crate::strategy::{GoldfishStrategy, Strategy};

// ---------------------------------------------------------------------------
// Zone navigation model
// ---------------------------------------------------------------------------

/// The zones the player can navigate between.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Zone {
    Hand,
    Battlefield,
    CommandZone,
    Graveyard,
    Exile,
    Stack,
    Actions,
}

pub const ZONE_ORDER: &[Zone] = &[
    Zone::Hand,
    Zone::Battlefield,
    Zone::CommandZone,
    Zone::Stack,
    Zone::Graveyard,
    Zone::Exile,
    Zone::Actions,
];

/// The current UI interaction mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiMode {
    /// Normal browsing — navigate zones and cards.
    Browse,
    /// Picking an action from the action list.
    ActionSelect,
    /// Game is over.
    GameOver,
}

// ---------------------------------------------------------------------------
// Startup menu state
// ---------------------------------------------------------------------------

/// A selectable deck entry for the startup menu.
#[derive(Debug, Clone)]
pub struct DeckOption {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub const DECK_OPTIONS: &[DeckOption] = &[
    DeckOption {
        key: "kinnan",
        label: "Kinnan, Bonder Prodigy",
        description: "Simic infinite mana combo",
    },
    DeckOption {
        key: "ashcoat",
        label: "Ashcoat of the Shadow Swarm",
        description: "Mono-black rats",
    },
    DeckOption {
        key: "brimaz",
        label: "Brimaz, King of Oreskos",
        description: "Mono-white tokens",
    },
    DeckOption {
        key: "flubs",
        label: "Flubs, the Fool",
        description: "Mono-red storm",
    },
    DeckOption {
        key: "thrun",
        label: "Thrun, Last Troll",
        description: "Mono-green voltron",
    },
];

/// Persistent state for the startup menu.
pub struct MenuState {
    pub cursor: usize,
}

impl MenuState {
    pub fn new() -> Self {
        MenuState { cursor: 0 }
    }

    pub fn move_up(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_down(&mut self) {
        if self.cursor + 1 < DECK_OPTIONS.len() {
            self.cursor += 1;
        }
    }

    pub fn selected_preset(&self) -> &'static str {
        DECK_OPTIONS[self.cursor].key
    }
}

/// Shared goldfish application state.
pub struct App {
    pub state: GameState,
    pub db: CardDatabase,
    pub goldfish: GoldfishStrategy,
    pub actions_taken: u32,
    pub undo_stack: Vec<GameState>,
    undo_action_counts: Vec<u32>,
    pub action_log: Vec<String>,

    // UI state
    pub mode: UiMode,
    pub active_zone: Zone,
    /// Per-zone selection index.
    pub zone_cursors: HashMap<Zone, usize>,
    /// Cached legal actions for current game state.
    pub cached_actions: Vec<Action>,
    /// Log messages shown in the status area.
    pub status_log: Vec<String>,

    pub should_quit: bool,
}

const MAX_TURNS: u32 = 20;
const MAX_ACTIONS: u32 = 10_000;

impl App {
    pub fn new(state: GameState, db: CardDatabase) -> Self {
        let cached_actions = if state.game_over { Vec::new() } else { legal_actions(&state) };
        let mut zone_cursors = HashMap::new();
        for &z in ZONE_ORDER {
            zone_cursors.insert(z, 0);
        }
        App {
            state,
            db,
            goldfish: GoldfishStrategy,
            actions_taken: 0,
            undo_stack: Vec::new(),
            undo_action_counts: Vec::new(),
            action_log: Vec::new(),

            mode: UiMode::Browse,
            active_zone: Zone::Hand,
            zone_cursors,
            cached_actions,
            status_log: vec!["Game started. WASD to navigate, Space to act, Q to quit.".into()],

            should_quit: false,
        }
    }

    /// Number of items in the given zone.
    pub fn zone_len(&self, zone: Zone) -> usize {
        match zone {
            Zone::Hand => self.state.players[0].hand.len(),
            Zone::Battlefield => self.state.permanents_controlled_by(0).len(),
            Zone::CommandZone => self.state.players[0].command_zone.len(),
            Zone::Graveyard => self.state.players[0].graveyard.len(),
            Zone::Exile => self.state.players[0].exile.len(),
            Zone::Stack => self.state.stack.len(),
            Zone::Actions => self.cached_actions.len(),
        }
    }

    pub fn cursor(&self) -> usize {
        *self.zone_cursors.get(&self.active_zone).unwrap_or(&0)
    }

    pub fn set_cursor(&mut self, val: usize) {
        let len = self.zone_len(self.active_zone);
        let clamped = if len == 0 { 0 } else { val.min(len - 1) };
        self.zone_cursors.insert(self.active_zone, clamped);
    }

    pub fn refresh_actions(&mut self) {
        self.cached_actions = if self.state.game_over { Vec::new() } else { legal_actions(&self.state) };
        let len = self.cached_actions.len();
        if len > 0 {
            let cur = *self.zone_cursors.get(&Zone::Actions).unwrap_or(&0);
            self.zone_cursors.insert(Zone::Actions, cur.min(len - 1));
        } else {
            self.zone_cursors.insert(Zone::Actions, 0);
        }
    }

    /// Choices made through legacy action DTOs that also suspend the opt-in session.
    pub fn action_chooser(&self) -> usize {
        self.state.pending_tutor.as_ref().filter(|_| self.state.rules_v2.is_some())
            .map_or(self.state.priority_player, |tutor| tutor.controller)
    }

    /// Auto-advance: handle goldfish turns and auto-pass situations.
    pub fn auto_advance(&mut self) {
        let mut passes = 0;
        while !self.state.game_over
            && self.state.turn_number <= MAX_TURNS
            && self.actions_taken < MAX_ACTIONS
            && passes < 200
        {
            if self.state.rules_v2.as_ref().is_some_and(|execution| execution.is_pending()) {
                break;
            }
            // Fast-forward entire opponent turn without calling legal_actions().
            if self.state.active_player != 0 && self.state.rules_v2.is_none() {
                let ff = rules::fast_forward_goldfish_turn(&mut self.state);
                self.actions_taken += ff;
                passes += ff as usize;
                continue;
            }

            let player = self.state.priority_player;
            let actions = legal_actions(&self.state);

            if self.state.rules_v2.is_some()
                && (self.state.pending_tutor.is_some() || actions.iter().any(|action| matches!(action,
                    Action::OrderTriggers { .. } | Action::ChooseReplacementOrder { .. } | Action::Discard { .. })))
            {
                break;
            }
            if actions.is_empty()
                || (actions.len() == 1 && actions[0] == Action::PassPriority)
            {
                rules::apply_action(&mut self.state, &Action::PassPriority);
                self.actions_taken += 1;
                passes += 1;
                continue;
            }

            if player != 0 {
                let action = self.goldfish.choose_action(&self.state, player);
                rules::apply_action(&mut self.state, &action);
                self.actions_taken += 1;
                passes += 1;
                continue;
            }

            break;
        }

        self.refresh_actions();

        if self.state.game_over {
            self.mode = UiMode::GameOver;
            let msg = match self.state.winner {
                Some(0) => format!("YOU WIN on turn {}!", self.state.turn_number),
                Some(_) => format!("You lost on turn {}.", self.state.turn_number),
                None => "Draw (turn limit reached).".into(),
            };
            self.status_log.push(msg);
        }
    }

    /// Execute the chosen action index.
    pub fn execute_action(&mut self, idx: usize) {
        if self.state.game_over || idx >= self.cached_actions.len()
            || self.state.rules_v2.as_ref().is_some_and(|execution| execution.is_pending())
        {
            return;
        }

        let action = self.cached_actions[idx].clone();
        let desc = format_action_rich(&self.state, &action, self.state.card_db());

        self.undo_stack.push(self.state.clone());
        self.undo_action_counts.push(self.actions_taken);

        self.action_log.push(format!(
            "T{} {:?}: {}",
            self.state.turn_number, self.state.phase, desc
        ));

        self.status_log.push(format!("> {}", desc));

        rules::apply_action(&mut self.state, &action);
        self.actions_taken += 1;

        if !self.state.rules_v2.as_ref().is_some_and(|execution| execution.is_pending()) {
            rules::check_state_based_actions(&mut self.state);
        }

        self.auto_advance();

        if !self.state.game_over {
            self.mode = UiMode::Browse;
        }
    }

    /// Submit one explicit resolution choice as its own undoable command.
    pub fn respond_decision(
        &mut self,
        revision: u32,
        actor: usize,
        answer: rules::decision::Answer,
    ) -> Result<(), rules::decision::Error> {
        let checkpoint = self.state.clone();
        rules::respond_decision(&mut self.state, revision, actor, answer)?;
        self.undo_stack.push(checkpoint);
        self.undo_action_counts.push(self.actions_taken);
        self.actions_taken += 1;
        self.action_log.push(format!("Player {} answered a resolution choice", actor + 1));
        self.auto_advance();
        Ok(())
    }

    pub fn undo(&mut self) {
        if let Some(mut prev) = self.undo_stack.pop() {
            if let (Some(current), Some(checkpoint)) = (&self.state.rules_v2, &mut prev.rules_v2) {
                let mut restored = current.clone();
                if restored.restore_checkpoint(current.revision(), checkpoint.clone()).is_err() {
                    self.undo_stack.push(prev);
                    return;
                }
                *checkpoint = restored;
            }
            self.state = prev;
            if let Some(last) = self.action_log.pop() {
                self.status_log.push(format!("Undid: {}", last));
            }
            self.actions_taken = self.undo_action_counts.pop().unwrap_or(0);
            self.mode = UiMode::Browse;
            self.refresh_actions();
        } else {
            self.status_log.push("Nothing to undo.".into());
        }
    }

    /// Find actions relevant to the currently selected object in the current zone.
    pub fn actions_for_selected(&self) -> Vec<usize> {
        let zone = self.active_zone;
        let cursor = self.cursor();

        let obj_id: Option<ObjectId> = match zone {
            Zone::Hand => self.state.players[0].hand.get(cursor).copied(),
            Zone::Battlefield => {
                let perms = self.state.permanents_controlled_by(0);
                perms.get(cursor).copied()
            }
            Zone::CommandZone => self.state.players[0].command_zone.get(cursor).copied(),
            Zone::Graveyard => self.state.players[0].graveyard.get(cursor).copied(),
            _ => None,
        };

        let Some(oid) = obj_id else {
            return Vec::new();
        };

        self.cached_actions
            .iter()
            .enumerate()
            .filter(|(_, a)| action_involves_object(a, oid))
            .map(|(i, _)| i)
            .collect()
    }
}

/// Check if an action involves a specific object.
pub fn action_involves_object(action: &Action, oid: ObjectId) -> bool {
    match action {
        Action::PlayLand { object_id }
        | Action::CastSpell { object_id, .. }
        | Action::CastCommander { object_id, .. }
        | Action::ActivateManaAbility { object_id, .. }
        | Action::ActivateAbility { object_id, .. }
        | Action::ActivateLoyalty { object_id, .. }
        | Action::CastFromGraveyard { object_id, .. }
        | Action::Discard { object_id }
        | Action::MulliganBottomCard { object_id } => *object_id == oid,
        Action::DeclareAttackers { attackers } => attackers.contains(&oid),
        Action::Equip { equipment_id, target_id } => {
            *equipment_id == oid || *target_id == oid
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub fn get_selected_object(app: &App) -> Option<ObjectId> {
    let cursor = app.cursor();
    match app.active_zone {
        Zone::Hand => app.state.players[0].hand.get(cursor).copied(),
        Zone::Battlefield => {
            let perms = app.state.permanents_controlled_by(0);
            perms.get(cursor).copied()
        }
        Zone::CommandZone => app.state.players[0].command_zone.get(cursor).copied(),
        Zone::Graveyard => app.state.players[0].graveyard.get(cursor).copied(),
        Zone::Exile => app.state.players[0].exile.get(cursor).copied(),
        _ => None,
    }
}

pub fn card_name(state: &GameState, obj_id: ObjectId, db: &CardDatabase) -> String {
    state.objects.get(&obj_id)
        .and_then(|inst| db.get(inst.card_def_id))
        .map(|d| d.name.clone())
        .unwrap_or_else(|| format!("obj#{}", obj_id))
}

pub fn format_card_type(def: &CardDef) -> String {
    def.card_types.iter().map(|t| match t {
        CardType::Creature => "Creature",
        CardType::Instant => "Instant",
        CardType::Sorcery => "Sorcery",
        CardType::Enchantment => "Enchantment",
        CardType::Artifact => "Artifact",
        CardType::Land => "Land",
        CardType::Planeswalker => "Planeswalker",
    }).collect::<Vec<_>>().join(" ")
}

pub fn format_card_in_hand(state: &GameState, db: &CardDatabase, oid: ObjectId) -> String {
    let inst = &state.objects[&oid];
    let Some(def) = db.get(inst.card_def_id) else {
        return format!("obj#{}", oid);
    };

    let cost = def.mana_cost.as_ref()
        .map(|c| format!(" {}", c))
        .unwrap_or_default();

    let type_str = format_card_type(def);

    let stats = if def.is_creature() {
        format!(" {}/{}", def.power.unwrap_or(0), def.toughness.unwrap_or(0))
    } else {
        String::new()
    };

    format!("{}{} - {}{}", def.name, cost, type_str, stats)
}

pub fn format_card_on_battlefield(state: &GameState, db: &CardDatabase, oid: ObjectId) -> String {
    let inst = &state.objects[&oid];
    let Some(def) = db.get(inst.card_def_id) else {
        return format!("obj#{}", oid);
    };

    let mut parts = vec![def.name.clone()];

    if def.is_creature() {
        let p = state.effective_power(oid);
        let t = state.effective_toughness(oid);
        parts.push(format!("{}/{}", p, t));
        if inst.damage_marked > 0 {
            parts.push(format!("[{} dmg]", inst.damage_marked));
        }
        if inst.plus_counters != 0 {
            parts.push(format!("+{} counters", inst.plus_counters));
        }
    }

    if inst.tapped {
        parts.push("(T)".into());
    }
    if inst.summoning_sick && def.is_creature() {
        parts.push("(sick)".into());
    }

    parts.join(" ")
}

pub fn format_stack_entry(state: &GameState, entry: &crate::game::StackEntry, db: &CardDatabase) -> String {
    match &entry.source {
        crate::game::StackSource::TargetedActivation { source, operation, .. } => format!("{operation:?}: {}", card_name(state, source.id, db)),
        crate::game::StackSource::Spell(obj_id) => {
            let name = card_name(state, *obj_id, db);
            format!("Spell: {}", name)
        }
        crate::game::StackSource::ActivatedAbility { source_id, ability_index } => {
            let name = card_name(state, *source_id, db);
            format!("Ability: {} #{}", name, ability_index)
        }
        crate::game::StackSource::TriggeredAbility { source_id, ability_index } => {
            let name = card_name(state, *source_id, db);
            format!("Trigger: {} #{}", name, ability_index)
        }
    }
}

pub fn format_mana_pool(pool: &crate::mana::ManaPool) -> String {
    let mut parts = Vec::new();
    if pool.white > 0 { parts.push(format!("{}W", pool.white)); }
    if pool.blue > 0 { parts.push(format!("{}U", pool.blue)); }
    if pool.black > 0 { parts.push(format!("{}B", pool.black)); }
    if pool.red > 0 { parts.push(format!("{}R", pool.red)); }
    if pool.green > 0 { parts.push(format!("{}G", pool.green)); }
    if pool.colorless > 0 { parts.push(format!("{}C", pool.colorless)); }
    parts.join(" ")
}

pub fn format_action_short(state: &GameState, action: &Action, db: &CardDatabase) -> String {
    match action {
        Action::PassPriority => "Pass priority".into(),
        Action::PlayLand { object_id } => {
            format!("Play land: {}", card_name(state, *object_id, db))
        }
        Action::CastSpell { object_id, targets } => {
            let name = card_name(state, *object_id, db);
            let tgt = format_targets(state, targets, db);
            if tgt.is_empty() {
                format!("Cast: {}", name)
            } else {
                format!("Cast: {} -> {}", name, tgt)
            }
        }
        Action::CastCommander { object_id, targets } => {
            let name = card_name(state, *object_id, db);
            let tgt = format_targets(state, targets, db);
            if tgt.is_empty() {
                format!("Cast cmdr: {}", name)
            } else {
                format!("Cast cmdr: {} -> {}", name, tgt)
            }
        }
        Action::ActivateManaAbility { object_id, ability_index } => {
            let db = state.card_db();
            let name = card_name(state, *object_id, db);
            match state.effective_mana_abilities(*object_id).into_iter()
                .find(|(index, _)| index == ability_index).map(|(_, ability)| ability) {
                Some(crate::card::ManaAbility::TapSacrificeForColor(color)) => {
                    format!("Tap and sacrifice {name} for {{{color}}}")
                }
                Some(ability) => format!("Tap: {name} ({ability:?})"),
                None => format!("Tap: {name} (?)"),
            }
        }
        Action::ActivateAbility { object_id, ability_index, targets } => {
            let name = card_name(state, *object_id, db);
            let tgt = format_targets(state, targets, db);
            if tgt.is_empty() {
                format!("Activate: {} #{}", name, ability_index)
            } else {
                format!("Activate: {} #{} -> {}", name, ability_index, tgt)
            }
        }
        Action::DeclareAttackers { attackers } => {
            if attackers.is_empty() {
                "Attack: none".into()
            } else {
                let names: Vec<String> = attackers.iter().map(|&id| {
                    card_name(state, id, db)
                }).collect();
                format!("Attack: [{}]", names.join(", "))
            }
        }
        Action::DeclareBlockers { blocks } => {
            if blocks.is_empty() {
                "Block: none".into()
            } else {
                format!("Block with {} creatures", blocks.len())
            }
        }
        Action::Discard { object_id } => {
            format!("Discard: {}", card_name(state, *object_id, db))
        }
        Action::MulliganKeep => "Keep hand".into(),
        Action::MulliganMulligan => "Mulligan".into(),
        Action::MulliganBottomCard { object_id } => {
            format!("Bottom: {}", card_name(state, *object_id, db))
        }
        Action::ChooseTutorTarget { card_id } => {
            let name = db.get(*card_id)
                .map(|d| d.name.as_str())
                .unwrap_or("?");
            format!("Tutor: {}", name)
        }
        Action::ActivateLoyalty { object_id, ability_index } => {
            let name = card_name(state, *object_id, db);
            format!("Loyalty: {} #{}", name, ability_index)
        }
        Action::Equip { equipment_id, target_id } => {
            format!("Equip {} -> {}", card_name(state, *equipment_id, db), card_name(state, *target_id, db))
        }
        Action::CastFromGraveyard { object_id, .. } => {
            format!("Flashback: {}", card_name(state, *object_id, db))
        }
        Action::OrderTriggers { ordering } => format!("Order {} triggers", ordering.len()),
        Action::ChooseReplacementOrder { ordering } => format!("Order {} replacements", ordering.len()),
        Action::OrderDamageAssignment { .. } => "Assign damage".into(),
        Action::Concede => "Concede".into(),
        Action::ActivateMacro { combo_id } => format!("Combo #{}", combo_id),
        Action::EndTurn => "End turn".into(),
        Action::PlayLandFromGraveyard { object_id } => {
            let name = state.card_db().get(state.objects[object_id].card_def_id)
                .map(|d| d.name.as_str()).unwrap_or("?");
            format!("Play from GY: {}", name)
        }
    }
}

pub fn format_action_rich(state: &GameState, action: &Action, db: &CardDatabase) -> String {
    format_action_short(state, action, db)
}

pub fn format_targets(state: &GameState, targets: &[Target], db: &CardDatabase) -> String {
    if targets.is_empty() {
        return String::new();
    }
    let descs: Vec<String> = targets.iter().map(|t| match t {
        Target::Player(p) => {
            if *p == 0 { "You".into() } else { "Goldfish".into() }
        }
        Target::Object(id) => card_name(state, *id, db),
    }).collect();
    descs.join(", ")
}

// ---------------------------------------------------------------------------
// Deck loading
// ---------------------------------------------------------------------------

fn get_arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

/// Resolve a preset name to (deck, optional commander, is_commander).
fn resolve_preset(preset: &str) -> (Vec<crate::card::CardId>, Option<crate::card::CardId>, bool) {
    match preset {
        "red" => (sample::red_aggro_deck(), None, false),
        "green" => (sample::green_stompy_deck(), None, false),
        "brimaz" => {
            let (d, c) = sample::brimaz_commander_deck();
            (d, Some(c), true)
        }
        "ashcoat" => {
            let (d, c) = sample::ashcoat_commander_deck();
            (d, Some(c), true)
        }
        "flubs" => {
            let (mut d, c) = sample::flubs_commander_deck();
            // Flubs returns the 99-card mainboard with the commander separate.
            // setup_commander_game extracts the commander from the full list.
            d.push(c);
            (d, Some(c), true)
        }
        "thrun" => {
            let (d, c) = sample::thrun_commander_deck();
            (d, Some(c), true)
        }
        _ => {
            let (d, c, _) = sample::kinnan_commander_deck();
            (d, Some(c), true)
        }
    }
}

/// Build a GameState + CardDatabase from resolved deck components.
fn build_game(deck: Vec<crate::card::CardId>, commander: Option<crate::card::CardId>, is_commander: bool, db: CardDatabase) -> (GameState, CardDatabase) {
    let db_arc = Arc::new(db.clone());
    let state = if is_commander {
        let mut s = GameState::new_commander(2);
        s.card_db = Some(db_arc);
        let cmd = commander.unwrap();
        rules::setup_commander_game(&mut s, &deck, &deck, cmd, cmd);
        s
    } else {
        let mut s = GameState::new(2);
        s.card_db = Some(db_arc);
        rules::setup_game(&mut s, &deck, &deck);
        s
    };
    (state, db)
}

/// Load a game from a preset name (used by the menu selection flow).
pub fn load_preset(preset: &str) -> (GameState, CardDatabase) {
    let db = sample::build_sample_db();
    let (deck, commander, is_commander) = resolve_preset(preset);
    build_game(deck, commander, is_commander, db)
}

/// The exact library and commander used by a selectable Commander preset.
pub fn commander_preset_roster(preset: &str) -> Option<(Vec<crate::card::CardId>, crate::card::CardId)> {
    if !DECK_OPTIONS.iter().any(|option| option.key == preset) {
        return None;
    }
    let (deck, commander, _) = resolve_preset(preset);
    Some((deck, commander?))
}

/// Start a reproducible opt-in Commander game, including opening hands and mulligans.
pub fn load_rules_v2_preset(preset: &str, seed: u32) -> Option<(GameState, CardDatabase)> {
    let (deck, commander) = commander_preset_roster(preset)?;
    let db = sample::build_sample_db();
    let mut state = GameState::new_commander(2);
    state.card_db = Some(Arc::new(db.clone()));
    state.rules_v2 = Some(Default::default());
    state.rules_rng = u64::from(seed);
    rules::setup_commander_game(&mut state, &deck, &deck, commander, commander);
    Some((state, db))
}

pub fn load_game(args: &[String]) -> (GameState, CardDatabase) {
    let deck_path = get_arg(args, "--deck");
    let preset = get_arg(args, "--preset").unwrap_or_else(|| "kinnan".to_string());

    let db = sample::build_sample_db();

    let (deck, commander, is_commander) = if let Some(path) = deck_path {
        let path = std::path::Path::new(&path);
        match crate::deck_import::import_deck_from_file(path, &db) {
            Ok(decklist) => {
                let commander = if !decklist.commanders.is_empty() {
                    Some(decklist.commanders[0].card_id)
                } else {
                    None
                };
                let deck = decklist.expand();
                (deck, commander, commander.is_some())
            }
            Err(e) => {
                eprintln!("Error loading deck: {}", e);
                std::process::exit(1);
            }
        }
    } else {
        resolve_preset(&preset)
    };

    build_game(deck, commander, is_commander, db)
}

