# Vežba 14 tests

```
python3 run-test.py          # Lab 18 docker topology, every <pre data-dev> of the solution, real Flowdeck UI/API
python3 run-test.py --keep   # leave v18_* containers/networks
python3 topo14.py [down]     # topology only
node screenshots.mjs <step>  # Flowdeck UI screenshots (driven by run-test.py)
```

Needs `ns-labs/services:latest`, `gns3/openvswitch`, `flowdeck:latest` (with slice `except`, Safe Sync management-path check, per-switch flow keys). `outputs.json` feeds `src/build.mjs`.
Baseline uses ping only: the appliance br0 is a userspace (netdev) datapath and TCP through it breaks on Docker veth checksums; after `main-net` (kernel datapath) TCP works.
