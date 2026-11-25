# Lab host for GNS3 and the simulator: a plain Linux tools node with an interactive shell.
# Nothing is configured or started by the image; addresses come from the node's network
# configuration and services are started from the console (docs/vezbe/gns3/komande/).
#
#   docker build -t masofino/lab-host:1.0 labs/docker/lab-host
FROM alpine:3.21
# Same toolbox as labs/docker/services, plus busybox-extras (httpd, telnet) and socat.
RUN apk add --no-cache dnsmasq iptables iproute2 curl bind-tools tcpdump iperf3 busybox-extras socat
CMD ["/bin/sh"]
