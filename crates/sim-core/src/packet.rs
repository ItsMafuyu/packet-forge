use crate::types::{FlowId, Ipv4Addr, MacAddr, NodeId, PacketId, PortId};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Color/category hint for the renderer & event log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PacketVisualKind {
    /// Blue: ICMP Echo Request (or traceroute probe)
    IcmpRequest,
    /// Green: ICMP Echo Reply
    IcmpReply,
    /// Yellow: ARP Request or Reply
    Arp,
    /// Red: ICMP error (Time Exceeded / Dest Unreachable) or dropped frame
    ErrorOrDrop,
    /// Teal: Network services (DHCP & DNS)
    Service,
    /// Cyan: HTTP/Web application traffic
    Http,
    /// Teal: Video stream traffic
    Video,
    /// Violet: Bulk backup / AI cluster sync traffic
    Backup,
    /// Crimson: DDoS flood attack traffic
    Ddos,
    /// Emerald: OSPF dynamic routing protocol (Hello / convergence)
    Ospf,
    /// Violet: Encrypted Site-to-Site VPN tunnel traffic
    Vpn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EtherType {
    Ipv4,
    Arp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EthernetFrame {
    pub id: PacketId,
    pub src_mac: MacAddr,
    pub dst_mac: MacAddr,
    #[serde(default)]
    pub vlan_tag: Option<u16>,
    #[serde(default)]
    pub encrypted: bool,
    pub ethertype: EtherType,
    pub payload: L2Payload,
}

impl EthernetFrame {
    pub fn protocol_label(&self) -> &'static str {
        if self.encrypted {
            return "VPN-ENC";
        }
        match &self.payload {
            L2Payload::Arp(arp) => match arp.op {
                ArpOp::Request => "ARP-REQ",
                ArpOp::Reply => "ARP-REP",
            },
            L2Payload::Ipv4(ip) => ip.protocol_label(),
        }
    }

    pub fn visual_kind(&self) -> PacketVisualKind {
        if self.encrypted {
            return PacketVisualKind::Vpn;
        }
        match &self.payload {
            L2Payload::Arp(_) => PacketVisualKind::Arp,
            L2Payload::Ipv4(ip) => ip.visual_kind(),
        }
    }

    pub fn src_dst_ip_labels(&self) -> (String, String) {
        match &self.payload {
            L2Payload::Arp(arp) => (arp.sender_ip.to_string(), arp.target_ip.to_string()),
            L2Payload::Ipv4(ip) => (ip.src_ip.to_string(), ip.dst_ip.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum L2Payload {
    Arp(ArpPacket),
    Ipv4(Ipv4Packet),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArpOp {
    Request,
    Reply,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArpPacket {
    pub op: ArpOp,
    pub sender_mac: MacAddr,
    pub sender_ip: Ipv4Addr,
    pub target_mac: MacAddr,
    pub target_ip: Ipv4Addr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IpProtocol {
    Icmp,
    Udp,
    Tcp,
    Ospf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ipv4Packet {
    pub src_ip: Ipv4Addr,
    pub dst_ip: Ipv4Addr,
    pub ttl: u8,
    pub protocol: IpProtocol,
    pub payload: L3Payload,
}

impl Ipv4Packet {
    pub fn protocol_label(&self) -> &'static str {
        match &self.payload {
            L3Payload::Icmp(icmp) => match icmp.kind {
                IcmpKind::EchoRequest => {
                    if icmp.is_traceroute {
                        "TRACEROUTE"
                    } else {
                        "ICMP-REQ"
                    }
                }
                IcmpKind::EchoReply => "ICMP-REP",
                IcmpKind::TimeExceeded => "ICMP-TTL",
                IcmpKind::DestinationUnreachable { .. } => "ICMP-UNR",
            },
            L3Payload::Dhcp(dhcp) => match dhcp.op {
                DhcpOp::Discover => "DHCP-DISC",
                DhcpOp::Offer => "DHCP-OFFR",
                DhcpOp::Request => "DHCP-REQ",
                DhcpOp::Ack => "DHCP-ACK",
            },
            L3Payload::Dns(dns) => match dns.kind {
                DnsKind::Query { .. } => "DNS-QRY",
                DnsKind::Response { .. } => "DNS-RES",
            },
            L3Payload::Traffic(traffic) => match traffic.kind {
                TrafficKind::HttpWeb => {
                    if traffic.is_reply {
                        "HTTP-REP"
                    } else {
                        "HTTP"
                    }
                }
                TrafficKind::VideoStream => "VIDEO",
                TrafficKind::BulkBackup => "BACKUP",
                TrafficKind::AiClusterSync => "AI-SYNC",
                TrafficKind::DdosFlood => "DDOS",
            },
            L3Payload::Ospf(_) => "OSPF-HELLO",
        }
    }

    pub fn visual_kind(&self) -> PacketVisualKind {
        match &self.payload {
            L3Payload::Icmp(icmp) => match icmp.kind {
                IcmpKind::EchoRequest => PacketVisualKind::IcmpRequest,
                IcmpKind::EchoReply => PacketVisualKind::IcmpReply,
                IcmpKind::TimeExceeded | IcmpKind::DestinationUnreachable { .. } => {
                    PacketVisualKind::ErrorOrDrop
                }
            },
            L3Payload::Dhcp(_) | L3Payload::Dns(_) => PacketVisualKind::Service,
            L3Payload::Traffic(traffic) => match traffic.kind {
                TrafficKind::HttpWeb => PacketVisualKind::Http,
                TrafficKind::VideoStream => PacketVisualKind::Video,
                TrafficKind::BulkBackup | TrafficKind::AiClusterSync => PacketVisualKind::Backup,
                TrafficKind::DdosFlood => PacketVisualKind::Ddos,
            },
            L3Payload::Ospf(_) => PacketVisualKind::Ospf,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DhcpOp {
    Discover,
    Offer,
    Request,
    Ack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DhcpPacket {
    pub op: DhcpOp,
    pub client_mac: MacAddr,
    pub client_node: NodeId,
    pub client_port: PortId,
    pub offered_ip: Option<Ipv4Addr>,
    pub subnet_mask: Option<Ipv4Addr>,
    pub gateway: Option<Ipv4Addr>,
    pub dns_server: Option<Ipv4Addr>,
    pub server_ip: Option<Ipv4Addr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DnsKind {
    Query { name: String },
    Response { name: String, ip: Option<Ipv4Addr> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsPacket {
    pub id: u16,
    pub kind: DnsKind,
    pub origin_node: NodeId,
    #[serde(default)]
    pub is_nslookup: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TrafficKind {
    HttpWeb,
    VideoStream,
    BulkBackup,
    AiClusterSync,
    DdosFlood,
}

impl TrafficKind {
    pub const ALL: [TrafficKind; 5] = [
        TrafficKind::HttpWeb,
        TrafficKind::VideoStream,
        TrafficKind::BulkBackup,
        TrafficKind::AiClusterSync,
        TrafficKind::DdosFlood,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TrafficKind::HttpWeb => "HTTP Web",
            TrafficKind::VideoStream => "Video Stream",
            TrafficKind::BulkBackup => "Bulk Backup",
            TrafficKind::AiClusterSync => "AI Cluster Sync",
            TrafficKind::DdosFlood => "DDoS Flood",
        }
    }

    pub fn short_tag(self) -> &'static str {
        match self {
            TrafficKind::HttpWeb => "HTTP",
            TrafficKind::VideoStream => "VID",
            TrafficKind::BulkBackup => "BKP",
            TrafficKind::AiClusterSync => "AI",
            TrafficKind::DdosFlood => "DDOS",
        }
    }

    pub fn default_rate_mbps(self) -> f32 {
        match self {
            TrafficKind::HttpWeb => 25.0,
            TrafficKind::VideoStream => 40.0,
            TrafficKind::BulkBackup => 150.0,
            TrafficKind::AiClusterSync => 2500.0,
            TrafficKind::DdosFlood => 500.0,
        }
    }

    pub fn default_interval_ticks(self) -> u64 {
        match self {
            TrafficKind::HttpWeb => 24,
            TrafficKind::VideoStream => 16,
            TrafficKind::BulkBackup => 14,
            TrafficKind::AiClusterSync => 12,
            TrafficKind::DdosFlood => 8,
        }
    }

    pub fn default_dst_port(self) -> u16 {
        match self {
            TrafficKind::HttpWeb => 80,
            TrafficKind::VideoStream => 554,
            TrafficKind::BulkBackup => 445,
            TrafficKind::AiClusterSync => 9000,
            TrafficKind::DdosFlood => 80,
        }
    }

    pub fn default_protocol(self) -> IpProtocol {
        match self {
            TrafficKind::HttpWeb | TrafficKind::BulkBackup | TrafficKind::AiClusterSync => {
                IpProtocol::Tcp
            }
            TrafficKind::VideoStream | TrafficKind::DdosFlood => IpProtocol::Udp,
        }
    }
}

impl fmt::Display for TrafficKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficPacket {
    pub flow_id: Option<FlowId>,
    pub kind: TrafficKind,
    pub is_reply: bool,
    pub src_port: u16,
    pub dst_port: u16,
    pub mbps_weight: u32,
    pub origin_node: NodeId,
    pub sequence: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OspfPacket {
    pub area: u32,
    pub router_id: Ipv4Addr,
    pub origin_node: NodeId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum L3Payload {
    Icmp(IcmpPacket),
    Dhcp(DhcpPacket),
    Dns(DnsPacket),
    Traffic(TrafficPacket),
    Ospf(OspfPacket),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IcmpKind {
    EchoRequest,
    EchoReply,
    TimeExceeded,
    DestinationUnreachable { reason: String },
}

impl fmt::Display for IcmpKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IcmpKind::EchoRequest => write!(f, "Echo Request"),
            IcmpKind::EchoReply => write!(f, "Echo Reply"),
            IcmpKind::TimeExceeded => write!(f, "Time Exceeded"),
            IcmpKind::DestinationUnreachable { reason } => {
                write!(f, "Dest Unreachable ({reason})")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IcmpPacket {
    pub kind: IcmpKind,
    pub identifier: u16,
    pub sequence: u16,
    /// Original sender node ID (for matching traceroute / ping CLI feedback).
    pub origin_node: NodeId,
    /// True when generated by `traceroute` so replies trigger the next TTL hop.
    pub is_traceroute: bool,
    /// Original target IP for traceroute follow-up probes.
    pub traceroute_target: Option<Ipv4Addr>,
    /// Initial TTL sent on the request (for RTT / hop reporting).
    pub sent_ttl: u8,
    /// Tick when the request was originally dispatched.
    pub sent_tick: u64,
}
