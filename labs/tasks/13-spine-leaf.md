# Lab 13: Spine-leaf fabric with eBGP, an emulated MLAG pair and LACP servers

**Time:** 120 min · **Nodes:** SPINE1, SPINE2, LEAF1-R, LEAF2-R, GW (FRR), LEAF1-OVS, LEAF2-OVS (Open vSwitch), SRV1, SRV2, EXT (Linux)
**Requires:** Docker images `gns3/frr`, `gns3/openvswitch`, `ns-labs/frr-lab`, `ns-labs/services` (the lab script builds the last two).

## Scenario
Two spines (AS 65001/65002) connect two leaf routers (AS 65101/65102) and the edge gateway GW (AS 65200) with numbered /31 links and eBGP (timers 3/9, ECMP). Each leaf is a router plus an Open vSwitch. Both routers answer for the anycast gateway 10.10.0.1 (MAC 00:00:5e:00:01:01) on VLAN 10. SRV1 (10.10.0.11) and SRV2 (10.10.0.12) bond their two NICs with LACP, one to each leaf switch. Open vSwitch has no vendor MLAG, so both switches use the same LACP system-id (02:00:00:aa:00:01) and the two switches are joined by a two-link LACP peer-link. GW masquerades the fabric to EXT (100.64.0.50) and drops new connections from EXT.

## Tasks
1. Start all nodes. On every router run `show bgp summary`: all 12 sessions must be Established (3 on each spine, 2 on each leaf and on GW).
2. On SPINE1 run `show ip route 10.10.0.0/24`, on LEAF1-R `show ip route 0.0.0.0/0`. Explain why both have two next hops and which two commands make that work (`maximum-paths`, `bestpath as-path multipath-relax`).
3. On SRV1 read `/proc/net/bonding/bond0`. Which partner MAC do both members report? On LEAF1-OVS run `ovs-appctl lacp/show eth3` and `ovs-appctl lacp/show peer0`.
4. Ping SRV1 -> SRV2, -> 10.10.0.1 and -> 100.64.0.50. Why is the TTL toward EXT 61? On GW show the NAT counters (`iptables -t nat -L -n -v`).
5. From EXT ping 10.10.0.11. Explain why it fails and find the rule on GW.
6. On LEAF1-OVS run `ovs-ofctl -O OpenFlow13 dump-flows br0`. Ping from SRV1 and watch the counters. Which flows drop spoofed traffic, and what would you add to block ICMP between the servers?
7. Failure tests, with a continuous ping from SRV1 to EXT: (a) `ip link set eth0 down` on SRV2; (b) stop LEAF1-R; (c) stop SPINE1. Describe what each does to the bond, the OVS MAC table (`ovs-appctl fdb/show br0`) and the BGP tables, and how long traffic is lost.
8. Optional: make GW originate only a default route to the leaves and filter the leaf loopbacks with a prefix list.

## Deliverables
- The BGP summary of each router and the ECMP route outputs.
- The bond and LACP outputs from task 3.
- Your explanation of the three failover tests with measured outage times.
- A short answer: what does a real MLAG do that this emulation does not (peer protocol, split horizon, MAC synchronisation)?
