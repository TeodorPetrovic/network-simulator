# Vezba 12 - WEB: paste into the WEB console. Safe to paste again.
ip link set eth0 mtu 1500 up; ip addr replace 10.0.0.21/24 dev eth0
killall httpd 2>/dev/null; sleep 1
mkdir -p /www; echo web-ok > /www/index.html; dd if=/dev/zero of=/www/big.bin bs=1M count=2 2>/dev/null
httpd -p 80 -h /www
