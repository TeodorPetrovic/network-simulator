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
async fn docker_templates_reject_blank_images_on_create_and_edit() {
    let (app, _directory) = test_router().await;
    create_custom_from_runtime(&app, "docker", "Alpine custom").await;
    for image in [None, Some(""), Some("   "), Some("\t\n"), Some("-malicious")] {
        let mut body = serde_json::json!({
            "name": "Invalid Docker",
            "template_type": "docker",
            "adapters": 1
        });
        if let Some(image) = image {
            body["image"] = serde_json::json!(image);
        }
        let (status, error) = request(&app, Method::POST, "/v3/templates".into(), Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
        assert!(
            error["message"].as_str().unwrap().contains("Docker image"),
            "{error}"
        );
    }

    let (status, template) = request(
        &app,
        Method::POST,
        "/v3/templates".into(),
        Some(serde_json::json!({
            "name": "Valid Docker",
            "template_type": "docker",
            "image": "alpine:latest",
            "adapters": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{template}");
    let template_id = template["template_id"].as_str().unwrap();

    for image in ["", "   "] {
        let (status, error) = request(
            &app,
            Method::PUT,
            format!("/v3/templates/{template_id}"),
            Some(serde_json::json!({ "image": image })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
        assert!(
            error["message"].as_str().unwrap().contains("Docker image"),
            "{error}"
        );
    }
    let (status, stored) = request(
        &app,
        Method::GET,
        format!("/v3/templates/{template_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored["image"], "alpine:latest");

    let (status, updated) = request(
        &app,
        Method::PUT,
        format!("/v3/templates/{template_id}"),
        Some(serde_json::json!({ "name": "Renamed Docker", "image": "alpine:latest" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "Renamed Docker");
    assert_eq!(updated["image"], "alpine:latest");

    let (_, runtime_templates) = request(&app, Method::GET, "/v3/templates".into(), None).await;
    let runtime_template_id = runtime_templates
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            item["template_type"] == "docker"
                && item["template_id"].as_str() != Some(template_id)
        })
        .unwrap_or_else(|| panic!("local Docker template is listed: {runtime_templates}"))["template_id"]
        .as_str()
        .unwrap()
        .to_owned();
    for image in ["", "   "] {
        let (status, error) = request(
            &app,
            Method::PUT,
            format!("/v3/templates/{runtime_template_id}"),
            Some(serde_json::json!({ "image": image })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
        assert!(
            error["message"].as_str().unwrap().contains("Docker image"),
            "{error}"
        );
    }

    let (_, project) = request(
        &app,
        Method::POST,
        "/v3/projects".into(),
        Some(serde_json::json!({ "name": "Docker template lab" })),
    )
    .await;
    let project_id = project["project_id"].as_str().unwrap();
    let (status, node) = request(
        &app,
        Method::POST,
        format!("/v3/projects/{project_id}/templates/{template_id}"),
        Some(serde_json::json!({ "name": "Docker node" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{node}");
    assert_eq!(node["image"], "alpine:latest");
}
