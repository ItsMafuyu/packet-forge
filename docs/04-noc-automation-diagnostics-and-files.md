# Packet Forge — NOC, Automation, Diagnostics, Files & Troubleshooting Reference

> **Navigation — Packet Forge Documentation Suite**
> - [00 — Overview, Mental Model & AI Teaching Guide](./00-overview-and-ai-teaching-guide.md)
> - [01 — UI Controls, Panels & Keyboard Shortcuts](./01-ui-controls-and-shortcuts.md)
> - [02 — Hardware, Cables & Power Catalog](./02-hardware-cables-and-power-catalog.md)
> - [03 — Networking Protocols, Services & CLI](./03-networking-protocols-and-services.md)
> - **04 — NOC, Automation, Diagnostics, Files & Troubleshooting Reference** *(this document)*

This document is the 100% source-verified operational reference for **Live Fault Detection (`SimFault`)**, **1-Click Guided Repairs (`QuickFix`)**, **Packet Drop/Block/Timeout diagnostics**, the **Live NOC Dashboard & Syslog Stream**, the **Visual If-Then Automation Engine**, **1-Click Provisioning Playbooks (`PlaybookKind`)**, **Save/Load JSON Schema v3 & Undo/Redo Hygiene**, and the **Master AI Troubleshooting Decision Tree**.

Every enum variant, threshold, formula, debounce window, string pattern, and shortcut below is verified directly against `crates/sim-core` and `crates/sim-app`.

---

## Table of Contents

1. [Live Fault Detection & 1-Click Guided Diagnostics (`SimFault` & `QuickFix`)](#1-live-fault-detection--1-click-guided-diagnostics-simfault--quickfix)
2. [Live NOC Dashboard & Syslog Telemetry](#2-live-noc-dashboard--syslog-telemetry)
3. [Visual If-Then Automation Rules Engine](#3-visual-if-then-automation-rules-engine)
4. [1-Click Provisioning Playbooks (`PlaybookKind`)](#4-1-click-provisioning-playbooks-playbookkind)
5. [Save/Load JSON File Format, Undo/Redo & State Hygiene](#5-saveload-json-file-format-undoredo--state-hygiene)
6. [Master AI Troubleshooting Decision Tree (`Symptom -> Check -> Fix`)](#6-master-ai-troubleshooting-decision-tree-symptom---check---fix)

---

## 1. Live Fault Detection & 1-Click Guided Diagnostics (`SimFault` & `QuickFix`)

Packet Forge continuously scans the live topology via `Simulation::collect_faults()` (`crates/sim-core/src/engine.rs`). Results are sorted with **Critical (`CRIT` / `FAULT`)** issues first and **Warning (`WARN`)** issues second (`faults.sort_by_key(|f| !f.is_critical)`).

### 1.1 Complete Table of Every Fault Detected by `collect_faults()`

| # | Fault Type | Severity | Target (`FaultTarget`) | Exact Trigger Condition | Emitted Title & Detail Pattern | Attached `QuickFix` |
|---|---|---|---|---|---|---|
| 1 | **Broadcast Storm / L2 Switch Loop** | **Critical** (`is_critical: true`) | `Node(first_switch)` | Unblocked Layer 2 cycle across powered switches recorded in `active_storm_loops` (at least one loop link forwarding without STP blocking). | **Title:** `Switch loop / broadcast storm detected between <SW-A> and <SW-B>` *(or `on <SW>` if 1 switch)*<br>**Detail:** `<title> (loop switches: <list>) - enable STP to block the redundant link` | `EnableStpOnSwitches { nodes }` |
| 2 | **Main Breaker Tripped** | **Critical** (`is_critical: true`) | `Node(d.id)` | `d.power.tripped == true` on any power-supplying device (`PowerSource`, `Ups`, `Pdu`, `CircuitBreaker`, `Ats`, `DieselGenerator`) after downstream load exceeded `d.power.max_watts`. | **Title:** `<name> — Main Breaker Tripped`<br>**Detail:** `Overload exceeded <max_watts>W capacity — reset breaker in Inspector` | `ResetBreaker { node, circuit: None }` |
| 3 | **Branch Circuit Breaker Tripped** | **Critical** (`is_critical: true`) | `Node(d.id)` | `d.kind == CircuitBreaker` and any branch circuit `CB-1..CB-6` has `c.tripped == true` (branch load exceeded `c.max_watts`; selective coordination trips branches *before* the main breaker). | **Title:** `<name> — Branch <label> Tripped`<br>**Detail:** `Circuit CB-<slot> exceeded <max_watts>W limit — reset branch breaker` | `ResetBreaker { node, circuit: Some(slot) }` |
| 4 | **Unpowered Device** | **Warning** (`is_critical: false`) | `Node(d.id)` | `!d.power.tripped && !d.is_powered() && !d.kind.is_passive() && d.kind != Cloud` (passive hardware `PatchPanel`, `BlankingPanel`, `CableManager` and `Cloud` are excluded). | **Title:** `<name> — Unpowered`<br>**Detail (3 cases):**<br>• Switch off: `Power switch is OFF`<br>• PoE PD: `Needs <poe_standard_label or "PoE"> Ethernet feed from an energized PoE Switch or Injector`<br>• AC device: `No live AC power feed connected` | `None` *(flip power switch ON, wire AC power cord, or connect copper cable to an energized PoE PSE)* |
| 5 | **No IPv4 Address (DHCP Disabled)** | **Warning** (`is_critical: false`) | `Node(d.id)` | Powered `is_end_device()` with `primary_ip().is_none()` and at least one `admin_up` connected port, AND an L2-reachable powered DHCP-capable router/device (`Router` > `Firewall` > `ModularCoreSwitch` > `Server` > `WlanController`) exists whose main `dhcp_server` AND all VLAN sub-interface `dhcp_pool`s are disabled. | **Title:** `<name> — No IPv4 Address`<br>**Detail:** `Connected to LAN with <router_name>, but DHCP Server is disabled` | `EnableDhcpOnRouter { router }` |
| 6 | **Missing Default Gateway** | **Warning** (`is_critical: false`) | `Node(d.id)` | Powered `is_end_device()` with `primary_ip().is_some()` and `default_gateway.is_none()`, AND an L2-reachable powered router-like device (`Router` > `Firewall` > `ModularCoreSwitch` > other) has an `admin_up`, connected physical or VLAN sub-interface IP in the same subnet as one of the endpoint's `admin_up` connected ports. | **Title:** `<name> — Missing Default Gateway`<br>**Detail:** `Cannot reach remote subnets — set Default Gateway to <gw_ip> (<router_name>)` | `SetDefaultGateway { node, gateway }` |
| 7 | **Media Mismatch** | **Critical** (`is_critical: true`) | `Link(link.id)` | Link `up == true` AND either:<br>• Any endpoint port starts with `fc` (Fibre Channel) on a non-optical cable (`!spec.is_optical`, i.e., anything except `Orange` Fiber), OR<br>• Any endpoint port starts with `ib` (InfiniBand) on a cable that is neither `Orange` Fiber nor `Violet` DAC. | **Title:** `<A> <-> <B> — Media Mismatch`<br>**Detail:** `Media mismatch: <fc_port> is an optical Fibre Channel port — use Orange Fiber (not <standard>)` OR `Media mismatch: <ib_port> is an InfiniBand OSFP/QSFP port — use Orange Fiber or Violet DAC (not <standard>)` | `SwitchLinkCable { link, color: Orange }` |
| 8 | **Max Reach Exceeded** | **Critical** (`is_critical: true`) | `Link(link.id)` | Link `up == true` and total world-space run `link_length_px(link.id)` (including user bend waypoints) exceeds `spec.max_reach_px`:<br>• `Violet` DAC: `550 px` (`5m`)<br>• `Green` Cat5e: `1100 px` (`100m`)<br>• `Cyan` Cat6: `1200 px` (`100m`)<br>• `Yellow` Cat6A: `1400 px` (`100m`)<br>• `Orange` Fiber & `Red` WAN: unlimited (`None`) | **Title:** `<A> <-> <B> — Max Reach Exceeded`<br>**Detail:** `Signal lost: <standard> run (<run_m>) exceeded <max_reach_label> max reach — switch to Cat6A or Fiber` | `SwitchLinkCable { link, color }` *(Cyan/Yellow if PoE link within copper reach; otherwise Orange Fiber)* |
| 9 | **PoE Cable Mismatch** | **Warning** (`is_critical: false`) | `Link(link.id)` | Link `up == true` connecting an energized PoE PSE (`PoeSwitch`, `PoeCoreSwitch`, or `PoeInjector` port `poe0`, `admin_up`) to a PoE PD (`power_switch == true`) where `spec.poe_max_watts < pd.power_draw_watts()` (e.g., 0W Fiber/DAC/WAN cable, or 15W Cat5e feeding a >15W PoE+/PoE++ PD). | **Title:** `<A> <-> <B> — PoE Cable Mismatch`<br>**Detail:** `<standard> carries no PoE power (0W) — switch to Cat6/Cat6A for <pd> (<draw>W)` OR `<standard> PoE limit (<max>W) < <pd> draw (<draw>W) — upgrade to Cat6/Cat6A` | `SwitchLinkCable { link, color }` *(Cyan if `<= 60W` & `<= 1200px`, Yellow if `<= 90W` & `<= 1400px`, else Orange)* |
| 10 | **Link Saturated** | **Warning** (`is_critical: false`) | `Link(link.id)` | `link.utilization_pct >= 95.0 && link.saturated_drops > 0` (active traffic exceeding cable Mbps capacity and actively dropping packets). | **Title:** `<A> <-> <B> - Link Saturated`<br>**Detail:** `<standard> (<speed>) saturated at <pct>% (<drops> packet(s) dropped) - upgrade cable to <upgrade>` | `SwitchLinkCable { link, color: upgrade }` *(Yellow Cat6A if PoE link `<= 1400px` or `< 10G` & `<= 1400px`; else Orange 100G Fiber)* |

> **Important Note on `LinkHealth::AdminDown`:** Manually disconnecting a cable's carrier (`link.up = false`, "Cable Cut / Link Down") is an intentional user failover test and is **not** flagged as a fault in `collect_faults()`. However, `RuleTrigger::LinkDown` *does* trigger on carrier-down links, and packets attempting to use a down link emit explicit drop events.

---

### 1.2 Complete Reference of All 5 `QuickFix` Actions

Defined in `crates/sim-core/src/topology.rs` and executed by `Simulation::apply_quick_fix()` (`crates/sim-core/src/engine.rs`) via `PacketForgeApp::execute_quick_fix()` (`crates/sim-app/src/app.rs`).

| `QuickFix` Variant | Hover Tooltip (`label()`) | Exact Mutation Performed |
|---|---|---|
| `SetDefaultGateway { node, gateway }` | `Set Gateway <gateway>` | Sets `dev.default_gateway = Some(gateway)` and clears `dev.dhcp_leased_gateway = None` (persisting it as explicit static config). |
| `EnableDhcpOnRouter { router }` | `Enable DHCP on Router` | 1. Selects the router's first configured connected port IP (else first configured port IP; else auto-assigns `192.168.1.1/24` to its first connected port or port 0).<br>2. Enables `dev.dhcp_server` (if `None`, creates default `.100–.200` pool via `DhcpServerConfig::default_for_lan`; fills missing `gateway` and `dns_server` if router DNS is enabled).<br>3. Scans `l2_reachable_nodes(router)` for powered, unaddressed `is_end_device()` nodes with an `admin_up` connected `dhcp_client` port and immediately fires `renew_dhcp()` on each. |
| `SwitchLinkCable { link, color }` | `Switch Cable to <short_type>` *(LAN / Uplink / Mgmt / DAC / Fiber / WAN)* | Calls `set_link_color(link, color)`: updates `link.color`, sets `link.latency_ticks` to the new cable's default, clears `link.saturated_drops = 0`, recalculates `utilization_pct`, calls `recompute_power_grid(false)` (restoring PoE, STP, OSPF, WAN, VPN, LB health), and—if the link is now healthy—triggers `try_auto_dhcp_on_port()` on both endpoints. |
| `ResetBreaker { node, circuit }` | `Reset Breaker CB-<slot>` *(if `Some(slot)`)* or `Reset Breaker` *(if `None`)* | • `Some(slot)`: Clears `c.tripped = false` and sets `c.enabled = true` on branch circuit `CB-<slot>`, then runs `recompute_power_grid(false)`.<br>• `None`: Calls `reset_all_breakers(node)`, setting `power.tripped = false`, `power.power_switch = true`, and clearing `tripped = false` on all branch circuits (preserving each branch's `enabled` toggle), then runs `recompute_power_grid(false)`. *(Warning: if the overload was not reduced, the breaker will immediately trip again.)* |
| `EnableStpOnSwitches { nodes }` | `Enable STP` | Unions `nodes` with all switches in `active_storm_loops`, sets `stp_enabled = true` and flushes `mac_table` on every L2 switch in the set, then runs `recompute_stp()` (electing Root Bridge, blocking redundant loop ports, and reconverging OSPF/WAN/VPN/LB). |

#### Undo & Playback Wake Behavior of `QuickFix`
- **Guaranteed 1-Step Undo (`Ctrl+Z`):** `execute_quick_fix()` calls `commit_undo_snapshot()` *before* and *after* `sim.apply_quick_fix(fix)`. Any pending edit is flushed first, so pressing `Ctrl+Z` cleanly reverses *only* the QuickFix.
- **Inspector Buffer Sync & Toast:** Calls `inspector.invalidate_buffers()` so all Inspector inputs reflect the repaired state immediately, and shows an emerald success toast (or red error toast if the target no longer exists).
- **Automatic Playback Wake:** Checks `sim.in_flight.len()` before vs. after. If the fix injected frames (e.g., `EnableDhcpOnRouter` or `SwitchLinkCable` firing DHCP Discover frames), Packet Forge automatically sets `playing = true` and requests a repaint so the user immediately sees packets animate without manually pressing `Space`.

#### The 3 UI Surfaces Where Inline `Fix` Buttons Appear
1. **Right Inspector Fault Banner** (`crates/sim-app/src/inspector.rs`): Displayed at the top of both the **Device Inspector** (inside a `150px` scrollable area if >2 faults) and the **Patch Cable Inspector**. Shows a red `FAULT` or amber `WARN` card with a teal **`Fix`** button on the right.
2. **`Ctrl+K` Quick Jump (`Faults` Mode & `All` Mode)** (`crates/sim-app/src/quick_jump.rs`): Open directly to active faults by clicking the **Top Toolbar Power & Health Pill** (`<W>W • !<N>`), or press `Ctrl+K` and click `! Faults (N)`. Each fixable fault row displays an emerald **`Fix`** button on the right; clicking the row body jumps to and selects the faulted node/link, while clicking **`Fix`** runs the repair and closes the modal.
3. **Bottom Packet Inspector (Event Log) Rows** (`crates/sim-app/src/event_log.rs`): Any logged `SimEvent` with `quick_fix: Some(...)` renders an inline **`Fix`** button on the far right of the row (emerald on `Dropped`/`Blocked` events, amber otherwise; hover shows `fix.label()`).

---

### 1.3 Complete Reference of Packet Drop / Block / Timeout Reasons

Every `SimAction::Dropped`, `SimAction::Blocked`, and `SimAction::TimedOut` event emitted by `crates/sim-core/src/engine.rs` is summarized below (filterable via the **Drops** tab in the bottom Packet Inspector).

| Domain | `SimAction` | Exact Emitted `reason` Pattern | Inline `QuickFix`? | Root Cause & How to Fix |
|---|---|---|---|---|
| **Power / PoE** | `Dropped` | `Power overload tripped Main breaker / Breaker on <dev> (<load>W > <max>W)` | `ResetBreaker { circuit: None }` | Connected load exceeded supply capacity. Move loads to another circuit/PDU or raise `max_watts`, then click **Fix** (Reset Breaker). |
| **Power / PoE** | `Dropped` | `Branch breaker <label> tripped on <panel> (<load>W > <max>W)` | `ResetBreaker { circuit: Some(slot) }` | Single branch circuit exceeded its limit (`1800W` default). Rebalance or raise circuit wattage, then click **Fix**. |
| **Power / PoE** | `Dropped` | `<UPS> battery depleted (0%)` | None | Mains was off too long and UPS hit 0%. Restore upstream mains/generator; UPS recharges at `+0.18%/tick`. |
| **Power / PoE** | `Dropped` | `PoE budget exceeded on <PSE> (<draw>W needed, <used>W/<budget>W used)` | None | Total PoE PD wattage exceeds the PoE switch/injector budget (`180W` / `740W` / `60W`). Raise PoE budget, upgrade to 24P PoE++ Switch, or move PDs. |
| **Power / PoE** | `Dropped` | `<standard> cannot carry PoE power to <pd> (0W max...)` / `PoE limit exceeded for <pd>...` | None *(link fault has `SwitchLinkCable`)* | Optical/DAC/WAN cable carries 0W PoE, or Cat5e (15W) cannot feed a PoE+/PoE++ PD. Switch cable to `Cyan` Cat6 (60W) or `Yellow` Cat6A (90W). |
| **Power / PoE** | `Dropped` | `'<node>' has no power (plug in a power cord)` / `Device '<node>' has no power` | None | Source or receiving device is unpowered (power switch OFF, no AC cord, upstream tripped, or PoE PD on non-PoE switch). |
| **Physical Link** | `Dropped` | `Cable disconnected on <port>` / `Link on <port> is down` / `Cable disconnected (carrier down) on <port>` | None | Port has no cable or link `up == false` (carrier cut). Patch a cable or re-check `Patch Cable Connected (Carrier Up)` in Patch Cable Inspector. |
| **Physical Link** | `Dropped` | `Interface <port> is administratively down` / `Ingress port is administratively down` | None | Egress or ingress port has `admin_up == false`. Re-check `Up` on the port in Device Inspector -> `INTERFACES / PORTS`. |
| **Physical Link** | `Dropped` | `Media mismatch: <fc/ib port> is an optical Fibre Channel / InfiniBand port...` | `SwitchLinkCable { Orange }` | Wrong cable medium on `fc*` (needs Orange Fiber) or `ib*` (needs Orange Fiber or Violet DAC). Click **Fix**. |
| **Physical Link** | `Dropped` | `Signal lost: <standard> run (<m>) exceeded <max> max reach — switch to Cat6A or Fiber` | `SwitchLinkCable` | Straight + waypoint cable distance exceeded copper/DAC reach limit. Click **Fix**, move devices closer, or delete detour waypoints (right-click bend dot). |
| **Physical Link** | `Dropped` | `Link saturated (<offered>/<cap> Mbps on <standard>) - upgrade cable` | `SwitchLinkCable` | Combined traffic flows exceeded cable Mbps capacity (`100M`/`1G`/`10G`/`25G`/`100G`). Click **Fix** to upgrade cable or lower flow Mbps. |
| **Physical Link** | `Dropped` | `Link congested on <port>: <standard> (<speed>) saturated (<active>/<max> frames in flight)` | `SwitchLinkCable` *(if also saturated)* | Too many concurrent in-flight frames in one direction (`max_in_flight`: 2/4/8/16/32; `max(8)` for traffic). Upgrade to faster cable. |
| **Layer 2 / VLAN / STP** | `Dropped` | `Switch loop / broadcast storm detected between <A> and <B>` | `EnableStpOnSwitches` | Redundant switch loop without STP (`MAX_STORM_FRAMES_PER_PACKET = 6` safety clamp prevented crash). Click **Fix** to enable STP. |
| **Layer 2 / VLAN / STP** | `Dropped` | `802.1Q VLAN mismatch: tagged VLAN <tag> rejected on Access port (VLAN <v>)` | None | Trunk/router sent a tagged frame into an Access switch port on a different VLAN. Set switch uplink to `Trunk (All)` or match VLAN IDs. |
| **Layer 2 / VLAN / STP** | `Dropped` | `VLAN <vid> not allowed on Trunk port <port>` / `Egress port <port> does not allow VLAN <vid>` | None | Trunk port's allowed VLAN list excludes `<vid>`. Add `<vid>` to the trunk or switch to `Trunk (All)`. |
| **Layer 2 / VLAN / STP** | `Dropped` | `Dropped 802.1Q VLAN <vid> frame: no VLAN <vid> sub-interface on <port>` | None | Router/Firewall received tagged VLAN `<vid>` frame with no matching `<port>.<vid>` sub-interface. Click `+ Add VLAN Gateway` in Router Inspector. |
| **Layer 2 / VLAN / STP** | `Dropped` | `No other connected ports in VLAN <vid> to flood` | None | Switch received a broadcast/unknown unicast, but no other `admin_up`, non-STP-blocked port allows `<vid>`. Check port VLAN assignments and cables. |
| **Layer 2 / VLAN / STP** | `Dropped` | `Destination MAC is on ingress port (filtered)` | None | Switch CAM table learned destination MAC on the same port the frame arrived on (normal L2 split-horizon filtering). |
| **Layer 2 / VLAN / STP** | `Dropped` | `Switch '<name>' is Layer 2 only (no IPv4/DNS stack)` | None | Attempted to originate a ping/DNS query from a pure L2 switch (`Switch`, `CoreSwitch`, `PoeSwitch`, etc.). Ping from an L3 host/router instead. |
| **Layer 3 / ARP / TTL** | `Dropped` | `'<node>' has no IPv4 address configured` / `Target '<name>' has no IPv4 address configured` | `EnableDhcpOnRouter` *(if LAN router found)* | Source or Ping target has no IP on any port. Click **Fix** (or assign static IP / run DHCP playbook). |
| **Layer 3 / ARP / TTL** | `Dropped` | `Selected egress interface has no IPv4 address` | None | Matched route points out an interface with no IPv4 address configured. Configure an IP/mask on that egress port. |
| **Layer 3 / ARP / TTL** | `Dropped` | `No route to <dst>: '<dev>' has no Default Gateway (router available at <gw>)` / `Default Gateway on '<dev>' is unreachable (router on subnet is <gw>)` | `SetDefaultGateway` | Endpoint needs a default gateway to leave its local subnet, or its gateway IP is wrong. Click **Fix**. |
| **Layer 3 / ARP / TTL** | `Dropped` | `No route to host <dst>` | None | Router/Firewall/Host has no connected subnet, static route, OSPF route, VPN route, or default route (`0.0.0.0/0`) for `<dst>`. Run **Enable OSPF Everywhere** playbook, add static route, or configure default gateway/WAN. |
| **Layer 3 / ARP / TTL** | `Dropped` | `Packet not addressed to this host (forwarding disabled)` | None | Non-router end device received an IPv4 packet whose `dst_ip` is not one of its own IPs (end hosts do not route). Check next-hop/gateway IPs. |
| **Layer 3 / ARP / TTL** | `Dropped` | `TTL expired (0)` | None | Packet hopped through too many routers (routing loop) or reached a `traceroute` hop probe (`TTL=1..12`, which emits ICMP Time Exceeded back to sender). |
| **Layer 3 / ARP / TTL** | `TimedOut` | `ARP timeout waiting for <next_hop_ip>` | None | No ARP Reply received within `ARP_TIMEOUT_TICKS = 110` ticks. Target/gateway is unpowered, wrong IP/subnet, on a different VLAN, or blocked by a broken/STP-blocked path. |
| **DHCP / DNS** | `Dropped` | `DHCP pool exhausted — no free IPv4 addresses available` | None | Every IP in `[pool_start..=pool_end]` is leased or statically occupied. Widen the DHCP pool range on the router/server. |
| **DHCP / DNS** | `Dropped` | `DHCP Request rejected: <ip> is unavailable` | None | Requested IP is out of pool, leased to another MAC, or conflicts with a static IP/VIP. Click **`Renew Lease`** on the client port. |
| **DHCP / DNS** | `Dropped` | `No DNS server configured on '<node>' — set a DNS Server IP or enable DNS on your router` | `SetDefaultGateway` *(if gateway found with DNS)* | Host ran hostname ping/`nslookup` without `dns_server_ip` (and its gateway doesn't run DNS). Set `DNS Server:` in `IDENTITY` or run **Configure LAN DHCP & DNS** playbook. |
| **DHCP / DNS** | `Dropped` | `DNS Server is disabled on '<dev>'` / `DNS query for '<name>' dropped: DNS Server is disabled on '<dev>'` | None | Target DNS server device has `dns_server.enabled == false`. Enable DNS Server in its Inspector. |
| **DHCP / DNS** | `Dropped` | `DNS lookup failed: host '<name>' not found` | None | DNS server returned NXDOMAIN (no matching device name/hostname with `auto_register_lan` and no manual A-record). Verify hostname or add A-record. |
| **DHCP / DNS** | `TimedOut` | `DNS lookup timed out waiting for <dns_ip> to resolve '<hostname>'` | None | No DNS Response within `DNS_TIMEOUT_TICKS = 160` ticks. Check route, firewall rules, and power on `<dns_ip>`. |
| **Firewall / WAF** | `Blocked` | `WAF scrubbed DDoS flood` | None | `DdosWaf` with `ddos_mitigation == true` intentionally dropped `TrafficKind::DdosFlood` traffic (expected security behavior). |
| **Firewall / WAF** | `Blocked` | `Blocked by firewall (<rule_desc or Default policy (DENY)>)` | None | Firewall or WAF ACL rule matched `Deny` (or fell through to `Default policy (DENY)`). Add an `Allow` rule above it or change default policy. |
| **Load Balancer / NAT** | `Dropped` | `Load Balancer: no backend servers configured` | None | `LoadBalancer` received VIP traffic with empty `backends` list. Add backend server IPs in LB Inspector. |
| **Load Balancer / NAT** | `Dropped` | `Load Balancer: no healthy backend servers available` | None | All configured LB backends are unpowered, have no link/IP, or are unreachable (e.g., behind STP-blocked/VLAN-mismatched switch). Restore at least one backend. |
| **Load Balancer / NAT** | `Dropped` | `Load Balancer: no route to backend <ip>` | None | LB could not resolve an L3 route to the selected backend IP. Verify LB port IP/subnet or add route. |
| **Load Balancer / NAT** | `Dropped` | `Port forward target <internal_ip> unreachable` | None | Router matched an inbound Port Forward rule, but has no L3 route to `<internal_ip>`. Verify internal server subnet and routing. |
| **WAN / VPN** | `Dropped` | `WAN modem has no active upstream/downstream link` | None | `CableModem` / `CmtsDslam` / `CellularModem` / `SatelliteTerminal` has no other `admin_up` connected port to bridge traffic out of. |
| **WAN / VPN** | `Dropped` | `(BGP AS<asn>) WAN failover: <old> -> DOWN (wan)` | None | Both Primary and Backup WAN ports lost reachability to Cloud/upstream peer. Restore an upstream link/modem/power. |
| **WAN / VPN** | `Dropped` | `Site-to-Site VPN <tid> DOWN (<A> <-> <B>)` / `VPN tunnel peer <peer> is unreachable` / `No active VPN tunnel endpoint for <dst>` | None | Underlay path between VPN gateways broke (or tunnel disabled/missing subnet CIDR). Restore underlay link/Cloud connectivity and verify both peers' `subnets_a`/`subnets_b`. |

---

## 2. Live NOC Dashboard & Syslog Telemetry

Open the bottom drawer with **`L`** (or the `v` / `>` button on the bottom bar) and click the **`NOC & Syslog`** tab (`crates/sim-app/src/noc_panel.rs`, `crates/sim-app/src/event_log.rs`).

The drawer header shows live badges at all times, even while collapsed or viewing another tab:
- **Packet Inspector:** `<N> events` + red `<M> drops` pill (when drops/blocks/timeouts `> 0`)
- **NOC & Syslog:** red `<N> faults` pill (if any critical fault) or amber `<N> faults` pill (warnings only)
- **Automation:** cyan `<N>` rule-count pill (when at least 1 rule exists)
- **Right status (when NOC tab active):** `Tick TTTTT • <N> syslog` + `Auto-scroll` checkbox

### 2.1 Exact `NocSummary` KPI Formulas

Computed live every frame by `Simulation::noc_summary()` (`crates/sim-core/src/engine.rs:11451-11540`):

| KPI Card | Engine Field(s) | Exact Formula & Edge Cases | Color Coding |
|---|---|---|---|
| **`FLEET UP %`** | `total_devices`, `devices_up`, `devices_down`, `fleet_up_pct` | Counts all devices in `sim.devices` **excluding passive hardware** (`PatchPanel`, `BlankingPanel`, `CableManager`, i.e., `d.kind.is_passive() == true`). `Cloud` is non-passive and always returns `is_powered() == true`.<br>• Engine: `if total_devices == 0 { 100.0 } else { (devices_up / total_devices) * 100.0 }`<br>• **UI Guard (`noc_panel.rs`):** When `total_devices == 0` (empty canvas), displays **`--`** with subtitle `0 devices` instead of `100%`. Otherwise displays `<pct:.0>%` and `<up>/<total> up`. | • `0` devices: **Muted gray** (`--`)<br>• `devices_down == 0`: **Emerald**<br>• `fleet_up_pct < 50%`: **Red**<br>• Otherwise (`50%–99%`): **Amber** |
| **`TOTAL WATTS`** | `total_active_watts` | Computed by `sim.total_active_watts()`: saturating sum of `d.power_draw_watts()` across every device where `d.is_powered()` AND (`!d.kind.can_supply_power()` OR `d.kind` is `Ups` [`15W`], `Pdu` [`5W`], or `Ats` [`10W`]). **Zero double-counting:** upstream pass-through load on `PowerSource`, `CircuitBreaker`, and `DieselGenerator` is never added twice. Subtitle: `<devices_up> powered`. | • `> 0 W`: **Amber**<br>• `0 W`: **Cyan** |
| **`THROUGHPUT`** | `active_flows_count`, `active_flows_mbps` | • `active_flows_count` = count of `sim.flows` with `enabled == true`.<br>• `configured_flows_mbps` = sum of finite `rate_mbps.max(0.0)` over all `enabled` flows.<br>• `active_flows_mbps` = if `configured_flows_mbps > 0.0` -> `configured_flows_mbps`; else if `sim.ambient_traffic_enabled` -> `max(link.current_mbps)` across all `link.up` cables; else `0.0`.<br>• Displays `<mbps:.0> Mbps` with subtitle `<count> flow(s)`. | **Cyan** |
| **`ACTIVE ALERTS`** | `active_fault_count`, `critical_fault_count` | Calls `sim.collect_faults()`. `active_fault_count = faults.len()`; `critical_fault_count = faults.iter().filter(|f| f.is_critical).count()`. Displays `<active>` with subtitle `<crit> crit`. | • `0` faults: **Emerald**<br>• `critical_fault_count > 0`: **Red**<br>• Warnings only: **Amber** |

### 2.2 Top Utilized Links Panel (Left ~36% of NOC Body)

- **Filter:** Includes only cables where `link.up == true`.
- **Sorting:** Deterministic descending order by:
  1. `utilization_pct` (`f32::total_cmp`)
  2. `current_mbps` (`f32::total_cmp`)
  3. `link_id` (descending)
- **Cap:** Truncated to the **top 8 links** (`top_links.truncate(8)`).
- **Per-Link Telemetry & Decay (`update_link_utilization()`):** Each traffic stream holds its Mbps contribution on `(link_id, from_node)` for `hold_ticks` (`max(interval_ticks * 2, 36)` for persistent flows, `52` ticks for ambient traffic, `36` ticks for one-shot bursts). `current_mbps = max(dir_a, dir_b).min(cap)`. When idle, `current_mbps` exponentially decays by **`* 0.7` per tick** (snapping `< 0.5` to `0.0`). If `!link_health(lid).is_ok()`, utilization resets immediately to `0.0`.
- **Bar Colors:** **Red** if `utilization_pct >= 85.0` or `saturated_drops > 0`; **Amber** if `>= 55.0`; **Cyan** otherwise. Shows `• <N> drops` in red whenever `saturated_drops > 0`.
- **Action:** Clicking **`Jump`** selects the cable and smoothly pans the camera to the midpoint between its two endpoints (`zoom.max(0.9)`).

### 2.3 Structured Syslog Stream (Right ~64% of NOC Body)

- **Rolling Buffer Cap:** `MAX_SYSLOG_ENTRIES = 500` (`VecDeque<SyslogEntry>`). When entry #501 is pushed via `push_syslog()`, the oldest entry is evicted (`pop_front()`). *(Compare: Packet Inspector `events` has `MAX_EVENTS = 2000`.)*
- **Row Layout:** `[T:00042] [INFO|WARN|CRIT] CATEGORY  SourceName  Message  [Jump]`
- **Severities (`SyslogSeverity`):**
  - `Info` -> badge `INFO` (**Cyan**)
  - `Warn` -> badge `WARN` (**Amber**)
  - `Critical` -> badge `CRIT` (**Red**)
- **Filtering & Controls:**
  - Severity chips: `All`, `INFO`, `WARN`, `CRIT`.
  - Free-text search box (`Search syslog...`): case-insensitive substring match across `category`, `source_name`, `message`, and severity label (`INFO`/`WARN`/`CRIT`).
  - `Auto-scroll` checkbox (header bar) pins the scroll area to the newest entry.
  - `Clear` button empties `sim.syslog` immediately (runtime-only; does not affect Undo/Redo or dirty status).

#### All 7 Syslog Categories, Severities & Transition / Debounce Rules

> **Baseline Suppression Rule:** During `import_json()`, `restore_snapshot()` (Undo/Redo), and `reset_runtime_state()`, `recompute_power_grid_internal(false, false)` runs with `trigger_dhcp = false` / `emit_events = false`, suppressing initial boot-up spam so syslog only records *live operational transitions*.

| Category | Severities | Exact Triggered Events | Transition / Debounce Guard | Jump Target (`SyslogTarget`) |
|---|---|---|---|---|
| **`POWER`** | `INFO`, `WARN`, `CRIT` | • **ATS failover:** feed switch (`WARN`), lost all feeds (`CRIT`), power restored (`INFO`)<br>• **Breaker trips:** branch circuit overload (`CRIT`), main/supply overload (`CRIT`)<br>• **UPS battery:** switched to battery (`WARN`), returned to mains (`INFO`), low battery `<= 25%` (`WARN`), battery depleted `0%` (`CRIT`) | • **ATS:** only on `old_feed != new_feed` (`ats_active_feed`)<br>• **UPS on-battery:** edge-triggered (`was_on_bat != on_bat`)<br>• **UPS low `<= 25%`:** hysteresis via `ups_low_warned` — fires once at `<= 25%` and only re-arms after charging `> 30%` or returning to mains<br>• **Breakers / 0% UPS:** fires once on trip/depletion transition | `Node(device_id)` |
| **`LINK`** | `INFO`, `WARN`, `CRIT` | • **Physical cable fault:** `MediaMismatch` or `ExceedsMaxReach` (`CRIT`)<br>• **WAN failover (`WAN-FO` / `BGP-WAN`):** switched to `PRIMARY` (`INFO`), `BACKUP` (`WARN`), or `DOWN` (`CRIT`)<br>• **Bandwidth saturation:** `Link saturated (<offered>/<cap> Mbps on <std>) - dropping packets` (`WARN`) | • **Physical fault:** state-code edge trigger (`link_fault_state`: `0=OK/AdminDown`, `1=MediaMismatch`, `2=MaxReach`)<br>• **WAN failover:** only on `new_path != old_path`<br>• **Saturation:** debounced via `should_emit_debounced_syslog("LINK_SAT", link_id, 40)` (**40-tick window per link**) | `Link(link_id)` for physical/saturation; `Node(router_id)` for WAN failover |
| **`STP`** | `INFO`, `WARN`, `CRIT` | • `STP blocked port <p> (loop prevention)` (`WARN`)<br>• `STP unblocked port <p> (now ROOT/DESG/FWD)` (`INFO`)<br>• New unblocked switch loop / broadcast storm (`CRIT`) | • **Ports:** only when `was_blocking != now_blocking`<br>• **Storm loops:** only when a new `(switch_nodes, loop_links)` tuple appears vs `prev_storms` | `Node(switch_id)` |
| **`OSPF`** | `INFO` | • `OSPF area <area> converged (<N> dynamic route(s))` (`INFO`) | Only emitted when a router's `ospf_routes` vector actually changes (`old_routes != new_routes`) | `Node(router_id)` |
| **`WAF`** | `WARN` | • `WAF scrubbed DDoS flood (<src> -> <dst>)` (`WARN`) | Debounced via `should_emit_debounced_syslog("WAF_DDOS", node_id, 30)` (**30-tick window per WAF node**) | `Node(waf_id)` |
| **`DHCP`** | `INFO` | • `DHCP-ACK bound <ip>/<prefix> on <port> (gw <gw>, dns <dns>)` (`INFO`) | Emitted once when a client processes a valid DHCP ACK and binds its lease | `Node(client_id)` |
| **`AUTO`** | `INFO`, `WARN`, `CRIT` | • Automation actions `SetPowerSwitch`, `ResetAllBreakers`, `ToggleWafShield`, `SwitchWanToBackup` (`WARN`)<br>• Automation `LogNocAlert` (`CRIT`)<br>• Provisioning Playbook execution (`source_name = "PLAYBOOK"`, `INFO`) | • Automation rules gated by per-rule `cooldown_ticks` (default `60`) AND no-spam already-in-state guards | `Node(target)` or `Link(trigger_link)` |

*(Internal `syslog_debounce` entries are automatically pruned after `120` ticks in `step()` to keep memory bounded.)*

#### `Jump` Button Behavior & Deleted Target Protection
- Clicking **`Jump`** on a `SyslogTarget::Node(nid)` row selects the device, pans/zooms to it (`zoom.max(0.95)`), refreshes the Inspector, and displays a cyan toast `Jumped to <name>`.
- Clicking **`Jump`** on a `SyslogTarget::Link(lid)` row selects the cable and centers on the midpoint between its endpoints (`zoom.max(0.9)`).
- **Deleted Target Safety:** Every frame, the UI checks `sim.devices.contains_key(&nid)` / `sim.links.contains_key(&lid)`. If the referenced entity was deleted since the log line was emitted, **`Jump`** renders **disabled** in muted gray with hover tooltip `"Target device or link was deleted"`.

---

## 3. Visual If-Then Automation Rules Engine

Open the bottom drawer (**`L`**) -> **`Automation`** tab -> left column (**`IF-THEN AUTOMATION RULES`**, ~58% width). Rules are persisted inside `.json` topology files and saved in Undo/Redo snapshots.

### 3.1 Complete Reference of All 6 `RuleTrigger` Variants

Defined in `crates/sim-core/src/topology.rs` and evaluated by `Simulation::rule_trigger_matches()` (`crates/sim-core/src/engine.rs:11625-11664`):

| `RuleTrigger` Variant | UI Label | Target Type & Priority Order in Dropdown | Exact Firing Condition | Deleted Target & Edge-Case Behavior |
|---|---|---|---|---|
| `NodeLostPower(NodeId)` | `Node Lost Power` | Non-passive device (`PowerSource` > `Ups`/`Pdu`/`Ats`/`DieselGenerator` > other) | `sim.devices.get(&nid)` exists AND `!dev.is_powered()`. | Deleted node returns **`false`** (never false-fires). Passive hardware & `Cloud` are always powered. |
| `BreakerTripped(NodeId)` | `Breaker Tripped` | Non-passive device (`CircuitBreaker` > `Pdu`/`Ups` > other) | `sim.devices.get(&nid)` exists AND (`dev.power.tripped \|\| dev.power.circuits.iter().any(\|c\| c.tripped)`). | Works for both main breakers (`Pdu`, `Ups`, `PowerSource`, `Ats`, `DieselGenerator`, `CircuitBreaker` main) and individual `CB-1..CB-6` branch circuits. Deleted node returns **`false`**. |
| `LinkDown(LinkId)` | `Link Down` | Any patch cable (`<A> <-> <B>`) | Link exists AND (`!link.up \|\| !link_health(lid).is_ok() \|\| !a_up \|\| !b_up`), where `a_up`/`b_up` require the endpoint to be `is_powered()` AND its port to be `admin_up`. | Fires on carrier cut, media mismatch, max-reach loss, admin-down port, OR unpowered endpoint. **Deleted link returns `false`** (never false-fires!). |
| `LinkCongested { link, pct }` | `Link Congested` | Patch cable + threshold `>= pct%` (UI default `80%`, range `0–100%`) | Link exists AND `link.up && link.utilization_pct >= pct`. | Non-finite `pct` sanitized to `90.0` on add/import and clamped to `0.0..=100.0`. Down/deleted link returns **`false`**. |
| `DdosDetected(NodeId)` | `DDoS Detected` | Non-passive device (`DdosWaf` > `Firewall`/`Router`/`LoadBalancer` > other) | Device exists AND `ddos_seen_ticks` recorded a `TrafficKind::DdosFlood` packet arriving at `nid` within the last `DDOS_DETECT_WINDOW_TICKS = 20` ticks (`now - t <= 20`). | Sighting is recorded **before** WAF scrubbing or local delivery (`engine.rs:8560-8562`), so `DdosDetected(WAF-1)` triggers even when `ddos_mitigation` is currently `OFF`, enabling auto-shield activation! |
| `UpsBatteryBelow { ups, pct }` | `UPS Battery Below` | Non-passive device (`Ups` first) + threshold `<= pct%` (UI default `25%`, range `0–100%`) | Device exists AND `dev.kind == NodeKind::Ups && dev.power.battery_pct <= pct`. | Non-UPS targets safely return **`false`**. Non-finite `pct` sanitized to `20.0` on add/import and clamped to `0.0..=100.0`. |

### 3.2 Complete Reference of All 5 `RuleAction` Variants

Defined in `crates/sim-core/src/topology.rs` and executed in `Simulation::evaluate_automation_rules()` (`crates/sim-core/src/engine.rs:11736-11859`):

| `RuleAction` Variant | UI Label | Exact Side Effects | No-Spam Already-In-State Guard | Syslog Emitted |
|---|---|---|---|---|
| `SetPowerSwitch { node, on }` | `Set Power Switch` + `ON`/`OFF` button | Sets `dev.power.power_switch = on` and immediately calls `recompute_power_grid(false)`. | Only mutates & logs if `prev_on != on`. | `WARN` `AUTO`: `Rule <rid> (<name>): set <dev> power switch ON/OFF` |
| `ResetAllBreakers(NodeId)` | `Reset All Breakers` | Calls `reset_all_breakers(node)` (clears main `tripped`, forces `power_switch = true`, clears `tripped` on all `CB-1..CB-6`, calls `recompute_power_grid(false)`). | Only executes & logs if `tripped \|\| !power_switch \|\| any_circuit_tripped`. | `WARN` `AUTO`: `Rule <rid> (<name>): reset all breakers on <dev>` |
| `ToggleWafShield { node, on }` | `Toggle WAF Shield` + `ON`/`OFF` button | Sets `dev.ddos_mitigation = on`. | Only mutates & logs if `prev_on != on`. | `WARN` `AUTO`: `Rule <rid> (<name>): set WAF shield on <dev> ON/OFF` |
| `SwitchWanToBackup(NodeId)` | `Switch WAN to Backup` | Inserts `ForcedWanBackupState` into `sim.forced_wan_backup` for `node`, forcing `WanActivePath::Backup` whenever the backup uplink reaches upstream (falls back to `Primary` if backup dies and primary is up; else `Down`). Recomputes WAN failover & VPN tunnels. | Only recomputes & logs if `!already_forced \|\| prev_path != WanActivePath::Backup`. | `WARN` `AUTO`: `Rule <rid> (<name>): switched <dev> WAN failover to BACKUP` |
| `LogNocAlert(String)` | `Log NOC Alert` + message box | Logs a critical NOC alert attributed to the trigger's device/link (inherits `SyslogTarget` so **`Jump`** goes straight to the trigger entity!). | Always logs once per `cooldown_ticks` while trigger remains true. | `CRIT` `AUTO`: `Rule <rid> (<name>): <msg>` |

#### `SwitchWanToBackup` Recovery Paths (How to Return to Primary WAN)
Once an automation rule forces a router onto `BACKUP` WAN via `forced_wan_backup`, Packet Forge provides **5 clean recovery paths** (`engine.rs:2738-2814, 11591-11623`):
1. **Disable or delete the rule:** Unchecking the rule's enable checkbox (`set_automation_rule_enabled(id, false)`) or clicking `x` (`remove_automation_rule(id)`) automatically calls `clear_forced_wan_backup(node)` (unless another enabled `SwitchWanToBackup` rule targets the same router) and immediately fails back to Primary.
2. **Bounce / restore the Primary WAN link:** `ForcedWanBackupState` tracks `primary_seen_down`. If Primary goes down (or was already down when the rule fired) and then recovers (`primary_up == true`), the forced override auto-clears and returns traffic to `PRIMARY`.
3. **Reconfigure WAN Failover ports:** Changing `primary_port`, `backup_port`, or clearing `backup_port`/`wan_failover` in the Inspector automatically clears the forced override.
4. **Reset Simulation (`R`) or Undo/Redo:** `reset_runtime_state()` and `restore_snapshot()` clear `forced_wan_backup`.
5. **Delete the router:** `remove_device()` removes its entry.

### 3.3 Deterministic Evaluation Timing, Cooldowns, Counters & Deletion Cleanup

- **Exact Execution Timing:** `evaluate_automation_rules()` runs at **Stage 4** (the very end) of every `Simulation::step()` tick — *after* power/UPS/breaker recomputation (Stage 0), traffic/OSPF generation (Stage 0.5), frame delivery & DDoS tracking (Stage 1), link utilization updates (Stage 1.5), ARP/DNS timeouts (Stage 2), and state pruning (Stage 3).
- **Deterministic Order:** Rules are stored in a `BTreeMap<RuleId, AutomationRule>` and evaluated strictly in ascending `RuleId` order (`R1`, `R2`, `R3`, ...).
- **Default Name & Cooldown:** Leaving `Rule name (optional)` empty auto-assigns `"Rule R<n>"`. Default `cooldown_ticks` is **`60`** ticks (UI range `1..=10,000`; at `1.0x` speed = `24 ticks/sec`, `60t = 2.5s`). A rule is eligible when `last_fired_tick.is_none() || now.saturating_sub(last_fired_tick) >= cooldown_ticks`.
- **Runtime Counters (`fire_count`, `last_fired_tick`):**
  - Displayed on each rule card as `fired <N>x` and `cd <cooldown>t`.
  - Both fields are `#[serde(skip)]` and ignored by `AutomationRule::PartialEq`, so firing rules **never pollutes Undo/Redo history or marks a saved file dirty**.
  - When cooldown is ready, trigger matches, and action target exists, `last_fired_tick` and `fire_count` update before running the action (so already-in-state no-spam actions still wait a full cooldown before re-evaluating).
- **Automatic Deletion & Import Cleanup:**
  - `disconnect_link(lid)` automatically removes all rules whose trigger targets `lid` (`LinkDown` / `LinkCongested`).
  - `remove_device(nid)` automatically removes all rules referencing `nid` in either trigger or action.
  - `import_json()` strips any rule referencing a non-existent `NodeId`/`LinkId`.
  - If an orphaned rule target ever exists at runtime, the UI renders `[Deleted Device]` / `[Deleted Link]` with an amber border and an amber **`MISSING`** badge (never exposing raw `Node#` IDs), and the engine cleanly skips execution.

### 3.4 Six Concrete Ready-to-Teach Automation Recipes

| # | Recipe Name | Hardware Prerequisite | `WHEN` (Trigger) | `THEN` (Action) | Cooldown | How to Demonstrate Live |
|---|---|---|---|---|---|---|
| 1 | **Mains Outage -> Auto-Start Generator** | `MAINS-1` + `GEN-1` (`power_switch` OFF) both feeding an `ATS-1` -> rack | `Node Lost Power` -> `MAINS-1` | `Set Power Switch` -> `GEN-1` **`ON`** | `60t` | Start sim (`Space`). Flip `MAINS-1` switch OFF in Inspector. Within 1 tick, `GEN-1` powers ON, `ATS-1` transfers cleanly, and `AUTO` + `POWER` syslog entries appear. |
| 2 | **Branch Breaker Trip -> Auto-Reset (or Alert)** | 6-Pole `BRK-1` feeding rack PDU/loads | `Breaker Tripped` -> `BRK-1` | `Reset All Breakers` -> `BRK-1` *(or `Log NOC Alert`: `"BRK-1 overload tripped!"`)* | `120t` | Lower `CB-1` limit below connected wattage (or add heavy GPU/CRAC load). `BRK-1` trips -> rule logs `AUTO` warning and resets (use `Log NOC Alert` when teaching why permanent overloads shouldn't auto-reclose!). |
| 3 | **DDoS Attack -> Auto-Enable WAF Shield** | `WAF-1` (`ddos_mitigation` initially **OFF**) in front of `WEB-SRV` | `DDoS Detected` -> `WAF-1` | `Toggle WAF Shield` -> `WAF-1` **`ON`** | `60t` | Open **Traffic** popover -> spawn `DDoS Flood` toward `WEB-SRV`. First crimson packet arrives at `WAF-1` -> rule flips WAF Shield ON at end of tick -> subsequent DDoS packets get scrubbed (`WAF` syslog + `Blocked`). |
| 4 | **Primary WAN Congested / Cut -> Failover to Backup** | Edge `RTR-1` with **WAN Failover** configured (`Primary` + `Backup` ports) | `Link Congested` -> `<Primary WAN Link> >= 80%` *(or `Link Down`)* | `Switch WAN to Backup` -> `RTR-1` | `60t` | Saturate primary WAN link with a `Bulk Backup` flow above 80% (or cut carrier). `RTR-1` immediately switches to `BACKUP` WAN; VPN tunnels reconverge. Uncheck the rule or bounce primary link to return to `PRIMARY`. |
| 5 | **UPS Battery Critical -> NOC Escalation** | `UPS-1` backing up `CORE-RACK-01` | `UPS Battery Below` -> `UPS-1 <= 25%` | `Log NOC Alert` -> `"UPS-1 battery <= 25% — start backup power!"` | `120t` | Flip `MAINS-1` OFF and speed up sim to `4.0x`. Watch `UPS-1` drain; at `25%`, both `POWER` (`WARN`) and `AUTO` (`CRIT`) alerts fire with clickable **`Jump`** to `UPS-1`. |
| 6 | **Core Uplink Down -> Critical NOC Alert** | Any critical trunk/uplink cable (e.g., `SW-1 <-> RTR-1`) | `Link Down` -> `SW-1 <-> RTR-1` | `Log NOC Alert` -> `"Core uplink SW-1 <-> RTR-1 is DOWN!"` | `60t` | Select `SW-1 <-> RTR-1` cable -> uncheck **`Patch Cable Connected (Carrier Up)`** (or uncheck **`Up`** on a port). `CRIT` alert appears in NOC Syslog; click **`Jump`** to focus the broken link immediately. |

---

## 4. 1-Click Provisioning Playbooks (`PlaybookKind`)

Located in the bottom drawer (**`L`**) -> **`Automation`** tab -> right column (**`PROVISIONING PLAYBOOKS`**, ~42% width). Every playbook is executed atomically via `PacketForgeApp::execute_playbook()` (`crates/sim-app/src/app.rs:1030-1054`) and `Simulation::execute_playbook()` (`crates/sim-core/src/engine.rs:11863-12530`):

- **Guaranteed 1-Step Undo (`Ctrl+Z`):** Flushes pending edits before running, commits a single post-playbook snapshot after success, and invalidates Inspector buffers.
- **Auto-Play Wake:** If the playbook emits frames (such as DHCP Discover bursts), `self.playing` automatically turns **`true`** so packets animate immediately.
- **Syslog Audit Trail:** Every successful run emits an `INFO` `AUTO` syslog entry with `source_name = "PLAYBOOK"` and a jumpable primary device target.
- **Precondition Failure Safety:** If preconditions aren't met, the playbook returns `Err(reason)` with **zero mutations** and displays an amber toast.

### 4.1 `ConfigureLanDhcpDns` — *"Configure LAN DHCP & DNS"*
> *Enable DHCP pools on routers, Auto-DNS, and trigger client leases*

- **Preconditions:** At least 1 `Router`, `Firewall`, or `ModularCoreSwitch`; if none exist, falls back to any device with `supports_dhcp_server()` (`Server` with `Dns`/`Generic`/`App` role, or `WlanController`).
- **Step-by-Step Topology Mutations:**
  1. Collects all currently assigned IPs across all ports and sub-interfaces to avoid collisions.
  2. **Router LAN IPs:** For each target router, locates its LAN port IP (`eth0`/`lan0` non-WAN -> connected non-WAN -> any non-WAN -> any port with IP). If the router has no IP at all, assigns `192.168.<N>.1/24` (`N = 1, 2, ...`, collision-free) onto `eth0`/`lan0` (or first connected non-WAN port, else port 0).
  3. **Dedicated DNS Servers (`ServerRole::Dns`):** If any exist without an IP, assigns `.53` on their reachable LAN router's subnet (or next free `.2..=.254`), sets `default_gateway`, and enables `dns_server` (`enabled = true`, `auto_register_lan = true`).
  4. **Router DHCP & Fallback Auto-DNS:** If no dedicated `ServerRole::Dns` exists, enables `dns_server` (`auto_register_lan = true`) directly on each router. Enables `dhcp_server` (creating `.100–.200` pool or repairing out-of-subnet pool, pointing `gateway = gw_ip` and `dns_server = dns_ip`) and fills missing `dns_server` on VLAN sub-interface DHCP pools.
  5. **Endpoints (`is_end_device()`):** Sets `dns_server_ip` to the reachable LAN DNS. If an endpoint has no IP, sets `dhcp_client = true` on its first connected DHCP-eligible port (excluding `fc*`/`sas*`/`tty*`/`kvm*`/`pps*`/`fxo*`/`aux*`/`rf*`) and triggers `renew_dhcp()` if powered & cabled. If an endpoint already has a static IP but no `default_gateway`, fills its reachable LAN router IP.
  6. Recomputes OSPF & VPN tunnels if any router IP was newly assigned, then dispatches all queued `renew_dhcp()` bursts.
- **Idempotency:** Safe to click repeatedly — keeps existing router IPs, valid DHCP pools, and static endpoint IPs; only repairs missing DNS/gateway settings and renews still-unaddressed DHCP clients.
- **Verify Success:** Watch cyan DHCP DORA orbs finish on unconfigured PCs/printers/cameras, then open a PC Terminal and run `nslookup web-srv` or `ping web-srv`.

### 4.2 `EnableOspfEverywhere` — *"Enable OSPF Everywhere"*
> *Enable OSPF Area 0 on all routers/firewalls/L3 cores and converge routes*

- **Preconditions:** At least 1 OSPF-capable device (`Router`, `Firewall`, or `ModularCoreSwitch`).
- **Step-by-Step Topology Mutations:**
  1. Sets `dev.ospf = OspfConfig { enabled: true, area: 0 }` on every OSPF-capable device.
  2. Runs `recompute_ospf()` (deterministic Dijkstra weighted by `link.latency_ticks.max(1)`) and `recompute_vpn_tunnels()`.
  3. Reports device count and total converged dynamic routes.
- **Idempotency:** 100% idempotent (re-running produces identical routing tables and zero duplicate convergence spam).
- **Verify Success:** Select any Router -> Inspector **Tables** tab -> inspect `[OSPF]` entries; ping a host on a remote subnet across 2+ routers.

### 4.3 `IsolateCamerasVlan20` — *"Isolate Cameras (VLAN 20)"*
> *Put cameras/NVR in Access VLAN 20, trunk uplinks, add 192.168.20.1/24 GW*

- **Preconditions:** At least 1 `IpCamera`, `PtzCamera`, or `Nvr` connected directly to an L2 switch port (`is_layer2_switch()`).
- **Step-by-Step Topology Mutations:**
  1. Sets every L2 switch port facing an `IpCamera`, `PtzCamera`, or `Nvr` to `PortVlanMode::Access(20)` and removes that port from the switch's `mac_table`.
  2. BFS-expands over `up` switch-to-switch cables from those seed switches to find all `affected_switches` and partitions them into connected L2 switch components (`sw_comp`).
  3. Sets every switch-to-switch link among `affected_switches` and every switch-to-L3-router uplink (`supports_vlan_subinterfaces()`) to `PortVlanMode::trunk_all()` (`Trunk (All)`, native VLAN 1), and clears `mac_table` on affected switches.
  4. **Single-Gateway-Per-Fabric Selection:** For each connected switch component, deterministically chooses **one** L3 router/firewall/core uplink (priority: already has VLAN 20 sub-if > powered > `Router` > `Firewall` > `ModularCoreSwitch` > lowest `NodeId`/`PortId`) so multi-router fabrics never get duplicate `192.168.20.1/24` gateways.
  5. Calls `add_vlan_gateway(l3_id, l3_port, 20, 192.168.20.1, 255.255.255.0, true)` on each selected L3 uplink (sets port to `Trunk (All)`, adds `<port>.20` with `192.168.20.1/24` + enabled DHCP pool `192.168.20.100–200`), clears router `arp_cache`, and calls `recompute_stp()`.
  6. Clears `arp_cache` on all cameras/NVRs; if already in `192.168.20.0/24` with no gateway, sets `default_gateway = 192.168.20.1`; if unaddressed or `dhcp_client == true` and powered, triggers `renew_dhcp()` so they pull `192.168.20.100+` leases.
- **Idempotency:** Safe to re-run — re-selects existing VLAN 20 gateway ports without duplication and leaves statically configured `192.168.20.x` devices untouched.
- **Verify Success:** Check canvas port badges (`V20` on camera switch ports, `TRK` on uplinks), confirm cameras hold `192.168.20.x` IPs, ping `CAM -> NVR` (same VLAN) and `CAM -> PC-1` (routed inter-VLAN via `<port>.20`).

### 4.4 `EnableEdgeNatAndWaf` — *"Enable Edge NAT & WAF"*
> *Enable 1-Click NAT on edge routers/firewalls and turn ON all WAF shields*

- **Preconditions:** At least 1 WAN-capable L3 device (`Router`, `Firewall`, `ModularCoreSwitch`) OR at least 1 `DdosWaf` appliance.
- **Step-by-Step Topology Mutations:**
  1. Identifies edge L3 devices that have a resolved WAN port (`resolve_wan_port`), `wan_failover.is_some()`, or a connected WAN-facing port. If no edge-connected L3 devices exist yet, falls back to *all* L3 devices (`Router`/`Firewall`/`ModularCoreSwitch`). Sets `firewall.nat_enabled = true` on each target.
  2. Sets `ddos_mitigation = true` on every `DdosWaf` in the topology.
  3. Calls `recompute_wan_failover()`.
- **Idempotency:** 100% idempotent.
- **Verify Success:** Ping `8.8.8.8` (Cloud) from an internal `192.168.1.x` PC (NAT masquerade succeeds) and spawn a `DDoS Flood` flow through `DdosWaf` (dropped with `Blocked: WAF scrubbed DDoS flood`).

---

## 5. Save/Load JSON File Format, Undo/Redo & State Hygiene

### 5.1 Save Locations, File Browser, CLI Launch & Drag-and-Drop

| Workflow | Exact Behavior (`file_dialog.rs`, `app.rs`, `main.rs`, `templates.rs`) |
|---|---|
| **Default Save Folder** | `~/Downloads/Data/Packet Forge` (`default_packet_forge_dir()`, created automatically if missing; falls back to `~/Downloads` -> `$HOME` -> current working dir). |
| **Custom Templates Folder** | `~/Downloads/Data/Packet Forge/Templates` (`templates::templates_dir()`). |
| **Shortcuts (Global!)** | `Ctrl+S` (Save directly to active file, or open Save As if untitled), `Ctrl+Shift+S` (Save As), `Ctrl+O` (Load). All three work globally **even while an Inspector `TextEdit` has focus** (whenever no modal dialog is open). |
| **In-App Dark File Browser** | Quick-Places sidebar (`Packet Forge`, `Downloads`, `Documents`, `Desktop`, `Home`), `^ Up`, `Refresh`, `+ Folder` (Save As), editable monospace path bar (`Enter` navigates), filename filter, `*.json only` checkbox (hides dotfiles unless query starts with `.`), auto-appends `.json` if omitted, rejects invalid names (`.`, `..`, `.json`, control chars, trailing slashes, overwriting a directory), amber **Overwrite confirmation bar**, and **live JSON preview** (`Topology preview: R rack(s) • D device(s) • L cable(s) • P power cord(s)`). Double-click loads or triggers save. |
| **CLI `.json` Launch** | Launch with a file argument: `packet-forge /path/to/lab.json` (or `cargo run -p sim-app --release -- /path/to/lab.json`). Window title immediately adopts `<filename> — Packet Forge`, imports the file, and fits the camera. Missing/corrupt/directory args fall back cleanly to Starter Rack with a red error toast. |
| **Drag-and-Drop Loading** | Drag any `.json` file from your OS file manager onto the Packet Forge window to load it immediately (non-`.json` drops are ignored). |
| **Backwards Compatibility** | `TopologyFile::CURRENT_VERSION = 3`. Strips optional UTF-8 BOM (`\u{feff}`). Legacy v3 `.json` files missing newer Phase 2–5 fields deserialize seamlessly via `#[serde(default)]`. On import, `import_json()` backfills missing `PowerState` capacities / PoE budgets / 6-pole `CB-1..CB-6` circuits / `LoadBalancerConfig`, clamps non-finite floats, drops self-links, duplicate port links, and dangling references (racks, routes, WAN ports, flows, VPN tunnels, automation rules), and advances `next_*_id` + `next_mac_seq` past all imported IDs/MACs to prevent collisions. |

### 5.2 `TopologyFile` v3 Schema: Persisted Config vs. `#[serde(skip)]` Runtime State

Top-level JSON object (`crates/sim-core/src/topology.rs:540-565`):

```json
{
  "version": 3,
  "name": "my-datacenter",
  "racks": [],
  "devices": [],
  "links": [],
  "power_links": [],
  "zones": [],
  "notes": [],
  "flows": [],
  "ambient_traffic_enabled": false,
  "vpn_tunnels": [],
  "automation_rules": []
}
```

#### Persisted vs. Transient Runtime Fields Breakdown

| Struct | Persisted in `.json` & Compared in `topology_eq()` | `#[serde(skip)]` or Cleared Runtime-Only Fields (Never Pollute Undo/Save!) |
|---|---|---|
| **`Device`** | `id`, `kind`, `name`, `hostname`, `position`, `rack_mount`, `ports`, `default_gateway` *(static only!)*, `server_role`, `nas_config`, `power` *(config fields)*, `routing_table.routes`, `ospf`, `wan_failover` *(ports/ASN)*, `firewall` *(policy/rules/NAT/port_forwards)*, `dhcp_server` *(pool config)*, `dns_server`, `dns_server_ip` *(static only!)*, `lb_config` *(VIP/algo/backends)*, `ddos_mitigation`, `stp_enabled`, `stp_priority` | `mac_table`, `stp_is_root`, `stp_root_bridge`, `pending_arp`, `pending_dns_pings`, `terminal_lines`, `next_icmp_seq`, `next_dns_id`, `dhcp_leased_gateway`, `dhcp_leased_dns`. *(Note: `arp_cache` is `#[serde(default)]` for legacy compatibility, but is explicitly cleared by `sanitize_device_for_serialization()` on save/copy and by `import_json()` on load!)* |
| **`Port`** | `id`, `name`, `mac`, `ip` *(cleared if `dhcp_client == true`!)*, `subnet_mask` *(cleared if `dhcp_client == true`!)*, `link_id`, `admin_up`, `dhcp_client`, `vlan_mode`, `sub_interfaces` | `stp_role`, `last_activity_tick`, `dhcp_discover_sent`, `dhcp_request_sent`, `dhcp_renewing` |
| **`PowerState` & `BreakerCircuit`** | `power_switch`, `max_watts`, `poe_budget_watts`, `battery_pct` *(not compared in `topology_eq()`!)*, `tripped`, `circuits[*].{slot, label, enabled, max_watts, tripped}` | `is_powered`, `powered_via_poe`, `poe_source_node`, `poe_load_watts`, `on_battery`, `current_load_watts`, `circuits[*].current_load_watts` |
| **`RoutingTable`** | `routes` (static routes only) | `ospf_routes`, `vpn_routes` |
| **`WanFailoverConfig`** | `primary_port`, `backup_port`, `optional_bgp_asn` | `active_path` |
| **`DhcpServerConfig`** | `enabled`, `pool_start`, `pool_end`, `subnet_mask`, `gateway`, `dns_server` | `leases` (live MAC -> IP table, including sub-interface `dhcp_pool.leases`) |
| **`LoadBalancerConfig`** | `vip`, `algorithm`, `backends` | `healthy`, `request_counts`, `rr_cursor` |
| **`Link`** | `id`, `node_a`, `port_a`, `node_b`, `port_b`, `latency_ticks`, `up`, `color`, `waypoints` | `current_mbps`, `utilization_pct`, `saturated_drops` |
| **`VpnTunnel`** | `id`, `name`, `node_a`, `node_b`, `subnets_a`, `subnets_b`, `enabled` | `active` |
| **`AutomationRule`** | `id`, `name`, `enabled`, `trigger`, `action`, `cooldown_ticks` | `last_fired_tick`, `fire_count` |
| **`Simulation` Engine** | *(Only the `TopologyFile` collections above + ID/MAC counters in `TopologySnapshot`)* | `current_tick`, `in_flight`, `events` (cap 2000), `syslog` (cap 500), `visual_drops`, `visual_ripples`, `active_storm_loops`, `storm_*`, `link_bw_entries`, `ambient_packets`, `flow_last_tick`, `lb_sessions`, `nat_sessions`, `pf_reverse_sessions`, `cloud_return_routes`, `ats_active_feed`, `ups_low_warned`, `link_fault_state`, `ddos_seen_ticks`, `forced_wan_backup`, `syslog_debounce`, `dhcp_pending_offers` |

#### Why Ticking Runtime State Never Pollutes Undo/Redo or Saved `.json` Files
1. **Structural Undo & Dirty Tracking (`TopologySnapshot::topology_eq()`):**
   - Undo stack depth is **`MAX_UNDO_HISTORY = 100`** (`app.rs:27`).
   - At the end of each frame, `commit_history_if_changed()` only commits a snapshot when no `TextEdit`, pointer drag, palette drag, or arrow-key nudge is active AND `!current.topology_eq(&committed_snapshot)`.
   - The unsaved dirty indicator (`*` in OS window title and amber `*<filename>` toolbar pill) compares `!committed_snapshot.topology_eq(&saved_snapshot)`.
   - Because `topology_eq()` ignores transient caches, UPS battery drain, link Mbps, LB health/counts, OSPF/VPN routes, STP roles, WAN `active_path`, syslog, and automation `fire_count`, and uses `static_default_gateway()` / `static_dns_server_ip()` / ignores `ip`/`subnet_mask` on `dhcp_client == true` ports, **running the simulation for 10,000 ticks never creates phantom Undo steps or dirties a saved file**.
2. **DHCP Lease Sanitization on Save & Copy/Paste (`sanitize_device_for_serialization()`):**
   - Called automatically by **both** `export_json()` (`.json` Save) **and** `copy_selection_options()` (`Ctrl+C`/`Ctrl+V` OS clipboard JSON round-trip and **Save Selection as Template**).
   - Replaces `default_gateway` with `dev.static_default_gateway()` and `dns_server_ip` with `dev.static_dns_server_ip()`, clears `ip`/`subnet_mask` on every `dhcp_client == true` port, and wipes `arp_cache`, `mac_table`, DHCP `leases`, OSPF/VPN routes, LB runtime state, and transient DHCP/STP flags.
   - **Result:** Ephemeral DHCP-leased IPs, gateways, and DNS servers are **never** accidentally converted into permanent static configuration when saving, loading, copying/pasting, or creating custom templates!

---

### 5.3 `Reset Sim (R)` vs. `Undo (Ctrl+Z)` vs. `Clear Canvas (Ctrl+N)` vs. `Starter Rack`

| Action | Shortcut / Menu | Keeps Topology & Static Config? | What It Resets / Changes | Undoable (`Ctrl+Z`)? | Effect on `current_file` & Dirty `*` | Playback & Camera |
|---|---|---|---|---|---|---|
| **`Reset Sim`** | **`R`** or `File -> Reset Sim (R)` | **Yes** (all racks, devices, cables, static IPs, rules, flows, zones, notes kept) | Calls `sim.reset_runtime_state()`: sets `current_tick = 0`, clears in-flight packets, Packet Inspector events, Syslog, MAC/ARP, DHCP leases & leased IPs/GW/DNS on `dhcp_client` ports, OSPF/VPN/STP/WAN overrides, LB/NAT sessions, link Mbps/drops, automation `fire_count`/`last_fired_tick`; resets tripped breakers and recharges UPS batteries to `100%`. | Preserves Undo stack *(runtime reset itself is not pushed as a topology edit; pending edits flush first)* | Keeps `current_file` & dirty state unchanged | Keeps current Play/Pause state (`tick_accumulator = 0.0`); camera unchanged |
| **`Undo` / `Redo`** | **`Ctrl+Z`** / **`Ctrl+Y`** or **`Ctrl+Shift+Z`** | Reverts/reapplies 1 structural topology step (up to **100** steps) | Calls `sim.restore_snapshot()`: restores previous topology, clears transient in-flight packets, sessions, storm loops, link stats, forced WAN backup, and automation fire counters, then recomputes power/STP/OSPF/WAN/VPN. Keeps Packet Inspector `events` and `syslog`. | Yes (bidirectional Undo <-> Redo until a new edit clears `redo_stack`) | Keeps `current_file`; updates dirty `*` automatically via `topology_eq()` | Keeps current Play/Pause state & camera |
| **`Clear Canvas`** | **`Ctrl+N`** or `File -> Clear Canvas (Ctrl+N)` | **No** (wipes everything via `sim.clear_all()`) | Empties all racks, devices, cables, power cords, zones, notes, flows, VPN tunnels, automation rules, events, syslog, and resets all ID counters to `1`. | **YES!** Commits snapshots before & after so **`Ctrl+Z` restores the entire canvas!** | Clears `current_file = None`, sets title to `Untitled`, resets `saved_snapshot` (clean) | Pauses sim (`playing = false`), clears selection & search filters; camera unchanged |
| **`Starter Rack`** | `File -> Starter Rack` | **No** (replaces canvas with fresh `CORE-RACK-01` Starter Rack) | Builds fresh Starter Rack (`MAINS-1`, `UPS-1`, `PDU-1`, `RTR-1`, `SW-1`, `WEB-SRV`, `NAS-1`, `PC-1`, `PC-2`). | **NO!** Clears both `undo_stack` and `redo_stack` completely. | Clears `current_file = None`, sets title to `Starter Rack`, marks clean | Pauses sim (`playing = false`), selects `CORE-RACK-01`, resets camera zoom/pan |

---

## 6. Master AI Troubleshooting Decision Tree (`Symptom -> Check -> Fix`)

Use this rapid decision tree whenever a user reports *"it's not working"*. Always run the **5-Second Pre-Flight Check** before diving into layer-specific checks!

### 6.0 Universal 5-Second Pre-Flight Flowchart

```mermaid
flowchart TD
    S["User reports problem"] --> P1{"1. Is simulation PLAYING?<br/>(Top toolbar shows Pause?)"}
    P1 -- "No (Amber Play)" --> F1["Press Space or click Play!<br/>(Sim starts PAUSED by default)"]
    P1 -- "Yes" --> P2{"2. Top toolbar Health Pill<br/>showing !N faults?"}
    P2 -- "Yes" --> F2["Click Health Pill (or Ctrl+K -> Faults)<br/>Run inline Fix buttons first!"]
    P2 -- "No / Still failing" --> P3{"3. Open Bottom Drawer (L)<br/>Packet Inspector -> Drops tab<br/>+ NOC & Syslog tab"}
    P3 --> P4{"Where does the drop occur?"}
    P4 -- "Power / Dark device" --> D1["Section 6.1: Power & PoE"]
    P4 -- "Media / Reach / Saturated" --> D2["Section 6.2: Cables & L1"]
    P4 -- "VLAN / Storm / BLK port" --> D3["Section 6.3: L2, VLANs & STP"]
    P4 -- "No IP / No Route / ARP / DNS" --> D4["Section 6.4: L3, DHCP, DNS & ARP"]
    P4 -- "Blocked / NAT / VIP" --> D5["Section 6.5–6.6: FW, WAF, NAT & LB"]
    P4 -- "Multi-router / WAN / VPN" --> D6["Section 6.7: OSPF, WAN & VPN"]
```

---

### 6.1 Power, Breakers, UPS, ATS & PoE

| Symptom | What to Check | Exact Fix |
|---|---|---|
| Device is dark / unpowered (`Unpowered` warning) | Check Inspector -> Power section: is `Power Switch` OFF, is AC cord missing, or is upstream source off/tripped? | Flip `Power Switch` ON, or use **Power Cord Tool (`3` / `E`)** to wire from an energized `PowerSource` -> `CircuitBreaker`/`ATS`/`UPS`/`PDU` -> Device (for rack gear, plug into rack `PDU`). |
| PoE Camera / Wi-Fi AP / VoIP Phone won't power on | Check cable type & upstream switch kind. Standard `Switch` / `CoreSwitch` do **not** output PoE; `PoeInjector` only outputs PoE on **`poe0`** (not `data0`). Fiber/DAC/WAN cables carry `0W` PoE; Cat5e carries max `15W`. | Connect PD via `Cyan` Cat6 (`60W`) or `Yellow` Cat6A (`90W`) to an energized `PoeSwitch`, `PoeCoreSwitch`, or `PoeInjector:poe0`. Click inline **`Fix`** if `PoE Cable Mismatch` is shown. |
| PoE PD drops with `PoE budget exceeded` | Check PSE Inspector -> `PoE Load / Budget W` (`PoeSwitch = 180W`, `PoeCoreSwitch = 740W`, `PoeInjector = 60W`). | Raise PSE PoE budget in Inspector, move high-watt PDs (`PtzCamera 45W`, `DigitalSignage 50W`, `PoeLighting 35W`) to a `PoeCoreSwitch`, or split across two PoE switches. |
| Breaker trips immediately again after clicking `Fix` (`Reset Breaker`) | Check total downstream wattage (`current_load_watts`) vs `max_watts` (e.g., `AiTrainingNode = 1400W`, `CoolingUnit = 650W` easily trip a `1800W` PDU/branch breaker!). | Disconnect or move heavy loads across multiple branch circuits (`CB-1..CB-6`) or PDUs, OR raise the **`Breaker Limit:`** slider (or branch circuit limit) in Inspector, **then** click **Reset Breaker**. |
| `UPS` stopped powering rack during mains test | Check `battery_pct` in UPS Inspector and `POWER` syslog (`UPS battery depleted (0%)`). | Restore upstream `MAINS-1` or `GEN-1` power (or press **`R`** Reset Sim to restore `100%` battery). |
| `ATS` did not fail over to backup source | Verify ATS has **two** separate upstream power cords (e.g., `MAINS-1` and `GEN-1`), and that the backup source's `power_switch` is **ON** (or controlled by an Automation Rule!). | Wire second AC input into `ATS` (`max_power_inputs = 2`) and ensure backup source is energized (see Automation Recipe #1). |

---

### 6.2 Physical Cables, Media Mismatch, Max Reach & Saturation

| Symptom | What to Check | Exact Fix |
|---|---|---|
| Red `MEDIA MISMATCH` badge on cable; traffic drops | Inspect port names at both ends: `fc*` (SAN/SAN Switch) requires **Orange Optical Fiber** (`is_optical`); `ib*` (InfiniBand Switch / AI Training Node) requires **Orange Fiber** or **Violet DAC**. | Click inline **`Fix`** (`Switch Cable to Fiber`) or change Cable Type in Patch Cable Inspector to `Orange` Fiber (or `Violet` DAC for short InfiniBand runs). |
| Red `MAX REACH` badge on cable; traffic & PoE dead | Check run length in Patch Cable Inspector (`Violet` DAC max `550px / 5m`, `Green` Cat5e `1100px`, `Cyan` Cat6 `1200px`, `Yellow` Cat6A `1400px`). Bend waypoints count toward total length! | Click inline **`Fix`**, switch to `Yellow` Cat6A / `Orange` Fiber, move racks/devices closer, or right-click detour bend handles / click `Reset Path` (all immediately recompute reach & PoE!). |
| Cable turns red with `Link Saturated` & drops packets | Check `NOC & Syslog` -> **Top Utilized Links** (`utilization_pct >= 95%`, `drops > 0`) vs cable capacity (`Cat5e 100M`, `Cat6 1G`, `Cat6A/WAN 10G`, `DAC 25G`, `Fiber 100G`). | Click inline **`Fix`** (`Switch Cable to Uplink/Fiber`) to upgrade link bandwidth, or lower the flow's Mbps in the **Traffic** popover. |
| Cable shows `LINK DOWN` (`AdminDown`) | Click the cable -> check **`Patch Cable Connected (Carrier Up)`** in Patch Cable Inspector, or check **`Up`** on both connected ports in Device Inspector. | Check **`Patch Cable Connected (Carrier Up)`** ON and confirm **`Up`** is checked on both endpoint ports. |

---

### 6.3 Layer 2 Switching, 802.1Q VLANs & STP / Broadcast Storms

| Symptom | What to Check | Exact Fix |
|---|---|---|
| Red pulsing switches + `Switch loop / broadcast storm detected` | Two or more L2 switches are wired in a cycle with `stp_enabled == false`. | Click inline **`Fix`** (`Enable STP`) in Inspector / Quick Jump / Event Log — enables STP on all loop switches and blocks redundant port(s) (`BLK`). |
| Traffic suddenly stops after enabling STP on a link | Check port badges on switches: amber **`BLK`** means STP legitimately blocked that redundant path. If a host is plugged into a `BLK` port, there's a loop behind it or a better root path exists. | Inspect `stp_priority` (lower wins Root Bridge; default `32768`) if you want to control which switch is Root and which link blocks. |
| Two hosts on the same switch cannot ping each other (`No other connected ports in VLAN X`) | Check port VLAN badges (`V1`, `V10`, `V20`, `TRK`) in Switch Inspector -> Ports. | Put both hosts on the same Access VLAN (e.g., `VLAN 10`) for L2 communication, OR route between VLANs via a Trunk uplink + Router-on-a-Stick sub-interfaces. |
| Inter-VLAN ping drops with `tagged VLAN X rejected on Access port` or `no VLAN X sub-interface` | Switch port to Router is still `Access(1)` instead of `Trunk (All)`, OR Router port is missing sub-interface `<port>.<X>`. | Set the switch-to-router uplink port to `Trunk (All)` and click **`+ Add VLAN Gateway`** on the Router port in Inspector (or run the **`Isolate Cameras (VLAN 20)`** playbook for cameras/NVRs). |
| Cannot ping from a Switch's Terminal (`Switch is Layer 2 only`) | Pure L2 switches (`Switch`, `CoreSwitch`, `PoeSwitch`, `AggregationSwitch`, etc.) have no IPv4 stack. | Originate pings from an end host (`PC`, `Server`, etc.) or an L3 router/firewall/`ModularCoreSwitch`. |

---

### 6.4 Layer 3 IPv4, DHCP, DNS & ARP

| Symptom | What to Check | Exact Fix |
|---|---|---|
| New PC/Camera has no IP (`No IPv4 Address` warning) | 1. Is sim **Playing** (`Space`)?<br>2. Is device powered & cabled into same VLAN as router?<br>3. Is router's `DHCP Server` enabled?<br>4. Is the port set to **`Auto (DHCP)`** mode (instead of **`Static IP`**)? | Press `Space`, click **`Fix`** (`Enable DHCP on Router`) or run **`Configure LAN DHCP & DNS`** playbook, or switch the port to **`Auto (DHCP)`** and click **`Renew Lease`** in Device Inspector. |
| `DHCP pool exhausted` in Packet Inspector | Router's `[pool_start..=pool_end]` (default `.100–.200`) has no free IPs left. | Expand `Pool End` in Router Inspector -> DHCP Server (e.g., `.250`), or free unused static conflicts. |
| Local subnet ping works, but remote subnet / `8.8.8.8` fails (`No route... has no Default Gateway`) | Check Device Inspector -> `IDENTITY` -> **`Default GW:`**. Static hosts often have it blank or wrong. | Click inline **`Fix`** (`Set Gateway <ip>`), or enter the router's LAN/VLAN IP in **`Default GW:`**. |
| `ARP timeout waiting for <ip>` after 110 ticks | Target IP (or gateway IP) never answered ARP Reply. Check: is target powered? Same subnet & mask? Same VLAN? Cable healthy & not STP-blocked? | Verify target IP/mask match the sender's subnet, verify VLAN alignment on switch ports, and verify target is powered ON. |
| `ping web-srv` fails with `No DNS server configured` or `DNS Server is disabled` | Check client's **`DNS Server:`** field in `IDENTITY`, and check `DNS Server` enabled + **`Auto-Register LAN Hostnames`** on router or dedicated DNS Server. | Run **`Configure LAN DHCP & DNS`** playbook, or enable DNS on the router and set client **`DNS Server:`** to the router IP. |
| `nslookup <name>` returns `NXDOMAIN` (`host not found`) | Target host has no IP yet, **`Auto-Register LAN Hostnames`** (`auto_register_lan`) is OFF, or name doesn't match `name`/`hostname` (`.lan`/`.local` suffixes are auto-stripped). | Confirm target has an IPv4 address, check **`Auto-Register LAN Hostnames`** on the DNS Server, or add a manual DNS A-record. |

---

### 6.5 NAT, Port Forwarding, Firewall ACLs & DDoS/WAF

| Symptom | What to Check | Exact Fix |
|---|---|---|
| Internal `192.168.1.x` PC cannot ping `8.8.8.8` (`Cloud`) | Check edge Router/Firewall -> **`Enable Internet NAT`** checked? Does Router have a healthy WAN link to `Cloud` (directly or via `CableModem`/`DdosWaf`)? *(Note: manual WAN port IP is optional — `wan_ip_for_nat()` automatically synthesizes `203.0.113.<(node_id % 200) + 10>` when the WAN port has no manual IP!)* | Run **`Enable Edge NAT & WAF`** playbook (or check **`Enable Internet NAT`** in Router/Firewall Inspector) and confirm the WAN link to `Cloud` is powered and healthy. |
| Traffic stops with `Blocked by firewall (...)` | Open Firewall / `DdosWaf` Inspector -> **Firewall ACL** rules & `Default Policy`. Rules evaluate **top-to-bottom** (first match wins!). | Remove/disable the matching `DENY` rule, add a more specific `ALLOW` rule above it, or switch `Default Policy` to `ALLOW`. |
| External `Cloud` traffic cannot reach internal web server via Port Forward | Check Router/Firewall -> `Port Forwards` enabled, matching `external_port`, valid `internal_ip`/`internal_port`, and valid L3 route to `internal_ip`. | Enable the Port Forward rule, verify destination TCP/UDP port matches `external_port`, and ensure internal server has a default gateway pointing back to the NAT router. |
| `DDoS Flood` reaches web server unscrubbed | Check `DdosWaf` Inspector -> **`DDoS Scrubber Shield`** checkbox is checked and `DdosWaf` is **inline** on the traffic path (e.g., `wan0` <-> `clean0`). | Check **`DDoS Scrubber Shield`** ON (or run **`Enable Edge NAT & WAF`** playbook / add Automation Recipe #3). |

---

### 6.6 Load Balancer (ADC / VIP)

| Symptom | What to Check | Exact Fix |
|---|---|---|
| `Load Balancer: no backend servers configured` | Open LB Inspector -> `Backend Pool` list is empty. | Add backend server IPv4 addresses (e.g., `192.168.1.20`, `192.168.1.21`). |
| `Load Balancer: no healthy backend servers available` | LB health probe (`probe_lb_health()`) verifies every backend is powered, has a matching IP, and is L2/L3-reachable from the LB (not behind a down/VLAN-mismatched/STP-blocked port). | Power on at least one backend, verify its IP matches the LB pool entry, and check switch VLANs/cables between LB and backends. |
| Client ping to VIP times out with ARP timeout | Check that the LB's `VIP` is set and lies in a subnet reachable by the client (same subnet as client, or routed to LB). | Configure `VIP` in LB Inspector within the client/front-end subnet (or add a route to the VIP via the LB's `vip0` IP). |

---

### 6.7 OSPF Dynamic Routing, Dual-WAN Failover & Site-to-Site VPN

| Symptom | What to Check | Exact Fix |
|---|---|---|
| Multi-router topology drops packets with `No route to host` | Check all routers have `OSPF` enabled in the **same Area** (default `0`), powered on, and connected over matching subnets/VLANs on `admin_up` healthy links. | Run **`Enable OSPF Everywhere`** playbook (sets Area 0 on all routers/firewalls/L3 cores and converges routes immediately). Verify neighboring router ports share a transit subnet (e.g., `10.0.0.1/30` <-> `10.0.0.2/30`). |
| Dual-WAN router stays on `BACKUP` even after Primary link recovered | Was `SwitchWanToBackup` automation rule triggered? | Disable/delete the automation rule (auto-clears `forced_wan_backup`), OR uncheck and re-check **`Patch Cable Connected (Carrier Up)`** on the Primary WAN cable (`primary_seen_down` clears override on recovery). |
| WAN Failover shows `DOWN` even though modem is connected | `wan_port_reaches_upstream()` traces from the WAN port through powered transit devices (`CableModem`, `CellularModem`, `SatelliteTerminal`, `Switch`, `DdosWaf`, `PatchPanel`) to a powered `Cloud` or L3 peer. | Check power on every inline modem/switch/WAF between router and `Cloud`, and confirm `primary_port`/`backup_port` in Inspector match the actual cabled ports. |
| Site-to-Site VPN shows `DOWN` (`active == false`) | Check both VPN gateways (`node_a`, `node_b`): powered ON? Tunnel `enabled == true`? Underlay path healthy between them (e.g., both connected to `Cloud` or via OSPF)? Local/remote `subnets_a`/`subnets_b` non-empty? | Restore underlay link/modem/power, verify `subnets_a` (Site A LAN) and `subnets_b` (Site B LAN) match the actual host subnets, and ensure internal hosts have default gateways pointing to their local VPN router. |

---

### 6.8 NOC Dashboard, Syslog & Automation Rules

| Symptom | What to Check | Exact Fix |
|---|---|---|
| `FLEET UP %` shows `--` | Canvas has `0` non-passive devices (only passive panels or empty canvas). | Add racks/devices (or load `File -> Starter Rack`). |
| `+ Add Rule` button is disabled in Automation tab | Read the amber helper text next to the button: empty topology (no non-passive devices or no cables for link triggers), or empty `Log NOC Alert` message. | Add at least one active device/cable or type a non-empty alert message. |
| Automation rule never fires when condition happens | 1. Is simulation **Playing** (`Space`)? Rules only evaluate inside `step()`!<br>2. Is the rule checkbox enabled?<br>3. Is it still inside `cooldown_ticks`?<br>4. Does the card show an amber **`MISSING`** badge (deleted target)?<br>5. Is the target already in the requested state (no-spam guard)? | Press `Space`, enable the rule, wait `cooldown_ticks` (or recreate with shorter cooldown), or replace rules whose target was deleted. |
| Syslog `Jump` button is grayed out / disabled | Hover shows `"Target device or link was deleted"`. | Expected safety behavior for historical log lines pointing to removed hardware. |

---

### 6.9 UI, Racks, Canvas, Undo/Redo & Save/Load Files

| Symptom | What to Check | Exact Fix |
|---|---|---|
| Can't drop a Switch / Router / Server / PDU / UPS onto the open floor | Rack-mountable hardware (`rack_units().is_some()`, 1U/2U/4U) **must** be placed inside an open U-slot of a **Server Rack** cabinet. | Spawn a **Server Rack** (`8U` default, resizable `4U–16U` in Rack Inspector) from the left Palette first, then drop the device onto an empty U-slot (or single-click the device in Palette to auto-mount into the first open slot). |
| Keyboard shortcuts (`Space`, `R`, `1`–`4`, `Delete`) aren't responding | A `TextEdit` box in the Inspector, Search bar, or Terminal currently holds keyboard focus (or a modal like `Ctrl+K` / File Browser is open). | Press **`Escape`** or click on the canvas background to release text focus. *(Note: `F11` always toggles fullscreen; `Ctrl+S`, `Ctrl+Shift+S`, `Ctrl+O`, and `F1` work even while a `TextEdit` has focus whenever no modal dialog is open.)* |
| Pressed `Clear Canvas (Ctrl+N)` by mistake! | Did you load another file or `Starter Rack` afterward? | Press **`Ctrl+Z` immediately** — `Clear Canvas` commits an undo snapshot and restores your full topology in 1 step! |
| Saved `.json` file doesn't contain PC's DHCP-leased IP | Expected hygiene (`sanitize_device_for_serialization`): `dhcp_client == true` ports intentionally clear ephemeral leases on Save/Copy so fresh leases are negotiated on load. | Press **`Space`** after loading to watch DHCP auto-lease, OR switch the port to **`Static IP`** (or type a manual IP) if you want a fixed address persisted in `.json`. |
| Can't find saved topologies on disk | Packet Forge defaults to a dedicated folder. | Look in **`~/Downloads/Data/Packet Forge`** (and custom templates in **`~/Downloads/Data/Packet Forge/Templates`**). |
