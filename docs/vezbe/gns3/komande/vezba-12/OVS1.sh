# Vezba 12 - OVS1: paste this whole block into the OVS1 console.
# Safe to paste again (do that after the node was restarted).
ovs-vsctl --may-exist add-br main-net -- set bridge main-net datapath_type=netdev
ovs-vsctl set bridge main-net protocols=OpenFlow13 fail_mode=standalone
ovs-vsctl set bridge main-net rstp_enable=true other_config:rstp-priority=4096
for p in eth0 eth1 eth2 eth3 eth4 eth5; do
  ovs-vsctl --if-exists del-port br0 $p 2>/dev/null
  ovs-vsctl --may-exist add-port main-net $p
  ip link set $p mtu 1500 up
done
for p in eth0 eth1 eth4 eth5; do
  ovs-vsctl set port $p other_config:rstp-admin-edge=true
done
ip addr replace 10.0.0.251/24 dev main-net
ip link set main-net mtu 1500 up
remote=db:Open_vSwitch,Open_vSwitch,manager_options
ovs-appctl -t ovsdb-server ovsdb-server/add-remote $remote
ovs-vsctl set-manager ptcp:6640 -- set-controller main-net ptcp:6653
ovs-ofctl -O OpenFlow13 add-flow main-net priority=0,actions=NORMAL
netstat -ltn | grep -q ':6641 ' || nc -lk -p 6641 -e sh -c '
  read -r c a; set -f
  case "$c" in
    ofproto/trace|fdb/show)
      ovs-appctl "$c" $a 2>&1; echo "__FLOWDECK_EXIT__=$?";;
    *)
      echo "not allowed: $c"; echo __FLOWDECK_EXIT__=2;;
  esac' </dev/null >/dev/null 2>&1 &
ovs-vsctl show
