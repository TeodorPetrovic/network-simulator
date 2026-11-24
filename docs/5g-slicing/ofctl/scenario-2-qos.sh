ovs-ofctl -O OpenFlow13 add-meter main-net meter=1,kbps,burst,stats,band=type=drop,rate=50000,burst_size=50000
ovs-ofctl -O OpenFlow13 add-meter main-net meter=2,kbps,burst,stats,band=type=drop,rate=2000,burst_size=2000
ovs-ofctl -O OpenFlow13 add-flow main-net table=0,priority=20000,dl_type=0x0800,ip_dscp=10,actions=meter:1,set_queue:1,NORMAL
ovs-ofctl -O OpenFlow13 add-flow main-net table=0,priority=20000,dl_type=0x0800,ip_dscp=8,actions=meter:2,set_queue:2,NORMAL
ovs-ofctl -O OpenFlow13 add-flow main-net table=0,priority=20000,dl_type=0x0800,ip_dscp=46,actions=set_queue:0,NORMAL
ovs-ofctl -O OpenFlow13 add-flow main-net table=0,priority=0,actions=NORMAL
