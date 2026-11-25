# Vezba 14 - PBX: paste into the PBX console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 10.10.50.51/16 dev eth0
ip route replace 203.0.113.0/24 dev eth0
killall socat iperf3 2>/dev/null; sleep 1
socat -u UDP4-RECV:5060 /dev/null </dev/null >/dev/null 2>&1 &
socat -u UDP4-RECV:10000 /dev/null </dev/null >/dev/null 2>&1 &
iperf3 -s -D -p 5201
