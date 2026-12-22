use crate::packet::Ipv4Packet;
use crate::tables::{ArpCache, FirewallConfig, MacTable, RoutingTable};
use crate::types::{Ipv4Addr, LinkId, MacAddr, NodeId, PacketId, PortId, RackId, Vec2};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeKind {
    Pc,
    Laptop,
    Server,
    Nas,
    San,
    ObjectStorage,
    DiskShelf,
    BackupAppliance,
    Switch,
    CoreSwitch,
    Router,
    Firewall,
    Cloud,
    PowerSource,
    Ups,
    Pdu,
    // PoE Power Sourcing Equipment (PSE)
    PoeSwitch,
    PoeCoreSwitch,
    PoeInjector,
    // PoE Wireless
    WifiAp,
    WirelessBridge,
    // PoE Security & Access
    IpCamera,
    PtzCamera,
    AccessController,
    // PoE Voice & Collaboration
    VoipPhone,
    IpIntercom,
    // PoE IoT & Building Automation
    IotSensor,
    PoeLighting,
    DigitalSignage,
}

impl NodeKind {
    pub fn display_name(self) -> &'static str {
        match self {
            NodeKind::Pc => "PC",
            NodeKind::Laptop => "Laptop",
            NodeKind::Server => "Server",
            NodeKind::Nas => "NAS Storage",
            NodeKind::San => "SAN Array",
            NodeKind::ObjectStorage => "Object Storage",
            NodeKind::DiskShelf => "JBOD Disk Shelf",
            NodeKind::BackupAppliance => "Backup / Tape Library",
            NodeKind::Switch => "Switch",
            NodeKind::CoreSwitch => "24-Port Switch",
            NodeKind::Router => "Router",
            NodeKind::Firewall => "Firewall",
            NodeKind::Cloud => "Internet / Cloud",
            NodeKind::PowerSource => "Wall Outlet (Mains)",
            NodeKind::Ups => "Rack UPS (Battery)",
            NodeKind::Pdu => "Rack PDU (8-Outlet)",
            NodeKind::PoeSwitch => "PoE+ Switch",
            NodeKind::PoeCoreSwitch => "24-Port PoE++ Switch",
            NodeKind::PoeInjector => "PoE++ Injector",
            NodeKind::WifiAp => "Wi-Fi 6 Access Point",
            NodeKind::WirelessBridge => "PtP Wireless Bridge",
            NodeKind::IpCamera => "IP Security Camera",
            NodeKind::PtzCamera => "PTZ Dome Camera",
            NodeKind::AccessController => "Door Access Controller",
            NodeKind::VoipPhone => "VoIP Desk Phone",
            NodeKind::IpIntercom => "IP Intercom / Paging",
            NodeKind::IotSensor => "IoT Sensor Hub",
            NodeKind::PoeLighting => "PoE Smart LED Panel",
            NodeKind::DigitalSignage => "Digital Signage Display",
        }
    }

    pub fn short_prefix(self) -> &'static str {
        match self {
            NodeKind::Pc => "PC",
            NodeKind::Laptop => "LAPTOP",
            NodeKind::Server => "SRV",
            NodeKind::Nas => "NAS",
            NodeKind::San => "SAN",
            NodeKind::ObjectStorage => "OBJ",
            NodeKind::DiskShelf => "JBOD",
            NodeKind::BackupAppliance => "BKP",
            NodeKind::Switch => "SW",
            NodeKind::CoreSwitch => "CSW",
            NodeKind::Router => "RTR",
            NodeKind::Firewall => "FW",
            NodeKind::Cloud => "CLOUD",
            NodeKind::PowerSource => "MAINS",
            NodeKind::Ups => "UPS",
            NodeKind::Pdu => "PDU",
            NodeKind::PoeSwitch => "POE-SW",
            NodeKind::PoeCoreSwitch => "POE24",
            NodeKind::PoeInjector => "POE-INJ",
            NodeKind::WifiAp => "AP",
            NodeKind::WirelessBridge => "BRIDGE",
            NodeKind::IpCamera => "CAM",
            NodeKind::PtzCamera => "PTZ",
            NodeKind::AccessController => "DOOR",
            NodeKind::VoipPhone => "VOIP",
            NodeKind::IpIntercom => "PA",
            NodeKind::IotSensor => "IOT",
            NodeKind::PoeLighting => "LED",
            NodeKind::DigitalSignage => "SIGN",
        }
    }

    pub fn is_layer2_switch(self) -> bool {
        matches!(
            self,
            NodeKind::Switch
                | NodeKind::CoreSwitch
                | NodeKind::PoeSwitch
                | NodeKind::PoeCoreSwitch
                | NodeKind::PoeInjector
        )
    }

    pub fn is_poe_pse(self) -> bool {
        matches!(
            self,
            NodeKind::PoeSwitch | NodeKind::PoeCoreSwitch | NodeKind::PoeInjector
        )
    }

    pub fn is_poe_pd(self) -> bool {
        matches!(
            self,
            NodeKind::WifiAp
                | NodeKind::WirelessBridge
                | NodeKind::IpCamera
                | NodeKind::PtzCamera
                | NodeKind::AccessController
                | NodeKind::VoipPhone
                | NodeKind::IpIntercom
                | NodeKind::IotSensor
                | NodeKind::PoeLighting
                | NodeKind::DigitalSignage
        )
    }

    pub fn poe_standard_label(self) -> Option<&'static str> {
        match self {
            NodeKind::PoeSwitch => Some("802.3at/bt PSE"),
            NodeKind::PoeCoreSwitch => Some("802.3bt High-Power PSE"),
            NodeKind::PoeInjector => Some("802.3bt PSE"),
            NodeKind::IpCamera
            | NodeKind::VoipPhone
            | NodeKind::IpIntercom
            | NodeKind::IotSensor => Some("802.3af PoE"),
            NodeKind::WifiAp | NodeKind::WirelessBridge | NodeKind::AccessController => {
                Some("802.3at PoE+")
            }
            NodeKind::PtzCamera | NodeKind::PoeLighting | NodeKind::DigitalSignage => {
                Some("802.3bt PoE++")
            }
            _ => None,
        }
    }

    pub fn port_supplies_poe(self, port_name: &str) -> bool {
        match self {
            NodeKind::PoeSwitch | NodeKind::PoeCoreSwitch => true,
            NodeKind::PoeInjector => port_name == "poe0",
            _ => false,
        }
    }

    pub fn is_router_like(self) -> bool {
        matches!(self, NodeKind::Router | NodeKind::Firewall | NodeKind::Cloud)
    }

    pub fn is_storage(self) -> bool {
        matches!(
            self,
            NodeKind::Nas
                | NodeKind::San
                | NodeKind::ObjectStorage
                | NodeKind::DiskShelf
                | NodeKind::BackupAppliance
        )
    }

    pub fn is_power_device(self) -> bool {
        matches!(self, NodeKind::PowerSource | NodeKind::Ups | NodeKind::Pdu)
    }

    pub fn can_supply_power(self) -> bool {
        self.is_power_device()
    }

    pub fn requires_power_input(self) -> bool {
        !matches!(self, NodeKind::PowerSource | NodeKind::Cloud) && !self.is_poe_pd()
    }

    pub fn max_power_outlets(self) -> usize {
        match self {
            NodeKind::PowerSource => 4,
            NodeKind::Ups => 4,
            NodeKind::Pdu => 8,
            _ => 0,
        }
    }

    pub fn is_end_device(self) -> bool {
        matches!(self, NodeKind::Pc | NodeKind::Laptop | NodeKind::Server)
            || self.is_storage()
            || self.is_poe_pd()
    }

    /// Default rack unit height (`1U`, `2U`, ...) if this hardware must be mounted in a 19-inch rack.
    /// Returns `None` for free-standing endpoints / external cloud / wall mains / PoE endpoints.
    pub fn rack_units(self) -> Option<u8> {
        match self {
            NodeKind::Switch
            | NodeKind::PoeSwitch
            | NodeKind::Router
            | NodeKind::Firewall
            | NodeKind::ObjectStorage
            | NodeKind::Pdu => Some(1),
            NodeKind::Server
            | NodeKind::CoreSwitch
            | NodeKind::PoeCoreSwitch
            | NodeKind::Nas
            | NodeKind::San
            | NodeKind::DiskShelf
            | NodeKind::BackupAppliance
            | NodeKind::Ups => Some(2),
            NodeKind::Pc
            | NodeKind::Laptop
            | NodeKind::Cloud
            | NodeKind::PowerSource
            | NodeKind::PoeInjector
            | NodeKind::WifiAp
            | NodeKind::WirelessBridge
            | NodeKind::IpCamera
            | NodeKind::PtzCamera
            | NodeKind::AccessController
            | NodeKind::VoipPhone
            | NodeKind::IpIntercom
            | NodeKind::IotSensor
            | NodeKind::PoeLighting
            | NodeKind::DigitalSignage => None,
        }
    }

    pub fn is_rack_mountable(self) -> bool {
        self.rack_units().is_some()
    }

    pub fn default_port_names(self) -> &'static [&'static str] {
        match self {
            NodeKind::Pc | NodeKind::Laptop => &["eth0"],
            NodeKind::Server
            | NodeKind::Nas
            | NodeKind::ObjectStorage
            | NodeKind::BackupAppliance => &["eth0", "eth1"],
            NodeKind::San => &["iscsi0", "iscsi1", "fc0", "mgmt0"],
            NodeKind::DiskShelf => &["sas0", "sas1", "mgmt0"],
            NodeKind::Switch | NodeKind::PoeSwitch => {
                &["fa0/1", "fa0/2", "fa0/3", "fa0/4", "fa0/5", "fa0/6"]
            }
            NodeKind::CoreSwitch | NodeKind::PoeCoreSwitch => &[
                "gi0/1", "gi0/2", "gi0/3", "gi0/4", "gi0/5", "gi0/6", "gi0/7", "gi0/8", "gi0/9",
                "gi0/10", "gi0/11", "gi0/12", "gi0/13", "gi0/14", "gi0/15", "gi0/16", "gi0/17",
                "gi0/18", "gi0/19", "gi0/20", "gi0/21", "gi0/22", "gi0/23", "gi0/24",
            ],
            NodeKind::PoeInjector => &["data0", "poe0"],
            NodeKind::Router => &["eth0", "eth1", "eth2", "eth3"],
            NodeKind::Firewall => &["wan0", "lan0", "dmz0"],
            NodeKind::Cloud => &["wan0", "wan1"],
            NodeKind::PowerSource => &[],
            NodeKind::Ups | NodeKind::Pdu => &["mgmt0"],
            NodeKind::WifiAp
            | NodeKind::IpCamera
            | NodeKind::PtzCamera
            | NodeKind::AccessController
            | NodeKind::IpIntercom
            | NodeKind::IotSensor
            | NodeKind::PoeLighting
            | NodeKind::DigitalSignage => &["eth0"],
            NodeKind::WirelessBridge => &["eth0", "rf0"],
            NodeKind::VoipPhone => &["eth0", "pc0"],
        }
    }
}

impl fmt::Display for NodeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerRole {
    Web,
    Database,
    Dns,
    App,
    Hypervisor,
    Generic,
}

impl ServerRole {
    pub const SPECIALIZED: [ServerRole; 5] = [
        ServerRole::Web,
        ServerRole::Database,
        ServerRole::Dns,
        ServerRole::App,
        ServerRole::Hypervisor,
    ];

    pub fn rack_units(self) -> u8 {
        match self {
            ServerRole::Web | ServerRole::Dns | ServerRole::App => 1,
            ServerRole::Database | ServerRole::Hypervisor | ServerRole::Generic => 2,
        }
    }

    pub fn short_prefix(self) -> &'static str {
        match self {
            ServerRole::Web => "WEB",
            ServerRole::Database => "DB",
            ServerRole::Dns => "DNS",
            ServerRole::App => "APP",
            ServerRole::Hypervisor => "HV",
            ServerRole::Generic => "SRV",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ServerRole::Web => "Web Server (HTTP/S)",
            ServerRole::Database => "Database Server (SQL)",
            ServerRole::Dns => "DNS / DHCP Server",
            ServerRole::App => "App / Compute Server",
            ServerRole::Hypervisor => "Hypervisor (VM Host)",
            ServerRole::Generic => "Server",
        }
    }

    pub fn rack_badge(self) -> &'static str {
        match self {
            ServerRole::Web => "1U WEB",
            ServerRole::Database => "2U DB",
            ServerRole::Dns => "1U DNS",
            ServerRole::App => "1U APP",
            ServerRole::Hypervisor => "2U HV",
            ServerRole::Generic => "2U SRV",
        }
    }
}

impl fmt::Display for ServerRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NasConfig {
    pub raid_level: String,
    pub capacity_tb: u32,
    pub drive_bays: u8,
}

impl NasConfig {
    pub fn default_for(kind: NodeKind) -> Self {
        match kind {
            NodeKind::Nas => Self {
                raid_level: "RAID 5 (SMB/NFS)".into(),
                capacity_tb: 48,
                drive_bays: 6,
            },
            NodeKind::San => Self {
                raid_level: "RAID 10 (iSCSI)".into(),
                capacity_tb: 128,
                drive_bays: 12,
            },
            NodeKind::ObjectStorage => Self {
                raid_level: "Erasure Coded (S3)".into(),
                capacity_tb: 64,
                drive_bays: 4,
            },
            NodeKind::DiskShelf => Self {
                raid_level: "JBOD / ZFS Pool".into(),
                capacity_tb: 192,
                drive_bays: 12,
            },
            NodeKind::BackupAppliance => Self {
                raid_level: "LTO-9 Tape Library".into(),
                capacity_tb: 240,
                drive_bays: 8,
            },
            _ => Self::default(),
        }
    }
}

impl Default for NasConfig {
    fn default() -> Self {
        Self {
            raid_level: "RAID 5 (SMB/NFS)".into(),
            capacity_tb: 48,
            drive_bays: 6,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Port {
    pub id: PortId,
    pub name: String,
    pub mac: MacAddr,
    pub ip: Option<Ipv4Addr>,
    pub subnet_mask: Option<Ipv4Addr>,
    pub link_id: Option<LinkId>,
    pub admin_up: bool,
    #[serde(skip)]
    pub last_activity_tick: Option<u64>,
}

impl Port {
    pub fn is_connected(&self) -> bool {
        self.link_id.is_some()
    }
}

/// An outgoing IPv4 packet paused until ARP resolves `next_hop_ip`.
#[derive(Debug, Clone)]
pub struct PendingArpPacket {
    pub packet_id: PacketId,
    pub next_hop_ip: Ipv4Addr,
    pub out_port_id: PortId,
    pub ipv4: Ipv4Packet,
    pub queued_tick: u64,
    pub timeout_tick: u64,
}

/// Pure in-memory electrical power configuration & runtime telemetry for a device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerState {
    /// Physical power switch / circuit breaker (`false` = switched off).
    #[serde(default = "default_true")]
    pub power_switch: bool,
    /// Maximum load capacity in Watts (meaningful for `PowerSource`, `Ups`, `Pdu`).
    #[serde(default)]
    pub max_watts: u32,
    /// Configurable PoE power sourcing budget in Watts (for `PoeSwitch` / `PoeInjector`).
    #[serde(default)]
    pub poe_budget_watts: u32,
    /// UPS battery state of charge in `[0.0, 100.0]`.
    #[serde(default = "default_battery")]
    pub battery_pct: f32,
    /// Breaker tripped due to overload (`current_load_watts > max_watts`).
    #[serde(default)]
    pub tripped: bool,
    /// Computed: whether this device is currently energized and running.
    #[serde(skip)]
    pub is_powered: bool,
    /// Computed: whether this device is currently receiving power over Ethernet (PoE).
    #[serde(skip)]
    pub powered_via_poe: bool,
    /// Computed: upstream PoE PSE node ID supplying power over Ethernet, if any.
    #[serde(skip)]
    pub poe_source_node: Option<NodeId>,
    /// Computed: active PoE wattage currently delivered to connected PoE PDs.
    #[serde(skip)]
    pub poe_load_watts: u32,
    /// Computed: whether a UPS is currently supplying power from its battery (no mains input).
    #[serde(skip)]
    pub on_battery: bool,
    /// Computed: total downstream wattage drawn through this power device (or own draw).
    #[serde(skip)]
    pub current_load_watts: u32,
}

fn default_true() -> bool {
    true
}

fn default_battery() -> f32 {
    100.0
}

impl Default for PowerState {
    fn default() -> Self {
        Self {
            power_switch: true,
            max_watts: 0,
            poe_budget_watts: 0,
            battery_pct: 100.0,
            tripped: false,
            is_powered: false,
            powered_via_poe: false,
            poe_source_node: None,
            poe_load_watts: 0,
            on_battery: false,
            current_load_watts: 0,
        }
    }
}

impl PowerState {
    pub fn default_for(kind: NodeKind) -> Self {
        let max_watts = match kind {
            NodeKind::PowerSource => 2400,
            NodeKind::Ups => 1500,
            NodeKind::Pdu => 1800,
            _ => 0,
        };
        let poe_budget_watts = match kind {
            NodeKind::PoeSwitch => 180,
            NodeKind::PoeCoreSwitch => 740,
            NodeKind::PoeInjector => 60,
            _ => 0,
        };
        Self {
            power_switch: true,
            max_watts,
            poe_budget_watts,
            battery_pct: 100.0,
            tripped: false,
            is_powered: matches!(kind, NodeKind::PowerSource | NodeKind::Cloud),
            powered_via_poe: false,
            poe_source_node: None,
            poe_load_watts: 0,
            on_battery: false,
            current_load_watts: 0,
        }
    }
}

/// Location of a rack-mounted chassis inside a 19-inch equipment cabinet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RackMount {
    pub rack_id: RackId,
    /// Topmost 1-based U-slot occupied by this device (e.g., `1` for 1U at top of rack).
    pub slot_u: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: NodeId,
    pub kind: NodeKind,
    pub name: String,
    pub hostname: String,
    pub position: Vec2,
    #[serde(default)]
    pub rack_mount: Option<RackMount>,
    pub ports: Vec<Port>,
    pub default_gateway: Option<Ipv4Addr>,
    pub server_role: Option<ServerRole>,
    #[serde(default)]
    pub nas_config: Option<NasConfig>,
    #[serde(default)]
    pub power: PowerState,
    #[serde(default)]
    pub mac_table: MacTable,
    #[serde(default)]
    pub arp_cache: ArpCache,
    #[serde(default)]
    pub routing_table: RoutingTable,
    #[serde(default)]
    pub firewall: FirewallConfig,
    #[serde(skip)]
    pub pending_arp: Vec<PendingArpPacket>,
    #[serde(skip)]
    pub terminal_lines: Vec<String>,
    #[serde(skip)]
    pub next_icmp_seq: u16,
}

impl Device {
    /// Effective rack unit height for this specific device (respecting `ServerRole` 1U vs 2U).
    pub fn rack_units(&self) -> Option<u8> {
        match self.kind {
            NodeKind::Server => Some(self.server_role.unwrap_or(ServerRole::Generic).rack_units()),
            other => other.rack_units(),
        }
    }

    pub fn display_type(&self) -> &'static str {
        match self.kind {
            NodeKind::Server => self
                .server_role
                .unwrap_or(ServerRole::Generic)
                .display_name(),
            other => other.display_name(),
        }
    }

    /// Simulated active electrical draw in Watts when powered on.
    pub fn power_draw_watts(&self) -> u32 {
        match self.kind {
            NodeKind::Pc => 150,
            NodeKind::Laptop => 65,
            NodeKind::Switch => 45,
            NodeKind::CoreSwitch => 95,
            NodeKind::PoeSwitch => 55,
            NodeKind::PoeCoreSwitch => 115,
            NodeKind::PoeInjector => 10,
            NodeKind::Router => 35,
            NodeKind::Firewall => 50,
            NodeKind::Server => match self.server_role.unwrap_or(ServerRole::Web) {
                ServerRole::Web | ServerRole::Dns | ServerRole::App => 140,
                ServerRole::Database => 280,
                ServerRole::Hypervisor => 360,
                ServerRole::Generic => 200,
            },
            NodeKind::Nas => 95,
            NodeKind::San => 240,
            NodeKind::ObjectStorage => 130,
            NodeKind::DiskShelf => 180,
            NodeKind::BackupAppliance => 110,
            NodeKind::Ups => 15,
            NodeKind::Pdu => 5,
            NodeKind::PowerSource | NodeKind::Cloud => 0,
            // PoE Powered Devices (IEEE 802.3af / 802.3at / 802.3bt)
            NodeKind::WifiAp => 15,
            NodeKind::WirelessBridge => 22,
            NodeKind::IpCamera => 12,
            NodeKind::PtzCamera => 45,
            NodeKind::AccessController => 18,
            NodeKind::VoipPhone => 7,
            NodeKind::IpIntercom => 10,
            NodeKind::IotSensor => 4,
            NodeKind::PoeLighting => 35,
            NodeKind::DigitalSignage => 50,
        }
    }

    pub fn is_powered(&self) -> bool {
        if self.kind == NodeKind::Cloud {
            return true;
        }
        self.power.is_powered
    }

    pub fn port(&self, id: PortId) -> Option<&Port> {
        self.ports.iter().find(|p| p.id == id)
    }

    pub fn port_mut(&mut self, id: PortId) -> Option<&mut Port> {
        self.ports.iter_mut().find(|p| p.id == id)
    }

    pub fn port_by_name(&self, name: &str) -> Option<&Port> {
        self.ports.iter().find(|p| p.name == name)
    }

    pub fn primary_ip(&self) -> Option<Ipv4Addr> {
        self.ports.iter().find_map(|p| p.ip)
    }

    pub fn has_ip(&self, ip: Ipv4Addr) -> bool {
        self.ports.iter().any(|p| p.ip == Some(ip))
    }

    pub fn first_free_port(&self) -> Option<PortId> {
        self.ports
            .iter()
            .find(|p| p.link_id.is_none())
            .map(|p| p.id)
    }

    pub fn push_terminal_line(&mut self, line: impl Into<String>) {
        self.terminal_lines.push(line.into());
        if self.terminal_lines.len() > 200 {
            let excess = self.terminal_lines.len() - 200;
            self.terminal_lines.drain(0..excess);
        }
    }
}
