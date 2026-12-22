use crate::packet::PacketVisualKind;
use crate::types::NodeId;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SimAction {
    Generated,
    Forwarded,
    Flooded,
    Learned,
    ArpResolved,
    Delivered,
    Dropped,
    Blocked,
    TimedOut,
}

impl fmt::Display for SimAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SimAction::Generated => write!(f, "Generated"),
            SimAction::Forwarded => write!(f, "Forwarded"),
            SimAction::Flooded => write!(f, "Flooded"),
            SimAction::Learned => write!(f, "Learned"),
            SimAction::ArpResolved => write!(f, "ARP Resolved"),
            SimAction::Delivered => write!(f, "Delivered"),
            SimAction::Dropped => write!(f, "Dropped"),
            SimAction::Blocked => write!(f, "Blocked"),
            SimAction::TimedOut => write!(f, "Timed Out"),
        }
    }
}

/// Structured hop-by-hop OSI event emitted by `sim-core` for the Live Packet Inspector.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimEvent {
    pub id: u64,
    pub tick: u64,
    pub src_ip: String,
    pub dst_ip: String,
    pub protocol: String,
    pub node_id: NodeId,
    pub node_name: String,
    pub port_name: String,
    pub action: SimAction,
    pub reason: String,
    pub visual: PacketVisualKind,
}

/// Short-lived visual indicator on a node when a packet is dropped or blocked.
#[derive(Debug, Clone)]
pub struct VisualDrop {
    pub id: u64,
    pub tick: u64,
    pub node_id: NodeId,
    pub reason: String,
}

/// Short-lived visual pulse ring on a node when a ping is delivered or ARP resolves.
#[derive(Debug, Clone)]
pub struct VisualRipple {
    pub id: u64,
    pub tick: u64,
    pub node_id: NodeId,
    pub visual: PacketVisualKind,
}
