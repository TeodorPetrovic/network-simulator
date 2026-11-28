//! Installation and service management actions.

use crate::sys::{self, Scope};
use crate::{Action, App, Field, Form, FormKind, Modal};
use ratatui::DefaultTerminal;
use std::{fs::OpenOptions, io::Write, os::unix::fs::DirBuilderExt, path::{Path, PathBuf}};

pub const MENU: [(&str, &str); 10] = [
    ("Install / reconfigure the service", "Write the unit and env file, enable and start it"),
    ("Install missing packages (apt)", "Installs Docker, QEMU, VPCS, uBridge, Dynamips that were not found"),
    ("Start service", "systemctl start"),
    ("Stop service", "systemctl stop (running node processes keep running: KillMode=process)"),
    ("Restart service", "systemctl restart"),
    ("Enable at boot", "systemctl enable"),
    ("Disable at boot", "systemctl disable"),
    ("Show initial admin password", "Read from the data directory"),
    ("Connection info for a controller", "What to enter on the controller to add this host as a compute"),
    ("Uninstall the service", "Removes the unit and env file; data and images stay"),
];

pub async fn run_menu(app: &mut App, index: usize, terminal: &mut DefaultTerminal) {
    match index {
        0 => open_install_form(app),
        1 => install_missing(app, terminal).await,
        2 => service_ctl(app, "start", terminal).await,
        3 => app.modal = Some(Modal::Confirm("Stop the controller service? (y/n)".to_owned(), Action::Service("stop"))),
        4 => app.modal = Some(Modal::Confirm("Restart the controller service? (y/n)".to_owned(), Action::Service("restart"))),
        5 => service_ctl(app, "enable", terminal).await,
        6 => service_ctl(app, "disable", terminal).await,
        7 => show_password(app),
        8 => connection_info(app),
        9 => app.modal = Some(Modal::Confirm("Remove the service unit and env file? Data stays. (y/n)".to_owned(), Action::Uninstall)),
        _ => {}
    }
}

fn open_install_form(app: &mut App) {
    let data = app.data_dir.display().to_string();
    app.modal = Some(Modal::Form(Form {
        title: "Install service (bind 0.0.0.0:3080 for a compute host)".to_owned(),
        kind: FormKind::Install,
        fields: vec![
            Field::choice("Scope", vec!["user", "system"]),
            Field::text("Bind address", "127.0.0.1:3080"),
            Field::choice("Authentication", vec!["true", "false"]),
            Field::text("Data directory", &data),
            Field::text("WireGuard UDP port", "51871"),
            Field::text("WireGuard host (optional)", ""),
            Field::choice("Linger (start at boot, user scope)", vec!["yes", "no"]),
        ],
        focus: 1,
    }));
}

fn show_password(app: &mut App) {
    let lines = match sys::initial_password(&app.data_dir) {
        Some(password) => vec![
            format!("File: {}", app.data_dir.join("initial-admin-password.txt").display()),
            "User: admin".to_owned(),
            format!("Password: {password}"),
            String::new(),
            "Change it right after the first login (Users tab, key p).".to_owned(),
        ],
        None => vec![format!("No initial-admin-password.txt in {}", app.data_dir.display())],
    };
    app.modal = Some(Modal::Text("Initial admin password".to_owned(), lines, 0));
}

fn connection_info(app: &mut App) {
    let port = app.api.base.rsplit(':').next().unwrap_or("3080").to_owned();
    let addrs = std::process::Command::new("hostname").arg("-I").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let host = std::process::Command::new("hostname").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    let mut lines = vec![
        "On the controller: Computes tab, key a, then enter:".to_owned(),
        format!("  Host: {host}  (or one of: {})", addrs.trim()),
        format!("  Port: {port}   Protocol: http"),
        "  User: admin    Password: the (changed) admin password of THIS host".to_owned(),
        String::new(),
        "Firewall between the hosts:".to_owned(),
        format!("  TCP {port}   API and consoles"),
        "  UDP 51871  WireGuard tunnel for links between computes".to_owned(),
        String::new(),
        "This host must listen on a reachable address (bind 0.0.0.0:<port>).".to_owned(),
    ];
    match app.snap.wg["public_key"].as_str() {
        Some(key) => lines.push(format!("WireGuard public key: {key}")),
        None => lines.push("WireGuard key appears once the controller is running.".to_owned()),
    }
    app.modal = Some(Modal::Text("Use this host as a compute".to_owned(), lines, 0));
}

/// Suspends the TUI, runs a command attached to the terminal (for sudo prompts), resumes.
pub async fn run_interactive(app: &mut App, terminal: &mut DefaultTerminal, program: &str, args: &[&str]) -> bool {
    use std::sync::atomic::Ordering;
    app.paused.store(true, Ordering::Relaxed);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    ratatui::restore();
    println!("$ {program} {}\n", args.join(" "));
    let ok = std::process::Command::new(program).args(args).status().map(|s| s.success()).unwrap_or(false);
    println!("\n{} - press Enter to return to ns-tui", if ok { "done" } else { "FAILED" });
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    *terminal = ratatui::init();
    app.paused.store(false, Ordering::Relaxed);
    app.refresh.notify_one();
    ok
}

pub async fn install_missing(app: &mut App, terminal: &mut DefaultTerminal) {
    let mut packages: Vec<&str> = app.tools.iter().filter(|tool| tool.path.is_none()).map(|tool| tool.apt).collect();
    packages.sort();
    packages.dedup();
    if packages.is_empty() {
        app.toast("All required programs are already installed");
        return;
    }
    let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    if !(os.contains("debian") || os.contains("ubuntu")) {
        app.modal = Some(Modal::Text(
            "Missing programs".to_owned(),
            vec!["Automatic install supports Debian/Ubuntu only. Install these packages (or equivalents):".to_owned(), packages.join(" ")],
            0,
        ));
        return;
    }
    let mut args = vec!["apt-get", "install", "-y"];
    args.extend(packages.iter().copied());
    run_interactive(app, terminal, "sudo", &args).await;
}

pub async fn service_ctl(app: &mut App, verb: &str, terminal: &mut DefaultTerminal) {
    let unit = app.unit.clone();
    if app.scope == Scope::System {
        run_interactive(app, terminal, "sudo", &["systemctl", verb, &unit]).await;
        return;
    }
    let (ok, out) = sys::run("systemctl", &["--user", verb, &unit], 60).await;
    app.toast(if ok { format!("systemctl {verb}: ok") } else { format!("systemctl {verb} failed: {}", out.trim()) });
    app.refresh.notify_one();
}

fn valid_unit(unit: &str) -> bool {
    !unit.is_empty() && unit.chars().all(|c| c.is_ascii_alphanumeric() || "_.@-".contains(c))
}

fn create_secure_temp_dir() -> std::io::Result<PathBuf> {
    let path = std::env::temp_dir().join(format!("ns-tui-{}", uuid::Uuid::new_v4()));
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700).create(&path)?;
    Ok(path)
}

fn write_new_file(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(contents.as_bytes())
}

fn project_root_for(binary: &Path) -> Option<PathBuf> {
    binary.ancestors().find(|dir| dir.join("frontend/dist/client").is_dir()).map(Path::to_path_buf)
}

struct Plan {
    unit_file: String,
    env_file: String,
    unit_path: PathBuf,
    env_path: PathBuf,
}

fn plan(app: &App, form: &Form) -> Result<Plan, String> {
    let value = |index: usize| form.fields[index].value.trim().to_owned();
    let scope = if value(0) == "system" { Scope::System } else { Scope::User };
    if !valid_unit(&app.unit) {
        return Err("Invalid unit name".to_owned());
    }
    let bind = value(1);
    if bind.parse::<std::net::SocketAddr>().is_err() {
        return Err(format!("Bind address '{bind}' is not ip:port"));
    }
    let data = PathBuf::from(value(3));
    if !data.is_absolute() {
        return Err("Data directory must be an absolute path".to_owned());
    }
    let wg_port: u16 = value(4).parse().map_err(|_| "WireGuard port must be a number".to_owned())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let binary = exe.with_file_name("network-simulator");
    if !binary.is_file() {
        return Err(format!("{} not found next to ns-tui (build it with cargo build)", binary.display()));
    }
    let working_dir = project_root_for(&binary).unwrap_or_else(|| data.clone());
    let home = sys::home();
    let mut env = format!(
        "NETWORK_SIMULATOR_BIND={bind}\nNETWORK_SIMULATOR_AUTH_ENABLED={}\nNETWORK_SIMULATOR_DB={}\nNETWORK_SIMULATOR_DATA_HOME={}\nNETWORK_SIMULATOR_WG_PORT={wg_port}\n",
        value(2),
        data.join("network-simulator.sqlite").display(),
        data.display()
    );
    if !value(5).is_empty() {
        env.push_str(&format!("NETWORK_SIMULATOR_WG_HOST={}\n", value(5)));
    }
    let (env_path, unit_path) = match scope {
        Scope::User => (
            home.join(".config/network-simulator").join(format!("{}.env", app.unit)),
            home.join(".config/systemd/user").join(format!("{}.service", app.unit)),
        ),
        Scope::System => (
            PathBuf::from("/etc/network-simulator").join(format!("{}.env", app.unit)),
            PathBuf::from("/etc/systemd/system").join(format!("{}.service", app.unit)),
        ),
    };
    let user_line = if scope == Scope::System {
        format!("User={}\n", std::env::var("USER").unwrap_or_else(|_| "root".to_owned()))
    } else {
        String::new()
    };
    let unit_file = format!(
        "[Unit]\nDescription=Network Simulator controller\nAfter=network-online.target docker.service\nWants=network-online.target\n\n[Service]\nType=simple\n{user_line}WorkingDirectory={}\nEnvironmentFile=-{}\nEnvironment=PATH={}/bin:{}/.cargo/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin\nExecStart={}\nKillSignal=SIGINT\nKillMode=process\nTimeoutStopSec=60s\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy={}\n",
        working_dir.display(),
        env_path.display(),
        data.display(),
        home.display(),
        binary.display(),
        if scope == Scope::User { "default.target" } else { "multi-user.target" },
    );
    Ok(Plan { unit_file, env_file: env, unit_path, env_path })
}

pub async fn install(app: &mut App, form: &Form, terminal: &mut DefaultTerminal) {
    let plan = match plan(app, form) {
        Ok(plan) => plan,
        Err(error) => {
            app.toast(error);
            return;
        }
    };
    let scope = if form.fields[0].value == "system" { Scope::System } else { Scope::User };
    let data = PathBuf::from(form.fields[3].value.trim());
    let unit = app.unit.clone();
    let mut report = Vec::new();
    match scope {
        Scope::User => {
            for (path, text) in [(&plan.env_path, &plan.env_file), (&plan.unit_path, &plan.unit_file)] {
                let result = path
                    .parent()
                    .map(std::fs::create_dir_all)
                    .transpose()
                    .and_then(|_| std::fs::write(path, text));
                match result {
                    Ok(()) => report.push(format!("wrote {}", path.display())),
                    Err(error) => {
                        app.toast(format!("Cannot write {}: {error}", path.display()));
                        return;
                    }
                }
            }
            let _ = std::fs::create_dir_all(&data);
            for args in [vec!["--user", "daemon-reload"], vec!["--user", "enable", "--now", unit.as_str()]] {
                let (ok, out) = sys::run("systemctl", &args, 90).await;
                report.push(format!("systemctl {}: {}", args.join(" "), if ok { "ok" } else { "FAILED" }));
                if !ok {
                    report.push(out.trim().to_owned());
                }
            }
            if form.fields[6].value == "yes" {
                let user = std::env::var("USER").unwrap_or_default();
                let (ok, out) = sys::run("loginctl", &["enable-linger", &user], 15).await;
                report.push(format!("loginctl enable-linger {user}: {}", if ok { "ok" } else { out.trim() }));
            }
        }
        Scope::System => {
            let tmp = match create_secure_temp_dir() {
                Ok(path) => path,
                Err(error) => { app.toast(format!("Cannot create secure temporary directory: {error}")); return; }
            };
            if write_new_file(&tmp.join("unit"), &plan.unit_file).is_err()
                || write_new_file(&tmp.join("env"), &plan.env_file).is_err() {
                let _ = std::fs::remove_dir_all(&tmp);
                app.toast("Cannot write temporary files");
                return;
            }
            let _ = std::fs::create_dir_all(&data);
            let script = format!(
                "set -e; install -d /etc/network-simulator; install -m 640 '{tmp}/env' '{env}'; install -m 644 '{tmp}/unit' '{unit_path}'; systemctl daemon-reload; systemctl enable --now '{unit}'",
                tmp = tmp.display(),
                env = plan.env_path.display(),
                unit_path = plan.unit_path.display(),
            );
            let ok = run_interactive(app, terminal, "sudo", &["sh", "-c", &script]).await;
            let _ = std::fs::remove_dir_all(&tmp);
            report.push(format!("system install: {}", if ok { "ok" } else { "FAILED" }));
        }
    }
    app.scope = scope;
    app.data_dir = data.clone();
    app.start_logs();
    app.refresh.notify_one();
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    report.push(String::new());
    match sys::initial_password(&data) {
        Some(password) => {
            report.push(format!("Initial admin login: admin / {password}"));
            report.push("Change it after the first login (Users tab, key p).".to_owned());
        }
        None => report.push("No initial password file yet; open the Logs tab if the service did not start.".to_owned()),
    }
    app.modal = Some(Modal::Text("Install result".to_owned(), report, 0));
}

pub async fn uninstall(app: &mut App, terminal: &mut DefaultTerminal) {
    let unit = app.unit.clone();
    if !valid_unit(&unit) {
        app.toast("Invalid unit name");
        return;
    }
    if app.scope == Scope::System {
        let script = format!(
            "systemctl disable --now '{unit}'; rm -f '/etc/systemd/system/{unit}.service' '/etc/network-simulator/{unit}.env'; systemctl daemon-reload"
        );
        run_interactive(app, terminal, "sudo", &["sh", "-c", &script]).await;
        return;
    }
    let _ = sys::run("systemctl", &["--user", "disable", "--now", &unit], 60).await;
    let home = sys::home();
    let _ = std::fs::remove_file(home.join(".config/systemd/user").join(format!("{unit}.service")));
    let _ = std::fs::remove_file(home.join(".config/network-simulator").join(format!("{unit}.env")));
    let _ = sys::run("systemctl", &["--user", "daemon-reload"], 30).await;
    app.toast("Service removed (data directory kept)");
    app.refresh.notify_one();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn secure_temp_directory_is_new_and_private() {
        let path = create_secure_temp_dir().unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        assert!(write_new_file(&path.join("unit"), "unit").is_ok());
        assert!(write_new_file(&path.join("unit"), "overwrite").is_err());
        std::fs::remove_dir_all(path).unwrap();
    }
}
