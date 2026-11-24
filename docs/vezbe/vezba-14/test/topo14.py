#!/usr/bin/env python3
"""Docker topology for Vežba 14 = Lab 18 start project (enterprise LAN slicing).

Same names, addresses and cabling as labs/18-lan-slicing-start.mjs. One docker network per
cable; connect order on a container is its ethN index. Switches start like the appliance
(every ethN in br0, plain L2, no main-net). FLOWDECK is the real flowdeck:latest on a publish
network (UI/API reachable from the host) plus the lab cable to OVS-CORE eth2.
"""
from __future__ import annotations

import importlib.util
import os
import pathlib
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("topo17", HERE.parents[2] / "5g-slicing" / "test" / "topo.py")
t17 = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(t17)
docker_ok, exec_sh = t17.docker_ok, t17.exec_sh

P = "v18"
HOST_IMAGE = t17.HOST_IMAGE
OVS_IMAGE = t17.OVS_IMAGE
FD_IMAGE = os.environ.get("V14_FD_IMAGE", "flowdeck:latest")
FD_PORT = int(os.environ.get("V14_PORT", "3196"))
PUB_NET = f"{P}_pub"

# host key -> (name, ip/mask, switch, switch port index)
HOSTS = {
    "admin": ("ADMIN", "10.10.99.10/16", "ovs-acc1", 1),
    "staff1": ("STAFF1", "10.10.10.11/16", "ovs-acc1", 2),
    "guest1": ("GUEST1", "10.10.20.11/16", "ovs-acc1", 3),
    "staff2": ("STAFF2", "10.10.10.12/16", "ovs-acc2", 1),
    "iot-cam1": ("IOT-CAM1", "10.10.30.11/16", "ovs-acc2", 2),
    "phone1": ("PHONE1", "10.10.40.11/16", "ovs-acc2", 3),
    "web": ("WEB", "10.10.50.21/16", "ovs-core", 3),
    "db": ("DB", "10.10.50.31/16", "ovs-core", 4),
    "nvr": ("NVR", "10.10.50.41/16", "ovs-core", 5),
    "pbx": ("PBX", "10.10.50.51/16", "ovs-core", 6),
    "ext": ("EXT", "203.0.113.10/24", "ovs-core", 7),
}
OVS_PORTS = {
    "ovs-acc1": ["eth0", "eth1", "eth2", "eth3"],
    "ovs-acc2": ["eth0", "eth1", "eth2", "eth3"],
    "ovs-core": [f"eth{i}" for i in range(8)],
}
OVS_MGMT = {"ovs-acc1": "10.10.99.251", "ovs-acc2": "10.10.99.252", "ovs-core": "10.10.99.253"}
FD_IP = "10.10.99.2"

CONTAINERS = {k: f"{P}_{k.replace('-', '_')}" for k in list(HOSTS) + list(OVS_PORTS) + ["flowdeck"]}
# cables: net name -> (a, b) ; flowdeck cable handled separately
CABLES = {"acc1_core": ("ovs-acc1", "ovs-core"), "acc2_core": ("ovs-acc2", "ovs-core")}
NETS = {}
for _k, (_n, _ip, _sw, _i) in HOSTS.items():
    NETS[_k] = f"{P}_c_{_k.replace('-', '_')}"
NETS["acc1_core"] = f"{P}_acc1_core"
NETS["acc2_core"] = f"{P}_acc2_core"
NETS["fd"] = f"{P}_c_fd"

def http_loop(port, body):
    page = body + "\\n"
    n = len(body) + 1
    return (f"(while true; do printf 'HTTP/1.1 200 OK\\r\\nContent-Length: {n}\\r\\nConnection: close\\r\\n\\r\\n{body}\\n' "
            f"| nc -l -p {port} >/dev/null 2>&1; done) & ")


SERVICES = {
    "web": http_loop(80, "WEB 10.10.50.21") +
           "(while true; do printf 'SSH-2.0-OpenSSH WEB\\r\\n' | nc -l -p 22 >/dev/null 2>&1; done) & "
           "(while true; do nc -u -l -p 161 >/dev/null 2>&1; done) & iperf3 -s -D -p 443; iperf3 -s -D -p 5201",
    "db": "(while true; do printf 'PG DB\\r\\n' | nc -l -p 5432 >/dev/null 2>&1; done) & "
          "(while true; do printf 'SSH-2.0-OpenSSH DB\\r\\n' | nc -l -p 22 >/dev/null 2>&1; done) & iperf3 -s -D -p 5201",
    "nvr": http_loop(80, "NVR 10.10.50.41") +
           "iperf3 -s -D -p 554; iperf3 -s -D -p 5201",
    "pbx": "(while true; do nc -u -l -p 5060 >/dev/null 2>&1; done) & (while true; do nc -u -l -p 10000 >/dev/null 2>&1; done) & iperf3 -s -D -p 5201",
    "ext": http_loop(80, "INTERNET (EXT)") +
           "(while true; do nc -u -l -p 53 >/dev/null 2>&1; done) & iperf3 -s -D -p 443; iperf3 -s -D -p 5201",
}


def cleanup():
    for c in CONTAINERS.values():
        docker_ok("rm", "-f", c, check=False)
    for n in list(NETS.values()) + [PUB_NET]:
        docker_ok("network", "rm", n, check=False)


def create_nets():
    for i, name in enumerate(NETS.values(), start=1):
        docker_ok("network", "create", "--internal", "--subnet", f"172.31.{150 + i}.0/24", name)


def _run(ctr, host, net, image, extra=()):
    docker_ok("run", "-d", "--name", ctr, "--hostname", host, "--privileged", "--network", net,
              "--sysctl", "net.ipv6.conf.all.disable_ipv6=1", *extra, image, "sleep", "infinity") \
        if image != OVS_IMAGE else \
        docker_ok("run", "-d", "--name", ctr, "--hostname", host, "--privileged", "--network", net,
                  "--sysctl", "net.ipv6.conf.all.disable_ipv6=1", "--entrypoint", "sleep", image, "infinity")


def init_ovs(key):
    """Appliance state: br0 with every ethN, NORMAL, no OpenFlow policy."""
    ctr = CONTAINERS[key]
    exec_sh(ctr, "/etc/openvswitch/init.sh >/dev/null 2>&1 || true", check=False)
    time.sleep(0.5)
    for p in OVS_PORTS[key]:
        exec_sh(ctr, f"ip addr flush dev {p} 2>/dev/null; ip link set {p} up", check=False)
        exec_sh(ctr, f"ovs-vsctl --may-exist add-port br0 {p}", check=False)
    exec_sh(ctr, "ip link set br0 up", check=False)


def start_flowdeck():
    ctr = CONTAINERS["flowdeck"]
    docker_ok("network", "create", "--subnet", "172.31.190.0/24", PUB_NET)
    docker_ok("run", "-d", "--name", ctr, "--hostname", "FLOWDECK", "--network", PUB_NET,
              "--cap-add", "NET_ADMIN", "--cap-add", "NET_RAW", "-p", f"127.0.0.1:{FD_PORT}:3095",
              "--sysctl", "net.ipv6.conf.all.disable_ipv6=1", FD_IMAGE)
    docker_ok("network", "connect", NETS["fd"], ctr)
    # lab cable = the interface in NETS["fd"] (eth1), as in the GNS3 project it is eth0
    exec_sh(ctr, f"ip addr flush dev eth1; ip addr add {FD_IP}/16 dev eth1; ip link set eth1 up")


def setup():
    cleanup()
    rc, _, _ = docker_ok("image", "inspect", HOST_IMAGE, check=False)
    if rc != 0:
        raise RuntimeError(f"{HOST_IMAGE} missing; docker build -t ns-labs/services:latest labs/docker/services")
    create_nets()
    # switches: first net = uplink/first cable so eth0 follows the lab cabling
    _run(CONTAINERS["ovs-acc1"], "OVS-ACC1", NETS["acc1_core"], OVS_IMAGE)
    _run(CONTAINERS["ovs-acc2"], "OVS-ACC2", NETS["acc2_core"], OVS_IMAGE)
    _run(CONTAINERS["ovs-core"], "OVS-CORE", NETS["acc1_core"], OVS_IMAGE)
    docker_ok("network", "connect", NETS["acc2_core"], CONTAINERS["ovs-core"])
    # eth2 of core: flowdeck, eth3..7: web db nvr pbx ext (connect order)
    start_flowdeck()
    docker_ok("network", "connect", NETS["fd"], CONTAINERS["ovs-core"])
    for key in ("web", "db", "nvr", "pbx", "ext"):
        pass
    for key, (name, ip, sw, idx) in HOSTS.items():
        _run(CONTAINERS[key], name, NETS[key], HOST_IMAGE)
    # access switch ports in cable order (eth1.. = admin/staff1/guest1 resp. staff2/iot/phone)
    for sw in ("ovs-acc1", "ovs-acc2"):
        for key, (name, ip, s, idx) in sorted(HOSTS.items(), key=lambda kv: kv[1][3]):
            if s == sw:
                docker_ok("network", "connect", NETS[key], CONTAINERS[sw])
    for key, (name, ip, s, idx) in sorted(HOSTS.items(), key=lambda kv: kv[1][3]):
        if s == "ovs-core":
            docker_ok("network", "connect", NETS[key], CONTAINERS["ovs-core"])
    for sw in OVS_PORTS:
        init_ovs(sw)
    for key, (name, ip, sw, idx) in HOSTS.items():
        ctr = CONTAINERS[key]
        isp = "" if key == "ext" else "ip route add 203.0.113.0/24 dev eth0; "
        lan = "ip route add 10.10.0.0/16 dev eth0; " if key == "ext" else ""
        exec_sh(ctr, f"ip addr flush dev eth0; ip addr add {ip} dev eth0; ip link set eth0 up; {isp}{lan}")
        if key in SERVICES:
            exec_sh(ctr, SERVICES[key])  # backgrounded loops; exec returns when sh exits
    time.sleep(1)


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "down":
        cleanup()
        print("cleaned")
    else:
        setup()
        print("topology up")
