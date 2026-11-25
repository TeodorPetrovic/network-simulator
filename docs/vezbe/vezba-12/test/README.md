# Vežba 12 – provera

`walkthrough.mjs` izvodi celu vežbu u pravom GNS3 projektu (import `../../gns3/Vezba-12.gns3project`,
dodavanje devetog kabla, lepljenje blokova iz `../../gns3/komande/vezba-12/` u telnet konzole, klikovi kroz Flowdeck UI preko
playwright-a, pravi paketi sa hostova). Snima `../img/*.png` i `outputs.json`, koje koristi PDF.

```
gns3server --config <scratch.conf>                       # GNS3 2.2, docker, ubridge
GNS3=http://127.0.0.1:3180 node walkthrough.mjs          # sve, od uvoza projekta
GNS3=http://127.0.0.1:3180 node walkthrough.mjs meter    # jedan korak na sačuvanom projektu
GNS3=http://127.0.0.1:3180 node walkthrough.mjs destroy  # brisanje projekta
node ../src/build.mjs                                    # četiri PDF-a
```
