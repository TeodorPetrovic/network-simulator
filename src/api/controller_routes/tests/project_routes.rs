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
use crate::test_support::{
    CHILD_MARKER_ENV_VARS, VPCS_FIXTURE_ENV, VPCS_FIXTURE_PORT_ENV, VPCS_FIXTURE_READY_ENV,
    VPCS_FIXTURE_VALUE,
};

const VPCS_FIXTURE_TEST: &str = "vpcs::tests::vpcs_console_fixture";

fn vpcs_test_double_script(
    ready_file: &std::path::Path,
    test_binary: &std::path::Path,
) -> String {
    let ready_file = ready_file.to_string_lossy();
    let ready_file = shlex::try_quote(&ready_file).expect("ready file path is shell-quotable");
    let test_binary = test_binary.to_string_lossy();
    let test_binary =
        shlex::try_quote(&test_binary).expect("test executable path is shell-quotable");
    let marker = shlex::try_quote(VPCS_FIXTURE_VALUE).expect("fixture marker is shell-quotable");
    let unset_markers = CHILD_MARKER_ENV_VARS.join(" ");
    format!(
        r#"#!/bin/sh
if [ "$1" = -v ]; then echo 'VPCS version 0.8.5'; exit 0; fi
port=''
while [ $# -gt 0 ]; do case "$1" in -p) port="$2"; shift 2 ;; *) shift ;; esac; done
if [ -z "$port" ]; then
  echo 'VPCS test double requires -p <console-port>' >&2
  exit 1
fi
unset {unset_markers}
ready_file={ready_file}
ready_contents="ready $port"
rm -f "$ready_file" "$ready_file.tmp"
{fixture_env}={marker} {port_env}="$port" {ready_env}="$ready_file" {test_binary} --exact {fixture_test} --nocapture &
child=$!
attempt=0
while [ "$attempt" -lt 100 ]; do
  if [ -f "$ready_file" ] && [ "$(cat "$ready_file")" = "$ready_contents" ]; then
    break
  fi
  if ! kill -0 "$child" 2>/dev/null; then
    wait "$child"
    status=$?
    echo "VPCS fixture test exited before readiness (status $status)" >&2
    if [ "$status" -eq 0 ]; then exit 1; fi
    exit "$status"
  fi
  attempt=$((attempt + 1))
  sleep 0.05
done
if [ "$attempt" -ge 100 ]; then
  kill "$child" 2>/dev/null
  wait "$child" 2>/dev/null
  echo "VPCS fixture test did not become ready" >&2
  exit 1
fi
wait "$child"
status=$?
if [ "$status" -ne 0 ]; then
  echo "VPCS fixture test failed (status $status)" >&2
  exit "$status"
fi
if [ ! -f "$ready_file" ] || [ "$(cat "$ready_file")" != "$ready_contents" ]; then
  echo "VPCS fixture test lost its readiness marker before completing" >&2
  exit 1
fi
exit 0
"#,
        ready_file = ready_file,
        test_binary = test_binary,
        marker = marker,
        unset_markers = unset_markers,
        fixture_env = VPCS_FIXTURE_ENV,
        port_env = VPCS_FIXTURE_PORT_ENV,
        ready_env = VPCS_FIXTURE_READY_ENV,
        fixture_test = VPCS_FIXTURE_TEST,
    )
}

async fn app() -> (axum::Router, TempDir, Store) {
    let dir = TempDir::new().expect("test directory");
    let store = Store::connect(dir.path().join("api.sqlite").to_str().unwrap())
        .await
        .unwrap();
    let test_binary = std::env::current_exe().expect("Rust test executable is available");
    let ready_file = dir.path().join("vpcs-fixture-ready");
    let vpcs_script = vpcs_test_double_script(&ready_file, &test_binary);
    let vpcs_binary = dir.path().join("vpcs-test-double");
    std::fs::write(&vpcs_binary, vpcs_script).expect("write VPCS test double");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&vpcs_binary, std::fs::Permissions::from_mode(0o755))
        .expect("make VPCS test double executable");
    let mut state =
        AppState::new(store.clone()).with_bind_address("127.0.0.1:3182".parse().unwrap());
    state.vpcs = crate::vpcs::VpcsRuntime::with_paths(vpcs_binary, dir.path().join("vpcs-state"));
    (router(state), dir, store)
}

#[test]
fn vpcs_test_double_script_survives_paths_with_apostrophes() {
    use std::{
        io::{Read, Write},
        os::unix::fs::{PermissionsExt, symlink},
        process::Stdio,
        time::{Duration, Instant},
    };

    let directory = TempDir::new().expect("temporary directory with an apostrophe");
    let fixture_dir = directory.path().join("fixture's directory");
    std::fs::create_dir_all(&fixture_dir).unwrap();
    let ready_file = fixture_dir.join("fixture's ready file");
    let test_binary = fixture_dir.join("test's binary");
    symlink(std::env::current_exe().unwrap(), &test_binary).unwrap();
    let vpcs_binary = fixture_dir.join("vpcs's test double");
    std::fs::write(
        &vpcs_binary,
        vpcs_test_double_script(&ready_file, &test_binary),
    )
    .unwrap();
    std::fs::set_permissions(&vpcs_binary, std::fs::Permissions::from_mode(0o755)).unwrap();

    let available = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = available.local_addr().unwrap().port();
    drop(available);

    let mut child = std::process::Command::new(&vpcs_binary)
        .args(["-p", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn VPCS test double in an apostrophe path");
    let ready_contents = format!("ready {port}");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if std::fs::read_to_string(&ready_file).ok().as_deref() == Some(ready_contents.as_str()) {
            break;
        }
        if let Some(status) = child.try_wait().unwrap() {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                let _ = pipe.read_to_string(&mut stderr);
            }
            panic!("VPCS test double exited before readiness ({status}): {stderr}");
        }
        assert!(
            Instant::now() < deadline,
            "VPCS test double did not become ready"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut stream = stream;
    let mut handshake = [0_u8; 12];
    stream.read_exact(&mut handshake).unwrap();
    assert_eq!(
        handshake,
        [255, 253, 1, 255, 251, 1, 255, 253, 3, 255, 251, 3]
    );
    stream
        .write_all(&[255, 251, 1, 255, 253, 1, 255, 251, 3, 255, 253, 3])
        .unwrap();
    stream.write_all(b"quit\r").unwrap();
    drop(stream);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                let _ = pipe.read_to_string(&mut stderr);
            }
            assert!(status.success(), "VPCS test double failed ({status}): {stderr}");
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("VPCS test double did not exit after quit");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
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
async fn project_stats_lock_snapshots_files_export_import_and_duplicate_work_over_http() {
    let (app, _dir, store) = app().await;
    let response = send(
        &app,
        Method::POST,
        "/v3/projects",
        Body::from(r#"{"name":"API parity lab"}"#),
        Some("application/json"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let project = json_body(response).await;
    let id = project["project_id"].as_str().unwrap();
    assert_eq!(
        json_body(
            send(
                &app,
                Method::GET,
                &format!("/v3/projects/{id}/stats"),
                Body::empty(),
                None
            )
            .await
        )
        .await["nodes"],
        0
    );
    assert_eq!(
        json_body(
            send(
                &app,
                Method::GET,
                &format!("/v3/projects/{id}/locked"),
                Body::empty(),
                None
            )
            .await
        )
        .await,
        false
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/lock"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    let project_stream = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{id}/notifications"),
        Body::empty(),
        None,
    )
    .await;
    assert_eq!(project_stream.status(), StatusCode::OK);
    assert_eq!(
        project_stream.headers()["content-type"],
        "application/x-ndjson"
    );
    assert_eq!(
        json_body(
            send(
                &app,
                Method::GET,
                &format!("/v3/projects/{id}/locked"),
                Body::empty(),
                None
            )
            .await
        )
        .await,
        true
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/unlock"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    sqlx::query("INSERT INTO project_files(project_id,file_path,contents) VALUES(?,?,?)")
        .bind(id).bind("snapshot-state.txt").bind(b"saved project state".as_slice())
        .execute(store.pool()).await.unwrap();
    let state_node = json_body(send(&app, Method::POST, &format!("/v3/projects/{id}/nodes"),
        Body::from(r#"{"name":"state node","node_type":"vpcs"}"#), Some("application/json")).await).await;
    let state_node_id = state_node["node_id"].as_str().unwrap();
    sqlx::query("INSERT INTO node_files(project_id,node_id,file_path,contents) VALUES(?,?,?,?)")
        .bind(id).bind(state_node_id).bind("startup.vpc").bind(b"saved node config".as_slice())
        .execute(store.pool()).await.unwrap();
    let snapshot = json_body(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/snapshots"),
            Body::from(r#"{"name":"initial","description":"test"}"#),
            Some("application/json"),
        )
        .await,
    )
    .await;
    assert!(snapshot["created"].as_str().is_some_and(|value| value.contains('T')));
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap();
    assert_eq!(
        json_body(
            send(
                &app,
                Method::GET,
                &format!("/v3/projects/{id}/snapshots"),
                Body::empty(),
                None
            )
            .await
        )
        .await
        .as_array()
        .unwrap()
        .len(),
        1
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/snapshots/{snapshot_id}/restore"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    let restored_project_file: Vec<u8> = sqlx::query_scalar("SELECT contents FROM project_files WHERE project_id=? AND file_path='snapshot-state.txt'")
        .bind(id).fetch_one(store.pool()).await.unwrap();
    let restored_node_file: Vec<u8> = sqlx::query_scalar("SELECT contents FROM node_files WHERE project_id=? AND node_id=? AND file_path='startup.vpc'")
        .bind(id).bind(state_node_id).fetch_one(store.pool()).await.unwrap();
    assert_eq!(restored_project_file, b"saved project state");
    assert_eq!(restored_node_file, b"saved node config");
    assert_eq!(
        send(
            &app,
            Method::DELETE,
            &format!("/v3/projects/{id}/snapshots/{snapshot_id}"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/nodes/start"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/nodes/stop"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/nodes/suspend"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/nodes/reload"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{id}/nodes/console/reset"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    let file_response = send(
        &app,
        Method::POST,
        &format!("/v3/projects/{id}/files/readme.txt"),
        Body::from("lab"),
        None,
    )
    .await;
    assert_eq!(file_response.status(), StatusCode::NO_CONTENT);
    let file = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{id}/files/readme.txt"),
        Body::empty(),
        None,
    )
    .await
    .into_body()
    .collect()
    .await
    .unwrap()
    .to_bytes();
    assert_eq!(&file[..], b"lab");
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/v3/projects/{id}/gns3file"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    let archive = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{id}/export"),
        Body::empty(),
        None,
    )
    .await
    .into_body()
    .collect()
    .await
    .unwrap()
    .to_bytes();
    assert_eq!(&archive[..2], b"PK");
    let new_id = uuid::Uuid::new_v4();
    let response = send(
        &app,
        Method::POST,
        &format!("/v3/projects/{new_id}/import?name=Imported"),
        Body::from(archive),
        Some("application/gns3project"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(json_body(response).await["name"], "Imported");
    let imported_file = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{new_id}/files/readme.txt"),
        Body::empty(),
        None,
    )
    .await
    .into_body()
    .collect()
    .await
    .unwrap()
    .to_bytes();
    assert_eq!(&imported_file[..], b"lab");
    let response = send(
        &app,
        Method::POST,
        &format!("/v3/projects/{id}/duplicate"),
        Body::from(r#"{"name":"Cloned lab"}"#),
        Some("application/json"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(json_body(response).await["name"], "Cloned lab");
}

#[tokio::test]
async fn gns3file_serves_converted_31_topology_matching_export() {
    use std::io::Read;
    let (app, _dir, store) = app().await;
    let project = json_body(
        send(
            &app,
            Method::POST,
            "/v3/projects",
            Body::from(r#"{"name":"Interop lab"}"#),
            Some("application/json"),
        )
        .await,
    )
    .await;
    let id = project["project_id"].as_str().unwrap().to_owned();
    let docker_id = "11111111-1111-1111-1111-111111111111";
    let switch_id = "22222222-2222-2222-2222-222222222222";
    let link_id = "33333333-3333-3333-3333-333333333333";
    let objects = [
        (
            "node",
            docker_id,
            "OVS",
            json!({
                "node_id": docker_id, "project_id": id, "node_type": "docker", "name": "OVS",
                "status": "stopped", "x": 10, "y": 20, "z": 1, "locked": false,
                "compute_id": "local", "image": "openvswitch", "memory": 512, "cpus": 1.0,
                "adapters": 2, "console_http_port": 80, "config_export_password": "secret",
                "aux_type": "ssh", "console_vnc_port": 5900, "usage": "Docker usage note",
                "runtime_overlay": "/tmp/overlay.qcow2", "properties": {}
            }),
        ),
        (
            "node",
            switch_id,
            "SW1",
            json!({
                "node_id": switch_id, "project_id": id, "node_type": "ethernet_switch",
                "name": "SW1", "status": "started", "x": 0, "y": 0, "z": 1,
                "locked": false, "compute_id": "local", "console_type": "none",
                "tags": ["role:switch"], "stp": true, "usage": "Switch usage note",
                "ports_mapping": [{"name": "eth0", "port_number": 0, "type": "access", "vlan": 1}],
                "properties": {}
            }),
        ),
        (
            "link",
            link_id,
            "",
            json!({
                "link_id": link_id, "project_id": id, "link_type": "ethernet",
                "capturing": false, "show_filters_icon": false,
                "markers": {"tcp-syn": {"bpf": "tcp[tcpflags] & tcp-syn != 0", "tag": 7, "enabled": true}},
                "nodes": [
                    {"node_id": docker_id, "adapter_number": 0, "port_number": 1},
                    {"node_id": switch_id, "adapter_number": 0, "port_number": 1}
                ]
            }),
        ),
    ];
    for (kind, object_id, name, object) in objects {
        sqlx::query(
            "INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)",
        )
        .bind(&id)
        .bind(kind)
        .bind(object_id)
        .bind(name)
        .bind(object.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    }

    let file = json_body(
        send(
            &app,
            Method::GET,
            &format!("/v3/projects/{id}/gns3file"),
            Body::empty(),
            None,
        )
        .await,
    )
    .await;
    assert_eq!(file["type"], "topology");
    assert_eq!(file["revision"], 10);
    assert_eq!(file["version"], "3.1.0");
    let nodes = file["topology"]["nodes"].as_array().unwrap();
    let docker_node = nodes
        .iter()
        .find(|node| node["node_id"] == docker_id)
        .unwrap();
    assert_eq!(docker_node["properties"]["memory"], 512);
    assert_eq!(docker_node["properties"]["cpus"], 1.0);
    assert_eq!(docker_node["properties"]["usage"], "Docker usage note");
    assert!(docker_node.get("usage").is_none());
    assert!(docker_node["properties"].get("config_export_password").is_none());
    assert!(docker_node.get("runtime_overlay").is_none());
    assert!(docker_node.get("status").is_none());
    let switch_node = nodes
        .iter()
        .find(|node| node["node_id"] == switch_id)
        .unwrap();
    assert_eq!(switch_node["template_id"], "92a43283-9c7e-5a68-9695-1f05a2e8dd05");
    assert_eq!(
        switch_node["symbol"],
        ":/symbols/ethernet_switch.svg"
    );
    assert_eq!(docker_node["aux_type"], "ssh");
    assert!(docker_node.get("console_vnc_port").is_none());
    assert!(docker_node["properties"].get("console_vnc_port").is_none());
    assert_eq!(switch_node["tags"], json!(["role:switch"]));
    assert_eq!(switch_node["properties"]["stp"], true);
    assert_eq!(switch_node["properties"]["usage"], "Switch usage note");
    assert!(switch_node.get("usage").is_none());
    let link = &file["topology"]["links"][0];
    assert_eq!(link["show_filters_icon"], false);
    assert_eq!(link["markers"]["tcp-syn"]["tag"], 7);
    let endpoint = &file["topology"]["links"][0]["nodes"][0];
    assert_eq!(endpoint["adapter_number"], 1);
    assert_eq!(endpoint["port_number"], 0);

    let read_archive = |bytes: axum::body::Bytes| {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut contents = String::new();
        archive
            .by_name("project.gns3")
            .unwrap()
            .read_to_string(&mut contents)
            .unwrap();
        serde_json::from_str::<Value>(&contents).unwrap()
    };
    let archive = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{id}/export?gns3_version=3.1"),
        Body::empty(),
        None,
    )
    .await
    .into_body()
    .collect()
    .await
    .unwrap()
    .to_bytes();
    let exported = read_archive(archive);
    assert_eq!(exported["type"], "topology");
    assert_eq!(exported["revision"], 10);
    // Export must convert exactly once and match the `/gns3file` document.
    assert_eq!(exported["topology"], file["topology"]);

    let archive22 = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{id}/export"),
        Body::empty(),
        None,
    )
    .await
    .into_body()
    .collect()
    .await
    .unwrap()
    .to_bytes();
    let exported22 = read_archive(archive22);
    assert_eq!(exported22["revision"], 9);
    let switch22 = exported22["topology"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == switch_id)
        .unwrap();
    assert_eq!(switch22["template_id"], "1966b864-93e7-32d5-965f-001384eec461");
    let docker22 = exported22["topology"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_id"] == docker_id)
        .unwrap();
    assert!(docker22.get("aux_type").is_none());
    assert_eq!(docker22["properties"]["usage"], "Docker usage note");
    assert!(docker22.get("usage").is_none());
    assert!(docker22.get("console_vnc_port").is_none());
    assert!(switch22.get("tags").is_none());
    assert!(switch22["properties"].get("stp").is_none());
    // GNS3 2.2's switch create schema rejects `usage`, so it is dropped there.
    assert!(switch22["properties"].get("usage").is_none());
    assert!(switch22.get("usage").is_none());
    let link22 = &exported22["topology"]["links"][0];
    assert!(link22.get("show_filters_icon").is_none());
    assert!(link22.get("markers").is_none());
    // The Docker endpoint swap happens once for both editions.
    assert_eq!(exported22["topology"]["links"][0]["nodes"][0]["adapter_number"], 1);
    assert_eq!(exported22["topology"]["links"][0]["nodes"][0]["port_number"], 0);
}

#[tokio::test]
async fn custom_uploaded_svg_symbol_survives_gns3file_and_both_exports() {
    use std::io::Read;
    let (app, _dir, store) = app().await;
    let project = json_body(
        send(
            &app,
            Method::POST,
            "/v3/projects",
            Body::from(r#"{"name":"Custom symbols"}"#),
            Some("application/json"),
        )
        .await,
    )
    .await;
    let id = project["project_id"].as_str().unwrap().to_owned();
    let custom_id = "11111111-1111-1111-1111-111111111111";
    let other_case_id = "22222222-2222-2222-2222-222222222222";
    let template_router_node_id = "33333333-3333-3333-3333-333333333333";
    let template_router_id = "44444444-4444-4444-4444-444444444444";
    let template_pbx_id = "55555555-5555-4555-8555-555555555555";
    let template_pbx_node_id = "66666666-6666-6666-6666-666666666666";
    for (template_id, name, symbol) in [
        (template_router_id, "User template with uploaded Router", "Router.svg"),
        (template_pbx_id, "User template without matching upload", "pbx.svg"),
    ] {
        let created = send(
            &app,
            Method::POST,
            "/v3/templates",
            Body::from(
                json!({
                    "template_id": template_id,
                    "name": name,
                    "template_type": "qemu",
                    "symbol": symbol
                })
                .to_string(),
            ),
            Some("application/json"),
        )
        .await;
        assert_eq!(created.status(), StatusCode::CREATED);
    }
    for (object_id, name, symbol) in [
        (custom_id, "Custom Router", "Router.svg"),
        (other_case_id, "Built-in Router", "router.svg"),
    ] {
        sqlx::query(
            "INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)",
        )
        .bind(&id)
        .bind("node")
        .bind(object_id)
        .bind(name)
        .bind(
            json!({
                "node_id": object_id, "project_id": id, "node_type": "qemu", "name": name,
                "status": "stopped", "x": 0, "y": 0, "z": 1, "locked": false,
                "compute_id": "local", "symbol": symbol, "properties": {}
            })
            .to_string(),
        )
        .execute(store.pool())
        .await
        .unwrap();
    }
    for (object_id, name, template_id) in [
        (template_router_node_id, "Template Router", template_router_id),
        (template_pbx_node_id, "Template PBX", template_pbx_id),
    ] {
        sqlx::query(
            "INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)",
        )
        .bind(&id)
        .bind("node")
        .bind(object_id)
        .bind(name)
        .bind(
            json!({
                "node_id": object_id, "project_id": id, "node_type": "qemu", "name": name,
                "status": "stopped", "x": 0, "y": 0, "z": 1, "locked": false,
                "compute_id": "local", "template_id": template_id, "properties": {}
            })
            .to_string(),
        )
        .execute(store.pool())
        .await
        .unwrap();
    }
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="1" height="1"/></svg>"#;
    let upload = send(
        &app,
        Method::POST,
        "/v3/symbols/Router.svg/raw",
        Body::from(svg.as_slice()),
        Some("image/svg+xml"),
    )
    .await;
    assert_eq!(upload.status(), StatusCode::NO_CONTENT);

    let assert_symbols = |nodes: &[Value]| {
        let symbol = |id: &str| {
            nodes
                .iter()
                .find(|node| node["node_id"] == id)
                .unwrap()["symbol"]
                .as_str()
                .unwrap()
        };
        assert_eq!(symbol(custom_id), "Router.svg");
        assert_eq!(symbol(other_case_id), ":/symbols/router.svg");
        assert_eq!(symbol(template_router_node_id), "Router.svg");
        assert_eq!(symbol(template_pbx_node_id), ":/symbols/PBX.svg");
    };
    let file = json_body(
        send(
            &app,
            Method::GET,
            &format!("/v3/projects/{id}/gns3file"),
            Body::empty(),
            None,
        )
        .await,
    )
    .await;
    assert_symbols(file["topology"]["nodes"].as_array().unwrap());

    for version in ["2.2", "3.1"] {
        let archive = send(
            &app,
            Method::GET,
            &format!("/v3/projects/{id}/export?gns3_version={version}"),
            Body::empty(),
            None,
        )
        .await
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(archive)).unwrap();
        let mut contents = String::new();
        archive
            .by_name("project.gns3")
            .unwrap()
            .read_to_string(&mut contents)
            .unwrap();
        let exported: Value = serde_json::from_str(&contents).unwrap();
        assert_eq!(
            exported["revision"],
            if version == "2.2" { 9 } else { 10 },
            "{version}"
        );
        assert_symbols(exported["topology"]["nodes"].as_array().unwrap());
    }
}

#[tokio::test]
async fn gns3_round_trip_preserves_appearance_iou_config_and_strips_secrets() {
    use std::io::Read;
    let (app, _dir, store) = app().await;
    let project = json_body(
        send(
            &app,
            Method::POST,
            "/v3/projects",
            Body::from(r#"{"name":"Round trip lab"}"#),
            Some("application/json"),
        )
        .await,
    )
    .await;
    let id = project["project_id"].as_str().unwrap().to_owned();
    let iou_id = "44444444-4444-4444-4444-444444444444";
    let unknown_id = "55555555-5555-5555-5555-555555555555";
    let label = json!({
        "text": "Core firewall",
        "style": "font-family: TypeWriter;font-size: 10.0;",
        "x": 120,
        "y": -40,
        "rotation": 0
    });
    let nodes = [
        (
            iou_id,
            "R1",
            json!({
                "node_id": iou_id, "project_id": id, "node_type": "iou", "name": "R1",
                "status": "stopped", "x": 20, "y": 30, "z": 1, "locked": false,
                "compute_id": "local", "console_type": "telnet", "console_auto_start": false,
                "label": label, "symbol": ":/symbols/firewall.svg",
                "width": 80, "height": 60, "first_port_name": "Gi0",
                "port_name_format": "Gi0/{0}", "port_segment_size": 4,
                "tags": ["vendor:cisco", "core"], "aux_type": "ssh",
                "path": "/images/iou.bin", "ram": 512, "nvram": 384,
                "ethernet_adapters": 4, "serial_adapters": 1,
                "startup_config": "hostname R1", "private_config": "enable secret lab",
                "config_export_password": "iou-secret", "properties": {}
            }),
        ),
        (
            unknown_id,
            "T1",
            json!({
                "node_id": unknown_id, "project_id": id, "node_type": "traceng", "name": "T1",
                "status": "stopped", "x": 0, "y": 0, "z": 1, "locked": false,
                "compute_id": "local",
                "properties": {"custom_prop": "kept", "config_export_password": "unknown-secret"}
            }),
        ),
    ];
    for (node_id, name, object) in nodes {
        sqlx::query(
            "INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)",
        )
        .bind(&id)
        .bind("node")
        .bind(node_id)
        .bind(name)
        .bind(object.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    }

    let read_archive = |bytes: &[u8]| -> Value {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut contents = String::new();
        archive
            .by_name("project.gns3")
            .unwrap()
            .read_to_string(&mut contents)
            .unwrap();
        serde_json::from_str(&contents).unwrap()
    };
    let archive = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{id}/export?gns3_version=3.1"),
        Body::empty(),
        None,
    )
    .await
    .into_body()
    .collect()
    .await
    .unwrap()
    .to_bytes();
    let exported = read_archive(&archive);
    let exported_nodes = exported["topology"]["nodes"].as_array().unwrap();
    let exported_iou = exported_nodes
        .iter()
        .find(|node| node["node_id"] == iou_id)
        .unwrap();
    assert_eq!(exported_iou["label"], label);
    assert_eq!(exported_iou["symbol"], ":/symbols/firewall.svg");
    assert_eq!(exported_iou["width"], 80);
    assert_eq!(exported_iou["height"], 60);
    assert_eq!(exported_iou["first_port_name"], "Gi0");
    assert_eq!(exported_iou["port_name_format"], "Gi0/{0}");
    assert_eq!(exported_iou["port_segment_size"], 4);
    assert_eq!(exported_iou["tags"], json!(["vendor:cisco", "core"]));
    assert_eq!(exported_iou["aux_type"], "ssh");
    assert!(exported_iou["properties"].get("tags").is_none());
    assert!(exported_iou["properties"].get("aux_type").is_none());
    assert_eq!(exported_iou["properties"]["startup_config_content"], "hostname R1");
    assert_eq!(exported_iou["properties"]["private_config_content"], "enable secret lab");
    for key in [
        "label", "symbol", "width", "height", "first_port_name", "port_name_format",
        "port_segment_size", "startup_config", "private_config", "config_export_password",
    ] {
        assert!(exported_iou["properties"].get(key).is_none(), "{key} leaked into properties");
    }
    let exported_unknown = exported_nodes
        .iter()
        .find(|node| node["node_id"] == unknown_id)
        .unwrap();
    assert_eq!(exported_unknown["properties"]["custom_prop"], "kept");
    for key in ["config_export_password", "config_export_username", "runtime_hidden"] {
        assert!(exported_unknown["properties"].get(key).is_none(), "{key} leaked");
    }

    let new_id = Uuid::new_v4();
    let imported_response = send(
        &app,
        Method::POST,
        &format!("/v3/projects/{new_id}/import?name=Imported"),
        Body::from(archive),
        Some("application/gns3project"),
    )
    .await;
    assert_eq!(imported_response.status(), StatusCode::CREATED);

    let rows = sqlx::query(
        "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' ORDER BY object_id",
    )
    .bind(new_id.to_string())
    .fetch_all(store.pool())
    .await
    .unwrap();
    let stored: Vec<Value> = rows
        .iter()
        .map(|row| serde_json::from_str(row.get::<String, _>("object_json").as_str()).unwrap())
        .collect();
    let stored_iou = stored
        .iter()
        .find(|node| node["node_type"] == "iou")
        .unwrap();
    assert_eq!(stored_iou["label"], label);
    assert_eq!(stored_iou["symbol"], ":/symbols/firewall.svg");
    assert_eq!(stored_iou["width"], 80);
    assert_eq!(stored_iou["height"], 60);
    assert_eq!(stored_iou["first_port_name"], "Gi0");
    assert_eq!(stored_iou["port_name_format"], "Gi0/{0}");
    assert_eq!(stored_iou["port_segment_size"], 4);
    assert_eq!(stored_iou["tags"], json!(["vendor:cisco", "core"]));
    assert_eq!(stored_iou["aux_type"], "ssh");
    assert_eq!(stored_iou["startup_config"], "hostname R1");
    assert_eq!(stored_iou["private_config"], "enable secret lab");
    assert!(stored_iou.get("startup_config_content").is_none());
    assert!(stored_iou.get("private_config_content").is_none());
    assert!(stored_iou.get("config_export_password").is_none());
    let stored_unknown = stored
        .iter()
        .find(|node| node["node_type"] == "traceng")
        .unwrap();
    assert_eq!(stored_unknown["custom_prop"], "kept");
    assert!(!stored_unknown.to_string().contains("unknown-secret"));

    let reexport = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{new_id}/export?gns3_version=3.1"),
        Body::empty(),
        None,
    )
    .await
    .into_body()
    .collect()
    .await
    .unwrap()
    .to_bytes();
    let reexported = read_archive(&reexport);
    let reexported_iou = reexported["topology"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_type"] == "iou")
        .unwrap();
    assert_eq!(reexported_iou["label"], label);
    assert_eq!(reexported_iou["symbol"], ":/symbols/firewall.svg");
    assert_eq!(reexported_iou["port_name_format"], "Gi0/{0}");
    assert_eq!(reexported_iou["tags"], json!(["vendor:cisco", "core"]));
    assert_eq!(reexported_iou["aux_type"], "ssh");
    assert_eq!(reexported_iou["properties"]["startup_config_content"], "hostname R1");
    assert_eq!(reexported_iou["properties"]["private_config_content"], "enable secret lab");
    let reexported_unknown = reexported["topology"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_type"] == "traceng")
        .unwrap();
    assert_eq!(reexported_unknown["properties"]["custom_prop"], "kept");
    assert!(!reexported_unknown.to_string().contains("unknown-secret"));

    let archive22 = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{new_id}/export"),
        Body::empty(),
        None,
    )
    .await
    .into_body()
    .collect()
    .await
    .unwrap()
    .to_bytes();
    let exported22 = read_archive(&archive22);
    let iou22 = exported22["topology"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["node_type"] == "iou")
        .unwrap();
    assert!(iou22.get("aux_type").is_none());
    assert!(iou22.get("tags").is_none());
}

#[tokio::test]
async fn import_maps_iou_config_content_into_app_fields() {
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let (app, _dir, store) = app().await;
    let topology = json!({
        "name": "IOU import",
        "topology": {
            "nodes": [{
                "node_id": "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
                "node_type": "iou",
                "name": "R1",
                "properties": {
                    "path": "/images/iou.bin",
                    "ram": 512,
                    "nvram": 384,
                    "startup_config_content": "hostname R1",
                    "private_config_content": "enable secret lab"
                }
            }],
            "links": [],
            "drawings": []
        }
    });
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(
            "project.gns3",
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
    writer.write_all(&serde_json::to_vec(&topology).unwrap()).unwrap();
    let archive = writer.finish().unwrap().into_inner();

    let new_id = Uuid::new_v4();
    let response = send(
        &app,
        Method::POST,
        &format!("/v3/projects/{new_id}/import?name=IOU%20import"),
        Body::from(archive),
        Some("application/gns3project"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let rows = sqlx::query(
        "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(new_id.to_string())
    .fetch_all(store.pool())
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    let node: Value =
        serde_json::from_str(rows[0].get::<String, _>("object_json").as_str()).unwrap();
    assert_eq!(node["node_type"], "iou");
    assert_eq!(node["startup_config"], "hostname R1");
    assert_eq!(node["private_config"], "enable secret lab");
    assert!(node.get("startup_config_content").is_none());
    assert!(node.get("private_config_content").is_none());
}

#[tokio::test]
async fn snapshot_description_can_be_edited_and_extra_hosts_are_checked_on_save() {
    let (app, _dir, _) = app().await;
    let json_body_of = |value: Value| Body::from(value.to_string());
    let send_json = |method: Method, uri: String, value: Value| {
        let app = app.clone();
        async move { send(&app, method, &uri, json_body_of(value), Some("application/json")).await }
    };
    let project = json_body(send_json(Method::POST, "/v3/projects".into(), json!({"name":"snap"})).await).await;
    let base = format!("/v3/projects/{}/snapshots", project["project_id"].as_str().unwrap());
    let snapshot = json_body(send_json(Method::POST, base.clone(), json!({"name":"first","description":"before"})).await).await;
    let uri = format!("{base}/{}", snapshot["snapshot_id"].as_str().unwrap());
    let updated = send_json(Method::PUT, uri.clone(), json!({"description":"after"})).await;
    assert_eq!(updated.status(), StatusCode::OK);
    assert_eq!(json_body(updated).await["description"], "after");
    assert_eq!(send_json(Method::PUT, uri, json!({"description":5})).await.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let template = json!({"name":"host","template_type":"docker","image":"alpine","extra_hosts":"gw:host-gateway"});
    assert_eq!(send_json(Method::POST, "/v3/templates".into(), template.clone()).await.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let mut valid = template;
    valid["extra_hosts"] = json!("gw:192.0.2.1");
    let created = send_json(Method::POST, "/v3/templates".into(), valid).await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let id = json_body(created).await["template_id"].as_str().unwrap().to_owned();
    let response = send_json(Method::PUT, format!("/v3/templates/{id}"), json!({"extra_hosts":"broken"})).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
}
