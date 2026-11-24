#!/usr/bin/env python3
"""Docker triangle topology for Vežba 12 (OVS1–OVS2–OVS3, PC1/PC2/WEB/DB/FLOWDECK).

Links are attached one by one after start so Docker numbers ethN by connect order.
"""
from __future__ import annotations

import subprocess
import sys
import time

PREFIX = "v12"
HOST_IMAGE = "v12-host:local"
OVS_IMAGE = "gns3/openvswitch:latest"

# One docker network per cable. Connect order on each OVS is the ethN index.
NETS = {
    "pc1": "v12_pc1",   # OVS1 eth0 – PC1 eth0
    "pc2": "v12_pc2",   # OVS1 eth1 – PC2 eth0
    "o12": "v12_o12",   # OVS1 eth2 – OVS2 eth1
    "o13": "v12_o13",   # OVS1 eth3 – OVS3 eth1
    "fd": "v12_fd",     # OVS1 eth4 – FLOWDECK eth0
    "web": "v12_web",   # OVS2 eth0 – WEB eth0
    "o23": "v12_o23",   # OVS2 eth2 – OVS3 eth2
    "db": "v12_db",     # OVS3 eth0 – DB eth0
}

CONTAINERS = {
    "ovs1": f"{PREFIX}_ovs1",
    "ovs2": f"{PREFIX}_ovs2",
    "ovs3": f"{PREFIX}_ovs3",
    "pc1": f"{PREFIX}_pc1",
    "pc2": f"{PREFIX}_pc2",
    "web": f"{PREFIX}_web",
    "db": f"{PREFIX}_db",
    "flowdeck": f"{PREFIX}_flowdeck",
}

OVS_PORTS = {
    "ovs1": ["eth0", "eth1", "eth2", "eth3", "eth4"],
    "ovs2": ["eth0", "eth1", "eth2"],
    "ovs3": ["eth0", "eth1", "eth2"],
}

OVS_MGMT = {"ovs1": "10.0.0.251", "ovs2": "10.0.0.252", "ovs3": "10.0.0.253"}
OVS_RSTP_PRIO = {"ovs1": 4096, "ovs2": 8192, "ovs3": 12288}
OVS_EDGE = {"ovs1": ["eth0", "eth1", "eth4"], "ovs2": ["eth0"], "ovs3": ["eth0"]}

HOSTS = {
    "pc1": ("10.0.0.11", "eth0"),
    "pc2": ("10.0.0.12", "eth0"),
    "web": ("10.0.0.21", "eth0"),
    "db": ("10.0.0.31", "eth0"),
    "flowdeck": ("10.0.0.2", "eth0"),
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
    names = list(CONTAINERS.values())
    for c in names:
        docker_ok("rm", "-f", c, check=False)
    for n in NETS.values():
        docker_ok("network", "rm", n, check=False)


def ensure_host_image(force=False):
    rc, _, _ = docker_ok("image", "inspect", HOST_IMAGE, check=False)
    if rc == 0 and not force:
        return
    here = __file__.rsplit("/", 1)[0]
    docker_ok(
        "build",
        "-t",
        HOST_IMAGE,
        "-f",
        f"{here}/Dockerfile.host",
        here,
        timeout=180,
    )


def create_nets():
    for i, name in enumerate(NETS.values(), start=1):
        docker_ok(
            "network",
            "create",
            "--internal",
            "--subnet",
            f"172.31.{120 + i}.0/24",
            name,
        )


def start_ovs(name, first_net):
    ctr = CONTAINERS[name]
    docker_ok(
        "run",
        "-d",
        "--name",
        ctr,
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


def start_host(name, first_net):
    ctr = CONTAINERS[name]
    docker_ok(
        "run",
        "-d",
        "--name",
        ctr,
        "--hostname",
        name.upper(),
        "--privileged",
        "--network",
        first_net,
        "--sysctl",
        "net.ipv6.conf.all.disable_ipv6=1",
        HOST_IMAGE,
        "sleep",
        "infinity",
    )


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
    # Move every data port from the image's br0 onto main-net (OpenFlow 1.3 + RSTP).
    cmds = [
        "ovs-vsctl --may-exist add-br main-net",
        "ovs-vsctl set bridge main-net protocols=OpenFlow13",
        "ovs-vsctl set-fail-mode main-net standalone",
        f"ovs-vsctl set bridge main-net rstp_enable=true "
        f"other_config:rstp-priority={OVS_RSTP_PRIO[key]}",
    ]
    for p in ports:
        cmds.append(f"ovs-vsctl --if-exists del-port br0 {p} || true")
        cmds.append(f"ovs-vsctl --may-exist add-port main-net {p}")
    for p in OVS_EDGE[key]:
        cmds.append(
            f"ovs-vsctl set port {p} other_config:rstp-admin-edge=true"
        )
    cmds += [
        f"ip addr flush dev main-net 2>/dev/null || true",
        f"ip addr add {OVS_MGMT[key]}/24 dev main-net",
        "ip link set main-net up",
        "ovs-ofctl -O OpenFlow13 del-flows main-net",
        "ovs-ofctl -O OpenFlow13 add-flow main-net priority=0,actions=NORMAL",
    ]
    exec_sh(ctr, " && ".join(cmds))
    flush_ifaces(ctr, ports)


def configure_host(key):
    ctr = CONTAINERS[key]
    ip, iface = HOSTS[key]
    exec_sh(
        ctr,
        f"ip addr flush dev {iface}; ip addr add {ip}/24 dev {iface}; "
        f"ip link set {iface} up",
    )
    if key == "web":
        exec_sh(
            ctr,
            "mkdir -p /www && echo web-ok > /www/index.html && "
            "dd if=/dev/zero of=/www/big.bin bs=1M count=2 status=none && "
            "httpd -p 80 -h /www",
        )
    if key == "db":
        # iperf3 daemon on 5201; a persistent TCP listener on 5432 (busybox-style via nc -k).
        exec_sh(ctr, "iperf3 -s -p 5201 -D")
        exec_sh(
            ctr,
            "nohup nc -l -k -p 5432 >/tmp/nc5432.log 2>&1 &",
        )


def wait_rstp(timeout=35):
    deadline = time.time() + timeout
    while time.time() < deadline:
        _, out, _ = exec_sh(
            CONTAINERS["ovs1"],
            "ovs-appctl rstp/show main-net 2>/dev/null | head -20",
            check=False,
        )
        if "This bridge is the root" in out or "root" in out.lower():
            # Give designated/alternate ports a moment to settle.
            time.sleep(12)
            return out
        time.sleep(1)
    return out


def setup(wait=True):
    cleanup()
    ensure_host_image()
    create_nets()

    start_ovs("ovs1", NETS["pc1"])
    connect(CONTAINERS["ovs1"], NETS["pc2"])
    connect(CONTAINERS["ovs1"], NETS["o12"])
    connect(CONTAINERS["ovs1"], NETS["o13"])
    connect(CONTAINERS["ovs1"], NETS["fd"])

    start_ovs("ovs2", NETS["web"])
    connect(CONTAINERS["ovs2"], NETS["o12"])
    connect(CONTAINERS["ovs2"], NETS["o23"])

    start_ovs("ovs3", NETS["db"])
    connect(CONTAINERS["ovs3"], NETS["o13"])
    connect(CONTAINERS["ovs3"], NETS["o23"])

    start_host("pc1", NETS["pc1"])
    start_host("pc2", NETS["pc2"])
    start_host("web", NETS["web"])
    start_host("db", NETS["db"])
    start_host("flowdeck", NETS["fd"])

    for key in ("ovs1", "ovs2", "ovs3"):
        configure_ovs(key)
    for key in HOSTS:
        configure_host(key)

    rstp = ""
    if wait:
        rstp = wait_rstp()
    return rstp


def reset_openflow(keys=("ovs1", "ovs2", "ovs3")):
    """Back to standalone L2: no groups/meters, only table-miss NORMAL. RSTP stays."""
    for key in keys:
        ctr = CONTAINERS[key]
        exec_sh(
            ctr,
            "ovs-ofctl -O OpenFlow13 del-flows main-net; "
            "ovs-ofctl -O OpenFlow13 del-groups main-net 2>/dev/null || true; "
            "ovs-ofctl -O OpenFlow13 del-meters main-net 2>/dev/null || true; "
            "ovs-ofctl -O OpenFlow13 add-flow main-net priority=0,actions=NORMAL",
        )


def restore_l2(wait=True):
    """Re-enable RSTP + NORMAL on all switches after select/ff left them off."""
    exec_sh(CONTAINERS["ovs1"], "ip link set eth3 up", check=False)
    exec_sh(CONTAINERS["ovs3"], "ip link set eth1 up", check=False)
    for key in ("ovs1", "ovs2", "ovs3"):
        prio = OVS_RSTP_PRIO[key]
        exec_sh(
            CONTAINERS[key],
            f"ovs-vsctl set bridge main-net rstp_enable=true "
            f"other_config:rstp-priority={prio}; "
            "ovs-ofctl -O OpenFlow13 del-flows main-net; "
            "ovs-ofctl -O OpenFlow13 del-groups main-net 2>/dev/null || true; "
            "ovs-ofctl -O OpenFlow13 del-meters main-net 2>/dev/null || true; "
            "ovs-ofctl -O OpenFlow13 add-flow main-net priority=0,actions=NORMAL",
        )
    if wait:
        wait_rstp()


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "down":
        cleanup()
        print("cleaned")
        raise SystemExit(0)
    rstp = setup()
    print("topology up")
    print(rstp)
    for src, dst, ip in (
        ("pc1", "pc2", "10.0.0.12"),
        ("pc1", "web", "10.0.0.21"),
        ("pc1", "db", "10.0.0.31"),
        ("pc2", "web", "10.0.0.21"),
        ("web", "db", "10.0.0.31"),
        ("flowdeck", "pc1", "10.0.0.11"),
    ):
        rc, out, err = exec_sh(
            CONTAINERS[src], f"ping -c 2 -W 2 {ip}", check=False
        )
        print(f"ping {src}->{ip} rc={rc}")
        print(out or err)
