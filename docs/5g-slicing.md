# 5G network slicing on the transport (and a 6G outlook)

This note is the background for [Lab 17](../labs/17-5g-slicing-start.mjs): an **emulated** 5G user-plane
transport, not a 5G core. The radio is `tc netem`. The N3 user plane is **GTP-U-like UDP/2152** with
**DSCP** set per slice. OpenFlow on two OVS switches (Flowdeck) enforces isolation, QoS and URLLC
path failover. A real 5GC (Open5GS + UERANSIM) is an optional heavier extension, not required.

Primary specs: 3GPP **TS 23.501** (architecture, slicing, QoS), **TS 23.003** (S-NSSAI encoding),
**TS 29.281** (GTP-U), **TS 29.244** (PFCP / N4). SST numbers below follow TS 23.501 Table 5.15.2.2-1.

## S-NSSAI

A slice is identified by an **S-NSSAI** (Single Network Slice Selection Assistance Information):

| Field | Size | Role |
| --- | --- | --- |
| **SST** (Slice/Service Type) | 8 bits | Kind of slice. Standardised values roam across PLMNs. |
| **SD** (Slice Differentiator) | 24 bits, optional | Distinguishes several slices with the same SST (two enterprise eMBB tenants, …). |

SST + optional SD is at most 32 bits. An **NSSAI** is a *set* of S-NSSAIs (up to eight per UE
registration). Each **PDU session** is bound to **exactly one** S-NSSAI plus a DNN.

Standardised SST values used in this lab:

| SST | 3GPP name | Common name | What it is for |
| --- | --- | --- | --- |
| 1 | eMBB | enhanced Mobile Broadband | Throughput: video, general data, AR/VR. |
| 2 | URLLC | Ultra-Reliable Low-Latency | Industrial control, discrete automation, some V2X. |
| 3 | MIoT | mMTC / massive IoT | Huge numbers of small, often sleepy devices. |

Later releases add SST 4 V2X, 5 HMTC, and further operator-specific SST ≥ 128. This lab stops at 1–3.

The UE sends a **Requested NSSAI** at registration. The AMF, with the NSSF and the UDM subscription,
returns an **Allowed NSSAI**. URSP rules (from the PCF) then map applications onto an S-NSSAI+DNN.
The SMF of that slice picks a **UPF**. The gNB learns the S-NSSAI per PDU session over **N2** (NGAP)
and can apply slice-aware radio scheduling. None of that control plane runs in Lab 17; the lab
hard-wires “this UE is this S-NSSAI” and studies the **transport** between gNB and UPF.

## User plane: UPF per slice, N2/N3/N4/N6, GTP-U

```
 UE  --(Uu)--  gNB  --N3 GTP-U--  UPF  --N6--  DN
                 |                 |
                 N2 NGAP           N4 PFCP
                 |                 |
                AMF               SMF
```

| Interface | Between | Plane | What actually moves |
| --- | --- | --- | --- |
| **N2** | gNB ↔ AMF | Control | NGAP over SCTP. Slice IDs, PDU session setup, Allowed NSSAI. |
| **N3** | gNB ↔ UPF | User | **GTP-U** (TS 29.281) over **UDP port 2152**. Outer IP is gNB N3 ↔ UPF N3; inner is the PDU. |
| **N4** | SMF ↔ UPF | Control | PFCP. SMF installs PDR/FAR/QER/URR so the UPF knows which TEID, which N6, which rate. |
| **N6** | UPF ↔ DN | User | Plain IP (or Ethernet) toward the data network. No GTP. |

**UPF-per-slice** is the usual isolation pattern: one UPF (or UPF anycast set) per S-NSSAI, so eMBB
video never shares a TEID space, N4 session, or N6 VRF with URLLC. SMF can still chain UPFs (ULCL,
branching) inside one slice; this lab uses one UPF per slice plus a second URLLC UPF for failover.

GTP-U in one line: outer IPv4/IPv6 + **UDP/2152** + GTP-U header (TEID, next-ext) + inner IP. The
transport network only sees the **outer** header. Lab 17 does not build a GTP stack. The gNB node
**routes** the PDU, sets **DSCP on the outer IP**, and the UEs/UPFs speak **UDP/2152** (iperf3) as
the N3 user-plane port. That is enough for OpenFlow to match the same fields a real N3 router would
match (DSCP, 5-tuple, UPF address). Inner TEID isolation is a UPF/N4 job, not a transport job.

## How slices show up on the transport

The RAN and core already know the S-NSSAI. The packet on N3/N6/backhaul does not carry an S-NSSAI
IE. Operators map the slice onto something the underlay can classify:

| Signal | How | This lab |
| --- | --- | --- |
| **UPF address** | Each slice’s N3 destination is a different UPF IP. The outer `dst` *is* the slice. | eMBB `10.17.0.21`, URLLC `10.17.0.22` (backup `.23`), mMTC `10.17.0.24`. |
| **DSCP / PHB** | SMF/gNB copy 5QI into DSCP on the outer header (operator matrix). Underlay queues on PHB. | eMBB **10** (AF11), URLLC **46** (EF), mMTC **8** (CS1). |
| **VLAN / S-VLAN** | N3 sub-interface per slice, or QinQ in the metro. Hard isolation, easy ACLs. | Not used (one L2 fabric + OpenFlow). Easy to add as `mod_vlan_vid`. |
| **MPLS / SR / FlexE** | TE path or a TDM-like slot per slice. | Out of scope (no MPLS in the OVS lab image). |

Lab 17 classifies on **DSCP + UPF / DN destination**. That is the combination a metro router or an
OpenFlow leaf would use when the GTP TEID is not parsed.

gNB policy routing (emulating “SMF picked this UPF”) already sends each UE to the right next hop.
OpenFlow is the **enforcement**: a mis-sent packet (wrong UPF, cross-slice) is dropped even if the
gNB is wrong.

## QoS: 5QI, GBR / non-GBR, AMBR → meters, queues, groups

A **QoS flow** is the 5G unit of forwarding treatment, labelled by a **5QI**. TS 23.501 §5.7:

| Kind | Resource type | Rate parameters | Typical 5QI | Slice in this lab |
| --- | --- | --- | --- | --- |
| Non-GBR | No reserved bit rate | **Session-AMBR**, **UE-AMBR** (and UE-Slice-MBR) cap the aggregate | 5 (IMS signalling), 6–9 (data; **9** is the usual default internet) | eMBB (5QI 9-ish), mMTC (5QI 9, tiny AMBR) |
| GBR | Guaranteed flow bit rate | **GFBR** / **MFBR** per flow; AMBR does **not** apply | 1–4 (voice/video), | — |
| Delay-critical GBR | GBR + tiny PDB | GFBR/MFBR + packet-error budget | **82–87** (discrete automation, PDB 5–20 ms) | URLLC (5QI 82-ish) |

**PDB** (Packet Delay Budget) and **PER** (Packet Error Rate) are the other 5QI columns. URLLC 5QI 82
is in the 10 ms / 10⁻⁴ class; eMBB 5QI 9 is 300 ms / 10⁻⁶ and expects no reservation.

How that lands on Open vSwitch / Flowdeck:

| 5G knob | OpenFlow object | Lab 17 scenario |
| --- | --- | --- |
| Isolation (only this UPF) | Flows: match `ip_dscp` + `nw_dst`, miss **drop** | (a) isolation |
| Session-AMBR / UE-AMBR | **Meter** (`kbps`, band `drop`) on the slice’s flows | (b) eMBB 50 Mbit, mMTC 2 Mbit |
| 5QI priority / PDB | **Queue** + `set_queue` (linux-htb). Lower queue id = treated first when the uplink is busy. | (b) URLLC queue 0, mMTC queue 2 |
| GFBR (floor) | Queue `min-rate` | Optional HTB on AGG→CORE; meters are what the test measures |
| Path redundancy | **Group** `select` (hash) or `ff` (`watch_port`) | (c) URLLC primary UPF + backup UPF |

Meter action must come **before** `output` / `NORMAL` / `group` in the same flow (OpenFlow 1.3).
Groups must exist before flows that reference them. Sync from Flowdeck **replaces** the flow table:
keep a `priority=0` miss rule (`NORMAL` on AGG while you experiment, `drop` on CORE once isolation
is on) so in-band management and ARP do not vanish.

DSCP values used here are a teaching matrix, not a GSMA mandate:

| Slice | SST | 5QI (teaching) | DSCP | PHB | Meter | Queue |
| --- | --- | --- | --- | --- | --- | --- |
| eMBB | 1 | 9 non-GBR | 10 | AF11 | 50 Mbit | 1 |
| URLLC | 2 | 82 delay-critical GBR | 46 | EF | none | 0 (highest) |
| mMTC | 3 | 9 non-GBR, small AMBR | 8 | CS1 | 2 Mbit | 2 (lowest) |

## Lab mapping (addresses)

Documented in the lab README as well. One L2 fabric `10.17.0.0/24` is N3/transport; three /24s are
the emulated radio; `10.17.30.0/24` is N6.

| Node | Role | Address |
| --- | --- | --- |
| UE-eMBB | SST 1 | 10.17.11.11/24 → GNB .1 |
| UE-URLLC | SST 2 | 10.17.12.12/24 → GNB .1 |
| UE-mMTC | SST 3 | 10.17.13.13/24 → GNB .1 |
| GNB | radio + N3 | RAN .1 on eth0/1/2, N3 **10.17.0.10/24** |
| FLOWDECK | controller | **10.17.0.2/24** on OVS-AGG |
| OVS-AGG | leaf | students: **10.17.0.251/24** on `main-net` |
| OVS-CORE | spine / UPF leaf | students: **10.17.0.252/24** on `main-net` |
| UPF-eMBB | N3 .21, N6 .21 | 10.17.0.21, 10.17.30.21 |
| UPF-URLLC | N3 .22, N6 .22 | 10.17.0.22, 10.17.30.22 |
| UPF-URLLC-2 | backup N3 .23 | 10.17.0.23, 10.17.30.23 |
| UPF-mMTC | N3 .24, N6 .24 | 10.17.0.24, 10.17.30.24 |
| DN | data network | 10.17.30.10 |

Fixed MACs `02:17:00:00:00:xx` on N3 ports so the failover bundle can rewrite `dl_dst` without
discovering MACs first.

Start state of both OVS nodes is the appliance default: every `ethN` in `br0`, **NORMAL** L2, no
RSTP, no OpenFlow policy. There is **no switch-switch loop** (single AGG–CORE link), so Start all
is safe. Scenarios live in `docs/5g-slicing/json/` and are applied with Flowdeck Import or
`ovs-ofctl` (see `docs/5g-slicing/README.md`).

## 6G outlook (short)

ITU-R **IMT-2030** (Recommendation M.2160) is the radio-generation framework the industry calls 6G.
Relative to 5G slicing, the pieces that matter for a transport lab:

- **Native slicing / slice-as-a-service.** 5G bolted slices onto a shared core. 6G studies treat a
  slice as a first-class product: an API to request isolation, a PDB, a sensing quota, not only a
  5QI. The underlay is expected to expose programmable isolation (VLAN/DSCP today; likely
  intent-based TE / NPU pipelines tomorrow). OpenFlow meters+groups are a *toy* version of that
  intent.
- **AI-native RAN and core.** Scheduling, slice admission and anomaly isolation are planned as
  closed-loop ML, not static 5QI tables. A controller like Flowdeck is the place that loop would
  write (desired state in, drift out).
- **Sub-THz and extra-wide channels.** New bands (roughly 100 GHz–1 THz, plus the 7–24 GHz “upper
  mid-band”) change the radio, not the N3 header. The transport still has to carry a fatter eMBB
  slice and a tighter URLLC PDB.
- **Integrated sensing and communication (ISAC).** The same waveform radar-senses the environment.
  That is a new *slice type* (sensing as a service) with its own latency/isolation, not a new GTP
  port. A 6G lab would add a fourth S-NSSAI and another UPF; the OpenFlow pattern does not change.
- **NTN and multi-access.** Satellites and non-3GPP access join the same slice. Failover groups
  (scenario c) are the 5G-era cousin of “this PDU session has two N3 paths”.

None of this is implemented in Lab 17. The point of the section is: the three OpenFlow mechanisms
used here (match/drop, meter/queue, group) are the same *kinds* of knobs 6G still needs, just
pushed further into intent and sensing.

## Optional real core (not required)

To replace the emulated gNB/UPF with a real 5GC:

- **Open5GS** — AMF, SMF, UPF, NRF, NSSF, … Configurable S-NSSAI and multiple UPFs.
- **UERANSIM** — simulated NR UE + gNB that speak real NAS/NGAP/GTP-U toward Open5GS.

Two public recipes:

- [s5uishida/open5gs_5gc_ueransim_snssai_upf_sample_config](https://github.com/s5uishida/open5gs_5gc_ueransim_snssai_upf_sample_config)
  — one host, several S-NSSAI, UPF per slice, UERANSIM. Closest to this lab’s topology.
- [niloysh.github.io/open5gs-k8s](https://niloysh.github.io/open5gs-k8s) — Open5GS on Kubernetes,
  with slicing examples. Heavier (images, CNI, NodePorts).

Those stacks pull their own images (MongoDB, Open5GS, UERANSIM) and need more RAM than the
`ns-labs/services` + `gns3/openvswitch` + `flowdeck:latest` set Lab 17 uses. They are an extension
*after* the transport scenarios work, not a dependency of `bun scripts/labs.mjs verify 17`.
