use std::io::{Cursor, Write};

use super::{
    ImportedProjectImage, archive_project_file_path, image_dimensions,
    install_imported_project_images_into, is_qemu_image_upload, normalize_imported_project,
    package_project_images, project_api_to_gns3, read_project_archive,
    remap_imported_project_images, strip_node_runtime_fields, unique_project_image_name,
    validate_imported_qemu_image_references, write_image_upload, write_project_archive,
};
use axum::{body::Body, http::StatusCode};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn compressed_project_archive(method: CompressionMethod) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(
            "project.gns3",
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
    writer
        .write_all(br#"{"name":"Compressed","nodes":[],"links":[],"drawings":[]}"#)
        .unwrap();
    writer.finish().unwrap().into_inner()
}

#[test]
fn stored_project_archive_round_trips() {
    let value = br#"{"name":"Lab","nodes":[],"links":[],"drawings":[]}"#;
    let archive = write_project_archive(value.to_vec(), Vec::new())
        .ok()
        .unwrap();
    assert_eq!(
        read_project_archive(&archive).ok().unwrap().project["name"],
        "Lab"
    );
}

#[test]
fn deflate_and_upstream_zstandard_archives_are_supported() {
    for method in [CompressionMethod::Deflated, CompressionMethod::Zstd] {
        let imported = read_project_archive(&compressed_project_archive(method))
            .ok()
            .unwrap();
        assert_eq!(imported.project["name"], "Compressed");
    }
}

#[test]
fn project_files_round_trip_and_reject_unsafe_archive_paths() {
    let archive = write_project_archive(
        br#"{"name":"Files","nodes":[],"links":[],"drawings":[]}"#.to_vec(),
        vec![("project-files/readme.md".into(), b"hello".to_vec())],
    )
    .ok()
    .unwrap();
    let imported = read_project_archive(&archive).ok().unwrap();
    assert_eq!(
        imported.project_files,
        vec![("readme.md".to_owned(), b"hello".to_vec())]
    );
    assert!(archive_project_file_path("project-files/../../outside").is_err());
    assert!(archive_project_file_path("project-files/../outside").is_err());
}

#[test]
fn gns3_topology_and_properties_round_trip() {
    let document = project_api_to_gns3(
        json!({"project_id":"old-project","name":"Router lab","status":"opened"}),
        vec![json!({
            "node_id":"node-1",
            "project_id":"old-project",
            "node_type":"qemu",
            "name":"Router",
            "status":"started",
            "x":12,
            "y":-4,
            "hda_disk_image":"router.qcow2",
            "properties":{"adapter_type":"virtio-net-pci"},
            "runtime_overlay":"/old/overlay.qcow2"
        })],
        vec![json!({"link_id":"link-1","project_id":"old-project","nodes":[]})],
        vec![json!({"drawing_id":"drawing-1","project_id":"old-project"})],
    );
    assert!(document.get("project_id").is_none());
    assert_eq!(document["topology"]["nodes"][0]["status"], "stopped");
    assert_eq!(
        document["topology"]["nodes"][0]["properties"]["hda_disk_image"],
        "router.qcow2"
    );
    assert_eq!(
        document["topology"]["nodes"][0]["properties"]["adapter_type"],
        "virtio-net-pci"
    );
    assert!(document["topology"]["nodes"][0]["properties"]["runtime_overlay"].is_null());
    assert!(document["topology"]["links"][0].get("project_id").is_none());

    let normalized = normalize_imported_project(document);
    assert_eq!(normalized["nodes"][0]["hda_disk_image"], "router.qcow2");
    assert_eq!(normalized["nodes"][0]["adapter_type"], "virtio-net-pci");
    assert_eq!(normalized["nodes"][0]["properties"], json!({}));
    assert!(normalized.get("topology").is_none());
}

#[test]
fn archive_import_migrates_legacy_nested_custom_adapters_for_docker_and_qemu() {
    let nested = json!([{
        "adapter_number": 1,
        "port_name": "eth1",
        "adapter_type": "e1000",
        "mac_address": "00:00:00:00:00:01"
    }]);
    let top = json!([{
        "adapter_number": 2,
        "port_name": "eth2",
        "adapter_type": "virtio-net-pci",
        "mac_address": "00:00:00:00:00:02"
    }]);
    let topology = json!({
        "name": "Legacy adapters",
        "topology": {
            "nodes": [
                {"node_id": "docker-empty", "node_type": "docker", "name": "D1",
                 "custom_adapters": [], "properties": {"image": "alpine", "custom_adapters": nested}},
                {"node_id": "qemu-empty", "node_type": "qemu", "name": "Q1",
                 "custom_adapters": [], "properties": {"hda_disk_image": "disk.qcow2", "custom_adapters": nested}},
                {"node_id": "docker-null", "node_type": "docker", "name": "D2",
                 "custom_adapters": null, "properties": {"image": "alpine", "custom_adapters": nested}},
                {"node_id": "qemu-missing", "node_type": "qemu", "name": "Q2",
                 "properties": {"hda_disk_image": "disk.qcow2", "custom_adapters": nested}},
                {"node_id": "docker-top-wins", "node_type": "docker", "name": "D3",
                 "custom_adapters": top, "properties": {"image": "alpine", "custom_adapters": nested}},
                {"node_id": "qemu-empty-nested", "node_type": "qemu", "name": "Q3",
                 "custom_adapters": [], "properties": {"hda_disk_image": "disk.qcow2", "custom_adapters": []}}
            ],
            "links": [],
            "drawings": []
        }
    });
    let archive =
        write_project_archive(serde_json::to_vec(&topology).unwrap(), Vec::new()).unwrap();
    let imported = read_project_archive(&archive).unwrap();
    let nodes = imported.project["nodes"].as_array().unwrap();
    let find = |id: &str| {
        nodes
            .iter()
            .find(|node| node["node_id"] == id)
            .unwrap()
    };
    for id in ["docker-empty", "qemu-empty", "docker-null", "qemu-missing"] {
        assert_eq!(find(id)["custom_adapters"], nested, "{id}");
        assert!(find(id)["properties"].get("custom_adapters").is_none(), "{id}");
        let normalised = super::gns3_export::import_node(find(id), &HashMap::new());
        assert_eq!(normalised["custom_adapters"], nested, "{id}");
        assert!(
            normalised["properties"].get("custom_adapters").is_none(),
            "{id}"
        );
    }
    assert_eq!(find("docker-top-wins")["custom_adapters"], top);
    assert_eq!(find("qemu-empty-nested")["custom_adapters"], json!([]));
    for node in nodes {
        assert!(
            node["properties"].get("custom_adapters").is_none(),
            "{}",
            node["node_id"]
        );
    }
}

#[test]
fn archive_import_normalizes_null_custom_adapters_without_legacy_nested_array() {
    let topology = json!({
        "name": "Null adapters",
        "topology": {
            "nodes": [
                {"node_id": "docker-null-absent", "node_type": "docker", "name": "D1",
                 "custom_adapters": null, "properties": {"image": "alpine"}},
                {"node_id": "qemu-null-absent", "node_type": "qemu", "name": "Q1",
                 "custom_adapters": null, "properties": {"hda_disk_image": "disk.qcow2"}},
                {"node_id": "docker-null-empty", "node_type": "docker", "name": "D2",
                 "custom_adapters": null,
                 "properties": {"image": "alpine", "custom_adapters": []}},
                {"node_id": "qemu-null-empty", "node_type": "qemu", "name": "Q2",
                 "custom_adapters": null,
                 "properties": {"hda_disk_image": "disk.qcow2", "custom_adapters": []}},
                {"node_id": "docker-empty-top", "node_type": "docker", "name": "D3",
                 "custom_adapters": [], "properties": {"image": "alpine"}},
                {"node_id": "qemu-empty-top", "node_type": "qemu", "name": "Q3",
                 "custom_adapters": [], "properties": {"hda_disk_image": "disk.qcow2"}}
            ],
            "links": [],
            "drawings": []
        }
    });
    let archive =
        write_project_archive(serde_json::to_vec(&topology).unwrap(), Vec::new()).unwrap();
    let imported = read_project_archive(&archive).unwrap();
    let nodes = imported.project["nodes"].as_array().unwrap();
    let find = |id: &str| {
        nodes
            .iter()
            .find(|node| node["node_id"] == id)
            .unwrap()
    };
    for id in [
        "docker-null-absent",
        "qemu-null-absent",
        "docker-null-empty",
        "qemu-null-empty",
    ] {
        assert!(
            find(id).get("custom_adapters").is_none(),
            "null top-level adapters remained for {id}: {}",
            find(id)
        );
        assert!(find(id)["properties"].get("custom_adapters").is_none(), "{id}");
        let normalised = super::gns3_export::import_node(find(id), &HashMap::new());
        assert!(
            normalised.get("custom_adapters").is_none(),
            "null top-level adapters remained after import_node for {id}: {normalised}"
        );
        assert!(
            normalised["properties"].get("custom_adapters").is_none(),
            "{id}"
        );
    }
    for id in ["docker-empty-top", "qemu-empty-top"] {
        assert_eq!(find(id)["custom_adapters"], json!([]), "{id}");
        assert_eq!(
            super::gns3_export::import_node(find(id), &HashMap::new())["custom_adapters"],
            json!([]),
            "{id}"
        );
    }
}

#[test]
fn project_archive_reads_upstream_image_directories() {
    let archive = write_project_archive(
        br#"{"name":"Image lab","topology":{"nodes":[],"links":[],"drawings":[]}}"#.to_vec(),
        vec![("images/QEMU/router.qcow2".into(), b"qemu bytes".to_vec())],
    )
    .unwrap();
    let imported = read_project_archive(&archive).unwrap();
    assert_eq!(imported.project["name"], "Image lab");
    assert_eq!(imported.images.len(), 1);
    assert_eq!(imported.images[0].image_type, "qemu");
    assert_eq!(imported.images[0].file_name, "router.qcow2");
    assert_eq!(imported.images[0].contents, b"qemu bytes");
}

#[test]
fn image_exports_choose_unique_archive_names_for_colliding_basenames() {
    let mut names = HashSet::<(String, String)>::new();
    assert_eq!(
        unique_project_image_name("router.qcow2", "qemu", &mut names),
        "router.qcow2"
    );
    assert_eq!(
        unique_project_image_name("router.qcow2", "qemu", &mut names),
        "router-2.qcow2"
    );
    assert_eq!(
        unique_project_image_name("router.qcow2", "dynamips", &mut names),
        "router.qcow2"
    );
}

#[test]
fn malformed_zip_headers_return_errors_without_panicking() {
    let mut oversized_name_length = vec![0_u8; 30];
    oversized_name_length[..4].copy_from_slice(b"PK\x03\x04");
    oversized_name_length[26..28].copy_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(
        read_project_archive(&oversized_name_length)
            .err()
            .unwrap()
            .status,
        StatusCode::BAD_REQUEST
    );

    let valid_archive = compressed_project_archive(CompressionMethod::Stored);
    let central_header = valid_archive
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    for field_offset in [26, 28] {
        let mut malformed = valid_archive.clone();
        malformed[field_offset..field_offset + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(
            read_project_archive(&malformed).err().unwrap().status,
            StatusCode::BAD_REQUEST,
            "malformed local-header length at {field_offset}"
        );
    }
    for field_offset in [28, 30, 32] {
        let mut malformed = valid_archive.clone();
        let field = central_header + field_offset;
        malformed[field..field + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(
            read_project_archive(&malformed).err().unwrap().status,
            StatusCode::BAD_REQUEST,
            "malformed central-header length at {field_offset}"
        );
    }

    let mut truncated_central_header = compressed_project_archive(CompressionMethod::Stored);
    truncated_central_header.truncate(truncated_central_header.len() - 10);
    assert_eq!(
        read_project_archive(&truncated_central_header)
            .err()
            .unwrap()
            .status,
        StatusCode::BAD_REQUEST
    );

    let mut truncated_local_header = vec![0_u8; 29];
    truncated_local_header[..4].copy_from_slice(b"PK\x03\x04");
    assert_eq!(
        read_project_archive(&truncated_local_header)
            .err()
            .unwrap()
            .status,
        StatusCode::BAD_REQUEST
    );
}

#[test]
fn imported_runtime_fields_are_removed_from_node_objects() {
    let mut node = json!({
        "node_id":"source",
        "container_id":"abc",
        "runtime_overlay":"/source/overlay.qcow2",
        "runtime_qmp_socket":"/source/qmp.sock",
        "runtime_serial_socket":"/source/serial.sock",
        "runtime_pid_file":"/source/vm.pid",
        "runtime_log_file":"/source/vm.log",
        "runtime_working_dir":"/source",
        "runtime_hypervisor_port":7200,
        "runtime_hdb_overlay":"/source/disk.qcow2",
        "runtime_ghost_file":"/source/ghost.iso",
        "image_digest":"sha256:source",
        "dynamips_id":1,
        "qmp_path":"/source/qmp",
        "serial_path":"/source/serial",
        "overlay_path":"/source/overlay",
        "log_path":"/source/log",
        "working_directory":"/source",
        "qemu_pid":123,
        "pid_file":"/source/legacy.pid",
        "console":1234,
        "name":"Router"
    });
    strip_node_runtime_fields(&mut node);
    assert_eq!(node["name"], "Router");
    for key in [
        "container_id",
        "image_digest",
        "dynamips_id",
        "runtime_overlay",
        "runtime_qmp_socket",
        "runtime_serial_socket",
        "runtime_pid_file",
        "runtime_log_file",
        "runtime_working_dir",
        "runtime_hypervisor_port",
        "runtime_hdb_overlay",
        "runtime_ghost_file",
        "qmp_path",
        "serial_path",
        "overlay_path",
        "log_path",
        "working_directory",
        "qemu_pid",
        "pid_file",
        "console",
    ] {
        assert!(node.get(key).is_none(), "{key} was retained");
    }
}

#[tokio::test]
async fn image_upload_stream_is_bounded_and_cleans_temporary_files() {
    let directory = tempfile::tempdir().unwrap();
    let temporary_path = directory.path().join(".test.upload");
    let error = write_image_upload(Body::from(vec![1, 2, 3, 4]), &temporary_path, 3)
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(!temporary_path.exists());

    let failed_body = Body::from_stream(futures_util::stream::iter([
        Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"partial")),
        Err(std::io::Error::other("client disconnected")),
    ]));
    let error = write_image_upload(failed_body, &temporary_path, 64)
        .await
        .unwrap_err();
    assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!temporary_path.exists());
    assert!(is_qemu_image_upload("router.vmdk"));
    assert!(is_qemu_image_upload("disk.vdi"));
    assert!(is_qemu_image_upload("disk.QCOW2"));
    assert!(!is_qemu_image_upload("c7200.bin"));
}
#[test]
fn qemu_image_archive_packages_and_remaps_all_preserved_fields() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_root = directory.path().join("qemu");
    let dynamips_root = directory.path().join("dynamips");
    std::fs::create_dir_all(qemu_root.join("a")).unwrap();
    std::fs::create_dir_all(qemu_root.join("b")).unwrap();
    std::fs::create_dir_all(&dynamips_root).unwrap();
    std::fs::write(qemu_root.join("a/disk.qcow2"), b"a").unwrap();
    std::fs::write(qemu_root.join("b/disk.qcow2"), b"b").unwrap();
    for file in ["cdrom.iso", "cdrom2.iso", "bios.bin", "kernel.bin", "initrd.bin"] {
        std::fs::write(qemu_root.join(file), file.as_bytes()).unwrap();
    }
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "a/disk.qcow2",
        "hda_disk_image_backing_file": "b/disk.qcow2",
        "hdb_disk_image_backing_file": "b/disk.qcow2",
        "hdc_disk_image_backing_file": "b/disk.qcow2",
        "hdd_disk_image_backing_file": "b/disk.qcow2",
        "cdrom_image": "cdrom.iso",
        "cdrom_image2": "cdrom2.iso",
        "bios_image": "bios.bin",
        "kernel_image": "kernel.bin",
        "initrd": "initrd.bin"
    }}], "links": [], "drawings": []}});

    let files = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap();
    let names: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "images/QEMU/disk.qcow2",
        "images/QEMU/disk-2.qcow2",
        "images/QEMU/cdrom.iso",
        "images/QEMU/cdrom2.iso",
        "images/QEMU/bios.bin",
        "images/QEMU/kernel.bin",
        "images/QEMU/initrd.bin",
    ] {
        assert!(names.contains(expected), "missing {expected}: {names:?}");
    }
    let contents: HashMap<&str, &[u8]> =
        files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    assert_eq!(contents["images/QEMU/disk.qcow2"], b"a");
    assert_eq!(contents["images/QEMU/disk-2.qcow2"], b"b");

    let properties = &project["topology"]["nodes"][0]["properties"];
    assert_eq!(properties["hda_disk_image"], "disk.qcow2");
    for field in [
        "hda_disk_image_backing_file",
        "hdb_disk_image_backing_file",
        "hdc_disk_image_backing_file",
        "hdd_disk_image_backing_file",
    ] {
        assert_eq!(properties[field], "disk-2.qcow2", "{field} was not remapped");
    }
    assert_eq!(properties["cdrom_image"], "cdrom.iso");
    assert_eq!(properties["cdrom_image2"], "cdrom2.iso");
    assert_eq!(properties["bios_image"], "bios.bin");
    assert_eq!(properties["kernel_image"], "kernel.bin");
    assert_eq!(properties["initrd"], "initrd.bin");
}

#[test]
fn imported_gns3_qemu_images_remap_all_preserved_fields() {
    let mut project = json!({"nodes": [{"node_type": "qemu",
        "hda_disk_image": "disk.qcow2",
        "hda_disk_image_backing_file": "base.qcow2",
        "hdb_disk_image": "disk.qcow2",
        "hdb_disk_image_backing_file": "base.qcow2",
        "hdc_disk_image": "disk.qcow2",
        "hdc_disk_image_backing_file": "base.qcow2",
        "hdd_disk_image": "disk.qcow2",
        "hdd_disk_image_backing_file": "base.qcow2",
        "cdrom_image": "drivers.iso",
        "cdrom2_image": "second.iso",
        "cdrom_image2": "second.iso",
        "bios_image": "bios.bin",
        "kernel_image": "kernel.bin",
        "initrd": "initrd.bin"
    }]});
    let image_map = HashMap::from([
        (("qemu".to_owned(), "disk.qcow2".to_owned()), "disk-import-1234.qcow2".to_owned()),
        (("qemu".to_owned(), "base.qcow2".to_owned()), "base-import-1234.qcow2".to_owned()),
        (("qemu".to_owned(), "drivers.iso".to_owned()), "drivers-import-1234.iso".to_owned()),
        (("qemu".to_owned(), "second.iso".to_owned()), "second-import-1234.iso".to_owned()),
        (("qemu".to_owned(), "bios.bin".to_owned()), "bios-import-1234.bin".to_owned()),
        (("qemu".to_owned(), "kernel.bin".to_owned()), "kernel-import-1234.bin".to_owned()),
        (("qemu".to_owned(), "initrd.bin".to_owned()), "initrd-import-1234.bin".to_owned()),
    ]);
    remap_imported_project_images(&mut project, &image_map);
    let node = &project["nodes"][0];
    for field in [
        "hda_disk_image",
        "hdb_disk_image",
        "hdc_disk_image",
        "hdd_disk_image",
    ] {
        assert_eq!(node[field], "disk-import-1234.qcow2", "{field} was not remapped");
    }
    for field in [
        "hda_disk_image_backing_file",
        "hdb_disk_image_backing_file",
        "hdc_disk_image_backing_file",
        "hdd_disk_image_backing_file",
    ] {
        assert_eq!(node[field], "base-import-1234.qcow2", "{field} was not remapped");
    }
    assert_eq!(node["cdrom_image"], "drivers-import-1234.iso");
    assert_eq!(node["cdrom2_image"], "second-import-1234.iso");
    assert_eq!(node["cdrom_image2"], "second-import-1234.iso");
    assert_eq!(node["bios_image"], "bios-import-1234.bin");
    assert_eq!(node["kernel_image"], "kernel-import-1234.bin");
    assert_eq!(node["initrd"], "initrd-import-1234.bin");
}

#[test]
fn png_dimensions_are_read_from_ihdr() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&640u32.to_be_bytes());
    png.extend_from_slice(&480u32.to_be_bytes());
    assert_eq!(image_dimensions(&png), Some((640, 480)));
}

fn qcow2_with_backing(backing: &str) -> Vec<u8> {
    const HEADER_LEN: usize = 104;
    let mut bytes = vec![0u8; HEADER_LEN + backing.len()];
    bytes[..4].copy_from_slice(b"QFI\xfb");
    bytes[4..8].copy_from_slice(&3u32.to_be_bytes());
    bytes[8..16].copy_from_slice(&(HEADER_LEN as u64).to_be_bytes());
    bytes[16..20].copy_from_slice(&(backing.len() as u32).to_be_bytes());
    bytes[100..104].copy_from_slice(&(HEADER_LEN as u32).to_be_bytes());
    bytes[HEADER_LEN..].copy_from_slice(backing.as_bytes());
    bytes
}

#[test]
fn qcow2_backing_file_import_accepts_same_archive_basename_and_rejects_external_paths() {
    let archive = write_project_archive(
        br#"{"name":"Backed","topology":{"nodes":[],"links":[],"drawings":[]}}"#.to_vec(),
        vec![
            (
                "images/QEMU/overlay.qcow2".into(),
                qcow2_with_backing("base.qcow2"),
            ),
            ("images/QEMU/base.qcow2".into(), b"base image".to_vec()),
        ],
    )
    .unwrap();
    let imported = read_project_archive(&archive).unwrap();
    assert_eq!(imported.images.len(), 2);
    validate_imported_qemu_image_references(&imported.images).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let qemu_directory = directory.path().join("qemu");
    let dynamips_directory = directory.path().join("dynamips");
    let image_map =
        install_imported_project_images_into(&imported.images, &qemu_directory, &dynamips_directory)
            .unwrap();
    assert_eq!(
        image_map.get(&("qemu".to_owned(), "overlay.qcow2".to_owned())),
        Some(&"overlay.qcow2".to_owned())
    );
    assert_eq!(
        image_map.get(&("qemu".to_owned(), "base.qcow2".to_owned())),
        Some(&"base.qcow2".to_owned())
    );
    assert_eq!(
        std::fs::read(qemu_directory.join("overlay.qcow2")).unwrap(),
        qcow2_with_backing("base.qcow2")
    );
    assert_eq!(
        std::fs::read(qemu_directory.join("base.qcow2")).unwrap(),
        b"base image"
    );

    for unsafe_name in [
        "/etc/base.qcow2",
        "http://example.com/base.qcow2",
        "file:base.qcow2",
        "../base.qcow2",
        "..",
        "sub/base.qcow2",
        "C:\\base.qcow2",
    ] {
        let images = vec![
            ImportedProjectImage {
                image_type: "qemu".into(),
                file_name: "overlay.qcow2".into(),
                contents: qcow2_with_backing(unsafe_name),
            },
            ImportedProjectImage {
                image_type: "qemu".into(),
                file_name: "base.qcow2".into(),
                contents: b"base image".to_vec(),
            },
        ];
        let error = validate_imported_qemu_image_references(&images).unwrap_err();
        assert_eq!(
            error.status,
            StatusCode::BAD_REQUEST,
            "backing path {unsafe_name:?} was accepted"
        );
    }

    let missing = vec![ImportedProjectImage {
        image_type: "qemu".into(),
        file_name: "overlay.qcow2".into(),
        contents: qcow2_with_backing("missing.qcow2"),
    }];
    assert_eq!(
        validate_imported_qemu_image_references(&missing)
            .unwrap_err()
            .status,
        StatusCode::BAD_REQUEST
    );

    let mut external = qcow2_with_backing("base.qcow2");
    external[79] |= 4;
    let images = vec![
        ImportedProjectImage {
            image_type: "qemu".into(),
            file_name: "overlay.qcow2".into(),
            contents: external,
        },
        ImportedProjectImage {
            image_type: "qemu".into(),
            file_name: "base.qcow2".into(),
            contents: b"base image".to_vec(),
        },
    ];
    assert_eq!(
        validate_imported_qemu_image_references(&images)
            .unwrap_err()
            .status,
        StatusCode::BAD_REQUEST
    );
}

#[test]
fn qcow2_backing_import_rejects_conflict_with_existing_base() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_directory = directory.path().join("qemu");
    let dynamips_directory = directory.path().join("dynamips");
    std::fs::create_dir_all(&qemu_directory).unwrap();
    std::fs::write(qemu_directory.join("base.qcow2"), b"different existing base").unwrap();
    let images = vec![
        ImportedProjectImage {
            image_type: "qemu".into(),
            file_name: "overlay.qcow2".into(),
            contents: qcow2_with_backing("base.qcow2"),
        },
        ImportedProjectImage {
            image_type: "qemu".into(),
            file_name: "base.qcow2".into(),
            contents: b"archive base".to_vec(),
        },
    ];
    let error = install_imported_project_images_into(
        &images,
        &qemu_directory,
        &dynamips_directory,
    )
    .unwrap_err();
    assert_eq!(error.status, StatusCode::CONFLICT);
    assert!(error.message.contains("backing file 'base.qcow2'"), "{}", error.message);
    assert!(error.message.contains("base-import-"), "{}", error.message);
    // Reject before writing any image or touching the pre-existing base.
    assert_eq!(
        std::fs::read(qemu_directory.join("base.qcow2")).unwrap(),
        b"different existing base"
    );
    assert!(!qemu_directory.join("overlay.qcow2").exists());
    let installed: Vec<String> = std::fs::read_dir(&qemu_directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(installed, vec!["base.qcow2".to_owned()]);
}

#[test]
fn qcow2_backing_import_accepts_existing_identical_base() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_directory = directory.path().join("qemu");
    let dynamips_directory = directory.path().join("dynamips");
    std::fs::create_dir_all(&qemu_directory).unwrap();
    std::fs::write(qemu_directory.join("base.qcow2"), b"archive base").unwrap();
    let images = vec![
        ImportedProjectImage {
            image_type: "qemu".into(),
            file_name: "overlay.qcow2".into(),
            contents: qcow2_with_backing("base.qcow2"),
        },
        ImportedProjectImage {
            image_type: "qemu".into(),
            file_name: "base.qcow2".into(),
            contents: b"archive base".to_vec(),
        },
    ];
    let image_map = install_imported_project_images_into(
        &images,
        &qemu_directory,
        &dynamips_directory,
    )
    .unwrap();
    assert_eq!(
        image_map.get(&("qemu".to_owned(), "base.qcow2".to_owned())),
        Some(&"base.qcow2".to_owned())
    );
    assert_eq!(
        image_map.get(&("qemu".to_owned(), "overlay.qcow2".to_owned())),
        Some(&"overlay.qcow2".to_owned())
    );
    assert_eq!(
        std::fs::read(qemu_directory.join("overlay.qcow2")).unwrap(),
        qcow2_with_backing("base.qcow2")
    );
}

#[test]
fn qcow2_backing_export_rejects_renamed_base_collision() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_root = directory.path().join("qemu");
    let dynamips_root = directory.path().join("dynamips");
    std::fs::create_dir_all(qemu_root.join("a")).unwrap();
    std::fs::create_dir_all(qemu_root.join("b")).unwrap();
    std::fs::create_dir_all(&dynamips_root).unwrap();
    std::fs::write(
        qemu_root.join("a/overlay.qcow2"),
        qcow2_with_backing("base.qcow2"),
    )
    .unwrap();
    std::fs::write(qemu_root.join("a/base.qcow2"), b"base A").unwrap();
    std::fs::write(qemu_root.join("b/base.qcow2"), b"base B").unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "b/base.qcow2",
        "hdb_disk_image": "a/overlay.qcow2",
        "hdb_disk_image_backing_file": "a/base.qcow2"
    }}], "links": [], "drawings": []}});
    let error = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap_err();
    assert_eq!(error.status, StatusCode::CONFLICT);
    assert!(error.message.contains("backing file 'base.qcow2'"), "{}", error.message);
    assert!(error.message.contains("base-2.qcow2"), "{}", error.message);
}

#[test]
fn qcow2_backing_export_allows_unrelated_basename_collision() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_root = directory.path().join("qemu");
    let dynamips_root = directory.path().join("dynamips");
    std::fs::create_dir_all(qemu_root.join("a")).unwrap();
    std::fs::create_dir_all(qemu_root.join("b")).unwrap();
    std::fs::create_dir_all(&dynamips_root).unwrap();
    std::fs::write(
        qemu_root.join("overlay.qcow2"),
        qcow2_with_backing("base.qcow2"),
    )
    .unwrap();
    std::fs::write(qemu_root.join("base.qcow2"), b"base").unwrap();
    std::fs::write(qemu_root.join("a/disk.qcow2"), b"disk A").unwrap();
    std::fs::write(qemu_root.join("b/disk.qcow2"), b"disk B").unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "overlay.qcow2",
        "hda_disk_image_backing_file": "base.qcow2",
        "hdb_disk_image": "a/disk.qcow2",
        "hdc_disk_image": "b/disk.qcow2"
    }}], "links": [], "drawings": []}});
    let files = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap();
    let names: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "images/QEMU/overlay.qcow2",
        "images/QEMU/base.qcow2",
        "images/QEMU/disk.qcow2",
        "images/QEMU/disk-2.qcow2",
    ] {
        assert!(names.contains(expected), "missing {expected}: {names:?}");
    }
    let properties = &project["topology"]["nodes"][0]["properties"];
    assert_eq!(properties["hda_disk_image"], "overlay.qcow2");
    assert_eq!(properties["hda_disk_image_backing_file"], "base.qcow2");
    assert_eq!(properties["hdb_disk_image"], "disk.qcow2");
    assert_eq!(properties["hdc_disk_image"], "disk-2.qcow2");
}

#[test]
fn qcow2_backing_import_rejects_self_reference_and_cycles_before_writing() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_directory = directory.path().join("qemu");
    let dynamips_directory = directory.path().join("dynamips");
    std::fs::create_dir_all(&qemu_directory).unwrap();
    std::fs::create_dir_all(&dynamips_directory).unwrap();

    let self_reference = vec![ImportedProjectImage {
        image_type: "qemu".into(),
        file_name: "same.qcow2".into(),
        contents: qcow2_with_backing("same.qcow2"),
    }];
    let error = validate_imported_qemu_image_references(&self_reference).unwrap_err();
    assert_eq!(error.status, StatusCode::BAD_REQUEST);
    assert!(error.message.contains("same.qcow2"), "{}", error.message);
    assert!(error.message.contains("itself"), "{}", error.message);
    let error = install_imported_project_images_into(
        &self_reference,
        &qemu_directory,
        &dynamips_directory,
    )
    .unwrap_err();
    assert_eq!(error.status, StatusCode::BAD_REQUEST);
    assert!(!qemu_directory.join("same.qcow2").exists());

    let cycle = vec![
        ImportedProjectImage {
            image_type: "qemu".into(),
            file_name: "a.qcow2".into(),
            contents: qcow2_with_backing("b.qcow2"),
        },
        ImportedProjectImage {
            image_type: "qemu".into(),
            file_name: "b.qcow2".into(),
            contents: qcow2_with_backing("a.qcow2"),
        },
    ];
    let error = validate_imported_qemu_image_references(&cycle).unwrap_err();
    assert_eq!(error.status, StatusCode::BAD_REQUEST);
    assert!(error.message.contains("cycle"), "{}", error.message);
    assert!(error.message.contains("a.qcow2"), "{}", error.message);
    assert!(error.message.contains("b.qcow2"), "{}", error.message);
    let error = install_imported_project_images_into(
        &cycle,
        &qemu_directory,
        &dynamips_directory,
    )
    .unwrap_err();
    assert_eq!(error.status, StatusCode::BAD_REQUEST);
    // Rejection happens before any image is written.
    assert_eq!(std::fs::read_dir(&qemu_directory).unwrap().count(), 0);
}

#[test]
fn qcow2_backing_export_rejects_self_reference_and_cycles() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_root = directory.path().join("qemu");
    let dynamips_root = directory.path().join("dynamips");
    std::fs::create_dir_all(&qemu_root).unwrap();
    std::fs::create_dir_all(&dynamips_root).unwrap();

    std::fs::write(
        qemu_root.join("same.qcow2"),
        qcow2_with_backing("same.qcow2"),
    )
    .unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "same.qcow2"
    }}], "links": [], "drawings": []}});
    let error = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap_err();
    assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error.message.contains("same.qcow2"), "{}", error.message);
    assert!(error.message.contains("itself"), "{}", error.message);

    std::fs::write(
        qemu_root.join("a.qcow2"),
        qcow2_with_backing("b.qcow2"),
    )
    .unwrap();
    std::fs::write(
        qemu_root.join("b.qcow2"),
        qcow2_with_backing("a.qcow2"),
    )
    .unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "a.qcow2"
    }}], "links": [], "drawings": []}});
    let error = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap_err();
    assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error.message.contains("cycle"), "{}", error.message);
}

#[test]
fn qcow2_backing_export_rejects_unsafe_and_missing_references() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_root = directory.path().join("qemu");
    let dynamips_root = directory.path().join("dynamips");
    std::fs::create_dir_all(&qemu_root).unwrap();
    std::fs::create_dir_all(&dynamips_root).unwrap();

    std::fs::write(
        qemu_root.join("overlay.qcow2"),
        qcow2_with_backing("../escape.qcow2"),
    )
    .unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "overlay.qcow2"
    }}], "links": [], "drawings": []}});
    let error = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap_err();
    assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error.message.contains("../escape.qcow2"), "{}", error.message);
    assert!(error.message.contains("qemu-img rebase -u -b"), "{}", error.message);

    std::fs::write(
        qemu_root.join("absolute.qcow2"),
        qcow2_with_backing("/opt/bases/base.qcow2"),
    )
    .unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "absolute.qcow2"
    }}], "links": [], "drawings": []}});
    let error = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap_err();
    assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error.message.contains("/opt/bases/base.qcow2"), "{}", error.message);
    assert!(error.message.contains("qemu-img rebase -u -b <basename>"), "{}", error.message);
    assert!(error.message.contains("export without images"), "{}", error.message);

    let mut external_data = qcow2_with_backing("base.qcow2");
    external_data[79] |= 4;
    std::fs::write(qemu_root.join("external.qcow2"), external_data).unwrap();
    std::fs::write(qemu_root.join("base.qcow2"), b"base").unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "external.qcow2"
    }}], "links": [], "drawings": []}});
    let error = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap_err();
    assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error.message.contains("unsafe"), "{}", error.message);

    std::fs::write(
        qemu_root.join("orphan.qcow2"),
        qcow2_with_backing("missing-base.qcow2"),
    )
    .unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "orphan.qcow2"
    }}], "links": [], "drawings": []}});
    let error = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap_err();
    assert_eq!(error.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(error.message.contains("missing-base.qcow2"), "{}", error.message);
}

#[test]
fn header_only_qcow2_backing_pair_exports_with_base_and_reimports() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_root = directory.path().join("qemu");
    let dynamips_root = directory.path().join("dynamips");
    std::fs::create_dir_all(&qemu_root).unwrap();
    std::fs::create_dir_all(&dynamips_root).unwrap();
    std::fs::write(
        qemu_root.join("overlay.qcow2"),
        qcow2_with_backing("base.qcow2"),
    )
    .unwrap();
    std::fs::write(qemu_root.join("base.qcow2"), b"base disk contents").unwrap();
    let mut project = json!({"name": "Header-only backing", "topology": {
        "nodes": [{"node_type": "qemu", "properties": {"hda_disk_image": "overlay.qcow2"}}],
        "links": [], "drawings": []
    }});
    let files = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap();
    let names: HashMap<&str, &[u8]> = files
        .iter()
        .map(|(name, contents)| (name.as_str(), contents.as_slice()))
        .collect();
    assert_eq!(
        names.get("images/QEMU/overlay.qcow2").copied(),
        Some(qcow2_with_backing("base.qcow2").as_slice())
    );
    assert_eq!(
        names.get("images/QEMU/base.qcow2").copied(),
        Some(b"base disk contents".as_slice())
    );
    assert_eq!(
        project["topology"]["nodes"][0]["properties"]["hda_disk_image"],
        "overlay.qcow2"
    );

    let archive = write_project_archive(serde_json::to_vec(&project).unwrap(), files).unwrap();
    let imported = read_project_archive(&archive).unwrap();
    validate_imported_qemu_image_references(&imported.images).unwrap();
    let reimport_root = directory.path().join("reimported-qemu");
    let reimport_dynamips = directory.path().join("reimported-dynamips");
    let image_map = install_imported_project_images_into(
        &imported.images,
        &reimport_root,
        &reimport_dynamips,
    )
    .unwrap();
    assert_eq!(
        image_map.get(&("qemu".to_owned(), "overlay.qcow2".to_owned())),
        Some(&"overlay.qcow2".to_owned())
    );
    assert_eq!(
        image_map.get(&("qemu".to_owned(), "base.qcow2".to_owned())),
        Some(&"base.qcow2".to_owned())
    );
    assert_eq!(
        std::fs::read(reimport_root.join("overlay.qcow2")).unwrap(),
        qcow2_with_backing("base.qcow2")
    );
    assert_eq!(
        std::fs::read(reimport_root.join("base.qcow2")).unwrap(),
        b"base disk contents"
    );
}

#[test]
fn long_acyclic_qcow2_backing_chains_validate_and_export() {
    const CHAIN_LENGTH: usize = 256;
    let images: Vec<ImportedProjectImage> = (0..CHAIN_LENGTH)
        .map(|index| {
            let file_name = format!("chain-{index:04}.qcow2");
            let contents = if index + 1 < CHAIN_LENGTH {
                qcow2_with_backing(&format!("chain-{:04}.qcow2", index + 1))
            } else {
                b"base image".to_vec()
            };
            ImportedProjectImage {
                image_type: "qemu".into(),
                file_name,
                contents,
            }
        })
        .collect();
    validate_imported_qemu_image_references(&images).unwrap();

    let directory = tempfile::tempdir().unwrap();
    let qemu_root = directory.path().join("qemu");
    let dynamips_root = directory.path().join("dynamips");
    std::fs::create_dir_all(&qemu_root).unwrap();
    std::fs::create_dir_all(&dynamips_root).unwrap();
    for image in &images {
        std::fs::write(qemu_root.join(&image.file_name), &image.contents).unwrap();
    }
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "chain-0000.qcow2"
    }}], "links": [], "drawings": []}});
    let files = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap();
    assert_eq!(files.len(), CHAIN_LENGTH);
    let names: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    for index in 0..CHAIN_LENGTH {
        let expected = format!("images/QEMU/chain-{index:04}.qcow2");
        assert!(names.contains(expected.as_str()), "missing {expected}");
    }
}

#[test]
fn qcow2_backing_export_rejects_implicit_base_name_collision() {
    let directory = tempfile::tempdir().unwrap();
    let qemu_root = directory.path().join("qemu");
    let dynamips_root = directory.path().join("dynamips");
    std::fs::create_dir_all(qemu_root.join("a")).unwrap();
    std::fs::create_dir_all(qemu_root.join("b")).unwrap();
    std::fs::create_dir_all(&dynamips_root).unwrap();
    std::fs::write(
        qemu_root.join("a/overlay.qcow2"),
        qcow2_with_backing("base.qcow2"),
    )
    .unwrap();
    std::fs::write(qemu_root.join("a/base.qcow2"), b"base A").unwrap();
    std::fs::write(qemu_root.join("b/base.qcow2"), b"base B").unwrap();
    let mut project = json!({"topology": {"nodes": [{"node_type": "qemu", "properties": {
        "hda_disk_image": "b/base.qcow2",
        "hdb_disk_image": "a/overlay.qcow2"
    }}], "links": [], "drawings": []}});
    let error = package_project_images(&mut project, &qemu_root, &dynamips_root).unwrap_err();
    assert_eq!(error.status, StatusCode::CONFLICT);
    assert!(error.message.contains("backing file 'base.qcow2'"), "{}", error.message);
}
