use super::*;
use std::fs;
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    process::Command,
    time::timeout,
};

impl UbridgeRuntime {
    /// Release relays and stop the uBridge daemon owned by this controller.
    pub async fn shutdown(&self) {
        let endpoint_ids = self
            .link_bridges
            .lock()
            .await
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        if UnixStream::connect(&self.socket).await.is_ok() {
            for endpoint_id in endpoint_ids {
                if let Err(error) = self.delete_link_endpoint(&endpoint_id).await {
                    tracing::warn!(error = error.message(), %endpoint_id, "could not detach uBridge endpoint during shutdown");
                }
            }
        }
        self.link_bridges.lock().await.clear();
        self.host_bridge_taps.lock().await.clear();

        let mut daemon = self.daemon.lock().await;
        if let Some(mut child) = daemon.take() {
            if child.try_wait().ok().flatten().is_none() {
                if let Err(error) = child.start_kill() {
                    tracing::warn!(%error, "could not stop controller-owned uBridge daemon");
                }
                if let Err(error) = timeout(Duration::from_secs(3), child.wait()).await {
                    tracing::warn!(%error, "timed out waiting for controller-owned uBridge daemon");
                }
            }
            if let Err(error) = fs::remove_file(&self.socket)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(%error, socket = %self.socket.display(), "could not remove uBridge control socket");
            }
        }
    }

    /// uBridge can deadlock when it builds new relays after having torn earlier ones down.
    /// Once the last relay is gone nothing depends on the daemon, so drop it and let the next
    /// command start a fresh one.
    pub(super) async fn retire_idle_daemon(&self) {
        let mut daemon = self.daemon.lock().await;
        if !self.link_bridges.lock().await.is_empty()
            || !self.host_bridge_taps.lock().await.is_empty()
        {
            return;
        }
        if let Some(mut child) = daemon.take() {
            let _ = child.start_kill();
            let _ = timeout(Duration::from_secs(2), child.wait()).await;
        }
    }

    pub(super) async fn command(&self, command: &str) -> Result<String, RuntimeError> {
        if command.chars().any(char::is_control) {
            return Err(RuntimeError::Failed(
                "uBridge commands cannot contain control characters".to_owned(),
            ));
        }
        self.ensure_started().await?;
        let result = timeout(COMMAND_TIMEOUT, async {
            let stream = UnixStream::connect(&self.socket).await.map_err(|error| {
                RuntimeError::Unavailable(format!(
                    "Could not connect to the uBridge control socket '{}': {error}",
                    self.socket.display()
                ))
            })?;
            let mut stream = BufReader::new(stream);
            stream
                .get_mut()
                .write_all(format!("{command}\n").as_bytes())
                .await
                .map_err(|error| {
                    RuntimeError::Unavailable(format!("Could not send uBridge command: {error}"))
                })?;
            let mut reply = String::new();
            loop {
                let mut line = String::new();
                let read = stream.read_line(&mut line).await.map_err(|error| {
                    RuntimeError::Unavailable(format!("Could not read uBridge response: {error}"))
                })?;
                if read == 0 {
                    return Err(RuntimeError::Unavailable(
                        "uBridge closed its control connection without replying".to_owned(),
                    ));
                }
                if reply.len() + line.len() > MAX_REPLY_BYTES {
                    return Err(RuntimeError::Failed(
                        "uBridge response exceeded the controller limit".to_owned(),
                    ));
                }
                let final_reply = is_final_reply(&line);
                reply.push_str(&line);
                if final_reply {
                    break;
                }
            }
            if reply
                .lines()
                .last()
                .is_some_and(|line| !line.starts_with("100-"))
            {
                if reply.contains("Operation not permitted") || reply.contains("EPERM") {
                    return Err(RuntimeError::Unavailable(format!(
                        "uBridge needs CAP_NET_ADMIN and CAP_NET_RAW for kernel networking: {}",
                        reply.trim()
                    )));
                }
                return Err(RuntimeError::Failed(format!(
                    "uBridge command failed: {}",
                    reply.trim()
                )));
            }
            Ok(reply)
        })
        .await;
        match result {
            Ok(inner) => inner,
            Err(_) => {
                // A daemon that stops answering is wedged: drop it so the next command starts a
                // fresh one instead of every later command timing out too.
                tracing::warn!(%command, "uBridge command timed out; restarting the daemon");
                let mut daemon = self.daemon.lock().await;
                if let Some(mut child) = daemon.take() {
                    let _ = child.start_kill();
                    let _ = timeout(Duration::from_secs(2), child.wait()).await;
                }
                reap_stray_daemons(&self.binary, &self.socket, None);
                drop(daemon);
                self.forget_runtime_state().await;
                Err(RuntimeError::Unavailable(
                    "uBridge stopped responding and was restarted; start the affected devices again".to_owned(),
                ))
            }
        }
    }

    async fn ensure_started(&self) -> Result<(), RuntimeError> {
        let mut daemon = self.daemon.lock().await;
        let owned_daemon_running = match daemon.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) => {
                    daemon.take();
                    false
                }
                Err(error) => {
                    return Err(RuntimeError::Unavailable(format!(
                        "Could not inspect the uBridge process: {error}"
                    )));
                }
            },
            None => false,
        };
        if owned_daemon_running {
            if can_connect(&self.socket).await {
                return Ok(());
            }
            if wait_for_socket(&self.socket).await.is_ok() {
                return Ok(());
            }
            // The daemon we own is alive but wedged: replace it.
            if let Some(mut child) = daemon.take() {
                let _ = child.start_kill();
                let _ = timeout(Duration::from_secs(2), child.wait()).await;
            }
            self.forget_runtime_state().await;
        }

        if can_connect(&self.socket).await {
            // An orphan from a previous controller instance still answers: ask it to stop.
            if stop_existing_ubridge(&self.socket).await.is_err() {
                reap_stray_daemons(&self.binary, &self.socket, None);
            }
            self.forget_runtime_state().await;
        }
        // Anything still serving our socket is wedged or orphaned: kill it before starting fresh.
        reap_stray_daemons(&self.binary, &self.socket, None);
        if let Some(parent) = self.socket.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                RuntimeError::Failed(format!("Could not create uBridge state directory: {error}"))
            })?;
        }
        let mut last_error = None;
        for _attempt in 0..2 {
            match fs::remove_file(&self.socket) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(RuntimeError::Failed(format!(
                        "Could not remove stale uBridge socket: {error}"
                    )));
                }
            }
            let child = Command::new(&self.binary)
                .arg("-U")
                .arg(&self.socket)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|error| {
                    RuntimeError::Unavailable(format!(
                        "Could not start upstream uBridge executable '{}': {error}",
                        self.binary.display()
                    ))
                })?;
            *daemon = Some(child);
            match wait_for_socket(&self.socket).await {
                Ok(()) => return Ok(()),
                Err(error) => {
                    last_error = Some(error);
                    if let Some(mut child) = daemon.take() {
                        let _ = child.start_kill();
                        let _ = timeout(Duration::from_secs(2), child.wait()).await;
                    }
                    reap_stray_daemons(&self.binary, &self.socket, None);
                }
            }
        }
        Err(last_error.expect("two attempts were made"))
    }

    async fn forget_runtime_state(&self) {
        self.link_bridges.lock().await.clear();
        self.host_bridge_taps.lock().await.clear();
    }

    /// Stop the daemon once no link endpoint needs it (for example after the last project is
    /// closed). It is started again on demand, so nothing stale or wedged survives between labs.
    pub async fn release_if_idle(&self) {
        if !self.link_bridges.lock().await.is_empty() {
            return;
        }
        let mut daemon = self.daemon.lock().await;
        if let Some(mut child) = daemon.take() {
            let _ = child.start_kill();
            let _ = timeout(Duration::from_secs(3), child.wait()).await;
        }
        reap_stray_daemons(&self.binary, &self.socket, None);
        match fs::remove_file(&self.socket) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(%error, "could not remove uBridge control socket"),
        }
    }
}
