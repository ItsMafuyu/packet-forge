use crate::device::{Device, NodeKind, ServerRole};
use crate::engine::Simulation;
use crate::types::{Ipv4Addr, LinkId, NodeId, NoteId, PortId, PowerLinkId, RackId, Vec2, ZoneId};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const DEFAULT_LINK_LATENCY_TICKS: u64 = 12;

/// Physical-layer capabilities and constraints for a patch cable type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CableSpec {
    pub standard: &'static str,
    pub speed_label: &'static str,
    pub default_latency_ticks: u64,
    /// Maximum Power over Ethernet wattage this cable can conduct (`0` = no PoE, e.g. Fiber/DAC/WAN).
    pub poe_max_watts: u32,
    /// Maximum signal reach in canvas world units (`None` = unlimited optical/carrier reach).
    pub max_reach_px: Option<f32>,
    /// Human-readable maximum reach label (e.g. `"100m"`, `"5m"`, `"10 km"`).
    pub max_reach_label: &'static str,
    /// Maximum concurrent in-flight frames per direction before link congestion drops packets.
    pub max_in_flight: usize,
    /// True for optical fiber links (required by Fibre Channel `fc0` optical ports).
    pub is_optical: bool,
}

/// Live physical-layer health of a connected patch cable.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkHealth {
    Ok,
    AdminDown,
    MediaMismatch {
        reason: String,
    },
    ExceedsMaxReach {
        length_px: f32,
        max_px: f32,
        reason: String,
    },
}

impl LinkHealth {
    pub fn is_ok(&self) -> bool {
        matches!(self, LinkHealth::Ok)
    }

    pub fn short_badge(&self) -> Option<&'static str> {
        match self {
            LinkHealth::Ok => None,
            LinkHealth::AdminDown => Some("LINK DOWN"),
            LinkHealth::MediaMismatch { .. } => Some("MEDIA MISMATCH"),
            LinkHealth::ExceedsMaxReach { .. } => Some("MAX REACH"),
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            LinkHealth::Ok => None,
            LinkHealth::AdminDown => Some("Cable disconnected (carrier down)"),
            LinkHealth::MediaMismatch { reason } => Some(reason.as_str()),
            LinkHealth::ExceedsMaxReach { reason, .. } => Some(reason.as_str()),
        }
    }
}

/// Color / physical medium type for patch cables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CableColor {
    #[default]
    Cyan,
    Yellow,
    Green,
    Violet,
    Orange,
    Red,
}

impl CableColor {
    pub const ALL: [CableColor; 6] = [
        CableColor::Cyan,
        CableColor::Yellow,
        CableColor::Green,
        CableColor::Violet,
        CableColor::Orange,
        CableColor::Red,
    ];

    pub const fn spec(self) -> CableSpec {
        match self {
            CableColor::Cyan => CableSpec {
                standard: "Cat6 Copper",
                speed_label: "1 Gbps",
                default_latency_ticks: 12,
                poe_max_watts: 60,
                max_reach_px: Some(1200.0),
                max_reach_label: "100m",
                max_in_flight: 4,
                is_optical: false,
            },
            CableColor::Yellow => CableSpec {
                standard: "Cat6A Shielded",
                speed_label: "10 Gbps",
                default_latency_ticks: 7,
                poe_max_watts: 90,
                max_reach_px: Some(1400.0),
                max_reach_label: "100m",
                max_in_flight: 8,
                is_optical: false,
            },
            CableColor::Green => CableSpec {
                standard: "Cat5e Mgmt",
                speed_label: "100 Mbps",
                default_latency_ticks: 18,
                poe_max_watts: 15,
                max_reach_px: Some(1100.0),
                max_reach_label: "100m",
                max_in_flight: 2,
                is_optical: false,
            },
            CableColor::Violet => CableSpec {
                standard: "SFP28 DAC Twinax",
                speed_label: "25 Gbps",
                default_latency_ticks: 4,
                poe_max_watts: 0,
                max_reach_px: Some(550.0),
                max_reach_label: "5m",
                max_in_flight: 16,
                is_optical: false,
            },
            CableColor::Orange => CableSpec {
                standard: "OM4/OS2 Optical Fiber",
                speed_label: "100 Gbps",
                default_latency_ticks: 3,
                poe_max_watts: 0,
                max_reach_px: None,
                max_reach_label: "10 km",
                max_in_flight: 32,
                is_optical: true,
            },
            CableColor::Red => CableSpec {
                standard: "Carrier WAN / DMZ",
                speed_label: "10 Gbps",
                default_latency_ticks: 16,
                poe_max_watts: 0,
                max_reach_px: None,
                max_reach_label: "Unlimited",
                max_in_flight: 8,
                is_optical: false,
            },
        }
    }

    pub const fn default_latency_ticks(self) -> u64 {
        self.spec().default_latency_ticks
    }

    pub fn short_type(self) -> &'static str {
        match self {
            CableColor::Cyan => "LAN",
            CableColor::Yellow => "Uplink",
            CableColor::Green => "Mgmt",
            CableColor::Violet => "DAC",
            CableColor::Orange => "Fiber",
            CableColor::Red => "WAN",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CableColor::Cyan => "LAN — Cat6 1G (12t • PoE 60W • 100m)",
            CableColor::Yellow => "Uplink — Cat6A 10G (7t • PoE++ 90W • 100m)",
            CableColor::Green => "Mgmt — Cat5e 100M (18t • PoE 15W • 100m)",
            CableColor::Violet => "Server — 25G DAC (4t • No PoE • 5m max)",
            CableColor::Orange => "Fiber — 100G Optical (3t • No PoE • 10 km)",
            CableColor::Red => "WAN — 10G Carrier (16t • No PoE • ∞)",
        }
    }

    /// Convert a canvas world-space cable length (px) to a readable simulated physical distance in meters.
    pub fn format_run_meters(self, length_px: f32) -> String {
        let meters = match self {
            CableColor::Violet => (length_px / 110.0).max(0.5),
            CableColor::Cyan => (length_px / 12.0).max(0.5),
            CableColor::Yellow => (length_px / 14.0).max(0.5),
            CableColor::Green => (length_px / 11.0).max(0.5),
            CableColor::Orange | CableColor::Red => (length_px / 10.0).max(1.0),
        };
        if meters < 10.0 {
            format!("{meters:.1}m")
        } else {
            format!("{meters:.0}m")
        }
    }
}

impl fmt::Display for CableColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// Accent palette for floorplan zones and sticky notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ZoneColor {
    #[default]
    Cyan,
    Emerald,
    Amber,
    Violet,
    Rose,
    Slate,
}

impl ZoneColor {
    pub const ALL: [ZoneColor; 6] = [
        ZoneColor::Cyan,
        ZoneColor::Emerald,
        ZoneColor::Amber,
        ZoneColor::Violet,
        ZoneColor::Rose,
        ZoneColor::Slate,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ZoneColor::Cyan => "Cyan",
            ZoneColor::Emerald => "Emerald",
            ZoneColor::Amber => "Amber",
            ZoneColor::Violet => "Violet",
            ZoneColor::Rose => "Rose",
            ZoneColor::Slate => "Slate",
        }
    }
}

impl fmt::Display for ZoneColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// Visual floorplan grouping zone in world coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FloorZone {
    pub id: ZoneId,
    pub title: String,
    /// Center position in world coordinates.
    pub position: Vec2,
    /// Dimensions `(width, height)` in world coordinates.
    pub size: Vec2,
    #[serde(default)]
    pub color: ZoneColor,
}

/// Canvas sticky note / engineering annotation pinned in world coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StickyNote {
    pub id: NoteId,
    pub title: String,
    pub body: String,
    pub position: Vec2,
    #[serde(default)]
    pub color: ZoneColor,
}

/// Entity referenced by a live simulation health diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaultTarget {
    Node(NodeId),
    Link(LinkId),
}

/// Live electrical, physical-layer, or PoE diagnostic detected in the topology.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimFault {
    pub target: FaultTarget,
    pub title: String,
    pub detail: String,
    pub is_critical: bool,
}

/// A physical 19-inch server/network equipment cabinet holding rack-mountable devices in 1U..=u_slots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rack {
    pub id: RackId,
    pub name: String,
    pub position: Vec2,
    /// Number of vertical rack units (e.g., 8U or 12U).
    pub u_slots: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub id: LinkId,
    pub node_a: NodeId,
    pub port_a: PortId,
    pub node_b: NodeId,
    pub port_b: PortId,
    pub latency_ticks: u64,
    pub up: bool,
    #[serde(default)]
    pub color: CableColor,
    /// Optional user-positioned intermediate bend points (in world coordinates) for custom routing.
    #[serde(default)]
    pub waypoints: Vec<Vec2>,
}

impl Link {
    /// Given one endpoint `(node, port)`, return the opposite endpoint `(other_node, other_port)`.
    pub fn other_end(&self, node: NodeId, port: PortId) -> Option<(NodeId, PortId)> {
        if self.node_a == node && self.port_a == port {
            Some((self.node_b, self.port_b))
        } else if self.node_b == node && self.port_b == port {
            Some((self.node_a, self.port_a))
        } else {
            None
        }
    }
}

/// A physical AC power cord feeding electrical power from `source_node` (Wall Outlet / Breaker Panel / UPS / PDU / Generator)
/// into `target_node` (downstream Breaker Panel / ATS / UPS / PDU / Server / Switch / Router / Workstation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerLink {
    pub id: PowerLinkId,
    pub source_node: NodeId,
    pub target_node: NodeId,
    /// Optional 1-based branch circuit breaker slot (`1..=6`) when `source_node` is a `CircuitBreaker`.
    #[serde(default)]
    pub source_circuit: Option<u8>,
    #[serde(default)]
    pub waypoints: Vec<Vec2>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologyFile {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub racks: Vec<Rack>,
    pub devices: Vec<Device>,
    pub links: Vec<Link>,
    #[serde(default)]
    pub power_links: Vec<PowerLink>,
    #[serde(default)]
    pub zones: Vec<FloorZone>,
    #[serde(default)]
    pub notes: Vec<StickyNote>,
}

impl TopologyFile {
    pub const CURRENT_VERSION: u32 = 3;
}

/// Snapshot of the editable topology state for deterministic Undo / Redo history.
#[derive(Debug, Clone)]
pub struct TopologySnapshot {
    pub racks: std::collections::BTreeMap<RackId, Rack>,
    pub devices: std::collections::BTreeMap<NodeId, Device>,
    pub links: std::collections::BTreeMap<LinkId, Link>,
    pub power_links: std::collections::BTreeMap<PowerLinkId, PowerLink>,
    pub zones: std::collections::BTreeMap<ZoneId, FloorZone>,
    pub notes: std::collections::BTreeMap<NoteId, StickyNote>,
    pub(crate) next_rack_id: u64,
    pub(crate) next_node_id: u64,
    pub(crate) next_port_id: u64,
    pub(crate) next_link_id: u64,
    pub(crate) next_power_link_id: u64,
    pub(crate) next_zone_id: u64,
    pub(crate) next_note_id: u64,
    pub(crate) next_mac_seq: u64,
}

impl TopologySnapshot {
    /// Structural comparison of user-editable topology & device configuration.
    /// Ignores transient simulation-tick fields (ARP/MAC caches, activity ticks, battery drain).
    pub fn topology_eq(&self, other: &Self) -> bool {
        if self.racks != other.racks
            || self.links != other.links
            || self.power_links != other.power_links
            || self.zones != other.zones
            || self.notes != other.notes
            || self.devices.len() != other.devices.len()
        {
            return false;
        }
        for (id, a) in &self.devices {
            let Some(b) = other.devices.get(id) else {
                return false;
            };
            if a.kind != b.kind
                || a.name != b.name
                || a.hostname != b.hostname
                || a.position != b.position
                || a.rack_mount != b.rack_mount
                || a.default_gateway != b.default_gateway
                || a.server_role != b.server_role
                || a.nas_config != b.nas_config
                || a.routing_table != b.routing_table
                || a.firewall != b.firewall
                || a.power.power_switch != b.power.power_switch
                || a.power.max_watts != b.power.max_watts
                || a.power.poe_budget_watts != b.power.poe_budget_watts
                || a.power.tripped != b.power.tripped
                || a.power.circuits.len() != b.power.circuits.len()
                || a.power.circuits.iter().zip(b.power.circuits.iter()).any(|(ca, cb)| {
                    ca.slot != cb.slot
                        || ca.label != cb.label
                        || ca.enabled != cb.enabled
                        || ca.max_watts != cb.max_watts
                        || ca.tripped != cb.tripped
                })
                || a.ports.len() != b.ports.len()
            {
                return false;
            }
            for (pa, pb) in a.ports.iter().zip(b.ports.iter()) {
                if pa.id != pb.id
                    || pa.name != pb.name
                    || pa.mac != pb.mac
                    || pa.ip != pb.ip
                    || pa.subnet_mask != pb.subnet_mask
                    || pa.link_id != pb.link_id
                    || pa.admin_up != pb.admin_up
                {
                    return false;
                }
            }
        }
        true
    }
}

/// Serializable clipboard payload holding copied racks, devices, and their internal cables.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClipboardData {
    pub racks: Vec<Rack>,
    pub devices: Vec<Device>,
    pub links: Vec<Link>,
    pub power_links: Vec<PowerLink>,
    /// Bounding-box center in world coordinates of the copied selection.
    pub anchor: Vec2,
}

impl ClipboardData {
    pub fn is_empty(&self) -> bool {
        self.racks.is_empty() && self.devices.is_empty()
    }
}

/// Summary of newly spawned IDs produced by [`Simulation::paste_clipboard`].
#[derive(Debug, Clone, Default)]
pub struct PasteResult {
    pub racks: Vec<RackId>,
    /// Newly pasted floor devices + individually pasted rack devices (excluding devices inside pasted racks).
    pub top_level_nodes: Vec<NodeId>,
    /// All newly pasted devices (including devices mounted inside pasted racks).
    pub all_nodes: Vec<NodeId>,
    pub links: Vec<LinkId>,
    pub power_links: Vec<PowerLinkId>,
    /// Count of rack-mountable devices skipped because no open U-slot fit them.
    pub skipped_rack_devices: usize,
}

/// Build the pre-configured Rack-based Starter Topology with full Power Infrastructure:
///
/// `MAINS-1` (Wall Outlet, 2400W):
///   - Feeds `UPS-1`, `PC-1`, and `PC-2`
///
/// `CORE-RACK-01` (10U Cabinet):
///   - `1U`: `RTR-1`   (eth0: 192.168.1.1/24, eth1: 10.0.0.1/24)
///   - `2U`: `SW-1`    (fa0/1..fa0/6)
///   - `3U`: `PDU-1`   (1U 8-Outlet Rack PDU — fed by `UPS-1`, powering rack gear)
///   - `4U`: `WEB-SRV` (1U Web Server: 10.0.0.10/24, GW 10.0.0.1)
///   - `6U–7U`: `NAS-1` (2U NAS Storage: 192.168.1.50/24, GW 192.168.1.1)
///   - `9U–10U`: `UPS-1` (2U Rack UPS Battery Backup — fed by `MAINS-1`)
pub fn build_starter_topology() -> Simulation {
    let mut sim = Simulation::new();

    let rack1 = sim.add_rack(Some("CORE-RACK-01".into()), Vec2::new(115.0, 0.0), 10);

    let rtr1 = sim
        .add_device_in_rack(NodeKind::Router, rack1, 1)
        .expect("RTR-1 fits at 1U");
    let sw1 = sim
        .add_device_in_rack(NodeKind::Switch, rack1, 2)
        .expect("SW-1 fits at 2U");
    let pdu1 = sim
        .add_device_in_rack(NodeKind::Pdu, rack1, 3)
        .expect("PDU-1 fits at 3U");
    let srv1 = sim
        .add_server_in_rack(ServerRole::Web, rack1, 4)
        .expect("WEB-SRV fits at 4U");
    let nas1 = sim
        .add_device_in_rack(NodeKind::Nas, rack1, 6)
        .expect("NAS-1 fits at 6U-7U");
    let ups1 = sim
        .add_device_in_rack(NodeKind::Ups, rack1, 9)
        .expect("UPS-1 fits at 9U-10U");

    let pc1 = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -135.0));
    let pc2 = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, 40.0));
    let mains1 = sim.add_device(NodeKind::PowerSource, Vec2::new(-300.0, 215.0));

    if let Some(d) = sim.device_mut(mains1) {
        d.name = "MAINS-1".into();
        d.hostname = "mains-wall-1".into();
    }
    if let Some(d) = sim.device_mut(ups1) {
        d.name = "UPS-1".into();
        d.hostname = "ups-core-1".into();
    }
    if let Some(d) = sim.device_mut(pdu1) {
        d.name = "PDU-1".into();
        d.hostname = "pdu-core-1".into();
    }

    // Configure PC-1
    if let Some(d) = sim.device_mut(pc1) {
        d.name = "PC-1".into();
        d.hostname = "pc-1.lan".into();
        d.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
        if let Some(p) = d.ports.first_mut() {
            p.ip = Some(Ipv4Addr::new(192, 168, 1, 10));
            p.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Configure PC-2
    if let Some(d) = sim.device_mut(pc2) {
        d.name = "PC-2".into();
        d.hostname = "pc-2.lan".into();
        d.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
        if let Some(p) = d.ports.first_mut() {
            p.ip = Some(Ipv4Addr::new(192, 168, 1, 11));
            p.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Configure SW-1
    if let Some(d) = sim.device_mut(sw1) {
        d.name = "SW-1".into();
        d.hostname = "sw-core-1".into();
    }

    // Configure RTR-1
    if let Some(d) = sim.device_mut(rtr1) {
        d.name = "RTR-1".into();
        d.hostname = "rtr-edge-1".into();
        if let Some(p0) = d.ports.get_mut(0) {
            p0.ip = Some(Ipv4Addr::new(192, 168, 1, 1));
            p0.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
        if let Some(p1) = d.ports.get_mut(1) {
            p1.ip = Some(Ipv4Addr::new(10, 0, 0, 1));
            p1.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Configure WEB-SRV (1U Web Server)
    if let Some(d) = sim.device_mut(srv1) {
        d.name = "WEB-SRV".into();
        d.hostname = "web-01.corp".into();
        d.server_role = Some(ServerRole::Web);
        d.default_gateway = Some(Ipv4Addr::new(10, 0, 0, 1));
        if let Some(p) = d.ports.first_mut() {
            p.ip = Some(Ipv4Addr::new(10, 0, 0, 10));
            p.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Configure NAS-1 (2U Storage Appliance on LAN subnet, patched into SW-1:fa0/4)
    if let Some(d) = sim.device_mut(nas1) {
        d.name = "NAS-1".into();
        d.hostname = "nas-01.lan".into();
        d.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
        if let Some(p) = d.ports.first_mut() {
            p.ip = Some(Ipv4Addr::new(192, 168, 1, 50));
            p.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Connect color-coded patch cables
    let pc1_eth0 = sim.devices[&pc1].ports[0].id;
    let pc2_eth0 = sim.devices[&pc2].ports[0].id;
    let sw1_fa1 = sim.devices[&sw1].ports[0].id;
    let sw1_fa2 = sim.devices[&sw1].ports[1].id;
    let sw1_fa3 = sim.devices[&sw1].ports[2].id;
    let sw1_fa4 = sim.devices[&sw1].ports[3].id;
    let rtr1_eth0 = sim.devices[&rtr1].ports[0].id;
    let rtr1_eth1 = sim.devices[&rtr1].ports[1].id;
    let srv1_eth0 = sim.devices[&srv1].ports[0].id;
    let nas1_eth0 = sim.devices[&nas1].ports[0].id;

    let _ = sim.connect_ports_with_color(pc1, pc1_eth0, sw1, sw1_fa1, CableColor::Cyan);
    let _ = sim.connect_ports_with_color(pc2, pc2_eth0, sw1, sw1_fa2, CableColor::Cyan);
    let _ = sim.connect_ports_with_color(sw1, sw1_fa3, rtr1, rtr1_eth0, CableColor::Yellow);
    let _ = sim.connect_ports_with_color(rtr1, rtr1_eth1, srv1, srv1_eth0, CableColor::Violet);
    let _ = sim.connect_ports_with_color(sw1, sw1_fa4, nas1, nas1_eth0, CableColor::Green);

    // Wire power distribution chain: MAINS-1 -> UPS-1 -> PDU-1 -> Rack gear, plus MAINS-1 -> PCs
    let _ = sim.connect_power(mains1, ups1);
    let _ = sim.connect_power(mains1, pc1);
    let _ = sim.connect_power(mains1, pc2);
    let _ = sim.connect_power(ups1, pdu1);
    let _ = sim.connect_power(pdu1, rtr1);
    let _ = sim.connect_power(pdu1, sw1);
    let _ = sim.connect_power(pdu1, srv1);
    let _ = sim.connect_power(pdu1, nas1);

    sim
}
