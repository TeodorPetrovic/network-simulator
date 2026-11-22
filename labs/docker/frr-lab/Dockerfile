# FRR for the GNS3 console (gns3/frr) plus iptables and tcpdump, so the edge router can NAT and students can capture.
FROM gns3/frr:latest
RUN apt-get update && apt-get install -y --no-install-recommends iptables tcpdump && rm -rf /var/lib/apt/lists/*
