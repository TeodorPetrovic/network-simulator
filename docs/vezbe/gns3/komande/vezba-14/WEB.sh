# Vezba 14 - WEB: paste into the WEB console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 10.10.50.21/16 dev eth0
ip route replace 203.0.113.0/24 dev eth0
killall httpd nc socat iperf3 2>/dev/null; sleep 1
mkdir -p /www; echo 'WEB 10.10.50.21' > /www/index.html
httpd -p 80 -h /www
nc -lk -p 22 -e echo 'SSH-2.0-OpenSSH WEB' </dev/null >/dev/null 2>&1 &
socat -u UDP4-RECV:161 /dev/null </dev/null >/dev/null 2>&1 &
iperf3 -s -D -p 443
iperf3 -s -D -p 5201
