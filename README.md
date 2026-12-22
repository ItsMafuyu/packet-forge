# Packet Forge

# DEVELOPER NOTE: THIS WAS MADE WITH GOOGLE ANTIGRAVITY. IF YOU DONT LIKE THIS, GET STUFFED.

A modern, standalone, pure-Rust graphical drag-and-drop server rack, power, and networking simulator.

**Pure Simulation Only:** Zero real sockets, TUN/TAP interfaces, containers, or OS networking—all frames, MAC tables, ARP caches, routing tables, firewall ACLs, ICMP packets, and electrical power grids are simulated deterministically in memory inside `sim-core`.

## Features
- **19-Inch Server Racks:** Place `8U` or `12U` cabinets on an infinite zoomable/pannable dark grid canvas and snap rack-mountable hardware into exact U-slots.
- **Hardware Lineup:**
  - *Network Gear (1U):* Layer 2 Switch (dynamic MAC learning & flooding), Layer 3 Router (routing table & TTL decrement), Firewall (ordered Allow/Deny ACL rules).
  - *Specialized Servers:* Web Server (`1U`), Database Server (`2U`), DNS Server (`1U`), App Server (`1U`), Hypervisor (`2U`).
  - *Storage:* NAS Storage (`2U`), SAN Array (`2U`), Object Storage (`1U`), JBOD Disk Shelf (`2U`), Backup / Tape Library (`2U`).
  - *Power:* Wall Outlet / Mains (`2400W`), Rack UPS (`2U`, live battery backup & drain/recharge), Rack PDU (`1U`, 8-outlet load meter & overload breaker).
  - *Endpoints & External:* PC / Workstation, Laptop, Internet / Cloud (`8.8.8.8`).
- **Routable Patch Cables & AC Power Cords:** Color-coded Cat6/Fiber RJ45 patch cables on the right cable rail and live AC power cords on the left power bus—drag any cable or `+` handle to route custom bends.
- **Layer-Filtered Opacity:** Independent `0%–100%` opacity sliders for **Data**, **Power**, and **Gear** layers plus quick-solo shortcuts (`1`–`4`).
- **Live OSI Packet Inspector & Built-in CLI:** Collapsible bottom event log plus per-device simulated terminal (`ping`, `traceroute`, `ip addr`, `arp -a`, `route`, `mac`).
- **Topology Save/Load:** Export and import complete rack, cabling, power, and device configs to `.json`.

## Workspace Layout
- `crates/sim-core` — Headless deterministic discrete-event simulation engine + unit tests (zero UI dependencies).
- `crates/sim-app` — Standalone desktop GUI built with `eframe` / `egui`.
- `assets/packet-forge.svg` — Application icon.

## Build & Run
```bash
# Run unit tests
cargo test --workspace

# Run desktop application (release mode)
cargo run -p sim-app --release
```
