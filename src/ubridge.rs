use serde::Serialize;
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};
use tokio::{process::Child, sync::Mutex};

use crate::runtime::RuntimeError;

mod bridge_forwarding;
mod common;
mod endpoints;
mod protocol;
mod runtime_ops;

#[cfg(test)]
mod live_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use common::guest_veth_name;
pub use common::host_veth_name;
pub use common::{docker_adapter_veth_names, host_interface_exists, is_legacy_link_veth};

pub(super) use common::*;

pub(super) const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const START_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const MAX_REPLY_BYTES: usize = 256 * 1024;

#[derive(Clone)]
pub struct UbridgeRuntime {
    pub(super) binary: PathBuf,
    pub(super) socket: PathBuf,
    pub(super) daemon: Arc<Mutex<Option<Child>>>,
    pub(super) link_bridges: Arc<Mutex<HashMap<String, String>>>,
    pub(super) host_bridge_taps: Arc<Mutex<HashMap<String, (String, String)>>>,
    pub(super) allocated_udp_ports: Arc<Mutex<HashMap<u16, String>>>,
}

#[derive(Serialize)]
pub struct UbridgeRuntimeInfo {
    pub available: bool,
    pub binary: String,
    pub version: Option<String>,
    pub error: Option<String>,
}

impl UbridgeRuntime {
    pub fn new() -> Self {
        let state_dir = std::env::var_os("NETWORK_SIMULATOR_UBRIDGE_STATE")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if std::env::var_os("NETWORK_SIMULATOR_DB").is_some() {
                    crate::image_paths::instance_data_directory().join("run")
                } else {
                    crate::image_paths::application_data_directory().join("run")
                }
            });
        let state_dir = crate::image_paths::short_socket_dir(state_dir);
        Self {
            binary: crate::image_paths::runtime_binary_prefer_path(
                "NETWORK_SIMULATOR_UBRIDGE",
                "ubridge",
            ),
            socket: state_dir.join("ubridge.sock"),
            daemon: Arc::new(Mutex::new(None)),
            link_bridges: Arc::new(Mutex::new(HashMap::new())),
            host_bridge_taps: Arc::new(Mutex::new(HashMap::new())),
            allocated_udp_ports: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Whether the configured uBridge executable exists (a path, or a name found on PATH).
    pub fn binary_available(&self) -> bool {
        use std::os::unix::fs::PermissionsExt;
        let executable = |path: &std::path::Path| {
            path.metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        };
        if self.binary.components().count() > 1 {
            return executable(&self.binary);
        }
        std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|dir| executable(&dir.join(&self.binary)))
        })
    }

    #[cfg(test)]
    pub fn with_paths(binary: impl Into<PathBuf>, socket: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            socket: socket.into(),
            daemon: Arc::new(Mutex::new(None)),
            link_bridges: Arc::new(Mutex::new(HashMap::new())),
            host_bridge_taps: Arc::new(Mutex::new(HashMap::new())),
            allocated_udp_ports: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Test double constructor that marks `daemon` as controller-owned while
    /// commands are served by an in-test Unix socket responder.
    #[cfg(test)]
    pub(crate) fn with_test_daemon(
        binary: impl Into<PathBuf>,
        socket: impl Into<PathBuf>,
        daemon: Child,
    ) -> Self {
        Self {
            binary: binary.into(),
            socket: socket.into(),
            daemon: Arc::new(Mutex::new(Some(daemon))),
            link_bridges: Arc::new(Mutex::new(HashMap::new())),
            host_bridge_taps: Arc::new(Mutex::new(HashMap::new())),
            allocated_udp_ports: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl Default for UbridgeRuntime {
    fn default() -> Self {
        Self::new()
    }
}
