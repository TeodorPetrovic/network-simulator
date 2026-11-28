use super::*;

pub(super) async fn duplicate_node(
    State(state): State<AppState>,
    AxumPath((project_id, node_id)): AxumPath<(Uuid, Uuid)>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let mut node = get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?
    .0;
    if !node.is_object() {
        return Err(ApiError::bad_request("stored node is invalid"));
    }
    strip_node_runtime_fields(&mut node);
    node["status"] = json!("stopped");
    node["x"] = body
        .get("x")
        .cloned()
        .unwrap_or_else(|| json!(node["x"].as_i64().unwrap_or(0) + 50));
    node["y"] = body
        .get("y")
        .cloned()
        .unwrap_or_else(|| json!(node["y"].as_i64().unwrap_or(0) + 50));
    if let Some(z) = body.get("z") {
        node["z"] = z.clone();
    }
    let old_name = node["name"].as_str().unwrap_or("Node").to_owned();
    node["name"] = json!(format!("{old_name} copy"));
    as_object_mut(&mut node, "duplicated node must be an object")?
        .insert("node_id".into(), json!(Uuid::new_v4()));
    let response = create_topology_object(state.clone(), &project_id.to_string(), "node", "node_id", node).await?;
    let created = response.into_body();
    let bytes = to_bytes(created, 1024 * 1024).await.map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    let created: Value = serde_json::from_slice(&bytes).map_err(internal_json_error)?;
    let new_node_id = created["node_id"].as_str().ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "duplicated node response omitted node_id"))?;
    sqlx::query("INSERT INTO node_files(project_id,node_id,file_path,contents) SELECT ?,?,file_path,contents FROM node_files WHERE project_id=? AND node_id=?")
        .bind(project_id.to_string()).bind(new_node_id).bind(project_id.to_string()).bind(node_id.to_string())
        .execute(state.store.pool()).await?;
    copy_node_runtime_data(&project_id.to_string(), &node_id.to_string(), new_node_id).await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

/// Gives a duplicated node its own copy of the source node's runtime directory (qcow2 overlay,
/// nvram, startup-config), so the two nodes never share disk state.
pub(super) async fn copy_node_runtime_data(
    project_id: &str,
    source_node_id: &str,
    new_node_id: &str,
) -> Result<(), ApiError> {
    let data = crate::image_paths::instance_data_directory();
    for kind in snapshots::RUNTIME_KINDS {
        let source = data.join(kind).join(project_id).join(source_node_id);
        let target = data.join(kind).join(project_id).join(new_node_id);
        if !tokio::fs::metadata(&source).await.is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let _ = tokio::fs::remove_dir_all(&target).await;
        snapshots::copy_tree(&source, &target).await?;
        clean_copied_runtime_dir(&target, source_node_id, new_node_id).await;
    }
    Ok(())
}
/// Drops stale process files from a copied runtime directory and renames files named after the
/// source node (for example the `<node_id>.qcow2` overlay) to the new node id.
pub(super) async fn clean_copied_runtime_dir(target: &std::path::Path, source_node_id: &str, new_node_id: &str) {
    let Ok(mut entries) = tokio::fs::read_dir(target).await else { return };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if name.ends_with(".pid") || name.ends_with(".sock") || name.ends_with(".log") {
            let _ = tokio::fs::remove_file(&path).await;
        } else if name.contains(source_node_id) {
            let _ = tokio::fs::rename(&path, path.with_file_name(name.replace(source_node_id, new_node_id))).await;
        }
    }
}
pub(super) async fn set_node_isolated(
    State(state): State<AppState>,
    project_id: Uuid,
    node_id: Uuid,
    isolated: bool,
) -> Result<Json<Value>, ApiError> {
    get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?;
    update_topology_object(
        state,
        project_id.to_string(),
        node_id.to_string(),
        "node",
        "node_id",
        json!({"isolated":isolated}),
    )
    .await
}
pub(super) async fn isolate_node(
    State(s): State<AppState>,
    AxumPath((p, n)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    set_node_isolated(State(s), p, n, true).await
}
pub(super) async fn unisolate_node(
    State(s): State<AppState>,
    AxumPath((p, n)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    set_node_isolated(State(s), p, n, false).await
}
pub(super) async fn reset_console(
    State(state): State<AppState>,
    AxumPath((project_id, node_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?;
    Err(ApiError::new(
        StatusCode::CONFLICT,
        "Console reset is unavailable because this runtime has no console listener reset hook",
    ))
}
pub(super) async fn node_links(
    State(state): State<AppState>,
    AxumPath((project_id, node_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<Vec<Value>>, ApiError> {
    get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?;
    let rows=sqlx::query("SELECT DISTINCT object_json FROM topology_objects l JOIN link_endpoints e ON e.project_id=l.project_id AND e.link_id=l.object_id WHERE l.project_id=? AND l.kind='link' AND e.node_id=? ORDER BY l.object_id").bind(project_id.to_string()).bind(node_id.to_string()).fetch_all(state.store.pool()).await?;
    rows.into_iter()
        .map(|row| decode_json(row.get("object_json")))
        .collect::<Result<Vec<_>, _>>()
        .map(Json)
}

pub(super) fn clean_relative_path(path: &str) -> Result<String, ApiError> {
    let path = path.trim_start_matches('/');
    if path.is_empty()
        || path
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == "..")
        || path.contains('\0')
    {
        return Err(ApiError::bad_request(
            "file path must be a safe relative path",
        ));
    }
    Ok(path.to_owned())
}
#[derive(Deserialize)]
pub(super) struct FileQuery {
    path: Option<String>,
    recursive: Option<bool>,
}
pub(super) async fn list_node_files(
    State(state): State<AppState>,
    AxumPath((project_id, node_id)): AxumPath<(Uuid, Uuid)>,
    Query(query): Query<FileQuery>,
) -> Result<Json<Vec<Value>>, ApiError> {
    get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?;
    let rows=sqlx::query("SELECT file_path,length(contents) AS size,updated_at FROM node_files WHERE project_id=? AND node_id=? ORDER BY file_path").bind(project_id.to_string()).bind(node_id.to_string()).fetch_all(state.store.pool()).await?;
    let prefix = query.path.unwrap_or_default().trim_matches('/').to_owned();
    let recursive = query.recursive.unwrap_or(false);
    let files=rows.into_iter().filter_map(|r|{let path:String=r.get("file_path");if !prefix.is_empty()&&!path.starts_with(&format!("{prefix}/")){return None;}if !recursive&&path.strip_prefix(&prefix).unwrap_or(&path).trim_start_matches('/').contains('/'){return None;}let timestamp=date_time(r.get::<String,_>("updated_at"));Some(json!({"path":path,"size":r.get::<i64,_>("size"),"created_at":timestamp,"modified_at":timestamp,"file_type":"file"}))}).collect();
    Ok(Json(files))
}

fn date_time(timestamp: String) -> String {
    if timestamp.ends_with('Z') || timestamp.contains('+') { return timestamp; }
    format!("{}Z", timestamp.replace(' ', "T"))
}

#[cfg(test)]
mod timestamp_tests {
    use super::date_time;

    #[test]
    fn node_file_timestamps_use_rfc3339_shape() {
        assert_eq!(date_time("2026-10-25 12:34:56".into()), "2026-10-25T12:34:56Z");
    }
}
pub(super) async fn get_node_file(
    State(state): State<AppState>,
    AxumPath((project_id, node_id, file_path)): AxumPath<(Uuid, Uuid, String)>,
) -> Result<Response, ApiError> {
    let node = get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?;
    let file = clean_relative_path(&file_path)?;
    if node.0["node_type"].as_str() == Some("docker")
        && file == "etc/network/interfaces"
        && let Some(contents) = state
            .runtime
            .read_network_config(&project_id.to_string(), &node_id.to_string())
            .map_err(runtime_api_error)?
    {
        return Ok((
            [(header::CONTENT_TYPE, "application/octet-stream")],
            Body::from(contents),
        )
            .into_response());
    }
    let row = sqlx::query(
        "SELECT contents FROM node_files WHERE project_id=? AND node_id=? AND file_path=?",
    )
    .bind(project_id.to_string())
    .bind(node_id.to_string())
    .bind(file)
    .fetch_optional(state.store.pool())
    .await?
    .ok_or_else(|| ApiError::not_found("Node file does not exist"))?;
    Ok((
        [(header::CONTENT_TYPE, "application/octet-stream")],
        Body::from(row.get::<Vec<u8>, _>("contents")),
    )
        .into_response())
}
pub(super) async fn write_node_file(
    State(state): State<AppState>,
    AxumPath((project_id, node_id, file_path)): AxumPath<(Uuid, Uuid, String)>,
    request: Request,
) -> Result<Response, ApiError> {
    let node = get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?;
    let file = clean_relative_path(&file_path)?;
    let bytes = to_bytes(request.into_body(), 64 * 1024 * 1024)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    if node.0["node_type"].as_str() == Some("docker") && file == "etc/network/interfaces" {
        // Keep the bind-mounted copy current too, so a UI edit made while the node is
        // running is not lost when we read back container-side changes later.
        state
            .runtime
            .write_network_config(&project_id.to_string(), &node_id.to_string(), &bytes)
            .map_err(runtime_api_error)?;
    }
    sqlx::query("INSERT INTO node_files(project_id,node_id,file_path,contents) VALUES(?,?,?,?) ON CONFLICT(project_id,node_id,file_path) DO UPDATE SET contents=excluded.contents,updated_at=CURRENT_TIMESTAMP").bind(project_id.to_string()).bind(node_id.to_string()).bind(file).bind(bytes.to_vec()).execute(state.store.pool()).await?;
    Ok((StatusCode::CREATED, Json(Value::Null)).into_response())
}
pub(super) async fn delete_node_file(
    State(state): State<AppState>,
    AxumPath((project_id, node_id, file_path)): AxumPath<(Uuid, Uuid, String)>,
) -> Result<StatusCode, ApiError> {
    let file = clean_relative_path(&file_path)?;
    let r = sqlx::query("DELETE FROM node_files WHERE project_id=? AND node_id=? AND file_path=?")
        .bind(project_id.to_string())
        .bind(node_id.to_string())
        .bind(file)
        .execute(state.store.pool())
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("Node file does not exist"));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn create_qemu_disk(
    State(state): State<AppState>,
    AxumPath((p, n, d)): AxumPath<(Uuid, Uuid, String)>,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    qemu_disk_op(state, p, n, d, body, "create").await
}
pub(super) async fn resize_qemu_disk(
    State(state): State<AppState>,
    AxumPath((p, n, d)): AxumPath<(Uuid, Uuid, String)>,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    qemu_disk_op(state, p, n, d, body, "resize").await
}
pub(super) async fn delete_qemu_disk(
    State(state): State<AppState>,
    AxumPath((p, n, d)): AxumPath<(Uuid, Uuid, String)>,
) -> Result<StatusCode, ApiError> {
    qemu_disk_op(state, p, n, d, json!({}), "delete").await
}
pub(super) async fn qemu_disk_op(
    state: AppState,
    project_id: Uuid,
    node_id: Uuid,
    disk_name: String,
    body: Value,
    operation: &str,
) -> Result<StatusCode, ApiError> {
    let node = get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?
    .0;
    if node["node_type"].as_str() != Some("qemu") {
        return Err(ApiError::bad_request(
            "QEMU disk operations require a QEMU node",
        ));
    }
    if disk_name.is_empty()
        || disk_name.contains('/')
        || disk_name.contains('\\')
        || disk_name.starts_with('.')
    {
        return Err(ApiError::bad_request("disk_name must be a filename"));
    }
    if operation == "delete" {
        state
            .qemu
            .delete_disk_image(&project_id.to_string(), &node_id.to_string(), &disk_name)
            .map_err(runtime_api_error)?;
        return Ok(StatusCode::NO_CONTENT);
    }
    let size = body
        .get("size")
        .or_else(|| body.get("size_bytes"))
        .ok_or_else(|| ApiError::bad_request("size is required"))?;
    let size_string = if let Some(s) = size.as_str() {
        s.to_owned()
    } else if let Some(n) = size.as_u64() {
        n.to_string()
    } else {
        return Err(ApiError::bad_request(
            "size must be a string or nonnegative integer",
        ));
    };
    if operation == "create" {
        let image_options: std::collections::BTreeMap<String, String> = body
            .get("options")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| ApiError::bad_request("options must be a string-to-string object"))?
            .unwrap_or_default();
        state
            .qemu
            .create_disk_image_with_size(
                &project_id.to_string(),
                &node_id.to_string(),
                &disk_name,
                body["format"].as_str().unwrap_or("qcow2"),
                &size_string,
                &image_options,
            )
            .await
            .map_err(runtime_api_error)?;
    } else {
        state
            .qemu
            .resize_disk_image_to_size(
                &project_id.to_string(),
                &node_id.to_string(),
                &disk_name,
                &size_string,
                body["allow_shrink"].as_bool() == Some(true),
            )
            .await
            .map_err(runtime_api_error)?;
    }
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn auto_idlepc(
    State(state): State<AppState>,
    AxumPath((project_id, node_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let node = get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?
    .0;
    if node["node_type"].as_str() != Some("dynamips") {
        return Err(ApiError::bad_request(
            "Dynamips operations require a Dynamips node",
        ));
    }
    if let Some(compute_id) = super::super::remote_compute::is_remote(&node) {
        let client = super::super::remote_compute::RemoteClient::for_compute(&state, compute_id).await?;
        let result = client
            .call(
                reqwest::Method::GET,
                &format!("/v3/projects/{project_id}/nodes/{node_id}/dynamips/auto_idlepc"),
                None,
            )
            .await?;
        if let Some(idlepc) = result["idlepc"].as_str() {
            let _ = update_topology_object(
                state,
                project_id.to_string(),
                node_id.to_string(),
                "node",
                "node_id",
                json!({"idlepc": idlepc}),
            )
            .await;
        }
        return Ok(Json(result));
    }
    let vm = state
        .dynamips
        .vm_from_node(&node)
        .map_err(runtime_api_error)?;
    let idlepc = state
        .dynamips
        .auto_idlepc(&vm)
        .await
        .map_err(runtime_api_error)?;
    let _ = update_topology_object(
        state,
        project_id.to_string(),
        node_id.to_string(),
        "node",
        "node_id",
        json!({"idlepc": idlepc.clone()}),
    )
    .await?;
    Ok(Json(json!({"idlepc":idlepc})))
}
pub(super) async fn idlepc_proposals(
    State(state): State<AppState>,
    AxumPath((project_id, node_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<Vec<String>>, ApiError> {
    let node = get_topology_object(
        state.store.pool(),
        &project_id.to_string(),
        "node",
        &node_id.to_string(),
    )
    .await?
    .0;
    if node["node_type"].as_str() != Some("dynamips") {
        return Err(ApiError::bad_request(
            "Dynamips operations require a Dynamips node",
        ));
    }
    if let Some(compute_id) = super::super::remote_compute::is_remote(&node) {
        let client = super::super::remote_compute::RemoteClient::for_compute(&state, compute_id).await?;
        let result = client
            .call(
                reqwest::Method::GET,
                &format!("/v3/projects/{project_id}/nodes/{node_id}/dynamips/idlepc_proposals"),
                None,
            )
            .await?;
        return Ok(Json(
            result
                .as_array()
                .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
        ));
    }
    let vm = state
        .dynamips
        .vm_from_node(&node)
        .map_err(runtime_api_error)?;
    let proposals = state
        .dynamips
        .idlepc_proposals(&vm)
        .await
        .map_err(runtime_api_error)?;
    Ok(Json(proposals))
}
