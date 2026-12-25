# Packet Forge — UI Controls, Panels, Modals & Keyboard Shortcuts Reference

> **Source-Verified Reference:** Every button label, panel name, tooltip, threshold, mouse action, visual overlay, and keyboard shortcut in this document is verified directly against `crates/sim-app/src/` and `crates/sim-core/src/`.
>
> **Related Documentation:**
> - [Overview & AI Teaching Guide](./00-overview-and-ai-teaching-guide.md)
> - [Hardware, Cables & Power Catalog](./02-hardware-cables-and-power-catalog.md)
> - [Networking Protocols & Services](./03-networking-protocols-and-services.md)
> - [NOC, Automation, Diagnostics & Files](./04-noc-automation-diagnostics-and-files.md)

---

## 1. Window, Launch & Viewport Behavior

### Startup & Window Geometry (`main.rs`, `app.rs`)
- **Initial viewport configuration:**
  - Starts **maximized** (`with_maximized(true)`) and **non-fullscreen** (`with_fullscreen(false)`).
  - Default inner window size (when unmaximized): **`1600 × 960` px**.
  - Minimum enforced inner window size: **`1000 × 620` px**.
  - Fullscreen toggle: press **`F11`** (works globally at all times, even over open modals or focused text inputs) or click **`View v` → `Toggle Fullscreen (F11)`**.
- **Initial simulation state:**
  - Launches with the built-in **Starter Rack** topology loaded, the starter rack pre-selected, simulation clock **paused** (`Play` amber button, tick `T:00000`), speed **`1.0x`**, tool **`Select`**, active cable **`Cyan` (LAN — Cat6 1G)**, Grid Snap **`ON`** (`20px`), Bottom Drawer **expanded** (`Packet Inspector` tab), Wire Opacity HUD **collapsed**, and Corner Minimap HUD **collapsed**.
- **Workspace panel dimensions:**
  - **Top Toolbar:** fixed height **`44` px**.
  - **Left Sidebar (`HARDWARE PALETTE`):** resizable, default **`248` px** (min `215` px, max `330` px).
  - **Right Sidebar (Inspector):** resizable, default **`315` px** (min `265` px, max `460` px).
  - **Bottom Drawer (`Packet Inspector` / `NOC & Syslog` / `Automation`):** resizable when open, default **`245` px** (min `120` px, max `460` px); collapses to **`34` px** header strip when closed (`L` or `v`/`>` chevron).

### Dynamic Window Title & Unsaved (`*`) Dirty State
Packet Forge tracks structural topology changes (`committed_snapshot.topology_eq(&saved_snapshot)`). Live runtime simulation ticks (packets, ARP/MAC tables, DHCP leases, syslog, OSPF/VPN computed state) do **not** mark the file dirty.

| State | Window Title Format |
| :--- | :--- |
| Starter Rack (clean / dirty) | `Packet Forge — Starter Rack` / `Packet Forge — *Starter Rack` |
| Cleared untitled canvas (clean / dirty) | `Packet Forge — Untitled` / `Packet Forge — *Untitled` |
| Opened or saved `.json` file (clean / dirty) | `<filename>.json — Packet Forge` / `*<filename>.json — Packet Forge` |

### Opening Files at Launch & Drag-and-Drop
- **CLI `.json` argument:** Pass a path as the first argument (`packet-forge /path/to/lab.json`). On startup, Packet Forge loads the topology, auto-fits the camera, sets the window title to `<filename> — Packet Forge`, and shows a green confirmation toast. Missing, unreadable, directory, or corrupt files leave the Starter Rack intact and display a red error toast.
- **Drag-and-drop `.json` onto window:** Dropping any `.json` file from the OS file manager onto the Packet Forge window immediately imports it, resets transient UI state and Undo/Redo stacks, fits the camera to the topology, updates the window title, and remembers the file's parent directory for Save/Load dialogs.

---

## 2. Top Toolbar (Left-to-Right Complete Map)

The top toolbar is a single `44px`-tall bar with **3 responsive layout tiers** based on available viewport width:
- **Standard (`>= 1340 px`):** full `PACKET FORGE` brand text, open filename pill (up to `140px`), interactive Speed slider, full `• <Type> <Speed>` cable dropdown, `Snap` toggle button, `•` separators in health pill, `File v` and `View v` arrows.
- **Compact (`1140 px` to `< 1340 px`):** brand shortens to `PF`, filename pill hidden, Speed slider becomes a clickable cycle button (`1.0x`), cable dropdown narrows from `96px` to `82px`, tighter spacing/padding.
- **Ultra-Compact (`< 1140 px`):** brand text hidden (icon only, `22×22`), `Snap` toolbar button hidden (still available in `View` menu or via `G`), cable dropdown narrows to `68px` showing only `• <Type>`, health pill drops the `•` bullet (`{W}W OK` / `{W}W !N`), and `File v` / `View v` shorten to `File` / `View`.

### Left & Center Controls (Exact Left-to-Right Order)

| Control | Exact Label / Display | Tooltip | Behavior & Details |
| :--- | :--- | :--- | :--- |
| **Brand** | App Icon + `PACKET FORGE` (or `PF` in compact) | `Packet Forge` | Branding indicator. |
| **Active File Pill** | `<file>.json` or `*<file>.json` *(Standard width only, when file open)* | Full file path | Amber with `*` when unsaved edits exist; slate when clean. |
| **Play / Pause** | `Play` (amber) / `Pause` (emerald) | `Play / Pause simulation (Space)` | Starts/stops continuous simulation clock (`24` ticks/sec at `1.0x`, max `8` ticks/frame). |
| **Single Step** | `Step` | `Advance simulation clock by exactly 1 tick (.)` | Pauses playback, zeroes accumulator, advances exactly 1 tick. |
| **Speed Control** | Slider `0.25x`–`4.0x` *(Standard)* or Button `1.0x` *(Compact)* | `Simulation speed multiplier` *(Compact adds: click to cycle 0.5x / 1.0x / 2.0x / 4.0x)* | Continuous `0.25x..=4.0x` slider in Standard; cycles through `[0.25, 0.5, 1.0, 2.0, 4.0]` when clicked in Compact. |
| **Tick Counter** | `T:00000` | — | Live 5-digit zero-padded simulation tick readout (cyan monospace). |
| **Undo** | `Undo` | `Undo (Ctrl+Z) — N step(s)` | Disabled when undo stack is empty. Holds up to **100** structural topology snapshots. |
| **Redo** | `Redo` | `Redo (Ctrl+Y / Ctrl+Shift+Z) — N step(s)` | Disabled when redo stack is empty. |
| **Select Tool** | `Select` | `Select, drag box select, & move items (1 or V)` | Default mode: click/marquee select, drag items, click jacks/lugs/breakers directly. |
| **Patch Cable Tool** | `Patch` *(tinted with active cable color)* | `Connect RJ45 Ethernet patch cables (2 or C)` | Click RJ45/SFP/FC/IB jacks or click a device body to open the Port Picker popup. |
| **Cable Type Selector** | `• LAN 1 G` *(or `• LAN` ultra-compact)* | — | ComboBox listing all 6 physical cable types (see below). Choosing any cable automatically switches to `Patch` mode. |
| **Power Cord Tool** | `Power` *(amber-yellow)* | `Plug AC power cords from Wall Outlet / UPS / PDU to devices (3 or E)` | Click a power source/socket/breaker lug, then target device (auto-reverses direction if clicked target-first). |
| **Ping Tool** | `Ping` *(blue)* | `Dispatch animated ICMP Ping between devices (4 or P)` | Click source IP host/router, then destination node. Auto-starts playback. |
| **Traffic Generator** | `Traffic v` / `Traffic • v` / `Traffic (N) v` | `Synthetic Traffic Generator (N active flow(s) • Ambient ON/OFF)` | Toggles the anchored `TRAFFIC GENERATOR` popover (see details below). Shows `•` when Ambient is ON with 0 manual flows, or `(N)` when `N` flows are enabled. |
| **Grid Snap Toggle** | `Snap` *(hidden `< 1140px`)* | `Toggle 20px Grid Snap (G — hold Alt while dragging to bypass)` | Toggles 20px world grid snapping (ON by default). |
| **Quick Jump Trigger** | `Find` *(cyan)* | `Quick Jump & Commands (Ctrl+K)` | Opens the `QUICK JUMP` palette in **`All`** mode. |
| **Power & Health Pill** | `{W}W • OK` (emerald) / `{W}W • !N` (amber or red) | Live active watts + up to 4 fault summaries (`... +M more`) | Shows total active load in Watts and live fault count. Red if any critical fault exists; amber for warnings only. Clicking opens Quick Jump directly in **`Faults`** mode. |

#### Cable Type Selector Options (`toolbar_cable_type`)
Full specs are documented in [Hardware, Cables & Power Catalog](./02-hardware-cables-and-power-catalog.md). Exact dropdown labels:
1. `• LAN — Cat6 1G (12t • PoE 60W • 100m)` *(Cyan — default)*
2. `• Uplink — Cat6A 10G (7t • PoE++ 90W • 100m)` *(Yellow)*
3. `• Mgmt — Cat5e 100M (18t • PoE 15W • 100m)` *(Green)*
4. `• Server — 25G DAC (4t • No PoE • 5m max)` *(Violet)*
5. `• Fiber — 100G Optical (3t • No PoE • 10 km)` *(Orange)*
6. `• WAN — 10G Carrier (16t • No PoE • ∞)` *(Red)*

### Right-Aligned File & View Cluster (Exact Visual Left-to-Right Order)

| Control | Exact Label | Tooltip / Menu Items |
| :--- | :--- | :--- |
| **Save** | `Save` | Tooltip: `Save to <path> (Ctrl+S)` or `Save topology .json (Ctrl+S)`. Saves directly if a file is open; otherwise opens `Save Topology As`. |
| **Load** | `Load` | Tooltip: `Load topology .json (Ctrl+O, or drag & drop .json)`. Opens `Load Topology` browser. |
| **File Menu** | `File v` *(or `File` `< 1140px`)* | Menu items (top to bottom):<br>• `Save (Ctrl+S)`<br>• `Save As... (Ctrl+Shift+S)`<br>• `Load... (Ctrl+O)`<br>• *(divider)*<br>• `Starter Rack` — reloads default Starter Rack, resets camera & clears Undo/Redo<br>• `Reset Sim (R)` — resets runtime clock, caches, tables, logs, trips & DHCP leases while **preserving topology and Undo/Redo history**<br>• *(divider)*<br>• `Clear Canvas (Ctrl+N)` *(rose text)* — empties canvas (**undoable with `Ctrl+Z`**) |
| **View Menu** | `View v` *(or `View` `< 1140px`)* | Menu items (top to bottom):<br>• `Fit / Center (F)`<br>• `Reset Zoom (Ctrl+0)`<br>• *(divider)*<br>• `Toggle Grid Snap (G)  • ON/OFF`<br>• `Toggle Minimap (M)  • ON/OFF`<br>• `Toggle Fullscreen (F11)  • ON/OFF`<br>• *(divider)*<br>• `Keyboard Shortcuts (?)` |
| **Shortcuts** | `?` | Tooltip: `Keyboard Shortcuts (? or F1)`. Toggles the draggable Keyboard Shortcuts window. |

### `Traffic v` Popover (`TRAFFIC GENERATOR`)
Anchored directly beneath the `Traffic v` button (`398px` wide, clamped within screen bounds). Auto-hides if `File Browser`, `Quick Jump`, or `Save Template` modal opens.

- **Header:** `TRAFFIC GENERATOR` + top-right `x` close button (`Close Traffic panel (Esc)`).
- **Empty-canvas banner:** When 0 devices exist, displays an amber notice: *"Canvas is empty — add powered devices & cables to generate traffic."*
- **1. Ambient Traffic Card:**
  - Checkbox **`Ambient Traffic`** (`Auto-streams Cameras -> NVR & PCs -> Web/LB`). Enabling commits an undo step and automatically starts simulation playback.
- **2. `QUICK SPAWN` Row (4 one-click buttons; requires `>= 2` devices and `>= 1` link):**
  - **`+ HTTP`** (cyan) — *"Spawn HTTP Web flow (Client -> LB / Web Server)"*
  - **`+ Video`** (teal) — *"Spawn Video Stream flow (Camera -> NVR / Storage)"*
  - **`+ Backup`** (violet) — *"Spawn Bulk Backup flow (Server/PC -> NAS / Storage)"*
  - **`+ DDoS Flood`** (rose) — *"Spawn DDoS Flood from Cloud"*
  - All quick spawns auto-start playback and record 1 Undo step.
- **3. Collapsible `v CUSTOM FLOW BUILDER` / `> CUSTOM FLOW BUILDER` Card (expanded by default):**
  - **Row 1 — `Source`:** ComboBox of eligible source devices (excludes passive hardware, power devices, and L2 switches; prioritized with addressed/Cloud devices first).
  - **Row 2 — `Target`:** Monospace IPv4 `TextEdit` (placeholder `192.168.1.10`; rejects empty, malformed, or `0.0.0.0`, pressing `Enter` submits) + **`Pick IP`** ComboBox (lists all devices with IPv4s, Load Balancer VIPs, and Cloud `8.8.8.8`).
  - **Row 3 — Kind, Rate & Submit:**
    - Kind ComboBox: **`HTTP`** (`25 Mbps`), **`Video`** (`40 Mbps`), **`Backup`** (`150 Mbps`), **`AI Sync`** (`2500 Mbps`), **`DDoS`** (`500 Mbps`). Changing kind updates the rate field to that kind's default Mbps.
    - Rate `DragValue`: **`1` to `100,000 Mbps`** (step speed `5.0`, suffix ` Mbps`).
    - **`+ Add Flow`** button (emerald border; enabled when a valid source and valid non-zero target IP are entered; auto-starts playback and commits an Undo step).
- **4. `ACTIVE FLOWS (enabled/total)` List:**
  - Header includes **`Clear All`** (rose) when at least 1 flow exists.
  - Scrollable list (max height `185px`): each row has an **enable/disable checkbox** (re-enabling auto-starts playback), color dot, summary (`<Src> -> <DstIP> • <Kind> • <Rate> Mbps`, hover shows flow name, full kind label & tick interval), and **`x`** remove button (`Remove flow`).
- **Dismiss rules:** Closes on clicking `x`, clicking the `Traffic v` toolbar button again, pressing **`Escape`** (surrenders any focused text field inside the popover; if an inner ComboBox dropdown is open, the first `Escape` closes the dropdown and the second `Escape` closes the popover), or **clicking outside** both the popover and its toolbar anchor (safely ignored while an inner ComboBox popup is open).

---

## 3. Center Interactive Canvas

### Mouse, Camera, Selection & Snapping Controls

| Interaction | Behavior |
| :--- | :--- |
| **Scroll Wheel** | Smooth zoom centered on mouse cursor. Clamped between **`35%` (`0.35`)** and **`230%` (`2.30`)**. |
| **Right-Drag** or **Middle-Drag** | Pan infinite canvas. Right-drag movement (`> 0.5px`) suppresses the right-click context menu. |
| **Left-Click (Select tool)** | Selects clicked item (priority order: Breaker Lug → Power Socket → Breaker Toggle Switch → RJ45/Optical Port → Sticky Note → Patch Cable → Power Cord → Device → Rack → Floor Zone → Empty space clears selection). Clicking a port or power socket directly starts wiring even in `Select` tool! |
| **Shift + Click** or **Ctrl/Cmd + Click** | Toggles a Rack or Device into/out of **multi-selection**. |
| **Left-Drag on Empty Space (Select tool)** | **Marquee Box Select** (cyan translucent rectangle with live `N rack(s) • M device(s)` hit-count pill). Hold **`Shift`** while dragging for **additive** box select. Selecting a rack's header, `>= 45%` of its area, or an empty rack selects the rack itself (omitting redundant child devices); dragging strictly across mounted devices selects those devices individually. |
| **Left-Drag Selected Item(s)** | Moves a single Rack (and its mounted devices + internal waypoints), Floor Device, Sticky Note, Floor Zone (drag **header bar**), or an entire **Multi-Selection group** together. Recomputes power/PoE reach on drop. |
| **Resize Floor Zone** | Drag the **bottom-right triangular corner grip** on a Floor Zone (cursor switches to `ResizeNwSe`; minimum size `140 × 100` px). |
| **Re-rack Mounted Hardware** | Left-drag a rack-mounted chassis in `Select` mode to move it to another open U-slot in the same or another Server Rack. Live snap preview shows green **`SNAP TO <U>U`** / **`SNAP TO <U1>U–<U2>U`** (valid) or red **`SLOT OCCUPIED / TOO SMALL`** (invalid). |
| **20px Grid Snap & `Alt` Bypass** | When `Snap` is ON (`G`, default ON), dragging racks, floor devices, zones, notes, waypoints, or dropping palette/template items snaps to **`20px`** world increments (`GRID_SNAP_STEP = 20.0`). Hold **`Alt`** while dragging to bypass snap temporarily. Minor background grid lines render every `40px`; major lines every `200px`. |

### Wiring, Waypoints & Tool Modes
- **Patch Cable (`2` / `C`, or clicking any port jack in `Select`):**
  - Click source port (or click device body in `Patch` mode to open the **`Patch RJ45 — <Device>` Port Picker popup**, where connected ports are disabled and labeled `(patched)` and open ports show IP or `(open)`).
  - Live dashed preview line shows cable type, speed, live simulated run length in meters vs. max reach (turns red with `! <Type> <run> > <max> MAX` if over reach).
  - Click target port/device to complete connection; click same port or empty canvas or press `Esc` to cancel.
- **AC Power Cord (`3` / `E`, or clicking any power socket/breaker lug in `Select`):**
  - Click source (Wall Outlet, Diesel Generator, Circuit Breaker lug, ATS, UPS, PDU) then target device (or reverse order — direction is auto-resolved). Displays live dashed gold preview (with `AC Circuit CB-<slot>` pill when starting from a breaker lug).
  - Clicking a PoE Powered Device prompts a toast reminding you to wire it with a Patch Cable from a PoE Switch/Injector instead.
- **Ping Tool (`4` / `P`):**
  - Click source IP device (L2 switches are rejected with an amber toast), then click target device. Draws a dashed blue targeting line while awaiting the second click, dispatches ICMP Echo Request, and automatically starts simulation playback.
- **Interactive Cable & Power Cord Waypoints (Bend Handles):**
  - **Add bend point:** Select any Patch Cable or AC Power Cord to reveal circular **`+`** handles at every segment midpoint — or simply **left-drag directly on the cable** in `Select` mode to insert and immediately pull a new bend handle.
  - **Move bend point:** Left-drag any circular waypoint handle (snaps to 20px grid unless `Alt` held).
  - **Delete single bend point:** **Right-click directly on a waypoint handle** to remove just that bend point (does not open the context menu).
  - **Reset all bend points:** Right-click the cable → **`Reset Cable Routing`** (or **`Reset Cord Routing`**), or click **`Reset Path`** in the right Inspector.

### Interactive 6-Pole Circuit Breaker Panel on Canvas (`draw_breaker_panel_cabinet`)
When zoomed in to `>= 0.45x` in `Select` mode, the `CircuitBreaker` (`196 × 218` world px NEMA cabinet) is directly clickable on the canvas:
- **Incoming AC Feed Socket:** Left edge of the `MAIN` breaker row.
- **Main Breaker Toggle (`MAIN <W>W`):** Left-clicking the main breaker bar flips the panel's main switch ON/OFF (or resets a main trip) and shows a toast. Header displays `MAIN TRIP`, `MAIN OFF`, `NO FEED`, `TRIPPED!`, or `<max>W MAX`.
- **6 Branch Circuit Breaker Switches (`CB-1`..`CB-6`):** Each row displays its custom label, load (`<W>W`, `<amps>A`, `OFF`, or `TRIP`), load bar, and molded toggle handle (green left = ON, slate right = OFF, red centered = TRIP). Left-clicking any row directly toggles or resets that branch breaker!
- **6 Output Terminal Lugs (Right Edge):** Each branch row has an individual circular terminal lug on the right cabinet edge. Click a lug in `Select` or `Power` mode to wire an AC power cord specifically to that branch circuit (`CB-1`..`CB-6`).

### Right-Click Context Menus (Per Target Type)
Right-clicking an unselected item selects it first (right-clicking any member of an existing multi-selection preserves the multi-selection). The floating menu (`232px` wide) displays a cyan header naming the target (`SELECTION (N items)`, device name, rack name, `PATCH CABLE`, `AC POWER CORD`, `ZONE: <title>`, `NOTE: <title>`, or `CANVAS`):

| Section | Menu Item | Shown When / Enabled Condition | Shortcut |
| :--- | :--- | :--- | :--- |
| **Clipboard & Prefab** | `Copy` | Enabled when racks/devices selected | `Ctrl+C` |
| | `Copy (No Cables)` | Enabled when racks/devices selected | `Ctrl+Shift+C` |
| | `Cut` | Enabled when racks/devices selected | `Ctrl+X` |
| | `Paste Here` | Enabled when clipboard non-empty (pastes at click position / hovered rack) | `Ctrl+V` |
| | `Duplicate` | Enabled when racks/devices selected | `Ctrl+D` |
| | `Save Selection as Template` *(violet)* | Shown only when racks/devices selected | — |
| **Multi-Select Align** | `ALIGN...` row: `Left`, `Top`, `Center X`, `Center Y`, `Dist H`, `Dist V` | Shown only when **2+ items** are multi-selected (`Dist H`/`Dist V` require 3+ movable racks/floor devices) | — |
| **Annotations** | `Add Floor Zone Here` *(cyan)* | Always shown (places zone at cursor world pos) | — |
| | `Add Sticky Note Here` *(amber)* | Always shown (places note at cursor world pos) | — |
| **History** | `Undo` / `Redo` | Enabled when respective stack is non-empty | `Ctrl+Z` / `Ctrl+Y` |
| **Single Device Only** | `Ping from here...` *(blue)* | Non-L2, non-power, non-passive single device | `P` |
| | `Turn Power Off` / `Turn Power On` *(gold)* | Any non-Cloud, non-passive single device | — |
| **Selected Cable Only** | `Reset Cable Routing` *(cyan)* | Selected Patch Cable has `>= 1` custom waypoint | — |
| **Selected Power Cord** | `Reset Cord Routing` *(gold)* | Selected Power Cord has `>= 1` custom waypoint | — |
| **Selection & View** | `Select All` | Enabled if topology has any rack or device | `Ctrl+A` |
| | `Fit to Screen` | Always shown | `F` |
| | `Reset View` | Always shown | `Ctrl+0` |
| **Destructive** | `Delete` *(red)* | Shown when any entity is selected | `Del` |

### Visual Overlays, Badges & Animated Telemetry on Canvas
- **In-Flight Packet Orbs & Tags:** Gliding frames leave a 3-step fading trail and display a short monospace pill tag above the orb when zoom `>= 0.58x` and wire opacity `>= 40%`: `ICMP`, `REPLY`, `ARP`, `DHCP`, `DNS`, `SVC`, `HTTP`, `VID`, `BKP`, `AI`, `DDOS`, `OSPF`, `VPN-ENC`, `ERR`. Shape geometry matches the 11-entry [Packet Legend](#packet-legend-11-entries) below (e.g., teal diamond for Video, violet square block for Backup/AI Sync, rotating pulsing crimson star-ring for DDoS, pulsing emerald ring for OSPF, violet shield with diamond core for VPN).
- **Drop Shockwaves:** Dropped/blocked packets trigger an expanding red ring + rising crimson pill reading `× <reason>`.
- **OSPF Convergence Ripple:** OSPF route convergence triggers a **double expanding emerald ring** + rising emerald monospace **`OSPF`** tag above converging routers.
- **VLAN Port Rings & Micro-Pills:** Any non-default VLAN port (`Access(vid != 1)`, `Trunk`, or port with Router-on-a-Stick sub-interfaces) renders a color-coded border ring around the jack and a compact micro-pill (**`V10`**, **`V20`**, **`V30`**, **`V99`**, **`V<id>`**, or violet **`TRK`**) when zoom `>= 0.58x`. Default `VLAN 1` ports stay visually clean.
- **STP Badges:**
  - Elected root switches display an emerald **`STP ROOT`** badge on the chassis faceplate.
  - Spanning-Tree blocked ports show an amber LED, amber jack outline, and an amber **`BLK`** micro-pill (with amber status dot) directly over the jack.
- **Broadcast Storm Loop Warning:** Unblocked L2 switch cycles render wide pulsing crimson-to-amber halos, 3 orbiting warm energy arcs along every cable in the loop, and a pulsing **`LOOP / STORM`** pill at the first loop cable's midpoint.
- **Link Saturation & Hover Pills:**
  - Hovering or selecting a Patch Cable displays endpoint pills (`NodeA:port`, `NodeB:port`) and a midpoint telemetry pill showing wire type, rated speed, live throughput & utilization (`Mbps`/`Gbps (%)`), latency (`<N>t`), simulated meters, PoE watts (if carrying PoE), or fault alerts (`! <badge> (<run_m>)`, `! NO PoE (<type>)`, `! PoE > <W>W MAX`).
  - Saturated links (`>= 95%`, or `>= 90%` with drops) show `SATURATED` in the hover pill, pulse with an amber-to-red halo, and display a red **`SAT`** badge at midpoint even when unselected (when zoom `>= 0.55x`).
  - Down cables show a red `×` circle; media/reach fault cables show a red `!` circle; PoE warning cables show an amber lightning bolt; active PoE cables show a gold dot at midpoint (zoom `>= 0.72x`).
- **Site-to-Site VPN Tunnel Arc:** Active enabled VPN tunnels draw a **dashed translucent violet Bezier arc** arching between gateway centers (parallel tunnels between the same pair fan out cleanly on alternating tiers), with circular violet endpoint anchors and a midpoint dark-slate pill showing a vector padlock icon + **`LOCK / VPN`**. Follows the **Violet** wire opacity slider (hides cleanly when Violet opacity is `0%` or `Hide All`).
- **Top-Left Mode Hint Banner & Toasts:** Contextual one-line hint pill for the active tool (`SELECT`, `PATCH CABLE`, `POWER CORD`, `PING TOOL`); action feedback toasts appear top-center for `3.8` seconds.

### Floating Canvas HUDs (Both Start Minimized!)
1. **Wire Opacity HUD (Bottom-Left of Canvas — starts collapsed, `expanded: false`):**
   - Controls opacity (`0%–100%`) **exclusively for Patch Cables, AC Power Cords, in-flight packets, and VPN arcs** — hardware cabinets and devices always remain 100% opaque.
   - **Collapsed header (`32px` tall):** **`> WIRE OPACITY`** (toggles to `v WIRE OPACITY` when expanded, `84px` tall), **`All 100%`**, **`Dim All`** (sets all to `15%`), and **`Hide All`** (sets all to `0%`; flips to **`Show All`** when all hidden).
   - **Expanded rows (2 rows):**
     - Row 1: `• LAN` (Cyan), `• Uplink` (Yellow), `• Mgmt` (Green), `• Power` (Gold) — each with a `0%–100%` slider.
     - Row 2: `• DAC` (Violet), `• Fiber` (Orange), `• WAN` (Red) — each with a `0%–100%` slider.
   - **Solo click:** Clicking any color label (`• LAN`, `• Power`, etc.) **solos** that wire type at `100%` and dims all others to `14%`. Click the same label again to restore all to `100%`.
   - **Smart interaction rules:** Cables dimmed below `30%` opacity are click-through (non-interactive) unless selected; the active cable type in `Patch` tool and AC cords in `Power` tool temporarily force to `100%` visibility.
2. **Corner Minimap HUD (Bottom-Right of Canvas — starts collapsed, `show_minimap: false`):**
   - **Collapsed pill (`84 × 26` px):** **`MAP`** label + **`+`** expand button (tooltip `Expand minimap (M)`).
   - **Expanded radar (`198 × 148` px, `184 × 112` px map area):** **`MAP`** + **`–`** collapse button (`Collapse minimap (M)`). Displays Floor Zones, Racks, Sticky Notes, Device dots (**pulsing red dots with halo** for tripped or unpowered devices), and the cyan **Camera Viewport rectangle**.
   - **Interactive navigation:** **Click or drag** anywhere inside the minimap to pan the main canvas camera immediately.
   - **Zoom Readout Pill:** Monospace `{N}%` badge sits immediately to the left of the Minimap HUD at the bottom-right corner.

---

## 4. Left Sidebar: Hardware Palette, Templates & Packet Legend

- **Header Row:** `HARDWARE PALETTE` (hover: *"Click to place or drag onto canvas / rack"*). On the Hardware tab, two compact square buttons sit on the right: **`+`** (*Expand all categories*) and **`-`** (*Collapse all categories*).
- **Segmented Tab Bar:** **`Hardware (75)`** (cyan accent) | **`Templates`** (violet accent).

### `Hardware (75)` Tab
- **Live Search Bar:** Placeholder `Search 75 items...`. Matches multi-token queries across item title, subtitle, category heading, form-factor pill (`CAB`, `1U`, `2U`, `4U`, `FLR`, `PoE`, `0W`), and hidden keywords. Shows a live **`N/75`** match counter when filtering and an inline **`×`** clear button. Pressing **`Escape`** while focused clears the query and surrenders focus. If no items match, displays `"No matching hardware"` with a **`Reset search & filter`** button.
- **8 Filter Chips (exact labels):**
  1. **`All`** — all 75 entries across all 17 categories
  2. **`Rack`** — Server Rack cabinet + all rack-mountable hardware (`1U` / `2U` / `4U`)
  3. **`Floor`** — all non-rack-mounted floor/wall/endpoint hardware
  4. **`Network`** — switching, routing, patch panels, PoE sourcing, wireless, telecom, timing, OOB mgmt
  5. **`Power`** — power distribution, cooling/env, PoE sourcing
  6. **`PoE`** — PoE sourcing (PSE) + all PoE Powered Devices (PD)
  7. **`Security`** — firewalls, DDoS/WAF, HSM, NVR, cameras, access control, intercom
  8. **`WAN/RF`** — routers, WAN modems/ISP, cloud, DDoS/WAF, PTP clock, wireless/RF, VoIP/telephony
- **Quick Annotation Row (2 buttons below chips):**
  - **`• Zone`** *(teal dot)* — *"Add a colored Floor Zone region to group racks & areas"* (places `420 × 280` px zone at viewport center).
  - **`• Note`** *(amber dot)* — *"Add a Sticky Note annotation onto the canvas"* (places `190 × 110` px note at viewport center).
- **17 Collapsible Hardware Categories:** Click any category header bar (`<CATEGORY> (N)`) to collapse/expand it (auto-expands during active search/filter). Each card shows an accent strip, mini vector icon, title, subtitle, and form-factor pill (`CAB`, `1U`, `2U`, `4U`, `FLR`, `PoE`, `0W`). **Click** a card to spawn automatically (rack gear mounts in the first open slot of the selected or available rack) or **drag-and-drop** onto the canvas or a specific rack U-slot. (Full 75-item inventory is in [Hardware, Cables & Power Catalog](./02-hardware-cables-and-power-catalog.md).)

### `Templates` Tab
- **Top CTA Button:** **`+ Save Selection as Template`** (cyan border; opens the Save Template modal for currently selected racks/devices + internal cables).
- **`BUILT-IN PREFABS (5)`** — click to stamp at viewport center or drag-and-drop onto canvas:
  1. **`Core Network Rack (8U)`** (`8U`) — `PDU • Patch • 24P SW • Router • Firewall`
  2. **`Branch PoE Closet (6U)`** (`6U+2`) — `UPS • PoE+ SW • Router • Wi-Fi AP • Cam`
  3. **`Storage & SAN Pod (8U)`** (`8U`) — `PDU • FC SAN SW • NAS • SAN • Tape Lib`
  4. **`8×GPU AI Cluster Pod (10U)`** (`10U`) — `ATS • InfiniBand NDR • 2× 4U GPU Nodes`
  5. **`Redundant A/B Power Plant`** (`4U+3`) — `Mains • Diesel Gen • Breaker • ATS + UPS`
- **`MY TEMPLATES (N)`** — loads user-saved `.json` prefabs from `~/Downloads/Data/Packet Forge/Templates/`. Includes a circular **refresh icon button** (`Rescan Templates folder`) in the section header and a dedicated top-right **`×`** button (`Delete custom template`) on every custom card (non-overlapping hit target so deleting never stamps the template).

### Packet Legend (11 Entries)
Rendered under the **`PACKET LEGEND`** header at the bottom of the `Hardware (75)` scroll area. Every entry matches the live canvas orb shape and color (`palette.rs` + `theme.rs`):

| # | Exact Legend Label | Canvas Shape | Primary Color |
| :-: | :--- | :--- | :--- |
| 1 | `ICMP Request / Trace` | Glowing Orb | Blue (`#3B82F6`) |
| 2 | `ICMP Echo Reply` | Glowing Orb | Green (`#22C55E`) |
| 3 | `ARP Request / Reply` | Glowing Orb | Yellow (`#FACC15`) |
| 4 | `DHCP / DNS Service` | Glowing Orb | Teal (`#14B8A6`) |
| 5 | `HTTP Web` | Ringed Glowing Orb (`HttpOrb`) | Cyan (`#38BDF8`) |
| 6 | `Video Stream` | Glowing Diamond | Teal (`#14B8A6`) |
| 7 | `Bulk Backup / AI Sync` | Glowing Square Block | Violet (`#A78BFA`) |
| 8 | `DDoS Flood` | Pulsing Spiky Star + Outer Ring | Crimson (`#F43F5E`) |
| 9 | `OSPF Routing` | Pulsing Ringed Orb (`PulseOrb`) | Emerald (`#34D399`) |
| 10 | `VPN Encrypted` | Glowing Shield + Diamond Core | Violet (`#A78BFA`) |
| 11 | `Dropped / Error / TTL` | Glowing Orb | Red (`#EF4444`) |

---

## 5. Right Context-Aware Inspector Panel

The Right Inspector dynamically adapts to **8 distinct selection contexts** (`show_inspector` in `inspector.rs`):

### Context 1: Nothing Selected (`INSPECTOR`)
- **`No Selection` Card:** Helper text prompting to click a rack, device, workstation, or cable.
- **`SIMULATION OVERVIEW` Card:** Live counters for `Simulation Tick`, `Server Racks`, `Hardware Units`, `Patch Cables`, `Power Cords`, `Floor Zones` *(if >0)*, `Sticky Notes` *(if >0)*, `Total Power Draw` (`W`), and `In-Flight Frames`.
- **`QUICK CONTROLS` Card:** 6 bulleted workflow reminders.

### Context 2: Multi-Selection (`MULTI-SELECTION (N ITEMS)`)
Triggered when `selected_racks + selected_nodes > 1`.
- **Summary & Action Card:** Shows `R rack(s) • D device(s) selected` plus buttons **`Copy (Ctrl+C)`**, **`Cut (Ctrl+X)`**, **`Duplicate (Ctrl+D)`**, **`+ Save Selection as Template`**, **`Delete All (Del)`**, and **`Clear (Esc)`**.
- **`ALIGN & DISTRIBUTE` Card:** 6 compact buttons — **`Left`**, **`Top`**, **`Center X`**, **`Center Y`** (enabled with `>= 2` movable racks/floor devices), **`Dist H`**, **`Dist V`** (enabled with `>= 3` movable racks/floor devices).
- **`QUICK AUTO-IP` Card:** `192.168.[0..255].10+/24` `DragValue` + **`Auto-Assign IPs`** button (assigns sequential `/24` IPs starting at `.10` and gateway `.1` to unconfigured IP hosts in the selection, including devices mounted inside selected racks, then recomputes LB health/OSPF/WAN/VPN).
- **`SELECTED ITEMS (click to focus)` List:** Scrollable clickable list of every selected rack (`[Rack] <Name> (<U>U • <N> mounted)`) and device (`• <Name> (<Type> • <Rack @ U / Floor>)`) to focus individually.

### Context 3: Floor Zone (`FLOOR ZONE`)
- Header: `FLOOR ZONE` + **`Delete Zone`** button.
- **`ZONE SETTINGS` Card:**
  - `Title:` singleline text edit (placeholder `e.g. DMZ, Core Cage, Pod A`; rendered uppercase on canvas).
  - `Zone Color:` 6 selectable pills (`• Cyan`, `• Emerald`, `• Amber`, `• Violet`, `• Rose`, `• Slate`).
  - `Width:` slider (`160..=1600 px`) & `Height:` slider (`160..=1600 px`).
  - Center coordinate readout (`Center: (x, y)`).

### Context 4: Sticky Note (`STICKY NOTE`)
- Header: `STICKY NOTE` + **`Delete Note`** button.
- **`NOTE CONTENT` Card:**
  - `Title:` singleline text edit (`Note heading...`).
  - `Body:` 6-row multiline text edit (`VLAN plan, IP ranges, rack notes...`).
  - `Pin Color:` 6 selectable pills (`• Cyan`, `• Emerald`, `• Amber`, `• Violet`, `• Rose`, `• Slate`).

### Context 5: Server Rack (`19" Equipment Rack • <N>U`)
- Header: Rack icon, Name, `19" Equipment Rack • <N>U`, **`Delete`** button (deletes rack and all mounted hardware).
- **`CABINET SETTINGS` Card:** `Name:` text edit; `Height (U):` slider (`lowest_occupied_u.max(4) ..= max(current, 16)`, suffix `U`).
- **`RACK QUICK ACTIONS` Card:** `Subnet: 192.168.[0..255].Y/24` `DragValue`, **`Auto-Assign Rack IPs (192.168.<N>.Y/24)`** button, and **`+ Save Rack as Template`** button.
- **`RACK ELEVATION (U-SLOTS)` Card:** Lists every slot `01U`..`NNU`; clicking any mounted device name selects that device directly.

### Context 6: Patch Cable Link (`PATCH CABLE INSPECTOR`)
- **Fault Banners** (if any link fault exists, e.g., Media Mismatch, Exceeds Max Reach, PoE Incompatible) with inline **`Fix`** button.
- **Main Card:**
  - Endpoint heading: `NodeA:portA <-> NodeB:portB`.
  - Live Physical Status line (`• LINK UP — <standard> (<speed>) • Run: <m> / <max>`, `• LINK DOWN — Carrier disabled`, `Media Mismatch`, or `Max Reach Exceeded`).
  - Active PoE readout (`PoE Active: <W>W (<PSE> -> <PD>)`) or PoE warning.
  - **Physical Spec & Throughput Box:** Speed, PoE rating, Queue frames, Reach (`<m> / <max>`), Default latency (`<N> ticks`), live **`Throughput: <speed> • <rate> Mbps (<pct>%)`** + color-coded progress bar + `Saturation drops: <N> frame(s)` (when >0).
  - Checkbox **`Patch Cable Connected (Carrier Up)`** (toggling down drops in-flight frames and recomputes power/PoE/STP/OSPF/WAN/VPN).
  - **`Wire Type (Speed / PoE / Reach):`** 6 selectable pills (`• LAN`, `• Uplink`, `• Mgmt`, `• DAC`, `• Fiber`, `• WAN`).
  - **`Latency (ticks):`** slider (`2..=40`; recomputes STP, OSPF & VPN).
  - **Routing row:** `Routing: Auto` or `Routing: N custom bend(s)` + **`Reset Path`** button (when `N > 0`).
  - **`Unplug Patch Cable`** button (red).

### Context 7: AC Power Cord (`AC POWER CORD INSPECTOR`)
- Header: `AC POWER CORD INSPECTOR`.
- Main Card: `<Source> -> <Target>`, live status (`LIVE • Carrying <W>W` or `DE-ENERGIZED (0W)`), Routing status (`Routing: Auto` / `Routing: N custom bend(s)` + **`Reset Path`** button), and **`Unplug Power Cord`** button (red).

### Context 8: Single Device Inspector (`Config`, `Tables`, `Terminal`)
- **Device Header:** Icon, Device Name, Display Type, **`Ping...`** button *(shown on non-L2, non-power, non-passive devices)*, **`Delete`** button (red).
- **Rack Mount Link** *(if rack-mounted)*: `Mounted in:` + clickable **`<RackName> • <U>U`** (or `<U1>U–<U2>U`) pill button to select the parent rack.
- **Fault Banners** *(shown above tabs whenever the node has active faults; scrollable up to `150px` if `> 2` faults)*: `FAULT` (red) or `WARN` (amber) pill, fault title, detail text, and one-click teal **`Fix`** button (hover shows exact fix action, e.g., `Set Gateway ...`, `Enable DHCP on Router`, `Reset Breaker CB-1`, `Enable STP`).
- **Tab Bar:** **`Config`** | **`Tables`** | **`Terminal`** *(omitted for passive hardware `PatchPanel`, `BlankingPanel`, `CableManager`, which render `Config` directly)*.

#### Tab 1: `Config` — Complete Card-by-Card Map (Top to Bottom)

| Card Heading | Shown On | Exact Controls & Behavior |
| :--- | :--- | :--- |
| **`IDENTITY`** | All devices | `Name:`, `Hostname:`; on `Server`: `Role:` ComboBox (`Web Server (HTTP/S)`, `Database Server (SQL)`, `DNS / DHCP Server`, `App / Compute Server`, `Hypervisor (VM Host)` — blocks 1U→2U switch if slot below is occupied); on non-L2, non-passive devices with ports: `Default GW:` and `DNS Server:` IPv4 fields (red text on invalid IP; auto-syncs with DHCP leases). |
| **`PASSIVE HARDWARE`** | `BlankingPanel`, `CableManager` | Informational 0W passive rack accessory summary. |
| **Storage Array Card** *(e.g. `NAS STORAGE ARRAY`, `SAN BLOCK ARRAY`, `OBJECT STORAGE NODE`, `JBOD DISK SHELF`, `BACKUP / TAPE LIBRARY`, `DEDICATED NVR STORAGE`)* | All 6 storage appliances (`kind.is_storage()`) | `Mode / RAID:` ComboBox with device-specific presets, `Pool Size:` slider (`4..=512 TB`), `Drive Bays:` slider (`2..=16 bays`). |
| **`POWER & ELECTRICAL`** | All devices except `Cloud` & passive hardware | • Live status readout (`POWERED`, `POWERED VIA <std>`, `ON BATTERY`, `BREAKER TRIPPED (OVERLOAD)`, `NO PoE POWER (OFF)`, `NO POWER (OFF)`).<br>• Power checkbox (`Mains Breaker ON` / `Panel Breaker ON` / `Generator Engine ON` / `ATS Transfer Switch ON` / `Power Switch ON`) + **`Reset Main`** (when tripped) + **`Reset All`** (on `CircuitBreaker` when main or any branch tripped).<br>• **PoE PD:** shows `[PoE] <PSE>` source or unpowered requirement.<br>• **PoE PSE (`PoeSwitch`, `PoeCoreSwitch`, `PoeInjector`):** `PoE Output` bar, **`PoE Budget:`** slider (`60..=1480 W` / `30..=740 W` / `15..=90 W`), and `Active PoE Devices` list.<br>• **AC Input:** single `AC Input: [AC] <Src>` + **`Unplug`**; on `Ats`: **`AC Dual-Feed Inputs (N/2)`** listing `Feed A` & `Feed B` (`LIVE`/`OFF`) + **`Unplug`**.<br>• **Power Providers:** `Load` bar + **`Breaker Limit:`** slider (`200..=20000 W` Generator, `10000 W` CircuitBreaker, `6000 W` ATS, `3600 W` Mains/UPS/PDU).<br>• **UPS:** `Battery: <N>%` progress bar.<br>• **CircuitBreaker:** **`BRANCH CIRCUIT BREAKERS (CB-1 .. CB-6)`** — per slot `#1..#6`: editable circuit label, **`ON`** / **`OFF`** / **`RESET TRIP`** toggle, **`15A`** (`1800W`) / **`20A`** (`2400W`) / **`30A`** (`3600W`) rating pills, live load `<W>/<max>W`, wired target `-> <Name>` + **`Unplug`**.<br>• **Other Power Providers:** `AC Outlets (used/max):` list + **`Unplug`** per cord. |
| **`STP LOOP PROTECTION`** | All L2 switches (`kind.is_layer2_switch()`) | Checkbox **`Enable STP Loop Protection`**, **`Bridge Priority:`** ComboBox (`4096 (Prefer Root)`, `16384`, `32768 (Default)`, `49152`, `61440 (Backup)`), live root badge (`ROOT BRIDGE`, `Root: <name>`, `Root: (standalone)`, or `OFFLINE`), and connected port role pills (`ROOT`, `DESG`, `FWD`, `BLK`). |
| **`VLAN GATEWAYS (ROUTER-ON-A-STICK)`** | `Router`, `Firewall`, `ModularCoreSwitch` | Active sub-interfaces list (`<port>.<vid>`, `VLAN <vid>`, `<ip>/<prefix>`, `[DHCP]` tooltip, `x` remove); builder row: port ComboBox, VLAN preset ComboBox (`VLAN 10 (Staff)`, `VLAN 20 (Cameras)`, `VLAN 30 (Guest)`, `VLAN 99 (Mgmt)` — auto-fills `192.168.<vid>.1/255.255.255.0`), IPv4 & mask inputs, **`+ DHCP Pool`** checkbox, **`+ Add VLAN Gateway`** button. |
| **`LOAD BALANCER (ADC)`** | `LoadBalancer` | `Virtual IP (VIP):` input, `Algorithm:` ComboBox (`Round Robin` / `Least Load`), **`Auto-Discover Backend Servers`** button, `Backend Pool (healthy/total healthy):` list (green/red health dot, IP, device name, `<N> req`, `x` remove), plus manual `Add Backend IP` input + **`+ Add`** (or `Enter`). |
| **`INTERNET NAT & PORT FORWARDING`** | `Router`, `Firewall`, `ModularCoreSwitch` | Checkbox **`Enable Internet NAT`** (+ emerald `NAT ON` badge), `WAN Interface:` ComboBox (`Auto (Detect WAN)` or specific port), `Port Forwards:` list (enable checkbox, `Ext :<ext> -> <ip>:<int> [<desc>]`, `x` remove), draft inputs (`Ext Port`, `Internal IP`, `Int Port`, `Description`) + **`+ Add`** (or `Enter`). |
| **`DYNAMIC ROUTING (OSPF)`** | `Router`, `Firewall`, `ModularCoreSwitch` | Checkbox **`Enable OSPF Auto-Routing`** (+ emerald `<N> learned` pill), `Area:` `DragValue` (`0..=65535`, default `0`). |
| **`WAN FAILOVER & BGP`** | `Router`, `Firewall`, `ModularCoreSwitch` | Live `Active Path:` badge (`PRIMARY` emerald / `BACKUP` amber / `DOWN` crimson) + optional `AS<asn>` label, `Primary WAN:` ComboBox, `Backup WAN:` ComboBox (excludes primary port), `BGP ASN:` input (`65001 (optional)`). |
| **`SITE-TO-SITE VPN TUNNELS`** | `Router`, `Firewall`, `ModularCoreSwitch` | Existing tunnels list (enable checkbox, status dot, peer name, `ACTIVE`/`DOWN`/`OFF` badge, `Remote: <subnets>`, `x` remove); `Peer:` ComboBox of unlinked VPN-capable peers + **`+ Link Site-to-Site VPN`** button. |
| **`ROUTING TABLE`** | `kind.is_router_like()` (Router, Firewall, Cloud, ModularCoreSwitch, LoadBalancer, WAN modems, DdosWaf) | Unified list displaying `[STATIC]` (with `x` delete), `[OSPF]` (with `cost <N>`), `[VPN]`, and `[WAN]` entries; static route form (`Dest:`, `Mask:`, `Next Hop:`, **`+ Add Static Route`**). |
| **`DDOS SCRUBBER / WAF SHIELD`** | `DdosWaf` | Prominent card with **`DDoS Scrubber Shield`** checkbox and **`SHIELD ON`** (emerald) / **`SHIELD OFF`** (red) badge. |
| **`INTERFACES / PORTS`** | Any device with `>= 1` port | Per-port sub-card: live LED dot (red down / amber STP blocked / green linked / muted open), port name, `<-> <Peer>:<Port>` + **`Unplug`** (or `(unplugged)`), **`Up`** admin checkbox, `MAC:` address.<br>• On L2 switches & VLAN-subinterface routers: **`VLAN:`** ComboBox (`VLAN 1 (Default)`, `VLAN 10 (Staff)`, `VLAN 20 (Cameras)`, `VLAN 30 (Guest)`, `VLAN 99 (Mgmt)`, `Trunk (All)`), STP role pill on switches, and `Sub-IFs:` summary.<br>• On non-L2, non-passive ports: **`Auto (DHCP)`** / **`Static IP`** toggles + **`Renew Lease`** button (on DHCP-eligible end-device ports), plus **`IPv4:`** and **`Mask:`** inputs (typing an IP switches off DHCP and defaults mask to `255.255.255.0` if blank). |
| **`NETWORK SERVICES`** | DHCP: `Router`, `Firewall`, `ModularCoreSwitch`, `WlanController`, `Server` (`Dns`/`Generic`/`App`)<br>DNS: same minus `WlanController` | • **DHCP Server:** **`Enable DHCP Server`** checkbox, `Pool Start:`, `Pool End:` (validates `Pool Start <= Pool End`), `Gateway:`, `DNS:`, and **`Active Leases (N):`** (`MAC -> IP`).<br>• **DNS Server:** **`Enable DNS Server`** checkbox, **`Auto-Register LAN Hostnames`** checkbox, **`Custom Records (Hostname -> IP):`** list with `x` remove, plus hostname `->` IPv4 inputs + **`+ Add`** (or `Enter`). |
| **`FIREWALL RULES (ACL)`** or **`WAF / DDoS SCRUBBER RULES (ACL)`** | `Firewall`, `DdosWaf` | `Default Policy:` (`ALLOW` / `DENY`), rule list (enable checkbox, `ALLOW`/`DENY`, `<src> -> <dst>`, `x` remove), add-rule form (`Action:` `DENY`/`ALLOW`, `Src CIDR:`, `Dst CIDR:`, `Label:`, **`+ Add Firewall Rule`**). |

#### Tab 2: `Tables`
- **On L2 Switches:** **`MAC ADDRESS TABLE (CAM)`** (`VLAN`, `MAC`, `Port`, `Tick`) + **`Clear MAC Table`** button.
- **On All Other Active Devices:**
  - **`ARP CACHE`** (`IPv4`, `MAC`, `TTL` in ticks) + **`Flush ARP Cache`** button.
  - **`PENDING ARP QUEUE`** *(shown only when non-empty)*: `Waiting for <next_hop> -> dst <dst_ip> (<rem>t left)`.
  - **`ROUTING TABLE`** *(shown on `kind.is_router_like()`)*: read-only view of all Static, OSPF, VPN, and WAN routes.

#### Tab 3: `Terminal` (Built-In Device Mini-CLI)
- **Quick Command Buttons (1-click execution):**
  - **All active devices:** `ip addr`, `arp -a`, `route`, `help`
  - **L2 switches additionally:** `mac`
  - **Non-L2 active devices additionally:** `ping web-srv`, `nslookup web-srv`, `ping 192.168.1.20`, `traceroute 192.168.1.20` *(automatically resumes simulation playback)*
- **Output Scrollback:** Dark console panel (retains last 200 lines; green replies/addresses, red errors/timeouts/NXDOMAIN, cyan command echoes).
- **Command Input Row:** `{hostname}$` prompt + monospace input (placeholder `ping <ip|host> | nslookup <host> | traceroute <ip>`) + **`Run`** button (or press `Enter`; running `ping`, `nslookup`, or `traceroute` automatically starts playback and returns focus to the input). Supported commands also include `clear`, `ifconfig`, `arp`, `ip route`, `tracert`, `show mac`, and `?`.

---

## 6. Bottom Collapsible Drawer

Located across the bottom edge (`open: true` by default, `245px` height, resizable `120..=460px`, collapses to `34px`). Toggle open/closed with the left **`v` / `>`** chevron button or hotkey **`L`**. Clicking any of the 3 tab buttons automatically opens the drawer if collapsed.

### Drawer Header Bar
- **`v` / `>`** toggle button (`Collapse / Expand bottom drawer (L)`)
- Tab 1: **`Packet Inspector`** + live `{N} events` counter + red **`{N} drops`** badge *(if >0)*
- Tab 2: **`NOC & Syslog`** + amber/red **`{N} faults`** badge *(if >0)*
- Tab 3: **`Automation`** + cyan **`{N}`** rule count badge *(if >0)*
- Right-aligned tab-specific controls (when open):
  - On `Packet Inspector`: **`Auto-scroll`** checkbox + **`Clear Log`** button
  - On `NOC & Syslog`: `Tick 00000 • N syslog` readout + **`Auto-scroll`** checkbox
  - On `Automation`: `enabled/total active • 4 playbooks` readout

### Tab 1: `Packet Inspector`
- **7 Filter Chips:** **`All`**, **`ICMP`** *(ICMP + TRACEROUTE)*, **`ARP`**, **`DHCP/DNS`**, **`Traffic`** *(HTTP, Video, Backup, AI-SYNC, DDoS)*, **`Routing`** *(OSPF, VPN, WAN-FO, BGP-WAN)*, **`Drops`** *(Dropped, Blocked, TimedOut)*.
- **Search Box:** Placeholder `Filter IP / node / reason...` + inline **`x`** clear button when non-empty. Matches source/dest IP, node name, port name, protocol, action, or reason.
- **Columns:** `Tick`, `Source -> Dest`, `Proto`, `Node / Port` *(clickable cyan link to select that device)*, `Action`, `Reason`.
- **Inline `Fix` Button:** On rows carrying a `QuickFix`, an inline **`Fix`** button (emerald on Dropped/Blocked, amber otherwise; hover shows fix description) executes the repair immediately as an undoable step.

### Tab 2: `NOC & Syslog`
- **Top KPI Strip (4 equal-width cards):**
  1. **`FLEET UP %`** — percentage up (`{up}/{total} up`, or `--` if empty)
  2. **`TOTAL WATTS`** — `{W} W` (`{N} powered`)
  3. **`THROUGHPUT`** — `{M} Mbps` (`{N} flow(s)`)
  4. **`ACTIVE ALERTS`** — total fault count (`{N} crit`)
- **Left Column (~36% width): `TOP UTILIZED LINKS`** (`{N} active`)
  - Displays sorted active links with endpoint label, speed rating, utilization bar (cyan `<55%`, amber `55–84%`, red `>=85%` or drops), `{Mbps} ({pct}%)` (+ `• N drops` if saturated), and a cyan **`Jump`** button that selects and focuses the cable on the canvas.
- **Right Column (~64% width): `SYSLOG STREAM`**
  - **4 Severity Filter Chips:** **`All`**, **`INFO`** (cyan), **`WARN`** (amber), **`CRIT`** (red).
  - **Search Box:** Placeholder `Search syslog...` + inline **`x`** clear button.
  - **`Clear`** button (clears syslog buffer).
  - **Stream Rows:** `[T:00000]` + severity badge + category + source device + message + **`Jump`** button (selects & focuses the referenced device or link; disabled with tooltip *"Target device or link was deleted"* if removed).

### Tab 3: `Automation`
- **Left Column (~58% width): `IF-THEN AUTOMATION RULES`** (`{N} rule(s)`)
  - **No-Code `WHEN -> THEN` Rule Builder Card:**
    - **`WHEN` Row:**
      - Trigger ComboBox (6 triggers): **`Node Lost Power`**, **`Breaker Tripped`**, **`Link Down`**, **`Link Congested`** *(defaults to `>= 80%`)*, **`DDoS Detected`**, **`UPS Battery Below`** *(defaults to `<= 25%`)*.
      - Target Device or Link ComboBox (prioritizes relevant hardware types; excludes passive hardware).
      - Threshold `DragValue` (`0%..=100%`) when using `Link Congested` (`>=`) or `UPS Battery Below` (`<=`).
    - **`THEN` Row:**
      - Action ComboBox (5 actions): **`Set Power Switch`**, **`Reset All Breakers`**, **`Toggle WAF Shield`**, **`Switch WAN to Backup`**, **`Log NOC Alert`**.
      - Target Device ComboBox (or `Alert message...` `TextEdit` for `Log NOC Alert`).
      - **`ON` / `OFF`** state toggle button for `Set Power Switch` and `Toggle WAF Shield`.
    - **Submit Row:** Optional `Rule name (optional)` `TextEdit`, **`Cooldown`** `DragValue` (`1..=10,000` ticks, suffix `t`, default `60t`), and **`+ Add Rule`** button (disabled with amber validation message if topology lacks required target or alert message is empty).
  - **Active Rules List:** Each rule card displays an **enable/disable checkbox**, `{name} • WHEN <trigger> -> THEN <action>`, amber **`MISSING`** badge *(if target was deleted)*, **`fired Nx`** badge, **`cd <N>t`** cooldown label, and red **`x`** delete button (`Delete rule`).
- **Right Column (~42% width): `PROVISIONING PLAYBOOKS`** (`1-click • Undoable`)
  - 4 atomic, single-Undo playbook cards, each with a colored **`Run`** button (details in [NOC, Automation, Diagnostics & Files](./04-noc-automation-diagnostics-and-files.md)):
    1. **`Configure LAN DHCP & DNS`** — *"Enable DHCP pools on routers, Auto-DNS, and trigger client leases"*
    2. **`Enable OSPF Everywhere`** — *"Enable OSPF Area 0 on all routers/firewalls/L3 cores and converge routes"*
    3. **`Isolate Cameras (VLAN 20)`** — *"Put cameras/NVR in Access VLAN 20, trunk uplinks, add 192.168.20.1/24 GW"*
    4. **`Enable Edge NAT & WAF`** — *"Enable 1-Click NAT on edge routers/firewalls and turn ON all WAF shields"*

---

## 7. Modals & Dialogs

### 1. Quick Jump & Live Faults Palette (`Ctrl+K` / `Find` / Power Health Pill)
- **Header:** `QUICK JUMP` + `Ctrl+K` badge + **`All`** and **`Faults (0)` / `! Faults (N)`** mode toggles + `N result(s)` + `×` close button.
- **Search Input:** Auto-focused on open; multi-token case-insensitive scoring.
  - **`All` mode searches 6 sections:** `LIVE FAULTS`, `DEVICES & IPS` (matches device name, hostname, type, prefix, rack/U location, and **every configured IPv4**), `SERVER RACKS`, `FLOOR ZONES`, `STICKY NOTES` (matches title and body), and `QUICK COMMANDS` (9 commands: `Add Floor Zone`, `Add Sticky Note`, `Toggle Grid Snap`, `Toggle Minimap`, `Fit Topology to Screen`, `Reset Camera`, `Save Selection as Template`, `Save As...`, `Load Topology...`).
  - **`Faults` mode:** filters strictly to `LIVE FAULTS` (opened directly by clicking the toolbar Power/Health pill).
- **Inline `Fix` Button:** Fault rows that support a one-click `QuickFix` display an emerald **`Fix`** button on the right. Clicking **`Fix`** applies the repair and closes the palette; clicking the rest of the row (or pressing `Enter`) jumps the camera to and selects the faulted node/link.
- **Keyboard Navigation:** **`ArrowUp`** / **`ArrowDown`** wrap through results (a stationary mouse pointer does **not** steal selection back from keyboard navigation), **`Enter`** jumps/runs the highlighted item, **`Escape`** or clicking the dimmed backdrop closes immediately.

### 2. Custom Dark-Themed File Browser (`Save Topology As — Packet Forge` / `Load Topology — Packet Forge`)
Resizable, movable floating window (`default 660 × 380` px, min `520 × 300` px).
- **Default Save Folder:** **`~/Downloads/Data/Packet Forge`** (automatically created if missing; falls back to `~/Downloads` → `~` → current working directory).
- **Top Navigation Bar:**
  - **`^ Up`** (`Go to parent folder`), **`Refresh`** (`Refresh folder contents`), **`+ Folder`** *(Save As mode only — toggles inline `New Folder:` input with `Create` / `Cancel`; `Escape` cancels folder creation without closing the dialog)*, and editable monospace **Path Entry** box (press `Enter` to navigate directly to a typed directory or, in Load mode, select a typed file path).
- **Left `PLACES` Sidebar (`156px`):** Quick-jump buttons for **`Packet Forge`** (cyan primary), **`Downloads`**, **`Documents`**, **`Desktop`**, and **`Home`** (shown when present).
- **Central File Listing:**
  - **`Filter files...`** search box + **`*.json only`** checkbox (checked by default; hides dotfiles unless search starts with `.`).
  - Single-click a folder to open it; single-click a file to select & preview it; **double-click** a file to load (in Load mode) or save/prompt overwrite (in Save As mode).
- **Bottom Status, Preview & Action Bar:**
  - Live JSON topology preview on selected `.json` files: `Topology preview: R rack(s) • D device(s) • L cable(s) • P power cord(s)` (emerald) or amber invalid-file warning.
  - **Save As mode:** `File name:` monospace input (auto-appends `.json` if omitted; rejects invalid names/folders), **`Save`**, and **`Cancel`**. If the target already exists, an amber inline confirmation bar appears: `'<file>' already exists. Overwrite it?` with **`Overwrite`** and **`Cancel`**.
  - **Load mode:** Selected filename readout, **`Load`** (also triggered by pressing `Enter` when a file is selected and no input is focused), and **`Cancel`**. Pressing **`Escape`** closes the dialog.

### 3. Save Selection as Template Modal (`SAVE SELECTION AS TEMPLATE`)
Opened from the `Templates` tab CTA, Multi-Selection/Rack Inspector, Right-Click menu, or Quick Jump command.
- Displays included item summary (`Includes: R rack(s), D device(s), L cable(s)`), auto-focused **`Template Name`** input (`e.g. Edge DMZ Pod`), destination directory readout (`Saves to ~/Downloads/Data/Packet Forge/Templates`), **`Save Template`** (emerald; also submits on `Enter`), and **`Cancel`** (or `Escape` / click backdrop).
- On save, automatically refreshes custom templates and switches the Left Sidebar to the **`Templates`** tab.

### 4. Keyboard Shortcuts Window (`Keyboard Shortcuts`)
Opened via **`?`**, **`F1`**, toolbar **`?`** button, or **`View v` → `Keyboard Shortcuts (?)`**.
- Movable, collapsible, resizable floating window (`default 480 × 460` px, min `340 × 220` px) organized into 4 cards: `EDITING & HISTORY`, `MOUSE & SELECTION`, `TOOLS & SIMULATION`, and `FILE & VIEWPORT`. Closes via its titlebar `×`, pressing **`Escape`**, or toggling `?`/`F1`.

---

## 8. Complete Keyboard Shortcuts Master Table

> **Platform Note:** `Ctrl` represents `Modifiers::COMMAND` in egui (`Ctrl` on Linux/Windows, `Cmd` on macOS).

### Focus Protection & `Escape` Precedence Rules (`handle_global_shortcuts` in `app.rs`)
1. **Always Active (even over modals or focused inputs):** **`F11`** (Fullscreen toggle).
2. **Modal Ownership:** While `File Browser`, `Quick Jump`, or `Save Template` modal is open, global canvas shortcuts are suspended; each modal handles its own `Escape` / `Enter` / `Arrow` keys.
3. **Global File & Help Shortcuts (work even while a `TextEdit` is focused):** **`Ctrl+S`**, **`Ctrl+Shift+S`**, **`Ctrl+O`**, and **`F1`**.
4. **Popup-Aware `Escape` Precedence Chain:**
   1. If any egui dropdown/menu popup (`ComboBox`, `File v`, `View v`) is open → egui closes the popup first (`app.rs` does not consume `Escape`).
   2. If the Hardware Palette search box has focus → `palette.rs` clears the search query and surrenders focus.
   3. Else if the **Keyboard Shortcuts** window is open → closes it.
   4. Else if the **`Traffic v` Popover** is open → surrenders any inner text focus and closes the popover.
   5. Else (when no `TextEdit` holds keyboard focus):
      - If any transient canvas interaction is active (context menu, port picker, pending cable/power/ping click, marquee box, active drag, or palette drag) → cancels the transient interaction without altering tool or selection.
      - Else if active tool is not `Select` → switches back to **`Select`**.
      - Else → clears the canvas selection.
5. **`TextEdit` Focus Protection (`ctx.wants_keyboard_input()`):** Whenever any text field (Device Name, Hostname, IP/Mask, Gateway, DNS, Terminal, Search bars, Sticky Note body, Traffic Target IP, etc.) is focused, **all single-key, clipboard (`Ctrl+C`/`X`/`V`), undo/redo (`Ctrl+Z`/`Y`), `Delete`/`Backspace`, `Ctrl+A`/`D`/`K`/`N`, zoom, and arrow-nudge shortcuts are blocked** so text editing is never hijacked.

### Master Reference Table

| Category | Shortcut | Action | Works While Typing in `TextEdit`? |
| :--- | :--- | :--- | :---: |
| **Window** | `F11` | Toggle Fullscreen | Yes |
| **Help** | `F1` | Toggle Keyboard Shortcuts window | Yes |
| | `?` *(or `Shift+/`)* | Toggle Keyboard Shortcuts window | No |
| **File** | `Ctrl+S` | Save current `.json` (or open Save As if untitled) | Yes |
| | `Ctrl+Shift+S` | Save As... (open File Browser in Save As mode) | Yes |
| | `Ctrl+O` | Load... (open File Browser in Load mode) | Yes |
| | `Ctrl+N` | Clear Canvas (undoable with `Ctrl+Z`) | No |
| **Navigation & Search** | `Ctrl+K` | Open Quick Jump & Command Palette (`All` mode) | No |
| | `F` or `Ctrl+1` | Fit topology to screen | No |
| | `Home` or `Ctrl+0` | Reset zoom (`100%`) and return camera to origin | No |
| | `+` / `=` *(with or without `Ctrl`)* | Zoom in (`× 1.18`, max `230%`) | No |
| | `-` *(with or without `Ctrl`)* | Zoom out (`÷ 1.18`, min `35%`) | No |
| | `G` | Toggle `20px` Grid Snap (hold `Alt` while dragging to bypass) | No |
| | `M` | Toggle interactive Corner Minimap | No |
| | `L` | Toggle bottom drawer (`Packet Inspector` / `NOC` / `Automation`) | No |
| **Simulation** | `Space` | Play / Pause simulation clock | No |
| | `.` *(Period)* | Pause and advance simulation by exactly 1 tick | No |
| | `R` | Reset simulation runtime state (preserves topology & Undo/Redo) | No |
| **Tools** | `1` or `V` | Switch to **Select** tool | No |
| | `2` or `C` | Switch to **Patch Cable** tool | No |
| | `3` or `E` | Switch to **AC Power Cord** tool | No |
| | `4` or `P` | Switch to **Ping** tool | No |
| **Editing & History** | `Ctrl+Z` | Undo last structural topology edit (up to 100 steps) | No *(uses text undo)* |
| | `Ctrl+Y` or `Ctrl+Shift+Z` | Redo | No *(uses text redo)* |
| | `Ctrl+C` | Copy selected racks, devices & internal cables/power cords | No *(uses text copy)* |
| | `Ctrl+Shift+C` | Copy selected racks & devices **without** cables | No |
| | `Ctrl+X` | Cut selection to clipboard | No *(uses text cut)* |
| | `Ctrl+V` | Paste clipboard at cursor (if over canvas) or viewport center | No *(uses text paste)* |
| | `Ctrl+D` | Duplicate selection in place (`+42px, +42px` offset) | No |
| | `Ctrl+A` | Select all racks & floor devices | No *(uses text select all)* |
| | `Delete` or `Backspace` | Delete selected rack(s), device(s), cable, power cord, zone, or note | No *(edits text)* |
| | `Arrow Keys` | Nudge selected racks, floor devices, zone, or note by `10px` | No *(moves caret)* |
| | `Shift + Arrow Keys` | Nudge selected items by `40px` | No *(selects text)* |
| **Cancel / Dismiss** | `Escape` | Popup → Palette search → Shortcuts → Traffic Popover → Transient tool/drag → Select tool → Clear selection | Context-aware *(see chain above)* |
