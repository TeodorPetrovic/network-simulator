use super::*;

pub(super) fn console_bind_address(value: Option<&str>) -> Result<std::net::IpAddr, RuntimeError> {
    match value {
        None => Ok(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
        Some(value) => value.parse().map_err(|error| {
            RuntimeError::Failed(format!("Invalid NETWORK_SIMULATOR_CONSOLE_BIND IP address '{value}': {error}"))
        }),
    }
}

impl DockerRuntime {
    pub(super) async fn prepare_console_host(
        &self,
        options: &DockerTemplateOptions,
    ) -> Result<Option<DockerConsoleHost>, RuntimeError> {
        let console_type = options.console_type.as_str();
        if console_type == "vnc"
            && let Some(vnc_port) = options.console_vnc_port
        {
            return Ok(Some(DockerConsoleHost {
                console_type: "vnc".to_owned(),
                console_port: available_tcp_port().await?,
                http_port: vnc_port,
                http_path: "/".to_owned(),
                resolution: options.console_resolution.clone(),
                display: None,
                vnc_processes: Vec::new(),
                http_task: None,
            }));
        }
        if console_type == "vnc" {
            return self
                .start_vnc_console(&options.console_resolution)
                .await
                .map(Some);
        }
        if console_type == "http" || console_type == "https" {
            let port = available_tcp_port().await?;
            return Ok(Some(DockerConsoleHost {
                console_type: console_type.to_owned(),
                console_port: port,
                http_port: options.console_http_port.unwrap_or(80),
                http_path: options
                    .console_http_path
                    .clone()
                    .unwrap_or_else(|| "/".to_owned()),
                resolution: options.console_resolution.clone(),
                display: None,
                vnc_processes: Vec::new(),
                http_task: None,
            }));
        }
        Ok(None)
    }

    async fn start_tigervnc_console(
        &self,
        tigervnc: &Path,
        resolution: &str,
        forced_display: Option<u16>,
    ) -> Result<DockerConsoleHost, RuntimeError> {
        let display = match forced_display {
            Some(display) => display,
            None => (10..=999)
                .find(|display| !Path::new(&format!("/tmp/.X11-unix/X{display}")).exists())
                .ok_or_else(|| {
                    RuntimeError::Unavailable(
                        "No free X11 display is available for Docker VNC".to_owned(),
                    )
                })?,
        };
        let console_port = available_tcp_port().await?;
        let mut process = Command::new(tigervnc)
            .args([
                "-extension",
                "MIT-SHM",
                "-geometry",
                resolution,
                "-depth",
                "16",
                "-interface",
                "127.0.0.1",
                "-rfbport",
                console_port.to_string().as_str(),
                "-AlwaysShared",
                "-SecurityTypes",
                "None",
                "-desktop",
                "network-simulator",
            ])
            .arg(format!(":{display}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                RuntimeError::Unavailable(format!(
                    "Docker VNC console is unsupported: could not start TigerVNC '{}': {error}",
                    tigervnc.display()
                ))
            })?;
        let socket_path = PathBuf::from(format!("/tmp/.X11-unix/X{display}"));
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], console_port));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !(socket_path.exists() && TcpStream::connect(address).await.is_ok()) {
            if let Some(status) = process.try_wait().map_err(|error| {
                RuntimeError::Unavailable(format!("Could not inspect TigerVNC startup: {error}"))
            })? {
                return Err(RuntimeError::Failed(format!(
                    "TigerVNC exited during Docker VNC startup ({status})"
                )));
            }
            if tokio::time::Instant::now() >= deadline {
                let _ = process.start_kill();
                return Err(RuntimeError::Unavailable(
                    "Docker VNC console is unsupported: TigerVNC did not open its display or port"
                        .to_owned(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(DockerConsoleHost {
            console_type: "vnc".to_owned(),
            console_port,
            http_port: 0,
            http_path: "/".to_owned(),
            resolution: resolution.to_owned(),
            display: Some(display),
            vnc_processes: vec![process],
            http_task: None,
        })
    }

    pub(super) async fn start_vnc_console(
        &self,
        resolution: &str,
    ) -> Result<DockerConsoleHost, RuntimeError> {
        // GNS3 runs one TigerVNC process that is both the X server and the VNC
        // server; prefer it and fall back to Xvfb plus x11vnc.
        if let Some(tigervnc) = runtime_program("NETWORK_SIMULATOR_TIGERVNC", "Xtigervnc")
            .or_else(|| runtime_program("NETWORK_SIMULATOR_TIGERVNC", "Xvnc"))
        {
            return self
                .start_tigervnc_console(&tigervnc, resolution, None)
                .await;
        }
        let xvfb = runtime_program("NETWORK_SIMULATOR_XVFB", "Xvfb");
        let x11vnc = runtime_program("NETWORK_SIMULATOR_X11VNC", "x11vnc");
        if let Some(error) = docker_vnc_tools_error(xvfb.is_some(), x11vnc.is_some()) {
            return Err(error);
        }
        let (Some(xvfb), Some(x11vnc)) = (xvfb, x11vnc) else {
            unreachable!("Docker VNC tools were validated above")
        };
        let display = (10..=999)
            .find(|display| !Path::new(&format!("/tmp/.X11-unix/X{display}")).exists())
            .ok_or_else(|| {
                RuntimeError::Unavailable(
                    "No free X11 display is available for Docker VNC".to_owned(),
                )
            })?;
        let console_port = available_tcp_port().await?;
        let screen = format!("{resolution}x16");
        let mut xvfb_process = Command::new(&xvfb)
            .args(["-screen", "0", &screen, "-nolisten", "tcp", "-ac"])
            .arg(format!(":{display}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                RuntimeError::Unavailable(format!(
                    "Docker VNC console is unsupported: could not start Xvfb '{}': {error}",
                    xvfb.display()
                ))
            })?;
        let socket_path = PathBuf::from(format!("/tmp/.X11-unix/X{display}"));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !socket_path.exists() {
            if let Some(status) = xvfb_process.try_wait().map_err(|error| {
                RuntimeError::Unavailable(format!("Could not inspect Xvfb startup: {error}"))
            })? {
                return Err(RuntimeError::Failed(format!(
                    "Xvfb exited during Docker VNC startup ({status})"
                )));
            }
            if tokio::time::Instant::now() >= deadline {
                let _ = xvfb_process.start_kill();
                return Err(RuntimeError::Unavailable(
                    "Docker VNC console is unsupported: Xvfb did not create its display socket"
                        .to_owned(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let display_name = format!(":{display}");
        let console_port_text = console_port.to_string();
        let mut x11vnc_process = Command::new(&x11vnc)
            .args([
                "-display",
                display_name.as_str(),
                "-rfbport",
                console_port_text.as_str(),
                "-localhost",
                "-forever",
                "-shared",
                "-nopw",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                RuntimeError::Unavailable(format!(
                    "Docker VNC console is unsupported: could not start x11vnc '{}': {error}",
                    x11vnc.display()
                ))
            })?;
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], console_port));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if TcpStream::connect(address).await.is_ok() {
                break;
            }
            if let Some(status) = x11vnc_process.try_wait().map_err(|error| {
                RuntimeError::Unavailable(format!("Could not inspect x11vnc startup: {error}"))
            })? {
                let _ = xvfb_process.start_kill();
                return Err(RuntimeError::Failed(format!(
                    "x11vnc exited during Docker VNC startup ({status})"
                )));
            }
            if tokio::time::Instant::now() >= deadline {
                let _ = x11vnc_process.start_kill();
                let _ = xvfb_process.start_kill();
                return Err(RuntimeError::Unavailable(
                    "Docker VNC console is unsupported: x11vnc did not open its TCP port"
                        .to_owned(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(DockerConsoleHost {
            console_type: "vnc".to_owned(),
            console_port,
            http_port: 0,
            http_path: "/".to_owned(),
            resolution: resolution.to_owned(),
            display: Some(display),
            vnc_processes: vec![xvfb_process, x11vnc_process],
            http_task: None,
        })
    }

    /// The X/VNC server of a Docker VNC node lives in this process: after a controller or host
    /// restart the container is still there (with `DISPLAY=:N` baked in) but nobody serves
    /// display N, so the guest app dies with "could not open display". Start it again on the
    /// same display before the container starts (GNS3 does the same on every node start).
    pub(super) async fn ensure_vnc_console_host(
        &self,
        container_id: &str,
    ) -> Result<(), RuntimeError> {
        if self.console_hosts.lock().await.contains_key(container_id) {
            return Ok(());
        }
        let Ok(environment) = self
            .command(
                [
                    "inspect",
                    "--format",
                    "{{range .Config.Env}}{{println .}}{{end}}",
                    container_id,
                ],
                DOCKER_TIMEOUT,
            )
            .await
        else {
            return Ok(());
        };
        let Some(display) = environment
            .lines()
            .find_map(|line| line.strip_prefix("DISPLAY=:"))
            .and_then(|value| value.trim().parse::<u16>().ok())
        else {
            return Ok(());
        };
        let Some(tigervnc) = runtime_program("NETWORK_SIMULATOR_TIGERVNC", "Xtigervnc")
            .or_else(|| runtime_program("NETWORK_SIMULATOR_TIGERVNC", "Xvnc"))
        else {
            return Ok(());
        };
        let host = self
            .start_tigervnc_console(&tigervnc, "1024x768", Some(display))
            .await?;
        self.console_hosts
            .lock()
            .await
            .insert(container_id.to_owned(), host);
        Ok(())
    }

    pub async fn console_port(&self, container_id: &str) -> Option<u16> {
        self.console_hosts
            .lock()
            .await
            .get(container_id)
            .map(|host| host.console_port)
    }

    /// Opens a byte stream to `127.0.0.1:port` inside the container (used by the web proxy).
    pub fn open_container_stream(
        &self,
        container_id: &str,
        port: u16,
    ) -> Result<ContainerStream, RuntimeError> {
        self.ensure_managed_container(container_id)?;
        let mut child = Command::new(&self.binary)
            .args(["exec", "-i", container_id, "/gns3/bin/busybox", "nc", "127.0.0.1", &port.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| RuntimeError::Unavailable(format!("Could not start the Docker web bridge: {error}")))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(RuntimeError::Failed("Docker web bridge has no streams".to_owned()));
        };
        Ok(ContainerStream { _child: child, stdin, stdout })
    }

    pub fn attach_aux_process(&self, container_id: &str) -> Result<Child, RuntimeError> {
        self.ensure_managed_container(container_id)?;
        let command = docker_aux_exec_command(&self.binary, container_id)?;
        let mut process = Command::new("script");
        process
            .args(["-qfc", command.as_str(), "/dev/null"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        process.spawn().map_err(|error| {
            RuntimeError::Unavailable(format!(
                "Docker auxiliary console is unsupported: could not start its PTY with script: {error}"
            ))
        })
    }

    pub(super) async fn start_http_console(&self, container_id: &str) -> Result<(), RuntimeError> {
        let mut hosts = self.console_hosts.lock().await;
        let Some(host) = hosts.get_mut(container_id) else {
            return Ok(());
        };
        let raw_vnc = host.console_type == "vnc" && host.vnc_processes.is_empty();
        if !(raw_vnc || matches!(host.console_type.as_str(), "http" | "https"))
            || host.http_task.is_some()
        {
            return Ok(());
        }
        let bind_address = console_bind_address(std::env::var("NETWORK_SIMULATOR_CONSOLE_BIND").ok().as_deref())?;
        let listener = TcpListener::bind((bind_address, host.console_port))
            .await
            .map_err(|error| {
                RuntimeError::Unavailable(format!(
                    "Could not start Docker {} console on port {}: {error}",
                    host.console_type, host.console_port
                ))
            })?;
        let docker = self.binary.clone();
        let container_id = container_id.to_owned();
        let target_port = host.http_port;
        let console_port = host.console_port;
        let web_path = host.http_path.clone();
        let resolution = host.resolution.clone();
        host.http_task = Some(tokio::spawn(async move {
            tracing::debug!(%container_id, %web_path, %resolution, "starting Docker web console proxy");
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let docker = docker.clone();
                let container_id = container_id.clone();
                tokio::spawn(async move {
                    let rewrite = (!raw_vnc).then_some(console_port);
                    if let Err(error) =
                        proxy_docker_stream(stream, &docker, &container_id, target_port, rewrite)
                            .await
                    {
                        tracing::debug!(error = %error.message(), %container_id, "Docker web console proxy disconnected");
                    }
                });
            }
        }));
        Ok(())
    }

    pub(super) async fn stop_http_console(&self, container_id: &str) {
        if let Some(host) = self.console_hosts.lock().await.get_mut(container_id)
            && let Some(task) = host.http_task.take()
        {
            task.abort();
        }
    }

    pub(super) async fn stop_console_host(&self, container_id: &str) {
        let Some(mut host) = self.console_hosts.lock().await.remove(container_id) else {
            return;
        };
        if let Some(task) = host.http_task.take() {
            task.abort();
        }
        for mut process in host.vnc_processes.drain(..).rev() {
            if process.try_wait().ok().flatten().is_none() {
                let _ = process.start_kill();
                let _ = timeout(Duration::from_secs(2), process.wait()).await;
            }
        }
    }

    pub async fn resize_tty(
        &self,
        container_id: &str,
        rows: u16,
        columns: u16,
    ) -> Result<(), RuntimeError> {
        if rows == 0 || columns == 0 {
            return Err(RuntimeError::Failed(
                "Docker console rows and columns must be greater than zero".to_owned(),
            ));
        }
        self.ensure_managed_container(container_id)?;
        let mut socket = UnixStream::connect(&self.socket).await.map_err(|error| {
            RuntimeError::Unavailable(format!(
                "Could not connect to Docker Engine socket '{}': {error}",
                self.socket.display()
            ))
        })?;
        let request = format!(
            "POST /containers/{container_id}/resize?h={rows}&w={columns} HTTP/1.1\r\nHost: docker\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        socket
            .write_all(request.as_bytes())
            .await
            .map_err(|error| {
                RuntimeError::Unavailable(format!(
                    "Could not send Docker TTY resize request: {error}"
                ))
            })?;
        let mut response = Vec::new();
        timeout(DOCKER_TIMEOUT, socket.read_to_end(&mut response))
            .await
            .map_err(|_| {
                RuntimeError::Unavailable("Docker TTY resize request timed out".to_owned())
            })?
            .map_err(|error| {
                RuntimeError::Unavailable(format!(
                    "Could not read Docker TTY resize response: {error}"
                ))
            })?;
        let status_line = String::from_utf8_lossy(&response)
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned();
        if !status_line
            .split_whitespace()
            .nth(1)
            .is_some_and(|status| matches!(status, "200" | "201" | "204"))
        {
            return Err(RuntimeError::Failed(format!(
                "Docker TTY resize failed: {status_line}"
            )));
        }
        Ok(())
    }

    pub fn attach_process(
        &self,
        container_id: &str,
    ) -> Result<tokio::process::Child, RuntimeError> {
        self.ensure_managed_container(container_id)?;
        let docker_binary = self.binary.to_string_lossy();
        let docker_binary = shlex::try_quote(&docker_binary).map_err(|_| {
            RuntimeError::Failed("Docker CLI path cannot be quoted safely".to_owned())
        })?;
        // `script` allocates a PTY of size 0x0, and `docker attach` copies that size onto the
        // container's TTY. Readline then believes the screen has no columns and stops drawing the
        // prompt and typed characters. Give the local PTY a sane size first; the browser sends the
        // real size afterwards through the resize control frame.
        let attach_command = format!(
            "stty rows 24 cols 80; {docker_binary} attach --sig-proxy=false --detach-keys=ctrl-p,ctrl-q {container_id}"
        );
        let mut command = Command::new("script");
        command
            .args(["-qfc", attach_command.as_str(), "/dev/null"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command.spawn().map_err(|error| {
            RuntimeError::Unavailable(format!(
                "Could not start the Docker console terminal for container '{container_id}': {error}"
            ))
        })
    }
}

/// Duplex stream over a `docker exec nc` child; the child is killed when dropped.
pub struct ContainerStream {
    _child: Child,
    stdin: tokio::process::ChildStdin,
    stdout: tokio::process::ChildStdout,
}

impl tokio::io::AsyncRead for ContainerStream {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stdout).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for ContainerStream {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.stdin).poll_write(cx, buf)
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stdin).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stdin).poll_shutdown(cx)
    }
}
