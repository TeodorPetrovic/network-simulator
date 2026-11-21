# Plan: next GNS3 3.1 parity work (2026-11-21)

Reference: `~/.cache/gns3-server-3.1`. Out of scope: VMware, VirtualBox.

## Deprecated in GNS3 3.1 — do NOT implement
- VMware / VirtualBox nodes and compute routes (`deprecated=True`)
- GNS3 VM (`/gns3vm`, deprecated router)
- Compute proxy `/computes/{id}/{emulator}/{path}` (deprecated): skip
- `/debug` page, project creation with an explicit `path`, VPCS legacy option
- QEMU `-no-kvm/-no-hax`, `ide-drive`: keep our modern device args

## Add (new in 3.1.0a6/a7, not yet in our port)
- Forbid deleting templates/images still used by projects (list all projects)
- Open projects with missing images in degraded state instead of failing
- Docker link carrier / interface status
- IOL as Docker node (iol-runner), IOL-style names, 4-port adapters
- Marker replay via sharkd (range/frames/detail), `link=` filter
- Docker image sync from controller to computes (relevant only with remote computes)

## Workstreams (each: GNS3 source first, tests, own commit)
1. Snapshots with real data (qcow2 overlays, node files, startup-configs) + restore
2. Duplicate node/project with disk overlay + config copy
3. Image catalog: `images/install|sync|sync/jobs|compatibility(/catalog)`; restore missing Dynamips templates
4. Delete-in-use guard + degraded project open
5. Marker API (definitions, markers, replay, `marker.match`)
6. Remote compute (connect, docker images/pull, auto_idlepc) — no proxy
7. Switch types: ATM switch, Frame Relay switch (compute + controller + UI); IOU/IOL completion
8. QEMU: `custom_adapters`/per-adapter `mac_address`, `config.zip`, `qemu_path` per node
9. Links: `iface`, wireshark restart, web-wireshark WS, Docker carrier
10. Settings validation + secret masking, ACL endpoint catalog (images/templates), `console/vnc` WS, `appliances/{id}/version`

Rules: Luna medium for code agents, shared `CARGO_TARGET_DIR`, `bun` for frontend, clean target dirs after, never touch the live service on :3080 (use isolated instances on other ports).
