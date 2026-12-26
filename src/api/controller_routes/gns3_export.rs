//! Writing and reading `project.gns3` in the dialect of a specific GNS3 edition.
//!
//! GNS3 validates the topology file strictly: unknown keys are rejected, a node's top-level keys
//! are applied to `Node` attributes (so a stray `status` aborts the load), and node properties
//! are forwarded to compute schemas. Unknown property keys are dropped silently, and app-only
//! fields (such as `config_export_password`) must never leak into an exported file. The app stores
//! a superset, so the exporter reduces it to the allowlisted fields of the target edition, and the
//! importer maps the edition's spellings back.
//!
//! Targets:
//! * `2.2` (default): revision 9. GNS3 2.2.x opens it, and GNS3 3.x upgrades revision 9 on load.
//! * `3.1`: revision 10, the native 3.x format.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::{json, Map, Value};

use super::ApiError;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Target {
    V22,
    V3,
}

impl Target {
    pub(super) fn parse(value: Option<&str>) -> Result<Self, ApiError> {
        match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => Ok(Self::V22),
            Some(v) if v == "2" || v.starts_with("2.") => Ok(Self::V22),
            Some(v) if v == "3" || v.starts_with("3.") => Ok(Self::V3),
            Some(other) => Err(ApiError::bad_request(format!(
                "Unsupported gns3_version '{other}'; use 2.2 or 3.1"
            ))),
        }
    }

    fn revision(self) -> i64 {
        match self {
            Self::V22 => 9,
            Self::V3 => 10,
        }
    }
}

const PROJECT_KEYS: &[&str] = &[
    "auto_close", "auto_open", "auto_start", "drawing_grid_size", "grid_size", "name", "project_id",
    "revision", "scene_height", "scene_width", "show_grid", "show_interface_labels", "show_layers",
    "snap_to_grid", "supplier", "topology", "type", "variables", "version", "zoom",
];
/// What `Node.__json__(topology_dump=True)` writes in GNS3 itself.
const NODE_KEYS: &[&str] = &[
    "compute_id", "console", "console_auto_start", "console_type", "custom_adapters",
    "first_port_name", "height", "label", "locked", "name", "node_id", "node_type", "port_name_format",
    "port_segment_size", "properties", "symbol", "template_id", "width", "x", "y", "z",
];
const LINK_KEYS: &[&str] = &[
    "capture_compute_id", "capture_file_name", "capture_file_path", "capturing", "filters", "link_id",
    "link_style", "link_type", "nodes", "suspend",
];
const LINK_NODE_KEYS: &[&str] = &["adapter_number", "label", "node_id", "port_number"];
const DRAWING_KEYS: &[&str] = &["drawing_id", "locked", "rotation", "svg", "x", "y", "z"];

// GNS3 2.2 compute "create" schemas, minus the keys the controller supplies itself.
const DOCKER: &[&str] = &[
    "adapters", "aux", "console_http_path", "console_http_port", "console_resolution", "console_type",
    "container_id", "custom_adapters", "environment", "extra_hosts", "extra_volumes", "image",
    "mac_address", "start_command", "usage",
];
// GNS3 3.1 DockerBase additionally defines these fields.
const DOCKER_V3: &[&str] = &[
    "adapters", "aux", "console_http_path", "console_http_port", "console_resolution", "console_type",
    "container_id", "cpus", "custom_adapters", "environment", "extra_configs", "extra_hosts",
    "extra_volumes", "image", "mac_address", "memory", "privileged", "start_command",
    "startup_config_content", "usage",
];
const DYNAMIPS: &[&str] = &[
    "auto_delete_disks", "aux", "chassis", "clock_divisor", "disk0", "disk1", "dynamips_id", "exec_area",
    "idlemax", "idlepc", "idlesleep", "image", "image_md5sum", "iomem", "mac_addr", "midplane", "mmap",
    "npe", "nvram", "platform", "power_supplies", "private_config_content", "ram", "sensors", "slot0",
    "slot1", "slot2", "slot3", "slot4", "slot5", "slot6", "sparsemem", "startup_config_content",
    "system_id", "usage", "wic0", "wic1", "wic2",
];
const QEMU: &[&str] = &[
    "adapter_type", "adapters", "bios_image", "bios_image_md5sum", "boot_priority", "cdrom_image",
    "cdrom_image_md5sum", "cpu_throttling", "cpus", "create_config_disk", "custom_adapters",
    "hda_disk_image", "hda_disk_image_md5sum", "hda_disk_interface", "hdb_disk_image",
    "hdb_disk_image_md5sum", "hdb_disk_interface", "hdc_disk_image", "hdc_disk_image_md5sum",
    "hdc_disk_interface", "hdd_disk_image", "hdd_disk_image_md5sum", "hdd_disk_interface", "initrd",
    "initrd_md5sum", "kernel_command_line", "kernel_image", "kernel_image_md5sum", "legacy_networking",
    "linked_clone", "mac_address", "on_close", "options", "platform", "process_priority", "qemu_path",
    "ram", "replicate_network_connection_state", "tpm", "uefi", "usage",
];
// GNS3 3.1 `QemuBase`: second CD-ROM is `cdrom2_image` (this app's `cdrom_image2`), backing
// files are part of the schema, and `legacy_networking` was removed.
const QEMU_V3: &[&str] = &[
    "adapter_type", "adapters", "bios_image", "bios_image_md5sum", "boot_priority", "cdrom_image",
    "cdrom_image_md5sum", "cdrom_interface", "cdrom2_image", "cdrom2_image_md5sum",
    "cdrom2_interface", "cpu_throttling", "cpus", "create_config_disk", "custom_adapters",
    "hda_disk_image", "hda_disk_image_backing_file", "hda_disk_image_md5sum", "hda_disk_interface",
    "hdb_disk_image", "hdb_disk_image_backing_file", "hdb_disk_image_md5sum", "hdb_disk_interface",
    "hdc_disk_image", "hdc_disk_image_backing_file", "hdc_disk_image_md5sum", "hdc_disk_interface",
    "hdd_disk_image", "hdd_disk_image_backing_file", "hdd_disk_image_md5sum", "hdd_disk_interface",
    "initrd", "initrd_md5sum", "kernel_command_line", "kernel_image", "kernel_image_md5sum",
    "linked_clone", "mac_address", "maxcpus", "on_close", "options", "platform",
    "process_priority", "qemu_path", "ram", "replicate_network_connection_state",
    "startup_media_profile", "tpm", "uefi", "usage",
];
const IOU: &[&str] = &[
    "ethernet_adapters", "l1_keepalives", "nvram", "path", "private_config_content", "ram",
    "serial_adapters", "startup_config_content", "usage", "use_default_iou_values",
];
// GNS3 2.2's VPCS, switch, hub, NAT, Cloud, frame relay switch, and ATM switch compute
// schemas do not define `usage`; Docker, QEMU, Dynamips, and IOU do in both editions.
const VPCS: &[&str] = &["startup_script"];
const VPCS_V3: &[&str] = &["startup_script", "usage"];
const PORTS_ONLY: &[&str] = &["ports_mapping"];
const PORTS_ONLY_V3: &[&str] = &["ports_mapping", "usage"];
// GNS3 3.1 `EthernetSwitchBase` adds the spanning-tree loop guard setting.
const SWITCH_V3: &[&str] = &["ports_mapping", "stp", "usage"];
const CLOUD: &[&str] = &[
    "interfaces", "ports_mapping", "remote_console_host", "remote_console_http_path",
    "remote_console_port", "remote_console_type",
];
const CLOUD_V3: &[&str] = &[
    "interfaces", "ports_mapping", "remote_console_host", "remote_console_http_path",
    "remote_console_port", "remote_console_type", "usage",
];
// Frame relay switch and ATM switch keep `mappings` in both editions; GNS3 3.1 adds `usage`.
const MAPPING_SWITCH: &[&str] = &["mappings"];
const MAPPING_SWITCH_V3: &[&str] = &["mappings", "usage"];

fn default_symbol(node_type: &str) -> &'static str {
    match node_type {
        "docker" => ":/symbols/docker_guest.svg",
        "vpcs" => ":/symbols/vpcs_guest.svg",
        "qemu" => ":/symbols/qemu_guest.svg",
        "dynamips" => ":/symbols/router.svg",
        "ethernet_switch" => ":/symbols/ethernet_switch.svg",
        "ethernet_hub" => ":/symbols/hub.svg",
        "nat" | "cloud" => ":/symbols/cloud.svg",
        _ => ":/symbols/computer.svg",
    }
}

/// GNS3 2.2 derives its built-in template ids as uuid3(NAMESPACE_DNS, <type>).
const GNS3_BUILTIN_IDS_V22: &[(&str, &str)] = &[
    ("cloud", "39e257dc-8412-3174-b6b3-0ee3ed6a43e9"),
    ("nat", "df8f4ea9-33b7-3e96-86a2-c39bc9bb649c"),
    ("vpcs", "19021f99-e36f-394d-b4a1-8aaa902ab9cc"),
    ("ethernet_switch", "1966b864-93e7-32d5-965f-001384eec461"),
    ("ethernet_hub", "b4503ea9-d6b6-3695-9fe4-1db3b39290b0"),
];

/// GNS3 3.0/3.1 switched to uuid5(NAMESPACE_X500, <type>).
const GNS3_BUILTIN_IDS_V3: &[(&str, &str)] = &[
    ("cloud", "b6ed2e82-d5aa-5a86-b6dd-8b9dd1c66800"),
    ("nat", "2d7eb722-90e8-56c1-8dfa-a30d79847984"),
    ("vpcs", "52136454-1f50-590a-94e4-816bd02d1062"),
    ("ethernet_switch", "92a43283-9c7e-5a68-9695-1f05a2e8dd05"),
    ("ethernet_hub", "8ed8d072-b183-541c-81ec-6e106c3a5a2a"),
];

fn gns3_builtin_id(node_type: &str, target: Target) -> Option<&'static str> {
    let table = match target {
        Target::V22 => GNS3_BUILTIN_IDS_V22,
        Target::V3 => GNS3_BUILTIN_IDS_V3,
    };
    table.iter().find(|(t, _)| *t == node_type).map(|(_, id)| *id)
}

fn gns3_builtin_kind(id: &str) -> Option<&'static str> {
    GNS3_BUILTIN_IDS_V22
        .iter()
        .chain(GNS3_BUILTIN_IDS_V3.iter())
        .find(|(_, gid)| *gid == id)
        .map(|(kind, _)| *kind)
}

/// Stems of the symbols shipped in GNS3 3.1's own `symbols/` resource (the
/// classic theme). App templates store many of these as bare stems; only these
/// belong under GNS3's built-in `:/symbols/` pseudo-path. Other bare filenames
/// are custom symbols from the app library or GNS3's user symbols directory.
const BUILTIN_SYMBOLS: &[&str] = &[
    "access_point", "access_server", "asa", "atm_bridge", "atm_switch", "call_manager", "client",
    "client_vm", "cloud", "computer", "docker", "docker_guest", "dslam",
    "edge_label_switch_router", "ethernet_switch", "firewall", "frame_relay_switch", "gateway",
    "hub", "ids", "iosv_l2_virl", "iosv_virl", "ip_phone", "label_switch_router",
    "lightweight_ap", "multilayer_switch", "nat", "optical_router", "PBX",
    "PIX_firewall", "printer", "qemu_guest", "router", "router.awp", "router_firewall",
    "router_netflow", "route_switch_processor", "server", "sip_server", "switch", "traceng",
    "vbox_guest", "vmware_guest", "voice_access_server", "voice_router", "vpcs_guest",
    "wlan_controller",
];

/// Legacy app/GNS3 icon names that are no longer shipped under their own filename.
/// GNS3 3.1 has no `pc.svg`; its generic end-device icon is `computer.svg`.
const LEGACY_BUILTIN_SYMBOL_ALIASES: &[(&str, &str)] = &[("pc", "computer")];

/// GNS3 ships each built-in symbol under a single canonical filename; matching is
/// case-insensitive but emitted paths use the shipped casing (`PBX.svg`, `PIX_firewall.svg`).
fn canonical_builtin_symbol(stem: &str) -> Option<&'static str> {
    if let Some((_, canonical)) = LEGACY_BUILTIN_SYMBOL_ALIASES
        .iter()
        .find(|(legacy, _)| legacy.eq_ignore_ascii_case(stem))
    {
        return Some(canonical);
    }
    BUILTIN_SYMBOLS
        .iter()
        .copied()
        .find(|symbol| symbol.eq_ignore_ascii_case(stem))
}

/// `:/symbols/<name>.svg`, the form the GNS3 GUI resolves to a built-in icon.
/// GNS3 `:/...` pseudo-paths, absolute file paths (including Windows drive paths), and known
/// image extensions are already valid and stay unchanged. The rules below keep a symbol's
/// existing namespace; only built-in names are prefixed and canonicalised.
/// * A relative path with a directory is a custom symbol and keeps its layout.
/// * An allowed uploaded custom symbol ID (for example `Router.svg` or `Router.png`) is kept
///   as that exact relative filename, case-sensitively, even when its stem matches a built-in
///   name.
/// * A `.svg` filename whose stem matches a built-in name is emitted under the built-in
///   namespace with GNS3's canonical casing (for example `Router.svg` -> `:/symbols/router.svg`
///   and `pbx.svg` -> `:/symbols/PBX.svg`) when no uploaded custom ID matches it; other
///   `.svg` names remain custom relative IDs.
/// * Bare built-in template/default names and dotted names without a known image extension
///   (for example `custom_1.2`) are GNS3 built-ins and get `:/symbols/` plus `.svg`.
fn normalise_symbol(symbol: &str) -> String {
    normalise_symbol_inner(symbol, None)
}

fn normalise_stored_symbol(symbol: &str, custom_symbols: &HashSet<String>) -> String {
    normalise_symbol_inner(symbol, Some(custom_symbols))
}

fn normalise_symbol_inner(symbol: &str, custom_symbols: Option<&HashSet<String>>) -> String {
    let symbol = symbol.trim();
    if symbol.is_empty() {
        return String::new();
    }
    if custom_symbols.is_some_and(|custom| custom.contains(symbol)) {
        return symbol.to_owned();
    }
    if symbol.starts_with(":/")
        || Path::new(symbol).is_absolute()
        || has_windows_drive_prefix(symbol)
    {
        return symbol.to_owned();
    }
    let (name, had_symbols_prefix) = match symbol.strip_prefix("symbols/") {
        Some(name) => (name, true),
        None => (symbol, false),
    };
    if name.is_empty() {
        return String::new();
    }
    let extension = image_extension(name);
    if had_symbols_prefix {
        if let Some((stem, "svg")) = extension
            && let Some(canonical) = canonical_builtin_symbol(stem)
        {
            return format!(":/symbols/{canonical}.svg");
        }
        return if extension.is_some() {
            format!(":/symbols/{name}")
        } else if let Some(canonical) = canonical_builtin_symbol(name) {
            format!(":/symbols/{canonical}.svg")
        } else {
            format!(":/symbols/{name}.svg")
        };
    }
    if name.contains('/') || name.contains('\\') {
        return if extension.is_some() {
            name.to_owned()
        } else {
            format!("{name}.svg")
        };
    }
    match extension {
        Some((stem, "svg")) => match canonical_builtin_symbol(stem) {
            Some(canonical) => format!(":/symbols/{canonical}.svg"),
            None => name.to_owned(),
        },
        Some(_) => name.to_owned(),
        None => match canonical_builtin_symbol(name) {
            Some(canonical) => format!(":/symbols/{canonical}.svg"),
            None => format!(":/symbols/{name}.svg"),
        },
    }
}

fn has_windows_drive_prefix(symbol: &str) -> bool {
    let bytes = symbol.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

const IMAGE_EXTENSIONS: &[&str] = &["svg", "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"];

/// The filename's stem and lowercase known image extension, if it has one.
fn image_extension(name: &str) -> Option<(&str, &'static str)> {
    let (stem, extension) = name.rsplit_once('.')?;
    let lower = extension.to_ascii_lowercase();
    IMAGE_EXTENSIONS
        .iter()
        .copied()
        .find(|known| *known == lower)
        .map(|known| (stem, known))
}

const LABEL_STYLE: &str = "font-family: TypeWriter;font-size: 10.0;font-weight: bold;fill: #000000;fill-opacity: 1.0;";

fn non_empty_string(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.is_empty())
}

/// Keys that belong to this app only and must not leave in an exported file when the node type
/// has no GNS3 allowlist. Secrets are matched broadly so a new credential key cannot leak.
fn is_app_only_property(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.starts_with("runtime_")
        || key.starts_with("config_export_")
        || key.starts_with("support_nexus")
        || key.starts_with("nexus_")
        || key.contains("password")
        || key.contains("secret")
        || key.contains("token")
        || key.contains("api_key")
        || key.contains("credential")
}

fn strip_app_only_properties(props: &mut Map<String, Value>) {
    props.retain(|key, _| !is_app_only_property(key));
}

/// Properties as GNS3 names them for each node type and edition; `None` means the type has no
/// allowlist and only the app-only/secret filter applies.
fn properties_gns3(
    node_type: &str,
    props: &mut Map<String, Value>,
    target: Target,
) -> Option<&'static [&'static str]> {
    match node_type {
        "docker" => Some(match target {
            Target::V22 => DOCKER,
            Target::V3 => DOCKER_V3,
        }),
        "dynamips" => {
            // Both editions expect the config content inline; GNS3 3.1's legacy `startup_config`
            // / `private_config` keys are filenames relative to the node's configs directory.
            for (from, to) in [
                ("startup_config", "startup_config_content"),
                ("private_config", "private_config_content"),
            ] {
                if let Some(value) = props.remove(from) {
                    // The app canonical field is authoritative over any stale GNS3 copy.
                    props.remove(to);
                    if non_empty_string(&value) {
                        props.insert(to.to_owned(), value);
                    }
                }
            }
            Some(DYNAMIPS)
        }
        "iou" => {
            for (from, to) in [
                ("startup_config", "startup_config_content"),
                ("private_config", "private_config_content"),
            ] {
                if let Some(value) = props.remove(from) {
                    props.remove(to);
                    if non_empty_string(&value) {
                        props.insert(to.to_owned(), value);
                    }
                }
            }
            Some(IOU)
        }
        "qemu" => {
            if let Some(memory) = props.remove("memory") {
                // `memory` is the app's canonical value; always replace any stale `ram`.
                props.insert("ram".to_owned(), memory);
            }
            if target == Target::V3
                && let Some(cdrom2) = props.remove("cdrom_image2")
            {
                props.insert("cdrom2_image".to_owned(), cdrom2);
            }
            Some(match target {
                Target::V22 => QEMU,
                Target::V3 => QEMU_V3,
            })
        }
        "vpcs" => Some(match target {
            Target::V22 => VPCS,
            Target::V3 => VPCS_V3,
        }),
        "ethernet_switch" => Some(match target {
            Target::V22 => PORTS_ONLY,
            Target::V3 => SWITCH_V3,
        }),
        "ethernet_hub" | "nat" => Some(match target {
            Target::V22 => PORTS_ONLY,
            Target::V3 => PORTS_ONLY_V3,
        }),
        "cloud" => Some(match target {
            Target::V22 => CLOUD,
            Target::V3 => CLOUD_V3,
        }),
        "frame_relay_switch" | "atm_switch" => Some(match target {
            Target::V22 => MAPPING_SWITCH,
            Target::V3 => MAPPING_SWITCH_V3,
        }),
        _ => None,
    }
}

fn retain_keys(object: &mut Map<String, Value>, allowed: &[&str]) {
    object.retain(|key, _| allowed.contains(&key.as_str()));
}

fn retain_node_keys(object: &mut Map<String, Value>, target: Target) {
    object.retain(|key, _| {
        NODE_KEYS.contains(&key.as_str())
            || (target == Target::V3 && matches!(key.as_str(), "aux_type" | "tags"))
    });
}

fn retain_link_keys(object: &mut Map<String, Value>, target: Target) {
    object.retain(|key, _| {
        LINK_KEYS.contains(&key.as_str())
            || (target == Target::V3 && matches!(key.as_str(), "show_filters_icon" | "markers"))
    });
}

/// Migrate the legacy nested `properties.custom_adapters` shape for Docker and QEMU nodes.
///
/// A non-empty top-level `custom_adapters` wins. When the top-level value is missing, null, or an
/// empty array, a non-empty nested array moves to the top level; GNS3 3.1 writes an empty
/// top-level array by default, so treating an empty array as set would drop legacy adapters.
/// The nested key is always removed so it cannot be exported twice or shadow the top-level value.
/// A null top-level value is removed after the fallback has run, even when no nested adapters
/// exist, because Docker/QEMU node creation expects an array when the key is present.
pub(super) fn migrate_legacy_custom_adapters(node: &mut Value) {
    let Some(object) = node.as_object_mut() else { return };
    if !matches!(
        object.get("node_type").and_then(Value::as_str),
        Some("docker" | "qemu")
    ) {
        return;
    }
    let nested = object
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .and_then(|properties| properties.remove("custom_adapters"));
    let top_is_missing_or_empty = match object.get("custom_adapters") {
        None | Some(Value::Null) => true,
        Some(Value::Array(adapters)) => adapters.is_empty(),
        Some(_) => false,
    };
    let nested_is_non_empty =
        matches!(&nested, Some(Value::Array(adapters)) if !adapters.is_empty());
    if top_is_missing_or_empty && nested_is_non_empty {
        object.insert("custom_adapters".to_owned(), nested.expect("checked above"));
    } else if matches!(object.get("custom_adapters"), Some(Value::Null)) {
        object.remove("custom_adapters");
    }
}

fn convert_node(
    node: &mut Value,
    target: Target,
    symbols: &HashMap<String, String>,
    custom_symbols: &HashSet<String>,
) {
    migrate_legacy_custom_adapters(node);
    let node_type = node.get("node_type").and_then(Value::as_str).unwrap_or_default().to_owned();
    let Some(object) = node.as_object_mut() else { return };
    let top = object.clone();
    let mut properties = object
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    // GNS3 stores node usage text inside `properties`; the app keeps it at the top level.
    if let Some(usage) = object.remove("usage") {
        properties.insert("usage".into(), usage);
    }
    // Docker keeps its HTTP/VNC console settings inside properties in GNS3 files.
    if node_type == "docker" {
        for key in ["console_http_path", "console_http_port", "console_resolution"] {
            if let Some(value) = top.get(key) {
                properties.entry(key.to_owned()).or_insert_with(|| value.clone());
            }
        }
    }
    if let Some(allowed) = properties_gns3(&node_type, &mut properties, target) {
        retain_keys(&mut properties, allowed);
    } else {
        strip_app_only_properties(&mut properties);
    }
    // The controller drops nulls before forwarding, and the compute schemas often
    // reject them, so leave them out of the file.
    properties.retain(|_, value| !value.is_null());
    object.insert("properties".into(), Value::Object(properties));
    retain_node_keys(object, target);
    object.retain(|_, value| !value.is_null());
    let original_template_id = top.get("template_id").and_then(Value::as_str).map(str::to_owned);
    if let Some(id) = gns3_builtin_id(&node_type, target) {
        object.insert("template_id".into(), json!(id));
    }
    let stored_symbol = object
        .get("symbol")
        .and_then(Value::as_str)
        .map(|symbol| normalise_stored_symbol(symbol, custom_symbols))
        .filter(|symbol| !symbol.is_empty());
    if let Some(symbol) = stored_symbol {
        object.insert("symbol".into(), json!(symbol));
    } else {
        object.remove("symbol");
    }
    if !object.contains_key("symbol") {
        // The symbols map is keyed by the app's template id, so resolve it before the built-in
        // template id above replaced it. An empty or whitespace template symbol is missing.
        // Uploaded custom IDs win for template-provided symbols too; without an exact upload,
        // built-in template symbols keep the canonical built-in mapping.
        let from_template = original_template_id
            .as_deref()
            .and_then(|id| symbols.get(id))
            .map(|symbol| normalise_stored_symbol(symbol, custom_symbols))
            .filter(|symbol| !symbol.is_empty());
        let symbol = from_template.unwrap_or_else(|| default_symbol(&node_type).to_owned());
        object.insert("symbol".into(), json!(symbol));
    }
    if !object.contains_key("label") {
        let text = object.get("name").cloned().unwrap_or_else(|| json!(""));
        object.insert("label".into(), json!({"text": text, "style": LABEL_STYLE, "x": null, "y": -25, "rotation": 0}));
    }
}

/// GNS3 numbers a Docker node's Ethernet ports as adapter N / port 0; this app keeps them as
/// adapter 0 / port N. Swapping the two converts the link endpoints of `docker` nodes in either
/// direction (the swap is its own inverse).
pub(super) fn docker_link_endpoints(nodes: &[Value], links: &mut [Value]) {
    let docker: std::collections::HashSet<&str> = nodes
        .iter()
        .filter(|node| node.get("node_type").and_then(Value::as_str) == Some("docker"))
        .filter_map(|node| node.get("node_id").and_then(Value::as_str))
        .collect();
    for link in links {
        for endpoint in link.get_mut("nodes").and_then(Value::as_array_mut).into_iter().flatten() {
            if !endpoint.get("node_id").and_then(Value::as_str).is_some_and(|id| docker.contains(id)) {
                continue;
            }
            let adapter = endpoint["adapter_number"].as_u64().unwrap_or(0);
            let port = endpoint["port_number"].as_u64().unwrap_or(0);
            endpoint["adapter_number"] = json!(port);
            endpoint["port_number"] = json!(adapter);
        }
    }
}

/// Turn the app's own export into a topology file GNS3 `target` loads.
pub(super) fn convert(
    project: &mut Value,
    project_id: &str,
    target: Target,
    symbols: &HashMap<String, String>,
    custom_symbols: &HashSet<String>,
) {
    project["project_id"] = json!(project_id);
    project["type"] = json!("topology");
    project["revision"] = json!(target.revision());
    if let Some(topology) = project.get_mut("topology") {
        let node_list = topology.get("nodes").and_then(Value::as_array).cloned().unwrap_or_default();
        if let Some(links) = topology.get_mut("links").and_then(Value::as_array_mut) {
            docker_link_endpoints(&node_list, links);
        }
        for node in topology.get_mut("nodes").and_then(Value::as_array_mut).into_iter().flatten() {
            convert_node(node, target, symbols, custom_symbols);
        }
        for link in topology.get_mut("links").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(object) = link.as_object_mut() {
                retain_link_keys(object, target);
            }
            for endpoint in link.get_mut("nodes").and_then(Value::as_array_mut).into_iter().flatten() {
                if let Some(object) = endpoint.as_object_mut() {
                    retain_keys(object, LINK_NODE_KEYS);
                }
            }
        }
        for drawing in topology.get_mut("drawings").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(object) = drawing.as_object_mut() {
                retain_keys(object, DRAWING_KEYS);
            }
        }
    }
    if let Some(object) = project.as_object_mut() {
        retain_keys(object, PROJECT_KEYS);
        object.retain(|_, value| !value.is_null());
    }
}

/// Map a node from a GNS3 file (either edition) back to the app's property names.
pub(super) fn import_node(node: &Value, builtin_ids: &HashMap<String, String>) -> Value {
    let mut node = node.clone();
    migrate_legacy_custom_adapters(&mut node);
    let node_type = node.get("node_type").and_then(Value::as_str).unwrap_or_default().to_owned();
    let Some(object) = node.as_object_mut() else { return node };
    // The importer may hand over the node flattened (properties merged into the node) or in the
    // file's nested form; apply the edition's spellings to whichever map holds the key.
    fn rename(map: &mut Map<String, Value>, from: &str, to: &str) {
        if let Some(value) = map.remove(from) {
            map.insert(to.to_owned(), value);
        }
    }
    if let Some(id) = object.get("template_id").and_then(Value::as_str) {
        // GNS3's built-in template ids (2.2 or 3.1) stand for this app's own built-in templates.
        if let Some(kind) = gns3_builtin_kind(id) {
            if let Some(ours) = builtin_ids.get(kind) {
                object.insert("template_id".into(), json!(ours));
            }
        }
    }
    let mut nested = object.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
    for map in [&mut nested, &mut *object] {
        match node_type.as_str() {
            "dynamips" => {
                rename(map, "startup_config_content", "startup_config");
                rename(map, "private_config_content", "private_config");
            }
            "iou" => {
                rename(map, "startup_config_content", "startup_config");
                rename(map, "private_config_content", "private_config");
            }
            "qemu" => {
                // `memory` is canonical in the app; remove `ram` instead of leaving a stale copy.
                rename(map, "ram", "memory");
                rename(map, "cdrom2_image", "cdrom_image2");
            }
            _ => {}
        }
    }
    for key in [
        "label",
        "symbol",
        "width",
        "height",
        "first_port_name",
        "port_name_format",
        "port_segment_size",
    ] {
        if let Some(value) = nested.remove(key) {
            object.entry(key.to_owned()).or_insert(value);
        }
    }
    if node_type == "docker" {
        for key in ["console_http_path", "console_http_port", "console_resolution"] {
            if let Some(value) = nested.get(key).cloned() {
                object.entry(key.to_owned()).or_insert(value);
            }
        }
    }
    if object.get("properties").is_some_and(|p| p.as_object().is_some_and(|m| !m.is_empty())) {
        object.insert("properties".into(), Value::Object(nested));
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qemu::QEMU_IMAGE_FIELDS;

    fn sample() -> Value {
        json!({
            "name": "lab",
            "topology": {
                "nodes": [
                    {"node_id": "n1", "node_type": "docker", "name": "A", "status": "stopped", "usage": "x",
                     "console_http_port": 80, "properties": {"image": "alpine", "cpus": 0.0, "memory": 0, "adapters": 1}},
                    {"node_id": "n2", "node_type": "dynamips", "name": "R", "properties":
                     {"startup_config": "hostname R", "private_config": "", "memory": 128, "ram": 128, "adapters": 1, "slot1": null, "config_export_password": "router-secret"}},
                    {"node_id": "n3", "node_type": "qemu", "name": "Q", "properties": {"memory": 384, "maxcpus": 1, "cdrom_image2": "drivers.iso", "config_export_password": "qemu-secret"}},
                    {"node_id": "n4", "node_type": "vpcs", "name": "P", "usage": "vpcs usage", "properties": {"startup_script": "ip 1.1.1.1", "cpus": 0}}
                ],
                "links": [{"link_id": "l", "wireshark": false, "filter_endpoint_id": "x", "nodes": [{"node_id": "n1", "adapter_number": 0, "port_number": 0, "runtime_endpoint_id": "r"}]}],
                "drawings": []
            }
        })
    }

    #[test]
    fn v22_export_matches_gns3_schema() {
        let mut project = sample();
        convert(&mut project, "11111111-1111-1111-1111-111111111111", Target::V22, &HashMap::new(), &HashSet::new());
        assert_eq!(project["revision"], 9);
        let nodes = project["topology"]["nodes"].as_array().unwrap();
        assert!(nodes[0].get("status").is_none() && nodes[0].get("usage").is_none());
        assert_eq!(nodes[0]["properties"]["usage"], "x");
        assert_eq!(nodes[0]["properties"]["console_http_port"], 80);
        assert!(nodes[0]["properties"].get("cpus").is_none());
        assert_eq!(nodes[1]["properties"]["startup_config_content"], "hostname R");
        assert!(nodes[1]["properties"].get("private_config_content").is_none());
        assert!(nodes[1]["properties"].get("slot1").is_none());
        assert!(nodes[1]["properties"].get("adapters").is_none());
        assert_eq!(nodes[2]["properties"]["ram"], 384);
        assert!(nodes[2]["properties"].get("maxcpus").is_none());
        // GNS3 2.2's VPCS schema has no `usage` property.
        assert_eq!(nodes[3]["properties"], json!({"startup_script": "ip 1.1.1.1"}));
        assert!(nodes[3].get("usage").is_none());
        assert!(nodes[1]["properties"].get("config_export_password").is_none());
        let link = &project["topology"]["links"][0];
        assert!(link.get("wireshark").is_none() && link.get("filter_endpoint_id").is_none());
        assert!(link["nodes"][0].get("runtime_endpoint_id").is_none());
    }

    #[test]
    fn v3_export_uses_gns3_31_property_names() {
        let mut project = sample();
        convert(&mut project, "11111111-1111-1111-1111-111111111111", Target::V3, &HashMap::new(), &HashSet::new());
        assert_eq!(project["type"], "topology");
        assert_eq!(project["revision"], 10);
        let nodes = project["topology"]["nodes"].as_array().unwrap();
        assert!(nodes[0].get("status").is_none());
        assert!(nodes[0].get("usage").is_none());
        assert_eq!(nodes[0]["properties"]["usage"], "x");
        // 3.1 DockerBase defines memory and cpus.
        assert_eq!(nodes[0]["properties"]["memory"], 0);
        assert_eq!(nodes[0]["properties"]["cpus"], 0.0);
        // 3.1 expects inline Dynamips config content and drops empty/null values.
        assert_eq!(nodes[1]["properties"]["startup_config_content"], "hostname R");
        assert!(nodes[1]["properties"].get("startup_config").is_none());
        assert!(nodes[1]["properties"].get("private_config_content").is_none());
        assert!(nodes[1]["properties"].get("slot1").is_none());
        assert!(nodes[1]["properties"].get("adapters").is_none());
        // 3.1 QEMU uses `ram` and `cdrom2_image`, never this app's spellings.
        assert_eq!(nodes[2]["properties"]["ram"], 384);
        assert!(nodes[2]["properties"].get("memory").is_none());
        assert_eq!(nodes[2]["properties"]["cdrom2_image"], "drivers.iso");
        assert!(nodes[2]["properties"].get("cdrom_image2").is_none());
        assert_eq!(nodes[2]["properties"]["maxcpus"], 1);
        assert_eq!(nodes[3]["properties"], json!({"startup_script": "ip 1.1.1.1", "usage": "vpcs usage"}));
        assert!(nodes[3].get("usage").is_none());
        // App-only console credentials must not leak in either edition.
        for node in nodes {
            assert!(node["properties"].get("config_export_password").is_none());
        }
    }

    #[test]
    fn v3_export_rejects_unknown_properties() {
        let mut project = json!({"topology": {"nodes": [
            {"node_id": "n1", "node_type": "qemu", "name": "Q", "properties":
             {"memory": 512, "cdrom_image2": "drivers.iso", "config_export_password": "secret",
              "runtime_overlay": "/tmp/overlay.qcow2", "cdrom_image": "install.iso", "bogus": true}}
        ], "links": [], "drawings": []}});
        convert(&mut project, "11111111-1111-1111-1111-111111111111", Target::V3, &HashMap::new(), &HashSet::new());
        let properties = &project["topology"]["nodes"][0]["properties"];
        assert_eq!(properties["ram"], 512);
        assert_eq!(properties["cdrom_image"], "install.iso");
        assert_eq!(properties["cdrom2_image"], "drivers.iso");
        assert!(properties.get("config_export_password").is_none());
        assert!(properties.get("runtime_overlay").is_none());
        assert!(properties.get("bogus").is_none());
    }

    #[test]
    fn import_restores_app_property_names() {
        for target in [Target::V22, Target::V3] {
            let mut project = sample();
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let router = import_node(&project["topology"]["nodes"][1], &HashMap::new());
            assert_eq!(router["properties"]["startup_config"], "hostname R");
            let qemu = import_node(&project["topology"]["nodes"][2], &HashMap::new());
            assert_eq!(qemu["properties"]["memory"], 384);
            if target == Target::V3 {
                assert_eq!(qemu["properties"]["cdrom_image2"], "drivers.iso");
                assert!(qemu["properties"].get("cdrom2_image").is_none());
            }
            let docker = import_node(&project["topology"]["nodes"][0], &HashMap::new());
            assert_eq!(docker["console_http_port"], 80);
        }
    }

    #[test]
    fn builtin_ids_and_symbols_follow_gns3() {
        let symbols = HashMap::from([("t-ovs".to_owned(), "multilayer_switch.svg".to_owned())]);
        for (target, vpcs_id) in [
            (Target::V22, "19021f99-e36f-394d-b4a1-8aaa902ab9cc"),
            (Target::V3, "52136454-1f50-590a-94e4-816bd02d1062"),
        ] {
            let mut project = json!({"topology": {"nodes": [
                {"node_id": "a", "node_type": "vpcs", "name": "PC1", "template_id": "ours-vpcs", "properties": {}},
                {"node_id": "b", "node_type": "docker", "name": "OVS", "template_id": "t-ovs", "properties": {"image": "x"}}
            ], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &symbols, &HashSet::new());
            let nodes = project["topology"]["nodes"].as_array().unwrap();
            assert_eq!(nodes[0]["template_id"], vpcs_id);
            assert_eq!(nodes[0]["symbol"], ":/symbols/vpcs_guest.svg");
            assert_eq!(nodes[1]["symbol"], ":/symbols/multilayer_switch.svg");
            assert_eq!(nodes[1]["label"]["text"], "OVS");
            let ids = HashMap::from([("vpcs".to_owned(), "ours-vpcs".to_owned())]);
            assert_eq!(import_node(&nodes[0], &ids)["template_id"], "ours-vpcs");
        }
    }

    #[test]
    fn stored_symbols_are_normalised_without_touching_gns3_or_absolute_paths() {
        let builtin_template_symbols: Vec<(String, String)> =
            crate::builtin::BuiltinRuntime::templates()
                .into_iter()
                .filter_map(|template| {
                    Some((
                        template["template_type"].as_str()?.to_owned(),
                        template["symbol"].as_str()?.to_owned(),
                    ))
                })
                .collect();
        assert!(builtin_template_symbols.iter().any(|(_, symbol)| symbol == "ethernet_switch"));

        let mut nodes: Vec<Value> = builtin_template_symbols
            .iter()
            .enumerate()
            .map(|(index, (node_type, symbol))| {
                json!({
                    "node_id": format!("builtin-{index}"),
                    "node_type": node_type,
                    "name": format!("Built-in {index}"),
                    "symbol": symbol,
                    "properties": {}
                })
            })
            .collect();
        nodes.extend([
            json!({"node_id": "custom", "node_type": "qemu", "name": "Custom",
                   "symbol": "custom_router", "properties": {}}),
            json!({"node_id": "custom-exp", "node_type": "qemu", "name": "Custom SVG",
                   "symbol": "custom_router.svg", "properties": {}}),
            json!({"node_id": "uploaded-png", "node_type": "qemu", "name": "Uploaded PNG",
                   "symbol": "custom.png", "properties": {}}),
            json!({"node_id": "uploaded-svg", "node_type": "qemu", "name": "Uploaded SVG",
                   "symbol": "custom.svg", "properties": {}}),
            json!({"node_id": "uploaded-jpg", "node_type": "qemu", "name": "Uploaded JPEG",
                   "symbol": "custom.jpg", "properties": {}}),
            json!({"node_id": "dotted", "node_type": "qemu", "name": "Dotted name",
                   "symbol": "custom_1.2", "properties": {}}),
            json!({"node_id": "dotted-dash", "node_type": "qemu", "name": "Dotted dash name",
                   "symbol": "vyos-1.4", "properties": {}}),
            json!({"node_id": "builtin-ext", "node_type": "qemu", "name": "Built-in with extension",
                   "symbol": "router.svg", "properties": {}}),
            json!({"node_id": "relative", "node_type": "qemu", "name": "Relative",
                   "symbol": "symbols/vendor_icon.svg", "properties": {}}),
            json!({"node_id": "gns3", "node_type": "qemu", "name": "GNS3 path",
                   "symbol": ":/symbols/firewall.svg", "properties": {}}),
            json!({"node_id": "absolute", "node_type": "qemu", "name": "Absolute path",
                   "symbol": "/opt/gns3/symbols/custom.svg", "properties": {}}),
            json!({"node_id": "empty", "node_type": "qemu", "name": "Empty symbol",
                   "symbol": "", "properties": {}}),
            json!({"node_id": "whitespace", "node_type": "qemu", "name": "Whitespace symbol",
                   "symbol": " \t ", "properties": {}}),
            json!({"node_id": "windows-backslash", "node_type": "qemu", "name": "Windows path",
                   "symbol": "C:\\GNS3\\symbols\\custom.svg", "properties": {}}),
            json!({"node_id": "windows-slash", "node_type": "qemu", "name": "Windows path slash",
                   "symbol": "C:/GNS3/symbols/custom.png", "properties": {}}),
            json!({"node_id": "jpg", "node_type": "qemu", "name": "JPEG symbol",
                   "symbol": "custom_router.jpg", "properties": {}}),
            json!({"node_id": "relative-path", "node_type": "qemu", "name": "Relative symbol path",
                   "symbol": "vendor/icons/custom.png", "properties": {}}),
            json!({"node_id": "builtin-casing-svg", "node_type": "qemu", "name": "Built-in casing",
                   "symbol": "Router.svg", "properties": {}}),
            json!({"node_id": "builtin-casing-upper", "node_type": "qemu", "name": "Built-in upper",
                   "symbol": "ROUTER.SVG", "properties": {}}),
            json!({"node_id": "builtin-pbx-svg", "node_type": "qemu", "name": "PBX svg",
                   "symbol": "pbx.svg", "properties": {}}),
            json!({"node_id": "builtin-pbx-bare", "node_type": "qemu", "name": "PBX bare",
                   "symbol": "pbx", "properties": {}}),
            json!({"node_id": "builtin-pbx-canonical", "node_type": "qemu", "name": "PBX canonical",
                   "symbol": "PBX", "properties": {}}),
            json!({"node_id": "builtin-pix-svg", "node_type": "qemu", "name": "PIX svg",
                   "symbol": "PIX_firewall.svg", "properties": {}}),
            json!({"node_id": "builtin-pix-lower", "node_type": "qemu", "name": "PIX lowercase",
                   "symbol": "pix_firewall", "properties": {}}),
            json!({"node_id": "custom-stem-png", "node_type": "qemu", "name": "Custom stem PNG",
                   "symbol": "Router.png", "properties": {}}),
            json!({"node_id": "custom-stem-jpg", "node_type": "qemu", "name": "Custom stem JPG",
                   "symbol": "Switch.jpg", "properties": {}}),
            json!({"node_id": "legacy-pc-bare", "node_type": "qemu", "name": "Legacy PC bare",
                   "symbol": "pc", "properties": {}}),
            json!({"node_id": "legacy-pc-svg", "node_type": "qemu", "name": "Legacy PC svg",
                   "symbol": "pc.svg", "properties": {}}),
            json!({"node_id": "legacy-pc-upper", "node_type": "qemu", "name": "Legacy PC upper",
                   "symbol": "PC.SVG", "properties": {}}),
            json!({"node_id": "legacy-pc-png", "node_type": "qemu", "name": "Legacy PC png",
                   "symbol": "pc.png", "properties": {}}),
        ]);
        let project = json!({"topology": {"nodes": nodes, "links": [], "drawings": []}});
        for target in [Target::V22, Target::V3] {
            let mut project = project.clone();
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let exported = project["topology"]["nodes"].as_array().unwrap();
            for node in exported.iter().take(builtin_template_symbols.len()) {
                let symbol = node["symbol"].as_str().unwrap();
                assert!(
                    symbol.starts_with(":/symbols/") && symbol.ends_with(".svg"),
                    "built-in template symbol was not normalised: {symbol}"
                );
                assert!(!symbol.contains(":/symbols/:/"), "{symbol}");
            }
            let by_id = |id: &str| {
                exported
                    .iter()
                    .find(|node| node["node_id"] == id)
                    .unwrap()["symbol"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            };
            assert_eq!(by_id("custom"), ":/symbols/custom_router.svg");
            assert_eq!(by_id("custom-exp"), "custom_router.svg");
            assert_eq!(by_id("uploaded-png"), "custom.png");
            assert_eq!(by_id("uploaded-svg"), "custom.svg");
            assert_eq!(by_id("uploaded-jpg"), "custom.jpg");
            assert_eq!(by_id("dotted"), ":/symbols/custom_1.2.svg");
            assert_eq!(by_id("dotted-dash"), ":/symbols/vyos-1.4.svg");
            assert_eq!(by_id("builtin-ext"), ":/symbols/router.svg");
            assert_eq!(by_id("relative"), ":/symbols/vendor_icon.svg");
            assert_eq!(by_id("gns3"), ":/symbols/firewall.svg");
            assert_eq!(by_id("absolute"), "/opt/gns3/symbols/custom.svg");
            assert_eq!(by_id("empty"), ":/symbols/qemu_guest.svg");
            assert_eq!(by_id("whitespace"), ":/symbols/qemu_guest.svg");
            assert_eq!(
                by_id("windows-backslash"),
                "C:\\GNS3\\symbols\\custom.svg"
            );
            assert_eq!(by_id("windows-slash"), "C:/GNS3/symbols/custom.png");
            assert_eq!(by_id("jpg"), "custom_router.jpg");
            assert_eq!(by_id("relative-path"), "vendor/icons/custom.png");
            assert_eq!(by_id("builtin-casing-svg"), ":/symbols/router.svg");
            assert_eq!(by_id("builtin-casing-upper"), ":/symbols/router.svg");
            assert_eq!(by_id("builtin-pbx-svg"), ":/symbols/PBX.svg");
            assert_eq!(by_id("builtin-pbx-bare"), ":/symbols/PBX.svg");
            assert_eq!(by_id("builtin-pbx-canonical"), ":/symbols/PBX.svg");
            assert_eq!(by_id("builtin-pix-svg"), ":/symbols/PIX_firewall.svg");
            assert_eq!(by_id("builtin-pix-lower"), ":/symbols/PIX_firewall.svg");
            assert_eq!(by_id("custom-stem-png"), "Router.png");
            assert_eq!(by_id("custom-stem-jpg"), "Switch.jpg");
            assert_eq!(by_id("legacy-pc-bare"), ":/symbols/computer.svg");
            assert_eq!(by_id("legacy-pc-svg"), ":/symbols/computer.svg");
            assert_eq!(by_id("legacy-pc-upper"), ":/symbols/computer.svg");
            assert_eq!(by_id("legacy-pc-png"), "pc.png");
        }
    }

    #[test]
    fn builtin_symbol_list_matches_gns3_31_shipped_symbols() {
        let expected = [
            "access_point", "access_server", "asa", "atm_bridge", "atm_switch", "call_manager",
            "client", "client_vm", "cloud", "computer", "docker_guest", "docker", "dslam",
            "edge_label_switch_router", "ethernet_switch", "firewall", "frame_relay_switch",
            "gateway", "hub", "ids", "iosv_l2_virl", "iosv_virl", "ip_phone",
            "label_switch_router", "lightweight_ap", "multilayer_switch", "nat", "optical_router",
            "PBX", "PIX_firewall", "printer", "qemu_guest", "router.awp", "router_firewall",
            "router_netflow", "router", "route_switch_processor", "server", "sip_server", "switch",
            "traceng", "vbox_guest", "vmware_guest", "voice_access_server", "voice_router",
            "vpcs_guest", "wlan_controller",
        ];
        let mut expected = expected.to_vec();
        let mut actual = BUILTIN_SYMBOLS.to_vec();
        expected.sort_unstable();
        actual.sort_unstable();
        assert_eq!(actual, expected);
        assert!(!BUILTIN_SYMBOLS.contains(&"pc"));
        assert_eq!(canonical_builtin_symbol("pc"), Some("computer"));
        assert_eq!(canonical_builtin_symbol("PC"), Some("computer"));
        assert_eq!(canonical_builtin_symbol("PBX"), Some("PBX"));
        assert_eq!(canonical_builtin_symbol("router"), Some("router"));
    }

    #[test]
    fn uploaded_custom_svg_ids_take_precedence_over_builtin_symbol_stems() {
        let custom_symbols: HashSet<String> = [
            "Router.svg",
            "ROUTER.SVG",
            "pbx.svg",
            "PIX_firewall.svg",
            "pc.svg",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let template_symbols = HashMap::from([
            ("app-switch".to_owned(), "ethernet_switch".to_owned()),
            ("app-router-custom".to_owned(), "Router.svg".to_owned()),
            ("app-router-upper".to_owned(), "ROUTER.SVG".to_owned()),
            ("app-pbx-custom".to_owned(), "pbx.svg".to_owned()),
            ("app-pc-custom".to_owned(), "pc.svg".to_owned()),
            ("app-pc-legacy".to_owned(), "pc".to_owned()),
        ]);
        let project = json!({"topology": {"nodes": [
            {"node_id": "router-custom", "node_type": "qemu", "name": "Custom Router",
             "symbol": "Router.svg", "properties": {}},
            {"node_id": "router-upper-custom", "node_type": "qemu", "name": "Custom Upper",
             "symbol": "ROUTER.SVG", "properties": {}},
            {"node_id": "pbx-custom", "node_type": "qemu", "name": "Custom PBX",
             "symbol": "pbx.svg", "properties": {}},
            {"node_id": "pix-custom", "node_type": "qemu", "name": "Custom PIX",
             "symbol": "PIX_firewall.svg", "properties": {}},
            {"node_id": "router-other-case", "node_type": "qemu", "name": "Built-in Other Case",
             "symbol": "router.svg", "properties": {}},
            {"node_id": "pbx-other-case", "node_type": "qemu", "name": "Built-in PBX Other Case",
             "symbol": "Pbx.svg", "properties": {}},
            {"node_id": "template-switch", "node_type": "ethernet_switch", "name": "SW",
             "template_id": "app-switch", "properties": {}},
            {"node_id": "template-router-custom", "node_type": "qemu", "name": "Template Router Custom",
             "template_id": "app-router-custom", "properties": {}},
            {"node_id": "template-router-upper", "node_type": "qemu", "name": "Template Router Upper",
             "template_id": "app-router-upper", "properties": {}},
            {"node_id": "template-pbx-custom", "node_type": "qemu", "name": "Template PBX Custom",
             "template_id": "app-pbx-custom", "properties": {}},
            {"node_id": "template-pc-custom", "node_type": "vpcs", "name": "Template PC Custom",
             "template_id": "app-pc-custom", "properties": {}},
            {"node_id": "template-pc-legacy", "node_type": "vpcs", "name": "Template PC Legacy",
             "template_id": "app-pc-legacy", "properties": {}}
        ], "links": [], "drawings": []}});
        for target in [Target::V22, Target::V3] {
            let mut with_custom = project.clone();
            convert(
                &mut with_custom,
                "11111111-1111-1111-1111-111111111111",
                target,
                &template_symbols,
                &custom_symbols,
            );
            let exported = with_custom["topology"]["nodes"].as_array().unwrap();
            let symbol = |id: &str| {
                exported
                    .iter()
                    .find(|node| node["node_id"] == id)
                    .unwrap()["symbol"]
                    .as_str()
                    .unwrap()
            };
            assert_eq!(symbol("router-custom"), "Router.svg", "{target:?}");
            assert_eq!(symbol("router-upper-custom"), "ROUTER.SVG", "{target:?}");
            assert_eq!(symbol("pbx-custom"), "pbx.svg", "{target:?}");
            assert_eq!(symbol("pix-custom"), "PIX_firewall.svg", "{target:?}");
            assert_eq!(symbol("router-other-case"), ":/symbols/router.svg", "{target:?}");
            assert_eq!(symbol("pbx-other-case"), ":/symbols/PBX.svg", "{target:?}");
            assert_eq!(
                symbol("template-switch"),
                ":/symbols/ethernet_switch.svg",
                "{target:?}"
            );
            assert_eq!(symbol("template-router-custom"), "Router.svg", "{target:?}");
            assert_eq!(symbol("template-router-upper"), "ROUTER.SVG", "{target:?}");
            assert_eq!(symbol("template-pbx-custom"), "pbx.svg", "{target:?}");
            assert_eq!(symbol("template-pc-custom"), "pc.svg", "{target:?}");
            assert_eq!(symbol("template-pc-legacy"), ":/symbols/computer.svg", "{target:?}");

            let mut without_custom = project.clone();
            convert(
                &mut without_custom,
                "11111111-1111-1111-1111-111111111111",
                target,
                &template_symbols,
                &HashSet::new(),
            );
            let exported = without_custom["topology"]["nodes"].as_array().unwrap();
            let symbol = |id: &str| {
                exported
                    .iter()
                    .find(|node| node["node_id"] == id)
                    .unwrap()["symbol"]
                    .as_str()
                    .unwrap()
            };
            assert_eq!(symbol("router-custom"), ":/symbols/router.svg", "{target:?}");
            assert_eq!(symbol("router-upper-custom"), ":/symbols/router.svg", "{target:?}");
            assert_eq!(symbol("pbx-custom"), ":/symbols/PBX.svg", "{target:?}");
            assert_eq!(symbol("pix-custom"), ":/symbols/PIX_firewall.svg", "{target:?}");
            assert_eq!(
                symbol("template-switch"),
                ":/symbols/ethernet_switch.svg",
                "{target:?}"
            );
            assert_eq!(
                symbol("template-router-custom"),
                ":/symbols/router.svg",
                "{target:?}"
            );
            assert_eq!(
                symbol("template-router-upper"),
                ":/symbols/router.svg",
                "{target:?}"
            );
            assert_eq!(
                symbol("template-pbx-custom"),
                ":/symbols/PBX.svg",
                "{target:?}"
            );
            assert_eq!(
                symbol("template-pc-custom"),
                ":/symbols/computer.svg",
                "{target:?}"
            );
            assert_eq!(
                symbol("template-pc-legacy"),
                ":/symbols/computer.svg",
                "{target:?}"
            );
        }
    }

    #[test]
    fn empty_or_whitespace_symbol_uses_template_symbol_fallback() {
        let symbols = HashMap::from([("t-custom".to_owned(), "vendor_router.png".to_owned())]);
        for symbol in ["", "   "] {
            let mut project = json!({"topology": {"nodes": [{
                "node_id": "n1", "node_type": "qemu", "name": "Q",
                "template_id": "t-custom", "symbol": symbol, "properties": {}
            }], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", Target::V3, &symbols, &HashSet::new());
            assert_eq!(
                project["topology"]["nodes"][0]["symbol"],
                "vendor_router.png"
            );
        }
    }

    #[test]
    fn builtin_node_template_symbols_resolve_before_builtin_id_mapping() {
        for target in [Target::V22, Target::V3] {
            let symbols = HashMap::from([
                ("app-nat".to_owned(), "nat".to_owned()),
                ("app-cloud".to_owned(), "   ".to_owned()),
                ("app-hub".to_owned(), "vendor_router.png".to_owned()),
            ]);
            let mut project = json!({"topology": {"nodes": [
                {"node_id": "n1", "node_type": "nat", "name": "NAT",
                 "template_id": "app-nat", "properties": {}},
                {"node_id": "n2", "node_type": "cloud", "name": "Cloud",
                 "template_id": "app-cloud", "properties": {}},
                {"node_id": "n3", "node_type": "ethernet_hub", "name": "Hub",
                 "template_id": "app-hub", "properties": {}}
            ], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &symbols, &HashSet::new());
            let nodes = project["topology"]["nodes"].as_array().unwrap();
            assert_eq!(nodes[0]["template_id"], gns3_builtin_id("nat", target).unwrap());
            assert_eq!(nodes[0]["symbol"], ":/symbols/nat.svg");
            assert_eq!(nodes[1]["template_id"], gns3_builtin_id("cloud", target).unwrap());
            assert_eq!(nodes[1]["symbol"], ":/symbols/cloud.svg");
            assert_eq!(nodes[2]["symbol"], "vendor_router.png");
        }

        for blank in ["", " \t "] {
            let symbols = HashMap::from([("app-nat".to_owned(), blank.to_owned())]);
            let mut project = json!({"topology": {"nodes": [{
                "node_id": "n1", "node_type": "nat", "name": "NAT",
                "template_id": "app-nat", "properties": {}
            }], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", Target::V3, &symbols, &HashSet::new());
            assert_eq!(project["topology"]["nodes"][0]["symbol"], ":/symbols/cloud.svg");
        }
    }

    #[test]
    fn docker_custom_adapters_stay_top_level_through_export_and_import() {
        use crate::api::controller_routes::project_operations::project_api_to_gns3;
        let adapters = json!([{
            "adapter_number": 1,
            "port_name": "eth1",
            "adapter_type": "e1000",
            "mac_address": "00:00:00:00:00:01"
        }]);
        let node = json!({
            "node_id": "d1", "project_id": "p", "node_type": "docker", "name": "D",
            "image": "alpine", "status": "stopped", "x": 0, "y": 0, "z": 1,
            "locked": false, "compute_id": "local", "custom_adapters": adapters,
            "properties": {}
        });
        for target in [Target::V22, Target::V3] {
            let mut project = project_api_to_gns3(
                json!({"name": "lab"}),
                vec![node.clone()],
                vec![],
                vec![],
            );
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let exported = &project["topology"]["nodes"][0];
            assert_eq!(exported["custom_adapters"], adapters, "target {target:?}");
            assert!(
                exported["properties"].get("custom_adapters").is_none(),
                "custom_adapters leaked into properties for {target:?}"
            );
            let imported = import_node(exported, &HashMap::new());
            assert_eq!(imported["custom_adapters"], adapters);
            assert!(imported["properties"].get("custom_adapters").is_none());
        }
    }

    #[test]
    fn legacy_nested_custom_adapters_migrate_for_docker_and_qemu_on_export_and_import() {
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
        for target in [Target::V22, Target::V3] {
            for node_type in ["docker", "qemu"] {
                let base = if node_type == "docker" {
                    json!({"node_id": "n1", "node_type": "docker", "name": "D",
                           "properties": {"image": "alpine"}})
                } else {
                    json!({"node_id": "n1", "node_type": "qemu", "name": "Q",
                           "properties": {"hda_disk_image": "disk.qcow2"}})
                };
                let cases = [
                    ("missing top", None, nested.clone()),
                    ("null top", Some(Value::Null), nested.clone()),
                    ("empty top", Some(json!([])), nested.clone()),
                    ("non-empty top wins", Some(top.clone()), top.clone()),
                ];
                for (label, top_value, expected) in cases {
                    let mut node = base.clone();
                    node["properties"]["custom_adapters"] = nested.clone();
                    if let Some(value) = top_value {
                        node["custom_adapters"] = value;
                    }
                    let mut project = json!({"topology": {
                        "nodes": [node.clone()], "links": [], "drawings": []
                    }});
                    convert(
                        &mut project,
                        "11111111-1111-1111-1111-111111111111",
                        target,
                        &HashMap::new(),
                        &HashSet::new(),
                    );
                    let exported = &project["topology"]["nodes"][0];
                    assert_eq!(
                        exported["custom_adapters"], expected,
                        "{label} export {node_type} {target:?}"
                    );
                    assert!(
                        exported["properties"].get("custom_adapters").is_none(),
                        "{label} exported nested copy for {node_type} {target:?}"
                    );
                    for imported in [
                        import_node(exported, &HashMap::new()),
                        import_node(&node, &HashMap::new()),
                    ] {
                        assert_eq!(
                            imported["custom_adapters"], expected,
                            "{label} import {node_type} {target:?}"
                        );
                        assert!(
                            imported["properties"].get("custom_adapters").is_none(),
                            "{label} imported nested copy for {node_type} {target:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn null_custom_adapters_are_normalized_without_nested_legacy_adapters() {
        for node_type in ["docker", "qemu"] {
            let base_properties = if node_type == "docker" {
                json!({"image": "alpine"})
            } else {
                json!({"hda_disk_image": "disk.qcow2"})
            };
            for nested in [None, Some(json!([]))] {
                let mut properties = base_properties.clone();
                if let Some(nested) = &nested {
                    properties["custom_adapters"] = nested.clone();
                }
                let node = json!({
                    "node_id": "n1", "node_type": node_type, "name": "N",
                    "custom_adapters": null, "properties": properties
                });
                let imported = import_node(&node, &HashMap::new());
                assert!(
                    imported.get("custom_adapters").is_none(),
                    "null import {node_type} nested={nested:?}"
                );
                assert!(
                    imported["properties"].get("custom_adapters").is_none(),
                    "nested import {node_type} nested={nested:?}"
                );
                for target in [Target::V22, Target::V3] {
                    let mut project = json!({"topology": {
                        "nodes": [node.clone()], "links": [], "drawings": []
                    }});
                    convert(
                        &mut project,
                        "11111111-1111-1111-1111-111111111111",
                        target,
                        &HashMap::new(),
                        &HashSet::new(),
                    );
                    let exported = &project["topology"]["nodes"][0];
                    assert!(
                        exported.get("custom_adapters").is_none(),
                        "null export {node_type} nested={nested:?} {target:?}"
                    );
                    assert!(
                        exported["properties"].get("custom_adapters").is_none(),
                        "nested export {node_type} nested={nested:?} {target:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn import_handles_flattened_nodes() {
        let flat = json!({"node_type": "dynamips", "name": "R", "startup_config_content": "hostname R", "properties": {}});
        let node = import_node(&flat, &HashMap::new());
        assert_eq!(node["startup_config"], "hostname R");
        assert!(node.get("startup_config_content").is_none());
        let qemu = import_node(&json!({"node_type": "qemu", "ram": 384, "properties": {}}), &HashMap::new());
        assert_eq!(qemu["memory"], 384);
    }

    #[test]
    fn qemu_ram_tracks_edited_memory_across_import_and_export() {
        let imported = import_node(
            &json!({"node_type": "qemu", "name": "Q", "properties": {"ram": 1024, "hda_disk_image": "router.qcow2"}}),
            &HashMap::new(),
        );
        assert_eq!(imported["properties"]["memory"], 1024);
        assert!(imported["properties"].get("ram").is_none());
        let mut stored = imported;
        stored["properties"]["memory"] = json!(512);
        for target in [Target::V22, Target::V3] {
            let mut project = json!({"topology": {"nodes": [stored.clone()], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let properties = &project["topology"]["nodes"][0]["properties"];
            assert_eq!(properties["ram"], 512);
            assert!(properties.get("memory").is_none());
        }
    }

    #[test]
    fn custom_label_symbol_dimensions_and_port_names_stay_top_level() {
        let mut project = json!({"topology": {"nodes": [{
            "node_id": "i1", "node_type": "iou", "name": "R1",
            "label": {"text": "Core firewall", "x": 120, "y": -40},
            "symbol": ":/symbols/firewall.svg",
            "width": 80, "height": 60,
            "first_port_name": "Gi0", "port_name_format": "Gi0/{0}", "port_segment_size": 4,
            "properties": {"startup_config": "hostname R1"}
        }], "links": [], "drawings": []}});
        convert(&mut project, "11111111-1111-1111-1111-111111111111", Target::V3, &HashMap::new(), &HashSet::new());
        let node = &project["topology"]["nodes"][0];
        assert_eq!(node["label"]["text"], "Core firewall");
        assert_eq!(node["label"]["x"], 120);
        assert_eq!(node["symbol"], ":/symbols/firewall.svg");
        assert_eq!(node["width"], 80);
        assert_eq!(node["height"], 60);
        assert_eq!(node["first_port_name"], "Gi0");
        assert_eq!(node["port_name_format"], "Gi0/{0}");
        assert_eq!(node["port_segment_size"], 4);
        for key in ["label", "symbol", "width", "height", "first_port_name", "port_name_format", "port_segment_size"] {
            assert!(node["properties"].get(key).is_none(), "{key} leaked into properties");
        }

        let imported = import_node(
            &json!({"node_type": "iou", "name": "R1", "properties": {
                "label": {"text": "Core firewall"},
                "symbol": ":/symbols/firewall.svg",
                "width": 80, "height": 60,
                "first_port_name": "Gi0", "port_name_format": "Gi0/{0}", "port_segment_size": 4
            }}),
            &HashMap::new(),
        );
        assert_eq!(imported["label"]["text"], "Core firewall");
        assert_eq!(imported["symbol"], ":/symbols/firewall.svg");
        assert_eq!(imported["width"], 80);
        assert_eq!(imported["height"], 60);
        assert_eq!(imported["first_port_name"], "Gi0");
        assert_eq!(imported["port_name_format"], "Gi0/{0}");
        assert_eq!(imported["port_segment_size"], 4);
    }

    #[test]
    fn iou_config_uses_inline_content_names_and_filters_secrets() {
        for target in [Target::V22, Target::V3] {
            let mut project = json!({"topology": {"nodes": [{
                "node_id": "i1", "node_type": "iou", "name": "R1",
                "properties": {
                    "path": "/images/iou.bin", "ram": 512, "nvram": 384,
                    "ethernet_adapters": 4, "serial_adapters": 1,
                    "startup_config": "hostname R1", "private_config": "enable secret lab",
                    "config_export_password": "iou-secret", "support_nexus_token": "nexus",
                    "stray": true
                }
            }], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let properties = &project["topology"]["nodes"][0]["properties"];
            assert_eq!(properties["startup_config_content"], "hostname R1");
            assert_eq!(properties["private_config_content"], "enable secret lab");
            assert!(properties.get("startup_config").is_none());
            assert!(properties.get("private_config").is_none());
            assert!(properties.get("config_export_password").is_none());
            assert!(properties.get("support_nexus_token").is_none());
            assert!(properties.get("stray").is_none());
            let imported = import_node(&project["topology"]["nodes"][0], &HashMap::new());
            assert_eq!(imported["properties"]["startup_config"], "hostname R1");
            assert_eq!(imported["properties"]["private_config"], "enable secret lab");
            assert!(imported["properties"].get("startup_config_content").is_none());
        }
    }

    #[test]
    fn unknown_node_type_drops_secrets_and_app_only_fields() {
        let mut project = json!({"topology": {"nodes": [{
            "node_id": "u1", "node_type": "traceng", "name": "U",
            "properties": {
                "custom_prop": "kept", "config_export_password": "pw",
                "config_export_username": "user", "support_nexus_flag": "x",
                "nexus_token": "t", "api_key": "k", "password": "p",
                "runtime_hidden": 1, "nullable": null
            }
        }], "links": [], "drawings": []}});
        convert(&mut project, "11111111-1111-1111-1111-111111111111", Target::V3, &HashMap::new(), &HashSet::new());
        let properties = &project["topology"]["nodes"][0]["properties"];
        assert_eq!(properties["custom_prop"], "kept");
        for key in [
            "config_export_password", "config_export_username", "support_nexus_flag",
            "nexus_token", "api_key", "password", "runtime_hidden", "nullable",
        ] {
            assert!(properties.get(key).is_none(), "{key} was exported");
        }
    }

    #[test]
    fn gns3_31_node_metadata_is_not_exported_and_default_password_stays_filtered() {
        let project = json!({"topology": {"nodes": [
            {
                "node_id": "q1", "node_type": "qemu", "name": "Q",
                "properties": {
                    "netmiko_device_type": "cisco_ios", "default_username": "admin",
                    "default_password": "qemu-secret"
                }
            },
            {
                "node_id": "u1", "node_type": "traceng", "name": "U",
                "properties": {
                    "netmiko_device_type": "cisco_ios", "default_username": "admin",
                    "default_password": "unknown-secret"
                }
            }
        ], "links": [], "drawings": []}});
        for target in [Target::V22, Target::V3] {
            let mut project = project.clone();
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let nodes = project["topology"]["nodes"].as_array().unwrap();
            let qemu = &nodes[0]["properties"];
            for key in ["netmiko_device_type", "default_username", "default_password"] {
                assert!(qemu.get(key).is_none(), "{key} leaked for qemu ({target:?})");
            }
            let unknown = &nodes[1]["properties"];
            assert_eq!(unknown["netmiko_device_type"], "cisco_ios");
            assert_eq!(unknown["default_username"], "admin");
            assert!(unknown.get("default_password").is_none());
            assert!(!project.to_string().contains("unknown-secret"));
            assert!(!project.to_string().contains("qemu-secret"));
        }
    }

    #[test]
    fn aux_type_is_v3_only_while_console_vnc_port_is_dropped() {
        for target in [Target::V22, Target::V3] {
            let mut project = json!({"topology": {"nodes": [{
                "node_id": "d1", "node_type": "docker", "name": "D",
                "console_type": "vnc", "console_vnc_port": 5900, "aux_type": "ssh",
                "properties": {"image": "alpine", "console_http_port": 80}
            }], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let node = &project["topology"]["nodes"][0];
            assert_eq!(node["console_type"], "vnc");
            if target == Target::V3 {
                assert_eq!(node["aux_type"], "ssh");
            } else {
                assert!(
                    node.get("aux_type").is_none(),
                    "GNS3 2.2 Node has no aux_type attribute"
                );
            }
            assert_eq!(node["properties"]["image"], "alpine");
            assert!(node.get("console_vnc_port").is_none());
            assert!(node["properties"].get("console_vnc_port").is_none());
            assert!(node["properties"].get("aux_type").is_none());
        }
    }

    #[test]
    fn canonical_iou_and_dynamips_configs_override_stale_gns3_keys() {
        for target in [Target::V22, Target::V3] {
            let mut project = json!({"topology": {"nodes": [
                {
                    "node_id": "i1", "node_type": "iou", "name": "I",
                    "properties": {
                        "startup_config": "hostname R2",
                        "startup_config_content": "hostname R1",
                        "private_config": "enable secret new",
                        "private_config_content": "enable secret old"
                    }
                },
                {
                    "node_id": "d1", "node_type": "dynamips", "name": "D",
                    "properties": {
                        "startup_config": "hostname D2",
                        "startup_config_content": "hostname D1",
                        "private_config": "",
                        "private_config_content": "enable secret stale"
                    }
                }
            ], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let nodes = project["topology"]["nodes"].as_array().unwrap();
            let iou = &nodes[0]["properties"];
            assert_eq!(iou["startup_config_content"], "hostname R2");
            assert_eq!(iou["private_config_content"], "enable secret new");
            assert!(iou.get("startup_config").is_none());
            assert!(iou.get("private_config").is_none());
            let dynamips = &nodes[1]["properties"];
            assert_eq!(dynamips["startup_config_content"], "hostname D2");
            assert!(
                dynamips.get("private_config_content").is_none(),
                "an empty canonical value must drop the stale GNS3 copy"
            );
        }

        let imported = import_node(
            &json!({"node_type": "iou", "name": "I", "properties": {
                "startup_config": "stale-app",
                "startup_config_content": "hostname from-gns3",
                "private_config": "stale-private",
                "private_config_content": "enable secret from-gns3"
            }}),
            &HashMap::new(),
        );
        assert_eq!(imported["properties"]["startup_config"], "hostname from-gns3");
        assert_eq!(imported["properties"]["private_config"], "enable secret from-gns3");
        assert!(imported["properties"].get("startup_config_content").is_none());
        assert!(imported["properties"].get("private_config_content").is_none());

        let flattened = import_node(
            &json!({
                "node_type": "dynamips", "name": "D",
                "startup_config": "stale-app",
                "startup_config_content": "hostname flat"
            }),
            &HashMap::new(),
        );
        assert_eq!(flattened["startup_config"], "hostname flat");
        assert!(flattened.get("startup_config_content").is_none());
    }

    #[test]
    fn link_show_filters_icon_and_markers_follow_gns3_31() {
        let markers = json!({
            "tcp-syn": {
                "bpf": "tcp[tcpflags] & tcp-syn != 0",
                "tag": 7,
                "enabled": true
            }
        });
        let base = json!({"topology": {
            "nodes": [],
            "links": [{
                "link_id": "l1",
                "nodes": [
                    {"node_id": "a", "adapter_number": 0, "port_number": 0},
                    {"node_id": "b", "adapter_number": 0, "port_number": 0}
                ],
                "filters": {},
                "link_style": {},
                "suspend": false,
                "show_filters_icon": false,
                "markers": markers
            }],
            "drawings": []
        }});
        for target in [Target::V22, Target::V3] {
            let mut project = base.clone();
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let link = &project["topology"]["links"][0];
            if target == Target::V3 {
                assert_eq!(link["show_filters_icon"], false);
                assert_eq!(link["markers"], markers);
            } else {
                assert!(link.get("show_filters_icon").is_none());
                assert!(link.get("markers").is_none());
            }
        }
    }

    #[test]
    fn node_tags_follow_gns3_31_without_changing_22() {
        for target in [Target::V22, Target::V3] {
            let mut project = json!({"topology": {"nodes": [{
                "node_id": "i1", "node_type": "iou", "name": "R1",
                "tags": ["vendor:cisco", "core"], "aux_type": "ssh",
                "properties": {}
            }], "links": [], "drawings": []}});
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let node = &project["topology"]["nodes"][0];
            if target == Target::V3 {
                assert_eq!(node["aux_type"], "ssh");
                assert_eq!(node["tags"], json!(["vendor:cisco", "core"]));
            } else {
                assert!(node.get("aux_type").is_none());
                assert!(node.get("tags").is_none());
            }
        }
    }

    #[test]
    fn node_usage_is_kept_only_where_the_edition_schema_defines_it() {
        let usage = "Operator note for this node";
        let shared_usage_types = ["docker", "qemu", "dynamips", "iou"];
        let v3_only_usage_types = [
            "vpcs",
            "ethernet_switch",
            "ethernet_hub",
            "nat",
            "cloud",
            "frame_relay_switch",
            "atm_switch",
        ];
        for target in [Target::V22, Target::V3] {
            for node_type in shared_usage_types.into_iter().chain(v3_only_usage_types) {
                let mut project = json!({"topology": {"nodes": [{
                    "node_id": "n1", "node_type": node_type, "name": "N1",
                    "usage": usage, "properties": {}
                }], "links": [], "drawings": []}});
                convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
                let node = &project["topology"]["nodes"][0];
                assert!(
                    node.get("usage").is_none(),
                    "{node_type} ({target:?}) leaked top-level usage"
                );
                let expected = target == Target::V3 || shared_usage_types.contains(&node_type);
                assert_eq!(
                    node["properties"].get("usage").and_then(Value::as_str),
                    expected.then_some(usage),
                    "{node_type} ({target:?}) usage allowlist mismatch: {}",
                    node["properties"]
                );
            }
        }
    }

    #[test]
    fn mapping_switches_keep_mappings_and_omit_usage_on_22() {
        let mappings = json!([{"name": "0:0", "port": 0}]);
        for node_type in ["frame_relay_switch", "atm_switch"] {
            for target in [Target::V22, Target::V3] {
                let mut project = json!({"topology": {"nodes": [{
                    "node_id": "s1", "node_type": node_type, "name": "SW",
                    "usage": "Switch usage", "properties": {"mappings": mappings.clone()}
                }], "links": [], "drawings": []}});
                convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
                let node = &project["topology"]["nodes"][0];
                assert!(node.get("usage").is_none());
                assert_eq!(node["properties"]["mappings"], mappings);
                if target == Target::V3 {
                    assert_eq!(node["properties"]["usage"], "Switch usage");
                } else {
                    assert!(
                        node["properties"].get("usage").is_none(),
                        "{node_type} leaked usage into a 2.2 export"
                    );
                }
            }
        }
    }

    #[test]
    fn switch_stp_follows_gns3_31() {
        let base = json!({"topology": {"nodes": [{
            "node_id": "s1", "node_type": "ethernet_switch", "name": "SW1",
            "properties": {
                "ports_mapping": [{"name": "eth0", "port_number": 0, "type": "access", "vlan": 1}],
                "stp": true
            }
        }], "links": [], "drawings": []}});
        for target in [Target::V22, Target::V3] {
            let mut project = base.clone();
            convert(&mut project, "11111111-1111-1111-1111-111111111111", target, &HashMap::new(), &HashSet::new());
            let properties = &project["topology"]["nodes"][0]["properties"];
            assert!(properties["ports_mapping"].is_array());
            if target == Target::V3 {
                assert_eq!(properties["stp"], true);
            } else {
                assert!(properties.get("stp").is_none());
            }
        }
    }

    #[test]
    fn qemu_image_fields_stay_covered_by_edition_allowlists() {
        for field in QEMU_IMAGE_FIELDS {
            if *field == "cdrom_image2" {
                assert!(QEMU_V3.contains(&"cdrom2_image"));
                continue;
            }
            if *field == "cdrom2_image" {
                assert!(QEMU_V3.contains(field));
                continue;
            }
            assert!(
                QEMU.contains(field) || QEMU_V3.contains(field),
                "{field} is not in a GNS3 QEMU allowlist"
            );
        }
        for field in [
            "hda_disk_image_backing_file",
            "hdb_disk_image_backing_file",
            "hdc_disk_image_backing_file",
            "hdd_disk_image_backing_file",
            "cdrom_image2",
            "cdrom2_image",
        ] {
            assert!(QEMU_IMAGE_FIELDS.contains(&field), "{field} is not shared");
        }
    }

    #[test]
    fn target_parsing() {
        assert_eq!(Target::parse(None).unwrap(), Target::V22);
        assert_eq!(Target::parse(Some("2.2.61")).unwrap(), Target::V22);
        assert_eq!(Target::parse(Some("3.1")).unwrap(), Target::V3);
        assert!(Target::parse(Some("1.5")).is_err());
    }
}

#[cfg(test)]
mod docker_port_tests {
    use super::*;

    #[test]
    fn docker_endpoints_swap_between_gns3_and_app_numbering() {
        let nodes = vec![json!({"node_id": "d", "node_type": "docker"}), json!({"node_id": "v", "node_type": "vpcs"})];
        let mut links = vec![json!({"nodes": [
            {"node_id": "d", "adapter_number": 3, "port_number": 0},
            {"node_id": "v", "adapter_number": 0, "port_number": 0}]})];
        docker_link_endpoints(&nodes, &mut links);
        assert_eq!(links[0]["nodes"][0]["adapter_number"], 0);
        assert_eq!(links[0]["nodes"][0]["port_number"], 3);
        assert_eq!(links[0]["nodes"][1]["port_number"], 0);
        docker_link_endpoints(&nodes, &mut links);
        assert_eq!(links[0]["nodes"][0]["adapter_number"], 3);
    }
}
