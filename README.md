# Packet Forge

# DEVELOPER NOTE: THIS WAS MADE WITH GOOGLE ANTIGRAVITY. IF YOU DONT LIKE THIS, GET STUFFED.

A modern, standalone, pure-Rust graphical drag-and-drop **server rack, electrical power, and computer networking simulator**.

**Pure Simulation Only:** Zero real OS sockets, TUN/TAP interfaces, containers, or virtual machines—every Ethernet frame, MAC table, ARP cache, 802.1Q VLAN tag, STP bridge election, DHCP/DNS packet, OSPF route, NAT/LB/VPN session, and electrical/PoE power grid is simulated deterministically in memory inside `sim-core`.

---

## For AI Tutors & Assistants

Packet Forge ships with a complete, source-verified 5-file documentation suite in `docs/` written so any human or AI assistant can teach Packet Forge accurately—from first-launch basics to multi-site datacenter engineering—without guessing a single control, port name, IP, or behavior.

- **Start here:** **[docs/00-overview-and-ai-teaching-guide.md](docs/00-overview-and-ai-teaching-guide.md)** — Mental model, AI routing table, verified Starter Rack walkthrough, 60-second First Launch tutorial, 10-lesson hands-on curriculum, and Top 15 beginner mistakes.

### Full Documentation Suite
| Guide | What It Covers |
| :--- | :--- |
| **[00 — Overview & AI Teaching Guide](docs/00-overview-and-ai-teaching-guide.md)** | Mental model, AI tutor operating principles, exact Starter Rack inventory, 60-second First Launch walkthrough, 10-lesson progressive curriculum, Top 15 beginner mistakes |
| **[01 — UI Controls & Shortcuts](docs/01-ui-controls-and-shortcuts.md)** | Every toolbar button, sidebar, inspector card, bottom drawer tab, canvas gesture, Wire Opacity HUD, Minimap, `Ctrl+K` Quick Jump, and all keyboard/mouse shortcuts |
| **[02 — Hardware, Cables & Power Catalog](docs/02-hardware-cables-and-power-catalog.md)** | All **75 palette items** across **17 categories**, all **6 physical cable types**, AC power distribution, 6-pole breakers, ATS/UPS/PDU, PoE budgets, and all **5 built-in prefab templates** |
| **[03 — Networking Protocols & Services](docs/03-networking-protocols-and-services.md)** | L2 switching, ARP/ICMP/Traceroute, DHCP DORA & Auto-DNS, 802.1Q VLANs & Router-on-a-Stick, STP loop protection, Traffic Flows, Load Balancer VIP, 1-Click NAT & Port Forwarding, WAF/DDoS Scrubber, OSPF, WAN Failover & BGP, Site-to-Site VPN, and Mini-Terminal CLI |
| **[04 — NOC, Automation, Diagnostics & Files](docs/04-noc-automation-diagnostics-and-files.md)** | Live Faults & 1-Click `Fix` repairs, NOC KPIs & Syslog `Jump`, No-Code If-Then Automation Rules, 4 Provisioning Playbooks, Save/Load JSON v3 schema, and troubleshooting trees |

---

## Full Feature Set

### Physical Datacenter, Hardware & Wire Physics
- **75 Hardware & Rack Items Across 17 Searchable Categories:** `4U–16U` 19-inch Server Racks, passive rack gear (`Patch Panel 12P`, `Blanking Panel`, `Cable Manager`), L2/L3/Core/Aggregation/SAN Fibre Channel/InfiniBand NDR switches, Load Balancer (ADC), Firewalls, DDoS Scrubber / WAF, HSM, 5 specialized Server roles (`Web`, `Database`, `DNS`, `App`, `Hypervisor`) + `4U` `1400W` 8xGPU AI Training Nodes, Storage & NVR (`NAS`, `SAN`, `Object Storage`, `JBOD`, `Tape Library`, `NVR`), OOB Management & PTP Grandmaster timing, WAN/Telecom (`Internet / Cloud`, DOCSIS Cable Modem, CMTS/DSLAM, 5G/LTE Failover, Satellite/LEO), PoE PSE switches/injectors, Wireless/RF, Physical Security cameras & access control, VoIP/PBX, PoE IoT, Workstations/Endpoints, Office/Media, and Industrial/Edge.
- **6 Physical Patch Cable Types with Real Physics:**
  - `Cyan` (**Cat6 1G**, `12t`, `60W` PoE, `100m`), `Yellow` (**Cat6A 10G**, `7t`, `90W` PoE++, `100m`), `Green` (**Cat5e 100M**, `18t`, `15W` PoE, `100m`), `Violet` (**25G DAC**, `4t`, `0W` PoE, `5m` max), `Orange` (**100G Optical Fiber**, `3t`, `0W` PoE, `10 km`), and `Red` (**10G Carrier WAN**, `16t`, `0W` PoE, unlimited).
  - Enforces **Media Mismatch** checks (`fc*` requires Optical Fiber; `ib*` requires Fiber or DAC), **Max Reach** signal loss, **PoE cable limits**, and **bandwidth congestion/saturation drops**.
- **Full Electrical Power & PoE Grid:** `Wall Outlet (Mains)` (`2400W`), `Diesel Generator` (`12000W`), interactive 6-pole `Circuit Breaker Panel` (`4800W`, `CB-1`..`CB-6` at `15A`/`20A`/`30A` with live canvas switches), dual-feed `Auto Transfer Switch (ATS)`, `Rack UPS` with live battery drain & recharge, `Rack PDU` (`8` outlets), and IEEE `802.3af/at/bt` PoE budgets (`180W` / `740W` / `60W`).

### Networking Simulation (Phases 1–5)
- **Phase 1 — Auto-DHCP, Auto-DNS & Guided 1-Click `Fix`:** Full 4-step DHCP DORA (`Discover -> Offer -> Request -> Ack`), Auto-Register LAN Hostnames + custom DNS A-records (`ping <hostname>` & `nslookup <hostname>`), and 1-click guided **`Fix`** actions across Fault Banners, Packet Inspector drops, and `Ctrl+K`.
- **Phase 2 — 802.1Q VLANs & Deterministic STP:** Per-port Access (`VLAN 1/10/20/30/99`) and `Trunk (All)` modes, 1-click **Router-on-a-Stick (`+ Add VLAN Gateway`)** with optional per-VLAN DHCP pools, safe **Broadcast Storm / Switch Loop** detection (storm cap keeps UI smooth), and deterministic **IEEE 802.1D STP** Root Bridge election (`ROOT`, `DESG`, `BLK`) with instant failover.
- **Phase 3 — Live Traffic, Load Balancing, 1-Click NAT & WAF:** Synthetic **Traffic Generator** (`HTTP`, `Video`, `Backup`, `AI Sync`, `DDoS Flood`) + **Ambient Traffic** auto-streams, live cable utilization bars & saturation drops, **Load Balancer (ADC)** Virtual IP (`Round Robin` / `Least Load`), `Auto-Discover Backend Servers` & automatic health failover, **1-Click Internet NAT** (with synthetic RFC 5737 public IP if unconfigured) + **Port Forwarding**, and **DDoS Scrubber / WAF Shield**.
- **Phase 4 — OSPF Auto-Routing, WAN Failover & Site-to-Site VPN:** 1-click **OSPF Area-aware Auto-Routing** (prefers lowest-latency paths and reconverges on link cuts), **Primary/Backup WAN Failover** with optional **BGP ASN**, and 1-click encrypted **Site-to-Site VPN Tunnels** (`VPN-ENC` violet shield packets) bridging private LANs across `Internet / Cloud`.
- **Phase 5 — Live NOC, Syslog, If-Then Automation & Provisioning Playbooks:** Collapsible bottom drawer with **Packet Inspector**, **NOC & Syslog** (4 live KPI cards, Top Utilized Links, filterable Syslog stream with 1-click **`Jump`**), **No-Code If-Then Automation Rules** (6 triggers x 5 actions with cooldown & fire counters), and **4 Atomic 1-Click Undoable Provisioning Playbooks** (`Configure LAN DHCP & DNS`, `Enable OSPF Everywhere`, `Isolate Cameras (VLAN 20)`, `Enable Edge NAT & WAF`).

### Canvas, Templates & Workspace QoL
- **Organization & Visual Clarity:** Colored **Floor Zones**, **Sticky Notes**, 20px **Grid Snap** (`G`, `Alt` bypass), **Align & Distribute**, **Quick Auto-IP**, custom cable bend waypoints, per-cable-type **Wire Opacity HUD** (solo/dim/hide), interactive corner **Minimap** (`M`), and **`Ctrl+K` Quick Jump & Command Palette**.
- **Templates & Files:** **5 built-in prefab templates** (`Core Network Rack`, `Branch PoE Closet`, `Storage & SAN Pod`, `8xGPU AI Cluster Pod`, `Redundant A/B Power Plant`) + user-saved custom templates, **100-step Undo/Redo**, cursor-relative Copy/Paste, built-in per-device **Mini-Terminal CLI** (`ping`, `nslookup`, `traceroute`, `ip addr`, `arp -a`, `route`, `mac`), and versioned `.json` Save/Load (with custom file browser, drag-and-drop, and CLI launch argument).

---

## Workspace Architecture

```text
packet-forge/
├── crates/
│   ├── sim-core/          # Headless deterministic discrete-event simulation engine (zero UI deps)
│   │   └── src/           # device.rs, topology.rs, engine.rs, packet.rs, tables.rs, events.rs, cli.rs, types.rs
│   └── sim-app/           # Standalone desktop GUI built with eframe / egui
│       └── src/           # main.rs, app.rs, canvas.rs, inspector.rs, palette.rs, event_log.rs,
│                          # noc_panel.rs, quick_jump.rs, templates.rs, file_dialog.rs, theme.rs
├── docs/                  # Complete 5-file human & AI tutor documentation suite
└── assets/                # Application icons (packet-forge.svg / packet-forge.png)
```

---

## Build, Test & Run

Requires a recent Rust toolchain (workspace uses Rust Edition `2024`).

```bash
# Run all headless simulation and UI unit tests
cargo test --workspace

# Build optimized release binary
cargo build -p sim-app --release

# Launch Packet Forge (starts with the pre-wired Starter Rack, paused — press Space or click Play)
cargo run -p sim-app --release

# Launch Packet Forge and open an existing topology .json directly
cargo run -p sim-app --release -- /path/to/my-topology.json
```

> **Quick Tip on First Launch:** The simulation starts **paused** (`T:00000`) so you can inspect the rack before traffic moves. Press **`4`** (`Ping`) and click **`PC-1` -> `WEB-SRV`** (auto-plays!) or press **`Space`** anytime to play/pause.
