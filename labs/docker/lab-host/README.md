# masofino/lab-host

A small Linux (Alpine) **lab host** for networking exercises in GNS3 or plain Docker. It plays the
PCs and servers in a topology: client, web server, database, camera, phone, "internet" host.

Nothing is configured or started automatically. You get a shell; you set the address and start the
services you need.

## Tags

| Tag | Notes |
|-----|-------|
| `1.0` | Current version, `linux/amd64`. |

## Tools inside

`ip`, `ping`, `curl`, `nc`, `telnet`, `iperf3`, `tcpdump`, `dig`, `httpd` (BusyBox), `socat`,
`dnsmasq`, `iptables`.

## Run with Docker

```bash
docker run -it --rm --cap-add NET_ADMIN masofino/lab-host:1.0
```

`NET_ADMIN` is needed to change addresses and routes.

## Use in GNS3

Import the `lab-host.gns3a` appliance (or create a Docker template: image `masofino/lab-host:1.0`,
1 adapter, console type telnet). Set the address in **Configure, Edit network configuration**, or type
it in the console.

## Basic usage (in the node console)

```sh
# address (skip if set in the network configuration)
ip addr add 10.0.0.11/24 dev eth0 && ip link set eth0 up

# web server
mkdir -p /www && echo web-ok > /www/index.html && httpd -p 80 -h /www

# TCP test service on port 5432
(while true; do nc -l -p 5432 >/dev/null; done) &

# bandwidth test server (client: iperf3 -c <server-ip>)
iperf3 -s -D

# checks from a client
ping -c 3 10.0.0.21
curl http://10.0.0.21/
nc -z -w 3 10.0.0.31 5432 && echo open

# watch traffic
tcpdump -ni eth0
```
