# Cross-compute links over WireGuard

## How GNS3 3.1 does it
`gns3server/controller/udp_link.py`: a link whose endpoints are on different computes allocates a UDP
port on each compute and adds a UDP NIO to each node's uBridge, pointing at the other compute's host
and port (a plain, unencrypted UDP relay between the two uBridge instances). 3.1 can optionally build a
kernel VXLAN device per endpoint instead (`enable_vxlan_cross_compute`), falling back to the relay.

## What this port does
Same shape as the GNS3 relay, with WireGuard as the transport between hosts:

```
node NIO <-> uBridge <-> 127.0.0.1:UDP <-> wg relay ==WireGuard/UDP==> wg relay <-> 127.0.0.1:UDP <-> uBridge <-> node NIO
```

* Each instance has a persistent WireGuard identity (`<data dir>/wireguard.key`, mode 0600) and one UDP
  listen port (`NETWORK_SIMULATOR_WG_PORT`, default 51871). `GET /v3/wireguard` returns the public key.
* The tunnel is implemented in userspace (`boringtun`, `src/wg/mod.rs`): no root, no kernel module, no
  `wg` tools. Ethernet frames are wrapped as `IPv4 | proto 97 | 32-bit link key | frame`; one session
  per pair of computes carries every link between them.
* A link between two computes is built from two halves (`src/api/wg_links.rs`). The controller reserves
  the ports of the local half, asks the remote instance for its half with
  `PUT /v3/projects/{id}/links/{id}/wg-endpoint` (remote stores a one-endpoint link), and gives each side
  the other's public key and endpoint. Links between nodes on the same compute stay plain links.
* Halves survive restarts: relays are restored from the stored links and a handshake is started at once.

## Requirements and limits
* The WireGuard UDP port must be reachable between the computes (the controller auto-detects the address
  a peer should dial; override with `NETWORK_SIMULATOR_WG_HOST` on the controller or `wg_host` on a compute).
* Wrapped frames are ~40 bytes larger than the payload; paths with a 1500-byte MTU fragment full-size frames.
* Link filters, suspend and packet capture are not available on cross-compute links yet.
