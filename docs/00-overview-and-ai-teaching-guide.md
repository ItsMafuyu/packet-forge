# Packet Forge — Overview, Master Documentation Index & AI Teaching Guide

This is the master entry point for **Packet Forge**, a standalone, pure-Rust graphical server rack, electrical power, and computer networking simulator. It is designed both as a quick-start handbook for humans and as a **complete zero-hallucination teaching playbook for AI tutors and assistants**.

> **For AI Assistants:** Read this file first before answering user questions or coaching hands-on labs. Every device name, IP address, port label, shortcut, toggle, fault message, and playbook in this documentation suite is verified directly against the Rust source code in `crates/sim-core` and `crates/sim-app`. Never invent controls, CLI commands, ports, or hardware specs—consult the routing table below to pull exact facts from the right reference file.

---

## 1. Documentation Suite & AI Routing Table

The Packet Forge documentation is organized into five focused files:

| File | Scope | When an AI Assistant Should Read It |
| :--- | :--- | :--- |
| **[00-overview-and-ai-teaching-guide.md](./00-overview-and-ai-teaching-guide.md)** *(this file)* | Mental model, AI tutor rules, exact Starter Rack walkthrough, 60-second First Launch tutorial, 10-lesson hands-on curriculum, Top 15 beginner mistakes | Always read first; use for onboarding, guided lessons, Starter Rack questions, or coaching stuck beginners |
| **[01-ui-controls-and-shortcuts.md](./01-ui-controls-and-shortcuts.md)** | Window layout, top toolbar, left palette, right inspector, bottom drawer, canvas interactions, wire routing & opacity HUD, minimap, `Ctrl+K` Quick Jump, complete keyboard/mouse shortcuts | User asks *"Where is button X?"*, *"How do I pan/zoom/bend cables/select multiple items?"*, or asks for any shortcut |
| **[02-hardware-cables-and-power-catalog.md](./02-hardware-cables-and-power-catalog.md)** | All **75 palette items** across **17 categories** (U-height, ports, watt draw, PoE class), all **6 physical cable specs** (speed, latency, PoE max, reach, optical/IB rules), electrical power/6-pole breakers/ATS/UPS/PDU, and all **5 built-in prefab templates** | User asks about specific hardware specs, port names, wattages, PoE budgets, cable physics, media mismatches, or prefab templates |
| **[03-networking-protocols-and-services.md](./03-networking-protocols-and-services.md)** | L2 MAC learning, ARP, ICMP & Traceroute, DHCP DORA & Auto-DNS, 802.1Q VLANs/Trunks/Router-on-a-Stick, STP loop protection, Synthetic Traffic/Saturation, Load Balancer VIP, 1-Click NAT & Port Forwarding, WAF/DDoS Scrubber, OSPF, WAN Failover/BGP, Site-to-Site VPN, and Mini-Terminal CLI | User asks *how* a protocol behaves in Packet Forge, how to configure DHCP/DNS/VLANs/STP/LB/NAT/WAF/OSPF/WAN/VPN, or what CLI commands exist |
| **[04-noc-automation-diagnostics-and-files.md](./04-noc-automation-diagnostics-and-files.md)** | Live Faults & all 5 `QuickFix` repair actions, NOC KPI dashboard & Syslog stream, No-Code If-Then Automation Rules (6 triggers, 5 actions), all 4 1-Click Provisioning Playbooks, Save/Load JSON v3 schema & file paths, and systematic troubleshooting decision tree | User asks about faults/warnings, NOC/Syslog, building automation rules, running playbooks, editing/saving `.json` topologies, or diagnosing complex failures |

---

## 2. Fundamental Mental Model & AI Tutor Operating Principles

### 2.1 Pure In-Memory Deterministic Simulation
- **Zero OS Networking:** Packet Forge runs 100% deterministically in memory (`sim-core` headless discrete-event engine + `sim-app` desktop UI built on `eframe`/`egui`). It never opens OS sockets, TUN/TAP interfaces, containers, or virtual machines.
- **Discrete Tick Clock:** At `1.0x` speed, the engine runs at **24 ticks/second** (adjustable from `0.25x` to `4.0x` via the top toolbar speed control, or advanced one tick at a time with **Step** / `.`).
- **Starts PAUSED by Default:** On first launch, after loading a `.json` file, or after clicking **File v -> Starter Rack** / **Clear Canvas**, `playing` is **`false`** (top toolbar shows amber **`Play`** and frozen `T:00000`).
  - *Auto-Play Nuance:* Certain explicit traffic actions automatically unpause the simulation: dispatching a **Ping** (`4`/`P`), running `ping`/`nslookup`/`traceroute` in a device's **Terminal**, clicking **Renew Lease**, spawning/enabling a **Traffic Flow** or **Ambient Traffic**, or clicking a **Fix** / **Playbook** button that queues live frames.
  - *Manual Play Required:* Wiring a new DHCP-enabled PC, flipping a power breaker OFF to observe UPS battery drain, testing OSPF Hellos, or firing **If-Then Automation Rules** while paused will **wait** until the user presses **`Space`** or clicks **`Play`**. When DHCP packets queue while paused, the canvas shows the toast: `"DHCP Discover queued (press Space to run)"`.

### 2.2 The Physical-First Workflow Rule
Unlike abstract diagramming tools, Packet Forge enforces physical datacenter constraints before Layer 2/Layer 3 packets can flow:

1. **Cabinet First (Rack Mounting):** Any item tagged `1U`, `2U`, `4U`, or `0W` (passive rack gear) **must** be mounted inside a **Server Rack** (`4U–16U` cabinet). Dropping rack hardware onto the empty floor canvas is rejected with an amber warning. Only floor-standing devices (`FLR` and `PoE` pills—PCs, Laptops, Wall Outlets, Breakers, Generators, Cooling Units, Cloud, Modems, PoE endpoints, Media Converters, PoE Injectors) can sit directly on the floor.
   - *Shortcut:* Single-clicking a rack-mountable card in the left **Hardware Palette** auto-mounts it into the topmost available U-slot of the currently selected rack (or the first rack with space).
2. **Power Second (Electrical & PoE Grid):** Every device except `Internet / Cloud` and passive `0W` accessories (`Patch Panel`, `Blanking Panel`, `Cable Manager`) must be energized to forward frames or answer CLI commands:
   - **AC Power Chain:** `Wall Outlet (Mains)` (`2400W`, 4 outlets) or `Diesel Generator` (`12000W`, 6 outlets) -> optional `Circuit Breaker Panel` (`4800W`, 6 branch circuits `CB-1`..`CB-6`) / `Auto Transfer Switch` (`2400W`, dual A/B inputs, 6 outlets) -> `Rack UPS` (`1500W`, 4 outlets, battery backup) -> `Rack PDU` (`1800W`, 8 outlets) -> Active Hardware.
   - **Power over Ethernet (PoE):** The 12 PoE Powered Devices (`PoE` pill: Wi-Fi APs, IP/PTZ Cameras, VoIP Phones, Door Access, IoT Sensors, etc.) do **not** take AC power cords—they draw power automatically over **copper** patch cables (`Cat5e` up to `15W`, `Cat6` up to `60W`, `Cat6A` up to `90W`) from an energized PoE PSE (`PoE+ Switch 6P` `180W`, `PoE++ Switch 24P` `740W`, or `PoE++ Injector` `poe0` port `60W`).
3. **Matching Physical Media Third (Patch Cables):** Patch cables are not cosmetic colors—each of the 6 cable types carries real bandwidth, latency, PoE wattage, reach limit, and medium compatibility:
   - `Cyan` (**LAN — Cat6 1G**): `1 Gbps`, `12` ticks, `60W` PoE, `100m` (`1200px`) max reach.
   - `Yellow` (**Uplink — Cat6A 10G**): `10 Gbps`, `7` ticks, `90W` PoE++, `100m` (`1400px`) max reach.
   - `Green` (**Mgmt — Cat5e 100M**): `100 Mbps`, `18` ticks, `15W` PoE, `100m` (`1100px`) max reach.
   - `Violet` (**Server — 25G DAC**): `25 Gbps`, `4` ticks, `0W` PoE, `5m` (`550px`) max reach.
   - `Orange` (**Fiber — 100G Optical**): `100 Gbps`, `3` ticks, `0W` PoE, `10 km` (unlimited canvas reach), optical.
   - `Red` (**WAN — 10G Carrier**): `10 Gbps`, `16` ticks, `0W` PoE, unlimited reach.
   - *Strict Media Rules:* Fibre Channel (`fc*`) ports require **Orange Fiber**; InfiniBand (`ib*`) ports require **Orange Fiber** or **Violet DAC**.

### 2.3 How an AI Tutor Should Coach Effectively
- **Always Check the 5-Point Readiness Chain First:** Before debugging routing or protocols, ask or check:
  1. **Is the simulation playing?** (Top bar says `Pause` and `T:` is incrementing; if not, press `Space`.)
  2. **Is every device along the path powered?** (Green power LED / not dark, no tripped breaker, PoE device fed by a PoE PSE over copper.)
  3. **Are the patch cables healthy?** (No `LINK DOWN`, `MEDIA MISMATCH`, or `MAX REACH` red badges; ports have `Up` checked.)
  4. **Are IPs, masks, gateways, and DNS configured?** (Remember: newly placed end devices default to `Auto (DHCP)` and need a powered DHCP server + running clock to lease an IP.)
  5. **Is a VLAN, STP blocking port, Firewall ACL, or missing NAT blocking traffic?**
- **Teach GUI-First, Then CLI/Manual:** Packet Forge is engineered around progressive disclosure. Always introduce 1-click GUI workflows first—inline **`Fix`** buttons (in Fault Banners, Packet Inspector drops, and `Ctrl+K`), **Auto-DHCP**, **Auto-DNS**, **+ Add VLAN Gateway**, **Enable STP Loop Protection**, **Enable Internet NAT**, **Enable OSPF Auto-Routing**, **+ Link Site-to-Site VPN**, **Auto-Assign Rack IPs**, and **Provisioning Playbooks**—before asking beginners to hand-type static routes, masks, or CLI commands.
- **Encourage Experimentation Safely:** Remind learners that **`Ctrl+Z`** provides **100 steps of structural Undo** (including Playbooks and QuickFixes as single atomic undo steps), **`R`** resets live ARP/MAC/logs/battery without deleting hardware, and **File v -> Starter Rack** restores the clean starter lab at any time.

---

## 3. Exact Starter Rack Walkthrough

When Packet Forge launches without a `.json` file argument (or when clicking **File v -> Starter Rack**), it loads `build_starter_topology()` from `crates/sim-core/src/topology.rs`.

### 3.1 Starter Rack & Floor Device Inventory
- **Cabinet:** `CORE-RACK-01` (`10U` cabinet at world position `(115, 0)`) — **Slots `5U` and `8U` are open.**
- **Total Active Power Draw:** **`635W`** (`635W • OK` in the top toolbar health pill, zero faults).
- **Unified LAN Subnet:** `192.168.1.0/24` (`255.255.255.0`), default gateway & DNS server at `192.168.1.1` (`RTR-1`).

| Location | U-Slot | Name | Hostname | Hardware Kind / Role | Ports | IPv4 / Mask | Gateway & DNS | Services / Special Config | Power Feed | Own Draw (Total Load) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `CORE-RACK-01` | `1U` | **`RTR-1`** | `rtr-edge-1` | Router L3 (`1U`) | `eth0`..`eth3` (`eth1`–`eth3` free) | `eth0`: `192.168.1.1/24` (Static) | — | **DHCP Server ON** (`192.168.1.100`–`.200`, mask `/24`, GW `192.168.1.1`, DNS `192.168.1.1`); **DNS Server ON** (`Auto-Register LAN Hostnames` ON) | `PDU-1` | `35W` |
| `CORE-RACK-01` | `2U` | **`SW-1`** | `sw-core-1` | Switch 6P L2 (`1U`) | `fa0/1`..`fa0/6` (`fa0/6` free) | Layer 2 (no IP) | — | All ports `VLAN 1 (Default)`, STP OFF | `PDU-1` | `45W` |
| `CORE-RACK-01` | `3U` | **`PDU-1`** | `pdu-core-1` | Rack PDU 8-Outlet (`1U`) | `mgmt0` (unplugged) | — | — | 8 AC outlets (`4/8` used, `4` free), `1800W` breaker limit | `UPS-1` | `5W` (`320W` total) |
| `CORE-RACK-01` | `4U` | **`WEB-SRV`** | `web-01.lan` | Web Server (`1U`) | `eth0`, `eth1` (`eth1` free) | `eth0`: `192.168.1.20/24` (Static) | GW `192.168.1.1`, DNS `192.168.1.1` | HTTP/HTTPS Web Server | `PDU-1` | `140W` |
| `CORE-RACK-01` | `5U` | *(Empty)* | — | — | — | — | — | Open `1U` slot | — | — |
| `CORE-RACK-01` | `6U–7U` | **`NAS-1`** | `nas-01.lan` | NAS Storage (`2U`) | `eth0`, `eth1` (`eth1` free) | `eth0`: `192.168.1.50/24` (Static) | GW `192.168.1.1`, DNS `192.168.1.1` | RAID 5 (SMB/NFS), 48 TB, 6 bays | `PDU-1` | `95W` |
| `CORE-RACK-01` | `8U` | *(Empty)* | — | — | — | — | — | Open `1U` slot | — | — |
| `CORE-RACK-01` | `9U–10U` | **`UPS-1`** | `ups-core-1` | Rack UPS Battery (`2U`) | `mgmt0` (unplugged) | — | — | 4 AC outlets (`1/4` used, `3` free), `1500W` breaker limit, `100%` battery | `MAINS-1` | `15W` (`335W` total) |
| Floor `(-300, -135)` | Floor | **`PC-1`** | `pc-1.lan` | PC / Desktop | `eth0` | `eth0`: `192.168.1.10/24` (Static) | GW `192.168.1.1`, DNS `192.168.1.1` | Workstation endpoint | `MAINS-1` | `150W` |
| Floor `(-300, 40)` | Floor | **`PC-2`** | `pc-2.lan` | PC / Desktop | `eth0` | `eth0`: `192.168.1.11/24` (Static) | GW `192.168.1.1`, DNS `192.168.1.1` | Workstation endpoint | `MAINS-1` | `150W` |
| Floor `(-300, 215)` | Floor | **`MAINS-1`** | `mains-wall-1` | Wall Outlet (Mains) | *(0 data ports)* | — | — | 4 AC outlets (`3/4` used, **`1` free**), `2400W` breaker limit | Utility Mains | `0W` (`635W` total) |

### 3.2 Starter Patch Cables (5 Links)

| Link | Endpoint A | Endpoint B | Cable Color / Spec | Speed & Default Latency |
| :--- | :--- | :--- | :--- | :--- |
| 1 | `PC-1:eth0` | `SW-1:fa0/1` | **Cyan** — Cat6 Copper (`LAN`) | `1 Gbps` (`12` ticks) |
| 2 | `PC-2:eth0` | `SW-1:fa0/2` | **Cyan** — Cat6 Copper (`LAN`) | `1 Gbps` (`12` ticks) |
| 3 | `SW-1:fa0/3` | `RTR-1:eth0` | **Yellow** — Cat6A Shielded (`Uplink`) | `10 Gbps` (`7` ticks) |
| 4 | `SW-1:fa0/4` | `NAS-1:eth0` | **Green** — Cat5e Mgmt (`Mgmt`) | `100 Mbps` (`18` ticks) |
| 5 | `SW-1:fa0/5` | `WEB-SRV:eth0` | **Violet** — SFP28 DAC Twinax (`DAC`) | `25 Gbps` (`4` ticks) |

### 3.3 Starter AC Power Grid (8 Power Cords)
```text
MAINS-1 (Wall Outlet, 635W / 2400W, 3/4 outlets used)
 ├──> PC-1 (150W)
 ├──> PC-2 (150W)
 └──> UPS-1 (15W own -> 335W / 1500W, 1/4 outlets used, 100% Battery)
       └──> PDU-1 (5W own -> 320W / 1800W, 4/8 outlets used)
             ├──> RTR-1   (35W)
             ├──> SW-1    (45W)
             ├──> WEB-SRV (140W)
             └──> NAS-1   (95W)
```

---

## 4. The 60-Second "First Launch" Guided Tutorial

An AI tutor can walk any brand-new user through these five steps right on the default Starter Rack to build instant intuition for the entire simulator:

1. **Orient (10 seconds):**
   - Point out the 4 workspace regions: **Top Toolbar** (`Play`, `T:00000`, `Select`/`Patch`/`Power`/`Ping`, `Traffic v`, `635W • OK`), **Left Hardware Palette** (`75` items + `Templates`), **Center Canvas** (`CORE-RACK-01`, `PC-1`, `PC-2`, `MAINS-1`), **Right Inspector** (`Config`/`Tables`/`Terminal`), and **Bottom Drawer** (`Packet Inspector`, `NOC & Syslog`, `Automation`).
   - Note that the simulation starts **PAUSED** (`Play` button shown in amber).
2. **Send Your First Animated Ping (15 seconds):**
   - Press **`4`** (or **`P`**, or click **`Ping`** in the top toolbar).
   - Click **`PC-1`**, then click **`WEB-SRV`** inside `CORE-RACK-01` (`4U`).
   - *What happens:* The clock automatically starts playing (or press **`Space`** if manually paused). Watch yellow **`ARP-REQ` / `ARP-REP`** orbs discover `WEB-SRV`'s MAC address via `SW-1`, followed by a blue **`ICMP-REQ`** orb and green **`ICMP-REP`** orb returning to `PC-1`. Look at the bottom **Packet Inspector** to trace every hop.
3. **Test Auto-DNS in the Mini-Terminal (10 seconds):**
   - Press **`1`** (`Select`), click **`PC-1`**, and open the **`Terminal`** tab in the Right Inspector.
   - Click the quick-command button **`ping web-srv`** (or type `ping web-srv` or `ping web-01.lan` and press `Enter`).
   - *What happens:* Teal **`DNS-QRY`** / **`DNS-RES`** orbs fly to `RTR-1` (`192.168.1.1`), resolve `web-srv` -> `192.168.1.20` via `Auto-Register LAN Hostnames`, and immediately dispatch the ICMP ping.
4. **Watch Plug-and-Play 4-Step DHCP DORA (15 seconds):**
   - In the left **Hardware Palette**, expand **COMPUTING ENDPOINTS** (or search `pc`) and drag **`PC / Desktop`** onto the floor canvas below `PC-2`. It spawns as **`PC-3`** with **`Auto (DHCP)`** enabled by default.
   - Press **`3`** (`Power`), click **`MAINS-1`**, then click **`PC-3`** (uses `MAINS-1`'s 4th outlet).
   - Press **`2`** (`Patch`), ensure the cable dropdown is **`Cyan` (`LAN 1G`)**, click **`PC-3`** -> `eth0`, then click **`SW-1`** -> `fa0/6`.
   - Ensure the simulation is playing (**`Space`**). Watch teal **`DHCP-DISC` -> `DHCP-OFFR` -> `DHCP-REQ` -> `DHCP-ACK`** packets exchange with `RTR-1`. Select `PC-3` to see it leased `192.168.1.100/24`, Gateway `192.168.1.1`, and DNS `192.168.1.1` automatically!
5. **Pull Utility Mains & Watch Live UPS Battery Failover (10 seconds):**
   - Press **`1`** (`Select`), click **`MAINS-1`**, and uncheck **`Mains Breaker ON`** in the Right Inspector (under **POWER & ELECTRICAL**). Ensure the clock is playing (**`Space`**).
   - *What happens:* `PC-1`, `PC-2`, and `PC-3` immediately go dark (`NO POWER (OFF)`), while **`UPS-1`** seamlessly switches to **`ON BATTERY`** (`335W`), keeping `RTR-1`, `SW-1`, `PDU-1`, `WEB-SRV`, and `NAS-1` online as its battery percentage counts down. Open the bottom **`NOC & Syslog`** tab to see the **`WARN` `POWER`** transition logged live. Re-check **`Mains Breaker ON`** to watch `UPS-1` recharge back to `100%`!

---

## 5. 10-Lesson Progressive Hands-On Curriculum

AI tutors can deliver these lessons one by one interactively. Each lesson specifies exact UI controls verified against the codebase.

---

### Lesson 1: Navigation, Inspection, Ping Tool & Live Packet Inspector
- **Goal:** Master viewport navigation, device inspection tabs (`Config`, `Tables`, `Terminal`), clock control (`Play`/`Pause`/`Step`), and packet-level hop tracing.
- **Prerequisites:** Default Starter Rack (**File v -> Starter Rack**).
- **Exact UI Steps:**
  1. Practice canvas controls: **Mouse Wheel** to zoom at cursor, **Right-Drag** or **Middle-Drag** to pan, **`F`** (or `Ctrl+1`) to fit topology, **`Ctrl+0`** (or `Home`) to reset zoom to `100%`.
  2. In **Select** mode (`1` or `V`), click **`SW-1`** (`2U` in `CORE-RACK-01`). Inspect its **Config** and **Tables** tabs (note `MAC ADDRESS TABLE (CAM)` is empty before traffic).
  3. Press **`4`** (`Ping`), click **`PC-1`**, then click **`NAS-1`** (`6U–7U`).
  4. While packets are in flight, press **`Space`** to pause mid-flight, then press **`.`** (**Step**) several times to watch an Ethernet frame advance tick-by-tick across the Cyan and Green cables. Press **`Space`** to resume.
  5. In the bottom **Packet Inspector** drawer (toggle with **`L`**), click filter tabs **`ARP`**, then **`ICMP`**, then **`All`**. Click any `SW-1:fa0/1` entry in the **Node / Port** column to jump focus directly to `SW-1`.
  6. Open `SW-1` -> **Tables** (or **Terminal** -> click **`mac`**) and `PC-1` -> **Tables** (`ARP CACHE`).
- **What the User Should See:**
  - Yellow ARP broadcast (`ARP-REQ`) flooded by `SW-1` to all ports except `fa0/1`, unicast `ARP-REP` from `NAS-1`, then unicast blue `ICMP-REQ` and green `ICMP-REP`.
  - `SW-1`'s MAC table learns `PC-1` on `fa0/1` and `NAS-1` on `fa0/4`; `PC-1`'s ARP cache stores `192.168.1.50` with a `1200t` TTL countdown.
- **Verification Check:** Run `arp -a` in `PC-1`'s **Terminal** and confirm `192.168.1.50` is cached; run `mac` in `SW-1`'s **Terminal** and confirm both `fa0/1` and `fa0/4` appear.

---

### Lesson 2: Building a Rack from Scratch & Wiring AC Power, UPS, PDU & 6-Pole Breakers
- **Goal:** Build a powered datacenter rack from an empty canvas, wire a 6-pole **Circuit Breaker Panel**, observe a real overload trip & reset, and add A/B **ATS + Diesel Generator** redundancy.
- **Prerequisites:** Start clean via **`Ctrl+N`** (or **File v -> Clear Canvas (Ctrl+N)**).
- **Exact UI Steps:**
  1. From the left palette (**RACKS & PASSIVE**), drag **`Server Rack`** (`8U` default) onto the canvas. Click the rack header and slide **Height (U)** to **`10U`** in **CABINET SETTINGS**.
  2. Mount rack hardware (drag into U-slots or click to auto-mount): **`Router L3`** (`1U`), **`Switch 6P L2`** (`1U`), **`Rack PDU`** (`1U`), **`Web Server`** (`1U`), **`Auto Transfer Switch`** (`1U`), and **`Rack UPS`** (`2U`). Note: trying to drop `Router L3` onto the empty floor triggers an amber warning!
  3. From **POWER DISTRIBUTION**, drag floor devices: **`Wall Outlet (Mains)`**, **`Circuit Breaker Panel`**, and **`Diesel Generator`** (`GEN-1`).
  4. Press **`3`** (`Power`) to wire Feed A & Feed B:
     - `Wall Outlet (Mains)` -> `Circuit Breaker Panel`.
     - Click **`CB-1`** lug on the `Circuit Breaker Panel` -> `Auto Transfer Switch` (**Feed A**).
     - `Diesel Generator` -> `Auto Transfer Switch` (**Feed B**).
     - `Auto Transfer Switch` -> `Rack UPS` -> `Rack PDU` -> `Router L3`, `Switch 6P L2`, and `Web Server`.
  5. Switch to **Select** (`1`) and click the **`CB-1`** toggle switch directly on the `Circuit Breaker Panel` canvas graphic to open/close `CB-1`, OR select the Breaker Panel and toggle **`ON`/`OFF`** and **`15A`/`20A`/`30A`** under **`BRANCH CIRCUIT BREAKERS (CB-1 .. CB-6)`**.
  6. Test an overload trip: select **`Rack PDU`**, drag **Breaker Limit** down to **`200 W`** (below the `225W` load of Router `35W` + Switch `45W` + Web `140W` + PDU `5W`). Observe the red **`BREAKER TRIPPED (OVERLOAD)`** fault and top toolbar `!1` pill. Raise **Breaker Limit** back to `1800 W` and click **`Reset Main`** (or the inline **`Fix`** button).
  7. Uncheck **`Mains Breaker ON`** on `Wall Outlet (Mains)` and watch the **ATS** keep the rack energized on **Feed B** (`Diesel Generator`) without even touching the UPS battery!
- **What the User Should See:**
  - Animated golden-amber power cords energizing downstream gear, live watt load meters (`Load: XW / YW`) on every power device, and zero battery drain on `UPS-1` while `ATS` fails over to the generator.
- **Verification Check:** Top toolbar health pill shows green **`OK`** (no faults); `ATS` Inspector shows `Feed A: OFF` and `Feed B: LIVE`, while `Web Server` stays `POWERED (140W)`.

---

### Lesson 3: Auto-DHCP, Auto-DNS & Guided 1-Click `Fix` Troubleshooting
- **Goal:** Configure DHCP pools and Auto-DNS on a router or dedicated DNS server, and use Packet Forge's guided 1-click **`Fix`** repair buttons to resolve live faults and packet drops.
- **Prerequisites:** Load Starter Rack (**File v -> Starter Rack**).
- **Exact UI Steps:**
  1. Select **`RTR-1`** (`1U`), scroll to **`NETWORK SERVICES`**, and temporarily **uncheck `Enable DHCP Server`**.
  2. Drag a new **`Laptop`** (`LAPTOP-1`) from **COMPUTING ENDPOINTS** onto the floor. Wire AC power (`MAINS-1` -> `LAPTOP-1`, using the 4th outlet) and a **Cyan** patch cable (`LAPTOP-1:eth0` -> `SW-1:fa0/6`).
  3. Notice the top toolbar health pill turns amber (**`!1`**). Click the health pill (or press **`Ctrl+K`** -> **`Faults`**) to see: **`LAPTOP-1 — No IPv4 Address`** (*"Connected to LAN with RTR-1, but DHCP Server is disabled"*).
  4. Click the green **`Fix`** button right next to that fault (tooltip: `Enable DHCP on Router`). Ensure the simulation is running (**`Space`**).
  5. Next, select **`PC-1`**, clear its **`Default GW:`** text field (under `IDENTITY`), and run `ping 8.8.8.8` in `PC-1`'s **Terminal**. Open the bottom **Packet Inspector** -> **`Drops`** filter tab, find the dropped packet row, and click its inline **`Fix`** button (`Set Gateway 192.168.1.1`).
  6. Select **`RTR-1`** -> **`NETWORK SERVICES`** -> under **`Custom Records (Hostname -> IP)`**, add `portal.corp` -> `192.168.1.20` and click **`+ Add`**.
  7. Select **`LAPTOP-1`** -> **`Terminal`** tab and run `nslookup portal.corp`, then `ping web-srv`.
- **What the User Should See:**
  - Clicking `Fix` on the DHCP fault re-enables DHCP on `RTR-1`, automatically triggers DORA, and leases `192.168.1.100/24` + GW `192.168.1.1` + DNS `192.168.1.1` to `LAPTOP-1`.
  - Clicking `Fix` on the gateway drop restores `192.168.1.1` on `PC-1` in one click.
  - `nslookup portal.corp` returns `Address: 192.168.1.20`.
- **Verification Check:** `LAPTOP-1` Inspector shows a leased IP in `192.168.1.100..200`, `RTR-1` shows `Active Leases (1):`, and `ping web-srv` succeeds from `LAPTOP-1`.

---

### Lesson 4: Physical Cable Physics, Max Reach, Fibre Channel/InfiniBand & PoE Budgets
- **Goal:** Understand how cable types enforce real-world physical media matching, max reach attenuation, and IEEE 802.3af/at/bt PoE power delivery.
- **Prerequisites:** Empty canvas (**`Ctrl+N`**) or space beside Starter Rack.
- **Exact UI Steps:**
  1. **Max Reach Test:** Place two `PC / Desktop` units powered by a `Wall Outlet (Mains)` far apart on the canvas (more than ~600px apart). Connect them with **`Violet` (`Server — 25G DAC`, `5m max`)**. Observe the red **`MAX REACH`** badge on the cable and critical fault in the health pill. Click the cable -> Inspector shows `LINK DOWN - Max Reach Exceeded` -> click **`Fix`** (or click **`• Fiber`** / **`• LAN`**) to restore **`LINK UP`**.
  2. **Fibre Channel & InfiniBand Media Match:** Place a `Server Rack` (`10U`), mount **`SAN Fiber Switch`** (`1U`), **`SAN Array`** (`2U`), **`InfiniBand NDR Switch`** (`1U`), and **`AI Training Node`** (`4U`), plus a **`Rack PDU`** (`1U`) fed by a **`Diesel Generator`** (note: `AI Training Node` draws **`1400W`**!).
     - Wire `SAN Fiber Switch:fc0` <-> `SAN Array:fc0` using **`Cyan` (Cat6)** -> immediately triggers **`MEDIA MISMATCH`** (*"`fc0` is an optical Fibre Channel port — use Orange Fiber"*). Click **`Fix`** to convert it to **`Orange` Fiber**.
     - Wire `InfiniBand NDR Switch:ib0` <-> `AI Training Node:ib0` using **`Cyan` (Cat6)** -> triggers **`MEDIA MISMATCH`** (*"use Orange Fiber or Violet DAC"*). Switch it to **`Violet` (DAC)** or **`Orange` (Fiber)**.
  3. **PoE Sourcing & Cable Limits:** Mount a **`PoE+ Switch 6P`** (`1U`, `180W` PoE budget) in a rack and power it. Place floor PoE endpoints: **`IP Security Camera`** (`12W`, 802.3af), **`PTZ Dome Camera`** (`45W`, 802.3bt), and **`Digital Signage`** (`50W`, 802.3bt).
     - Wire `PoE+ Switch:fa0/1` -> `PTZ Dome Camera:eth0` with **`Green` (`Cat5e Mgmt`, `15W` PoE max)** -> camera stays dark and cable shows a **PoE Cable Mismatch** warning (`15W < 45W`). Click **`Fix`** or switch to **`Cyan` (`Cat6`, `60W`)** or **`Yellow` (`Cat6A`, `90W`)** -> camera powers up instantly!
     - Wire the other two PoE devices with **`Cyan`** cables (`12W + 45W + 50W = 107W` PoE load). Select `PoE+ Switch`, drag **`PoE Budget:`** slider down below `107W` (e.g., `60 W`) and observe the excess PoE device drop offline due to budget exhaustion; raise budget back to `180 W` to restore it.
- **What the User Should See:**
  - Live `PoE Output: 107W / 180W` progress bar on `PoE+ Switch`, `[PoE]` badges on powered endpoints, and `POWERED (162W = 55W + 107W PoE)` in the switch's **POWER & ELECTRICAL** card.
- **Verification Check:** Zero faults in the top toolbar health pill; all 3 PoE devices show `POWERED VIA 802.3...`, and both `fc0` and `ib0` links display green `LINK UP`.

---

### Lesson 5: 802.1Q VLAN Isolation, Trunks & Router-on-a-Stick (`+ Add VLAN Gateway`)
- **Goal:** Segment a single physical switch into isolated Layer 2 VLANs, then enable inter-VLAN routing and per-VLAN DHCP pools using Router-on-a-Stick.
- **Prerequisites:** Default Starter Rack (**File v -> Starter Rack**).
- **Exact UI Steps:**
  1. Select **`SW-1`** (`2U`). Under **`INTERFACES / PORTS`**:
     - Change `fa0/1` (`PC-1`) VLAN dropdown to **`VLAN 10 (Staff)`**.
     - Change `fa0/2` (`PC-2`) VLAN dropdown to **`VLAN 20 (Cameras)`**.
  2. Press **`4`** (`Ping`) and try pinging **`PC-1` -> `PC-2`**. Watch ARP fail—`SW-1` isolates VLAN 10 from VLAN 20 at Layer 2!
  3. On **`SW-1`**, change uplink port `fa0/3` (`<-> RTR-1:eth0`) VLAN dropdown to **`Trunk (All)`**.
  4. Select **`RTR-1`** (`1U`), find **`VLAN GATEWAYS (ROUTER-ON-A-STICK)`**:
     - Select port **`eth0`**, choose **`VLAN 10 (Staff)`** (auto-fills `192.168.10.1` / `255.255.255.0`), keep **`+ DHCP Pool`** checked, and click **`+ Add VLAN Gateway`**.
     - Next, choose **`VLAN 20 (Cameras)`** (auto-fills `192.168.20.1` / `255.255.255.0`), keep **`+ DHCP Pool`** checked, and click **`+ Add VLAN Gateway`**.
     - *(Note: `add_vlan_gateway` automatically converts `RTR-1:eth0` into `Trunk (All)` and creates `eth0.10` and `eth0.20` sub-interfaces!)*
  5. Switch `PC-1` and `PC-2` from Static to **`Auto (DHCP)`** under **`INTERFACES / PORTS`** and click **`Renew Lease`** on each (ensure sim is playing).
  6. Ping **`PC-1` -> `PC-2`** (`192.168.10.100` -> `192.168.20.100`).
- **What the User Should See:**
  - `PC-1` leases `192.168.10.100/24` (GW `192.168.10.1`); `PC-2` leases `192.168.20.100/24` (GW `192.168.20.1`).
  - Packets travel `PC-1 -> SW-1 (tagged V10 on trunk) -> RTR-1 (routed eth0.10 -> eth0.20) -> SW-1 (untagged V20) -> PC-2` and reply back!
- **Verification Check:** Run `traceroute 192.168.20.100` in `PC-1`'s **Terminal** and confirm hop 1 is `192.168.10.1` (`RTR-1`) and hop 2 reaches `192.168.20.100` (`PC-2`).

---

### Lesson 6: Switch Loops, Broadcast Storm Safety & Deterministic STP Failover
- **Goal:** Deliberately create a Layer 2 switching loop, observe Packet Forge's storm detector & cap, enable IEEE 802.1D STP, customize Root Bridge election, and test automatic link failover.
- **Prerequisites:** Starter Rack (**File v -> Starter Rack**).
- **Exact UI Steps:**
  1. Mount a second **`Switch 6P L2`** (`SW-2`) in `CORE-RACK-01` at open slot **`5U`** and power it from **`PDU-1`** (`3` / `Power`).
  2. Connect **two** parallel **Cyan** cables between `SW-1` and `SW-2` (e.g., `SW-1:fa0/6` <-> `SW-2:fa0/1`, and unplug `NAS-1` or mount a third switch in `8U` to form a triangle `SW-1 <-> SW-2 <-> SW-3 <-> SW-1`).
  3. Notice an immediate critical red fault in the top toolbar (**`!1`**) and on the switches: **`Switch loop / broadcast storm detected between ...`**. (If you send a ping now, Packet Forge caps broadcast storm multiplication at `6` frames per packet so the simulator stays responsive while clearly logging the storm.)
  4. Click the **`Fix`** button (`Enable STP`) on the fault banner—or manually select each switch and check **`Enable STP Loop Protection`** under **`STP LOOP PROTECTION`**.
  5. Inspect **`STP LOOP PROTECTION`** on each switch: one switch earns the green **`ROOT BRIDGE`** badge (all its ports are **`DESG`**), while non-root switches show **`ROOT`** on the lowest-cost path toward root and amber **`BLK`** on the redundant loop link!
  6. Select `SW-2` and change **`Bridge Priority:`** from `32768 (Default)` to **`4096 (Prefer Root)`** -> watch `SW-2` immediately become the new **`ROOT BRIDGE`** and port roles recompute.
  7. Click the active **`ROOT`** cable and uncheck **`Patch Cable Connected (Carrier Up)`** (or unplug it) -> watch the previously **`BLK`** port instantly transition to forwarding so pings continue uninterrupted!
- **What the User Should See:**
  - Red loop warning clears completely once STP is active; amber `BLK` port LEDs appear on blocked ports in both canvas and Inspector.
- **Verification Check:** Top toolbar health pill shows **`OK`**, one switch holds **`ROOT BRIDGE`**, one loop port shows **`BLK`**, and `PC-1 -> WEB-SRV` pings succeed cleanly.

---

### Lesson 7: Live Traffic Flows, Cable Saturation, Load Balancer VIP Failover, 1-Click NAT & WAF Shield
- **Goal:** Generate continuous application traffic, trigger & fix cable saturation, load-balance across multiple web servers with health failover, enable 1-Click Internet NAT, and scrub a live DDoS flood.
- **Prerequisites:** Starter Rack (**File v -> Starter Rack**).
- **Exact UI Steps:**
  1. **Traffic Saturation & Upgrade:** Click **`Traffic v`** in the top toolbar -> click **`+ Backup`** (spawns `150 Mbps` Bulk Backup flow toward `NAS-1`, which is connected via `Green` `Cat5e 100M` cable!). Watch `SW-1 <-> NAS-1` saturate to `100%` with red congestion drops and a **`Link Saturated`** fault. Click the link's **`Fix`** button (`Switch Cable to Uplink`) to upgrade the cable to **`10 Gbps` (`Yellow` — `Cat6A Shielded`)** and watch drops stop. Click **`Clear All`** in `Traffic v` when done.
  2. **Load Balancer (ADC) VIP Failover:** Mount a **`Load Balancer (ADC)`** (`LB-1`) at `5U` and a second **`Web Server`** (`WEB-2`) at `8U` in `CORE-RACK-01`; power both from `PDU-1`. Unplug `WEB-SRV` from `SW-1:fa0/5`, patch `LB-1:vip0` -> `SW-1:fa0/5`, patch `LB-1:srv0` -> `WEB-SRV:eth0`, and patch `LB-1:srv1` -> `WEB-2:eth0`. Give `LB-1:vip0` IP `192.168.1.100/24` and `WEB-2:eth0` IP `192.168.1.21/24` (GW `192.168.1.1`).
     - Select **`LB-1`** -> **`LOAD BALANCER (ADC)`** -> set **`Virtual IP (VIP):`** `192.168.1.100`, click **`Auto-Discover Backend Servers`**. Both `WEB-SRV` (`192.168.1.20`) and `WEB-2` (`192.168.1.21`) appear with green healthy dots!
     - Open **`Traffic v`** -> **`+ HTTP`** (or Custom Flow from `PC-1` to `192.168.1.100`). Watch request counters increment evenly across both servers (`Round Robin`).
     - Uncheck **`Power Switch ON`** on `WEB-SRV` -> `LB-1`'s health probe marks `192.168.1.20` red (DOWN) and routes 100% of HTTP traffic to `WEB-2`!
  3. **1-Click Internet NAT & Port Forwarding:** Drag **`Internet / Cloud`** (`CLOUD-1`, pre-configured `wan0: 8.8.8.8/24`) onto the floor. Connect **`Red` (`WAN`)** cable from `RTR-1:eth1` -> `CLOUD-1:wan0`.
     - Select **`RTR-1`** -> **`INTERNET NAT & PORT FORWARDING`** -> check **`Enable Internet NAT`** (badge turns **`NAT ON`**; `WAN Interface` can stay `Auto (Detect WAN)`).
     - From `PC-1` **Terminal**, run `ping 8.8.8.8` -> succeeds immediately (using RFC 5737 synthetic WAN IP `203.0.113.x` if `eth1` has no manual IP)!
     - Optional: add Port Forward `Ext :80 -> 192.168.1.20:80` under `Port Forwards:` so inbound WAN HTTP hits `WEB-SRV`.
  4. **DDoS Scrubber / WAF Shield:** Place a **`DDoS Scrubber / WAF`** (`WAF-1`, `2U`) inline between `CLOUD-1:wan0` -> `WAF-1:wan0` and `WAF-1:clean0` -> `RTR-1:eth1` (power `WAF-1` from a PDU/Mains).
     - Open **`Traffic v`** -> click **`+ DDoS Flood`**. Crimson spiky rings stream out of `CLOUD-1`.
     - Select **`WAF-1`** -> toggle **`DDoS Scrubber Shield`** **`SHIELD ON`** vs **`SHIELD OFF`**: when ON, `WAF-1` drops all DDoS flood packets at the edge while legitimate HTTP continues passing!
- **What the User Should See:**
  - Distinct packet shapes from the **PACKET LEGEND**: cyan HTTP orbs, violet backup blocks, crimson spiky DDoS rings, live link throughput bars, and LB per-backend request counters.
- **Verification Check:** `ping 8.8.8.8` succeeds from `PC-1`; `WAF-1` with `SHIELD ON` blocks DDoS packets in the **Packet Inspector** (`Drops` tab) while keeping backend links uncongested.

---

### Lesson 8: 1-Click OSPF Auto-Routing, Primary/Backup WAN Failover & Site-to-Site VPN Across Cloud
- **Goal:** Converge multi-router networks automatically with OSPF, configure Primary/Backup WAN failover with optional BGP ASN, and encrypt inter-site LAN traffic over a Site-to-Site VPN tunnel across `Internet / Cloud`.
- **Prerequisites:** Start clean (**`Ctrl+N`**) or expand an existing lab.
- **Exact UI Steps:**
  1. **Part A — 1-Click OSPF Auto-Routing:**
     - Place a `Server Rack` (`8U`), mount `RTR-1`, `RTR-2`, `RTR-3`, and a `Rack PDU` powered by `Wall Outlet (Mains)`.
     - Assign point-to-point transit links between them in a triangle (`10.0.12.1/30`–`.2/30` via **`Orange` Fiber** `3t`, `10.0.23.1/30`–`.2/30` via **`Orange` Fiber** `3t`, and `10.0.13.1/30`–`.2/30` via **`Cyan` Cat6** `12t`), plus LAN subnets on `RTR-1:eth0` (`192.168.1.1/24`) and `RTR-3:eth0` (`192.168.3.1/24`).
     - On all three routers, open **`DYNAMIC ROUTING (OSPF)`** and check **`Enable OSPF Auto-Routing`** (`Area: 0`).
     - Inspect `RTR-1`'s **`ROUTING TABLE`** (or run `route` in Terminal): `192.168.3.0/24` is learned with `[OSPF]` via the 2-hop Fiber path (`3+3=6` cost < `12` cost direct Cyan link!). Now unplug `RTR-1 <-> RTR-2` and watch OSPF immediately reconverge onto the direct Cyan path!
  2. **Part B — Primary/Backup WAN Failover & BGP:**
     - Place **`Internet / Cloud`** (`CLOUD-1`) and a **`5G / LTE Failover`** cellular modem (`CELL-1`, powered).
     - Wire `RTR-1:eth1` -> `CLOUD-1:wan0` (**Red** WAN, Primary) and `RTR-1:eth2` -> `CELL-1:eth0` + `CELL-1:wan0` -> `CLOUD-1:wan1` (Backup).
     - On `RTR-1`, open **`WAN FAILOVER & BGP`**: set **`Primary WAN:`** `eth1`, **`Backup WAN:`** `eth2`, and optional **`BGP ASN:`** `65001`. Check **`Enable Internet NAT`**.
     - Observe `Active Path:` badge **`PRIMARY`**. Unplug `RTR-1:eth1` (or uncheck `Up`) -> badge flips to **`BACKUP`** and **`BGP-WAN`** failover logs in **Packet Inspector** (`Routing` tab) & **Syslog**!
  3. **Part C — Site-to-Site VPN Across Cloud:**
     - Place two sites: Site A (`RTR-A`, LAN `192.168.10.1/24` + `PC-A` `192.168.10.10/24`) and Site B (`RTR-B`, LAN `192.168.20.1/24` + `PC-B` `192.168.20.10/24`), both with WAN ports wired to **`Internet / Cloud`** (`wan0` and `wan1`).
     - Select **`RTR-A`** -> **`SITE-TO-SITE VPN TUNNELS`** -> pick **`RTR-B`** in **`Peer:`** -> click **`+ Link Site-to-Site VPN`**.
     - Ping **`PC-A` -> `PC-B`** (`192.168.10.10` -> `192.168.20.10`).
- **What the User Should See:**
  - A dashed violet encrypted VPN tunnel arc appears on the canvas between `RTR-A` and `RTR-B`, tunnel badge turns **`ACTIVE`**, and violet **`VPN-ENC`** shield icons travel across `Internet / Cloud` while private LANs reach each other without NAT breaking private routing.
- **Verification Check:** `route` on `RTR-A` shows `[VPN]` route to `192.168.20.0/24`; `PC-A` successfully pings `192.168.20.10`.

---

### Lesson 9: Live NOC Dashboard, Syslog `Jump`, No-Code If-Then Automation Rules & 1-Click Provisioning Playbooks
- **Goal:** Monitor fleet KPIs in the NOC, jump straight from Syslog alerts to offending hardware, build self-healing If-Then automation rules, and run atomic 1-click provisioning playbooks.
- **Prerequisites:** Starter Rack (**File v -> Starter Rack**) + optionally add a `Diesel Generator` (`GEN-1`, switched OFF initially, wired to a second feed on an `ATS` or ready to toggle) and an `IP Security Camera` plugged into a `PoE+ Switch 6P` on `SW-1`.
- **Exact UI Steps:**
  1. Press **`L`** (if closed) to open the bottom drawer and click the **`NOC & Syslog`** tab.
     - Read the 4 top KPI cards: **`FLEET UP %`**, **`TOTAL WATTS`**, **`THROUGHPUT`**, and **`ACTIVE ALERTS`**.
     - Watch **`TOP UTILIZED LINKS`** on the left and click **`Jump`** on any link to pan & select it instantly.
     - On the right **`SYSLOG STREAM`**, filter by **`All`**, **`INFO`**, **`WARN`**, **`CRIT`**, search by keyword (e.g., `POWER` or `DHCP`), and click **`Jump`** on any log row to focus the source device/link.
  2. Click the **`Automation`** tab in the bottom drawer.
  3. Build a no-code self-healing rule under **`IF-THEN AUTOMATION RULES`**:
     - Example 1 (Power Alert / Generator): **`WHEN`** `Node Lost Power` -> `MAINS-1` -> **`THEN`** `Log NOC Alert` (`"Utility mains outage detected!"`) or `Set Power Switch` -> `GEN-1` -> **`ON`**, set `Cooldown` `60t`, enter a name (e.g., `Mains Failover Alert`), and click **`+ Add Rule`**.
     - Example 2 (DDoS Auto-Shield): **`WHEN`** `DDoS Detected` -> `WAF-1` -> **`THEN`** `Toggle WAF Shield` -> `WAF-1` -> **`ON`**.
  4. Test the rule: ensure simulation is playing (**`Space`**), flip `MAINS-1`'s **`Mains Breaker ON`** OFF, and watch the rule's counter increment to **`fired 1x`** while its action executes and logs to **NOC & Syslog**!
  5. On the right **`PROVISIONING PLAYBOOKS`** shelf (`1-click • Undoable`), test running any of the 4 playbooks:
     - **`Configure LAN DHCP & DNS`** — enables DHCP + Auto-DNS on routers/DNS servers and renews unconfigured endpoints.
     - **`Enable OSPF Everywhere`** — turns ON OSPF Area 0 across all Routers, Firewalls, and Modular Core Switches.
     - **`Isolate Cameras (VLAN 20)`** — puts camera/NVR switch ports into Access VLAN 20, trunks switch/router uplinks, and creates `192.168.20.1/24` VLAN 20 gateway + DHCP.
     - **`Enable Edge NAT & WAF`** — turns ON 1-Click Internet NAT on edge L3 devices and WAF Shields on all DDoS/WAF appliances.
  6. Press **`Ctrl+Z`** right after running a playbook to verify it reverts cleanly as **one atomic undo step**!
- **What the User Should See:**
  - Real-time KPI updates, emerald `fired 1x` badge on triggered rules, `AUTO` / `PLAYBOOK` syslog lines, and instant rollback on `Ctrl+Z`.
- **Verification Check:** At least one automation rule shows `fired 1x` and appears in **NOC & Syslog**, and a playbook executes with an emerald toast summary.

---

### Lesson 10: Organizing Large Datacenters (Zones, Notes, Grid Snap, Align, Wire Opacity, Minimap, `Ctrl+K`, Templates & Save/Load)
- **Goal:** Keep multi-rack datacenter topologies clean, readable, reusable, and safely saved to disk.
- **Prerequisites:** Any multi-rack topology (or start from Starter Rack and stamp 2 built-in templates).
- **Exact UI Steps:**
  1. **Built-in & Custom Templates:** In the left palette, click the **`Templates`** tab. Click or drag **`Core Network Rack (8U)`** and **`Redundant A/B Power Plant`** onto the canvas.
     - To save your own prefab: marquee-select (`Left-Drag` empty canvas) a rack and its floor gear -> click **`+ Save Selection as Template`** (in Templates tab or Right Inspector) -> name it (e.g., `My Edge Pod`) -> press `Enter`. It saves to `~/Downloads/Data/Packet Forge/Templates/`.
  2. **Floor Zones & Sticky Notes:** In the left palette **`Hardware`** tab (or Right-Click empty canvas), click **`• Zone`** to add a colored **Floor Zone**. Drag its header to wrap your racks, drag its bottom-right corner grip to resize, and edit its **Title** & **Zone Color** in the Right Inspector. Click **`• Note`** to add a **Sticky Note** documenting your subnet/VLAN plan.
  3. **Grid Snap & Align/Distribute:** Toggle 20px **Grid Snap** via **`G`** (or top toolbar **`Snap`**; hold **`Alt`** while dragging to bypass temporarily). Multi-select 3+ racks/floor nodes (`Shift+Click` or marquee `Left-Drag`), then use **`ALIGN & DISTRIBUTE`** (`Left`, `Top`, `Center X`, `Center Y`, `Dist H`, `Dist V`) and **`QUICK AUTO-IP`** (`Auto-Assign IPs`) in the Right Inspector.
  4. **Wire Opacity HUD & Custom Cable Bends:** At the bottom-left of the canvas, click **`> WIRE OPACITY`** to expand the mixer. Click **`• Power`** to solo AC cords (dims everything else to `14%`), click **`• Power`** again to restore `All 100%`, or try **`Dim All`** (`15%`) and **`Hide All` / `Show All`**. Drag any cable's `+` handle to add a neat orthogonal bend (Right-Click a bend handle to delete it).
  5. **Corner Minimap & `Ctrl+K` Quick Jump:** Press **`M`** (or click **`+`** on the bottom-right **`MAP`** pill) to expand the interactive Minimap; click/drag inside it to jump across large floorplans. Press **`Ctrl+K`** (or click **`Find`**) and type an IP like `192.168.1.20`, a device name, or `fault` -> press `Enter` to teleport straight there.
  6. **Save & Load `.json`:** Press **`Ctrl+S`** (or **`Ctrl+Shift+S`** for Save As) to save your topology inside `~/Downloads/Data/Packet Forge/` via the dark-themed file browser. Notice the OS window title and toolbar filename pill show `*filename.json` whenever unsaved changes exist. Load anytime via **`Ctrl+O`**, drag-and-drop a `.json` file onto the window, or launch with `cargo run -p sim-app --release -- path/to/file.json`.
- **What the User Should See:**
  - Cleanly aligned racks inside labeled zones, crisp cable routing, unobstructed inspection via Wire Opacity soloing, and instant `Ctrl+K` navigation.
- **Verification Check:** Saved `.json` file appears with valid preview stats (racks/devices/links/power counts) in the **Load** (`Ctrl+O`) dialog and reloads cleanly without faults.

---

## 6. Top 15 Common Beginner Mistakes & Instant AI Coaching Responses

Use this table whenever a user hits a surprise. Each entry maps the exact symptom to its code-verified cause and fastest fix.

| # | User Symptom / Question | Verified Root Cause | Instant AI Coaching Response |
| :--- | :--- | :--- | :--- |
| **1** | *"I dropped a new PC / flipped a breaker / added an Automation Rule and nothing is moving!"* | Simulation starts **PAUSED** (`playing = false`) on startup, load, and reset. (Explicit Ping/Terminal/Traffic triggers auto-play, but passive wiring, breaker flips, UPS drain, and rules do not.) | Tell the user to press **`Space`** (or click amber **`Play`** in the top toolbar) and verify the **`T:00000`** tick counter is incrementing. |
| **2** | *"Why won't this Switch / Router / Server / UPS drop onto the floor?"* | Rack-mountable hardware (`1U`, `2U`, `4U`, or passive `0W` rack accessories) can **only** mount inside a **Server Rack** U-slot. | Have them place a **`Server Rack`** (`RACKS & PASSIVE`) first, then drag the hardware into a green highlighted U-slot (or single-click the palette item while the rack is selected to auto-mount). |
| **3** | *"My device is dark / Terminal says `(Device has no power...)`"* | Non-passive, non-Cloud devices require live AC power (or PoE if it is a `PoE` PD) and `Power Switch ON`. | Press **`3`** (`Power`) to run an AC cord from a live `Wall Outlet`, `UPS`, `PDU`, `ATS`, or `Breaker` (or verify `Power Switch ON` is checked and no upstream breaker is tripped). |
| **4** | *"My IP Camera / Wi-Fi AP / VoIP Phone has no power even though it's plugged into a Switch!"* | Standard `Switch 6P L2` and `Switch 24P L2` do **not** supply PoE, OR a non-copper/under-rated cable was used. | Plug the PoE device into a **`PoE+ Switch 6P`**, **`PoE++ Switch 24P`**, or **`PoE++ Injector` (`poe0` port)** using **`Cyan` (Cat6, `60W`)** or **`Yellow` (Cat6A, `90W`)** copper—never `DAC`/`Fiber`/`WAN` (`0W` PoE) and never `Green` Cat5e (`15W` max) for `45W` PTZ or `50W` Signage. |
| **5** | *"My cable shows a red `MEDIA MISMATCH` badge and drops all frames!"* | Fibre Channel (`fc*`) ports strictly require **`Orange` Optical Fiber**; InfiniBand (`ib*`) ports require **`Orange` Fiber** or **`Violet` DAC**. | Click the inline **`Fix`** button in the Inspector/Faults view, or select the cable and change its Wire Type to **`• Fiber`** (or **`• DAC`** for short InfiniBand runs). |
| **6** | *"My Violet DAC (or Copper) link shows `MAX REACH` and is down!"* | Physical reach attenuation is enforced: `Violet` DAC max is **`5m` (`550px`)**, `Green` Cat5e is `100m` (`1100px`), `Cyan` Cat6 is `100m` (`1200px`), `Yellow` Cat6A is `100m` (`1400px`). | Either move the racks/devices closer together, remove excess cable bends, or click **`Fix`** / switch the cable to **`• Fiber`** (`Orange`, `10 km`) or **`• Uplink`** (`Yellow`). |
| **7** | *"My newly connected PC has no IP address!"* | Either (a) the clock is paused (`DHCP Discover queued`), (b) the PC is unpowered, (c) the router's `Enable DHCP Server` is OFF, or (d) the PC port is in `Static IP` mode. | Press **`Space`** to run DORA; check the top health pill for a **`No IPv4 Address`** fault and click **`Fix`** (`Enable DHCP on Router`); or select the PC -> `INTERFACES / PORTS` -> **`Auto (DHCP)`** -> **`Renew Lease`**. |
| **8** | *"Why can't I Ping from or to a Switch?"* | Layer 2 switches (`Switch 6P L2`, `24P`, `PoE+`, `Aggregation`, `Patch Panel`, etc.) have no IPv4 stack. | Pick a Layer 3 or endpoint device (`PC`, `Laptop`, `Server`, `NAS`, `Router`, `Firewall`, `Modular Core Switch`) as the Ping source and destination. |
| **9** | *"Ping to `8.8.8.8` (Cloud) or another subnet fails with `No route`!"* | Either the host is missing a **`Default GW:`** (under `IDENTITY`), or the edge router wired to `Internet / Cloud` doesn't have **`Enable Internet NAT`** turned ON (or lacks an OSPF/static route). | Click **`Fix`** on any `Missing Default Gateway` drop/fault, and on the edge router open **`INTERNET NAT & PORT FORWARDING`** -> check **`Enable Internet NAT`** (or run Playbook **`Enable Edge NAT & WAF`**). |
| **10** | *"Two PCs on the same switch can't ping each other after I changed a port's VLAN!"* | Switch ports in different Access VLANs (e.g., `VLAN 10` vs `VLAN 20`) are strictly isolated at Layer 2. | Put both ports in the same Access VLAN if they should share a LAN, OR set the switch-to-router uplink to **`Trunk (All)`** and add both VLANs via **`+ Add VLAN Gateway`** on the router (Router-on-a-Stick). |
| **11** | *"I wired a redundant cable between two switches and got a critical Broadcast Storm fault!"* | L2 switch loops have STP **OFF** by default so learners can see why loops are dangerous (floods are safely capped at `6` frames/packet). | Click **`Fix`** (`Enable STP`) on the fault banner or check **`Enable STP Loop Protection`** on the switches; STP immediately blocks one redundant port (`BLK`). |
| **12** | *"My PDU / UPS / Breaker Panel tripped and knocked out the whole rack!"* | Downstream wattage exceeded `Breaker Limit` (e.g., mounting two `1400W` AI Training Nodes on an `1800W` PDU or `1500W` UPS). | Split high-wattage loads across separate PDUs/branch circuits (`CB-1`..`CB-6`), raise the **`Breaker Limit`** slider (or branch `15A`/`20A`/`30A` rating), then click **`Reset Main`**, **`Reset All`**, or **`Fix`**. |
| **13** | *"`ping web-srv` says `No DNS server configured` or `NXDOMAIN`!"* | Host has no **`DNS Server:`** configured under `IDENTITY` (and its gateway doesn't run DNS), OR `Enable DNS Server` / `Auto-Register LAN Hostnames` is OFF on the DNS server/router. | On the router (or `DNS Server`), enable **`Enable DNS Server`** + **`Auto-Register LAN Hostnames`** under **`NETWORK SERVICES`**, and set the client's **`DNS Server:`** field under `IDENTITY` (or renew DHCP to learn DNS automatically). |
| **14** | *"Traffic flows are dropping packets on a cable (`Link Saturated`)!"* | Active flow throughput exceeds cable bandwidth (e.g., `150 Mbps` Bulk Backup on a `100 Mbps` Green Cat5e Mgmt cable, or exceeding `max_in_flight` queue depth). | Click the **`Fix`** button on the `Link Saturated` fault, or select the cable and upgrade it (`Cyan` `1G`, `Yellow` `10G`, `Violet` `25G`, or `Orange` `100G`). |
| **15** | *"My Site-to-Site VPN tunnel stays `DOWN` (amber) or my custom template won't paste!"* | **VPN DOWN:** Both peer routers/firewalls must be powered, have a live L3/WAN path between them (e.g., both wired to `Internet / Cloud`), and have LAN subnets to tunnel. **Paste skipped:** Pasting rack-only hardware needs an existing Server Rack with open U-slots. | Verify both VPN peers are powered and cabled to `Cloud` (or routed via OSPF); for rack pasting, select or add a `Server Rack` with enough consecutive open U-slots first. |

---

## 7. Quick Reference — Next Docs to Read

- **[01-ui-controls-and-shortcuts.md](./01-ui-controls-and-shortcuts.md)** — Complete UI tour, every toolbar/inspector/drawer control, and all keyboard & mouse shortcuts.
- **[02-hardware-cables-and-power-catalog.md](./02-hardware-cables-and-power-catalog.md)** — Exhaustive catalog of all 75 palette items, 6 physical cable specs, power/PoE rules, and 5 built-in prefab templates.
- **[03-networking-protocols-and-services.md](./03-networking-protocols-and-services.md)** — Deep technical guide to L2/L3 switching, ARP/ICMP, DHCP/DNS, VLANs/STP, Traffic/LB/NAT/WAF, OSPF/WAN/VPN, and CLI commands.
- **[04-noc-automation-diagnostics-and-files.md](./04-noc-automation-diagnostics-and-files.md)** — NOC dashboard, Syslog, Faults & QuickFixes, If-Then Automation Rules, 4 Provisioning Playbooks, JSON v3 file schema, and troubleshooting trees.
