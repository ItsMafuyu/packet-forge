use crate::types::{Ipv4Addr, MacAddr, PortId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacEntry {
    pub port_id: PortId,
    pub learned_tick: u64,
}

/// Dynamic Layer 2 CAM / MAC address table maintained by Switches.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MacTable {
    pub entries: BTreeMap<MacAddr, MacEntry>,
}

impl MacTable {
    /// Learn `mac -> port_id`. Returns `true` if the entry was newly inserted or moved to a new port.
    pub fn learn(&mut self, mac: MacAddr, port_id: PortId, tick: u64) -> bool {
        if mac.is_broadcast() || mac == MacAddr::ZERO {
            return false;
        }
        let changed = match self.entries.get(&mac) {
            Some(existing) => existing.port_id != port_id,
            None => true,
        };
        self.entries.insert(
            mac,
            MacEntry {
                port_id,
                learned_tick: tick,
            },
        );
        changed
    }

    pub fn lookup(&self, mac: MacAddr) -> Option<PortId> {
        self.entries.get(&mac).map(|e| e.port_id)
    }

    pub fn remove_port(&mut self, port_id: PortId) {
        self.entries.retain(|_, v| v.port_id != port_id);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArpEntry {
    pub mac: MacAddr,
    pub learned_tick: u64,
    pub expires_tick: u64,
}

/// Layer 3 ARP cache mapping next-hop IPv4 addresses to MAC addresses.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArpCache {
    pub entries: BTreeMap<Ipv4Addr, ArpEntry>,
}

impl ArpCache {
    pub const DEFAULT_TTL_TICKS: u64 = 1200;

    pub fn insert(&mut self, ip: Ipv4Addr, mac: MacAddr, now_tick: u64) {
        self.entries.insert(
            ip,
            ArpEntry {
                mac,
                learned_tick: now_tick,
                expires_tick: now_tick.saturating_add(Self::DEFAULT_TTL_TICKS),
            },
        );
    }

    pub fn lookup(&self, ip: Ipv4Addr, now_tick: u64) -> Option<MacAddr> {
        self.entries
            .get(&ip)
            .filter(|e| e.expires_tick > now_tick)
            .map(|e| e.mac)
    }

    pub fn expire(&mut self, now_tick: u64) {
        self.entries.retain(|_, e| e.expires_tick > now_tick);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// A static IPv4 route entry (longest-prefix-match).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteEntry {
    pub destination: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub next_hop: Option<Ipv4Addr>,
    pub out_port: Option<PortId>,
    pub metric: u32,
}

impl RouteEntry {
    pub fn matches(&self, target: Ipv4Addr) -> bool {
        target.in_same_subnet(self.destination, self.mask)
    }

    pub fn prefix_len(&self) -> u32 {
        self.mask.mask_prefix_len()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingTable {
    pub routes: Vec<RouteEntry>,
}

impl RoutingTable {
    /// Longest-prefix-match lookup (ties broken by lowest metric).
    pub fn lookup(&self, target: Ipv4Addr) -> Option<&RouteEntry> {
        self.routes
            .iter()
            .filter(|r| r.matches(target))
            .max_by(|a, b| {
                a.prefix_len()
                    .cmp(&b.prefix_len())
                    .then_with(|| b.metric.cmp(&a.metric))
            })
    }

    pub fn add_route(&mut self, route: RouteEntry) {
        self.routes.push(route);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FirewallAction {
    Allow,
    Deny,
}

impl fmt::Display for FirewallAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FirewallAction::Allow => write!(f, "ALLOW"),
            FirewallAction::Deny => write!(f, "DENY"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FirewallProtocol {
    Any,
    Icmp,
}

impl fmt::Display for FirewallProtocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FirewallProtocol::Any => write!(f, "ANY"),
            FirewallProtocol::Icmp => write!(f, "ICMP"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallRule {
    pub id: u64,
    pub enabled: bool,
    pub action: FirewallAction,
    /// `None` matches any source IP.
    pub src_ip: Option<Ipv4Addr>,
    pub src_mask: Option<Ipv4Addr>,
    /// `None` matches any destination IP.
    pub dst_ip: Option<Ipv4Addr>,
    pub dst_mask: Option<Ipv4Addr>,
    pub protocol: FirewallProtocol,
    pub description: String,
}

impl FirewallRule {
    pub fn matches(&self, src: Ipv4Addr, dst: Ipv4Addr, proto: FirewallProtocol) -> bool {
        if !self.enabled {
            return false;
        }
        if self.protocol != FirewallProtocol::Any && self.protocol != proto {
            return false;
        }
        if let Some(rule_src) = self.src_ip {
            let mask = self.src_mask.unwrap_or(Ipv4Addr::BROADCAST);
            if !src.in_same_subnet(rule_src, mask) {
                return false;
            }
        }
        if let Some(rule_dst) = self.dst_ip {
            let mask = self.dst_mask.unwrap_or(Ipv4Addr::BROADCAST);
            if !dst.in_same_subnet(rule_dst, mask) {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallConfig {
    pub default_policy: FirewallAction,
    pub rules: Vec<FirewallRule>,
}

impl Default for FirewallConfig {
    fn default() -> Self {
        Self {
            default_policy: FirewallAction::Allow,
            rules: Vec::new(),
        }
    }
}

impl FirewallConfig {
    /// Evaluate rules in order; falls back to `default_policy`.
    pub fn evaluate(
        &self,
        src: Ipv4Addr,
        dst: Ipv4Addr,
        proto: FirewallProtocol,
    ) -> (FirewallAction, String) {
        for rule in &self.rules {
            if rule.matches(src, dst, proto) {
                let desc = if rule.description.is_empty() {
                    format!("Rule #{}", rule.id)
                } else {
                    rule.description.clone()
                };
                return (rule.action, desc);
            }
        }
        (
            self.default_policy,
            format!("Default policy ({})", self.default_policy),
        )
    }
}
