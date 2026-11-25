# Vezba 12 - DB: paste into the DB console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 10.0.0.31/24 dev eth0
killall nc iperf3 2>/dev/null; sleep 1
nc -lk -p 5432 -e sh -c 'cat >/dev/null' </dev/null >/dev/null 2>&1 &
iperf3 -s -D -p 5201
