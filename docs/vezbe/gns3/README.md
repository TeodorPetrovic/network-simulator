# Vežba 12 and Vežba 14 in real GNS3

> **Vežba 12:** the PDF now builds the topology by hand (with a `webterm` node for the web UI).
> `Vezba-12.gns3project` is the older topology without webterm; the PDF no longer uses it.

Nothing to build and nothing to type: import the project, then paste the blocks from `komande/`.

## Classroom steps

1. GNS3: **File → Import portable project** → `Vezba-12.gns3project` or `Vezba-14.gns3project` (Docker images are pulled when missing; the GNS3 VM / server needs internet for that).
2. Press **Start all** and open the switch consoles.
3. Paste each switch's block: `komande/vezba-12/OVS1.sh`, `OVS2.sh`, `OVS3.sh` — or `komande/vezba-14/OVS-ACC1.sh`, `OVS-ACC2.sh`, `OVS-CORE.sh` (the whole file, into the console of the node with the same name).
4. **Vežba 12 only:** after all three blocks, right-click the **OVS2–OVS3** cable → **Reset all filters**, then wait about 30 seconds (RSTP). The project ships this cable blocked by a packet filter.
5. Open the **FLOWDECK** console (web UI) and add the switches as the exercise says: **Add switch → Over the network** (name, IP, bridge `main-net`) and, in Vežba 12, **Settings → Scan network now** (`10.0.0.0/24`). Management ranges: `10.0.0.0/24` (Vežba 12), `10.10.99.0/24` (Vežba 14).

## Good to know

- Hosts are ready after **Start all** (address and services come from the project). Their blocks in `komande/` do the same by hand: use them to restart a service, or on a host you added yourself.
- A **restarted switch** loses its management address, the OVSDB listener setup and the relay: paste its block again.
- Vežba 12: do not unblock the OVS2–OVS3 cable before all three switches run RSTP (the pasted blocks enable it), otherwise the loop causes a broadcast storm. GNS3 (2.2 and 3.x) ignores a link's saved *suspended* state on project open, which is why the cable is blocked with a *frequency drop* filter instead. A project imported from an older file has the cable active: suspend it **before** Start all.
- Flowdeck scans its own network automatically every 60 s (on by default), so switches appear by themselves unless *Settings → Scan the network automatically* is turned off. Both exercises turn it off first.
- Flowdeck 0.2.0 limits the exercises work around: switch *Edit* cannot save (no rename); changing the field of a flow-editor match row keeps an extra empty row (remove it with ✕); the slice switch *Allow ICMP / ND* leaves permanent drift (use an ICMP service instead); an exported bundle with DSCP marking cannot be imported back; *Save & Sync* and import with *Apply* skip the safety warnings and the rollback.
- Every block sets MTU 1500. Some uBridge versions create node interfaces with MTU 65521, and then TCP transfers stall.
- Management addresses: Vežba 12 switches `10.0.0.251–253`, FLOWDECK `10.0.0.2`; Vežba 14 switches `10.10.99.251–253`, FLOWDECK `10.10.99.2`.

## Files

| File | What it is |
|------|------------|
| `Vezba-12.gns3project`, `Vezba-14.gns3project` | Portable projects (GNS3 2.2 format, also opens in 3.x) |
| `flowdeck.gns3a` | Appliance: `masofino/flowdeck:0.2.0` (web UI on HTTP console :3095, `/data` volume) |
| `lab-host.gns3a` | Appliance: `masofino/lab-host:1.0` (Alpine shell with ip, curl, nc, iperf3, tcpdump, httpd, socat) |
| `komande/<exercise>/<NODE>.sh` | One paste block per node |
| `test/run-gns3-test.py` | Imports a project into a running gns3-server, pastes the blocks and checks Flowdeck and TCP |
| `test/lab.mjs`, `test/ui.mjs` | Harness of the full exercise walkthroughs (`../vezba-12/test`, `../vezba-14/test`) |

The switches are the stock GNS3 **Open vSwitch** appliance (`gns3/openvswitch`). The projects do not need the appliance files; they are for building a topology of your own.
