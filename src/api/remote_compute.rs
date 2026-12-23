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

/// Appends a cleanup/rollback failure to the primary error without changing its
/// status, so callers see the original failure and the orphaned mirror state.
pub(crate) fn with_rollback_failure(
    mut error: ApiError,
    rollback: Result<(), String>,
    context: &str,
) -> ApiError {
    if let Err(detail) = rollback {
        error.message = format!("{}; {context} failed: {detail}", error.message);
    }
    error
}

async fn delete_remote_node_for_client(
    client: &RemoteClient,
    project_id: &str,
    node_id: &str,
) -> Result<(), String> {
    let (status, value) = client
        .request(
            reqwest::Method::DELETE,
            &format!("/v3/projects/{project_id}/nodes/{node_id}"),
            None,
        )
        .await
        .map_err(|error| error.message)?;
    if status.is_success() || status == StatusCode::NOT_FOUND {
        Ok(())
    } else {
        Err(format!(
            "Compute {}: could not roll back node {node_id}: {}",
            client.compute_id,
            value["message"].as_str().unwrap_or("request failed")
        ))
    }
}

async fn delete_remote_project(client: &RemoteClient, project_id: &str) -> Result<(), String> {
    let (status, value) = client
        .request(
            reqwest::Method::DELETE,
            &format!("/v3/projects/{project_id}"),
            None,
        )
        .await
        .map_err(|error| error.message)?;
    if status.is_success() || status == StatusCode::NOT_FOUND {
        Ok(())
    } else {
        Err(format!(
            "Compute {}: could not delete mirror project {project_id}: {}",
            client.compute_id,
            value["message"].as_str().unwrap_or("request failed")
        ))
    }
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
        self.ensure_project_named(state, project_id, None).await.map(|_| ())
    }

    /// Checks that the mirror project still exists and opens it without
    /// recreating it. Compensation paths must not recreate a mirror project
    /// that was deleted concurrently, only to orphan it when the restoring
    /// request fails.
    pub(crate) async fn require_project(&self, project_id: &str) -> Result<(), ApiError> {
        let (status, value) = self
            .request(
                reqwest::Method::GET,
                &format!("/v3/projects/{project_id}"),
                None,
            )
            .await?;
        if !status.is_success() {
            let detail = value["message"]
                .as_str()
                .or_else(|| value["detail"].as_str())
                .unwrap_or("request failed");
            return Err(ApiError::new(
                if status.is_client_error() {
                    status
                } else {
                    StatusCode::BAD_GATEWAY
                },
                format!("Compute {}: {detail}", self.compute_id),
            ));
        }
        self.call(
            reqwest::Method::POST,
            &format!("/v3/projects/{project_id}/open"),
            Some(&json!({})),
        )
        .await?;
        Ok(())
    }

    /// Makes sure the mirror project exists and is open, reporting whether this
    /// call created the remote project.
    pub(crate) async fn ensure_project_named(
        &self,
        state: &AppState,
        project_id: &str,
        fallback_name: Option<&str>,
    ) -> Result<bool, ApiError> {
        let (status, _) = self
            .request(reqwest::Method::GET, &format!("/v3/projects/{project_id}"), None)
            .await?;
        let mut created = false;
        if status == StatusCode::NOT_FOUND {
            let name: String = sqlx::query_scalar("SELECT name FROM projects WHERE project_id = ?")
                .bind(project_id)
                .fetch_optional(state.store.pool())
                .await?
                .or_else(|| fallback_name.map(str::to_owned))
                .unwrap_or_else(|| project_id.to_owned());
            self.call(
                reqwest::Method::POST,
                "/v3/projects",
                Some(&json!({"project_id": project_id, "name": format!("{name} ({project_id})")})),
            )
            .await?;
            created = true;
        }
        if let Err(error) = self
            .call(reqwest::Method::POST, &format!("/v3/projects/{project_id}/open"), Some(&json!({})))
            .await
        {
            if created
                && let Err(cleanup) = delete_remote_project(self, project_id).await
            {
                return Err(with_rollback_failure(
                    error,
                    Err(cleanup),
                    &format!("could not remove newly created remote mirror project {project_id}"),
                ));
            }
            return Err(error);
        }
        Ok(created)
    }

    /// Probes the remote instance and returns its version and local compute details.
    pub(crate) async fn probe(&self) -> Result<Value, ApiError> {
        let version = self.call(reqwest::Method::GET, "/v3/version", None).await?;
        Ok(version)
    }
}

/// Creates a node mirror on the remote compute without touching controller
/// storage, returning the remote-confirmed node with controller-side identity.
pub(crate) async fn create_remote_node_mirror(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    node: Value,
    project_name_hint: Option<&str>,
) -> Result<(Value, String, bool), ApiError> {
    let mut body = node;
    if !body.is_object() {
        return Err(ApiError::bad_request("node body must be an object"));
    }
    let requested_node_id = body
        .get("node_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let client = RemoteClient::for_compute(state, compute_id).await?;
    let created_project = client
        .ensure_project_named(state, project_id, project_name_hint)
        .await?;
    body["compute_id"] = json!("local");
    if let Some(object) = body.as_object_mut() {
        object.remove("project_id");
    }
    let mut created = match client
        .call(reqwest::Method::POST, &format!("/v3/projects/{project_id}/nodes"), Some(&body))
        .await
    {
        Ok(created) => created,
        Err(error) => {
            if created_project {
                match delete_remote_project(&client, project_id).await {
                    Ok(()) => {}
                    Err(detail) => {
                        tracing::warn!(error = %detail, %compute_id, %project_id, "could not remove newly created remote mirror project after node creation failed");
                        return Err(with_rollback_failure(
                            error,
                            Err(detail),
                            "remote mirror project cleanup",
                        ));
                    }
                }
            }
            return Err(error);
        }
    };
    let returned_node_id = created
        .as_object()
        .and_then(|object| object.get("node_id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let Some(returned_node_id) = returned_node_id else {
        let error = remote_error("Remote compute did not return a node object");
        if created_project {
            return Err(with_rollback_failure(
                error,
                delete_remote_project(&client, project_id).await,
                "remote mirror project cleanup",
            ));
        }
        return Err(error);
    };
    if let Some(requested_node_id) = requested_node_id.as_deref()
        && returned_node_id != requested_node_id
    {
        let error = remote_error(format!(
            "Remote compute created node {returned_node_id} instead of requested node_id {requested_node_id}"
        ));
        let node_cleanup =
            delete_remote_node_for_client(&client, project_id, &returned_node_id).await;
        let cleanup = if created_project {
            // Removing the mirror project created by this call also removes the
            // mismatched node, so a successful project delete resolves a failed
            // node delete.
            match delete_remote_project(&client, project_id).await {
                Ok(()) => Ok(()),
                Err(project_error) => match node_cleanup {
                    Ok(()) => Err(project_error),
                    Err(node_error) => Err(format!("{node_error}; {project_error}")),
                },
            }
        } else {
            node_cleanup
        };
        return Err(with_rollback_failure(
            error,
            cleanup,
            "remote node mirror cleanup",
        ));
    }
    created["compute_id"] = json!(compute_id);
    created["project_id"] = json!(project_id);
    created["console_host"] = json!(client.host);
    Ok((created, client.host, created_project))
}

/// Creates the node on the remote compute and returns the controller-side node record.
pub(crate) async fn create_remote_node(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    mut node: Value,
) -> Result<Response, ApiError> {
    // Remote creation must not bypass Cloud/NAT grant authorization or
    // normalization, but host-interface validation belongs to the remote host:
    // the remote create route validates interface existence and protection
    // against its own host policy. Applying the controller host's interfaces or
    // routes here would reject valid remote-only interfaces and check the wrong
    // machine's protected set.
    if matches!(node["node_type"].as_str(), Some("cloud" | "nat")) {
        super::node_templates::ensure_may_set_host_interfaces(
            node.get("allow_host_interfaces"),
            None,
        )?;
        let candidate = BuiltinRuntime::normalize_remote_node(node.clone())
            .map_err(ApiError::bad_request)?;
        super::node_templates::ensure_may_set_host_interfaces(
            candidate.get("allow_host_interfaces"),
            None,
        )?;
        // The remote compute sees its own node as local. Host-dependent
        // defaults were left unresolved by normalize_remote_node so that the
        // remote create route fills them from its own host, not the controller.
        node = candidate;
    }
    ensure_project_exists_pool(state.store.pool(), project_id).await?;
    // Hold the per-project+compute mirror lock through the local insert (and
    // any rollback) so cleanup of a project created by this request cannot
    // delete a sibling node created concurrently.
    let _mirror_project_lock = state
        .lock_mirror_project_operations(project_id, compute_id)
        .await;
    let (created, _, created_project) =
        create_remote_node_mirror(state, project_id, compute_id, node, None).await?;
    let node_id = created["node_id"]
        .as_str()
        .ok_or_else(|| remote_error("Remote compute did not return a node_id"))?
        .to_owned();
    let name = created["name"].as_str().map(str::to_owned);
    let inserted = async {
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
        Ok::<_, ApiError>(event)
    }
    .await;
    let event = match inserted {
        Ok(event) => event,
        Err(error) => {
            let rollback =
                rollback_remote_mirror(state, project_id, compute_id, &node_id, created_project)
                    .await;
            return Err(with_rollback_failure(
                error,
                rollback,
                "remote node mirror rollback",
            ));
        }
    };
    state.store.publish(event);
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// Forwards a node update to the remote compute and returns the confirmed node
/// with controller-side identity restored.
pub(crate) async fn update_remote_node_mirror(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    node_id: &str,
    patch: &Value,
    config_endpoint: bool,
) -> Result<Value, ApiError> {
    let client = RemoteClient::for_compute(state, compute_id).await?;
    client.ensure_project(state, project_id).await?;
    let path = if config_endpoint {
        format!("/v3/projects/{project_id}/nodes/{node_id}/config")
    } else {
        format!("/v3/projects/{project_id}/nodes/{node_id}")
    };
    let mut confirmed = client
        .call(reqwest::Method::PUT, &path, Some(patch))
        .await?;
    // A 2xx response means the PUT/config mutation may already have been
    // applied on the remote compute. Mark validation failures as
    // remote-applied so callers compensate the attempted change instead of
    // discarding the response with a bare gateway error.
    if !confirmed.is_object() {
        let mut error = remote_error("Remote compute did not return a node object");
        error.remote_applied = true;
        return Err(error);
    }
    match confirmed.get("node_id").and_then(Value::as_str) {
        Some(returned_id) if returned_id == node_id => {}
        Some(returned_id) => {
            let mut error = remote_error(format!(
                "Remote compute returned node {returned_id} for update of {node_id}"
            ));
            error.remote_applied = true;
            return Err(error);
        }
        None => {
            let mut error =
                remote_error("Remote compute confirmation omitted node_id");
            error.remote_applied = true;
            return Err(error);
        }
    }
    confirmed["node_id"] = json!(node_id);
    confirmed["project_id"] = json!(project_id);
    confirmed["compute_id"] = json!(compute_id);
    confirmed["console_host"] = json!(client.host);
    Ok(confirmed)
}

/// Persists a remote-confirmed node update over the stored controller row.
/// The stored row must still match `expected`; a concurrent local writer (for
/// example a snapshot restore or lifecycle action) makes this confirmation
/// stale, so it is rejected instead of overwriting newer controller state.
pub(crate) async fn persist_remote_node_confirmation(
    state: &AppState,
    project_id: &str,
    node_id: &str,
    expected: &Value,
    confirmed: Value,
) -> Result<Value, ApiError> {
    let confirmed_object = confirmed
        .as_object()
        .ok_or_else(|| remote_error("Remote compute did not return a node object"))?;
    let _project_lock = state.lock_project_operations(project_id).await;
    let mut tx = state.store.begin_write().await?;
    let row = sqlx::query(
        "SELECT object_json FROM topology_objects
         WHERE project_id = ? AND kind = 'node' AND object_id = ?",
    )
    .bind(project_id)
    .bind(node_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else {
        return Err(ApiError::remote_applied_conflict(format!(
            "Node {node_id} was removed while the remote update was in flight; the remote update was applied but not stored"
        )));
    };
    let mut node = decode_json(row.get::<String, _>("object_json"))?;
    if &node != expected {
        return Err(ApiError::remote_applied_conflict(
            "Node changed while the remote update was in flight; the remote update was applied but the stale confirmation was not stored",
        ));
    }
    {
        let object = as_object_mut(&mut node, "stored node is invalid")?;
        for (key, value) in confirmed_object {
            object.insert(key.clone(), value.clone());
        }
        object.insert("node_id".into(), json!(node_id));
        object.insert("project_id".into(), json!(project_id));
        object.remove("runtime_missing");
    }
    let name = required_string(
        node.as_object()
            .ok_or_else(|| ApiError::bad_request("stored node is invalid"))?,
        "name",
    )?
    .to_owned();
    state
        .validate_host_interfaces(&node)
        .map_err(ApiError::bad_request)?;
    sqlx::query(
        "UPDATE topology_objects SET name = ?, object_json = ?
         WHERE project_id = ? AND kind = 'node' AND object_id = ?",
    )
    .bind(name)
    .bind(serde_json::to_string(&node).map_err(internal_json_error)?)
    .bind(project_id)
    .bind(node_id)
    .execute(&mut *tx)
    .await?;
    let event = Store::append_event(&mut tx, project_id, "node.updated", &node).await?;
    tx.commit().await?;
    state.store.publish(event);
    Ok(node)
}

/// Restores the previous values of an update already applied on a remote
/// compute, when the controller could not accept or persist the confirmation.
pub(crate) async fn compensate_remote_node_update(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    node_id: &str,
    config_endpoint: bool,
    attempted_patch: &Value,
    confirmed: Option<&Value>,
    previous_node: &Value,
) -> Result<(), String> {
    let mut keys: std::collections::BTreeSet<String> = attempted_patch
        .as_object()
        .map(|patch| patch.keys().cloned().collect())
        .unwrap_or_default();
    if let Some(confirmed) = confirmed.and_then(Value::as_object) {
        for (key, value) in confirmed {
            if previous_node.get(key) != Some(value) {
                keys.insert(key.clone());
            }
        }
    }
    let mut body = Map::new();
    for key in keys {
        // Derived, runtime and identity fields are not writable through the
        // remote node/config routes; include them only as a side effect of the
        // previous mapping and let the remote recompute them.
        if matches!(
            key.as_str(),
            "node_id"
                | "project_id"
                | "compute_id"
                | "console_host"
                | "runtime_missing"
                | "status"
                | "console"
                | "console_type"
                | "aux"
                | "console_port"
                | "aux_port"
                | "ports_count"
                | "nat_interface"
        ) || key.starts_with("runtime_")
        {
            continue;
        }
        if let Some(value) = previous_node.get(&key) {
            body.insert(key, value.clone());
        } else if matches!(key.as_str(), "ports_mapping" | "allow_host_interfaces") {
            body.insert(key, json!([]));
        }
    }
    if body.is_empty() {
        return Ok(());
    }
    let client = RemoteClient::for_compute(state, compute_id)
        .await
        .map_err(|error| error.message)?;
    client
        .require_project(project_id)
        .await
        .map_err(|error| error.message)?;
    let path = if config_endpoint {
        format!("/v3/projects/{project_id}/nodes/{node_id}/config")
    } else {
        format!("/v3/projects/{project_id}/nodes/{node_id}")
    };
    let confirmed = client
        .call(reqwest::Method::PUT, &path, Some(&Value::Object(body)))
        .await
        .map_err(|error| {
            format!(
                "Compute {compute_id}: could not restore node {node_id} after a failed controller update: {}",
                error.message
            )
        })?;
    if !confirmed.is_object()
        || confirmed.get("node_id").and_then(Value::as_str) != Some(node_id)
    {
        return Err(format!(
            "Compute {compute_id}: node {node_id} restoration was not confirmed by the remote compute"
        ));
    }
    Ok(())
}

/// Best-effort removal of a mirror node created during a failed duplication
/// or a failed local insert.
pub(crate) async fn rollback_remote_node(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    node_id: &str,
) -> Result<(), String> {
    let result = async {
        let client = RemoteClient::for_compute(state, compute_id).await?;
        let (status, value) = client
            .request(
                reqwest::Method::DELETE,
                &format!("/v3/projects/{project_id}/nodes/{node_id}"),
                None,
            )
            .await?;
        if status.is_success() || status == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(remote_error(format!(
                "Compute {compute_id}: could not roll back node {node_id}: {}",
                value["message"].as_str().unwrap_or("request failed")
            )))
        }
    }
    .await;
    result.map_err(|error| {
        tracing::warn!(error = %error.message, %compute_id, %project_id, %node_id, "could not roll back remote node mirror");
        error.message
    })
}

/// Removes a newly created mirror node and, when this call created it, the
/// mirror project as well. Reports every cleanup failure.
pub(crate) async fn rollback_remote_mirror(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    node_id: &str,
    created_project: bool,
) -> Result<(), String> {
    let node_failure = rollback_remote_node(state, project_id, compute_id, node_id)
        .await
        .err();
    if created_project {
        match rollback_remote_projects(state, project_id, &[compute_id.to_owned()]).await {
            // Deleting the project created by this call also removes the node.
            Ok(()) => return Ok(()),
            Err(project_failure) => {
                return Err(match node_failure {
                    Some(node_failure) => format!("{node_failure}; {project_failure}"),
                    None => project_failure,
                });
            }
        }
    }
    match node_failure {
        Some(failure) => Err(failure),
        None => Ok(()),
    }
}

/// Best-effort removal of mirror projects created during a failed duplication.
/// Reports every compute that could not be cleaned up so callers can include
/// the orphaned mirror state in the returned error.
pub(crate) async fn rollback_remote_projects(
    state: &AppState,
    project_id: &str,
    compute_ids: &[String],
) -> Result<(), String> {
    let mut computes = compute_ids.to_vec();
    computes.sort();
    computes.dedup();
    let mut failures = Vec::new();
    for compute_id in computes {
        let result = async {
            let client = RemoteClient::for_compute(state, &compute_id).await?;
            delete_remote_project(&client, project_id)
                .await
                .map_err(|detail| remote_error(detail))
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(error = %error.message, %compute_id, %project_id, "could not roll back remote mirror project");
            failures.push(error.message);
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

/// Mirrors a cross-compute-safe link on the remote compute hosting both endpoints.
pub(crate) async fn create_remote_link_mirror(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    link_id: &str,
    nodes: &[Value],
    project_name_hint: Option<&str>,
) -> Result<(), ApiError> {
    let client = RemoteClient::for_compute(state, compute_id).await?;
    client
        .ensure_project_named(state, project_id, project_name_hint)
        .await?;
    let body = json!({
        "link_id": link_id,
        "nodes": nodes.iter().map(|endpoint| json!({
            "node_id": endpoint["node_id"],
            "adapter_number": endpoint["adapter_number"],
            "port_number": endpoint["port_number"],
        })).collect::<Vec<_>>(),
    });
    let (status, value) = client
        .request(
            reqwest::Method::POST,
            &format!("/v3/projects/{project_id}/links"),
            Some(&body),
        )
        .await?;
    if status.is_success() {
        Ok(())
    } else {
        Err(ApiError::new(
            if status.is_client_error() { status } else { StatusCode::BAD_GATEWAY },
            format!(
                "Compute {compute_id}: {}",
                value["message"].as_str().unwrap_or("could not mirror link")
            ),
        ))
    }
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
