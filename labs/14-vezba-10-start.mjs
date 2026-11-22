
export const id = "14-vezba-10-start";
export const title = "Vežba 10 – BGP (početni projekat)";
export const summary = "Topologija Vežbe 10 sa kablovima, bez ikakvog podešavanja: FRR1-3 (frrouting/frr), MikroTik CHR R-A, PC1 i WEB (VPCS).";
export const appliances = [];
export const needs = ["frrouting/frr:latest"];
export const readme = `Čvorovi i kablovi su postavljeni kao u tabeli Vežbe 10; ništa nije podešeno. FRR čvorovi su frrouting/frr sa komandom /bin/sh, R-A je CHR 7.x.`;

export async function build(lab) {
  const frr = (key, name, adapters, x, y) => lab.docker(key, { name, image: "frrouting/frr:latest", adapters, start: "/bin/sh", x, y });
  await lab.vpcs("pc1", { name: "PC1", x: -420, y: 0 });
  await frr("frr1", "FRR1", 3, -220, 0);
  await lab.chr("ra", { name: "R-A", adapters: 2, x: 40, y: -140 });
  await frr("frr2", "FRR2", 2, 40, 140);
  await frr("frr3", "FRR3", 3, 300, 0);
  await lab.vpcs("web", { name: "WEB", x: 300, y: 170 });
  await lab.link(["pc1", 0], ["frr1", 0]);
  await lab.link(["frr1", 1], ["ra", 0]);
  await lab.link(["frr1", 2], ["frr2", 0]);
  await lab.link(["ra", 1], ["frr3", 0]);
  await lab.link(["frr2", 1], ["frr3", 1]);
  await lab.link(["frr3", 2], ["web", 0]);
}
export async function verify(lab, check) {
  const links = (await lab.api("GET", `/projects/${lab.projectId}/links`)).json;
  check("6 cables", links.length === 6);
}
