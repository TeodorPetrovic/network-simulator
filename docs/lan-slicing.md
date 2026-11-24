# Network slicing of an enterprise LAN (Lab 18, Vežba 14)

A **network slice** at LAN level is a logical partition of one physical switch fabric for a class of users or a class of service, with its own reachability, rate and marking: MGMT (administrators), STAFF, GUEST, IOT (cameras/sensors), VOICE (phones). It is the same intent as VLAN + ACL + QoS, expressed as one object. Here it is implemented with OpenFlow rules on Open vSwitch and managed from Flowdeck's **Slices** page (or `slices` in a `flowdeck/v1` JSON bundle).

## Lab 18

Flat L2 (`/16` hosts, no VLANs, no router), three Open vSwitch nodes (OVS-ACC1, OVS-ACC2, OVS-CORE), eleven hosts, FLOWDECK. Addresses: MGMT 10.10.99.0/24, STAFF 10.10.10.0/24, GUEST 10.10.20.0/24, IOT 10.10.30.0/24, VOICE 10.10.40.0/24, SERVERS 10.10.50.0/24 (WEB .21, DB .31, NVR .41, PBX .51), INTERNET = EXT 203.0.113.10. Start state: NORMAL forwarding, everything reaches everything.

Slices are enforced on the **access** switches, where traffic enters the LAN. Match is on source CIDR (`ip_src`); a slice denies by default and lists its services, replies are allowed statelessly (reverse flows), a slice may rate-limit (OpenFlow meter) and mark DSCP.

Management lock-out: because a slice denies everything it does not list, the MGMT slice includes a service for the switch management ports (tcp 22, 6640, 6653 inside 10.10.99.0/24). Without it Flowdeck loses its OpenFlow/OVSDB path to the access switches. Flowdeck's Safe Sync warns about this before applying (`management_path_blocked`); its auto-rollback timer cannot repair a cut management path, only data-plane mistakes.

Proof: `python3 docs/vezbe/vezba-14/test/run-test.py` (Docker, real `flowdeck:latest`). 5G analogy: the same mechanism with `kind: "5g"` slices is Lab 17 (`docs/5g-slicing.md`).
