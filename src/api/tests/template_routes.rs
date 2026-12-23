use super::*;

#[tokio::test]
async fn templates_create_nodes_with_real_runtime_lifecycle_routes() {
    let (app, directory) = test_router().await;
    create_custom_from_runtime(&app, "docker", "Alpine custom").await;
    let (status, templates) = request(&app, Method::GET, "/v3/templates".into(), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(templates.as_array().unwrap().iter().any(|template| {
        template["template_type"] == "vpcs" && template["name"] == "VPCS"
    }));
    let (filtered_status, filtered) = request(&app, Method::GET, "/v3/templates?name=VPCS".into(), None).await;
    assert_eq!(filtered_status, StatusCode::OK);
    assert_eq!(filtered.as_array().unwrap().len(), 1);
    assert_eq!(filtered[0]["name"], "VPCS");
    let template = templates
        .as_array()
        .unwrap()
        .iter()
        .find(|template| template["template_type"] == "docker")
        .expect("local Docker image template is listed");
    let template = template["template_id"].as_str().expect("template UUID");

    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Runtime lab" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, node) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/templates/{template}"),
        Some(serde_json::json!({
            "name": "Alpine node",
            "x": 24,
            "y": -18,
            "start_command": "/bin/sh -c 'sleep 3600'"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(node["image"], "alpine:latest");
    assert_eq!(node["x"], 24);
    assert_eq!(node["start_command"], "/bin/sh -c 'sleep 3600'");

    let node_id = node["node_id"].as_str().unwrap();
    let (status, configured) = request(
        &app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{node_id}/config"),
        Some(serde_json::json!({
            "memory": 256,
            "cpus": 1.5,
            "adapters": 2,
            "environment": "LAB_ROLE=router",
            "extra_hosts": "gateway:192.0.2.1",
            "extra_volumes": ["/etc/lab"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(configured["memory"], 256);
    assert_eq!(configured["cpus"], 1.5);
    assert_eq!(configured["adapters"], 2);
    assert_eq!(configured["environment"], "LAB_ROLE=router");
    assert_eq!(configured["extra_hosts"], "gateway:192.0.2.1");
    assert_eq!(configured["extra_volumes"], serde_json::json!(["/etc/lab"]));
    let docker_arguments = std::fs::read_to_string(directory.path().join("docker-arguments.log"))
        .expect("Docker create arguments were recorded");
    let creates = docker_arguments
        .lines()
        .filter(|line| line.starts_with("create "))
        .collect::<Vec<_>>();
    assert!(
        creates.len() >= 2,
        "the edit replaces the stopped container"
    );
    assert!(creates.iter().all(|line| line.contains("--network none")));
    assert!(creates.iter().all(|line| line.contains("--privileged")));
    assert!(creates.iter().any(|line| line.contains("--memory 256m")));
    assert!(creates.iter().any(|line| line.contains("--cpus 1.5")));
    assert!(
        creates
            .iter()
            .any(|line| line.contains("--env LAB_ROLE=router"))
    );

    let (status, node) = request(
        &app,
        Method::POST,
        format!(
            "/v3/projects/{project_id}/nodes/{}/start",
            node["node_id"].as_str().unwrap()
        ),
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(node["status"], "started");
    let (status, error) = request(
        &app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{node_id}/config"),
        Some(serde_json::json!({ "memory": 512 })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("Stop this device")
    );

    let (status, node) = request(
        &app,
        Method::POST,
        format!(
            "/v3/projects/{project_id}/nodes/{}/stop",
            node["node_id"].as_str().unwrap()
        ),
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(node["status"], "stopped");
}

#[tokio::test]
async fn saved_runtime_templates_create_nodes_with_their_settings() {
    let (app, directory) = test_router_with_vpcs(true).await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Saved template lab" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let qemu_image = directory.path().join("qemu-images/router.qcow2");

    let (status, vpcs_template) = request(
        &app,
        Method::POST,
        "/v3/templates".into(),
        Some(serde_json::json!({
            "name": "Saved VPCS",
            "template_type": "vpcs",
            "adapters": 1,
            "startup_script": "ip 192.0.2.10/24",
            "base_script_file": "configs/base.vpc",
            "console_type": "telnet",
            "console_auto_start": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, docker_template) = request(
        &app,
        Method::POST,
        "/v3/templates".into(),
        Some(serde_json::json!({
            "name": "Saved Docker",
            "template_type": "docker",
            "image": "alpine:latest",
            "start_command": "sleep 321",
            "adapters": 3,
            "memory": 256,
            "cpus": 1.5,
            "environment": "ROLE=router",
            "extra_hosts": "gateway:192.0.2.1",
            "extra_volumes": ["/etc/lab"],
            "console_type": "telnet",
            "console_resolution": "1280x720",
            "console_http_port": 8080,
            "console_http_path": "/console",
            "aux_type": "none",
            "custom_adapters": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, qemu_template) = request(
        &app,
        Method::POST,
        "/v3/templates".into(),
        Some(serde_json::json!({
            "name": "Saved QEMU",
            "template_type": "qemu",
            "hda_disk_image": qemu_image,
            "adapters": 2,
            "memory": 96,
            "cpus": 2,
            "platform": "x86_64",
            "adapter_type": "e1000",
            "hda_disk_interface": "ide",
            "boot_priority": "c",
            "linked_clone": false
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, vpcs_node) = request(
        &app,
        Method::POST,
        format!(
            "/v3/projects/{project_id}/templates/{}",
            vpcs_template["template_id"].as_str().unwrap()
        ),
        Some(serde_json::json!({ "name": "Map VPCS", "x": 12, "y": 34 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(vpcs_node["startup_script"], "ip 192.0.2.10/24");
    assert_eq!(vpcs_node["base_script_file"], "configs/base.vpc");
    assert_eq!(vpcs_node["console_auto_start"], true);
    assert_eq!(vpcs_node["x"], 12);

    let (status, docker_node) = request(
        &app,
        Method::POST,
        format!(
            "/v3/projects/{project_id}/templates/{}",
            docker_template["template_id"].as_str().unwrap()
        ),
        Some(serde_json::json!({ "name": "Map Docker" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(docker_node["image"], "alpine:latest");
    assert_eq!(docker_node["start_command"], "sleep 321");
    assert_eq!(docker_node["adapters"], 3);
    assert_eq!(docker_node["memory"], 256);
    assert_eq!(docker_node["cpus"], 1.5);
    assert_eq!(docker_node["environment"], "ROLE=router");
    assert_eq!(docker_node["extra_hosts"], "gateway:192.0.2.1");
    assert_eq!(
        docker_node["extra_volumes"],
        serde_json::json!(["/etc/lab"])
    );
    assert_eq!(docker_node["console_resolution"], "1280x720");

    let (status, qemu_node) = request(
        &app,
        Method::POST,
        format!(
            "/v3/projects/{project_id}/templates/{}",
            qemu_template["template_id"].as_str().unwrap()
        ),
        Some(serde_json::json!({ "name": "Map QEMU" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "QEMU template add: {qemu_node}"
    );
    assert_eq!(
        qemu_node["hda_disk_image"].as_str(),
        Some(qemu_image.to_str().unwrap())
    );
    assert_eq!(qemu_node["adapters"], 2);
    assert_eq!(qemu_node["memory"], 96);
    assert_eq!(qemu_node["cpus"], 2);
    assert_eq!(qemu_node["maxcpus"], 2);
    assert_eq!(qemu_node["linked_clone"], false);
}

#[tokio::test]
async fn rejects_unsupported_node_types() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Runtime compatibility" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, error) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        Some(serde_json::json!({ "name": "Fake device", "node_type": "not-a-runtime" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("Unsupported node type")
    );
}

#[tokio::test]
async fn builtin_templates_create_persistent_nodes_with_gns3_ports() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Builtin nodes" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();

    let (status, templates) = request(&app, Method::GET, "/v3/templates".into(), None).await;
    assert_eq!(status, StatusCode::OK);
    let switch_template = templates
        .as_array()
        .unwrap()
        .iter()
        .find(|template| template["template_type"] == "ethernet_switch")
        .unwrap();
    assert_eq!(
        switch_template["ports_mapping"].as_array().unwrap().len(),
        8
    );
    let template_id = switch_template["template_id"].as_str().unwrap();

    let (status, switch) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/templates/{template_id}"),
        Some(serde_json::json!({
            "name": "SW1",
            "ports_mapping": [
                {"type":"access", "vlan":10},
                {"type":"access", "vlan":20}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(switch["node_type"], "ethernet_switch");
    assert_eq!(switch["status"], "started");
    assert_eq!(switch["ports_mapping"][0]["name"], "Ethernet0");
    assert_eq!(switch["ports_mapping"][1]["port_number"], 1);
    assert_eq!(switch["ports_mapping"][1]["vlan"], 20);

    let (status, nodes) = request(
        &app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(nodes.as_array().unwrap().len(), 1);
    assert_eq!(nodes[0]["node_id"], switch["node_id"]);
}

#[tokio::test]
async fn builtin_template_route_forwards_cloud_console_and_nat_host_allowlist() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Builtin template options" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (_, templates) = request(&app, Method::GET, "/v3/templates".into(), None).await;
    let templates = templates.as_array().unwrap();

    let cloud_template = templates
        .iter()
        .find(|template| template["template_type"] == "cloud")
        .unwrap();
    let (status, cloud) = request(
        &app,
        Method::POST,
        format!(
            "/v3/projects/{project_id}/templates/{}",
            cloud_template["template_id"].as_str().unwrap()
        ),
        Some(serde_json::json!({
            "name": "CloudTemplate",
            "ports_mapping": [{"type":"udp","lport":4001,"rhost":"127.0.0.1","rport":4002}],
            "remote_console_host": "192.0.2.10",
            "remote_console_port": 2323,
            "remote_console_type": "telnet",
            "remote_console_http_path": "/console"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(cloud["node_type"], "cloud");
    assert_eq!(cloud["ports_mapping"][0]["type"], "udp");
    assert_eq!(cloud["remote_console_host"], "192.0.2.10");
    assert_eq!(cloud["remote_console_port"], 2323);
    assert_eq!(cloud["remote_console_type"], "telnet");
    assert_eq!(cloud["remote_console_http_path"], "/console");

    let nat_template = templates
        .iter()
        .find(|template| template["template_type"] == "nat")
        .unwrap();
    let (status, nat) = request(
        &app,
        Method::POST,
        format!(
            "/v3/projects/{project_id}/templates/{}",
            nat_template["template_id"].as_str().unwrap()
        ),
        Some(serde_json::json!({
            "name": "NATTemplate",
            "ports_mapping": [{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces": ["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(nat["node_type"], "nat");
    assert_eq!(nat["allow_host_interfaces"], serde_json::json!(["lo"]));
    assert_eq!(nat["ports_mapping"][0]["interface"], "lo");
    assert_eq!(nat["nat_interface"], "lo");
}

#[tokio::test]
async fn node_batch_obeys_strict_names_and_continues_after_conflict() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(&app, Method::POST, "/v3/projects".into(), Some(serde_json::json!({"name":"Batch lab"}))).await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, results) = request(&app, Method::POST, format!("/v3/projects/{project_id}/nodes/batch"), Some(serde_json::json!([
        {"node_type":"ethernet_switch","name":"SW1"},
        {"node_type":"ethernet_switch","name":"SW1","strict_names":true},
        {"node_type":"ethernet_switch","name":"SW2"},
        {"node_type":"ethernet_switch","name":"SW1"}
    ]))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(results[0]["status_code"], 201);
    assert_eq!(results[1]["status_code"], 409);
    assert_eq!(results[2]["status_code"], 201);
    assert_eq!(results[3]["status_code"], 201);
    assert_eq!(results[3]["node"]["name"], "SW3");
    assert_eq!(results[1]["error"]["code"], "conflict");
}

#[tokio::test]
async fn iou_templates_and_nodes_persist_without_an_iou_runtime() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({"name":"IOU metadata"})),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, template) = request(&app, Method::POST, "/v3/templates".into(), Some(serde_json::json!({
        "name":"IOU L2", "template_type":"iou", "path":"/images/iou.bin", "ram":512, "nvram":384,
        "ethernet_adapters":4, "serial_adapters":1, "console_type":"telnet", "startup_config":"hostname %h"
    }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let template_id = template["template_id"].as_str().unwrap();
    let (status, updated) = request(
        &app,
        Method::PUT,
        format!("/v3/templates/{template_id}"),
        Some(serde_json::json!({"nvram":512})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["nvram"], 512);
    let (status, node) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/templates/{template_id}"),
        Some(serde_json::json!({"name":"R1", "x":20, "startup_config":"hostname R1"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(node["node_type"], "iou");
    assert_eq!(node["path"], "/images/iou.bin");
    assert_eq!(node["nvram"], 512);
    assert_eq!(node["startup_config"], "hostname R1");
    assert_eq!(node["runtime_supported"], false);
    let node_id = node["node_id"].as_str().unwrap();
    let (status, updated_node) = request(
        &app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{node_id}/config"),
        Some(serde_json::json!({"nvram":768,"private_config":"enable secret test"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated_node["nvram"], 768);
    assert_eq!(updated_node["private_config"], "enable secret test");
    let (status, unavailable) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{node_id}/start"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        unavailable["message"]
            .as_str()
            .unwrap()
            .contains("IOU runtime binary is not installed")
    );
    let (status, _) = request(
        &app,
        Method::DELETE,
        format!("/v3/projects/{project_id}/nodes/{node_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn iou_license_settings_store_the_iourc_content_and_license_check_flag() {
    let (app, _directory) = test_router().await;
    let (status, defaults) = request(&app, Method::GET, "/v3/iou_license".into(), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(defaults["license_check"], false);
    let (status, updated) = request(
        &app,
        Method::PUT,
        "/v3/iou_license".into(),
        Some(serde_json::json!({
            "iourc_content":"[license]\n gnsi = 0123456789abcdef;",
            "license_check":true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["license_check"], true);
    assert_eq!(updated["iourc_content"], "[license]\n gnsi = 0123456789abcdef;");
    let (_, stored) = request(&app, Method::GET, "/v3/iou_license".into(), None).await;
    assert_eq!(stored, updated);
}

#[tokio::test]
async fn builtin_template_use_rejects_protected_loopback_without_allowlist() {
    let (app, _directory) = test_router().await;
    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Builtin template policy" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (_, templates) = request(&app, Method::GET, "/v3/templates".into(), None).await;
    let templates = templates.as_array().unwrap();

    for (template_type, expected_message) in [
        (
            "cloud",
            "Cloud interface 'lo' is the controller loopback or default-route interface",
        ),
        ("nat", "NAT interface 'lo' is not the configured default"),
    ] {
        let template_id = templates
            .iter()
            .find(|template| template["template_type"] == template_type)
            .unwrap()["template_id"]
            .as_str()
            .unwrap();
        let (status, error) = request(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/templates/{template_id}"),
            Some(serde_json::json!({
                "name": format!("Rejected {template_type} template node"),
                "ports_mapping": [{"type":"ethernet","interface":"lo"}]
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "template {template_type}: {error}"
        );
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains(expected_message),
            "unexpected {template_type} policy rejection: {message}"
        );
        assert!(message.contains("allow_host_interfaces"));

        let (status, nodes) = request(
            &app,
            Method::GET,
            format!("/v3/projects/{project_id}/nodes"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            nodes.as_array().unwrap().is_empty(),
            "rejected {template_type} template use persisted a node: {nodes}"
        );
    }
}

#[tokio::test]
async fn builtin_template_use_rejects_non_superadmin_host_interface_allowlist() {
    let directory = TempDir::new().expect("temporary authenticated template directory");
    let store = Store::connect_unseeded(
        directory
            .path()
            .join("template-auth.sqlite")
            .to_str()
            .expect("UTF-8 database path"),
    )
    .await
    .expect("test database connects without auth bootstrap");
    let pool = store.pool().clone();
    let initial_password_path = directory.path().join("initial-password.txt");
    auth::initialize(store.pool(), true, &initial_password_path)
        .await
        .expect("auth bootstrap completes");
    sqlx::query("UPDATE auth_users SET must_change_password = 0 WHERE username = 'admin'")
        .execute(&pool)
        .await
        .unwrap();
    let admin_password =
        std::fs::read_to_string(&initial_password_path).expect("initial password file is readable");
    let app = router(
        AppState::new(store)
            .with_host_interface_validation(test_host_interface_validation(&directory)),
    );

    let (status, admin_session) = request(
        &app,
        Method::POST,
        "/v3/access/users/authenticate".into(),
        Some(serde_json::json!({
            "username": "admin",
            "password": admin_password.trim()
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "admin login: {admin_session}");
    let admin_token = admin_session["access_token"].as_str().unwrap().to_owned();

    let (status, operator) = request_as(
        &app,
        Method::POST,
        "/v3/access/users".into(),
        &admin_token,
        Some(serde_json::json!({
            "username": "operator",
            "password": "operator-password"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create operator: {operator}");
    let operator_id = operator["user_id"].as_str().unwrap().to_owned();
    let role_id: String = sqlx::query_scalar("SELECT role_id FROM auth_roles WHERE name = 'User'")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO auth_acl (ace_id, ace_type, path, propagate, allowed, user_id, role_id) VALUES (?, 'user', '/', 1, 1, ?, ?)")
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&operator_id)
        .bind(&role_id)
        .execute(&pool)
        .await
        .unwrap();

    let (status, operator_session) = request(
        &app,
        Method::POST,
        "/v3/access/users/authenticate".into(),
        Some(serde_json::json!({
            "username": "operator",
            "password": "operator-password"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "operator login: {operator_session}"
    );
    let operator_token = operator_session["access_token"].as_str().unwrap().to_owned();

    let (status, project) = request_as(
        &app,
        Method::POST,
        "/v3/projects".into(),
        &admin_token,
        Some(serde_json::json!({ "name": "Template auth lab" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, templates) = request_as(
        &app,
        Method::GET,
        "/v3/templates".into(),
        &admin_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let templates = templates.as_array().unwrap();

    for template_type in ["cloud", "nat"] {
        let template_id = templates
            .iter()
            .find(|template| template["template_type"] == template_type)
            .unwrap()["template_id"]
            .as_str()
            .unwrap();
        let (status, error) = request_as(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/templates/{template_id}"),
            &operator_token,
            Some(serde_json::json!({
                "name": format!("Forbidden {template_type} template node"),
                "ports_mapping": [{"type":"ethernet","interface":"lo"}],
                "allow_host_interfaces": ["lo"]
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "non-superadmin {template_type} template use: {error}"
        );
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("super administrator"),
            "unexpected {template_type} rejection: {error}"
        );

        let (status, nodes) = request_as(
            &app,
            Method::GET,
            format!("/v3/projects/{project_id}/nodes"),
            &admin_token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            nodes.as_array().unwrap().is_empty(),
            "forbidden {template_type} template use persisted a node: {nodes}"
        );

        for (case, allowlist) in [
            ("mixed", serde_json::json!(["lo", 7])),
            ("unsafe", serde_json::json!(["lo\nstop"])),
        ] {
            let (status, error) = request_as(
                &app,
                Method::POST,
                format!("/v3/projects/{project_id}/templates/{template_id}"),
                &operator_token,
                Some(serde_json::json!({
                    "name": format!("Malformed {case} {template_type} template node"),
                    "ports_mapping": [{"type":"ethernet","interface":"lo"}],
                    "allow_host_interfaces": allowlist
                })),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "non-superadmin malformed {template_type} template use ({case}): {error}"
            );
            assert!(
                error["message"]
                    .as_str()
                    .unwrap()
                    .contains("super administrator"),
                "unexpected {template_type} malformed template rejection ({case}): {error}"
            );
            let (status, nodes) = request_as(
                &app,
                Method::GET,
                format!("/v3/projects/{project_id}/nodes"),
                &admin_token,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert!(
                nodes.as_array().unwrap().is_empty(),
                "malformed {template_type} template grant persisted a node: {nodes}"
            );
        }
    }

    for (node_type, ports_mapping) in [
        (
            "cloud",
            serde_json::json!([
                {"type":"udp","lport":4001,"rhost":"127.0.0.1","rport":4002}
            ]),
        ),
        (
            "nat",
            serde_json::json!([{"type":"ethernet","interface":"nat-default0"}]),
        ),
    ] {
        let (status, node) = request_as(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes"),
            &admin_token,
            Some(serde_json::json!({
                "name": format!("Admin {node_type} node"),
                "node_type": node_type,
                "x": 5,
                "ports_mapping": ports_mapping,
                "allow_host_interfaces": []
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "create admin {node_type} node: {node}"
        );
        let node_id = node["node_id"].as_str().unwrap();
        let node_uri = format!("/v3/projects/{project_id}/nodes/{node_id}");
        let forbidden_patch = if node_type == "cloud" {
            serde_json::json!({
                "allow_host_interfaces": [" lo "],
                "ports_mapping": [{"type":"ethernet","interface":"lo"}],
                "x": 88
            })
        } else {
            serde_json::json!({
                "allow_host_interfaces": [" lo "],
                "x": 88
            })
        };
        let (status, error) = request_as(
            &app,
            Method::PUT,
            node_uri.clone(),
            &operator_token,
            Some(forbidden_patch),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "non-superadmin {node_type} node PUT: {error}"
        );
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("super administrator"),
            "unexpected {node_type} generic PUT rejection: {error}"
        );
        let (status, stored) = request_as(
            &app,
            Method::GET,
            node_uri.clone(),
            &admin_token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            stored["x"], 5,
            "forbidden {node_type} PUT persisted an unrelated field"
        );
        assert_eq!(stored["allow_host_interfaces"], serde_json::json!([]));
        if node_type == "cloud" {
            assert_eq!(stored["ports_mapping"][0]["type"], "udp");
            assert_eq!(stored["ports_mapping"][0]["rport"], 4002);
        } else {
            assert_eq!(
                stored["ports_mapping"][0]["interface"],
                "nat-default0"
            );
        }

        for (case, allowlist) in [
            ("mixed", serde_json::json!(["lo", 7])),
            ("unsafe", serde_json::json!(["lo\nstop"])),
        ] {
            let (status, error) = request_as(
                &app,
                Method::PUT,
                node_uri.clone(),
                &operator_token,
                Some(serde_json::json!({
                    "allow_host_interfaces": allowlist,
                    "x": 88
                })),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "non-superadmin malformed {node_type} PUT ({case}): {error}"
            );
            assert!(
                error["message"]
                    .as_str()
                    .unwrap()
                    .contains("super administrator"),
                "unexpected {node_type} malformed PUT rejection ({case}): {error}"
            );
            let config_uri = format!("/v3/projects/{project_id}/nodes/{node_id}/config");
            let (status, error) = request_as(
                &app,
                Method::PUT,
                config_uri.clone(),
                &operator_token,
                Some(serde_json::json!({
                    "allow_host_interfaces": allowlist,
                    "name": "Hacked",
                    "x": 88
                })),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "non-superadmin malformed {node_type} /config ({case}): {error}"
            );
            assert!(
                error["message"]
                    .as_str()
                    .unwrap()
                    .contains("super administrator"),
                "unexpected {node_type} malformed /config rejection ({case}): {error}"
            );
            let (status, error) = request_as(
                &app,
                Method::PUT,
                config_uri,
                &operator_token,
                Some(serde_json::json!({
                    "properties": {
                        "allow_host_interfaces": allowlist,
                        "name": "Hacked"
                    }
                })),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "non-superadmin malformed wrapped {node_type} /config ({case}): {error}"
            );
            assert!(
                error["message"]
                    .as_str()
                    .unwrap()
                    .contains("super administrator"),
                "unexpected wrapped {node_type} malformed /config rejection ({case}): {error}"
            );
            let (status, current) = request_as(
                &app,
                Method::GET,
                node_uri.clone(),
                &admin_token,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(current["x"], 5, "{node_type} {case} wrote x");
            assert_eq!(
                current["name"],
                format!("Admin {node_type} node"),
                "{node_type} {case} wrote name"
            );
            assert_eq!(
                current["allow_host_interfaces"],
                serde_json::json!([]),
                "{node_type} {case} wrote allowlist"
            );
        }

        let (status, error) = request_as(
            &app,
            Method::PUT,
            node_uri.clone(),
            &operator_token,
            Some(serde_json::json!({
                "allow_host_interfaces": "lo",
                "x": 88
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "scalar allowlist stays a normalization error for {node_type}: {error}"
        );
    }

    // Padded or reordered copies of existing entries are not new grants, so a
    // non-superadmin may submit them and they are stored canonically.
    let (status, node) = request_as(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &admin_token,
        Some(serde_json::json!({
            "name": "Canonical allowlist node",
            "node_type": "cloud",
            "x": 5,
            "ports_mapping": [{"type":"udp","lport":4500,"rhost":"127.0.0.1","rport":4501}],
            "allow_host_interfaces": ["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create canonical node: {node}");
    let canonical_uri = format!(
        "/v3/projects/{project_id}/nodes/{}",
        node["node_id"].as_str().unwrap()
    );
    let (status, updated) = request_as(
        &app,
        Method::PUT,
        canonical_uri.clone(),
        &operator_token,
        Some(serde_json::json!({
            "allow_host_interfaces": [" lo ", "lo", "lo "],
            "x": 91
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "canonical existing allowlist: {updated}");
    assert_eq!(updated["allow_host_interfaces"], serde_json::json!(["lo"]));
    assert_eq!(updated["x"], 91);
    let canonical_id = node["node_id"].as_str().unwrap().to_owned();
    let (status, stored) = request_as(
        &app,
        Method::GET,
        canonical_uri.clone(),
        &admin_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored["allow_host_interfaces"], serde_json::json!(["lo"]));

    let (_, nodes_before) = request_as(
        &app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes"),
        &admin_token,
        None,
    )
    .await;
    let count_before = nodes_before.as_array().unwrap().len();
    let duplicate_uri = format!("/v3/projects/{project_id}/nodes/{canonical_id}/duplicate");
    // Mirror snapshot restore: a non-superadmin duplicate strips the saved
    // grant instead of failing; the safe UDP mapping remains valid.
    let (status, duplicated) = request_as(
        &app,
        Method::POST,
        duplicate_uri.clone(),
        &operator_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "non-superadmin duplicate with stripped grant: {duplicated}"
    );
    assert_ne!(duplicated["node_id"], canonical_id);
    assert_eq!(
        duplicated["allow_host_interfaces"],
        serde_json::json!([]),
        "non-superadmin duplicate kept the saved grant: {duplicated}"
    );
    assert_eq!(duplicated["ports_mapping"][0]["type"], "udp");
    let (_, nodes_after) = request_as(
        &app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes"),
        &admin_token,
        None,
    )
    .await;
    assert_eq!(
        nodes_after.as_array().unwrap().len(),
        count_before + 1,
        "stripped duplicate did not persist exactly one node: {nodes_after}"
    );

    let (status, admin_duplicated) = request_as(
        &app,
        Method::POST,
        duplicate_uri,
        &admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "superadmin duplicate of allowed node: {admin_duplicated}"
    );
    assert_ne!(admin_duplicated["node_id"], canonical_id);
    assert_eq!(
        admin_duplicated["allow_host_interfaces"],
        serde_json::json!(["lo"]),
        "superadmin duplicate lost the authorized grant: {admin_duplicated}"
    );
}

struct OperatorAuthFixture {
    app: axum::Router,
    directory: TempDir,
    store: Store,
    admin_token: String,
    operator_token: String,
}

async fn operator_auth_fixture() -> OperatorAuthFixture {
    let directory = TempDir::new().expect("temporary authenticated directory");
    let store = Store::connect_unseeded(
        directory
            .path()
            .join("auth.sqlite")
            .to_str()
            .expect("UTF-8 database path"),
    )
    .await
    .expect("test database connects without auth bootstrap");
    let pool = store.pool().clone();
    let initial_password_path = directory.path().join("initial-password.txt");
    auth::initialize(store.pool(), true, &initial_password_path)
        .await
        .expect("auth bootstrap completes");
    sqlx::query("UPDATE auth_users SET must_change_password = 0 WHERE username = 'admin'")
        .execute(&pool)
        .await
        .unwrap();
    let admin_password =
        std::fs::read_to_string(&initial_password_path).expect("initial password file is readable");
    let app = router(
        AppState::new(store.clone())
            .with_host_interface_validation(test_host_interface_validation(&directory)),
    );
    let (status, admin_session) = request(
        &app,
        Method::POST,
        "/v3/access/users/authenticate".into(),
        Some(serde_json::json!({
            "username": "admin",
            "password": admin_password.trim()
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "admin login: {admin_session}");
    let admin_token = admin_session["access_token"].as_str().unwrap().to_owned();
    let (status, operator) = request_as(
        &app,
        Method::POST,
        "/v3/access/users".into(),
        &admin_token,
        Some(serde_json::json!({
            "username": "operator",
            "password": "operator-password"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create operator: {operator}");
    let operator_id = operator["user_id"].as_str().unwrap().to_owned();
    let role_id: String = sqlx::query_scalar("SELECT role_id FROM auth_roles WHERE name = 'User'")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO auth_acl (ace_id, ace_type, path, propagate, allowed, user_id, role_id) VALUES (?, 'user', '/', 1, 1, ?, ?)")
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&operator_id)
        .bind(&role_id)
        .execute(&pool)
        .await
        .unwrap();
    let (status, operator_session) = request(
        &app,
        Method::POST,
        "/v3/access/users/authenticate".into(),
        Some(serde_json::json!({
            "username": "operator",
            "password": "operator-password"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "operator login: {operator_session}");
    let operator_token = operator_session["access_token"].as_str().unwrap().to_owned();
    OperatorAuthFixture {
        app,
        directory,
        store,
        admin_token,
        operator_token,
    }
}

#[tokio::test]
async fn non_superadmin_duplicate_project_strips_saved_host_grants_and_rejects_protected_mapping() {
    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Granted duplicate lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, node) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "name": "Granted UDP cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"udp","lport":4610,"rhost":"127.0.0.1","rport":4611}],
            "allow_host_interfaces": ["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create granted cloud: {node}");
    let (status, operator_copy) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/duplicate"),
        &fixture.operator_token,
        Some(serde_json::json!({"name": "Operator copy"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "non-superadmin duplicate project with stripped grant: {operator_copy}"
    );
    let operator_copy_id = operator_copy["project_id"].as_str().unwrap();
    let copied_json: String = sqlx::query_scalar(
        "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(operator_copy_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    let copied: Value = serde_json::from_str(&copied_json).unwrap();
    assert_eq!(copied["node_type"], "cloud");
    assert_eq!(copied["ports_mapping"][0]["type"], "udp");
    assert_eq!(
        copied["allow_host_interfaces"],
        serde_json::json!([]),
        "non-superadmin project duplicate kept the saved grant: {copied}"
    );
    assert_eq!(copied["status"], "stopped");

    let (status, admin_copy) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Admin copy"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "admin duplicate: {admin_copy}");
    let admin_copy_id = admin_copy["project_id"].as_str().unwrap();
    let admin_copied_json: String = sqlx::query_scalar(
        "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(admin_copy_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    let admin_copied: Value = serde_json::from_str(&admin_copied_json).unwrap();
    assert_eq!(
        admin_copied["allow_host_interfaces"],
        serde_json::json!(["lo"]),
        "superadmin duplicate lost its authorized grant: {admin_copied}"
    );
    let _ = &fixture.directory;
}

#[tokio::test]
async fn non_superadmin_duplicate_project_rejects_protected_mapping_without_partial_project() {
    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Protected grant duplicate lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, node) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "name": "Protected mapping cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces": ["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create protected cloud: {node}");

    let projects_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/duplicate"),
        &fixture.operator_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "non-superadmin duplicate project with protected mapping: {error}"
    );
    assert!(
        error["message"].as_str().unwrap().contains("allow_host_interfaces"),
        "unexpected duplicate rejection: {error}"
    );
    let projects_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
    assert_eq!(
        projects_after, projects_before,
        "rejected duplicate created a partial project"
    );

    let (status, admin_duplicate) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Admin protected copy"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "superadmin protected duplicate: {admin_duplicate}"
    );
    let admin_copy_id = admin_duplicate["project_id"].as_str().unwrap();
    let copied_json: String = sqlx::query_scalar(
        "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(admin_copy_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    let copied: Value = serde_json::from_str(&copied_json).unwrap();
    assert_eq!(copied["allow_host_interfaces"], serde_json::json!(["lo"]));
    assert_eq!(copied["ports_mapping"][0]["interface"], "lo");

    // A stored host-policy-invalid node must reject the whole duplicate for a
    // superadmin too, without leaving a new project row behind.
    let (status, broken_project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Broken policy lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let broken_project_id = broken_project["project_id"].as_str().unwrap().to_owned();
    let broken_node_id = uuid::Uuid::new_v4().to_string();
    let broken_node = serde_json::json!({
        "node_id": broken_node_id,
        "project_id": broken_project_id,
        "name": "Broken cloud",
        "node_type": "cloud",
        "compute_id": "local",
        "ports_mapping": [{"type":"ethernet","interface":"lo"}],
        "allow_host_interfaces": [],
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Broken cloud', ?)")
        .bind(&broken_project_id)
        .bind(&broken_node_id)
        .bind(broken_node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let projects_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{broken_project_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid copied cloud node: {error}"
    );
    assert!(
        error["message"].as_str().unwrap().contains("allow_host_interfaces"),
        "unexpected duplicate rejection: {error}"
    );
    let projects_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
    assert_eq!(
        projects_after, projects_before,
        "invalid duplicate created a partial project"
    );
    let _ = &fixture.directory;
}

#[tokio::test]
async fn non_superadmin_duplicate_node_rejects_protected_mapping_without_persisting() {
    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Protected node duplicate lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    for (node_type, mapping) in [
        ("cloud", serde_json::json!([{"type":"ethernet","interface":"lo"}])),
        ("nat", serde_json::json!([{"type":"ethernet","interface":"lo"}])),
    ] {
        let (status, node) = request_as(
            app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes"),
            &fixture.admin_token,
            Some(serde_json::json!({
                "name": format!("Protected {node_type}"),
                "node_type": node_type,
                "ports_mapping": mapping,
                "allow_host_interfaces": ["lo"]
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "create protected {node_type}: {node}");
        let node_id = node["node_id"].as_str().unwrap();
        let count_before: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'",
        )
        .bind(&project_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
        let (status, error) = request_as(
            app,
            Method::POST,
            format!("/v3/projects/{project_id}/nodes/{node_id}/duplicate"),
            &fixture.operator_token,
            Some(serde_json::json!({})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "non-superadmin duplicate protected {node_type}: {error}"
        );
        assert!(
            error["message"].as_str().unwrap().contains("allow_host_interfaces"),
            "unexpected duplicate rejection for {node_type}: {error}"
        );
        let count_after: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'",
        )
        .bind(&project_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
        assert_eq!(count_after, count_before, "rejected {node_type} duplicate persisted a node");
    }
    let _ = &fixture.directory;
}

#[tokio::test]
async fn non_superadmin_snapshot_restore_cannot_resurrect_host_interface_grants() {
    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Snapshot grant lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, safe_node) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "name": "Safe grant cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"udp","lport":4600,"rhost":"127.0.0.1","rport":4601}],
            "allow_host_interfaces": ["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create safe cloud: {safe_node}");
    let safe_node_id = safe_node["node_id"].as_str().unwrap().to_owned();
    let (status, snapshot) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "With unused grant"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    let (status, removed) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{safe_node_id}"),
        &fixture.admin_token,
        Some(serde_json::json!({"allow_host_interfaces": []})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "remove grant: {removed}");
    assert_eq!(removed["allow_host_interfaces"], serde_json::json!([]));

    let (status, restored) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
        &fixture.operator_token,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "safe snapshot restore by non-superadmin: {restored}"
    );
    let (status, node_after) = request_as(
        app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes/{safe_node_id}"),
        &fixture.admin_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        node_after
            .get("allow_host_interfaces")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty),
        "snapshot restore resurrected a host-interface grant: {node_after}"
    );

    // A snapshot whose cloud node actually uses the protected interface must
    // be rejected whole for a non-superadmin once the grant is stripped.
    let (status, protected_node) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "name": "Protected grant cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"lo"}],
            "allow_host_interfaces": ["lo"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create protected cloud: {protected_node}");
    let protected_node_id = protected_node["node_id"].as_str().unwrap().to_owned();
    let (status, protected_snapshot) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "With used grant"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let protected_snapshot_id = protected_snapshot["snapshot_id"].as_str().unwrap().to_owned();
    let (status, _) = request_as(
        app,
        Method::DELETE,
        format!("/v3/projects/{project_id}/nodes/{protected_node_id}"),
        &fixture.admin_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots/{protected_snapshot_id}/restore"),
        &fixture.operator_token,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "protected snapshot restore by non-superadmin: {error}"
    );
    assert!(
        error["message"].as_str().unwrap().contains("allow_host_interfaces"),
        "unexpected restore rejection: {error}"
    );
    let (status, node_still_absent) = request_as(
        app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes/{protected_node_id}"),
        &fixture.admin_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "rejected restore kept node: {node_still_absent}");
    let _ = &fixture.directory;
}

#[derive(Default)]
struct RemoteStubState {
    projects: std::collections::HashSet<String>,
    nodes: std::collections::HashMap<(String, String), Value>,
    calls: Vec<(String, String, Value)>,
    fail_node_create: bool,
    fail_node_delete: bool,
    fail_node_update: bool,
    fail_link_create: bool,
    fail_project_delete: bool,
    node_create_non_object: bool,
    node_create_id_override: Option<String>,
    invalid_update_confirmation: Option<String>,
    invalid_compensation_confirmation: Option<String>,
    remove_project_on_invalid_update: bool,
    fail_compensation_update: bool,
    pause_next_node_create: Option<(
        tokio::sync::oneshot::Sender<()>,
        std::sync::Arc<tokio::sync::Notify>,
    )>,
    pause_next_node_update: Option<(
        tokio::sync::oneshot::Sender<()>,
        std::sync::Arc<tokio::sync::Notify>,
    )>,
    pause_next_link_delete: Option<(
        tokio::sync::oneshot::Sender<()>,
        std::sync::Arc<tokio::sync::Notify>,
    )>,
    inject_allow_host_interfaces: Option<Value>,
}

fn stub_cloud_default(prefix: &str) -> Value {
    serde_json::json!({
        "name": "Ethernet0",
        "port_number": 0,
        "type": "ethernet",
        "interface": format!("{prefix}-default0")
    })
}

fn stub_nat_default(interface: &str) -> (Value, String) {
    (
        serde_json::json!([{
            "name": "nat0",
            "port_number": 0,
            "type": "ethernet",
            "interface": interface
        }]),
        interface.to_owned(),
    )
}

fn finish_stub_node(mut node: Value, project_id: &str) -> Value {
    let node_id = node["node_id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    node["node_id"] = serde_json::json!(node_id);
    node["project_id"] = serde_json::json!(project_id);
    node["compute_id"] = serde_json::json!("local");
    let node_type = node["node_type"].as_str().unwrap_or_default().to_owned();
    if node_type == "cloud"
        && node["ports_mapping"]
            .as_array()
            .is_none_or(Vec::is_empty)
    {
        node["ports_mapping"] = serde_json::json!([stub_cloud_default("remote-cloud")]);
        node["ports_count"] = serde_json::json!(1);
    }
    if node_type == "nat" {
        let (mapping, interface) = if node["ports_mapping"]
            .as_array()
            .is_none_or(Vec::is_empty)
        {
            stub_nat_default("remote-nat0")
        } else {
            let interface = node["ports_mapping"][0]["interface"]
                .as_str()
                .unwrap_or("remote-nat0")
                .to_owned();
            (node["ports_mapping"].clone(), interface)
        };
        node["ports_mapping"] = mapping;
        node["ports_count"] = serde_json::json!(
            node["ports_mapping"]
                .as_array()
                .map(|ports| ports.len())
                .unwrap_or_default()
        );
        node["nat_interface"] = serde_json::json!(interface);
    }
    node
}

fn stub_apply_node_update(
    state: &std::sync::Arc<std::sync::Mutex<RemoteStubState>>,
    path: String,
    project_id: String,
    node_id: String,
    body: Value,
) -> (StatusCode, axum::Json<Value>) {
    let mut state = state.lock().unwrap();
    if state.fail_node_update {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(serde_json::json!({"message": "stub remote update failure"})),
        );
    }
    let trigger_mode = state.invalid_update_confirmation.take();
    let is_trigger = trigger_mode.is_some();
    if !is_trigger && state.fail_compensation_update {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(serde_json::json!({"message": "stub remote compensation update failure"})),
        );
    }
    state
        .calls
        .push(("PUT".to_owned(), path, body.clone()));
    let key = (project_id.clone(), node_id.clone());
    let mut node = state.nodes.get(&key).cloned().unwrap_or_else(|| {
        serde_json::json!({
            "node_id": node_id,
            "project_id": project_id,
            "compute_id": "local",
            "status": "started"
        })
    });
    if let Some(body_object) = body.as_object() {
        let node_object = node.as_object_mut().expect("stub node is an object");
        for (key, value) in body_object {
            node_object.insert(key.clone(), value.clone());
        }
    }
    if let Some(injected) = state.inject_allow_host_interfaces.take() {
        node["allow_host_interfaces"] = injected;
    }
    let node = finish_stub_node(node, &project_id);
    state.nodes.insert(key, node.clone());
    if is_trigger && state.remove_project_on_invalid_update {
        state.projects.remove(&project_id);
        state.nodes.retain(|(project, _), _| project != &project_id);
    }
    let mode = if is_trigger {
        trigger_mode
    } else {
        state.invalid_compensation_confirmation.take()
    };
    let response = match mode.as_deref() {
        Some("non_object") => serde_json::json!("not a node object"),
        Some("mismatch") => {
            let mut mismatched = node;
            mismatched["node_id"] = serde_json::json!("unexpected-remote-node-id");
            mismatched
        }
        _ => node,
    };
    (StatusCode::OK, axum::Json(response))
}

async fn start_remote_stub(
    state: std::sync::Arc<std::sync::Mutex<RemoteStubState>>,
) -> u16 {
    use axum::extract::{Path as AxumPath, State as AxumState};

    let stub_app = axum::Router::new()
        .route(
            "/v3/projects",
            axum::routing::post(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 axum::Json(body): axum::Json<Value>| async move {
                    let project_id = body["project_id"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                    let mut state = state.lock().unwrap();
                    state.projects.insert(project_id.clone());
                    state.calls.push((
                        "POST".to_owned(),
                        format!("/v3/projects/{project_id}"),
                        body.clone(),
                    ));
                    (StatusCode::CREATED, axum::Json(body))
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}",
            axum::routing::get(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath(project_id): AxumPath<String>| async move {
                    if state.lock().unwrap().projects.contains(&project_id) {
                        (StatusCode::OK, axum::Json(serde_json::json!({})))
                    } else {
                        (
                            StatusCode::NOT_FOUND,
                            axum::Json(serde_json::json!({"message": "project not found"})),
                        )
                    }
                },
            )
            .delete(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath(project_id): AxumPath<String>| async move {
                    let mut state = state.lock().unwrap();
                    state.calls.push((
                        "DELETE".to_owned(),
                        format!("/v3/projects/{project_id}"),
                        Value::Null,
                    ));
                    if state.fail_project_delete {
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            axum::Json(serde_json::json!({"message": "stub remote project delete failure"})),
                        );
                    }
                    state.projects.remove(&project_id);
                    state
                        .nodes
                        .retain(|(project, _), _| project != &project_id);
                    (StatusCode::NO_CONTENT, axum::Json(Value::Null))
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/open",
            axum::routing::post(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/nodes",
            axum::routing::post(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath(project_id): AxumPath<String>,
                 axum::Json(body): axum::Json<Value>| async move {
                    let pause = state.lock().unwrap().pause_next_node_create.take();
                    if let Some((started, release)) = pause {
                        let _ = started.send(());
                        release.notified().await;
                    }
                    let mut state = state.lock().unwrap();
                    if state.fail_node_create {
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            axum::Json(serde_json::json!({"message": "stub remote node create failure"})),
                        );
                    }
                    state.calls.push((
                        "POST".to_owned(),
                        format!("/v3/projects/{project_id}/nodes"),
                        body.clone(),
                    ));
                    if state.node_create_non_object {
                        return (
                            StatusCode::CREATED,
                            axum::Json(serde_json::json!(["not", "a", "node"])),
                        );
                    }
                    let mut node = finish_stub_node(body, &project_id);
                    if let Some(overridden) = state.node_create_id_override.take() {
                        node["node_id"] = serde_json::json!(overridden);
                    }
                    let node_id = node["node_id"].as_str().unwrap_or_default().to_owned();
                    state.nodes.insert((project_id, node_id), node.clone());
                    (StatusCode::CREATED, axum::Json(node))
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}",
            axum::routing::put(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath((project_id, node_id)): AxumPath<(String, String)>,
                 axum::Json(body): axum::Json<Value>| async move {
                    let pause = state.lock().unwrap().pause_next_node_update.take();
                    if let Some((started, release)) = pause {
                        let _ = started.send(());
                        release.notified().await;
                    }
                    let path = format!("/v3/projects/{project_id}/nodes/{node_id}");
                    stub_apply_node_update(&state, path, project_id, node_id, body)
                },
            )
            .delete(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath((project_id, node_id)): AxumPath<(String, String)>| async move {
                    let mut state = state.lock().unwrap();
                    state.calls.push((
                        "DELETE".to_owned(),
                        format!("/v3/projects/{project_id}/nodes/{node_id}"),
                        Value::Null,
                    ));
                    if state.fail_node_delete {
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            axum::Json(serde_json::json!({"message": "stub remote node delete failure"})),
                        );
                    }
                    state.nodes.remove(&(project_id.clone(), node_id.clone()));
                    (StatusCode::NO_CONTENT, axum::Json(Value::Null))
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}/{action}",
            axum::routing::post(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath((project_id, node_id, action)): AxumPath<(String, String, String)>,
                 axum::Json(body): axum::Json<Value>| async move {
                    let mut state = state.lock().unwrap();
                    let path = format!("/v3/projects/{project_id}/nodes/{node_id}/{action}");
                    state.calls.push(("POST".to_owned(), path, body));
                    let status = match action.as_str() {
                        "start" | "reload" => "started",
                        "suspend" => "suspended",
                        _ => "stopped",
                    };
                    let key = (project_id.clone(), node_id.clone());
                    let mut node = state.nodes.get(&key).cloned().unwrap_or_else(|| {
                        serde_json::json!({
                            "node_id": node_id,
                            "project_id": project_id,
                            "compute_id": "local",
                            "node_type": "cloud"
                        })
                    });
                    node["status"] = serde_json::json!(status);
                    let node = finish_stub_node(node, &project_id);
                    state.nodes.insert(key, node.clone());
                    (StatusCode::OK, axum::Json(node))
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}/config",
            axum::routing::put(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath((project_id, node_id)): AxumPath<(String, String)>,
                 axum::Json(body): axum::Json<Value>| async move {
                    let path =
                        format!("/v3/projects/{project_id}/nodes/{node_id}/config");
                    stub_apply_node_update(&state, path, project_id, node_id, body)
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/links",
            axum::routing::post(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath(project_id): AxumPath<String>,
                 axum::Json(body): axum::Json<Value>| async move {
                    let mut state = state.lock().unwrap();
                    if state.fail_link_create {
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            axum::Json(serde_json::json!({"message": "stub remote link create failure"})),
                        );
                    }
                    state.calls.push((
                        "POST".to_owned(),
                        format!("/v3/projects/{project_id}/links"),
                        body.clone(),
                    ));
                    let mut link = body;
                    link["project_id"] = serde_json::json!(project_id);
                    (StatusCode::CREATED, axum::Json(link))
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/links/{link_id}",
            axum::routing::delete(
                |AxumState(state): AxumState<std::sync::Arc<std::sync::Mutex<RemoteStubState>>>,
                 AxumPath((project_id, link_id)): AxumPath<(String, String)>| async move {
                    let pause = {
                        let mut state = state.lock().unwrap();
                        state.calls.push((
                            "DELETE".to_owned(),
                            format!("/v3/projects/{project_id}/links/{link_id}"),
                            Value::Null,
                        ));
                        state.pause_next_link_delete.take()
                    };
                    if let Some((started, release)) = pause {
                        let _ = started.send(());
                        release.notified().await;
                    }
                    (StatusCode::NO_CONTENT, axum::Json(Value::Null))
                },
            ),
        )
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, stub_app).await.unwrap();
    });
    port
}

#[tokio::test]
async fn remote_compute_creation_authorizes_grants_without_controller_host_validation() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let requests = Arc::new(Mutex::new(Vec::<Value>::new()));
    let stub_app = axum::Router::new()
        .route(
            "/v3/projects/{project_id}",
            axum::routing::get(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/open",
            axum::routing::post(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/nodes",
            axum::routing::post(
                |State(log): State<Arc<Mutex<Vec<Value>>>>,
                 axum::Json(mut body): axum::Json<Value>| async move {
                    log.lock().unwrap().push(body.clone());
                    // Emulate the remote host's own Cloud/NAT validation so the
                    // test can distinguish controller-side checks from remote ones.
                    let protected_without_grant = body["node_type"] == "cloud"
                        && body["ports_mapping"].as_array().is_some_and(|ports| {
                            ports.iter().any(|port| {
                                port["type"] == "ethernet"
                                    && port["interface"] == "lo"
                                    && !body["allow_host_interfaces"]
                                        .as_array()
                                        .is_some_and(|allowed| {
                                            allowed.iter().any(|value| value == "lo")
                                        })
                            })
                        });
                    if protected_without_grant {
                        return (
                            StatusCode::UNPROCESSABLE_ENTITY,
                            axum::Json(serde_json::json!({
                                "message": "Compute remote1: remote host interface 'lo' is protected"
                            })),
                        );
                    }
                    if body["node_type"] == "cloud"
                        && body["ports_mapping"].as_array().is_none_or(Vec::is_empty)
                    {
                        body["ports_mapping"] = serde_json::json!([{
                            "name": "Ethernet0",
                            "port_number": 0,
                            "type": "ethernet",
                            "interface": "remote-default0"
                        }]);
                        body["ports_count"] = serde_json::json!(1);
                    }
                    if body["node_type"] == "nat"
                        && body["ports_mapping"].as_array().is_none_or(Vec::is_empty)
                    {
                        body["ports_mapping"] = serde_json::json!([{
                            "name": "nat0",
                            "port_number": 0,
                            "type": "ethernet",
                            "interface": "remote-nat0"
                        }]);
                        body["ports_count"] = serde_json::json!(1);
                        body["nat_interface"] = serde_json::json!("remote-nat0");
                    }
                    body["node_id"] = serde_json::json!(uuid::Uuid::new_v4().to_string());
                    body["compute_id"] = serde_json::json!("local");
                    (StatusCode::CREATED, axum::Json(body))
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}",
            axum::routing::put(
                |axum::extract::Path((project_id, node_id)): axum::extract::Path<(String, String)>,
                 axum::Json(mut body): axum::Json<Value>| async move {
                    body["node_id"] = serde_json::json!(node_id);
                    body["project_id"] = serde_json::json!(project_id);
                    body["compute_id"] = serde_json::json!("local");
                    (StatusCode::OK, axum::Json(body))
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}/config",
            axum::routing::put(
                |axum::extract::Path((project_id, node_id)): axum::extract::Path<(String, String)>,
                 axum::Json(mut body): axum::Json<Value>| async move {
                    body["node_id"] = serde_json::json!(node_id);
                    body["project_id"] = serde_json::json!(project_id);
                    body["compute_id"] = serde_json::json!("local");
                    (StatusCode::OK, axum::Json(body))
                },
            ),
        )
        .with_state(requests.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, stub_app).await.unwrap();
    });
    let (status, compute) = request_as(
        &fixture.app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Stub remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create remote compute: {compute}");
    let (status, project) = request_as(
        &fixture.app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Remote policy lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_uri = format!("/v3/projects/{project_id}/nodes");

    for (case, body, expected_status) in [
        (
            "granted loopback",
            serde_json::json!({
                "compute_id": "remote1",
                "name": "Remote granted",
                "node_type": "cloud",
                "ports_mapping": [{"type":"ethernet","interface":"lo"}],
                "allow_host_interfaces": ["lo"]
            }),
            StatusCode::FORBIDDEN,
        ),
        (
            "malformed grant",
            serde_json::json!({
                "compute_id": "remote1",
                "name": "Remote malformed",
                "node_type": "cloud",
                "ports_mapping": [{"type":"udp","lport":4700,"rhost":"127.0.0.1","rport":4701}],
                "allow_host_interfaces": ["lo\nstop"]
            }),
            StatusCode::FORBIDDEN,
        ),
        (
            "malformed mapping",
            serde_json::json!({
                "compute_id": "remote1",
                "name": "Remote bad port",
                "node_type": "cloud",
                "ports_mapping": [{"type":"not-a-port","interface":"ens19"}]
            }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (status, error) = request_as(
            &fixture.app,
            Method::POST,
            node_uri.clone(),
            &fixture.operator_token,
            Some(body),
        )
        .await;
        assert_eq!(status, expected_status, "{case}: {error}");
        assert!(
            requests.lock().unwrap().is_empty(),
            "{case} contacted the remote compute: {:?}",
            *requests.lock().unwrap()
        );
    }

    // Protected-interface classification is the remote host's job: the
    // controller forwards the normalized node and returns the remote rejection.
    let (status, error) = request_as(
        &fixture.app,
        Method::POST,
        node_uri.clone(),
        &fixture.operator_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote protected",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"lo"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "remote protected mapping: {error}");
    {
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 1, "protected mapping should be delegated to the remote: {sent:?}");
        assert_eq!(sent[0]["compute_id"], "local");
        assert_eq!(sent[0]["ports_mapping"][0]["interface"], "lo");
        assert_eq!(sent[0]["allow_host_interfaces"], serde_json::json!([]));
    }
    requests.lock().unwrap().clear();

    // A remote-only interface is absent from the controller host fixture; it
    // must still be forwarded to the remote compute instead of failing 422 here.
    let (status, created) = request_as(
        &fixture.app,
        Method::POST,
        node_uri.clone(),
        &fixture.operator_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote safe",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "safe remote cloud: {created}");
    assert_eq!(created["compute_id"], "remote1");
    assert_eq!(created["ports_mapping"][0]["interface"], "ens19");
    let remote_cloud_id = created["node_id"].as_str().unwrap().to_owned();
    {
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 1, "safe remote creation should reach the remote node endpoint: {sent:?}");
        assert_eq!(sent[0]["compute_id"], "local");
        assert_eq!(sent[0]["ports_mapping"][0]["interface"], "ens19");
        assert_eq!(sent[0]["allow_host_interfaces"], serde_json::json!([]));
    }
    let (status, nodes) = request_as(
        &fixture.app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let nodes = nodes.as_array().unwrap();
    assert_eq!(nodes.len(), 1, "remote rejection should not insert a local node: {nodes:?}");
    assert_eq!(nodes[0]["name"], "Remote safe");

    // Stored remote nodes must stay updateable when their interface exists
    // only on the remote host (the controller fixture has no ens19/ens20).
    let remote_node_uri = format!("/v3/projects/{project_id}/nodes/{remote_cloud_id}");
    let (status, renamed) = request_as(
        &fixture.app,
        Method::PUT,
        remote_node_uri.clone(),
        &fixture.operator_token,
        Some(serde_json::json!({"name": "Remote renamed"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "remote name update: {renamed}");
    assert_eq!(renamed["name"], "Remote renamed");
    assert_eq!(renamed["compute_id"], "remote1");
    let (status, moved) = request_as(
        &fixture.app,
        Method::PUT,
        remote_node_uri.clone(),
        &fixture.operator_token,
        Some(serde_json::json!({"x": 42, "y": 84})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "remote position update: {moved}");
    assert_eq!(moved["x"], 42);
    assert_eq!(moved["y"], 84);
    let remote_config_uri = format!("/v3/projects/{project_id}/nodes/{remote_cloud_id}/config");
    let (status, configured) = request_as(
        &fixture.app,
        Method::PUT,
        remote_config_uri,
        &fixture.operator_token,
        Some(serde_json::json!({
            "name": "Remote configured",
            "ports_mapping": [{"type":"ethernet","interface":"ens20"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "remote /config update: {configured}");
    assert_eq!(configured["name"], "Remote configured");
    assert_eq!(configured["compute_id"], "remote1");
    assert_eq!(configured["ports_mapping"][0]["interface"], "ens20");

    // Omitted mappings on remote create must stay unresolved rather than
    // being filled from the controller host; the remote route supplies its own.
    requests.lock().unwrap().clear();
    let (status, remote_default_cloud) = request_as(
        &fixture.app,
        Method::POST,
        node_uri.clone(),
        &fixture.operator_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote default cloud",
            "node_type": "cloud"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "remote cloud with deferred mapping: {remote_default_cloud}"
    );
    assert_eq!(
        remote_default_cloud["ports_mapping"][0]["interface"],
        "remote-default0"
    );
    {
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 1, "deferred cloud create sent: {sent:?}");
        assert_eq!(
            sent[0]["ports_mapping"],
            serde_json::json!([]),
            "controller synthesized host interfaces for remote cloud: {sent:?}"
        );
    }
    requests.lock().unwrap().clear();
    let (status, remote_default_nat) = request_as(
        &fixture.app,
        Method::POST,
        node_uri,
        &fixture.operator_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote default NAT",
            "node_type": "nat"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "remote NAT with deferred mapping: {remote_default_nat}"
    );
    assert_eq!(remote_default_nat["ports_mapping"][0]["interface"], "remote-nat0");
    assert_eq!(remote_default_nat["nat_interface"], "remote-nat0");
    {
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 1, "deferred NAT create sent: {sent:?}");
        assert_eq!(
            sent[0]["ports_mapping"],
            serde_json::json!([]),
            "controller synthesized a host mapping for remote NAT: {sent:?}"
        );
        assert!(
            sent[0].get("nat_interface").is_none(),
            "controller synthesized a NAT interface for remote host: {sent:?}"
        );
    }
    server.abort();
    let _ = &fixture.directory;
}

#[tokio::test]
async fn duplicate_node_and_project_mirror_remote_cloud_and_roll_back_on_remote_failure() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Stub remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create remote compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Remote mirror lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();

    let (status, cloud) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote cloud: {cloud}");
    let cloud_id = cloud["node_id"].as_str().unwrap().to_owned();
    let (status, peer) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote peer",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens20"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote peer: {peer}");
    let peer_id = peer["node_id"].as_str().unwrap().to_owned();
    let link_id = uuid::Uuid::new_v4().to_string();
    let (status, link) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/links"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "link_id": link_id,
            "nodes": [
                {"node_id": cloud_id, "adapter_number": 0, "port_number": 0},
                {"node_id": peer_id, "adapter_number": 0, "port_number": 0}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote link: {link}");
    assert_eq!(link["remote_compute_id"], "remote1");
    stub_state.lock().unwrap().calls.clear();

    let (status, duplicated_node) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "duplicate remote cloud node: {duplicated_node}"
    );
    let duplicated_node_id = duplicated_node["node_id"].as_str().unwrap().to_owned();
    assert_ne!(duplicated_node_id, cloud_id);
    assert_eq!(duplicated_node["compute_id"], "remote1");
    assert_eq!(duplicated_node["ports_mapping"][0]["interface"], "ens19");
    assert_eq!(duplicated_node["status"], "stopped");
    {
        let calls = stub_state.lock().unwrap().calls.clone();
        let node_creates: Vec<_> = calls
            .iter()
            .filter(|(method, path, _)| {
                method == "POST" && path == &format!("/v3/projects/{project_id}/nodes")
            })
            .collect();
        assert_eq!(
            node_creates.len(),
            1,
            "node duplicate should create one remote mirror: {calls:?}"
        );
        let body = &node_creates[0].2;
        assert_eq!(body["node_id"], duplicated_node_id);
        assert_eq!(body["compute_id"], "local");
        assert_eq!(body["name"], "Remote cloud copy");
        assert_eq!(body["ports_mapping"][0]["interface"], "ens19");
    }

    stub_state.lock().unwrap().calls.clear();
    let (status, duplicated_project) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Remote copy"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "duplicate remote project: {duplicated_project}"
    );
    let duplicate_id = duplicated_project["project_id"].as_str().unwrap().to_owned();
    let copied_nodes: Vec<Value> = sqlx::query_scalar::<_, String>(
        "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' ORDER BY object_id",
    )
    .bind(&duplicate_id)
    .fetch_all(fixture.store.pool())
    .await
    .unwrap()
    .into_iter()
    .map(|text| serde_json::from_str(&text).unwrap())
    .collect();
    assert_eq!(copied_nodes.len(), 3);
    assert!(copied_nodes.iter().all(|node| node["compute_id"] == "remote1"));
    assert!(copied_nodes.iter().all(|node| node["status"] == "stopped"));
    assert!(
        copied_nodes
            .iter()
            .any(|node| node["ports_mapping"][0]["interface"] == "ens19")
    );
    let copied_links: Vec<Value> = sqlx::query_scalar::<_, String>(
        "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='link'",
    )
    .bind(&duplicate_id)
    .fetch_all(fixture.store.pool())
    .await
    .unwrap()
    .into_iter()
    .map(|text| serde_json::from_str(&text).unwrap())
    .collect();
    assert_eq!(copied_links.len(), 1);
    assert_eq!(copied_links[0]["remote_compute_id"], "remote1");
    let copied_link_id = copied_links[0]["link_id"].as_str().unwrap().to_owned();
    {
        let calls = stub_state.lock().unwrap().calls.clone();
        let project_posts: Vec<_> = calls
            .iter()
            .filter(|(method, path, _)| {
                method == "POST" && path == &format!("/v3/projects/{duplicate_id}")
            })
            .collect();
        assert_eq!(
            project_posts.len(),
            1,
            "project duplicate should create one remote mirror project: {calls:?}"
        );
        assert_eq!(
            project_posts[0].2["name"],
            format!("Remote copy ({duplicate_id})"),
            "project duplicate named its remote mirror with a UUID instead of the intended project name: {calls:?}"
        );
        let node_posts: Vec<_> = calls
            .iter()
            .filter(|(method, path, _)| {
                method == "POST" && path == &format!("/v3/projects/{duplicate_id}/nodes")
            })
            .collect();
        assert_eq!(
            node_posts.len(),
            3,
            "project duplicate should mirror every remote node: {calls:?}"
        );
        let copied_ids: std::collections::HashSet<&str> = copied_nodes
            .iter()
            .filter_map(|node| node["node_id"].as_str())
            .collect();
        assert!(node_posts.iter().all(|(_, _, body)| {
            body["compute_id"] == "local"
                && body["node_id"]
                    .as_str()
                    .is_some_and(|id| copied_ids.contains(id))
        }));
        let link_posts: Vec<_> = calls
            .iter()
            .filter(|(method, path, _)| {
                method == "POST" && path == &format!("/v3/projects/{duplicate_id}/links")
            })
            .collect();
        assert_eq!(
            link_posts.len(),
            1,
            "project duplicate should mirror the remote link: {calls:?}"
        );
        assert_eq!(link_posts[0].2["link_id"], copied_link_id);
        let mirrored_node_ids: std::collections::HashSet<&str> = link_posts[0].2["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|endpoint| endpoint["node_id"].as_str())
            .collect();
        let copied_link_node_ids: std::collections::HashSet<&str> = copied_links[0]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|endpoint| endpoint["node_id"].as_str())
            .collect();
        assert_eq!(mirrored_node_ids, copied_link_node_ids);
        assert!(mirrored_node_ids.is_subset(&copied_ids));
    }

    // A remote node create failure must not leave a local node copy.
    stub_state.lock().unwrap().fail_node_create = true;
    let nodes_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'")
            .bind(&project_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap();
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "remote node duplicate failure: {error}"
    );
    let nodes_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'")
            .bind(&project_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap();
    assert_eq!(nodes_after, nodes_before, "failed node duplicate left a local copy");

    // A remote mirror failure during project duplication must not leave a local
    // project and should remove the newly created remote mirror project.
    stub_state.lock().unwrap().calls.clear();
    let projects_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Should fail"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "remote project duplicate failure: {error}"
    );
    let projects_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
    assert_eq!(
        projects_after, projects_before,
        "failed project duplicate left a partial local project"
    );
    let calls = stub_state.lock().unwrap().calls.clone();
    let created_remote_project = calls
        .iter()
        .find(|(method, path, _)| {
            method == "POST" && path.starts_with("/v3/projects/") && path != &format!("/v3/projects/{project_id}")
        })
        .map(|(_, path, _)| path.clone())
        .expect("project mirror creation was attempted");
    assert!(
        calls.iter().any(|(method, path, _)| {
            method == "DELETE" && path == &created_remote_project
        }),
        "failed project duplicate did not roll back remote project: {calls:?}"
    );
    stub_state.lock().unwrap().fail_node_create = false;

    // A newly created mirror project must be removed when the mirror node
    // creation fails, instead of leaving an orphan remote project.
    let (status, fresh_project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Fresh remote duplicate lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let fresh_project_id = fresh_project["project_id"].as_str().unwrap().to_owned();
    let fresh_node_id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Fresh remote cloud', ?)")
        .bind(&fresh_project_id)
        .bind(&fresh_node_id)
        .bind(serde_json::json!({
            "node_id": fresh_node_id,
            "project_id": fresh_project_id,
            "name": "Fresh remote cloud",
            "node_type": "cloud",
            "compute_id": "remote1",
            "ports_mapping": [stub_cloud_default("fresh")],
            "ports_count": 1,
            "allow_host_interfaces": [],
            "status": "stopped",
            "x": 0,
            "y": 0,
            "z": 1,
            "locked": false,
            "properties": {}
        }).to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    stub_state.lock().unwrap().calls.clear();
    stub_state.lock().unwrap().fail_node_create = true;
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{fresh_project_id}/nodes/{fresh_node_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "remote node duplicate with a fresh mirror project: {error}"
    );
    {
        let mut stub = stub_state.lock().unwrap();
        assert!(
            !stub.projects.contains(&fresh_project_id),
            "node creation failure left the newly created remote mirror project behind: {:?}",
            stub.projects
        );
        let deleted_project = stub.calls.iter().any(|(method, path, _)| {
            method == "DELETE" && path == &format!("/v3/projects/{fresh_project_id}")
        });
        assert!(
            deleted_project,
            "node creation failure did not delete the newly created remote mirror project: {:?}",
            stub.calls
        );
        stub.fail_node_create = false;
    }

    // A failed local post-insert copy must roll back locally, publish
    // node.created followed by node.deleted, and report a remote rollback
    // failure that leaves an orphan mirror node.
    sqlx::query("INSERT INTO node_files(project_id,node_id,file_path,contents) VALUES(?,?,?,?)")
        .bind(&project_id)
        .bind(&cloud_id)
        .bind("startup.cfg")
        .bind(vec![1u8, 2, 3])
        .execute(fixture.store.pool())
        .await
        .unwrap();
    sqlx::query(&format!(
        "CREATE TRIGGER fail_duplicate_node_files BEFORE INSERT ON node_files
         WHEN NEW.node_id != '{}'
         BEGIN SELECT RAISE(ABORT, 'forced node file copy failure'); END",
        cloud_id
    ))
    .execute(fixture.store.pool())
    .await
    .unwrap();
    let event_before: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(sequence), 0) FROM project_events WHERE project_id = ?",
    )
    .bind(&project_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    let remote_nodes_before = stub_state.lock().unwrap().nodes.len();
    stub_state.lock().unwrap().fail_node_delete = true;
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "forced local post-insert failure: {error}"
    );
    let message = error["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("remote node mirror rollback") && message.contains("stub remote node delete failure"),
        "rollback cleanup failure was not reported: {error}"
    );
    let copied_events: Vec<(String, Value)> = sqlx::query_as::<_, (String, String)>(
        "SELECT action, event_json FROM project_events WHERE project_id = ? AND sequence > ? ORDER BY sequence",
    )
    .bind(&project_id)
    .bind(event_before)
    .fetch_all(fixture.store.pool())
    .await
    .unwrap()
    .into_iter()
    .map(|(action, json)| (action, serde_json::from_str(&json).unwrap()))
    .collect();
    let created_event = copied_events
        .iter()
        .find(|(action, _)| action == "node.created")
        .expect("failed duplicate published node.created");
    let deleted_event = copied_events
        .iter()
        .find(|(action, _)| action == "node.deleted")
        .expect("failed duplicate rollback published node.deleted");
    let orphan_id = created_event.1["node_id"].as_str().unwrap();
    assert_eq!(
        deleted_event.1["node_id"].as_str(),
        Some(orphan_id),
        "node.deleted did not match the rolled-back node: {copied_events:?}"
    );
    let local_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(orphan_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(local_left, 0, "rollback left a phantom local duplicate");
    let stub = stub_state.lock().unwrap();
    assert_eq!(
        stub.nodes.len(),
        remote_nodes_before + 1,
        "failed remote rollback should leave the orphan mirror node tracked in the stub"
    );
    assert!(
        stub.nodes
            .contains_key(&(project_id.clone(), orphan_id.to_owned())),
        "orphan mirror node was not the duplicated node"
    );
    drop(stub);
    stub_state.lock().unwrap().fail_node_delete = false;
    sqlx::query("DROP TRIGGER fail_duplicate_node_files")
        .execute(fixture.store.pool())
        .await
        .unwrap();

    // Malformed remote copies still reject during normalization before any
    // remote mirror call or local project insert.
    let (status, broken_project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Broken remote duplicate lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let broken_project_id = broken_project["project_id"].as_str().unwrap().to_owned();
    let broken_node_id = uuid::Uuid::new_v4().to_string();
    let broken_node = serde_json::json!({
        "node_id": broken_node_id,
        "project_id": broken_project_id,
        "name": "Broken remote cloud",
        "node_type": "cloud",
        "compute_id": "remote1",
        "ports_mapping": [{"name": "Bad", "type": "not-a-port"}],
        "allow_host_interfaces": [],
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Broken remote cloud', ?)")
        .bind(&broken_project_id)
        .bind(&broken_node_id)
        .bind(broken_node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    stub_state.lock().unwrap().calls.clear();
    let projects_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{broken_project_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "broken remote duplicate: {error}"
    );
    let projects_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
        .fetch_one(fixture.store.pool())
        .await
        .unwrap();
    assert_eq!(
        projects_after, projects_before,
        "rejected remote duplicate left a partial project"
    );
    assert!(
        stub_state.lock().unwrap().calls.is_empty(),
        "malformed duplicate contacted the remote compute: {:?}",
        stub_state.lock().unwrap().calls
    );
}

#[tokio::test]
async fn remote_cloud_and_nat_updates_forward_to_compute_and_do_not_rewire_remote_links() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Stub remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create remote compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Remote update lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();

    let (status, cloud) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote cloud: {cloud}");
    let cloud_id = cloud["node_id"].as_str().unwrap().to_owned();
    let (status, peer) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote peer",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens20"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote peer: {peer}");
    let peer_id = peer["node_id"].as_str().unwrap().to_owned();
    let (status, link) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/links"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "link_id": uuid::Uuid::new_v4().to_string(),
            "nodes": [
                {"node_id": cloud_id, "adapter_number": 0, "port_number": 0},
                {"node_id": peer_id, "adapter_number": 0, "port_number": 0}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote link: {link}");
    assert_eq!(link["remote_compute_id"], "remote1");
    let stored_link_before: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='link'",
        )
        .bind(&project_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    stub_state.lock().unwrap().calls.clear();

    let (status, updated) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "name": "Cloud generic",
            "x": 42,
            "ports_mapping": [{"type":"ethernet","interface":"ens21"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "generic remote cloud update: {updated}");
    assert_eq!(updated["name"], "Cloud generic");
    assert_eq!(updated["x"], 42);
    assert_eq!(updated["compute_id"], "remote1");
    assert_eq!(updated["ports_mapping"][0]["interface"], "ens21");
    {
        let calls = stub_state.lock().unwrap().calls.clone();
        let call = calls.last().expect("remote update call was sent");
        assert_eq!(call.0, "PUT");
        assert_eq!(call.1, format!("/v3/projects/{project_id}/nodes/{cloud_id}"));
        assert_eq!(call.2["name"], "Cloud generic");
        assert_eq!(call.2["ports_mapping"][0]["interface"], "ens21");
    }
    let stored_after_generic: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='link'",
        )
        .bind(&project_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        stored_after_generic, stored_link_before,
        "remote mapping update ran controller-local link rewiring"
    );

    let (status, configured) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/config"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "name": "Cloud configured",
            "ports_mapping": [{"type":"ethernet","interface":"ens22"}]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "remote cloud /config update: {configured}"
    );
    assert_eq!(configured["name"], "Cloud configured");
    assert_eq!(configured["ports_mapping"][0]["interface"], "ens22");
    {
        let calls = stub_state.lock().unwrap().calls.clone();
        let call = calls.last().expect("remote /config call was sent");
        assert_eq!(call.0, "PUT");
        assert_eq!(
            call.1,
            format!("/v3/projects/{project_id}/nodes/{cloud_id}/config")
        );
        assert_eq!(call.2["name"], "Cloud configured");
        assert_eq!(call.2["ports_mapping"][0]["interface"], "ens22");
        assert!(
            call.2.get("ports_count").is_none() && call.2.get("nat_interface").is_none(),
            "controller forwarded derived fields to remote /config: {:?}",
            call.2
        );
    }
    let stored_after_config: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='link'",
        )
        .bind(&project_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        stored_after_config, stored_link_before,
        "remote /config mapping update ran controller-local link rewiring"
    );

    // An intentional empty mapping on a linked remote Cloud node must reach
    // the remote compute and be validated/persisted from the remote-confirmed
    // default instead of failing locally on the unresolved port 0.
    stub_state.lock().unwrap().calls.clear();
    let (status, linked_cleared) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/config"),
        &fixture.admin_token,
        Some(serde_json::json!({"ports_mapping": []})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "linked remote cloud empty /config: {linked_cleared}"
    );
    assert_eq!(
        linked_cleared["ports_mapping"][0]["interface"],
        "remote-cloud-default0"
    );
    assert_eq!(linked_cleared["ports_count"], 1);
    {
        let calls = stub_state.lock().unwrap().calls.clone();
        let call = calls.last().expect("linked remote cloud /config was sent");
        assert_eq!(call.0, "PUT");
        assert_eq!(
            call.1,
            format!("/v3/projects/{project_id}/nodes/{cloud_id}/config")
        );
        assert_eq!(
            call.2["ports_mapping"],
            serde_json::json!([]),
            "linked empty remote Cloud mapping was not forwarded as []"
        );
    }
    let stored_after_linked_clear: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='link'",
        )
        .bind(&project_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        stored_after_linked_clear, stored_link_before,
        "linked remote empty /config rewired or removed the controller link"
    );

    // Clearing a remote NAT mapping forwards the empty request so the remote
    // compute resolves its own default instead of storing an unusable mapping.
    let (status, nat) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote NAT",
            "node_type": "nat",
            "ports_mapping": [{"type":"ethernet","interface":"nat-old"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote NAT: {nat}");
    let nat_id = nat["node_id"].as_str().unwrap().to_owned();
    assert_eq!(nat["nat_interface"], "nat-old");
    let (status, nat_peer) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote NAT peer",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens20"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote NAT peer: {nat_peer}");
    let nat_peer_id = nat_peer["node_id"].as_str().unwrap().to_owned();
    let (status, nat_link) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/links"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "link_id": uuid::Uuid::new_v4().to_string(),
            "nodes": [
                {"node_id": nat_id, "adapter_number": 0, "port_number": 0},
                {"node_id": nat_peer_id, "adapter_number": 0, "port_number": 0}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create linked remote NAT: {nat_link}");
    stub_state.lock().unwrap().calls.clear();
    let (status, cleared) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{nat_id}/config"),
        &fixture.admin_token,
        Some(serde_json::json!({"ports_mapping": []})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "remote NAT empty /config: {cleared}");
    assert_eq!(cleared["ports_mapping"][0]["interface"], "remote-nat0");
    assert_eq!(cleared["nat_interface"], "remote-nat0");
    let nat_link_still: Option<String> = sqlx::query_scalar(
        "SELECT object_id FROM topology_objects WHERE project_id=? AND kind='link' AND json_extract(object_json, '$.link_id')=?",
    )
    .bind(&project_id)
    .bind(nat_link["link_id"].as_str().unwrap_or_default())
    .fetch_optional(fixture.store.pool())
    .await
    .unwrap();
    assert!(
        nat_link_still.is_some(),
        "linked remote NAT empty /config removed its controller link"
    );
    {
        let calls = stub_state.lock().unwrap().calls.clone();
        let call = calls.last().expect("remote NAT /config was sent");
        assert_eq!(
            call.1,
            format!("/v3/projects/{project_id}/nodes/{nat_id}/config")
        );
        assert_eq!(call.2["ports_mapping"], serde_json::json!([]));
        assert!(call.2.get("nat_interface").is_none());
    }

    // A remote update failure must not persist a controller-only change.
    stub_state.lock().unwrap().fail_node_update = true;
    let (status, error) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Never stored"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "remote update failure: {error}"
    );
    let stored_name: String = sqlx::query_scalar(
        "SELECT json_extract(object_json, '$.name') FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(&cloud_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(stored_name, "Cloud configured");
    stub_state.lock().unwrap().fail_node_update = false;
    let _ = &fixture.directory;
}

#[tokio::test]
async fn remote_status_refresh_does_not_hold_the_project_lock() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let fixture = operator_auth_fixture().await;
    let app = fixture.app.clone();
    let (status, project) = request_as(
        &app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Delayed status lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let cloud_id = uuid::Uuid::new_v4().to_string();
    let cloud = serde_json::json!({
        "node_id": cloud_id,
        "project_id": project_id,
        "name": "Delayed cloud",
        "node_type": "cloud",
        "compute_id": "remote1",
        "ports_mapping": [{
            "name": "Ethernet0",
            "port_number": 0,
            "type": "ethernet",
            "interface": "ens19"
        }],
        "ports_count": 1,
        "allow_host_interfaces": [],
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Delayed cloud', ?)")
        .bind(&project_id)
        .bind(&cloud_id)
        .bind(cloud.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    let paused = Arc::new(AtomicBool::new(false));
    let seen_slot = Arc::new(Mutex::new(Some(seen_tx)));
    let cloud_id_for_stub = cloud_id.clone();
    let release_for_stub = release.clone();
    let paused_for_stub = paused.clone();
    let stub_app = axum::Router::new()
        .route(
            "/v3/projects/{project_id}",
            axum::routing::get(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/open",
            axum::routing::post(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/nodes",
            axum::routing::get(
                move || {
                    let cloud_id = cloud_id_for_stub.clone();
                    let release = release_for_stub.clone();
                    let paused = paused_for_stub.clone();
                    let seen_slot = seen_slot.clone();
                    async move {
                        if !paused.swap(true, Ordering::SeqCst) {
                            if let Some(tx) = seen_slot.lock().unwrap().take() {
                                let _ = tx.send(());
                            }
                            release.notified().await;
                        }
                        axum::Json(serde_json::json!([{
                            "node_id": cloud_id,
                            "status": "started"
                        }]))
                    }
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}",
            axum::routing::put(
                |axum::extract::Path((project_id, node_id)): axum::extract::Path<(String, String)>,
                 axum::Json(mut body): axum::Json<Value>| async move {
                    body["node_id"] = serde_json::json!(node_id);
                    body["project_id"] = serde_json::json!(project_id);
                    body["compute_id"] = serde_json::json!("local");
                    body["status"] = serde_json::json!("started");
                    (StatusCode::OK, axum::Json(body))
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, stub_app).await.unwrap();
    });
    let (status, compute) = request_as(
        &app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Delayed remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create remote compute: {compute}");

    let put_app = app.clone();
    let put_project = project_id.clone();
    let put_cloud = cloud_id.clone();
    let put_token = fixture.admin_token.clone();
    let put = tokio::spawn(async move {
        request_as(
            &put_app,
            Method::PUT,
            format!("/v3/projects/{put_project}/nodes/{put_cloud}"),
            &put_token,
            Some(serde_json::json!({"name": "Delayed renamed"})),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("remote status refresh was reached")
        .expect("mock saw remote status refresh");
    let snapshot = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request_as(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/snapshots"),
            &fixture.admin_token,
            Some(serde_json::json!({"name": "While remote status is delayed"})),
        ),
    )
    .await
    .expect("unrelated project-locked snapshot waited for remote status HTTP");
    assert_eq!(
        snapshot.0,
        StatusCode::CREATED,
        "snapshot while remote status is delayed: {}",
        snapshot.1
    );
    release.notify_one();
    let (status, updated) = tokio::time::timeout(std::time::Duration::from_secs(5), put)
        .await
        .expect("PUT finished after remote status release")
        .expect("PUT task did not panic");
    assert_eq!(status, StatusCode::OK, "delayed remote PUT: {updated}");
    assert_eq!(updated["name"], "Delayed renamed");
    server.abort();
    let _ = &fixture.directory;
}

#[tokio::test]
async fn shared_host_policy_validation_skips_remote_nodes_for_link_attach() {
    let directory = TempDir::new().expect("temporary validation directory");
    let store = Store::connect_unseeded(
        directory
            .path()
            .join("validation.sqlite")
            .to_str()
            .expect("UTF-8 database path"),
    )
    .await
    .expect("test database connects");
    let state = AppState::new(store)
        .with_host_interface_validation(test_host_interface_validation(&directory));
    let remote = serde_json::json!({
        "node_type": "cloud",
        "compute_id": "remote1",
        "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
    });
    assert!(
        state.validate_host_interfaces(&remote).is_ok(),
        "shared validation (used by link attach) rejected a remote-only interface"
    );
    let local = serde_json::json!({
        "node_type": "cloud",
        "compute_id": "local",
        "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
    });
    assert!(
        state.validate_host_interfaces(&local).is_err(),
        "shared validation stopped checking local host interfaces"
    );
    let _ = &directory;
}

#[tokio::test]
async fn snapshot_restore_accepts_remote_cloud_with_remote_only_interface() {
    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Remote snapshot lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = uuid::Uuid::new_v4().to_string();
    let node = serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "name": "Remote cloud",
        "node_type": "cloud",
        "compute_id": "remote1",
        "ports_mapping": [{
            "name": "Ethernet0",
            "port_number": 0,
            "type": "ethernet",
            "interface": "ens19"
        }],
        "ports_count": 1,
        "allow_host_interfaces": ["ens19"],
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Remote cloud', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let (status, snapshot) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Remote snapshot"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();

    // The controller host fixture lacks ens19. Restoring must not validate the
    // remote node against controller interfaces, while still stripping saved
    // grants for a non-superadmin.
    let (status, restored) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
        &fixture.operator_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "remote snapshot restore: {restored}");
    let (status, restored_node) = request_as(
        app,
        Method::GET,
        format!("/v3/projects/{project_id}/nodes/{node_id}"),
        &fixture.admin_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "get restored node: {restored_node}");
    assert_eq!(restored_node["compute_id"], "remote1");
    assert_eq!(restored_node["ports_mapping"][0]["interface"], "ens19");
    assert!(
        restored_node
            .get("allow_host_interfaces")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty),
        "restore resurrected a remote host-interface grant: {restored_node}"
    );
    let _ = &fixture.directory;
}

#[tokio::test]
async fn auto_idlepc_compensation_project_404_does_not_recreate_empty_mirror_project() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = fixture.app.clone();
    let (status, project) = request_as(
        &app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "IdlePC missing project lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = uuid::Uuid::new_v4().to_string();
    let node = serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "name": "Remote router",
        "node_type": "dynamips",
        "compute_id": "remote1",
        "idlepc": "0x100",
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Remote router', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let (status, snapshot) = request_as(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Before missing-project probe"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    sqlx::query(
        "UPDATE topology_objects SET object_json = json_set(object_json, '$.idlepc', '0x200')
         WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(&node_id)
    .execute(fixture.store.pool())
    .await
    .unwrap();

    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    let seen_slot = Arc::new(Mutex::new(Some(seen_tx)));
    let calls = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let remote_mirror = Arc::new(Mutex::new(serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "compute_id": "local",
        "idlepc": "0x200"
    })));
    let release_for_stub = release.clone();
    let seen_slot_for_stub = seen_slot.clone();
    let calls_for_stub = calls.clone();
    let remote_mirror_for_probe = remote_mirror.clone();
    let calls_for_project = calls.clone();
    let calls_for_node = calls.clone();
    let calls_for_open = calls.clone();
    let stub_app = axum::Router::new()
        .route(
            "/v3/projects",
            axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
                let calls = calls_for_project.clone();
                async move {
                    calls
                        .lock()
                        .unwrap()
                        .push(("POST".to_owned(), "/v3/projects".to_owned()));
                    (StatusCode::CREATED, axum::Json(body))
                }
            }),
        )
        .route(
            "/v3/projects/{project_id}",
            axum::routing::get(|| async {
                (
                    StatusCode::NOT_FOUND,
                    axum::Json(serde_json::json!({"message": "project not found"})),
                )
            }),
        )
        .route(
            "/v3/projects/{project_id}/open",
            axum::routing::post(move || {
                let calls = calls_for_open.clone();
                async move {
                    calls.lock().unwrap().push((
                        "POST".to_owned(),
                        "open".to_owned(),
                    ));
                    axum::Json(serde_json::json!({}))
                }
            }),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}/dynamips/auto_idlepc",
            axum::routing::get(move || {
                let release = release_for_stub.clone();
                let seen_slot = seen_slot_for_stub.clone();
                let remote_mirror = remote_mirror_for_probe.clone();
                async move {
                    if let Some(tx) = seen_slot.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    release.notified().await;
                    remote_mirror.lock().unwrap()["idlepc"] = serde_json::json!("0x999");
                    axum::Json(serde_json::json!({"idlepc": "0x999"}))
                }
            }),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}",
            axum::routing::put(move |axum::Json(_body): axum::Json<Value>| {
                let calls = calls_for_node.clone();
                async move {
                    calls
                        .lock()
                        .unwrap()
                        .push(("PUT".to_owned(), "node".to_owned()));
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        axum::Json(serde_json::json!({"message": "stub node restore failure"})),
                    )
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, stub_app).await.unwrap();
    });
    let (status, compute) = request_as(
        &app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Missing project IdlePC remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");

    let probe_app = app.clone();
    let probe_project = project_id.clone();
    let probe_node = node_id.clone();
    let probe_token = fixture.admin_token.clone();
    let probe = tokio::spawn(async move {
        request_as(
            &probe_app,
            Method::GET,
            format!("/v3/projects/{probe_project}/nodes/{probe_node}/dynamips/auto_idlepc"),
            &probe_token,
            None,
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("auto_idlepc probe was reached")
        .expect("stub saw auto_idlepc probe");
    let (restore_status, restore_body) = request_as(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
        &fixture.admin_token,
        None,
    )
    .await;
    assert_eq!(
        restore_status,
        StatusCode::OK,
        "restore snapshot during paused auto_idlepc: {restore_body}"
    );
    release.notify_one();
    let (probe_status, probe_body) = tokio::time::timeout(std::time::Duration::from_secs(5), probe)
        .await
        .expect("probe finished")
        .expect("probe task did not panic");
    assert_eq!(
        probe_status,
        StatusCode::CONFLICT,
        "stale auto_idlepc compensation failure must be an applied conflict: {probe_body}"
    );
    let message = probe_body["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("could not be restored") && message.contains("project not found"),
        "error should report the missing mirror project: {probe_body}"
    );
    let calls = calls.lock().unwrap().clone();
    assert!(
        !calls
            .iter()
            .any(|(method, path)| method == "POST" && path == "/v3/projects"),
        "auto_idlepc compensation recreated a deleted mirror project: {calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|(method, path)| method == "PUT" && path == "node"),
        "auto_idlepc compensation tried to restore a node in a deleted project: {calls:?}"
    );
    assert_eq!(
        remote_mirror.lock().unwrap()["idlepc"], "0x999",
        "remote probe value changed unexpectedly"
    );
    server.abort();
    let _ = &fixture.directory;
}

#[tokio::test]
async fn remote_node_update_serializes_with_lifecycle_without_holding_project_lock() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let fixture = operator_auth_fixture().await;
    let app = fixture.app.clone();
    let (status, project) = request_as(
        &app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Lifecycle lock lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = uuid::Uuid::new_v4().to_string();
    let stored_node = serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "name": "Original cloud",
        "node_type": "cloud",
        "compute_id": "remote1",
        "ports_mapping": [{
            "name": "Ethernet0",
            "port_number": 0,
            "type": "ethernet",
            "interface": "ens19"
        }],
        "ports_count": 1,
        "allow_host_interfaces": [],
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Original cloud', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(stored_node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();

    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    let paused = Arc::new(AtomicBool::new(false));
    let seen_slot = Arc::new(Mutex::new(Some(seen_tx)));
    let calls = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let release_for_stub = release.clone();
    let paused_for_stub = paused.clone();
    let seen_slot_for_stub = seen_slot.clone();
    let calls_for_stub = calls.clone();
    let calls_for_lifecycle = calls.clone();
    let node_id_for_stub = node_id.clone();
    let stub_app = axum::Router::new()
        .route(
            "/v3/projects/{project_id}",
            axum::routing::get(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/open",
            axum::routing::post(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/nodes",
            axum::routing::get(move || {
                let node_id = node_id_for_stub.clone();
                async move {
                    axum::Json(serde_json::json!([{
                        "node_id": node_id,
                        "status": "stopped"
                    }]))
                }
            }),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}",
            axum::routing::put(
                move |axum::extract::Path((project_id, node_id)): axum::extract::Path<(String, String)>,
                      axum::Json(mut body): axum::Json<Value>| {
                    let release = release_for_stub.clone();
                    let paused = paused_for_stub.clone();
                    let seen_slot = seen_slot_for_stub.clone();
                    let calls = calls_for_stub.clone();
                    async move {
                        calls.lock().unwrap().push((
                            "PUT".to_owned(),
                            format!("/v3/projects/{project_id}/nodes/{node_id}"),
                        ));
                        if !paused.swap(true, Ordering::SeqCst) {
                            if let Some(tx) = seen_slot.lock().unwrap().take() {
                                let _ = tx.send(());
                            }
                            release.notified().await;
                        }
                        body["node_id"] = serde_json::json!(node_id);
                        body["project_id"] = serde_json::json!(project_id);
                        body["compute_id"] = serde_json::json!("local");
                        body["status"] = serde_json::json!("stopped");
                        (StatusCode::OK, axum::Json(body))
                    }
                },
            ),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}/start",
            axum::routing::post(
                move |axum::extract::Path((project_id, node_id)): axum::extract::Path<(String, String)>| {
                    let calls = calls_for_lifecycle.clone();
                    async move {
                        calls.lock().unwrap().push((
                            "POST".to_owned(),
                            format!("/v3/projects/{project_id}/nodes/{node_id}/start"),
                        ));
                        (
                            StatusCode::OK,
                            axum::Json(serde_json::json!({
                                "node_id": node_id,
                                "project_id": project_id,
                                "compute_id": "local",
                                "status": "started"
                            })),
                        )
                    }
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, stub_app).await.unwrap();
    });
    let (status, compute) = request_as(
        &app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Serialized remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");

    let put_app = app.clone();
    let put_project = project_id.clone();
    let put_node = node_id.clone();
    let put_token = fixture.admin_token.clone();
    let put = tokio::spawn(async move {
        request_as(
            &put_app,
            Method::PUT,
            format!("/v3/projects/{put_project}/nodes/{put_node}"),
            &put_token,
            Some(serde_json::json!({"name": "Updated while paused"})),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("remote PUT was reached")
        .expect("stub saw remote PUT");

    let start_app = app.clone();
    let start_project = project_id.clone();
    let start_node = node_id.clone();
    let start_token = fixture.admin_token.clone();
    let mut start = tokio::spawn(async move {
        request_as(
            &start_app,
            Method::POST,
            format!("/v3/projects/{start_project}/nodes/{start_node}/start"),
            &start_token,
            Some(serde_json::json!({})),
        )
        .await
    });
    // The paused remote PUT must not hold the project-wide lock.
    let snapshot = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request_as(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/snapshots"),
            &fixture.admin_token,
            Some(serde_json::json!({"name": "During paused remote PUT"})),
        ),
    )
    .await
    .expect("snapshot waited for the paused remote PUT");
    assert_eq!(snapshot.0, StatusCode::CREATED, "snapshot: {}", snapshot.1);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(150), &mut start)
            .await
            .is_err(),
        "lifecycle start ran while the same-node remote PUT still held the node lock"
    );
    release.notify_one();
    let (put_status, put_body) = tokio::time::timeout(std::time::Duration::from_secs(5), put)
        .await
        .expect("PUT finished")
        .expect("PUT task did not panic");
    assert_eq!(put_status, StatusCode::OK, "paused PUT: {put_body}");
    let (start_status, start_body) = tokio::time::timeout(std::time::Duration::from_secs(5), start)
        .await
        .expect("start finished")
        .expect("start task did not panic");
    assert_eq!(start_status, StatusCode::OK, "start: {start_body}");
    assert_eq!(start_body["status"], "started");

    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "Updated while paused");
    assert_eq!(
        stored["status"], "started",
        "stale remote confirmation overwrote the lifecycle result: {stored}"
    );
    let calls = calls.lock().unwrap().clone();
    assert_eq!(
        calls.iter().map(|(method, _)| method.as_str()).collect::<Vec<_>>(),
        vec!["PUT", "POST"],
        "lifecycle did not wait for the remote PUT: {calls:?}"
    );
    server.abort();
    let _ = &fixture.directory;
}

#[tokio::test]
async fn stale_remote_auto_idlepc_probe_does_not_overwrite_restored_node() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let fixture = operator_auth_fixture().await;
    let app = fixture.app.clone();
    let (status, project) = request_as(
        &app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Idle-PC restore lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = uuid::Uuid::new_v4().to_string();
    let node = serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "name": "Remote router",
        "node_type": "dynamips",
        "compute_id": "remote1",
        "idlepc": "0x100",
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Remote router', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let (status, snapshot) = request_as(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Before probe"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    sqlx::query(
        "UPDATE topology_objects SET object_json = json_set(object_json, '$.idlepc', '0x200')
         WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(&node_id)
    .execute(fixture.store.pool())
    .await
    .unwrap();

    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    let paused = Arc::new(AtomicBool::new(false));
    let seen_slot = Arc::new(Mutex::new(Some(seen_tx)));
    let remote_mirror = Arc::new(Mutex::new(serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "compute_id": "local",
        "idlepc": "0x200"
    })));
    let release_for_stub = release.clone();
    let paused_for_stub = paused.clone();
    let seen_slot_for_stub = seen_slot.clone();
    let remote_mirror_for_probe = remote_mirror.clone();
    let remote_mirror_for_update = remote_mirror.clone();
    let stub_app = axum::Router::new()
        .route(
            "/v3/projects/{project_id}",
            axum::routing::get(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/open",
            axum::routing::post(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}/dynamips/auto_idlepc",
            axum::routing::get(move || {
                let release = release_for_stub.clone();
                let paused = paused_for_stub.clone();
                let seen_slot = seen_slot_for_stub.clone();
                let remote_mirror = remote_mirror_for_probe.clone();
                async move {
                    if !paused.swap(true, Ordering::SeqCst) {
                        if let Some(tx) = seen_slot.lock().unwrap().take() {
                            let _ = tx.send(());
                        }
                        release.notified().await;
                    }
                    // Model the remote node's local auto_idlepc route, which
                    // persists the probed Idle-PC in the mirror row before
                    // returning it to the controller.
                    remote_mirror.lock().unwrap()["idlepc"] = serde_json::json!("0x999");
                    axum::Json(serde_json::json!({"idlepc": "0x999"}))
                }
            }),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}",
            axum::routing::put(
                move |axum::extract::Path((project_id, node_id)): axum::extract::Path<(
                    String,
                    String,
                )>,
                      axum::Json(body): axum::Json<Value>| {
                    let remote_mirror = remote_mirror_for_update.clone();
                    async move {
                        let mut remote = remote_mirror.lock().unwrap();
                        if let Some(idlepc) = body.get("idlepc") {
                            remote["idlepc"] = idlepc.clone();
                        }
                        remote["node_id"] = serde_json::json!(node_id);
                        remote["project_id"] = serde_json::json!(project_id);
                        remote["compute_id"] = serde_json::json!("local");
                        axum::Json(remote.clone())
                    }
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, stub_app).await.unwrap();
    });
    let (status, compute) = request_as(
        &app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Idle probe remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");

    let probe_app = app.clone();
    let probe_project = project_id.clone();
    let probe_node = node_id.clone();
    let probe_token = fixture.admin_token.clone();
    let probe = tokio::spawn(async move {
        request_as(
            &probe_app,
            Method::GET,
            format!("/v3/projects/{probe_project}/nodes/{probe_node}/dynamips/auto_idlepc"),
            &probe_token,
            None,
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("auto_idlepc probe was reached")
        .expect("stub saw auto_idlepc probe");
    let restored = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request_as(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
            &fixture.admin_token,
            None,
        ),
    )
    .await
    .expect("snapshot restore waited for the paused auto_idlepc probe");
    assert_eq!(restored.0, StatusCode::OK, "restore: {}", restored.1);
    release.notify_one();
    let (probe_status, probe_body) = tokio::time::timeout(std::time::Duration::from_secs(5), probe)
        .await
        .expect("probe finished")
        .expect("probe task did not panic");
    assert_eq!(
        probe_status,
        StatusCode::CONFLICT,
        "stale probe result should be rejected: {probe_body}"
    );
    assert!(
        probe_body["message"].as_str().is_some_and(|message| {
            message.contains("applied on the remote compute")
                && message.contains("and restored to the controller value")
        }),
        "stale probe response should report the remote change and restoration: {probe_body}"
    );
    assert_eq!(
        remote_mirror.lock().unwrap()["idlepc"], "0x100",
        "stale probe left the remote mirror diverged from the restored controller row"
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        stored["idlepc"], "0x100",
        "stale remote Idle-PC probe overwrote the restored node: {stored}"
    );
    server.abort();
    let _ = &fixture.directory;
}

#[tokio::test]
async fn remote_update_compensates_when_authorization_or_local_persistence_fails() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Stub remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Compensation lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, cloud) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Comp cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote cloud: {cloud}");
    let cloud_id = cloud["node_id"].as_str().unwrap().to_owned();
    stub_state.lock().unwrap().calls.clear();

    // The remote response attempts to widen the host-interface grant for a
    // non-superadmin. Authorization fails after the remote mutation and the
    // compensation PUT restores the previous remote values.
    stub_state.lock().unwrap().inject_allow_host_interfaces = Some(serde_json::json!(["lo"]));
    let (status, error) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}"),
        &fixture.operator_token,
        Some(serde_json::json!({"name": "Unauthorized rename"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "post-remote authorization failure: {error}"
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&cloud_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "Comp cloud");
    assert_eq!(
        stored["allow_host_interfaces"],
        serde_json::json!([]),
        "controller row changed after rejected remote update: {stored}"
    );
    {
        let stub = stub_state.lock().unwrap();
        let remote = stub
            .nodes
            .get(&(project_id.clone(), cloud_id.clone()))
            .expect("remote cloud mirror exists");
        assert_eq!(remote["name"], "Comp cloud", "remote state was not compensated: {remote}");
        assert_eq!(
            remote["allow_host_interfaces"],
            serde_json::json!([]),
            "remote grant was not compensated: {remote}"
        );
        let puts: Vec<_> = stub
            .calls
            .iter()
            .filter(|(method, path, _)| {
                method == "PUT" && path == &format!("/v3/projects/{project_id}/nodes/{cloud_id}")
            })
            .collect();
        assert_eq!(puts.len(), 2, "expected update plus compensation PUT: {:?}", stub.calls);
        assert_eq!(puts[1].2["name"], "Comp cloud");
    }
    stub_state.lock().unwrap().calls.clear();

    // Force the local confirmation UPDATE to fail after the remote PUT
    // succeeded; the compensation PUT must return the remote node to its old
    // values so both sides match.
    sqlx::query(&format!(
        "CREATE TRIGGER fail_remote_confirmation_persist BEFORE UPDATE ON topology_objects
         WHEN NEW.project_id = '{}' AND NEW.kind = 'node' AND NEW.object_id = '{}'
         BEGIN SELECT RAISE(ABORT, 'forced persist failure'); END",
        project_id, cloud_id
    ))
    .execute(fixture.store.pool())
    .await
    .unwrap();
    let (status, error) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Persisted nowhere"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "forced persistence failure: {error}"
    );
    sqlx::query("DROP TRIGGER fail_remote_confirmation_persist")
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&cloud_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "Comp cloud");
    {
        let stub = stub_state.lock().unwrap();
        let remote = stub
            .nodes
            .get(&(project_id.clone(), cloud_id.clone()))
            .expect("remote cloud mirror exists");
        assert_eq!(
            remote["name"], "Comp cloud",
            "remote state diverged after local persistence failed: {remote}"
        );
        let puts: Vec<_> = stub
            .calls
            .iter()
            .filter(|(method, path, _)| {
                method == "PUT" && path == &format!("/v3/projects/{project_id}/nodes/{cloud_id}")
            })
            .collect();
        assert_eq!(puts.len(), 2, "expected update plus compensation PUT: {:?}", stub.calls);
    }
    let _ = &fixture.directory;
}

#[tokio::test]
async fn stale_remote_lifecycle_reconciles_status_after_snapshot_restore() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let fixture = operator_auth_fixture().await;
    let app = fixture.app.clone();
    let (status, project) = request_as(
        &app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Lifecycle reconcile lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = uuid::Uuid::new_v4().to_string();
    let stored_node = serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "name": "Snapshot name",
        "node_type": "cloud",
        "compute_id": "remote1",
        "ports_mapping": [{
            "name": "Ethernet0",
            "port_number": 0,
            "type": "ethernet",
            "interface": "ens19"
        }],
        "ports_count": 1,
        "allow_host_interfaces": [],
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Snapshot name', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(stored_node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let (status, snapshot) = request_as(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Before remote start"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    sqlx::query(
        "UPDATE topology_objects SET object_json = json_set(object_json, '$.name', 'Current name')
         WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(&node_id)
    .execute(fixture.store.pool())
    .await
    .unwrap();

    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    let paused = Arc::new(AtomicBool::new(false));
    let seen_slot = Arc::new(Mutex::new(Some(seen_tx)));
    let release_for_stub = release.clone();
    let paused_for_stub = paused.clone();
    let seen_slot_for_stub = seen_slot.clone();
    let stub_app = axum::Router::new()
        .route(
            "/v3/projects/{project_id}",
            axum::routing::get(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/open",
            axum::routing::post(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}/start",
            axum::routing::post(
                move |axum::extract::Path((project_id, node_id)): axum::extract::Path<(
                    String,
                    String,
                )>| {
                    let release = release_for_stub.clone();
                    let paused = paused_for_stub.clone();
                    let seen_slot = seen_slot_for_stub.clone();
                    async move {
                        if !paused.swap(true, Ordering::SeqCst) {
                            if let Some(tx) = seen_slot.lock().unwrap().take() {
                                let _ = tx.send(());
                            }
                            release.notified().await;
                        }
                        (
                            StatusCode::OK,
                            axum::Json(serde_json::json!({
                                "node_id": node_id,
                                "project_id": project_id,
                                "compute_id": "local",
                                "status": "started",
                                "console": "127.0.0.1:5000",
                                "console_type": "telnet"
                            })),
                        )
                    }
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, stub_app).await.unwrap();
    });
    let (status, compute) = request_as(
        &app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Lifecycle reconcile remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");

    let start_app = app.clone();
    let start_project = project_id.clone();
    let start_node = node_id.clone();
    let start_token = fixture.admin_token.clone();
    let start = tokio::spawn(async move {
        request_as(
            &start_app,
            Method::POST,
            format!("/v3/projects/{start_project}/nodes/{start_node}/start"),
            &start_token,
            Some(serde_json::json!({})),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("remote start was reached")
        .expect("stub saw remote start");
    let restored = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request_as(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
            &fixture.admin_token,
            None,
        ),
    )
    .await
    .expect("snapshot restore waited for the paused remote start");
    assert_eq!(restored.0, StatusCode::OK, "restore: {}", restored.1);
    release.notify_one();
    let (start_status, start_body) = tokio::time::timeout(std::time::Duration::from_secs(5), start)
        .await
        .expect("start finished")
        .expect("start task did not panic");
    assert_eq!(
        start_status,
        StatusCode::OK,
        "stale lifecycle result should reconcile instead of failing: {start_body}"
    );
    assert_eq!(start_body["status"], "started", "reconciled response: {start_body}");
    assert_eq!(
        start_body["name"], "Snapshot name",
        "reconciliation should preserve concurrent restored fields: {start_body}"
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["status"], "started", "controller status was not reconciled: {stored}");
    assert_eq!(stored["name"], "Snapshot name", "restored name was overwritten: {stored}");
    server.abort();
    let _ = &fixture.directory;
}

#[tokio::test]
async fn stale_remote_confirmation_does_not_compensate_over_newer_remote_state() {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    let fixture = operator_auth_fixture().await;
    let app = fixture.app.clone();
    let (status, project) = request_as(
        &app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Stale confirmation lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = uuid::Uuid::new_v4().to_string();
    let stored_node = serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "name": "Before update",
        "node_type": "cloud",
        "compute_id": "remote1",
        "ports_mapping": [{
            "name": "Ethernet0",
            "port_number": 0,
            "type": "ethernet",
            "interface": "ens19"
        }],
        "ports_count": 1,
        "allow_host_interfaces": [],
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Before update', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(stored_node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let (status, snapshot) = request_as(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Before update snapshot"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    sqlx::query(
        "UPDATE topology_objects SET name='Current name', object_json = json_set(object_json, '$.name', 'Current name')
         WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(&node_id)
    .execute(fixture.store.pool())
    .await
    .unwrap();

    let remote_node = Arc::new(Mutex::new({
        let mut node = stored_node.clone();
        node["compute_id"] = serde_json::json!("local");
        node["name"] = serde_json::json!("Current name");
        node
    }));
    let calls = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    let paused = Arc::new(AtomicBool::new(false));
    let seen_slot = Arc::new(Mutex::new(Some(seen_tx)));
    let release_for_stub = release.clone();
    let paused_for_stub = paused.clone();
    let seen_slot_for_stub = seen_slot.clone();
    let calls_for_stub = calls.clone();
    let remote_node_for_stub = remote_node.clone();
    let stub_app = axum::Router::new()
        .route(
            "/v3/projects/{project_id}",
            axum::routing::get(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/open",
            axum::routing::post(|| async { axum::Json(serde_json::json!({})) }),
        )
        .route(
            "/v3/projects/{project_id}/nodes/{node_id}",
            axum::routing::put(
                move |axum::extract::Path((project_id, node_id)): axum::extract::Path<(
                    String,
                    String,
                )>,
                      axum::Json(body): axum::Json<Value>| {
                    let release = release_for_stub.clone();
                    let paused = paused_for_stub.clone();
                    let seen_slot = seen_slot_for_stub.clone();
                    let calls = calls_for_stub.clone();
                    let remote_node = remote_node_for_stub.clone();
                    async move {
                        calls.lock().unwrap().push((node_id.clone(), body.clone()));
                        if !paused.swap(true, Ordering::SeqCst) {
                            if let Some(tx) = seen_slot.lock().unwrap().take() {
                                let _ = tx.send(());
                            }
                            release.notified().await;
                        }
                        let mut node = remote_node.lock().unwrap();
                        if let Some(object) = body.as_object() {
                            for (key, value) in object {
                                node[key] = value.clone();
                            }
                        }
                        node["node_id"] = serde_json::json!(node_id);
                        node["project_id"] = serde_json::json!(project_id);
                        node["compute_id"] = serde_json::json!("local");
                        (StatusCode::OK, axum::Json(node.clone()))
                    }
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        axum::serve(listener, stub_app).await.unwrap();
    });
    let (status, compute) = request_as(
        &app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Stale confirmation remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");

    let put_app = app.clone();
    let put_project = project_id.clone();
    let put_node = node_id.clone();
    let put_token = fixture.admin_token.clone();
    let put = tokio::spawn(async move {
        request_as(
            &put_app,
            Method::PUT,
            format!("/v3/projects/{put_project}/nodes/{put_node}"),
            &put_token,
            Some(serde_json::json!({"name": "Remote update"})),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("remote PUT was reached")
        .expect("stub saw remote PUT");
    let restored = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request_as(
            &app,
            Method::POST,
            format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
            &fixture.admin_token,
            None,
        ),
    )
    .await
    .expect("snapshot restore waited for the paused remote PUT");
    assert_eq!(restored.0, StatusCode::OK, "restore: {}", restored.1);
    release.notify_one();
    let (put_status, put_body) = tokio::time::timeout(std::time::Duration::from_secs(5), put)
        .await
        .expect("PUT finished")
        .expect("PUT task did not panic");
    assert_eq!(
        put_status,
        StatusCode::CONFLICT,
        "stale remote confirmation: {put_body}"
    );
    assert!(
        put_body["message"]
            .as_str()
            .is_some_and(|message| message.contains("remote update was applied")),
        "stale confirmation error should say the remote update was applied: {put_body}"
    );
    let calls = calls.lock().unwrap().clone();
    assert_eq!(
        calls.len(),
        1,
        "stale confirmation must not compensate with pre-restore values: {calls:?}"
    );
    assert_eq!(
        remote_node.lock().unwrap()["name"], "Remote update",
        "compensation overwrote the newer remote state"
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "Before update", "restored controller row changed: {stored}");
    server.abort();
    let _ = &fixture.directory;
}

#[tokio::test]
async fn remote_config_compensation_strips_derived_and_runtime_fields() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Stub remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Compensation fields lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, cloud) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Comp cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote cloud: {cloud}");
    let cloud_id = cloud["node_id"].as_str().unwrap().to_owned();
    // Give the stored row runtime/derived values that differ from the remote
    // response so the compensation key set tries to include them.
    let mut stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&cloud_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    stored["status"] = serde_json::json!("stopped");
    stored["console"] = serde_json::json!("stored-console");
    stored["console_type"] = serde_json::json!("telnet");
    stored["nat_interface"] = serde_json::json!("stored-nat");
    sqlx::query(
        "UPDATE topology_objects SET object_json=? WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(stored.to_string())
    .bind(&project_id)
    .bind(&cloud_id)
    .execute(fixture.store.pool())
    .await
    .unwrap();
    {
        let mut stub = stub_state.lock().unwrap();
        let remote = stub
            .nodes
            .get_mut(&(project_id.clone(), cloud_id.clone()))
            .expect("remote cloud mirror exists");
        remote["status"] = serde_json::json!("started");
        remote["console"] = serde_json::json!("remote-console");
        remote["console_type"] = serde_json::json!("vnc");
        remote["ports_count"] = serde_json::json!(2);
        remote["nat_interface"] = serde_json::json!("remote-nat");
        stub.calls.clear();
    }
    sqlx::query(&format!(
        "CREATE TRIGGER fail_remote_config_persist BEFORE UPDATE ON topology_objects
         WHEN NEW.project_id = '{}' AND NEW.kind = 'node' AND NEW.object_id = '{}'
         BEGIN SELECT RAISE(ABORT, 'forced persist failure'); END",
        project_id, cloud_id
    ))
    .execute(fixture.store.pool())
    .await
    .unwrap();
    let (status, error) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}/config"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Comp cloud renamed"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "forced config persistence failure: {error}"
    );
    sqlx::query("DROP TRIGGER fail_remote_config_persist")
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let stub = stub_state.lock().unwrap();
    let puts: Vec<_> = stub
        .calls
        .iter()
        .filter(|(method, path, _)| {
            method == "PUT"
                && path == &format!("/v3/projects/{project_id}/nodes/{cloud_id}/config")
        })
        .collect();
    assert_eq!(puts.len(), 2, "expected update plus compensation PUT: {:?}", stub.calls);
    let compensation = &puts[1].2;
    assert_eq!(compensation["name"], "Comp cloud");
    for key in [
        "ports_count",
        "nat_interface",
        "status",
        "console",
        "console_type",
        "node_id",
        "project_id",
        "compute_id",
    ] {
        assert!(
            compensation.get(key).is_none(),
            "compensation PUT must not include derived/runtime field {key}: {compensation}"
        );
    }
    let _ = &fixture.directory;
}

#[tokio::test]
async fn remote_node_create_with_invalid_response_removes_new_mirror_project() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Stub remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Invalid mirror response lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    stub_state.lock().unwrap().calls.clear();
    stub_state.lock().unwrap().node_create_non_object = true;
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Invalid mirror node",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "invalid remote node response: {error}"
    );
    let stub = stub_state.lock().unwrap();
    assert!(
        !stub.projects.contains(&project_id),
        "invalid node response left the newly created mirror project behind: {:?}",
        stub.projects
    );
    assert!(
        stub.calls.iter().any(|(method, path, _)| {
            method == "DELETE" && path == &format!("/v3/projects/{project_id}")
        }),
        "invalid node response did not delete the newly created mirror project: {:?}",
        stub.calls
    );
    drop(stub);
    let nodes: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'")
            .bind(&project_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap();
    assert_eq!(nodes, 0, "invalid node response inserted a local mirror node");
    let _ = &fixture.directory;
}

#[tokio::test]
async fn node_deletion_cleans_up_link_created_while_paused_before_validation() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Stub remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Deletion link cleanup lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_body = |name: &str| {
        serde_json::json!({
            "compute_id": "remote1",
            "name": name,
            "node_type": "cloud",
            "ports_mapping": [
                {"name":"Ethernet0","port_number":0,"type":"ethernet","interface":"ens19"},
                {"name":"Ethernet1","port_number":1,"type":"ethernet","interface":"ens20"}
            ]
        })
    };
    let (status, node_a) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(node_body("Delete cloud A")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create node A: {node_a}");
    let node_a_id = node_a["node_id"].as_str().unwrap().to_owned();
    let (status, node_b) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(node_body("Keep cloud B")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create node B: {node_b}");
    let node_b_id = node_b["node_id"].as_str().unwrap().to_owned();
    let link_a_id = uuid::Uuid::new_v4().to_string();
    let (status, link_a) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/links"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "link_id": link_a_id,
            "nodes": [
                {"node_id": node_a_id, "adapter_number": 0, "port_number": 0},
                {"node_id": node_b_id, "adapter_number": 0, "port_number": 0}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create link A: {link_a}");
    stub_state.lock().unwrap().calls.clear();
    let (delete_started_tx, delete_started_rx) = tokio::sync::oneshot::channel::<()>();
    let delete_release = Arc::new(tokio::sync::Notify::new());
    crate::api::topology::install_deletion_pause(
        &project_id,
        delete_started_tx,
        delete_release.clone(),
    );
    let delete_app = app.clone();
    let delete_project = project_id.clone();
    let delete_node = node_a_id.clone();
    let delete_token = fixture.admin_token.clone();
    let delete = tokio::spawn(async move {
        request_as(
            &delete_app,
            Method::DELETE,
            format!("/v3/projects/{delete_project}/nodes/{delete_node}"),
            &delete_token,
            None,
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), delete_started_rx)
        .await
        .expect("deletion pause was reached")
        .expect("deletion pause was installed");
    // The deletion is paused before taking the project lock and before any
    // link/runtime cleanup. Create a new link to the deleting node in that
    // window; it must be cleaned once the locked validation proceeds.
    assert!(
        !stub_state.lock().unwrap().calls.iter().any(|(method, path, _)| {
            method == "DELETE" && path.starts_with(&format!("/v3/projects/{project_id}/links/"))
        }),
        "deletion cleaned a link before its final locked validation"
    );
    let link_b_id = uuid::Uuid::new_v4().to_string();
    let (status, link_b) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/links"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "link_id": link_b_id,
            "nodes": [
                {"node_id": node_a_id, "adapter_number": 0, "port_number": 1},
                {"node_id": node_b_id, "adapter_number": 0, "port_number": 1}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create link during deletion pause: {link_b}");
    delete_release.notify_one();
    let (delete_status, delete_body) =
        tokio::time::timeout(std::time::Duration::from_secs(5), delete)
            .await
            .expect("node deletion finished")
            .expect("delete task did not panic");
    assert_eq!(
        delete_status,
        StatusCode::NO_CONTENT,
        "node deletion: {delete_body}"
    );
    let stub = stub_state.lock().unwrap();
    assert!(
        stub.calls.iter().any(|(method, path, _)| {
            method == "DELETE"
                && path == &format!("/v3/projects/{project_id}/links/{link_b_id}")
        }),
        "link created before the locked deletion validation was not cleaned up: {:?}",
        stub.calls
    );
    drop(stub);
    let links: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='link'")
            .bind(&project_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap();
    assert_eq!(links, 0, "deleted node links remained in the controller store");
    let _ = &fixture.directory;
}

#[tokio::test]
async fn snapshot_restore_of_locked_node_while_deletion_paused_keeps_link_state() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Deletion locked restore remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Deletion locked restore lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_body = |name: &str| {
        serde_json::json!({
            "compute_id": "remote1",
            "name": name,
            "node_type": "cloud",
            "ports_mapping": [
                {"name":"Ethernet0","port_number":0,"type":"ethernet","interface":"ens19"},
                {"name":"Ethernet1","port_number":1,"type":"ethernet","interface":"ens20"}
            ]
        })
    };
    let (status, node_a) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(node_body("Locked restore A")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create node A: {node_a}");
    let node_a_id = node_a["node_id"].as_str().unwrap().to_owned();
    let (status, node_b) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(node_body("Keep restore B")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create node B: {node_b}");
    let node_b_id = node_b["node_id"].as_str().unwrap().to_owned();
    let link_id = uuid::Uuid::new_v4().to_string();
    let (status, link) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/links"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "link_id": link_id,
            "nodes": [
                {"node_id": node_a_id, "adapter_number": 0, "port_number": 0},
                {"node_id": node_b_id, "adapter_number": 0, "port_number": 0}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create link: {link}");
    // Snapshot while the project is locked so restore brings back a locked node.
    let (status, locked) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/lock"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "lock project: {locked}");
    let (status, snapshot) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Locked snapshot"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    let (status, unlocked) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/unlock"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "unlock project: {unlocked}");
    stub_state.lock().unwrap().calls.clear();

    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    crate::api::topology::install_deletion_pause(&project_id, started_tx, release.clone());
    let delete_app = app.clone();
    let delete_project = project_id.clone();
    let delete_node = node_a_id.clone();
    let delete_token = fixture.admin_token.clone();
    let delete = tokio::spawn(async move {
        request_as(
            &delete_app,
            Method::DELETE,
            format!("/v3/projects/{delete_project}/nodes/{delete_node}"),
            &delete_token,
            None,
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), started_rx)
        .await
        .expect("deletion pause was reached")
        .expect("deletion pause was installed");
    let (restore_status, restore_body) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
        &fixture.admin_token,
        None,
    )
    .await;
    assert_eq!(
        restore_status,
        StatusCode::OK,
        "restore locked snapshot during deletion pause: {restore_body}"
    );
    release.notify_one();
    let (delete_status, delete_body) =
        tokio::time::timeout(std::time::Duration::from_secs(5), delete)
            .await
            .expect("node deletion finished")
            .expect("delete task did not panic");
    assert_eq!(
        delete_status,
        StatusCode::CONFLICT,
        "deletion after snapshot restored a locked node must fail without cleanup: {delete_body}"
    );
    assert!(
        !stub_state
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|(method, path, _)| {
                method == "DELETE"
                    && (path.starts_with(&format!("/v3/projects/{project_id}/links/"))
                        || path.starts_with(&format!("/v3/projects/{project_id}/nodes/")))
            }),
        "failing deletion destroyed remote link or node runtime: {:?}",
        stub_state.lock().unwrap().calls
    );
    let restored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&node_a_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert!(
        restored["locked"] == true || restored["locked"] == 1,
        "restored node was not locked: {restored}"
    );
    let links: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='link'")
            .bind(&project_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap();
    assert_eq!(links, 1, "failing deletion removed the restored link row");
    let _ = &fixture.directory;
}

#[tokio::test]
async fn snapshot_restore_removing_node_while_deletion_paused_keeps_link_state() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Deletion removed restore remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Deletion removed restore lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_body = |name: &str| {
        serde_json::json!({
            "compute_id": "remote1",
            "name": name,
            "node_type": "cloud",
            "ports_mapping": [
                {"name":"Ethernet0","port_number":0,"type":"ethernet","interface":"ens19"},
                {"name":"Ethernet1","port_number":1,"type":"ethernet","interface":"ens20"}
            ]
        })
    };
    let (status, node_b) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(node_body("Keep removed restore B")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create node B: {node_b}");
    let node_b_id = node_b["node_id"].as_str().unwrap().to_owned();
    let (status, snapshot) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Without deleting node"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    let (status, node_a) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(node_body("Removed restore A")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create node A: {node_a}");
    let node_a_id = node_a["node_id"].as_str().unwrap().to_owned();
    let link_id = uuid::Uuid::new_v4().to_string();
    let (status, link) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/links"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "link_id": link_id,
            "nodes": [
                {"node_id": node_a_id, "adapter_number": 0, "port_number": 0},
                {"node_id": node_b_id, "adapter_number": 0, "port_number": 0}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create link: {link}");
    stub_state.lock().unwrap().calls.clear();

    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    crate::api::topology::install_deletion_pause(&project_id, started_tx, release.clone());
    let delete_app = app.clone();
    let delete_project = project_id.clone();
    let delete_node = node_a_id.clone();
    let delete_token = fixture.admin_token.clone();
    let delete = tokio::spawn(async move {
        request_as(
            &delete_app,
            Method::DELETE,
            format!("/v3/projects/{delete_project}/nodes/{delete_node}"),
            &delete_token,
            None,
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), started_rx)
        .await
        .expect("deletion pause was reached")
        .expect("deletion pause was installed");
    let (restore_status, restore_body) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
        &fixture.admin_token,
        None,
    )
    .await;
    assert_eq!(
        restore_status,
        StatusCode::OK,
        "restore snapshot removing node during deletion pause: {restore_body}"
    );
    release.notify_one();
    let (delete_status, delete_body) =
        tokio::time::timeout(std::time::Duration::from_secs(5), delete)
            .await
            .expect("node deletion finished")
            .expect("delete task did not panic");
    assert_eq!(
        delete_status,
        StatusCode::NOT_FOUND,
        "deletion of snapshot-removed node must fail without cleanup: {delete_body}"
    );
    assert!(
        !stub_state
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|(method, path, _)| {
                method == "DELETE"
                    && (path.starts_with(&format!("/v3/projects/{project_id}/links/"))
                        || path.starts_with(&format!("/v3/projects/{project_id}/nodes/")))
            }),
        "failing deletion destroyed remote link or node runtime: {:?}",
        stub_state.lock().unwrap().calls
    );
    let removed: Option<String> = sqlx::query_scalar(
        "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(&project_id)
    .bind(&node_a_id)
    .fetch_optional(fixture.store.pool())
    .await
    .unwrap();
    assert!(removed.is_none(), "snapshot-removed node row remained");
    let links: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='link'")
            .bind(&project_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap();
    assert_eq!(links, 0, "link row should match the restored snapshot without the deleted node");
    let _ = &fixture.directory;
}

#[tokio::test]
async fn unexpected_remote_update_confirmations_compensate_for_node_and_config() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Invalid confirmation remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Invalid confirmation lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, cloud) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Confirm cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote cloud: {cloud}");
    let cloud_id = cloud["node_id"].as_str().unwrap().to_owned();

    for (case, suffix, mode) in [
        ("node non-object", "", "non_object"),
        ("node mismatch", "", "mismatch"),
        ("config non-object", "/config", "non_object"),
        ("config mismatch", "/config", "mismatch"),
    ] {
        stub_state.lock().unwrap().calls.clear();
        stub_state.lock().unwrap().invalid_update_confirmation = Some(mode.to_owned());
        let (status, error) = request_as(
            app,
            Method::PUT,
            format!("/v3/projects/{project_id}/nodes/{cloud_id}{suffix}"),
            &fixture.admin_token,
            Some(serde_json::json!({"name": format!("Changed {case}")})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_GATEWAY,
            "invalid remote update confirmation ({case}): {error}"
        );
        let message = error["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("applied") && message.contains("restored"),
            "invalid confirmation error should report applied and restored remote mutation ({case}): {error}"
        );
        let stored: Value = serde_json::from_str(
            &sqlx::query_scalar::<_, String>(
                "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
            )
            .bind(&project_id)
            .bind(&cloud_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            stored["name"], "Confirm cloud",
            "invalid remote confirmation persisted locally ({case}): {stored}"
        );
        let stub = stub_state.lock().unwrap();
        let remote = stub
            .nodes
            .get(&(project_id.clone(), cloud_id.clone()))
            .expect("remote cloud mirror exists");
        assert_eq!(
            remote["name"], "Confirm cloud",
            "invalid remote confirmation was not compensated ({case}): {remote}"
        );
        let puts: Vec<_> = stub
            .calls
            .iter()
            .filter(|(method, path, _)| {
                method == "PUT"
                    && path == &format!("/v3/projects/{project_id}/nodes/{cloud_id}{suffix}")
            })
            .collect();
        assert_eq!(
            puts.len(),
            2,
            "expected attempted update plus compensation PUT ({case}): {:?}",
            stub.calls
        );
    }
    let _ = &fixture.directory;
}

#[tokio::test]
async fn malformed_remote_confirmation_after_snapshot_restore_reports_applied_conflict() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Restored confirmation remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Restored confirmation lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, cloud) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Snapshot cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote cloud: {cloud}");
    let cloud_id = cloud["node_id"].as_str().unwrap().to_owned();
    let (status, snapshot) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Before remote change"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    let mut current_node: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&cloud_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    current_node["name"] = serde_json::json!("Current cloud");
    sqlx::query(
        "UPDATE topology_objects SET name='Current cloud', object_json=? WHERE project_id=? AND kind='node' AND object_id=?",
    )
    .bind(current_node.to_string())
    .bind(&project_id)
    .bind(&cloud_id)
    .execute(fixture.store.pool())
    .await
    .unwrap();
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    {
        let mut stub = stub_state.lock().unwrap();
        stub.calls.clear();
        stub.invalid_update_confirmation = Some("mismatch".to_owned());
        stub.pause_next_node_update = Some((seen_tx, release.clone()));
    }
    let put_app = app.clone();
    let put_project = project_id.clone();
    let put_cloud = cloud_id.clone();
    let put_token = fixture.admin_token.clone();
    let put = tokio::spawn(async move {
        request_as(
            &put_app,
            Method::PUT,
            format!("/v3/projects/{put_project}/nodes/{put_cloud}"),
            &put_token,
            Some(serde_json::json!({"name": "Attempted cloud"})),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
        .await
        .expect("remote PUT was reached")
        .expect("stub saw remote PUT");
    let (restore_status, restore_body) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        request_as(
            app,
            Method::POST,
            format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
            &fixture.admin_token,
            None,
        ),
    )
    .await
    .expect("snapshot restore ran while remote PUT was paused");
    assert_eq!(
        restore_status,
        StatusCode::OK,
        "restore snapshot during remote PUT: {restore_body}"
    );
    release.notify_one();
    let (status, error) = tokio::time::timeout(std::time::Duration::from_secs(5), put)
        .await
        .expect("remote PUT finished")
        .expect("PUT task did not panic");
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "stale malformed confirmation must report applied-but-unreconciled conflict: {error}"
    );
    let message = error["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("applied")
            && message.contains("changed")
            && message.contains("not compensated"),
        "conflict should explain the controller row changed and remote was not compensated: {error}"
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&cloud_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "Snapshot cloud", "restored controller row was overwritten: {stored}");
    let stub = stub_state.lock().unwrap();
    assert_eq!(
        stub.calls
            .iter()
            .filter(|(method, path, _)| {
                method == "PUT" && path == &format!("/v3/projects/{project_id}/nodes/{cloud_id}")
            })
            .count(),
        1,
        "stale pre-restore compensation PUT should not be sent: {:?}",
        stub.calls
    );
    drop(stub);
    let _ = &fixture.directory;
}

#[tokio::test]
async fn malformed_compensation_confirmation_is_not_reported_as_restored() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Bad compensation remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Bad compensation lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, cloud) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Compensation cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote cloud: {cloud}");
    let cloud_id = cloud["node_id"].as_str().unwrap().to_owned();
    {
        let mut stub = stub_state.lock().unwrap();
        stub.calls.clear();
        stub.invalid_update_confirmation = Some("non_object".to_owned());
        stub.invalid_compensation_confirmation = Some("mismatch".to_owned());
    }
    let (status, error) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Changed before bad compensation"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "malformed compensation confirmation must be reported as applied conflict: {error}"
    );
    let message = error["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("could not be restored") && message.contains("not confirmed"),
        "error must not claim restoration when the compensation response was malformed: {error}"
    );
    assert!(
        !message.contains("has been restored"),
        "malformed compensation confirmation was reported as restored: {error}"
    );
    let stored: Value = serde_json::from_str(
        &sqlx::query_scalar::<_, String>(
            "SELECT object_json FROM topology_objects WHERE project_id=? AND kind='node' AND object_id=?",
        )
        .bind(&project_id)
        .bind(&cloud_id)
        .fetch_one(fixture.store.pool())
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored["name"], "Compensation cloud", "failed confirmation persisted locally: {stored}");
    let stub = stub_state.lock().unwrap();
    assert_eq!(
        stub.calls
            .iter()
            .filter(|(method, path, _)| {
                method == "PUT" && path == &format!("/v3/projects/{project_id}/nodes/{cloud_id}")
            })
            .count(),
        2,
        "expected attempted and compensating PUTs: {:?}",
        stub.calls
    );
    drop(stub);
    let _ = &fixture.directory;
}

#[tokio::test]
async fn compensation_project_404_does_not_recreate_empty_mirror_project() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Missing compensation project remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Missing compensation project lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, cloud) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Deleted project cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote cloud: {cloud}");
    let cloud_id = cloud["node_id"].as_str().unwrap().to_owned();
    {
        let mut stub = stub_state.lock().unwrap();
        stub.calls.clear();
        stub.invalid_update_confirmation = Some("non_object".to_owned());
        stub.remove_project_on_invalid_update = true;
        stub.fail_compensation_update = true;
    }
    let (status, error) = request_as(
        app,
        Method::PUT,
        format!("/v3/projects/{project_id}/nodes/{cloud_id}"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Changed after project delete"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "compensation against a deleted mirror project must report applied conflict: {error}"
    );
    let message = error["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("could not be restored"),
        "compensation failure was not reported: {error}"
    );
    let stub = stub_state.lock().unwrap();
    assert!(
        !stub.projects.contains(&project_id),
        "compensation recreated an orphaned empty mirror project: {:?}",
        stub.projects
    );
    assert!(
        !stub.calls.iter().any(|(method, path, _)| {
            method == "POST" && path == &format!("/v3/projects/{project_id}")
        }),
        "compensation attempted to create the deleted mirror project: {:?}",
        stub.calls
    );
    assert_eq!(
        stub.calls
            .iter()
            .filter(|(method, path, _)| {
                method == "PUT" && path == &format!("/v3/projects/{project_id}/nodes/{cloud_id}")
            })
            .count(),
        1,
        "compensation should stop when the mirror project is gone: {:?}",
        stub.calls
    );
    drop(stub);
    let _ = &fixture.directory;
}

#[tokio::test]
async fn overlapping_remote_node_creates_do_not_delete_sibling_on_rollback() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Overlapping create remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Overlapping create lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    sqlx::query(&format!(
        "CREATE TRIGGER fail_first_overlapping_remote_insert BEFORE INSERT ON topology_objects
         WHEN NEW.project_id = '{}' AND NEW.kind = 'node' AND NEW.name = 'First overlapping remote'
         BEGIN SELECT RAISE(ABORT, 'forced first overlapping remote insert failure'); END",
        project_id
    ))
    .execute(fixture.store.pool())
    .await
    .unwrap();
    let node_body = |name: &str| {
        serde_json::json!({
            "compute_id": "remote1",
            "name": name,
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })
    };
    let (create_started_tx, create_started_rx) = tokio::sync::oneshot::channel::<()>();
    let create_release = Arc::new(tokio::sync::Notify::new());
    {
        let mut stub = stub_state.lock().unwrap();
        stub.calls.clear();
        stub.pause_next_node_create = Some((create_started_tx, create_release.clone()));
    }
    let first_app = app.clone();
    let first_project = project_id.clone();
    let first_token = fixture.admin_token.clone();
    let first = tokio::spawn(async move {
        request_as(
            &first_app,
            Method::POST,
            format!("/v3/projects/{first_project}/nodes"),
            &first_token,
            Some(node_body("First overlapping remote")),
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), create_started_rx)
        .await
        .expect("first remote node create was reached")
        .expect("stub saw first remote node create");
    let second_app = app.clone();
    let second_project = project_id.clone();
    let second_token = fixture.admin_token.clone();
    let mut second = tokio::spawn(async move {
        request_as(
            &second_app,
            Method::POST,
            format!("/v3/projects/{second_project}/nodes"),
            &second_token,
            Some(node_body("Second overlapping remote")),
        )
        .await
    });
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(250), &mut second)
            .await
            .is_err(),
        "second create ran while the first create still owned the fresh mirror project rollback"
    );
    create_release.notify_one();
    let (first_status, first_error) =
        tokio::time::timeout(std::time::Duration::from_secs(5), first)
            .await
            .expect("first create finished")
            .expect("first create task did not panic");
    assert_eq!(
        first_status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "first create local insert failure: {first_error}"
    );
    let (second_status, second_node) =
        tokio::time::timeout(std::time::Duration::from_secs(5), second)
            .await
            .expect("second create finished")
            .expect("second create task did not panic");
    assert_eq!(
        second_status,
        StatusCode::CREATED,
        "second overlapping remote create: {second_node}"
    );
    let second_node_id = second_node["node_id"].as_str().unwrap().to_owned();
    let local_nodes: Vec<String> = sqlx::query_scalar(
        "SELECT object_id FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(&project_id)
    .fetch_all(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(local_nodes, vec![second_node_id.clone()], "local nodes after overlapping creates");
    let stub = stub_state.lock().unwrap();
    assert!(
        stub.projects.contains(&project_id),
        "failed first create deleted the second create's mirror project: {:?}",
        stub.projects
    );
    assert!(
        stub.nodes
            .contains_key(&(project_id.clone(), second_node_id.clone())),
        "failed first create deleted the second remote node: {:?}",
        stub.nodes.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        stub.nodes.len(),
        1,
        "unexpected remote mirror nodes remained: {:?}",
        stub.nodes.keys().collect::<Vec<_>>()
    );
    drop(stub);
    let _ = &fixture.directory;
}

#[tokio::test]
async fn remote_duplicate_rejects_mismatched_returned_node_id_and_cleans_up() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Mismatched id remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");

    // Fresh project: the mirror project was created by this call, so a
    // mismatched returned node id must clean the actual returned node and the
    // newly created mirror project.
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Mismatch fresh mirror lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let source_id = uuid::Uuid::new_v4().to_string();
    let source = serde_json::json!({
        "node_id": source_id,
        "project_id": project_id,
        "name": "Source remote cloud",
        "node_type": "cloud",
        "compute_id": "remote1",
        "ports_mapping": [stub_cloud_default("source")],
        "ports_count": 1,
        "allow_host_interfaces": [],
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Source remote cloud', ?)")
        .bind(&project_id)
        .bind(&source_id)
        .bind(source.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    stub_state.lock().unwrap().calls.clear();
    stub_state.lock().unwrap().node_create_id_override =
        Some("returned-other-node-id".to_owned());
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{source_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "mismatched returned node id should fail: {error}"
    );
    assert!(
        error["message"]
            .as_str()
            .is_some_and(|message| message.contains("returned-other-node-id")
                && message.contains("instead of requested node_id")),
        "error should identify the mismatched returned id: {error}"
    );
    {
        let stub = stub_state.lock().unwrap();
        assert!(
            !stub.projects.contains(&project_id),
            "mismatched node id left the newly created mirror project: {:?}",
            stub.projects
        );
        assert!(
            stub.calls.iter().any(|(method, path, _)| {
                method == "DELETE"
                    && path == &format!("/v3/projects/{project_id}/nodes/returned-other-node-id")
            }),
            "mismatched node id did not delete the actual returned node: {:?}",
            stub.calls
        );
        assert!(
            stub.calls.iter().any(|(method, path, _)| {
                method == "DELETE" && path == &format!("/v3/projects/{project_id}")
            }),
            "mismatched node id did not delete the newly created mirror project: {:?}",
            stub.calls
        );
    }
    let nodes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(&project_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(nodes, 1, "failed remote duplicate inserted a local node copy");

    // Preexisting mirror project: only the mismatched node is removed; the
    // existing remote mirror project and its nodes stay intact.
    let (status, existing_project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Mismatch existing mirror lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {existing_project}");
    let existing_pid = existing_project["project_id"].as_str().unwrap().to_owned();
    let (status, existing_node) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{existing_pid}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Existing remote cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create existing remote node: {existing_node}");
    let existing_id = existing_node["node_id"].as_str().unwrap().to_owned();
    stub_state.lock().unwrap().calls.clear();
    stub_state.lock().unwrap().node_create_id_override =
        Some("returned-other-node-id".to_owned());
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{existing_pid}/nodes/{existing_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "mismatched returned node id with existing mirror project: {error}"
    );
    {
        let stub = stub_state.lock().unwrap();
        assert!(
            stub.projects.contains(&existing_pid),
            "mismatch removed the preexisting mirror project: {:?}",
            stub.projects
        );
        assert!(
            stub.nodes
                .contains_key(&(existing_pid.clone(), existing_id.clone())),
            "mismatch removed the existing mirror node: {:?}",
            stub.nodes.keys().collect::<Vec<_>>()
        );
        assert!(
            !stub
                .nodes
                .contains_key(&(existing_pid.clone(), "returned-other-node-id".to_owned())),
            "mismatch left the actual returned node"
        );
        assert!(
            stub.calls.iter().any(|(method, path, _)| {
                method == "DELETE"
                    && path
                        == &format!(
                            "/v3/projects/{existing_pid}/nodes/returned-other-node-id"
                        )
            }),
            "mismatch did not delete the returned node: {:?}",
            stub.calls
        );
        assert!(
            !stub.calls.iter().any(|(method, path, _)| {
                method == "DELETE" && path == &format!("/v3/projects/{existing_pid}")
            }),
            "mismatch deleted a preexisting mirror project: {:?}",
            stub.calls
        );
    }
    let local_nodes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(&existing_pid)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(local_nodes, 1, "failed remote duplicate persisted a copy");
    let _ = &fixture.directory;
}

#[tokio::test]
async fn failed_duplicate_rolls_back_partially_copied_runtime_directories() {
    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Duplicate runtime rollback lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let source_id = uuid::Uuid::new_v4().to_string();
    let source = serde_json::json!({
        "node_id": source_id,
        "project_id": project_id,
        "name": "Source vpcs",
        "node_type": "vpcs",
        "compute_id": "local",
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Source vpcs', ?)")
        .bind(&project_id)
        .bind(&source_id)
        .bind(source.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let data = crate::image_paths::instance_data_directory();
    for kind in ["qemu", "vpcs"] {
        let source_dir = data.join(kind).join(&project_id).join(&source_id);
        tokio::fs::create_dir_all(&source_dir).await.unwrap();
        tokio::fs::write(source_dir.join("disk"), kind).await.unwrap();
    }
    let event_before: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(sequence), 0) FROM project_events WHERE project_id = ?",
    )
    .bind(&project_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    crate::api::controller_routes::fail_duplicate_runtime_copy(
        &project_id, 1,
    );
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes/{source_id}/duplicate"),
        &fixture.admin_token,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "failed duplicate runtime copy: {error}"
    );
    assert!(
        error["message"]
            .as_str()
            .is_some_and(|message| message.contains("forced runtime copy failure")),
        "unexpected duplicate runtime failure: {error}"
    );
    let events: Vec<(String, Value)> = sqlx::query_as::<_, (String, String)>(
        "SELECT action, event_json FROM project_events WHERE project_id = ? AND sequence > ? ORDER BY sequence",
    )
    .bind(&project_id)
    .bind(event_before)
    .fetch_all(fixture.store.pool())
    .await
    .unwrap()
    .into_iter()
    .map(|(action, json)| (action, serde_json::from_str(&json).unwrap()))
    .collect();
    let created = events
        .iter()
        .find(|(action, _)| action == "node.created")
        .expect("failed duplicate published node.created");
    let deleted = events
        .iter()
        .find(|(action, _)| action == "node.deleted")
        .expect("failed duplicate published node.deleted");
    let new_node_id = created.1["node_id"].as_str().unwrap().to_owned();
    assert_eq!(
        deleted.1["node_id"].as_str(),
        Some(new_node_id.as_str()),
        "node.deleted did not match the rolled-back duplicate: {events:?}"
    );
    let node_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(&project_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(node_count, 1, "failed duplicate left a local node row");
    let node_files: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM node_files WHERE project_id=? AND node_id=?")
            .bind(&project_id)
            .bind(&new_node_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap();
    assert_eq!(node_files, 0, "failed duplicate left copied node files");
    for kind in ["qemu", "vpcs", "dynamips"] {
        let target = data.join(kind).join(&project_id).join(&new_node_id);
        assert!(
            !target.exists(),
            "failed duplicate left a partially copied runtime directory: {}",
            target.display()
        );
    }
    assert_eq!(
        tokio::fs::read_to_string(data.join("qemu").join(&project_id).join(&source_id).join("disk"))
            .await
            .unwrap(),
        "qemu",
        "rollback removed the source runtime directory"
    );
    for kind in ["qemu", "vpcs"] {
        let _ = tokio::fs::remove_dir_all(data.join(kind).join(&project_id)).await;
    }
    let _ = &fixture.directory;
}

#[tokio::test]
async fn remote_node_create_local_insert_failure_removes_new_mirror_project_and_reports_cleanup() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Insert failure remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Remote insert failure lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    sqlx::query(&format!(
        "CREATE TRIGGER fail_remote_node_local_insert BEFORE INSERT ON topology_objects
         WHEN NEW.project_id = '{}' AND NEW.kind = 'node'
         BEGIN SELECT RAISE(ABORT, 'forced remote node insert failure'); END",
        project_id
    ))
    .execute(fixture.store.pool())
    .await
    .unwrap();
    stub_state.lock().unwrap().calls.clear();
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote insert fails",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "remote node local insert failure: {error}"
    );
    {
        let stub = stub_state.lock().unwrap();
        assert!(
            !stub.projects.contains(&project_id),
            "local insert failure left the newly created mirror project: {:?}",
            stub.projects
        );
        assert!(
            stub.nodes.is_empty(),
            "local insert failure left the remote mirror node: {:?}",
            stub.nodes.keys().collect::<Vec<_>>()
        );
        assert!(
            stub.calls.iter().any(|(method, path, _)| {
                method == "DELETE" && path.starts_with(&format!("/v3/projects/{project_id}/nodes/"))
            }),
            "local insert failure did not roll back the remote node: {:?}",
            stub.calls
        );
        assert!(
            stub.calls.iter().any(|(method, path, _)| {
                method == "DELETE" && path == &format!("/v3/projects/{project_id}")
            }),
            "local insert failure did not remove the newly created mirror project: {:?}",
            stub.calls
        );
    }

    // A failed project cleanup must be reported in the returned error.
    stub_state.lock().unwrap().calls.clear();
    stub_state.lock().unwrap().fail_project_delete = true;
    let (status, error) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Remote insert fails again",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "remote node local insert failure with cleanup failure: {error}"
    );
    let message = error["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("remote node mirror rollback")
            && message.contains("stub remote project delete failure"),
        "cleanup failure was not reported: {error}"
    );
    {
        let stub = stub_state.lock().unwrap();
        assert!(
            stub.calls.iter().any(|(method, path, _)| {
                method == "DELETE" && path.starts_with(&format!("/v3/projects/{project_id}/nodes/"))
            }),
            "cleanup failure case did not attempt remote node rollback: {:?}",
            stub.calls
        );
        assert!(
            stub.projects.contains(&project_id),
            "cleanup failure case should leave the stub project for reporting"
        );
    }
    stub_state.lock().unwrap().fail_project_delete = false;
    sqlx::query("DROP TRIGGER fail_remote_node_local_insert")
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let nodes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(&project_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(nodes, 0, "local insert failure persisted a controller node");
    let _ = &fixture.directory;
}

#[tokio::test]
async fn lock_project_waits_for_inflight_remote_node_deletion_without_conflict() {
    use std::sync::{Arc, Mutex};

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let stub_state = Arc::new(Mutex::new(RemoteStubState::default()));
    let port = start_remote_stub(stub_state.clone()).await;
    let (status, compute) = request_as(
        app,
        Method::POST,
        "/v3/computes".into(),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Deletion lock race remote",
            "protocol": "http",
            "host": "127.0.0.1",
            "port": port,
            "user": "",
            "password": ""
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create compute: {compute}");
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Deletion lock race lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let (status, node) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/nodes"),
        &fixture.admin_token,
        Some(serde_json::json!({
            "compute_id": "remote1",
            "name": "Deleting remote cloud",
            "node_type": "cloud",
            "ports_mapping": [{"type":"ethernet","interface":"ens19"}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create remote node: {node}");
    let node_id = node["node_id"].as_str().unwrap().to_owned();

    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    crate::api::topology::install_deletion_pause(&project_id, started_tx, release.clone());
    let delete_app = app.clone();
    let delete_project = project_id.clone();
    let delete_node = node_id.clone();
    let delete_token = fixture.admin_token.clone();
    let delete = tokio::spawn(async move {
        request_as(
            &delete_app,
            Method::DELETE,
            format!("/v3/projects/{delete_project}/nodes/{delete_node}"),
            &delete_token,
            None,
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), started_rx)
        .await
        .expect("deletion pause was reached")
        .expect("deletion pause was installed");
    let lock_app = app.clone();
    let lock_project = project_id.clone();
    let lock_token = fixture.admin_token.clone();
    let mut lock = tokio::spawn(async move {
        request_as(
            &lock_app,
            Method::POST,
            format!("/v3/projects/{lock_project}/lock"),
            &lock_token,
            None,
        )
        .await
    });
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(250), &mut lock)
            .await
            .is_err(),
        "lock_project should wait for the in-flight node deletion holding the node lock"
    );
    release.notify_one();
    let (delete_status, delete_body) =
        tokio::time::timeout(std::time::Duration::from_secs(5), delete)
            .await
            .expect("node deletion finished")
            .expect("delete task did not panic");
    assert_eq!(
        delete_status,
        StatusCode::NO_CONTENT,
        "in-flight deletion must complete consistently instead of returning a conflict after cleanup: {delete_body}"
    );
    let (lock_status, lock_body) = tokio::time::timeout(std::time::Duration::from_secs(5), lock)
        .await
        .expect("lock_project finished")
        .expect("lock task did not panic");
    assert_eq!(lock_status, StatusCode::NO_CONTENT, "lock_project: {lock_body}");
    {
        let stub = stub_state.lock().unwrap();
        assert!(
            !stub
                .nodes
                .contains_key(&(project_id.clone(), node_id.clone())),
            "deleted remote mirror node remained on the compute: {:?}",
            stub.nodes.keys().collect::<Vec<_>>()
        );
    }
    let local_nodes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(&project_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(local_nodes, 0, "deleted controller node row remained");
    let project_json: String =
        sqlx::query_scalar("SELECT project_json FROM projects WHERE project_id=?")
            .bind(&project_id)
            .fetch_one(fixture.store.pool())
            .await
            .unwrap();
    let project: Value = serde_json::from_str(&project_json).unwrap();
    assert_eq!(project["locked"], true, "project lock update was lost: {project}");
    let _ = &fixture.directory;
}

#[tokio::test]
async fn node_deletion_delays_runtime_cleanup_until_after_snapshot_restore_checks() {
    use std::sync::Arc;

    let fixture = operator_auth_fixture().await;
    let app = &fixture.app;
    let (status, project) = request_as(
        app,
        Method::POST,
        "/v3/projects".into(),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "Deletion restore race lab"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create project: {project}");
    let project_id = project["project_id"].as_str().unwrap().to_owned();
    let node_id = uuid::Uuid::new_v4().to_string();
    let node = serde_json::json!({
        "node_id": node_id,
        "project_id": project_id,
        "name": "Current vpcs",
        "node_type": "vpcs",
        "compute_id": "local",
        "status": "stopped",
        "x": 0,
        "y": 0,
        "z": 1,
        "locked": false,
        "properties": {}
    });
    sqlx::query("INSERT INTO topology_objects(project_id,kind,object_id,name,object_json) VALUES(?, 'node', ?, 'Current vpcs', ?)")
        .bind(&project_id)
        .bind(&node_id)
        .bind(node.to_string())
        .execute(fixture.store.pool())
        .await
        .unwrap();
    let data = crate::image_paths::instance_data_directory();
    let runtime_dir = data.join("vpcs").join(&project_id).join(&node_id);
    tokio::fs::create_dir_all(&runtime_dir).await.unwrap();
    tokio::fs::write(runtime_dir.join("startup.vpc"), "saved runtime").await.unwrap();
    let (status, snapshot) = request_as(
        app,
        Method::POST,
        format!("/v3/projects/{project_id}/snapshots"),
        &fixture.admin_token,
        Some(serde_json::json!({"name": "With vpcs runtime"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create snapshot: {snapshot}");
    let snapshot_id = snapshot["snapshot_id"].as_str().unwrap().to_owned();
    tokio::fs::write(runtime_dir.join("startup.vpc"), "changed runtime")
        .await
        .unwrap();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let release = Arc::new(tokio::sync::Notify::new());
    crate::api::topology::install_deletion_pause(&project_id, started_tx, release.clone());
    let delete_app = app.clone();
    let delete_project = project_id.clone();
    let delete_node = node_id.clone();
    let delete_token = fixture.admin_token.clone();
    let delete = tokio::spawn(async move {
        request_as(
            &delete_app,
            Method::DELETE,
            format!("/v3/projects/{delete_project}/nodes/{delete_node}"),
            &delete_token,
            None,
        )
        .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), started_rx)
        .await
        .expect("deletion pause was reached")
        .expect("deletion pause was installed");
    assert_eq!(
        tokio::fs::read_to_string(runtime_dir.join("startup.vpc"))
            .await
            .unwrap(),
        "changed runtime",
        "node runtime was destroyed before the final lock and row checks"
    );
    let (restore_status, restore_body) = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request_as(
            app,
            Method::POST,
            format!("/v3/projects/{project_id}/snapshots/{snapshot_id}/restore"),
            &fixture.admin_token,
            None,
        ),
    )
    .await
    .expect("snapshot restore waited for the paused deletion");
    assert_eq!(
        restore_status,
        StatusCode::OK,
        "snapshot restore during deletion window: {restore_body}"
    );
    assert_eq!(
        tokio::fs::read_to_string(runtime_dir.join("startup.vpc"))
            .await
            .unwrap(),
        "saved runtime",
        "snapshot restore did not recreate the node runtime"
    );
    release.notify_one();
    let (delete_status, delete_body) =
        tokio::time::timeout(std::time::Duration::from_secs(5), delete)
            .await
            .expect("node deletion finished")
            .expect("delete task did not panic");
    assert_eq!(
        delete_status,
        StatusCode::NO_CONTENT,
        "node deletion after snapshot restore: {delete_body}"
    );
    let local_nodes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM topology_objects WHERE project_id=? AND kind='node'",
    )
    .bind(&project_id)
    .fetch_one(fixture.store.pool())
    .await
    .unwrap();
    assert_eq!(local_nodes, 0, "deleted node row remained");
    assert!(
        !runtime_dir.exists(),
        "snapshot-restored runtime directory remained orphaned after node deletion: {}",
        runtime_dir.display()
    );
    let _ = tokio::fs::remove_dir_all(data.join("vpcs").join(&project_id)).await;
    let _ = tokio::fs::remove_dir_all(data.join("snapshots").join(&project_id)).await;
    let _ = &fixture.directory;
}
