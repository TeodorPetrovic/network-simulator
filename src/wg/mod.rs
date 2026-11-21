//! Encrypted cross-compute link transport: a userspace WireGuard tunnel.
//!
//! GNS3 joins two nodes on different computes with a plain UDP relay between the two uBridge
//! instances. Here the same relay shape is kept, but the datagrams between the computes ride a
//! WireGuard session (Noise IK, ChaCha20-Poly1305) implemented in userspace with `boringtun`, so no
//! root, kernel module or `wg` tooling is needed and the traffic between hosts is encrypted.
//!
//! One [`WgRelay`] per instance owns a UDP socket (the WireGuard endpoint), one session per remote
//! instance, and one *link relay* per cross-compute link endpoint: a loopback UDP socket that plays
//! the role of the link's second uBridge endpoint. Frames from uBridge are wrapped as
//! `IPv4 | proto 97 | key(4) | ethernet frame`, encrypted, and sent to the peer; the peer's relay
//! decrypts them and hands the frame to its own uBridge, selected by the 32-bit tunnel key.

use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::OnceCell;

const IP_HEADER: usize = 20;
const MAX_PACKET: usize = 65_535;
const ETHERIP_PROTO: u8 = 97;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

struct Peer {
    tunn: Tunn,
    endpoint: SocketAddr,
}

struct LinkRelay {
    socket: Arc<UdpSocket>,
    ubridge_port: u16,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct State {
    peers: HashMap<[u8; 32], Peer>,
    links: HashMap<([u8; 32], u32), LinkRelay>,
    next_index: u32,
}

pub struct WgRelay {
    secret: StaticSecret,
    public: PublicKey,
    listen_port: u16,
    socket: Option<Arc<UdpSocket>>,
    state: Mutex<State>,
}

/// Loads the instance's WireGuard identity from `path`, creating it on first use.
fn load_or_create_identity(path: &Path) -> StaticSecret {
    if let Ok(text) = std::fs::read_to_string(path)
        && let Some(bytes) = unhex32(text.trim())
    {
        return StaticSecret::from(bytes);
    }
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(hex(&bytes).as_bytes())
    };
    if let Err(error) = write() {
        tracing::warn!(%error, "could not persist the WireGuard identity; it will change on restart");
    }
    StaticSecret::from(bytes)
}

fn listen_port() -> u16 {
    std::env::var("NETWORK_SIMULATOR_WG_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(51871)
}

static RELAY: OnceCell<Arc<WgRelay>> = OnceCell::const_new();

/// The process-wide relay, started on first use.
pub async fn relay() -> Arc<WgRelay> {
    RELAY
        .get_or_init(|| async {
            let relay = Arc::new(WgRelay::start(
                &crate::image_paths::instance_data_directory().join("wireguard.key"),
                listen_port(),
            ).await);
            relay.spawn_background();
            relay
        })
        .await
        .clone()
}

impl WgRelay {
    async fn start(identity: &Path, port: u16) -> Self {
        let secret = load_or_create_identity(identity);
        let public = PublicKey::from(&secret);
        let socket = match UdpSocket::bind(("0.0.0.0", port)).await {
            Ok(socket) => Some(Arc::new(socket)),
            Err(error) => {
                tracing::warn!(%error, port, "WireGuard UDP port is unavailable; cross-compute links are disabled");
                None
            }
        };
        Self { secret, public, listen_port: port, socket, state: Mutex::new(State::default()) }
    }

    pub fn public_key(&self) -> String {
        hex(self.public.as_bytes())
    }

    pub fn listen_port(&self) -> u16 {
        self.listen_port
    }

    pub fn available(&self) -> bool {
        self.socket.is_some()
    }

    fn spawn_background(self: &Arc<Self>) {
        let Some(socket) = self.socket.clone() else { return };
        let relay = self.clone();
        let receiver = socket.clone();
        tokio::spawn(async move {
            let mut buffer = vec![0u8; MAX_PACKET];
            loop {
                let Ok((length, source)) = receiver.recv_from(&mut buffer).await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                relay.handle_datagram(&buffer[..length], source).await;
            }
        });
        let relay = self.clone();
        tokio::spawn(async move {
            let mut out = vec![0u8; 2048];
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                let mut sends: Vec<(Vec<u8>, SocketAddr)> = Vec::new();
                {
                    let mut state = relay.state.lock().unwrap();
                    for peer in state.peers.values_mut() {
                        if let TunnResult::WriteToNetwork(packet) = peer.tunn.update_timers(&mut out) {
                            sends.push((packet.to_vec(), peer.endpoint));
                        }
                    }
                }
                for (packet, endpoint) in sends {
                    let _ = socket.send_to(&packet, endpoint).await;
                }
            }
        });
    }

    /// Decrypts one datagram from the WireGuard socket and delivers contained frames to uBridge.
    async fn handle_datagram(&self, datagram: &[u8], source: SocketAddr) {
        let mut replies: Vec<(Vec<u8>, SocketAddr)> = Vec::new();
        let mut deliveries: Vec<(Arc<UdpSocket>, u16, Vec<u8>)> = Vec::new();
        {
            let mut state = self.state.lock().unwrap();
            let State { peers, links, .. } = &mut *state;
            let mut keys: Vec<[u8; 32]> = peers
                .iter()
                .filter(|(_, peer)| peer.endpoint.ip() == source.ip())
                .map(|(key, _)| *key)
                .collect();
            keys.extend(peers.keys().filter(|key| !keys.contains(key)).copied().collect::<Vec<_>>());
            let mut out = vec![0u8; MAX_PACKET];
            'peers: for key in keys {
                let Some(peer) = peers.get_mut(&key) else { continue };
                let mut input: &[u8] = datagram;
                loop {
                    match peer.tunn.decapsulate(Some(source.ip()), input, &mut out) {
                        TunnResult::WriteToNetwork(packet) => {
                            replies.push((packet.to_vec(), source));
                            input = &[];
                        }
                        TunnResult::WriteToTunnelV4(packet, _) => {
                            if let Some((tunnel_key, frame)) = parse_inner(packet)
                                && let Some(link) = links.get(&(key, tunnel_key))
                            {
                                deliveries.push((link.socket.clone(), link.ubridge_port, frame.to_vec()));
                            }
                            break 'peers;
                        }
                        TunnResult::WriteToTunnelV6(..) => break 'peers,
                        TunnResult::Done => break 'peers,
                        TunnResult::Err(_) => break,
                    }
                }
            }
        }
        if let Some(socket) = &self.socket {
            for (packet, to) in replies {
                let _ = socket.send_to(&packet, to).await;
            }
        }
        for (socket, port, frame) in deliveries {
            let _ = socket.send_to(&frame, ("127.0.0.1", port)).await;
        }
    }

    fn add_peer(&self, public_key: &str, endpoint: SocketAddr) -> Result<[u8; 32], String> {
        let bytes = unhex32(public_key).ok_or("invalid WireGuard public key")?;
        let mut state = self.state.lock().unwrap();
        state.next_index = state.next_index.wrapping_add(1);
        let index = state.next_index;
        match state.peers.get_mut(&bytes) {
            Some(peer) => peer.endpoint = endpoint,
            None => {
                let tunn = Tunn::new(self.secret.clone(), PublicKey::from(bytes), None, Some(25), index, None);
                state.peers.insert(bytes, Peer { tunn, endpoint });
            }
        }
        Ok(bytes)
    }

    /// Starts the relay for one link endpoint. The relay listens on `relay_port` (the port uBridge
    /// believes its peer endpoint uses) and forwards decrypted frames to uBridge on `ubridge_port`.
    pub async fn add_link(
        self: &Arc<Self>,
        peer_public_key: &str,
        peer_endpoint: SocketAddr,
        tunnel_key: u32,
        relay_port: u16,
        ubridge_port: u16,
    ) -> Result<(), String> {
        let Some(wg_socket) = self.socket.clone() else {
            return Err("the WireGuard UDP port could not be opened on this host".to_owned());
        };
        let peer = self.add_peer(peer_public_key, peer_endpoint)?;
        self.remove_link(peer_public_key, tunnel_key);
        // Start the handshake right away: a restarted side must not wait for the next keepalive
        // before the other end learns about its new session.
        let initiation = {
            let mut out = vec![0u8; 512];
            let mut state = self.state.lock().unwrap();
            state.peers.get_mut(&peer).and_then(|peer| match peer.tunn.format_handshake_initiation(&mut out, false) {
                TunnResult::WriteToNetwork(packet) => Some((packet.to_vec(), peer.endpoint)),
                _ => None,
            })
        };
        if let Some((packet, to)) = initiation {
            let _ = wg_socket.send_to(&packet, to).await;
        }
        let socket = Arc::new(
            UdpSocket::bind(("127.0.0.1", relay_port))
                .await
                .map_err(|error| format!("cannot bind the link relay port {relay_port}: {error}"))?,
        );
        let relay = self.clone();
        let reader = socket.clone();
        let task = tokio::spawn(async move {
            let mut frame = vec![0u8; 16_384];
            let mut out = vec![0u8; MAX_PACKET];
            loop {
                let Ok((length, _)) = reader.recv_from(&mut frame).await else { break };
                let inner = build_inner(tunnel_key, &frame[..length]);
                let send = {
                    let mut state = relay.state.lock().unwrap();
                    state.peers.get_mut(&peer).and_then(|peer| match peer.tunn.encapsulate(&inner, &mut out) {
                        TunnResult::WriteToNetwork(packet) => Some((packet.to_vec(), peer.endpoint)),
                        _ => None,
                    })
                };
                if let Some((packet, to)) = send {
                    let _ = wg_socket.send_to(&packet, to).await;
                }
            }
        });
        self.state
            .lock()
            .unwrap()
            .links
            .insert((peer, tunnel_key), LinkRelay { socket, ubridge_port, task });
        Ok(())
    }

    pub fn remove_link(&self, peer_public_key: &str, tunnel_key: u32) {
        let Some(peer) = unhex32(peer_public_key) else { return };
        if let Some(link) = self.state.lock().unwrap().links.remove(&(peer, tunnel_key)) {
            link.task.abort();
        }
    }
}

fn build_inner(tunnel_key: u32, frame: &[u8]) -> Vec<u8> {
    let payload = 6 + frame.len();
    let total = IP_HEADER + payload;
    let mut packet = Vec::with_capacity(total);
    packet.extend_from_slice(&[0x45, 0, (total >> 8) as u8, total as u8, 0, 0, 0, 0, 64, ETHERIP_PROTO, 0, 0]);
    packet.extend_from_slice(&[10, 255, 0, 1, 10, 255, 0, 2]);
    // EtherIP header (version 3) followed by this relay's tunnel key.
    packet.extend_from_slice(&[0x30, 0x00]);
    packet.extend_from_slice(&tunnel_key.to_be_bytes());
    packet.extend_from_slice(frame);
    packet
}

fn parse_inner(packet: &[u8]) -> Option<(u32, &[u8])> {
    if packet.len() < IP_HEADER + 6 || packet[9] != ETHERIP_PROTO {
        return None;
    }
    let key = u32::from_be_bytes(packet[IP_HEADER + 2..IP_HEADER + 6].try_into().ok()?);
    Some((key, &packet[IP_HEADER + 6..]))
}

/// Deterministic 32-bit tunnel key for a link (both computes must agree on it).
pub fn tunnel_key(link_id: &str) -> u32 {
    let digest = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, link_id.as_bytes());
    u32::from_be_bytes(digest.as_bytes()[..4].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_packet_round_trips_key_and_frame() {
        let frame = [0xaa; 60];
        let packet = build_inner(0xdead_beef, &frame);
        assert_eq!(packet[0] >> 4, 4);
        assert_eq!(u16::from_be_bytes([packet[2], packet[3]]) as usize, packet.len());
        let (key, body) = parse_inner(&packet).unwrap();
        assert_eq!(key, 0xdead_beef);
        assert_eq!(body, frame);
    }

    #[tokio::test]
    async fn two_relays_carry_frames_both_ways_through_an_encrypted_session() {
        let dir = tempfile::TempDir::new().unwrap();
        let a = Arc::new(WgRelay::start(&dir.path().join("a.key"), 0).await);
        let b = Arc::new(WgRelay::start(&dir.path().join("b.key"), 0).await);
        a.spawn_background();
        b.spawn_background();
        let a_port = a.socket.as_ref().unwrap().local_addr().unwrap().port();
        let b_port = b.socket.as_ref().unwrap().local_addr().unwrap().port();
        // Stand-ins for the two uBridge endpoints.
        let ub_a = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let ub_b = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let free = |_: ()| async { UdpSocket::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port() };
        let relay_a = free(()).await;
        let relay_b = free(()).await;
        a.add_link(&b.public_key(), ([127, 0, 0, 1], b_port).into(), 7, relay_a, ub_a.local_addr().unwrap().port()).await.unwrap();
        b.add_link(&a.public_key(), ([127, 0, 0, 1], a_port).into(), 7, relay_b, ub_b.local_addr().unwrap().port()).await.unwrap();
        let frame = vec![0x42u8; 98];
        ub_a.send_to(&frame, ("127.0.0.1", relay_a)).await.unwrap();
        let mut buffer = vec![0u8; 2048];
        let (length, _) = tokio::time::timeout(Duration::from_secs(10), ub_b.recv_from(&mut buffer)).await.expect("frame crosses the tunnel").unwrap();
        assert_eq!(&buffer[..length], frame.as_slice());
        ub_b.send_to(&[0x24u8; 64], ("127.0.0.1", relay_b)).await.unwrap();
        let (length, _) = tokio::time::timeout(Duration::from_secs(10), ub_a.recv_from(&mut buffer)).await.expect("reply crosses the tunnel").unwrap();
        assert_eq!(&buffer[..length], &[0x24u8; 64]);
    }
}
