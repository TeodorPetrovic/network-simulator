# Vezba 14 - DB: paste into the DB console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 10.10.50.31/16 dev eth0
ip route replace 203.0.113.0/24 dev eth0
killall nc iperf3 2>/dev/null; sleep 1
nc -lk -p 5432 -e echo 'PG DB' </dev/null >/dev/null 2>&1 &
nc -lk -p 22 -e echo 'SSH-2.0-OpenSSH DB' </dev/null >/dev/null 2>&1 &
iperf3 -s -D -p 5201
