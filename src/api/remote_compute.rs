//! Remote computes: another network-simulator instance driven over its `/v3` API.
//!
//! The controller keeps the authoritative topology. A node whose `compute_id` is not `local` is
//! mirrored into a project with the same ID on the remote instance (the remote runs it with its own
//! QEMU/Docker/VPCS/Dynamips), and lifecycle, deletion, status and links are forwarded there.

use super::*;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

fn tokens() -> &'static Mutex<HashMap<String, String>> {
    static TOKENS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remote_error(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_GATEWAY, message)
}

pub(crate) struct RemoteClient {
    pub compute_id: String,
    pub host: String,
    base: String,
    user: String,
    password: String,
    http: reqwest::Client,
}

pub(crate) fn is_remote(node_or_compute: &Value) -> Option<&str> {
    node_or_compute
        .get("compute_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && *id != "local")
}

impl RemoteClient {
    pub(crate) async fn for_compute(state: &AppState, compute_id: &str) -> Result<Self, ApiError> {
        let stored: String =
            sqlx::query_scalar("SELECT settings_json FROM controller_settings WHERE singleton = 1")
                .fetch_one(state.store.pool())
                .await?;
        let settings = decode_json(stored)?;
        let compute = settings
            .pointer(&format!("/computes/{compute_id}"))
            .ok_or_else(|| ApiError::not_found(format!("Compute {compute_id} does not exist")))?;
        let host = compute["host"].as_str().unwrap_or_default().to_owned();
        let protocol = compute["protocol"].as_str().unwrap_or("http");
        let port = compute["port"].as_u64().unwrap_or(3080);
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .connect_timeout(Duration::from_secs(5))
            .danger_accept_invalid_certs(compute["accept_invalid_certs"].as_bool().unwrap_or(false))
            .build()
            .map_err(|error| remote_error(error.to_string()))?;
        Ok(Self {
            compute_id: compute_id.to_owned(),
            base: format!("{protocol}://{host}:{port}"),
            host,
            user: compute["user"].as_str().unwrap_or_default().to_owned(),
            password: compute["password"].as_str().unwrap_or_default().to_owned(),
            http,
        })
    }

    async fn login(&self) -> Result<Option<String>, ApiError> {
        if self.user.is_empty() {
            return Ok(None);
        }
        let response = self
            .http
            .post(format!("{}/v3/access/users/authenticate", self.base))
            .json(&json!({"username": self.user, "password": self.password}))
            .send()
            .await
            .map_err(|error| remote_error(format!("Compute {} is unreachable: {error}", self.compute_id)))?;
        if !response.status().is_success() {
            return Err(remote_error(format!(
                "Compute {} rejected the credentials ({})",
                self.compute_id,
                response.status()
            )));
        }
        let body: Value = response.json().await.map_err(|error| remote_error(error.to_string()))?;
        let token = body["access_token"].as_str().map(str::to_owned);
        if let Some(token) = &token {
            tokens().lock().unwrap().insert(self.compute_id.clone(), token.clone());
        }
        Ok(token)
    }

    /// Sends a request to the remote `/v3` API, logging in lazily and once more on a 401.
    pub(crate) async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(StatusCode, Value), ApiError> {
        for attempt in 0..2 {
            let cached = tokens().lock().unwrap().get(&self.compute_id).cloned();
            let token = match cached {
                Some(token) => Some(token),
                None if attempt == 1 => self.login().await?,
                None => None,
            };
            let mut request = self.http.request(method.clone(), format!("{}{path}", self.base));
            if let Some(token) = &token {
                request = request.bearer_auth(token);
            }
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = request.send().await.map_err(|error| {
                remote_error(format!("Compute {} is unreachable: {error}", self.compute_id))
            })?;
            let status = StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            if status == StatusCode::UNAUTHORIZED && attempt == 0 {
                tokens().lock().unwrap().remove(&self.compute_id);
                if self.user.is_empty() {
                    return Err(remote_error(format!(
                        "Compute {} requires authentication; set a user and password on the compute",
                        self.compute_id
                    )));
                }
                self.login().await?;
                continue;
            }
            let text = response.text().await.unwrap_or_default();
            let value = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "message": text }));
            return Ok((status, value));
        }
        Err(remote_error("Remote compute authentication failed"))
    }

    pub(crate) async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, ApiError> {
        let (status, value) = self.request(method, path, body).await?;
        if status.is_success() {
            Ok(value)
        } else {
            let detail = value["message"]
                .as_str()
                .or_else(|| value["detail"].as_str())
                .unwrap_or("request failed");
            Err(ApiError::new(
                if status.is_client_error() { status } else { StatusCode::BAD_GATEWAY },
                format!("Compute {}: {detail}", self.compute_id),
            ))
        }
    }

    /// Makes sure the mirror project exists and is open on the remote instance.
    pub(crate) async fn ensure_project(&self, state: &AppState, project_id: &str) -> Result<(), ApiError> {
        let (status, _) = self
            .request(reqwest::Method::GET, &format!("/v3/projects/{project_id}"), None)
            .await?;
        if status == StatusCode::NOT_FOUND {
            let name: String = sqlx::query_scalar("SELECT name FROM projects WHERE project_id = ?")
                .bind(project_id)
                .fetch_optional(state.store.pool())
                .await?
                .unwrap_or_else(|| project_id.to_owned());
            self.call(
                reqwest::Method::POST,
                "/v3/projects",
                Some(&json!({"project_id": project_id, "name": format!("{name} ({project_id})")})),
            )
            .await?;
        }
        self.call(reqwest::Method::POST, &format!("/v3/projects/{project_id}/open"), Some(&json!({})))
            .await?;
        Ok(())
    }

    /// Probes the remote instance and returns its version and local compute details.
    pub(crate) async fn probe(&self) -> Result<Value, ApiError> {
        let version = self.call(reqwest::Method::GET, "/v3/version", None).await?;
        Ok(version)
    }
}

/// Creates the node on the remote compute and returns the controller-side node record.
pub(crate) async fn create_remote_node(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    mut node: Value,
) -> Result<Response, ApiError> {
    ensure_project_exists_pool(state.store.pool(), project_id).await?;
    let client = RemoteClient::for_compute(state, compute_id).await?;
    client.ensure_project(state, project_id).await?;
    node["compute_id"] = json!("local");
    node.as_object_mut().map(|object| {
        object.remove("project_id");
    });
    let mut created = client
        .call(reqwest::Method::POST, &format!("/v3/projects/{project_id}/nodes"), Some(&node))
        .await?;
    created["compute_id"] = json!(compute_id);
    created["project_id"] = json!(project_id);
    created["console_host"] = json!(client.host);
    let node_id = created["node_id"]
        .as_str()
        .ok_or_else(|| remote_error("Remote compute did not return a node_id"))?
        .to_owned();
    let name = created["name"].as_str().map(str::to_owned);
    let mut tx = state.store.begin_write().await?;
    sqlx::query("INSERT OR REPLACE INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)")
        .bind(project_id)
        .bind("node")
        .bind(&node_id)
        .bind(name)
        .bind(serde_json::to_string(&created).map_err(internal_json_error)?)
        .execute(&mut *tx)
        .await?;
    let event = Store::append_event(&mut tx, project_id, "node.created", &created).await?;
    tx.commit().await?;
    state.store.publish(event);
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// Forwards a lifecycle action to the remote compute and returns the resulting status.
pub(crate) async fn remote_lifecycle(
    state: &AppState,
    project_id: &str,
    node: &mut Value,
    action: NodeAction,
) -> Result<String, ApiError> {
    let compute_id = is_remote(node).unwrap_or_default().to_owned();
    let node_id = node["node_id"].as_str().unwrap_or_default().to_owned();
    let client = RemoteClient::for_compute(state, &compute_id).await?;
    if let Err(error) = client.ensure_project(state, project_id).await {
        if matches!(action, NodeAction::Stop) && error.status == StatusCode::BAD_GATEWAY {
            // Closing a project must not fail because its compute is offline.
            tracing::warn!(error = %error.message, %compute_id, %node_id, "remote compute is unreachable; marking the node stopped");
            return Ok("stopped".to_owned());
        }
        return Err(error);
    }
    let verb = match action {
        NodeAction::Start => "start",
        NodeAction::Stop => "stop",
        NodeAction::Suspend => "suspend",
        NodeAction::Reload => "reload",
    };
    let path = format!("/v3/projects/{project_id}/nodes/{node_id}/{verb}");
    let result = client.call(reqwest::Method::POST, &path, Some(&json!({}))).await?;
    for key in ["console", "aux", "console_type", "status"] {
        if let Some(value) = result.get(key) {
            node[key] = value.clone();
        }
    }
    node["console_host"] = json!(client.host);
    Ok(result["status"].as_str().unwrap_or(match action {
        NodeAction::Stop => "stopped",
        NodeAction::Suspend => "suspended",
        _ => "started",
    }).to_owned())
}

/// Deletes the node on the remote compute; a node that is already gone there is not an error.
pub(crate) async fn remote_delete_node(
    state: &AppState,
    project_id: &str,
    node: &Value,
) -> Result<(), ApiError> {
    let Some(compute_id) = is_remote(node) else { return Ok(()) };
    let node_id = node["node_id"].as_str().unwrap_or_default();
    let client = RemoteClient::for_compute(state, compute_id).await?;
    let (status, value) = client
        .request(reqwest::Method::DELETE, &format!("/v3/projects/{project_id}/nodes/{node_id}"), None)
        .await?;
    if status.is_success() || status == StatusCode::NOT_FOUND {
        Ok(())
    } else {
        Err(remote_error(format!(
            "Compute {compute_id}: could not delete node: {}",
            value["message"].as_str().unwrap_or("request failed")
        )))
    }
}

/// Refreshes `status` of every remote node of a project in one request per compute.
pub(crate) async fn refresh_remote_statuses(state: &AppState, project_id: &str, nodes: &mut [Value]) {
    let mut by_compute: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        if let Some(compute_id) = is_remote(node) {
            by_compute.entry(compute_id.to_owned()).or_default().push(index);
        }
    }
    for (compute_id, indexes) in by_compute {
        let remote_nodes = async {
            let client = RemoteClient::for_compute(state, &compute_id).await?;
            client
                .call(reqwest::Method::GET, &format!("/v3/projects/{project_id}/nodes"), None)
                .await
        }
        .await;
        match remote_nodes {
            Ok(Value::Array(remote)) => {
                for index in indexes {
                    let id = nodes[index]["node_id"].as_str().unwrap_or_default().to_owned();
                    if let Some(found) = remote.iter().find(|n| n["node_id"].as_str() == Some(id.as_str())) {
                        for key in ["status", "console", "aux"] {
                            if let Some(value) = found.get(key) {
                                nodes[index][key] = value.clone();
                            }
                        }
                        nodes[index]["runtime_missing"] = json!(false);
                    } else {
                        nodes[index]["runtime_missing"] = json!(true);
                    }
                }
            }
            Ok(_) | Err(_) => {
                for index in indexes {
                    nodes[index]["status"] = json!("stopped");
                    nodes[index]["runtime_missing"] = json!(true);
                }
            }
        }
    }
}

pub(crate) enum LinkPlacement {
    Local,
    SameRemote(String),
    /// Endpoints on different computes; entry `i` is the compute hosting endpoint `i`.
    Cross(Vec<String>),
}

/// Decides where a link is built from the computes of its two endpoint nodes.
pub(crate) async fn link_placement(
    state: &AppState,
    project_id: &str,
    link: &Value,
) -> Result<LinkPlacement, ApiError> {
    let mut computes: Vec<String> = Vec::new();
    for endpoint in link["nodes"].as_array().into_iter().flatten() {
        let node_id = endpoint["node_id"].as_str().unwrap_or_default();
        let row = sqlx::query(
            "SELECT object_json FROM topology_objects WHERE project_id = ? AND kind = 'node' AND object_id = ?",
        )
        .bind(project_id)
        .bind(node_id)
        .fetch_optional(state.store.pool())
        .await?;
        let node = match row {
            Some(row) => decode_json(row.get::<String, _>("object_json"))?,
            None => continue,
        };
        computes.push(is_remote(&node).unwrap_or("local").to_owned());
    }
    if computes.iter().all(|id| id == "local") {
        return Ok(LinkPlacement::Local);
    }
    if computes.len() == 2 && computes[0] != computes[1] {
        return Ok(LinkPlacement::Cross(computes));
    }
    Ok(LinkPlacement::SameRemote(computes.into_iter().next().unwrap_or_default()))
}

/// Creates the link on the remote compute that hosts both endpoints and records it locally.
pub(crate) async fn create_remote_link(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    mut link: Value,
) -> Result<Response, ApiError> {
    let client = RemoteClient::for_compute(state, compute_id).await?;
    client.ensure_project(state, project_id).await?;
    let body = json!({
        "link_id": link["link_id"],
        "nodes": link["nodes"].as_array().into_iter().flatten().map(|endpoint| json!({
            "node_id": endpoint["node_id"],
            "adapter_number": endpoint["adapter_number"],
            "port_number": endpoint["port_number"],
        })).collect::<Vec<_>>(),
    });
    client
        .call(reqwest::Method::POST, &format!("/v3/projects/{project_id}/links"), Some(&body))
        .await?;
    link["remote_compute_id"] = json!(compute_id);
    create_topology_object(state.clone(), project_id, "link", "link_id", link).await
}

/// Removes a link from the remote compute; a link that is already gone there is not an error.
pub(crate) async fn remote_delete_link(state: &AppState, project_id: &str, link: &Value) -> Result<(), ApiError> {
    let Some(compute_id) = link["remote_compute_id"].as_str() else { return Ok(()) };
    let link_id = link["link_id"].as_str().unwrap_or_default();
    let client = RemoteClient::for_compute(state, compute_id).await?;
    let (status, value) = client
        .request(reqwest::Method::DELETE, &format!("/v3/projects/{project_id}/links/{link_id}"), None)
        .await?;
    if status.is_success() || status == StatusCode::NOT_FOUND {
        Ok(())
    } else {
        Err(remote_error(format!(
            "Compute {compute_id}: could not delete link: {}",
            value["message"].as_str().unwrap_or("request failed")
        )))
    }
}

/// Deletes the mirror project from every remote compute that hosts one of `nodes` (best effort).
pub(crate) async fn delete_remote_projects(state: &AppState, project_id: &str, nodes: &[Value]) {
    let mut computes: Vec<String> = nodes.iter().filter_map(|node| is_remote(node).map(str::to_owned)).collect();
    computes.sort();
    computes.dedup();
    for compute_id in computes {
        let result = async {
            let client = RemoteClient::for_compute(state, &compute_id).await?;
            client
                .request(reqwest::Method::DELETE, &format!("/v3/projects/{project_id}"), None)
                .await
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(error = %error.message, %compute_id, %project_id, "could not remove the mirror project from the remote compute");
        }
    }
}

impl RemoteClient {
    /// Bearer token for WebSocket upgrades (logs in when the compute needs credentials).
    async fn bearer(&self) -> Option<String> {
        if let Some(token) = tokens().lock().unwrap().get(&self.compute_id).cloned() {
            return Some(token);
        }
        self.login().await.ok().flatten()
    }
}

/// Bridges a browser console WebSocket to the node's console WebSocket on the remote compute.
pub(crate) async fn bridge_remote_console(
    state: AppState,
    compute_id: String,
    path: String,
    socket: axum::extract::ws::WebSocket,
) {
    use axum::extract::ws::Message as Local;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message as Remote};
    let mut socket = socket;
    let connect = async {
        let client = RemoteClient::for_compute(&state, &compute_id).await?;
        let url = client.base.replacen("http", "ws", 1) + &path;
        let mut request = url.into_client_request().map_err(|e| remote_error(e.to_string()))?;
        if let Some(token) = client.bearer().await {
            request.headers_mut().insert(
                "authorization",
                format!("Bearer {token}").parse().map_err(|_| remote_error("invalid token"))?,
            );
        }
        tokio_tungstenite::connect_async(request)
            .await
            .map_err(|e| remote_error(format!("Could not open the remote console: {e}")))
    }
    .await;
    let (remote, _) = match connect {
        Ok(pair) => pair,
        Err(error) => {
            let _ = socket.send(Local::Text(format!("\r\n[{}]\r\n", error.message).into())).await;
            return;
        }
    };
    let (mut remote_tx, mut remote_rx) = remote.split();
    let (mut local_tx, mut local_rx) = socket.split();
    let to_remote = async {
        while let Some(Ok(message)) = local_rx.next().await {
            let forwarded = match message {
                Local::Text(text) => Remote::Text(text.as_str().into()),
                Local::Binary(data) => Remote::Binary(data),
                Local::Close(_) => break,
                _ => continue,
            };
            if remote_tx.send(forwarded).await.is_err() {
                break;
            }
        }
        let _ = remote_tx.close().await;
    };
    let to_local = async {
        while let Some(Ok(message)) = remote_rx.next().await {
            let forwarded = match message {
                Remote::Text(text) => Local::Text(text.as_str().into()),
                Remote::Binary(data) => Local::Binary(data),
                Remote::Close(_) => break,
                _ => continue,
            };
            if local_tx.send(forwarded).await.is_err() {
                break;
            }
        }
    };
    tokio::select! { _ = to_remote => {}, _ = to_local => {} }
}
