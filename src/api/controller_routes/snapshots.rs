use super::*;

pub(super) async fn create_snapshot(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let pid = project_id.to_string();
    let name = required_string(
        body.as_object()
            .ok_or_else(|| ApiError::bad_request("snapshot body must be an object"))?,
        "name",
    )?
    .to_owned();
    ensure_project_exists_pool(state.store.pool(), &pid).await?;
    // A node must not start while its disks are being copied.
    let _project_lock = state.lock_project_operations(&pid).await;
    let project = fetch_project(state.store.pool(), &pid).await?;
    let mut objects = Vec::new();
    for kind in ["node", "link", "drawing"] {
        for item in list_objects(state.store.pool(), &pid, kind).await?.0 {
            objects.push(json!({"kind":kind,"value":item}));
        }
    }
    let id = Uuid::new_v4().to_string();
    let project_files = sqlx::query("SELECT file_path, contents FROM project_files WHERE project_id=? ORDER BY file_path")
        .bind(&pid).fetch_all(state.store.pool()).await?.into_iter()
        .map(|row| json!({"path": row.get::<String,_>("file_path"), "contents": row.get::<Vec<u8>,_>("contents")})).collect::<Vec<_>>();
    let node_files = sqlx::query("SELECT node_id, file_path, contents FROM node_files WHERE project_id=? ORDER BY node_id,file_path")
        .bind(&pid).fetch_all(state.store.pool()).await?.into_iter()
        .map(|row| json!({"node_id": row.get::<String,_>("node_id"), "path": row.get::<String,_>("file_path"), "contents": row.get::<Vec<u8>,_>("contents")})).collect::<Vec<_>>();
    let snapshot = json!({"project":project,"objects":objects,"project_files":project_files,"node_files":node_files});
    let description = body["description"].as_str().unwrap_or("");
    let runtime_dirs = existing_runtime_kinds_for_duplicate(&pid).await;
    if !runtime_dirs.is_empty() {
        ensure_nodes_stopped_for_runtime_data(&state, &pid).await?;
    }
    let runtime_dirs = copy_runtime_data_to_snapshot(&pid, &id).await?;
    let snapshot = {
        let mut snapshot = snapshot;
        snapshot["runtime_dirs"] = json!(runtime_dirs);
        snapshot
    };
    sqlx::query("INSERT INTO project_snapshots(snapshot_id,project_id,name,description,topology_json) VALUES(?,?,?,?,?)").bind(&id).bind(&pid).bind(&name).bind(description).bind(serde_json::to_string(&snapshot).map_err(internal_json_error)?).execute(state.store.pool()).await?;
    let row=sqlx::query("SELECT strftime('%s',created_at) AS epoch, created_at FROM project_snapshots WHERE snapshot_id=?").bind(&id).fetch_one(state.store.pool()).await?;
    let answer = json!({"snapshot_id":id,"project_id":pid,"name":name,"description":description,"filename":format!("{id}.snapshot"),"created_at":row.get::<String,_>("epoch").parse::<i64>().unwrap_or(0),"created":date_time(row.get::<String,_>("created_at"))});
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}
pub(super) async fn list_snapshots(
    State(state): State<AppState>,
    AxumPath(project_id): AxumPath<Uuid>,
) -> Result<Json<Vec<Value>>, ApiError> {
    let pid = project_id.to_string();
    ensure_project_exists_pool(state.store.pool(), &pid).await?;
    let rows=sqlx::query("SELECT snapshot_id,name,description,created_at,strftime('%s',created_at) AS epoch FROM project_snapshots WHERE project_id=? ORDER BY created_at,name").bind(&pid).fetch_all(state.store.pool()).await?;
    Ok(Json(rows.into_iter().map(|r|{let id:String=r.get("snapshot_id");json!({"snapshot_id":id,"project_id":pid,"name":r.get::<String,_>("name"),"description":r.get::<String,_>("description"),"filename":format!("{id}.snapshot"),"created_at":r.get::<String,_>("epoch").parse::<i64>().unwrap_or(0),"created":date_time(r.get::<String,_>("created_at"))})}).collect()))
}

fn date_time(timestamp: String) -> String {
    if timestamp.ends_with('Z') || timestamp.contains('+') { timestamp } else { format!("{}Z", timestamp.replace(' ', "T")) }
}
/// GNS3 `PUT /projects/{id}/snapshots/{id}`: edits the description.
pub(super) async fn update_snapshot(
    State(state): State<AppState>,
    AxumPath((project_id, snapshot_id)): AxumPath<(Uuid, Uuid)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let description = match body.get("description") {
        Some(Value::String(text)) => text.as_str(),
        Some(Value::Null) | None => "",
        Some(_) => return Err(ApiError::bad_request("description must be text")),
    };
    let pid = project_id.to_string();
    let result = sqlx::query("UPDATE project_snapshots SET description=? WHERE project_id=? AND snapshot_id=?")
        .bind(description)
        .bind(&pid)
        .bind(snapshot_id.to_string())
        .execute(state.store.pool())
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("Snapshot does not exist"));
    }
    let snapshots = list_snapshots(State(state), AxumPath(project_id)).await?.0;
    let id = snapshot_id.to_string();
    snapshots
        .into_iter()
        .find(|snapshot| snapshot["snapshot_id"] == id.as_str())
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Snapshot does not exist"))
}
pub(super) async fn delete_snapshot(
    State(state): State<AppState>,
    AxumPath((project_id, snapshot_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let result = sqlx::query("DELETE FROM project_snapshots WHERE project_id=? AND snapshot_id=?")
        .bind(project_id.to_string())
        .bind(snapshot_id.to_string())
        .execute(state.store.pool())
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("Snapshot does not exist"));
    }
    let _ = tokio::fs::remove_dir_all(snapshot_runtime_root(&project_id.to_string(), &snapshot_id.to_string())).await;
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn restore_snapshot(
    State(state): State<AppState>,
    AxumPath((project_id, snapshot_id)): AxumPath<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let pid = project_id.to_string();
    let _project_lock = state.lock_project_operations(&pid).await;
    let row = sqlx::query(
        "SELECT topology_json FROM project_snapshots WHERE project_id=? AND snapshot_id=?",
    )
    .bind(&pid)
    .bind(snapshot_id.to_string())
    .fetch_optional(state.store.pool())
    .await?
    .ok_or_else(|| ApiError::not_found("Snapshot does not exist"))?;
    let mut snapshot = decode_json(row.get("topology_json"))?;
    // Match project import/duplication: only a super administrator may restore
    // saved host-interface grants. Strip them before validation so a
    // non-superadmin cannot resurrect a previously authorized grant.
    if !crate::api::auth::caller_is_superadmin()
        && let Some(items) = snapshot["objects"].as_array_mut()
    {
        for item in items {
            if item["kind"].as_str() != Some("node") {
                continue;
            }
            if let Some(value) = item["value"].as_object_mut() {
                value.remove("allow_host_interfaces");
            }
        }
    }
    // Apply the same host-interface policy as live writes before touching any
    // project rows or runtime files, so a violating restore is rejected whole.
    if let Some(items) = snapshot["objects"].as_array() {
        for item in items {
            if item["kind"].as_str() != Some("node") {
                continue;
            }
            let value = item["value"].clone();
            // Remote Cloud/NAT nodes are skipped by the shared validation helper:
            // their host validates its own interfaces.
            state
                .validate_host_interfaces(&value)
                .map_err(ApiError::bad_request)?;
        }
    }
    let runtime_dirs: Vec<String> = snapshot["runtime_dirs"]
        .as_array()
        .map(|dirs| dirs.iter().filter_map(|d| d.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    if !runtime_dirs.is_empty() {
        ensure_nodes_stopped_for_runtime_data(&state, &pid).await?;
    }
    let mut runtime_restore = if !runtime_dirs.is_empty() {
        Some(restore_runtime_data_from_snapshot(&pid, &snapshot_id.to_string(), &runtime_dirs).await?)
    } else { None };
    let mut tx = state.store.begin_write().await?;
    sqlx::query("DELETE FROM project_files WHERE project_id=?").bind(&pid).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM node_files WHERE project_id=?").bind(&pid).execute(&mut *tx).await?;
    if let Some(files) = snapshot["project_files"].as_array() {
        for file in files {
            sqlx::query("INSERT INTO project_files(project_id,file_path,contents) VALUES(?,?,?)")
                .bind(&pid).bind(file["path"].as_str().unwrap_or_default())
                .bind(file["contents"].as_array().map(|bytes| bytes.iter().filter_map(Value::as_u64).map(|b| b as u8).collect::<Vec<_>>()).unwrap_or_default())
                .execute(&mut *tx).await?;
        }
    }
    sqlx::query("DELETE FROM link_endpoints WHERE project_id=?")
        .bind(&pid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM topology_objects WHERE project_id=?")
        .bind(&pid)
        .execute(&mut *tx)
        .await?;
    if let Some(items) = snapshot["objects"].as_array() {
        for item in items {
            let kind = item["kind"].as_str().unwrap_or("");
            let mut value = item["value"].clone();
            if kind == "node" {
                value["status"] = json!("stopped");
            }
            let key = match kind {
                "node" => "node_id",
                "link" => "link_id",
                "drawing" => "drawing_id",
                _ => continue,
            };
            let id = value[key]
                .as_str()
                .ok_or_else(|| ApiError::bad_request("snapshot object has no ID"))?
                .to_owned();
            let name = value.get("name").and_then(Value::as_str).map(str::to_owned);
            sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)").bind(&pid).bind(kind).bind(&id).bind(name).bind(serde_json::to_string(&value).map_err(internal_json_error)?).execute(&mut *tx).await?;
            if kind == "link" {
                store_link_endpoints_in_tx(&mut tx, &pid, &id, &value).await?;
            }
        }
    }
    // Node files reference topology objects with ON DELETE CASCADE, so restore
    // them only after the snapshot's nodes have been recreated above.
    if let Some(files) = snapshot["node_files"].as_array() {
        for file in files {
            sqlx::query("INSERT INTO node_files(project_id,node_id,file_path,contents) VALUES(?,?,?,?)")
                .bind(&pid).bind(file["node_id"].as_str().unwrap_or_default()).bind(file["path"].as_str().unwrap_or_default())
                .bind(file["contents"].as_array().map(|bytes| bytes.iter().filter_map(Value::as_u64).map(|b| b as u8).collect::<Vec<_>>()).unwrap_or_default())
                .execute(&mut *tx).await?;
        }
    }
    let mut project = snapshot["project"].clone();
    project["project_id"] = json!(pid);
    let name = project["name"].as_str().unwrap_or("Project").to_owned();
    let status = project["status"].as_str().unwrap_or("opened").to_owned();
    sqlx::query("UPDATE projects SET name=?,status=?,project_json=? WHERE project_id=?")
        .bind(name)
        .bind(status)
        .bind(serde_json::to_string(&project).map_err(internal_json_error)?)
        .bind(&pid)
        .execute(&mut *tx)
        .await?;
    let event = Store::append_event(&mut tx, &pid, "snapshot.restored", &project).await?;
    tx.commit().await?;
    if let Some(restore) = runtime_restore.take() { restore.commit().await; }
    state.store.publish(event);
    Ok(Json(project))
}

pub(super) const RUNTIME_KINDS: [&str; 3] = ["qemu", "vpcs", "dynamips"];

fn snapshot_runtime_root(project_id: &str, snapshot_id: &str) -> std::path::PathBuf {
    crate::image_paths::instance_data_directory()
        .join("snapshots")
        .join(project_id)
        .join(snapshot_id)
}

pub(super) async fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> Result<(), ApiError> {
    if let Some(parent) = to.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(snapshot_io_error)?;
    }
    // cp keeps sparse qcow2 files cheap and uses reflinks where the filesystem supports them.
    let status = tokio::process::Command::new("cp")
        .args(["-a", "--reflink=auto", "--"])
        .arg(from)
        .arg(to)
        .status()
        .await
        .map_err(snapshot_io_error)?;
    if status.success() {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("could not copy {} for the snapshot", from.display()),
        ))
    }
}

fn snapshot_io_error(error: std::io::Error) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

/// Copies the per-node runtime directories (qcow2 overlays, nvram, startup configs) of a
/// project into the snapshot store and returns the kinds that were copied.
async fn copy_runtime_data_to_snapshot(
    project_id: &str,
    snapshot_id: &str,
) -> Result<Vec<String>, ApiError> {
    let data = crate::image_paths::instance_data_directory();
    let target = snapshot_runtime_root(project_id, snapshot_id);
    let mut copied = Vec::new();
    for kind in RUNTIME_KINDS {
        let source = data.join(kind).join(project_id);
        if tokio::fs::metadata(&source).await.is_ok_and(|meta| meta.is_dir()) {
            copy_tree(&source, &target.join(kind)).await?;
            copied.push(kind.to_owned());
        }
    }
    Ok(copied)
}

fn runtime_sibling(path: &std::path::Path, suffix: &str, id: &str) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{suffix}-{id}"));
    path.with_file_name(name)
}

struct RuntimeRestore { pairs: Vec<(std::path::PathBuf, Option<std::path::PathBuf>)> }
impl RuntimeRestore {
    async fn rollback(mut self) {
        for (live, backup) in std::mem::take(&mut self.pairs).into_iter().rev() {
            if let Some(backup) = backup {
                let _ = tokio::fs::remove_dir_all(&live).await;
                let _ = tokio::fs::rename(backup, live).await;
            } else { let _ = tokio::fs::remove_dir_all(live).await; }
        }
    }
    async fn commit(mut self) {
        let pairs = std::mem::take(&mut self.pairs);
        for (_, backup) in pairs { if let Some(path) = backup { let _ = tokio::fs::remove_dir_all(path).await; } }
    }
}
impl Drop for RuntimeRestore {
    fn drop(&mut self) {
        let pairs = std::mem::take(&mut self.pairs);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                for (live, backup) in pairs.into_iter().rev() {
                    if let Some(backup) = backup {
                        let _ = tokio::fs::remove_dir_all(&live).await;
                        let _ = tokio::fs::rename(backup, live).await;
                    } else { let _ = tokio::fs::remove_dir_all(live).await; }
                }
            });
        }
    }
}

pub(super) async fn existing_runtime_kinds_for_duplicate(project_id: &str) -> Vec<String> {
    let data = crate::image_paths::instance_data_directory();
    let mut kinds = Vec::new();
    for kind in RUNTIME_KINDS {
        if tokio::fs::metadata(data.join(kind).join(project_id)).await.is_ok_and(|m| m.is_dir()) { kinds.push(kind.to_owned()); }
    }
    kinds
}

pub(super) async fn ensure_nodes_stopped_for_runtime_data(state: &AppState, project_id: &str) -> Result<(), ApiError> {
    let running: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node' AND COALESCE(json_extract(object_json,'$.node_type'),'') NOT IN ('ethernet_switch','ethernet_hub','cloud','nat') AND COALESCE(json_extract(object_json,'$.status'),'stopped') != 'stopped'")
        .bind(project_id).fetch_one(state.store.pool()).await?;
    if running > 0 { return Err(ApiError::conflict("Stop all nodes of the project before creating or restoring a snapshot or duplicating it")); }
    Ok(())
}

async fn restore_runtime_data_from_snapshot(
    project_id: &str,
    snapshot_id: &str,
    kinds: &[String],
) -> Result<RuntimeRestore, ApiError> {
    let data = crate::image_paths::instance_data_directory();
    let root = snapshot_runtime_root(project_id, snapshot_id);
    let mut directories = Vec::new();
    for kind in kinds.iter().filter(|kind| RUNTIME_KINDS.contains(&kind.as_str())) {
        let saved = root.join(kind);
        if tokio::fs::metadata(&saved).await.is_err() {
            return Err(ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("snapshot data for {kind} is missing on disk"),
            ));
        }
        directories.push((saved, data.join(kind).join(project_id)));
    }
    replace_directories(&directories).await
}

/// Replaces each live directory with a copy of its saved one. Every copy is made
/// before any live directory is touched, and the returned guard keeps the old
/// ones until it is committed.
async fn replace_directories(
    directories: &[(std::path::PathBuf, std::path::PathBuf)],
) -> Result<RuntimeRestore, ApiError> {
    let id = Uuid::new_v4().to_string();
    let mut staged = Vec::new();
    for (saved, live) in directories {
        let temporary = runtime_sibling(live, "restore", &id);
        if let Err(error) = copy_tree(saved, &temporary).await {
            staged.push(temporary);
            for path in &staged { let _ = tokio::fs::remove_dir_all(path).await; }
            return Err(error);
        }
        staged.push(temporary);
    }
    let mut pairs = Vec::new();
    for ((_, live), temporary) in directories.iter().zip(&staged) {
        let backup = runtime_sibling(live, "backup", &id);
        let had_live = tokio::fs::metadata(live).await.is_ok();
        let moved = async {
            if had_live {
                tokio::fs::rename(live, &backup).await?;
            }
            if let Err(error) = tokio::fs::rename(temporary, live).await {
                if had_live {
                    let _ = tokio::fs::rename(&backup, live).await;
                }
                return Err(error);
            }
            Ok::<(), std::io::Error>(())
        }
        .await;
        if let Err(error) = moved {
            RuntimeRestore { pairs }.rollback().await;
            for path in &staged { let _ = tokio::fs::remove_dir_all(path).await; }
            return Err(snapshot_io_error(error));
        }
        pairs.push((live.clone(), had_live.then_some(backup)));
    }
    Ok(RuntimeRestore { pairs })
}

#[cfg(test)]
mod restore_tests {
    use super::*;

    async fn directory(root: &std::path::Path, name: &str, contents: &str) -> std::path::PathBuf {
        let path = root.join(name);
        tokio::fs::create_dir_all(&path).await.unwrap();
        tokio::fs::write(path.join("disk"), contents).await.unwrap();
        path
    }

    async fn disk(path: &std::path::Path) -> String {
        tokio::fs::read_to_string(path.join("disk")).await.unwrap()
    }

    #[tokio::test]
    async fn failed_copy_leaves_every_live_directory_untouched() {
        let root = tempfile::TempDir::new().unwrap();
        let live_a = directory(root.path(), "live-a", "current a").await;
        let live_b = directory(root.path(), "live-b", "current b").await;
        let saved_a = directory(root.path(), "saved-a", "saved a").await;
        let missing = root.path().join("saved-b-missing");
        let result = replace_directories(&[(saved_a, live_a.clone()), (missing, live_b.clone())]).await;
        assert!(result.is_err());
        assert_eq!(disk(&live_a).await, "current a");
        assert_eq!(disk(&live_b).await, "current b");
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 3);
    }

    #[tokio::test]
    async fn restored_directory_can_be_rolled_back_or_committed() {
        let root = tempfile::TempDir::new().unwrap();
        let live = directory(root.path(), "live", "current").await;
        let saved = directory(root.path(), "saved", "saved").await;
        let guard = replace_directories(&[(saved.clone(), live.clone())]).await.unwrap();
        assert_eq!(disk(&live).await, "saved");
        guard.rollback().await;
        assert_eq!(disk(&live).await, "current");
        replace_directories(&[(saved, live.clone())]).await.unwrap().commit().await;
        assert_eq!(disk(&live).await, "saved");
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn running_nodes_block_disk_copies_but_builtin_nodes_do_not() {
        let root = tempfile::TempDir::new().unwrap();
        let store = Store::connect(root.path().join("t.sqlite").to_str().unwrap()).await.unwrap();
        let state = AppState::new(store.clone());
        sqlx::query("INSERT INTO projects(project_id,name,status,project_json) VALUES('p','p','opened','{}')")
            .execute(store.pool()).await.unwrap();
        for (id, node_type, expected_ok) in [("a", "cloud", true), ("b", "qemu", false)] {
            let node = json!({"node_type":node_type,"status":"started"});
            sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,object_json) VALUES('p','node',?,?)")
                .bind(id).bind(node.to_string()).execute(store.pool()).await.unwrap();
            let result = ensure_nodes_stopped_for_runtime_data(&state, "p").await;
            assert_eq!(result.is_ok(), expected_ok, "{node_type}");
        }
    }
}
