use super::*;

pub(super) fn default_nat_interface() -> String {
    std::env::var("NETWORK_SIMULATOR_NAT_INTERFACE").unwrap_or_else(|_| "virbr0".to_owned())
}

fn nat_port(interface: String) -> Value {
    json!({"name":"nat0","port_number":0,"type":"ethernet","interface":interface})
}

pub(super) fn normalize_nat_ports(
    object: &mut serde_json::Map<String, Value>,
    mapping: Option<Value>,
) -> Result<Vec<Value>, String> {
    let default = default_nat_interface();
    let interface = mapping
        .as_ref()
        .and_then(Value::as_array)
        .and_then(|ports| ports.first())
        .and_then(|port| port.get("interface"))
        .and_then(Value::as_str)
        .or_else(|| object.get("nat_interface").and_then(Value::as_str))
        .unwrap_or(&default);
    let interface = safe_interface_name(Some(interface))?;
    Ok(vec![nat_port(interface)])
}

/// Normalize only an explicit NAT interface. Unlike [`normalize_nat_ports`],
/// an omitted or empty mapping/interface stays unresolved instead of falling
/// back to the controller host's configured NAT interface.
pub(super) fn normalize_explicit_nat_ports(
    object: &serde_json::Map<String, Value>,
    mapping: Option<Value>,
) -> Result<Vec<Value>, String> {
    let explicit_mapping = mapping
        .as_ref()
        .and_then(Value::as_array)
        .filter(|ports| !ports.is_empty());
    let interface = if let Some(ports) = explicit_mapping {
        let interface = ports
            .first()
            .and_then(|port| port.get("interface"))
            .and_then(Value::as_str);
        safe_interface_name(interface)?
    } else {
        match object.get("nat_interface") {
            Some(Value::String(interface)) => safe_interface_name(Some(interface))?,
            Some(Value::Null) | None => return Ok(Vec::new()),
            Some(_) => return Err("A host interface name is required".to_owned()),
        }
    };
    Ok(vec![nat_port(interface)])
}
