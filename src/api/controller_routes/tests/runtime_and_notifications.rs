use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::Row;
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};
use tower::ServiceExt;
use uuid::Uuid;

use super::super::{AppState, router};
use crate::storage::Store;

async fn app() -> (axum::Router, TempDir, Store) {
    let dir = TempDir::new().expect("test directory");
    let store = Store::connect(dir.path().join("api.sqlite").to_str().unwrap())
        .await
        .unwrap();
    let state = AppState::new(store.clone()).with_bind_address("127.0.0.1:3182".parse().unwrap());
    (router(state), dir, store)
}

async fn mock_dynamips(commands: Vec<(&'static str, &'static str)>) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        for (expected, response) in commands {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            let mut reader = BufReader::new(read);
            let mut command = String::new();
            reader.read_line(&mut command).await.unwrap();
            assert_eq!(command.trim(), expected);
            write.write_all(response.as_bytes()).await.unwrap();
        }
    });
    port
}

async fn send(
    app: &axum::Router,
    method: Method,
    uri: &str,
    body: Body,
    content_type: Option<&str>,
) -> axum::response::Response {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(value) = content_type {
        builder = builder.header("content-type", value);
    }
    app.clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap()
}

async fn json_body(response: axum::response::Response) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn assert_node_has_no_runtime_state(node: &Value) {
    if let Some(fields) = node.as_object() {
        for key in fields.keys() {
            assert!(
                !key.to_ascii_lowercase().starts_with("runtime_"),
                "{key} was retained"
            );
        }
    }
    for key in [
        "container_id",
        "container_name",
        "container_pid",
        "image_digest",
        "dynamips_id",
        "pid",
        "pid_file",
        "qemu_pid",
        "qmp",
        "qmp_socket",
        "qmp_path",
        "serial",
        "serial_socket",
        "serial_path",
        "overlay",
        "overlay_path",
        "log",
        "log_file",
        "log_path",
        "working_dir",
        "working_directory",
        "hypervisor_port",
        "console",
        "aux",
        "console_host",
        "console_port",
        "aux_port",
        "runtime_overlay",
        "runtime_qmp_socket",
        "runtime_serial_socket",
        "runtime_pid_file",
        "runtime_log_file",
        "runtime_working_dir",
        "runtime_hypervisor_port",
        "runtime_hdb_overlay",
    ] {
        assert!(node.get(key).is_none(), "{key} was retained");
    }
}

async fn websocket_status(app: &axum::Router, uri: &str) -> StatusCode {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        time::{Duration, timeout},
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server_app = app.clone();
    let server = tokio::spawn(async move { axum::serve(listener, server_app).await.unwrap() });
    let mut client = TcpStream::connect(address).await.unwrap();
    client
            .write_all(
                format!(
                    "GET {uri} HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    let mut response = [0_u8; 512];
    let length = timeout(Duration::from_secs(2), client.read(&mut response))
        .await
        .unwrap()
        .unwrap();
    server.abort();
    let first_line = String::from_utf8_lossy(&response[..length]);
    StatusCode::from_u16(
        first_line
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn dynamips_idlepc_routes_use_the_hypervisor_protocol() {
    let dir = TempDir::new().expect("test directory");
    let store = Store::connect(dir.path().join("api.sqlite").to_str().unwrap())
        .await
        .unwrap();
    let image_dir = dir.path().join("ios");
    let state_dir = dir.path().join("dynamips-state");
    std::fs::create_dir_all(&image_dir).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    let image = image_dir.join("router.image");
    std::fs::write(&image, [0x7f, b'E', b'L', b'F', 1, 2, 1, 0]).unwrap();
    let mut state = AppState::new(store.clone());
    state.dynamips =
        crate::dynamips::DynamipsRuntime::with_paths("dynamips", &image_dir, &state_dir);
    let app = router(state);
    let project_id = uuid::Uuid::new_v4();
    let project = send(
        &app,
        Method::POST,
        "/v3/projects",
        Body::from(format!(
            r#"{{"project_id":"{project_id}","name":"IOS lab"}}"#
        )),
        Some("application/json"),
    )
    .await;
    assert_eq!(project.status(), StatusCode::CREATED);

    let proposals_node = uuid::Uuid::new_v4();
    let auto_node = uuid::Uuid::new_v4();
    let proposals_port = mock_dynamips(vec![
        ("vm get_status \"R1\"", "100 2\r\n100-OK\r\n"),
        ("vm set_idle_pc_online \"R1\" 0 0x0", "100-OK\r\n"),
        (
            "vm get_idle_pc_prop \"R1\" 0",
            "100 0x1234abcd 90%\r\n100-OK\r\n",
        ),
        ("vm set_idle_pc_online \"R1\" 0 0x0", "100-OK\r\n"),
    ])
    .await;
    let auto_port = mock_dynamips(vec![
        ("vm get_status \"R2\"", "100 2\r\n100-OK\r\n"),
        ("vm set_idle_pc_online \"R2\" 0 0x0", "100-OK\r\n"),
        (
            "vm get_idle_pc_prop \"R2\" 0",
            "100 0x1234abcd 90%\r\n100-OK\r\n",
        ),
        ("vm set_idle_pc_online \"R2\" 0 0x1234abcd", "100-OK\r\n"),
        ("vm cpu_usage \"R2\" 0", "100 100\r\n100-OK\r\n"),
        ("vm cpu_usage \"R2\" 0", "100 101\r\n100-OK\r\n"),
    ])
    .await;
    for (node_id, name, port) in [
        (proposals_node, "R1", proposals_port),
        (auto_node, "R2", auto_port),
    ] {
        let working_dir = state_dir
            .join(project_id.to_string())
            .join(node_id.to_string());
        std::fs::create_dir_all(&working_dir).unwrap();
        std::fs::write(
            working_dir.join(".dynamips-runtime"),
            format!("{project_id}\n{node_id}\n{port}\n0\n0\n"),
        )
        .unwrap();
        let node = json!({
            "node_id":node_id,
            "project_id":project_id,
            "name":name,
            "node_type":"dynamips",
            "platform":"c7200",
            "slot0":"C7200-IO-FE",
            "image":image.display().to_string(),
            "ram":512,
            "runtime_working_dir":working_dir.display().to_string(),
            "runtime_log_file":working_dir.join("dynamips_stdout.log").display().to_string(),
            "runtime_hypervisor_port":port,
            "status":"started",
            "x":0,
            "y":0,
            "locked":false
        });
        sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)")
                .bind(project_id.to_string())
                .bind("node")
                .bind(node_id.to_string())
                .bind(name)
                .bind(node.to_string())
                .execute(store.pool())
                .await
                .unwrap();
    }

    let proposals = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{project_id}/nodes/{proposals_node}/dynamips/idlepc_proposals"),
        Body::empty(),
        None,
    )
    .await;
    assert_eq!(proposals.status(), StatusCode::OK);
    assert_eq!(json_body(proposals).await, json!(["0x1234abcd 90%"]));

    let auto = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{project_id}/nodes/{auto_node}/dynamips/auto_idlepc"),
        Body::empty(),
        None,
    )
    .await;
    assert_eq!(auto.status(), StatusCode::OK);
    assert_eq!(json_body(auto).await, json!({"idlepc":"0x1234abcd"}));
    let stored_node: String = sqlx::query_scalar(
            "SELECT object_json FROM topology_objects WHERE project_id = ? AND kind = 'node' AND object_id = ?",
        )
        .bind(project_id.to_string())
        .bind(auto_node.to_string())
        .fetch_one(store.pool())
        .await
        .unwrap();
    let stored_node: Value = serde_json::from_str(&stored_node).unwrap();
    assert_eq!(stored_node["idlepc"], "0x1234abcd");
}

#[tokio::test]
async fn project_archive_loading_reads_a_local_gns3_file() {
    let (app, dir, _store) = app().await;
    let path = dir.path().join("local.gns3");
    tokio::fs::write(
        &path,
        r#"{"name":"Loaded lab","nodes":[],"links":[],"drawings":[]}"#,
    )
    .await
    .unwrap();
    let response = send(
        &app,
        Method::POST,
        "/v3/projects/load",
        Body::from(json!({"path":path}).to_string()),
        Some("application/json"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(json_body(response).await["name"], "Loaded lab");
}

#[tokio::test]
async fn controller_and_project_notification_websockets_upgrade_over_http() {
    let (app, _dir, _store) = app().await;
    let response = send(
        &app,
        Method::POST,
        "/v3/projects",
        Body::from(r#"{"name":"WS lab"}"#),
        Some("application/json"),
    )
    .await;
    let project = json_body(response).await;
    let project_id = project["project_id"].as_str().unwrap();
    assert_eq!(
        websocket_status(&app, "/v3/notifications/ws").await,
        StatusCode::SWITCHING_PROTOCOLS
    );
    assert_eq!(
        websocket_status(&app, &format!("/v3/projects/{project_id}/notifications/ws")).await,
        StatusCode::SWITCHING_PROTOCOLS
    );
    assert_eq!(
        websocket_status(
            &app,
            &format!("/v3/projects/{project_id}/notifications/markers/ws")
        )
        .await,
        StatusCode::SWITCHING_PROTOCOLS
    );
}

async fn spawn_dynamips_mock(
    commands: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    set_idlepc_response: &'static str,
) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let log = commands.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                let command = command.trim().to_owned();
                log.lock().unwrap().push(command.clone());
                let response = if command.starts_with("vm get_status ") {
                    "100 0\r\n100-OK\r\n"
                } else if command.starts_with("vm set_idle_pc ") {
                    set_idlepc_response
                } else {
                    "100-OK\r\n"
                };
                let _ = write.write_all(response.as_bytes()).await;
            });
        }
    });
    port
}

fn dynamips_node_json(
    project_id: &str,
    node_id: &str,
    name: &str,
    image: &std::path::Path,
    working_dir: &std::path::Path,
    port: u16,
    idlepc: &str,
) -> Value {
    json!({
        "node_id": node_id,
        "project_id": project_id,
        "name": name,
        "node_type": "dynamips",
        "platform": "c7200",
        "slot0": "C7200-IO-FE",
        "image": image.display().to_string(),
        "ram": 512,
        "nvram": 128,
        "idlepc": idlepc,
        "runtime_working_dir": working_dir.display().to_string(),
        "runtime_log_file": working_dir.join("dynamips_stdout.log").display().to_string(),
        "runtime_hypervisor_port": port,
        "status": "started",
        "x": 1,
        "y": 2,
        "z": 1,
        "locked": false
    })
}

async fn setup_dynamips_route_test(
    port: u16,
) -> (
    axum::Router,
    TempDir,
    Store,
    String,
    String,
    std::path::PathBuf,
) {
    let dir = TempDir::new().expect("test directory");
    let store = Store::connect(dir.path().join("api.sqlite").to_str().unwrap())
        .await
        .unwrap();
    let image_dir = dir.path().join("ios");
    let state_dir = dir.path().join("dynamips-state");
    std::fs::create_dir_all(&image_dir).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    let image = image_dir.join("router.image");
    std::fs::write(&image, [0x7f, b'E', b'L', b'F', 1, 2, 1, 0]).unwrap();
    let mut state = AppState::new(store.clone());
    state.dynamips =
        crate::dynamips::DynamipsRuntime::with_paths("dynamips", &image_dir, &state_dir);
    let app = router(state);
    let (status, project) = request_on_app(
        &app,
        Method::POST,
        "/v3/projects",
        Some(json!({"name": "Dynamips route lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = Uuid::new_v4().to_string();
    let working_dir = state_dir.join(&project_id).join(&node_id);
    std::fs::create_dir_all(&working_dir).unwrap();
    std::fs::write(
        working_dir.join(".dynamips-runtime"),
        format!("{project_id}\n{node_id}\n{port}\n0\n0\n"),
    )
    .unwrap();
    (app, dir, store, project_id, node_id, working_dir)
}

async fn request_on_app(
    app: &axum::Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(value) => {
            builder = builder.header("content-type", "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

#[tokio::test]
async fn generic_put_validates_before_changing_live_dynamips_idlepc_or_runtime() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = spawn_dynamips_mock(log.clone(), "100-OK\r\n").await;
    let (app, _dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = _dir.path().join("ios").join("router.image");
    let node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    let (status, error) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"idlepc": "0x12345678", "name": null})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "idlepc+name: {error}");
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with("vm set_idle_pc ")),
        "rejected idlepc request changed live idlepc: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "R1");
    assert_eq!(stored["idlepc"], "0x11111111");
    assert_eq!(stored["ram"], 512);

    let (status, error) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({
            "ram": 1024,
            "idlepc": "0x12345678",
            "name": null
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "runtime+idlepc+name: {error}");
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with("vm set_idle_pc ")),
        "rejected runtime+idlepc request changed live idlepc: {:?}",
        *log.lock().unwrap()
    );

    let (status, error) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"ram": 1024, "idlepc": "not-a-pointer"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "invalid idlepc format: {error}");
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with("vm set_idle_pc ")),
        "invalid idlepc format changed live idlepc: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["idlepc"], "0x11111111");
    assert_eq!(stored["ram"], 512);

    let (status, updated) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"ram": 1024, "idlepc": "0x12345678"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "valid runtime+idlepc PUT: {updated}");
    assert_eq!(updated["ram"], 1024);
    assert_eq!(updated["idlepc"], "0x12345678");
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|command| command == "vm set_idle_pc \"R1\" 0x12345678"),
        "expected live idlepc command: {:?}",
        *log.lock().unwrap()
    );
}

#[tokio::test]
async fn background_status_reconciler_preserves_successful_generic_put_fields() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log_clone = log.clone();
    tokio::spawn(async move {
        let mut first = Some((seen_tx, release_rx));
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let log = log_clone.clone();
            let paused = first.take();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                let command = command.trim().to_owned();
                log.lock().unwrap().push(command);
                if let Some((seen_tx, release_rx)) = paused {
                    let _ = seen_tx.send(());
                    let _ = release_rx.await;
                }
                let _ = write.write_all(b"100 0\r\n100-OK\r\n").await;
            });
        }
    });

    let dir = TempDir::new().expect("test directory");
    let store = Store::connect(dir.path().join("api.sqlite").to_str().unwrap())
        .await
        .unwrap();
    let image_dir = dir.path().join("ios");
    let state_dir = dir.path().join("dynamips-state");
    std::fs::create_dir_all(&image_dir).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    let image = image_dir.join("router.image");
    std::fs::write(&image, [0x7f, b'E', b'L', b'F', 1, 2, 1, 0]).unwrap();
    let mut state = AppState::new(store.clone());
    state.dynamips =
        crate::dynamips::DynamipsRuntime::with_paths("dynamips", &image_dir, &state_dir);
    let app = router(state.clone());
    let (status, project) = request_on_app(
        &app,
        Method::POST,
        "/v3/projects",
        Some(json!({"name": "Reconciler route lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = Uuid::new_v4().to_string();
    let working_dir = state_dir.join(&project_id).join(&node_id);
    std::fs::create_dir_all(&working_dir).unwrap();
    std::fs::write(
        working_dir.join(".dynamips-runtime"),
        format!("{project_id}\n{node_id}\n{port}\n0\n0\n"),
    )
    .unwrap();
    let node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();

    let reconcile_state = state.clone();
    let reconciler = tokio::spawn(async move {
        reconcile_state.reconcile_node_statuses().await;
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("reconciler reached status check")
        .expect("reconciler status check was started");
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");
    let put_app = app.clone();
    let put_uri = node_uri.clone();
    let put = tokio::spawn(async move {
        request_on_app(
            &put_app,
            Method::PUT,
            &put_uri,
            Some(json!({"x": 42, "y": 43})),
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(
        !put.is_finished(),
        "generic PUT should wait for the project lock held by reconciliation"
    );
    let _ = release_tx.send(());
    tokio::time::timeout(std::time::Duration::from_secs(5), reconciler)
        .await
        .expect("reconciler finished")
        .expect("reconciler task did not panic");
    let (status, updated) = tokio::time::timeout(std::time::Duration::from_secs(5), put)
        .await
        .expect("generic PUT finished after reconciliation")
        .expect("generic PUT task did not panic");
    assert_eq!(status, StatusCode::OK, "generic PUT during reconciliation: {updated}");
    assert_eq!(updated["x"], 42);
    assert_eq!(updated["y"], 43);
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["x"], 42, "reconciler overwrote x: {stored}");
    assert_eq!(stored["y"], 43, "reconciler overwrote y: {stored}");
    assert_eq!(stored["name"], "R1");
    assert_eq!(stored["status"], "stopped");
}

#[tokio::test]
async fn dynamips_runtime_change_rolls_back_when_live_idlepc_fails() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = spawn_dynamips_mock(log.clone(), "200-set_idle_pc rejected\r\n").await;
    let (app, dir, store, project_id, node_id, working_dir) = setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");
    let (status, error) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"ram": 1024, "idlepc": "0x12345678"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "failed idlepc: {error}");
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|command| command == "vm set_idle_pc \"R1\" 0x12345678"),
        "the mock saw the idlepc command: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored, node, "failed idlepc left a partial runtime update: {stored}");
}

#[tokio::test]
async fn dynamips_invalid_ram_or_nvram_is_rejected_before_idlepc_or_persistence() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = spawn_dynamips_mock(log.clone(), "100-OK\r\n").await;
    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let mut events = store.subscribe();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");
    for (case, body) in [
        ("ram+idlepc", json!({"ram": 4096, "idlepc": "0x12345678"})),
        ("nvram+idlepc", json!({"nvram": 4096, "idlepc": "0x12345678"})),
        ("ram too low", json!({"ram": 64, "idlepc": "0x12345678"})),
        ("nvram too low", json!({"nvram": 32, "idlepc": "0x12345678"})),
        ("ram only", json!({"ram": 4096})),
        ("nvram only", json!({"nvram": 4096})),
    ] {
        let (status, error) = request_on_app(&app, Method::PUT, &node_uri, Some(body)).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{case} should be rejected before persistence: {error}"
        );
    }
    let config_uri = format!("{node_uri}/config");
    for (case, body) in [
        ("config ram", json!({"ram": 4096})),
        ("config nvram", json!({"nvram": 4096})),
    ] {
        let (status, error) = request_on_app(&app, Method::PUT, &config_uri, Some(body)).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{case} should be rejected before persistence: {error}"
        );
    }
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with("vm set_idle_pc ")),
        "invalid runtime candidate changed live idlepc: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored, node, "rejected runtime update changed the stored node: {stored}");
    assert!(
        events.try_recv().is_err(),
        "rejected runtime update published an event"
    );
}

#[tokio::test]
async fn dynamips_live_idlepc_rollback_failure_is_reported() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let set_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let log_clone = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let log = log_clone.clone();
            let set_calls = set_calls.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                let command = command.trim().to_owned();
                log.lock().unwrap().push(command.clone());
                let response = if command.starts_with("vm get_status ") {
                    "100 0\r\n100-OK\r\n"
                } else if command.starts_with("vm set_idle_pc ") {
                    let call = set_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    if call == 1 {
                        "100-OK\r\n"
                    } else {
                        "200-set_idle_pc rollback rejected\r\n"
                    }
                } else {
                    "100-OK\r\n"
                };
                let _ = write.write_all(response.as_bytes()).await;
            });
        }
    });
    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    sqlx::query(
        "CREATE TRIGGER reject_node_updates BEFORE UPDATE ON topology_objects
         BEGIN SELECT RAISE(ABORT, 'forced node update failure'); END;",
    )
    .execute(store.pool())
    .await
    .unwrap();
    let mut events = store.subscribe();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");
    let (status, error) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"idlepc": "0x12345678"})),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "persist failure: {error}");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("could not restore the previous Idle-PC"),
        "rollback failure was not reported: {message}"
    );
    assert!(
        message.contains("rollback rejected"),
        "rollback failure detail was lost: {message}"
    );
    assert_eq!(
        log.lock()
            .unwrap()
            .iter()
            .filter(|command| command.starts_with("vm set_idle_pc "))
            .count(),
        2,
        "expected the new idlepc and one rollback attempt: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored, node, "failed persistence changed the stored node: {stored}");
    assert!(
        events.try_recv().is_err(),
        "failed persistence published an event"
    );
}

#[tokio::test]
async fn status_reconciler_does_not_overwrite_concurrent_start_or_reload() {
    for action in ["start", "reload"] {
        let dir = TempDir::new().expect("test directory");
        let store = Store::connect(dir.path().join("api.sqlite").to_str().unwrap())
            .await
            .unwrap();
        let project_id = Uuid::new_v4().to_string();
        let node_id = Uuid::new_v4().to_string();
        let container_id = "0123456789abcdef";
        let state_dir = dir.path().join("docker-state");
        let state_file = dir.path().join("container-status");
        let gate = dir.path().join("inspect-gate");
        let checking = dir.path().join("inspect-started");
        std::fs::write(&state_file, "exited\n").unwrap();
        std::fs::write(&gate, "hold\n").unwrap();
        let script = dir.path().join("docker-test-double");
        let script_contents = r#"#!/bin/sh
state_file="STATE_FILE"
gate="GATE"
checking="CHECKING"
case "$1" in
  inspect)
    if [ "$2" = "--format" ] && [ "$3" = "{{.State.Status}}" ]; then
      : > "$checking"
      while [ -e "$gate" ]; do sleep 0.02; done
      cat "$state_file"
      exit 0
    fi
    exit 0
    ;;
  start|restart) echo running > "$state_file"; exit 0 ;;
  kill|stop) echo exited > "$state_file"; exit 0 ;;
  *) exit 0 ;;
esac
"#
        .replace("STATE_FILE", &state_file.display().to_string())
        .replace("GATE", &gate.display().to_string())
        .replace("CHECKING", &checking.display().to_string());
        std::fs::write(&script, script_contents).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(state_dir.join("managed-containers")).unwrap();
        std::fs::write(
            state_dir
                .join("managed-containers")
                .join(container_id),
            format!("{project_id}\n{node_id}\n"),
        )
        .unwrap();
        sqlx::query("INSERT INTO projects(project_id,name,status,project_json) VALUES(?,?,?,?)")
            .bind(&project_id)
            .bind("Race lab")
            .bind("opened")
            .bind(json!({"project_id": project_id, "name": "Race lab", "status": "opened"}).to_string())
            .execute(store.pool())
            .await
            .unwrap();
        let node = json!({
            "node_id": node_id,
            "project_id": project_id,
            "name": "D1",
            "node_type": "docker",
            "compute_id": "local",
            "status": "started",
            "container_id": container_id,
            "image": "alpine:latest",
            "image_digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "console_type": "telnet",
            "adapters": 1,
            "memory": 0,
            "cpus": 0,
            "startup_config_content": "",
            "environment": "",
            "extra_hosts": "",
            "extra_volumes": [],
            "extra_configs": [],
            "x": 0,
            "y": 0,
            "z": 1,
            "locked": false
        });
        sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'D1', ?)")
            .bind(&project_id)
            .bind(&node_id)
            .bind(node.to_string())
            .execute(store.pool())
            .await
            .unwrap();
        let mut state = AppState::new(store.clone());
        state.runtime = crate::runtime::DockerRuntime::with_paths(&script, &state_dir);
        state.ubridge = crate::ubridge::UbridgeRuntime::with_paths(
            dir.path().join("missing-ubridge"),
            dir.path().join("ubridge.sock"),
        );
        let app = router(state.clone());
        let reconcile_state = state.clone();
        let reconciler = tokio::spawn(async move {
            reconcile_state.reconcile_node_statuses().await;
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !checking.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "{action}: reconciler did not reach live inspection"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let request_app = app.clone();
        let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}/{action}");
        let request = tokio::spawn(async move {
            request_on_app(&request_app, Method::POST, &node_uri, Some(json!({}))).await
        });
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        assert!(
            !request.is_finished(),
            "{action}: lifecycle request should wait for the project lock"
        );
        std::fs::remove_file(&gate).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), reconciler)
            .await
            .expect("reconciler finished")
            .expect("reconciler task did not panic");
        let (status, updated) = tokio::time::timeout(std::time::Duration::from_secs(5), request)
            .await
            .expect("lifecycle request finished")
            .expect("lifecycle request task did not panic");
        assert_eq!(status, StatusCode::OK, "{action}: {updated}");
        assert_eq!(updated["status"], "started", "{action}: {updated}");
        let stored: Value = serde_json::from_str(
            &sqlx::query_scalar::<_, String>(
                "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
            )
            .bind(&project_id)
            .bind(&node_id)
            .fetch_one(store.pool())
            .await
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            stored["status"], "started",
            "{action}: reconciler overwrote the restarted node status: {stored}"
        );
    }
}


#[tokio::test]
async fn generic_put_rename_with_idlepc_addresses_stored_hypervisor_vm() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = spawn_dynamips_mock(log.clone(), "100-OK\r\n").await;
    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    let (status, updated) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"name": "  R2  ", "idlepc": "0x12345678"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rename+idlepc PUT: {updated}");
    assert_eq!(updated["name"], "R2");
    assert_eq!(updated["idlepc"], "0x12345678");
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|command| command == "vm set_idle_pc \"R1\" 0x12345678"),
        "expected live idlepc command with the stored runtime name: {:?}",
        *log.lock().unwrap()
    );
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with("vm set_idle_pc \"R2\" ")),
        "patched candidate name was sent to the live hypervisor: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "R2");
    assert_eq!(stored["idlepc"], "0x12345678");
    let stored_name: String = sqlx::query_scalar(
        "SELECT name FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(&node_id)
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(stored_name, "R2");

    // A padded rename combined with runtime keys takes the same atomic path
    // and must keep the stored object and name column canonical.
    let (status, updated) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"name": "  R3  ", "ram": 1024})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rename+runtime PUT: {updated}");
    assert_eq!(updated["name"], "R3");
    assert_eq!(updated["ram"], 1024);
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "R3");
    let stored_name: String = sqlx::query_scalar(
        "SELECT name FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(&node_id)
    .fetch_one(store.pool())
    .await
    .unwrap();
    assert_eq!(stored_name, "R3");
}

#[tokio::test]
async fn dynamips_config_idlepc_updates_live_hypervisor_and_stored_value() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = spawn_dynamips_mock(log.clone(), "100-OK\r\n").await;
    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let mut node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    node["status"] = json!("stopped");
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let config_uri = format!("/v3/projects/{project_id}/nodes/{node_id}/config");

    let (status, error) = request_on_app(
        &app,
        Method::PUT,
        &config_uri,
        Some(json!({"idlepc": "not-a-pointer"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "invalid /config idlepc: {error}");
    assert!(
        !log.lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with("vm set_idle_pc ")),
        "invalid /config idlepc reached the hypervisor: {:?}",
        *log.lock().unwrap()
    );

    let (status, configured) = request_on_app(
        &app,
        Method::PUT,
        &config_uri,
        Some(json!({"idlepc": "0x12345678"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "/config idlepc: {configured}");
    assert_eq!(configured["idlepc"], "0x12345678");
    assert_eq!(configured["status"], "stopped");
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|command| command == "vm set_idle_pc \"R1\" 0x12345678"),
        "expected live idlepc command from /config: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["idlepc"], "0x12345678");
}

#[tokio::test]
async fn dynamips_clearing_idlepc_updates_live_hypervisor_via_put_and_config() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = spawn_dynamips_mock(log.clone(), "100-OK\r\n").await;
    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let mut node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    node["status"] = json!("stopped");
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    let (status, cleared) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"idlepc": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear idlepc via PUT: {cleared}");
    assert_eq!(cleared["idlepc"], "");
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|command| command == "vm set_idle_pc \"R1\" 0x0"),
        "clearing idlepc did not reach the live hypervisor: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["idlepc"], "");

    // Restore a stored value and clear it through /config as well.
    let mut restored = stored;
    restored["idlepc"] = json!("0x22222222");
    sqlx::query("UPDATE topology_objects SET object_json=? WHERE project_id=? AND kind='node' AND object_id=?")
        .bind(restored.to_string())
        .bind(&project_id)
        .bind(&node_id)
        .execute(store.pool())
        .await
        .unwrap();
    let config_uri = format!("/v3/projects/{project_id}/nodes/{node_id}/config");
    let (status, cleared) = request_on_app(
        &app,
        Method::PUT,
        &config_uri,
        Some(json!({"idlepc": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "clear idlepc via /config: {cleared}");
    assert_eq!(cleared["idlepc"], "");
    let clear_commands = log
        .lock()
        .unwrap()
        .iter()
        .filter(|command| *command == "vm set_idle_pc \"R1\" 0x0")
        .count();
    assert!(
        clear_commands >= 2,
        "clearing idlepc via /config did not reach the live hypervisor: {:?}",
        *log.lock().unwrap()
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["idlepc"], "");
}

#[tokio::test]
async fn dynamips_atomic_idlepc_preserves_concurrent_lock_and_isolation() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let pause_slot = std::sync::Arc::new(tokio::sync::Mutex::new(Some((seen_tx, release_rx))));
    let log_clone = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let log = log_clone.clone();
            let pause_slot = pause_slot.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                let command = command.trim().to_owned();
                log.lock().unwrap().push(command.clone());
                if command.starts_with("vm set_idle_pc ") {
                    let gate = pause_slot.lock().await.take();
                    if let Some((seen_tx, release_rx)) = gate {
                        let _ = seen_tx.send(());
                        let _ = release_rx.await;
                    }
                }
                let response = if command.starts_with("vm get_status ") {
                    "100 0\r\n100-OK\r\n"
                } else {
                    "100-OK\r\n"
                };
                let _ = write.write_all(response.as_bytes()).await;
            });
        }
    });

    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let mut node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    node["status"] = json!("stopped");
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    let put_app = app.clone();
    let put_uri = node_uri.clone();
    let put = tokio::spawn(async move {
        request_on_app(
            &put_app,
            Method::PUT,
            &put_uri,
            Some(json!({"idlepc": "0x12345678"})),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("set_idle_pc was reached")
        .expect("mock saw set_idle_pc");
    assert!(
        !put.is_finished(),
        "PUT should still wait for the paused set_idle_pc response"
    );

    let (status, _) = request_on_app(
        &app,
        Method::POST,
        &format!("/v3/projects/{project_id}/lock"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "lock project while idlepc awaits");
    let (status, isolated) = request_on_app(
        &app,
        Method::POST,
        &format!("/v3/projects/{project_id}/nodes/{node_id}/isolate"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "isolate node while idlepc awaits: {isolated}");
    let locked_after_toggle = isolated["locked"].clone();
    assert!(
        locked_after_toggle == json!(true) || locked_after_toggle == json!(1),
        "project lock did not reach the node: {isolated}"
    );
    assert_eq!(isolated["isolated"], true);
    assert!(!put.is_finished(), "PUT should not have persisted before set_idle_pc completed");

    let _ = release_tx.send(());
    let (status, updated) = tokio::time::timeout(std::time::Duration::from_secs(5), put)
        .await
        .expect("PUT finished after set_idle_pc release")
        .expect("PUT task did not panic");
    assert_eq!(status, StatusCode::OK, "idlepc PUT during lock/isolate: {updated}");
    assert_eq!(updated["idlepc"], "0x12345678");
    assert_eq!(
        updated["locked"], locked_after_toggle,
        "idlepc update dropped concurrent lock: {updated}"
    );
    assert_eq!(updated["isolated"], true, "idlepc update dropped concurrent isolation: {updated}");
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["idlepc"], "0x12345678");
    assert_eq!(
        stored["locked"], locked_after_toggle,
        "stored row lost concurrent lock: {stored}"
    );
    assert_eq!(stored["isolated"], true, "stored row lost concurrent isolation: {stored}");
}
#[tokio::test]
async fn dynamips_atomic_idlepc_rejects_snapshot_restore_during_live_call() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
    let pause_slot = std::sync::Arc::new(tokio::sync::Mutex::new(Some((seen_tx, release_rx))));
    let log_clone = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let log = log_clone.clone();
            let pause_slot = pause_slot.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                let command = command.trim().to_owned();
                log.lock().unwrap().push(command.clone());
                if command.starts_with("vm set_idle_pc ") {
                    let gate = pause_slot.lock().await.take();
                    if let Some((seen_tx, release_rx)) = gate {
                        let _ = seen_tx.send(());
                        let _ = release_rx.await;
                    }
                }
                let response = if command.starts_with("vm get_status ") {
                    "100 0\r\n100-OK\r\n"
                } else {
                    "100-OK\r\n"
                };
                let _ = write.write_all(response.as_bytes()).await;
            });
        }
    });

    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let mut snapshot_node = dynamips_node_json(
        &project_id,
        &node_id,
        "SnapshotR1",
        &image,
        &working_dir,
        port,
        "0x22222222",
    );
    snapshot_node["status"] = json!("stopped");
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'SnapshotR1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(snapshot_node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let (status, snapshot) = request_on_app(
        &app,
        Method::POST,
        &format!("/v3/projects/{project_id}/snapshots"),
        Some(json!({"name": "Restored router snapshot"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    let mut current_node = snapshot_node;
    current_node["name"] = json!("CurrentR1");
    current_node["idlepc"] = json!("0x11111111");
    sqlx::query("UPDATE topology_objects SET name='CurrentR1', object_json=? WHERE project_id=? AND kind='node' AND object_id=?")
        .bind(current_node.to_string())
        .bind(&project_id)
        .bind(&node_id)
        .execute(store.pool())
        .await
        .unwrap();

    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");
    let put_app = app.clone();
    let put_uri = node_uri.clone();
    let put = tokio::spawn(async move {
        request_on_app(
            &put_app,
            Method::PUT,
            &put_uri,
            Some(json!({"idlepc": "0x12345678"})),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("set_idle_pc was reached")
        .expect("mock saw set_idle_pc");
    let (restore_status, restore_body) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        request_on_app(
            &app,
            Method::POST,
            &format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
            None,
        ),
    )
    .await
    .expect("snapshot restore ran while live Idle-PC call was paused");
    assert_eq!(
        restore_status,
        StatusCode::OK,
        "snapshot restore during live Idle-PC call: {restore_body}"
    );
    let restored_row: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(restored_row["name"], "SnapshotR1");
    assert_eq!(restored_row["idlepc"], "0x22222222");
    let _ = release_tx.send(());
    let (status, error) = tokio::time::timeout(std::time::Duration::from_secs(5), put)
        .await
        .expect("PUT finished after set_idle_pc release")
        .expect("PUT task did not panic");
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "stale Dynamips update must conflict with restored snapshot: {error}"
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "SnapshotR1", "snapshot restore was overwritten: {stored}");
    assert_eq!(stored["idlepc"], "0x22222222", "snapshot restore was overwritten: {stored}");
    let commands = log.lock().unwrap().clone();
    let live_idlepc: Vec<_> = commands
        .iter()
        .filter(|command| command.starts_with("vm set_idle_pc"))
        .collect();
    assert_eq!(
        live_idlepc,
        vec![
            "vm set_idle_pc \"CurrentR1\" 0x12345678",
            "vm set_idle_pc \"CurrentR1\" 0x11111111",
        ],
        "stale live Idle-PC change was not rolled back: {commands:?}"
    );
}

#[tokio::test]
async fn concurrent_auto_idlepc_waits_for_atomic_manual_idlepc_and_agrees_with_live() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let pause_slot = std::sync::Arc::new(tokio::sync::Mutex::new(Some((seen_tx, release_rx))));
    let auto_phase = std::sync::Arc::new(AtomicBool::new(false));
    let log_clone = log.clone();
    let auto_phase_clone = auto_phase.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let log = log_clone.clone();
            let pause_slot = pause_slot.clone();
            let auto_phase = auto_phase_clone.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                let command = command.trim().to_owned();
                log.lock().unwrap().push(command.clone());
                if command.starts_with("vm set_idle_pc ") {
                    let gate = pause_slot.lock().await.take();
                    if let Some((seen_tx, release_rx)) = gate {
                        let _ = seen_tx.send(());
                        let _ = release_rx.await;
                    }
                }
                let response = if command.starts_with("vm get_status ") {
                    if auto_phase.load(Ordering::SeqCst) {
                        "100 2\r\n100-OK\r\n"
                    } else {
                        "100 0\r\n100-OK\r\n"
                    }
                } else if command.starts_with("vm get_idle_pc_prop ") {
                    "100 0x22222222 90%\r\n100-OK\r\n"
                } else if command.starts_with("vm cpu_usage ") {
                    let count = log
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|seen| seen.starts_with("vm cpu_usage "))
                        .count();
                    if count % 2 == 1 {
                        "100 100\r\n100-OK\r\n"
                    } else {
                        "100 101\r\n100-OK\r\n"
                    }
                } else {
                    "100-OK\r\n"
                };
                let _ = write.write_all(response.as_bytes()).await;
            });
        }
    });

    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    let put_app = app.clone();
    let put_uri = node_uri.clone();
    let put = tokio::spawn(async move {
        request_on_app(
            &put_app,
            Method::PUT,
            &put_uri,
            Some(json!({"idlepc": "0x12345678"})),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("set_idle_pc was reached")
        .expect("mock saw set_idle_pc");
    auto_phase.store(true, Ordering::SeqCst);
    assert!(
        !put.is_finished(),
        "manual PUT should wait for the paused set_idle_pc response"
    );

    let auto_app = app.clone();
    let auto_uri = format!("/v3/projects/{project_id}/nodes/{node_id}/dynamips/auto_idlepc");
    let auto = tokio::spawn(async move {
        request_on_app(&auto_app, Method::GET, &auto_uri, None).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert!(
        !auto.is_finished(),
        "auto_idlepc ran while the manual Idle-PC update still held the project lock"
    );
    assert!(
        !log.lock().unwrap().iter().any(|command| {
            command.starts_with("vm get_idle_pc_prop ")
                || command.starts_with("vm set_idle_pc_online ")
        }),
        "auto_idlepc touched the hypervisor before the manual update persisted: {:?}",
        *log.lock().unwrap()
    );

    let _ = release_tx.send(());
    let (status, manual_updated) = tokio::time::timeout(std::time::Duration::from_secs(5), put)
        .await
        .expect("manual PUT finished after release")
        .expect("manual PUT task did not panic");
    assert_eq!(status, StatusCode::OK, "manual idlepc PUT: {manual_updated}");
    assert_eq!(manual_updated["idlepc"], "0x12345678");
    let (status, auto_result) = tokio::time::timeout(std::time::Duration::from_secs(15), auto)
        .await
        .expect("auto_idlepc finished")
        .expect("auto_idlepc task did not panic");
    assert_eq!(status, StatusCode::OK, "auto_idlepc: {auto_result}");
    assert_eq!(auto_result["idlepc"], "0x22222222");

    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["idlepc"], "0x22222222");
    let commands = log.lock().unwrap().clone();
    let last_live = commands
        .iter()
        .rev()
        .find(|command| command.starts_with("vm set_idle_pc"))
        .unwrap_or_else(|| panic!("no live idlepc command in {commands:?}"));
    assert_eq!(
        last_live, "vm set_idle_pc_online \"R1\" 0 0x22222222",
        "stored and live Idle-PC disagree; commands: {commands:?}"
    );
}

#[tokio::test]
async fn nat_mapping_update_rewires_attached_links_with_the_new_interface() {
    use crate::builtin::{HostInterfaceValidation, HostInterfaceValidationInputs};

    let dir = TempDir::new().expect("test directory");
    let store = Store::connect(dir.path().join("api.sqlite").to_str().unwrap())
        .await
        .unwrap();
    let net_root = dir.path().join("host-net");
    for interface in ["lo", "eth-route0", "nat-default0"] {
        std::fs::create_dir_all(net_root.join(interface)).expect("interface fixture exists");
    }
    let validation = HostInterfaceValidation::Fixed(HostInterfaceValidationInputs::new(
        net_root,
        std::collections::HashSet::new(),
        std::collections::HashSet::from(["eth-route0".to_owned()]),
        "nat-default0",
    ));

    let socket = dir.path().join("ubridge.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let commands = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let command_log = commands.clone();
    let ubridge_server = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let command_log = command_log.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                command_log.lock().unwrap().push(command.trim().to_owned());
                let _ = write.write_all(b"100-OK\n").await;
            });
        }
    });
    let fake_daemon = tokio::process::Command::new("sleep")
        .arg("60")
        .kill_on_drop(true)
        .spawn()
        .expect("sleep test double spawns");
    let ubridge = crate::ubridge::UbridgeRuntime::with_test_daemon(
        dir.path().join("unused-ubridge"),
        &socket,
        fake_daemon,
    );
    let mut state = AppState::new(store.clone()).with_host_interface_validation(validation);
    state.ubridge = ubridge.clone();
    let app = router(state);

    let (status, project) = request_on_app(
        &app,
        Method::POST,
        "/v3/projects",
        Some(json!({"name": "NAT rewire lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, nat) = request_on_app(
        &app,
        Method::POST,
        &format!("/v3/projects/{project_id}/nodes"),
        Some(json!({
            "name": "NAT1",
            "node_type": "nat",
            "ports_mapping": [{"type":"ethernet","interface":"nat-default0"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create NAT: {nat}");
    let nat_id = nat["node_id"].as_str().unwrap().to_owned();
    let (status, switch) = request_on_app(
        &app,
        Method::POST,
        &format!("/v3/projects/{project_id}/nodes"),
        Some(json!({"name": "SW1", "node_type": "ethernet_switch"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create switch: {switch}");
    let switch_id = switch["node_id"].as_str().unwrap().to_owned();
    let (status, link) = request_on_app(
        &app,
        Method::POST,
        &format!("/v3/projects/{project_id}/links"),
        Some(json!({
            "nodes": [
                {"node_id": nat_id, "adapter_number": 0, "port_number": 0},
                {"node_id": switch_id, "adapter_number": 0, "port_number": 0}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create NAT link: {link}");
    assert!(
        commands.lock().unwrap().iter().any(|command| {
            command.starts_with("bridge add_nio_linux_raw") && command.contains("\"nat-default0\"")
        }),
        "NAT link did not attach the initial interface: {:?}",
        *commands.lock().unwrap()
    );

    let (status, configured) = request_on_app(
        &app,
        Method::PUT,
        &format!("/v3/projects/{project_id}/nodes/{nat_id}/config"),
        Some(json!({
            "ports_mapping": [{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces": ["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "NAT /config rewire: {configured}");
    assert_eq!(configured["ports_mapping"][0]["interface"], "lo");
    assert_eq!(configured["nat_interface"], "lo");
    {
        let commands = commands.lock().unwrap();
        let last_attach = commands
            .iter()
            .rev()
            .find(|command| command.starts_with("bridge add_nio_linux_raw"))
            .unwrap_or_else(|| panic!("no host interface attach command in {commands:?}"));
        assert!(
            last_attach.contains("\"lo\""),
            "NAT /config did not reattach the link with the new interface: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| command.starts_with("bridge delete ")),
            "NAT /config did not detach the old relay before reattaching: {commands:?}"
        );
    }

    let (status, updated) = request_on_app(
        &app,
        Method::PUT,
        &format!("/v3/projects/{project_id}/nodes/{nat_id}"),
        Some(json!({
            "ports_mapping": [{"type":"ethernet","interface":"nat-default0"}],
            "allow_host_interfaces": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "NAT generic PUT rewire: {updated}");
    assert_eq!(updated["ports_mapping"][0]["interface"], "nat-default0");
    assert_eq!(updated["nat_interface"], "nat-default0");
    {
        let commands = commands.lock().unwrap();
        let last_attach = commands
            .iter()
            .rev()
            .find(|command| command.starts_with("bridge add_nio_linux_raw"))
            .unwrap_or_else(|| panic!("no host interface attach command in {commands:?}"));
        assert!(
            last_attach.contains("\"nat-default0\""),
            "NAT generic PUT did not reattach the link with the new interface: {commands:?}"
        );
    }
    ubridge_server.abort();
    let _ = &dir;
}

#[tokio::test]
async fn dynamips_unchanged_empty_idlepc_on_running_router_is_a_noop() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log_clone = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let log = log_clone.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                let command = command.trim().to_owned();
                log.lock().unwrap().push(command.clone());
                let response = if command.starts_with("vm get_status ") {
                    "100 2\r\n100-OK\r\n"
                } else {
                    "100-OK\r\n"
                };
                let _ = write.write_all(response.as_bytes()).await;
            });
        }
    });
    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let mut node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "",
    );
    node["status"] = json!("started");
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    let (status, renamed) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"name": "Renamed while running", "idlepc": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "running router PUT empty idlepc: {renamed}");
    assert_eq!(renamed["name"], "Renamed while running");
    assert_eq!(renamed["idlepc"], "");
    assert_eq!(renamed["status"], "started");

    let (status, unchanged) = request_on_app(
        &app,
        Method::PUT,
        &node_uri,
        Some(json!({"idlepc": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "running router PUT null idlepc: {unchanged}");
    assert_eq!(unchanged["idlepc"], "");
    assert!(
        !log
            .lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with("vm set_idle_pc")),
        "unchanged empty idlepc reached the hypervisor: {:?}",
        *log.lock().unwrap()
    );
}

#[tokio::test]
async fn dynamips_config_unchanged_empty_idlepc_skips_live_apply() {
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = spawn_dynamips_mock(log.clone(), "100-OK\r\n").await;
    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let mut node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "",
    );
    node["status"] = json!("stopped");
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let config_uri = format!("/v3/projects/{project_id}/nodes/{node_id}/config");
    let (status, configured) = request_on_app(
        &app,
        Method::PUT,
        &config_uri,
        Some(json!({"idlepc": null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "/config unchanged null idlepc: {configured}");
    assert_eq!(configured["idlepc"], "");
    let (status, configured) = request_on_app(
        &app,
        Method::PUT,
        &config_uri,
        Some(json!({"idlepc": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "/config unchanged empty idlepc: {configured}");
    assert_eq!(configured["idlepc"], "");
    assert!(
        !log
            .lock()
            .unwrap()
            .iter()
            .any(|command| command.starts_with("vm set_idle_pc")),
        "unchanged empty /config idlepc reached the hypervisor: {:?}",
        *log.lock().unwrap()
    );
}

#[tokio::test]
async fn auto_idlepc_probe_does_not_hold_the_project_lock() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let pause_slot = std::sync::Arc::new(tokio::sync::Mutex::new(Some((seen_tx, release_rx))));
    let log_clone = log.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let log = log_clone.clone();
            let pause_slot = pause_slot.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut reader = BufReader::new(read);
                let mut command = String::new();
                if reader.read_line(&mut command).await.unwrap_or(0) == 0 {
                    return;
                }
                let command = command.trim().to_owned();
                log.lock().unwrap().push(command.clone());
                if command.starts_with("vm get_idle_pc_prop ") {
                    let gate = pause_slot.lock().await.take();
                    if let Some((seen_tx, release_rx)) = gate {
                        let _ = seen_tx.send(());
                        let _ = release_rx.await;
                    }
                }
                let response = if command.starts_with("vm get_status ") {
                    "100 2\r\n100-OK\r\n"
                } else {
                    "100-OK\r\n"
                };
                let _ = write.write_all(response.as_bytes()).await;
            });
        }
    });
    let (app, dir, store, project_id, node_id, working_dir) =
        setup_dynamips_route_test(port).await;
    let image = dir.path().join("ios").join("router.image");
    let mut node = dynamips_node_json(
        &project_id,
        &node_id,
        "R1",
        &image,
        &working_dir,
        port,
        "0x11111111",
    );
    node["status"] = json!("stopped");
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'R1', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();

    let auto_app = app.clone();
    let auto_uri = format!("/v3/projects/{project_id}/nodes/{node_id}/dynamips/auto_idlepc");
    let auto = tokio::spawn(async move {
        request_on_app(&auto_app, Method::GET, &auto_uri, None).await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("auto_idlepc probe was reached")
        .expect("mock saw auto_idlepc probe");
    assert!(
        !auto.is_finished(),
        "auto_idlepc should still be waiting for the hypervisor probe"
    );
    let (status, snapshot) = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request_on_app(
            &app,
            Method::POST,
            &format!("/v3/projects/{project_id}/snapshots"),
            Some(json!({"name": "While auto_idlepc probes"})),
        ),
    )
    .await
    .expect("unrelated project-locked snapshot waited for the auto_idlepc probe");
    assert_eq!(
        status,
        StatusCode::CREATED,
        "snapshot while auto_idlepc probes: {snapshot}"
    );
    let _ = release_tx.send(());
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), auto)
        .await
        .expect("auto_idlepc finished after probe release");
}
