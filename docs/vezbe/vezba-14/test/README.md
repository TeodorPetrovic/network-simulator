# Vežba 14 – provera

`walkthrough.mjs` izvodi celu vežbu u pravom GNS3 projektu (import `../../gns3/Vezba-14.gns3project`,
lepljenje blokova iz `../../gns3/komande/vezba-14/`, klikovi kroz Flowdeck UI preko playwright-a,
pravi paketi sa hostova). Snima `../img/*.png`, `outputs.json`, JSON datoteke u `../../za-studente/vezba-14/`
i blok `../../gns3/komande/vezba-14/WEB-json.sh`.

```
gns3server --config <scratch.conf>                       # GNS3 2.2, docker, ubridge
GNS3=http://127.0.0.1:3180 node walkthrough.mjs          # sve, od uvoza projekta
GNS3=http://127.0.0.1:3180 node walkthrough.mjs destroy  # brisanje projekta
node ../src/build.mjs                                    # četiri PDF-a
python3 ../../za-studente/make-zips.py                   # zip datoteke za studente
```
