//! Cross-compute links over WireGuard.
//!
//! A link whose endpoints live on different computes is built from two *halves*, one per compute.
//! Each half is an ordinary uBridge endpoint (node NIO <-> loopback UDP) whose peer is the local
//! [`crate::wg`] relay instead of a second endpoint; the relays of the two computes are joined by an
//! encrypted WireGuard session. This mirrors GNS3's UDP relay between computes, with WireGuard as
//! the transport between hosts.

use super::*;
use std::net::{SocketAddr, ToSocketAddrs};

pub(crate) struct WgPeerInfo {
    pub public_key: String,
    pub host: String,
    pub port: u16,
}

impl WgPeerInfo {
    fn endpoint(&self) -> Result<SocketAddr, ApiError> {
        (self.host.as_str(), self.port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut addresses| addresses.next())
            .ok_or_else(|| ApiError::bad_request(format!("Cannot resolve WireGuard endpoint {}:{}", self.host, self.port)))
    }
}

/// Address of this host as seen when talking to `host` (used as the WireGuard endpoint peers dial).
fn local_ip_towards(host: &str) -> String {
    if let Ok(configured) = std::env::var("NETWORK_SIMULATOR_WG_HOST")
        && !configured.is_empty()
    {
        return configured;
    }
    (host, 9u16)
        .to_socket_addrs()
        .ok()
        .and_then(|mut addresses| addresses.next())
        .and_then(|target| {
            let socket = std::net::UdpSocket::bind(if target.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
            socket.connect(target).ok()?;
            Some(socket.local_addr().ok()?.ip().to_string())
        })
        .unwrap_or_else(|| "127.0.0.1".to_owned())
}

/// WireGuard identity of a compute; `towards` is the host of the compute that will dial it.
async fn wg_peer_info(state: &AppState, compute_id: &str, towards: &str) -> Result<WgPeerInfo, ApiError> {
    if compute_id == "local" {
        let relay = crate::wg::relay().await;
        if !relay.available() {
            return Err(ApiError::conflict("The WireGuard UDP port could not be opened on this host"));
        }
        return Ok(WgPeerInfo {
            public_key: relay.public_key(),
            host: local_ip_towards(towards),
            port: relay.listen_port(),
        });
    }
    let client = remote_compute::RemoteClient::for_compute(state, compute_id).await?;
    let info = client.call(reqwest::Method::GET, "/v3/wireguard", None).await?;
    let stored: String = sqlx::query_scalar("SELECT settings_json FROM controller_settings WHERE singleton = 1")
        .fetch_one(state.store.pool())
        .await?;
    let settings = decode_json(stored)?;
    let host = settings
        .pointer(&format!("/computes/{compute_id}/wg_host"))
        .and_then(Value::as_str)
        .filter(|host| !host.is_empty())
        .unwrap_or(&client.host)
        .to_owned();
    Ok(WgPeerInfo {
        public_key: info["public_key"].as_str().ok_or_else(|| ApiError::new(StatusCode::BAD_GATEWAY, "compute returned no WireGuard key"))?.to_owned(),
        host,
        port: info["listen_port"].as_u64().unwrap_or(51871) as u16,
    })
}

pub(super) async fn get_wireguard() -> Json<Value> {
    let relay = crate::wg::relay().await;
    Json(json!({
        "public_key": relay.public_key(),
        "listen_port": relay.listen_port(),
        "available": relay.available(),
    }))
}

/// Builds the local half of a cross-compute link: reserves the uBridge ports, starts the relay for
/// the endpoint and attaches the node when it is already running. Returns the endpoint record.
pub(crate) async fn create_local_wg_endpoint(
    state: &AppState,
    project_id: &str,
    link_id: &str,
    endpoint: &Value,
    tunnel_key: u32,
    peer: &WgPeerInfo,
) -> Result<Value, ApiError> {
    let peer_endpoint = peer.endpoint()?;
    let mut probe = json!({"nodes": [{
        "node_id": endpoint["node_id"],
        "adapter_number": endpoint["adapter_number"],
        "port_number": endpoint["port_number"],
    }]});
    let runtime_endpoints = link_runtime_endpoints(state.store.pool(), project_id, &probe).await?;
    let runtime_endpoint = runtime_endpoints[0].clone();
    let node_type = runtime_endpoint["node_type"].clone();
    let node_id = runtime_endpoint["node_id"].as_str().unwrap_or_default().to_owned();
    let mut half = probe["nodes"][0].take();
    half["node_type"] = node_type.clone();
    match node_type.as_str() {
        Some("qemu") => {
            let adapter = runtime_endpoint["adapter_number"].as_u64().unwrap_or_default() as u32;
            let (runtime_port, adapter_port) = state.qemu.adapter_udp_port_pair(&node_id, adapter).map_err(runtime_api_error)?;
            half["runtime_adapter_port"] = json!(adapter_port);
            half["runtime_udp_port"] = json!(runtime_port);
        }
        Some("vpcs") => {
            if let (Some(adapter_port), Some(runtime_port)) = (
                state.vpcs.adapter_udp_port(&node_id).await,
                state.vpcs.active_udp_port(&node_id).await,
            ) {
                half["runtime_adapter_port"] = json!(adapter_port);
                half["runtime_udp_port"] = json!(runtime_port);
            }
        }
        _ => {}
    }
    // The second endpoint is virtual: the relay owns that side of the loopback pair.
    let mut pair = json!({
        "link_id": link_id,
        "nodes": [half, {"node_id": "wg-relay", "node_type": "docker", "adapter_number": 0, "port_number": 0}],
    });
    let engine = LinkEngine::new(state.ubridge.clone());
    engine.reserve_pair(&mut pair).await.map_err(runtime_api_error)?;
    let mut local = pair["nodes"][0].take();
    if let Some(object) = local.as_object_mut() {
        object.remove("node_type");
    }
    let ubridge_port = local["runtime_link_port"].as_u64().unwrap_or_default() as u16;
    let relay_port = local["runtime_peer_link_port"].as_u64().unwrap_or_default() as u16;
    let relay = crate::wg::relay().await;
    if let Err(message) = relay.add_link(&peer.public_key, peer_endpoint, tunnel_key, relay_port, ubridge_port).await {
        engine.release_link_ports(&json!({"link_id": link_id, "nodes": [local.clone()]})).await;
        return Err(ApiError::conflict(message));
    }
    local["wg"] = json!({
        "tunnel_key": tunnel_key,
        "peer_public_key": peer.public_key,
        "peer_endpoint": peer_endpoint.to_string(),
    });
    let link = json!({
        "link_id": link_id, "project_id": project_id, "suspend": false, "filters": {},
        "capturing": false, "filter_endpoint_id": local["runtime_endpoint_id"],
        "nodes": [local.clone()],
    });
    if runtime_endpoint_status(state, project_id, &runtime_endpoint).await? != "stopped" {
        if let Err(error) = attach_runtime_link_endpoint(state, project_id, &link, &local, &runtime_endpoint).await {
            relay.remove_link(&peer.public_key, tunnel_key);
            engine.release_link_ports(&link).await;
            return Err(error);
        }
    }
    Ok(local)
}

/// `PUT /v3/projects/{pid}/links/{lid}/wg-endpoint`: creates this compute's half of a cross-compute link.
pub(super) async fn put_wg_endpoint(
    State(state): State<AppState>,
    Path((project_id, link_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let project_id = project_id.to_string();
    let link_id = link_id.to_string();
    let _lock = state.lock_project_operations(&project_id).await;
    ensure_project_exists_pool(state.store.pool(), &project_id).await?;
    if let Some(row) = sqlx::query("SELECT object_json FROM topology_objects WHERE project_id = ? AND kind = 'link' AND object_id = ?")
        .bind(&project_id)
        .bind(&link_id)
        .fetch_optional(state.store.pool())
        .await?
    {
        return Ok(Json(decode_json(row.get::<String, _>("object_json"))?).into_response());
    }
    let peer = WgPeerInfo {
        public_key: body["peer_public_key"].as_str().unwrap_or_default().to_owned(),
        host: body["peer_host"].as_str().unwrap_or_default().to_owned(),
        port: body["peer_port"].as_u64().unwrap_or(0) as u16,
    };
    let tunnel_key = body["tunnel_key"].as_u64().unwrap_or(0) as u32;
    let local = create_local_wg_endpoint(&state, &project_id, &link_id, &body, tunnel_key, &peer).await?;
    let link = json!({
        "link_id": link_id, "project_id": project_id, "link_type": "ethernet", "suspend": false,
        "filters": {}, "link_style": {}, "capturing": false, "capture_file_name": null,
        "capture_file_path": null, "capture_endpoint_id": null, "wireshark": false,
        "wg_half": true, "filter_endpoint_id": local["runtime_endpoint_id"], "nodes": [local],
    });
    create_topology_object(state.clone(), &project_id, "link", "link_id", link).await
}

/// Stops the relays of a link's local endpoints and tells remote computes to drop their half.
pub(crate) async fn teardown_wg_link(state: &AppState, project_id: &str, link: &Value) {
    let relay = crate::wg::relay().await;
    for endpoint in link["nodes"].as_array().into_iter().flatten() {
        if endpoint.get("remote_compute_id").is_some() {
            continue;
        }
        if let (Some(key), Some(tunnel)) = (endpoint["wg"]["peer_public_key"].as_str(), endpoint["wg"]["tunnel_key"].as_u64()) {
            relay.remove_link(key, tunnel as u32);
        }
    }
    for compute_id in link["nodes"].as_array().into_iter().flatten().filter_map(|e| e["remote_compute_id"].as_str()) {
        let result = async {
            let client = remote_compute::RemoteClient::for_compute(state, compute_id).await?;
            client
                .request(reqwest::Method::DELETE, &format!("/v3/projects/{project_id}/links/{}", link["link_id"].as_str().unwrap_or_default()), None)
                .await
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(error = %error.message, %compute_id, "could not remove the remote half of a cross-compute link");
        }
    }
}

/// Starts the relays of every stored cross-compute endpoint (after a restart).
pub(crate) async fn restore_wg_relays(state: &AppState) {
    let rows = match sqlx::query("SELECT object_json FROM topology_objects WHERE kind = 'link'")
        .fetch_all(state.store.pool())
        .await
    {
        Ok(rows) => rows,
        Err(_) => return,
    };
    let relay = crate::wg::relay().await;
    for row in rows {
        let Ok(link) = decode_json(row.get::<String, _>("object_json")) else { continue };
        for endpoint in link["nodes"].as_array().into_iter().flatten() {
            if endpoint.get("remote_compute_id").is_some() {
                continue;
            }
            let (Some(key), Some(address), Some(tunnel)) = (
                endpoint["wg"]["peer_public_key"].as_str(),
                endpoint["wg"]["peer_endpoint"].as_str().and_then(|a| a.parse::<SocketAddr>().ok()),
                endpoint["wg"]["tunnel_key"].as_u64(),
            ) else {
                continue;
            };
            let (Some(relay_port), Some(ubridge_port)) = (
                endpoint["runtime_peer_link_port"].as_u64(),
                endpoint["runtime_link_port"].as_u64(),
            ) else {
                continue;
            };
            if let Err(message) = relay.add_link(key, address, tunnel as u32, relay_port as u16, ubridge_port as u16).await {
                tracing::warn!(%message, "could not restore a cross-compute link relay");
            }
        }
    }
}

/// Creates a link whose endpoints are on different computes (`computes[i]` hosts endpoint `i`).
pub(crate) async fn create_cross_compute_link(
    state: &AppState,
    project_id: &str,
    computes: Vec<String>,
    mut link: Value,
) -> Result<Response, ApiError> {
    let link_id = link["link_id"].as_str().unwrap_or_default().to_owned();
    let key = crate::wg::tunnel_key(&link_id);
    let endpoints: Vec<Value> = link["nodes"].as_array().cloned().unwrap_or_default();
    // Each compute needs the other's identity; the host a peer dials depends on who is dialing.
    let mut infos: Vec<WgPeerInfo> = Vec::new();
    for (index, compute_id) in computes.iter().enumerate() {
        let other = &computes[1 - index];
        let towards = if other == "local" {
            String::new()
        } else {
            RemoteHost::of(state, other).await?
        };
        infos.push(wg_peer_info(state, compute_id, &towards).await?);
    }
    let mut created_remote: Vec<String> = Vec::new();
    let mut stored_nodes: Vec<Value> = Vec::new();
    let mut local_created: Vec<Value> = Vec::new();
    let result: Result<(), ApiError> = async {
        for index in 0..2 {
            let peer = &infos[1 - index];
            let compute_id = &computes[index];
            if compute_id == "local" {
                let local = create_local_wg_endpoint(state, project_id, &link_id, &endpoints[index], key, peer).await?;
                local_created.push(local.clone());
                stored_nodes.push(local);
            } else {
                let client = remote_compute::RemoteClient::for_compute(state, compute_id).await?;
                client.ensure_project(state, project_id).await?;
                client
                    .call(
                        reqwest::Method::PUT,
                        &format!("/v3/projects/{project_id}/links/{link_id}/wg-endpoint"),
                        Some(&json!({
                            "node_id": endpoints[index]["node_id"],
                            "adapter_number": endpoints[index]["adapter_number"],
                            "port_number": endpoints[index]["port_number"],
                            "tunnel_key": key,
                            "peer_public_key": peer.public_key,
                            "peer_host": peer.host,
                            "peer_port": peer.port,
                        })),
                    )
                    .await?;
                created_remote.push(compute_id.clone());
                let mut endpoint = endpoints[index].clone();
                endpoint["remote_compute_id"] = json!(compute_id);
                stored_nodes.push(endpoint);
            }
        }
        Ok(())
    }
    .await;
    if let Err(error) = result {
        let rollback = json!({"link_id": link_id, "nodes": stored_nodes.iter().cloned().chain(created_remote.iter().map(|c| json!({"remote_compute_id": c}))).collect::<Vec<_>>()});
        teardown_wg_link(state, project_id, &rollback).await;
        let engine = LinkEngine::new(state.ubridge.clone());
        for local in &local_created {
            engine.release_link_ports(&json!({"link_id": link_id, "nodes": [local]})).await;
        }
        return Err(error);
    }
    link["nodes"] = json!(stored_nodes);
    link["wg_cross"] = json!(true);
    link["filter_endpoint_id"] = link["nodes"][0]["runtime_endpoint_id"].clone();
    create_topology_object(state.clone(), project_id, "link", "link_id", link).await
}

struct RemoteHost;
impl RemoteHost {
    async fn of(state: &AppState, compute_id: &str) -> Result<String, ApiError> {
        Ok(remote_compute::RemoteClient::for_compute(state, compute_id).await?.host)
    }
}
