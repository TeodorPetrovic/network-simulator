#!/usr/bin/env python3
"""Docker topology for Lab 17 (5G slicing transport).

One docker network per cable (except N6, which is a shared L2). Connect order
on each container is the ethN index. Reuses gns3/openvswitch and ns-labs/services.
"""
from __future__ import annotations

import subprocess
import sys
import time

PREFIX = "v17"
HOST_IMAGE = "ns-labs/services:latest"
OVS_IMAGE = "gns3/openvswitch:latest"

NETS = {
    "ue-embb": f"{PREFIX}_ue_embb",
    "ue-urllc": f"{PREFIX}_ue_urllc",
    "ue-mmtc": f"{PREFIX}_ue_mmtc",
    "n3": f"{PREFIX}_n3",
    "agg-core": f"{PREFIX}_agg_core",
    "fd": f"{PREFIX}_fd",
    "upf-embb": f"{PREFIX}_upf_embb",
    "upf-urllc": f"{PREFIX}_upf_urllc",
    "upf-mmtc": f"{PREFIX}_upf_mmtc",
    "upf-urllc2": f"{PREFIX}_upf_urllc2",
    "n6": f"{PREFIX}_n6",
}

CONTAINERS = {
    "ovs-agg": f"{PREFIX}_ovs_agg",
    "ovs-core": f"{PREFIX}_ovs_core",
    "ue-embb": f"{PREFIX}_ue_embb",
    "ue-urllc": f"{PREFIX}_ue_urllc",
    "ue-mmtc": f"{PREFIX}_ue_mmtc",
    "gnb": f"{PREFIX}_gnb",
    "upf-embb": f"{PREFIX}_upf_embb",
    "upf-urllc": f"{PREFIX}_upf_urllc",
    "upf-urllc2": f"{PREFIX}_upf_urllc2",
    "upf-mmtc": f"{PREFIX}_upf_mmtc",
    "dn": f"{PREFIX}_dn",
    "flowdeck": f"{PREFIX}_flowdeck",
}

OVS_PORTS = {
    "ovs-agg": ["eth0", "eth1", "eth2"],
    "ovs-core": ["eth0", "eth1", "eth2", "eth3", "eth4"],
}
OVS_MGMT = {"ovs-agg": "10.17.0.251", "ovs-core": "10.17.0.252"}

UPF_MAC = {
    "upf-embb": "02:17:00:00:00:21",
    "upf-urllc": "02:17:00:00:00:22",
    "upf-urllc2": "02:17:00:00:00:23",
    "upf-mmtc": "02:17:00:00:00:24",
}
UPF_N3 = {
    "upf-embb": "10.17.0.21",
    "upf-urllc": "10.17.0.22",
    "upf-urllc2": "10.17.0.23",
    "upf-mmtc": "10.17.0.24",
}
UPF_N6 = {
    "upf-embb": "10.17.30.21",
    "upf-urllc": "10.17.30.22",
    "upf-urllc2": "10.17.30.23",
    "upf-mmtc": "10.17.30.24",
}


def sh(cmd, check=True, timeout=120):
    p = subprocess.run(
        cmd,
        shell=isinstance(cmd, str),
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if check and p.returncode != 0:
        raise RuntimeError(
            f"cmd failed ({p.returncode}): {cmd}\n{p.stdout}\n{p.stderr}"
        )
    return p.returncode, p.stdout, p.stderr


def docker_ok(*args, check=True, timeout=120):
    return sh(["docker", *args], check=check, timeout=timeout)


def exec_sh(ctr, cmd, check=True, timeout=120):
    return docker_ok("exec", ctr, "sh", "-c", cmd, check=check, timeout=timeout)


def cleanup():
    for c in CONTAINERS.values():
        docker_ok("rm", "-f", c, check=False)
    for n in NETS.values():
        docker_ok("network", "rm", n, check=False)


def ensure_host_image():
    rc, _, _ = docker_ok("image", "inspect", HOST_IMAGE, check=False)
    if rc == 0:
        return
    raise RuntimeError(
        f"{HOST_IMAGE} missing; build with: docker build -t ns-labs/services:latest labs/docker/services"
    )


def create_nets():
    for i, name in enumerate(NETS.values(), start=1):
        docker_ok(
            "network",
            "create",
            "--internal",
            "--subnet",
            f"172.31.{140 + i}.0/24",
            name,
        )


def start_ovs(name, first_net):
    docker_ok(
        "run",
        "-d",
        "--name",
        CONTAINERS[name],
        "--hostname",
        name.upper(),
        "--privileged",
        "--network",
        first_net,
        "--sysctl",
        "net.ipv6.conf.all.disable_ipv6=1",
        "--entrypoint",
        "sleep",
        OVS_IMAGE,
        "infinity",
    )


def start_host(name, first_net, mac=None):
    args = [
        "run",
        "-d",
        "--name",
        CONTAINERS[name],
        "--hostname",
        name.upper(),
        "--privileged",
        "--network",
        first_net,
        "--sysctl",
        "net.ipv6.conf.all.disable_ipv6=1",
    ]
    if mac:
        args += ["--mac-address", mac]
    args += [HOST_IMAGE, "sleep", "infinity"]
    docker_ok(*args)


def connect(ctr, net):
    docker_ok("network", "connect", net, ctr)


def flush_ifaces(ctr, ifaces):
    for iface in ifaces:
        exec_sh(
            ctr,
            f"ip addr flush dev {iface} 2>/dev/null; ip link set {iface} up",
            check=False,
        )


def configure_ovs(key):
    ctr = CONTAINERS[key]
    ports = OVS_PORTS[key]
    exec_sh(ctr, "/etc/openvswitch/init.sh >/dev/null 2>&1 || true", check=False)
    time.sleep(0.4)
    cmds = [
        "ovs-vsctl --may-exist add-br main-net",
        "ovs-vsctl set bridge main-net protocols=OpenFlow13",
        "ovs-vsctl set-fail-mode main-net standalone",
        "ovs-appctl -t ovsdb-server ovsdb-server/add-remote db:Open_vSwitch,Open_vSwitch,manager_options 2>/dev/null || true",
        "ovs-vsctl set-manager ptcp:6640",
        "ovs-vsctl set-controller main-net ptcp:6653",
    ]
    for p in ports:
        cmds.append(f"ovs-vsctl --if-exists del-port br0 {p} || true")
        cmds.append(f"ovs-vsctl --may-exist add-port main-net {p}")
    cmds += [
        "ip addr flush dev main-net 2>/dev/null || true",
        f"ip addr add {OVS_MGMT[key]}/24 dev main-net",
        "ip link set main-net up",
        "ovs-ofctl -O OpenFlow13 del-flows main-net",
        "ovs-ofctl -O OpenFlow13 add-flow main-net priority=0,actions=NORMAL",
    ]
    exec_sh(ctr, " && ".join(cmds))
    flush_ifaces(ctr, ports)


def configure_gnb():
    ctr = CONTAINERS["gnb"]
    exec_sh(
        ctr,
        "ip link set lo up; "
        "ip link set eth0 up; ip link set eth1 up; ip link set eth2 up; "
        "ip link set eth3 down; ip link set eth3 address 02:17:00:00:00:10; ip link set eth3 up; "
        "ip addr flush dev eth0; ip addr add 10.17.11.1/24 dev eth0; "
        "ip addr flush dev eth1; ip addr add 10.17.12.1/24 dev eth1; "
        "ip addr flush dev eth2; ip addr add 10.17.13.1/24 dev eth2; "
        "ip addr flush dev eth3; ip addr add 10.17.0.10/24 dev eth3; "
        "sysctl -w net.ipv4.ip_forward=1; "
        "tc qdisc replace dev eth0 root netem delay 20ms 5ms loss 0.1%; "
        "tc qdisc replace dev eth1 root netem delay 2ms 1ms; "
        "tc qdisc replace dev eth2 root netem delay 40ms 10ms loss 1%; "
        "iptables -t mangle -F FORWARD 2>/dev/null || true; "
        "iptables -t mangle -A FORWARD -s 10.17.11.0/24 -j DSCP --set-dscp 10; "
        "iptables -t mangle -A FORWARD -s 10.17.12.0/24 -j DSCP --set-dscp 46; "
        "iptables -t mangle -A FORWARD -s 10.17.13.0/24 -j DSCP --set-dscp 8; "
        "ip rule del from 10.17.11.0/24 table 11 2>/dev/null || true; "
        "ip rule add from 10.17.11.0/24 table 11; "
        "ip route replace 10.17.0.0/24 dev eth3 table 11; "
        "ip route replace default via 10.17.0.21 table 11; "
        "ip rule del from 10.17.12.0/24 table 12 2>/dev/null || true; "
        "ip rule add from 10.17.12.0/24 table 12; "
        "ip route replace 10.17.0.0/24 dev eth3 table 12; "
        "ip route replace default via 10.17.0.22 table 12; "
        "ip rule del from 10.17.13.0/24 table 13 2>/dev/null || true; "
        "ip rule add from 10.17.13.0/24 table 13; "
        "ip route replace 10.17.0.0/24 dev eth3 table 13; "
        "ip route replace default via 10.17.0.24 table 13",
    )


def configure_ue(key, ip, gw, netem):
    ctr = CONTAINERS[key]
    exec_sh(
        ctr,
        f"ip addr flush dev eth0; ip addr add {ip}/24 dev eth0; "
        f"ip link set eth0 up; ip route replace default via {gw}; "
        f"tc qdisc replace dev eth0 root netem {netem}",
    )


def configure_upf(key):
    ctr = CONTAINERS[key]
    n3, n6, mac = UPF_N3[key], UPF_N6[key], UPF_MAC[key]
    exec_sh(
        ctr,
        f"ip link set eth0 down; ip link set eth0 address {mac}; ip link set eth0 up; "
        f"ip addr flush dev eth0; ip addr add {n3}/24 dev eth0; "
        f"ip link set eth1 up; ip addr flush dev eth1; ip addr add {n6}/24 dev eth1; "
        "sysctl -w net.ipv4.ip_forward=1; "
        "ip route replace 10.17.11.0/24 via 10.17.0.10; "
        "ip route replace 10.17.12.0/24 via 10.17.0.10; "
        "ip route replace 10.17.13.0/24 via 10.17.0.10; "
        "iptables -t nat -F POSTROUTING 2>/dev/null || true; "
        "iptables -t nat -A POSTROUTING -o eth1 -j MASQUERADE; "
        "killall -9 iperf3 2>/dev/null || true; "
        "iperf3 -s -D -p 5201; iperf3 -s -D -p 2152; "
        "mkdir -p /www; echo upf-ok > /www/index.html; "
        "busybox httpd -p 80 -h /www 2>/dev/null || "
        "(while true; do printf 'HTTP/1.1 200 OK\\r\\nContent-Length: 6\\r\\n\\r\\nupf-ok' | nc -l -p 80 >/dev/null 2>&1; done) &",
        check=False,
    )
    # busybox httpd may be absent; nc loop is best-effort. iperf3 is required.
    exec_sh(ctr, "iperf3 -s -D -p 5201; iperf3 -s -D -p 2152", check=False)


def configure_dn():
    ctr = CONTAINERS["dn"]
    exec_sh(
        ctr,
        "ip addr flush dev eth0; ip addr add 10.17.30.10/24 dev eth0; ip link set eth0 up; "
        "mkdir -p /www; echo dn-ok > /www/index.html; "
        "iperf3 -s -D -p 5201; "
        "busybox httpd -p 80 -h /www 2>/dev/null || true",
        check=False,
    )


def configure_flowdeck():
    ctr = CONTAINERS["flowdeck"]
    exec_sh(
        ctr,
        "ip addr flush dev eth0; ip addr add 10.17.0.2/24 dev eth0; ip link set eth0 up",
    )


def reset_openflow(keys=("ovs-agg", "ovs-core")):
    for key in keys:
        exec_sh(
            CONTAINERS[key],
            "ovs-ofctl -O OpenFlow13 del-flows main-net; "
            "ovs-ofctl -O OpenFlow13 del-groups main-net 2>/dev/null || true; "
            "ovs-ofctl -O OpenFlow13 del-meters main-net 2>/dev/null || true; "
            "ovs-ofctl -O OpenFlow13 add-flow main-net priority=0,actions=NORMAL",
        )
        exec_sh(CONTAINERS[key], "ip link set eth2 up", check=False)
        exec_sh(CONTAINERS[key], "ip link set eth4 up", check=False)


def setup():
    cleanup()
    ensure_host_image()
    create_nets()

    start_ovs("ovs-agg", NETS["n3"])
    connect(CONTAINERS["ovs-agg"], NETS["agg-core"])
    connect(CONTAINERS["ovs-agg"], NETS["fd"])

    start_ovs("ovs-core", NETS["agg-core"])
    connect(CONTAINERS["ovs-core"], NETS["upf-embb"])
    connect(CONTAINERS["ovs-core"], NETS["upf-urllc"])
    connect(CONTAINERS["ovs-core"], NETS["upf-mmtc"])
    connect(CONTAINERS["ovs-core"], NETS["upf-urllc2"])

    start_host("gnb", NETS["ue-embb"])
    connect(CONTAINERS["gnb"], NETS["ue-urllc"])
    connect(CONTAINERS["gnb"], NETS["ue-mmtc"])
    connect(CONTAINERS["gnb"], NETS["n3"])

    start_host("ue-embb", NETS["ue-embb"])
    start_host("ue-urllc", NETS["ue-urllc"])
    start_host("ue-mmtc", NETS["ue-mmtc"])
    start_host("flowdeck", NETS["fd"])

    start_host("upf-embb", NETS["upf-embb"], mac=UPF_MAC["upf-embb"])
    connect(CONTAINERS["upf-embb"], NETS["n6"])
    start_host("upf-urllc", NETS["upf-urllc"], mac=UPF_MAC["upf-urllc"])
    connect(CONTAINERS["upf-urllc"], NETS["n6"])
    start_host("upf-urllc2", NETS["upf-urllc2"], mac=UPF_MAC["upf-urllc2"])
    connect(CONTAINERS["upf-urllc2"], NETS["n6"])
    start_host("upf-mmtc", NETS["upf-mmtc"], mac=UPF_MAC["upf-mmtc"])
    connect(CONTAINERS["upf-mmtc"], NETS["n6"])
    start_host("dn", NETS["n6"])

    for key in ("ovs-agg", "ovs-core"):
        configure_ovs(key)
    configure_gnb()
    configure_ue("ue-embb", "10.17.11.11", "10.17.11.1", "delay 20ms 5ms loss 0.1%")
    configure_ue("ue-urllc", "10.17.12.12", "10.17.12.1", "delay 2ms 1ms")
    configure_ue("ue-mmtc", "10.17.13.13", "10.17.13.1", "delay 40ms 10ms loss 1%")
    for key in UPF_N3:
        configure_upf(key)
    configure_dn()
    configure_flowdeck()
    time.sleep(1)


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "down":
        cleanup()
        print("cleaned")
        raise SystemExit(0)
    setup()
    print("topology up")
    for src, ip in (
        ("ue-embb", "10.17.0.21"),
        ("ue-urllc", "10.17.0.22"),
        ("ue-mmtc", "10.17.0.24"),
        ("ue-embb", "10.17.0.22"),
        ("flowdeck", "10.17.0.10"),
    ):
        rc, out, err = exec_sh(
            CONTAINERS[src], f"ping -c 2 -W 2 {ip}", check=False
        )
        print(f"ping {src}->{ip} rc={rc}")
        print(out or err)
