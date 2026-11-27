// Writes Ispit-Priprema.docx (task) and resenje/Ispit-Priprema-resenje.docx (solution) on top of the
// original exam document's styles (predlozak.docx), the PDFs (LibreOffice in Docker) and the two zips.
// Usage: bun docs/vezbe/ispit-priprema/src/build.mjs
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import * as plan from "./plan.mjs";

const SRC = dirname(fileURLToPath(import.meta.url));
const OUT = resolve(SRC, "..");
const TEMPLATE = join(SRC, "predlozak.docx");
const PICTURE = join(OUT, "img", "topologija.png");
const templateXml = execFileSync("python3", ["-I", "-c", "import sys,zipfile; sys.stdout.write(zipfile.ZipFile(sys.argv[1]).read('word/document.xml').decode())", TEMPLATE], { encoding: "utf8", maxBuffer: 1 << 26 });

// ------------------------------------------------------------ WordprocessingML helpers

const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const MONO = '<w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/>';

/** Text with **bold** and `monospace` marks. */
function runs(text, { size = 28, bold = false, color } = {}) {
  return text.split(/(\*\*[^*]+\*\*|`[^`]+`)/).filter(Boolean).map((part) => {
    const strong = part.startsWith("**");
    const mono = part.startsWith("`");
    const value = strong ? part.slice(2, -2) : mono ? part.slice(1, -1) : part;
    const props = `${mono ? MONO : ""}${bold || strong ? "<w:b/>" : ""}${color ? `<w:color w:val="${color}"/>` : ""}<w:sz w:val="${mono ? size - 3 : size}"/><w:szCs w:val="${size}"/>`;
    return `<w:r><w:rPr>${props}</w:rPr><w:t xml:space="preserve">${esc(value)}</w:t></w:r>`;
  }).join("");
}

const para = (style, props, content) => `<w:p><w:pPr><w:pStyle w:val="${style}"/>${props}</w:pPr>${content}</w:p>`;
const title = (text) => para("Title", "", `<w:r><w:t>${esc(text)}</w:t></w:r>`);
const step = (text, { keep = false } = {}) => para("ListParagraph", `${keep ? "<w:keepNext/>" : ""}<w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr><w:spacing w:before="260" w:line="259" w:lineRule="auto"/><w:ind w:left="481" w:right="356" w:hanging="361"/><w:jc w:val="both"/>`, runs(text));
const sub = (text) => para("ListParagraph", '<w:numPr><w:ilvl w:val="1"/><w:numId w:val="2"/></w:numPr><w:spacing w:before="40" w:line="259" w:lineRule="auto"/><w:ind w:left="1259" w:right="356" w:hanging="362"/><w:jc w:val="both"/>', runs(text));
const text = (value) => para("BodyText", '<w:spacing w:before="140" w:line="259" w:lineRule="auto"/><w:ind w:left="481" w:right="289"/><w:jc w:val="both"/>', runs(value));
const heading = (value) => para("BodyText", '<w:keepNext/><w:spacing w:before="320" w:after="80"/><w:ind w:left="120"/>', runs(value, { size: 32, bold: true }));
const code = (lines) => lines.map((line, i) => para("BodyText", `${i < lines.length - 1 ? "<w:keepNext/>" : ""}<w:shd w:val="clear" w:color="auto" w:fill="F0F0F0"/><w:spacing w:before="${i ? 0 : 100}" w:after="0" w:line="240" w:lineRule="auto"/><w:ind w:left="481" w:right="289"/>`, `<w:r><w:rPr>${MONO}<w:sz w:val="21"/><w:szCs w:val="21"/></w:rPr><w:t xml:space="preserve">${esc(line)}</w:t></w:r>`)).join("");
const gap = () => para("BodyText", '<w:spacing w:before="0"/>', "");

/** Table in the look of the original: black header, grey/white rows. Widths in twips. */
function table(widths, rows) {
  const border = (side) => `<w:${side} w:val="single" w:sz="4" w:space="0" w:color="666666"/>`;
  const borders = ["top", "left", "bottom", "right", "insideH", "insideV"].map(border).join("");
  const row = (cells, index) => {
    const head = index === 0;
    const fill = head ? "000000" : index % 2 ? "CCCCCC" : "FFFFFF";
    return `<w:tr><w:trPr><w:cantSplit/>${head ? "<w:tblHeader/>" : ""}<w:trHeight w:val="430"/></w:trPr>${cells.map((cell, c) => `<w:tc><w:tcPr><w:tcW w:w="${widths[c]}" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="${fill}"/><w:vAlign w:val="center"/></w:tcPr>${para("TableParagraph", `${index < rows.length - 1 ? "<w:keepNext/>" : ""}<w:spacing w:before="30" w:after="30"/><w:ind w:left="60" w:right="60"/><w:jc w:val="center"/>`, runs(cell, { size: 30, bold: head || c === 0, color: head ? "FFFFFF" : undefined }))}</w:tc>`).join("")}</w:tr>`;
  };
  return `${para("BodyText", '<w:keepNext/><w:spacing w:before="0"/>', "")}<w:tbl><w:tblPr><w:tblW w:w="${widths.reduce((a, b) => a + b, 0)}" w:type="dxa"/><w:tblInd w:w="569" w:type="dxa"/><w:tblBorders>${borders}</w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid>${widths.map((w) => `<w:gridCol w:w="${w}"/>`).join("")}</w:tblGrid>${rows.map(row).join("")}</w:tbl>`;
}

/** The original picture paragraph, resized to this picture's proportions. */
function picture() {
  const original = templateXml.match(/<w:p [^>]*>(?:(?!<\/w:p>).)*<w:drawing>.*?<\/w:p>/s)[0];
  const png = readFileSync(PICTURE);
  const cx = 9500000;
  const cy = Math.round(cx * png.readUInt32BE(20) / png.readUInt32BE(16));
  return original
    .replace(/<wp:extent cx="\d+" cy="\d+"\/>/, `<wp:extent cx="${cx}" cy="${cy}"/>`)
    .replace(/<a:ext cx="\d+" cy="\d+"\/>/, `<a:ext cx="${cx}" cy="${cy}"/>`);
}

function save(file, blocks) {
  const head = templateXml.slice(0, templateXml.indexOf("<w:body>") + "<w:body>".length);
  const section = templateXml.slice(templateXml.lastIndexOf("<w:sectPr"));
  const script = `
import sys, zipfile
template, out, image = sys.argv[1:4]
document = sys.stdin.buffer.read()
with zipfile.ZipFile(template) as src, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as dst:
    for info in src.infolist():
        data = src.read(info)
        if info.filename == "word/document.xml": data = document
        elif info.filename == "word/media/image1.png": data = open(image, "rb").read()
        dst.writestr(info, data)
`;
  execFileSync("python3", ["-I", "-c", script, TEMPLATE, file, PICTURE], { input: head + blocks.join("") + section });
  console.log(`wrote ${file}`);
}

// ------------------------------------------------------------ content

const deviceRows = [["Device", "IP Address", "Gateway", "VLAN"], ...plan.HOSTS.map((h) => [h.name, `${h.ip} / 24`, h.gw, h.vlan ? String(h.vlan) : "–"])];

const task = [
  title("Ispit – Priprema"),
  gap(),
  picture(),
  step("Korak – Podesite IP adrese na svim računarima i na MySQL serveru, kao i njihove podrazumevane izlaze. (Sačuvajte konfiguraciju VPC-a preko komande „save“ u terminalu; za Docker uređaje koristite „Desni klik na uređaj → Edit config“, a zatim uređaj ponovo pokrenite.) MySQL serveru treba oko jedan minut da se pokrene.", { keep: true }),
  table([4200, 4400, 4000, 1800], deviceRows),
  step("Korak – Pravilno iskonfigurisati OVS uređaje tako da podržavaju komunikaciju udaljenih uređaja preko VLAN-ova. Samostalno odredite na osnovu topologije koje veze treba da budu u trunk režimu rada, a koje u access režimu. Poznate su nam sledeće informacije:"),
  ...[24, 118, 213].map((vlan) => {
    const names = plan.HOSTS.filter((h) => h.vlan === vlan).map((h) => h.name);
    return sub(names.length > 1 ? `VLAN-u ${vlan} pripadaju uređaji ${names.slice(0, -1).join(", ")} i ${names.at(-1)}` : `VLAN-u ${vlan} pripada uređaj ${names[0]}`);
  }),
  text("Trunk veze konfigurišite tako da između uređaja prolaze samo paketi onih VLAN-ova koji su na toj vezi potrebni."),
  text("Na uređaju **OVS-3 NE KORISTITI** standardne komande za VLAN. Konfiguraciju VLAN-ova na njemu uradite ručno, definisanjem **OpenFlow pravila** (OpenFlow 1.3): saobraćaju koji dolazi od krajnjih uređaja dodajte VLAN tag i prosledite ga na trunk port, a saobraćaju koji dolazi sa trunk porta uklonite tag i prosledite ga na odgovarajući port. Na bridge-u ne smeju ostati druga pravila, ni podrazumevano pravilo."),
  step("Korak – Konfigurišite vezu između uređaja OVS-1 i FRR-1 kako biste omogućili rutiranje VLAN saobraćaja. Na ruteru FRR-1, na interfejsu eth0, napravite po jedan VLAN podinterfejs za svaki VLAN. Podinterfejsi treba da služe kao podrazumevani izlazi za VLAN-ove (adrese uzmite iz tabele u prvom koraku). Konfiguracija mora ostati sačuvana i posle ponovnog pokretanja uređaja („Edit config“)."),
  step("Korak – Konfigurišite veze između rutera FRR-1 i FRR-2, kao i vezu ka spoljnoj mreži. Adrese dodelite prema sledećoj tabeli:", { keep: true }),
  table([5600, 4000, 4800], [
    ["Veza", "Opseg", "Adrese"],
    ["FRR-1 eth1 – FRR-2 eth0", "200.10.10.0 / 30", "FRR-1 prva, FRR-2 druga"],
    ["FRR-2 eth1 – ALinux-3", "11.10.1.0 / 24", "FRR-2: 11.10.1.1"],
  ]),
  step("Korak – Podesite **BGP** rutiranje (eBGP) između dva autonomna sistema:", { keep: true }),
  table([4200, 3400, 3400], [["Ruter", "AS broj", "Router ID"], ["FRR-1", "65001", "1.1.1.1"], ["FRR-2", "65002", "2.2.2.2"]]),
  text("Statičke rute nisu dozvoljene. Svaki ruter treba da oglasi sve svoje direktno povezane mreže, tako da računar ALinux-3 iz spoljne mreže može da komunicira sa bilo kojim uređajem u bilo kojem VLAN-u i obrnuto. BGP sesija mora biti u stanju Established. Vodite računa o tome da FRR ruteri preko eBGP-a podrazumevano ne razmenjuju rute bez politike."),
  step("Korak – Potrebno je ograničiti pristup MySQL serveru iz spoljne mreže. Konfigurisati, korišćenjem **OpenFlow pravila na OVS-1**, pravilo koje **ZABRANJUJE TCP saobraćaj na port 3306** koji iz mreže 11.10.1.0/24 dolazi ka MySQL serveru. Sav ostali saobraćaj, uključujući ping od ALinux-3 ka MySQL serveru, kao i pristup portu 3306 iz internih VLAN-ova, mora biti dozvoljen. Zatim pokažite kako isti saobraćaj ponovo dozvoljavate brisanjem samo tog pravila. Na kraju ispita zabrana mora biti aktivna. Pristup portu proveravajte komandom:", { keep: true }),
  code(["nc -z -v -w 3 172.16.213.99 3306"]),
  table([6400, 4000, 4000], [
    ["Provera", "Bez zabrane", "Sa zabranom"],
    ["ALinux-3 → MySQL, port 3306", "uspeva", "ne uspeva"],
    ["ALinux-1 → MySQL, port 3306", "uspeva", "uspeva"],
    ["ALinux-2 → MySQL, port 3306", "uspeva", "uspeva"],
    ["ping ALinux-3 → MySQL", "radi", "radi"],
  ]),
  step("Korak – **OBAVEZNO** sačuvajte konfiguracije svih rutera, računara i OVS uređaja:"),
  sub("OVS – U terminalu uređaja ukucajte komandu „history“ i kopirajte njen izlaz: desni klik na uređaj → „Edit config“, nalepite sadržaj i sačuvajte izmene. OpenFlow pravila se brišu gašenjem uređaja, zato ih obavezno sačuvajte."),
  sub("FRR – U vtysh sačuvajte konfiguraciju komandom „write memory“, a izlaz komande „show running-config“ kopirajte u fajl FRR-1.conf, odnosno FRR-2.conf, u folderu za predaju. VLAN podinterfejsi rutera FRR-1 moraju biti upisani kroz „Edit config“."),
  sub("PC – Sačuvajte konfiguraciju VPC računara preko komande „save“."),
  sub("ALinux i MySQL – Adrese moraju biti upisane kroz „Edit config“."),
  step("Korak – Export-ujte konfiguracije svih uređaja iz GNS3 okruženja na sledeći način:"),
  sub("Napravite folder i za ime mu postavite Vaš broj indeksa „SDP_INDEX“, npr. „SDP_2020000000“."),
  sub("Exportujte konfiguracije svih uređaja (NE GASITE UREĐAJE JOŠ): u programu GNS3 izaberite opciju „Tools → Import/Export Node configs → Export configs to a directory“."),
  sub("Exportujte projekat: prvo UGASITE sve uređaje, zatim izaberite „File → Export portable project“, bez dodatnih opcija za exportovanje. Kada Vas program pita za tekst ReadMe fajla, upišite „IME PREZIME INDEX“, npr. „Petar Petrović 2020000000“."),
  sub("Svi fajlovi treba da budu u prethodno kreiranom folderu. Zipujte ceo folder i pošaljite ga na zadatak.singidunum.ac.rs, aktivnost „SDN – Ispit – Priprema“."),
];

// Long commands wrap in Word; continuation marks keep them pasteable.
const wrap = (line, width = 96) => {
  const out = [];
  let rest = line;
  while (rest.length > width) {
    let cut = rest.lastIndexOf(" ", width);
    // A quoted match has no spaces: break it after a comma, where the shell keeps the string intact.
    const inQuotes = (at) => (rest.slice(0, at).match(/"/g) ?? []).length % 2 === 1;
    if (cut < 8 || inQuotes(cut)) cut = rest.lastIndexOf(" ", rest.indexOf('"'));
    if (cut < 8) break;
    out.push(`${rest.slice(0, cut)} \\`);
    rest = `  ${rest.slice(cut + 1)}`;
  }
  return [...out, rest];
};
const block = (lines) => code(lines.flatMap((l) => wrap(l)));
const file = (content) => code(content.trimEnd().split("\n").map((l) => l.replace("\t", "    ")));

const solution = [
  title("Ispit – Rešenje"),
  gap(),
  picture(),
  text(`Sve komande su proverene na topologiji iz zadatka (FRRouting 10.3, Open vSwitch, ${plan.MYSQL_IMAGE.replace(":", " ")}). Znak \\ na kraju reda znači da se komanda nastavlja u sledećem redu.`),
  heading("1. IP adrese"),
  table([4200, 4400, 4000, 1800], deviceRows),
  text("Primer (Edit config, ALinux-1); ostali Docker uređaji razlikuju se samo po adresi i izlazu:"),
  file(plan.hostInterfaces(plan.HOSTS[0])),
  text("PC1 (VPCS):"),
  code(plan.HOSTS.filter((h) => h.vpcs).flatMap((h) => [`ip ${h.ip} ${h.gw} 24`, "save"])),
  heading("2. VLAN-ovi na OVS-1 i OVS-2"),
  text("OVS-1:"), block(plan.OVS_VLAN["OVS-1"]),
  text("OVS-2:"), block(plan.OVS_VLAN["OVS-2"]),
  heading("3. OVS-3 – VLAN-ovi preko OpenFlow pravila"),
  text(`U polje \`vlan_vid\` upisuje se 4096 + broj VLAN-a: ${plan.OF_PORTS.map(([, vlan]) => `${4096 + vlan} (VLAN ${vlan})`).join(", ")}.`),
  block([...plan.OVS_OPENFLOW, plan.OVS_SHOW_FLOWS]),
  heading("4. FRR-1 – rutiranje između VLAN-ova"),
  text("Desni klik na FRR-1 → Edit config (`/etc/network/interfaces`), zatim pokrenuti ili ponovo pokrenuti uređaj:"),
  file(plan.FRR1_INTERFACES),
  heading("5. Veze između rutera i BGP"),
  text("FRR-1 (vtysh):"), block(plan.FRR["FRR-1"]),
  text("FRR-2 (vtysh):"), block(plan.FRR["FRR-2"]),
  text("Provera: `show bgp summary` prikazuje suseda sa brojem primljenih ruta, a `show ip route bgp` naučene mreže (na FRR-2 tri VLAN mreže). ALinux-1 → PC1 ima TTL 64 (isti VLAN), a ALinux-1 → ALinux-2 TTL 63 (rutiranje na FRR-1)."),
  heading("6. OVS-1 – zabrana i dozvola porta 3306"),
  text("Saobraćaj iz spoljne mreže stiže na OVS-1 preko porta eth0, sa tagom VLAN-a 213. Prioritet 200 je veći od prioriteta podrazumevanog pravila (`actions=NORMAL`), koje na OVS-1 mora ostati."),
  text("Zabrana:"),
  block([plan.OVS_PROTOCOL, plan.MYSQL_BLOCK]),
  text("Dozvola – briše se samo to pravilo:"),
  block([plan.MYSQL_ALLOW]),
  text("Provera pravila i brojača:"),
  block([plan.OVS_SHOW_FLOWS]),
  text("Dok je zabrana aktivna, `nc -z -v -w 3 172.16.213.99 3306` sa ALinux-3 završava porukom `Operation timed out`, a brojač `n_packets` pravila raste. Kada je saobraćaj dozvoljen, ista komanda ispisuje `open`. Na kraju ispita pravilo za zabranu mora ponovo biti dodato."),
  heading("7. Čuvanje"),
  text("Primeri sačuvanih konfiguracija svih uređaja nalaze se u folderu `SDN`. Posle ponovnog pokretanja OVS-1 i OVS-2 zadržavaju VLAN podešavanja, a OpenFlow pravila na OVS-1 i OVS-3 moraju se ponovo uneti."),
];

save(join(OUT, "Ispit-Priprema.docx"), task);
save(join(OUT, "resenje", "Ispit-Priprema-resenje.docx"), solution);

// PDF copies, rendered by LibreOffice in a small container (built on first use).
const CONVERTER = "ns-docx2pdf:local";
try { execFileSync("docker", ["image", "inspect", CONVERTER], { stdio: "ignore" }); }
catch { execFileSync("docker", ["build", "-q", "-t", CONVERTER, "-f", join(SRC, "pdf.Dockerfile"), SRC], { stdio: "inherit" }); }
for (const dir of [OUT, join(OUT, "resenje")]) {
  const name = dir === OUT ? "Ispit-Priprema" : "Ispit-Priprema-resenje";
  execFileSync("docker", ["run", "--rm", "-v", `${dir}:/w`, "-w", "/w", CONVERTER, "sh", "-c",
    `soffice -env:UserInstallation=file:///tmp/lo --headless --convert-to pdf ${name}.docx >/dev/null && chown ${process.getuid()}:${process.getgid()} ${name}.pdf`]);
  console.log(`wrote ${join(dir, `${name}.pdf`)}`);
}

const zipScript = `
import sys, zipfile, pathlib
out = pathlib.Path(sys.argv[1]); gns3 = pathlib.Path(sys.argv[2])
def pack(name, files):
    with zipfile.ZipFile(out / name, "w", zipfile.ZIP_DEFLATED) as z:
        for source, target in files: z.write(source, target)
    print(name, ", ".join(t for _, t in files))
task = [(out / f"Ispit-Priprema.{e}", f"Ispit-Priprema.{e}") for e in ("docx", "pdf")]
pack("Ispit-Priprema.zip", [*task, (gns3, gns3.name)])
sdn = sorted((out / "resenje" / "SDN").iterdir())
answers = [(out / "resenje" / f"Ispit-Priprema-resenje.{e}", f"Ispit-Priprema-resenje.{e}") for e in ("docx", "pdf")]
pack("Ispit-Priprema-resenje.zip", [*task, *answers, *[(f, f"SDN/{f.name}") for f in sdn]])
`;
console.log(execFileSync("python3", ["-I", "-c", zipScript, OUT, resolve(OUT, "../gns3/Ispit-Priprema.gns3project")], { encoding: "utf8" }));
