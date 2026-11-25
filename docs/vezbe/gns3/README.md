# Vežba 12 and Vežba 14 in real GNS3

Flowdeck `masofino/flowdeck:0.3.0`. Both PDFs build the topology by hand and open Flowdeck from a
`webterm` node inside the lab.

The two `.gns3project` files are the same topologies, ready made (a shortcut for the teacher): import,
**Start all**, then paste the blocks. In Vežba 12, add the ninth cable **OVS2 eth2 – OVS3 eth2** after
all three switch blocks, then wait about 30 seconds (RSTP).

## Classroom steps

1. Add the devices and cables as in the PDF (or **File → Import portable project**; Docker images are
   pulled when missing, so the GNS3 VM / server needs internet).
2. Press **Start all** and open the switch consoles.
3. Paste each node's block from `komande/vezba-12/` or `komande/vezba-14/` (the whole file, into the
   console of the node with the same name).
4. Open **WEBTERM** and browse to Flowdeck (`http://10.0.0.2:3095` in Vežba 12,
   `http://10.10.99.2:3095` in Vežba 14), then add the switches as the exercise says: **Add switch →
   Over the network** (name, IP, bridge `main-net`) and, in Vežba 12, **Settings → Scan network now**
   (`10.0.0.0/24`). Management ranges: `10.0.0.0/24` (Vežba 12), `10.10.99.0/24` (Vežba 14).
5. JSON import happens in the WEBTERM browser: the `WEB-json.sh` block publishes the files on WEB and
   students paste their content into the **Bundle** box.

## Good to know

- A **restarted switch** loses its management address, the OVSDB listener setup and (OVS1 in Vežba 12)
  the relay: paste its block again.
- Vežba 12: do not close the triangle before all three switches run RSTP (the pasted blocks enable
  it), otherwise the loop causes a broadcast storm.
- Automatic network scan is off by default; switches appear only after a scan or Add switch.
- Deleting a flow also removes it from the switch (**Apply to switch now** in the dialog, off for the
  table-miss).
- Flowdeck limit the exercises work around: *Save & Sync* and import with *Apply* skip the safety
  warnings and the rollback.
- Every block sets MTU 1500. Some uBridge versions create node interfaces with MTU 65521, and then TCP
  transfers stall.
- Management addresses: Vežba 12 switches `10.0.0.251–253`, FLOWDECK `10.0.0.2`, WEBTERM `10.0.0.5`;
  Vežba 14 switches `10.10.99.251–253`, FLOWDECK `10.10.99.2`, WEBTERM `10.10.99.5`.

## Files

| File | What it is |
|------|------------|
| `Vezba-12.gns3project`, `Vezba-14.gns3project` | Portable projects (GNS3 2.2 format, also opens in 3.x) |
| `flowdeck.gns3a` | Appliance: `masofino/flowdeck:0.3.0` (web UI on HTTP console :3095, `/data` volume) |
| `lab-host.gns3a` | Appliance: `masofino/lab-host:1.0` (Alpine shell with ip, curl, nc, iperf3, tcpdump, httpd, socat) |
| `komande/<exercise>/<NODE>.sh` | One paste block per node |
| `test/run-gns3-test.py <server URL>` | Imports a project into a running gns3-server, pastes the blocks and checks Flowdeck and TCP |
| `test/lab.mjs`, `test/ui.mjs` | Harness of the full exercise walkthroughs (`../vezba-12/test`, `../vezba-14/test`) |

The switches are the stock GNS3 **Open vSwitch** appliance (`gns3/openvswitch`). The projects do not need the appliance files; they are for building a topology of your own.
