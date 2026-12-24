//! `sim-core`: Pure, deterministic, in-memory discrete-event network simulation engine.
//!
//! Zero UI dependencies and zero OS networking (no sockets, TUN/TAP, or network namespaces).

pub mod cli;
pub mod device;
pub mod engine;
pub mod events;
pub mod packet;
pub mod tables;
pub mod topology;
pub mod types;

#[cfg(test)]
mod tests;

pub use device::{
    BreakerCircuit, Device, DhcpServerConfig, DnsRecord, DnsServerConfig, LoadBalancerAlgorithm,
    LoadBalancerConfig, NasConfig, NodeKind, PendingDnsPing, Port, PortStpRole, PortVlanMode,
    PowerState, RackMount, ServerRole, VlanSubInterface,
};
pub use engine::{InFlightFrame, PlaybookKind, Simulation};
pub use events::{
    LinkUtilizationSummary, NocSummary, SimAction, SimEvent, SyslogEntry, SyslogSeverity,
    SyslogTarget, VisualDrop, VisualRipple,
};
pub use packet::{
    ArpOp, ArpPacket, DhcpOp, DhcpPacket, DnsKind, DnsPacket, EtherType, EthernetFrame, IcmpKind,
    IcmpPacket, IpProtocol, Ipv4Packet, L2Payload, L3Payload, OspfPacket, PacketVisualKind,
    TrafficKind, TrafficPacket,
};
pub use tables::{
    ArpCache, ArpEntry, FirewallAction, FirewallConfig, FirewallProtocol, FirewallRule, MacEntry,
    MacTable, OspfConfig, PortForwardRule, RouteEntry, RouteOrigin, RoutingTable, WanActivePath,
    WanFailoverConfig,
};
pub use topology::{
    AutomationRule, CableColor, CableSpec, ClipboardData, FaultTarget, FloorZone, Link, LinkHealth,
    PasteResult, PowerLink, QuickFix, Rack, RuleAction, RuleTrigger, SimFault, StickyNote,
    StormLoopInfo, SubnetCidr, TopologyFile, TopologySnapshot, TrafficFlow, VpnTunnel, ZoneColor,
};
pub use types::{
    FlowId, Ipv4Addr, LinkId, MacAddr, NodeId, NoteId, PacketId, PortId, PowerLinkId, RackId,
    RuleId, Vec2, VpnTunnelId, ZoneId,
};
