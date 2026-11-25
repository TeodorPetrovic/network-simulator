# Vezba 12 - PC2: paste into the PC2 console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 10.0.0.12/24 dev eth0
