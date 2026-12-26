use super::*;
use uuid::Uuid;

#[tokio::test]
async fn reconciliation_stops_persisted_qemu_nodes_without_a_live_qmp_socket() {
    let directory = TempDir::new().expect("temporary reconciliation directory");
    let store = Store::connect(directory.path().join("reconcile.sqlite").to_str().unwrap()).await.unwrap();
    let project_id = Uuid::new_v4().to_string();
    let node_id = Uuid::new_v4().to_string();
    let state_dir = directory.path().join("qemu-state");
    let qmp_dir = directory.path().join("qemu-sockets");
    std::fs::create_dir_all(directory.path().join("images")).unwrap();
    std::fs::create_dir_all(state_dir.join(&project_id).join(&node_id)).unwrap();
    std::fs::create_dir_all(&qmp_dir).unwrap();
    let image = state_dir.join(&project_id).join(&node_id).join("disk.qcow2");
    std::fs::write(&image, b"disk").unwrap();
    sqlx::query("INSERT INTO projects (project_id,name,status,project_json) VALUES (?, 'reconcile', 'opened', '{}')")
        .bind(&project_id).execute(store.pool()).await.unwrap();
    let node_dir = state_dir.join(&project_id).join(&node_id);
    let node = serde_json::json!({"node_id":node_id,"project_id":project_id,"name":"Q1","node_type":"qemu","status":"started","hda_disk_image":image,"runtime_overlay":image,"runtime_qmp_socket":qmp_dir.join(format!("{node_id}.sock")),"runtime_pid_file":node_dir.join(format!("{node_id}.pid")),"runtime_log_file":node_dir.join(format!("{node_id}.log")),"linked_clone":false});
    sqlx::query("INSERT INTO topology_objects (project_id,kind,object_id,name,object_json) VALUES (?, 'node', ?, 'Q1', ?)")
        .bind(&project_id).bind(&node_id).bind(node.to_string()).execute(store.pool()).await.unwrap();
    let mut events = store.subscribe();
    let state = AppState::with_runtimes(store.clone(), DockerRuntime::new(),
        QemuRuntime::with_paths("missing-qemu", "missing-qemu-img", directory.path().join("images"), state_dir, qmp_dir),
        VpcsRuntime::new(), DynamipsRuntime::new(), crate::marketplace::MarketplaceCatalog::with_directory(directory.path().join("appliances")));
    let parsed: Value = node.clone();
    let vm = state.qemu.vm_from_node(&parsed).expect("fake node metadata parses");
    assert_eq!(state.qemu.status(&vm).await.unwrap(), "stopped");
    state.reconcile_node_statuses().await;
    let persisted: String = sqlx::query_scalar("SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?")
        .bind(&project_id).bind(&node_id).fetch_one(store.pool()).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&persisted).unwrap()["status"], "stopped");
    assert_eq!(events.recv().await.unwrap().action, "node.updated");
}

#[tokio::test]
async fn builtin_http_lifecycle_matches_always_running_nodes() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Always on builtins" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, switch) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({ "name": "SW1", "node_type": "ethernet_switch" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let switch_id = switch["node_id"].as_str().unwrap();
    for action in ["start", "stop", "suspend", "reload"] {
        let (status, _) = request(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes/{switch_id}/{action}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "switch {action}");
    }

    let (status, cloud) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name": "Cloud1",
            "node_type": "cloud",
            "ports_mapping": [{"type":"udp","lport":4001,"rhost":"127.0.0.1","rport":4002}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let cloud_id = cloud["node_id"].as_str().unwrap();
    let (status, started) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/start"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(started["status"], "started");
    let (status, _) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/stop"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

// Runs in-process against test_router's deterministic host-validation probe;
// no child-process environment-marker isolation is needed for this route test.
#[tokio::test]
async fn builtin_node_http_validation_rejects_bad_vlan_and_cloud_nio_values() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Builtin validation" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Bad switch",
            "node_type":"ethernet_switch",
            "ports_mapping":[{"type":"access","vlan":4095}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error["message"].as_str().unwrap().contains("VLAN"));

    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Bad cloud",
            "node_type":"cloud",
            "ports_mapping":[{"type":"udp","lport":4001,"rhost":"127.0.0.1;false","rport":4002}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error["message"].as_str().unwrap().contains("remote host"));

    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Unapproved loopback cloud",
            "node_type":"cloud",
            "ports_mapping":[{"type":"ethernet","interface":"lo"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains(
            "Cloud interface 'lo' is the controller loopback or default-route interface"
        ),
        "unexpected Cloud policy rejection: {message}"
    );
    assert!(message.contains("allow_host_interfaces"));

    for (name, interface) in [("Dot cloud", "."), ("Dot-dot cloud", "..")] {
        let (status, error) = request(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes"),
            Some(serde_json::json!({
                "name": name,
                "node_type": "cloud",
                "ports_mapping": [{"type": "ethernet", "interface": interface}]
            })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("cannot be '.' or '..'")
        );
    }

    let (status, allowlisted_cloud) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Explicit loopback cloud",
            "node_type":"cloud",
            "ports_mapping":[{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces":["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        allowlisted_cloud["allow_host_interfaces"],
        serde_json::json!(["lo"])
    );

    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Default-route cloud",
            "node_type":"cloud",
            "ports_mapping":[{"type":"ethernet","interface":"eth-route0"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("default-route interface") && message.contains("allow_host_interfaces"),
        "unexpected default-route rejection: {message}"
    );

    let (status, allowed_route_cloud) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Allowlisted default-route cloud",
            "node_type":"cloud",
            "ports_mapping":[{"type":"ethernet","interface":"eth-route0"}],
            "allow_host_interfaces":["eth-route0"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        allowed_route_cloud["ports_mapping"][0]["interface"],
        "eth-route0"
    );

    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Missing host interface",
            "node_type":"cloud",
            "ports_mapping":[{"type":"ethernet","interface":"nosuch0"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("does not exist")
    );

    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Unapproved NAT interface",
            "node_type":"nat",
            "ports_mapping":[{"type":"ethernet","interface":"lo"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("configured default")
    );

    let (status, default_nat) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Injected default NAT interface",
            "node_type":"nat",
            "ports_mapping":[{"type":"ethernet","interface":"nat-default0"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(default_nat["ports_mapping"][0]["interface"], "nat-default0");

    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Dot-dot NAT interface",
            "node_type":"nat",
            "ports_mapping":[{"type":"ethernet","interface":".."}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("cannot be '.' or '..'")
    );

    let (status, allowlisted_nat) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Explicit interface NAT",
            "node_type":"nat",
            "ports_mapping":[{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces":["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        allowlisted_nat["allow_host_interfaces"],
        serde_json::json!(["lo"])
    );
}

#[tokio::test]
async fn builtin_configuration_uses_flat_fields_and_preserves_always_running_status() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Builtin configuration" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();

    let (_, switch) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"SW1","node_type":"ethernet_switch",
            "ports_mapping":[
                {"type":"access","vlan":1},
                {"type":"access","vlan":1}
            ]
        })),
    )
    .await;
    let switch_id = switch["node_id"].as_str().unwrap();
    let (status, configured_switch) = request(
        &app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{switch_id}/config"),
        Some(serde_json::json!({
            "name":"SW1-updated",
            "ports_mapping":[
                {"type":"access","vlan":10},
                {"type":"dot1q","vlan":10}
            ],
            "console_type":"telnet"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(configured_switch["name"], "SW1-updated");
    assert_eq!(configured_switch["status"], "started");
    assert_eq!(configured_switch["ports_count"], 2);
    assert_eq!(configured_switch["ports_mapping"][1]["type"], "dot1q");

    let (_, hub) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({"name":"Hub1","node_type":"ethernet_hub"})),
    )
    .await;
    let hub_id = hub["node_id"].as_str().unwrap();
    let (status, configured_hub) = request(
        &app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{hub_id}/config"),
        Some(serde_json::json!({
            "properties": {
                "ports_mapping": [
                    {"name":"old","port_number":9},
                    {"name":"old2","port_number":9}
                ]
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(configured_hub["status"], "started");
    assert_eq!(configured_hub["ports_mapping"].as_array().unwrap().len(), 2);
    assert!(configured_hub["properties"]["ports_mapping"].is_null());

    let (_, cloud) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"Cloud1","node_type":"cloud",
            "ports_mapping":[{"type":"udp","lport":4100,"rhost":"127.0.0.1","rport":4101}]
        })),
    )
    .await;
    let cloud_id = cloud["node_id"].as_str().unwrap();
    let (status, configured_cloud) = request(
        &app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/config"),
        Some(serde_json::json!({
            "remote_console_host":"192.0.2.5",
            "remote_console_port":2323,
            "remote_console_type":"telnet",
            "remote_console_http_path":"/console"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(configured_cloud["status"], "started");
    assert_eq!(configured_cloud["remote_console_host"], "192.0.2.5");
    assert_eq!(configured_cloud["remote_console_port"], 2323);

    let (_, nat) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name":"NAT1",
            "node_type":"nat",
            "ports_mapping":[{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces":["lo"]
        })),
    )
    .await;
    let nat_id = nat["node_id"].as_str().unwrap();
    let (status, configured_nat) = request(
        &app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{nat_id}/config"),
        Some(serde_json::json!({"name":"NAT1-updated"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(configured_nat["name"], "NAT1-updated");
    assert_eq!(configured_nat["status"], "started");
    assert_eq!(configured_nat["ports_mapping"][0]["interface"], "lo");
}

#[tokio::test]
async fn generic_node_put_validates_merged_host_policy_without_persisting_rejections() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Generic node PUT host policy" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();

    for (node_type, name, expected_policy) in [
        (
            "cloud",
            "Cloud policy",
            "Cloud interface 'lo' is the controller loopback or default-route interface",
        ),
        (
            "nat",
            "NAT policy",
            "NAT interface 'lo' is not the configured default",
        ),
    ] {
        let (status, created) = request(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes"),
            Some(serde_json::json!({
                "name": name,
                "node_type": node_type,
                "x": 11,
                "y": 22,
                "ports_mapping": [{"type":"ethernet","interface":"lo"}],
                "allow_host_interfaces": ["lo"]
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "create {node_type}: {created}");
        let node_id = created["node_id"].as_str().unwrap();
        let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

        for (case, body, expected_message) in [
            (
                "clear allowlist",
                serde_json::json!({"allow_host_interfaces": [], "x": 99}),
                expected_policy,
            ),
            (
                "scalar allowlist",
                serde_json::json!({"allow_host_interfaces": "lo", "x": 99}),
                "allow_host_interfaces must be an array of host interface names",
            ),
            (
                "null allowlist",
                serde_json::json!({"allow_host_interfaces": null, "x": 99}),
                "allow_host_interfaces must be an array of host interface names",
            ),
            (
                "object allowlist",
                serde_json::json!({"allow_host_interfaces": {"lo": true}, "x": 99}),
                "allow_host_interfaces must be an array of host interface names",
            ),
            (
                "non-string array entry",
                serde_json::json!({"allow_host_interfaces": [123], "x": 99}),
                "allow_host_interfaces entries must be host interface names",
            ),
            (
                "mixed array entry",
                serde_json::json!({"allow_host_interfaces": ["lo", null], "x": 99}),
                "allow_host_interfaces entries must be host interface names",
            ),
            (
                "unsafe array entry",
                serde_json::json!({"allow_host_interfaces": ["lo\nstop"], "x": 99}),
                "Host interface names may contain only",
            ),
            (
                "clear allowlist with mapping",
                serde_json::json!({
                    "allow_host_interfaces": [],
                    "ports_mapping": [{"type":"ethernet","interface":"eth-route0"}],
                    "x": 99
                }),
                "allow_host_interfaces",
            ),
        ] {
            let (status, error) = request(
                &app,
                Method::PUT,
                node_uri.clone(),
                Some(body),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{node_type} {case}: {error}"
            );
            assert!(
                error["message"].as_str().unwrap().contains(expected_message),
                "unexpected {node_type} {case} rejection: {error}"
            );
            let (status, stored) = request(&app, Method::GET, node_uri.clone(), None).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(
                stored["x"], 11,
                "rejected {node_type} {case} persisted an unrelated field"
            );
            assert_eq!(
                stored["allow_host_interfaces"],
                serde_json::json!(["lo"]),
                "rejected {node_type} {case} changed the allowlist"
            );
            assert_eq!(stored["ports_mapping"][0]["interface"], "lo");
        }

        let (status, updated) = request(
            &app,
            Method::PUT,
            node_uri,
            Some(serde_json::json!({"x": 33})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "valid {node_type} PUT: {updated}");
        assert_eq!(updated["x"], 33);
        assert_eq!(updated["allow_host_interfaces"], serde_json::json!(["lo"]));
        assert_eq!(updated["ports_mapping"][0]["interface"], "lo");
    }
}

#[tokio::test]
async fn generic_node_put_accepts_combined_allowlist_and_mapping_and_canonicalizes() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Generic node PUT combined host policy" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, created) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name": "Combined Cloud",
            "node_type": "cloud",
            "x": 1,
            "y": 2,
            "ports_mapping": [{"type":"udp","lport":4001,"rhost":"127.0.0.1","rport":4002}],
            "allow_host_interfaces": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create cloud: {created}");
    let node_id = created["node_id"].as_str().unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    // One PUT both authorizes and maps a protected interface; padded duplicate
    // entries are stored canonically without touching unrelated fields.
    let (status, updated) = request(
        &app,
        Method::PUT,
        node_uri.clone(),
        Some(serde_json::json!({
            "ports_mapping": [{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces": [" lo ", "lo", "lo "],
            "x": 77,
            "y": 88
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "combined PUT: {updated}");
    assert_eq!(updated["ports_mapping"][0]["interface"], "lo");
    assert_eq!(updated["allow_host_interfaces"], serde_json::json!(["lo"]));
    assert_eq!(updated["x"], 77);
    assert_eq!(updated["y"], 88);

    let (status, stored) = request(&app, Method::GET, node_uri.clone(), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored["ports_mapping"][0]["interface"], "lo");
    assert_eq!(stored["allow_host_interfaces"], serde_json::json!(["lo"]));
    assert_eq!(stored["x"], 77);

    // Clearing the allowlist while moving to a safe mapping in the same PUT is
    // valid and must not be checked against the stale stored allowlist.
    let (status, updated) = request(
        &app,
        Method::PUT,
        node_uri.clone(),
        Some(serde_json::json!({
            "ports_mapping": [{"type":"udp","lport":4100,"rhost":"127.0.0.1","rport":4101}],
            "allow_host_interfaces": [],
            "x": 79
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "combined repair PUT: {updated}");
    assert_eq!(updated["ports_mapping"][0]["type"], "udp");
    assert_eq!(updated["allow_host_interfaces"], serde_json::json!([]));
    assert_eq!(updated["x"], 79);
}

#[tokio::test]
async fn generic_node_put_rejects_runtime_mapping_changes_without_persisting() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Generic node PUT runtime rejection" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();

    for (node_type, safe_mapping, safe_interface, expected_policy) in [
        (
            "cloud",
            serde_json::json!([{"type":"udp","lport":4200,"rhost":"127.0.0.1","rport":4201}]),
            "4201",
            "Cloud interface 'lo' is the controller loopback or default-route interface",
        ),
        (
            "nat",
            serde_json::json!([{"type":"ethernet","interface":"nat-default0"}]),
            "nat-default0",
            "NAT interface 'lo' is not the configured default",
        ),
    ] {
        let (status, created) = request(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes"),
            Some(serde_json::json!({
                "name": format!("Safe {node_type}"),
                "node_type": node_type,
                "x": 11,
                "ports_mapping": safe_mapping,
                "allow_host_interfaces": []
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "create {node_type}: {created}");
        let node_id = created["node_id"].as_str().unwrap();
        let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");
        let original_name = created["name"].as_str().unwrap().to_owned();

        let (status, error) = request(
            &app,
            Method::PUT,
            node_uri.clone(),
            Some(serde_json::json!({
                "name": format!("Rejected {node_type}"),
                "x": 99,
                "ports_mapping": [{"type":"ethernet","interface":"lo"}]
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "protected {node_type} mapping change: {error}"
        );
        assert!(
            error["message"].as_str().unwrap().contains(expected_policy),
            "unexpected {node_type} mapping rejection: {error}"
        );
        let (status, stored) = request(&app, Method::GET, node_uri.clone(), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(stored["name"], original_name);
        assert_eq!(stored["x"], 11);
        assert_eq!(stored["allow_host_interfaces"], serde_json::json!([]));
        if node_type == "cloud" {
            assert_eq!(stored["ports_mapping"][0]["type"], "udp");
            assert_eq!(stored["ports_mapping"][0]["rport"], 4201);
        } else {
            assert_eq!(
                stored["ports_mapping"][0]["interface"],
                safe_interface
            );
        }

        let (status, allowed) = request(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes"),
            Some(serde_json::json!({
                "name": format!("Allowed {node_type}"),
                "node_type": node_type,
                "x": 11,
                "ports_mapping": [{"type":"ethernet","interface":"lo"}],
                "allow_host_interfaces": ["lo"]
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "create allowed {node_type}: {allowed}");
        let allowed_id = allowed["node_id"].as_str().unwrap();
        let allowed_uri = format!("/v3/projects/{project_id}/nodes/{allowed_id}");
        let (status, error) = request(
            &app,
            Method::PUT,
            allowed_uri.clone(),
            Some(serde_json::json!({
                "x": 99,
                "allow_host_interfaces": [],
                "ports_mapping": [{"type":"ethernet","interface":"eth-route0"}]
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "cleared {node_type} allowlist with mapping change: {error}"
        );
        assert!(
            error["message"].as_str().unwrap().contains("allow_host_interfaces"),
            "unexpected {node_type} clear+mapping rejection: {error}"
        );
        let (status, stored) = request(&app, Method::GET, allowed_uri, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(stored["x"], 11);
        assert_eq!(stored["allow_host_interfaces"], serde_json::json!(["lo"]));
        assert_eq!(stored["ports_mapping"][0]["interface"], "lo");
    }
}

#[tokio::test]
async fn concurrent_generic_node_puts_cannot_persist_invalid_host_policy() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Concurrent host policy PUTs" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();

    for round in 0..6 {
        let (status, created) = request(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes"),
            Some(serde_json::json!({
                "name": format!("Race Cloud {round}"),
                "node_type": "cloud",
                "x": 0,
                "ports_mapping": [{"type":"udp","lport":4300 + round * 2,"rhost":"127.0.0.1","rport":4301 + round * 2}],
                "allow_host_interfaces": ["lo"]
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "create race node: {created}");
        let node_id = created["node_id"].as_str().unwrap().to_owned();
        let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

        let clear_app = app.clone();
        let clear_uri = node_uri.clone();
        let clear = Box::pin(async move {
            request(
                &clear_app,
                Method::PUT,
                clear_uri,
                Some(serde_json::json!({"allow_host_interfaces": [], "x": 101})),
            )
            .await
        }) as futures_util::future::BoxFuture<'static, (StatusCode, Value)>;
        let map_app = app.clone();
        let map_uri = node_uri.clone();
        let map = Box::pin(async move {
            request(
                &map_app,
                Method::PUT,
                map_uri,
                Some(serde_json::json!({
                    "ports_mapping": [{"type":"ethernet","interface":"lo"}],
                    "x": 202
                })),
            )
            .await
        }) as futures_util::future::BoxFuture<'static, (StatusCode, Value)>;
        let results = futures_util::future::join_all([clear, map]).await;
        let statuses = [results[0].0, results[1].0];
        assert!(
            statuses.contains(&StatusCode::OK)
                && statuses.contains(&StatusCode::UNPROCESSABLE_ENTITY),
            "round {round}: expected one success and one policy rejection, got {} and {}",
            results[0].0,
            results[1].0
        );

        let (status, stored) = request(&app, Method::GET, node_uri, None).await;
        assert_eq!(status, StatusCode::OK);
        let mapping_is_loopback = stored["ports_mapping"][0]["interface"] == "lo";
        let allowlist = stored["allow_host_interfaces"].as_array().unwrap();
        assert!(
            !mapping_is_loopback || allowlist.iter().any(|entry| entry == "lo"),
            "round {round}: persisted protected mapping without allowlist: {stored}"
        );
        if results[1].0 == StatusCode::OK {
            assert!(mapping_is_loopback, "round {round}: mapping winner not persisted: {stored}");
            assert_eq!(stored["x"], 202);
        } else {
            assert_eq!(stored["ports_mapping"][0]["type"], "udp");
            assert_eq!(allowlist, &Vec::<Value>::new());
            assert_eq!(stored["x"], 101);
        }
    }
}

#[test]
fn validates_only_runtime_settings_supported_by_each_runtime() {
    let qemu = validate_node_configuration_patch(
        "qemu",
        serde_json::json!({
            "memory": 2048,
            "cpus": 4,
            "adapters": 3,
            "adapter_type": "virtio-net-pci",
            "hda_disk_interface": "scsi",
            "boot_priority": "dc"
        }),
    )
    .unwrap_or_else(|_| panic!("QEMU's implemented settings should be accepted"));
    assert_eq!(qemu["memory"], 2048);
    assert!(
        validate_node_configuration_patch(
            "qemu",
            serde_json::json!({ "adapter_type": "unsupported-nic" })
        )
        .is_err()
    );

    let docker = validate_node_configuration_patch(
        "docker",
        serde_json::json!({
            "memory": 0,
            "cpus": 0.5,
            "adapters": 4,
            "environment": "LAB_MODE=router",
            "extra_hosts": "gateway:192.0.2.1",
            "extra_volumes": ["/etc/lab"],
            "console_type": "none"
        }),
    )
    .unwrap_or_else(|_| panic!("Docker's implemented settings should be accepted"));
    assert_eq!(docker["cpus"], 0.5);
    assert_eq!(docker["console_type"], "none");
    assert!(
        validate_node_configuration_patch(
            "docker",
            serde_json::json!({ "runtime_overlay": "/tmp/image.qcow2" })
        )
        .is_err()
    );

    let vpcs = validate_node_configuration_patch(
        "vpcs",
        serde_json::json!({
            "startup_script": "ip 192.0.2.2/24",
            "console_type": "ssh"
        }),
    )
    .unwrap_or_else(|_| {
        panic!("VPCS startup scripts and GNS3 console types should be configurable")
    });
    assert_eq!(vpcs["startup_script"], "ip 192.0.2.2/24");
    assert_eq!(vpcs["console_type"], "ssh");
    for console_type in ["telnet", "ssh", "none"] {
        assert!(
            validate_node_configuration_patch(
                "vpcs",
                serde_json::json!({"console_type": console_type})
            )
            .is_ok()
        );
    }
    let error =
        validate_node_configuration_patch("vpcs", serde_json::json!({"console_type": "vnc"}))
            .expect_err("VPCS does not support VNC consoles");
    assert!(error.message.contains("expected telnet, ssh, or none"));
    let dynamips = validate_node_configuration_patch(
        "dynamips",
        serde_json::json!({ "startup_config": "hostname R1\n" }),
    )
    .unwrap_or_else(|_| panic!("Dynamips startup config should be configurable"));
    assert_eq!(dynamips["startup_config"], "hostname R1\n");
    let dynamips = validate_node_configuration_patch(
        "dynamips",
        serde_json::json!({ "ram": 512 }),
    )
    .expect("Dynamips RAM is a supported per-node setting");
    assert_eq!(dynamips["ram"], 512);
    assert!(validate_node_configuration_patch(
        "dynamips",
        serde_json::json!({ "runtime_overlay": "/tmp/router.qcow2" })
    )
    .is_err());
    let iou = validate_node_configuration_patch("iou", serde_json::json!({ "name": "Legacy IOU" }))
        .expect("legacy IOU device names remain editable");
    assert_eq!(iou["name"], "Legacy IOU");
    let iou = validate_node_configuration_patch(
        "iou",
        serde_json::json!({ "ram": 512, "ethernet_adapters": 2 }),
    )
    .expect("IOU RAM and adapter counts are supported settings");
    assert_eq!(iou["ram"], 512);
    assert_eq!(iou["ethernet_adapters"], 2);
    assert!(validate_node_configuration_patch(
        "iou",
        serde_json::json!({ "runtime_overlay": "/tmp/router.qcow2" })
    )
    .is_err());
}

#[tokio::test]
async fn vpcs_suspend_matches_gns3_method_not_allowed_behavior() {
    let directory = TempDir::new().expect("temporary VPCS suspend test directory");
    let store = Store::connect(
        directory
            .path()
            .join("vpcs-suspend.sqlite")
            .to_str()
            .expect("UTF-8 database path"),
    )
    .await
    .expect("test database connects");
    let project_id = uuid::Uuid::new_v4();
    let node_id = uuid::Uuid::new_v4();
    sqlx::query("INSERT INTO projects(project_id,name,status,project_json) VALUES(?,?,?,?)")
        .bind(project_id.to_string())
        .bind("VPCS suspend")
        .bind("opened")
        .bind(serde_json::json!({"name":"VPCS suspend"}).to_string())
        .execute(store.pool())
        .await
        .unwrap();
    let node = serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "node_type": "vpcs",
        "name": "PC1",
        "status": "started"
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?,?,?,?,?)")
        .bind(project_id.to_string())
        .bind("node")
        .bind(node_id.to_string())
        .bind("PC1")
        .bind(node.to_string())
        .execute(store.pool())
        .await
        .unwrap();

    let state = AppState::new(store);
    let error = match suspend_node(State(state), Path((project_id, node_id)), axum::extract::Query(Default::default())).await {
        Ok(_) => panic!("VPCS suspend should be rejected"),
        Err(error) => error,
    };
    assert_eq!(error.status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn forwarded_proxy_headers_keep_bearer_authentication_enforced() {
    let directory = TempDir::new().expect("temporary proxy-auth test directory");
    let store = Store::connect_unseeded(
        directory
            .path()
            .join("proxy-auth.sqlite")
            .to_str()
            .expect("UTF-8 database path"),
    )
    .await
    .expect("test database connects without auth bootstrap");
    let initial_password_path = directory.path().join("initial-password.txt");
    auth::initialize(store.pool(), true, &initial_password_path)
        .await
        .expect("auth bootstrap completes");
    let password =
        std::fs::read_to_string(initial_password_path).expect("initial password file is readable");
    let app = router(AppState::new(store));

    let login = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v3/access/users/authenticate")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "username":"admin",
                        "password":password.trim()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let login_body: Value =
        serde_json::from_slice(&login.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let token = login_body["access_token"].as_str().unwrap();

    let without_token = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v3/access/users/me")
                .header("x-forwarded-for", "198.51.100.27")
                .header("x-forwarded-proto", "https")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(without_token.status(), StatusCode::UNAUTHORIZED);

    let with_token = app
        .oneshot(
            Request::builder()
                .uri("/v3/access/users/me")
                .header("x-forwarded-for", "198.51.100.27")
                .header("x-forwarded-proto", "https")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(with_token.status(), StatusCode::OK);
}

#[test]
fn sparse_dynamips_template_options_use_platform_defaults() {
    let mut template = serde_json::json!({
        "dynamips_id": null,
        "platform": "c3725",
        "slot0": "GT96100-FE",
        "slot1": null,
        "wic0": null,
        "mmap": null,
        "sparsemem": null,
        "clock_divisor": null,
        "private_config": null,
        "console_type": null,
        "mac_addr": "",
        "system_id": "FTX0945W0MY",
        "iomem": null
    })
    .as_object()
    .expect("template JSON is an object")
    .clone();

    let options = dynamips_options_from_template(&mut template, 7)
        .unwrap_or_else(|_| panic!("allocated runtime ID should make the template settings valid"));

    assert_eq!(options.dynamips_id, 7);
    assert_eq!(template["dynamips_id"], 7);
    assert_eq!(options.slots[0].as_deref(), Some("GT96100-FE"));
    assert_eq!(options.wics[0], None);
    assert_eq!(options.mac_addr, None);
    assert_eq!(options.iomem, None);
    assert!(options.mmap);
    assert!(options.sparsemem);
    assert_eq!(options.clock_divisor, 8);
    assert!(options.l1_keepalives);
    assert!(options.private_config.is_empty());
    assert_eq!(options.console_type, "telnet");
}

#[tokio::test]
async fn nat_combined_allowlist_and_mapping_updates_succeed_via_put_and_config() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "NAT combined updates" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, created) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name": "NAT1",
            "node_type": "nat",
            "x": 1,
            "ports_mapping": [{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces": ["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create NAT: {created}");
    let node_id = created["node_id"].as_str().unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    // Repair the mapping and clear the allowlist in one generic PUT.
    let (status, updated) = request(
        &app,
        Method::PUT,
        node_uri.clone(),
        Some(serde_json::json!({
            "name": "NAT repaired",
            "x": 9,
            "ports_mapping": [{"type":"ethernet","interface":"nat-default0"}],
            "allow_host_interfaces": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "NAT combined repair PUT: {updated}");
    assert_eq!(updated["ports_mapping"][0]["interface"], "nat-default0");
    assert_eq!(updated["nat_interface"], "nat-default0");
    assert_eq!(updated["allow_host_interfaces"], serde_json::json!([]));
    assert_eq!(updated["x"], 9);
    assert_eq!(updated["name"], "NAT repaired");

    // A combined grant and protected mapping also validates the final state.
    let (status, updated) = request(
        &app,
        Method::PUT,
        node_uri.clone(),
        Some(serde_json::json!({
            "ports_mapping": [{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces": [" lo ", "lo"],
            "x": 10
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "NAT combined grant PUT: {updated}");
    assert_eq!(updated["ports_mapping"][0]["interface"], "lo");
    assert_eq!(updated["nat_interface"], "lo");
    assert_eq!(updated["allow_host_interfaces"], serde_json::json!(["lo"]));
    assert_eq!(updated["x"], 10);

    // The /config route supports the same combined NAT update.
    let config_uri = format!("/v3/projects/{project_id}/nodes/{node_id}/config");
    let (status, configured) = request(
        &app,
        Method::PUT,
        config_uri,
        Some(serde_json::json!({
            "ports_mapping": [{"type":"ethernet","interface":"nat-default0"}],
            "allow_host_interfaces": [],
            "name": "NAT configured"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "NAT combined /config: {configured}");
    assert_eq!(configured["ports_mapping"][0]["interface"], "nat-default0");
    assert_eq!(configured["nat_interface"], "nat-default0");
    assert_eq!(configured["allow_host_interfaces"], serde_json::json!([]));
    assert_eq!(configured["name"], "NAT configured");

    let (status, stored) = request(&app, Method::GET, node_uri, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored["ports_mapping"][0]["interface"], "nat-default0");
    assert_eq!(stored["allow_host_interfaces"], serde_json::json!([]));
    assert_eq!(stored["name"], "NAT configured");
}

#[tokio::test]
async fn rejected_multifield_generic_put_does_not_persist_runtime_half() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Atomic generic PUT" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, created) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name": "Original cloud",
            "node_type": "cloud",
            "x": 11,
            "y": 22,
            "ports_mapping": [{"type":"udp","lport":4100,"rhost":"127.0.0.1","rport":4101}],
            "allow_host_interfaces": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create cloud: {created}");
    let node_id = created["node_id"].as_str().unwrap();
    let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");

    for (case, body) in [
        (
            "new protected mapping plus invalid ordinary name type",
            serde_json::json!({
                "ports_mapping": [{"type":"ethernet","interface":"lo"}],
                "allow_host_interfaces": ["lo"],
                "name": 7,
                "x": 99
            }),
        ),
        (
            "new runtime mapping plus null name",
            serde_json::json!({
                "ports_mapping": [{"type":"udp","lport":4200,"rhost":"127.0.0.1","rport":4201}],
                "name": null,
                "x": 99
            }),
        ),
    ] {
        let (status, error) = request(&app, Method::PUT, node_uri.clone(), Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{case}: {error}");
        assert!(
            error["message"].as_str().unwrap().contains("name"),
            "{case}: {error}"
        );
        let (status, stored) = request(&app, Method::GET, node_uri.clone(), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(stored["name"], "Original cloud", "{case}");
        assert_eq!(stored["x"], 11, "{case}");
        assert_eq!(stored["y"], 22, "{case}");
        assert_eq!(stored["allow_host_interfaces"], serde_json::json!([]), "{case}");
        assert_eq!(stored["ports_mapping"][0]["type"], "udp", "{case}");
        assert_eq!(stored["ports_mapping"][0]["lport"], 4100, "{case}");
        assert_eq!(stored["ports_mapping"][0]["rport"], 4101, "{case}");
    }
}

#[tokio::test]
async fn snapshot_restore_rejects_host_policy_violations_without_changing_topology() {
    let (app, directory) = test_router().await;
    let store = Store::connect(
        directory
            .path()
            .join("controller.sqlite")
            .to_str()
            .expect("test database path is UTF-8"),
    )
    .await
    .expect("test database reconnects");
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Snapshot policy restore" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, created) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({
            "name": "Safe cloud",
            "node_type": "cloud",
            "x": 12,
            "ports_mapping": [{"type":"udp","lport":4300,"rhost":"127.0.0.1","rport":4301}],
            "allow_host_interfaces": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create cloud: {created}");
    let node_id = created["node_id"].as_str().unwrap().to_owned();
    let (status, snapshot) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        Some(serde_json::json!({ "name": "Before policy break" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();

    let stored_json: String = sqlx::query_scalar(
        "SELECT topology_json FROM project_snapshots WHERE project_id=? AND snapshot_id=?",
    )
    .bind(&project_id)
    .bind(&snapshot_id)
    .fetch_one(store.pool())
    .await
    .unwrap();
    let mut stored_snapshot: Value = serde_json::from_str(&stored_json).unwrap();
    let mut changed = false;
    for item in stored_snapshot["objects"]
        .as_array_mut()
        .expect("snapshot objects are an array")
    {
        if item["kind"] == "node" {
            item["value"]["ports_mapping"] =
                serde_json::json!([{"type":"ethernet","interface":"lo"}]);
            item["value"]["allow_host_interfaces"] = serde_json::json!([]);
            changed = true;
        }
    }
    assert!(changed, "snapshot contained the cloud node");
    sqlx::query("UPDATE project_snapshots SET topology_json=? WHERE project_id=? AND snapshot_id=?")
        .bind(stored_snapshot.to_string())
        .bind(&project_id)
        .bind(&snapshot_id)
        .execute(store.pool())
        .await
        .unwrap();

    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "restore: {error}");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("allow_host_interfaces"),
        "unexpected restore rejection: {error}"
    );
    let (status, stored) = request(
        &app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes/{node_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored["name"], "Safe cloud");
    assert_eq!(stored["x"], 12);
    assert_eq!(stored["ports_mapping"][0]["type"], "udp");
    assert_eq!(stored["ports_mapping"][0]["rport"], 4301);
    assert_eq!(stored["allow_host_interfaces"], serde_json::json!([]));
}

#[tokio::test]
async fn duplicate_node_validates_builtin_host_policy_before_creating_a_node() {
    let (app, directory) = test_router().await;
    let store = Store::connect(
        directory
            .path()
            .join("controller.sqlite")
            .to_str()
            .expect("test database path is UTF-8"),
    )
    .await
    .expect("test database reconnects");
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Duplicate policy validation" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let invalid_node_id = Uuid::new_v4().to_string();
    let invalid_node = serde_json::json!({
        "node_id": invalid_node_id,
        "project_id": project_id,
        "name": "Broken cloud",
        "node_type": "cloud",
        "compute_id": "local",
        "ports_mapping": [{"type":"ethernet","interface":"lo"}],
        "allow_host_interfaces": [],
        "status": "started",
        "x": 0,
        "y": 0,
        "z": 1
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Broken cloud', ?)")
        .bind(&project_id)
        .bind(&invalid_node_id)
        .bind(invalid_node.to_string())
        .execute(store.pool())
        .await
        .unwrap();

    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{invalid_node_id}/duplicate"),
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "duplicate: {error}");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("allow_host_interfaces"),
        "unexpected duplicate rejection: {error}"
    );
    let (status, nodes) = request(
        &app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(nodes.as_array().unwrap().len(), 1);
    assert_eq!(nodes[0]["node_id"], invalid_node_id);
}
