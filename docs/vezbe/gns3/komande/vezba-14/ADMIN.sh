# Vezba 14 - ADMIN: paste into the ADMIN console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 10.10.99.10/16 dev eth0
ip route replace 203.0.113.0/24 dev eth0
