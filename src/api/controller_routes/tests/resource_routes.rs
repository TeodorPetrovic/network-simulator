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
    let mut state = AppState::new(store.clone()).with_bind_address("127.0.0.1:3182".parse().unwrap());
    let qemu_images = dir.path().join("qemu-images");
    let ios_images = dir.path().join("ios-images");
    std::fs::create_dir_all(&qemu_images).unwrap();
    std::fs::create_dir_all(&ios_images).unwrap();
    state.qemu = crate::qemu::QemuRuntime::with_paths("qemu", "qemu-img", &qemu_images, dir.path().join("qemu-state"), dir.path().join("qmp"));
    state.dynamips = crate::dynamips::DynamipsRuntime::with_paths("dynamips", &ios_images, dir.path().join("dynamips-state"));
    (router(state), dir, store)
}

#[tokio::test]
async fn disconnect_compute_persists_state_and_get_returns_auto_connect() {
    let (app, _dir, store) = app().await;
    sqlx::query("UPDATE controller_settings SET settings_json = ? WHERE singleton = 1")
        .bind(r#"{"computes":{"local":{"auto_connect":false,"connected":true}}}"#)
        .execute(store.pool())
        .await
        .unwrap();

    let response = send(
        &app,
        Method::POST,
        "/v3/computes/local/disconnect",
        Body::empty(),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let disconnected = json_body(response).await;
    assert_eq!(disconnected["connected"], false);
    assert_eq!(disconnected["auto_connect"], false);

    let response = send(&app, Method::GET, "/v3/computes", Body::empty(), None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let computes = json_body(response).await;
    assert_eq!(computes[0]["auto_connect"], false);
    assert_eq!(computes[0]["connected"], false);
}

#[tokio::test]
async fn remote_compute_crud_persists_and_protects_local_compute() {
    let (app, _dir, _store) = app().await;
    let body = json!({"name":"Remote","protocol":"http","host":"10.0.0.4","port":3080,"user":"u","password":"p","compute_id":"remote-1"});
    let created = send(&app, Method::POST, "/v3/computes", Body::from(body.to_string()), Some("application/json")).await;
    assert_eq!(created.status(), StatusCode::OK);
    assert_eq!(json_body(created).await["compute_id"], "remote-1");
    let listed = json_body(send(&app, Method::GET, "/v3/computes", Body::empty(), None).await).await;
    assert_eq!(listed.as_array().unwrap().len(), 2);
    let updated = send(&app, Method::PUT, "/v3/computes/remote-1", Body::from(json!({"name":"Updated","protocol":"https","host":"remote.test","port":443,"compute_id":"remote-1"}).to_string()), Some("application/json")).await;
    assert_eq!(updated.status(), StatusCode::OK);
    let deleted = send(&app, Method::DELETE, "/v3/computes/remote-1", Body::empty(), None).await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
    let local_delete = send(&app, Method::DELETE, "/v3/computes/local", Body::empty(), None).await;
    assert!(!local_delete.status().is_success());
    let invalid = send(&app, Method::POST, "/v3/computes", Body::from(json!({"name":"bad","protocol":"http","host":" ","port":0}).to_string()), Some("application/json")).await;
    assert!(!invalid.status().is_success());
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
async fn settings_computes_symbols_and_node_file_actions_are_http_accessible() {
    let (app, _dir, store) = app().await;
    let response = send(
        &app,
        Method::PUT,
        "/v3/settings",
        Body::from(r#"{"Server":{"console_start_port_range":5000}}"#),
        Some("application/json"),
    )
    .await;
    assert_eq!(
        json_body(response).await["Server"]["console_start_port_range"],
        5000
    );
    assert_eq!(
        json_body(send(&app, Method::GET, "/v3/settings", Body::empty(), None).await).await["Server"]
            ["console_start_port_range"],
        5000
    );
    let computes =
        json_body(send(&app, Method::GET, "/v3/computes", Body::empty(), None).await).await;
    assert_eq!(computes[0]["compute_id"], "local");
    assert_eq!(computes[0]["host"], "127.0.0.1");
    assert_eq!(computes[0]["port"], 3182);
    assert_eq!(
        json_body(send(&app, Method::GET, "/v3/computes/local", Body::empty(), None).await).await["port"],
        3182
    );
    let default_symbols = json_body(
        send(
            &app,
            Method::GET,
            "/v3/symbols/default_symbols",
            Body::empty(),
            None,
        )
        .await,
    )
    .await;
    assert_eq!(default_symbols["default_symbol"], ":/symbols/router.svg");
    assert_eq!(
        default_symbols["symbols"],
        json!({"router": "router.svg", "switch": "switch.svg", "cloud": "cloud.svg", "pc": "computer.svg"})
    );
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&320u32.to_be_bytes());
    png.extend_from_slice(&200u32.to_be_bytes());
    assert_eq!(
        send(
            &app,
            Method::POST,
            "/v3/symbols/custom.png/raw",
            Body::from(png.clone()),
            Some("application/octet-stream")
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        json_body(
            send(
                &app,
                Method::GET,
                "/v3/symbols/custom.png/dimensions",
                Body::empty(),
                None
            )
            .await
        )
        .await,
        json!({"width":320,"height":200})
    );
    let raw_symbol = send(
        &app,
        Method::GET,
        "/v3/symbols/custom.png/raw",
        Body::empty(),
        None,
    )
    .await;
    assert_eq!(
        raw_symbol.headers()["content-disposition"],
        "attachment; filename=\"custom.png\""
    );
    assert!(
        raw_symbol.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    assert_eq!(raw_symbol.headers()["x-content-type-options"], "nosniff");
    assert_eq!(
        raw_symbol.into_body().collect().await.unwrap().to_bytes()[..],
        png[..]
    );
    assert_eq!(
        send(
            &app,
            Method::DELETE,
            "/v3/symbols/custom.png",
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert!(
        json_body(send(&app, Method::GET, "/v3/symbols", Body::empty(), None).await)
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );
    let active_svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
    assert_eq!(
        send(
            &app,
            Method::POST,
            "/v3/symbols/active.svg/raw",
            Body::from(active_svg.as_slice()),
            Some("image/svg+xml"),
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    let svg_response = send(
        &app,
        Method::GET,
        "/v3/symbols/active.svg/raw",
        Body::empty(),
        None,
    )
    .await;
    assert_eq!(svg_response.headers()["content-type"], "image/svg+xml");
    assert!(
        svg_response.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert!(
        svg_response.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    assert_eq!(svg_response.headers()["x-content-type-options"], "nosniff");
    assert_eq!(
        svg_response.into_body().collect().await.unwrap().to_bytes()[..],
        active_svg[..]
    );
    assert_eq!(
        send(
            &app,
            Method::DELETE,
            "/v3/symbols/active.svg",
            Body::empty(),
            None,
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(&app, Method::GET, "/v3/statistics", Body::empty(), None)
            .await
            .status(),
        StatusCode::OK
    );
    let notifications = send(&app, Method::GET, "/v3/notifications", Body::empty(), None).await;
    assert_eq!(notifications.status(), StatusCode::OK);
    assert_eq!(
        notifications.headers()["content-type"],
        "application/x-ndjson"
    );
    let images = send(&app, Method::GET, "/v3/images", Body::empty(), None).await;
    assert_eq!(images.status(), StatusCode::OK);
    assert!(json_body(images).await.is_array());
    assert_eq!(
        send(
            &app,
            Method::GET,
            "/v3/images?image_type=bogus",
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            "/v3/images/no-such-image",
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            Method::DELETE,
            "/v3/images/no-such-image",
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            "/v3/images/upload/empty.qcow2",
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let project_id = uuid::Uuid::new_v4();
    let node_id = uuid::Uuid::new_v4();
    let create = send(
        &app,
        Method::POST,
        "/v3/projects",
        Body::from(format!(
            r#"{{"project_id":"{project_id}","name":"node files"}}"#
        )),
        Some("application/json"),
    )
    .await;
    assert_eq!(create.status(), StatusCode::CREATED);
    let node = json!({"node_id":node_id,"project_id":project_id,"name":"host","node_type":"vpcs","status":"stopped","x":0,"y":0,"locked":false});
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)")
            .bind(project_id.to_string()).bind("node").bind(node_id.to_string()).bind("host").bind(node.to_string()).execute(store.pool()).await.unwrap();
    assert_eq!(
        json_body(
            send(
                &app,
                Method::GET,
                &format!("/v3/projects/{project_id}/nodes/{node_id}/files"),
                Body::empty(),
                None
            )
            .await
        )
        .await
        .as_array()
        .unwrap()
        .len(),
        0
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{project_id}/nodes/{node_id}/files/config/startup.cfg"),
            Body::from("hostname lab"),
            None
        )
        .await
        .status(),
        StatusCode::CREATED
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/v3/projects/{project_id}/nodes/{node_id}/files/config/startup.cfg"),
            Body::empty(),
            None
        )
        .await
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()[..],
        b"hostname lab"[..]
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{project_id}/nodes/{node_id}/isolate"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        json_body(
            send(
                &app,
                Method::GET,
                &format!("/v3/projects/{project_id}/nodes/{node_id}"),
                Body::empty(),
                None
            )
            .await
        )
        .await["isolated"],
        true
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{project_id}/nodes/{node_id}/unisolate"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        send(
            &app,
            Method::POST,
            &format!("/v3/projects/{project_id}/nodes/{node_id}/console/reset"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    assert!(
        json_body(
            send(
                &app,
                Method::GET,
                &format!("/v3/projects/{project_id}/nodes/{node_id}/links"),
                Body::empty(),
                None
            )
            .await
        )
        .await
        .as_array()
        .unwrap()
        .is_empty()
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/v3/projects/{project_id}/nodes/{node_id}/dynamips/auto_idlepc"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        send(
            &app,
            Method::GET,
            &format!("/v3/projects/{project_id}/nodes/{node_id}/dynamips/idlepc_proposals"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    for method in [Method::POST, Method::PUT, Method::DELETE] {
        assert_eq!(
            send(
                &app,
                method,
                &format!("/v3/projects/{project_id}/nodes/{node_id}/qemu/disk_image/extra.qcow2"),
                Body::from(r#"{"size":"1G"}"#),
                Some("application/json")
            )
            .await
            .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let duplicate = send(
        &app,
        Method::POST,
        &format!("/v3/projects/{project_id}/nodes/{node_id}/duplicate"),
        Body::from(r#"{"x":50,"y":50,"z":1}"#),
        Some("application/json"),
    )
    .await;
    assert_eq!(duplicate.status(), StatusCode::CREATED);
    assert_eq!(
        send(
            &app,
            Method::DELETE,
            &format!("/v3/projects/{project_id}/nodes/{node_id}/files/config/startup.cfg"),
            Body::empty(),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn settings_masks_secrets_and_masked_put_preserves_them() {
    let (app, _dir, store) = app().await;
    sqlx::query("UPDATE controller_settings SET settings_json = ? WHERE singleton = 1")
        .bind(r#"{"Controller":{"default_admin_password":"actual","jwt_secret_key":"jwt"},"Server":{"compute_password":"pass"}}"#)
        .execute(store.pool()).await.unwrap();
    let got = json_body(send(&app, Method::GET, "/v3/settings", Body::empty(), None).await).await;
    assert_eq!(got["Server"]["compute_password"], "***");
    assert_eq!(got["Controller"]["default_admin_password"], "***");
    let put = send(&app, Method::PUT, "/v3/settings", Body::from(r#"{"Server":{"compute_password":"***"}}"#), Some("application/json")).await;
    assert_eq!(put.status(), StatusCode::OK);
    let stored: String = sqlx::query_scalar("SELECT settings_json FROM controller_settings WHERE singleton = 1").fetch_one(store.pool()).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&stored).unwrap()["Server"]["compute_password"], "pass");
}

#[tokio::test]
async fn settings_nested_masked_put_preserves_secret_and_merges_object() {
    let (app, _dir, store) = app().await;
    sqlx::query("UPDATE controller_settings SET settings_json = ? WHERE singleton = 1")
        .bind(r#"{"computes":{"c1":{"password":"secret","host":"old","extra":true}}}"#)
        .execute(store.pool()).await.unwrap();
    let put = send(&app, Method::PUT, "/v3/settings", Body::from(r#"{"computes":{"c1":{"password":"***","host":"new"}}}"#), Some("application/json")).await;
    assert_eq!(put.status(), StatusCode::OK);
    let stored: String = sqlx::query_scalar("SELECT settings_json FROM controller_settings WHERE singleton = 1").fetch_one(store.pool()).await.unwrap();
    let value: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(value["computes"]["c1"]["password"], "secret");
    assert_eq!(value["computes"]["c1"]["host"], "new");
    assert_eq!(value["computes"]["c1"]["extra"], true);
}

#[tokio::test]
async fn export_include_images_packages_qemu_backing_and_second_cdrom_images() {
    use std::io::Read;
    let (app, directory, store) = app().await;
    let qemu_images = directory.path().join("qemu-images");
    for (name, contents) in [
        ("overlay.qcow2", b"overlay".as_slice()),
        ("base.qcow2", b"base".as_slice()),
        ("install.iso", b"install".as_slice()),
        ("drivers.iso", b"drivers".as_slice()),
    ] {
        std::fs::write(qemu_images.join(name), contents).unwrap();
    }
    let project = json_body(
        send(
            &app,
            Method::POST,
            "/v3/projects",
            Body::from(r#"{"name":"Image packaging lab"}"#),
            Some("application/json"),
        )
        .await,
    )
    .await;
    let id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = "66666666-6666-6666-6666-666666666666";
    let node = json!({
        "node_id": node_id, "project_id": id, "node_type": "qemu", "name": "Q",
        "status": "stopped", "x": 0, "y": 0, "z": 1, "locked": false,
        "compute_id": "local", "memory": 512,
        "hda_disk_image": "overlay.qcow2",
        "hda_disk_image_backing_file": "base.qcow2",
        "cdrom_image": "install.iso", "cdrom_image2": "drivers.iso",
        "properties": {}
    });
    sqlx::query(
        "INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)",
    )
    .bind(&id)
    .bind("node")
    .bind(node_id)
    .bind("Q")
    .bind(node.to_string())
    .execute(store.pool())
    .await
    .unwrap();

    let response = send(
        &app,
        Method::GET,
        &format!("/v3/projects/{id}/export?gns3_version=3.1&include_images=true"),
        Body::empty(),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let archive = response.into_body().collect().await.unwrap().to_bytes();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|index| zip.by_index(index).unwrap().name().to_owned())
        .collect();
    for expected in [
        "images/QEMU/overlay.qcow2",
        "images/QEMU/base.qcow2",
        "images/QEMU/install.iso",
        "images/QEMU/drivers.iso",
    ] {
        assert!(names.iter().any(|name| name == expected), "missing {expected}: {names:?}");
    }
    let mut topology = String::new();
    zip.by_name("project.gns3")
        .unwrap()
        .read_to_string(&mut topology)
        .unwrap();
    let project: Value = serde_json::from_str(&topology).unwrap();
    let properties = &project["topology"]["nodes"][0]["properties"];
    assert_eq!(properties["ram"], 512);
    assert_eq!(properties["hda_disk_image"], "overlay.qcow2");
    assert_eq!(properties["hda_disk_image_backing_file"], "base.qcow2");
    assert_eq!(properties["cdrom_image"], "install.iso");
    assert_eq!(properties["cdrom2_image"], "drivers.iso");
}

#[tokio::test]
async fn qemu_second_cdrom_and_backing_images_are_protected_and_reported_missing() {
    let (app, directory, store) = app().await;
    let qemu_images = directory.path().join("qemu-images");
    let protected = [
        ("drivers2.iso", "cdrom_image2"),
        ("hda-base.qcow2", "hda_disk_image_backing_file"),
        ("hdb-base.qcow2", "hdb_disk_image_backing_file"),
        ("hdc-base.qcow2", "hdc_disk_image_backing_file"),
        ("hdd-base.qcow2", "hdd_disk_image_backing_file"),
    ];
    for (name, _) in protected {
        std::fs::write(qemu_images.join(name), name.as_bytes()).unwrap();
    }
    std::fs::write(qemu_images.join("hda.qcow2"), b"disk").unwrap();
    let project = json_body(
        send(
            &app,
            Method::POST,
            "/v3/projects",
            Body::from(r#"{"name":"Image references"}"#),
            Some("application/json"),
        )
        .await,
    )
    .await;
    let id = project["project_id"].as_str().unwrap().to_owned();
    let present_id = "77777777-7777-7777-7777-777777777777";
    let missing_id = "88888888-8888-8888-8888-888888888888";
    let present_node = json!({
        "node_id": present_id, "project_id": id, "node_type": "qemu", "name": "Present",
        "status": "stopped", "x": 0, "y": 0, "z": 1, "locked": false,
        "compute_id": "local", "memory": 512, "hda_disk_image": "hda.qcow2",
        "cdrom_image2": "drivers2.iso",
        "hda_disk_image_backing_file": "hda-base.qcow2",
        "hdb_disk_image_backing_file": "hdb-base.qcow2",
        "hdc_disk_image_backing_file": "hdc-base.qcow2",
        "hdd_disk_image_backing_file": "hdd-base.qcow2",
        "properties": {}
    });
    let missing_node = json!({
        "node_id": missing_id, "project_id": id, "node_type": "qemu", "name": "Missing",
        "status": "stopped", "x": 0, "y": 0, "z": 1, "locked": false,
        "compute_id": "local", "memory": 512, "hda_disk_image": "hda.qcow2",
        "cdrom_image2": "missing-drivers2.iso",
        "hda_disk_image_backing_file": "missing-hda.qcow2",
        "hdb_disk_image_backing_file": "missing-hdb.qcow2",
        "hdc_disk_image_backing_file": "missing-hdc.qcow2",
        "hdd_disk_image_backing_file": "missing-hdd.qcow2",
        "properties": {}
    });
    for (node_id, name, node) in [
        (present_id, "Present", present_node),
        (missing_id, "Missing", missing_node),
    ] {
        sqlx::query(
            "INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)",
        )
        .bind(&id)
        .bind("node")
        .bind(node_id)
        .bind(name)
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();
    }

    for (name, _) in protected {
        let response = send(
            &app,
            Method::DELETE,
            &format!("/v3/images/{name}"),
            Body::empty(),
            None,
        )
        .await;
        assert_eq!(
            response.status(),
            StatusCode::CONFLICT,
            "deleting in-use image {name} should be refused"
        );
        assert!(qemu_images.join(name).is_file(), "{name} was deleted");
    }

    let nodes = json_body(
        send(
            &app,
            Method::GET,
            &format!("/v3/projects/{id}/nodes"),
            Body::empty(),
            None,
        )
        .await,
    )
    .await;
    let nodes = nodes.as_array().unwrap();
    let present = nodes.iter().find(|node| node["node_id"] == present_id).unwrap();
    assert_eq!(present["image_missing"], false);
    assert_eq!(present["missing_images"], json!([]));
    let missing = nodes.iter().find(|node| node["node_id"] == missing_id).unwrap();
    assert_eq!(missing["image_missing"], true);
    let missing_images: std::collections::HashSet<&str> = missing["missing_images"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for expected in [
        "missing-drivers2.iso",
        "missing-hda.qcow2",
        "missing-hdb.qcow2",
        "missing-hdc.qcow2",
        "missing-hdd.qcow2",
    ] {
        assert!(missing_images.contains(expected), "{expected} was not reported: {missing_images:?}");
    }
}

#[tokio::test]
async fn settings_rejects_deprecated_sections() {
    let (app, _dir, _) = app().await;
    for body in [r#"{"VirtualBox":{}}"#, r#"{"VMware":{}}"#] {
        let response = send(&app, Method::PUT, "/v3/settings", Body::from(body), Some("application/json")).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
}
