# Vezba 14 - NVR: paste into the NVR console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 10.10.50.41/16 dev eth0
ip route replace 203.0.113.0/24 dev eth0
killall httpd iperf3 2>/dev/null; sleep 1
mkdir -p /www; echo 'NVR 10.10.50.41' > /www/index.html
httpd -p 80 -h /www
iperf3 -s -D -p 554
iperf3 -s -D -p 5201
