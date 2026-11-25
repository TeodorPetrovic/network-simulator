# Vezba 14 - JSON files for WEBTERM: paste into the WEB console. Safe to paste again.
mkdir -p /www; cd /www
cat > slices-za-acc2.txt <<'EOF'
{"format":"flowdeck/v1",
"flows":[{"table":0,"priority":0,"match":{},"actions":[{"type":"normal"}]}],
"slices":[
{"name":"mgmt","description":"Admins reach switch and server management only",
 "priority":300,"sources":{"ip_src":["10.10.99.0/24"]},"dscp_mark":48,
 "services":[
  {"name":"ssh","ip_dst":"10.10.50.0/24","proto":"tcp","ports":[22]},
  {"name":"https","ip_dst":"10.10.50.0/24","proto":"tcp","ports":[443]},
  {"name":"snmp","ip_dst":"10.10.50.0/24","proto":"udp","ports":[161]},
  {"name":"switches","ip_dst":"10.10.99.0/24","proto":"tcp","ports":[22,6640,6641,6653]},
  {"name":"ping","ip_dst":"10.10.0.0/16","proto":"icmp"}]},
{"name":"staff","description":"Internal apps, database, web, and internet",
 "priority":200,"max_rate_kbps":50000,"sources":{"ip_src":["10.10.10.0/24"]},
 "services":[
  {"name":"web","ip_dst":"10.10.50.21","proto":"tcp","ports":[80,443]},
  {"name":"db","ip_dst":"10.10.50.31","proto":"tcp","ports":[5432]},
  {"name":"internet","ip_dst":"0.0.0.0/0",
   "proto":"any","except":["10.0.0.0/8","172.16.0.0/12","192.168.0.0/16"]}]},
{"name":"guest",
 "description":"Internet only, rate-limited, isolated from internal networks",
 "priority":100,"max_rate_kbps":4096,"burst":512,"sources":{"ip_src":["10.10.20.0/24"]},
 "services":[
  {"name":"web","ip_dst":"0.0.0.0/0",
   "proto":"tcp","ports":[80,443],"except":["10.0.0.0/8","172.16.0.0/12","192.168.0.0/16"]},
  {"name":"dns","ip_dst":"0.0.0.0/0",
   "proto":"udp","ports":[53],"except":["10.0.0.0/8","172.16.0.0/12","192.168.0.0/16"]}]},
{"name":"iot","description":"Cameras and sensors to the NVR only","priority":150,
 "max_rate_kbps":512,"sources":{"ip_src":["10.10.30.0/24"]},
 "services":[
  {"name":"nvr","ip_dst":"10.10.50.41","proto":"tcp","ports":[554,80]}]},
{"name":"voice","description":"Priority voice traffic","priority":400,
 "max_rate_kbps":2000,"burst":200,"sources":{"ip_src":["10.10.40.0/24"]},"dscp_mark":46,
 "services":[
  {"name":"sip","ip_dst":"10.10.50.51","proto":"udp","ports":[5060]},
  {"name":"rtp","ip_dst":"10.10.50.51","proto":"udp","ports":[10000]}]}]}
EOF
sed '/"name":"web","ip_dst":"10.10.50.21"/d' slices-za-acc2.txt > bad-staff-no-web.txt
sed '/"name":"switches"/d' slices-za-acc2.txt > bad-mgmt-no-switches.txt
cd /
