use super::*;

pub(super) async fn get_node(
    State(state): State<AppState>,
    Path((project_id, node_id)): Path<(Uuid, Uuid)>,
) -> Result<Response, ApiError> {
    let project_id = project_id.to_string();
    let node = get_topology_object(
        state.store.pool(),
        &project_id,
        "node",
        &node_id.to_string(),
    )
    .await?
    .0;
    let mut nodes = refresh_node_statuses(&state, &project_id, vec![node]).await;
    Ok(etag_response(
        nodes.pop().expect("the requested node was provided"),
    ))
}

/// Runtime settings accepted by PUT /nodes/{id} for GNS3 compatibility.
const RUNTIME_PATCH_KEYS: &[&str] = &[
    "adapters", "custom_adapters", "ports_mapping", "memory", "cpus", "start_command", "image",
    "environment", "extra_hosts", "extra_volumes", "extra_configs", "startup_config_content",
    "adapter_type", "hda_disk_image", "ram", "nvram", "ethernet_adapters", "serial_adapters",
    "startup_script", "disk0", "disk1", "slot0", "slot1", "slot2", "slot3", "slot4", "slot5", "slot6", "slot7",
    "wic0", "wic1", "wic2", "wic3",
];

/// Apply a node patch the same way `update_topology_object` will, ignoring
/// read-only and identity fields, so validation sees the candidate row.
fn apply_node_patch(
    current: &Value,
    patch_object: &Map<String, Value>,
) -> Result<Value, ApiError> {
    let mut merged = current.clone();
    if let Some(object) = merged.as_object_mut() {
        for (key, value) in patch_object {
            if key != "node_id"
                && key != "project_id"
                && !super::topology::NODE_READ_ONLY_FIELDS.contains(&key.as_str())
            {
                object.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(merged)
}

/// Validate the node that would result from a generic PUT before any part of the
/// patch is persisted, including when runtime keys take the configuration route.
fn validate_merged_host_policy(
    state: &AppState,
    current: &Value,
    patch: &Value,
) -> Result<(), ApiError> {
    let Some(patch_object) = patch.as_object() else {
        return Ok(());
    };
    let merged = apply_node_patch(current, patch_object)?;
    state
        .validate_host_interfaces(&merged)
        .map_err(ApiError::bad_request)
}

/// Validate every ordinary field `update_topology_object` will check before
/// touching runtime state, links, or live virtual machines.
fn validate_ordinary_node_patch(current: &Value, patch: &Value) -> Result<(), ApiError> {
    let patch_object = patch
        .as_object()
        .ok_or_else(|| ApiError::bad_request("topology update body must be an object"))?;
    let merged = apply_node_patch(current, patch_object)?;
    let object = merged
        .as_object()
        .ok_or_else(|| ApiError::bad_request("stored node is invalid"))?;
    required_string(object, "name")?;
    required_string(object, "node_type")?;
    Ok(())
}

/// Extract one raw `/config` field, including the legacy `properties` wrapper,
/// before normalization can reject or rewrite it.
fn requested_configuration_field<'a>(patch: &'a Value, key: &str) -> Option<&'a Value> {
    let object = patch.as_object()?;
    object.get(key).or_else(|| {
        object
            .get("properties")
            .and_then(Value::as_object)
            .and_then(|properties| properties.get(key))
    })
}

fn requested_configuration_allowlist(patch: &Value) -> Option<&Value> {
    requested_configuration_field(patch, "allow_host_interfaces")
}

fn remote_builtin_compute(node: &Value) -> Option<&str> {
    let node_type = node["node_type"].as_str()?;
    if !BuiltinRuntime::is_type(node_type) {
        return None;
    }
    super::remote_compute::is_remote(node)
}

fn stored_idlepc<'a>(node: &'a Value) -> &'a str {
    node["idlepc"].as_str().map(str::trim).unwrap_or("")
}

/// Normalize a requested Dynamips Idle-PC to the live value to apply. An empty
/// or null request for an already-empty stored value is a no-op, while a real
/// clear sends `0x0` to the hypervisor.
fn requested_idlepc_apply(value: &Value, stored: &str) -> Result<Option<String>, ApiError> {
    let normalized = match value {
        Value::Null => "",
        Value::String(text) if text.is_empty() => "",
        Value::String(text) => {
            crate::dynamips::validate_idle_pc_value(text).map_err(runtime_api_error)?;
            text.as_str()
        }
        _ => {
            return Err(ApiError::bad_request(
                "idlepc must be a hexadecimal pointer or empty to clear",
            ));
        }
    };
    if normalized == stored {
        return Ok(None);
    }
    Ok(Some(if normalized.is_empty() {
        "0x0".to_owned()
    } else {
        normalized.to_owned()
    }))
}

/// Handles a 2xx remote update whose confirmation body was malformed or named
/// another node. The remote mutation may already be applied, so restore the
/// previous node values instead of returning a bare gateway error with
/// diverged state. Compensation is only attempted against the controller row
/// the request started from; if that row changed meanwhile (for example a
/// snapshot restore), return an explicit applied-but-unreconciled conflict
/// instead of pushing stale pre-request values over the remote node.
async fn handle_unconfirmed_remote_update(
    state: &AppState,
    project_id: &str,
    compute_id: &str,
    node_id: &str,
    config_endpoint: bool,
    patch: &Value,
    previous: &Value,
    mut error: ApiError,
    context: &str,
) -> ApiError {
    if !error.remote_applied {
        return error;
    }
    let current = async {
        let _project_lock = state.lock_project_operations(project_id).await;
        let row = sqlx::query(
            "SELECT object_json FROM topology_objects
             WHERE project_id = ? AND kind = 'node' AND object_id = ?",
        )
        .bind(project_id)
        .bind(node_id)
        .fetch_optional(state.store.pool())
        .await?;
        let Some(row) = row else {
            return Ok::<_, ApiError>(None);
        };
        decode_json(row.get::<String, _>("object_json")).map(Some)
    }
    .await;
    let current = match current {
        Ok(Some(current)) => current,
        Ok(None) => {
            return ApiError::remote_applied_conflict(format!(
                "Remote update was applied but the controller node was removed while the request was in flight, so the remote change could not be restored; {context} failed: {}",
                error.message
            ));
        }
        Err(read_error) => {
            return ApiError::remote_applied_conflict(format!(
                "Remote update was applied but the current controller node could not be verified for compensation ({}), so the remote change was left unreconciled; {context} failed: {}",
                read_error.message, error.message
            ));
        }
    };
    if &current != previous {
        return ApiError::remote_applied_conflict(format!(
            "Remote update was applied but the controller node changed while the request was in flight, so the stale update was not compensated; {context} failed: {}",
            error.message
        ));
    }
    let rollback = super::remote_compute::compensate_remote_node_update(
        state,
        project_id,
        compute_id,
        node_id,
        config_endpoint,
        patch,
        None,
        previous,
    )
    .await;
    match rollback {
        Ok(()) => {
            error.message = format!(
                "Remote update was applied before its confirmation failed and has been restored: {}",
                error.message
            );
            error
        }
        Err(detail) => ApiError::remote_applied_conflict(format!(
            "Remote update was applied but could not be restored: {}; {context} failed: {detail}",
            error.message
        )),
    }
}

/// Forwards a generic PUT for a remote builtin node to its compute and stores
/// the remote-confirmed result without running controller-local link rewiring.
async fn update_remote_builtin_node(
    state: AppState,
    project_id: String,
    node_id: String,
    stored_node: Value,
    current: Value,
    headers: axum::http::HeaderMap,
    mut patch: Value,
) -> Result<Response, ApiError> {
    check_if_match(&headers, &current)?;
    if !patch.is_object() {
        return Err(ApiError::bad_request(
            "topology update body must be an object",
        ));
    }
    super::node_templates::ensure_may_set_host_interfaces(
        patch.get("allow_host_interfaces"),
        current.get("allow_host_interfaces"),
    )?;
    if let Some(object) = patch.as_object_mut()
        && let Some(value) = object.get("allow_host_interfaces").cloned()
    {
        let canonical = BuiltinRuntime::canonical_host_interface_allowlist(Some(&value))
            .map_err(ApiError::bad_request)?;
        object.insert("allow_host_interfaces".into(), json!(canonical));
    }
    validate_merged_host_policy(&state, &current, &patch)?;
    validate_ordinary_node_patch(&current, &patch)?;
    let compute_id = super::remote_compute::is_remote(&current)
        .ok_or_else(|| ApiError::conflict("Node is not hosted on a remote compute"))?
        .to_owned();
    let confirmed = match super::remote_compute::update_remote_node_mirror(
        &state,
        &project_id,
        &compute_id,
        &node_id,
        &patch,
        false,
    )
    .await
    {
        Ok(confirmed) => confirmed,
        Err(error) => {
            return Err(handle_unconfirmed_remote_update(
                &state,
                &project_id,
                &compute_id,
                &node_id,
                false,
                &patch,
                &stored_node,
                error,
                "remote update compensation",
            )
            .await);
        }
    };
    let confirmed_snapshot = confirmed.clone();
    let post_update = async {
        if matches!(current["node_type"].as_str(), Some("cloud" | "nat")) {
            super::node_templates::ensure_may_set_host_interfaces(
                confirmed.get("allow_host_interfaces"),
                current.get("allow_host_interfaces"),
            )?;
        }
        super::remote_compute::persist_remote_node_confirmation(
            &state,
            &project_id,
            &node_id,
            &stored_node,
            confirmed,
        )
        .await
    }
    .await;
    match post_update {
        Ok(persisted) => Ok(etag_response(persisted)),
        Err(error) => {
            if error.remote_applied {
                return Err(error);
            }
            let rollback = super::remote_compute::compensate_remote_node_update(
                &state,
                &project_id,
                &compute_id,
                &node_id,
                false,
                &patch,
                Some(&confirmed_snapshot),
                &current,
            )
            .await;
            Err(super::remote_compute::with_rollback_failure(
                error,
                rollback,
                "remote update compensation",
            ))
        }
    }
}

/// Forwards a builtin `/config` update for a remote node to its compute and
/// persists the remote-confirmed node instead of rewriting only the controller
/// row or rewiring controller-local links for a remote link.
async fn update_remote_builtin_configuration(
    state: AppState,
    project_id: String,
    node_id: String,
    node: Value,
    patch: Value,
) -> Result<Json<Value>, ApiError> {
    let node_type = node["node_type"].as_str().unwrap_or_default().to_owned();
    if matches!(node_type.as_str(), "cloud" | "nat") {
        super::node_templates::ensure_may_set_host_interfaces(
            requested_configuration_allowlist(&patch),
            node.get("allow_host_interfaces"),
        )?;
    }
    let requested_empty_mapping = requested_configuration_field(&patch, "ports_mapping")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty);
    let patch = BuiltinRuntime::normalize_remote_configuration_patch(&node, patch)
        .map_err(ApiError::bad_request)?;
    let mut updated = node.clone();
    for (key, value) in patch.as_object().expect("normalized patch is an object") {
        updated[key] = value.clone();
    }
    updated = BuiltinRuntime::normalize_remote_node(updated).map_err(ApiError::bad_request)?;
    super::node_templates::ensure_may_set_host_interfaces(
        updated.get("allow_host_interfaces"),
        node.get("allow_host_interfaces"),
    )?;
    state
        .validate_host_interfaces(&updated)
        .map_err(ApiError::bad_request)?;
    if !requested_empty_mapping {
        validate_builtin_configuration_links(
            state.store.pool(),
            &project_id,
            &node_id,
            &node,
            &updated,
        )
        .await?;
    }
    let mut forward_patch = patch.as_object().expect("normalized patch is an object").clone();
    forward_patch.remove("ports_count");
    forward_patch.remove("nat_interface");
    if requested_empty_mapping {
        // Let the remote compute resolve its own default instead of echoing a
        // stale controller-side interface for an intentional empty mapping.
        forward_patch.insert("ports_mapping".into(), json!([]));
    }
    let forwarded_patch = Value::Object(forward_patch);
    let compute_id = super::remote_compute::is_remote(&node)
        .ok_or_else(|| ApiError::conflict("Node is not hosted on a remote compute"))?
        .to_owned();
    let confirmed = match super::remote_compute::update_remote_node_mirror(
        &state,
        &project_id,
        &compute_id,
        &node_id,
        &forwarded_patch,
        true,
    )
    .await
    {
        Ok(confirmed) => confirmed,
        Err(error) => {
            return Err(handle_unconfirmed_remote_update(
                &state,
                &project_id,
                &compute_id,
                &node_id,
                true,
                &forwarded_patch,
                &node,
                error,
                "remote configuration compensation",
            )
            .await);
        }
    };
    let confirmed_snapshot = confirmed.clone();
    let post_update = async {
        if matches!(node_type.as_str(), "cloud" | "nat") {
            super::node_templates::ensure_may_set_host_interfaces(
                confirmed.get("allow_host_interfaces"),
                node.get("allow_host_interfaces"),
            )?;
        }
        // Validate the mapping the remote actually confirmed (including a
        // remote-resolved default for an intentional empty request) before
        // replacing the stored row.
        validate_builtin_configuration_links(
            state.store.pool(),
            &project_id,
            &node_id,
            &node,
            &confirmed,
        )
        .await?;
        let persisted = super::remote_compute::persist_remote_node_confirmation(
            &state,
            &project_id,
            &node_id,
            &node,
            confirmed,
        )
        .await?;
        if node_type == "ethernet_switch" {
            state.builtin.update_switch_configuration(&persisted).await;
        }
        Ok::<_, ApiError>(persisted)
    }
    .await;
    match post_update {
        Ok(persisted) => Ok(Json(persisted)),
        Err(error) => {
            if error.remote_applied {
                return Err(error);
            }
            let rollback = super::remote_compute::compensate_remote_node_update(
                &state,
                &project_id,
                &compute_id,
                &node_id,
                true,
                &forwarded_patch,
                Some(&confirmed_snapshot),
                &node,
            )
            .await;
            Err(super::remote_compute::with_rollback_failure(
                error,
                rollback,
                "remote configuration compensation",
            ))
        }
    }
}

pub(super) async fn update_node(
    State(state): State<AppState>,
    Path((project_id, node_id)): Path<(Uuid, Uuid)>,
    headers: axum::http::HeaderMap,
    Json(patch): Json<Value>,
) -> Result<Response, ApiError> {
    let project_id = project_id.to_string();
    let node_id = node_id.to_string();
    // Serialize updates to this node without holding the project-wide lock
    // across remote status lookups or remote update calls.
    let _node_lock = state.lock_node_operations(&project_id, &node_id).await;
    let stored_node = get_topology_object(state.store.pool(), &project_id, "node", &node_id)
        .await?
        .0;
    let is_remote = super::remote_compute::is_remote(&stored_node).is_some();
    let (stored_node, current, _project_lock) = if is_remote {
        let current = refresh_node_statuses(&state, &project_id, vec![stored_node.clone()])
            .await
            .pop()
            .expect("one requested node was supplied");
        if remote_builtin_compute(&stored_node).is_some() {
            return update_remote_builtin_node(
                state,
                project_id,
                node_id,
                stored_node,
                current,
                headers,
                patch,
            )
            .await;
        }
        let project_lock = state.lock_project_operations(&project_id).await;
        (stored_node, current, Some(project_lock))
    } else {
        // Hold the project lock across read, validation and every persistence
        // step so concurrent PUTs cannot validate against stale allowlists or
        // mappings.
        let project_lock = state.lock_project_operations(&project_id).await;
        let stored_node = get_topology_object(state.store.pool(), &project_id, "node", &node_id)
            .await?
            .0;
        let current = refresh_node_statuses(&state, &project_id, vec![stored_node.clone()])
            .await
            .pop()
            .expect("one requested node was supplied");
        (stored_node, current, Some(project_lock))
    };
    check_if_match(&headers, &current)?;
    let mut patch = patch;
    if !patch.is_object() {
        return Err(ApiError::bad_request(
            "topology update body must be an object",
        ));
    }
    // Authorize the raw request before normalization so a malformed new grant
    // still returns 403 rather than a 422 normalization error.
    super::node_templates::ensure_may_set_host_interfaces(
        patch.get("allow_host_interfaces"),
        current.get("allow_host_interfaces"),
    )?;
    if let Some(object) = patch.as_object_mut()
        && let Some(value) = object.get("allow_host_interfaces").cloned()
    {
        let canonical = BuiltinRuntime::canonical_host_interface_allowlist(Some(&value))
            .map_err(ApiError::bad_request)?;
        object.insert("allow_host_interfaces".into(), json!(canonical));
    }
    validate_merged_host_policy(&state, &current, &patch)?;
    // GNS3 lets PUT /nodes/{id} change runtime settings (adapter count, switch port
    // definitions, memory, ...). Route changed runtime keys through the validated
    // configuration path so live switches/links stay consistent; the rest stays cosmetic.
    let mut runtime = Map::new();
    if let Some(object) = patch.as_object_mut() {
        for key in RUNTIME_PATCH_KEYS {
            if let Some(value) = object.get(*key)
                && current.get(*key) != Some(value)
            {
                runtime.insert((*key).to_owned(), value.clone());
            }
            object.remove(*key);
        }
        if !runtime.is_empty()
            && matches!(current["node_type"].as_str(), Some("cloud" | "nat"))
            && let Some(value) = object.remove("allow_host_interfaces")
        {
            // Host policy is part of the same atomic update: pass the allowlist
            // through the configuration path so its validation sees the merged
            // candidate instead of revalidating the mapping against the old row.
            runtime.insert("allow_host_interfaces".into(), value);
        }
    }
    // Validate every ordinary field before any write or live runtime change.
    validate_ordinary_node_patch(&current, &patch)?;
    let has_idlepc_key = current["node_type"].as_str() == Some("dynamips")
        && patch.get("idlepc").is_some();
    let mut idlepc_apply = None;
    if has_idlepc_key
        && let Some(value) = patch.get("idlepc")
    {
        idlepc_apply = requested_idlepc_apply(value, stored_idlepc(&current))?;
        if value.is_null()
            && let Some(object) = patch.as_object_mut()
        {
            object.insert("idlepc".into(), json!(""));
        }
    }
    if current["node_type"].as_str() == Some("dynamips")
        && (!runtime.is_empty() || has_idlepc_key)
    {
        // The live hypervisor call can await for several seconds; keep the
        // node lock serialized with same-node writers, but release the
        // project lock so lock_project and unrelated project writes are not
        // blocked. Before persisting, the update reacquires the project lock
        // and verifies the row is still current, merging only concurrent
        // lock/isolation changes.
        drop(_project_lock);
        let updated = update_dynamips_node_atomically(
            &state,
            &project_id,
            &node_id,
            &stored_node,
            runtime,
            idlepc_apply,
            patch,
            false,
            true,
        )
        .await?;
        return Ok(etag_response(updated));
    }
    if !runtime.is_empty() {
        update_node_configuration_locked(
            state.clone(),
            project_id.clone(),
            node_id.clone(),
            Value::Object(runtime),
        )
        .await?;
        if patch.as_object().is_some_and(|object| object.is_empty()) {
            let refreshed = get_topology_object(
                state.store.pool(),
                &project_id,
                "node",
                &node_id,
            )
            .await?
            .0;
            return Ok(etag_response(refreshed));
        }
    }
    let updated = update_topology_object(
        state,
        project_id,
        node_id,
        "node",
        "node_id",
        patch,
    )
    .await?;
    Ok(etag_response(updated.0))
}

/// Apply a Dynamips runtime and/or Idle-PC change as one caller-visible
/// operation: validate the full candidate first, change the live Idle-PC before
/// persisting, and publish the stored row only after a single transaction
/// commits. If the commit fails after a live change, restore the previous
/// Idle-PC and report a rollback failure in the returned error.
fn dynamips_node_row_is_current(current: &Value, stored_node: &Value) -> bool {
    let (Some(current_object), Some(stored_object)) = (current.as_object(), stored_node.as_object())
    else {
        return false;
    };
    // Project lock and isolate updates may legitimately land while the slow
    // live Idle-PC call is running and are merged below. Any other difference
    // (for example a snapshot restore replacing the node or its runtime)
    // makes the candidate stale.
    let concurrent_field = |key: &str| matches!(key, "locked" | "isolated");
    for (key, value) in current_object {
        if concurrent_field(key) {
            continue;
        }
        if stored_object.get(key) != Some(value) {
            return false;
        }
    }
    for key in stored_object.keys() {
        if !concurrent_field(key) && !current_object.contains_key(key) {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
async fn update_dynamips_node_atomically(
    state: &AppState,
    project_id: &str,
    node_id: &str,
    stored_node: &Value,
    runtime: Map<String, Value>,
    idlepc_apply: Option<String>,
    patch: Value,
    force_stopped: bool,
    reacquire_project_lock: bool,
) -> Result<Value, ApiError> {
    let mut candidate = stored_node.clone();
    let runtime_changed = !runtime.is_empty();
    if runtime_changed {
        let validated = validate_node_configuration_patch("dynamips", Value::Object(runtime))?;
        let live_vm = state
            .dynamips
            .vm_from_node(stored_node)
            .map_err(runtime_api_error)?;
        if state
            .dynamips
            .status(&live_vm)
            .await
            .map_err(runtime_api_error)?
            != "stopped"
        {
            return Err(ApiError::conflict(
                "Stop this device before changing runtime settings",
            ));
        }
        let object = candidate
            .as_object_mut()
            .ok_or_else(|| ApiError::bad_request("stored node is invalid"))?;
        for (key, value) in validated
            .as_object()
            .expect("validated patch is an object")
        {
            object.insert(key.clone(), value.clone());
        }
        state
            .dynamips
            .vm_from_node(&candidate)
            .map_err(runtime_api_error)?;
    }
    let patch_object = patch
        .as_object()
        .ok_or_else(|| ApiError::bad_request("topology update body must be an object"))?;
    candidate = apply_node_patch(&candidate, patch_object)?;
    {
        let object = candidate
            .as_object_mut()
            .ok_or_else(|| ApiError::bad_request("stored node is invalid"))?;
        let name = required_string(object, "name")?.to_owned();
        required_string(object, "node_type")?;
        object.insert("name".into(), json!(name));
    }
    if let Some(idle_pc) = idlepc_apply.as_deref() {
        crate::dynamips::validate_idle_pc_value(idle_pc).map_err(runtime_api_error)?;
        // Address the live hypervisor with the stored identity: a combined
        // rename+idlepc request has not been persisted or applied to Dynamips yet.
        let vm = state
            .dynamips
            .vm_from_node(stored_node)
            .map_err(runtime_api_error)?;
        if let Err(error) = state.dynamips.set_idle_pc(&vm, idle_pc).await {
            return Err(runtime_api_error(error));
        }
    }
    let mark_stopped = runtime_changed || force_stopped;
    if mark_stopped {
        candidate
            .as_object_mut()
            .expect("candidate node is an object")
            .insert("status".into(), json!("stopped"));
    }
    let mut changed_fields = Map::new();
    {
        let stored_object = stored_node
            .as_object()
            .ok_or_else(|| ApiError::bad_request("stored node is invalid"))?;
        let candidate_object = candidate
            .as_object()
            .ok_or_else(|| ApiError::bad_request("stored node is invalid"))?;
        for (key, value) in candidate_object {
            if stored_object.get(key) != Some(value) {
                changed_fields.insert(key.clone(), value.clone());
            }
        }
        if mark_stopped {
            changed_fields.insert("status".into(), json!("stopped"));
        }
    }
    let persisted = async {
        // The caller may have released the project lock around the slow live
        // hypervisor call so lock_project and unrelated project writes remain
        // available. Reacquire it before persisting and reject the update if a
        // snapshot restore or any other writer changed the node meanwhile.
        let _project_lock = if reacquire_project_lock {
            Some(state.lock_project_operations(project_id).await)
        } else {
            None
        };
        let mut tx = state.store.begin_write().await?;
        // Re-read the row inside the transaction and merge only the fields this
        // request validated. Project lock and isolate updates may have committed
        // while the live Dynamips call was awaiting; other concurrent changes
        // make this candidate stale and must not be overwritten.
        let row = sqlx::query(
            "SELECT object_json FROM topology_objects
             WHERE project_id = ? AND kind = 'node' AND object_id = ?",
        )
        .bind(project_id)
        .bind(node_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("Node {node_id} does not exist")))?;
        let current = decode_json(row.get::<String, _>("object_json"))?;
        if !dynamips_node_row_is_current(&current, stored_node) {
            return Err(ApiError::conflict(format!(
                "Node {node_id} changed while the Dynamips update was in flight; the stale update was not saved"
            )));
        }
        let mut merged = current;
        {
            let object = merged
                .as_object_mut()
                .ok_or_else(|| ApiError::bad_request("stored node is invalid"))?;
            for (key, value) in &changed_fields {
                object.insert(key.clone(), value.clone());
            }
        }
        let name = required_string(
            merged
                .as_object()
                .ok_or_else(|| ApiError::bad_request("stored node is invalid"))?,
            "name",
        )?
        .to_owned();
        sqlx::query(
            "UPDATE topology_objects SET name = ?, object_json = ?
             WHERE project_id = ? AND kind = 'node' AND object_id = ?",
        )
        .bind(name)
        .bind(serde_json::to_string(&merged).map_err(internal_json_error)?)
        .bind(project_id)
        .bind(node_id)
        .execute(&mut *tx)
        .await?;
        let event = Store::append_event(&mut tx, project_id, "node.updated", &merged).await?;
        tx.commit().await?;
        Ok::<_, ApiError>((event, merged))
    }
    .await;
    match persisted {
        Ok((event, merged)) => {
            state.store.publish(event);
            Ok(merged)
        }
        Err(error) => {
            let mut message = error.message.clone();
            if idlepc_apply.is_some() {
                let previous_idle_pc = stored_node["idlepc"]
                    .as_str()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("0x0");
                let rollback = async {
                    let old_vm = state
                        .dynamips
                        .vm_from_node(stored_node)
                        .map_err(runtime_api_error)?;
                    state
                        .dynamips
                        .set_idle_pc(&old_vm, previous_idle_pc)
                        .await
                        .map_err(runtime_api_error)
                }
                .await;
                if let Err(rollback_error) = rollback {
                    message = format!(
                        "{message}; could not restore the previous Idle-PC: {}",
                        rollback_error.message
                    );
                }
            }
            Err(ApiError::new(error.status, message))
        }
    }
}

pub(super) async fn update_node_configuration(
    State(state): State<AppState>,
    Path((project_id, node_id)): Path<(Uuid, Uuid)>,
    Json(patch): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let project_id = project_id.to_string();
    let node_id = node_id.to_string();
    let _node_lock = state.lock_node_operations(&project_id, &node_id).await;
    let node = get_topology_object(state.store.pool(), &project_id, "node", &node_id)
        .await?
        .0;
    if remote_builtin_compute(&node).is_some() {
        return update_remote_builtin_configuration(state, project_id, node_id, node, patch)
            .await;
    }
    let _project_lock = state.lock_project_operations(&project_id).await;
    update_node_configuration_locked(state, project_id, node_id, patch).await
}

async fn update_node_configuration_locked(
    state: AppState,
    project_id: String,
    node_id: String,
    patch: Value,
) -> Result<Json<Value>, ApiError> {
    let node = get_topology_object(state.store.pool(), &project_id, "node", &node_id)
        .await?
        .0;
    let node_type = node["node_type"].as_str().unwrap_or_default().to_owned();
    if BuiltinRuntime::is_type(&node_type) {
        if matches!(node_type.as_str(), "cloud" | "nat") {
            super::node_templates::ensure_may_set_host_interfaces(
                requested_configuration_allowlist(&patch),
                node.get("allow_host_interfaces"),
            )?;
        }
        let remote = super::remote_compute::is_remote(&node).is_some();
        let patch = if remote {
            BuiltinRuntime::normalize_remote_configuration_patch(&node, patch)
        } else {
            BuiltinRuntime::normalize_configuration_patch(&node, patch)
        }
        .map_err(ApiError::bad_request)?;
        let mut updated = node.clone();
        for (key, value) in patch.as_object().expect("normalized patch is an object") {
            updated[key] = value.clone();
        }
        updated = if remote {
            BuiltinRuntime::normalize_remote_node(updated)
        } else {
            BuiltinRuntime::normalize_node(updated)
        }
        .map_err(ApiError::bad_request)?;
        super::node_templates::ensure_may_set_host_interfaces(
            updated.get("allow_host_interfaces"),
            node.get("allow_host_interfaces"),
        )?;
        state
            .validate_host_interfaces(&updated)
            .map_err(ApiError::bad_request)?;
        validate_builtin_configuration_links(
            state.store.pool(),
            &project_id,
            &node_id,
            &node,
            &updated,
        )
        .await?;

        let rewire_host_mapping = matches!(node_type.as_str(), "cloud" | "nat")
            && node["ports_mapping"] != updated["ports_mapping"];
        if rewire_host_mapping {
            detach_node_links(&state, &project_id, &node_id).await?;
        }
        let persisted = persist_node_configuration(
            state.clone(),
            &project_id,
            &node_id,
            patch.clone(),
            Map::new(),
        )
        .await?;
        let updated = persisted.0;
        if node_type == "ethernet_switch" {
            state.builtin.update_switch_configuration(&updated).await;
        }
        if rewire_host_mapping
            && let Err(error) = attach_node_links(&state, &project_id, &node_id, false).await
        {
            let _ = detach_node_links(&state, &project_id, &node_id).await;
            let mut restore = Map::new();
            for key in patch
                .as_object()
                .expect("normalized patch is an object")
                .keys()
            {
                if let Some(value) = node.get(key) {
                    restore.insert(key.clone(), value.clone());
                }
            }
            let _ = persist_node_configuration(
                state.clone(),
                &project_id,
                &node_id,
                Value::Object(restore),
                Map::new(),
            )
            .await;
            let _ = attach_node_links(&state, &project_id, &node_id, false).await;
            return Err(error);
        }
        return Ok(Json(updated));
    }
    let patch = validate_node_configuration_patch(&node_type, patch)?;
    let current_status = match node_type.as_str() {
        "qemu" => {
            let vm = state.qemu.vm_from_node(&node).map_err(runtime_api_error)?;
            state.qemu.status(&vm).await.map_err(runtime_api_error)?
        }
        "docker" => {
            let container_id = node["container_id"]
                .as_str()
                .ok_or_else(|| ApiError::conflict("Docker node has no runtime container"))?;
            state
                .runtime
                .container_status(container_id)
                .await
                .map_err(runtime_api_error)?
        }
        "vpcs" => {
            let node_id = node["node_id"]
                .as_str()
                .ok_or_else(|| ApiError::conflict("VPCS node has no node ID"))?;
            state
                .vpcs
                .status(node_id)
                .await
                .map_err(runtime_api_error)?
        }
        "dynamips" => {
            let vm = state
                .dynamips
                .vm_from_node(&node)
                .map_err(runtime_api_error)?;
            state
                .dynamips
                .status(&vm)
                .await
                .map_err(runtime_api_error)?
        }
        "iou" => node["status"].as_str().unwrap_or("stopped").to_owned(),
        _ => {
            return Err(ApiError::new(
                StatusCode::METHOD_NOT_ALLOWED,
                "This runtime does not expose editable per-device settings",
            ));
        }
    };
    if current_status != "stopped" {
        return Err(ApiError::conflict(
            "Stop this device before changing runtime settings",
        ));
    }
    if let Some(adapters) = patch["adapters"].as_u64() {
        validate_adapter_count_against_links(
            state.store.pool(),
            &project_id,
            &node_id,
            &node_type,
            adapters,
        )
        .await?;
    }
    if node_type == "dynamips" {
        let requested_idle_pc = patch.get("idlepc").and_then(Value::as_str);
        let idle_pc = if let Some(value) = requested_idle_pc {
            let canonical = value.trim();
            if let Some(idle_pc) = requested_idlepc_apply(
                &Value::String(canonical.to_owned()),
                stored_idlepc(&node),
            )? {
                Some(idle_pc)
            } else {
                None
            }
        } else {
            None
        };
        let mut runtime = Map::new();
        for (key, value) in patch.as_object().expect("validated patch is an object") {
            if key != "idlepc" {
                runtime.insert(key.clone(), value.clone());
            }
        }
        let updated = update_dynamips_node_atomically(
            &state,
            &project_id,
            &node_id,
            &node,
            runtime,
            idle_pc,
            patch,
            true,
            false,
        )
        .await?;
        return Ok(Json(updated));
    }

    let mut updated = node;
    for (key, value) in patch.as_object().expect("validated patch is an object") {
        updated[key] = value.clone();
    }
    let mut extra_fields = Map::new();
    if node_type == "docker" {
        validate_docker_extra_configs_api(
            updated.get("extra_configs"),
            updated
                .get("startup_config_content")
                .and_then(Value::as_str),
        )?;
        detach_node_links(&state, &project_id, &node_id).await?;
        let options = DockerTemplateOptions {
            environment: updated["environment"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            extra_hosts: updated["extra_hosts"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            extra_volumes: updated["extra_volumes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            extra_configs: validate_docker_extra_configs_api(
                updated.get("extra_configs"),
                updated
                    .get("startup_config_content")
                    .and_then(Value::as_str),
            )?,
            startup_config_content: updated
                .get("startup_config_content")
                .and_then(Value::as_str)
                .map(str::to_owned),
            console_type: updated["console_type"]
                .as_str()
                .unwrap_or("telnet")
                .to_owned(),
            console_resolution: updated["console_resolution"]
                .as_str()
                .unwrap_or("1024x768")
                .to_owned(),
            console_http_port: updated["console_http_port"]
                .as_u64()
                .and_then(|port| u16::try_from(port).ok()),
            console_http_path: updated["console_http_path"].as_str().map(str::to_owned),
            console_vnc_port: updated["console_vnc_port"]
                .as_u64()
                .and_then(|port| u16::try_from(port).ok()),
            aux_type: updated["aux_type"].as_str().unwrap_or("none").to_owned(),
            custom_adapters: serde_json::from_value(updated["custom_adapters"].clone()).map_err(
                |_| {
                    ApiError::bad_request("custom_adapters must be an array of adapter definitions")
                },
            )?,
            adapters: updated["adapters"]
                .as_u64()
                .and_then(|adapters| u32::try_from(adapters).ok())
                .unwrap_or(1),
            ..DockerTemplateOptions::default()
        };
        let old_container_id = updated["container_id"]
            .as_str()
            .ok_or_else(|| ApiError::conflict("Docker node has no runtime container"))?;
        let (container_id, image_digest) = state
            .runtime
            .reconfigure_container(
                &project_id,
                &node_id,
                old_container_id,
                updated["image"].as_str().unwrap_or_default(),
                updated["name"].as_str().unwrap_or("Docker node"),
                updated["start_command"].as_str(),
                updated["memory"].as_u64(),
                updated["cpus"].as_f64(),
                &options,
            )
            .await
            .map_err(runtime_api_error)?;
        extra_fields.insert("container_id".to_owned(), json!(container_id));
        extra_fields.insert("image_digest".to_owned(), json!(image_digest));
        extra_fields.insert(
            "console".to_owned(),
            json!(state.runtime.console_port(&container_id).await),
        );
    }
    persist_node_configuration(state, &project_id, &node_id, patch, extra_fields).await
}
