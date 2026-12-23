use super::*;

pub(super) async fn project_stats(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let project_id = project_id.to_string();
    ensure_project_exists_pool(state.store.pool(), &project_id).await?;
    let mut counts = HashMap::<String, i64>::new();
    for row in sqlx::query(
        "SELECT kind, COUNT(*) AS total FROM topology_objects WHERE project_id = ? GROUP BY kind",
    )
    .bind(&project_id)
    .fetch_all(state.store.pool())
    .await?
    {
        counts.insert(row.get("kind"), row.get("total"));
    }
    let snapshots: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM project_snapshots WHERE project_id = ?")
            .bind(&project_id)
            .fetch_one(state.store.pool())
            .await?;
    Ok(Json(
        json!({"nodes":counts.get("node").copied().unwrap_or(0),"links":counts.get("link").copied().unwrap_or(0),"drawings":counts.get("drawing").copied().unwrap_or(0),"snapshots":snapshots,"markers":0}),
    ))
}

pub(super) async fn project_locked(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
) -> Result<Json<bool>, ApiError> {
    let project = fetch_project(state.store.pool(), &project_id.to_string()).await?;
    Ok(Json(project["locked"].as_bool().unwrap_or(false)))
}
pub(super) async fn lock_project(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
) -> Result<StatusCode, ApiError> {
    set_project_lock(state, project_id, true).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn unlock_project(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
) -> Result<StatusCode, ApiError> {
    set_project_lock(state, project_id, false).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn set_project_lock(
    state: AppState,
    project_id: Uuid,
    locked: bool,
) -> Result<(), ApiError> {
    let pid = project_id.to_string();
    ensure_project_exists_pool(state.store.pool(), &pid).await?;
    // Serialize lock changes with node deletions and with project row
    // writers (snapshot restore, update persistence). Deletion holds this
    // lock from before runtime cleanup until the row is removed, so a
    // lock_project request either waits for deletion to finish or runs first
    // and is observed before any destructive cleanup starts.
    let _deletion_lock = state.lock_project_deletions(&pid).await;
    let _project_lock = state.lock_project_operations(&pid).await;
    let mut tx = state.store.begin_write().await?;
    let row = sqlx::query("SELECT project_json FROM projects WHERE project_id=?")
        .bind(&pid)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("Project does not exist"))?;
    let mut project = decode_json(row.get("project_json"))?;
    project["locked"] = json!(locked);
    sqlx::query("UPDATE projects SET project_json=? WHERE project_id=?")
        .bind(serde_json::to_string(&project).map_err(internal_json_error)?)
        .bind(&pid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE topology_objects SET object_json=json_set(object_json,'$.locked',?) WHERE project_id=? AND kind IN ('node','drawing')").bind(i64::from(locked)).bind(&pid).execute(&mut *tx).await?;
    let event = Store::append_event(&mut tx, &pid, "project.updated", &project).await?;
    tx.commit().await?;
    state.store.publish(event);
    Ok(())
}

pub(super) async fn project_gns3file(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let mut project = raw_project_gns3file(&state, project_id).await?;
    let symbols = template_symbols(&state).await?;
    let custom_symbols = custom_symbol_ids(&state).await?;
    super::gns3_export::convert(
        &mut project,
        &project_id.to_string(),
        super::gns3_export::Target::V3,
        &symbols,
        &custom_symbols,
    );
    Ok(Json(project))
}

/// Project topology as the app stores it, before any edition-specific conversion.
pub(super) async fn raw_project_gns3file(
    state: &AppState,
    project_id: Uuid,
) -> Result<Value, ApiError> {
    let pid = project_id.to_string();
    let project = fetch_project(state.store.pool(), &pid).await?;
    let nodes = list_objects(state.store.pool(), &pid, "node").await?.0;
    let links = list_objects(state.store.pool(), &pid, "link").await?.0;
    let drawings = list_objects(state.store.pool(), &pid, "drawing").await?.0;
    Ok(project_api_to_gns3(project, nodes, links, drawings))
}

pub(super) async fn template_symbols(
    state: &AppState,
) -> Result<HashMap<String, String>, ApiError> {
    let mut symbols: HashMap<String, String> =
        super::super::templates::available_templates(state)
            .await?
            .into_iter()
            .filter_map(|template| {
                Some((
                    template["template_id"].as_str()?.to_owned(),
                    template["symbol"].as_str()?.to_owned(),
                ))
            })
            .collect();
    // User-created templates live in controller_templates and are appended separately by the
    // templates list endpoint. Include them so exported nodes created from those templates keep
    // their template-provided symbol (with uploaded custom-symbol precedence applied in convert).
    let saved = sqlx::query("SELECT template_json FROM controller_templates")
        .fetch_all(state.store.pool())
        .await?;
    for row in saved {
        let template = decode_json(row.get::<String, _>("template_json"))?;
        if let (Some(id), Some(symbol)) = (
            template["template_id"].as_str(),
            template["symbol"].as_str(),
        ) {
            symbols.insert(id.to_owned(), symbol.to_owned());
        }
    }
    Ok(symbols)
}

pub(super) fn project_api_to_gns3(
    mut project: Value,
    nodes: Vec<Value>,
    links: Vec<Value>,
    drawings: Vec<Value>,
) -> Value {
    if let Some(object) = project.as_object_mut() {
        for key in [
            "project_id",
            "nodes",
            "links",
            "drawings",
            "path",
            "status",
            "filename",
        ] {
            object.remove(key);
        }
    }
    let version = project
        .get("version")
        .cloned()
        .unwrap_or_else(|| json!("3.1.0"));
    project["version"] = version;
    project["topology"] = json!({
        "computes": [],
        "nodes": nodes.into_iter().map(api_node_to_gns3).collect::<Vec<_>>(),
        "links": links.into_iter().map(|mut link| {
            strip_link_runtime_fields(&mut link);
            if let Some(object) = link.as_object_mut() {
                object.remove("project_id");
            }
            link
        }).collect::<Vec<_>>(),
        "drawings": drawings.into_iter().map(|mut drawing| {
            if let Some(object) = drawing.as_object_mut() {
                object.remove("project_id");
            }
            drawing
        }).collect::<Vec<_>>()
    });
    strip_project_runtime_fields(&mut project);
    project
}

pub(super) fn api_node_to_gns3(mut node: Value) -> Value {
    strip_node_runtime_fields(&mut node);
    node["status"] = json!("stopped");
    node["compute_id"] = json!("local");
    let mut properties = node
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(object) = node.as_object_mut() {
        object.remove("properties");
        object.remove("project_id");
        object.remove("node_directory");
        object.remove("runtime_node_directory");
        let common = [
            "node_id",
            "node_type",
            "name",
            "compute_id",
            "x",
            "y",
            "z",
            "status",
            "console",
            "console_type",
            "console_auto_start",
            "console_resolution",
            "console_http_port",
            "console_http_path",
            "console_vnc_port",
            "aux",
            "aux_type",
            "custom_adapters",
            "label",
            "symbol",
            "width",
            "height",
            "first_port_name",
            "port_name_format",
            "port_segment_size",
            "tags",
            "locked",
            "template_id",
            "usage",
        ];
        object.retain(|key, value| {
            if common.contains(&key.as_str()) {
                true
            } else {
                properties.insert(key.clone(), value.clone());
                false
            }
        });
        object.insert("properties".into(), Value::Object(properties));
    }
    node
}

pub(super) fn normalize_imported_project(mut project: Value) -> Value {
    if let Some(topology) = project.get("topology").cloned() {
        project["nodes"] = topology.get("nodes").cloned().unwrap_or_else(|| json!([]));
        project["links"] = topology.get("links").cloned().unwrap_or_else(|| json!([]));
        project["drawings"] = topology
            .get("drawings")
            .cloned()
            .unwrap_or_else(|| json!([]));
        project
            .as_object_mut()
            .map(|object| object.remove("topology"));
    }
    if let Some(nodes) = project.get_mut("nodes").and_then(Value::as_array_mut) {
        for node in nodes {
            node["status"] = json!("stopped");
            super::gns3_export::migrate_legacy_custom_adapters(node);
            let properties = node.get("properties").and_then(Value::as_object).cloned();
            if let Some(properties) = properties
                && let Some(node) = node.as_object_mut()
            {
                for (key, value) in properties {
                    node.entry(key).or_insert(value);
                }
                node.insert("properties".into(), json!({}));
            }
        }
    }
    project
}

pub(super) fn package_project_images(
    project: &mut Value,
    qemu_root: &Path,
    dynamips_root: &Path,
) -> Result<Vec<(String, Vec<u8>)>, ApiError> {
    let Some(nodes) = project
        .get_mut("topology")
        .and_then(|topology| topology.get_mut("nodes"))
        .and_then(Value::as_array_mut)
    else {
        return Ok(Vec::new());
    };
    let mut files = Vec::new();
    let mut seen = HashMap::<(String, PathBuf), String>::new();
    let mut archive_names = HashSet::<(String, String)>::new();
    let mut qemu_packaged: Vec<(PathBuf, String, usize)> = Vec::new();
    let mut expanded_size = 0_u64;
    for node in nodes {
        let node_type = node
            .get("node_type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let Some(properties) = node.get_mut("properties").and_then(Value::as_object_mut) else {
            continue;
        };
        let (image_type, archive_directory, image_fields, image_root) = match node_type.as_str() {
            "qemu" => (
                "qemu",
                "QEMU",
                crate::qemu::QEMU_IMAGE_FIELDS,
                qemu_root,
            ),
            "dynamips" => ("dynamips", "IOS", &["image"][..], dynamips_root),
            _ => continue,
        };
        let root = image_root.canonicalize().map_err(|error| {
            ApiError::not_found(format!(
                "Cannot include {image_type} images because image directory '{}' is unavailable: {error}",
                image_root.display()
            ))
        })?;
        for field in image_fields {
            let Some(reference) = properties.get(*field).and_then(Value::as_str) else {
                continue;
            };
            if reference.trim().is_empty() {
                continue;
            }
            let candidate = if Path::new(reference).is_absolute() {
                PathBuf::from(reference)
            } else {
                root.join(reference)
            };
            let source = candidate.canonicalize().map_err(|error| {
                ApiError::not_found(format!(
                    "Cannot include {image_type} image '{reference}': {error}"
                ))
            })?;
            if !source.starts_with(&root) || !source.is_file() {
                return Err(ApiError::bad_request(format!(
                    "Cannot include image '{reference}' outside the configured {image_type} image directory"
                )));
            }
            let file_name = source
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| ApiError::bad_request("Image file name is not valid UTF-8"))?
                .to_owned();
            let key = (image_type.to_owned(), source.clone());
            let archive_name = if let Some(existing) = seen.get(&key) {
                existing.clone()
            } else {
                let archive_name =
                    unique_project_image_name(&file_name, &image_type, &mut archive_names);
                let metadata = std::fs::metadata(&source).map_err(|error| {
                    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("Could not inspect image '{}': {error}", source.display()))
                })?;
                let remaining = MAX_PROJECT_ARCHIVE_FILES_BYTES.saturating_sub(expanded_size);
                if metadata.len() > remaining {
                    return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "Project images exceed the 128 MiB export size limit"));
                }
                let contents = std::fs::read(&source).map_err(|error| {
                    ApiError::new(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Could not read image '{}': {error}", source.display()),
                    )
                })?;
                expanded_size = expanded_size.saturating_add(contents.len() as u64);
                if expanded_size > MAX_PROJECT_ARCHIVE_FILES_BYTES {
                    return Err(ApiError::new(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "Project images exceed the 128 MiB export size limit",
                    ));
                }
                let file_index = files.len();
                files.push((
                    format!("images/{archive_directory}/{archive_name}"),
                    contents,
                ));
                if image_type == "qemu" {
                    qemu_packaged.push((source.clone(), archive_name.clone(), file_index));
                }
                seen.insert(key, archive_name.clone());
                archive_name
            };
            properties.insert((*field).to_owned(), json!(archive_name));
        }
    }
    // A qcow2 backing reference is resolved by QEMU from the image header. Validate every
    // packaged qcow2 header, include backing files that exist beside their child even when no
    // node property names them, and reject collisions/cycles instead of shipping a broken chain.
    if !qemu_packaged.is_empty() {
        let qemu_root_canonical = qemu_root.canonicalize().map_err(|error| {
            ApiError::not_found(format!(
                "Cannot include qemu images because image directory '{}' is unavailable: {error}",
                qemu_root.display()
            ))
        })?;
        let mut backing_edges: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut inspected = 0;
        while inspected < qemu_packaged.len() {
            let (source, archive_name, file_index) = qemu_packaged[inspected].clone();
            inspected += 1;
            let reference = files
                .get(file_index)
                .map(|(_, contents)| crate::qemu::image_file_reference(contents));
            let image_label = source
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&archive_name)
                .to_owned();
            match reference {
                Some(crate::qemu::ImageFileReference::None) | None => {}
                Some(crate::qemu::ImageFileReference::Unsafe) => {
                    return Err(ApiError::bad_request(format!(
                        "Cannot package QEMU image '{image_label}': its header contains an unsafe backing or external data-file reference"
                    )));
                }
                Some(crate::qemu::ImageFileReference::Backing(backing_name)) => {
                    if !super::archive::is_simple_qcow2_backing_name(&backing_name) {
                        return Err(ApiError::bad_request(format!(
                            "Cannot package QEMU image '{image_label}': its backing file '{backing_name}' must be a simple file name inside the QEMU image directory; rebase the image with `qemu-img rebase -u -b <basename>` onto a base in the QEMU image directory, or export without images"
                        )));
                    }
                    let expected_path = source
                        .parent()
                        .map(|parent| parent.join(&backing_name))
                        .ok_or_else(|| {
                            ApiError::bad_request(format!(
                                "Cannot package QEMU image '{image_label}': its backing file '{backing_name}' cannot be resolved"
                            ))
                        })?;
                    let expected_source = expected_path.canonicalize().map_err(|_| {
                        ApiError::bad_request(format!(
                            "Cannot package QEMU image '{image_label}': its backing file '{backing_name}' is missing from the QEMU image directory"
                        ))
                    })?;
                    if !expected_source.starts_with(&qemu_root_canonical)
                        || !expected_source.is_file()
                    {
                        return Err(ApiError::bad_request(format!(
                            "Cannot package QEMU image '{image_label}': its backing file '{backing_name}' is outside the configured QEMU image directory or is not a file"
                        )));
                    }
                    if expected_source == source {
                        return Err(ApiError::bad_request(format!(
                            "Cannot package QEMU image '{image_label}': its backing file '{backing_name}' references itself"
                        )));
                    }
                    let seen_key = ("qemu".to_owned(), expected_source.clone());
                    match seen.get(&seen_key).cloned() {
                        Some(existing_name) if existing_name == backing_name => {}
                        Some(existing_name) => {
                            return Err(ApiError::conflict(format!(
                                "Cannot package QEMU image '{image_label}': its backing file '{backing_name}' collides with a different image and would be packaged as '{existing_name}'; export was rejected to keep the backing reference valid"
                            )));
                        }
                        None => {
                            if archive_names.contains(&("qemu".to_owned(), backing_name.clone())) {
                                let other_source = qemu_packaged
                                    .iter()
                                    .find(|(_, name, _)| name == &backing_name)
                                    .map(|(source, _, _)| source.display().to_string())
                                    .unwrap_or_else(|| "another packaged image".to_owned());
                                return Err(ApiError::conflict(format!(
                                    "Cannot package QEMU image '{image_label}': its backing file '{backing_name}' would be supplied by a different packaged image '{other_source}'; export was rejected to keep the backing reference valid"
                                )));
                            }
                            let metadata = std::fs::metadata(&expected_source).map_err(|error| {
                                ApiError::new(
                                    StatusCode::INTERNAL_SERVER_ERROR,
                                    format!(
                                        "Could not inspect QEMU backing image '{}': {error}",
                                        expected_source.display()
                                    ),
                                )
                            })?;
                            let remaining = MAX_PROJECT_ARCHIVE_FILES_BYTES.saturating_sub(expanded_size);
                            if metadata.len() > remaining {
                                return Err(ApiError::new(
                                    StatusCode::PAYLOAD_TOO_LARGE,
                                    "Project images exceed the 128 MiB export size limit",
                                ));
                            }
                            let contents = std::fs::read(&expected_source).map_err(|error| {
                                ApiError::new(
                                    StatusCode::INTERNAL_SERVER_ERROR,
                                    format!(
                                        "Could not read QEMU backing image '{}': {error}",
                                        expected_source.display()
                                    ),
                                )
                            })?;
                            expanded_size = expanded_size.saturating_add(contents.len() as u64);
                            if expanded_size > MAX_PROJECT_ARCHIVE_FILES_BYTES {
                                return Err(ApiError::new(
                                    StatusCode::PAYLOAD_TOO_LARGE,
                                    "Project images exceed the 128 MiB export size limit",
                                ));
                            }
                            let file_index = files.len();
                            files.push((format!("images/QEMU/{backing_name}"), contents));
                            archive_names.insert(("qemu".to_owned(), backing_name.clone()));
                            seen.insert(seen_key, backing_name.clone());
                            qemu_packaged.push((expected_source.clone(), backing_name.clone(), file_index));
                        }
                    }
                    backing_edges.insert(source, expected_source);
                }
            }
        }
        if let Some(cycle) = super::archive::find_backing_cycle(&backing_edges) {
            let cycle: Vec<String> = cycle
                .iter()
                .map(|source| {
                    source
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("<image>")
                        .to_owned()
                })
                .collect();
            return Err(ApiError::bad_request(format!(
                "Cannot package QEMU images whose backing files form a cycle: {}",
                cycle.join(" -> ")
            )));
        }
    }
    Ok(files)
}

pub(super) fn unique_project_image_name(
    file_name: &str,
    image_type: &str,
    used: &mut HashSet<(String, String)>,
) -> String {
    let key = (image_type.to_owned(), file_name.to_owned());
    if used.insert(key) {
        return file_name.to_owned();
    }
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("image");
    let extension = path.extension().and_then(|value| value.to_str());
    for index in 2..=1000 {
        let candidate = match extension {
            Some(extension) => format!("{stem}-{index}.{extension}"),
            None => format!("{stem}-{index}"),
        };
        if used.insert((image_type.to_owned(), candidate.clone())) {
            return candidate;
        }
    }
    // A topology cannot practically reach this many same-name collisions, but
    // the suffix remains deterministic if it does.
    format!("{}-{}", stem, Uuid::new_v4())
}

pub(super) async fn get_project_file(
    State(state): State<AppState>,
    AxumPath((project_id, file_path)): AxumPath<(Uuid, String)>,
) -> Result<Response, ApiError> {
    let pid = project_id.to_string();
    ensure_project_exists_pool(state.store.pool(), &pid).await?;
    let file = clean_relative_path(&file_path)?;
    let data = sqlx::query("SELECT contents FROM project_files WHERE project_id=? AND file_path=?")
        .bind(pid)
        .bind(file)
        .fetch_optional(state.store.pool())
        .await?
        .ok_or_else(|| ApiError::not_found("Project file does not exist"))?;
    Ok((
        [(header::CONTENT_TYPE, "application/octet-stream")],
        Body::from(data.get::<Vec<u8>, _>("contents")),
    )
        .into_response())
}
pub(super) async fn write_project_file(
    State(state): State<AppState>,
    AxumPath((project_id, file_path)): AxumPath<(Uuid, String)>,
    request: Request,
) -> Result<StatusCode, ApiError> {
    let pid = project_id.to_string();
    ensure_project_exists_pool(state.store.pool(), &pid).await?;
    let file = clean_relative_path(&file_path)?;
    let bytes = to_bytes(request.into_body(), 64 * 1024 * 1024)
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    sqlx::query("INSERT INTO project_files(project_id,file_path,contents) VALUES(?,?,?) ON CONFLICT(project_id,file_path) DO UPDATE SET contents=excluded.contents, updated_at=CURRENT_TIMESTAMP").bind(pid).bind(file).bind(bytes.to_vec()).execute(state.store.pool()).await?;
    Ok(StatusCode::NO_CONTENT)
}
