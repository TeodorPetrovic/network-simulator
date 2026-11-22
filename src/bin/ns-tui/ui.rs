//! Rendering.

use crate::{ApiState, App, Form, Modal, TABS, setup};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Clear, Gauge, List, ListItem, ListState, Paragraph, Row, Table, TableState, Tabs, Wrap};
use serde_json::Value;

const OK: Color = Color::Green;
const BAD: Color = Color::Red;
const WARN: Color = Color::Yellow;
const DIM: Color = Color::DarkGray;

fn block(title: &str) -> Block<'static> {
    Block::default().borders(Borders::ALL).title(format!(" {title} ")).border_style(Style::default().fg(Color::Blue))
}

fn kv<'a>(label: &'a str, value: impl Into<String>, color: Color) -> Line<'a> {
    Line::from(vec![Span::styled(format!("{label:<14}"), Style::default().fg(DIM)), Span::styled(value.into(), Style::default().fg(color))])
}

fn mb(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / 1_048_576.0)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("-")
}

fn highlight() -> Style {
    Style::default().bg(Color::Blue).fg(Color::White).add_modifier(Modifier::BOLD)
}

pub fn draw(frame: &mut Frame, app: &App) {
    let [header, body, footer] = Layout::vertical([Constraint::Length(3), Constraint::Min(5), Constraint::Length(1)]).areas(frame.area());
    let (state_text, state_color) = match &app.snap.api {
        ApiState::Ok => (format!("controller {} {}", app.api.base, app.snap.version), OK),
        ApiState::Auth => ("login required (l)".to_owned(), WARN),
        ApiState::MustChange => ("password change required".to_owned(), WARN),
        ApiState::Down(error) => (format!("controller down: {error}"), BAD),
        ApiState::Unknown => ("connecting...".to_owned(), DIM),
    };
    let tabs = Tabs::new(TABS.iter().enumerate().map(|(i, t)| format!("{} {t}", i + 1)))
        .select(app.tab)
        .highlight_style(highlight())
        .block(block("ns-tui").title_bottom(Line::from(Span::styled(state_text, Style::default().fg(state_color)))));
    frame.render_widget(tabs, header);
    match app.tab {
        0 => overview(frame, app, body),
        1 => runtimes(frame, app, body),
        2 => computes(frame, app, body),
        3 => projects(frame, app, body),
        4 => users(frame, app, body),
        5 => logs(frame, app, body),
        _ => setup_tab(frame, app, body),
    }
    let help = match app.tab {
        1 => "i install missing packages",
        2 => "a add  c connect  d disconnect  x delete  Enter details",
        3 => "Enter details (projects are managed in the web UI)",
        4 => "a add  p change my password  t enable/disable  x delete  Enter details",
        5 => "/ filter  c clear  PgUp/PgDn scroll  G follow",
        6 => "Enter run selected action",
        _ => "r refresh",
    };
    let mut footer_line = format!(" Tab/1-7 switch  j/k move  l login  q quit | {help}");
    if let Some((message, _)) = &app.toast {
        footer_line = format!(" {message}");
    }
    let style = if app.toast.is_some() { Style::default().fg(Color::Black).bg(WARN) } else { Style::default().fg(DIM) };
    frame.render_widget(Paragraph::new(footer_line).style(style), footer);
    match &app.modal {
        Some(Modal::Form(form)) => draw_form(frame, form),
        Some(Modal::Confirm(question, _)) => draw_text(frame, "Confirm", &[question.clone()], 0),
        Some(Modal::Text(title, lines, scroll)) => draw_text(frame, title, lines, *scroll),
        None => {}
    }
}

fn overview(frame: &mut Frame, app: &App, area: Rect) {
    let [top, bottom] = Layout::vertical([Constraint::Length(14), Constraint::Min(4)]).areas(area);
    let [left, right] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(top);
    let service = &app.snap.service;
    let active_color = match service.active.as_str() {
        "active" => OK,
        "failed" => BAD,
        _ => WARN,
    };
    let mut lines = vec![
        kv("Unit", format!("{} ({} scope)", app.unit, app.scope.label()), Color::White),
        kv(
            "State",
            if service.installed { format!("{} ({})", service.active, service.sub) } else { "not installed (Setup tab)".to_owned() },
            if service.installed { active_color } else { WARN },
        ),
        kv("Boot", service.enabled.clone(), Color::White),
        kv("PID", service.pid.to_string(), Color::White),
        kv("Memory", service.memory.map(mb).unwrap_or_else(|| "-".to_owned()), Color::White),
        kv("Since", service.since.clone(), Color::White),
        Line::from(""),
    ];
    let connected = app.snap.computes.iter().filter(|c| c["connected"].as_bool() == Some(true)).count();
    let open = app.snap.projects.iter().filter(|p| p["status"] == "opened").count();
    lines.push(kv("Computes", format!("{connected} connected / {} total", app.snap.computes.len()), Color::White));
    lines.push(kv("Projects", format!("{open} open / {} total", app.snap.projects.len()), Color::White));
    lines.push(kv("Users", app.snap.users.len().to_string(), Color::White));
    match app.snap.wg["public_key"].as_str() {
        Some(key) => lines.push(kv("WireGuard", format!("udp {} key {}…", app.snap.wg["listen_port"], &key[..12.min(key.len())]), OK)),
        None => lines.push(kv("WireGuard", "unavailable", DIM)),
    }
    frame.render_widget(Paragraph::new(lines).block(block("Service")), left);

    let host = &app.snap.monitor["host"];
    let inner = block("Host").inner(right);
    frame.render_widget(block("Host"), right);
    let [cpu_area, mem_area, info_area] = Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Min(1)]).areas(inner);
    let cpu = host["cpu_usage_percent"].as_f64().unwrap_or(0.0);
    frame.render_widget(Gauge::default().ratio((cpu / 100.0).clamp(0.0, 1.0)).label(format!("CPU {cpu:.0}%")).gauge_style(Style::default().fg(OK)), cpu_area);
    let (used, total) = (host["memory_used_bytes"].as_u64().unwrap_or(0), host["memory_total_bytes"].as_u64().unwrap_or(1).max(1));
    frame.render_widget(
        Gauge::default().ratio((used as f64 / total as f64).clamp(0.0, 1.0)).label(format!("RAM {} / {}", mb(used), mb(total))).gauge_style(Style::default().fg(Color::Cyan)),
        mem_area,
    );
    let load = host["load_average"].as_array().map(|l| l.iter().map(|v| format!("{:.2}", v.as_f64().unwrap_or(0.0))).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let facts = &app.facts;
    let info = vec![
        kv("Load", load, Color::White),
        kv("CPUs", host["cpu_count"].to_string(), Color::White),
        kv("Controller", app.snap.monitor["controller"]["memory_rss_bytes"].as_u64().map(mb).unwrap_or_default(), Color::White),
        kv("KVM", if facts.kvm { "accessible" } else { "not accessible" }, if facts.kvm { OK } else { WARN }),
        kv("virbr0", if facts.virbr0 { "present" } else { "missing (NAT node only)" }, if facts.virbr0 { OK } else { DIM }),
        kv("Free disk", facts.free_gb.map(|g| format!("{g:.0} GB at {}", facts.data_dir)).unwrap_or_default(), if facts.free_gb.unwrap_or(0.0) < 20.0 { WARN } else { OK }),
        kv("OS", facts.os.clone(), Color::White),
    ];
    frame.render_widget(Paragraph::new(info), info_area);

    let [procs_area, ports_area] = Layout::horizontal([Constraint::Percentage(68), Constraint::Percentage(32)]).areas(bottom);
    let rows = app.snap.procs.iter().map(|p| {
        Row::new(vec![p.comm.clone(), p.pid.to_string(), format!("{} MB", p.rss_mb), p.etime.clone(), p.args.clone()])
    });
    let table = Table::new(rows, [Constraint::Length(16), Constraint::Length(8), Constraint::Length(9), Constraint::Length(11), Constraint::Min(10)])
        .header(Row::new(vec!["Process", "PID", "RSS", "Uptime", "Command"]).style(Style::default().fg(WARN)))
        .block(block(&format!("Runtime processes ({})", app.snap.procs.len())));
    frame.render_widget(table, procs_area);
    let ports: Vec<ListItem> = app.snap.ports.iter().map(|p| ListItem::new(p.clone())).collect();
    frame.render_widget(List::new(ports).block(block(&format!("Listening ({})", app.snap.ports.len()))), ports_area);
}

fn runtimes(frame: &mut Frame, app: &App, area: Rect) {
    let [top, bottom] = Layout::vertical([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(area);
    let rows = app.tools.iter().map(|tool| {
        let (mark, color) = if tool.ok { ("OK", OK) } else { ("MISSING", BAD) };
        Row::new(vec![
            Cell::from(tool.name),
            Cell::from(mark).style(Style::default().fg(color)),
            Cell::from(tool.version.clone()),
            Cell::from(tool.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()),
            Cell::from(tool.note.clone()),
        ])
    });
    let table = Table::new(rows, [Constraint::Length(20), Constraint::Length(8), Constraint::Percentage(28), Constraint::Percentage(30), Constraint::Min(10)])
        .header(Row::new(vec!["Program", "Status", "Version", "Path", "Note"]).style(Style::default().fg(WARN)))
        .block(block("Programs on this host"));
    frame.render_widget(table, top);
    let mut rows = Vec::new();
    if let Some(object) = app.snap.runtimes.as_object() {
        let mut keys: Vec<_> = object.keys().collect();
        keys.sort();
        for key in keys {
            let info = &object[key];
            let available = info["available"].as_bool() == Some(true);
            let detail = info["version"].as_str().or(info["error"].as_str()).unwrap_or("").to_owned();
            let images = info["image_count"].as_u64().map(|n| format!("{n} images")).unwrap_or_default();
            rows.push(Row::new(vec![
                Cell::from(key.clone()),
                Cell::from(if available { "available" } else { "unavailable" }).style(Style::default().fg(if available { OK } else { BAD })),
                Cell::from(images),
                Cell::from(detail),
            ]));
        }
    }
    let table = Table::new(rows, [Constraint::Length(12), Constraint::Length(13), Constraint::Length(12), Constraint::Min(10)])
        .header(Row::new(vec!["Runtime", "Status", "Images", "Detail (as the controller sees it)"]).style(Style::default().fg(WARN)))
        .block(block("Controller runtimes"));
    frame.render_widget(table, bottom);
}

fn table_tab(frame: &mut Frame, area: Rect, title: &str, header: Vec<&'static str>, widths: Vec<Constraint>, rows: Vec<Row<'static>>, selected: usize) {
    let mut state = TableState::default();
    if !rows.is_empty() {
        state.select(Some(selected.min(rows.len() - 1)));
    }
    let table = Table::new(rows, widths)
        .header(Row::new(header).style(Style::default().fg(WARN)))
        .row_highlight_style(highlight())
        .block(block(title));
    frame.render_stateful_widget(table, area, &mut state);
}

fn yes(value: &Value) -> (String, Style) {
    if value.as_bool() == Some(true) { ("yes".to_owned(), Style::default().fg(OK)) } else { ("no".to_owned(), Style::default().fg(DIM)) }
}

fn computes(frame: &mut Frame, app: &App, area: Rect) {
    if app.snap.api != ApiState::Ok {
        return needs_api(frame, app, area, "Computes");
    }
    let rows = app
        .snap
        .computes
        .iter()
        .map(|c| {
            let (connected, style) = yes(&c["connected"]);
            Row::new(vec![
                Cell::from(text(c, "name").to_owned()),
                Cell::from(text(c, "compute_id").to_owned()),
                Cell::from(format!("{}://{}:{}", text(c, "protocol"), text(c, "host"), c["port"])),
                Cell::from(text(c, "user").to_owned()),
                Cell::from(connected).style(style),
            ])
        })
        .collect();
    table_tab(frame, area, "Computes", vec!["Name", "ID", "Address", "User", "Connected"], vec![Constraint::Length(22), Constraint::Length(30), Constraint::Min(20), Constraint::Length(14), Constraint::Length(10)], rows, app.sel[2]);
}

fn projects(frame: &mut Frame, app: &App, area: Rect) {
    if app.snap.api != ApiState::Ok {
        return needs_api(frame, app, area, "Projects");
    }
    let rows = app
        .snap
        .projects
        .iter()
        .map(|p| {
            let status = text(p, "status").to_owned();
            let color = if status == "opened" { OK } else { DIM };
            Row::new(vec![Cell::from(text(p, "name").to_owned()), Cell::from(status).style(Style::default().fg(color)), Cell::from(text(p, "project_id").to_owned())])
        })
        .collect();
    table_tab(frame, area, "Projects (read only)", vec!["Name", "Status", "ID"], vec![Constraint::Length(34), Constraint::Length(10), Constraint::Min(20)], rows, app.sel[3]);
}

fn users(frame: &mut Frame, app: &App, area: Rect) {
    if app.snap.api != ApiState::Ok {
        return needs_api(frame, app, area, "Users");
    }
    let rows = app
        .snap
        .users
        .iter()
        .map(|u| {
            let (active, active_style) = yes(&u["is_active"]);
            let (admin, _) = yes(&u["is_superadmin"]);
            let (must, must_style) = yes(&u["must_change_password"]);
            Row::new(vec![
                Cell::from(text(u, "username").to_owned()),
                Cell::from(text(u, "full_name").to_owned()),
                Cell::from(active).style(active_style),
                Cell::from(admin),
                Cell::from(must).style(if u["must_change_password"].as_bool() == Some(true) { Style::default().fg(WARN) } else { must_style }),
                Cell::from(text(u, "last_login").to_owned()),
            ])
        })
        .collect();
    table_tab(frame, area, "Users", vec!["Username", "Full name", "Active", "Admin", "Change pw", "Last login"], vec![Constraint::Length(20), Constraint::Length(26), Constraint::Length(8), Constraint::Length(7), Constraint::Length(10), Constraint::Min(10)], rows, app.sel[4]);
}

fn needs_api(frame: &mut Frame, app: &App, area: Rect, title: &str) {
    let message = match &app.snap.api {
        ApiState::Auth => "The controller requires a login: press l.".to_owned(),
        ApiState::Down(error) => format!("The controller is not reachable ({error}). Check the Logs tab or start it from Setup."),
        _ => "Waiting for the controller...".to_owned(),
    };
    frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: true }).block(block(title)), area);
}

fn logs(frame: &mut Frame, app: &App, area: Rect) {
    let filter = app.log_filter.to_lowercase();
    let lines: Vec<&String> = app.logs.iter().filter(|l| filter.is_empty() || l.to_lowercase().contains(&filter)).collect();
    let height = area.height.saturating_sub(2) as usize;
    let end = lines.len().saturating_sub(app.log_scroll.min(lines.len()));
    let start = end.saturating_sub(height);
    let items: Vec<Line> = lines[start..end]
        .iter()
        .map(|line| {
            let lower = line.to_lowercase();
            let color = if lower.contains("error") || lower.contains("panic") || lower.contains("failed") {
                BAD
            } else if lower.contains("warn") {
                WARN
            } else {
                Color::Reset
            };
            Line::from(Span::styled((*line).clone(), Style::default().fg(color)))
        })
        .collect();
    let title = format!(
        "Logs: {} ({} lines){}{}",
        app.unit,
        lines.len(),
        if app.log_filter.is_empty() && !app.log_editing { String::new() } else { format!(" filter: {}{}", app.log_filter, if app.log_editing { "_" } else { "" }) },
        if app.log_scroll > 0 { " [paused, G to follow]" } else { "" },
    );
    frame.render_widget(Paragraph::new(items).block(block(&title)), area);
}

fn setup_tab(frame: &mut Frame, app: &App, area: Rect) {
    let [menu_area, info_area] = Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(area);
    let items: Vec<ListItem> = setup::MENU.iter().map(|(name, _)| ListItem::new(*name)).collect();
    let mut state = ListState::default();
    state.select(Some(app.sel[6]));
    frame.render_stateful_widget(List::new(items).highlight_style(highlight()).highlight_symbol("> ").block(block("Actions")), menu_area, &mut state);
    let mut lines = vec![Line::from(Span::styled(setup::MENU[app.sel[6]].1, Style::default().fg(WARN))), Line::from("")];
    lines.push(Line::from("Requirements"));
    for tool in &app.tools {
        let (mark, color) = if tool.ok { ("[x]", OK) } else { ("[ ]", BAD) };
        lines.push(Line::from(vec![Span::styled(format!(" {mark} "), Style::default().fg(color)), Span::raw(format!("{:<20} {}", tool.name, if tool.ok { tool.version.clone() } else { tool.note.clone() }))]));
    }
    let kvm = if app.facts.kvm { ("[x]", OK) } else { ("[ ]", WARN) };
    lines.push(Line::from(vec![Span::styled(format!(" {} ", kvm.0), Style::default().fg(kvm.1)), Span::raw("/dev/kvm accessible")]));
    lines.push(Line::from(""));
    lines.push(Line::from(format!(
        "Service: {}",
        if app.snap.service.installed { format!("{} ({} scope)", app.snap.service.active, app.scope.label()) } else { "not installed".to_owned() }
    )));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(block("Status")), info_area);
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height }
}

fn draw_form(frame: &mut Frame, form: &Form) {
    let area = centered(frame.area(), 74, form.fields.len() as u16 + 5);
    frame.render_widget(Clear, area);
    let mut lines = Vec::new();
    for (index, field) in form.fields.iter().enumerate() {
        let focused = index == form.focus;
        let shown = if field.secret { "*".repeat(field.value.chars().count()) } else { field.value.clone() };
        let shown = if !field.choices.is_empty() { format!("< {shown} >") } else if focused { format!("{shown}_") } else { shown };
        let style = if focused { Style::default().fg(Color::Black).bg(Color::Cyan) } else { Style::default() };
        lines.push(Line::from(vec![Span::styled(format!("{:<36}", field.label), Style::default().fg(DIM)), Span::styled(shown, style)]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("Tab next  Enter confirm  Esc cancel  </> change choice", Style::default().fg(DIM))));
    frame.render_widget(Paragraph::new(lines).block(block(&form.title)), area);
}

fn draw_text(frame: &mut Frame, title: &str, lines: &[String], scroll: u16) {
    let area = centered(frame.area(), 100, (lines.len() as u16 + 4).min(frame.area().height.saturating_sub(2)).max(5));
    frame.render_widget(Clear, area);
    let body: Vec<Line> = lines.iter().map(|l| Line::from(l.clone())).collect();
    frame.render_widget(Paragraph::new(body).scroll((scroll, 0)).wrap(Wrap { trim: false }).block(block(title).title_bottom(" Enter/Esc close ")), area);
}
