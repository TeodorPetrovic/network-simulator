# Ispit – Priprema (SDN)

Two FRR routers over eBGP (AS 65001, AS 65002), VLANs 24/118/213 on Open vSwitch (OVS-3 by OpenFlow rules
only), routing between VLANs on FRR-1 sub-interfaces, and an OpenFlow rule on OVS-1 that blocks/allows access
from the outside network to MySQL (TCP 3306). No controller.

| File | What it is |
|------|------------|
| `Ispit-Priprema.zip` | For students: task (DOCX, PDF) and the unconfigured GNS3 project |
| `Ispit-Priprema-resenje.zip` | For the teacher: task, solution and `SDN/` saved configurations |
| `src/plan.mjs` | Addresses, cabling and the reference solution (single source) |
| `src/build.mjs` | Builds the documents, PDFs and zips: `bun docs/vezbe/ispit-priprema/src/build.mjs` |
| `img/topologija.png` | Topology screenshot from Network Studio (labels from `decorate()` in the lab) |

Simulator lab: `labs/19-ispit-priprema-start.mjs`. `bun scripts/labs.mjs verify 19` applies the solution on a
throw-away controller and runs 27 checks (including a restart); `bun scripts/labs.mjs gns3 19` re-exports
`docs/vezbe/gns3/Ispit-Priprema.gns3project`.

GNS3 pulls the Docker images `gns3/openvswitch`, `gns3/frr`, `alpine` and `mysql:8.4` by name; no router disk
images are needed.
