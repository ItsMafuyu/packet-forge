use crate::types::{Ipv4Addr, MacAddr, PortId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacEntry {
    pub port_id: PortId,
    pub learned_tick: u64,
}

/// Dynamic Layer 2 CAM / MAC address table maintained by Switches (keyed by `(vlan_id, mac)`).
#[derive(Debug, Clone, Default)]
pub struct MacTable {
    pub entries: BTreeMap<(u16, MacAddr), MacEntry>,
}

impl MacTable {
    /// Learn `(vlan_id, mac) -> port_id`. Returns `true` if the entry was newly inserted or moved to a new port.
    pub fn learn(&mut self, vlan_id: u16, mac: MacAddr, port_id: PortId, tick: u64) -> bool {
        if mac.is_broadcast() || mac == MacAddr::ZERO {
            return false;
        }
        let key = (vlan_id, mac);
        let changed = match self.entries.get(&key) {
            Some(existing) => existing.port_id != port_id,
            None => true,
        };
        self.entries.insert(
            key,
            MacEntry {
                port_id,
                learned_tick: tick,
            },
        );
        changed
    }

    pub fn lookup(&self, vlan_id: u16, mac: MacAddr) -> Option<PortId> {
        self.entries.get(&(vlan_id, mac)).map(|e| e.port_id)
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

/// Origin of an IPv4 routing table entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RouteOrigin {
    #[default]
    Static,
    Ospf,
    WanFailover,
    Vpn,
}

impl RouteOrigin {
    pub fn badge(self) -> &'static str {
        match self {
            RouteOrigin::Static => "[STATIC]",
            RouteOrigin::Ospf => "[OSPF]",
            RouteOrigin::WanFailover => "[WAN]",
            RouteOrigin::Vpn => "[VPN]",
        }
    }

    fn preference_rank(self) -> u8 {
        match self {
            RouteOrigin::Static => 3,
            RouteOrigin::Vpn => 2,
            RouteOrigin::Ospf => 1,
            RouteOrigin::WanFailover => 0,
        }
    }
}

/// An IPv4 route entry (longest-prefix-match).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteEntry {
    pub destination: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub next_hop: Option<Ipv4Addr>,
    pub out_port: Option<PortId>,
    pub metric: u32,
    #[serde(default)]
    pub origin: RouteOrigin,
}

impl RouteEntry {
    pub fn matches(&self, target: Ipv4Addr) -> bool {
        target.in_same_subnet(self.destination, self.mask)
    }

    pub fn prefix_len(&self) -> u32 {
        self.mask.mask_prefix_len()
    }
}

/// IPv4 routing table holding persistent static routes plus runtime-computed OSPF & VPN routes.
///
/// `PartialEq` compares ONLY `routes` (static routes) so dynamic OSPF/VPN routes never pollute Undo/Redo.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoutingTable {
    pub routes: Vec<RouteEntry>,
    #[serde(skip)]
    pub ospf_routes: Vec<RouteEntry>,
    #[serde(skip)]
    pub vpn_routes: Vec<RouteEntry>,
}

impl PartialEq for RoutingTable {
    fn eq(&self, other: &Self) -> bool {
        self.routes == other.routes
    }
}

impl Eq for RoutingTable {}

impl RoutingTable {
    /// Longest-prefix-match lookup across static, VPN, and OSPF routes
    /// (ties broken by lowest metric, then Static > Vpn > Ospf).
    pub fn lookup(&self, target: Ipv4Addr) -> Option<&RouteEntry> {
        self.routes
            .iter()
            .chain(self.vpn_routes.iter())
            .chain(self.ospf_routes.iter())
            .filter(|r| r.matches(target))
            .max_by(|a, b| {
                a.prefix_len()
                    .cmp(&b.prefix_len())
                    .then_with(|| b.metric.cmp(&a.metric))
                    .then_with(|| a.origin.preference_rank().cmp(&b.origin.preference_rank()))
            })
    }

    /// Iterate over all static, OSPF, and VPN routes.
    pub fn all_routes(&self) -> impl Iterator<Item = &RouteEntry> {
        self.routes
            .iter()
            .chain(self.ospf_routes.iter())
            .chain(self.vpn_routes.iter())
    }

    pub fn add_route(&mut self, route: RouteEntry) {
        self.routes.push(route);
    }
}

/// 1-Click OSPF dynamic auto-routing configuration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OspfConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub area: u32,
}

/// Currently active WAN failover uplink path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WanActivePath {
    #[default]
    Primary,
    Backup,
    Down,
}

impl WanActivePath {
    pub fn label(self) -> &'static str {
        match self {
            WanActivePath::Primary => "PRIMARY",
            WanActivePath::Backup => "BACKUP",
            WanActivePath::Down => "DOWN",
        }
    }
}

/// Primary / Backup WAN failover & optional BGP configuration.
///
/// `PartialEq` ignores live `active_path` so runtime failover transitions never pollute Undo/Redo.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WanFailoverConfig {
    #[serde(default)]
    pub primary_port: Option<PortId>,
    #[serde(default)]
    pub backup_port: Option<PortId>,
    #[serde(default)]
    pub optional_bgp_asn: Option<u32>,
    #[serde(skip)]
    pub active_path: WanActivePath,
}

impl PartialEq for WanFailoverConfig {
    fn eq(&self, other: &Self) -> bool {
        self.primary_port == other.primary_port
            && self.backup_port == other.backup_port
            && self.optional_bgp_asn == other.optional_bgp_asn
    }
}

impl Eq for WanFailoverConfig {}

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

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortForwardRule {
    pub id: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub external_port: u16,
    pub internal_ip: Ipv4Addr,
    pub internal_port: u16,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallConfig {
    pub default_policy: FirewallAction,
    pub rules: Vec<FirewallRule>,
    #[serde(default)]
    pub nat_enabled: bool,
    #[serde(default)]
    pub wan_port: Option<PortId>,
    #[serde(default)]
    pub port_forwards: Vec<PortForwardRule>,
}

impl Default for FirewallConfig {
    fn default() -> Self {
        Self {
            default_policy: FirewallAction::Allow,
            rules: Vec::new(),
            nat_enabled: false,
            wan_port: None,
            port_forwards: Vec::new(),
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
