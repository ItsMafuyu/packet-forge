use crate::packet::PacketVisualKind;
pub use crate::topology::QuickFix;
use crate::types::{LinkId, NodeId};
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
    #[serde(default)]
    pub quick_fix: Option<QuickFix>,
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

/// Severity classification for structured NOC syslog stream entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyslogSeverity {
    Info,
    Warn,
    Critical,
}

impl SyslogSeverity {
    pub fn label(self) -> &'static str {
        match self {
            SyslogSeverity::Info => "INFO",
            SyslogSeverity::Warn => "WARN",
            SyslogSeverity::Critical => "CRIT",
        }
    }
}

impl fmt::Display for SyslogSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// Jumpable entity reference attached to a syslog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyslogTarget {
    Node(NodeId),
    Link(LinkId),
}

/// Structured runtime operational syslog entry for the NOC dashboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyslogEntry {
    pub id: u64,
    pub tick: u64,
    pub severity: SyslogSeverity,
    pub category: String,
    pub source_name: String,
    pub message: String,
    pub target: Option<SyslogTarget>,
}

/// Per-link live utilization snapshot surfaced in [`NocSummary::top_links`].
#[derive(Debug, Clone, PartialEq)]
pub struct LinkUtilizationSummary {
    pub link_id: LinkId,
    pub label: String,
    pub speed_label: &'static str,
    pub current_mbps: f32,
    pub bandwidth_mbps: f32,
    pub utilization_pct: f32,
    pub saturated_drops: u64,
}

/// Live NOC telemetry summary computed from the current simulation state.
#[derive(Debug, Clone, PartialEq)]
pub struct NocSummary {
    pub total_devices: usize,
    pub devices_up: usize,
    pub devices_down: usize,
    pub fleet_up_pct: f32,
    pub total_active_watts: u32,
    pub active_flows_count: usize,
    pub active_flows_mbps: f32,
    pub active_fault_count: usize,
    pub critical_fault_count: usize,
    pub top_links: Vec<LinkUtilizationSummary>,
}
