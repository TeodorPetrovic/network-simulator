# ns-tui: terminal manager

`ns-tui` is a terminal program (Rust, ratatui) for installing and watching a Network Simulator
host. It does not run or edit lab projects; that stays in the web UI.

Build and start (it sits next to the `network-simulator` binary and installs that one):

    cargo build --release        # builds both binaries
    target/release/ns-tui        # --url, --unit, --user|--system, --data-dir, --help

Defaults: controller `http://127.0.0.1:3080` (or `NS_URL`), unit `network-simulator`, systemd scope
auto-detected (user, then system).

| Tab | What it does |
|---|---|
| Overview | service state, CPU/RAM/load, KVM, free disk, runtime processes (qemu, vpcs, ubridge, dynamips), listening ports |
| Runtimes | programs found on this host (with versions, uBridge capabilities, Docker daemon access) next to what the controller reports; `i` installs missing packages (apt) |
| Computes | list, `a` add + connect, `c` connect, `d` disconnect, `x` delete |
| Projects | read-only list |
| Users | list, `a` add, `p` change my password, `t` enable/disable, `x` delete |
| Logs | live `journalctl` of the unit, `/` filter, scroll, `c` clear |
| Setup | install/reconfigure service, start/stop/restart/enable/disable, initial admin password, "use this host as a compute" info, uninstall |

Login: when auth is on, the TUI asks for the admin login (prefilled with the initial password from
`initial-admin-password.txt` in the data directory) and forces the first password change.

Install: user scope writes `~/.config/systemd/user/<unit>.service` and
`~/.config/network-simulator/<unit>.env` and enables the unit (optionally `enable-linger`). System
scope writes to `/etc/systemd/system` and `/etc/network-simulator` through `sudo` (the TUI suspends
to the terminal for the password prompt). For a compute host choose bind `0.0.0.0:3080`.
