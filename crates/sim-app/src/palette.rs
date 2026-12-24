use crate::templates::{self, TemplateEntry, TemplateRef};
use crate::theme;
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use sim_core::{NodeKind, PacketVisualKind, ServerRole};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteItemKind {
    Rack(u8),
    Device(NodeKind),
    Server(ServerRole),
}

impl PaletteItemKind {
    pub fn is_rack_mountable(self) -> bool {
        match self {
            PaletteItemKind::Rack(_) => false,
            PaletteItemKind::Server(_) => true,
            PaletteItemKind::Device(k) => k.is_rack_mountable(),
        }
    }

    pub fn rack_units(self) -> Option<u8> {
        match self {
            PaletteItemKind::Rack(_) => None,
            PaletteItemKind::Server(role) => Some(role.rack_units()),
            PaletteItemKind::Device(k) => k.rack_units(),
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            PaletteItemKind::Rack(_) => "Server Rack",
            PaletteItemKind::Server(r) => r.display_name(),
            PaletteItemKind::Device(k) => k.display_name(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    None,
    StartDrag(PaletteItemKind),
    SpawnDefault(PaletteItemKind),
    SpawnTemplate(TemplateRef),
    StartDragTemplate(TemplateRef),
    SaveSelectionAsTemplate,
    AddFloorZone,
    AddStickyNote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaletteTab {
    #[default]
    Devices,
    Templates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaletteFilter {
    #[default]
    All,
    Rack,
    Floor,
    Network,
    Power,
    Poe,
    Security,
    WanRf,
}

impl PaletteFilter {
    pub const ALL: [PaletteFilter; 8] = [
        PaletteFilter::All,
        PaletteFilter::Rack,
        PaletteFilter::Floor,
        PaletteFilter::Network,
        PaletteFilter::Power,
        PaletteFilter::Poe,
        PaletteFilter::Security,
        PaletteFilter::WanRf,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PaletteFilter::All => "All",
            PaletteFilter::Rack => "Rack",
            PaletteFilter::Floor => "Floor",
            PaletteFilter::Network => "Network",
            PaletteFilter::Power => "Power",
            PaletteFilter::Poe => "PoE",
            PaletteFilter::Security => "Security",
            PaletteFilter::WanRf => "WAN/RF",
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            PaletteFilter::All => theme::ACCENT_CYAN,
            PaletteFilter::Rack => Color32::from_rgb(148, 163, 184),
            PaletteFilter::Floor => theme::ACCENT_BLUE,
            PaletteFilter::Network => theme::ACCENT_EMERALD,
            PaletteFilter::Power => theme::ACCENT_POWER_LIVE,
            PaletteFilter::Poe => theme::ACCENT_AMBER,
            PaletteFilter::Security => theme::ACCENT_ROSE,
            PaletteFilter::WanRf => theme::ACCENT_INDIGO,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PaletteState {
    pub search_query: String,
    pub active_filter: PaletteFilter,
    pub collapsed_categories: HashSet<&'static str>,
    pub active_tab: PaletteTab,
    pub custom_templates: Vec<TemplateEntry>,
    pub templates_dirty: bool,
}

impl Default for PaletteState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            active_filter: PaletteFilter::All,
            collapsed_categories: HashSet::new(),
            active_tab: PaletteTab::Devices,
            custom_templates: Vec::new(),
            templates_dirty: true,
        }
    }
}

const TAG_NETWORK: u8 = 1 << 0;
const TAG_POWER: u8 = 1 << 1;
const TAG_POE: u8 = 1 << 2;
const TAG_SECURITY: u8 = 1 << 3;
const TAG_WAN_RF: u8 = 1 << 4;

#[derive(Clone, Copy)]
enum PillKind {
    RackCabinet,
    U1,
    U2,
    U4,
    Floor,
    Poe,
    Passive0W,
}

impl PillKind {
    fn text(self) -> &'static str {
        match self {
            PillKind::RackCabinet => "CAB",
            PillKind::U1 => "1U",
            PillKind::U2 => "2U",
            PillKind::U4 => "4U",
            PillKind::Floor => "FLR",
            PillKind::Poe => "PoE",
            PillKind::Passive0W => "0W",
        }
    }

    fn color(self) -> Color32 {
        match self {
            PillKind::RackCabinet => Color32::from_rgb(203, 213, 225),
            PillKind::U1 => theme::ACCENT_CYAN,
            PillKind::U2 => theme::ACCENT_VIOLET,
            PillKind::U4 => Color32::from_rgb(163, 230, 53),
            PillKind::Floor => Color32::from_rgb(148, 163, 184),
            PillKind::Poe => theme::ACCENT_POWER_LIVE,
            PillKind::Passive0W => Color32::from_rgb(148, 163, 184),
        }
    }
}

struct PaletteEntry {
    item: PaletteItemKind,
    title: &'static str,
    subtitle: &'static str,
    accent: Color32,
    pill: PillKind,
    tags: u8,
    keywords: &'static str,
}

impl PaletteEntry {
    fn matches_filter(&self, filter: PaletteFilter) -> bool {
        match filter {
            PaletteFilter::All => true,
            PaletteFilter::Rack => {
                matches!(self.item, PaletteItemKind::Rack(_)) || self.item.is_rack_mountable()
            }
            PaletteFilter::Floor => {
                !matches!(self.item, PaletteItemKind::Rack(_)) && !self.item.is_rack_mountable()
            }
            PaletteFilter::Network => (self.tags & TAG_NETWORK) != 0,
            PaletteFilter::Power => (self.tags & TAG_POWER) != 0,
            PaletteFilter::Poe => (self.tags & TAG_POE) != 0,
            PaletteFilter::Security => (self.tags & TAG_SECURITY) != 0,
            PaletteFilter::WanRf => (self.tags & TAG_WAN_RF) != 0,
        }
    }

    fn matches_query(&self, category_heading: &str, tokens: &[&str]) -> bool {
        if tokens.is_empty() {
            return true;
        }
        let title_l = self.title.to_ascii_lowercase();
        let sub_l = self.subtitle.to_ascii_lowercase();
        let cat_l = category_heading.to_ascii_lowercase();
        let pill_l = self.pill.text().to_ascii_lowercase();
        let form_tag = if matches!(self.item, PaletteItemKind::Rack(_)) {
            "rack cabinet"
        } else if self.item.is_rack_mountable() {
            match self.item.rack_units() {
                Some(1) => "rack 1u",
                Some(2) => "rack 2u",
                Some(4) => "rack 4u",
                _ => "rack",
            }
        } else {
            "floor"
        };

        tokens.iter().all(|tok| {
            title_l.contains(tok)
                || sub_l.contains(tok)
                || cat_l.contains(tok)
                || pill_l.contains(tok)
                || form_tag.contains(tok)
                || self.keywords.contains(tok)
        })
    }
}

struct PaletteCategory {
    id: &'static str,
    heading: &'static str,
    entries: &'static [PaletteEntry],
}

const RACKS_PASSIVE: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Rack(8),
        title: "Server Rack",
        subtitle: "19\" cabinet • 4U–16U",
        accent: Color32::from_rgb(148, 163, 184),
        pill: PillKind::RackCabinet,
        tags: 0,
        keywords: "rack cabinet enclosure 19 inch frame",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PatchPanel),
        title: "Patch Panel (12P)",
        subtitle: "1U • 12x RJ45 Passive L2",
        accent: Color32::from_rgb(148, 163, 184),
        pill: PillKind::Passive0W,
        tags: TAG_NETWORK,
        keywords: "1u rack passive 0w patch panel rj45 punchdown structured cabling",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::BlankingPanel),
        title: "Blanking Panel",
        subtitle: "1U • Airflow filler plate",
        accent: Color32::from_rgb(100, 116, 139),
        pill: PillKind::Passive0W,
        tags: 0,
        keywords: "1u rack passive 0w blanking blank filler airflow cooling baffle",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::CableManager),
        title: "Cable Manager",
        subtitle: "1U • Horizontal D-ring bar",
        accent: Color32::from_rgb(120, 138, 162),
        pill: PillKind::Passive0W,
        tags: 0,
        keywords: "1u rack passive 0w cable manager brush d-ring organizer wire",
    },
];

const SWITCHING_ROUTING: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Switch),
        title: "Switch 6P L2",
        subtitle: "6x RJ45 • MAC learning",
        accent: theme::ACCENT_EMERALD,
        pill: PillKind::U1,
        tags: TAG_NETWORK,
        keywords: "1u rack network switch ethernet l2 access rj45",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::CoreSwitch),
        title: "Switch 24P L2",
        subtitle: "24x Gi RJ45 • High-Density",
        accent: Color32::from_rgb(34, 197, 94),
        pill: PillKind::U2,
        tags: TAG_NETWORK,
        keywords: "2u rack network core switch 24p gigabit l2 high density",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::AggregationSwitch),
        title: "Aggregation Switch",
        subtitle: "12x SFP+ • Fiber L2 110W",
        accent: Color32::from_rgb(16, 185, 129),
        pill: PillKind::U1,
        tags: TAG_NETWORK,
        keywords: "1u rack network aggregation switch 12p sfp sfp+ fiber distribution spine",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::ModularCoreSwitch),
        title: "Modular Core Switch",
        subtitle: "24x Gi L3 • 4U Core 420W",
        accent: Color32::from_rgb(34, 211, 126),
        pill: PillKind::U4,
        tags: TAG_NETWORK,
        keywords: "4u rack network modular core switch l3 chassis spine backbone router",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::SanSwitch),
        title: "SAN Fiber Switch",
        subtitle: "8x FC optical • 85W Fabric",
        accent: Color32::from_rgb(251, 146, 60),
        pill: PillKind::U1,
        tags: TAG_NETWORK,
        keywords: "1u rack network san fiber fibre channel fc optical storage fabric switch",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::InfinibandSwitch),
        title: "InfiniBand NDR Switch",
        subtitle: "12x IB OSFP • 180W AI Fabric",
        accent: Color32::from_rgb(132, 204, 22),
        pill: PillKind::U1,
        tags: TAG_NETWORK,
        keywords: "1u rack network infiniband ib ndr hdr osfp qsfp rdma hpc ai cluster gpu fabric switch quantum mellanox",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::MediaConverter),
        title: "Media Converter",
        subtitle: "eth0 <-> sfp0 • Cu/Fiber 8W",
        accent: Color32::from_rgb(245, 158, 11),
        pill: PillKind::Floor,
        tags: TAG_NETWORK,
        keywords: "floor network media converter copper fiber sfp bridge transceiver",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Router),
        title: "Router L3",
        subtitle: "4x RJ45 • Routing + TTL",
        accent: theme::ACCENT_AMBER,
        pill: PillKind::U1,
        tags: TAG_NETWORK | TAG_WAN_RF,
        keywords: "1u rack network router l3 gateway bgp ospf wan",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::LoadBalancer),
        title: "Load Balancer (ADC)",
        subtitle: "vip0 + srv0/1 • 95W L4/L7",
        accent: Color32::from_rgb(59, 130, 246),
        pill: PillKind::U1,
        tags: TAG_NETWORK,
        keywords: "1u rack network load balancer adc proxy vip reverse proxy haproxy f5",
    },
];

const SECURITY_FIREWALLS: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Firewall),
        title: "Firewall ACL",
        subtitle: "3x RJ45 • Allow / Deny",
        accent: theme::ACCENT_ROSE,
        pill: PillKind::U1,
        tags: TAG_NETWORK | TAG_SECURITY,
        keywords: "1u rack security firewall acl ngfw utm filter gateway",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::DdosWaf),
        title: "DDoS Scrubber / WAF",
        subtitle: "wan0->clean0 • ACL 190W",
        accent: Color32::from_rgb(244, 63, 94),
        pill: PillKind::U2,
        tags: TAG_NETWORK | TAG_SECURITY | TAG_WAN_RF,
        keywords: "2u rack security ddos scrubber waf firewall mitigation acl wan",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Hsm),
        title: "Security Module (HSM)",
        subtitle: "FIPS 140-3 • Crypto 65W",
        accent: Color32::from_rgb(234, 179, 8),
        pill: PillKind::U1,
        tags: TAG_SECURITY,
        keywords: "1u rack security hsm hardware security module fips crypto keys pki",
    },
];

const SERVERS_COMPUTE: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::Web),
        title: "Web Server",
        subtitle: "2x RJ45 • HTTP / HTTPS",
        accent: theme::ACCENT_VIOLET,
        pill: PillKind::U1,
        tags: 0,
        keywords: "1u rack server compute web http https nginx apache",
    },
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::Database),
        title: "Database Server",
        subtitle: "2x RJ45 • SQL / NVMe",
        accent: theme::ACCENT_INDIGO,
        pill: PillKind::U2,
        tags: 0,
        keywords: "2u rack server compute database db sql postgres nvme",
    },
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::Dns),
        title: "DNS Server",
        subtitle: "2x RJ45 • DNS / DHCP",
        accent: Color32::from_rgb(96, 165, 250),
        pill: PillKind::U1,
        tags: TAG_NETWORK,
        keywords: "1u rack server compute dns dhcp resolver bind",
    },
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::App),
        title: "App Server",
        subtitle: "2x RJ45 • API / Compute",
        accent: theme::ACCENT_ORCHID,
        pill: PillKind::U1,
        tags: 0,
        keywords: "1u rack server compute app api backend microservice",
    },
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::Hypervisor),
        title: "Hypervisor Host",
        subtitle: "2x RJ45 • VM Cluster",
        accent: theme::ACCENT_FUCHSIA,
        pill: PillKind::U2,
        tags: 0,
        keywords: "2u rack server compute hypervisor vm proxmox esxi kvm cluster",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::AiTrainingNode),
        title: "AI Training Node",
        subtitle: "8x GPU • 2x IB • 1400W",
        accent: Color32::from_rgb(163, 230, 53),
        pill: PillKind::U4,
        tags: 0,
        keywords: "4u rack compute server ai training gpu dgx h100 infiniband ml llm",
    },
];

const STORAGE_NVR: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Nas),
        title: "NAS Storage",
        subtitle: "2x RJ45 • SMB/NFS RAID",
        accent: theme::ACCENT_TEAL,
        pill: PillKind::U2,
        tags: 0,
        keywords: "2u rack storage nas smb nfs raid file server",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::San),
        title: "SAN Array",
        subtitle: "4x port • iSCSI/FC Block",
        accent: Color32::from_rgb(6, 182, 212),
        pill: PillKind::U2,
        tags: 0,
        keywords: "2u rack storage san array iscsi fc fiber block",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::ObjectStorage),
        title: "Object Storage",
        subtitle: "2x RJ45 • S3 / Ceph Node",
        accent: Color32::from_rgb(45, 212, 191),
        pill: PillKind::U1,
        tags: 0,
        keywords: "1u rack storage object s3 ceph minio blob",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::DiskShelf),
        title: "JBOD Disk Shelf",
        subtitle: "3x port • 12-Bay Exp",
        accent: Color32::from_rgb(56, 189, 248),
        pill: PillKind::U2,
        tags: 0,
        keywords: "2u rack storage jbod disk shelf expansion sas bays",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::BackupAppliance),
        title: "Backup / Tape Lib",
        subtitle: "2x RJ45 • LTO / Vault",
        accent: Color32::from_rgb(251, 146, 60),
        pill: PillKind::U2,
        tags: 0,
        keywords: "2u rack storage backup appliance tape library lto archive vault",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Nvr),
        title: "Dedicated NVR",
        subtitle: "2x eth + 2x cam • 130W",
        accent: Color32::from_rgb(248, 113, 113),
        pill: PillKind::U2,
        tags: TAG_SECURITY,
        keywords: "2u rack storage security nvr camera cctv video recorder raid surveillance",
    },
];

const RACK_MGMT_TIMING: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::TerminalServer),
        title: "Serial Console Server",
        subtitle: "eth0 + 6x TTY • 30W OOB",
        accent: Color32::from_rgb(34, 211, 238),
        pill: PillKind::U1,
        tags: TAG_NETWORK,
        keywords: "1u rack serial terminal console server tty rs232 oob management",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::KvmSwitch),
        title: "Rack KVM Switch",
        subtitle: "mgmt0 + 4x KVM • 25W",
        accent: Color32::from_rgb(139, 92, 246),
        pill: PillKind::U1,
        tags: TAG_NETWORK,
        keywords: "1u rack kvm switch console keyboard video mouse management",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PtpClock),
        title: "PTP Grandmaster",
        subtitle: "GNSS • 2x eth + PPS 35W",
        accent: Color32::from_rgb(192, 132, 252),
        pill: PillKind::U1,
        tags: TAG_NETWORK | TAG_WAN_RF,
        keywords: "1u rack timing ptp grandmaster clock ntp gnss gps atomic sync pps",
    },
];

const POWER_DISTRIBUTION: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PowerSource),
        title: "Wall Outlet (Mains)",
        subtitle: "4x AC out • 2400W Feed",
        accent: Color32::from_rgb(250, 204, 21),
        pill: PillKind::Floor,
        tags: TAG_POWER,
        keywords: "floor power mains wall outlet ac utility source electricity",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::CircuitBreaker),
        title: "Circuit Breaker Panel",
        subtitle: "6x AC out • 4800W Dist",
        accent: Color32::from_rgb(239, 98, 68),
        pill: PillKind::Floor,
        tags: TAG_POWER,
        keywords: "floor power circuit breaker panel distribution electrical 4800w",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::DieselGenerator),
        title: "Diesel Generator",
        subtitle: "6x AC out • 12000W Stby",
        accent: Color32::from_rgb(249, 115, 22),
        pill: PillKind::Floor,
        tags: TAG_POWER,
        keywords: "floor power diesel generator backup standby emergency 12000w",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Ats),
        title: "Auto Transfer Switch",
        subtitle: "Dual A/B in • 2400W ATS",
        accent: Color32::from_rgb(251, 191, 36),
        pill: PillKind::U1,
        tags: TAG_POWER,
        keywords: "1u rack power ats automatic transfer switch redundant dual feed failover",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Ups),
        title: "Rack UPS",
        subtitle: "4x AC out • Battery",
        accent: Color32::from_rgb(234, 179, 8),
        pill: PillKind::U2,
        tags: TAG_POWER,
        keywords: "2u rack power ups battery backup uninterruptible",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Pdu),
        title: "Rack PDU",
        subtitle: "8x AC out • Power Strip",
        accent: Color32::from_rgb(249, 115, 22),
        pill: PillKind::U1,
        tags: TAG_POWER,
        keywords: "1u rack power pdu strip outlets distribution",
    },
];

const COOLING_ENV: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::CoolingUnit),
        title: "In-Row Cooling (CRAC)",
        subtitle: "mgmt0 • 650W Precision",
        accent: Color32::from_rgb(96, 215, 255),
        pill: PillKind::Floor,
        tags: TAG_POWER,
        keywords: "floor cooling crac crah hvac air conditioner thermal chiller in-row",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::EnvSensorBar),
        title: "Env Sensor Bar",
        subtitle: "Temp / Humidity • 10W",
        accent: Color32::from_rgb(45, 212, 191),
        pill: PillKind::U1,
        tags: TAG_POWER,
        keywords: "1u rack env sensor temperature humidity telemetry cooling thermal monitoring",
    },
];

const WAN_MODEMS_ISP: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Cloud),
        title: "Internet / Cloud",
        subtitle: "2x wan • Public 8.8.8.8",
        accent: Color32::from_rgb(96, 165, 250),
        pill: PillKind::Floor,
        tags: TAG_WAN_RF,
        keywords: "floor wan internet cloud isp public external",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::CableModem),
        title: "Cable Modem (DOCSIS)",
        subtitle: "wan0 + eth0 • 15W Coax",
        accent: Color32::from_rgb(14, 165, 233),
        pill: PillKind::Floor,
        tags: TAG_NETWORK | TAG_WAN_RF,
        keywords: "floor wan telecom cable modem docsis coax broadband isp",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::CmtsDslam),
        title: "CMTS / DSLAM Headend",
        subtitle: "wan0 + 6x line • 220W",
        accent: Color32::from_rgb(99, 102, 241),
        pill: PillKind::U2,
        tags: TAG_NETWORK | TAG_WAN_RF,
        keywords: "2u rack wan telecom cmts dslam docsis isp headend subscriber",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::CellularModem),
        title: "5G / LTE Failover",
        subtitle: "wan0 + eth0 • 18W Cell",
        accent: Color32::from_rgb(52, 211, 153),
        pill: PillKind::Floor,
        tags: TAG_NETWORK | TAG_WAN_RF,
        keywords: "floor wan wireless rf cellular modem 5g lte failover cradlepoint sim",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::SatelliteTerminal),
        title: "Satellite / LEO Dish",
        subtitle: "wan0 + eth0 • 75W LEO",
        accent: Color32::from_rgb(129, 140, 248),
        pill: PillKind::Floor,
        tags: TAG_NETWORK | TAG_WAN_RF,
        keywords: "floor wan wireless rf satellite dish leo starlink vsat terminal",
    },
];

const POE_SOURCING: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PoeSwitch),
        title: "PoE+ Switch 6P",
        subtitle: "6x PoE RJ45 • 180W",
        accent: Color32::from_rgb(16, 185, 129),
        pill: PillKind::U1,
        tags: TAG_NETWORK | TAG_POWER | TAG_POE,
        keywords: "1u rack network power poe pse switch 802.3at 180w",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PoeCoreSwitch),
        title: "PoE++ Switch 24P",
        subtitle: "24x PoE++ • 740W",
        accent: Color32::from_rgb(20, 184, 166),
        pill: PillKind::U2,
        tags: TAG_NETWORK | TAG_POWER | TAG_POE,
        keywords: "2u rack network power poe pse core switch 24p 802.3bt 740w",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PoeInjector),
        title: "PoE++ Injector",
        subtitle: "data0->poe0 • 60W Midspan",
        accent: Color32::from_rgb(245, 158, 11),
        pill: PillKind::Floor,
        tags: TAG_NETWORK | TAG_POWER | TAG_POE,
        keywords: "floor power poe pse injector midspan 802.3bt 60w",
    },
];

const WIRELESS_RF: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::WlanController),
        title: "WLAN Controller",
        subtitle: "2x eth + mgmt • 70W WLC",
        accent: Color32::from_rgb(56, 189, 248),
        pill: PillKind::U1,
        tags: TAG_NETWORK | TAG_WAN_RF,
        keywords: "1u rack network wireless wlan controller wlc wifi ap management",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::WifiAp),
        title: "Wi-Fi 6 Access Point",
        subtitle: "802.3at PoE+ • 15W",
        accent: Color32::from_rgb(56, 189, 248),
        pill: PillKind::Poe,
        tags: TAG_NETWORK | TAG_POE | TAG_WAN_RF,
        keywords: "floor poe wireless wifi ap access point wlan rf",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::WirelessBridge),
        title: "PtP Wireless Bridge",
        subtitle: "802.3at PoE+ • 22W",
        accent: Color32::from_rgb(14, 165, 233),
        pill: PillKind::Poe,
        tags: TAG_NETWORK | TAG_POE | TAG_WAN_RF,
        keywords: "floor poe wireless bridge ptp dish microwave rf backhaul",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::LoraGateway),
        title: "RF / LoRaWAN Gateway",
        subtitle: "802.3at PoE+ • 14W RF",
        accent: Color32::from_rgb(74, 222, 128),
        pill: PillKind::Poe,
        tags: TAG_POE | TAG_WAN_RF,
        keywords: "floor poe wireless rf lora lorawan gateway iot sub-ghz antenna",
    },
];

const PHYSICAL_SECURITY: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::IpCamera),
        title: "IP Security Camera",
        subtitle: "802.3af PoE • 12W",
        accent: Color32::from_rgb(244, 63, 94),
        pill: PillKind::Poe,
        tags: TAG_POE | TAG_SECURITY,
        keywords: "floor poe security ip camera cctv surveillance bullet",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PtzCamera),
        title: "PTZ Dome Camera",
        subtitle: "802.3bt PoE++ • 45W",
        accent: Color32::from_rgb(239, 68, 68),
        pill: PillKind::Poe,
        tags: TAG_POE | TAG_SECURITY,
        keywords: "floor poe security ptz dome camera cctv surveillance",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::AccessController),
        title: "Door Access Ctrl",
        subtitle: "802.3at PoE+ • 18W",
        accent: Color32::from_rgb(251, 113, 133),
        pill: PillKind::Poe,
        tags: TAG_POE | TAG_SECURITY,
        keywords: "floor poe security door access controller rfid badge lock",
    },
];

const VOICE_TELEPHONY: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::VoipPbx),
        title: "PBX / VoIP Gateway",
        subtitle: "eth/wan + 2x FXO • 55W",
        accent: Color32::from_rgb(168, 85, 247),
        pill: PillKind::U1,
        tags: TAG_WAN_RF,
        keywords: "1u rack telecom voice voip pbx sip fxo pstn asterisk telephony",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::VoipPhone),
        title: "VoIP Desk Phone",
        subtitle: "802.3af PoE • 7W",
        accent: Color32::from_rgb(168, 85, 247),
        pill: PillKind::Poe,
        tags: TAG_POE | TAG_WAN_RF,
        keywords: "floor poe voice voip desk phone sip handset telecom",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::ConferencePhone),
        title: "VoIP Conference Phone",
        subtitle: "802.3af PoE • 12W SIP",
        accent: Color32::from_rgb(217, 70, 239),
        pill: PillKind::Poe,
        tags: TAG_POE | TAG_WAN_RF,
        keywords: "floor poe voice voip conference spider phone polycom sip collab",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::IpIntercom),
        title: "IP Intercom / Paging",
        subtitle: "802.3af PoE • 10W",
        accent: Color32::from_rgb(192, 132, 252),
        pill: PillKind::Poe,
        tags: TAG_POE | TAG_SECURITY,
        keywords: "floor poe voice security ip intercom paging speaker door",
    },
];

const POE_IOT_BUILDING: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::IotSensor),
        title: "IoT Sensor Hub",
        subtitle: "802.3af PoE • 4W",
        accent: Color32::from_rgb(74, 222, 128),
        pill: PillKind::Poe,
        tags: TAG_POE,
        keywords: "floor poe iot sensor telemetry building automation",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PoeLighting),
        title: "PoE Smart LED Panel",
        subtitle: "802.3bt PoE++ • 35W",
        accent: Color32::from_rgb(253, 224, 71),
        pill: PillKind::Poe,
        tags: TAG_POE,
        keywords: "floor poe smart lighting led panel building iot",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::DigitalSignage),
        title: "Digital Signage",
        subtitle: "802.3bt PoE++ • 50W",
        accent: Color32::from_rgb(99, 102, 241),
        pill: PillKind::Poe,
        tags: TAG_POE,
        keywords: "floor poe digital signage display screen building",
    },
];

const COMPUTING_ENDPOINTS: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Pc),
        title: "PC / Desktop",
        subtitle: "1x eth0 • 150W Desk",
        accent: theme::ACCENT_CYAN,
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor endpoint pc desktop computer client",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Laptop),
        title: "Laptop",
        subtitle: "1x eth0 • 65W Mobile",
        accent: Color32::from_rgb(103, 232, 249),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor endpoint laptop notebook mobile client",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Workstation),
        title: "Pro Workstation",
        subtitle: "2x eth • 350W Dual-NIC",
        accent: Color32::from_rgb(56, 189, 248),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor endpoint workstation tower dual nic cad render",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::ThinClient),
        title: "Thin Client / VDI",
        subtitle: "1x eth0 • 20W Micro Box",
        accent: Color32::from_rgb(125, 211, 252),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor endpoint thin client vdi zero client micro",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Smartphone),
        title: "Smartphone",
        subtitle: "1x wlan0 • 5W Handheld",
        accent: Color32::from_rgb(165, 180, 252),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor endpoint smartphone mobile phone wireless",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Tablet),
        title: "Tablet",
        subtitle: "1x wlan0 • 12W Slate",
        accent: Color32::from_rgb(129, 140, 248),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor endpoint tablet ipad slate wireless mobile",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::SingleBoardPc),
        title: "Single-Board PC",
        subtitle: "1x eth0 • 10W Homelab",
        accent: Color32::from_rgb(74, 222, 128),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor endpoint sbc single board pc raspberry pi homelab",
    },
];

const OFFICE_MEDIA: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::NetworkPrinter),
        title: "Network Printer",
        subtitle: "1x eth0 • 120W MFP",
        accent: Color32::from_rgb(148, 163, 184),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor office network printer mfp copier",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PosTerminal),
        title: "POS Terminal",
        subtitle: "2x eth/aux • 45W Retail",
        accent: Color32::from_rgb(52, 211, 153),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor office retail pos terminal register checkout",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::SmartTv),
        title: "Smart TV / Display",
        subtitle: "1x eth0 • 110W Display",
        accent: Color32::from_rgb(99, 102, 241),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor media smart tv display conference monitor",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::GameConsole),
        title: "Game Console",
        subtitle: "1x eth0 • 180W Media",
        accent: Color32::from_rgb(192, 132, 252),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor media game console gaming lan",
    },
];

const INDUSTRIAL_EDGE: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Kiosk),
        title: "Self-Service Kiosk",
        subtitle: "1x eth0 • 85W Terminal",
        accent: Color32::from_rgb(45, 212, 191),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor industrial kiosk touchscreen self service",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::IndustrialPlc),
        title: "Industrial PLC",
        subtitle: "2x eth • 35W SCADA / OT",
        accent: Color32::from_rgb(251, 191, 36),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor industrial plc scada ot modbus factory automation",
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::EdgeNode),
        title: "Edge AI Box",
        subtitle: "2x eth • 90W Rugged",
        accent: Color32::from_rgb(249, 115, 22),
        pill: PillKind::Floor,
        tags: 0,
        keywords: "floor industrial edge ai node inference rugged jetson",
    },
];

const CATEGORIES: &[PaletteCategory] = &[
    PaletteCategory {
        id: "racks_passive",
        heading: "RACKS & PASSIVE",
        entries: RACKS_PASSIVE,
    },
    PaletteCategory {
        id: "switching_routing",
        heading: "SWITCHING & ROUTING",
        entries: SWITCHING_ROUTING,
    },
    PaletteCategory {
        id: "security_firewalls",
        heading: "SECURITY & FIREWALLS",
        entries: SECURITY_FIREWALLS,
    },
    PaletteCategory {
        id: "servers_compute",
        heading: "SERVERS & COMPUTE",
        entries: SERVERS_COMPUTE,
    },
    PaletteCategory {
        id: "storage_nvr",
        heading: "STORAGE & NVR",
        entries: STORAGE_NVR,
    },
    PaletteCategory {
        id: "rack_mgmt_timing",
        heading: "RACK MGMT & TIMING",
        entries: RACK_MGMT_TIMING,
    },
    PaletteCategory {
        id: "power_distribution",
        heading: "POWER DISTRIBUTION",
        entries: POWER_DISTRIBUTION,
    },
    PaletteCategory {
        id: "cooling_env",
        heading: "COOLING & ENV",
        entries: COOLING_ENV,
    },
    PaletteCategory {
        id: "wan_modems_isp",
        heading: "WAN, MODEMS & ISP",
        entries: WAN_MODEMS_ISP,
    },
    PaletteCategory {
        id: "poe_sourcing",
        heading: "PoE SOURCING (PSE)",
        entries: POE_SOURCING,
    },
    PaletteCategory {
        id: "wireless_rf",
        heading: "WIRELESS & RF",
        entries: WIRELESS_RF,
    },
    PaletteCategory {
        id: "physical_security",
        heading: "PHYSICAL SECURITY",
        entries: PHYSICAL_SECURITY,
    },
    PaletteCategory {
        id: "voice_telephony",
        heading: "VOICE & TELEPHONY",
        entries: VOICE_TELEPHONY,
    },
    PaletteCategory {
        id: "poe_iot_building",
        heading: "PoE IoT & BUILDING",
        entries: POE_IOT_BUILDING,
    },
    PaletteCategory {
        id: "computing_endpoints",
        heading: "COMPUTING ENDPOINTS",
        entries: COMPUTING_ENDPOINTS,
    },
    PaletteCategory {
        id: "office_media",
        heading: "OFFICE & MEDIA",
        entries: OFFICE_MEDIA,
    },
    PaletteCategory {
        id: "industrial_edge",
        heading: "INDUSTRIAL & EDGE",
        entries: INDUSTRIAL_EDGE,
    },
];

pub fn show_palette(ui: &mut egui::Ui, state: &mut PaletteState) -> PaletteAction {
    let mut action = PaletteAction::None;

    let total_count: usize = CATEGORIES.iter().map(|c| c.entries.len()).sum();

    // Single compact top header row: title on left, [+]/[-] expand/collapse on right
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new("HARDWARE PALETTE")
                .size(11.0)
                .strong()
                .color(theme::TEXT_SECONDARY),
        )
        .on_hover_text("Click to place or drag onto canvas / rack");

        if state.active_tab == PaletteTab::Devices {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if ui
                    .add_sized(
                        [20.0, 18.0],
                        egui::Button::new(
                            RichText::new("-")
                                .monospace()
                                .strong()
                                .size(11.0)
                                .color(theme::TEXT_SECONDARY),
                        )
                        .fill(theme::BG_CARD)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(4)),
                    )
                    .on_hover_text("Collapse all categories")
                    .clicked()
                {
                    for cat in CATEGORIES {
                        state.collapsed_categories.insert(cat.id);
                    }
                }
                if ui
                    .add_sized(
                        [20.0, 18.0],
                        egui::Button::new(
                            RichText::new("+")
                                .monospace()
                                .strong()
                                .size(11.0)
                                .color(theme::TEXT_SECONDARY),
                        )
                        .fill(theme::BG_CARD)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(4)),
                    )
                    .on_hover_text("Expand all categories")
                    .clicked()
                {
                    state.collapsed_categories.clear();
                }
            });
        }
    });
    ui.add_space(4.0);

    // Segmented Tab Bar: Hardware (75) | Templates
    render_palette_tab_bar(ui, state, total_count);
    ui.add_space(5.0);

    if state.active_tab == PaletteTab::Templates {
        render_templates_tab(ui, state, &mut action);
        return action;
    }

    // Pre-count matches so live count badge in search bar stays immediate when filtering
    let (pre_shown_count, pre_is_filtering) = {
        let q = state.search_query.trim().to_ascii_lowercase();
        let toks: Vec<&str> = q.split_ascii_whitespace().collect();
        let active_filter = state.active_filter;
        let filtering = !toks.is_empty() || active_filter != PaletteFilter::All;
        let mut count = 0usize;
        if filtering {
            for cat in CATEGORIES {
                for e in cat.entries {
                    if e.matches_filter(active_filter) && e.matches_query(cat.heading, &toks) {
                        count += 1;
                    }
                }
            }
        } else {
            count = total_count;
        }
        (count, filtering)
    };

    // Live Search Bar with inline match count (only when filtering) + inline × clear button
    let search_frame = egui::Frame::new()
        .fill(theme::BG_INPUT)
        .stroke(Stroke::new(
            1.0_f32,
            if !state.search_query.is_empty() {
                theme::ACCENT_CYAN
            } else {
                theme::BORDER_SUBTLE
            },
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(6, 3));

    search_frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let count_txt = if pre_is_filtering {
                Some(format!("{pre_shown_count}/{total_count}"))
            } else {
                None
            };
            let count_w = if count_txt.is_some() { 42.0 } else { 0.0 };
            let clear_w = if state.search_query.is_empty() {
                0.0
            } else {
                22.0
            };
            let edit_w = (ui.available_width() - count_w - clear_w).max(40.0);
            let search_resp = ui.add_sized(
                [edit_w, 18.0],
                egui::TextEdit::singleline(&mut state.search_query)
                    .frame(false)
                    .hint_text(
                        RichText::new(format!("Search {total_count} items..."))
                            .size(11.0)
                            .color(theme::TEXT_PLACEHOLDER),
                    ),
            );
            if search_resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                state.search_query.clear();
                search_resp.surrender_focus();
            }
            if let Some(badge) = count_txt {
                ui.label(
                    RichText::new(badge)
                        .monospace()
                        .size(9.5)
                        .color(theme::ACCENT_CYAN),
                );
            }
            if !state.search_query.is_empty() {
                let clear_btn = ui
                    .add_sized(
                        [16.0, 18.0],
                        egui::Button::new(
                            RichText::new("×")
                                .size(13.0)
                                .strong()
                                .color(theme::TEXT_SECONDARY),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Clear search");
                if clear_btn.clicked() {
                    state.search_query.clear();
                }
            }
        });
    });

    ui.add_space(4.0);

    // Subtle, calm Filter Chips
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(3.0, 3.0);
        for chip in PaletteFilter::ALL {
            let selected = state.active_filter == chip;
            let accent = chip.accent();
            let fill = if selected {
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 44)
            } else {
                theme::BG_CARD
            };
            let stroke = if selected {
                Stroke::new(1.0_f32, accent)
            } else {
                Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
            };
            let text_col = if selected {
                Color32::WHITE
            } else {
                theme::TEXT_SECONDARY
            };
            let btn = egui::Button::new(
                RichText::new(chip.label())
                    .size(10.0)
                    .strong()
                    .color(text_col),
            )
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(4))
            .min_size(Vec2::new(0.0, 19.0));
            if ui.add(btn).clicked() {
                state.active_filter = chip;
            }
        }
    });

    ui.add_space(4.0);

    // Sleek dark-card Zone / Note quick actions
    render_annotation_quick_row(ui, &mut action);

    // Compute filtered matches across all categories
    let query_lower = state.search_query.trim().to_ascii_lowercase();
    let tokens: Vec<&str> = query_lower.split_ascii_whitespace().collect();
    let is_filtering = !tokens.is_empty() || state.active_filter != PaletteFilter::All;

    let mut matched_groups: Vec<(&PaletteCategory, Vec<&PaletteEntry>)> =
        Vec::with_capacity(CATEGORIES.len());

    for cat in CATEGORIES {
        let mut items: Vec<&PaletteEntry> = Vec::new();
        for entry in cat.entries {
            if entry.matches_filter(state.active_filter)
                && entry.matches_query(cat.heading, &tokens)
            {
                items.push(entry);
            }
        }
        if !items.is_empty() {
            matched_groups.push((cat, items));
        }
    }

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(3.0);

    egui::ScrollArea::vertical()
        .id_salt("hardware_palette_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if matched_groups.is_empty() {
                ui.add_space(16.0);
                egui::Frame::new()
                    .fill(theme::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("No matching hardware")
                                    .size(11.5)
                                    .strong()
                                    .color(theme::TEXT_SECONDARY),
                            );
                            ui.add_space(4.0);
                            if ui.button("Reset search & filter").clicked() {
                                state.search_query.clear();
                                state.active_filter = PaletteFilter::All;
                            }
                        });
                    });
                ui.add_space(12.0);
            } else {
                for (idx, (cat, items)) in matched_groups.iter().enumerate() {
                    if idx > 0 {
                        ui.add_space(5.0);
                    }
                    let is_collapsed =
                        !is_filtering && state.collapsed_categories.contains(cat.id);
                    if render_category_header(ui, cat.heading, items.len(), is_collapsed)
                        && !is_filtering
                    {
                        if is_collapsed {
                            state.collapsed_categories.remove(cat.id);
                        } else {
                            state.collapsed_categories.insert(cat.id);
                        }
                    }

                    if !is_collapsed {
                        ui.add_space(3.0);
                        for entry in items {
                            render_hardware_card(ui, entry, &mut action);
                        }
                    }
                }
            }

            ui.add_space(10.0);
            egui::Frame::new()
                .fill(theme::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("PACKET LEGEND")
                            .size(10.0)
                            .strong()
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.add_space(4.0);
                    legend_row(ui, PacketVisualKind::IcmpRequest, LegendShape::Orb, "ICMP Request / Trace");
                    legend_row(ui, PacketVisualKind::IcmpReply, LegendShape::Orb, "ICMP Echo Reply");
                    legend_row(ui, PacketVisualKind::Arp, LegendShape::Orb, "ARP Request / Reply");
                    legend_row(ui, PacketVisualKind::Service, LegendShape::Orb, "DHCP / DNS Service");
                    legend_row(ui, PacketVisualKind::Http, LegendShape::HttpOrb, "HTTP Web");
                    legend_row(ui, PacketVisualKind::Video, LegendShape::Diamond, "Video Stream");
                    legend_row(ui, PacketVisualKind::Backup, LegendShape::Block, "Bulk Backup / AI Sync");
                    legend_row(ui, PacketVisualKind::Ddos, LegendShape::SpikyRing, "DDoS Flood");
                    legend_row(ui, PacketVisualKind::Ospf, LegendShape::PulseOrb, "OSPF Routing");
                    legend_row(ui, PacketVisualKind::Vpn, LegendShape::VpnShield, "VPN Encrypted");
                    legend_row(ui, PacketVisualKind::ErrorOrDrop, LegendShape::Orb, "Dropped / Error / TTL");
                });
        });

    action
}

fn render_palette_tab_bar(ui: &mut egui::Ui, state: &mut PaletteState, total_count: usize) {
    let frame = egui::Frame::new()
        .fill(theme::BG_INPUT)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(2));

    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let tab_w = ((ui.available_width() - 3.0) * 0.5).max(40.0);

            let tabs = [
                (
                    PaletteTab::Devices,
                    format!("Hardware ({total_count})"),
                    theme::ACCENT_CYAN,
                ),
                (PaletteTab::Templates, "Templates".into(), theme::ACCENT_VIOLET),
            ];

            for (tab, label, accent) in tabs {
                let selected = state.active_tab == tab;
                let fill = if selected {
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 48)
                } else {
                    Color32::TRANSPARENT
                };
                let stroke = if selected {
                    Stroke::new(1.0_f32, accent)
                } else {
                    Stroke::NONE
                };
                let text_col = if selected {
                    Color32::WHITE
                } else {
                    theme::TEXT_SECONDARY
                };
                let btn = egui::Button::new(
                    RichText::new(label).size(10.5).strong().color(text_col),
                )
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(4));
                if ui.add_sized([tab_w, 22.0], btn).clicked() {
                    state.active_tab = tab;
                    if tab == PaletteTab::Templates {
                        state.templates_dirty = true;
                    }
                }
            }
        });
    });
}

fn render_annotation_quick_row(ui: &mut egui::Ui, action: &mut PaletteAction) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let btn_w = ((ui.available_width() - 5.0) * 0.5).max(40.0);

        let mut zone_job = egui::text::LayoutJob::default();
        zone_job.append(
            "• ",
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(12.5),
                color: theme::ACCENT_TEAL,
                ..Default::default()
            },
        );
        zone_job.append(
            "Zone",
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(10.5),
                color: theme::TEXT_PRIMARY,
                ..Default::default()
            },
        );
        let zone_btn = egui::Button::new(zone_job)
            .fill(theme::BG_CARD)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(5));
        if ui
            .add_sized([btn_w, 22.0], zone_btn)
            .on_hover_text("Add a colored Floor Zone region to group racks & areas")
            .clicked()
        {
            *action = PaletteAction::AddFloorZone;
        }

        let mut note_job = egui::text::LayoutJob::default();
        note_job.append(
            "• ",
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(12.5),
                color: theme::ACCENT_AMBER,
                ..Default::default()
            },
        );
        note_job.append(
            "Note",
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(10.5),
                color: theme::TEXT_PRIMARY,
                ..Default::default()
            },
        );
        let note_btn = egui::Button::new(note_job)
            .fill(theme::BG_CARD)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(5));
        if ui
            .add_sized([btn_w, 22.0], note_btn)
            .on_hover_text("Add a Sticky Note annotation onto the canvas")
            .clicked()
        {
            *action = PaletteAction::AddStickyNote;
        }
    });
}

fn render_templates_tab(
    ui: &mut egui::Ui,
    state: &mut PaletteState,
    action: &mut PaletteAction,
) {
    if state.templates_dirty {
        state.custom_templates = templates::list_custom_templates();
        state.templates_dirty = false;
    }

    // Top CTA: Save Selection as Template
    let save_btn = egui::Button::new(
        RichText::new("+ Save Selection as Template")
            .size(11.0)
            .strong()
            .color(theme::ACCENT_CYAN),
    )
    .fill(Color32::from_rgba_unmultiplied(56, 189, 248, 28))
    .stroke(Stroke::new(1.1_f32, theme::ACCENT_CYAN))
    .corner_radius(CornerRadius::same(6));
    if ui
        .add_sized([ui.available_width(), 28.0], save_btn)
        .on_hover_text("Save currently selected racks, devices & cables as a reusable template")
        .clicked()
    {
        *action = PaletteAction::SaveSelectionAsTemplate;
    }

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    let builtins = templates::builtin_templates();
    let mut delete_target: Option<std::path::PathBuf> = None;

    egui::ScrollArea::vertical()
        .id_salt("templates_palette_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Section 1: Built-in Prefabs
            render_template_section_header(
                ui,
                &format!("BUILT-IN PREFABS ({})", builtins.len()),
                false,
            );
            ui.add_space(4.0);
            for entry in &builtins {
                render_template_card(ui, entry, action, &mut delete_target);
                ui.add_space(4.0);
            }

            ui.add_space(6.0);

            // Section 2: User-Saved Custom Templates
            let refresh_clicked = render_template_section_header(
                ui,
                &format!("MY TEMPLATES ({})", state.custom_templates.len()),
                true,
            );
            if refresh_clicked {
                state.templates_dirty = true;
            }
            ui.add_space(4.0);

            if state.custom_templates.is_empty() {
                egui::Frame::new()
                    .fill(theme::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("No custom templates yet")
                                .size(11.0)
                                .strong()
                                .color(theme::TEXT_SECONDARY),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(
                                "Select racks or devices on the canvas and click '+ Save Selection as Template' to save reusable prefabs.",
                            )
                            .size(9.8)
                            .color(theme::TEXT_MUTED),
                        );
                    });
            } else {
                for entry in &state.custom_templates {
                    render_template_card(ui, entry, action, &mut delete_target);
                    ui.add_space(4.0);
                }
            }
        });

    if let Some(path) = delete_target {
        if templates::delete_custom_template(&path).is_ok() {
            state.templates_dirty = true;
        }
    }
}

fn render_template_section_header(ui: &mut egui::Ui, heading: &str, show_refresh: bool) -> bool {
    let mut refresh = false;
    let desired = Vec2::new(ui.available_width(), 22.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());

    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(4),
        Color32::from_rgb(20, 29, 46),
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
        egui::StrokeKind::Middle,
    );

    let right_reserve = if show_refresh { 24.0 } else { 6.0 };
    let text_max_w = (rect.width() - right_reserve - 8.0).max(20.0);
    let galley = egui::WidgetText::from(
        RichText::new(heading)
            .size(10.0)
            .strong()
            .color(theme::TEXT_SECONDARY),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        text_max_w,
        egui::TextStyle::Body,
    );
    p.galley(
        Pos2::new(rect.left() + 7.0, rect.center().y - galley.size().y * 0.5),
        galley,
        theme::TEXT_SECONDARY,
    );

    if show_refresh {
        let btn_rect = Rect::from_min_size(
            Pos2::new(rect.right() - 21.0, rect.top() + 2.0),
            Vec2::new(18.0, 18.0),
        );
        let btn_resp = ui
            .interact(btn_rect, ui.id().with(("tpl_refresh", heading)), Sense::click())
            .on_hover_text("Rescan Templates folder");
        if btn_resp.hovered() {
            p.rect_filled(btn_rect, CornerRadius::same(3), theme::BG_CARD_HOVER);
        }
        // Painted vector refresh icon (zero tofu)
        let icon_col = if btn_resp.hovered() {
            theme::ACCENT_CYAN
        } else {
            theme::TEXT_MUTED
        };
        let c = btn_rect.center();
        let rad = 4.6_f32;
        let mut arc_pts = Vec::with_capacity(11);
        for step in 0..=10 {
            let a = -0.3_f32 + (step as f32 / 10.0) * (std::f32::consts::TAU * 0.78);
            arc_pts.push(c + Vec2::new(a.cos() * rad, a.sin() * rad));
        }
        p.add(egui::Shape::line(arc_pts, Stroke::new(1.3_f32, icon_col)));
        let tip = c + Vec2::new((-0.3_f32).cos() * rad, (-0.3_f32).sin() * rad);
        p.line_segment([tip, tip + Vec2::new(-3.2, -0.8)], Stroke::new(1.3_f32, icon_col));
        p.line_segment([tip, tip + Vec2::new(-0.4, -3.2)], Stroke::new(1.3_f32, icon_col));
        if btn_resp.clicked() {
            refresh = true;
        }
    }

    refresh
}

fn template_accent(entry: &TemplateEntry) -> Color32 {
    match &entry.id {
        TemplateRef::Builtin("core_rack") => theme::ACCENT_CYAN,
        TemplateRef::Builtin("branch_closet") => theme::ACCENT_EMERALD,
        TemplateRef::Builtin("storage_pod") => Color32::from_rgb(251, 146, 60),
        TemplateRef::Builtin("ai_gpu_pod") => Color32::from_rgb(163, 230, 53),
        TemplateRef::Builtin("redundant_power") => theme::ACCENT_POWER_LIVE,
        TemplateRef::Builtin(_) => theme::ACCENT_VIOLET,
        TemplateRef::Custom(_) => theme::ACCENT_INDIGO,
    }
}

fn render_template_card(
    ui: &mut egui::Ui,
    entry: &TemplateEntry,
    action: &mut PaletteAction,
    delete_target: &mut Option<std::path::PathBuf>,
) {
    let accent = template_accent(entry);
    let desired = Vec2::new(ui.available_width(), 48.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());

    // Split non-overlapping hit targets so clicking the subtle `×` delete button never spawns the template
    let delete_w = if entry.is_custom { 22.0 } else { 0.0 };
    let body_rect = Rect::from_min_max(
        rect.min,
        Pos2::new((rect.right() - delete_w).max(rect.left()), rect.bottom()),
    );
    let delete_rect = if entry.is_custom {
        Some(Rect::from_min_size(
            Pos2::new((rect.right() - 21.0).max(rect.left()), rect.top() + 5.0),
            Vec2::new(17.0, 17.0),
        ))
    } else {
        None
    };

    let card_id = match &entry.id {
        TemplateRef::Builtin(s) => ui.id().with(("tpl_card_b", *s)),
        TemplateRef::Custom(p) => ui.id().with(("tpl_card_c", p.as_os_str())),
    };
    let response = ui.interact(body_rect, card_id, Sense::click_and_drag());

    let delete_resp = delete_rect.map(|dr| {
        let del_id = match &entry.id {
            TemplateRef::Builtin(s) => ui.id().with(("tpl_del_b", *s)),
            TemplateRef::Custom(p) => ui.id().with(("tpl_del_c", p.as_os_str())),
        };
        ui.interact(dr, del_id, Sense::click())
            .on_hover_text("Delete custom template")
    });

    let hovered = response.hovered() || response.dragged();
    let bg = if hovered {
        theme::BG_CARD_HOVER
    } else {
        theme::BG_CARD
    };
    let border = if hovered {
        Stroke::new(1.2_f32, accent)
    } else {
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
    };

    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(7),
        bg,
        border,
        egui::StrokeKind::Middle,
    );

    // Left accent strip
    let strip = Rect::from_min_size(
        Pos2::new(rect.left() + 1.0, rect.top() + 5.0),
        Vec2::new(3.5, rect.height() - 10.0),
    );
    p.rect_filled(strip, CornerRadius::same(2), accent);

    // Mini vector prefab icon
    let icon_center = Pos2::new(rect.left() + 21.5, rect.center().y);
    draw_mini_template_icon(p, icon_center, &entry.id, accent);

    // Optional subtle `×` delete button on top-right for custom templates
    if let (Some(dr), Some(dresp)) = (delete_rect, &delete_resp) {
        if dresp.hovered() {
            p.rect_filled(
                dr,
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(239, 68, 68, 42),
            );
        }
        let x_col = if dresp.hovered() {
            theme::ACCENT_RED
        } else {
            theme::TEXT_MUTED
        };
        let x_galley = egui::WidgetText::from(RichText::new("×").size(12.5).strong().color(x_col))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Body,
            );
        p.galley(
            Pos2::new(
                dr.center().x - x_galley.size().x * 0.5,
                dr.center().y - x_galley.size().y * 0.5,
            ),
            x_galley,
            x_col,
        );
    }

    // Right-aligned badge pill
    let badge_galley = egui::WidgetText::from(
        RichText::new(&entry.badge)
            .size(8.8)
            .strong()
            .monospace()
            .color(accent),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Monospace,
    );
    let badge_w = badge_galley.size().x + 8.0;
    let badge_h = 15.0;
    let badge_right = if entry.is_custom {
        rect.right() - 24.0
    } else {
        rect.right() - 6.0
    };
    let badge_rect = Rect::from_min_size(
        Pos2::new(badge_right - badge_w, rect.top() + 6.0),
        Vec2::new(badge_w, badge_h),
    );
    p.rect(
        badge_rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 26),
        Stroke::new(
            0.9_f32,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 125),
        ),
        egui::StrokeKind::Middle,
    );
    p.galley(
        Pos2::new(
            badge_rect.center().x - badge_galley.size().x * 0.5,
            badge_rect.center().y - badge_galley.size().y * 0.5,
        ),
        badge_galley,
        accent,
    );

    // Truncated Title
    let text_left = rect.left() + 39.0;
    let title_max_w = (badge_rect.left() - text_left - 5.0).max(24.0);
    let title_galley = egui::WidgetText::from(
        RichText::new(&entry.name)
            .size(11.3)
            .strong()
            .color(theme::TEXT_PRIMARY),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        title_max_w,
        egui::TextStyle::Body,
    );
    p.galley(
        Pos2::new(text_left, rect.top() + 14.0 - title_galley.size().y * 0.5),
        title_galley,
        theme::TEXT_PRIMARY,
    );

    // Truncated Subtitle
    let sub_max_w = (rect.right() - text_left - 7.0).max(24.0);
    let sub_galley = egui::WidgetText::from(
        RichText::new(&entry.subtitle)
            .size(9.6)
            .color(theme::TEXT_MUTED),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        sub_max_w,
        egui::TextStyle::Body,
    );
    p.galley(
        Pos2::new(text_left, rect.top() + 33.0 - sub_galley.size().y * 0.5),
        sub_galley,
        theme::TEXT_MUTED,
    );

    let hover_tip = format!(
        "{}\n{}\nClick to stamp or drag onto canvas",
        entry.name, entry.subtitle
    );
    let response = response.on_hover_text(hover_tip);

    if let Some(dresp) = delete_resp {
        if dresp.clicked() {
            if let TemplateRef::Custom(path) = &entry.id {
                *delete_target = Some(path.clone());
            }
            return;
        }
    }

    if response.drag_started() {
        *action = PaletteAction::StartDragTemplate(entry.id.clone());
    } else if response.clicked() {
        *action = PaletteAction::SpawnTemplate(entry.id.clone());
    }
}

fn draw_mini_template_icon(painter: &egui::Painter, c: Pos2, id: &TemplateRef, accent: Color32) {
    let s = Stroke::new(1.4_f32, accent);
    let thin = Stroke::new(1.0_f32, accent);
    match id {
        TemplateRef::Builtin("core_rack") => {
            draw_mini_rack_icon(painter, c, accent);
            painter.circle_filled(c + Vec2::new(5.5, -7.5), 2.0, theme::ACCENT_YELLOW);
        }
        TemplateRef::Builtin("branch_closet") => {
            let rack = Rect::from_center_size(c + Vec2::new(-4.5, 0.0), Vec2::new(11.0, 20.0));
            painter.rect_stroke(rack, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-5.0, 0.0, 5.0] {
                painter.line_segment(
                    [c + Vec2::new(-7.5, dy), c + Vec2::new(-1.5, dy)],
                    thin,
                );
            }
            // Mini PoE AP + Cam dots to the right
            painter.circle_filled(c + Vec2::new(6.5, -4.5), 2.4, theme::ACCENT_CYAN);
            painter.circle_filled(c + Vec2::new(6.5, 4.5), 2.4, theme::ACCENT_ROSE);
            painter.line_segment([c + Vec2::new(1.0, -4.5), c + Vec2::new(4.2, -4.5)], thin);
            painter.line_segment([c + Vec2::new(1.0, 4.5), c + Vec2::new(4.2, 4.5)], thin);
        }
        TemplateRef::Builtin("storage_pod") => {
            let r = Rect::from_center_size(c, Vec2::new(18.0, 22.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-6.0, -1.5, 3.0, 7.5] {
                let bay = Rect::from_center_size(c + Vec2::new(0.0, dy), Vec2::new(13.0, 2.5));
                painter.rect_filled(
                    bay,
                    CornerRadius::same(1),
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 150),
                );
            }
        }
        TemplateRef::Builtin("ai_gpu_pod") => {
            let r = Rect::from_center_size(c, Vec2::new(18.0, 22.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-5.5, 0.0, 5.5] {
                for dx in [-4.5, 0.0, 4.5] {
                    painter.rect_filled(
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(2.8, 3.5)),
                        CornerRadius::same(1),
                        accent,
                    );
                }
            }
        }
        TemplateRef::Builtin("redundant_power") => {
            // Dual A/B lightning bolt feed into rack
            let bolt = Stroke::new(1.5_f32, accent);
            painter.line_segment([c + Vec2::new(1.0, -9.0), c + Vec2::new(-4.5, 0.5)], bolt);
            painter.line_segment([c + Vec2::new(-4.5, 0.5), c + Vec2::new(2.5, 0.5)], bolt);
            painter.line_segment([c + Vec2::new(2.5, 0.5), c + Vec2::new(-2.0, 9.0)], bolt);
            painter.circle_filled(c + Vec2::new(6.5, -5.0), 2.0, theme::ACCENT_GREEN);
            painter.circle_filled(c + Vec2::new(6.5, 5.0), 2.0, theme::ACCENT_AMBER);
        }
        TemplateRef::Builtin(_) | TemplateRef::Custom(_) => {
            // Layered prefab blueprint cards
            let back = Rect::from_center_size(c + Vec2::new(2.0, -2.0), Vec2::new(15.0, 15.0));
            let front = Rect::from_center_size(c + Vec2::new(-2.0, 2.0), Vec2::new(15.0, 15.0));
            painter.rect_stroke(back, CornerRadius::same(2), thin, egui::StrokeKind::Middle);
            painter.rect(
                front,
                CornerRadius::same(2),
                theme::BG_PANEL,
                s,
                egui::StrokeKind::Middle,
            );
            painter.circle_filled(front.center() + Vec2::new(-3.0, 0.0), 1.6, accent);
            painter.circle_filled(front.center() + Vec2::new(3.0, 0.0), 1.6, theme::ACCENT_CYAN);
            painter.line_segment(
                [
                    front.center() + Vec2::new(-1.2, 0.0),
                    front.center() + Vec2::new(1.2, 0.0),
                ],
                thin,
            );
        }
    }
}

fn render_category_header(
    ui: &mut egui::Ui,
    heading: &str,
    count: usize,
    is_collapsed: bool,
) -> bool {
    let desired = Vec2::new(ui.available_width(), 22.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let bg = if response.hovered() {
        Color32::from_rgb(28, 39, 60)
    } else {
        Color32::from_rgb(20, 29, 46)
    };
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(4),
        bg,
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
        egui::StrokeKind::Middle,
    );

    let fg = if response.hovered() {
        theme::TEXT_PRIMARY
    } else {
        theme::TEXT_SECONDARY
    };

    // Painted crisp vector chevron triangle (zero tofu)
    let tc = Pos2::new(rect.left() + 10.5, rect.center().y);
    let tri = if is_collapsed {
        vec![
            tc + Vec2::new(-2.2, -3.4),
            tc + Vec2::new(3.0, 0.0),
            tc + Vec2::new(-2.2, 3.4),
        ]
    } else {
        vec![
            tc + Vec2::new(-3.4, -2.0),
            tc + Vec2::new(3.4, -2.0),
            tc + Vec2::new(0.0, 3.0),
        ]
    };
    p.add(egui::Shape::convex_polygon(tri, fg, Stroke::NONE));

    let label_txt = format!("{heading} ({count})");
    let text_max_w = (rect.width() - 24.0).max(20.0);
    let galley = egui::WidgetText::from(RichText::new(label_txt).size(10.0).strong().color(fg))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            text_max_w,
            egui::TextStyle::Body,
        );
    let text_pos = Pos2::new(
        rect.left() + 19.0,
        rect.center().y - galley.size().y * 0.5,
    );
    p.galley(text_pos, galley, fg);

    response.clicked()
}

fn render_hardware_card(
    ui: &mut egui::Ui,
    entry: &PaletteEntry,
    action: &mut PaletteAction,
) {
    let accent = entry.accent;
    let desired = Vec2::new(ui.available_width(), 44.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());

    let bg = if response.hovered() || response.dragged() {
        theme::BG_CARD_HOVER
    } else {
        theme::BG_CARD
    };
    let border = if response.hovered() || response.dragged() {
        Stroke::new(1.2_f32, accent)
    } else {
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
    };

    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(7),
        bg,
        border,
        egui::StrokeKind::Middle,
    );

    // Left accent strip
    let strip = Rect::from_min_size(
        Pos2::new(rect.left() + 1.0, rect.top() + 5.0),
        Vec2::new(3.5, rect.height() - 10.0),
    );
    p.rect_filled(strip, CornerRadius::same(2), accent);

    // Mini vector device icon
    let icon_center = Pos2::new(rect.left() + 21.5, rect.center().y);
    match entry.item {
        PaletteItemKind::Rack(_) => draw_mini_rack_icon(p, icon_center, accent),
        PaletteItemKind::Server(role) => draw_mini_server_icon(p, icon_center, role, accent),
        PaletteItemKind::Device(kind) => draw_mini_device_icon(p, icon_center, kind, accent),
    }

    // Right-aligned mini form-factor pill (top-right aligned with title row)
    let pill_col = entry.pill.color();
    let pill_galley = egui::WidgetText::from(
        RichText::new(entry.pill.text())
            .size(9.0)
            .strong()
            .monospace()
            .color(pill_col),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Monospace,
    );
    let pill_w = pill_galley.size().x + 8.0;
    let pill_h = 15.0;
    let pill_rect = Rect::from_min_size(
        Pos2::new(rect.right() - pill_w - 6.0, rect.top() + 6.0),
        Vec2::new(pill_w, pill_h),
    );
    p.rect(
        pill_rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(pill_col.r(), pill_col.g(), pill_col.b(), 26),
        Stroke::new(
            0.9_f32,
            Color32::from_rgba_unmultiplied(pill_col.r(), pill_col.g(), pill_col.b(), 120),
        ),
        egui::StrokeKind::Middle,
    );
    p.galley(
        Pos2::new(
            pill_rect.center().x - pill_galley.size().x * 0.5,
            pill_rect.center().y - pill_galley.size().y * 0.5,
        ),
        pill_galley,
        pill_col,
    );

    // Truncated title (never overlaps the right-aligned form-factor pill)
    let text_left = rect.left() + 39.0;
    let title_max_w = (pill_rect.left() - text_left - 5.0).max(24.0);
    let title_galley = egui::WidgetText::from(
        RichText::new(entry.title)
            .size(11.6)
            .strong()
            .color(theme::TEXT_PRIMARY),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        title_max_w,
        egui::TextStyle::Body,
    );
    p.galley(
        Pos2::new(text_left, rect.top() + 13.5 - title_galley.size().y * 0.5),
        title_galley,
        theme::TEXT_PRIMARY,
    );

    // Truncated subtitle (uses full width to right margin)
    let sub_max_w = (rect.right() - text_left - 7.0).max(24.0);
    let sub_galley = egui::WidgetText::from(
        RichText::new(entry.subtitle)
            .size(9.8)
            .color(theme::TEXT_MUTED),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        sub_max_w,
        egui::TextStyle::Body,
    );
    p.galley(
        Pos2::new(text_left, rect.top() + 30.0 - sub_galley.size().y * 0.5),
        sub_galley,
        theme::TEXT_MUTED,
    );

    let hover_tip = format!("{}\n{}", entry.title, entry.subtitle);
    let response = response.on_hover_text(hover_tip);

    if response.drag_started() {
        *action = PaletteAction::StartDrag(entry.item);
    } else if response.clicked() {
        *action = PaletteAction::SpawnDefault(entry.item);
    }
}

#[derive(Clone, Copy)]
enum LegendShape {
    Orb,
    HttpOrb,
    Diamond,
    Block,
    SpikyRing,
    PulseOrb,
    VpnShield,
}

fn legend_row(ui: &mut egui::Ui, kind: PacketVisualKind, shape: LegendShape, label: &str) {
    let color = theme::packet_color(kind);
    let core = theme::packet_core_color(kind);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
        let c = rect.center();
        let glow = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 60);
        let painter = ui.painter();
        match shape {
            LegendShape::Orb => {
                painter.circle_filled(c, 5.0, glow);
                painter.circle_filled(c, 3.2, color);
                painter.circle_filled(c, 1.4, core);
            }
            LegendShape::HttpOrb => {
                painter.circle_filled(c, 5.2, glow);
                painter.circle_stroke(
                    c,
                    4.3,
                    Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(core.r(), core.g(), core.b(), 150)),
                );
                painter.circle_filled(c, 3.1, color);
                painter.circle_filled(c, 1.4, core);
            }
            LegendShape::Diamond => {
                let glow_pts = vec![
                    Pos2::new(c.x, c.y - 5.4),
                    Pos2::new(c.x + 5.4, c.y),
                    Pos2::new(c.x, c.y + 5.4),
                    Pos2::new(c.x - 5.4, c.y),
                ];
                painter.add(egui::Shape::convex_polygon(glow_pts, glow, Stroke::NONE));
                let pts = vec![
                    Pos2::new(c.x, c.y - 3.9),
                    Pos2::new(c.x + 3.9, c.y),
                    Pos2::new(c.x, c.y + 3.9),
                    Pos2::new(c.x - 3.9, c.y),
                ];
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    color,
                    Stroke::new(0.7_f32, core),
                ));
                let inner_pts = vec![
                    Pos2::new(c.x, c.y - 1.7),
                    Pos2::new(c.x + 1.7, c.y),
                    Pos2::new(c.x, c.y + 1.7),
                    Pos2::new(c.x - 1.7, c.y),
                ];
                painter.add(egui::Shape::convex_polygon(inner_pts, core, Stroke::NONE));
            }
            LegendShape::Block => {
                painter.rect_filled(
                    Rect::from_center_size(c, Vec2::splat(9.4)),
                    CornerRadius::same(2),
                    glow,
                );
                let body = Rect::from_center_size(c, Vec2::splat(6.4));
                painter.rect_filled(body, CornerRadius::same(1), color);
                painter.rect_stroke(
                    body,
                    CornerRadius::same(1),
                    Stroke::new(0.7_f32, core),
                    egui::StrokeKind::Middle,
                );
                painter.rect_filled(
                    Rect::from_center_size(c, Vec2::splat(2.6)),
                    CornerRadius::same(1),
                    core,
                );
            }
            LegendShape::SpikyRing => {
                painter.circle_filled(c, 5.2, glow);
                painter.circle_stroke(c, 4.9, Stroke::new(1.0_f32, color));
                let sq1 = vec![
                    Pos2::new(c.x, c.y - 3.6),
                    Pos2::new(c.x + 3.6, c.y),
                    Pos2::new(c.x, c.y + 3.6),
                    Pos2::new(c.x - 3.6, c.y),
                ];
                let d = 2.55_f32;
                let sq2 = vec![
                    Pos2::new(c.x - d, c.y - d),
                    Pos2::new(c.x + d, c.y - d),
                    Pos2::new(c.x + d, c.y + d),
                    Pos2::new(c.x - d, c.y + d),
                ];
                painter.add(egui::Shape::convex_polygon(sq1, color, Stroke::NONE));
                painter.add(egui::Shape::convex_polygon(sq2, color, Stroke::NONE));
                painter.circle_filled(c, 1.4, core);
            }
            LegendShape::PulseOrb => {
                painter.circle_filled(c, 5.2, glow);
                painter.circle_stroke(c, 4.4, Stroke::new(1.0_f32, color));
                painter.circle_filled(c, 2.7, color);
                painter.circle_filled(c, 1.2, core);
            }
            LegendShape::VpnShield => {
                painter.circle_filled(c, 5.4, glow);
                let shield_pts = vec![
                    Pos2::new(c.x, c.y - 4.4),
                    Pos2::new(c.x + 4.0, c.y - 2.3),
                    Pos2::new(c.x + 3.1, c.y + 1.9),
                    Pos2::new(c.x, c.y + 4.5),
                    Pos2::new(c.x - 3.1, c.y + 1.9),
                    Pos2::new(c.x - 4.0, c.y - 2.3),
                ];
                painter.add(egui::Shape::convex_polygon(
                    shield_pts,
                    color,
                    Stroke::new(0.8_f32, core),
                ));
                let core_pts = vec![
                    Pos2::new(c.x, c.y - 1.6),
                    Pos2::new(c.x + 1.6, c.y),
                    Pos2::new(c.x, c.y + 1.6),
                    Pos2::new(c.x - 1.6, c.y),
                ];
                painter.add(egui::Shape::convex_polygon(core_pts, core, Stroke::NONE));
            }
        }
        ui.label(RichText::new(label).size(10.5).color(theme::TEXT_SECONDARY));
    });
}

pub fn draw_mini_rack_icon(painter: &egui::Painter, c: Pos2, accent: Color32) {
    let s = Stroke::new(1.5_f32, accent);
    let r = Rect::from_center_size(c, Vec2::new(16.0, 22.0));
    painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
    for dy in [-6.0, -1.5, 3.0, 7.5] {
        painter.line_segment(
            [
                Pos2::new(r.left() + 3.0, c.y + dy),
                Pos2::new(r.right() - 3.0, c.y + dy),
            ],
            Stroke::new(1.1_f32, theme::BORDER_STRONG),
        );
    }
}

pub fn draw_mini_server_icon(
    painter: &egui::Painter,
    c: Pos2,
    role: ServerRole,
    accent: Color32,
) {
    let s = Stroke::new(1.5_f32, accent);
    match role {
        ServerRole::Web => {
            // Globe inside slim server frame
            painter.circle_stroke(c, 8.0, s);
            painter.line_segment([c + Vec2::new(-8.0, 0.0), c + Vec2::new(8.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(0.0, -8.0), c + Vec2::new(0.0, 8.0)], s);
        }
        ServerRole::Database => {
            // Stacked database cylinder / 2U platters
            for dy in [-5.5, 0.0, 5.5] {
                let r = Rect::from_center_size(c + Vec2::new(0.0, dy), Vec2::new(18.0, 4.5));
                painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            }
            painter.circle_filled(c + Vec2::new(6.0, -5.5), 1.3, theme::ACCENT_GREEN);
        }
        ServerRole::Dns => {
            // Name resolver tree / nodes
            painter.circle_stroke(c + Vec2::new(0.0, -5.5), 3.0, s);
            painter.circle_stroke(c + Vec2::new(-6.0, 5.5), 2.8, s);
            painter.circle_stroke(c + Vec2::new(6.0, 5.5), 2.8, s);
            painter.line_segment([c + Vec2::new(-1.5, -2.5), c + Vec2::new(-5.0, 3.0)], s);
            painter.line_segment([c + Vec2::new(1.5, -2.5), c + Vec2::new(5.0, 3.0)], s);
        }
        ServerRole::App => {
            // Compute blade with CPU pulse
            let r = Rect::from_center_size(c, Vec2::new(19.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-5.0, 2.0), c + Vec2::new(-2.0, -3.0)], s);
            painter.line_segment([c + Vec2::new(-2.0, -3.0), c + Vec2::new(2.0, 3.0)], s);
            painter.line_segment([c + Vec2::new(2.0, 3.0), c + Vec2::new(5.0, -1.0)], s);
        }
        ServerRole::Hypervisor | ServerRole::Generic => {
            // 2x2 VM grid inside chassis
            let r = Rect::from_center_size(c, Vec2::new(18.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-4.0, 4.0] {
                for dy in [-3.5, 3.5] {
                    let tile =
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(5.5, 4.5));
                    painter.rect_filled(
                        tile,
                        CornerRadius::same(1),
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 150),
                    );
                }
            }
        }
    }
}

pub fn draw_mini_device_icon(painter: &egui::Painter, c: Pos2, kind: NodeKind, accent: Color32) {
    let s = Stroke::new(1.5_f32, accent);
    let thin = Stroke::new(1.1_f32, accent);
    match kind {
        NodeKind::Pc => {
            let screen = Rect::from_center_size(c + Vec2::new(0.0, -2.0), Vec2::new(18.0, 13.0));
            painter.rect_stroke(screen, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(0.0, 4.5), c + Vec2::new(0.0, 8.0)], s);
            painter.line_segment([c + Vec2::new(-6.0, 8.0), c + Vec2::new(6.0, 8.0)], s);
        }
        NodeKind::Laptop => {
            let screen = Rect::from_center_size(c + Vec2::new(0.0, -2.0), Vec2::new(16.0, 11.0));
            painter.rect_stroke(screen, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment(
                [c + Vec2::new(-11.0, 6.0), c + Vec2::new(11.0, 6.0)],
                Stroke::new(2.0_f32, accent),
            );
        }
        NodeKind::Workstation => {
            // Dual-monitor + tower chassis
            let mon = Rect::from_center_size(c + Vec2::new(-3.5, -2.5), Vec2::new(13.0, 10.0));
            painter.rect_stroke(mon, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-3.5, 2.5), c + Vec2::new(-3.5, 6.5)], s);
            painter.line_segment([c + Vec2::new(-7.5, 6.5), c + Vec2::new(0.5, 6.5)], s);
            let tower = Rect::from_center_size(c + Vec2::new(7.0, 0.0), Vec2::new(6.0, 16.0));
            painter.rect_stroke(tower, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(7.0, -4.5), 1.1, theme::ACCENT_GREEN);
        }
        NodeKind::ThinClient => {
            // Ultra-compact VDI micro box + tiny display indicator
            let box_r = Rect::from_center_size(c, Vec2::new(17.0, 10.0));
            painter.rect_stroke(box_r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(-5.0, 0.0), 1.5, theme::ACCENT_GREEN);
            painter.line_segment([c + Vec2::new(-1.0, 0.0), c + Vec2::new(5.5, 0.0)], s);
        }
        NodeKind::Smartphone => {
            // Tall mobile handset
            let phone = Rect::from_center_size(c, Vec2::new(10.5, 18.0));
            painter.rect_stroke(phone, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-2.0, -6.5), c + Vec2::new(2.0, -6.5)], thin);
            painter.circle_filled(c + Vec2::new(0.0, 6.2), 1.2, accent);
        }
        NodeKind::Tablet => {
            // Landscape slate tablet
            let slate = Rect::from_center_size(c, Vec2::new(19.0, 14.0));
            painter.rect_stroke(slate, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(7.0, 0.0), 1.1, accent);
        }
        NodeKind::SingleBoardPc => {
            // PCB with CPU die + GPIO header pins
            let pcb = Rect::from_center_size(c, Vec2::new(18.0, 14.0));
            painter.rect_stroke(pcb, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            let cpu = Rect::from_center_size(c + Vec2::new(-1.5, 1.5), Vec2::new(6.0, 6.0));
            painter.rect_filled(cpu, CornerRadius::same(1), accent);
            for dx in [-6.0, -3.5, -1.0, 1.5, 4.0, 6.5] {
                painter.circle_filled(c + Vec2::new(dx, -4.2), 0.9, theme::ACCENT_POWER_LIVE);
            }
        }
        NodeKind::NetworkPrinter => {
            // Office printer body + paper tray + output sheet
            let top_sheet = Rect::from_center_size(c + Vec2::new(0.0, -6.5), Vec2::new(10.0, 4.5));
            painter.rect_stroke(top_sheet, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            let body = Rect::from_center_size(c + Vec2::new(0.0, -0.5), Vec2::new(18.0, 8.5));
            painter.rect_stroke(body, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            let out_sheet = Rect::from_center_size(c + Vec2::new(0.0, 5.5), Vec2::new(10.0, 5.0));
            painter.rect_stroke(out_sheet, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(6.0, -1.5), 1.2, theme::ACCENT_GREEN);
        }
        NodeKind::PosTerminal => {
            // Retail register screen + receipt/card base
            let scr = Rect::from_center_size(c + Vec2::new(-2.0, -3.0), Vec2::new(13.0, 9.0));
            painter.rect_stroke(scr, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            let base = Rect::from_center_size(c + Vec2::new(0.0, 5.5), Vec2::new(18.0, 5.0));
            painter.rect_stroke(base, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            let reader = Rect::from_center_size(c + Vec2::new(7.5, -1.5), Vec2::new(3.5, 7.0));
            painter.rect_filled(reader, CornerRadius::same(1), accent);
        }
        NodeKind::SmartTv => {
            // Ultra-wide screen + low stand
            let tv = Rect::from_center_size(c + Vec2::new(0.0, -2.0), Vec2::new(22.0, 12.0));
            painter.rect_stroke(tv, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-5.0, 6.5), c + Vec2::new(5.0, 6.5)], s);
            painter.line_segment([c + Vec2::new(0.0, 4.0), c + Vec2::new(0.0, 6.5)], s);
        }
        NodeKind::GameConsole => {
            // Gamepad silhouette (two grips + d-pad + buttons)
            let body = Rect::from_center_size(c, Vec2::new(20.0, 11.0));
            painter.rect_stroke(body, CornerRadius::same(5), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-6.0, 0.0), c + Vec2::new(-2.5, 0.0)], s);
            painter.line_segment([c + Vec2::new(-4.25, -1.75), c + Vec2::new(-4.25, 1.75)], s);
            painter.circle_filled(c + Vec2::new(4.2, -1.5), 1.3, accent);
            painter.circle_filled(c + Vec2::new(6.2, 1.2), 1.3, accent);
        }
        NodeKind::Kiosk => {
            // Standing touchscreen pedestal
            let top = Rect::from_center_size(c + Vec2::new(0.0, -3.0), Vec2::new(12.0, 12.0));
            painter.rect_stroke(top, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            let stand = Rect::from_center_size(c + Vec2::new(0.0, 5.5), Vec2::new(8.0, 5.0));
            painter.rect_stroke(stand, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-7.0, 8.5), c + Vec2::new(7.0, 8.5)], s);
        }
        NodeKind::IndustrialPlc => {
            // DIN-rail modular PLC + I/O status LEDs
            let chassis = Rect::from_center_size(c, Vec2::new(19.0, 15.0));
            painter.rect_stroke(chassis, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-3.0, -7.5), c + Vec2::new(-3.0, 7.5)], s);
            painter.line_segment([c + Vec2::new(3.5, -7.5), c + Vec2::new(3.5, 7.5)], s);
            for dy in [-4.0, 0.0, 4.0] {
                painter.circle_filled(c + Vec2::new(-6.2, dy), 1.1, theme::ACCENT_GREEN);
                painter.circle_filled(c + Vec2::new(0.2, dy), 1.1, accent);
            }
        }
        NodeKind::EdgeNode => {
            // Finned rugged edge AI box
            let box_r = Rect::from_center_size(c + Vec2::new(0.0, 1.5), Vec2::new(19.0, 12.0));
            painter.rect_stroke(box_r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-7.0, -3.5, 0.0, 3.5, 7.0] {
                painter.line_segment([c + Vec2::new(dx, -7.5), c + Vec2::new(dx, -4.5)], s);
            }
            painter.circle_filled(c + Vec2::new(-5.5, 1.5), 1.5, theme::ACCENT_CYAN);
            painter.line_segment([c + Vec2::new(-1.5, 1.5), c + Vec2::new(6.0, 1.5)], s);
        }
        NodeKind::Server => draw_mini_server_icon(painter, c, ServerRole::Web, accent),
        NodeKind::Nas => {
            // Vertical 4-bay NAS enclosure
            let r = Rect::from_center_size(c, Vec2::new(20.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-6.0, -2.0, 2.0, 6.0] {
                painter.line_segment(
                    [c + Vec2::new(dx, -5.5), c + Vec2::new(dx, 3.0)],
                    Stroke::new(1.6_f32, accent),
                );
                painter.circle_filled(c + Vec2::new(dx, 5.5), 1.1, theme::ACCENT_GREEN);
            }
        }
        NodeKind::San => {
            // Dual-row block storage SAN array
            let r = Rect::from_center_size(c, Vec2::new(20.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-3.5, 3.5] {
                for dx in [-5.5, 0.0, 5.5] {
                    let cell = Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(4.0, 4.0));
                    painter.rect_filled(cell, CornerRadius::same(1), accent);
                }
            }
        }
        NodeKind::ObjectStorage => {
            // Stacked S3/Ceph object cubes
            let top = Rect::from_center_size(c + Vec2::new(0.0, -4.5), Vec2::new(10.0, 6.0));
            let bl = Rect::from_center_size(c + Vec2::new(-5.5, 4.0), Vec2::new(8.0, 6.0));
            let br = Rect::from_center_size(c + Vec2::new(5.5, 4.0), Vec2::new(8.0, 6.0));
            painter.rect_stroke(top, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.rect_stroke(bl, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.rect_stroke(br, CornerRadius::same(1), s, egui::StrokeKind::Middle);
        }
        NodeKind::DiskShelf => {
            // Dense 3x4 JBOD disk shelf matrix
            let r = Rect::from_center_size(c, Vec2::new(20.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-4.5, 0.0, 4.5] {
                for dx in [-6.0, -2.0, 2.0, 6.0] {
                    painter.circle_filled(c + Vec2::new(dx, dy), 1.3, accent);
                }
            }
        }
        NodeKind::BackupAppliance => {
            // Dual LTO tape reels inside library enclosure
            let r = Rect::from_center_size(c, Vec2::new(20.0, 15.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.circle_stroke(c + Vec2::new(-4.8, 0.0), 3.6, s);
            painter.circle_stroke(c + Vec2::new(4.8, 0.0), 3.6, s);
            painter.line_segment([c + Vec2::new(-4.8, -3.6), c + Vec2::new(4.8, -3.6)], s);
        }
        NodeKind::Switch => {
            let r = Rect::from_center_size(c, Vec2::new(20.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-6.0, -2.5), c + Vec2::new(6.0, -2.5)], s);
            painter.line_segment([c + Vec2::new(-6.0, 2.5), c + Vec2::new(6.0, 2.5)], s);
        }
        NodeKind::CoreSwitch => {
            // 2U high-density 24-port switch matrix icon
            let r = Rect::from_center_size(c, Vec2::new(22.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-4.0, 0.0, 4.0] {
                for dx in [-7.0, -3.5, 0.0, 3.5, 7.0] {
                    painter.rect_filled(
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(2.0, 2.0)),
                        CornerRadius::ZERO,
                        accent,
                    );
                }
            }
        }
        NodeKind::Router => {
            painter.circle_stroke(c, 9.0, s);
            painter.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(0.0, -5.0), c + Vec2::new(0.0, 5.0)], s);
        }
        NodeKind::Firewall => {
            let r = Rect::from_center_size(c, Vec2::new(18.0, 15.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-9.0, 0.0), c + Vec2::new(9.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(0.0, -7.5), c + Vec2::new(0.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(-4.0, 0.0), c + Vec2::new(-4.0, 7.5)], s);
            painter.line_segment([c + Vec2::new(4.0, 0.0), c + Vec2::new(4.0, 7.5)], s);
        }
        NodeKind::Cloud => {
            painter.circle_stroke(c + Vec2::new(-4.0, 1.0), 5.0, s);
            painter.circle_stroke(c + Vec2::new(3.5, 1.0), 5.5, s);
            painter.circle_stroke(c + Vec2::new(0.0, -3.5), 5.0, s);
        }
        NodeKind::PowerSource => {
            // Wall receptacle + lightning bolt
            let r = Rect::from_center_size(c, Vec2::new(16.0, 18.0));
            painter.rect_stroke(r, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(1.5, -5.5), c + Vec2::new(-2.5, 0.5)], s);
            painter.line_segment([c + Vec2::new(-2.5, 0.5), c + Vec2::new(2.5, 0.5)], s);
            painter.line_segment([c + Vec2::new(2.5, 0.5), c + Vec2::new(-1.5, 5.5)], s);
        }
        NodeKind::Ups => {
            // Rack battery unit with charge bars
            let r = Rect::from_center_size(c, Vec2::new(20.0, 14.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-5.5, -1.5, 2.5] {
                let bar = Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(2.8, 7.5));
                painter.rect_filled(bar, CornerRadius::same(1), theme::ACCENT_GREEN);
            }
            painter.circle_filled(c + Vec2::new(6.8, 0.0), 1.6, accent);
        }
        NodeKind::Pdu => {
            // Slim 1U multi-outlet power strip
            let r = Rect::from_center_size(c, Vec2::new(22.0, 9.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-7.0, -2.5, 2.0, 6.5] {
                let outlet = Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(2.8, 3.8));
                painter.rect_filled(outlet, CornerRadius::ZERO, accent);
            }
        }
        NodeKind::PoeSwitch => {
            // 1U Switch chassis with golden PoE lightning indicator
            let r = Rect::from_center_size(c, Vec2::new(21.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-5.5, -1.5, 2.5] {
                painter.rect_filled(
                    Rect::from_center_size(c + Vec2::new(dx, 1.5), Vec2::new(2.6, 3.2)),
                    CornerRadius::ZERO,
                    accent,
                );
            }
            let bolt = Stroke::new(1.5_f32, theme::ACCENT_POWER_LIVE);
            painter.line_segment([c + Vec2::new(7.5, -4.0), c + Vec2::new(5.5, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(5.5, 0.2), c + Vec2::new(8.0, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(8.0, 0.2), c + Vec2::new(6.0, 4.2)], bolt);
        }
        NodeKind::PoeCoreSwitch => {
            // 2U 24-port PoE++ switch with high-density port grid + golden bolt
            let r = Rect::from_center_size(c, Vec2::new(22.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-4.0, 0.0, 4.0] {
                for dx in [-7.0, -3.5, 0.0] {
                    painter.rect_filled(
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(2.0, 2.0)),
                        CornerRadius::ZERO,
                        accent,
                    );
                }
            }
            let bolt = Stroke::new(1.5_f32, theme::ACCENT_POWER_LIVE);
            painter.line_segment([c + Vec2::new(6.5, -5.0), c + Vec2::new(4.0, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(4.0, 0.2), c + Vec2::new(7.5, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(7.5, 0.2), c + Vec2::new(5.0, 5.2)], bolt);
        }
        NodeKind::PoeInjector => {
            // Compact midspan brick with data->poe bolt
            let r = Rect::from_center_size(c, Vec2::new(18.0, 13.0));
            painter.rect_stroke(r, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            let bolt = Stroke::new(1.6_f32, theme::ACCENT_POWER_LIVE);
            painter.line_segment([c + Vec2::new(1.0, -4.5), c + Vec2::new(-2.0, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(-2.0, 0.2), c + Vec2::new(2.0, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(2.0, 0.2), c + Vec2::new(-1.0, 4.5)], bolt);
        }
        NodeKind::WifiAp => {
            // Ceiling saucer AP + radiating Wi-Fi arcs
            painter.circle_filled(c + Vec2::new(0.0, 4.5), 2.3, accent);
            for r in [5.5_f32, 9.5_f32] {
                let mut pts = Vec::new();
                for step in 0..=8 {
                    let a = -std::f32::consts::FRAC_PI_4 * 3.0
                        + (step as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                    pts.push(c + Vec2::new(a.cos() * r, 4.5 + a.sin() * r));
                }
                painter.add(egui::Shape::line(pts, s));
            }
        }
        NodeKind::WirelessBridge => {
            // Directional dish antenna + RF beam
            painter.circle_stroke(c + Vec2::new(-3.0, 0.0), 6.5, s);
            painter.line_segment([c + Vec2::new(-3.0, 0.0), c + Vec2::new(3.5, -5.0)], s);
            painter.circle_filled(c + Vec2::new(4.0, -5.5), 2.0, accent);
            painter.line_segment([c + Vec2::new(-6.0, 7.5), c + Vec2::new(0.0, 7.5)], s);
        }
        NodeKind::IpCamera => {
            // Bullet CCTV camera + lens hood
            let body = Rect::from_center_size(c + Vec2::new(-2.0, -1.0), Vec2::new(14.0, 9.0));
            painter.rect_stroke(body, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(5.0, -4.0), c + Vec2::new(9.5, -5.5)], s);
            painter.line_segment([c + Vec2::new(5.0, 2.0), c + Vec2::new(9.5, 3.5)], s);
            painter.line_segment([c + Vec2::new(9.5, -5.5), c + Vec2::new(9.5, 3.5)], s);
            painter.circle_filled(c + Vec2::new(-5.5, -1.0), 1.4, theme::ACCENT_RED);
        }
        NodeKind::PtzCamera => {
            // Dome PTZ housing + gimbal lens
            let mount = Rect::from_center_size(c + Vec2::new(0.0, -5.5), Vec2::new(18.0, 4.0));
            painter.rect_stroke(mount, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.circle_stroke(c + Vec2::new(0.0, 1.5), 7.0, s);
            painter.circle_filled(c + Vec2::new(1.5, 2.0), 2.6, accent);
        }
        NodeKind::AccessController => {
            // RFID badge reader pad + lock indicator
            let pad = Rect::from_center_size(c, Vec2::new(14.0, 19.0));
            painter.rect_stroke(pad, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(0.0, -4.5), 2.0, theme::ACCENT_GREEN);
            for dy in [1.0, 4.5] {
                for dx in [-3.2, 0.0, 3.2] {
                    painter.circle_filled(c + Vec2::new(dx, dy), 1.0, accent);
                }
            }
        }
        NodeKind::VoipPhone => {
            // Desk IP phone base + handset
            let base = Rect::from_center_size(c + Vec2::new(1.5, 1.0), Vec2::new(15.0, 13.0));
            painter.rect_stroke(base, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            let handset = Rect::from_center_size(c + Vec2::new(-6.5, 0.5), Vec2::new(4.5, 16.0));
            painter.rect_filled(handset, CornerRadius::same(2), accent);
            let screen = Rect::from_center_size(c + Vec2::new(2.5, -2.0), Vec2::new(8.0, 4.5));
            painter.rect_stroke(screen, CornerRadius::same(1), s, egui::StrokeKind::Middle);
        }
        NodeKind::IpIntercom => {
            // Wall paging speaker grille + call button
            let box_r = Rect::from_center_size(c, Vec2::new(16.0, 18.0));
            painter.rect_stroke(box_r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-5.0, -2.5, 0.0] {
                painter.line_segment(
                    [c + Vec2::new(-4.5, dy), c + Vec2::new(4.5, dy)],
                    Stroke::new(1.2_f32, accent),
                );
            }
            painter.circle_filled(c + Vec2::new(0.0, 4.8), 2.2, accent);
        }
        NodeKind::IotSensor => {
            // Compact telemetry sensor node with pulse dot
            painter.circle_stroke(c, 7.5, s);
            painter.circle_filled(c, 2.8, accent);
            for (dx, dy) in [(-10.0, 0.0), (10.0, 0.0), (0.0, -10.0), (0.0, 10.0)] {
                painter.circle_filled(c + Vec2::new(dx, dy), 1.2, accent);
            }
        }
        NodeKind::PoeLighting => {
            // Ceiling smart LED panel + light rays
            let panel = Rect::from_center_size(c + Vec2::new(0.0, -2.0), Vec2::new(18.0, 8.0));
            painter.rect_stroke(panel, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.rect_filled(
                panel.shrink(2.0),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 140),
            );
            for dx in [-5.0, 0.0, 5.0] {
                painter.line_segment([c + Vec2::new(dx, 3.5), c + Vec2::new(dx, 7.5)], s);
            }
        }
        NodeKind::DigitalSignage => {
            // Widescreen PoE++ display kiosk
            let screen = Rect::from_center_size(c + Vec2::new(0.0, -1.0), Vec2::new(20.0, 13.0));
            painter.rect_stroke(screen, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-6.0, -3.5), c + Vec2::new(6.0, -3.5)], s);
            painter.line_segment([c + Vec2::new(-6.0, 0.5), c + Vec2::new(2.0, 0.5)], s);
            painter.line_segment([c + Vec2::new(-5.0, 7.5), c + Vec2::new(5.0, 7.5)], s);
        }

        // --- 28 New Hardware Variants ---

        // Rack Passive & Management
        NodeKind::PatchPanel => {
            // 1U 12-port RJ45 patch bar
            let r = Rect::from_center_size(c, Vec2::new(22.0, 10.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-2.0, 2.0] {
                for dx in [-7.5, -4.5, -1.5, 1.5, 4.5, 7.5] {
                    painter.rect_filled(
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(1.8, 2.0)),
                        CornerRadius::ZERO,
                        accent,
                    );
                }
            }
        }
        NodeKind::BlankingPanel => {
            // 1U louvered airflow filler plate
            let r = Rect::from_center_size(c, Vec2::new(22.0, 10.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-7.0, -3.5, 0.0, 3.5, 7.0] {
                painter.line_segment([c + Vec2::new(dx, -2.5), c + Vec2::new(dx, 2.5)], thin);
            }
        }
        NodeKind::CableManager => {
            // 1U horizontal bar with 3 D-ring cable loops
            let r = Rect::from_center_size(c + Vec2::new(0.0, 1.0), Vec2::new(22.0, 8.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-6.5, 0.0, 6.5] {
                let ring = Rect::from_center_size(c + Vec2::new(dx, -1.0), Vec2::new(4.2, 6.5));
                painter.rect_stroke(ring, CornerRadius::same(2), thin, egui::StrokeKind::Middle);
            }
        }
        NodeKind::TerminalServer => {
            // 1U serial console server with `>_` prompt + TTY LEDs
            let r = Rect::from_center_size(c, Vec2::new(22.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-7.5, -2.5), c + Vec2::new(-4.5, 0.0)], s);
            painter.line_segment([c + Vec2::new(-4.5, 0.0), c + Vec2::new(-7.5, 2.5)], s);
            painter.line_segment([c + Vec2::new(-3.0, 2.5), c + Vec2::new(0.5, 2.5)], s);
            for dx in [3.5, 6.0, 8.2] {
                painter.circle_filled(c + Vec2::new(dx, 0.0), 1.1, theme::ACCENT_GREEN);
            }
        }
        NodeKind::KvmSwitch => {
            // 1U KVM switch with mini monitor icon + 4 port selector dots
            let r = Rect::from_center_size(c, Vec2::new(22.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            let mon = Rect::from_center_size(c + Vec2::new(-5.5, 0.0), Vec2::new(6.5, 5.5));
            painter.rect_stroke(mon, CornerRadius::same(1), thin, egui::StrokeKind::Middle);
            for dx in [1.0, 3.8, 6.6] {
                painter.circle_filled(c + Vec2::new(dx, -1.8), 1.0, accent);
                painter.circle_filled(c + Vec2::new(dx, 2.0), 1.0, theme::ACCENT_GREEN);
            }
        }
        NodeKind::EnvSensorBar => {
            // 1U telemetry bar with thermometer + humidity drop
            let r = Rect::from_center_size(c, Vec2::new(22.0, 10.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-6.0, -3.0), c + Vec2::new(-6.0, 1.5)], s);
            painter.circle_filled(c + Vec2::new(-6.0, 2.2), 1.8, theme::ACCENT_ROSE);
            painter.circle_stroke(c + Vec2::new(0.5, 0.5), 2.5, thin);
            painter.circle_filled(c + Vec2::new(7.0, 0.0), 1.4, theme::ACCENT_GREEN);
        }

        // Network & Fabric
        NodeKind::AggregationSwitch => {
            // 1U 12P SFP+ fiber aggregation switch
            let r = Rect::from_center_size(c, Vec2::new(22.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-2.4, 2.4] {
                for dx in [-7.0, -3.5, 0.0, 3.5] {
                    painter.rect_stroke(
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(2.6, 2.6)),
                        CornerRadius::ZERO,
                        thin,
                        egui::StrokeKind::Middle,
                    );
                }
            }
            painter.circle_filled(c + Vec2::new(7.8, 0.0), 1.6, theme::ACCENT_AMBER);
        }
        NodeKind::ModularCoreSwitch => {
            // 4U modular L3 core chassis with supervisor + 3 line cards
            let r = Rect::from_center_size(c, Vec2::new(20.0, 20.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.rect_filled(
                Rect::from_center_size(c + Vec2::new(0.0, -6.5), Vec2::new(15.0, 3.0)),
                CornerRadius::same(1),
                accent,
            );
            for dy in [-1.5, 2.5, 6.5] {
                painter.line_segment([c + Vec2::new(-8.0, dy), c + Vec2::new(8.0, dy)], thin);
                for dx in [-5.5, -2.0, 1.5, 5.0] {
                    painter.circle_filled(c + Vec2::new(dx, dy - 1.5), 0.9, accent);
                }
            }
        }
        NodeKind::SanSwitch => {
            // 1U 8P optical Fibre Channel SAN switch
            let r = Rect::from_center_size(c, Vec2::new(22.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-7.0, -2.5, 2.0, 6.5] {
                painter.circle_filled(c + Vec2::new(dx, -2.0), 1.3, accent);
                painter.circle_filled(c + Vec2::new(dx, 2.0), 1.3, accent);
            }
        }
        NodeKind::InfinibandSwitch => {
            // 1U 12P InfiniBand NDR OSFP fabric switch (dual-row cages + RDMA pulse bar)
            let r = Rect::from_center_size(c, Vec2::new(22.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-7.5, -4.5, -1.5, 1.5, 4.5, 7.5] {
                painter.rect_filled(
                    Rect::from_center_size(c + Vec2::new(dx, -2.2), Vec2::new(2.0, 2.2)),
                    CornerRadius::same(0),
                    accent,
                );
                painter.rect_filled(
                    Rect::from_center_size(c + Vec2::new(dx, 2.2), Vec2::new(2.0, 2.2)),
                    CornerRadius::same(0),
                    theme::ACCENT_CYAN,
                );
            }
        }
        NodeKind::MediaConverter => {
            // Compact Cu <-> Fiber bridge brick
            let r = Rect::from_center_size(c, Vec2::new(20.0, 13.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            let cu = Rect::from_center_size(c + Vec2::new(-5.8, 0.0), Vec2::new(4.2, 4.2));
            painter.rect_filled(cu, CornerRadius::same(1), theme::ACCENT_CYAN);
            painter.line_segment([c + Vec2::new(-2.0, 0.0), c + Vec2::new(2.0, 0.0)], s);
            painter.circle_stroke(c + Vec2::new(5.8, 0.0), 2.4, s);
        }
        NodeKind::LoadBalancer => {
            // 1U ADC with 1->2 traffic distribution fork
            let r = Rect::from_center_size(c, Vec2::new(22.0, 14.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(-6.5, 0.0), 1.9, accent);
            painter.line_segment([c + Vec2::new(-4.8, 0.0), c + Vec2::new(5.0, -3.5)], s);
            painter.line_segment([c + Vec2::new(-4.8, 0.0), c + Vec2::new(5.0, 3.5)], s);
            painter.circle_filled(c + Vec2::new(6.2, -3.5), 1.7, theme::ACCENT_GREEN);
            painter.circle_filled(c + Vec2::new(6.2, 3.5), 1.7, theme::ACCENT_GREEN);
        }
        NodeKind::WlanController => {
            // 1U WLC with wireless signal arcs
            let r = Rect::from_center_size(c + Vec2::new(0.0, 2.5), Vec2::new(22.0, 10.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-6.5, -3.0, 0.5] {
                painter.circle_filled(c + Vec2::new(dx, 2.5), 1.2, theme::ACCENT_GREEN);
            }
            for rad in [3.5_f32, 6.2_f32] {
                let mut pts = Vec::new();
                for step in 0..=6 {
                    let a = -std::f32::consts::FRAC_PI_4 * 3.0
                        + (step as f32 / 6.0) * std::f32::consts::FRAC_PI_2;
                    pts.push(c + Vec2::new(5.0 + a.cos() * rad, -2.5 + a.sin() * rad));
                }
                painter.add(egui::Shape::line(pts, thin));
            }
        }

        // Security & Timing
        NodeKind::DdosWaf => {
            // Shield crest with traffic filter bar
            let pts = vec![
                c + Vec2::new(0.0, -9.0),
                c + Vec2::new(8.0, -5.5),
                c + Vec2::new(6.8, 3.0),
                c + Vec2::new(0.0, 9.0),
                c + Vec2::new(-6.8, 3.0),
                c + Vec2::new(-8.0, -5.5),
                c + Vec2::new(0.0, -9.0),
            ];
            painter.add(egui::Shape::line(pts, s));
            painter.line_segment([c + Vec2::new(-4.5, -1.0), c + Vec2::new(4.5, -1.0)], s);
            painter.line_segment([c + Vec2::new(0.0, -5.0), c + Vec2::new(0.0, 4.5)], s);
        }
        NodeKind::Hsm => {
            // 1U cryptographic vault with key silhouette
            let r = Rect::from_center_size(c, Vec2::new(21.0, 13.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.circle_stroke(c + Vec2::new(-4.5, 0.0), 3.0, s);
            painter.line_segment([c + Vec2::new(-1.5, 0.0), c + Vec2::new(6.5, 0.0)], s);
            painter.line_segment([c + Vec2::new(3.5, 0.0), c + Vec2::new(3.5, 2.8)], s);
            painter.line_segment([c + Vec2::new(6.0, 0.0), c + Vec2::new(6.0, 2.8)], s);
        }
        NodeKind::PtpClock => {
            // Precision GNSS grandmaster clock face
            painter.circle_stroke(c, 8.2, s);
            painter.line_segment([c, c + Vec2::new(0.0, -5.2)], s);
            painter.line_segment([c, c + Vec2::new(4.2, 1.5)], s);
            painter.circle_filled(c, 1.4, accent);
            painter.circle_filled(c + Vec2::new(7.5, -7.0), 1.7, theme::ACCENT_GREEN);
        }

        // Compute & Storage
        NodeKind::AiTrainingNode => {
            // 4U 8x GPU tensor compute chassis
            let r = Rect::from_center_size(c, Vec2::new(20.0, 20.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-4.5, 4.5] {
                for dx in [-6.0, -2.0, 2.0, 6.0] {
                    painter.rect_filled(
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(2.6, 5.5)),
                        CornerRadius::same(1),
                        accent,
                    );
                }
            }
        }
        NodeKind::Nvr => {
            // 2U NVR with drive bays + camera lens & red REC LED
            let r = Rect::from_center_size(c, Vec2::new(21.0, 15.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-6.5, -3.5, -0.5] {
                painter.line_segment([c + Vec2::new(dx, -4.5), c + Vec2::new(dx, 4.5)], s);
            }
            painter.circle_stroke(c + Vec2::new(5.5, 0.0), 3.4, s);
            painter.circle_filled(c + Vec2::new(5.5, 0.0), 1.4, theme::ACCENT_RED);
        }

        // Power & Cooling
        NodeKind::CircuitBreaker => {
            // Vertical industrial breaker panel with 3 dual-pole toggles
            let r = Rect::from_center_size(c, Vec2::new(16.0, 20.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(0.0, -7.5), c + Vec2::new(0.0, 7.5)], thin);
            for dy in [-4.5, 0.0, 4.5] {
                painter.rect_filled(
                    Rect::from_center_size(c + Vec2::new(-3.8, dy), Vec2::new(4.2, 2.2)),
                    CornerRadius::ZERO,
                    accent,
                );
                painter.rect_filled(
                    Rect::from_center_size(c + Vec2::new(3.8, dy), Vec2::new(4.2, 2.2)),
                    CornerRadius::ZERO,
                    theme::ACCENT_POWER_LIVE,
                );
            }
        }
        NodeKind::Ats => {
            // 1U dual-input A/B Automatic Transfer Switch
            let r = Rect::from_center_size(c, Vec2::new(22.0, 13.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(-6.8, -3.0), 1.6, theme::ACCENT_GREEN);
            painter.circle_filled(c + Vec2::new(-6.8, 3.0), 1.6, theme::ACCENT_AMBER);
            painter.line_segment([c + Vec2::new(-5.0, -3.0), c + Vec2::new(2.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(-5.0, 3.0), c + Vec2::new(-1.0, 1.2)], thin);
            painter.line_segment([c + Vec2::new(2.0, 0.0), c + Vec2::new(7.5, 0.0)], s);
            painter.circle_filled(c + Vec2::new(7.5, 0.0), 1.6, theme::ACCENT_POWER_LIVE);
        }
        NodeKind::DieselGenerator => {
            // Standby diesel generator cabinet + exhaust stack + bolt
            let r = Rect::from_center_size(c + Vec2::new(0.0, 1.5), Vec2::new(21.0, 13.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-6.5, -5.0), c + Vec2::new(-6.5, -9.0)], s);
            painter.line_segment([c + Vec2::new(-6.5, -9.0), c + Vec2::new(-4.0, -9.0)], s);
            for dy in [-1.5, 1.5, 4.5] {
                painter.line_segment([c + Vec2::new(-7.5, dy), c + Vec2::new(-1.5, dy)], thin);
            }
            let bolt = Stroke::new(1.5_f32, theme::ACCENT_POWER_LIVE);
            painter.line_segment([c + Vec2::new(5.5, -2.5), c + Vec2::new(3.0, 1.5)], bolt);
            painter.line_segment([c + Vec2::new(3.0, 1.5), c + Vec2::new(6.2, 1.5)], bolt);
            painter.line_segment([c + Vec2::new(6.2, 1.5), c + Vec2::new(3.8, 5.5)], bolt);
        }
        NodeKind::CoolingUnit => {
            // Tall In-Row CRAC with dual cooling turbine fans
            let r = Rect::from_center_size(c, Vec2::new(15.0, 21.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-4.5, 4.5] {
                painter.circle_stroke(c + Vec2::new(0.0, dy), 3.6, thin);
                painter.line_segment(
                    [c + Vec2::new(-2.8, dy), c + Vec2::new(2.8, dy)],
                    thin,
                );
                painter.line_segment(
                    [c + Vec2::new(0.0, dy - 2.8), c + Vec2::new(0.0, dy + 2.8)],
                    thin,
                );
            }
        }

        // Telecom, WAN & RF
        NodeKind::CableModem => {
            // Vertical DOCSIS cable modem + stacked status LEDs
            let r = Rect::from_center_size(c, Vec2::new(12.0, 18.0));
            painter.rect_stroke(r, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            for dy in [-5.0, -1.8, 1.4, 4.6] {
                painter.circle_filled(
                    c + Vec2::new(0.0, dy),
                    1.2,
                    if dy < 0.0 { theme::ACCENT_GREEN } else { accent },
                );
            }
        }
        NodeKind::CmtsDslam => {
            // 2U ISP headend chassis with subscriber line-cards
            let r = Rect::from_center_size(c, Vec2::new(22.0, 15.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(-7.0, 0.0), 1.8, theme::ACCENT_CYAN);
            for dx in [-3.0, 0.0, 3.0, 6.0, 8.2] {
                painter.line_segment([c + Vec2::new(dx, -5.0), c + Vec2::new(dx, 5.0)], thin);
            }
        }
        NodeKind::CellularModem => {
            // Dual-antenna 5G/LTE failover modem
            let r = Rect::from_center_size(c + Vec2::new(0.0, 3.5), Vec2::new(18.0, 10.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-5.5, -1.5), c + Vec2::new(-8.0, -8.5)], s);
            painter.line_segment([c + Vec2::new(5.5, -1.5), c + Vec2::new(8.0, -8.5)], s);
            for (idx, h) in [2.5_f32, 4.2_f32, 5.8_f32].iter().enumerate() {
                let x = -3.0 + (idx as f32) * 3.0;
                painter.line_segment(
                    [c + Vec2::new(x, 6.5), c + Vec2::new(x, 6.5 - *h)],
                    Stroke::new(1.6_f32, accent),
                );
            }
        }
        NodeKind::SatelliteTerminal => {
            // LEO phased-array dish + feed arm + stand
            let mut pts = Vec::new();
            for step in 0..=8 {
                let a = std::f32::consts::FRAC_PI_4 + (step as f32 / 8.0) * std::f32::consts::PI * 0.85;
                pts.push(c + Vec2::new(-1.0 + a.cos() * 8.0, -1.0 + a.sin() * 8.0));
            }
            painter.add(egui::Shape::line(pts, s));
            painter.line_segment([c + Vec2::new(-3.0, 1.0), c + Vec2::new(5.5, -5.5)], s);
            painter.circle_filled(c + Vec2::new(6.2, -6.2), 1.8, theme::ACCENT_CYAN);
            painter.line_segment([c + Vec2::new(-2.0, 5.5), c + Vec2::new(-2.0, 9.0)], s);
            painter.line_segment([c + Vec2::new(-6.5, 9.0), c + Vec2::new(2.5, 9.0)], s);
        }
        NodeKind::VoipPbx => {
            // 1U IP-PBX with mini handset + trunk LEDs
            let r = Rect::from_center_size(c, Vec2::new(22.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-7.5, -2.5), c + Vec2::new(-3.5, 2.5)], s);
            painter.circle_filled(c + Vec2::new(-7.5, -2.5), 1.5, accent);
            painter.circle_filled(c + Vec2::new(-3.5, 2.5), 1.5, accent);
            for dx in [1.5, 4.8, 8.0] {
                painter.circle_filled(c + Vec2::new(dx, 0.0), 1.2, theme::ACCENT_GREEN);
            }
        }
        NodeKind::ConferencePhone => {
            // 3-leg spider conference phone
            painter.circle_stroke(c, 3.6, s);
            for angle_deg in [-90.0_f32, 30.0_f32, 150.0_f32] {
                let rad = angle_deg.to_radians();
                let p1 = c + Vec2::new(rad.cos() * 3.6, rad.sin() * 3.6);
                let p2 = c + Vec2::new(rad.cos() * 9.0, rad.sin() * 9.0);
                painter.line_segment([p1, p2], Stroke::new(2.0_f32, accent));
            }
            painter.circle_filled(c, 1.4, theme::ACCENT_GREEN);
        }
        NodeKind::LoraGateway => {
            // PoE LoRaWAN RF gateway with mast + symmetric RF waves
            let r = Rect::from_center_size(c + Vec2::new(0.0, 4.5), Vec2::new(14.0, 9.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(0.0, 0.0), c + Vec2::new(0.0, -8.5)], s);
            painter.circle_filled(c + Vec2::new(0.0, -8.5), 1.6, accent);
            for sign in [-1.0_f32, 1.0_f32] {
                painter.line_segment(
                    [c + Vec2::new(sign * 4.5, -7.5), c + Vec2::new(sign * 4.5, -3.5)],
                    thin,
                );
                painter.line_segment(
                    [c + Vec2::new(sign * 7.8, -9.0), c + Vec2::new(sign * 7.8, -2.0)],
                    thin,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_has_74_unique_entries_in_17_categories() {
        assert_eq!(CATEGORIES.len(), 17, "expected exactly 17 palette categories");

        let mut seen_ids = HashSet::new();
        let mut seen_items: Vec<PaletteItemKind> = Vec::new();
        let mut total = 0usize;

        for cat in CATEGORIES {
            assert!(
                seen_ids.insert(cat.id),
                "duplicate category id: {}",
                cat.id
            );
            assert!(
                !cat.entries.is_empty(),
                "category {} must not be empty",
                cat.heading
            );
            for entry in cat.entries {
                assert!(
                    !seen_items.contains(&entry.item),
                    "duplicate PaletteItemKind {:?} in category {}",
                    entry.item,
                    cat.heading
                );
                seen_items.push(entry.item);
                total += 1;
            }
        }

        assert_eq!(total, 75, "expected exactly 75 palette entries");
    }

    #[test]
    fn palette_filter_tags_cover_expected_devices() {
        let all_entries: Vec<&PaletteEntry> =
            CATEGORIES.iter().flat_map(|c| c.entries.iter()).collect();

        let poe_items: Vec<PaletteItemKind> = all_entries
            .iter()
            .filter(|e| e.matches_filter(PaletteFilter::Poe))
            .map(|e| e.item)
            .collect();
        assert_eq!(poe_items.len(), 15, "expected 15 PoE items (3 PSE + 12 PD)");
        for expected in [
            NodeKind::PoeSwitch,
            NodeKind::PoeCoreSwitch,
            NodeKind::PoeInjector,
            NodeKind::WifiAp,
            NodeKind::WirelessBridge,
            NodeKind::LoraGateway,
            NodeKind::IpCamera,
            NodeKind::PtzCamera,
            NodeKind::AccessController,
            NodeKind::VoipPhone,
            NodeKind::ConferencePhone,
            NodeKind::IpIntercom,
            NodeKind::IotSensor,
            NodeKind::PoeLighting,
            NodeKind::DigitalSignage,
        ] {
            assert!(
                poe_items.contains(&PaletteItemKind::Device(expected)),
                "missing TAG_POE on {expected:?}"
            );
        }

        let security_items: Vec<PaletteItemKind> = all_entries
            .iter()
            .filter(|e| e.matches_filter(PaletteFilter::Security))
            .map(|e| e.item)
            .collect();
        assert_eq!(security_items.len(), 8);
        for expected in [
            NodeKind::Firewall,
            NodeKind::DdosWaf,
            NodeKind::Hsm,
            NodeKind::Nvr,
            NodeKind::IpCamera,
            NodeKind::PtzCamera,
            NodeKind::AccessController,
            NodeKind::IpIntercom,
        ] {
            assert!(
                security_items.contains(&PaletteItemKind::Device(expected)),
                "missing TAG_SECURITY on {expected:?}"
            );
        }

        let power_items: Vec<PaletteItemKind> = all_entries
            .iter()
            .filter(|e| e.matches_filter(PaletteFilter::Power))
            .map(|e| e.item)
            .collect();
        assert_eq!(power_items.len(), 11);
        for expected in [
            NodeKind::PowerSource,
            NodeKind::CircuitBreaker,
            NodeKind::DieselGenerator,
            NodeKind::Ats,
            NodeKind::Ups,
            NodeKind::Pdu,
            NodeKind::CoolingUnit,
            NodeKind::EnvSensorBar,
            NodeKind::PoeSwitch,
            NodeKind::PoeCoreSwitch,
            NodeKind::PoeInjector,
        ] {
            assert!(
                power_items.contains(&PaletteItemKind::Device(expected)),
                "missing TAG_POWER on {expected:?}"
            );
        }

        let wan_rf_items: Vec<PaletteItemKind> = all_entries
            .iter()
            .filter(|e| e.matches_filter(PaletteFilter::WanRf))
            .map(|e| e.item)
            .collect();
        for expected in [
            NodeKind::Cloud,
            NodeKind::CableModem,
            NodeKind::CmtsDslam,
            NodeKind::CellularModem,
            NodeKind::SatelliteTerminal,
            NodeKind::WlanController,
            NodeKind::WifiAp,
            NodeKind::WirelessBridge,
            NodeKind::LoraGateway,
            NodeKind::Router,
            NodeKind::VoipPbx,
            NodeKind::ConferencePhone,
            NodeKind::VoipPhone,
            NodeKind::PtpClock,
        ] {
            assert!(
                wan_rf_items.contains(&PaletteItemKind::Device(expected)),
                "missing TAG_WAN_RF on {expected:?}"
            );
        }
    }

    #[test]
    fn palette_state_defaults_to_devices_tab_and_dirty_templates() {
        let state = PaletteState::default();
        assert_eq!(state.active_tab, PaletteTab::Devices);
        assert!(state.templates_dirty);
        assert!(state.custom_templates.is_empty());
        assert_eq!(state.active_filter, PaletteFilter::All);
    }

    #[test]
    fn palette_entries_match_sim_core_form_factors_and_render_all_states_cleanly() {
        for cat in CATEGORIES {
            for entry in cat.entries {
                assert!(
                    !entry
                        .subtitle
                        .chars()
                        .any(|c| matches!(c as u32, 0x2194 | 0x26A0 | 0x26A1)),
                    "palette subtitle for {} must not use unsupported tofu glyphs",
                    entry.title
                );
                assert_eq!(
                    entry.keywords,
                    entry.keywords.to_ascii_lowercase(),
                    "keywords for {} must stay lowercase for case-insensitive search",
                    entry.title
                );
                match entry.item {
                    PaletteItemKind::Rack(_) => {
                        assert!(matches!(entry.pill, PillKind::RackCabinet));
                    }
                    PaletteItemKind::Server(role) => {
                        let expected_u = role.rack_units();
                        match expected_u {
                            1 => assert!(matches!(entry.pill, PillKind::U1)),
                            2 => assert!(matches!(entry.pill, PillKind::U2)),
                            4 => assert!(matches!(entry.pill, PillKind::U4)),
                            other => panic!("unexpected server rack_units {other}"),
                        }
                    }
                    PaletteItemKind::Device(kind) => {
                        if kind.is_passive() {
                            assert!(matches!(entry.pill, PillKind::Passive0W));
                        } else if kind.is_poe_pd() {
                            assert!(matches!(entry.pill, PillKind::Poe));
                        } else if kind.is_rack_mountable() {
                            match kind.rack_units() {
                                Some(1) => assert!(matches!(entry.pill, PillKind::U1)),
                                Some(2) => assert!(matches!(entry.pill, PillKind::U2)),
                                Some(4) => assert!(matches!(entry.pill, PillKind::U4)),
                                other => panic!("unexpected rack_units {other:?} for {kind:?}"),
                            }
                        } else {
                            assert!(matches!(entry.pill, PillKind::Floor));
                        }
                    }
                }
            }
        }

        // Headless egui render across all filters, search queries, collapse/expand, and Templates tab
        // including two custom templates with identical display names (unique ID regression)
        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(230.0, 760.0)));
        let mut state = PaletteState::default();
        state.templates_dirty = false;
        state.custom_templates = vec![
            TemplateEntry {
                id: TemplateRef::Custom(std::path::PathBuf::from("/tmp/dup_a.json")),
                name: "Duplicate Pod".into(),
                subtitle: "1 rack • 4 devices".into(),
                badge: "8U".into(),
                is_custom: true,
            },
            TemplateEntry {
                id: TemplateRef::Custom(std::path::PathBuf::from("/tmp/dup_b.json")),
                name: "Duplicate Pod".into(),
                subtitle: "1 rack • 6 devices".into(),
                badge: "8U".into(),
                is_custom: true,
            },
        ];

        for filter in PaletteFilter::ALL {
            state.active_filter = filter;
            state.active_tab = PaletteTab::Devices;
            let out = ctx.run(raw.clone(), |ctx| {
                egui::SidePanel::left("pal_test")
                    .exact_width(215.0)
                    .show(ctx, |ui| {
                        let _ = show_palette(ui, &mut state);
                    });
            });
            assert!(!out.shapes.is_empty());
        }

        // Search filter (matching & non-matching) + collapsed categories
        for query in ["media converter", "24p", "nonexistent_hardware_xyz"] {
            state.active_filter = PaletteFilter::All;
            state.search_query = query.into();
            let out = ctx.run(raw.clone(), |ctx| {
                egui::SidePanel::left("pal_test")
                    .exact_width(215.0)
                    .show(ctx, |ui| {
                        let _ = show_palette(ui, &mut state);
                    });
            });
            assert!(!out.shapes.is_empty());
        }

        state.search_query.clear();
        for cat in CATEGORIES {
            state.collapsed_categories.insert(cat.id);
        }
        let out_col = ctx.run(raw.clone(), |ctx| {
            egui::SidePanel::left("pal_test")
                .exact_width(215.0)
                .show(ctx, |ui| {
                    let _ = show_palette(ui, &mut state);
                });
        });
        assert!(!out_col.shapes.is_empty());

        // Templates tab with duplicate custom template names
        state.active_tab = PaletteTab::Templates;
        let out_tpl = ctx.run(raw, |ctx| {
            egui::SidePanel::left("pal_test")
                .exact_width(215.0)
                .show(ctx, |ui| {
                    let _ = show_palette(ui, &mut state);
                });
        });
        assert!(!out_tpl.shapes.is_empty());
    }
}
