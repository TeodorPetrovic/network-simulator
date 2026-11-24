# Vežba 13 tests

```
python3 run-test.py          # student start state → every <pre data-dev> of the solution, real Flowdeck UI
python3 run-test.py --keep   # leave v17_* containers/networks
python3 topo13.py [--flowdeck]   # topology only (Lab 17 start state); topo13.py down
node screenshots.mjs <step>  # Flowdeck UI screenshots (driven by run-test.py)
```

Reuses `docs/5g-slicing/test/topo.py` (Lab 17 docker topology) but starts the switches like the
appliance (all ethN in `br0`, no `main-net`) and uses the real `flowdeck:latest` on port 3195.
`outputs.json` holds every captured output; `src/build.mjs` fills the solution PDFs from it.
