# Vezba 14 - EXT: paste into the EXT console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 203.0.113.10/24 dev eth0
ip route replace 10.10.0.0/16 dev eth0
killall httpd socat iperf3 2>/dev/null; sleep 1
mkdir -p /www; echo 'INTERNET (EXT)' > /www/index.html
httpd -p 80 -h /www
socat -u UDP4-RECV:53 /dev/null </dev/null >/dev/null 2>&1 &
iperf3 -s -D -p 443
iperf3 -s -D -p 5201
