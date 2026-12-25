# Hardware, Cable Physics, Power/PoE/Breaker & Templates Encyclopedia

> **Navigation:** [Documentation Index](../README.md) · [00 Overview & AI Teaching Guide](./00-overview-and-ai-teaching-guide.md) · [01 UI, Controls & Shortcuts](./01-ui-controls-and-shortcuts.md) · **02 Hardware, Cables & Power** · [03 Networking Protocols & Services](./03-networking-protocols-and-services.md) · [04 NOC, Automation, Diagnostics & Files](./04-noc-automation-diagnostics-and-files.md)

This document is the 100% source-verified reference for **every hardware item, rack/floor placement rule, port name, wattage, PoE budget, patch cable physics spec, media compatibility rule, electrical distribution device, and built-in prefab template** in Packet Forge. It is verified directly against `crates/sim-core/src/{device,topology,engine}.rs` and `crates/sim-app/src/{palette,templates,inspector,canvas,app}.rs`.

---

## Quick Inventory Summary

| Metric | Exact Count | Source Breakdown |
| :--- | :---: | :--- |
| **Hardware Palette Entries** | **75** | **1** Server Rack cabinet (`PaletteItemKind::Rack(8)`) + **5** specialized `ServerRole` entries (`Web`, `Database`, `Dns`, `App`, `Hypervisor`) + **69** other `NodeKind` variants (`70` total `NodeKind` enum variants) |
| **Hardware Palette Categories** | **17** | Organized from racks & switching down to power, PoE, wireless, security, voice, IoT, and endpoints |
| **Palette Filter Chips** | **8** | `All` (75), `Rack` (39), `Floor` (36), `Network` (26), `Power` (11), `PoE` (15), `Security` (8), `WAN/RF` (15) |
| **Patch Cable Types (`CableColor`)** | **6** | `Cyan` (Cat6 1G), `Yellow` (Cat6A 10G), `Green` (Cat5e 100M), `Violet` (SFP28 DAC 25G), `Orange` (OM4/OS2 Fiber 100G), `Red` (Carrier WAN/DMZ 10G) |
| **AC Power Infrastructure Devices** | **6** | `PowerSource` (Mains), `CircuitBreaker` (6-Pole Panel), `DieselGenerator`, `Ats`, `Ups`, `Pdu` |
| **PoE Sourcing Equipment (PSE)** | **3** | `PoeSwitch` (180W), `PoeCoreSwitch` (740W), `PoeInjector` (60W on `poe0`) |
| **PoE Powered Devices (PD)** | **12** | 5× `802.3af` PoE, 4× `802.3at` PoE+, 3× `802.3bt` PoE++ |
| **Built-in Prefab Templates** | **5** | `core_rack`, `branch_closet`, `storage_pod`, `ai_gpu_pod`, `redundant_power` |

---

## 1. Hardware Placement & Form Factor Rules

Packet Forge enforces realistic 19-inch data-center mounting physics: every palette item is either a **Rack Cabinet**, a **Rack-Mountable Chassis** (`1U`, `2U`, or `4U`), or a **Floor-Standing / Wall-Mounted Device**.

### 1.1 Rack Cabinets (`4U–16U`) vs. Floor-Standing Hardware

- **Server Rack Cabinet (`PaletteItemKind::Rack(8)`):**
  - Default height when spawned from the palette is **`8U`** (clamped to **`4U..=16U`** by `Simulation::add_rack()`).
  - Auto-named sequentially as `RACK-01`, `RACK-02`, etc.
  - Resize height anytime in the **Rack Inspector** (`CABINET SETTINGS` → `Height (U)` slider). The minimum allowed slider value is `sim.lowest_occupied_u(rack_id).max(4)` so you can never shrink a rack onto mounted hardware; maximum is `rack.u_slots.max(lowest_u).max(16)`.
  - Deleting a rack (`Simulation::remove_rack()`) also removes every device mounted inside it (and all their cables/power cords).
  - The Rack Inspector also includes **Rack Quick Actions**: `Auto-Assign Rack IPs (192.168.<subnet>.Y/24)` (sequentially assigning `.10+` with `.1` gateway to unconfigured L3 hosts from top U-slot down) and `+ Save Rack as Template`.
- **Rack-Mountable Hardware (`38` palette devices; `is_rack_mountable() == true`):**
  - **Must** be mounted inside a `Server Rack` U-slot — they cannot be dropped onto the bare floor.
  - **Drag-and-drop** onto a rack highlights valid contiguous slots (`1U`, `2U`, or `4U`) from top (`1U`) to bottom (`u_slots`). Occupied or out-of-bounds slots are rejected (`Simulation::can_mount_at()`).
  - **Click-to-place** in the palette (`spawn_from_palette_click()`) automatically mounts the chassis into the topmost open fitting slot (`first_available_slot()`) of the currently selected rack (or the parent rack of the selected device), falling back to the first rack with room. If no rack exists or none has a contiguous open slot of the required height, an amber toast prompts you to add a rack first.
  - **Re-racking:** Dragging an already-mounted device moves it to another open U-slot in the same or a different rack (`move_device_to_rack_slot()`); dropping it on the bare floor keeps it in its original slot.
- **Floor-Standing Devices (`36` palette devices; `is_rack_mountable() == false`):**
  - Placed freely anywhere on the canvas floor (`Simulation::add_device()`), including endpoints (`PC`, `Laptop`, `Workstation`, etc.), `Cloud`, `MediaConverter`, `PoeInjector`, all 12 PoE PDs, WAN modems (`CableModem`, `CellularModem`, `SatelliteTerminal`), and facility floor equipment (`PowerSource`, `CircuitBreaker`, `DieselGenerator`, `CoolingUnit`).
  - Standard floor card size is `138×90` world units (`Cloud` is `146×90`; `CircuitBreaker` load center is `196×218`).

### 1.2 U-Height Stacking Rules

- Slots are 1-based from top (`1U`) to bottom (`u_slots`). A device mounted at `slot_u` with height `h` occupies `slot_u ..= (slot_u + h - 1)`.
- **Height tiers across the `38` rack-mountable palette entries** (`24 + 12 + 2 = 38`, plus `1` `Server Rack` cabinet = `39` `Rack`-filter entries):
  - **`1U` (`24` palette items):** `PatchPanel`, `BlankingPanel`, `CableManager`, `Switch`, `AggregationSwitch`, `SanSwitch`, `InfinibandSwitch`, `Router`, `LoadBalancer`, `Firewall`, `Hsm`, `Server(Web)`, `Server(Dns)`, `Server(App)`, `ObjectStorage`, `TerminalServer`, `KvmSwitch`, `PtpClock`, `Ats`, `Pdu`, `EnvSensorBar`, `PoeSwitch`, `WlanController`, `VoipPbx` (`21` single-U `NodeKind` variants + `3` 1U `ServerRole` entries).
  - **`2U` (`12` palette items):** `CoreSwitch`, `DdosWaf`, `Server(Database)`, `Server(Hypervisor)`, `Nas`, `San`, `DiskShelf`, `BackupAppliance`, `Nvr`, `Ups`, `CmtsDslam`, `PoeCoreSwitch` (`10` 2U non-Server `NodeKind` variants + `2` 2U `ServerRole` entries; `ServerRole::Generic` is also `2U` when created programmatically or loaded from legacy files).
  - **`4U` (`2` palette items):** `ModularCoreSwitch`, `AiTrainingNode`.
- **World-space U-slot math:** Each rack U-slot is `52.0` world units tall in `Simulation::device_world_pos()`, which directly feeds cable length and `ExceedsMaxReach` calculations.

### 1.3 Server Roles (`NodeKind::Server` + `ServerRole`)

All 5 server cards in the palette spawn `NodeKind::Server` with a specialized `ServerRole` (all have 2 NICs: `eth0`, `eth1`, require 1 AC power input, and are classified as `is_end_device() == true`). A 6th fallback variant, `ServerRole::Generic`, exists in `device.rs` for legacy/generic topologies.

| `ServerRole` | Palette Card | `display_name()` | Prefix | Rack Badge | U-Height | Active Power | DHCP & DNS Server Eligible? |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| `ServerRole::Web` | `Web Server` | `Web Server (HTTP/S)` | `WEB` | `1U WEB` | **1U** | **140W** | No |
| `ServerRole::Database` | `Database Server` | `Database Server (SQL)` | `DB` | `2U DB` | **2U** | **280W** | No |
| `ServerRole::Dns` | `DNS Server` | `DNS / DHCP Server` | `DNS` | `1U DNS` | **1U** | **140W** | **Yes** (DHCP + DNS) |
| `ServerRole::App` | `App Server` | `App / Compute Server` | `APP` | `1U APP` | **1U** | **140W** | **Yes** (DHCP + DNS) |
| `ServerRole::Hypervisor` | `Hypervisor Host` | `Hypervisor (VM Host)` | `HV` | `2U HV` | **2U** | **360W** | No |
| `ServerRole::Generic` *(fallback)* | *(not in palette)* | `Server` | `SRV` | `2U SRV` | **2U** | **200W** | **Yes** (DHCP + DNS) |

- **Live Role Switching & Fit Enforcement:** You can switch a mounted `NodeKind::Server` between the 5 specialized roles in the Inspector (`IDENTITY` → `Role` dropdown). If switching from a `1U` role (`Web`/`Dns`/`App`) to a `2U` role (`Database`/`Hypervisor`) would collide with a device below or exceed the rack bottom, the Inspector immediately reverts the role and displays an amber toast: `"Need an empty slot below to switch to a 2U server role."`
- **Role-Aware Traffic:** Ambient traffic & Web/App detection (`engine.rs`) recognize `ServerRole::Web` and `ServerRole::App` as HTTP/API targets, while `ServerRole::Dns` is prioritized by provisioning playbooks (see [04 NOC, Automation, Diagnostics & Files](./04-noc-automation-diagnostics-and-files.md)).

### 1.4 Storage Appliances (`is_storage() == true` & `NasConfig`)

All **6** storage appliances automatically initialize a `NasConfig` (`raid_level`, `capacity_tb`, `drive_bays`) configurable in the Inspector (`Pool Size`: `4..=512 TB` slider; `Drive Bays`: `2..=16 bays` slider):

| `NodeKind` | Inspector Section Heading | Default Mode / RAID | Default Capacity | Default Bays | Selectable Mode / RAID Presets |
| :--- | :--- | :--- | :---: | :---: | :--- |
| `Nas` | `NAS STORAGE ARRAY` | `RAID 5 (SMB/NFS)` | 48 TB | 6 | `RAID 5 (SMB/NFS)`, `RAID 6 (SMB/NFS)`, `RAID 10 (SMB/NFS)`, `ZFS RAIDZ2` |
| `San` | `SAN BLOCK ARRAY` | `RAID 10 (iSCSI)` | 128 TB | 12 | `RAID 10 (iSCSI)`, `All-Flash NVMe-oF`, `Fibre Channel SAN`, `RAID 6 (SAS)` |
| `ObjectStorage` | `OBJECT STORAGE NODE` | `Erasure Coded (S3)` | 64 TB | 4 | `Erasure Coded (S3)`, `Ceph OSD Cluster`, `MinIO Distributed` |
| `DiskShelf` | `JBOD DISK SHELF` | `JBOD / ZFS Pool` | 192 TB | 12 | `JBOD / ZFS Pool`, `SAS-3 Expansion`, `JBOD Pass-Through` |
| `BackupAppliance` | `BACKUP / TAPE LIBRARY` | `LTO-9 Tape Library` | 240 TB | 8 | `LTO-9 Tape Library`, `Immutable Backup Vault`, `Dedupe Target (S3)` |
| `Nvr` | `DEDICATED NVR STORAGE` | `RAID 5 (NVR)` | 64 TB | 8 | `RAID 5 (NVR)`, `RAID 6 (NVR 60-Day)`, `RAID 10 (High-IOPS Cam)`, `JBOD Ring Buffer` |

### 1.5 Palette Filter Chips (`PaletteFilter::ALL`)

The Hardware Palette provides live multi-token keyword search plus **8 filter chips**:

| Filter Chip | Count | Match Criteria (`palette.rs`) |
| :--- | :---: | :--- |
| **`All`** | **75** | Every palette entry |
| **`Rack`** | **39** | `Server Rack` cabinet (`1`) + all rack-mountable devices (`38`) |
| **`Floor`** | **36** | All non-rack-mountable floor/wall/ceiling devices |
| **`Network`** | **26** | Tagged `TAG_NETWORK` (switching, routing, security gateways, DNS server, OOB mgmt, WAN modems, PoE PSEs, wireless) |
| **`Power`** | **11** | Tagged `TAG_POWER` (6 Power Distribution + 2 Cooling/Env + 3 PoE PSEs) |
| **`PoE`** | **15** | Tagged `TAG_POE` (3 PoE PSEs + 12 PoE PDs) |
| **`Security`** | **8** | Tagged `TAG_SECURITY` (`Firewall`, `DdosWaf`, `Hsm`, `Nvr`, `IpCamera`, `PtzCamera`, `AccessController`, `IpIntercom`) |
| **`WAN/RF`** | **15** | Tagged `TAG_WAN_RF` (`Router`, `DdosWaf`, `PtpClock`, 5 WAN/ISP items, 4 Wireless/RF items, `VoipPbx`, `VoipPhone`, `ConferencePhone`) |

---

## 2. Complete 75-Item Hardware Encyclopedia (All 17 Categories)

Every one of the **75** palette entries is cataloged below in exact palette order (`CATEGORIES` in `crates/sim-app/src/palette.rs`).

> **Legend & Defaults:**
> - **Auto-DHCP Client Rule:** Newly spawned ports on devices marked **`End`** (`is_end_device() == true`) default to `dhcp_client = true` **except** non-Ethernet/control ports starting with `fc`, `sas`, `tty`, `kvm`, `pps`, `fxo`, `aux`, or `rf` (`Port::is_dhcp_eligible_port_name()`).
> - **Name Prefixes:** Shown in parentheses after `NodeKind` (e.g., `SW` → auto-names `SW-1`, `SW-2`).
> - **AC Inputs:** Unless noted as `0 AC in` (Mains, Generator, Cloud, Passive, or PoE PD) or `2 AC in` (`Ats`), active devices take **1 AC power input**.

---

### Category 1: `RACKS & PASSIVE` (4 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 1 | **Server Rack**<br>`PaletteItemKind::Rack(8)` (`RACK-01`) | Rack Cabinet (`4U–16U`, default `8U`) | `0W` · Structural container (no power) | None (`0`) | 19-inch equipment cabinet; auto-IP rack action; template-saveable | Always place first before adding any `1U`/`2U`/`4U` rack hardware; resize up to `16U` in Rack Inspector. |
| 2 | **Patch Panel (12P)**<br>`PatchPanel` (`PP`) | Rack (`1U`) | `0W` · Passive (`0 AC in`, always powered) | `p01`–`p12` (`12`) | Passive, L2 Switch/STP (transparent L2 frame forwarding, VLAN/STP support) | Teach structured cabling termination between floor endpoints and top-of-rack switches; use a single trunk to a switch to avoid L2 loops unless STP is enabled. |
| 3 | **Blanking Panel**<br>`BlankingPanel` (`BLANK`) | Rack (`1U`) | `0W` · Passive (`0 AC in`, always powered) | None (`0`) | Passive rack airflow baffle | Fill empty U-slots between hot servers to model realistic hot/cold aisle airflow hygiene without consuming power. |
| 4 | **Cable Manager**<br>`CableManager` (`CABLE`) | Rack (`1U`) | `0W` · Passive (`0 AC in`, always powered) | None (`0`) | Passive horizontal D-ring/brush bar | Place between a Patch Panel and a 24-port Switch to mirror real enterprise rack layout aesthetics. |

---

### Category 2: `SWITCHING & ROUTING` (9 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 5 | **Switch 6P L2**<br>`Switch` (`SW`) | Rack (`1U`) | `45W` · 1 AC in | `fa0/1`–`fa0/6` (`6`) | L2 Switch (MAC learning, 802.1Q Access/Trunk VLANs, IEEE 802.1D STP) | Default workgroup/lab switch for small LANs, VLAN exercises, and STP loop demos without cluttering the chassis. |
| 6 | **Switch 24P L2**<br>`CoreSwitch` (`CSW`) | Rack (`2U`) | `95W` · 1 AC in | `gi0/1`–`gi0/24` (`24`) | L2 Switch (MAC learning, 802.1Q VLANs, STP) | Recommend for high-density floor/campus access closets or core L2 distribution racks needing >6 ports. |
| 7 | **Aggregation Switch**<br>`AggregationSwitch` (`AGG`) | Rack (`1U`) | `110W` · 1 AC in | `sfp0/1`–`sfp0/12` (`12`) | L2 Switch (MAC learning, 802.1Q VLANs, STP; optical SFP+ bezel ports) | Ideal spine/distribution switch aggregating multiple racks over `Orange` 100G Optical Fiber or `Violet` 25G DAC links. |
| 8 | **Modular Core Switch**<br>`ModularCoreSwitch` (`CORE`) | Rack (`4U`) | `420W` · 1 AC in | `gi0/1`–`gi0/24` (`24`) | **L3 Router-like** (routing, TTL), DHCP Server, DNS Server, VLAN Sub-interfaces, OSPF, WAN Failover, VPN | Enterprise L3 campus/data-center core chassis when you need routing + 24 ports + OSPF/VLAN sub-interfaces in one 4U frame (note: NOT an L2 switch; routes between routed ports!). |
| 9 | **SAN Fiber Switch**<br>`SanSwitch` (`SANSW`) | Rack (`1U`) | `85W` · 1 AC in | `fc0`–`fc7` (`8`) | L2 Switch/STP; **strict optical Fibre Channel ports (`fc*` require `Orange` Fiber)** | Dedicated storage fabric switch linking `SAN Array` (`fc0`) and servers/storage nodes; great for teaching `MediaMismatch` optical rules. |
| 10 | **InfiniBand NDR Switch**<br>`InfinibandSwitch` (`IBSW`) | Rack (`1U`) | `180W` · 1 AC in | `ib0`–`ib11` (`12`) | L2 Switch/STP; **strict RDMA fabric ports (`ib*` require `Orange` Fiber or `Violet` DAC)** | Ultra-low-latency GPU/AI fabric switch linking `AI Training Node` `ib0`/`ib1` ports over 25G DAC or 100G Fiber. |
| 11 | **Media Converter**<br>`MediaConverter` (`MC`) | Floor | `8W` · 1 AC in | `eth0`, `sfp0` (`2`) | L2 Switch/STP (2-port copper-to-fiber transparent L2 bridge) | Use to extend a copper `Cyan`/`Yellow` Ethernet segment onto a long-distance `Orange` Optical Fiber run (>100m) without exceeding reach. |
| 12 | **Router L3**<br>`Router` (`RTR`) | Rack (`1U`) | `35W` · 1 AC in | `eth0`, `eth1`, `eth2`, `eth3` (`4`) | **L3 Router-like**, DHCP Server, DNS Server, VLAN Sub-interfaces (RoAS), OSPF, WAN Failover, VPN | Core L3 workhorse for LAN gateways, inter-VLAN routing, OSPF multi-site meshes, dual-WAN failover, and Site-to-Site VPNs. |
| 13 | **Load Balancer (ADC)**<br>`LoadBalancer` (`LB`) | Rack (`1U`) | `95W` · 1 AC in | `vip0`, `srv0`, `srv1`, `mgmt0` (`4`) | **L3 Router-like**, L4/L7 Load Balancer ADC (`LoadBalancerConfig`: VIP, `RoundRobin` / `LeastLoad`, health probes) | Place in front of a pool of `Web`/`App` servers to teach VIP virtual IP translation, health-checked failover, and load distribution. |

---

### Category 3: `SECURITY & FIREWALLS` (3 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 14 | **Firewall ACL**<br>`Firewall` (`FW`) | Rack (`1U`) | `50W` · 1 AC in | `wan0`, `lan0`, `dmz0` (`3`) | **L3 Router-like**, **Firewall ACL + NAT + Port Forwarding**, DHCP Server, DNS Server, VLAN Sub-interfaces, OSPF, WAN Failover, VPN | Best perimeter edge gateway separating untrusted `Cloud` (`wan0`), internal LAN (`lan0`), and public servers (`dmz0`) with NAT, port forwards, and ACL rules. |
| 15 | **DDoS Scrubber / WAF**<br>`DdosWaf` (`WAF`) | Rack (`2U`) | `190W` · 1 AC in | `wan0`, `clean0`, `mgmt0` (`3`) | **L3 Router-like**, **Firewall ACL + NAT**, **DDoS Mitigation Shield** (`ddos_mitigation` defaults `true`) | Place inline between `Cloud`/`Router` (`wan0`) and internal edge (`clean0`) to scrub volumetric `DDoS` traffic flows and pair with NOC automation rules (`DdosDetected` → `ToggleWafShield`). |
| 16 | **Security Module (HSM)**<br>`Hsm` (`HSM`) | Rack (`1U`) | `65W` · 1 AC in | `eth0`, `mgmt0` (`2`) | End Device (FIPS 140-3 cryptographic key vault host) | Recommend inside hardened security/PKI zones to model cryptographic key custody protected by strict Firewall ACLs. |

---

### Category 4: `SERVERS & COMPUTE` (6 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 17 | **Web Server**<br>`Server` / `ServerRole::Web` (`WEB`) | Rack (`1U`) | `140W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device (HTTP/HTTPS service host; auto-targeted by ambient HTTP traffic) | Place in a DMZ or behind a `Load Balancer (ADC)` for HTTP/HTTPS traffic flows, port forwarding, and DDoS defense labs. |
| 18 | **Database Server**<br>`Server` / `ServerRole::Database` (`DB`) | Rack (`2U`) | `280W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device (2U SQL/NVMe backend server) | Place on a segmented internal VLAN behind App/Web tiers with Firewall ACL rules blocking direct WAN access. |
| 19 | **DNS Server**<br>`Server` / `ServerRole::Dns` (`DNS`) | Rack (`1U`) | `140W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device, **DHCP Server**, **DNS Server** | Dedicated 1U infrastructure server when you want to offload DHCP/DNS services from your edge Router. |
| 20 | **App Server**<br>`Server` / `ServerRole::App` (`APP`) | Rack (`1U`) | `140W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device, **DHCP Server**, **DNS Server** (API/compute backend) | Use for multi-tier web-app-DB architectures or behind a `Load Balancer (ADC)` pool. |
| 21 | **Hypervisor Host**<br>`Server` / `ServerRole::Hypervisor` (`HV`) | Rack (`2U`) | `360W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device (high-power 2U VM cluster host) | Models virtualized compute nodes connected to dual-NIC LAN + storage networks (NAS/SAN) with heavier power draw (360W). |
| 22 | **AI Training Node**<br>`AiTrainingNode` (`AI`) | Rack (`4U`) | `1400W` · 1 AC in | `eth0`, `eth1`, `ib0`, `ib1` (`4`) | End Device; **dual InfiniBand RDMA ports (`ib0`, `ib1` require `Orange` Fiber or `Violet` DAC)** | High-density 4U 8×GPU compute node; two nodes draw **2800W**, making them ideal for teaching 20A/30A circuit breaker sizing, selective tripping, and InfiniBand fabric wiring! |

---

### Category 5: `STORAGE & NVR` (6 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 23 | **NAS Storage**<br>`Nas` (`NAS`) | Rack (`2U`) | `95W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device, Storage (`NasConfig`: default `RAID 5 (SMB/NFS)`, 48 TB, 6 bays) | File-level SMB/NFS storage appliance for LAN file sharing and scheduled `Backup` traffic flows. |
| 24 | **SAN Array**<br>`San` (`SAN`) | Rack (`2U`) | `240W` · 1 AC in | `iscsi0`, `iscsi1`, `fc0`, `mgmt0` (`4`) | End Device, Storage (`NasConfig`: default `RAID 10 (iSCSI)`, 128 TB, 12 bays); **`fc0` requires `Orange` Fiber** | Enterprise block storage supporting both IP-based iSCSI (`iscsi0/1`) and Fibre Channel (`fc0` → `SanSwitch` via `Orange` Fiber). |
| 25 | **Object Storage**<br>`ObjectStorage` (`OBJ`) | Rack (`1U`) | `130W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device, Storage (`NasConfig`: default `Erasure Coded (S3)`, 64 TB, 4 bays) | Compact 1U S3/Ceph/MinIO blob storage node for cloud-native apps, logs, and AI dataset pipelines. |
| 26 | **JBOD Disk Shelf**<br>`DiskShelf` (`JBOD`) | Rack (`2U`) | `180W` · 1 AC in | `sas0`, `sas1`, `mgmt0` (`3`) | End Device, Storage (`NasConfig`: default `JBOD / ZFS Pool`, 192 TB, 12 bays); `sas0`/`sas1` skip auto-DHCP | High-capacity expansion enclosure chained to NAS/SAN/servers via `sas0`/`sas1` plus out-of-band `mgmt0`. |
| 27 | **Backup / Tape Lib**<br>`BackupAppliance` (`BKP`) | Rack (`2U`) | `110W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device, Storage (`NasConfig`: default `LTO-9 Tape Library`, 240 TB, 8 bays) | Target for bulk `Backup` traffic flows and immutable disaster-recovery vaulting. |
| 28 | **Dedicated NVR**<br>`Nvr` (`NVR`) | Rack (`2U`) | `130W` · 1 AC in | `eth0`, `eth1`, `cam0`, `cam1` (`4`) | End Device, Storage (`NasConfig`: default `RAID 5 (NVR)`, 64 TB, 8 bays) | Surveillance video recorder target for `Video` streams from `IP Security Camera` and `PTZ Dome Camera` fleets (great with VLAN 20 camera isolation!). |

---

### Category 6: `RACK MGMT & TIMING` (3 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 29 | **Serial Console Server**<br>`TerminalServer` (`TERM`) | Rack (`1U`) | `30W` · 1 AC in | `eth0`, `tty0`–`tty5` (`7`) | End Device (`tty0`–`tty5` skip auto-DHCP) | Out-of-band (OOB) serial RS-232 console hub on a `Green` Cat5e management network (`VLAN 99`) for emergency switch/router recovery. |
| 30 | **Rack KVM Switch**<br>`KvmSwitch` (`KVM`) | Rack (`1U`) | `25W` · 1 AC in | `mgmt0`, `kvm0`–`kvm3` (`5`) | End Device (`kvm0`–`kvm3` skip auto-DHCP) | Local/IP keyboard-video-mouse crash-cart switch connecting up to 4 rack servers (`kvm0`–`kvm3`) with `mgmt0` IP access. |
| 31 | **PTP Grandmaster**<br>`PtpClock` (`PTP`) | Rack (`1U`) | `35W` · 1 AC in | `eth0`, `eth1`, `pps0` (`3`) | End Device (`pps0` skips auto-DHCP) | Precision Time Protocol (IEEE 1588) GNSS/atomic timing source for financial trading, telecom, or distributed AI cluster sync. |

---

### Category 7: `POWER DISTRIBUTION` (6 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 32 | **Wall Outlet (Mains)**<br>`PowerSource` (`MAINS`) | Floor | `0W` own · **Power Source** (`0 AC in`, **4 AC out**, `2400W` default max, slider `200–3600W`) | None (`0`) | Utility AC power origin (starts energized; breaker toggleable in Inspector) | Primary utility power origin for every topology; toggle `Mains Breaker ON` OFF to test UPS battery ride-through or ATS generator failover. |
| 33 | **Circuit Breaker Panel**<br>`CircuitBreaker` (`BRK`) | Floor | `0W` own · **Power Dist** (`1 AC in`, **6 AC out** `CB-1..CB-6`, `4800W` Main max, slider `200–10000W`; `1800W`/15A per branch default) | None (`0`) | 6-pole selective branch-before-main load center with live canvas toggle switches & right-edge lugs | Essential for multi-rack or high-wattage labs; demonstrates selective branch isolation (15A/20A/30A) vs. Main panel overload. |
| 34 | **Diesel Generator**<br>`DieselGenerator` (`GEN`) | Floor | `0W` own · **Power Source** (`0 AC in`, **6 AC out**, `12000W` default max, slider `200–20000W`) | `mgmt0` (`1`) | Backup AC power origin (starts energized; toggle `Generator Engine ON` to put on standby) | Pair with an `Auto Transfer Switch (ATS)` as Feed B (or auto-start via NOC Automation `NodeLostPower` → `SetPowerSwitch`) for high-availability power plants. |
| 35 | **Auto Transfer Switch**<br>`Ats` (`ATS`) | Rack (`1U`) | `10W` own · **Power Dist** (**2 AC in** Feed A/B, **6 AC out**, `2400W` default max, slider `200–6000W`) | `mgmt0` (`1`) | Dual-feed A/B automatic failover power switch (prefers live Mains/Gen Feed A, seamlessly fails over to Feed B) | Mount in critical racks to give single-cord gear (PDU/UPS/servers) zero-downtime redundancy between Utility Mains and Diesel Generator. |
| 36 | **Rack UPS**<br>`Ups` (`UPS`) | Rack (`2U`) | `15W` own · **Power Dist** (`1 AC in`, **4 AC out**, `1500W` default max, slider `200–3600W`, `0–100%` battery) | `mgmt0` (`1`) | Uninterruptible battery backup (auto-discharges on mains loss, auto-recharges on mains return, Syslog & Automation triggers) | Place between Mains/ATS and your Rack PDU so core routing/switching rides out utility outages; watch live `battery_pct` drain under load! |
| 37 | **Rack PDU**<br>`Pdu` (`PDU`) | Rack (`1U`) | `5W` own · **Power Dist** (`1 AC in`, **8 AC out**, `1800W` default max, slider `200–3600W`) | `mgmt0` (`1`) | 8-outlet rack power distribution strip | Fan out 1 upstream UPS/ATS/Breaker feed to up to 8 devices inside a rack cabinet cleanly. |

---

### Category 8: `COOLING & ENV` (2 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 38 | **In-Row Cooling (CRAC)**<br>`CoolingUnit` (`CRAC`) | Floor | `650W` · 1 AC in | `mgmt0` (`1`) | End Device (high-draw facility HVAC/cooling telemetry unit) | Place beside high-density compute racks (`AI Training Node` / `Hypervisor`) on its own dedicated `CircuitBreaker` branch circuit to model facility cooling power budgets (`650W`). |
| 39 | **Env Sensor Bar**<br>`EnvSensorBar` (`ENV`) | Rack (`1U`) | `10W` · 1 AC in | `eth0` (`1`) | End Device (rack temperature & humidity telemetry sensor) | Lightweight 1U OOB telemetry appliance connected to a `Green` Cat5e management switch. |

---

### Category 9: `WAN, MODEMS & ISP` (5 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 40 | **Internet / Cloud**<br>`Cloud` (`CLOUD`) | Floor | `0W` · Externally powered (`0 AC in`, always powered) | `wan0`, `wan1` (`2`) | **L3 Router-like**; **`wan0` pre-configured with `8.8.8.8/24`** (supports public ping, NAT reflection, and cloud return routing) | Represents the public Internet/ISP backbone; connect via `Red` Carrier WAN cable to your Firewall/Router `wan0` for immediate `ping 8.8.8.8` tests! |
| 41 | **Cable Modem (DOCSIS)**<br>`CableModem` (`MODEM`) | Floor | `15W` · 1 AC in | `wan0`, `eth0` (`2`) | **L3 Router-like**, WAN Modem (`is_wan_modem() == true`) | Broadband coax demarc device between an ISP (`Cloud` or `CMTS/DSLAM`) and a branch `Router`/`Firewall`. |
| 42 | **CMTS / DSLAM Headend**<br>`CmtsDslam` (`CMTS`) | Rack (`2U`) | `220W` · 1 AC in | `wan0`, `line0`–`line5` (`7`) | **L3 Router-like**, WAN Modem (`is_wan_modem() == true`) | ISP headend concentrator aggregating up to 6 subscriber `Cable Modem` lines (`line0`–`line5`) onto an upstream `wan0` backbone. |
| 43 | **5G / LTE Failover**<br>`CellularModem` (`CELL`) | Floor | `18W` · 1 AC in | `wan0`, `eth0` (`2`) | **L3 Router-like**, WAN Modem (`is_wan_modem() == true`) | Ideal **Backup WAN** link on a dual-WAN `Router`/`Firewall` (`eth2` or `dmz0`) to demonstrate automatic WAN failover when primary broadband drops. |
| 44 | **Satellite / LEO Dish**<br>`SatelliteTerminal` (`SAT`) | Floor | `75W` · 1 AC in | `wan0`, `eth0` (`2`) | **L3 Router-like**, WAN Modem (`is_wan_modem() == true`) | Remote/off-grid primary or tertiary WAN uplink; pair with higher link latency ticks (`20–40t`) to model satellite RTT vs. fiber. |

---

### Category 10: `PoE SOURCING (PSE)` (3 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 45 | **PoE+ Switch 6P**<br>`PoeSwitch` (`POE-SW`) | Rack (`1U`) | `55W` own + delivered PoE · 1 AC in · **`802.3at/bt PSE` (`180W` budget, slider `30–740W`; all 6 ports supply PoE)** | `fa0/1`–`fa0/6` (`6`) | L2 Switch/STP, **PoE PSE** | Go-to branch/closet switch for powering Wi-Fi APs, IP cameras, VoIP phones, and even 1–3 PoE++ devices over `Cyan` Cat6 / `Yellow` Cat6A. |
| 46 | **PoE++ Switch 24P**<br>`PoeCoreSwitch` (`POE24`) | Rack (`2U`) | `115W` own + delivered PoE · 1 AC in · **`802.3bt High-Power PSE` (`740W` budget, slider `60–1480W`; all 24 ports supply PoE)** | `gi0/1`–`gi0/24` (`24`) | L2 Switch/STP, **PoE PSE** | High-density campus/smart-building PoE++ switch capable of driving full fleets of PTZ cameras, LED panels, and digital signage. |
| 47 | **PoE++ Injector**<br>`PoeInjector` (`POE-INJ`) | Floor | `10W` own + delivered PoE · 1 AC in · **`802.3bt PSE` (`60W` budget, slider `15–90W`; ONLY `poe0` supplies PoE!)** | `data0`, `poe0` (`2`) | L2 Switch/STP (2-port midspan), **PoE PSE** | Add PoE power to a single endpoint from a non-PoE switch: patch Switch → `data0`, and **`poe0`** → PoE PD (do not swap `data0` and `poe0`!). |

---

### Category 11: `WIRELESS & RF` (4 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 48 | **WLAN Controller**<br>`WlanController` (`WLC`) | Rack (`1U`) | `70W` · 1 AC in | `eth0`, `eth1`, `mgmt0` (`3`) | End Device, **DHCP Server** (`supports_dhcp_server() == true`) | Central wireless controller managing enterprise `Wi-Fi 6 Access Point` fleets and optionally serving wireless client DHCP pools. |
| 49 | **Wi-Fi 6 Access Point**<br>`WifiAp` (`AP`) | Floor | `15W` · **`802.3at PoE+` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (works on `Green` Cat5e 15W, `Cyan` Cat6 60W, or `Yellow` Cat6A 90W) | Standard ceiling-mounted wireless AP powered over Ethernet from a `PoE+ Switch` or `PoE++ Injector`. |
| 50 | **PtP Wireless Bridge**<br>`WirelessBridge` (`BRIDGE`) | Floor | `22W` · **`802.3at PoE+` PD** (`0 AC in`) | `eth0`, `rf0` (`2`) | End Device, **PoE PD** (needs **`Cyan` Cat6 or `Yellow` Cat6A** — exceeds `Green` Cat5e 15W limit!); `rf0` skips auto-DHCP | Point-to-point rooftop microwave/RF backhaul between buildings; great test case showing why Cat5e (`15W`) fails on a `22W` PoE+ load. |
| 51 | **RF / LoRaWAN Gateway**<br>`LoraGateway` (`LORA`) | Floor | `14W` · **`802.3at PoE+` PD** (`0 AC in`) | `eth0`, `rf0` (`2`) | End Device, **PoE PD** (`14W` fits on Cat5e/Cat6/Cat6A); `rf0` skips auto-DHCP | Sub-GHz IoT telemetry gateway for smart-campus, agriculture, or industrial sensor backhaul. |

---

### Category 12: `PHYSICAL SECURITY` (3 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 52 | **IP Security Camera**<br>`IpCamera` (`CAM`) | Floor | `12W` · **`802.3af PoE` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (`12W` fits on Cat5e/Cat6/Cat6A) | Fixed surveillance camera; pair with `NVR` for `Video` traffic flows and use the **Isolate Cameras (VLAN 20)** playbook! |
| 53 | **PTZ Dome Camera**<br>`PtzCamera` (`PTZ`) | Floor | `45W` · **`802.3bt PoE++` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (needs **`Cyan` Cat6 60W or `Yellow` Cat6A 90W** — fails on Cat5e 15W!) | High-power pan-tilt-zoom motorized camera ideal for testing PoE++ wattage budgets and cable PoE caps. |
| 54 | **Door Access Ctrl**<br>`AccessController` (`DOOR`) | Floor | `18W` · **`802.3at PoE+` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (needs **`Cyan` Cat6 or `Yellow` Cat6A** — fails on Cat5e 15W!) | RFID badge/magnetic-lock door controller that belongs on an isolated physical-security VLAN backed by a UPS-protected PoE switch. |

---

### Category 13: `VOICE & TELEPHONY` (4 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 55 | **PBX / VoIP Gateway**<br>`VoipPbx` (`PBX`) | Rack (`1U`) | `55W` · 1 AC in | `eth0`, `wan0`, `fxo0`, `fxo1` (`4`) | End Device (`fxo0`/`fxo1` skip auto-DHCP) | Central SIP/Asterisk call manager & PSTN FXO gateway serving office VoIP phones and intercoms. |
| 56 | **VoIP Desk Phone**<br>`VoipPhone` (`VOIP`) | Floor | `7W` · **`802.3af PoE` PD** (`0 AC in`) | `eth0`, `pc0` (`2`) | End Device, **PoE PD** (`7W` fits on Cat5e/Cat6/Cat6A) | Low-wattage desktop SIP handset with a secondary `pc0` port (note: `VoipPhone` is an end device, not an L2 pass-through switch). |
| 57 | **VoIP Conference Phone**<br>`ConferencePhone` (`CONF`) | Floor | `12W` · **`802.3af PoE` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (`12W` fits on Cat5e/Cat6/Cat6A) | Meeting-room SIP spider phone powered cleanly via single-cable PoE. |
| 58 | **IP Intercom / Paging**<br>`IpIntercom` (`PA`) | Floor | `10W` · **`802.3af PoE` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (`10W` fits on Cat5e/Cat6/Cat6A) | Entryway door intercom / ceiling PA horn for physical security & facility paging topologies. |

---

### Category 14: `PoE IoT & BUILDING` (3 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 59 | **IoT Sensor Hub**<br>`IotSensor` (`IOT`) | Floor | `4W` · **`802.3af PoE` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (`4W` — lowest-draw PoE device) | Ultra-low-power environmental/occupancy telemetry sensor for smart-building and IoT segmentation labs. |
| 60 | **PoE Smart LED Panel**<br>`PoeLighting` (`LED`) | Floor | `35W` · **`802.3bt PoE++` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (needs **`Cyan` Cat6 or `Yellow` Cat6A**) | Smart-building PoE++ ceiling luminaire; great for demonstrating rapid PoE switch budget consumption across a floor. |
| 61 | **Digital Signage**<br>`DigitalSignage` (`SIGN`) | Floor | `50W` · **`802.3bt PoE++` PD** (`0 AC in`) | `eth0` (`1`) | End Device, **PoE PD** (`50W` — highest-draw PoE PD; needs **`Cyan` Cat6 60W or `Yellow` Cat6A 90W**) | Lobby/kiosk display powered solely over Cat6/Cat6A; 4 displays (`200W`) immediately exceed a default 180W `PoeSwitch` budget! |

---

### Category 15: `COMPUTING ENDPOINTS` (7 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 62 | **PC / Desktop**<br>`Pc` (`PC`) | Floor | `150W` · 1 AC in | `eth0` (`1`) | End Device (auto-DHCP client) | Standard workstation endpoint for beginner ping, ARP, DHCP, DNS, VLAN, and NAT labs. |
| 63 | **Laptop**<br>`Laptop` (`LAPTOP`) | Floor | `65W` · 1 AC in | `eth0` (`1`) | End Device (auto-DHCP client) | Portable office/guest user host (lower power draw than a desktop PC). |
| 64 | **Pro Workstation**<br>`Workstation` (`WS`) | Floor | `350W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device (dual-NIC auto-DHCP client) | Heavy CAD/render tower (`350W`) with dual NICs for multi-homed LAN + dedicated NAS/storage network labs. |
| 65 | **Thin Client / VDI**<br>`ThinClient` (`VDI`) | Floor | `20W` · 1 AC in | `eth0` (`1`) | End Device (auto-DHCP client) | Low-power (`20W`) virtual desktop endpoint connecting back to rack-mounted `Hypervisor Host` clusters. |
| 66 | **Smartphone**<br>`Smartphone` (`PHONE`) | Floor | `5W` · 1 AC in | `wlan0` (`1`) | End Device (auto-DHCP client; `wlan0` port) | Mobile client endpoint representing wireless staff/guest devices (wired logically via patch cable in the sim). |
| 67 | **Tablet**<br>`Tablet` (`TAB`) | Floor | `12W` · 1 AC in | `wlan0` (`1`) | End Device (auto-DHCP client; `wlan0` port) | Mobile slate endpoint for retail, hospital, or guest Wi-Fi VLAN scenarios. |
| 68 | **Single-Board PC**<br>`SingleBoardPc` (`SBC`) | Floor | `10W` · 1 AC in | `eth0` (`1`) | End Device (auto-DHCP client) | Raspberry Pi / homelab jump box or lightweight monitoring probe (`10W`). |

---

### Category 16: `OFFICE & MEDIA` (4 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 69 | **Network Printer**<br>`NetworkPrinter` (`PRT`) | Floor | `120W` · 1 AC in | `eth0` (`1`) | End Device (auto-DHCP client) | Shared office MFP printer; great example for static IP assignment or DHCP + DNS hostname (`prt-1.lan`). |
| 70 | **POS Terminal**<br>`PosTerminal` (`POS`) | Floor | `45W` · 1 AC in | `eth0`, `aux0` (`2`) | End Device (`aux0` skips auto-DHCP) | Retail checkout register; ideal for teaching PCI-DSS VLAN segmentation and Firewall ACL isolation from Guest Wi-Fi. |
| 71 | **Smart TV / Display**<br>`SmartTv` (`TV`) | Floor | `110W` · 1 AC in | `eth0` (`1`) | End Device (auto-DHCP client) | Conference room display or media streamer consuming `Video` traffic flows. |
| 72 | **Game Console**<br>`GameConsole` (`GAME`) | Floor | `180W` · 1 AC in | `eth0` (`1`) | End Device (auto-DHCP client) | High-throughput home/dorm LAN client (`180W`) for NAT, port forwarding, and latency sensitivity demonstrations. |

---

### Category 17: `INDUSTRIAL & EDGE` (3 Items)

| # | Palette Name & `NodeKind` (Prefix) | Form Factor | Power Draw & Power/PoE Role | Exact Named Ports (Count) | Capabilities | When to Recommend (AI Teaching Tip) |
| :-: | :--- | :--- | :--- | :--- | :--- | :--- |
| 73 | **Self-Service Kiosk**<br>`Kiosk` (`KIOSK`) | Floor | `85W` · 1 AC in | `eth0` (`1`) | End Device (auto-DHCP client) | Public-facing touchscreen terminal that should be locked down via Firewall ACL to reach only its backend `App Server`. |
| 74 | **Industrial PLC**<br>`IndustrialPlc` (`PLC`) | Floor | `35W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device (dual-NIC auto-DHCP client) | Factory SCADA / OT controller for Purdue-model IT/OT firewall segmentation and high-reliability industrial labs. |
| 75 | **Edge AI Box**<br>`EdgeNode` (`EDGE`) | Floor | `90W` · 1 AC in | `eth0`, `eth1` (`2`) | End Device (dual-NIC auto-DHCP client) | Rugged field inference box (Jetson-class) processing live feeds from `IP Security Camera` / `IoT Sensor Hub` units locally. |

---

## 3. Physical Patch Cable Physics & Media Compatibility Matrix

Packet Forge models **6 physical patch cable media** (`CableColor::ALL` in `crates/sim-core/src/topology.rs`). Cable choice is NOT merely cosmetic — it enforces real **bandwidth capacity, propagation latency, per-direction queue depth, PoE wattage limits, maximum signal reach, and optical/fabric media compatibility**.

### 3.1 Complete `CableColor` Specifications (`CableColor::spec()`)

| `CableColor` | Short Type | `standard` | `speed_label` | `bandwidth_mbps` | `default_latency_ticks` | `poe_max_watts` | `max_reach_px` (`max_reach_label`) | Distance Scale (`format_run_meters`) | `max_in_flight` *(per dir)* | `is_optical` | Recommended Use Cases |
| :--- | :---: | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :--- |
| **`Cyan`** *(default)* | `LAN` | `Cat6 Copper` | `1 Gbps` | `1000.0` | `12` | **`60W`** | `Some(1200.0)` (`100m`) | `px / 12.0` (min `0.5m`) | `4` | `false` | General LAN drops, PCs, PoE / PoE+ / PoE++ endpoints up to 60W (covers all 12 PoE PDs!). |
| **`Yellow`** | `Uplink` | `Cat6A Shielded` | `10 Gbps` | `10_000.0` | `7` | **`90W`** | `Some(1400.0)` (`100m`) | `px / 14.0` (min `0.5m`) | `8` | `false` | Switch-to-router uplinks, 10G copper servers, high-power PoE++ (`90W` IEEE 802.3bt Type 4), slightly longer reach (`1400 px`). |
| **`Green`** | `Mgmt` | `Cat5e Mgmt` | `100 Mbps` | `100.0` | `18` | **`15W`** | `Some(1100.0)` (`100m`) | `px / 11.0` (min `0.5m`) | `2` | `false` | Out-of-band `mgmt0` links, Serial Console/KVM, low-power `802.3af` PoE (`<= 15W`). **Saturates quickly** (`100 Mbps`) — great for teaching bandwidth bottlenecks! |
| **`Violet`** | `DAC` | `SFP28 DAC Twinax` | `25 Gbps` | `25_000.0` | `4` | **`0W`** *(No PoE)* | `Some(550.0)` (`5m`) | `px / 110.0` (min `0.5m`) | `16` | `false` | Intra-rack 25G server/storage links & **InfiniBand `ib*` intra-rack RDMA links**. Strict **`5m` (`550 px`) max reach** — fails across distant racks! |
| **`Orange`** | `Fiber` | `OM4/OS2 Optical Fiber` | `100 Gbps` | `100_000.0` | `3` | **`0W`** *(No PoE)* | `None` (`10 km`) | `px / 10.0` (min `1.0m`) | `32` | **`true`** | Long-distance cross-canvas trunks, 100G spine/aggregation, **mandatory for Fibre Channel `fc*`**, valid for **InfiniBand `ib*`**, fastest latency (`3t`). |
| **`Red`** | `WAN` | `Carrier WAN / DMZ` | `10 Gbps` | `10_000.0` | `16` | **`0W`** *(No PoE)* | `None` (`Unlimited`) | `px / 10.0` (min `1.0m`) | `8` | `false` | Router/Firewall-to-Cloud WAN uplinks, ISP demarc circuits, DMZ interconnects across arbitrary canvas distances. |

> **Latency Customization & Congestion Physics (`engine.rs`):**
> - You can override any cable's `latency_ticks` in the Link Inspector (`2..=40` slider); changing latency immediately recomputes **STP path cost**, **OSPF shortest-path metrics**, and **VPN tunnel paths** (`recompute_stp()`, `recompute_ospf()`, `recompute_vpn_tunnels()`).
> - **Bandwidth Saturation:** Weighted synthetic traffic flows (`TrafficKind` with `mbps_weight > 0`) are summed per link direction. If offered Mbps exceeds `spec.bandwidth_mbps`, excess frames are dropped (`saturated_drops += 1`, `utilization_pct = 100%`), triggering a debounced `WARN` `LINK` Syslog alert and a `Link Saturated` fault with a 1-click `SwitchLinkCable` upgrade QuickFix (`Yellow` 10G or `Orange` 100G).
> - **In-Flight Queue Cap:** Standard control/ping packets are capped at `spec.max_in_flight` concurrent frames per direction (`2` on Cat5e up to `32` on Fiber). Weighted traffic streams use `spec.max_in_flight.max(8)` so traffic flows cleanly saturate bandwidth rather than stalling prematurely on a small frame queue.

---

### 3.2 Media Compatibility & Physical Fault Rules (`Simulation::link_health()`)

Every time a frame is transmitted (`enqueue_frame`), STP/OSPF/VPN recalculates, or the power grid updates, `Simulation::link_health(link_id)` evaluates physical-layer checks in strict priority order:

| Priority | Condition Checked | Resulting `LinkHealth` | Badge & Severity | Behavior & Automatic QuickFix (`recommended_cable_for_link`) |
| :---: | :--- | :--- | :--- | :--- |
| **1** | `!link.up` (Carrier unchecked in Link Inspector) | `LinkHealth::AdminDown` | `LINK DOWN` | Drops all frames; cuts PoE; excludes link from STP/OSPF/L2 discovery. |
| **2** | Either endpoint port starts with **`fc`** (`San:fc0`, `SanSwitch:fc0..fc7`) AND `!spec.is_optical` | `LinkHealth::MediaMismatch` | `MEDIA MISMATCH` (**Critical**) | **Only `Orange` Optical Fiber is valid** for Fibre Channel `fc*` ports. Any copper/DAC/WAN cable drops all packets, emits `CRIT` `LINK` Syslog, and offers 1-click QuickFix → **`Orange` (Fiber)**. |
| **3** | Either endpoint port starts with **`ib`** (`InfinibandSwitch:ib0..ib11`, `AiTrainingNode:ib0..ib1`) AND cable is NOT `Orange` or `Violet` | `LinkHealth::MediaMismatch` | `MEDIA MISMATCH` (**Critical**) | **Only `Orange` Fiber or `Violet` DAC Twinax are valid** for InfiniBand `ib*` ports. Any `Cyan`/`Yellow`/`Green`/`Red` cable drops all packets, emits `CRIT` `LINK` Syslog, and offers 1-click QuickFix → **`Orange` (Fiber)**. |
| **4** | `spec.max_reach_px` is `Some(max_px)` AND `link_length_px(link_id) > max_px` | `LinkHealth::ExceedsMaxReach` | `MAX REACH` (**Critical**) | Signal attenuation drops all packets AND blocks PoE delivery! Emits `CRIT` `LINK` Syslog and offers 1-click QuickFix → **`Cyan`** (if PoE `<=60W` & `<=1200px`), **`Yellow`** (if PoE `<=90W` & `<=1400px`), else **`Orange` (Fiber)**. |
| **5** | Connected PSE (`port_supplies_poe`) ↔ PoE PD AND `spec.poe_max_watts < pd.power_draw_watts()` | *(Link stays `LinkHealth::Ok` for data, but `link_poe_issue()` triggers!)* | `PoE Cable Mismatch` (**Warning**) | **Data path would be valid, EXCEPT the PD never powers on**, so the PD stays dead (`NO PoE POWER`). Offers 1-click QuickFix → **`Cyan`** (`<=60W` & `<=1200px`) or **`Yellow`** (`<=90W` & `<=1400px`). |

#### Port-Prefix Compatibility Matrix at a Glance

| Port Prefix | Devices Using Prefix | `Cyan` (Cat6 1G) | `Yellow` (Cat6A 10G) | `Green` (Cat5e 100M) | `Violet` (25G DAC) | `Orange` (100G Fiber) | `Red` (10G WAN) | Auto-DHCP Client on End Devices? |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **`fc*`** | `San`, `SanSwitch` | Mismatch | Mismatch | Mismatch | Mismatch | **VALID (Required)** | Mismatch | No (`false`) |
| **`ib*`** | `InfinibandSwitch`, `AiTrainingNode` | Mismatch | Mismatch | Mismatch | **VALID** *(<=5m)* | **VALID** | Mismatch | Yes (`true`) |
| **`sas*`** | `DiskShelf` (`sas0`, `sas1`) | Valid | Valid *(rec.)* | Valid | Valid *(rec., <=5m)* | Valid | Valid | No (`false`) |
| **`sfp*`** | `AggregationSwitch`, `MediaConverter` | Valid | Valid | Valid | Valid *(<=5m)* | Valid *(rec.)* | Valid | N/A (L2 switches) |
| **PoE PD `<= 15W`** | `IotSensor` (4W), `VoipPhone` (7W), `IpIntercom` (10W), `IpCamera`/`ConferencePhone` (12W), `LoraGateway` (14W), `WifiAp` (15W) | **PoE OK** (`60W`) | **PoE OK** (`90W`) | **PoE OK** (`15W`) | No PoE (`0W`) | No PoE (`0W`) | No PoE (`0W`) | Yes (`true`) |
| **PoE PD `16W–50W`** | `AccessController` (18W), `WirelessBridge` (22W), `PoeLighting` (35W), `PtzCamera` (45W), `DigitalSignage` (50W) | **PoE OK** (`60W`) | **PoE OK** (`90W`) | **PoE Blocked** (`15W < draw`) | No PoE (`0W`) | No PoE (`0W`) | No PoE (`0W`) | Yes (`true`) |
| **Other Ethernet / WAN / Mgmt** | `eth*`, `fa0/*`, `gi0/*`, `p01..p12`, `wan*`, `lan0`, `dmz0`, `clean0`, `vip0`, `srv*`, `iscsi*`, `cam*`, `line*`, `data0`, `pc0`, `mgmt0`, `wlan0` | Valid | Valid | Valid | Valid *(<=5m)* | Valid | Valid | Yes (`true`); except `tty*`, `kvm*`, `pps*`, `fxo*`, `aux*`, `rf*` (`false`) |

### 3.3 How Cable Waypoints Affect `ExceedsMaxReach` (and How to Fix It)

`Simulation::link_length_px()` measures the **full polyline distance** from `device_world_pos(node_a)` through every custom bend point in `link.waypoints` to `device_world_pos(node_b)`.

- **Hidden Gotcha:** Even if two racks sit only `400 px` apart, dragging a `Violet` 25G DAC cable (`550 px` / `5m` max) around a long detour loop pushes `link_length_px()` past `550.0 px` and instantly triggers **`ExceedsMaxReach`** — dropping packets and shutting off PoE on copper runs!
- **4 Ways to Fix `ExceedsMaxReach`:**
  1. **Click `Reset Path`** in the **Link Inspector** (or right-click the cable on canvas → **`Reset Cable Routing`**) — clears all detour waypoints and immediately recomputes link health & PoE power.
  2. **Remove individual bend handles** — right-click a specific `+` waypoint handle on the cable to delete just that detour.
  3. **Move devices/racks closer** on the canvas — releasing a drag immediately recomputes `link_health()` and the power grid.
  4. **Upgrade the cable medium** — switch to `Yellow` Cat6A (`1400 px`), `Orange` Optical Fiber (unlimited / `10 km`), or `Red` WAN (unlimited) in the Link Inspector, or click the 1-click **`Fix`** button (`QuickFix::SwitchLinkCable`).

---

## 4. Power Grid, Circuit Breakers, ATS, UPS, PDU & PoE Mechanics

Packet Forge runs a deterministic, multi-pass DC/AC electrical graph solver (`Simulation::recompute_power_grid_internal()` in `crates/sim-core/src/engine.rs`) every time power wiring changes, switches flip, breakers reset, or a simulation tick advances.

```mermaid
flowchart LR
    Mains["Wall Outlet (Mains)\n0 in / 4 out · 2400W"] --> Brk["Circuit Breaker Panel\n1 in / 6 branch out · 4800W Main"]
    Gen["Diesel Generator\n0 in / 6 out · 12000W"] -->|"Feed B (Backup)"| Ats["Auto Transfer Switch (ATS)\n2 in (A/B) / 6 out · 2400W"]
    Brk -->|"CB-1..CB-6 (15A/20A/30A)\nFeed A (Primary)"| Ats
    Ats --> Ups["Rack UPS (Battery)\n1 in / 4 out · 1500W · 0-100%"]
    Ups --> Pdu["Rack PDU\n1 in / 8 out · 1800W"]
    Pdu --> Gear["Servers / Routers / Switches\n(1 AC in each)"]
    Pdu --> PoeSw["PoE+ / PoE++ Switch (PSE)\n180W / 740W PoE Budget"]
    PoeSw -->|"Cat6 (60W) / Cat6A (90W)\nEthernet + PoE"| Pd["PoE PDs (0 AC in)\nAPs, Cameras, Phones, LEDs"]
```

### 4.1 Electrical Topology Rules & Limits

- **Valid Power Sources (`can_supply_power() == true`):** `PowerSource`, `DieselGenerator`, `CircuitBreaker`, `Ats`, `Ups`, `Pdu`.
- **Power Input Cardinality (`max_power_inputs()`):**
  - **`0` inputs (no AC cord accepted):**
    - Power origins: `PowerSource` (Wall Mains), `DieselGenerator`.
    - Externally powered: `Cloud` (always powered).
    - Passive hardware: `PatchPanel`, `BlankingPanel`, `CableManager` (always powered, `0W`).
    - All **12 PoE PDs** (`is_poe_pd() == true`): attempting to connect an AC power cord displays an explicit error reminding you to connect an Ethernet patch cable from a PoE Switch or PoE Injector instead!
  - **`2` inputs:** **`Ats`** (`Feed A` primary + `Feed B` backup for automatic A/B failover).
  - **`1` input:** Every other powered device (`CircuitBreaker`, `Ups`, `Pdu`, all switches, routers, firewalls, servers, storage, modems, cooling, endpoints).
- **Power Outlet Capacity (`max_power_outlets()`) & Default / Slider Breaker Limits:**

| Power Device (`NodeKind`) | Own Draw | AC Inputs | AC Outlets (`max_power_outlets`) | Default `max_watts` | Inspector Slider Range | Extra Features |
| :--- | :---: | :---: | :---: | :---: | :---: | :--- |
| `PowerSource` (Mains) | `0W` | `0` | **4** | `2400W` | `200–3600W` | Utility AC origin; `Mains Breaker ON` switch |
| `DieselGenerator` | `0W` | `0` | **6** | `12000W` | `200–20000W` | Standby AC origin; `Generator Engine ON` switch; `mgmt0` |
| `CircuitBreaker` | `0W` | `1` | **6** *(CB-1..CB-6)* | `4800W` (Main) | `200–10000W` (Main) | 6 independent branch breakers (`1800W`/15A, `2400W`/20A, `3600W`/30A) |
| `Ats` | `10W` | **2** *(A/B)* | **6** | `2400W` | `200–6000W` | Dual-feed automatic failover; `mgmt0` |
| `Ups` | `15W` | `1` | **4** | `1500W` | `200–3600W` | `0–100%` battery backup; charges/drains per tick; `mgmt0` |
| `Pdu` | `5W` | `1` | **8** | `1800W` | `200–3600W` | 8-outlet rack power strip; `mgmt0` |

- **Cycle Prevention & Zero Double-Counting:**
  - `Simulation::would_create_power_cycle()` performs an upstream BFS (across both ATS feeds) and rejects any cord that would form an electrical feedback loop (`"Cannot create a power feedback loop"`).
  - `Simulation::total_active_watts()` sums the active draw of all energized non-supply devices plus the own overhead draw of energized `Ups` (`15W`), `Pdu` (`5W`), and `Ats` (`10W`), guaranteeing zero double-counting in the NOC dashboard.
  - When a device loses power, its volatile RAM clears immediately (`mac_table`, `arp_cache`, `pending_arp`, `pending_dns_pings`, DHCP client state, and NAT/LB sessions); when power returns, DHCP clients automatically kick off fresh discovery!

---

### 4.2 6-Pole `CircuitBreaker` Load Center Deep Dive

The `CircuitBreaker` (`BRK-*`) is a realistic floor-standing 6-pole electrical distribution cabinet (`196×218` world units) with a **Main Breaker** plus **6 independent Branch Circuit Breakers (`CB-1`..`CB-6`)**:

- **Main Breaker:** Default `4800W` (`200–10000W` Inspector slider), controlled by `power.power_switch` (`Panel Breaker ON`) and `power.tripped`.
- **6 Branch Circuits (`BreakerCircuit`, `slot: 1..=6`):**
  - Default label: `"CB-1"`..`"CB-6"` (customizable in the Inspector, e.g. `"RACK-A"`, `"COOLING"`, `"ATS-A"`).
  - Default rating: **`1800W`** (**`15A`**). One-click Inspector presets: **`15A` (`1800W`)**, **`20A` (`2400W`)**, **`30A` (`3600W`)**.
  - **Nominal US 120V Amps Formula (`BreakerCircuit::amps_approx()`):** `(max_watts + 60) / 120` (integer rounding: `1800W -> 15A`, `2400W -> 20A`, `3600W -> 30A`).
  - A branch conducts power only when `c.is_closed()` (`c.enabled && !c.tripped`) AND the panel itself is energized (`is_powered`).
- **Selective Branch-Before-Main Coordination:**
  - The solver runs up to **6 passes** (`pass in 0..6`, tripping allowed on passes `0..5`).
  - On each pass, it computes exact downstream load for every active branch circuit (`circuit_loads[(panel_id, slot)]`) and every upstream supply.
  - **Pass D trips overloaded branch breakers FIRST:** if any closed branch has `cload > c.max_watts`, ONLY that branch trips (`c.tripped = true`), setting `branch_tripped_this_pass = true` and **skipping Main breaker evaluation on that pass**.
  - On the next pass, the faulted branch's load drops to `0W`, keeping the Main Breaker and all other healthy branches (`CB-2..CB-6`) online!
  - **Main Breaker trips ONLY if `!branch_tripped_this_pass`** and total aggregate panel load still exceeds `d.power.max_watts` (e.g., three healthy `1800W` branches drawing `1700W` each = `5100W > 4800W` Main!).
  - Every trip logs a `CRIT` `POWER` Syslog entry and an Event Log drop with a `QuickFix::ResetBreaker` button.
- **How to Connect a Cord to a Specific Branch Lug on the Canvas:**
  - The incoming AC feed plugs into the **left-edge Main socket** (aligned with the Main Breaker bar).
  - Each branch `CB-1`..`CB-6` has its own dedicated **right-edge terminal lug** on the canvas card.
  - Activate the **Power Cord tool (`3` or `E`)** (or work directly in Select mode whenever the Power layer opacity is `>= 30%`), click the specific right-edge lug (`CB-1..CB-6`) to start (or finish) a cord, and click the target device. The toast confirms the assigned slot (e.g., `"Power cord plugged: BRK-1 [CB-2] -> PDU-1"`).
  - If you click the panel body rather than a specific lug, `connect_power_on_circuit(..., None)` automatically assigns the lowest unused slot in `1..=6`. Each branch slot holds at most 1 outgoing cord.
- **All 4 Ways to Reset a Tripped Breaker** *(plus global `Reset Sim`)*:
  1. **Direct Canvas Click (Select mode):** Click the red tripped Main Breaker handle or individual `CB-1..CB-6` toggle switch directly on the `CircuitBreaker` card on the canvas (`toggle_main_breaker()` / `toggle_breaker_circuit()`).
  2. **Inspector Panel (`POWER & ELECTRICAL`):** Select the tripped power device and click **`Reset Main`**, **`Reset All`** (resets Main + all 6 branches via `reset_all_breakers()`), or the red **`RESET TRIP`** button on the specific branch row. *(For non-panel power devices, right-clicking on canvas and toggling `Turn Power Off` → `Turn Power On` also clears `tripped`.)*
  3. **1-Click `Fix` Button (`QuickFix::ResetBreaker`):** Click **`Fix`** in the Inspector fault banner, the `Ctrl+K` Quick Jump **`Faults`** list, or the Event Log drop row (`Reset Breaker CB-<slot>` for a branch trip; `Reset Breaker` for a main/PDU/UPS/ATS/Mains/Generator overload).
  4. **NOC Automation Rule:** Add a rule with trigger **`BreakerTripped`** → action **`ResetAllBreakers`** in the NOC Automation panel to auto-reset breakers after `cooldown_ticks` (note: if the overload has not been shed or rated higher, it will trip again on the next evaluation!).
  - *(Note: Pressing **`R` (`Reset Sim`)** also resets all `tripped` flags and restores UPS batteries to `100%` as part of resetting transient runtime state.)*

---

### 4.3 `ATS` (Automatic Transfer Switch) Dual-Feed Failover

The 1U rack-mounted `Ats` (`ATS-*`) accepts **up to 2 AC power inputs (`Feed A` and `Feed B`)** and distributes up to **6 AC outputs** (`2400W` default, slider `200–6000W`):

- **Feed Priority & Single-Parent Attribution (`engine.rs:1224-1243`):**
  1. Inputs are evaluated in `PowerLinkId` order (**first connected = `Feed A` / Primary**, **second connected = `Feed B` / Secondary**).
  2. The ATS first selects the earliest feed whose source is backed by live **Mains or Diesel Generator** (`has_mains`) and whose upstream branch breaker is closed.
  3. If neither feed has Mains/Generator power, it falls back to the earliest **energized** feed (e.g., a UPS running on battery).
  4. The entire downstream load of the ATS is attributed exclusively to that single active parent feed — **never double-counted** across both feeds.
- **Seamless Failover & Syslog Telemetry:**
  - When `Feed A` (`Mains` or `CircuitBreaker`) fails while `Feed B` (`DieselGenerator` or secondary Mains) is live, downstream equipment stays continuously energized with zero packet drop or RAM loss!
  - Exact `POWER` Syslog transitions emitted by `ATS`:
    - `Feed A` → `Feed B` (or back): `WARN` `"ATS failover: feed switched <old> -> <new>"`
    - Both feeds lost: `CRIT` `"ATS lost all power feeds (previous feed: <old>)"`
    - Power restored from total outage: `INFO` `"ATS power restored on feed <new>"`
- **Canvas Faceplate Indicators:** The 1U ATS chassis shows live dual-feed `A` / `B` status pills (Green = A live, Gold/Yellow = B live, Red = connected but dead, Slate = unplugged) and `1U ATS <used>/6`.

---

### 4.4 `UPS` Battery Backup Mechanics

The 2U rack-mounted `Ups` (`UPS-*`) provides uninterruptible battery power (`15W` own draw, `1500W` default max load, `4` AC outlets, `battery_pct` in `0.0..=100.0`, starts at `100.0%`):

- **Online vs. On-Battery State:**
  - **Online (`!on_battery`):** Fed by live Mains or Diesel Generator. Supplies downstream gear from AC pass-through and recharges its battery at **`+0.18%` per simulation tick** (clamped to `100.0%`; full `0% -> 100%` recharge takes `~556` ticks).
  - **On Battery (`on_battery == true`):** Activates automatically when upstream Mains/Generator power is lost while `power_switch == true`, `!tripped`, and `battery_pct > 0.0`.
  - **Discharge Formula (per tick when `advance_battery == true`):**
    ```text
    drain_per_tick = 0.025 + (current_load_watts / 1500.0) * 0.25   // percentage points per tick
    ```
    - Idle (`15W` own draw): `0.0275% / tick` (~3,636 ticks from 100%).
    - Half load (`750W`): `0.150% / tick` (~667 ticks from 100%).
    - Full rated load (`1500W`): `0.275% / tick` (~364 ticks from 100%).
  - **Depletion (`0%`):** When `battery_pct` hits `0.0`, the UPS immediately recomputes the power grid, cutting power to itself and all downstream loads, emitting a drop event (`"{name} battery depleted (0%)"`) and a `CRIT` `POWER` Syslog entry.
- **UPS Syslog Thresholds & Hysteresis (`engine.rs:1527-1584`):**
  - Mains lost → Battery: `WARN` `"UPS switched to battery backup ({pct:.0}% remaining)"`
  - Battery → Mains restored: `INFO` `"UPS returned to mains power ({pct:.0}% battery)"`
  - Low Battery (`on_battery && 0 < pct <= 25.0`): `WARN` `"UPS battery low ({pct:.0}% remaining)"` (debounced via `ups_low_warned`; only re-arms once `pct > 30.0` or mains returns!).
  - Battery Depleted (`0%`): `CRIT` `"UPS battery depleted (0%) - output lost"`
  - Progress bar turns red below **`20%`** in the Inspector and on the rack faceplate (`2U BAT <pct>%` vs `2U UPS <pct>%`).
- **Automation Integration:** Pair `RuleTrigger::UpsBatteryBelow { ups, pct }` (fires when `battery_pct <= pct`, clamped `0.0..=100.0`) with `RuleAction::SetPowerSwitch { node: gen_id, on: true }` (auto-start backup generator!) or `RuleAction::LogNocAlert(...)` (see [04 NOC, Automation, Diagnostics & Files](./04-noc-automation-diagnostics-and-files.md)).

---

### 4.5 PoE (Power over Ethernet) Mechanics & Troubleshooting

Power over Ethernet (`IEEE 802.3af / 802.3at / 802.3bt`) is computed in **Pass B.5** of `recompute_power_grid_internal()`:

1. **Eligible PSEs (`is_poe_pse() == true`):**
   - `PoeSwitch`: `180W` default budget (Inspector slider `30–740W`); **all 6 ports** (`fa0/1..fa0/6`) supply PoE.
   - `PoeCoreSwitch`: `740W` default budget (Inspector slider `60–1480W`); **all 24 ports** (`gi0/1..gi0/24`) supply PoE.
   - `PoeInjector`: `60W` default budget (Inspector slider `15–90W`); **ONLY `poe0` supplies PoE** (`data0` does NOT!).
2. **Deterministic Front-Panel Budget Allocation:**
   - Each energized PSE iterates its ports in front-panel order (`fa0/1` first, `gi0/1` first, etc.).
   - If `used_poe + pd.power_draw_watts() <= pse.power.poe_budget_watts`, the PD powers on (`powered_via_poe = true`, `poe_source_node = Some(pse_id)`).
   - **Important:** Delivered `poe_load_watts` is added to the PSE's upstream AC load (`own_watts + poe_load_watts`)! For example, a `PoeSwitch` (`55W`) driving a `WifiAp` (`15W`) + `IpCamera` (`12W`) draws **`82W`** from its upstream PDU/UPS.
3. **Cable PoE Wattage Caps (`spec.poe_max_watts`):**
   - `Green` (Cat5e): **`15W` max** — powers `802.3af` PDs + `LoraGateway` (`14W`) + `WifiAp` (`15W`), but **BLOCKS** `AccessController` (`18W`), `WirelessBridge` (`22W`), `PoeLighting` (`35W`), `PtzCamera` (`45W`), and `DigitalSignage` (`50W`)!
   - `Cyan` (Cat6): **`60W` max** — powers ALL 12 PoE PDs (highest PD is `DigitalSignage` at `50W`).
   - `Yellow` (Cat6A): **`90W` max** — full IEEE 802.3bt Type 4 headroom + 10G speed + `1400 px` reach.
   - `Violet` (DAC), `Orange` (Fiber), `Red` (WAN): **`0W` — CANNOT carry PoE!**

#### Checklist: Why Won't My PoE Camera / Wi-Fi AP Power On?

| # | Root Cause to Check | Exact Symptom / Fault | Fix |
| :-: | :--- | :--- | :--- |
| 1 | **Wrong PSE or non-PoE switch** | Connected to standard `Switch`/`CoreSwitch` instead of `PoeSwitch`/`PoeCoreSwitch`/`PoeInjector` | Move patch cable to a PoE PSE (or insert a `PoeInjector` midspan). |
| 2 | **Swapped `PoeInjector` ports** | PD plugged into `data0` instead of `poe0` | Patch Switch → `data0`, and **`poe0`** → PoE PD. |
| 3 | **Cable cannot carry enough PoE watts** | `PoE Cable Mismatch` warning (`0W` on Fiber/DAC/WAN, or `15W` Cat5e on a `18W–50W` PD) | Switch cable to **`Cyan` (Cat6, 60W)** or **`Yellow` (Cat6A, 90W)** (or click 1-click `Fix`). |
| 4 | **Cable exceeds max reach (`ExceedsMaxReach`)** | Critical `MAX REACH` fault blocks both data and PoE (`>1200 px` Cat6 or `>1400 px` Cat6A) | Click **`Reset Path`** to remove detour waypoints, move PD closer, or upgrade Cat6 → Cat6A (`1400 px`). |
| 5 | **PSE PoE budget exhausted** | Higher-numbered port stays unpowered (`used_poe + draw > poe_budget_watts`) | Increase `PoE Budget` slider in PSE Inspector, move high-wattage PoE++ gear to a `PoeCoreSwitch` (`740W`), or add a `PoeInjector`. |
| 6 | **PSE unpowered / port Admin Down / PD switch OFF** | PSE has no AC power, link `up == false`, port `admin_up == false`, or PD's `Power Switch ON` is unchecked | Energize the PSE via AC cord, enable both ports + link carrier, and verify the PD's `Power Switch ON` checkbox is checked. |

---

## 5. Built-in Templates Catalog (All 5 Presets) & Custom Templates

Open the **Hardware Palette → `Templates` tab** to click-to-stamp or drag-and-drop any of the **5 built-in sub-topologies** (`crates/sim-app/src/templates.rs`). Every built-in template is unit-tested to stamp cleanly with zero skipped rack devices, zero breaker trips, and `LinkHealth::Ok` on every cable.

### 5.1 Built-in Prefabs Summary Table

| # | Template Name (`key`) | Badge | Rack / Floor Contents | Pre-Configured IPv4 Addresses | Power Setup & Load | Ready Immediately? | Best Teaching Use Case |
| :-: | :--- | :---: | :--- | :--- | :--- | :---: | :--- |
| 1 | **Core Network Rack (8U)** (`core_rack`) | `8U` | `CORE-RACK-01` (`8U`): `PDU-CORE-1` (`1U`), `PP-CORE-1` (`2U`), `CSW-CORE-1` (`3U–4U`), `RTR-CORE-1` (`5U`), `FW-EDGE-1` (`6U`) | `RTR-CORE-1`: `eth0=10.0.1.1/24`, `eth1=10.0.0.2/24`, `GW=10.0.0.1`<br>`FW-EDGE-1`: `lan0=10.0.0.1/24`, `dmz0=172.16.10.1/24` | `PDU-CORE-1` → `CSW-CORE-1`, `RTR-CORE-1`, `FW-EDGE-1` (**185W** total) | Plug AC feed into `PDU-CORE-1` | Enterprise core rack with structured Patch Panel, L2 core switch, internal router, and perimeter DMZ firewall. |
| 2 | **Branch PoE Closet (6U)** (`branch_closet`) | `6U+2` | `BRANCH-CLOSET-01` (`6U`): `POE-SW-1` (`1U`), `RTR-BRANCH-1` (`2U`), `UPS-BRANCH-1` (`5U–6U`) + Floor `AP-WIFI6-1`, `CAM-ENTRY-1` | `RTR-BRANCH-1`: `eth0=192.168.10.1/24`<br>`AP-WIFI6-1`: `192.168.10.20/24` (`GW=.1`)<br>`CAM-ENTRY-1`: `192.168.10.21/24` (`GW=.1`) | `UPS-BRANCH-1` → `POE-SW-1`, `RTR-BRANCH-1`; PoE `27W/180W` → AP (`15W`) & Cam (`12W`) (**132W** total) | **Yes** (runs on UPS battery; add Mains to charge!) | Instant working PoE + UPS branch office; test `ping 192.168.10.21` from AP, VLAN 20 camera isolation, and UPS battery drain. |
| 3 | **Storage & SAN Pod (8U)** (`storage_pod`) | `8U` | `STORAGE-POD-01` (`8U`): `PDU-STOR-1` (`1U`), `SANSW-FC-1` (`2U`), `NAS-POOL-1` (`3U–4U`), `SAN-ARRAY-1` (`5U–6U`), `TAPE-LIB-1` (`7U–8U`) | `NAS-POOL-1`: `eth0=10.10.0.10/24`<br>`SAN-ARRAY-1`: `fc0=10.10.0.20/24`<br>`TAPE-LIB-1`: `eth0=10.10.0.30/24` | `PDU-STOR-1` → `SANSW-FC-1`, `NAS-POOL-1`, `SAN-ARRAY-1`, `TAPE-LIB-1` (**535W** total) | Plug AC feed into `PDU-STOR-1` | Optical Fibre Channel (`Orange` 100G Fiber) storage pod; ideal for bulk `Backup` flows and testing `fc*` optical rules. |
| 4 | **8×GPU AI Cluster Pod (10U)** (`ai_gpu_pod`) | `10U` | `AI-GPU-POD-01` (`10U`): `ATS-AI-1` (`1U`), `IBSW-NDR-1` (`2U`), `GPU-NODE-01` (`3U–6U`), `GPU-NODE-02` (`7U–10U`) | `GPU-NODE-01`: `ib0=10.200.0.11/24`<br>`GPU-NODE-02`: `ib0=10.200.0.12/24` | `ATS-AI-1` (**custom `4800W` max**) → `IBSW-NDR-1`, `GPU-NODE-01`, `GPU-NODE-02` (**2990W** total!) | Plug **>=3000W** feed into `ATS-AI-1` | High-density AI/HPC InfiniBand RDMA (`Violet` 25G DAC) rack; teaches why a standard `2400W` Mains outlet trips on a `2990W` GPU rack! |
| 5 | **Redundant A/B Power Plant** (`redundant_power`) | `4U+3` | Floor: `MAINS-FEED-A`, `GEN-STBY-B`, `BRK-PANEL-A` + `PWR-RACK-01` (`4U`): `ATS-AB-1` (`1U`), `UPS-CLEAN-1` (`2U–3U`) | None (`mgmt0` open on Gen, ATS, UPS) | Feed A: `MAINS-FEED-A` → `BRK-PANEL-A` (`CB-1` `"ATS-A"`, `2400W`/20A) → `ATS-AB-1`<br>Feed B: `GEN-STBY-B` → `ATS-AB-1`<br>Bus: `ATS-AB-1` → `UPS-CLEAN-1` (**25W** overhead) | **Yes** (0 faults; live A/B feeds!) | Turn-key dual-feed electrical utility plant; drop next to any other rack template to power it and demo zero-downtime Mains → Generator ATS failover! |

### 5.2 Exact Pre-Wired Patch Cables Inside Built-in Templates

- **`Core Network Rack (8U)`:**
  - `PP-CORE-1:p01` ↔ `CSW-CORE-1:gi0/1` (`Cyan` Cat6 1G — single trunk avoids L2 broadcast loop)
  - `CSW-CORE-1:gi0/24` ↔ `RTR-CORE-1:eth0` (`Yellow` Cat6A 10G uplink)
  - `RTR-CORE-1:eth1` ↔ `FW-EDGE-1:lan0` (`Red` Carrier WAN/DMZ 10G)
- **`Branch PoE Closet (6U)`:**
  - `POE-SW-1:fa0/1` ↔ `RTR-BRANCH-1:eth0` (`Yellow` Cat6A 10G uplink)
  - `POE-SW-1:fa0/2` ↔ `AP-WIFI6-1:eth0` (`Cyan` Cat6 1G + `15W` PoE+)
  - `POE-SW-1:fa0/3` ↔ `CAM-ENTRY-1:eth0` (`Cyan` Cat6 1G + `12W` PoE)
- **`Storage & SAN Pod (8U)`:**
  - `SANSW-FC-1:fc0` ↔ `SAN-ARRAY-1:fc0` (`Orange` 100G Optical Fiber)
  - `SANSW-FC-1:fc1` ↔ `NAS-POOL-1:eth0` (`Orange` 100G Optical Fiber)
  - `SANSW-FC-1:fc2` ↔ `TAPE-LIB-1:eth0` (`Orange` 100G Optical Fiber)
- **`8×GPU AI Cluster Pod (10U)`:**
  - `IBSW-NDR-1:ib0` ↔ `GPU-NODE-01:ib0` (`Violet` 25G SFP28 DAC Twinax)
  - `IBSW-NDR-1:ib1` ↔ `GPU-NODE-02:ib0` (`Violet` 25G SFP28 DAC Twinax)
- **`Redundant A/B Power Plant`:**
  - No data cables (4 AC power cords pre-wired; `5` branch circuits `CB-2..CB-6`, `5` ATS outlets, and `4` UPS outlets remain free for downstream racks).

### 5.3 How User-Saved Custom Templates Work

- **Storage Location:** `~/Downloads/Data/Packet Forge/Templates/*.json` (created automatically by `templates::templates_dir()`).
- **Serialization Format:** Standard pretty-printed `ClipboardData` JSON capturing selected racks, mounted/floor devices, internal patch cables, internal power cords (including `source_circuit` slots), and **all device configurations** (IPs, VLANs/sub-interfaces, STP, DHCP/DNS configs, OSPF, WAN failover, Firewall ACLs/NAT/port forwards, Load Balancer pools, `NasConfig`, breaker ratings) while stripping ephemeral runtime DHCP leases via clipboard sanitization.
- **How to Create One:** Select one or more racks/devices on the canvas, then trigger **Save Selection as Template** via any of 4 entry points:
  1. Hardware Palette → `Templates` tab → **`+ Save Selection as Template`**
  2. Rack Inspector (`RACK QUICK ACTIONS`) or Multi-Selection Inspector → **`+ Save Rack as Template`** / **`+ Save Selection as Template`**
  3. Canvas right-click context menu → **`Save Selection as Template`**
  4. `Ctrl+K` Quick Jump command palette → **`Save Selection as Template`**
- **Naming & Management:** Names are safely sanitized into `<stem>.json` (stripping forbidden filename characters and any trailing `.json`, capped at 80 chars, defaulting to `custom-template.json` if empty). Custom templates appear under **`MY TEMPLATES`** in the `Templates` tab with a refresh button and a top-right `×` delete button; stamping any built-in or custom template remaps all `RackId`/`NodeId`/`PortId`/`LinkId`/`PowerLinkId` cleanly and supports 1-step Undo (`Ctrl+Z`).

---

> **Next Steps:** Ready to configure VLANs, STP, DHCP, DNS, OSPF, NAT, WAF, or Load Balancing on this hardware? Continue to [03 Networking Protocols & Services](./03-networking-protocols-and-services.md). Need to diagnose faults, build automation rules, or understand JSON file hygiene? See [04 NOC, Automation, Diagnostics & Files](./04-noc-automation-diagnostics-and-files.md).
