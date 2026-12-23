use crate::packet::Ipv4Packet;
use crate::tables::{ArpCache, FirewallConfig, MacTable, RoutingTable};
use crate::types::{Ipv4Addr, LinkId, MacAddr, NodeId, PacketId, PortId, RackId, Vec2};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeKind {
    Pc,
    Laptop,
    Workstation,
    ThinClient,
    Smartphone,
    Tablet,
    SingleBoardPc,
    NetworkPrinter,
    PosTerminal,
    SmartTv,
    GameConsole,
    Kiosk,
    IndustrialPlc,
    EdgeNode,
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
    // Passive Rack Accessories
    PatchPanel,
    BlankingPanel,
    CableManager,
    // Enterprise Switching, Fiber & OOB Management
    AggregationSwitch,
    ModularCoreSwitch,
    SanSwitch,
    InfinibandSwitch,
    MediaConverter,
    TerminalServer,
    KvmSwitch,
    LoadBalancer,
    // Video, Wireless & Voice Infrastructure
    Nvr,
    WlanController,
    ConferencePhone,
    VoipPbx,
    // WAN, Telecom & RF
    CableModem,
    CmtsDslam,
    CellularModem,
    SatelliteTerminal,
    LoraGateway,
    // Power Distribution & Facility Cooling
    CircuitBreaker,
    Ats,
    DieselGenerator,
    CoolingUnit,
    EnvSensorBar,
    // High-Density Compute, Security & Timing
    AiTrainingNode,
    Hsm,
    DdosWaf,
    PtpClock,
}

impl NodeKind {
    pub fn display_name(self) -> &'static str {
        match self {
            NodeKind::Pc => "PC",
            NodeKind::Laptop => "Laptop",
            NodeKind::Workstation => "Pro Workstation",
            NodeKind::ThinClient => "Thin Client / VDI",
            NodeKind::Smartphone => "Smartphone",
            NodeKind::Tablet => "Tablet",
            NodeKind::SingleBoardPc => "Single-Board PC",
            NodeKind::NetworkPrinter => "Network Printer",
            NodeKind::PosTerminal => "POS Terminal",
            NodeKind::SmartTv => "Smart TV / Display",
            NodeKind::GameConsole => "Game Console",
            NodeKind::Kiosk => "Self-Service Kiosk",
            NodeKind::IndustrialPlc => "Industrial PLC",
            NodeKind::EdgeNode => "Edge AI Box",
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
            NodeKind::PatchPanel => "Patch Panel (12P)",
            NodeKind::BlankingPanel => "Blanking Panel (1U)",
            NodeKind::CableManager => "Cable Manager (1U)",
            NodeKind::AggregationSwitch => "Aggregation Switch",
            NodeKind::ModularCoreSwitch => "Modular Core Switch",
            NodeKind::SanSwitch => "SAN Fiber Switch",
            NodeKind::InfinibandSwitch => "InfiniBand NDR Switch",
            NodeKind::MediaConverter => "Media Converter",
            NodeKind::TerminalServer => "Serial Terminal Server",
            NodeKind::KvmSwitch => "Rack KVM Switch",
            NodeKind::LoadBalancer => "Load Balancer (ADC)",
            NodeKind::Nvr => "Dedicated NVR",
            NodeKind::WlanController => "Wireless LAN Controller",
            NodeKind::ConferencePhone => "VoIP Conference Phone",
            NodeKind::VoipPbx => "PBX / VoIP Gateway",
            NodeKind::CableModem => "Cable Modem (DOCSIS)",
            NodeKind::CmtsDslam => "DOCSIS CMTS / DSLAM",
            NodeKind::CellularModem => "Cellular Failover Modem",
            NodeKind::SatelliteTerminal => "Satellite / LEO Terminal",
            NodeKind::LoraGateway => "RF / LoRaWAN Gateway",
            NodeKind::CircuitBreaker => "Circuit Breaker Panel",
            NodeKind::Ats => "Auto Transfer Switch",
            NodeKind::DieselGenerator => "Backup Diesel Generator",
            NodeKind::CoolingUnit => "In-Row Cooling (CRAC)",
            NodeKind::EnvSensorBar => "Rack Temp/Humidity Bar",
            NodeKind::AiTrainingNode => "AI Training Node (GPU)",
            NodeKind::Hsm => "Hardware Security Module",
            NodeKind::DdosWaf => "DDoS Scrubber / WAF",
            NodeKind::PtpClock => "PTP Grandmaster Clock",
        }
    }

    pub fn short_prefix(self) -> &'static str {
        match self {
            NodeKind::Pc => "PC",
            NodeKind::Laptop => "LAPTOP",
            NodeKind::Workstation => "WS",
            NodeKind::ThinClient => "VDI",
            NodeKind::Smartphone => "PHONE",
            NodeKind::Tablet => "TAB",
            NodeKind::SingleBoardPc => "SBC",
            NodeKind::NetworkPrinter => "PRT",
            NodeKind::PosTerminal => "POS",
            NodeKind::SmartTv => "TV",
            NodeKind::GameConsole => "GAME",
            NodeKind::Kiosk => "KIOSK",
            NodeKind::IndustrialPlc => "PLC",
            NodeKind::EdgeNode => "EDGE",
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
            NodeKind::PatchPanel => "PP",
            NodeKind::BlankingPanel => "BLANK",
            NodeKind::CableManager => "CABLE",
            NodeKind::AggregationSwitch => "AGG",
            NodeKind::ModularCoreSwitch => "CORE",
            NodeKind::SanSwitch => "SANSW",
            NodeKind::InfinibandSwitch => "IBSW",
            NodeKind::MediaConverter => "MC",
            NodeKind::TerminalServer => "TERM",
            NodeKind::KvmSwitch => "KVM",
            NodeKind::LoadBalancer => "LB",
            NodeKind::Nvr => "NVR",
            NodeKind::WlanController => "WLC",
            NodeKind::ConferencePhone => "CONF",
            NodeKind::VoipPbx => "PBX",
            NodeKind::CableModem => "MODEM",
            NodeKind::CmtsDslam => "CMTS",
            NodeKind::CellularModem => "CELL",
            NodeKind::SatelliteTerminal => "SAT",
            NodeKind::LoraGateway => "LORA",
            NodeKind::CircuitBreaker => "BRK",
            NodeKind::Ats => "ATS",
            NodeKind::DieselGenerator => "GEN",
            NodeKind::CoolingUnit => "CRAC",
            NodeKind::EnvSensorBar => "ENV",
            NodeKind::AiTrainingNode => "AI",
            NodeKind::Hsm => "HSM",
            NodeKind::DdosWaf => "WAF",
            NodeKind::PtpClock => "PTP",
        }
    }

    pub fn is_passive(self) -> bool {
        matches!(
            self,
            NodeKind::PatchPanel | NodeKind::BlankingPanel | NodeKind::CableManager
        )
    }

    pub fn is_layer2_switch(self) -> bool {
        matches!(
            self,
            NodeKind::Switch
                | NodeKind::CoreSwitch
                | NodeKind::PoeSwitch
                | NodeKind::PoeCoreSwitch
                | NodeKind::PoeInjector
                | NodeKind::PatchPanel
                | NodeKind::AggregationSwitch
                | NodeKind::SanSwitch
                | NodeKind::InfinibandSwitch
                | NodeKind::MediaConverter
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
                | NodeKind::ConferencePhone
                | NodeKind::LoraGateway
        )
    }

    pub fn poe_standard_label(self) -> Option<&'static str> {
        match self {
            NodeKind::PoeSwitch => Some("802.3at/bt PSE"),
            NodeKind::PoeCoreSwitch => Some("802.3bt High-Power PSE"),
            NodeKind::PoeInjector => Some("802.3bt PSE"),
            NodeKind::IpCamera
            | NodeKind::VoipPhone
            | NodeKind::ConferencePhone
            | NodeKind::IpIntercom
            | NodeKind::IotSensor => Some("802.3af PoE"),
            NodeKind::WifiAp
            | NodeKind::WirelessBridge
            | NodeKind::AccessController
            | NodeKind::LoraGateway => Some("802.3at PoE+"),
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
        matches!(
            self,
            NodeKind::Router
                | NodeKind::Firewall
                | NodeKind::Cloud
                | NodeKind::ModularCoreSwitch
                | NodeKind::LoadBalancer
                | NodeKind::CableModem
                | NodeKind::CmtsDslam
                | NodeKind::CellularModem
                | NodeKind::SatelliteTerminal
                | NodeKind::DdosWaf
        )
    }

    pub fn has_firewall_acl(self) -> bool {
        matches!(self, NodeKind::Firewall | NodeKind::DdosWaf)
    }

    pub fn is_storage(self) -> bool {
        matches!(
            self,
            NodeKind::Nas
                | NodeKind::San
                | NodeKind::ObjectStorage
                | NodeKind::DiskShelf
                | NodeKind::BackupAppliance
                | NodeKind::Nvr
        )
    }

    pub fn is_power_device(self) -> bool {
        matches!(
            self,
            NodeKind::PowerSource
                | NodeKind::Ups
                | NodeKind::Pdu
                | NodeKind::CircuitBreaker
                | NodeKind::Ats
                | NodeKind::DieselGenerator
        )
    }

    pub fn can_supply_power(self) -> bool {
        self.is_power_device()
    }

    pub fn requires_power_input(self) -> bool {
        !matches!(
            self,
            NodeKind::PowerSource | NodeKind::DieselGenerator | NodeKind::Cloud
        ) && !self.is_poe_pd()
            && !self.is_passive()
    }

    pub fn max_power_inputs(self) -> usize {
        if !self.requires_power_input() {
            0
        } else if self == NodeKind::Ats {
            2
        } else {
            1
        }
    }

    pub fn max_power_outlets(self) -> usize {
        match self {
            NodeKind::PowerSource => 4,
            NodeKind::Ups => 4,
            NodeKind::Pdu => 8,
            NodeKind::CircuitBreaker => 6,
            NodeKind::Ats => 6,
            NodeKind::DieselGenerator => 6,
            _ => 0,
        }
    }

    pub fn is_end_device(self) -> bool {
        matches!(
            self,
            NodeKind::Pc
                | NodeKind::Laptop
                | NodeKind::Workstation
                | NodeKind::ThinClient
                | NodeKind::Smartphone
                | NodeKind::Tablet
                | NodeKind::SingleBoardPc
                | NodeKind::NetworkPrinter
                | NodeKind::PosTerminal
                | NodeKind::SmartTv
                | NodeKind::GameConsole
                | NodeKind::Kiosk
                | NodeKind::IndustrialPlc
                | NodeKind::EdgeNode
                | NodeKind::Server
                | NodeKind::TerminalServer
                | NodeKind::KvmSwitch
                | NodeKind::WlanController
                | NodeKind::VoipPbx
                | NodeKind::CoolingUnit
                | NodeKind::EnvSensorBar
                | NodeKind::AiTrainingNode
                | NodeKind::Hsm
                | NodeKind::PtpClock
        ) || self.is_storage()
            || self.is_poe_pd()
    }

    /// Default rack unit height (`1U`, `2U`, `4U`, ...) if this hardware must be mounted in a 19-inch rack.
    /// Returns `None` for free-standing endpoints / external cloud / wall mains / PoE endpoints.
    pub fn rack_units(self) -> Option<u8> {
        match self {
            NodeKind::Switch
            | NodeKind::PoeSwitch
            | NodeKind::Router
            | NodeKind::Firewall
            | NodeKind::ObjectStorage
            | NodeKind::Pdu
            | NodeKind::PatchPanel
            | NodeKind::BlankingPanel
            | NodeKind::CableManager
            | NodeKind::AggregationSwitch
            | NodeKind::SanSwitch
            | NodeKind::InfinibandSwitch
            | NodeKind::TerminalServer
            | NodeKind::KvmSwitch
            | NodeKind::LoadBalancer
            | NodeKind::WlanController
            | NodeKind::VoipPbx
            | NodeKind::Ats
            | NodeKind::EnvSensorBar
            | NodeKind::Hsm
            | NodeKind::PtpClock => Some(1),
            NodeKind::Server
            | NodeKind::CoreSwitch
            | NodeKind::PoeCoreSwitch
            | NodeKind::Nas
            | NodeKind::San
            | NodeKind::DiskShelf
            | NodeKind::BackupAppliance
            | NodeKind::Ups
            | NodeKind::Nvr
            | NodeKind::CmtsDslam
            | NodeKind::DdosWaf => Some(2),
            NodeKind::ModularCoreSwitch | NodeKind::AiTrainingNode => Some(4),
            NodeKind::Pc
            | NodeKind::Laptop
            | NodeKind::Workstation
            | NodeKind::ThinClient
            | NodeKind::Smartphone
            | NodeKind::Tablet
            | NodeKind::SingleBoardPc
            | NodeKind::NetworkPrinter
            | NodeKind::PosTerminal
            | NodeKind::SmartTv
            | NodeKind::GameConsole
            | NodeKind::Kiosk
            | NodeKind::IndustrialPlc
            | NodeKind::EdgeNode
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
            | NodeKind::DigitalSignage
            | NodeKind::MediaConverter
            | NodeKind::ConferencePhone
            | NodeKind::CableModem
            | NodeKind::CellularModem
            | NodeKind::SatelliteTerminal
            | NodeKind::LoraGateway
            | NodeKind::CircuitBreaker
            | NodeKind::DieselGenerator
            | NodeKind::CoolingUnit => None,
        }
    }

    pub fn is_rack_mountable(self) -> bool {
        self.rack_units().is_some()
    }

    pub fn default_port_names(self) -> &'static [&'static str] {
        match self {
            NodeKind::Pc
            | NodeKind::Laptop
            | NodeKind::ThinClient
            | NodeKind::SingleBoardPc
            | NodeKind::NetworkPrinter
            | NodeKind::SmartTv
            | NodeKind::GameConsole
            | NodeKind::Kiosk
            | NodeKind::ConferencePhone
            | NodeKind::EnvSensorBar => &["eth0"],
            NodeKind::Smartphone | NodeKind::Tablet => &["wlan0"],
            NodeKind::Workstation | NodeKind::IndustrialPlc | NodeKind::EdgeNode => {
                &["eth0", "eth1"]
            }
            NodeKind::PosTerminal => &["eth0", "aux0"],
            NodeKind::Server
            | NodeKind::Nas
            | NodeKind::ObjectStorage
            | NodeKind::BackupAppliance => &["eth0", "eth1"],
            NodeKind::San => &["iscsi0", "iscsi1", "fc0", "mgmt0"],
            NodeKind::DiskShelf => &["sas0", "sas1", "mgmt0"],
            NodeKind::Nvr => &["eth0", "eth1", "cam0", "cam1"],
            NodeKind::Switch | NodeKind::PoeSwitch => {
                &["fa0/1", "fa0/2", "fa0/3", "fa0/4", "fa0/5", "fa0/6"]
            }
            NodeKind::CoreSwitch | NodeKind::PoeCoreSwitch | NodeKind::ModularCoreSwitch => &[
                "gi0/1", "gi0/2", "gi0/3", "gi0/4", "gi0/5", "gi0/6", "gi0/7", "gi0/8", "gi0/9",
                "gi0/10", "gi0/11", "gi0/12", "gi0/13", "gi0/14", "gi0/15", "gi0/16", "gi0/17",
                "gi0/18", "gi0/19", "gi0/20", "gi0/21", "gi0/22", "gi0/23", "gi0/24",
            ],
            NodeKind::PatchPanel => &[
                "p01", "p02", "p03", "p04", "p05", "p06", "p07", "p08", "p09", "p10", "p11", "p12",
            ],
            NodeKind::AggregationSwitch => &[
                "sfp0/1", "sfp0/2", "sfp0/3", "sfp0/4", "sfp0/5", "sfp0/6", "sfp0/7", "sfp0/8",
                "sfp0/9", "sfp0/10", "sfp0/11", "sfp0/12",
            ],
            NodeKind::SanSwitch => &["fc0", "fc1", "fc2", "fc3", "fc4", "fc5", "fc6", "fc7"],
            NodeKind::InfinibandSwitch => &[
                "ib0", "ib1", "ib2", "ib3", "ib4", "ib5", "ib6", "ib7", "ib8", "ib9", "ib10",
                "ib11",
            ],
            NodeKind::MediaConverter => &["eth0", "sfp0"],
            NodeKind::TerminalServer => &["eth0", "tty0", "tty1", "tty2", "tty3", "tty4", "tty5"],
            NodeKind::KvmSwitch => &["mgmt0", "kvm0", "kvm1", "kvm2", "kvm3"],
            NodeKind::LoadBalancer => &["vip0", "srv0", "srv1", "mgmt0"],
            NodeKind::WlanController => &["eth0", "eth1", "mgmt0"],
            NodeKind::VoipPbx => &["eth0", "wan0", "fxo0", "fxo1"],
            NodeKind::CableModem | NodeKind::CellularModem | NodeKind::SatelliteTerminal => {
                &["wan0", "eth0"]
            }
            NodeKind::CmtsDslam => &["wan0", "line0", "line1", "line2", "line3", "line4", "line5"],
            NodeKind::PoeInjector => &["data0", "poe0"],
            NodeKind::Router => &["eth0", "eth1", "eth2", "eth3"],
            NodeKind::Firewall => &["wan0", "lan0", "dmz0"],
            NodeKind::DdosWaf => &["wan0", "clean0", "mgmt0"],
            NodeKind::Cloud => &["wan0", "wan1"],
            NodeKind::PowerSource
            | NodeKind::BlankingPanel
            | NodeKind::CableManager
            | NodeKind::CircuitBreaker => &[],
            NodeKind::Ups
            | NodeKind::Pdu
            | NodeKind::Ats
            | NodeKind::DieselGenerator
            | NodeKind::CoolingUnit => &["mgmt0"],
            NodeKind::WifiAp
            | NodeKind::IpCamera
            | NodeKind::PtzCamera
            | NodeKind::AccessController
            | NodeKind::IpIntercom
            | NodeKind::IotSensor
            | NodeKind::PoeLighting
            | NodeKind::DigitalSignage => &["eth0"],
            NodeKind::WirelessBridge | NodeKind::LoraGateway => &["eth0", "rf0"],
            NodeKind::VoipPhone => &["eth0", "pc0"],
            NodeKind::AiTrainingNode => &["eth0", "eth1", "ib0", "ib1"],
            NodeKind::Hsm => &["eth0", "mgmt0"],
            NodeKind::PtpClock => &["eth0", "eth1", "pps0"],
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
            NodeKind::Nvr => Self {
                raid_level: "RAID 5 (NVR)".into(),
                capacity_tb: 64,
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

/// An individual branch circuit breaker inside a `CircuitBreaker` electrical distribution panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreakerCircuit {
    /// 1-based breaker slot (`1..=6`).
    pub slot: u8,
    /// User-editable circuit name (e.g. `"CB-1"`, `"RACK-A"`, `"COOLING"`).
    pub label: String,
    /// Individual branch switch (`true` = closed/ON, `false` = open/OFF).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Per-circuit overload capacity in Watts (e.g. `1800` = 15A, `2400` = 20A, `3600` = 30A).
    #[serde(default = "default_circuit_watts")]
    pub max_watts: u32,
    /// Whether this branch circuit tripped due to overload (`current_load_watts > max_watts`).
    #[serde(default)]
    pub tripped: bool,
    /// Computed live load wattage drawn through this specific branch breaker.
    #[serde(skip)]
    pub current_load_watts: u32,
}

impl BreakerCircuit {
    pub fn default_panel_circuits() -> Vec<Self> {
        (1..=6)
            .map(|slot| Self {
                slot,
                label: format!("CB-{slot}"),
                enabled: true,
                max_watts: 1800,
                tripped: false,
                current_load_watts: 0,
            })
            .collect()
    }

    /// True if this branch breaker can conduct power (switch closed and not tripped).
    pub fn is_closed(&self) -> bool {
        self.enabled && !self.tripped
    }

    /// Approximate nominal US 120V amperage label (`15A`, `20A`, `30A`, etc.).
    pub fn amps_approx(&self) -> u32 {
        (self.max_watts + 60) / 120
    }
}

fn default_circuit_watts() -> u32 {
    1800
}

/// Pure in-memory electrical power configuration & runtime telemetry for a device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerState {
    /// Physical power switch / main circuit breaker (`false` = switched off).
    #[serde(default = "default_true")]
    pub power_switch: bool,
    /// Maximum load capacity in Watts (meaningful for `PowerSource`, `Ups`, `Pdu`, `CircuitBreaker`, `Ats`, `DieselGenerator`).
    #[serde(default)]
    pub max_watts: u32,
    /// Configurable PoE power sourcing budget in Watts (for `PoeSwitch` / `PoeInjector`).
    #[serde(default)]
    pub poe_budget_watts: u32,
    /// UPS battery state of charge in `[0.0, 100.0]`.
    #[serde(default = "default_battery")]
    pub battery_pct: f32,
    /// Main breaker tripped due to overload (`current_load_watts > max_watts`).
    #[serde(default)]
    pub tripped: bool,
    /// Individual branch circuit breakers (populated with 6 circuits for `NodeKind::CircuitBreaker`).
    #[serde(default)]
    pub circuits: Vec<BreakerCircuit>,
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
            circuits: Vec::new(),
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
            NodeKind::CircuitBreaker => 4800,
            NodeKind::Ats => 2400,
            NodeKind::DieselGenerator => 12000,
            _ => 0,
        };
        let poe_budget_watts = match kind {
            NodeKind::PoeSwitch => 180,
            NodeKind::PoeCoreSwitch => 740,
            NodeKind::PoeInjector => 60,
            _ => 0,
        };
        let circuits = if kind == NodeKind::CircuitBreaker {
            BreakerCircuit::default_panel_circuits()
        } else {
            Vec::new()
        };
        Self {
            power_switch: true,
            max_watts,
            poe_budget_watts,
            battery_pct: 100.0,
            tripped: false,
            circuits,
            is_powered: matches!(
                kind,
                NodeKind::PowerSource | NodeKind::DieselGenerator | NodeKind::Cloud
            ) || kind.is_passive(),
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
            NodeKind::Workstation => 350,
            NodeKind::ThinClient => 20,
            NodeKind::Smartphone => 5,
            NodeKind::Tablet => 12,
            NodeKind::SingleBoardPc => 10,
            NodeKind::NetworkPrinter => 120,
            NodeKind::PosTerminal => 45,
            NodeKind::SmartTv => 110,
            NodeKind::GameConsole => 180,
            NodeKind::Kiosk => 85,
            NodeKind::IndustrialPlc => 35,
            NodeKind::EdgeNode => 90,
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
            // Passive Rack Accessories
            NodeKind::PatchPanel | NodeKind::BlankingPanel | NodeKind::CableManager => 0,
            // Enterprise Switching, Fiber & OOB Management
            NodeKind::AggregationSwitch => 110,
            NodeKind::ModularCoreSwitch => 420,
            NodeKind::SanSwitch => 85,
            NodeKind::InfinibandSwitch => 180,
            NodeKind::MediaConverter => 8,
            NodeKind::TerminalServer => 30,
            NodeKind::KvmSwitch => 25,
            NodeKind::LoadBalancer => 95,
            // Video, Wireless & Voice Infrastructure
            NodeKind::Nvr => 130,
            NodeKind::WlanController => 70,
            NodeKind::ConferencePhone => 12,
            NodeKind::VoipPbx => 55,
            // WAN, Telecom & RF
            NodeKind::CableModem => 15,
            NodeKind::CmtsDslam => 220,
            NodeKind::CellularModem => 18,
            NodeKind::SatelliteTerminal => 75,
            NodeKind::LoraGateway => 14,
            // Power Distribution & Facility Cooling
            NodeKind::CircuitBreaker => 0,
            NodeKind::Ats => 10,
            NodeKind::DieselGenerator => 0,
            NodeKind::CoolingUnit => 650,
            NodeKind::EnvSensorBar => 10,
            // High-Density Compute, Security & Timing
            NodeKind::AiTrainingNode => 1400,
            NodeKind::Hsm => 65,
            NodeKind::DdosWaf => 190,
            NodeKind::PtpClock => 35,
        }
    }

    pub fn is_powered(&self) -> bool {
        if self.kind == NodeKind::Cloud || self.kind.is_passive() {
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
