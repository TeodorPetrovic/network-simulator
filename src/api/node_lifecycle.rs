use super::*;

#[derive(Default, Deserialize)]
pub(super) struct LifecycleQuery {
    wait: Option<bool>,
    timeout: Option<u64>,
}

async fn lifecycle_with_wait(
    state: AppState,
    project_id: Uuid,
    node_id: Uuid,
    action: NodeAction,
    options: LifecycleQuery,
) -> Result<Json<Value>, ApiError> {
    let response = change_node_runtime_state(state.clone(), project_id, node_id, action).await?.0;
    if !options.wait.unwrap_or(false) { return Ok(Json(response)); }
    let seconds = options.timeout.unwrap_or(240);
    if !(1..=3600).contains(&seconds) {
        return Err(ApiError::bad_request("timeout must be between 1 and 3600 seconds"));
    }
    let target = match action {
        NodeAction::Start | NodeAction::Reload => "started",
        NodeAction::Stop => "stopped",
        NodeAction::Suspend => "suspended",
    };
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let nodes = refresh_node_statuses(&state, &project_id.to_string(), vec![response.clone()]).await;
        let node = nodes.into_iter().next().expect("node provided for status wait");
        if node.get("status").and_then(Value::as_str) == Some(target) { return Ok(Json(node)); }
        if Instant::now() >= deadline {
            return Err(ApiError::new(StatusCode::REQUEST_TIMEOUT, format!("Timeout waiting for node status '{target}'")));
        }
        sleep(Duration::from_millis(100)).await;
    }
}

pub(super) async fn delete_node(
    State(state): State<AppState>,
    Path((project_id, node_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    delete_node_and_connected_links(state, project_id.to_string(), node_id.to_string()).await
}

pub(super) async fn start_node(
    State(state): State<AppState>,
    Path((project_id, node_id)): Path<(Uuid, Uuid)>,
    Query(options): Query<LifecycleQuery>,
) -> Result<Json<Value>, ApiError> {
    lifecycle_with_wait(state, project_id, node_id, NodeAction::Start, options).await
}

pub(super) async fn stop_node(
    State(state): State<AppState>,
    Path((project_id, node_id)): Path<(Uuid, Uuid)>,
    Query(options): Query<LifecycleQuery>,
) -> Result<Json<Value>, ApiError> {
    lifecycle_with_wait(state, project_id, node_id, NodeAction::Stop, options).await
}

pub(super) async fn suspend_node(
    State(state): State<AppState>,
    Path((project_id, node_id)): Path<(Uuid, Uuid)>,
    Query(options): Query<LifecycleQuery>,
) -> Result<Json<Value>, ApiError> {
    let node = get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?
    .0;
    if node.get("node_type").and_then(Value::as_str) == Some("vpcs") {
        return Err(ApiError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "VPCS nodes do not support suspend",
        ));
    }
    lifecycle_with_wait(state, project_id, node_id, NodeAction::Suspend, options).await
}

pub(super) async fn reload_node(
    State(state): State<AppState>,
    Path((project_id, node_id)): Path<(Uuid, Uuid)>,
    Query(options): Query<LifecycleQuery>,
) -> Result<Json<Value>, ApiError> {
    lifecycle_with_wait(state, project_id, node_id, NodeAction::Reload, options).await
}

pub(super) async fn change_node_runtime_state(
    state: AppState,
    project_id: Uuid,
    node_id: Uuid,
    action: NodeAction,
) -> Result<Json<Value>, ApiError> {
    let project_id = project_id.to_string();
    let node_id = node_id.to_string();
    // Same-node writers use one lock order: node lock first, then the project
    // lock only around controller storage. Remote HTTP lifecycle calls must not
    // hold the project-wide lock.
    let _node_lock = state.lock_node_operations(&project_id, &node_id).await;
    let probe = get_topology_object(state.store.pool(), &project_id, "node", &node_id)
        .await?
        .0;
    let is_remote = super::remote_compute::is_remote(&probe).is_some();
    if is_remote {
        // Read the expected row once and run the remote HTTP call without the
        // project-wide lock. If a project-locked writer changes the row while
        // the remote action runs, reconcile the remote runtime fields onto the
        // current row instead of discarding the already-applied action.
        let expected = probe;
        let mut node = expected.clone();
        let status = apply_node_lifecycle(&state, &project_id, &mut node, action).await?;
        node["status"] = json!(status);
        let _project_lock = state.lock_project_operations(&project_id).await;
        return persist_lifecycle_result(
            &state,
            &project_id,
            &node_id,
            &expected,
            node,
            true,
        )
        .await;
    }
    let _project_lock = state.lock_project_operations(&project_id).await;
    let expected = get_topology_object(state.store.pool(), &project_id, "node", &node_id)
        .await?
        .0;
    let mut node = expected.clone();
    let status = apply_node_lifecycle(&state, &project_id, &mut node, action).await?;
    node["status"] = json!(status);
    persist_lifecycle_result(
        &state,
        &project_id,
        &node_id,
        &expected,
        node,
        false,
    )
    .await
}

async fn persist_lifecycle_result(
    state: &AppState,
    project_id: &str,
    node_id: &str,
    expected: &Value,
    node: Value,
    reconcile_remote_stale: bool,
) -> Result<Json<Value>, ApiError> {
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
        if reconcile_remote_stale {
            return Err(ApiError::remote_applied_conflict(format!(
                "Node {node_id} was removed while the remote lifecycle action was running; the remote action was applied"
            )));
        }
        return Err(ApiError::not_found(format!("Node {node_id} does not exist")));
    };
    let stored = decode_json(row.get::<String, _>("object_json"))?;
    let stored_status = stored
        .get("status")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let node = if &stored != expected {
        if !reconcile_remote_stale {
            return Err(ApiError::conflict(
                "Node changed while the lifecycle action was running",
            ));
        }
        // The remote lifecycle action already ran. Keep the concurrent local
        // changes but reconcile the remote-controlled runtime fields so the
        // controller row matches the remote compute.
        let mut reconciled = stored;
        let object = reconciled.as_object_mut().ok_or_else(|| {
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Stored node is invalid")
        })?;
        for key in ["status", "console", "aux", "console_type", "console_host"] {
            if let Some(value) = node.get(key) {
                object.insert(key.to_owned(), value.clone());
            }
        }
        reconciled
    } else {
        node
    };
    let status = node["status"].as_str().unwrap_or_default();
    sqlx::query(
        "UPDATE topology_objects SET object_json = ?
         WHERE project_id = ? AND kind = 'node' AND object_id = ?",
    )
    .bind(serde_json::to_string(&node).map_err(internal_json_error)?)
    .bind(project_id)
    .bind(node_id)
    .execute(&mut *tx)
    .await?;
    let event = if node_status_changed(stored_status.as_deref(), status) {
        Some(Store::append_event(&mut tx, project_id, "node.updated", &node).await?)
    } else {
        None
    };
    tx.commit().await?;
    if let Some(event) = event {
        state.store.publish(event);
    }
    Ok(Json(node))
}

fn node_status_changed(previous: Option<&str>, next: &str) -> bool {
    previous != Some(next)
}

#[cfg(test)]
mod tests {
    #[test]
    fn duplicate_node_status_updates_do_not_emit_events() {
        assert!(!super::node_status_changed(Some("started"), "started"));
        assert!(super::node_status_changed(Some("stopped"), "started"));
        assert!(super::node_status_changed(None, "started"));
    }
}
