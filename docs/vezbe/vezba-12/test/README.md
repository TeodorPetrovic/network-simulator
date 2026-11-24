# Vežba 12 tests

```
python3 run-test.py          # topology, every <pre data-dev>, JSON apply, cleanup
python3 run-test.py --keep   # leave v12_* containers
python3 run-part1.py         # PART 1: OVS setup from resenje, Flowdeck scan/add,
                             # JSON import/export, Drift, screenshots → ../img/
python3 run-part1.py --keep  # leave v12p1_* containers
python3 json2ofctl.py ../json/scenario-1-acl.json
python3 json2ofctl.py ../json/scenario-1-acl.json --exec v12_ovs1
python3 topo.py              # topology only
python3 topo.py down
```

Host image `v12-host:local` is alpine + curl, iperf3, netcat, busybox-extras (httpd).
Switches are `gns3/openvswitch`. Links are attached after start so ethN follows connect order.
