# Vežba 10 – provera u pravom simulatoru

Topologija iz zadatka napravljena je u simulatoru (API + veb UI, test instanca na portu 3099): tri Docker čvora
`frrouting/frr:latest` (FRR 8.4; FRR1 i FRR3 sa 3, FRR2 sa 2 adaptera, početna komanda `/bin/sh`), MikroTik CHR 7.23.8
(QEMU/KVM, 256 MB, 2 adaptera) i dva VPCS-a. Svi blokovi iz `task/resenje.frag.html` izvršeni su redom kroz konzole
simulatora (WebSocket): FRR kroz glavnu konzolu (`docker attach` ljuska), R-A kroz serijsku konzolu RouterOS-a,
PC1/WEB kroz VPCS konzolu. Pun izlaz: `izvrsenje-resenja.log`. Koraci 1–8 izvršeni su skriptom blok po blok, korak 9
(paralelno ping + isključenje) vođen je ručno. Slike 02–11 su snimci stvarnih konzola u UI-ju simulatora
(`/console`), posle koraka 9, tj. sa svim politikama (prepend, local-pref, filteri) uključenim.

| Slika | Šta pokazuje |
|---|---|
| 01 | Topologija i svi čvorovi pokrenuti (6 uređaja, 6 linkova) |
| 02 | FRR1 `show ip bgp summary`: oba suseda Established (PfxRcd 4, PfxSnt 1) |
| 03 | R-A `/routing bgp session print`: obe sesije `E`, imena `to-FRR1-1`, `to-FRR3-1`, `input.filter=from-FRR1` |
| 04 | FRR1 `show ip bgp`: LocPrf 200 samo za 203.0.113.0/24 preko FRR2, prepend 65004 65004 65004 |
| 05 | FRR1 `show ip bgp 203.0.113.0/24`: `localpref 200, best (Local Pref)` |
| 06 | PC1 `trace` ka 203.0.113.10 (preko FRR2) i 198.51.100.1 (preko R-A) |
| 07 | FRR3 `show ip bgp regexp _65001_`: samo 192.168.10.0/24 posle filtera |
| 08 | R-A `/ip route print where bgp`: od FRR1 samo 192.168.10.0/24, 3.3.3.3/32 samo preko FRR3 |
| 09 | FRR1 prefix-liste i route-map-ovi (`FROM-B`, `TO-PROV`) |
| 10 | Korak 9a: `ip link set eth1 down` na FRR1, sused Active, jedna putanja kroz 10.0.13.2 |
| 11 | Korak 9b: gašenje `ether1` na R-A, ping gubi 5 odgovora (hold time 9 s), pa se oporavlja kroz FRR2 |

## Rezultat po koracima plana testa

| # | Korak | Rezultat |
|---|---|---|
| 1 | Topologija, svi čvorovi Running, R-A traži novu lozinku | PASS |
| 2 | Korak 1: `show daemons` | PASS posle ispravke (ispisuje i `watchfrr`; potrebni `vtysh.conf` i `rp_filter`, vidi niže) |
| 3 | Korak 2: adrese, ping FRR1/FRR3/PC1 | PASS posle ispravke (RouterOS već ima `lo`) |
| 4 | Korak 3: FRR1–FRR2–FRR3, dva suseda Established | PASS |
| 5 | Korak 4: R-A, obe sesije `E`, FRR1/FRR3 po dva suseda | PASS posle ispravke (`router-id` je u `/routing bgp instance`) |
| 6 | Korak 5: prefiksi, ping/trace PC1 → WEB | PASS (5 prefiksa / 7 putanja, izabran R-A, 4 hopa); R-A prosleđuje rute po defaultu |
| 7 | Korak 6: prepend | PASS (kroz FRR2 `65003 65004 65004 65004`, `best (AS Path)` kroz R-A) |
| 8 | Korak 7: local-pref | PASS (203.0.113.0/24 preko 10.0.13.2, LocPrf 200, `best (Local Pref)`); 198.51.100.0/24 ostaje preko R-A |
| 9 | Korak 8: filtriranje | PASS (`input.filter`, `/routing filter rule` radi; FRR3 `_65001_` samo 192.168.10.0/24; R-A bez FRR1 ruta osim LAN-a) |
| 10 | Korak 9: otkaz linka | PASS posle ispravke očekivanja: (a) pad interfejsa na FRR1 detektuje se odmah, 0 izgubljenih odgovora; (b) tihi otkaz (gašenje na R-A) gubi 4–5 odgovora, sesija pada posle isteka hold time-a |
| 11 | Svih 21 `TO-VALIDATE` komentara zamenjeno stvarnim izlazom i obrisano | PASS |

## Nalazi (ispravljeno u zadatku/rešenju)

1. FRR slika: `show daemons` ispisuje `zebra bgpd watchfrr staticd`. `vtysh` bez `/etc/frr/vtysh.conf` ispisuje
   upozorenje uz svaku komandu, a `write memory` bez `service integrated-vtysh-config` ispisuje
   `Can't open configuration file /etc/frr/bgpd.conf.XXXXXX`; u korak 1 dodato
   `echo 'service integrated-vtysh-config' > /etc/frr/vtysh.conf` (sada se čuva `frr.conf`).
2. Docker čvor ima `rp_filter=2`: ICMP odgovori rutera čije adrese nisu u tabeli susednog rutera na povratnom putu
   (npr. 10.0.24.2 na FRR2) se odbacuju, pa `trace` pokazuje `* * *` za hop 3. U korak 1 dodata petlja koja upisuje 0
   u `/proc/sys/net/ipv4/conf/*/rp_filter`; posle toga `trace` radi.
3. RouterOS 7.23 već ima loopback interfejs `lo` (`/interface bridge add name=lo` daje `already have interface with
   name lo`); uklonjeno iz rešenja i zadatka.
4. RouterOS: `router-id` nije parametar u `/routing bgp connection` (`bad parameter router-id`). Ispravan oblik:
   `/routing bgp instance add name=bgp-as65002 as=65002 router-id=2.2.2.2`, pa `connection add ... instance=bgp-as65002`
   (`as` se nasleđuje). `hold-time=9s keepalive-time=3s`, `local.role=ebgp`, `output.network=bgp-out`,
   `input.filter=from-FRR1`, `/routing filter rule add chain=... rule="if (dst == 192.168.10.0/24) { accept }"` i
   `rule="reject"` rade doslovno. Imena sesija: `to-FRR1-1`, `to-FRR3-1`.
5. R-A po defaultu prosleđuje primljene eBGP rute drugom susedu (FRR3 uči 192.168.10.0/24 preko R-A kao
   `65002 65001`); `output.network` samo dodaje sopstvene prefikse. Prazna/nepostojeća address-lista ne smeta, a
   prefiks 2.2.2.2/32 (na ugrađenom `lo`) se objavljuje.
6. Izbor među jednakim putanjama (korak 5/6): izabran je R-A. U prvom prolazu razlog je bio `best (Router ID)`, u
   drugom `best (Older Path)` (putanje stižu u istoj sekundi); tekst u rešenju kaže da oba ishoda mogu da se pojave.
7. `show ip bgp` ne prikazuje LocPrf za primljene eBGP rute (prazno, podrazumevano 100); u detaljnom ispisu se
   vidi samo `localpref 200` za izmenjenu putanju. Ispravljeno u zadatku i tabeli „Kako se čita izlaz“.
8. `trace` sa PC1: treći hop javlja adresu interfejsa kojim FRR3 šalje odgovor. Kad FRR3 odgovor šalje preko R-A,
   trace ka 203.0.113.10 prolazi `10.0.13.2`, pa `10.0.24.2` (iako je prosleđivanje kroz FRR2 i 10.0.34.2); u drugom
   prolazu (posle filtera) je to bilo `10.0.34.2`. U zadatku se zato proverava samo drugi hop, a u rešenju je objašnjeno.
9. `neighbor ... description` uz podrazumevani ispis `Desc` pravi preduge redove u `show ip bgp summary` (>108), pa
   je opis izbačen iz vežbe (kolona ostaje sa vrednošću `N/A`).
10. Otkaz linka: `ip link set eth1 down` na FRR1 = odmah `Active`, jedna putanja, `ping -c 40` bez izgubljenog
    odgovora (provereno i sa `ping -i 200`: 0 od 150 izgubljenih); sesija se vraća ≈ 1 s posle `ip link set eth1 up`.
    Tvrdnja iz zadatka da ping gubi „do ~10 s“ važila je samo za tihi otkaz: dodat korak 9(b), gašenje `ether1` na R-A
    (simulator ne prenosi pad interfejsa QEMU čvora na drugu stranu linka); tada FRR1 vidi sesiju još ~9 s, a ping gubi
    4–5 odgovora.
11. Sa 40 s pinga u 9(a) i gašenjem na 5. sekundi vidi se samo promena putanje; RTT nije pouzdan pokazatelj promene.

## Napomene o okruženju (nije greška vežbe)

- Lokalna slika `frrouting/frr:latest` je FRR 8.4_git; u novijim verzijama formati ispisa mogu malo da se razlikuju.
- Konzola Docker čvora je `docker attach` ljuska (BusyBox `sh`), `vtysh <<'EOF'` radi i ispisuje svaku uneту komandu.
- Nije otkriven bag simulatora: Docker FRR čvorovi, QEMU/CHR link, VPCS i konzole rade. Napomena za UI: dve istovremene
  konzole na istom Docker čvoru obe odgovaraju na upit pozicije kursora (`ESC[6n`), pa se u ljusci pojave
  `^[[1;5R` znakovi; to je artefakt testa (dva klijenta na istoj konzoli), ne vežbe.

## Verzija RouterOS-a (2026-11-22)

Korisnik u GUI-ju nije imao opciju za pravljenje instance. Provereno na CHR 7.23.8 (jedina verzija u simulatoru):
`/routing bgp instance` postoji (parametri `as`, `router-id`, `name`...), `connection add` bez `instance=` traži
`instance:` (obavezno), `router-id` u `connection` i `template` daje `bad parameter router-id`. MikroTik dokumentacija:
od 7.20 su instance eksplicitne, a ranije se instanca određivala po router-id-u, a `as` i `router-id` su išli u samu
konekciju. Zadatak i rešenje sada imaju oba oblika; oblik za < 7.20 nije izvršen (nema te verzije u simulatoru).
