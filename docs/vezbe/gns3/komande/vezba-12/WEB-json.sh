# Vezba 12 - JSON files for WEBTERM: paste into the WEB console. Safe to paste again.
mkdir -p /www
cat > /www/db-zastita-greska.txt <<'EOF'
{
  "format": "flowdeck/v1",
  "flows": [
    {"table": 0, "priority": 0,
     "match": {},
     "actions": [{"type": "normal"}]},
    {"table": 0, "priority": 70000,
     "match": {"dl_type": "0x0800", "nw_dst": "10.0.0.31",
               "nw_proto": "6", "tp_dst": "5432"},
     "actions": [{"type": "drop"}]}
  ]
}
EOF
cat > /www/db-zastita.txt <<'EOF'
{
  "format": "flowdeck/v1",
  "flows": [
    {"table": 0, "priority": 0,
     "match": {},
     "actions": [{"type": "normal"}]},
    {"table": 0, "priority": 190,
     "match": {"dl_type": "0x0800", "nw_dst": "10.0.0.31",
               "nw_proto": "6", "tp_dst": "5432"},
     "actions": [{"type": "drop"}]}
  ]
}
EOF
