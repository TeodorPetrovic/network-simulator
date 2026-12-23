use super::*;

pub(super) async fn export_project(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
    Query(query): Query<ProjectExportQuery>,
) -> Result<Response, ApiError> {
    let target = super::gns3_export::Target::parse(query.gns3_version.as_deref())?;
    let pid = project_id.to_string();
    let mut project = raw_project_gns3file(&state, project_id).await?;
    strip_project_runtime_fields(&mut project);
    if sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM topology_objects
         WHERE project_id = ? AND kind = 'node'
           AND json_extract(object_json, '$.node_type') NOT IN ('ethernet_switch', 'ethernet_hub', 'cloud', 'nat')
           AND json_extract(object_json, '$.status') IN ('started', 'suspended')",
    )
    .bind(&pid)
    .fetch_one(state.store.pool())
    .await?
        > 0
    {
        return Err(ApiError::conflict(
            "Project must be stopped in order to export it",
        ));
    }
    let project_file_bytes: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(length(contents)), 0) FROM project_files WHERE project_id=?",
    )
    .bind(&pid)
    .fetch_one(state.store.pool())
    .await?;
    if project_file_bytes as u64 > MAX_PROJECT_ARCHIVE_FILES_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Project files exceed the 128 MiB export size limit",
        ));
    }
    let rows = sqlx::query(
        "SELECT file_path, contents FROM project_files WHERE project_id=? ORDER BY file_path",
    )
    .bind(&pid)
    .fetch_all(state.store.pool())
    .await?;
    let mut files = Vec::with_capacity(rows.len());
    for row in rows {
        let file_path: String = row.get("file_path");
        files.push((
            format!("project-files/{file_path}"),
            row.get::<Vec<u8>, _>("contents"),
        ));
    }
    // Per-node files (e.g. a Docker node's /etc/network/interfaces) use GNS3's
    // project-files/docker/<node_id>/... layout so they follow the node on import.
    let node_file_rows = sqlx::query(
        "SELECT f.node_id AS node_id, f.file_path AS file_path, f.contents AS contents, json_extract(t.object_json, '$.node_type') AS node_type
         FROM node_files f JOIN topology_objects t
           ON t.project_id = f.project_id AND t.kind = 'node' AND t.object_id = f.node_id
         WHERE f.project_id = ? ORDER BY f.node_id, f.file_path",
    )
    .bind(&pid)
    .fetch_all(state.store.pool())
    .await?;
    for row in node_file_rows {
        let node_type: String = row.get("node_type");
        files.push((
            format!(
                "project-files/{node_type}/{}/{}",
                row.get::<String, _>("node_id"),
                row.get::<String, _>("file_path")
            ),
            row.get::<Vec<u8>, _>("contents"),
        ));
    }
    let symbols = template_symbols(&state).await?;
    let custom_symbols = custom_symbol_ids(&state).await?;
    super::gns3_export::convert(&mut project, &pid, target, &symbols, &custom_symbols);
    if query.include_images {
        let image_files = package_project_images(
            &mut project,
            state.qemu.image_directory(),
            state.dynamips.image_directory(),
        )?;
        files.extend(image_files);
    }
    let archive_files_size = files
        .iter()
        .map(|(_, contents)| contents.len() as u64)
        .sum::<u64>();
    if archive_files_size > MAX_PROJECT_ARCHIVE_FILES_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Project files and images exceed the 128 MiB export size limit",
        ));
    }
    let topology = serde_json::to_vec(&project).map_err(internal_json_error)?;
    if topology.len() as u64 > MAX_PROJECT_FILE_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Project topology exceeds the 64 MiB export size limit",
        ));
    }
    let bytes = write_project_archive(topology, files)?;
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/gns3project"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=project.gns3project"),
    );
    Ok(response)
}

#[derive(Default, serde::Deserialize)]
pub(super) struct ProjectExportQuery {
    #[serde(default)]
    include_images: bool,
    /// GNS3 edition the archive is written for: "2.2" (default, also opens in 3.x) or "3.1".
    #[serde(default)]
    gns3_version: Option<String>,
}

pub(super) async fn import_project(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
    Query(query): Query<HashMap<String, String>>,
    principal: Option<axum::Extension<auth::Principal>>,
    request: Request,
) -> Result<Response, ApiError> {
    let bytes = to_bytes(
        request.into_body(),
        MAX_PROJECT_ARCHIVE_FILES_BYTES as usize,
    )
    .await
    .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let ImportedProjectArchive {
        project: mut project_data,
        project_files,
        images,
    } = read_project_archive(&bytes)?;
    if !project_data.is_object() {
        return Err(ApiError::bad_request(
            "Imported project topology must be a JSON object",
        ));
    }
    let name = query
        .get("name")
        .cloned()
        .or_else(|| project_data["name"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "Imported project".into());
    let mut project = project_data.clone();
    project["project_id"] = json!(project_id);
    project["name"] = json!(name);
    project["path"] = Value::Null;
    project["status"] = json!("opened");
    project["locked"] = json!(false);
    if let Some(axum::Extension(principal)) = principal {
        let username: String =
            sqlx::query_scalar("SELECT username FROM auth_users WHERE user_id=?")
                .bind(principal.user_id)
                .fetch_one(state.store.pool())
                .await?;
        project["created_by"] = json!(username);
    }
    let image_map = install_imported_project_images(&images)?;
    remap_imported_project_images(&mut project, &image_map);
    let node_id_map = regenerate_imported_project_ids(&mut project, &project_id.to_string());
    let (project_files, node_files) = split_imported_node_files(project_files, &node_id_map);
    strip_project_runtime_fields(&mut project);
    project_data = project.clone();
    save_imported_project(
        state,
        project_id,
        &project_data,
        &project,
        &project_files,
        &node_files,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(project)).into_response())
}

pub(super) async fn load_project(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    if !crate::api::auth::caller_is_superadmin() {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Only a super administrator may load a project from a server path",
        ));
    }
    let path = body
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("path is required"))?;
    let extension = Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if !extension.eq_ignore_ascii_case("gns3") && !extension.eq_ignore_ascii_case("gns3project") {
        return Err(ApiError::bad_request(
            "Project path must end in .gns3 or .gns3project",
        ));
    }
    let path_metadata = tokio::fs::symlink_metadata(path)
        .await
        .map_err(|e| ApiError::not_found(format!("Could not read project file: {e}")))?;
    if !path_metadata.file_type().is_file() {
        return Err(ApiError::bad_request(
            "Project path must refer to a regular file",
        ));
    }
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|e| ApiError::not_found(format!("Could not read project file: {e}")))?;
    let metadata = file
        .metadata()
        .await
        .map_err(|e| ApiError::not_found(format!("Could not inspect project file: {e}")))?;
    if !metadata.is_file() {
        return Err(ApiError::bad_request(
            "Project path must refer to a regular file",
        ));
    }
    if metadata.len() > MAX_PROJECT_ARCHIVE_FILES_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Project files must be 1 GiB or smaller",
        ));
    }
    let mut data = Vec::with_capacity(metadata.len() as usize);
    let bytes_read = file
        .take(MAX_PROJECT_ARCHIVE_FILES_BYTES + 1)
        .read_to_end(&mut data)
        .await
        .map_err(|e| ApiError::bad_request(format!("Could not read project file: {e}")))?;
    if bytes_read as u64 > MAX_PROJECT_ARCHIVE_FILES_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Project files must be 1 GiB or smaller",
        ));
    }
    let ImportedProjectArchive {
        mut project,
        project_files,
        images,
    } = read_project_archive(&data)?;
    if !project.is_object() {
        return Err(ApiError::bad_request(
            "Project topology must be a JSON object",
        ));
    }
    let project_id = Uuid::new_v4();
    let mut saved = project.clone();
    saved["project_id"] = json!(project_id);
    saved["path"] = Value::Null;
    saved["status"] = json!("opened");
    saved["locked"] = json!(false);
    let image_map = install_imported_project_images(&images)?;
    remap_imported_project_images(&mut saved, &image_map);
    let node_id_map = regenerate_imported_project_ids(&mut saved, &project_id.to_string());
    let (project_files, node_files) = split_imported_node_files(project_files, &node_id_map);
    strip_project_runtime_fields(&mut saved);
    project = saved.clone();
    save_imported_project(
        state,
        project_id,
        &project,
        &saved,
        &project_files,
        &node_files,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(saved)).into_response())
}

pub(super) async fn save_imported_project(
    state: AppState,
    project_id: Uuid,
    source: &Value,
    project: &Value,
    project_files: &[(String, Vec<u8>)],
    node_files: &[(String, String, Vec<u8>)],
) -> Result<(), ApiError> {
    let pid = project_id.to_string();
    let mut clean_project = project.clone();
    strip_project_runtime_fields(&mut clean_project);
    let name = required_string(
        clean_project
            .as_object()
            .ok_or_else(|| ApiError::bad_request("project file must contain an object"))?,
        "name",
    )?;
    let mut tx = state.store.begin_write().await?;
    sqlx::query("INSERT INTO projects(project_id,name,status,project_json) VALUES(?,?,?,?)")
        .bind(&pid)
        .bind(name)
        .bind("opened")
        .bind(serde_json::to_string(&clean_project).map_err(internal_json_error)?)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let builtin_ids: std::collections::HashMap<String, String> =
        crate::builtin::BuiltinRuntime::templates()
            .into_iter()
            .filter_map(|t| {
                Some((
                    t["template_type"].as_str()?.to_owned(),
                    t["template_id"].as_str()?.to_owned(),
                ))
            })
            .collect();
    // Use the same node constructors as the HTTP create route. They allocate
    // QEMU overlays, Docker containers, and Dynamips runtime manifests that a
    // raw database insert would leave missing when a student opens the lab.
    let mut created_node_ids = Vec::new();
    let import_result: Result<(), ApiError> = async {
        if let Some(nodes) = source.get("nodes").and_then(Value::as_array) {
            for item in nodes {
                let node_type = item
                    .get("node_type")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ApiError::bad_request("Imported node has no node_type"))?;
                let node_id = item
                    .get("node_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ApiError::bad_request("Imported node has no node_id"))?
                    .to_owned();
                let mut normalised = super::gns3_export::import_node(item, &builtin_ids);
                // GNS3 keeps a VPCS node's startup script as project-files/vpcs/<id>/startup.vpc.
                if node_type == "vpcs"
                    && normalised.get("startup_script").and_then(Value::as_str).is_none_or(str::is_empty)
                {
                    if let Some((_, _, contents)) = node_files
                        .iter()
                        .find(|(id, path, _)| *id == node_id && path == "startup.vpc")
                    {
                        normalised["startup_script"] = json!(String::from_utf8_lossy(contents));
                    }
                }
                let item = &normalised;
                if matches!(node_type, "docker" | "qemu" | "vpcs" | "dynamips" | "iou")
                    || crate::builtin::BuiltinRuntime::is_type(node_type)
                {
                    super::create_node(
                        State(state.clone()),
                        AxumPath(project_id),
                        Json(item.clone()),
                    )
                    .await?;
                } else {
                    // Retain unfamiliar GNS3 appliance records so the rest of
                    // a project remains portable even when this build has no
                    // runtime adapter for that node type.
                    let mut value = item.clone();
                    value["project_id"] = json!(pid);
                    value["status"] = json!("stopped");
                    strip_node_runtime_fields(&mut value);
                    let node_name = value.get("name").and_then(Value::as_str).map(str::to_owned);
                    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)")
                        .bind(&pid)
                        .bind("node")
                        .bind(&node_id)
                        .bind(node_name)
                        .bind(serde_json::to_string(&value).map_err(internal_json_error)?)
                        .execute(state.store.pool())
                        .await?;
                }
                created_node_ids.push(node_id);
            }
        }

        // Links go through the regular create-link route so each endpoint gets its runtime
        // reservation (relay ports, endpoint ids); raw inserts left them unusable at start.
        let source_nodes = source.get("nodes").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut source_links = source.get("links").and_then(Value::as_array).cloned().unwrap_or_default();
        super::gns3_export::docker_link_endpoints(&source_nodes, &mut source_links);
        {
            for item in &source_links {
                let mut link = item.clone();
                strip_link_runtime_fields(&mut link);
                if let Some(object) = link.as_object_mut() {
                    object.remove("project_id");
                }
                crate::api::link_create::create_link(State(state.clone()), AxumPath(project_id), Json(link)).await?;
            }
        }
        let mut tx = state.store.begin_write().await?;
        for (key, kind, id_field) in [("drawings", "drawing", "drawing_id")] {
            if let Some(items) = source.get(key).and_then(Value::as_array) {
                for item in items {
                    let mut value = item.clone();
                    let id = value[id_field]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| Uuid::new_v4().to_string());
                    value[id_field] = json!(id);
                    value["project_id"] = json!(pid);
                    if kind == "link" {
                        strip_link_runtime_fields(&mut value);
                    }
                    let object_name = value.get("name").and_then(Value::as_str).map(str::to_owned);
                    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)")
                        .bind(&pid)
                        .bind(kind)
                        .bind(&id)
                        .bind(object_name)
                        .bind(serde_json::to_string(&value).map_err(internal_json_error)?)
                        .execute(&mut *tx)
                        .await?;
                    if kind == "link" {
                        store_link_endpoints_in_tx(&mut tx, &pid, &id, &value).await?;
                    }
                }
            }
        }
        for (file_path, contents) in project_files {
            let file_path = clean_relative_path(file_path)?;
            sqlx::query("INSERT INTO project_files(project_id,file_path,contents) VALUES(?,?,?)")
                .bind(&pid)
                .bind(file_path)
                .bind(contents)
                .execute(&mut *tx)
                .await?;
        }
        for (node_id, file_path, contents) in node_files {
            sqlx::query("INSERT INTO node_files(project_id,node_id,file_path,contents) VALUES(?,?,?,?)")
                .bind(&pid)
                .bind(node_id)
                .bind(file_path)
                .bind(contents)
                .execute(&mut *tx)
                .await?;
        }
        let event = Store::append_event(&mut tx, &pid, "project.created", &clean_project).await?;
        tx.commit().await?;
        state.store.publish(event);
        Ok(())
    }
    .await;
    if let Err(error) = import_result {
        rollback_imported_project(&state, &pid, &created_node_ids).await;
        return Err(error);
    }
    Ok(())
}

pub(super) async fn rollback_imported_project(
    state: &AppState,
    project_id: &str,
    node_ids: &[String],
) {
    for node_id in node_ids {
        if let Err(error) = super::delete_node_and_connected_links(
            state.clone(),
            project_id.to_owned(),
            node_id.clone(),
        )
        .await
        {
            tracing::error!(%project_id, %node_id, error = %error.message, "could not clean up a partially imported node");
        }
    }
    if let Err(error) = sqlx::query("DELETE FROM projects WHERE project_id = ?")
        .bind(project_id)
        .execute(state.store.pool())
        .await
    {
        tracing::error!(%project_id, %error, "could not remove a partially imported project");
    }
}

pub(super) async fn duplicate_project(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let pid = project_id.to_string();
    if !snapshots::existing_runtime_kinds_for_duplicate(&pid)
        .await
        .is_empty()
    {
        snapshots::ensure_nodes_stopped_for_runtime_data(&state, &pid).await?;
    }
    let old = fetch_project(state.store.pool(), &pid).await?;
    let mut new_project = old.clone();
    let new_id = Uuid::new_v4().to_string();
    new_project["project_id"] = json!(new_id);
    new_project["name"] = json!(
        body.get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} copy", old["name"].as_str().unwrap_or("Project")))
    );
    new_project["path"] = Value::Null;
    new_project["status"] = json!("opened");
    new_project["locked"] = json!(false);
    strip_project_runtime_fields(&mut new_project);
    let rows=sqlx::query("SELECT kind,object_id,object_json FROM topology_objects WHERE project_id=? ORDER BY kind,object_id").bind(&pid).fetch_all(state.store.pool()).await?;
    let mut ids = HashMap::new();
    for row in &rows {
        ids.insert(
            row.get::<String, _>("object_id"),
            Uuid::new_v4().to_string(),
        );
    }
    let node_copies: Vec<(String, String)> = rows
        .iter()
        .filter(|row| row.get::<String, _>("kind") == "node")
        .filter_map(|row| {
            let old = row.get::<String, _>("object_id");
            ids.get(&old).map(|new| (old, new.clone()))
        })
        .collect();
    // Prepare and validate every copied node before opening the write
    // transaction or inserting the new project, so a rejected Cloud/NAT copy
    // cannot leave a partial project behind.
    let mut prepared_nodes = HashMap::new();
    for row in &rows {
        if row.get::<String, _>("kind") != "node" {
            continue;
        }
        let old_id: String = row.get("object_id");
        let mut object = decode_json(row.get("object_json"))?;
        strip_node_runtime_fields(&mut object);
        object["status"] = json!("stopped");
        object["locked"] = json!(false);
        object = normalize_duplicated_host_node(&state, object)?;
        if super::super::remote_compute::is_remote(&object).is_some()
            && !BuiltinRuntime::is_type(object["node_type"].as_str().unwrap_or_default())
        {
            return Err(ApiError::conflict(format!(
                "Duplicating a project containing remote {} nodes is not supported",
                object["node_type"].as_str().unwrap_or("runtime")
            )));
        }
        prepared_nodes.insert(old_id, object);
    }
    let node_computes: HashMap<String, Option<String>> = prepared_nodes
        .iter()
        .map(|(old_id, node)| {
            (
                old_id.clone(),
                super::super::remote_compute::is_remote(node).map(str::to_owned),
            )
        })
        .collect();
    // Links that stay on one remote compute need a real mirror link there too;
    // cross-compute links are rejected before any local or remote mutation.
    let mut remote_link_mirrors: Vec<(String, String, Vec<Value>)> = Vec::new();
    let mut remote_link_computes: HashMap<String, String> = HashMap::new();
    for row in &rows {
        if row.get::<String, _>("kind") != "link" {
            continue;
        }
        let old_id: String = row.get("object_id");
        let link = decode_json(row.get("object_json"))?;
        let endpoints = link["nodes"].as_array().ok_or_else(|| {
            ApiError::bad_request("stored link is missing its node endpoints")
        })?;
        let mut computes = Vec::new();
        for endpoint in endpoints {
            let old_node_id = endpoint["node_id"]
                .as_str()
                .ok_or_else(|| ApiError::bad_request("stored link endpoint has no node_id"))?;
            computes.push(
                node_computes
                    .get(old_node_id)
                    .cloned()
                    .flatten(),
            );
        }
        if computes.iter().all(Option::is_none) {
            continue;
        }
        let first_compute = computes.first().cloned().flatten();
        if first_compute.is_none() || computes.iter().any(|compute| *compute != first_compute) {
            return Err(ApiError::conflict(
                "Duplicating a project with links spanning computes is not supported",
            ));
        }
        let compute_id = first_compute.expect("checked above");
        let new_link_id = ids
            .get(&old_id)
            .cloned()
            .ok_or_else(|| ApiError::bad_request("stored link is missing its id"))?;
        let mut new_endpoints = Vec::with_capacity(endpoints.len());
        for endpoint in endpoints {
            let mut endpoint = endpoint.clone();
            let old_node_id = endpoint["node_id"].as_str().unwrap_or_default();
            let new_node_id = ids
                .get(old_node_id)
                .cloned()
                .ok_or_else(|| ApiError::bad_request("stored link references a missing node"))?;
            if let Some(object) = endpoint.as_object_mut() {
                object.insert("node_id".into(), json!(new_node_id));
                object.retain(|key, _| !key.starts_with("runtime_"));
            }
            new_endpoints.push(endpoint);
        }
        remote_link_computes.insert(new_link_id.clone(), compute_id.clone());
        remote_link_mirrors.push((new_link_id, compute_id, new_endpoints));
    }
    let mut remote_computes: Vec<String> = Vec::new();
    let name = new_project["name"].as_str().unwrap_or("Project").to_owned();
    let mut remote_nodes: Vec<(String, String, String)> = prepared_nodes
        .iter()
        .filter_map(|(old_id, node)| {
            let compute_id = super::super::remote_compute::is_remote(node)?.to_owned();
            if !remote_computes.contains(&compute_id) {
                remote_computes.push(compute_id.clone());
            }
            Some((old_id.clone(), ids.get(old_id)?.clone(), compute_id))
        })
        .collect();
    remote_nodes.sort_by(|a, b| a.0.cmp(&b.0));
    for (old_id, new_node_id, compute_id) in remote_nodes {
        let node = prepared_nodes
            .get(&old_id)
            .cloned()
            .expect("prepared remote node is present");
        let mut node = node;
        node["node_id"] = json!(new_node_id);
        node["project_id"] = json!(new_id);
        let created = match super::super::remote_compute::create_remote_node_mirror(
            &state,
            &new_id,
            &compute_id,
            node,
            Some(&name),
        )
        .await
        {
            Ok((confirmed, _, _)) => confirmed,
            Err(error) => {
                let rollback = super::super::remote_compute::rollback_remote_projects(
                    &state,
                    &new_id,
                    &remote_computes,
                )
                .await;
                return Err(super::super::remote_compute::with_rollback_failure(
                    error,
                    rollback,
                    "remote mirror project rollback",
                ));
            }
        };
        let mut created = created;
        created["node_id"] = json!(new_node_id);
        created["project_id"] = json!(new_id);
        created["status"] = json!("stopped");
        prepared_nodes.insert(old_id, created);
    }
    for (new_link_id, compute_id, endpoints) in &remote_link_mirrors {
        if !remote_computes.contains(compute_id) {
            remote_computes.push(compute_id.clone());
        }
        if let Err(error) = super::super::remote_compute::create_remote_link_mirror(
            &state,
            &new_id,
            compute_id,
            new_link_id,
            endpoints,
            Some(&name),
        )
        .await
        {
            let rollback = super::super::remote_compute::rollback_remote_projects(
                &state,
                &new_id,
                &remote_computes,
            )
            .await;
            return Err(super::super::remote_compute::with_rollback_failure(
                error,
                rollback,
                "remote mirror project rollback",
            ));
        }
    }
    let tx_result: Result<crate::storage::ProjectEvent, ApiError> = async {
        let mut tx = state.store.begin_write().await?;
        sqlx::query("INSERT INTO projects(project_id,name,status,project_json) VALUES(?,?,?,?)")
            .bind(&new_id)
            .bind(&name)
            .bind("opened")
            .bind(serde_json::to_string(&new_project).map_err(internal_json_error)?)
            .execute(&mut *tx)
            .await?;
        for row in rows {
            let kind: String = row.get("kind");
            let old_id: String = row.get("object_id");
            let mut object = if kind == "node" {
                prepared_nodes
                    .remove(&old_id)
                    .expect("every node row was prepared before insertion")
            } else {
                decode_json(row.get("object_json"))?
            };
            let new_object_id = ids[&old_id].clone();
            let id_key = match kind.as_str() {
                "node" => "node_id",
                "link" => "link_id",
                _ => "drawing_id",
            };
            object[id_key] = json!(new_object_id);
            object["project_id"] = json!(new_id);
            if kind == "link" {
                if let Some(nodes) = object["nodes"].as_array_mut() {
                    for endpoint in nodes {
                        if let Some(id) = endpoint
                            .get("node_id")
                            .and_then(Value::as_str)
                            .and_then(|id| ids.get(id))
                        {
                            endpoint["node_id"] = json!(id);
                        }
                    }
                    strip_link_runtime_fields(&mut object);
                }
                if let Some(compute_id) = remote_link_computes.get(&new_object_id) {
                    object["remote_compute_id"] = json!(compute_id);
                }
            }
            if kind == "node" {
                sqlx::query("INSERT INTO node_files(project_id,node_id,file_path,contents) SELECT ?,?,file_path,contents FROM node_files WHERE project_id=? AND node_id=?")
                    .bind(&new_id).bind(&new_object_id).bind(&pid).bind(&old_id)
                    .execute(&mut *tx).await?;
            }
            let obj_name = object
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned);
            sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)").bind(&new_id).bind(&kind).bind(&new_object_id).bind(obj_name).bind(serde_json::to_string(&object).map_err(internal_json_error)?).execute(&mut *tx).await?;
            if kind == "link" {
                store_link_endpoints_in_tx(&mut tx, &new_id, &new_object_id, &object).await?;
            }
        }
        sqlx::query("INSERT INTO project_files(project_id,file_path,contents) SELECT ?,file_path,contents FROM project_files WHERE project_id=?")
            .bind(&new_id).bind(&pid).execute(&mut *tx).await?;
        let event = Store::append_event(&mut tx, &new_id, "project.created", &new_project).await?;
        tx.commit().await?;
        Ok(event)
    }
    .await;
    let event = match tx_result {
        Ok(event) => event,
        Err(error) => {
            if !remote_computes.is_empty() {
                let rollback = super::super::remote_compute::rollback_remote_projects(
                    &state,
                    &new_id,
                    &remote_computes,
                )
                .await;
                return Err(super::super::remote_compute::with_rollback_failure(
                    error,
                    rollback,
                    "remote mirror project rollback",
                ));
            }
            return Err(error);
        }
    };
    state.store.publish(event);
    for (old_node, new_node) in &node_copies {
        copy_project_node_runtime_data(&pid, &new_id, old_node, new_node).await?;
    }
    Ok((StatusCode::CREATED, Json(new_project)).into_response())
}

/// Copies one node's runtime directory from the source project into the duplicated project.
async fn copy_project_node_runtime_data(
    source_project: &str,
    new_project: &str,
    source_node: &str,
    new_node: &str,
) -> Result<(), ApiError> {
    let data = crate::image_paths::instance_data_directory();
    for kind in snapshots::RUNTIME_KINDS {
        let source = data.join(kind).join(source_project).join(source_node);
        if !tokio::fs::metadata(&source)
            .await
            .is_ok_and(|meta| meta.is_dir())
        {
            continue;
        }
        let target = data.join(kind).join(new_project).join(new_node);
        if let Some(parent) = target.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        snapshots::copy_tree(&source, &target).await?;
        node_resources::clean_copied_runtime_dir(&target, source_node, new_node).await;
    }
    Ok(())
}

/// Move `<node_type>/<old node id>/<path>` entries out of the project files and key them by the
/// node's new id, so per-node files survive the id regeneration on import.
fn split_imported_node_files(
    project_files: Vec<(String, Vec<u8>)>,
    node_id_map: &HashMap<String, String>,
) -> (Vec<(String, Vec<u8>)>, Vec<(String, String, Vec<u8>)>) {
    let mut plain = Vec::new();
    let mut per_node = Vec::new();
    for (path, contents) in project_files {
        let mut parts = path.splitn(3, '/');
        let (kind, old_id, rest) = (parts.next(), parts.next(), parts.next());
        match (kind, old_id.and_then(|id| node_id_map.get(id)), rest) {
            (Some("docker" | "qemu" | "vpcs" | "dynamips"), Some(new_id), Some(rest))
                if !rest.is_empty() =>
            {
                per_node.push((new_id.clone(), rest.to_owned(), contents));
            }
            _ => plain.push((path, contents)),
        }
    }
    (plain, per_node)
}
