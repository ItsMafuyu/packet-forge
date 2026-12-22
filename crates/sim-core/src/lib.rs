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

pub use device::{Device, NasConfig, NodeKind, Port, PowerState, RackMount, ServerRole};
pub use engine::{InFlightFrame, Simulation};
pub use events::{SimAction, SimEvent, VisualDrop, VisualRipple};
pub use packet::{
    ArpOp, ArpPacket, EtherType, EthernetFrame, IcmpKind, IcmpPacket, IpProtocol, Ipv4Packet,
    L2Payload, L3Payload, PacketVisualKind,
};
pub use tables::{
    ArpCache, ArpEntry, FirewallAction, FirewallConfig, FirewallProtocol, FirewallRule, MacEntry,
    MacTable, RouteEntry, RoutingTable,
};
pub use topology::{
    CableColor, CableSpec, ClipboardData, Link, LinkHealth, PasteResult, PowerLink, Rack,
    TopologyFile, TopologySnapshot,
};
pub use types::{Ipv4Addr, LinkId, MacAddr, NodeId, PacketId, PortId, PowerLinkId, RackId, Vec2};
