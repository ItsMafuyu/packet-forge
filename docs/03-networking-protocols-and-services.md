# Packet Forge — Networking Protocols, Services, Traffic, Routing & CLI Reference

> **Purpose:** Complete, 100% source-verified technical reference for how `sim-core` simulates every Layer 2 through Layer 7 protocol, network service, traffic flow, load balancer, firewall/NAT/WAF pipeline, dynamic routing engine, VPN tunnel, and mini-terminal CLI command. Any AI tutor or engineer reading this file can trace *exact* packet behavior tick-by-tick and guide users through configuring every networking feature without guesswork.

**Documentation Suite Cross-Links:**
- [00 — Overview, Starter Rack & AI Teaching Guide](./00-overview-and-ai-teaching-guide.md) — mental model, Starter Rack walkthrough, 10-lesson curriculum, common beginner mistakes
- [01 — UI Controls, Canvas & Keyboard Shortcuts](./01-ui-controls-and-shortcuts.md) — toolbar, Inspector cards, canvas interactions, shortcuts
- [02 — Hardware, Cables, Power & Templates Catalog](./02-hardware-cables-and-power-catalog.md) — all 75 devices, 6 cable specs, AC/UPS/PDU/Breaker/PoE physics, 5 built-in templates
- **03 — Networking Protocols, Services & CLI Reference** *(this document)*
- [04 — NOC, Syslog, Automation, Playbooks, Diagnostics & JSON Schema](./04-noc-automation-diagnostics-and-files.md) — `SimFault`/`QuickFix` catalog, NOC KPIs, If-Then Automation Rules, 4 Playbooks, save/load schema

---

## Table of Contents

1. [Discrete-Event Simulation Clock & Packet Lifecycle](#1-discrete-event-simulation-clock--packet-lifecycle)
2. [Layer 2 Switching, MAC Learning, 802.1Q VLANs & Safe STP](#2-layer-2-switching-mac-learning-8021q-vlans--safe-stp)
3. [Layer 3 IPv4 Routing, ARP, ICMP, Ping & Traceroute](#3-layer-3-ipv4-routing-arp-icmp-ping--traceroute)
4. [Core Network Services: DHCP (4-Step DORA) & DNS](#4-core-network-services-dhcp-4-step-dora--dns)
5. [Live Traffic Flows, Bandwidth Saturation, Load Balancer ADC, 1-Click NAT, Firewalls & WAF](#5-live-traffic-flows-bandwidth-saturation-load-balancer-adc-1-click-nat-firewalls--waf)
6. [Dynamic Routing: 1-Click OSPF, Primary/Backup WAN Failover & Site-to-Site VPN](#6-dynamic-routing-1-click-ospf-primarybackup-wan-failover--site-to-site-vpn)
7. [Complete Mini-Terminal CLI Reference](#7-complete-mini-terminal-cli-reference)

---

## 1. Discrete-Event Simulation Clock & Packet Lifecycle

Packet Forge runs a **pure, deterministic, in-memory discrete-event simulation** inside `crates/sim-core` with zero OS sockets, TUN/TAP devices, or real host network calls. Time advances in integer **ticks** (`Simulation.current_tick: u64`).

### 1.1 Clock Rate, Playback & Why Simulation Starts Paused

- **Base speed (`app.rs`):** `BASE_TICKS_PER_SEC = 24.0` ticks/second at `1.0x`.
- **Speed multiplier:** Continuously adjustable from `0.25x` (`6` ticks/s) to `4.0x` (`96` ticks/s); in compact toolbar mode the speed button cycles `[0.25x, 0.5x, 1.0x, 2.0x, 4.0x]`.
- **Frame clamping:** Each UI frame clamps delta time `dt <= 0.1s` and executes at most `8` simulation ticks per frame (`stepped < 8`) so the UI remains responsive even under heavy load.
- **Single-step mode:** Clicking **Step** (or pressing `.`) advances `Simulation::step()` by **exactly 1 tick** for frame-by-frame inspection.
- **Why simulation starts PAUSED (`playing = false`):**
  - On startup, **Starter Rack**, **Clear**, or loading a `.json` topology, playback starts **paused** so users can mount rack devices, route cables, configure static IPs, and inspect power loads without UPS batteries draining, DHCP pools filling prematurely, or recurring flows firing while editing.
  - **Passive cabling / powering while paused:** Connecting a DHCP client cable or powering it on immediately enqueues its `DHCP-DISC` frame into `sim.in_flight` and displays the toast `"DHCP Discover queued (press Space to run)"` without unpausing.
  - **Actions that auto-start playback (`playing = true`):** Completing a **Ping Tool** click, clicking **Renew Lease**, spawning a Quick/Custom Traffic Flow, enabling a paused flow, enabling **Ambient Traffic**, running a `QuickFix` or `Playbook` that enqueues frames, or submitting `ping` / `nslookup` / `traceroute` commands in the Mini-Terminal (note: the `tracert` alias executes identically in `sim-core`, but `inspector.rs` only auto-unpauses on the `ping`, `nslookup`, and `traceroute` prefixes—press `Space` if paused when using `tracert`).

### 1.2 Exact Per-Tick Execution Order (`Simulation::step`)

Every call to `Simulation::step()` executes these exact stages in deterministic order:

| Stage | Operation | Details |
|---|---|---|
| **Clock** | `current_tick += 1` | Advances the global simulation clock by 1 tick. |
| **0** | `recompute_power_grid(true)` | Recomputes AC/Generator/Breaker/ATS/UPS/PoE power propagation, charges/drains UPS batteries, trips overloaded branch/main breakers, flushes volatile RAM (`mac_table`, `arp_cache`, `pending_arp`, `pending_dns_pings`, LB/NAT/PF sessions) on newly unpowered devices, runs STP, LB health probe, OSPF, WAN Failover, VPN recomputes, and triggers auto-DHCP on newly powered clients. |
| **0.5** | `tick_traffic_flows()` & `tick_ospf_hellos()` | Dispatches due scheduled `TrafficFlow` packets, staggered `ambient_traffic_enabled` streams, and periodic `OSPF-HELLO` pulses. |
| **1** | Deliver arrived `InFlightFrame`s | Drains all `in_flight` frames with `arrive_tick <= now` and passes each to `deliver_frame()` (powered/admin-up check → L2 switch, WAN modem bridge, or L3 ingress). |
| **1.5** | `update_link_utilization()` | Prunes expired per-link bandwidth stream entries, updates `current_mbps` and `utilization_pct`, and smoothly decays idle links (`* 0.7`, snapping `< 0.5 Mbps` to `0.0`). |
| **2** | Expirations & Timeouts | Expires `ArpCache` entries (`expires_tick <= now`), times out `pending_arp` (`ARP_TIMEOUT_TICKS = 110`), and times out `pending_dns_pings` (`DNS_TIMEOUT_TICKS = 160`). |
| **3** | Memory-Bound Pruning | Prunes expired `visual_drops` (`> 65t`), `visual_ripples` (`> 40t`), `lb_sessions` / `nat_sessions` / `pf_reverse_sessions` (`> 600t`), `ddos_seen_ticks` (`> 20t`), `dhcp_pending_offers`, `syslog_debounce` (`> 120t`), `cloud_return_routes` (`> 2400t`), `ambient_packets` (`> 256`), and `storm_packet_counts` (`> 512`). |
| **4** | `evaluate_automation_rules()` | Evaluates all enabled If-Then NOC automation rules in deterministic `RuleId` order. |

### 1.3 Core Engine Constants Reference

| Constant / Limit | Value | Defined In | Meaning |
|---|---|---|---|
| `DEFAULT_LINK_LATENCY_TICKS` | `12` ticks | `topology.rs` | Default Cat6 (Cyan) wire latency |
| `ARP_TIMEOUT_TICKS` | `110` ticks | `engine.rs` | Timeout for unresolved `PendingArpPacket` |
| `ArpCache::DEFAULT_TTL_TICKS` | `1200` ticks | `tables.rs` | Lifetime of learned IP → MAC cache entries |
| `DNS_TIMEOUT_TICKS` | `160` ticks | `engine.rs` | Timeout for `PendingDnsPing` (`ping <host>` / `nslookup`) |
| `SESSION_TIMEOUT_TICKS` | `600` ticks | `engine.rs` | Expiration window for LB, NAT, and Port Forward reverse sessions |
| `MAX_TRACEROUTE_HOPS` | `12` hops | `engine.rs` | Maximum TTL probe depth for `traceroute` |
| `MAX_EVENTS` | `2000` events | `engine.rs` | FIFO cap on `Simulation.events` (Live Packet Inspector) |
| `MAX_SYSLOG_ENTRIES` | `500` entries | `engine.rs` | FIFO cap on `Simulation.syslog` (NOC Syslog stream) |
| `MAX_STORM_FRAMES_PER_PACKET` | `6` frames | `engine.rs` | Upper storm drop-report cap per `(PacketId, vlan_id)` (max 2 visual burst frames) |
| `AMBIENT_TRAFFIC_INTERVAL` | `40` ticks | `engine.rs` | Per-device ambient emission period (staggered by `NodeId * 7`) |
| `OSPF_HELLO_INTERVAL_TICKS` | `60` ticks | `engine.rs` | Per-router `OSPF-HELLO` pulse period (staggered by `NodeId * 13`) |
| `DDOS_DETECT_WINDOW_TICKS` | `20` ticks | `engine.rs` | Recency window for `RuleTrigger::DdosDetected` |
| Pending ARP queue cap | `64` / device | `engine.rs` | FIFO cap on `Device.pending_arp` |
| DHCP pending offer TTL | `120` ticks | `engine.rs` | Anti-collision reservation between `DHCP-OFFR` and `DHCP-REQ` |
| Cloud return-route TTL | `2400` ticks | `engine.rs` | Lifetime of learned `Cloud` WAN return entries |
| Terminal scrollback cap | `200` lines | `device.rs` | FIFO cap on `Device.terminal_lines` |
| Ephemeral L4 port pool | `49152..=65500` | `engine.rs` | Rotating client source port range for synthetic `TrafficPacket`s |

### 1.4 Link Latency & `InFlightFrame` Interpolation

When a device transmits an `EthernetFrame` out a port (`enqueue_frame_on_port_with_visual`), the engine checks:
1. Port is `admin_up` and attached to a `Link`.
2. `link_health(link_id)` is `LinkHealth::Ok` (carrier `up`, no optical/InfiniBand `MediaMismatch`, not `ExceedsMaxReach`). See [02 — Hardware, Cables & Power](./02-hardware-cables-and-power-catalog.md) for cable specs.
3. Bandwidth saturation (for weighted `TrafficPacket`s) and per-direction `max_in_flight` frame cap.

If accepted, `sim-core` pushes an `InFlightFrame`:
- `depart_tick = now`
- `arrive_tick = now + link.latency_ticks.max(1)`
- Default wire latencies by cable type: **Orange Fiber** `3t` (100G), **Violet DAC** `4t` (25G), **Yellow Cat6A** `7t` (10G), **Cyan Cat6** `12t` (1G), **Red WAN** `16t` (10G), **Green Cat5e** `18t` (100M). Users can also override `latency_ticks` per link in the Inspector.
- Smooth 60 FPS canvas animation uses `InFlightFrame::progress(current_tick, sub_tick_alpha)`:
  $$\text{progress} = \operatorname{clamp}\!\left(\frac{(\text{current\_tick} - \text{depart\_tick}) + \alpha}{\max(\text{arrive\_tick} - \text{depart\_tick},\, 1)},\; 0.0,\; 1.0\right)$$
  where $\alpha \in [0, 1]$ is the fractional tick accumulator while playing (`0.0` while paused).

### 1.5 Frame & Packet Hierarchy (`packet.rs`)

```text
EthernetFrame { id, src_mac, dst_mac, vlan_tag: Option<u16>, encrypted: bool, ethertype, payload }
├── EtherType::Arp  ──► L2Payload::Arp(ArpPacket { op: Request|Reply, sender_mac, sender_ip, target_mac, target_ip })
└── EtherType::Ipv4 ──► L2Payload::Ipv4(Ipv4Packet { src_ip, dst_ip, ttl, protocol: Icmp|Udp|Tcp|Ospf, payload })
                        ├── L3Payload::Icmp(IcmpPacket { kind: EchoRequest|EchoReply|TimeExceeded|DestinationUnreachable{reason}, ... })
                        ├── L3Payload::Dhcp(DhcpPacket { op: Discover|Offer|Request|Ack, client_mac, offered_ip, subnet_mask, gateway, dns_server, server_ip, ... })
                        ├── L3Payload::Dns(DnsPacket { id, kind: Query{name}|Response{name, ip}, origin_node, is_nslookup })
                        ├── L3Payload::Traffic(TrafficPacket { flow_id, kind, is_reply, src_port, dst_port, mbps_weight, origin_node, sequence })
                        └── L3Payload::Ospf(OspfPacket { area, router_id, origin_node })
```

### 1.6 All 11 `PacketVisualKind` Variants, Protocol Labels & Canvas Shapes

When `frame.encrypted == true`, `EthernetFrame::visual_kind()` always returns `PacketVisualKind::Vpn` and `protocol_label()` always returns `"VPN-ENC"`, overriding the encapsulated inner payload's appearance until decryption at the peer gateway.

| # | `PacketVisualKind` | Wire `protocol_label()` / Event Labels | Canvas Pill Tag | Canvas Shape & Color (`theme.rs` / `canvas.rs`) | Packet Legend Name |
|---|---|---|---|---|---|
| 1 | `IcmpRequest` | `ICMP-REQ`, `TRACEROUTE` (when `is_traceroute`) | `ICMP` | Blue glowing orb (`#3B82F6`) | `ICMP Request / Trace` |
| 2 | `IcmpReply` | `ICMP-REP` | `REPLY` | Green glowing orb (`#22C55E`) | `ICMP Echo Reply` |
| 3 | `Arp` | `ARP-REQ`, `ARP-REP` | `ARP` | Yellow glowing orb (`#FACC15`) | `ARP Request / Reply` |
| 4 | `ErrorOrDrop` | `ICMP-TTL`, `ICMP-UNR`, plus drop/block/timeout/power/WAN-down events | `ERR` | Red glowing orb (`#EF4444`) & drop pills | `Dropped / Error / TTL` |
| 5 | `Service` | `DHCP-DISC`, `DHCP-OFFR`, `DHCP-REQ`, `DHCP-ACK`, `DNS-QRY`, `DNS-RES`, `WAN-FO`, `BGP-WAN` | `DHCP` / `DNS` / `SVC` | Teal glowing orb (`#14B8A6`) | `DHCP / DNS Service` |
| 6 | `Http` | `HTTP`, `HTTP-REP` (when `is_reply`) | `HTTP` | Cyan ringed orb (`#38BDF8`) | `HTTP Web` |
| 7 | `Video` | `VIDEO` | `VID` | Teal diamond + diamond trail (`#14B8A6`) | `Video Stream` |
| 8 | `Backup` | `BACKUP` (`BulkBackup`), `AI-SYNC` (`AiClusterSync`) | `BKP` / `AI` | Violet rounded square block + square trail (`#A78BFA`) | `Bulk Backup / AI Sync` |
| 9 | `Ddos` | `DDOS` | `DDOS` | Crimson pulsing/rotating spiky star + outer ring (`#F43F5E`) | `DDoS Flood` |
| 10 | `Ospf` | `OSPF-HELLO` (wire), `OSPF` (convergence event) | `OSPF` | Emerald pulsing ringed orb (`#34D399`) + double-ring convergence ripple | `OSPF Routing` |
| 11 | `Vpn` | `VPN-ENC` | `VPN-ENC` | Violet hexagonal shield with diamond core + diamond trail (`#A78BFA`) | `VPN Encrypted` |

Every logged `SimEvent` carries one of 9 `SimAction` values: `Generated`, `Forwarded`, `Flooded`, `Learned`, `ArpResolved`, `Delivered`, `Dropped`, `Blocked`, or `TimedOut`.

### 1.7 `Reset Sim` (`R`) — What Gets Cleared vs. Preserved

Triggering **Reset Sim** (`R` shortcut or menu **Reset Sim (R)**) calls `Simulation::reset_runtime_state()` and zeroes `tick_accumulator`, **keeping your topology, cables, racks, static IPs, static routes, firewall/NAT/LB/OSPF/WAN/VPN/DHCP/DNS configs, flows, automation rules, and current Play/Pause toggle intact**, while resetting all transient runtime state:

- **Global runtime state cleared:** `current_tick = 0`, `in_flight`, `events`, `syslog`, `visual_drops`, `visual_ripples`, `active_storm_loops`, `storm_switch_visits`, `storm_packet_counts`, `link_bw_entries`, `ambient_packets`, `flow_last_tick`, `lb_sessions`, `nat_sessions`, `pf_reverse_sessions`, `cloud_return_routes`, `ats_active_feed`, `ups_low_warned`, `link_fault_state`, `ddos_seen_ticks`, `forced_wan_backup`, `syslog_debounce`, `dhcp_pending_offers`, and sequence counters (`next_syslog_id = 1`, `next_traffic_seq = 1`, `next_ephemeral_port = 49152`).
- **Per-link telemetry cleared:** `current_mbps = 0.0`, `utilization_pct = 0.0`, `saturated_drops = 0`.
- **Per-device runtime cleared (`Device::reset_runtime_state`):** `mac_table`, `arp_cache`, `pending_arp`, `pending_dns_pings`, `routing_table.ospf_routes`, `routing_table.vpn_routes`, `wan_failover.active_path`, main & per-VLAN DHCP `leases`, `lb_config` health/counters/`rr_cursor`, STP root/roles, DHCP-leased client `ip`/`subnet_mask`/`default_gateway`/`dns_server_ip` (restoring any static gateway/DNS), port `last_activity_tick` and DHCP handshake flags, breaker `tripped` flags (main + all 6 branch circuits), and UPS `battery_pct` restored to `100.0%`.
- **VPN & Automation runtime cleared:** `vpn_tunnels[*].active = false`; `automation_rules[*].last_fired_tick = None` and `fire_count = 0`.
- **Immediate silent recompute:** Calls `recompute_power_grid_internal(false, false)` so power states, STP roles, LB health, OSPF routes, WAN active paths, and VPN active tunnels are immediately up to date at tick 0 without spamming logs or triggering DHCP yet.
- **Note:** Device mini-terminal scrollback (`terminal_lines`) is *not* wiped by `Reset Sim`; type `clear` in a device's terminal to clear it.

---

## 2. Layer 2 Switching, MAC Learning, 802.1Q VLANs & Safe STP

Ten hardware types operate as transparent Layer 2 switches (`NodeKind::is_layer2_switch() == true`):
`Switch`, `CoreSwitch`, `PoeSwitch`, `PoeCoreSwitch`, `PoeInjector`, `PatchPanel`, `AggregationSwitch`, `SanSwitch`, `InfinibandSwitch`, and `MediaConverter`.
*(Note: `ModularCoreSwitch` is a Layer 3 core distribution switch with `is_router_like() == true` and `is_layer2_switch() == false`.)*

### 2.1 `MacTable` (CAM), Learning, Forwarding, Flooding & Invalidation

Every switch maintains a `MacTable` backed by `BTreeMap<(u16, MacAddr), MacEntry { port_id, learned_tick }>`, implementing **Independent VLAN Learning (IVL)** keyed by `(vlan_id, MacAddr)`:

1. **STP Blocking Gate:** If the ingress port has `stp_role == PortStpRole::Blocking`, the frame is silently discarded immediately—blocking ports **never** learn MACs or forward frames.
2. **Ingress 802.1Q Classification:** Resolves `vlan_id` (see §2.2) or drops mismatched frames.
3. **Loop/Storm Guard:** Checks `(node_id, frame.id, vlan_id)` revisit count (see §2.4).
4. **Source MAC Learning (`MacTable::learn`):**
   - Ignores `FF:FF:FF:FF:FF:FF` (`MacAddr::BROADCAST`) and `00:00:00:00:00:00` (`MacAddr::ZERO`).
   - Inserts or updates `(vlan_id, src_mac) -> (in_port, current_tick)`. Emits `SimAction::Learned` (`"Learned MAC <mac> (VLAN <vid>) on <port>"`) whenever an entry is newly learned or moves to a different port.
5. **Unicast Lookup (`MacTable::lookup`):**
   - If `dst_mac` is unicast and present in `(vlan_id, dst_mac) -> out_port`:
     - If `out_port == in_port`: filtered and dropped (`"Destination MAC is on ingress port (filtered)"`).
     - If `out_port` is STP `Blocking`: silently dropped.
     - Otherwise applies egress VLAN tagging/untagging (`prepare_switch_egress_frame`) and forwards (`SimAction::Forwarded`).
6. **Broadcast & Unknown-Unicast Flooding:**
   - If `dst_mac` is broadcast OR absent from `(vlan_id, dst_mac)`, floods out every other port satisfying `p.id != in_port && p.admin_up && p.link_id.is_some() && !p.stp_role.is_blocking() && p.vlan_mode.allows_vlan(vlan_id)`.
   - If zero ports qualify, drops with `"No other connected ports in VLAN <vid> to flood"`.
7. **CAM Table Invalidation & Flush Triggers:**
   - **Per-port purge (`remove_port`):** cable unplugged (`disconnect_link`), port toggled administratively down in Inspector, or port `vlan_mode` changed in Inspector.
   - **MAC removal on device deletion:** `remove_device()` scrubs the deleted device's MACs from all switches' `mac_table`s.
   - **STP TCN (Topology Change Notification) flush:** whenever STP changes a switch's `stp_root_bridge` or any port's blocking state, `recompute_stp_internal` BFS-flushes `mac_table` across the entire affected L2 switch fabric.
   - **Power loss / Reset Sim / Playbooks:** losing power clears volatile `mac_table`; `Reset Sim`, `QuickFix::EnableStpOnSwitches`, and `IsolateCamerasVlan20` flush affected CAM tables.

### 2.2 802.1Q VLANs: Access vs. Trunk Modes & Tagging Rules

Each switch port (and each port on VLAN-sub-interface-capable L3 devices) stores `vlan_mode: PortVlanMode`:

| Mode | Representation | Default / Meaning | Short Badge |
|---|---|---|---|
| **Access** | `PortVlanMode::Access(u16)` | Default on every new port is **`Access(1)`**. Carries a single untagged VLAN. | `V1`, `V10`, `V20`, ... |
| **Trunk** | `PortVlanMode::Trunk { native: u16, allowed: Vec<u16> }` | Carries multiple 802.1Q tagged VLANs plus one untagged `native` VLAN. Empty `allowed` means **allow all VLANs** (`PortVlanMode::trunk_all()` sets `native: 1, allowed: []`). | `TRK` |

**Built-In Inspector VLAN Dropdown Presets** (`inspector.rs` & `PortVlanMode::display_label`):
- `VLAN 1 (Default)` → `Access(1)`
- `VLAN 10 (Staff)` → `Access(10)`
- `VLAN 20 (Cameras)` → `Access(20)`
- `VLAN 30 (Guest)` → `Access(30)`
- `VLAN 99 (Mgmt)` → `Access(99)`
- `Trunk (All)` → `Trunk { native: 1, allowed: [] }`

*(Note: `sim-core` and saved `.json` topologies also support arbitrary VLAN IDs `1..=4094` and restricted trunk allow-lists such as `Trunk { native: 1, allowed: [10, 20] }`, displayed as `Trunk (10,20)`.)*

**Exact 802.1Q Ingress & Egress Rules (`handle_switch_ingress` & `prepare_switch_egress_frame`):**

| Direction | Port Mode | Incoming / Internal State | Exact Engine Behavior |
|---|---|---|---|
| **Ingress** | `Access(v)` | `frame.vlan_tag == None` or `Some(v)` | Accepted and classified into internal `vlan_id = v`. |
| **Ingress** | `Access(v)` | `frame.vlan_tag == Some(tag)` where `tag != v` | **DROPPED:** `"802.1Q VLAN mismatch: tagged VLAN <tag> rejected on Access port (VLAN <v>)"`. |
| **Ingress** | `Trunk { native, allowed }` | `vid = frame.vlan_tag.unwrap_or(native)` | If `allows_vlan(vid)` is true (`allowed.is_empty() \|\| allowed.contains(&vid)`), accepted as `vlan_id = vid`; else **DROPPED:** `"VLAN <vid> not allowed on Trunk port <name>"`. |
| **Egress** | `Access(v)` | Internal `vlan_id == v` | **Strips tag** (`out.vlan_tag = None`) and transmits untagged. (Filtered/dropped if `vlan_id != v`.) |
| **Egress** | `Trunk { native, allowed }` | Internal `vlan_id` allowed | If `vlan_id == native`: transmits **untagged** (`out.vlan_tag = None`). If `vlan_id != native`: transmits **tagged** (`out.vlan_tag = Some(vlan_id)`). (Filtered/dropped if not in `allowed`.) |

> **Live UI Sync:** Changing a port's `vlan_mode` dropdown on *any* switch or router in the Inspector immediately purges that port's CAM entries and runs `recompute_ospf()`, `recompute_wan_failover()`, `recompute_vpn_tunnels()`, and `probe_lb_health()`.

### 2.3 Router-on-a-Stick (`VlanSubInterface`) & Inter-VLAN Routing

- **Eligible Devices (`Device::supports_vlan_subinterfaces()`):** **`Router`**, **`Firewall`**, and **`ModularCoreSwitch`**.
- **Data Model:** `Port.sub_interfaces: Vec<VlanSubInterface>`, where each sub-interface holds `vlan_id: u16` (`1..=4094`), `ip: Ipv4Addr`, `subnet_mask: Ipv4Addr`, and optional `dhcp_pool: Option<DhcpServerConfig>`.
- **What `+ Add VLAN Gateway` (`Simulation::add_vlan_gateway`) Does:**
  1. Available in the Inspector card **VLAN GATEWAYS (ROUTER-ON-A-STICK)** with presets `VLAN 10 (Staff)` (`192.168.10.1/24`), `VLAN 20 (Cameras)` (`192.168.20.1/24`), `VLAN 30 (Guest)` (`192.168.30.1/24`), `VLAN 99 (Mgmt)` (`192.168.99.1/24`) and a **`+ DHCP Pool`** checkbox.
  2. Automatically switches the selected router port to **`Trunk (All)`** (`PortVlanMode::trunk_all()`).
  3. Creates or updates sub-interface `<port>.<vlan_id>` (e.g. `eth0.10`). If **`+ DHCP Pool`** is checked, attaches a `/24` pool (`.100–.200`) with `gateway = Some(gateway_ip)` and `dns_server = Some(gateway_ip)` (if DNS server is enabled on the router); updating an existing sub-interface with the same IP/mask preserves active leases.
  4. Immediately calls `recompute_ospf()`, `recompute_vpn_tunnels()`, and `probe_lb_health()`.
- **Router Ingress Demultiplexing (`handle_l3_ingress`):**
  - **Tagged frame (`vlan_tag: Some(vid)`):** Must match `port.sub_interface(vid)` (labeled `<port>.<vid>`). If no matching sub-interface exists, **DROPPED:** `"Dropped 802.1Q VLAN <vid> frame: no VLAN <vid> sub-interface on <port>"`.
  - **Untagged frame (`vlan_tag: None`):** Binds to physical `port.ip` if configured; otherwise falls back to `port.sub_interface(native_vid)` (where `native_vid` is the port's trunk `native` or access VLAN).

#### Step-by-Step Inter-VLAN Routing Walkthrough (VLAN 10 → VLAN 20)

Suppose `PC-1` (`192.168.10.10/24`, GW `192.168.10.1`) is on `SW-1:fa0/1` (`Access(10)`), `CAM-1` (`192.168.20.10/24`, GW `192.168.20.1`) is on `SW-1:fa0/2` (`Access(20)`), and `SW-1:fa0/3` (`Trunk (All)`) connects to `RTR-1:eth0` (which has sub-interfaces `eth0.10 = 192.168.10.1/24` and `eth0.20 = 192.168.20.1/24`):

1. **Subnet Check (`PC-1`):** `192.168.20.10` is NOT in `192.168.10.0/24` → `PC-1` routes to default gateway `192.168.10.1` and ARPs for it (untagged).
2. **Switch Ingress & Trunk Tagging (`SW-1`):** `SW-1` classifies the frame from `fa0/1` into **VLAN 10**, learns `(10, PC-1 MAC) -> fa0/1`, floods ONLY to VLAN 10-eligible ports (`fa0/3` Trunk—never `fa0/2`!), and adds **`vlan_tag = Some(10)`** on egress out `fa0/3`.
3. **Router Sub-Interface ARP & Ingress (`RTR-1`):** `eth0.10` receives tagged VLAN 10 ARP, replies with `eth0`'s MAC and `vlan_tag = Some(10)`. `PC-1` then sends `ICMP-REQ` (`192.168.10.10 -> 192.168.20.10`, `ttl=64`) to `RTR-1`.
4. **L3 Routing & Tag Swap (`RTR-1`):** `RTR-1` decrements `ttl` (`64 -> 63`), matches directly connected sub-interface **`eth0.20`** (`192.168.20.0/24`), ARPs for `192.168.20.10` with **`vlan_tag = Some(20)`**, and transmits the `ICMP-REQ` back out `eth0` tagged with **`vlan_tag = Some(20)`**.
5. **Switch Egress Untagging (`SW-1` → `CAM-1`):** `SW-1` receives `Some(20)` on Trunk `fa0/3`, looks up `(20, CAM-1 MAC) -> fa0/2`, **strips the 802.1Q tag** (`vlan_tag = None`) on egress out `Access(20)` port `fa0/2`, and delivers the frame to `CAM-1`. The `ICMP-REP` reverses the exact path (`VLAN 20 -> RTR-1 -> VLAN 10`).

### 2.4 Safe STP & Broadcast-Storm Protection

Packet Forge implements **Safe STP** so connecting switches in a ring without STP vividly demonstrates broadcast storms *without* freezing the simulator or overflowing memory:

1. **Unblocked Loop Detection (`recompute_stp_internal` Step B):**
   - Evaluates the graph of all powered L2 switches connected by healthy, admin-up, non-blocking switch-to-switch links.
   - Any edge $e = (u, v)$ where $u$ can still reach $v$ in $G \setminus \{e\}$ is classified as part of an active loop and recorded in `Simulation.active_storm_loops: Vec<StormLoopInfo { switch_nodes, loop_links, detected_tick }>`.
   - Raises a **critical** `SimFault` (`is_critical: true`) titled `"Switch loop / broadcast storm detected between <SW-A> and <SW-B>"`, logs a `CRIT` `STP` syslog, and attaches one-click **`QuickFix::EnableStpOnSwitches { nodes }`**.
2. **Runtime Capped Visual Burst (`handle_switch_ingress` Step 1):**
   - Every switch tracks visits per `(node_id, frame.id, vlan_id)` in `storm_switch_visits` and global storm count per `(frame.id, vlan_id)` in `storm_packet_counts`.
   - On the first revisit (`prev_visits == 1`) while `storm_count <= MAX_STORM_FRAMES_PER_PACKET` (`6`): emits a red `Dropped` event with `QuickFix::EnableStpOnSwitches`, pulses a red `ErrorOrDrop` ripple, and—if `storm_count <= 2 && in_flight.len() < 32`—transmits at most **1** red `ErrorOrDrop` visual burst frame along a loop link before halting further replication. FPS stays locked and smooth!
3. **Deterministic IEEE 802.1D Election (`recompute_stp_internal` Step A):**
   - Operates on each connected component of powered switches with **`stp_enabled == true`** (both ends of a switch-to-switch link must have STP enabled to participate).
   - **Root Bridge Election:** Deterministic minimum of **`(stp_priority, NodeId)`**. Default `stp_priority = 32768`; Inspector presets offer `4096 (Prefer Root)`, `16384`, `32768 (Default)`, `49152`, and `61440 (Backup)`.
   - **Shortest-Path Tree:** Deterministic Dijkstra from Root Bridge using edge cost **`link.latency_ticks.max(1)`** (preferring faster cables like Fiber `3t` or Cat6A `7t` over Cat6 `12t`). Ties break by `(parent.stp_priority, parent.NodeId, link_id)`.
   - **Port Roles (`PortStpRole`):**

| `PortStpRole` | Inspector / Canvas Badge | Assigned To | Forwarding / Learning? |
|---|---|---|---|
| `Root` | `ROOT` | Each non-root switch's single best uplink port toward the Root Bridge | Yes |
| `Designated` | `DESG` | Root-side port of every tree link, better-ranked end of non-tree links (lowest `(dist_to_root, stp_priority, NodeId)`), and all connected edge ports (hosts/routers/non-STP switches) | Yes |
| `Blocking` | `BLK` | Worse-ranked end of every redundant non-tree switch-to-switch link | **NO** (blocks ingress & egress; never learns MACs) |
| `Forwarding` | `FWD` | Default on non-STP switches or disconnected ports | Yes |

4. **Automatic Failover & MAC Flush:**
   - Cutting a primary trunk, toggling a port down, exceeding cable reach, or losing power on a switch triggers `recompute_power_grid()` → `recompute_stp_internal()`.
   - STP immediately re-elects Root/Designated/Blocking roles, unblocks the standby `BLK` port (`STP` syslog: `"STP unblocked port <port> (now <ROLE>)"`), runs **TCN MAC Flush** across the affected switch component, and immediately reconverges **OSPF**, **WAN Failover**, **VPN**, and **Load Balancer health**!

---

## 3. Layer 3 IPv4 Routing, ARP, ICMP, Ping & Traceroute

### 3.1 Bitwise Subnet Masking & Local vs. Gateway Decision

`Ipv4Addr` implements exact 32-bit bitwise arithmetic (`crates/sim-core/src/types.rs`):
- **Subnet match:** `a.in_same_subnet(b, mask)` evaluates `(a.to_u32() & mask.to_u32()) == (b.to_u32() & mask.to_u32())`.
- **Network address:** `ip.network_addr(mask)` computes `ip & mask`.
- **Mask validation:** `is_valid_subnet_mask()` verifies contiguous leading 1-bits via `let inv = !v; (inv & inv.wrapping_add(1)) == 0`.
- **Local vs. Remote decision:** If `dst_ip` matches any local interface/sub-interface subnet, `next_hop = dst_ip` (direct L2 delivery on that subnet). Otherwise, `resolve_route` selects a router/gateway `next_hop` and ARPs for the gateway's MAC while keeping `ipv4.dst_ip = dst_ip`.

### 3.2 ARP Request, Reply, Caching & Packet Queueing

- **`ArpCache` (`tables.rs`):** Maps `Ipv4Addr -> ArpEntry { mac, learned_tick, expires_tick }` with `DEFAULT_TTL_TICKS = 1200`. Expired automatically every tick in `step()` (`expires_tick <= now`).
- **Opportunistic Learning (`handle_arp_packet`):** Learns `(arp.sender_ip -> arp.sender_mac)` on every `ArpOp::Reply`, whenever the receiving device owns `arp.target_ip`, or whenever `arp.sender_ip` is in the ingress interface's subnet.
- **Who Replies to `ARP-REQ` (`owns_target`):**
  1. Any L3 device whose ingress interface or matching VLAN sub-interface has `iface_ip == Some(arp.target_ip)`.
  2. A `LoadBalancer` matching `lb_config.vip == Some(arp.target_ip)` or any own port IP.
  3. A router-like device with `nat_enabled == true` receiving on its active WAN port for its `wan_ip_for_nat` (including auto-synthesized `203.0.113.x` WAN IPs).
  4. `NodeKind::Cloud` responding for `8.8.8.8` (or any configured Cloud port IP).
  5. An OSPF-enabled router receiving on an unnumbered port (`iface_ip.is_none()`) when it owns `arp.target_ip` on another interface.
- **ARP Miss Queueing (`transmit_ipv4_on_port_internal`):**
  - Pushes a `PendingArpPacket` (capped at `64` per device, FIFO eviction) with `timeout_tick = now + ARP_TIMEOUT_TICKS` (**`110` ticks**).
  - Deduplicates recurring `TrafficFlow` packets already queued for the same `(next_hop, vlan_tag, flow_id)`, and suppresses duplicate `ARP-REQ` broadcasts if another packet is already waiting on `(next_hop, vlan_tag)`.
  - Broadcasts `ARP-REQ` (`dst_mac = FF:FF:FF:FF:FF:FF`, `target_mac = 00:00:00:00:00:00`, preserving `vlan_tag`).
  - **On `ARP-REP`:** Emits `SimAction::ArpResolved` + yellow ripple, then `flush_pending_arp()` transmits all queued packets matching `(resolved_ip, effective_vlan)`.
  - **On Timeout (110 ticks):** Emits `SimAction::TimedOut` (`ARP-REQ`, red), shows drop badge `"ARP timeout waiting for <next_hop>"`, and appends `"Request timed out (ARP timeout waiting for <next_hop>)"` to the device's mini-terminal.

### 3.3 Exact Route Lookup Precedence (`resolve_route`)

Every outbound or forwarded IPv4 packet traverses `Simulation::resolve_route(node_id, dst_ip)` in this exact order:

```mermaid
flowchart TD
    A["1. Directly Connected Subnets (physical + VLAN sub-interfaces; skips standby WAN)"] -->|Miss| B
    B["2. Routing Table: Static + VPN + OSPF (LPM -> lowest metric -> Static > Vpn > Ospf)"] -->|Miss| C
    C["3. Host Default Gateway (dev.default_gateway via matching local subnet)"] -->|Miss| D
    D["3.5. Primary / Backup WAN Failover 0.0.0.0/0 (returns NoRoute if active_path == Down)"] -->|Not Configured| E
    E["4a. 1-Click NAT Auto-WAN Default Route (router-like + nat_enabled -> resolve_wan_port)"] -->|Miss| F
    F["4b. Internet / Cloud Return Path (cloud_return_routes -> first healthy up port)"] -->|Miss| G["NoRoute (Drop + SetDefaultGateway QuickFix if LAN router exists)"]
```

**Tie-breaking & Resolution Notes inside `resolve_route` & `RoutingTable::lookup` (`tables.rs:170-182`, `engine.rs:10570-10774`):**
1. **Longest prefix length** (`mask.mask_prefix_len()`, e.g. `/24` beats `/16` beats `/0`).
2. **Lowest metric** (`route.metric` — Inspector `+ Add Static Route` defaults to `metric = 10` and `out_port = None` resolved via `find_interface_for_subnet(next_hop)`; VPN routes use `metric = 1`; OSPF routes use cumulative latency ticks).
3. **Origin preference rank (`RouteOrigin::preference_rank`):** `Static (3) > Vpn (2) > Ospf (1) > WanFailover (0)`.
4. **Static default override:** When `wan_failover` is configured on a device, any static `0.0.0.0/0` route is skipped at Step 2 so WAN Failover owns default routing at Step 3.5.

### 3.4 ICMP, Ping, TTL Decrement & Traceroute

- **End-device forwarding check:** Devices with `!kind.is_router_like()` drop any IPv4 packet not addressed to their own IP (`"Packet not addressed to this host (forwarding disabled)"`).
- **Loopback Ping:** Pinging any IP owned by the source device succeeds instantaneously in `0 ticks` on `"lo0"` (`"64 bytes from <ip>: icmp_seq=<seq> ttl=64 time=0 ticks (loopback)"`).
- **Standard Ping (`send_ping`):** Sends `IcmpKind::EchoRequest` with `ttl = 64`, `identifier = src_node.0 as u16`, incrementing `sequence` (`>= 1`), and `sent_tick = current_tick`. Destination replies with `IcmpKind::EchoReply` (`ttl = 64`). Origin prints `"64 bytes from <ip>: icmp_seq=<seq> ttl=<ttl> time=<rtt> ticks"`.
- **TTL Decrement & `ICMP-TTL` (`handle_ipv4_packet`):**
  - Before forwarding an IPv4 packet, a router checks `if ip_pkt.ttl <= 1`: drops it with `"TTL expired (0)"`.
  - If the expired packet was an `IcmpKind::EchoRequest`, the router generates `IcmpKind::TimeExceeded` (`ICMP-TTL`, `ttl = 64`) from its ingress interface IP (or primary IP) back to `ip_pkt.src_ip`, carrying the original `identifier`, `sequence`, `sent_ttl`, `sent_tick`, `is_traceroute`, and `traceroute_target`.
  - Otherwise, the router decrements `ip_pkt.ttl -= 1` and forwards normally.
- **Traceroute Hop Probing (`send_traceroute`, `MAX_TRACEROUTE_HOPS = 12`):**
  1. Prints `"traceroute to <dst_ip>, 12 hops max"` and sends `EchoRequest` with **`ttl = 1`**, `is_traceroute = true` (wire label `TRACEROUTE`).
  2. When hop $k$'s router replies with `ICMP-TTL` (`TimeExceeded`), the origin prints `" {k:>2}  <router_ip>  <rtt> ticks"` and automatically dispatches the next probe with `ttl = k + 1` (while `next_ttl <= 12`).
  3. When the destination answers with `ICMP-REP` (`EchoReply`), the origin prints `" {k:>2}  <dst_ip>  <rtt> ticks [destination reached]"` and stops.

### 3.5 How `Internet / Cloud` (`NodeKind::Cloud`) Behaves

- **Always energized:** `is_powered()` is always `true` (`0W` draw; needs no power cord). Spawns with 2 ports (`wan0`, `wan1`) and default IP **`8.8.8.8/24`** on `wan0`.
- **Public IP responses:** Answers ARP for `8.8.8.8` (plus any custom IP configured on its ports) and handles local delivery for `8.8.8.8` or any own IP—replying to ICMP pings (`ICMP-REP`), HTTP traffic (`HTTP-REP`), etc.
- **Dynamic return routing (`cloud_return_routes`):** Whenever *any* IPv4 packet arrives at `Cloud`, it learns `arp_cache[src_ip] = in_src_mac` and stores `(cloud_id, src_ip) -> (in_port, in_src_mac, in_vlan_tag, current_tick)` (TTL **`2400` ticks**, automatically pruned on link disconnect or WAN failover transitions). This allows `Cloud` to reply seamlessly to NAT-masqueraded WAN IPs (including synthetic `203.0.113.x`) without manual static routes.
- **VPN transit:** Encrypted `VPN-ENC` frames arriving at `Cloud` are forwarded transparently across its links toward the peer VPN endpoint via `find_vpn_target_endpoint()` and `transmit_vpn_frame()` (decrementing TTL without decrypting).

---

## 4. Core Network Services: DHCP (4-Step DORA) & DNS

### 4.1 DHCPv4 — Eligible Hardware & Exact 4-Step DORA Flow

- **Eligible DHCP Servers (`Device::supports_dhcp_server()`):** `Router`, `Firewall`, `ModularCoreSwitch`, `WlanController`, and `Server` with role `Dns`, `Generic`, or `App` (not `Web`, `Database`, or `Hypervisor`).
- **Default Client Mode:** End devices (`is_end_device()`) spawn with `dhcp_client = true` on all data ports matching `Port::is_dhcp_eligible_port_name()` (excludes `fc*`, `sas*`, `tty*`, `kvm*`, `pps*`, `fxo*`, `aux*`, `rf*`).

```mermaid
sequenceDiagram
    participant C as Client (dhcp_client=true)
    participant S as DHCP Server (Router / FW / Core / DNS-SRV / WLC)
    C->>S: 1. DHCP-DISC (Broadcast FF:FF:FF:FF:FF:FF | 0.0.0.0 -> 255.255.255.255, UDP)
    Note over S: allocate_dhcp_ip() + reserve 120t in dhcp_pending_offers
    S->>C: 2. DHCP-OFFR (Unicast client_mac | server_ip -> offered_ip, mask, gw, dns)
    C->>S: 3. DHCP-REQ (Broadcast FF:FF:FF:FF:FF:FF | 0.0.0.0 -> 255.255.255.255, requested_ip)
    Note over S: Re-validate pool & conflicts -> commit leases[client_mac] = ip
    S->>C: 4. DHCP-ACK (Unicast client_mac | server_ip -> leased_ip, mask, gw, dns)
    Note over C: Bind IP/mask/gw/dns + Teal ripple + DHCP INFO syslog
```

**All 5 Client DHCP Triggers:**
1. **Cable link-up:** `connect_ports_with_color()` and `set_link_color()` (when link becomes `LinkHealth::Ok`) call `try_auto_dhcp_on_port()` on unconfigured `dhcp_client` ports.
2. **Power-on:** Transitioning from unpowered → powered inside `recompute_power_grid_internal()` calls `try_auto_dhcp_for_device()`.
3. **Inspector `Renew Lease` button:** Calls `Simulation::renew_dhcp(node_id)` (sets `dhcp_client = true`, `dhcp_renewing = true`, sends `DHCP-DISC`, and auto-plays simulation).
4. **`QuickFix::EnableDhcpOnRouter`:** Enables DHCP on the router (assigning `192.168.1.1/24` if the router had no IP yet) and automatically triggers `renew_dhcp()` on every L2-reachable unconfigured powered `dhcp_client` endpoint.
5. **1-Click Playbooks:** `ConfigureLanDhcpDns` and `IsolateCamerasVlan20` enable DHCP pools and automatically call `renew_dhcp()` on eligible clients.

**Pool Allocation & Conflict Avoidance (`allocate_dhcp_ip`):**
- Default pool via `DhcpServerConfig::default_for_lan`: **`.100` through `.200`** on the gateway's `/24`.
- Reuses a client MAC's existing entry in `cfg.leases` if still within `[pool_start..=pool_end]` and conflict-free.
- Otherwise scans `pool_start..=pool_end` and skips:
  - Every static/assigned port IP on *any* other device in the topology
  - Every VLAN sub-interface IP and every Load Balancer VIP
  - The server's own interface IPs and configured `cfg.gateway`
  - Active leases held by other MACs (`cfg.leases`)
  - Non-expired `dhcp_pending_offers` reservations (`120`-tick TTL) held by other MACs—preventing duplicate offers when multiple PCs boot simultaneously!
  - Subnet network and broadcast addresses (for masks narrower than `/31`)
- If no IP is free, the server drops the Discover with `"DHCP pool exhausted — no free IPv4 addresses available"`.

**Per-VLAN DHCP Pools (`VlanSubInterface.dhcp_pool`):**
- On `DHCP-DISC` / `DHCP-REQ` arrival with `vlan_tag == Some(vid)`, the server looks up `port.sub_interface(vid).dhcp_pool` (and preserves `vlan_tag` on `DHCP-OFFR` and `DHCP-ACK`).
- If the frame arrived untagged on a port with `port.ip.is_none()` and no main `dhcp_server` enabled, it falls back to `port.sub_interface(native_vid).dhcp_pool`.

**Static IP Override & Serialization / Undo Lease Hygiene:**
- Typing any IP or mask into a port's Inspector fields (or calling `Port::set_static_ip`) immediately flips **`dhcp_client = false`** and clears DHCP handshake flags so dynamic leases never overwrite static configs.
- `DhcpServerConfig.leases`, `dhcp_leased_gateway`, and `dhcp_leased_dns` are `#[serde(skip)]` and ignored by `PartialEq` / `TopologySnapshot::topology_eq()`, so live DHCP leases never pollute Undo/Redo history.
- **`sanitize_device_for_serialization()`** runs on every `export_json()` (file save / custom template) and `copy_selection_options()` (`Ctrl+C`): it strips ephemeral `ip`/`subnet_mask` from `dhcp_client == true` ports, restores `default_gateway = dev.static_default_gateway()` and `dns_server_ip = dev.static_dns_server_ip()`, and clears `arp_cache`, `mac_table`, and `leases`. Saved `.json` files and pasted clones therefore never convert temporary DHCP leases into permanent static configuration.

### 4.2 Local DNS Resolution (`DNS-QRY` → `DNS-RES`)

- **Eligible DNS Servers (`Device::supports_dns_server()`):** `Router`, `Firewall`, `ModularCoreSwitch`, and `Server` with role `Dns`, `Generic`, or `App`.
- **Configuration (`DnsServerConfig`):**
  - `enabled: bool` (default `false`)
  - `auto_register_lan: bool` (default **`true`**)
  - `records: Vec<DnsRecord { hostname, ip }>` (custom static A-records)
- **DNS Server Discovery & Fallback (`dispatch_dns_query`):**
  1. Uses the client's explicit `dev.dns_server_ip` (static or DHCP-leased).
  2. **Automatic Gateway Fallback:** If `dns_server_ip` is `None`, checks `dev.default_gateway`—if a powered device owning that gateway IP has `dns_server.enabled == true`, queries that gateway automatically.
  3. If neither exists, drops with `"No DNS server configured on '<name>' — set a DNS Server IP or enable DNS on your router"` (and offers `QuickFix::SetDefaultGateway` if `default_gateway` was missing and a LAN router exists).
  4. **Loopback optimization:** If the querying device itself owns `dns_ip`, resolves locally on `"lo0"` without sending wire frames.
- **Exact Name Resolution Order (`resolve_dns_name`):**
  - Normalization (`normalize_dns_label`): trims whitespace and trailing `.`, lowercases, and strips optional **`.lan`** or **`.local`** suffix.
  1. **Custom `DnsRecord` exact match** (case-insensitive, trimmed, no trailing dot).
  2. **Custom `DnsRecord` normalized match** (after stripping `.lan` / `.local`).
  3. **`auto_register_lan` match** (if enabled): scans all topology devices with `primary_ip().or(lb_config.vip)` comparing normalized `dev.name` OR `dev.hostname` against the normalized query—preferring **powered** devices over unpowered ones.
  4. Otherwise returns `None` (`NXDOMAIN`).
- **Queued `ping <hostname>` vs. `nslookup <hostname>` & Timeout:**
  - Client pushes a `PendingDnsPing` with `timeout_tick = now + DNS_TIMEOUT_TICKS` (**`160` ticks**) and transmits `DNS-QRY` (UDP, `ttl = 64`).
  - Server replies with `DNS-RES` (`DnsKind::Response { name, ip }`). If DNS is disabled on the target server, it drops with `"DNS query for '<name>' dropped: DNS Server is disabled on '<dev>'"`.
  - When `DNS-RES` returns to client:
    - `nslookup <hostname>`: prints `Name:    <name>` / `Address: <ip>` (or `** server can't find <name>: NXDOMAIN`).
    - `ping <hostname>`: prints `Resolved <name> -> <ip>` and immediately invokes `send_ping(node_id, ip)` (or `ping: DNS lookup failed: host '<name>' not found`).
  - On timeout (`160` ticks): emits `SimAction::TimedOut` (`DNS-QRY`, red) and prints `"Request timed out (DNS lookup timed out waiting for <dns_ip> to resolve '<hostname>')"`.

---

## 5. Live Traffic Flows, Bandwidth Saturation, Load Balancer ADC, 1-Click NAT, Firewalls & WAF

### 5.1 All 5 Synthetic `TrafficKind` Types

| `TrafficKind` | UI Label | Short Tag | Default Rate | Default Interval | Default Dst Port | L3 Protocol | Wire Label(s) | Visual Kind & Canvas Shape | Auto-Reply? |
|---|---|---|---|---|---|---|---|---|---|
| `HttpWeb` | `HTTP Web` | `HTTP` | `25.0 Mbps` | `24` ticks | `80` | `Tcp` | `HTTP` / `HTTP-REP` | `Http` — Ringed Cyan Orb (`#38BDF8`) | **Yes** (`HTTP-REP`, `1 Mbps`, `is_reply = true`) |
| `VideoStream` | `Video Stream` | `VID` | `40.0 Mbps` | `16` ticks | `554` | `Udp` | `VIDEO` | `Video` — Teal Diamond (`#14B8A6`) | No |
| `BulkBackup` | `Bulk Backup` | `BKP` | `150.0 Mbps` | `14` ticks | `445` | `Tcp` | `BACKUP` | `Backup` — Violet Square Block (`#A78BFA`) | No |
| `AiClusterSync` | `AI Cluster Sync` | `AI` | `2500.0 Mbps` | `12` ticks | `9000` | `Tcp` | `AI-SYNC` | `Backup` — Violet Square Block (`#A78BFA`) | No |
| `DdosFlood` | `DDoS Flood` | `DDOS` | `500.0 Mbps` | `8` ticks | `80` | `Udp` | `DDOS` | `Ddos` — Pulsing Crimson Spiky Star (`#F43F5E`) | No |

*(The Traffic Popover's **QUICK SPAWN** row exposes `+ HTTP`, `+ Video`, `+ Backup`, and `+ DDoS Flood`; the **CUSTOM FLOW BUILDER** and `spawn_quick_flow()` support all 5 kinds including `AiClusterSync`.)*

**`spawn_quick_flow(kind)` Auto-Matching Priorities (`engine.rs:6702-6990`):**
All candidates must be powered, have at least one healthy `admin_up` link, and have an IPv4 (or VIP for `LoadBalancer`, or `8.8.8.8` fallback for `Cloud`). Source selection prefers devices that currently have a valid route to the chosen destination IP:

- **`HttpWeb`:** Target `LoadBalancer (VIP) > Server(Web) > Server(App) > Server > Cloud`; Source `client endpoint > any end device > any IPv4`.
- **`VideoStream`:** Target `Nvr > storage > Server > client endpoint`; Source `IpCamera/PtzCamera > client endpoint > Server > any IPv4`.
- **`BulkBackup`:** Target `Nas/BackupAppliance/San/ObjectStorage/DiskShelf > storage > Server`; Source `Server > client endpoint > any end device > any IPv4`.
- **`AiClusterSync`:** Prefers `AiTrainingNode` → another `AiTrainingNode` / `storage` / `Server`; otherwise Target `storage > Server`, Source `Server > client endpoint > any IPv4`.
- **`DdosFlood`:** Prefers `Cloud` as attacker. If a powered healthy `DdosWaf` exists in the topology, targets **`LoadBalancer > Server(Web) > Server > DdosWaf > Router/FW/Core > any IPv4`** so the attack traverses the inline WAF; if no WAF exists, targets `WAF > LB > Web Server > Router/FW/Core > Server > any IPv4`. If no `Cloud` exists, falls back to any eligible non-Cloud source.

**`ambient_traffic_enabled` Behavior (`tick_traffic_flows`):**
- Skipped whenever `sim.in_flight.len() >= 48` (bounded visual load).
- Fires per powered, cabled, IP-configured device on staggered tick `(now + node_id * 7) % 40 == 0` (`AMBIENT_TRAFFIC_INTERVAL = 40`):
  - **Cameras (`IpCamera`, `PtzCamera`)** → first powered healthy `Nvr` (if routable): **`VideoStream` at `15.0 Mbps`**.
  - **User Endpoints** (`is_end_device && !is_storage && != Server && !is_poe_pd`, e.g. PCs, Laptops, Workstations) → first `LoadBalancer` (VIP/IP), else `Server(Web|App)`, else any `Server` (if routable): **`HttpWeb` at `8.0 Mbps`**.

### 5.2 Rolling Link Utilization, Saturation Drops & Upgrade QuickFix

Every weighted `TrafficPacket` (`mbps_weight > 0`) updates the directional rolling bandwidth tracker `link_bw_entries[(link_id, from_node)]` keyed by `LinkStreamKey` (`Flow(fid, is_reply)`, `Ambient(origin, dst, kind, is_reply)`, or `OneShot(pkt_id)`):

- **Rolling Hold Window (`hold_ticks`):**
  - Scheduled `TrafficFlow`: `(flow.interval_ticks * 2).max(36)` ticks (fallback `40`).
  - Ambient stream: `AMBIENT_TRAFFIC_INTERVAL + 12 = 52` ticks.
  - One-shot packet: `36` ticks.
- **Saturation Threshold (`spec.bandwidth_mbps`):**
  - Before enqueuing, calculates `offered_mbps = other_active_streams_mbps + weight_mbps`.
  - If **`offered_mbps > spec.bandwidth_mbps`** (e.g., `150 Mbps` Bulk Backup on a `100 Mbps` Green Cat5e cable, or `2500 Mbps` AI Sync on a `1000 Mbps` Cyan Cat6 cable):
    1. Records residual carried capacity `(cap - other_mbps).max(0.0)` for that stream.
    2. Increments **`link.saturated_drops += 1`**, pins `link.current_mbps = cap` and `link.utilization_pct = 100.0`.
    3. Emits debounced (40-tick window) `WARN` `LINK` syslog and **DROPS the excess frame** (`"Link saturated (<offered>/<cap> Mbps on <standard>) - upgrade cable"`).
  - Additionally enforces per-direction `max_in_flight` (`spec.max_in_flight.max(8)` for weighted traffic; `spec.max_in_flight` for control frames).
- **Per-Tick Decay (`update_link_utilization`):** `raw_mbps = max(dir_a, dir_b).min(cap)`. When a link goes idle (`raw_mbps == 0`), `current_mbps` decays smoothly by `* 0.7` per tick (snapping `< 0.5` to `0.0`).
- **Auto-Upgrade `QuickFix`:** When `link.utilization_pct >= 95.0 && link.saturated_drops > 0`, `collect_faults()` raises `"<A> <-> <B> - Link Saturated"` with `QuickFix::SwitchLinkCable`:
  - Active PoE links within `1400px` → upgrades to **`Yellow` (Cat6A 10G, 90W PoE++)**.
  - Non-PoE links `< 10 Gbps` within `1400px` → upgrades to **`Yellow` (Cat6A 10G)**.
  - Otherwise (over `10 Gbps` or over `1400px`) → upgrades to **`Orange` (100G Optical Fiber)**.

### 5.3 Load Balancer ADC (`NodeKind::LoadBalancer`)

Ports: `vip0`, `srv0`, `srv1`, `mgmt0`. Configured via `LoadBalancerConfig { vip, algorithm, backends }` in the **LOAD BALANCER (ADC)** Inspector card.

- **VIP ARP & Request Interception:**
  - Automatically responds to `ARP-REQ` for its `vip` (or any own port IP).
  - Intercepts incoming `IcmpKind::EchoRequest` and non-reply `Traffic` packets targeting `cfg.vip` (or, if `vip` is `None`, any own port IP whenever `!cfg.backends.is_empty()`).
- **Scheduling Algorithms (`LoadBalancerAlgorithm`):**
  - **`RoundRobin`** (default): advances `rr_cursor` cyclically across `backends`, selecting the next backend with `healthy[ip] == true`.
  - **`LeastLoad`**: selects the healthy backend with the lowest `request_counts[ip]`.
  - Drops with `"Load Balancer: no backend servers configured"` (empty pool) or `"Load Balancer: no healthy backend servers available"` (all backends down).
- **Full DNAT + SNAT Reverse-Translation (Works on Single-LAN AND Multi-Subnet Topologies!):**
  - **Forward (`try_handle_lb_request`):** Rewrites `dst_ip = backend_ip` (**DNAT**) AND `src_ip = snat_ip` (**SNAT**, using the LB's egress port IP, primary IP, ingress IP, or VIP), decrements TTL (`(ttl - 1).max(1)`), and records `LbSession { orig_client_ip, vip_ip, in_port, in_vlan_tag, created_tick }` (`SESSION_TIMEOUT_TICKS = 600`) keyed by `LbSessionKey::Icmp { backend_ip, identifier, sequence }` or `LbSessionKey::Traffic { backend_ip, client_port, server_port }`.
  - Because the LB also SNATs the source IP to itself, backend replies always return to the LB—eliminating asymmetric routing even when clients, the LB, and backend servers share one flat LAN! Backend routing (`resolve_lb_backend_route`) first checks L2 reachability (`l2_port_reaches_node`), then falls back to full L3 `resolve_route`.
  - **Reverse (`try_handle_lb_reply`):** Matches and consumes the `LbSession` on backend `EchoReply` or `Traffic(is_reply == true)`, rewrites `src_ip = session.vip_ip` and `dst_ip = session.orig_client_ip`, decrements TTL, and forwards back to the client (falling back to `(session.in_port, session.orig_client_ip, session.in_vlan_tag)` if `resolve_route` returns `NoRoute`).
- **Live Health Probing & Instant Failover (`probe_lb_health`):**
  - Runs every tick, on any power/link/port/VLAN/IP edit, AND immediately prior to every scheduled request—so flipping a server's power switch or tripping a breaker fails over traffic on the **very next packet**!
  - A backend IP is marked **healthy** (`true`) if and only if:
    1. The Load Balancer itself is powered.
    2. A powered device owns `backend_ip`, and its owning port is `admin_up`, not STP `Blocking`, connected to a `LinkHealth::Ok` cable whose peer device & peer port are also powered, `admin_up`, and not STP `Blocking`.
    3. The backend is reachable from the LB via either `l2_reachable_nodes(lb_id)` OR a healthy non-blocking routed egress port from `resolve_route(lb_id, backend_ip)`.
- **`Auto-Discover Backend Servers` (`discover_lb_backends`):** Scans all powered `NodeKind::Server` devices with a configured IPv4 (skipping LB's own IPs and VIP), populates `cfg.backends`, and runs `probe_lb_health()`.

### 5.4 Firewall ACLs, 1-Click Internet NAT & Port Forwarding

#### Firewall ACL Evaluation (`FirewallConfig`)
- Evaluated on **`NodeKind::Firewall`** and **`NodeKind::DdosWaf`** (`NodeKind::has_firewall_acl() == true`) **before** local delivery, Load Balancer, NAT, or L3 forwarding.
- **Rule order:** Iterates `firewall.rules` top-to-bottom; the **first enabled matching rule** determines `FirewallAction::Allow` or `FirewallAction::Deny`. If no rule matches, falls back to **`default_policy`** (default: `FirewallAction::Allow`).
- **Match criteria (`FirewallRule::matches`):**
  - `protocol`: `FirewallProtocol::Any` matches all packets; `FirewallProtocol::Icmp` matches only ICMP (`Icmp` packets evaluate as `FirewallProtocol::Icmp`; DNS, Traffic, DHCP, and OSPF evaluate as `FirewallProtocol::Any`). *(Note: rules created via the Inspector's `+ Add Firewall Rule` UI default to `FirewallProtocol::Any`; JSON/API rules can also set `Icmp`.)*
  - `src_ip` / `dst_ip`: `None` matches `any`; an IP with `mask == None` matches `/32` (`255.255.255.255`).
- **Denied packet:** Emits `SimAction::Blocked`, red `ErrorOrDrop`, reason `"Blocked by firewall (<rule description or Rule #id or Default policy (DENY)>)"`.

#### 1-Click Internet NAT (`FirewallConfig.nat_enabled`)
UI card **INTERNET NAT & PORT FORWARDING** appears on `Router`, `Firewall`, and `ModularCoreSwitch` (`sim-core` supports NAT on any `is_router_like()` device).

- **WAN Interface Auto-Detection Precedence (`resolve_wan_port`):**
  0. **Active WAN Failover path** (if `wan_failover` has `primary_port` or `backup_port` configured: uses `primary_port` when `Primary`, `backup_port` when `Backup`, or `None` when `Down`).
  1. Explicit **`firewall.wan_port`** (if `admin_up` and healthy link).
  2. Direct healthy link to **`NodeKind::Cloud`**.
  3. Direct healthy link to a WAN/edge appliance (`DdosWaf`, `CableModem`, `CellularModem`, `SatelliteTerminal`, `CmtsDslam`), OR a **Red (`CableColor::Red`) WAN cable**, OR a port named **`wan*`**.
  4. Interface matching static default route `0.0.0.0/0`.
  5. BFS up to **4 hops** looking for a healthy path to `NodeKind::Cloud`.
- **WAN Public IP (`wan_ip_for_nat`):** Uses the WAN port's configured IPv4 if set; otherwise automatically synthesizes an RFC 5737 public IP **`203.0.113.<(node_id % 200) + 10>`** so 1-click NAT works even without manually numbering the WAN port!
- **Outbound Masquerade (`apply_nat_outbound`):**
  - Triggers when forwarding from a non-WAN port out `wan_port` (always **bypassed** for Site-to-Site VPN routes).
  - Records `NatSession { orig_src_ip, orig_vlan, lan_port, created_tick }` (`SESSION_TIMEOUT_TICKS = 600`) keyed by:
    - `NatSessionKey::Icmp { wan_ip, identifier }`
    - `NatSessionKey::Traffic { wan_ip, client_port, server_port }`
    - `NatSessionKey::Dns { wan_ip, query_id, origin_node }`
  - Rewrites `ip_pkt.src_ip = wan_ip`.
- **Inbound Reverse-NAT (`try_handle_nat_inbound`):**
  - Triggers on packets arriving on `wan_port` with `dst_ip == wan_ip` (before local delivery; skipped for decrypted VPN packets).
  - Reverse-translates `dst_ip = session.orig_src_ip` for:
    - **ICMP:** `EchoReply`, **`TimeExceeded`**, and **`DestinationUnreachable`** (enabling `traceroute` through NAT!).
    - **Traffic:** `is_reply == true` (e.g., `HTTP-REP`).
    - **DNS:** `DnsKind::Response`.
  - Decrements TTL and routes back to the internal host (falling back to `(session.lan_port, session.orig_src_ip, session.orig_vlan)` if no route).

#### Port Forwarding (`PortForwardRule`)
- Configured inside `FirewallConfig.port_forwards` (`external_port`, `internal_ip`, `internal_port`, `enabled`, `description`); active whenever `nat_enabled == true`.
- When unsolicited inbound non-reply `Traffic` arrives on `wan_port` for `wan_ip` matching `rule.enabled && rule.external_port == t.dst_port`:
  - Rewrites `dst_ip = rule.internal_ip` and `t.dst_port = rule.internal_port`, decrements TTL, stores a `PfReverseSession` (`600` ticks) so return replies from the internal server are reverse-SNATed back to `(wan_ip, external_port)` inside `apply_nat_outbound`, and routes to `rule.internal_ip` (drops `"Port forward target <ip> unreachable"` if unroutable).

### 5.5 DDoS Scrubber / WAF (`NodeKind::DdosWaf`)

Ports: `wan0`, `clean0`, `mgmt0`. Features both **`ddos_mitigation: bool`** (defaults to **`true`**, displayed as **`SHIELD ON`**) and full Firewall ACL rules:

1. **DDoS Detection Hook:** Any `TrafficKind::DdosFlood` arriving at a device records `ddos_seen_ticks[node_id] = current_tick` (`DDOS_DETECT_WINDOW_TICKS = 20`) *before* scrubbing, allowing `RuleTrigger::DdosDetected` automation rules to fire even if the WAF shield starts OFF!
2. **Scrubbing Action:** When `node_kind == NodeKind::DdosWaf && ddos_mitigation == true`, every `TrafficKind::DdosFlood` packet is immediately **blocked** (`SimAction::Blocked`, reason **`"WAF scrubbed DDoS flood"`**, red drop indicator, and debounced 30-tick `WARN` `WAF` syslog).
3. **Clean Traffic Pass-Through:** Legitimate `HttpWeb`, `VideoStream`, `BulkBackup`, `AiClusterSync`, `ICMP`, and `DNS` packets bypass the scrubber, pass through any optional WAF ACL rules, and forward normally to backend LAN/DMZ servers.

---

## 6. Dynamic Routing: 1-Click OSPF, Primary/Backup WAN Failover & Site-to-Site VPN

### 6.1 1-Click OSPF Dynamic Auto-Routing

- **Eligible Devices (`Device::supports_ospf()`):** **`Router`**, **`Firewall`**, and **`ModularCoreSwitch`**.
- **Configuration (`OspfConfig`):** `enabled: bool` (default `false`), `area: u32` (default `0`; Inspector range `0..=65535`). Only powered OSPF-enabled devices sharing the **exact same `area`** form adjacencies.
- **Neighbor Discovery (`discover_ospf_neighbors` & `match_ospf_peering`):**
  - Runs per-port shortest-path search across both direct L3 links AND multi-switch L2 fabrics!
  - Strictly respects powered devices, `admin_up` ports, `LinkHealth::Ok`, **STP `Blocking` ports** (never peers across a blocked link), AND **802.1Q VLAN boundaries** (including restricted trunk `allowed` lists!).
  - Matches peers sharing a common subnet on physical ports, matching VLAN sub-interfaces, physical-to-sub-interface on the same VLAN, or unnumbered peer fallback when either port has `ip.is_none()`.
- **Latency-Weighted Dijkstra SPF (`recompute_ospf_internal`):**
  - Computes shortest paths from every router using cumulative **`link.latency_ticks.max(1)`** as cost (automatically preferring 100G Fiber `3t` / 10G Cat6A `7t` over 1G Cat6 `12t`). Ties break deterministically by `(first_hop_node_id, out_port_id)`.
  - Advertises all directly connected subnets on `admin_up` healthy ports (physical + VLAN sub-interfaces) and installs remote subnets as `RouteEntry { origin: RouteOrigin::Ospf, metric: total_cost, out_port, next_hop }` in `routing_table.ospf_routes` (excluded from serialization and Undo/Redo comparison).
  - Evicts stale next-hop entries from `arp_cache` whenever routes change.
  - Emits an **Emerald double-ring convergence ripple** (`PacketVisualKind::Ospf`), an `OSPF` `SimAction::Learned` event (`dst: 224.0.0.5`, port `ospf0`), and an `INFO` `OSPF` syslog: `"OSPF area <area> converged (<n> dynamic route(s))"`.
- **Periodic `OSPF-HELLO` Pulses (`tick_ospf_hellos`):**
  - Every `OSPF_HELLO_INTERVAL_TICKS = 60` ticks (staggered by `(now + node_id * 13) % 60 == 0`), when `in_flight.len() < 48` and no frame from that router is already in flight on the link (preventing congestion), transmits `OspfPacket { area, router_id, origin_node }` to `224.0.0.5` (`ttl = 1`, `IpProtocol::Ospf`, label `OSPF-HELLO`, Emerald pulsing orb), consumed cleanly at the peer.
- **Automatic Reconvergence:** Triggered immediately on link cut/up/down/cable/latency change, power outage, STP reconvergence, port IP/mask/admin/VLAN edit, VLAN gateway edit, or OSPF toggle/area change.

### 6.2 Primary / Backup WAN Failover & Optional BGP

- **Eligible Devices (`Device::supports_wan_failover()`):** **`Router`**, **`Firewall`**, and **`ModularCoreSwitch`**.
- **Configuration (`WanFailoverConfig`):** `primary_port: Option<PortId>`, `backup_port: Option<PortId>`, `optional_bgp_asn: Option<u32>`, and live runtime `active_path: WanActivePath` (`Primary`, `Backup`, or `Down`; ignored by Undo/Redo). Inspector hides `mgmt*` ports from the WAN pickers.
- **Upstream Carrier Reachability Check (`wan_port_reaches_upstream`):**
  - Verifies the device is powered, the WAN port is `admin_up` and not STP `Blocking`, and its link is `LinkHealth::Ok`.
  - Runs BFS through any powered transit devices (`is_wan_transit_kind`: **`CableModem`**, **`CmtsDslam`**, **`CellularModem`**, **`SatelliteTerminal`**, all **`is_layer2_switch()`** devices including `MediaConverter`/`PatchPanel`/`Switch`, and **`DdosWaf`**), honoring `admin_up`, healthy links, and non-blocking STP ports.
  - **Transparent WAN Modem Bridging (`handle_wan_modem_bridge`):** At packet delivery time, `CableModem`, `CmtsDslam`, `CellularModem`, and `SatelliteTerminal` transparently L2-bridge all transit frames (ARP, IPv4, encrypted `VPN-ENC`) between routers and `Cloud` using an internal VLAN-1 MAC table, only entering L3 local handling if a non-encrypted packet or ARP specifically targets an IP configured on the modem itself.
  - Succeeds if and only if the path reaches a powered **`NodeKind::Cloud`** or another powered **`supports_wan_failover()`** upstream L3 peer.
- **Failover, Failback & BGP Labeling:**
  - Automatically selects `Primary` when primary reaches upstream, fails over to `Backup` when primary drops and backup reaches upstream, falls back to `Down` if neither reaches upstream, and **automatically fails back to `Primary`** once primary recovers.
  - Transition clears the router's `arp_cache`, prunes unhealthy `cloud_return_routes`, emits a `SimEvent` + ripple + `LINK` syslog (`INFO` Primary, `WARN` Backup, `CRIT` Down):
    - Without BGP ASN → protocol **`WAN-FO`** (`"WAN failover: PRIMARY -> BACKUP (eth2)"`)
    - With `optional_bgp_asn = Some(asn)` → protocol **`BGP-WAN`** (`"BGP AS65001 WAN failover: PRIMARY -> BACKUP (eth2)"`) and `route` CLI displays `[WAN] (PRIMARY BGP AS65001)`.
- **Interaction with NAT, Static Default Routes & VPN:**
  - `resolve_wan_port()` prioritizes the active WAN failover uplink first—so 1-Click NAT automatically translates out whichever uplink is active.
  - `resolve_route()` bypasses static `0.0.0.0/0` routes when WAN failover is configured, and returns `NoRoute` immediately when `active_path == Down`.
  - Both `find_interface_for_subnet()` and `find_vpn_underlay_path()` exclude inactive standby WAN ports (egress AND ingress), ensuring Site-to-Site VPN traffic seamlessly shifts to the Backup carrier!
- **Automation `SwitchWanToBackup` Recovery (`forced_wan_backup`):**
  - When an automation rule executes `RuleAction::SwitchWanToBackup(node)` (e.g., triggered by `LinkCongested`), the engine locks `active_path` to `Backup` (if `backup_ok`) in `forced_wan_backup`.
  - The forced override clears cleanly whenever: (1) the user disables or deletes the last `SwitchWanToBackup` rule for that node (calling `clear_forced_wan_backup`), (2) the user changes `primary_port`/`backup_port` or removes `backup_port`, (3) the Primary WAN link is bounced (goes down so `primary_seen_down = true`, then comes back up), or (4) `Reset Sim` / Undo restore runs.

### 6.3 Site-to-Site Encrypted VPN Tunnels

- **Eligible Endpoints (`Device::supports_vpn()`):** **`Router`**, **`Firewall`**, and **`ModularCoreSwitch`**.
- **Creation & Private Subnet Auto-Discovery (`add_vpn_tunnel`):**
  - Rejects self-tunnels and duplicate tunnels between the same device pair.
  - Calls `discover_vpn_lan_subnets()` on both peers: collects every `admin_up` physical port and VLAN sub-interface CIDR on **non-WAN-facing ports** (excluding `firewall.wan_port`, `wan_failover` primary/backup ports, ports named `wan*`, Red WAN cables, and links directly facing `Cloud`, WAN modems, or `DdosWaf`). Falls back to all subnets if no non-WAN subnet exists. If `subnets_a` / `subnets_b` are empty, dynamically auto-discovers on every recompute.
- **Underlay Reachability & Active Status (`find_vpn_underlay_path`):**
  - Runs lowest-latency Dijkstra between `node_a` and `node_b` across powered `Cloud`, WAN modems, L2 switches, `DdosWaf`, and `supports_vpn()` transit routers—respecting `admin_up`, healthy links, non-blocking STP ports, and excluding inactive standby WAN failover ports on both egress and ingress.
  - A tunnel is `active = true` iff `enabled == true`, both endpoints are powered, and bidirectional underlay paths (`A -> B` and `B -> A`) exist.
  - State flips emit `VPN-ENC` `SimAction::Learned` (`"Site-to-Site VPN VPN-<id> UP (<A> <-> <B>)"` + violet ripples on both peers) or `SimAction::Dropped` (`DOWN`).
- **Symmetric `RouteOrigin::Vpn` Installation:**
  - Installs `RouteEntry { origin: RouteOrigin::Vpn, metric: 1, out_port, next_hop }` on `node_a` for every remote subnet in `eff_b` (skipping `node_a`'s own connected subnets), and symmetrically on `node_b` for `eff_a`.
  - Because `RouteOrigin::Vpn` ranks above `Ospf` (`Static > Vpn > Ospf`) and has `metric = 1`, private inter-site traffic automatically takes the encrypted tunnel.
- **Encryption, NAT Bypass & Remote Decryption:**
  - **Encapsulation (`resolve_route` + `transmit_vpn_frame`):** Matching a `RouteOrigin::Vpn` route resolves `vpn_peer`, **bypasses outbound NAT masquerade completely**, chooses a private LAN `src_ip` when originating from the router itself, and transmits an `EthernetFrame` with **`encrypted: true`**, **`vlan_tag: None`**, visual kind **`PacketVisualKind::Vpn`** (violet shield), and protocol label **`VPN-ENC`**.
  - **Underlay Transit (`handle_ipv4_packet`):** Intermediate devices (`Cloud`, ISP routers, WAFs) see `in_encrypted == true` and do not decrypt or NAT; they decrement TTL (`<= 1` drops with `"TTL expired (0)"`), locate the peer endpoint via `find_vpn_target_endpoint()`, and forward encrypted along the underlay.
  - **Decryption (`is_vpn_destination_endpoint`):** At the remote VPN gateway, the packet is decrypted (`SimAction::Delivered`, `"Decrypted VPN tunnel VPN-<id> packet from <peer>"`), flagged `was_vpn_decrypted = true` (skipping inbound NAT), and delivered locally or routed in plaintext onto the destination private LAN!

---

## 7. Complete Mini-Terminal CLI Reference

Every powered device exposes a simulated CLI in the Inspector's **Terminal** tab (`crates/sim-core/src/cli.rs`). Commands are echoed as `<hostname>$ <command>` into `device.terminal_lines` (capped at `200` lines).

- **Power check:** If the device is unpowered (`!dev.is_powered()`), **every command except `clear`** returns:
  `"(Device has no power - connect a power cord from a Wall Outlet, UPS, or PDU)"`
- **Inspector Quick-Command Buttons:** Every device shows `ip addr`, `arp -a`, `route`, `help`; L2 switches also show `mac`; non-switch devices also show `ping web-srv`, `nslookup web-srv`, `ping 192.168.1.20`, and `traceroute 192.168.1.20`.

### 7.1 Exhaustive Command & Alias Table

| Command | Accepted Aliases | Arguments | Behavior & Output Format | Exact Usage / Error Messages |
|---|---|---|---|---|
| `help` | `?` | *(none)* | Prints the 8-command help menu (`ping`, `nslookup`, `traceroute`, `ip addr`, `arp -a`, `route`, `mac`, `clear`). | — |
| `clear` | *(none)* | *(none)* | Clears `device.terminal_lines`. **Works even when device has no power.** | — |
| `ping` | *(none)* | `<ipv4\|hostname>` (exactly 1 arg) | If `<target>` parses as IPv4, immediately sends `ICMP-REQ` (`TTL=64`). Otherwise sends `DNS-QRY` and auto-pings the resolved IP on `DNS-RES`. Loopback replies in `0 ticks`. | Wrong args: `Usage: ping <ipv4-or-hostname>`<br>Errors: `ping: <reason>` (e.g., no power, L2 switch only, no IP, no DNS, no route, `DNS lookup failed: host '<name>' not found`) |
| `nslookup` | *(none)* | `<hostname>` (exactly 1 arg) | Sends `DNS-QRY` (`is_nslookup = true`) to configured/fallback DNS server. Prints `Server:  <dns_ip> (querying '<host>'...)`, then on reply `Name:    <host>` + `Address: <ip>` (or `** server can't find <host>: NXDOMAIN`). | Wrong args: `Usage: nslookup <hostname>`<br>Errors: `nslookup: <reason>` |
| `traceroute` | `tracert` | `<ipv4>` (exactly 1 IPv4 arg; no hostname resolution) | Prints `traceroute to <ip>, 12 hops max` (`MAX_TRACEROUTE_HOPS = 12`) and sends incremental `TTL=1, 2, ...` probes (`TRACEROUTE`). Prints ` <hop>  <ip>  <rtt> ticks` per router and ` <hop>  <ip>  <rtt> ticks [destination reached]` at target. *(Note: `tracert` works identically in `cli.rs`, but does not auto-unpause the UI clock if paused.)* | Wrong args: `Usage: traceroute <ipv4>`<br>Invalid IP or send failure: `traceroute: <reason>` |
| `ip addr` | `ip a`, `ifconfig` | *(none)* | Lists every port (`1: eth0: <STATE>`), `link/ether <MAC>`, `inet <ip>/<prefix> mask <mask>[ (DHCP)]` or `inet unassigned (DHCP auto)`, all `vlan <vid>: inet <ip>/<prefix> mask <mask>` sub-interfaces, plus `default gateway: <gw>` and `dns server:      <dns>` if set. States: `ADMIN_DOWN`, `UP,LOWER_UP`, `NO-CARRIER`. | — |
| `arp -a` | `arp` | *(none)* | Displays all unexpired `arp_cache` entries (`expires_tick > current_tick`) as columns `IP Address`, `MAC Address`, `Expires` (remaining ticks formatted `<N>t`). | Empty cache: `(ARP cache is empty)` |
| `route` | `route -n`, `ip route` | *(none)* | Displays columns `Destination`, `Mask`, `Gateway`, `Iface` for: connected physical ports `<port> (C)` & sub-interfaces `<port>.<vid> (C)`, routing table entries (`[STATIC]`, `[OSPF]`, `[VPN]` with `(cost <metric>)`), active WAN Failover default route (`0.0.0.0 0.0.0.0 0.0.0.0 <iface> [WAN] (<PRIMARY\|BACKUP>[ BGP AS<asn>])`), and host default gateway (`0.0.0.0 0.0.0.0 <gw> auto (G)`). | — |
| `mac` | `show mac` | *(none)* | Displays L2 switch `mac_table` as columns `VLAN`, `MAC Address`, `Port`, `Learned Tick`. | Empty table: `(MAC table is empty)` |
| *(anything else)* | — | — | Rejects unrecognized command token. | `Unknown command '<cmd>'. Type 'help' for available commands.` |

### 7.2 Real-World CLI Session Examples

#### Example A — Hostname Resolution, Ping & Tables on `PC-1`
```text
pc-1.lan$ ip addr
1: eth0: <UP,LOWER_UP>
    link/ether 02:AF:10:00:00:01
    inet 192.168.1.10/24 mask 255.255.255.0
default gateway: 192.168.1.1
dns server:      192.168.1.1

pc-1.lan$ nslookup web-srv
Server:  192.168.1.1 (querying 'web-srv'...)
Name:    web-srv
Address: 192.168.1.20

pc-1.lan$ ping web-srv
Resolving 'web-srv' via DNS server 192.168.1.1...
Resolved web-srv -> 192.168.1.20
PING 192.168.1.20 from 192.168.1.10 (seq=1)
64 bytes from 192.168.1.20: icmp_seq=1 ttl=64 time=48 ticks

pc-1.lan$ arp -a
IP Address       MAC Address         Expires
192.168.1.1      02:AF:10:00:00:0A   1142t
192.168.1.20     02:AF:10:00:00:14   1176t
```

#### Example B — Multi-Hop Traceroute & Full Routing Table on a WAN/OSPF/VPN Edge Router
```text
pc-1.lan$ traceroute 10.20.0.10
traceroute to 10.20.0.10, 12 hops max
  1  192.168.1.1  24 ticks
  2  10.0.0.2  38 ticks
  3  10.20.0.10  62 ticks [destination reached]

rtr-edge-1$ route
Destination      Mask             Gateway          Iface
192.168.1.0      255.255.255.0    0.0.0.0          eth0 (C)
192.168.10.0     255.255.255.0    0.0.0.0          eth0.10 (C)
172.16.0.0       255.255.255.0    10.0.0.2         eth1 [STATIC] (cost 10)
10.20.0.0        255.255.255.0    10.0.0.2         eth1 [OSPF] (cost 7)
192.168.50.0     255.255.255.0    8.8.8.8          eth2 [VPN] (cost 1)
0.0.0.0          0.0.0.0          0.0.0.0          eth2 [WAN] (PRIMARY BGP AS65001)
```

#### Example C — Inspecting VLAN-Scoped CAM Entries on a Switch
```text
sw-core-1$ mac
VLAN   MAC Address         Port       Learned Tick
1      02:AF:10:00:00:01   fa0/1      12
10     02:AF:10:00:00:02   fa0/2      48
20     02:AF:10:00:00:09   fa0/4      74
```
