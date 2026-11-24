#!/usr/bin/env python3
"""Docker topology for Vežba 13 = Lab 17 start project.

Reuses docs/5g-slicing/test/topo.py (same containers, networks, addresses) but:
  * the OVS switches start like the appliance: every ethN in br0, plain L2,
    no main-net (the student builds it in step 1);
  * FLOWDECK is the real flowdeck:latest image (optional) on a publish network
    so the UI is reachable from the host (screenshots, API checks).
"""
from __future__ import annotations

import os
import pathlib
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
import importlib.util  # noqa: E402

_spec = importlib.util.spec_from_file_location(
    "topo17", HERE.parents[2] / "5g-slicing" / "test" / "topo.py")
t17 = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(t17)
CONTAINERS, NETS, OVS_PORTS = t17.CONTAINERS, t17.NETS, t17.OVS_PORTS
exec_sh, docker_ok = t17.exec_sh, t17.docker_ok

FD_IMAGE = "flowdeck:latest"
FD_PORT = int(os.environ.get("V13_PORT", "3195"))
PUB_NET = "v17_pub"
FD_IP = "10.17.0.2"


def cleanup():
    t17.cleanup()
    docker_ok("network", "rm", PUB_NET, check=False)


def init_student_ovs(key):
    """Appliance state: br0 with every ethN, NORMAL (default flow), no OpenFlow policy."""
    ctr = CONTAINERS[key]
    exec_sh(ctr, "/etc/openvswitch/init.sh >/dev/null 2>&1 || true", check=False)
    time.sleep(0.5)
    for p in OVS_PORTS[key]:
        exec_sh(ctr, f"ip addr flush dev {p} 2>/dev/null; ip link set {p} up", check=False)
        exec_sh(ctr, f"ovs-vsctl --may-exist add-port br0 {p}", check=False)
    exec_sh(ctr, "ip link set br0 up", check=False)


def start_flowdeck(real: bool):
    ctr = CONTAINERS["flowdeck"]
    if not real:
        t17.start_host("flowdeck", NETS["fd"])
        t17.configure_flowdeck()
        return
    docker_ok("network", "create", "--subnet", "172.31.152.0/24", PUB_NET)
    docker_ok(
        "run", "-d", "--name", ctr, "--hostname", "FLOWDECK",
        "--network", PUB_NET, "--cap-add", "NET_ADMIN", "--cap-add", "NET_RAW",
        "-p", f"127.0.0.1:{FD_PORT}:3095",
        "--sysctl", "net.ipv6.conf.all.disable_ipv6=1", FD_IMAGE,
    )
    docker_ok("network", "connect", NETS["fd"], ctr)
    _, out, _ = exec_sh(ctr, "ip -o -4 addr show", check=False)[0:3]
    # the interface that sits in the lab network (172.31.<n>.x of the fd network)
    _, ins, _ = docker_ok(
        "inspect", "-f",
        "{{range $k,$v := .NetworkSettings.Networks}}{{$k}} {{$v.IPAddress}}\n{{end}}", ctr,
    )
    fd_ip = ""
    for line in ins.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[0] == NETS["fd"]:
            fd_ip = parts[1]
    lab_if = "eth1"
    for line in out.splitlines():
        cols = line.split()
        if len(cols) >= 4 and fd_ip and fd_ip in cols[3]:
            lab_if = cols[1].rstrip(":")
    exec_sh(ctr, f"ip addr flush dev {lab_if}; ip addr add {FD_IP}/24 dev {lab_if}; ip link set {lab_if} up")


def setup(real_flowdeck=False):
    cleanup()
    t17.ensure_host_image()
    t17.create_nets()

    t17.start_ovs("ovs-agg", NETS["n3"])
    t17.connect(CONTAINERS["ovs-agg"], NETS["agg-core"])
    t17.connect(CONTAINERS["ovs-agg"], NETS["fd"])

    t17.start_ovs("ovs-core", NETS["agg-core"])
    for n in ("upf-embb", "upf-urllc", "upf-mmtc", "upf-urllc2"):
        t17.connect(CONTAINERS["ovs-core"], NETS[n])

    t17.start_host("gnb", NETS["ue-embb"])
    t17.connect(CONTAINERS["gnb"], NETS["ue-urllc"])
    t17.connect(CONTAINERS["gnb"], NETS["ue-mmtc"])
    t17.connect(CONTAINERS["gnb"], NETS["n3"])

    t17.start_host("ue-embb", NETS["ue-embb"])
    t17.start_host("ue-urllc", NETS["ue-urllc"])
    t17.start_host("ue-mmtc", NETS["ue-mmtc"])
    start_flowdeck(real_flowdeck)

    for key, mac in t17.UPF_MAC.items():
        t17.start_host(key, NETS[key], mac=mac)
        t17.connect(CONTAINERS[key], NETS["n6"])
    t17.start_host("dn", NETS["n6"])

    for key in ("ovs-agg", "ovs-core"):
        init_student_ovs(key)
    t17.configure_gnb()
    t17.configure_ue("ue-embb", "10.17.11.11", "10.17.11.1", "delay 20ms 5ms loss 0.1%")
    t17.configure_ue("ue-urllc", "10.17.12.12", "10.17.12.1", "delay 2ms 1ms")
    t17.configure_ue("ue-mmtc", "10.17.13.13", "10.17.13.1", "delay 40ms 10ms loss 1%")
    for key in t17.UPF_N3:
        t17.configure_upf(key)
    t17.configure_dn()
    time.sleep(1)


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "down":
        cleanup()
        print("cleaned")
    else:
        setup(real_flowdeck="--flowdeck" in sys.argv)
        print("topology up")
