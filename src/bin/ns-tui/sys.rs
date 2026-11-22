//! Local host inspection: systemd unit state, tool detection, processes and ports.
//! Everything here works without the controller API.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    User,
    System,
}

impl Scope {
    pub fn args(self) -> &'static [&'static str] {
        match self {
            Scope::User => &["--user"],
            Scope::System => &[],
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::System => "system",
        }
    }
}

/// Runs a command with a timeout, returning (success, stdout+stderr).
pub async fn run(program: &str, args: &[&str], secs: u64) -> (bool, String) {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    match tokio::time::timeout(Duration::from_secs(secs), command.output()).await {
        Ok(Ok(output)) => {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            (output.status.success(), text)
        }
        Ok(Err(error)) => (false, error.to_string()),
        Err(_) => (false, "timed out".to_owned()),
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn default_data_dir() -> PathBuf {
    std::env::var_os("NETWORK_SIMULATOR_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home().join(".local/share"))
                .join("network-simulator")
        })
}

#[derive(Clone, Default, Debug)]
pub struct ServiceInfo {
    pub installed: bool,
    pub active: String,
    pub sub: String,
    pub enabled: String,
    pub pid: u32,
    pub memory: Option<u64>,
    pub since: String,
}

pub async fn detect_scope(unit: &str) -> Scope {
    let (user_ok, _) = run("systemctl", &["--user", "cat", unit], 3).await;
    if user_ok { Scope::User } else if run("systemctl", &["cat", unit], 3).await.0 { Scope::System } else { Scope::User }
}

pub async fn service_info(scope: Scope, unit: &str) -> ServiceInfo {
    let mut args: Vec<&str> = scope.args().to_vec();
    args.extend([
        "show",
        unit,
        "-p",
        "LoadState,ActiveState,SubState,MainPID,MemoryCurrent,ActiveEnterTimestamp,UnitFileState",
    ]);
    let (_, text) = run("systemctl", &args, 4).await;
    let mut info = ServiceInfo::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key {
            "LoadState" => info.installed = value == "loaded",
            "ActiveState" => info.active = value.to_owned(),
            "SubState" => info.sub = value.to_owned(),
            "UnitFileState" => info.enabled = value.to_owned(),
            "MainPID" => info.pid = value.parse().unwrap_or(0),
            "MemoryCurrent" => info.memory = value.parse().ok(),
            "ActiveEnterTimestamp" => info.since = value.to_owned(),
            _ => {}
        }
    }
    info
}

#[derive(Clone, Debug)]
pub struct Tool {
    pub name: &'static str,
    pub apt: &'static str,
    pub path: Option<PathBuf>,
    pub version: String,
    pub ok: bool,
    pub note: String,
}

const TOOLS: &[(&str, &str, &str, &[&str])] = &[
    ("docker", "NETWORK_SIMULATOR_DOCKER", "docker.io", &["--version"]),
    ("qemu-system-x86_64", "NETWORK_SIMULATOR_QEMU", "qemu-system-x86", &["--version"]),
    ("qemu-img", "NETWORK_SIMULATOR_QEMU_IMG", "qemu-utils", &["--version"]),
    ("vpcs", "NETWORK_SIMULATOR_VPCS", "vpcs", &["-v"]),
    ("ubridge", "NETWORK_SIMULATOR_UBRIDGE", "ubridge", &["-v"]),
    ("dynamips", "NETWORK_SIMULATOR_DYNAMIPS", "dynamips", &["-P", "none"]),
];

pub fn find_executable(name: &str, env_var: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(env_var).map(PathBuf::from) {
        return path.is_file().then_some(path);
    }
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.push(default_data_dir().join("bin"));
    dirs.into_iter().map(|dir| dir.join(name)).find(|path| is_executable(path))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

pub async fn check_tools() -> Vec<Tool> {
    let mut tools = Vec::new();
    for (name, env_var, apt, args) in TOOLS {
        let path = find_executable(name, env_var);
        let mut tool = Tool { name, apt, path: path.clone(), version: String::new(), ok: false, note: String::new() };
        if let Some(path) = path {
            let (_, out) = run(path.to_str().unwrap_or(name), args, 4).await;
            tool.version = out
                .lines()
                .find(|line| line.chars().any(|c| c.is_ascii_digit()))
                .unwrap_or("")
                .trim()
                .chars()
                .take(70)
                .collect();
            tool.ok = true;
            if *name == "ubridge" {
                let (_, caps) = run("getcap", &[path.to_str().unwrap_or("ubridge")], 3).await;
                if caps.contains("cap_net_admin") {
                    tool.note = "has cap_net_admin".to_owned();
                } else {
                    tool.note = "no file capabilities: run `sudo setcap cap_net_admin,cap_net_raw+ep`".to_owned();
                }
            }
            if *name == "docker" {
                let (ok, _) = run(path.to_str().unwrap_or(name), &["info", "--format", "{{.ServerVersion}}"], 6).await;
                if !ok {
                    tool.ok = false;
                    tool.note = "daemon not reachable (check docker group / service)".to_owned();
                }
            }
        } else {
            tool.note = format!("not found (apt: {apt})");
        }
        tools.push(tool);
    }
    tools
}

#[derive(Clone, Default, Debug)]
pub struct HostFacts {
    pub kvm: bool,
    pub virbr0: bool,
    pub free_gb: Option<f64>,
    pub data_dir: String,
    pub os: String,
}

pub async fn host_facts(data_dir: &Path) -> HostFacts {
    let kvm = std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm").is_ok();
    let virbr0 = run("ip", &["link", "show", "virbr0"], 3).await.0;
    let probe = if data_dir.exists() { data_dir.to_path_buf() } else { data_dir.parent().unwrap_or(Path::new("/")).to_path_buf() };
    let (_, df) = run("df", &["-Pk", probe.to_str().unwrap_or("/")], 3).await;
    let free_gb = df
        .lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().nth(3))
        .and_then(|kb| kb.parse::<f64>().ok())
        .map(|kb| kb / 1024.0 / 1024.0);
    let os = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("PRETTY_NAME="))
                .map(|value| value.trim_matches('"').to_owned())
        })
        .unwrap_or_default();
    HostFacts { kvm, virbr0, free_gb, data_dir: data_dir.display().to_string(), os }
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub rss_mb: u64,
    pub etime: String,
    pub comm: String,
    pub args: String,
}

const RUNTIME_COMMS: &[&str] = &["qemu-system-x86", "vpcs", "ubridge", "dynamips", "network-simulat"];

pub async fn runtime_processes() -> Vec<Proc> {
    let (_, out) = run("ps", &["-eo", "pid=,rss=,etime=,comm=,args="], 4).await;
    let mut procs: Vec<Proc> = out
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let rss: u64 = parts.next()?.parse().ok()?;
            let etime = parts.next()?.to_owned();
            let comm = parts.next()?.to_owned();
            if !RUNTIME_COMMS.contains(&comm.as_str()) {
                return None;
            }
            let args: String = parts.collect::<Vec<_>>().join(" ").chars().take(160).collect();
            Some(Proc { pid, rss_mb: rss / 1024, etime, comm, args })
        })
        .collect();
    procs.sort_by(|a, b| a.comm.cmp(&b.comm).then(b.rss_mb.cmp(&a.rss_mb)));
    procs
}

pub async fn listening_ports() -> Vec<String> {
    let (_, out) = run("ss", &["-H", "-ltunp"], 3).await;
    out.lines()
        .filter(|line| line.contains("network-simulat"))
        .filter_map(|line| {
            let parts: Vec<&str> = line.split_whitespace().collect();
            Some(format!("{} {}", parts.first()?, parts.get(4)?))
        })
        .collect()
}

pub fn initial_password(data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(data_dir.join("initial-admin-password.txt"))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}
