//! `ns-tui`: terminal manager for a Network Simulator host.
//!
//! Installs and configures the service, watches the host and the controller, and
//! manages computes and users. It never starts or edits lab projects.

mod api;
mod setup;
mod sys;
mod ui;

use api::{Api, ApiError};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::DefaultTerminal;
use reqwest::Method;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use sys::{HostFacts, Proc, Scope, ServiceInfo, Tool};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Notify, mpsc};

pub const TABS: [&str; 7] = ["Overview", "Runtimes", "Computes", "Projects", "Users", "Logs", "Setup"];

#[derive(Clone, Default, PartialEq)]
pub enum ApiState {
    #[default]
    Unknown,
    Down(String),
    Auth,
    MustChange,
    Ok,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub service: ServiceInfo,
    pub api: ApiState,
    pub version: String,
    pub runtimes: Value,
    pub monitor: Value,
    pub computes: Vec<Value>,
    pub projects: Vec<Value>,
    pub users: Vec<Value>,
    pub wg: Value,
    pub procs: Vec<Proc>,
    pub ports: Vec<String>,
    pub at: Option<Instant>,
}

pub enum Msg {
    Key(KeyEvent),
    Resize,
    Tick,
    Snapshot(Box<Snapshot>),
    Tools(Vec<Tool>, HostFacts),
    Log(String),
    Toast(String),
}

pub struct Field {
    pub label: &'static str,
    pub value: String,
    pub secret: bool,
    pub choices: Vec<&'static str>,
}

impl Field {
    pub fn text(label: &'static str, value: &str) -> Self {
        Self { label, value: value.to_owned(), secret: false, choices: vec![] }
    }
    pub fn secret(label: &'static str, value: &str) -> Self {
        Self { label, value: value.to_owned(), secret: true, choices: vec![] }
    }
    pub fn choice(label: &'static str, choices: Vec<&'static str>) -> Self {
        Self { label, value: choices[0].to_owned(), secret: false, choices }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum FormKind {
    Login,
    AddCompute,
    AddUser,
    ChangePassword,
    Install,
}

pub struct Form {
    pub title: String,
    pub kind: FormKind,
    pub fields: Vec<Field>,
    pub focus: usize,
}

#[derive(Clone)]
pub enum Action {
    Service(&'static str),
    DeleteCompute(String),
    DeleteUser(String),
    Uninstall,
}

pub enum Modal {
    Form(Form),
    Confirm(String, Action),
    Text(String, Vec<String>, u16),
}

pub struct App {
    pub tab: usize,
    pub snap: Snapshot,
    pub tools: Vec<Tool>,
    pub facts: HostFacts,
    pub api: Api,
    pub scope: Scope,
    pub unit: String,
    pub data_dir: PathBuf,
    pub logs: VecDeque<String>,
    pub log_scroll: usize,
    pub log_filter: String,
    pub log_editing: bool,
    pub sel: [usize; 7],
    pub modal: Option<Modal>,
    pub toast: Option<(String, Instant)>,
    pub tx: mpsc::UnboundedSender<Msg>,
    pub refresh: Arc<Notify>,
    pub paused: Arc<AtomicBool>,
    pub quit: bool,
    pub asked_login: bool,
    pub asked_change: bool,
    pub login_user: String,
    pub log_task: Option<tokio::task::JoinHandle<()>>,
    pub detail: bool,
}

fn parse_args() -> (String, String, Option<Scope>, Option<PathBuf>) {
    let mut url = std::env::var("NS_URL").unwrap_or_else(|_| "http://127.0.0.1:3080".to_owned());
    let mut unit = "network-simulator".to_owned();
    let mut scope = None;
    let mut data = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--url" => url = args.next().unwrap_or(url),
            "--unit" => unit = args.next().unwrap_or(unit),
            "--user" => scope = Some(Scope::User),
            "--system" => scope = Some(Scope::System),
            "--data-dir" => data = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!(
                    "ns-tui: manage a Network Simulator host\n\n  --url URL        controller URL (default http://127.0.0.1:3080, env NS_URL)\n  --unit NAME      systemd unit (default network-simulator)\n  --user|--system  force the systemd scope (default: auto-detect)\n  --data-dir DIR   data directory (initial admin password, state)\n"
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown argument {other}; try --help");
                std::process::exit(2);
            }
        }
    }
    (url, unit, scope, data)
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let (url, unit, forced_scope, data_dir) = parse_args();
    let scope = match forced_scope {
        Some(scope) => scope,
        None => sys::detect_scope(&unit).await,
    };
    let data_dir = data_dir.unwrap_or_else(sys::default_data_dir);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let paused = Arc::new(AtomicBool::new(false));
    spawn_input(tx.clone(), paused.clone());
    let refresh = Arc::new(Notify::new());
    let api = Api::new(&url);
    spawn_pollers(tx.clone(), api.clone(), scope, unit.clone(), data_dir.clone(), refresh.clone());

    let mut app = App {
        tab: 0,
        snap: Snapshot::default(),
        tools: vec![],
        facts: HostFacts::default(),
        api,
        scope,
        unit,
        data_dir,
        logs: VecDeque::new(),
        log_scroll: 0,
        log_filter: String::new(),
        log_editing: false,
        sel: [0; 7],
        modal: None,
        toast: None,
        tx: tx.clone(),
        refresh,
        paused,
        quit: false,
        asked_login: false,
        asked_change: false,
        login_user: "admin".to_owned(),
        log_task: None,
        detail: false,
    };
    app.start_logs();

    let mut terminal = ratatui::init();
    let mut ticker = tokio::time::interval(Duration::from_millis(500));
    let result = loop {
        if let Err(error) = terminal.draw(|frame| ui::draw(frame, &app)) {
            break Err(error);
        }
        if app.quit {
            break Ok(());
        }
        tokio::select! {
            message = rx.recv() => match message {
                Some(message) => app.handle(message, &mut terminal).await,
                None => break Ok(()),
            },
            _ = ticker.tick() => {
                if let Some((_, at)) = &app.toast {
                    if at.elapsed() > Duration::from_secs(6) {
                        app.toast = None;
                    }
                }
            }
        }
    };
    ratatui::restore();
    result
}

fn spawn_input(tx: mpsc::UnboundedSender<Msg>, paused: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        loop {
            if paused.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            match event::poll(Duration::from_millis(100)) {
                Ok(true) => match event::read() {
                    Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                        if tx.send(Msg::Key(key)).is_err() {
                            return;
                        }
                    }
                    Ok(Event::Resize(..)) => {
                        let _ = tx.send(Msg::Resize);
                    }
                    Ok(_) => {}
                    Err(_) => return,
                },
                Ok(false) => {}
                Err(_) => return,
            }
        }
    });
}

fn spawn_pollers(
    tx: mpsc::UnboundedSender<Msg>,
    api: Api,
    scope: Scope,
    unit: String,
    data_dir: PathBuf,
    refresh: Arc<Notify>,
) {
    let tx_tools = tx.clone();
    let data_for_tools = data_dir.clone();
    tokio::spawn(async move {
        loop {
            let tools = sys::check_tools().await;
            let facts = sys::host_facts(&data_for_tools).await;
            if tx_tools.send(Msg::Tools(tools, facts)).is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_secs(20)).await;
        }
    });
    tokio::spawn(async move {
        loop {
            let snapshot = collect(&api, scope, &unit).await;
            if tx.send(Msg::Snapshot(Box::new(snapshot))).is_err() {
                return;
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                _ = refresh.notified() => {}
            }
        }
    });
}

async fn collect(api: &Api, scope: Scope, unit: &str) -> Snapshot {
    let (service, procs, ports) = tokio::join!(sys::service_info(scope, unit), sys::runtime_processes(), sys::listening_ports());
    let mut snap = Snapshot { service, procs, ports, at: Some(Instant::now()), ..Snapshot::default() };
    match api.get("/v3/version").await {
        Ok(version) => {
            snap.api = ApiState::Ok;
            snap.version = version["version"].as_str().unwrap_or("?").to_owned();
        }
        Err(ApiError::Unauthorized) => {
            // /v3/version needs a token when auth is on; no token yet means "log in".
            snap.api = ApiState::Auth;
            return snap;
        }
        Err(ApiError::Status(403, message)) if message.contains("initial password") => {
            snap.api = ApiState::MustChange;
            return snap;
        }
        Err(error) => {
            snap.api = ApiState::Down(error.to_string());
            return snap;
        }
    }
    let (runtimes, monitor, computes, projects, users, wg) = tokio::join!(
        api.get("/v3/runtimes"),
        api.get("/v3/resources/monitor"),
        api.get("/v3/computes"),
        api.get("/v3/projects"),
        api.get("/v3/access/users"),
        api.get("/v3/wireguard"),
    );
    snap.runtimes = runtimes.unwrap_or(Value::Null);
    snap.monitor = monitor.unwrap_or(Value::Null);
    snap.computes = computes.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    snap.projects = projects.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    snap.users = users.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    snap.wg = wg.unwrap_or(Value::Null);
    snap
}

impl App {
    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    pub fn start_logs(&mut self) {
        if let Some(task) = self.log_task.take() {
            task.abort();
        }
        let tx = self.tx.clone();
        let scope = self.scope;
        let unit = self.unit.clone();
        self.log_task = Some(tokio::spawn(async move {
            let mut command = Command::new("journalctl");
            command
                .args(scope.args())
                .args(["-u", &unit, "-n", "400", "-f", "-o", "short-iso", "--no-pager"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
            let Ok(mut child) = command.spawn() else {
                let _ = tx.send(Msg::Log("journalctl is not available".to_owned()));
                return;
            };
            let Some(stdout) = child.stdout.take() else { return };
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx.send(Msg::Log(line)).is_err() {
                    return;
                }
            }
        }));
    }

    async fn handle(&mut self, message: Msg, terminal: &mut DefaultTerminal) {
        match message {
            Msg::Key(key) => self.on_key(key, terminal).await,
            Msg::Resize | Msg::Tick => {}
            Msg::Snapshot(snap) => {
                if snap.api == ApiState::Auth && !self.asked_login && self.modal.is_none() {
                    self.asked_login = true;
                    self.open_login();
                }
                if snap.api == ApiState::MustChange && !self.asked_change && self.modal.is_none() {
                    self.asked_change = true;
                    self.open_change_password("Set a new password (the initial one must be replaced)");
                }
                if snap.api == ApiState::Ok {
                    self.asked_login = false;
                    self.asked_change = false;
                }
                self.snap = *snap;
            }
            Msg::Tools(tools, facts) => {
                self.tools = tools;
                self.facts = facts;
            }
            Msg::Log(line) => {
                self.logs.push_back(line);
                if self.logs.len() > 5000 {
                    self.logs.pop_front();
                }
                if self.log_scroll > 0 {
                    self.log_scroll += 1;
                }
            }
            Msg::Toast(text) => self.toast(text),
        }
    }

    pub fn open_change_password(&mut self, title: &str) {
        self.modal = Some(Modal::Form(Form {
            title: title.to_owned(),
            kind: FormKind::ChangePassword,
            fields: vec![Field::secret("New password (8+)", "")],
            focus: 0,
        }));
    }

    fn open_login(&mut self) {
        let password = sys::initial_password(&self.data_dir).unwrap_or_default();
        self.modal = Some(Modal::Form(Form {
            title: "Log in to the controller".to_owned(),
            kind: FormKind::Login,
            fields: vec![Field::text("Username", "admin"), Field::secret("Password", &password)],
            focus: 1,
        }));
    }

    async fn on_key(&mut self, key: KeyEvent, terminal: &mut DefaultTerminal) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        match self.modal.take() {
            Some(Modal::Form(form)) => return self.form_key(form, key, terminal).await,
            Some(Modal::Confirm(text, action)) => {
                match key.code {
                    KeyCode::Char('y') | KeyCode::Enter => self.run_action(action, terminal).await,
                    _ => {}
                }
                let _ = text;
                return;
            }
            Some(Modal::Text(title, lines, scroll)) => {
                let scroll = match key.code {
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => return,
                    KeyCode::Down | KeyCode::Char('j') => scroll.saturating_add(1),
                    KeyCode::Up | KeyCode::Char('k') => scroll.saturating_sub(1),
                    KeyCode::PageDown => scroll.saturating_add(10),
                    KeyCode::PageUp => scroll.saturating_sub(10),
                    _ => scroll,
                };
                self.modal = Some(Modal::Text(title, lines, scroll));
                return;
            }
            None => {}
        }
        if self.tab == 5 && self.log_editing {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => self.log_editing = false,
                KeyCode::Backspace => {
                    self.log_filter.pop();
                }
                KeyCode::Char(c) => self.log_filter.push(c),
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Tab | KeyCode::Right => self.tab = (self.tab + 1) % TABS.len(),
            KeyCode::BackTab | KeyCode::Left => self.tab = (self.tab + TABS.len() - 1) % TABS.len(),
            KeyCode::Char(c @ '1'..='7') => self.tab = c as usize - '1' as usize,
            KeyCode::Char('r') => self.refresh.notify_one(),
            KeyCode::Char('l') if self.snap.api == ApiState::Auth || !self.api.has_token() => self.open_login(),
            _ => self.tab_key(key, terminal).await,
        }
    }

    fn list_len(&self) -> usize {
        match self.tab {
            2 => self.snap.computes.len(),
            3 => self.snap.projects.len(),
            4 => self.snap.users.len(),
            6 => setup::MENU.len(),
            _ => 0,
        }
    }

    async fn tab_key(&mut self, key: KeyEvent, terminal: &mut DefaultTerminal) {
        let len = self.list_len();
        match key.code {
            KeyCode::Down | KeyCode::Char('j') if self.tab != 5 => {
                if len > 0 {
                    self.sel[self.tab] = (self.sel[self.tab] + 1).min(len - 1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') if self.tab != 5 => self.sel[self.tab] = self.sel[self.tab].saturating_sub(1),
            _ => {}
        }
        let selected = self.sel[self.tab];
        match (self.tab, key.code) {
            (2, KeyCode::Char('a')) => {
                self.modal = Some(Modal::Form(Form {
                    title: "Add a compute (another Network Simulator host)".to_owned(),
                    kind: FormKind::AddCompute,
                    fields: vec![
                        Field::text("Name", ""),
                        Field::text("Host", ""),
                        Field::text("Port", "3080"),
                        Field::choice("Protocol", vec!["http", "https"]),
                        Field::text("User", "admin"),
                        Field::secret("Password", ""),
                    ],
                    focus: 0,
                }))
            }
            (2, KeyCode::Char('c')) => self.compute_call(selected, "connect"),
            (2, KeyCode::Char('d')) => self.compute_call(selected, "disconnect"),
            (2, KeyCode::Char('x')) => {
                if let Some(id) = self.snap.computes.get(selected).and_then(|c| c["compute_id"].as_str()) {
                    if id == "local" {
                        self.toast("The local compute cannot be deleted");
                    } else {
                        self.modal = Some(Modal::Confirm(format!("Delete compute {id}? (y/n)"), Action::DeleteCompute(id.to_owned())));
                    }
                }
            }
            (4, KeyCode::Char('a')) => {
                self.modal = Some(Modal::Form(Form {
                    title: "Add a user".to_owned(),
                    kind: FormKind::AddUser,
                    fields: vec![Field::text("Username", ""), Field::secret("Password (8+)", ""), Field::text("Full name", "")],
                    focus: 0,
                }))
            }
            (4, KeyCode::Char('p')) => {
                self.open_change_password("Change my password")
            }
            (4, KeyCode::Char('t')) => {
                if let Some(user) = self.snap.users.get(selected).cloned() {
                    let active = user["is_active"].as_bool().unwrap_or(true);
                    let path = format!("/v3/access/users/{}", user["user_id"].as_str().unwrap_or(""));
                    self.call(Method::PUT, path, Some(json!({"is_active": !active})), "User updated");
                }
            }
            (4, KeyCode::Char('x')) => {
                if let Some(user) = self.snap.users.get(selected) {
                    if user["is_superadmin"].as_bool() == Some(true) {
                        self.toast("The superadmin cannot be deleted");
                    } else {
                        let name = user["username"].as_str().unwrap_or("?");
                        self.modal = Some(Modal::Confirm(
                            format!("Delete user {name}? (y/n)"),
                            Action::DeleteUser(user["user_id"].as_str().unwrap_or("").to_owned()),
                        ));
                    }
                }
            }
            (5, KeyCode::Char('/')) => self.log_editing = true,
            (5, KeyCode::Char('c')) => {
                self.logs.clear();
                self.log_scroll = 0;
            }
            (5, KeyCode::Up | KeyCode::Char('k')) => self.log_scroll += 1,
            (5, KeyCode::Down | KeyCode::Char('j')) => self.log_scroll = self.log_scroll.saturating_sub(1),
            (5, KeyCode::PageUp) => self.log_scroll += 20,
            (5, KeyCode::PageDown) => self.log_scroll = self.log_scroll.saturating_sub(20),
            (5, KeyCode::Char('G') | KeyCode::End) => self.log_scroll = 0,
            (5, KeyCode::Home | KeyCode::Char('g')) => self.log_scroll = self.logs.len(),
            (6, KeyCode::Enter) => setup::run_menu(self, selected, terminal).await,
            (_, KeyCode::Enter) if matches!(self.tab, 2 | 3 | 4) => self.detail_modal(),
            (1, KeyCode::Char('i')) => setup::install_missing(self, terminal).await,
            _ => {}
        }
    }

    fn detail_modal(&mut self) {
        let source = match self.tab {
            2 => self.snap.computes.get(self.sel[2]),
            3 => self.snap.projects.get(self.sel[3]),
            _ => self.snap.users.get(self.sel[4]),
        };
        if let Some(value) = source {
            let mut value = value.clone();
            if let Some(object) = value.as_object_mut() {
                object.remove("password");
            }
            let text = serde_json::to_string_pretty(&value).unwrap_or_default();
            self.modal = Some(Modal::Text("Details".to_owned(), text.lines().map(str::to_owned).collect(), 0));
        }
    }

    pub fn call(&mut self, method: Method, path: String, body: Option<Value>, done: &'static str) {
        let api = self.api.clone();
        let tx = self.tx.clone();
        let refresh = self.refresh.clone();
        tokio::spawn(async move {
            let message = match api.request(method, &path, body).await {
                Ok(_) => done.to_owned(),
                Err(error) => format!("Failed: {error}"),
            };
            let _ = tx.send(Msg::Toast(message));
            refresh.notify_one();
        });
    }

    fn compute_call(&mut self, selected: usize, verb: &str) {
        if let Some(id) = self.snap.computes.get(selected).and_then(|c| c["compute_id"].as_str()).map(str::to_owned) {
            let done = if verb == "connect" { "Compute connected" } else { "Compute disconnected" };
            self.call(Method::POST, format!("/v3/computes/{id}/{verb}"), Some(json!({})), done);
        }
    }

    async fn run_action(&mut self, action: Action, terminal: &mut DefaultTerminal) {
        match action {
            Action::DeleteCompute(id) => self.call(Method::DELETE, format!("/v3/computes/{id}"), None, "Compute deleted"),
            Action::DeleteUser(id) => self.call(Method::DELETE, format!("/v3/access/users/{id}"), None, "User deleted"),
            Action::Service(verb) => setup::service_ctl(self, verb, terminal).await,
            Action::Uninstall => setup::uninstall(self, terminal).await,
        }
    }

    async fn form_key(&mut self, mut form: Form, key: KeyEvent, terminal: &mut DefaultTerminal) {
        let count = form.fields.len();
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Tab | KeyCode::Down => form.focus = (form.focus + 1) % count,
            KeyCode::BackTab | KeyCode::Up => form.focus = (form.focus + count - 1) % count,
            KeyCode::Left | KeyCode::Right if !form.fields[form.focus].choices.is_empty() => {
                let field = &mut form.fields[form.focus];
                let current = field.choices.iter().position(|c| *c == field.value).unwrap_or(0);
                let next = if key.code == KeyCode::Right { (current + 1) % field.choices.len() } else { (current + field.choices.len() - 1) % field.choices.len() };
                field.value = field.choices[next].to_owned();
            }
            KeyCode::Backspace => {
                let field = &mut form.fields[form.focus];
                if field.choices.is_empty() {
                    field.value.pop();
                }
            }
            KeyCode::Char(c) => {
                let field = &mut form.fields[form.focus];
                if field.choices.is_empty() {
                    field.value.push(c);
                }
            }
            KeyCode::Enter => {
                if form.focus + 1 < count && form.kind != FormKind::Login {
                    form.focus += 1;
                } else {
                    return self.submit(form, terminal).await;
                }
            }
            _ => {}
        }
        self.modal = Some(Modal::Form(form));
    }

    async fn submit(&mut self, form: Form, terminal: &mut DefaultTerminal) {
        let value = |index: usize| form.fields[index].value.trim().to_owned();
        match form.kind {
            FormKind::Login => {
                let api = self.api.clone();
                let (user, password) = (value(0), form.fields[1].value.clone());
                self.login_user = user.clone();
                let tx = self.tx.clone();
                let refresh = self.refresh.clone();
                tokio::spawn(async move {
                    let message = match api.login(&user, &password).await {
                        Ok(()) => format!("Logged in as {user}"),
                        Err(error) => format!("Login failed: {error}"),
                    };
                    let _ = tx.send(Msg::Toast(message));
                    refresh.notify_one();
                });
            }
            FormKind::AddCompute => {
                let port: u64 = value(2).parse().unwrap_or(3080);
                if value(1).is_empty() {
                    self.toast("Host is required");
                    self.modal = Some(Modal::Form(form));
                    return;
                }
                let name = if value(0).is_empty() { value(1) } else { value(0) };
                let id = format!("compute-{}", name.to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "-"));
                let body = json!({
                    "compute_id": id, "name": name, "host": value(1), "port": port, "protocol": value(3),
                    "user": value(4), "password": form.fields[5].value,
                });
                let api = self.api.clone();
                let tx = self.tx.clone();
                let refresh = self.refresh.clone();
                tokio::spawn(async move {
                    let result = async {
                        api.request(Method::POST, "/v3/computes", Some(body)).await?;
                        api.request(Method::POST, &format!("/v3/computes/{id}/connect"), Some(json!({}))).await
                    }
                    .await;
                    let message = match result {
                        Ok(_) => "Compute added and connected".to_owned(),
                        Err(error) => format!("Compute add/connect failed: {error}"),
                    };
                    let _ = tx.send(Msg::Toast(message));
                    refresh.notify_one();
                });
            }
            FormKind::AddUser => {
                let body = json!({"username": value(0), "password": form.fields[1].value, "full_name": value(2)});
                self.call(Method::POST, "/v3/access/users".to_owned(), Some(body), "User created");
            }
            FormKind::ChangePassword => {
                let password = form.fields[0].value.clone();
                let (api, user, tx, refresh) = (self.api.clone(), self.login_user.clone(), self.tx.clone(), self.refresh.clone());
                tokio::spawn(async move {
                    let result = async {
                        api.request(Method::PUT, "/v3/access/users/me", Some(json!({"password": password}))).await?;
                        api.login(&user, &password).await
                    }
                    .await;
                    let message = match result {
                        Ok(()) => "Password changed".to_owned(),
                        Err(error) => format!("Password change failed: {error}"),
                    };
                    let _ = tx.send(Msg::Toast(message));
                    refresh.notify_one();
                });
            }
            FormKind::Install => setup::install(self, &form, terminal).await,
        }
    }
}
