# Vežba 10 – izgradnja PDF-ova i plan testa

Izlaz: `../Vezba-10-zadatak.pdf` (samo zadatak), `../Vezba-10-resenje.pdf` (zadatak + rešenje),
`../Vezba-10-kompletno.pdf` (uvod u BGP + zadatak + rešenje). Ulaz: `../task/{zadatak,resenje}.frag.html`,
`intro.frag.html`, `style.css`. Brojevi slika se u svakom PDF-u numerišu redom.

    cd docs/vezbe/vezba-10/src && node build.mjs

Zahteva `playwright-core` iz `/home/teodor/projects/learn-core/node_modules` i Chromium
`/home/teodor/.cache/ms-playwright/chromium-1248`. Build javlja grešku ako je neka linija u `pre` bloku duža od
108 znakova (duge komande se prelamaju sa `\`). Izlazi u rešenju su stvarni izlazi iz simulatora (provera: `../test-simulator/`); neproverena mesta se u budućnosti
mogu označiti HTML komentarom `TO-VALIDATE`.

## Uređaji i slike

| Čvor | Slika / šablon | Adapteri | Napomena |
|---|---|---|---|
| FRR1 | appliance FRRDocker (`frr-docker.gns3a`, slika `gns3/frr:latest`, FRR 10.3), bez početne komande | 3 (eth0 LAN, eth1 R-A, eth2 FRR2) | ~100 MB RAM; konzola je vtysh |
| FRR2 | isto | 2 (eth0 FRR1, eth1 FRR3) | |
| FRR3 | isto | 3 (eth0 R-A, eth1 FRR2, eth2 WEB) | |
| R-A | MikroTik CHR 7.x (QEMU) | 2 (ether1 FRR1, ether2 FRR3) | 256 MB RAM, `admin` bez lozinke, nova lozinka `Vezba10admin` |

U simulatoru Docker čvor povezuje kabl kao adapter 0 / port N (ethN), QEMU čvor kao adapter N / port 0.
| PC1, WEB | VPCS | 1 | |

Sa `docker`-om se pokreću samo FRR slike i VPCS; ukupno ~0,5 GB RAM-a uz CHR.
Blokovi `<pre data-dev="frr1 frr2 frr3|ra|pc1|web">` u `resenje.frag.html` izvršavaju se doslovno redom (FRR blokovi u
vtysh-u čvora, a blokovi sa `exit` ... `vtysh` u ljusci, `ra` kroz RouterOS konzolu, `pc1`/`web` red po red kroz VPCS). `data-wait="..."` označava da se pre bloka
čeka (do ~60 s) da BGP sesije/rute stignu u očekivano stanje.

## Plan testa (za simulator)

1. Napraviti topologiju: 4 rutera, PC1, WEB, kablovi prema tabeli u zadatku. Pokrenuti sve čvorove.
   PASS: svi čvorovi Running; R-A traži promenu lozinke pri prvoj prijavi.
2. FRR1/FRR2/FRR3: blok iz koraka 1 (`exit`, petlja `rp_filter=0`, `vtysh`). PASS: čvor sam pokreće zebra/bgpd/ospfd/staticd
   (`show daemons`), konzola je u vtysh-u; bez petlje `trace` ispisuje `* * *` za treći hop, sa petljom 10.0.24.2.
3. Korak 2 (adrese). PASS: `show interface brief` ima sve adrese iz tabele (posebno `lo` 198.51.100.1/24 na FRR3);
   `ping` FRR1-10.0.12.2, FRR1-10.0.13.2, FRR3-10.0.24.1, FRR3-10.0.34.1, PC1-192.168.10.1 uspevaju.
4. Korak 3 (FRR1–FRR2–FRR3). PASS: `show ip bgp summary` na FRR2 ima dva suseda Established (PfxRcd 0).
5. Korak 4 (R-A). PASS: `/routing bgp session print` na R-A: obe sesije `E`; FRR1 i FRR3 imaju po dva suseda Established.
   FAIL-tragovi: sintaksa `remote.as`, `hold-time`, `keepalive-time`, `router-id`, `output.network`; zapisati ispravan oblik.
6. Korak 5 (prefiksi). PASS: FRR1 `show ip bgp` ima 5 prefiksa/7 putanja (9 tek posle koraka 8) (2.2.2.2/32, 3.3.3.3/32, 192.168.10.0/24,
   198.51.100.0/24, 203.0.113.0/24); `ping`/`trace` PC1 -> 203.0.113.10 uspeva, 4 hopa; zabeležiti izabranog provajdera
   (A ili B) i razlog (`best (...)`), zameniti u rešenju. Proveriti da R-A prosleđuje rute (3.3.3.3 stiže na FRR1 preko R-A).
7. Korak 6 (prepend). PASS: putanja kroz FRR2 ima AS-path `65003 65004 65004 65004`, kroz R-A `65002 65004` je `best`;
   trace ide kroz 10.0.12.2.
8. Korak 7 (local-pref). PASS: 203.0.113.0/24 preko 10.0.13.2 ima LocPrf 200 i `>`; 198.51.100.0/24 i dalje preko R-A;
   trace 203.0.113.10 prolazi 10.0.13.2 i 10.0.34.2, trace 198.51.100.1 prolazi 10.0.12.2.
9. Korak 8 (filtriranje). (a) pre filtera FRR3 `show ip bgp regexp _65001_` pokazuje tranzitne putanje za 2.2.2.2/32 i
   3.3.3.3/32; posle (b)+(c) samo 192.168.10.0/24 (dve putanje); na R-A `/ip route print where bgp` ima samo
   192.168.10.0/24 od FRR1. PASS: ping PC1 -> WEB radi. Proveriti i sintaksu `/routing filter rule` i `input.filter`.
10. Korak 9 (otkaz). (a) Paralelno `ping 198.51.100.1 -c 40` na PC1 i `ip link set eth1 down` na FRR1. PASS: sused 10.0.12.2
    Active, jedna putanja kroz 10.0.13.2, trace kroz FRR2, ping bez gubitaka (fast external failover); posle
    `ip link set eth1 up` sesija Established za nekoliko sekundi i 198.51.100.0/24 ponovo `best` kroz 10.0.12.2.
    (b) `/interface disable ether1` na R-A: sesija pada posle hold time-a (9 s), ping gubi 4–5 odgovora.
11. Za svaki `TO-VALIDATE` komentar: uporediti stvaran izlaz sa prikazanim i ispraviti `resenje.frag.html`; ponovo
    izgraditi PDF-ove i proveriti stranice (bez prelivanja, linije u `pre` < 108 znakova).
