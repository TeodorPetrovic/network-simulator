# Vežba 10 – provera u pravom simulatoru (FRRDocker)

Topologija iz zadatka napravljena je u izolovanoj instanci simulatora (kontroler na slobodnom portu, poseban direktorijum
podataka; korisnikova instanca nije dodirnuta) po uzoru na početni projekat `labs/14-vezba-10-start.mjs`: tri čvora
FRRDocker (GNS3 appliance `frr-docker.gns3a`, slika `gns3/frr:latest`, **FRR 10.3**; FRR1 i FRR3 sa 3, FRR2 sa 2 adaptera,
bez početne komande), MikroTik CHR 7.23.8 (QEMU/KVM, 256 MB, 2 adaptera) i dva VPCS-a. Svi blokovi iz
`task/resenje.frag.html` izvršeni su redom kroz prave konzole simulatora (WebSocket): FRR čvorovi kroz konzolu koja se
otvara u vtysh-u (`exit` daje bash ljusku, `vtysh` vraća nazad), R-A kroz serijsku konzolu RouterOS-a, PC1/WEB kroz
VPCS konzolu. Pun izlaz: `izvrsenje-resenja.log`. Koraci 1–8 izvršeni su skriptom blok po blok, korak 9 (paralelno ping +
isključenje interfejsa) vođen je skriptom sa istovremenim pingom. Svi izlazi prikazani u rešenju su stvarni izlazi sa
ovih čvorova.

Snimci ekrana iz prethodne verzije (FRR 8.4, stari UI) izbačeni su jer prikazuju zastarele izlaze; nisu ponovo snimani.

## Rezultat po koracima plana testa

| # | Korak | Rezultat |
|---|---|---|
| 1 | Topologija, svi čvorovi Running, R-A traži novu lozinku | PASS |
| 2 | Korak 1: `exit`, petlja `rp_filter=0`, `vtysh` | PASS (daemoni su već pokrenuti, vidi nalaz 1; sa `rp_filter=2` `trace` ispisuje `* * *`, sa 0 radi) |
| 3 | Korak 2: adrese, ping FRR1/FRR3/PC1 | PASS |
| 4 | Korak 3: FRR1–FRR2–FRR3, dva suseda Established | PASS |
| 5 | Korak 4: R-A (instanca + konekcije, RouterOS 7.23.8), obe sesije `E`, FRR1/FRR3 po dva suseda | PASS |
| 6 | Korak 5: prefiksi, ping/trace PC1 → WEB | PASS (5 prefiksa / 7 putanja, izabran R-A, `best (Older Path)`, 4 hopa, ttl=61) |
| 7 | Korak 6: prepend | PASS (kroz FRR2 `65003 65004 65004 65004`, `best (AS Path)` kroz R-A) |
| 8 | Korak 7: local-pref | PASS (203.0.113.0/24 preko 10.0.13.2, LocPrf 200, `best (Local Pref)`); 198.51.100.0/24 ostaje preko R-A |
| 9 | Korak 8: filtriranje | PASS (`input.filter`, `/routing filter rule`; FRR3 `_65001_` samo 192.168.10.0/24; R-A bez FRR1 ruta osim LAN-a) |
| 10 | Korak 9: otkaz linka | PASS: (a) pad interfejsa na FRR1: odmah `Active`, 0 od 40 izgubljenih odgovora; (b) tihi otkaz (gašenje `ether1` na R-A): posle 3 s sesija još Established, posle ~13 s `Connect`, ping gubi 4 odgovora |

## Nalazi (ispravljeno u zadatku/rešenju)

1. FRRDocker sam radi sve što je stara procedura radila ručno: uključuje `ip_forward`, pokreće `zebra`, `bgpd`, `ospfd`,
   `ospf6d`, `mgmtd` i `staticd` (`show daemons`: `mgmtd zebra ospfd ospf6d bgpd watchfrr staticd`), `vtysh.conf` već ima
   `service integrated-vtysh-config` (`write memory` čuva `frr.conf`), a ime čvora je i ime rutera (`hostname` više nije
   potreban). Izbačeni su `sed bgpd=yes`, `frrinit.sh start`, `vtysh.conf` i `ip_forward`.
2. Konzola čvora je `bash -l` čiji `.profile` pokreće `vtysh`: korisnik odmah vidi prompt `FRR1#`. Komande koje nisu vtysh
   (`ping`, `ip link`, `sleep`, `sysctl`) rade posle `exit`, a `vtysh` vraća nazad. U zadatku i rešenju FRR blokovi su
   čiste vtysh komande, a shell komande su u zasebnim blokovima sa napomenom.
3. `rp_filter` je i dalje potreban: slika ima `net.ipv4.conf.all/default/eth*.rp_filter=2`. Provereno na istoj topologiji:
   sa vrednošću 2 `trace 203.0.113.10` ispisuje `3  * * *`, posle petlje (`echo 0` u svaki `rp_filter`) `10.0.24.2`. Petlja
   se izvršava u ljusci (posle `exit`) na sva tri FRR čvora, a zatim `vtysh`.
4. Formati FRR 10.3 koji su se promenili: `show ip bgp summary` počinje sa `IPv4 Unicast Summary:` i ima
   `Peers 2, using 47 KiB`; `show ip bgp` ima uvučenu kolonu oznaka (` *>  2.2.2.2/32`) i `u unsorted` u legendi;
   `show ip bgp <prefiks>` navodi izabranu putanju prvu (`best #1`); `show ip route` ima zaglavlje `IPv4 unicast VRF default:`,
   `L` u legendi i `weight 1`; `show interface brief` ispisuje i `fe80` adrese.
5. `write memory` ispisuje `Note: this version of vtysh never writes vtysh.conf`, a posle komande se asinhrono pojavi
   `watchfrr[...]: configuration write completed with exit code 0` (u rešenju se ne prikazuje).
6. Konzolni izlaz duži od širine terminala vtysh prelama preko pagera (`less`) sa backspace-om; u pravom terminalu se
   vidi normalno (provereno: `State/PfxRcd` u zaglavlju `show ip bgp summary` je ispravno ispisano).
7. Izbor među jednakim putanjama (korak 5): izabran je R-A sa `best (Older Path)` (putanje stižu u istoj sekundi, pa u
   drugom prolazu može biti i `best (Router ID)`; tekst u rešenju kaže da oba ishoda mogu da se pojave).
8. `trace` sa PC1: treći hop javlja adresu interfejsa kojim FRR3 šalje odgovor. Ka 203.0.113.10 to je `10.0.24.2` do
   koraka 8 (FRR3 ima izabranu putanju ka 192.168.10.0/24 preko R-A), a posle filtera `10.0.34.2` (izabrana putanja
   preko FRR2), iako saobraćaj u oba slučaja ide kroz FRR2. U zadatku se zato proverava samo drugi hop, a u rešenju je
   objašnjeno.
9. RouterOS (iz prethodne provere, nepromenjeno): u 7.23 `router-id` nije parametar u `/routing bgp connection`, ispravan
   oblik je `/routing bgp instance add name=bgp-as65002 as=65002 router-id=2.2.2.2` pa `connection add ... instance=...`;
   `local.role=ebgp`, `output.network=bgp-out`, `input.filter=from-FRR1`, `/routing filter rule add chain=...
   rule="if (dst == 192.168.10.0/24) { accept }"` i `rule="reject"` rade doslovno; sesije se zovu `to-FRR1-1`,
   `to-FRR3-1`; ugrađeni `lo` već postoji; R-A po defaultu prosleđuje primljene eBGP rute drugom susedu. RouterOS
   `print` lomi redove prema širini terminala; u rešenju su dugi redovi `/routing bgp session print` ručno prelomljeni
   na 80 kolona (sadržaj je stvaran, bez izmena).
10. Otkaz linka: `ip link set eth1 down` na FRR1 = odmah `Active`, jedna putanja, `ping -c 40` bez izgubljenog odgovora;
    sesija se vraća ≈ 10 s posle `ip link set eth1 up` (u izlazu `Up/Down 00:00:15`). Tihi otkaz (`/interface disable
    ether1` na R-A): sesija pada po isteku hold time-a (9 s), ping gubi 3–4 odgovora (u prikazanom izlazu 4).
11. Pažnja pri ručnom ponavljanju koraka 9(b): prva provera mora da usledi odmah (`sleep 3`) da bi se videlo da je
    sesija još Established; kasnije kucanje (preko ~9 s) već daje `Connect`.

## Napomene o okruženju (nije greška vežbe)

- Slika `gns3/frr:latest` je FRR 10.3 (`show version`); ostale verzije mogu imati drugačije formate ispisa.
- Nije otkriven bag simulatora: Docker FRR čvorovi, QEMU/CHR link, VPCS i konzole rade (`exit`/`vtysh` tok proveren).
- Nije proveravano: RouterOS stariji od 7.20 (oblik sa `as`/`router-id` u konekciji, nema te verzije u simulatoru).
