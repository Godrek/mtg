//! Terminal rendering for the shared goldfish session.

use ratatui::{
    backend::TestBackend,
    prelude::*,
    widgets::*,
};
use crate::strategy::Strategy;
pub use crate::session::*;

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

/// Render the startup menu for selecting mode and deck.
pub fn render_menu(f: &mut Frame, menu: &MenuState) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(f.area());

    let inner = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),  // title
            Constraint::Length(3),  // mode
            Constraint::Length(1),  // spacer
            Constraint::Length(2),  // deck label
            Constraint::Min(5),    // deck list
        ])
        .margin(2)
        .split(outer[0]);

    // Title
    let title = Paragraph::new("MTG Commander Goldfish Simulator")
        .alignment(Alignment::Center)
        .style(Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD))
        .block(Block::default().borders(Borders::BOTTOM).border_style(Style::default().fg(Color::DarkGray)));
    f.render_widget(title, inner[0]);

    // Mode (only goldfish for now)
    let mode = Paragraph::new("  Mode: Goldfish Pilot")
        .style(Style::default().fg(Color::Green));
    f.render_widget(mode, inner[1]);

    // Deck label
    let deck_label = Paragraph::new("  Select Commander Deck:")
        .style(Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD));
    f.render_widget(deck_label, inner[3]);

    // Deck list
    let items: Vec<ListItem> = DECK_OPTIONS
        .iter()
        .enumerate()
        .map(|(i, opt)| {
            let selected = i == menu.cursor;
            let marker = if selected { "> " } else { "  " };
            let label_style = if selected {
                Style::default().fg(Color::White).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Gray)
            };
            let line = Line::from(vec![
                Span::styled(marker, Style::default().fg(Color::Cyan)),
                Span::styled(opt.label, label_style),
                Span::styled(format!("  ({})", opt.description), Style::default().fg(Color::DarkGray)),
            ]);
            ListItem::new(line)
        })
        .collect();

    let list = List::new(items)
        .block(Block::default().padding(Padding::new(2, 0, 0, 0)));
    f.render_widget(list, inner[4]);

    // Footer
    let footer = Paragraph::new(" W/S: Navigate | Enter/Space: Select | Q: Quit")
        .style(Style::default().fg(Color::DarkGray))
        .alignment(Alignment::Center);
    f.render_widget(footer, outer[1]);
}

pub fn ui(f: &mut Frame, app: &App) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(6),
        ])
        .split(f.area());

    render_header(f, app, outer[0]);
    render_main(f, app, outer[1]);
    render_status(f, app, outer[2]);
}

fn render_header(f: &mut Frame, app: &App, area: Rect) {
    let phase_str = format!("{:?}", app.state.phase);
    let pool = &app.state.players[0].mana_pool;
    let mana_str = format_mana_pool(pool);

    let opp_life = app.state.players[1].life;

    let header_text = format!(
        " Turn {} | Phase: {} | Life: {} | Opp Life: {} | Mana: {} | Actions: {} ",
        app.state.turn_number,
        phase_str,
        app.state.players[0].life,
        opp_life,
        if mana_str.is_empty() { "empty".into() } else { mana_str },
        app.actions_taken,
    );

    let mode_str = match &app.mode {
        UiMode::Browse => "[BROWSE]",
        UiMode::ActionSelect => "[SELECT ACTION]",
        UiMode::GameOver => "[GAME OVER]",
    };

    let block = Block::default()
        .title(format!(" MTG Goldfish TUI {} ", mode_str))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));

    let text = Paragraph::new(header_text)
        .block(block)
        .style(Style::default().fg(Color::White));

    f.render_widget(text, area);
}

fn render_main(f: &mut Frame, app: &App, area: Rect) {
    let main_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(60),
            Constraint::Percentage(40),
        ])
        .split(area);

    render_zones(f, app, main_cols[0]);
    render_actions(f, app, main_cols[1]);
}

fn render_zones(f: &mut Frame, app: &App, area: Rect) {
    let zone_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(4),
            Constraint::Min(4),
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Length(3),
        ])
        .split(area);

    render_zone_hand(f, app, zone_layout[0]);
    render_zone_battlefield(f, app, zone_layout[1]);
    render_zone_command(f, app, zone_layout[2]);
    render_zone_stack(f, app, zone_layout[3]);
    render_zone_graveyard(f, app, zone_layout[4]);
    render_zone_exile(f, app, zone_layout[5]);
}

fn zone_border_style(app: &App, zone: Zone) -> Style {
    if app.active_zone == zone {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

fn render_zone_hand(f: &mut Frame, app: &App, area: Rect) {
    let hand = &app.state.players[0].hand;
    let cursor = if app.active_zone == Zone::Hand { Some(app.cursor()) } else { None };

    let items: Vec<Line> = hand.iter().enumerate().map(|(i, &oid)| {
        let text = format_card_in_hand(&app.state, &app.db, oid);
        let style = if cursor == Some(i) {
            Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        Line::styled(text, style)
    }).collect();

    let block = Block::default()
        .title(format!(" Hand ({}) ", hand.len()))
        .borders(Borders::ALL)
        .border_style(zone_border_style(app, Zone::Hand));

    let para = Paragraph::new(items)
        .block(block)
        .wrap(Wrap { trim: false });

    f.render_widget(para, area);
}

fn render_zone_battlefield(f: &mut Frame, app: &App, area: Rect) {
    let perms = app.state.permanents_controlled_by(0);
    let cursor = if app.active_zone == Zone::Battlefield { Some(app.cursor()) } else { None };

    let items: Vec<Line> = perms.iter().enumerate().map(|(i, &oid)| {
        let text = format_card_on_battlefield(&app.state, &app.db, oid);
        let style = if cursor == Some(i) {
            Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            let inst = &app.state.objects[&oid];
            if inst.tapped {
                Style::default().fg(Color::DarkGray)
            } else {
                Style::default().fg(Color::Green)
            }
        };
        Line::styled(text, style)
    }).collect();

    let block = Block::default()
        .title(format!(" Battlefield ({}) ", perms.len()))
        .borders(Borders::ALL)
        .border_style(zone_border_style(app, Zone::Battlefield));

    let para = Paragraph::new(items)
        .block(block)
        .wrap(Wrap { trim: false });

    f.render_widget(para, area);
}

fn render_zone_command(f: &mut Frame, app: &App, area: Rect) {
    let cz = &app.state.players[0].command_zone;
    let cursor = if app.active_zone == Zone::CommandZone { Some(app.cursor()) } else { None };

    let items: Vec<Line> = cz.iter().enumerate().map(|(i, &oid)| {
        let name = card_name(&app.state, oid, &app.db);
        let tax = app.state.players[0].commander_tax;
        let text = if tax > 0 {
            format!("{} (tax: {})", name, tax * 2)
        } else {
            name
        };
        let style = if cursor == Some(i) {
            Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Magenta)
        };
        Line::styled(text, style)
    }).collect();

    let block = Block::default()
        .title(format!(" Command Zone ({}) ", cz.len()))
        .borders(Borders::ALL)
        .border_style(zone_border_style(app, Zone::CommandZone));

    let para = Paragraph::new(items)
        .block(block)
        .wrap(Wrap { trim: false });

    f.render_widget(para, area);
}

fn render_zone_stack(f: &mut Frame, app: &App, area: Rect) {
    let stack = &app.state.stack;
    let cursor = if app.active_zone == Zone::Stack { Some(app.cursor()) } else { None };

    let items: Vec<Line> = stack.iter().enumerate().rev().map(|(i, entry)| {
        let desc = format_stack_entry(&app.state, entry, &app.db);
        let style = if cursor == Some(i) {
            Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Red)
        };
        Line::styled(desc, style)
    }).collect();

    let block = Block::default()
        .title(format!(" Stack ({}) ", stack.len()))
        .borders(Borders::ALL)
        .border_style(zone_border_style(app, Zone::Stack));

    let para = Paragraph::new(items)
        .block(block)
        .wrap(Wrap { trim: false });

    f.render_widget(para, area);
}

fn render_zone_graveyard(f: &mut Frame, app: &App, area: Rect) {
    let gy = &app.state.players[0].graveyard;
    let cursor = if app.active_zone == Zone::Graveyard { Some(app.cursor()) } else { None };

    let items: Vec<Line> = gy.iter().enumerate().map(|(i, &oid)| {
        let name = card_name(&app.state, oid, &app.db);
        let style = if cursor == Some(i) {
            Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        Line::styled(name, style)
    }).collect();

    let block = Block::default()
        .title(format!(" Graveyard ({}) ", gy.len()))
        .borders(Borders::ALL)
        .border_style(zone_border_style(app, Zone::Graveyard));

    let para = Paragraph::new(items)
        .block(block)
        .wrap(Wrap { trim: false });

    f.render_widget(para, area);
}

fn render_zone_exile(f: &mut Frame, app: &App, area: Rect) {
    let ex = &app.state.players[0].exile;
    let cursor = if app.active_zone == Zone::Exile { Some(app.cursor()) } else { None };

    let items: Vec<Line> = ex.iter().enumerate().map(|(i, &oid)| {
        let name = card_name(&app.state, oid, &app.db);
        let style = if cursor == Some(i) {
            Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        Line::styled(name, style)
    }).collect();

    let block = Block::default()
        .title(format!(" Exile ({}) ", ex.len()))
        .borders(Borders::ALL)
        .border_style(zone_border_style(app, Zone::Exile));

    let para = Paragraph::new(items)
        .block(block)
        .wrap(Wrap { trim: false });

    f.render_widget(para, area);
}

fn render_actions(f: &mut Frame, app: &App, area: Rect) {
    let action_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(6),
            Constraint::Length(8),
        ])
        .split(area);

    let cursor = if app.active_zone == Zone::Actions || app.mode == UiMode::ActionSelect {
        Some(*app.zone_cursors.get(&Zone::Actions).unwrap_or(&0))
    } else {
        None
    };

    let items: Vec<Line> = app.cached_actions.iter().enumerate().map(|(i, action)| {
        let desc = format_action_short(&app.state, action, &app.db);
        let style = if cursor == Some(i) {
            Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };
        Line::styled(format!(" {} {}", if cursor == Some(i) { ">" } else { " " }, desc), style)
    }).collect();

    let action_border = if app.active_zone == Zone::Actions || app.mode == UiMode::ActionSelect {
        Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let block = Block::default()
        .title(format!(" Actions ({}) ", app.cached_actions.len()))
        .borders(Borders::ALL)
        .border_style(action_border);

    let para = Paragraph::new(items)
        .block(block)
        .wrap(Wrap { trim: false })
        .scroll((cursor.unwrap_or(0).saturating_sub(4) as u16, 0));

    f.render_widget(para, action_layout[0]);

    render_detail_panel(f, app, action_layout[1]);
}

fn render_detail_panel(f: &mut Frame, app: &App, area: Rect) {
    let mut lines: Vec<Line> = Vec::new();

    let selected_oid = get_selected_object(app);
    if let Some(oid) = selected_oid {
        if let Some(inst) = app.state.objects.get(&oid) {
            if let Some(def) = app.db.get(inst.card_def_id) {
                lines.push(Line::styled(
                    def.name.clone(),
                    Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                ));
                let cost_str = def.mana_cost.as_ref()
                    .map(|c| format!("{}", c))
                    .unwrap_or_else(|| "—".into());
                lines.push(Line::styled(
                    format!("{} | {}", format_card_type(def), cost_str),
                    Style::default().fg(Color::Gray),
                ));
                if def.is_creature() {
                    let p = app.state.effective_power(oid);
                    let t = app.state.effective_toughness(oid);
                    lines.push(Line::styled(
                        format!("P/T: {}/{}", p, t),
                        Style::default().fg(Color::Green),
                    ));
                }
                if !def.oracle_text.is_empty() {
                    let text = if def.oracle_text.len() > 80 {
                        format!("{}...", &def.oracle_text[..77])
                    } else {
                        def.oracle_text.clone()
                    };
                    lines.push(Line::styled(text, Style::default().fg(Color::DarkGray)));
                }
            }
        }
    }

    lines.push(Line::styled(
        format!("Library: {} cards", app.state.players[0].library.len()),
        Style::default().fg(Color::Blue),
    ));

    let block = Block::default()
        .title(" Detail ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let para = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false });

    f.render_widget(para, area);
}

fn render_status(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .title(" Log ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let max_lines = area.height.saturating_sub(2) as usize;
    let start = app.status_log.len().saturating_sub(max_lines);
    let items: Vec<Line> = app.status_log[start..].iter().map(|s| {
        Line::styled(s.clone(), Style::default().fg(Color::Gray))
    }).collect();

    let para = Paragraph::new(items)
        .block(block)
        .wrap(Wrap { trim: false });

    f.render_widget(para, area);
}

// ---------------------------------------------------------------------------
// SVG rendering from ratatui Buffer
// ---------------------------------------------------------------------------

/// Render a ratatui Buffer to an SVG string with colored cells.
pub fn buffer_to_svg(buf: &Buffer) -> String {
    let width = buf.area.width as usize;
    let height = buf.area.height as usize;

    let cell_w = 8; // px per character cell
    let cell_h = 16; // px per character cell
    let svg_w = width * cell_w;
    let svg_h = height * cell_h;

    let mut svg = String::new();
    svg.push_str(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}">"#,
        svg_w, svg_h, svg_w, svg_h
    ));
    svg.push('\n');

    // Background
    svg.push_str(&format!(
        "<rect width=\"{}\" height=\"{}\" fill=\"#1e1e2e\"/>",
        svg_w, svg_h
    ));
    svg.push('\n');

    // Style
    svg.push_str("<style>text { font-family: 'Cascadia Code', 'Fira Code', 'JetBrains Mono', 'Consolas', monospace; font-size: 13px; }</style>");
    svg.push('\n');

    for y in 0..height {
        for x in 0..width {
            let cell = &buf[(x as u16, y as u16)];
            let ch = cell.symbol();
            if ch == " " && cell.bg == Color::Reset {
                continue; // skip empty cells for smaller SVG
            }

            let px = x * cell_w;
            let py = y * cell_h;

            // Background rectangle if non-default
            let bg = color_to_css(cell.bg);
            if bg != "transparent" {
                svg.push_str(&format!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{}"/>"#,
                    px, py, cell_w, cell_h, bg
                ));
                svg.push('\n');
            }

            // Character
            if ch != " " {
                let fg = color_to_css_fg(cell.fg);
                let bold = cell.modifier.contains(Modifier::BOLD);
                let weight = if bold { r#" font-weight="bold""# } else { "" };

                // Escape XML entities
                let escaped = match ch {
                    "<" => "&lt;",
                    ">" => "&gt;",
                    "&" => "&amp;",
                    "\"" => "&quot;",
                    "'" => "&apos;",
                    other => other,
                };

                svg.push_str(&format!(
                    r#"<text x="{}" y="{}" fill="{}"{} dominant-baseline="text-before-edge">{}</text>"#,
                    px, py, fg, weight, escaped
                ));
                svg.push('\n');
            }
        }
    }

    svg.push_str("</svg>\n");
    svg
}

fn color_to_css(c: Color) -> &'static str {
    match c {
        Color::Reset => "transparent",
        Color::Black => "#1e1e2e",
        Color::Red => "#f38ba8",
        Color::Green => "#a6e3a1",
        Color::Yellow => "#f9e2af",
        Color::Blue => "#89b4fa",
        Color::Magenta => "#cba6f7",
        Color::Cyan => "#94e2d5",
        Color::Gray => "#a6adc8",
        Color::DarkGray => "#585b70",
        Color::LightRed => "#f38ba8",
        Color::LightGreen => "#a6e3a1",
        Color::LightYellow => "#f9e2af",
        Color::LightBlue => "#89b4fa",
        Color::LightMagenta => "#cba6f7",
        Color::LightCyan => "#94e2d5",
        Color::White => "#cdd6f4",
        _ => "#cdd6f4",
    }
}

fn color_to_css_fg(c: Color) -> &'static str {
    match c {
        Color::Reset => "#cdd6f4",
        _ => color_to_css(c),
    }
}

// ---------------------------------------------------------------------------
// Snapshot generation
// ---------------------------------------------------------------------------

/// Render the current TUI state to an SVG string at the given terminal size.
pub fn render_snapshot(app: &App, cols: u16, rows: u16) -> String {
    let backend = TestBackend::new(cols, rows);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui(f, app)).unwrap();
    let buf = terminal.backend().buffer().clone();
    buffer_to_svg(&buf)
}

/// Scenario descriptor for snapshot generation.
pub struct Scenario {
    pub name: String,
    pub description: String,
}

/// Generate snapshots for a series of game states using the greedy strategy
/// to auto-play actions. Returns (scenario_name, svg_content) pairs.
pub fn generate_snapshots(preset: &str, cols: u16, rows: u16) -> Vec<(Scenario, String)> {
    let args = vec![
        String::new(), // argv[0]
        "--preset".into(),
        preset.into(),
    ];
    let (state, db) = load_game(&args);
    let mut app = App::new(state, db);
    app.auto_advance();

    let mut snapshots = Vec::new();

    // Snapshot 1: Initial game state (opening hand)
    snapshots.push((
        Scenario {
            name: format!("{}_01_opening_hand", preset),
            description: "Opening hand after mulligan decisions".into(),
        },
        render_snapshot(&app, cols, rows),
    ));

    // Snapshot 2: Navigate to battlefield zone
    app.active_zone = Zone::Battlefield;
    snapshots.push((
        Scenario {
            name: format!("{}_02_battlefield_focus", preset),
            description: "Battlefield zone focused".into(),
        },
        render_snapshot(&app, cols, rows),
    ));

    // Snapshot 3: Navigate to actions zone
    app.active_zone = Zone::Actions;
    snapshots.push((
        Scenario {
            name: format!("{}_03_actions_panel", preset),
            description: "Actions panel focused".into(),
        },
        render_snapshot(&app, cols, rows),
    ));

    // Snapshot 4: Select first card in hand (highlight)
    app.active_zone = Zone::Hand;
    app.set_cursor(0);
    snapshots.push((
        Scenario {
            name: format!("{}_04_card_selected", preset),
            description: "First card in hand selected (highlighted)".into(),
        },
        render_snapshot(&app, cols, rows),
    ));

    // Snapshot 5: Play a few actions and show mid-game state
    // Execute up to 5 actions using a greedy approach
    let greedy = crate::strategy::GreedyStrategy;
    for _ in 0..5 {
        if app.state.game_over || app.cached_actions.is_empty() {
            break;
        }
        let action = greedy.choose_action(&app.state, 0);
        if let Some(idx) = app.cached_actions.iter().position(|a| *a == action) {
            app.execute_action(idx);
        } else if !app.cached_actions.is_empty() {
            app.execute_action(0);
        }
    }
    app.active_zone = Zone::Battlefield;
    app.set_cursor(0);
    snapshots.push((
        Scenario {
            name: format!("{}_05_mid_game", preset),
            description: "Mid-game state after several actions".into(),
        },
        render_snapshot(&app, cols, rows),
    ));

    // Snapshot 6: Command zone view (for commander decks)
    app.active_zone = Zone::CommandZone;
    snapshots.push((
        Scenario {
            name: format!("{}_06_command_zone", preset),
            description: "Command zone view".into(),
        },
        render_snapshot(&app, cols, rows),
    ));

    snapshots
}
