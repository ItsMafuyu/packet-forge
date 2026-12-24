use crate::device::{
    BreakerCircuit, Device, DhcpServerConfig, DnsServerConfig, LoadBalancerAlgorithm,
    LoadBalancerConfig, NasConfig, NodeKind, PendingArpPacket, PendingDnsPing, Port, PortStpRole,
    PortVlanMode, PowerState, RackMount, ServerRole, VlanSubInterface,
};
use crate::events::{
    LinkUtilizationSummary, NocSummary, SimAction, SimEvent, SyslogEntry, SyslogSeverity,
    SyslogTarget, VisualDrop, VisualRipple,
};
use crate::packet::{
    ArpOp, ArpPacket, DhcpOp, DhcpPacket, DnsKind, DnsPacket, EtherType, EthernetFrame, IcmpKind,
    IcmpPacket, IpProtocol, Ipv4Packet, L2Payload, L3Payload, OspfPacket, PacketVisualKind,
    TrafficKind, TrafficPacket,
};
use crate::tables::{
    ArpCache, FirewallAction, FirewallConfig, FirewallProtocol, MacTable, OspfConfig, RouteEntry,
    RouteOrigin, RoutingTable, WanActivePath,
};
use crate::topology::{
    build_starter_topology, AutomationRule, CableColor, ClipboardData, FaultTarget, FloorZone,
    Link, LinkHealth, PasteResult, PowerLink, QuickFix, Rack, RuleAction, RuleTrigger, SimFault,
    StickyNote, StormLoopInfo, SubnetCidr, TopologyFile, TopologySnapshot, TrafficFlow, VpnTunnel,
    ZoneColor,
};
use crate::types::{
    FlowId, Ipv4Addr, LinkId, MacAddr, NodeId, NoteId, PacketId, PortId, PowerLinkId, RackId,
    RuleId, Vec2, VpnTunnelId, ZoneId,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::str::FromStr;

const ARP_TIMEOUT_TICKS: u64 = 110;
const DNS_TIMEOUT_TICKS: u64 = 160;
const SESSION_TIMEOUT_TICKS: u64 = 600;
const MAX_EVENTS: usize = 2000;
const MAX_SYSLOG_ENTRIES: usize = 500;
const DDOS_DETECT_WINDOW_TICKS: u64 = 20;
const MAX_TRACEROUTE_HOPS: u8 = 12;
const MAX_STORM_FRAMES_PER_PACKET: u8 = 6;
const AMBIENT_TRAFFIC_INTERVAL: u64 = 40;
const OSPF_HELLO_INTERVAL_TICKS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LinkStreamKey {
    Flow(FlowId, bool),
    Ambient(NodeId, Ipv4Addr, TrafficKind, bool),
    OneShot(PacketId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LbSessionKey {
    Icmp {
        backend_ip: Ipv4Addr,
        identifier: u16,
        sequence: u16,
    },
    Traffic {
        backend_ip: Ipv4Addr,
        client_port: u16,
        server_port: u16,
    },
}

#[derive(Debug, Clone, Copy)]
struct LbSession {
    orig_client_ip: Ipv4Addr,
    vip_ip: Ipv4Addr,
    in_port: PortId,
    in_vlan_tag: Option<u16>,
    created_tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum NatSessionKey {
    Icmp {
        wan_ip: Ipv4Addr,
        identifier: u16,
    },
    Traffic {
        wan_ip: Ipv4Addr,
        client_port: u16,
        server_port: u16,
    },
    Dns {
        wan_ip: Ipv4Addr,
        query_id: u16,
        origin_node: NodeId,
    },
}

#[derive(Debug, Clone, Copy)]
struct NatSession {
    orig_src_ip: Ipv4Addr,
    orig_vlan: Option<u16>,
    lan_port: PortId,
    created_tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct PfReverseKey {
    internal_ip: Ipv4Addr,
    internal_port: u16,
    remote_ip: Ipv4Addr,
    remote_port: u16,
}

#[derive(Debug, Clone, Copy)]
struct PfReverseSession {
    wan_ip: Ipv4Addr,
    external_port: u16,
    created_tick: u64,
}

/// An Ethernet frame currently travelling across a physical cable link.
#[derive(Debug, Clone)]
pub struct InFlightFrame {
    pub id: u64,
    pub link_id: LinkId,
    pub from_node: NodeId,
    pub from_port: PortId,
    pub to_node: NodeId,
    pub to_port: PortId,
    pub depart_tick: u64,
    pub arrive_tick: u64,
    pub frame: EthernetFrame,
    pub visual: PacketVisualKind,
}

impl InFlightFrame {
    /// Compute normalized progress `[0.0, 1.0]` along the link for smooth UI interpolation.
    pub fn progress(&self, current_tick: u64, sub_tick_alpha: f32) -> f32 {
        let span = self.arrive_tick.saturating_sub(self.depart_tick).max(1) as f32;
        let alpha = if sub_tick_alpha.is_finite() {
            sub_tick_alpha.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let elapsed = (current_tick.saturating_sub(self.depart_tick)) as f32 + alpha;
        let p = elapsed / span;
        if p.is_finite() {
            p.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ForcedWanBackupState {
    primary_port: Option<PortId>,
    backup_port: Option<PortId>,
    primary_seen_down: bool,
}

#[derive(Debug, Clone, Copy)]
enum RouteResolution {
    Resolved {
        out_port: PortId,
        next_hop: Ipv4Addr,
        vlan_tag: Option<u16>,
        src_ip: Option<Ipv4Addr>,
        vpn_peer: Option<NodeId>,
    },
    NoRoute,
}

#[derive(Debug, Clone, Copy)]
struct OspfNeighborEdge {
    to: NodeId,
    out_port: PortId,
    peer_port: PortId,
    next_hop: Ipv4Addr,
    cost: u64,
    vlan_tag: Option<u16>,
}

/// 1-Click infrastructure provisioning playbooks executed atomically against a topology.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybookKind {
    ConfigureLanDhcpDns,
    EnableOspfEverywhere,
    IsolateCamerasVlan20,
    EnableEdgeNatAndWaf,
}

impl PlaybookKind {
    pub const ALL: [PlaybookKind; 4] = [
        PlaybookKind::ConfigureLanDhcpDns,
        PlaybookKind::EnableOspfEverywhere,
        PlaybookKind::IsolateCamerasVlan20,
        PlaybookKind::EnableEdgeNatAndWaf,
    ];

    pub fn title(self) -> &'static str {
        match self {
            PlaybookKind::ConfigureLanDhcpDns => "Configure LAN DHCP & DNS",
            PlaybookKind::EnableOspfEverywhere => "Enable OSPF Everywhere",
            PlaybookKind::IsolateCamerasVlan20 => "Isolate Cameras (VLAN 20)",
            PlaybookKind::EnableEdgeNatAndWaf => "Enable Edge NAT & WAF",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            PlaybookKind::ConfigureLanDhcpDns => {
                "Enable DHCP pools on routers, Auto-DNS, and trigger client leases"
            }
            PlaybookKind::EnableOspfEverywhere => {
                "Enable OSPF Area 0 on all routers/firewalls/L3 cores and converge routes"
            }
            PlaybookKind::IsolateCamerasVlan20 => {
                "Put cameras/NVR in Access VLAN 20, trunk uplinks, add 192.168.20.1/24 GW"
            }
            PlaybookKind::EnableEdgeNatAndWaf => {
                "Enable 1-Click NAT on edge routers/firewalls and turn ON all WAF shields"
            }
        }
    }
}

/// Deterministic, headless discrete-event network simulator.
#[derive(Debug, Clone)]
pub struct Simulation {
    pub current_tick: u64,
    pub racks: BTreeMap<RackId, Rack>,
    pub devices: BTreeMap<NodeId, Device>,
    pub links: BTreeMap<LinkId, Link>,
    pub power_links: BTreeMap<PowerLinkId, PowerLink>,
    pub zones: BTreeMap<ZoneId, FloorZone>,
    pub notes: BTreeMap<NoteId, StickyNote>,
    pub flows: BTreeMap<FlowId, TrafficFlow>,
    pub ambient_traffic_enabled: bool,
    pub vpn_tunnels: BTreeMap<VpnTunnelId, VpnTunnel>,
    pub automation_rules: BTreeMap<RuleId, AutomationRule>,
    pub in_flight: Vec<InFlightFrame>,
    pub events: Vec<SimEvent>,
    pub syslog: VecDeque<SyslogEntry>,
    pub visual_drops: Vec<VisualDrop>,
    pub visual_ripples: Vec<VisualRipple>,
    pub active_storm_loops: Vec<StormLoopInfo>,

    storm_switch_visits: BTreeMap<(NodeId, PacketId, u16), u8>,
    storm_packet_counts: BTreeMap<(PacketId, u16), u8>,
    link_bw_entries: BTreeMap<(LinkId, NodeId), BTreeMap<LinkStreamKey, (f32, u64)>>,
    ambient_packets: BTreeSet<PacketId>,
    flow_last_tick: BTreeMap<FlowId, u64>,
    lb_sessions: BTreeMap<(NodeId, LbSessionKey), LbSession>,
    nat_sessions: BTreeMap<(NodeId, NatSessionKey), NatSession>,
    pf_reverse_sessions: BTreeMap<(NodeId, PfReverseKey), PfReverseSession>,
    cloud_return_routes: BTreeMap<(NodeId, Ipv4Addr), (PortId, MacAddr, Option<u16>, u64)>,
    ats_active_feed: BTreeMap<NodeId, Option<NodeId>>,
    ups_low_warned: BTreeSet<NodeId>,
    link_fault_state: BTreeMap<LinkId, u8>,
    ddos_seen_ticks: BTreeMap<NodeId, u64>,
    forced_wan_backup: BTreeMap<NodeId, ForcedWanBackupState>,
    syslog_debounce: BTreeMap<(String, u64), u64>,
    dhcp_pending_offers: BTreeMap<(NodeId, MacAddr), (Ipv4Addr, u64)>,

    next_rack_id: u64,
    next_node_id: u64,
    next_port_id: u64,
    next_link_id: u64,
    next_power_link_id: u64,
    next_zone_id: u64,
    next_note_id: u64,
    next_flow_id: u64,
    next_vpn_tunnel_id: u64,
    next_rule_id: u64,
    next_packet_id: u64,
    next_event_id: u64,
    next_syslog_id: u64,
    next_flight_id: u64,
    next_visual_id: u64,
    next_mac_seq: u64,
    next_traffic_seq: u32,
    next_ephemeral_port: u16,
}

impl Default for Simulation {
    fn default() -> Self {
        Self::new()
    }
}

impl Simulation {
    pub fn new() -> Self {
        Self {
            current_tick: 0,
            racks: BTreeMap::new(),
            devices: BTreeMap::new(),
            links: BTreeMap::new(),
            power_links: BTreeMap::new(),
            zones: BTreeMap::new(),
            notes: BTreeMap::new(),
            flows: BTreeMap::new(),
            ambient_traffic_enabled: false,
            vpn_tunnels: BTreeMap::new(),
            automation_rules: BTreeMap::new(),
            in_flight: Vec::new(),
            events: Vec::new(),
            syslog: VecDeque::new(),
            visual_drops: Vec::new(),
            visual_ripples: Vec::new(),
            active_storm_loops: Vec::new(),
            storm_switch_visits: BTreeMap::new(),
            storm_packet_counts: BTreeMap::new(),
            link_bw_entries: BTreeMap::new(),
            ambient_packets: BTreeSet::new(),
            flow_last_tick: BTreeMap::new(),
            lb_sessions: BTreeMap::new(),
            nat_sessions: BTreeMap::new(),
            pf_reverse_sessions: BTreeMap::new(),
            cloud_return_routes: BTreeMap::new(),
            ats_active_feed: BTreeMap::new(),
            ups_low_warned: BTreeSet::new(),
            link_fault_state: BTreeMap::new(),
            ddos_seen_ticks: BTreeMap::new(),
            forced_wan_backup: BTreeMap::new(),
            syslog_debounce: BTreeMap::new(),
            dhcp_pending_offers: BTreeMap::new(),
            next_rack_id: 1,
            next_node_id: 1,
            next_port_id: 1,
            next_link_id: 1,
            next_power_link_id: 1,
            next_zone_id: 1,
            next_note_id: 1,
            next_flow_id: 1,
            next_vpn_tunnel_id: 1,
            next_rule_id: 1,
            next_packet_id: 1,
            next_event_id: 1,
            next_syslog_id: 1,
            next_flight_id: 1,
            next_visual_id: 1,
            next_mac_seq: 1,
            next_traffic_seq: 1,
            next_ephemeral_port: 49152,
        }
    }

    pub fn with_starter_topology() -> Self {
        build_starter_topology()
    }

    pub fn rack(&self, id: RackId) -> Option<&Rack> {
        self.racks.get(&id)
    }

    pub fn rack_mut(&mut self, id: RackId) -> Option<&mut Rack> {
        self.racks.get_mut(&id)
    }

    pub fn add_rack(&mut self, name: Option<String>, position: Vec2, u_slots: u8) -> RackId {
        let id = RackId(self.next_rack_id);
        self.next_rack_id += 1;
        let rack_name = name.unwrap_or_else(|| {
            let mut rack_num = self.racks.len() + 1;
            let mut candidate = format!("RACK-{rack_num:02}");
            while self.racks.values().any(|r| r.name == candidate) {
                rack_num += 1;
                candidate = format!("RACK-{rack_num:02}");
            }
            candidate
        });
        let rack = Rack {
            id,
            name: rack_name,
            position,
            u_slots: u_slots.clamp(4, 16),
        };
        self.racks.insert(id, rack);
        id
    }

    /// Delete a rack cabinet along with any hardware mounted inside it.
    pub fn remove_rack(&mut self, rack_id: RackId) {
        let mounted: Vec<NodeId> = self
            .devices
            .values()
            .filter(|d| d.rack_mount.is_some_and(|m| m.rack_id == rack_id))
            .map(|d| d.id)
            .collect();
        for nid in mounted {
            self.remove_device(nid);
        }
        self.racks.remove(&rack_id);
    }

    /// Lowest U-slot occupied in a rack (useful to prevent shrinking a rack onto mounted hardware).
    pub fn lowest_occupied_u(&self, rack_id: RackId) -> u8 {
        self.devices
            .values()
            .filter_map(|d| {
                let m = d.rack_mount?;
                if m.rack_id == rack_id {
                    let h = d.rack_units().unwrap_or(1);
                    Some(m.slot_u.saturating_add(h).saturating_sub(1))
                } else {
                    None
                }
            })
            .max()
            .unwrap_or(0)
    }

    /// Check whether a device of height `height_u` fits at `start_u` inside `rack_id`.
    pub fn can_mount_at(
        &self,
        rack_id: RackId,
        start_u: u8,
        height_u: u8,
        ignore_node: Option<NodeId>,
    ) -> bool {
        let Some(rack) = self.racks.get(&rack_id) else {
            return false;
        };
        if start_u == 0 || height_u == 0 {
            return false;
        }
        let end_u = start_u.saturating_add(height_u).saturating_sub(1);
        if end_u > rack.u_slots {
            return false;
        }
        for dev in self.devices.values() {
            if Some(dev.id) == ignore_node {
                continue;
            }
            if let Some(m) = dev.rack_mount {
                if m.rack_id == rack_id {
                    let dev_h = dev.rack_units().unwrap_or(1);
                    let dev_end = m.slot_u.saturating_add(dev_h).saturating_sub(1);
                    if start_u <= dev_end && m.slot_u <= end_u {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Find the topmost open U-slot in `rack_id` that fits `height_u`.
    pub fn first_available_slot(&self, rack_id: RackId, height_u: u8) -> Option<u8> {
        let rack = self.racks.get(&rack_id)?;
        (1..=rack.u_slots).find(|&u| self.can_mount_at(rack_id, u, height_u, None))
    }

    /// Spawn a rack-mountable device directly inside `rack_id` at `start_u`.
    pub fn add_device_in_rack(
        &mut self,
        kind: NodeKind,
        rack_id: RackId,
        start_u: u8,
    ) -> Result<NodeId, String> {
        let Some(height_u) = kind.rack_units() else {
            return Err(format!("{} is not rack-mountable", kind.display_name()));
        };
        if !self.racks.contains_key(&rack_id) {
            return Err("Target rack does not exist".into());
        }
        if !self.can_mount_at(rack_id, start_u, height_u, None) {
            return Err(format!(
                "Slot {start_u}U ({height_u}U needed) is occupied or out of bounds"
            ));
        }
        let rack_pos = self.racks[&rack_id].position;
        let id = self.add_device_internal(
            kind,
            rack_pos,
            Some(RackMount { rack_id, slot_u: start_u }),
            None,
        );
        Ok(id)
    }

    /// Spawn a specialized rack-mounted server (`Web`, `Database`, `Dns`, `App`, `Hypervisor`).
    pub fn add_server_in_rack(
        &mut self,
        role: ServerRole,
        rack_id: RackId,
        start_u: u8,
    ) -> Result<NodeId, String> {
        let height_u = role.rack_units();
        if !self.racks.contains_key(&rack_id) {
            return Err("Target rack does not exist".into());
        }
        if !self.can_mount_at(rack_id, start_u, height_u, None) {
            return Err(format!(
                "Slot {start_u}U ({height_u}U needed) is occupied or out of bounds"
            ));
        }
        let rack_pos = self.racks[&rack_id].position;
        let id = self.add_device_internal(
            NodeKind::Server,
            rack_pos,
            Some(RackMount { rack_id, slot_u: start_u }),
            Some(role),
        );
        Ok(id)
    }

    /// Move an existing rack-mounted device to a new `(rack_id, start_u)` slot.
    pub fn move_device_to_rack_slot(
        &mut self,
        node_id: NodeId,
        rack_id: RackId,
        start_u: u8,
    ) -> Result<(), String> {
        let Some(height_u) = self.devices.get(&node_id).and_then(|d| d.rack_units()) else {
            return Err("Device cannot be mounted in a rack".into());
        };
        if !self.can_mount_at(rack_id, start_u, height_u, Some(node_id)) {
            return Err(format!(
                "Slot {start_u}U ({height_u}U needed) is occupied or out of bounds"
            ));
        }
        let rack_pos = self.racks[&rack_id].position;
        if let Some(dev) = self.devices.get_mut(&node_id) {
            dev.rack_mount = Some(RackMount { rack_id, slot_u: start_u });
            dev.position = rack_pos;
        }
        self.recompute_power_grid_internal(false, false);
        Ok(())
    }

    pub fn device(&self, id: NodeId) -> Option<&Device> {
        self.devices.get(&id)
    }

    pub fn device_mut(&mut self, id: NodeId) -> Option<&mut Device> {
        self.devices.get_mut(&id)
    }

    pub fn add_device(&mut self, kind: NodeKind, position: Vec2) -> NodeId {
        self.add_device_internal(kind, position, None, None)
    }

    fn add_device_internal(
        &mut self,
        kind: NodeKind,
        position: Vec2,
        rack_mount: Option<RackMount>,
        explicit_server_role: Option<ServerRole>,
    ) -> NodeId {
        let id = NodeId(self.next_node_id);
        self.next_node_id += 1;

        let server_role = if kind == NodeKind::Server {
            Some(explicit_server_role.unwrap_or(ServerRole::Web))
        } else {
            None
        };

        let (prefix, count_same) = if let Some(role) = server_role {
            let count = self
                .devices
                .values()
                .filter(|d| d.kind == NodeKind::Server && d.server_role == Some(role))
                .count()
                + 1;
            (role.short_prefix(), count)
        } else {
            let count = self.devices.values().filter(|d| d.kind == kind).count() + 1;
            (kind.short_prefix(), count)
        };
        let mut num = count_same;
        let mut name = format!("{prefix}-{num}");
        while self.devices.values().any(|d| d.name == name) {
            num += 1;
            name = format!("{prefix}-{num}");
        }
        let hostname = name.to_lowercase();

        let mut ports = Vec::new();
        for &port_name in kind.default_port_names() {
            let pid = PortId(self.next_port_id);
            self.next_port_id += 1;
            let mac = MacAddr::from_seq(self.next_mac_seq);
            self.next_mac_seq += 1;

            // Give Cloud a convenient default public IP on wan0 so users can ping it immediately.
            let (ip, subnet_mask) = if kind == NodeKind::Cloud && port_name == "wan0" {
                (Some(Ipv4Addr::new(8, 8, 8, 8)), Some(Ipv4Addr::MASK_24))
            } else {
                (None, None)
            };

            let dhcp_client = kind.is_end_device()
                && ip.is_none()
                && Port::is_dhcp_eligible_port_name(port_name);

            ports.push(Port {
                id: pid,
                name: port_name.to_string(),
                mac,
                ip,
                subnet_mask,
                link_id: None,
                admin_up: true,
                dhcp_client,
                vlan_mode: PortVlanMode::default(),
                sub_interfaces: Vec::new(),
                stp_role: PortStpRole::Forwarding,
                last_activity_tick: None,
                dhcp_discover_sent: false,
                dhcp_request_sent: false,
                dhcp_renewing: false,
            });
        }

        let nas_config = if kind.is_storage() {
            Some(NasConfig::default_for(kind))
        } else {
            None
        };

        let device = Device {
            id,
            kind,
            name,
            hostname,
            position,
            rack_mount,
            ports,
            default_gateway: None,
            server_role,
            nas_config,
            power: PowerState::default_for(kind),
            mac_table: MacTable::default(),
            arp_cache: ArpCache::default(),
            routing_table: RoutingTable::default(),
            ospf: OspfConfig::default(),
            wan_failover: None,
            firewall: FirewallConfig::default(),
            dhcp_server: None,
            dns_server: None,
            dns_server_ip: None,
            lb_config: if kind == NodeKind::LoadBalancer {
                Some(LoadBalancerConfig::default())
            } else {
                None
            },
            ddos_mitigation: true,
            stp_enabled: false,
            stp_priority: 32768,
            stp_is_root: false,
            stp_root_bridge: None,
            pending_arp: Vec::new(),
            pending_dns_pings: Vec::new(),
            terminal_lines: Vec::new(),
            next_icmp_seq: 1,
            next_dns_id: 1,
            dhcp_leased_gateway: None,
            dhcp_leased_dns: None,
        };

        self.devices.insert(id, device);
        self.recompute_power_grid_internal(false, false);
        id
    }

    pub fn remove_device(&mut self, node_id: NodeId) {
        let removed_macs: BTreeSet<MacAddr> = self
            .devices
            .get(&node_id)
            .map(|d| d.ports.iter().map(|p| p.mac).collect())
            .unwrap_or_default();
        let attached_links: Vec<LinkId> = self
            .links
            .values()
            .filter(|l| l.node_a == node_id || l.node_b == node_id)
            .map(|l| l.id)
            .collect();
        for lid in attached_links {
            self.disconnect_link(lid);
        }
        self.power_links
            .retain(|_, pl| pl.source_node != node_id && pl.target_node != node_id);
        self.flows.retain(|_, f| f.src_node != node_id);
        self.flow_last_tick.retain(|fid, _| self.flows.contains_key(fid));
        self.vpn_tunnels
            .retain(|_, t| t.node_a != node_id && t.node_b != node_id);
        self.automation_rules.retain(|_, r| {
            let trig_match = match r.trigger {
                RuleTrigger::NodeLostPower(n)
                | RuleTrigger::BreakerTripped(n)
                | RuleTrigger::DdosDetected(n)
                | RuleTrigger::UpsBatteryBelow { ups: n, .. } => n == node_id,
                RuleTrigger::LinkDown(lid) | RuleTrigger::LinkCongested { link: lid, .. } => {
                    !self.links.contains_key(&lid)
                }
            };
            let act_match = match &r.action {
                RuleAction::SetPowerSwitch { node, .. }
                | RuleAction::ResetAllBreakers(node)
                | RuleAction::ToggleWafShield { node, .. }
                | RuleAction::SwitchWanToBackup(node) => *node == node_id,
                RuleAction::LogNocAlert(_) => false,
            };
            !trig_match && !act_match
        });
        self.in_flight
            .retain(|f| f.from_node != node_id && f.to_node != node_id);
        self.storm_switch_visits
            .retain(|&(nid, _, _), _| nid != node_id);
        self.link_bw_entries.retain(|&(_, nid), _| nid != node_id);
        self.lb_sessions.retain(|&(nid, _), _| nid != node_id);
        self.nat_sessions.retain(|&(nid, _), _| nid != node_id);
        self.pf_reverse_sessions.retain(|&(nid, _), _| nid != node_id);
        self.cloud_return_routes.retain(|&(nid, _), _| nid != node_id);
        self.ats_active_feed.remove(&node_id);
        for feed in self.ats_active_feed.values_mut() {
            if *feed == Some(node_id) {
                *feed = None;
            }
        }
        self.ups_low_warned.remove(&node_id);
        self.ddos_seen_ticks.remove(&node_id);
        self.forced_wan_backup.remove(&node_id);
        self.syslog_debounce
            .retain(|(tag, eid), _| !(*eid == node_id.0 && tag != "LINK_SAT"));
        self.dhcp_pending_offers
            .retain(|&(nid, mac), _| nid != node_id && !removed_macs.contains(&mac));
        self.devices.remove(&node_id);
        if !removed_macs.is_empty() {
            for dev in self.devices.values_mut() {
                dev.mac_table
                    .entries
                    .retain(|&(_, mac), _| !removed_macs.contains(&mac));
                dev.arp_cache
                    .entries
                    .retain(|_, e| !removed_macs.contains(&e.mac));
                if let Some(dhcp) = &mut dev.dhcp_server {
                    dhcp.leases.retain(|mac, _| !removed_macs.contains(mac));
                }
                for p in &mut dev.ports {
                    for sub in &mut p.sub_interfaces {
                        if let Some(pool) = &mut sub.dhcp_pool {
                            pool.leases.retain(|mac, _| !removed_macs.contains(mac));
                        }
                    }
                }
            }
        }
        self.visual_drops.retain(|d| d.node_id != node_id);
        self.visual_ripples.retain(|r| r.node_id != node_id);
        self.recompute_power_grid(false);
    }

    pub fn power_outlets_used(&self, source_node: NodeId) -> usize {
        self.power_links
            .values()
            .filter(|pl| pl.source_node == source_node)
            .count()
    }

    pub fn power_input_link(&self, target_node: NodeId) -> Option<&PowerLink> {
        self.power_links
            .values()
            .find(|pl| pl.target_node == target_node)
    }

    pub fn power_input_links(&self, target_node: NodeId) -> Vec<&PowerLink> {
        self.power_links
            .values()
            .filter(|pl| pl.target_node == target_node)
            .collect()
    }

    /// Connect an AC power cord from `source_node` (Mains / Generator / Breaker / ATS / UPS / PDU) into `target_node`.
    pub fn connect_power(
        &mut self,
        source_node: NodeId,
        target_node: NodeId,
    ) -> Result<PowerLinkId, String> {
        self.connect_power_on_circuit(source_node, target_node, None)
    }

    /// Connect an AC power cord from `source_node` into `target_node`, optionally targeting a specific
    /// 1-based branch circuit breaker slot (`1..=6`) when `source_node` is a `CircuitBreaker`.
    pub fn connect_power_on_circuit(
        &mut self,
        source_node: NodeId,
        target_node: NodeId,
        requested_slot: Option<u8>,
    ) -> Result<PowerLinkId, String> {
        if source_node == target_node {
            return Err("Cannot plug a device's power cord into itself".into());
        }
        let src = self
            .devices
            .get(&source_node)
            .ok_or_else(|| "Power source device not found".to_string())?;
        let dst = self
            .devices
            .get(&target_node)
            .ok_or_else(|| "Target device not found".to_string())?;

        if !src.kind.can_supply_power() {
            return Err(format!(
                "{} cannot supply electrical power (start from a Wall Outlet, Generator, Breaker, ATS, UPS, or PDU)",
                src.name
            ));
        }
        if !dst.kind.requires_power_input() {
            if dst.kind.is_poe_pd() {
                return Err(format!(
                    "{} is PoE-powered ({}) — plug an Ethernet patch cable from a PoE Switch or PoE Injector instead!",
                    dst.name,
                    dst.kind.poe_standard_label().unwrap_or("PoE")
                ));
            }
            return Err(format!("{} does not take a power input cord", dst.name));
        }
        let max_out = src.kind.max_power_outlets();
        let used = self.power_outlets_used(source_node);
        if used >= max_out {
            return Err(format!(
                "{} has no free power outlets ({used}/{max_out} used)",
                src.name
            ));
        }
        let assigned_circuit = if src.kind == NodeKind::CircuitBreaker {
            let used_slots: BTreeSet<u8> = self
                .power_links
                .values()
                .filter(|pl| pl.source_node == source_node)
                .filter_map(|pl| pl.source_circuit)
                .collect();
            if let Some(slot) = requested_slot {
                if !(1..=6).contains(&slot) {
                    return Err(format!("Invalid circuit breaker slot CB-{slot}"));
                }
                if used_slots.contains(&slot) {
                    return Err(format!("{} circuit CB-{slot} is already wired", src.name));
                }
                Some(slot)
            } else {
                (1..=6).find(|s| !used_slots.contains(s))
            }
        } else {
            None
        };
        let existing_inputs = self.power_input_links(target_node);
        if existing_inputs.iter().any(|pl| pl.source_node == source_node) {
            return Err(format!("{} is already plugged into {}", dst.name, src.name));
        }
        let max_inputs = dst.kind.max_power_inputs();
        if existing_inputs.len() >= max_inputs {
            return Err(if max_inputs > 1 {
                format!(
                    "{} already has {}/{max_inputs} power cords plugged in",
                    dst.name,
                    existing_inputs.len()
                )
            } else {
                format!("{} already has a power cord plugged in", dst.name)
            });
        }
        if self.would_create_power_cycle(source_node, target_node) {
            return Err("Cannot create a power feedback loop".into());
        }

        let id = PowerLinkId(self.next_power_link_id);
        self.next_power_link_id += 1;
        self.power_links.insert(
            id,
            PowerLink {
                id,
                source_node,
                target_node,
                source_circuit: assigned_circuit,
                waypoints: Vec::new(),
            },
        );
        self.recompute_power_grid(false);
        Ok(id)
    }

    /// Flip an individual branch breaker (`1..=6`) on a `CircuitBreaker` panel.
    /// If the breaker is currently tripped, resets the trip and closes it; otherwise toggles ON/OFF.
    pub fn toggle_breaker_circuit(&mut self, node_id: NodeId, slot: u8) -> Option<String> {
        let msg = {
            let dev = self.devices.get_mut(&node_id)?;
            if dev.kind != NodeKind::CircuitBreaker {
                return None;
            }
            if dev.power.circuits.is_empty() {
                dev.power.circuits = BreakerCircuit::default_panel_circuits();
            }
            let c = dev.power.circuits.iter_mut().find(|c| c.slot == slot)?;
            if c.tripped {
                c.tripped = false;
                c.enabled = true;
                format!("{} {} reset & closed", dev.name, c.label)
            } else {
                c.enabled = !c.enabled;
                format!(
                    "{} {} switched {}",
                    dev.name,
                    c.label,
                    if c.enabled { "ON" } else { "OFF" }
                )
            }
        };
        self.recompute_power_grid(false);
        Some(msg)
    }

    /// Flip or reset the Main Breaker on a `CircuitBreaker` panel.
    pub fn toggle_main_breaker(&mut self, node_id: NodeId) -> Option<String> {
        let msg = {
            let dev = self.devices.get_mut(&node_id)?;
            if dev.power.tripped {
                dev.power.tripped = false;
                dev.power.power_switch = true;
                format!("{} Main Breaker reset & ON", dev.name)
            } else {
                dev.power.power_switch = !dev.power.power_switch;
                format!(
                    "{} Main Breaker switched {}",
                    dev.name,
                    if dev.power.power_switch { "ON" } else { "OFF" }
                )
            }
        };
        self.recompute_power_grid(false);
        Some(msg)
    }

    /// Reset Main Breaker and every tripped branch breaker on a `CircuitBreaker` panel.
    pub fn reset_all_breakers(&mut self, node_id: NodeId) {
        if let Some(dev) = self.devices.get_mut(&node_id) {
            dev.power.tripped = false;
            dev.power.power_switch = true;
            for c in &mut dev.power.circuits {
                c.tripped = false;
            }
        }
        self.recompute_power_grid(false);
    }

    /// True if a specific `PowerLink` is actively conducting live power (source energized and its
    /// branch breaker closed when sourced from a `CircuitBreaker`).
    pub fn power_link_is_live(&self, power_link_id: PowerLinkId) -> bool {
        let Some(pl) = self.power_links.get(&power_link_id) else {
            return false;
        };
        let Some(src) = self.devices.get(&pl.source_node) else {
            return false;
        };
        if !src.is_powered() {
            return false;
        }
        if src.kind == NodeKind::CircuitBreaker {
            if let Some(slot) = pl.source_circuit {
                return src
                    .power
                    .circuits
                    .iter()
                    .find(|c| c.slot == slot)
                    .is_some_and(|c| c.is_closed());
            }
        }
        true
    }

    pub fn disconnect_power(&mut self, power_link_id: PowerLinkId) {
        if self.power_links.remove(&power_link_id).is_some() {
            self.recompute_power_grid(false);
        }
    }

    fn would_create_power_cycle(&self, source: NodeId, target: NodeId) -> bool {
        // BFS upstream from `source` across all incoming power feeds (including dual-input ATS);
        // if we reach `target`, adding `source -> target` forms a loop.
        let mut queue = VecDeque::new();
        let mut visited = BTreeSet::new();
        queue.push_back(source);
        while let Some(cur) = queue.pop_front() {
            if !visited.insert(cur) {
                continue;
            }
            if cur == target {
                return true;
            }
            for pl in self.power_links.values() {
                if pl.target_node == cur {
                    queue.push_back(pl.source_node);
                }
            }
        }
        false
    }

    /// Recompute electrical power propagation, UPS battery charge/drain, load wattage, and breaker trips.
    pub fn recompute_power_grid(&mut self, advance_battery: bool) {
        self.recompute_power_grid_internal(advance_battery, true);
    }

    fn recompute_power_grid_internal(&mut self, advance_battery: bool, trigger_dhcp: bool) {
        let prev_powered: BTreeMap<NodeId, bool> = self
            .devices
            .iter()
            .map(|(&id, d)| (id, d.power.is_powered))
            .collect();
        let prev_on_battery: BTreeMap<NodeId, bool> = self
            .devices
            .iter()
            .filter(|(_, d)| d.kind == NodeKind::Ups)
            .map(|(&id, d)| (id, d.power.on_battery))
            .collect();
        let prev_battery_pct: BTreeMap<NodeId, f32> = self
            .devices
            .iter()
            .filter(|(_, d)| d.kind == NodeKind::Ups)
            .map(|(&id, d)| (id, d.power.battery_pct))
            .collect();

        // Build adjacency: source -> Vec<(target, circuit_slot)>, and target -> Vec<(source, circuit_slot)>
        let mut children: BTreeMap<NodeId, Vec<(NodeId, Option<u8>)>> = BTreeMap::new();
        let mut parents: BTreeMap<NodeId, Vec<(NodeId, Option<u8>)>> = BTreeMap::new();
        for pl in self.power_links.values() {
            children
                .entry(pl.source_node)
                .or_default()
                .push((pl.target_node, pl.source_circuit));
            parents
                .entry(pl.target_node)
                .or_default()
                .push((pl.source_node, pl.source_circuit));
        }

        let edge_closed = |devices: &BTreeMap<NodeId, Device>, src_id: NodeId, slot: Option<u8>| -> bool {
            let Some(sd) = devices.get(&src_id) else {
                return false;
            };
            if sd.kind == NodeKind::CircuitBreaker {
                if let Some(s) = slot {
                    return sd
                        .power
                        .circuits
                        .iter()
                        .find(|c| c.slot == s)
                        .is_some_and(|c| c.is_closed());
                }
            }
            true
        };

        // Run multiple passes if a branch or main overload breaker trips (allowing selective isolation & ATS failover)
        let mut tripped_events: Vec<(NodeId, String, Option<QuickFix>)> = Vec::new();
        let mut breaker_syslog: Vec<(NodeId, String, String)> = Vec::new();
        let mut battery_empty_events: Vec<(NodeId, String, Option<QuickFix>)> = Vec::new();
        let mut final_active_parent: BTreeMap<NodeId, (NodeId, Option<u8>)> = BTreeMap::new();

        for pass in 0..6 {
            // Pass A: Find all nodes reachable from active Mains (`PowerSource`) or Backup `DieselGenerator`
            let mut has_mains: BTreeSet<NodeId> = BTreeSet::new();
            let mut queue: VecDeque<NodeId> = VecDeque::new();
            for (&id, d) in &self.devices {
                if matches!(d.kind, NodeKind::PowerSource | NodeKind::DieselGenerator)
                    && d.power.power_switch
                    && !d.power.tripped
                {
                    has_mains.insert(id);
                    queue.push_back(id);
                }
            }
            while let Some(u) = queue.pop_front() {
                if let Some(kids) = children.get(&u) {
                    for &(v, slot) in kids {
                        if !edge_closed(&self.devices, u, slot) {
                            continue;
                        }
                        let Some(vd) = self.devices.get(&v) else {
                            continue;
                        };
                        if vd.power.power_switch && !vd.power.tripped && has_mains.insert(v) {
                            if vd.kind.can_supply_power() {
                                queue.push_back(v);
                            }
                        }
                    }
                }
            }

            // Pass B: Propagate power including UPS units operating on battery backup, Cloud, and passive hardware
            let mut energized: BTreeSet<NodeId> = has_mains.clone();
            let mut ups_on_battery: BTreeSet<NodeId> = BTreeSet::new();
            let mut bqueue: VecDeque<NodeId> = VecDeque::new();
            for (&id, d) in &self.devices {
                if d.kind == NodeKind::Cloud || d.kind.is_passive() {
                    energized.insert(id);
                } else if d.kind == NodeKind::Ups
                    && !has_mains.contains(&id)
                    && d.power.power_switch
                    && !d.power.tripped
                    && d.power.battery_pct > 0.0
                {
                    energized.insert(id);
                    ups_on_battery.insert(id);
                    bqueue.push_back(id);
                }
            }
            while let Some(u) = bqueue.pop_front() {
                if let Some(kids) = children.get(&u) {
                    for &(v, slot) in kids {
                        if !edge_closed(&self.devices, u, slot) {
                            continue;
                        }
                        let Some(vd) = self.devices.get(&v) else {
                            continue;
                        };
                        if vd.power.power_switch && !vd.power.tripped && energized.insert(v) {
                            if vd.kind.can_supply_power() {
                                bqueue.push_back(v);
                            }
                        }
                    }
                }
            }

            // Pass B.5: Propagate Power over Ethernet (PoE 802.3af/at/bt) from energized PSEs
            // (`PoeSwitch` / `PoeInjector`) over active Ethernet patch cables to connected PoE PDs!
            let mut poe_powered_by: BTreeMap<NodeId, NodeId> = BTreeMap::new();
            let mut pse_poe_loads: BTreeMap<NodeId, u32> = BTreeMap::new();
            let mut poe_over_budget: Vec<(NodeId, String)> = Vec::new();

            let pse_ids: Vec<NodeId> = self
                .devices
                .values()
                .filter(|d| d.kind.is_poe_pse() && energized.contains(&d.id))
                .map(|d| d.id)
                .collect();

            for pse_id in pse_ids {
                let Some(pse) = self.devices.get(&pse_id) else {
                    continue;
                };
                let budget = pse.power.poe_budget_watts;
                let pse_name = pse.name.clone();
                let mut used_poe: u32 = 0;

                // Evaluate ports in front-panel order so budget allocation is deterministic
                let pse_ports: Vec<(PortId, String, bool, Option<LinkId>)> = pse
                    .ports
                    .iter()
                    .map(|p| (p.id, p.name.clone(), p.admin_up, p.link_id))
                    .collect();

                for (pid, pname, admin_up, link_opt) in pse_ports {
                    if !admin_up || !pse.kind.port_supplies_poe(&pname) {
                        continue;
                    }
                    let Some(lid) = link_opt else {
                        continue;
                    };
                    let Some(link) = self.links.get(&lid) else {
                        continue;
                    };
                    if !link.up {
                        continue;
                    }
                    let Some((other_nid, other_pid)) = link.other_end(pse_id, pid) else {
                        continue;
                    };
                    let Some(pd) = self.devices.get(&other_nid) else {
                        continue;
                    };
                    if !pd.kind.is_poe_pd() || !pd.power.power_switch || pd.power.tripped {
                        continue;
                    }
                    if !pd.port(other_pid).is_some_and(|p| p.admin_up) {
                        continue;
                    }
                    if energized.contains(&other_nid) {
                        continue;
                    }
                    let draw = pd.power_draw_watts();
                    let health = self.link_health(lid);
                    if !health.is_ok() {
                        if let Some(reason) = health.reason() {
                            poe_over_budget.push((
                                other_nid,
                                format!("PoE blocked on {}: {reason}", pd.name),
                            ));
                        }
                        continue;
                    }
                    let spec = link.color.spec();
                    if spec.poe_max_watts < draw {
                        let reason = if spec.poe_max_watts == 0 {
                            format!(
                                "{} cannot carry PoE power to {} (0W max — use Cat6 or Cat6A copper)",
                                spec.standard, pd.name
                            )
                        } else {
                            format!(
                                "{} PoE limit exceeded for {} ({}W needed, {}W cable max — use Cat6 or Cat6A)",
                                spec.standard, pd.name, draw, spec.poe_max_watts
                            )
                        };
                        poe_over_budget.push((other_nid, reason));
                        continue;
                    }
                    if used_poe.saturating_add(draw) <= budget {
                        used_poe = used_poe.saturating_add(draw);
                        energized.insert(other_nid);
                        poe_powered_by.insert(other_nid, pse_id);
                    } else {
                        poe_over_budget.push((
                            other_nid,
                            format!(
                                "PoE budget exceeded on {pse_name} ({}W needed, {}W/{}W used)",
                                draw, used_poe, budget
                            ),
                        ));
                    }
                }
                pse_poe_loads.insert(pse_id, used_poe);
            }

            // Pass C: Attribute each energized node to a single active upstream power feed
            // (so dual-input ATS draws from its first energized & closed upstream source without double-counting).
            let mut active_parent: BTreeMap<NodeId, (NodeId, Option<u8>)> = BTreeMap::new();
            for (&nid, srcs) in &parents {
                if !energized.contains(&nid) || ups_on_battery.contains(&nid) {
                    continue;
                }
                let chosen = srcs
                    .iter()
                    .copied()
                    .find(|&(p, s)| has_mains.contains(&p) && edge_closed(&self.devices, p, s))
                    .or_else(|| {
                        srcs.iter()
                            .copied()
                            .find(|&(p, s)| energized.contains(&p) && edge_closed(&self.devices, p, s))
                    });
                if let Some(parent_edge) = chosen {
                    active_parent.insert(nid, parent_edge);
                }
            }

            // Compute total downstream wattage for every energized node (AC + PoE!)
            let mut loads: BTreeMap<NodeId, u32> = BTreeMap::new();
            #[allow(clippy::too_many_arguments)]
            fn calc_load(
                node: NodeId,
                devices: &BTreeMap<NodeId, Device>,
                children: &BTreeMap<NodeId, Vec<(NodeId, Option<u8>)>>,
                energized: &BTreeSet<NodeId>,
                active_parent: &BTreeMap<NodeId, (NodeId, Option<u8>)>,
                pse_poe_loads: &BTreeMap<NodeId, u32>,
                memo: &mut BTreeMap<NodeId, u32>,
                visiting: &mut BTreeSet<NodeId>,
            ) -> u32 {
                if let Some(&w) = memo.get(&node) {
                    return w;
                }
                if !energized.contains(&node) || !visiting.insert(node) {
                    return 0;
                }
                let own = devices.get(&node).map(|d| d.power_draw_watts()).unwrap_or(0);
                let poe_extra = pse_poe_loads.get(&node).copied().unwrap_or(0);
                let mut total = own.saturating_add(poe_extra);
                if let Some(kids) = children.get(&node) {
                    for &(k, slot) in kids {
                        if energized.contains(&k) && active_parent.get(&k) == Some(&(node, slot)) {
                            total = total.saturating_add(calc_load(
                                k,
                                devices,
                                children,
                                energized,
                                active_parent,
                                pse_poe_loads,
                                memo,
                                visiting,
                            ));
                        }
                    }
                }
                visiting.remove(&node);
                memo.insert(node, total);
                total
            }

            let all_ids: Vec<NodeId> = self.devices.keys().copied().collect();
            for nid in &all_ids {
                let mut visiting = BTreeSet::new();
                calc_load(
                    *nid,
                    &self.devices,
                    &children,
                    &energized,
                    &active_parent,
                    &pse_poe_loads,
                    &mut loads,
                    &mut visiting,
                );
            }

            // Compute exact per-branch-circuit loads on every CircuitBreaker panel
            let mut circuit_loads: BTreeMap<(NodeId, u8), u32> = BTreeMap::new();
            for (&src_id, kids) in &children {
                if !energized.contains(&src_id) {
                    continue;
                }
                if self.devices.get(&src_id).is_some_and(|d| d.kind == NodeKind::CircuitBreaker) {
                    for &(k, slot_opt) in kids {
                        if let Some(slot) = slot_opt {
                            if energized.contains(&k)
                                && active_parent.get(&k) == Some(&(src_id, Some(slot)))
                            {
                                let kw = loads.get(&k).copied().unwrap_or(0);
                                let entry = circuit_loads.entry((src_id, slot)).or_default();
                                *entry = entry.saturating_add(kw);
                            }
                        }
                    }
                }
            }

            // Pass D: Selective coordination — trip overloaded individual branch breakers FIRST,
            // then check Main Breaker / power supply overloads on the remaining active load!
            let mut any_tripped = false;
            let mut branch_tripped_this_pass = false;
            for (&id, d) in self.devices.iter_mut() {
                let is_on = energized.contains(&id);
                let on_bat = ups_on_battery.contains(&id);
                let load = loads.get(&id).copied().unwrap_or(0);
                let poe_src = poe_powered_by.get(&id).copied();
                let poe_load = pse_poe_loads.get(&id).copied().unwrap_or(0);
                d.power.is_powered = is_on;
                d.power.powered_via_poe = is_on && poe_src.is_some();
                d.power.poe_source_node = if is_on { poe_src } else { None };
                d.power.poe_load_watts = if is_on { poe_load } else { 0 };
                d.power.on_battery = on_bat;
                d.power.current_load_watts = load;

                if d.kind == NodeKind::CircuitBreaker {
                    for c in &mut d.power.circuits {
                        let cload = if is_on && c.is_closed() {
                            circuit_loads.get(&(id, c.slot)).copied().unwrap_or(0)
                        } else {
                            0
                        };
                        c.current_load_watts = cload;
                        if pass < 5 && is_on && c.is_closed() && c.max_watts > 0 && cload > c.max_watts
                        {
                            c.tripped = true;
                            c.current_load_watts = 0;
                            any_tripped = true;
                            branch_tripped_this_pass = true;
                            let msg = format!(
                                "Branch breaker {} tripped on {} ({cload}W > {}W)",
                                c.label, d.name, c.max_watts
                            );
                            breaker_syslog.push((id, d.name.clone(), msg.clone()));
                            tripped_events.push((
                                id,
                                msg,
                                Some(QuickFix::ResetBreaker {
                                    node: id,
                                    circuit: Some(c.slot),
                                }),
                            ));
                        }
                    }
                }
            }

            if !branch_tripped_this_pass {
                for (&id, d) in self.devices.iter_mut() {
                    let is_on = d.power.is_powered;
                    let load = d.power.current_load_watts;
                    if pass < 5
                        && is_on
                        && d.kind.can_supply_power()
                        && d.power.max_watts > 0
                        && load > d.power.max_watts
                    {
                        d.power.tripped = true;
                        d.power.is_powered = false;
                        any_tripped = true;
                        let label = if d.kind == NodeKind::CircuitBreaker {
                            "Main breaker"
                        } else {
                            "Breaker"
                        };
                        let msg = format!(
                            "Power overload tripped {label} on {} ({load}W > {}W)",
                            d.name, d.power.max_watts
                        );
                        breaker_syslog.push((id, d.name.clone(), msg.clone()));
                        tripped_events.push((
                            id,
                            msg,
                            Some(QuickFix::ResetBreaker {
                                node: id,
                                circuit: None,
                            }),
                        ));
                    }
                }
            }

            if !any_tripped {
                final_active_parent = active_parent;
                // Only emit PoE budget drop events once the AC power grid has settled
                for (nid, reason) in poe_over_budget {
                    if prev_powered.get(&nid).copied().unwrap_or(false) {
                        tripped_events.push((nid, reason, None));
                    }
                }
                break;
            }
            final_active_parent = active_parent;
        }

        // Advance UPS battery charge/drain on simulation ticks
        let mut depleted_ups_syslog: Vec<(NodeId, String)> = Vec::new();
        if advance_battery {
            let mut depleted_any = false;
            for (&id, d) in self.devices.iter_mut() {
                if d.kind == NodeKind::Ups && d.power.is_powered {
                    if !d.power.battery_pct.is_finite() {
                        d.power.battery_pct = 0.0;
                    }
                    if d.power.on_battery {
                        let drain = 0.025 + (d.power.current_load_watts as f32 / 1500.0) * 0.25;
                        d.power.battery_pct = (d.power.battery_pct - drain).max(0.0);
                        if d.power.battery_pct <= 0.0 {
                            depleted_any = true;
                            depleted_ups_syslog.push((id, d.name.clone()));
                            battery_empty_events
                                .push((id, format!("{} battery depleted (0%)", d.name), None));
                        }
                    } else if d.power.battery_pct < 100.0 {
                        d.power.battery_pct = (d.power.battery_pct + 0.18).min(100.0);
                    }
                }
            }
            if depleted_any {
                self.recompute_power_grid_internal(false, trigger_dhcp);
            }
        }

        // Emit structured POWER syslog transitions (breaker trips, ATS failover, UPS battery warnings)
        let ats_nodes: Vec<(NodeId, String)> = self
            .devices
            .values()
            .filter(|d| d.kind == NodeKind::Ats)
            .map(|d| (d.id, d.name.clone()))
            .collect();
        for (ats_id, ats_name) in ats_nodes {
            let new_feed = final_active_parent.get(&ats_id).map(|&(src, _)| src);
            let prev_entry = self.ats_active_feed.insert(ats_id, new_feed);
            if trigger_dhcp {
                if let Some(old_feed) = prev_entry {
                    if old_feed != new_feed {
                        match (old_feed, new_feed) {
                            (Some(old_src), Some(new_src)) => {
                                let old_name = self
                                    .devices
                                    .get(&old_src)
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| format!("Node#{}", old_src.0));
                                let new_name = self
                                    .devices
                                    .get(&new_src)
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| format!("Node#{}", new_src.0));
                                self.push_syslog(
                                    SyslogSeverity::Warn,
                                    "POWER",
                                    ats_name,
                                    format!("ATS failover: feed switched {old_name} -> {new_name}"),
                                    Some(SyslogTarget::Node(ats_id)),
                                );
                            }
                            (Some(old_src), None) => {
                                let old_name = self
                                    .devices
                                    .get(&old_src)
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| format!("Node#{}", old_src.0));
                                self.push_syslog(
                                    SyslogSeverity::Critical,
                                    "POWER",
                                    ats_name,
                                    format!("ATS lost all power feeds (previous feed: {old_name})"),
                                    Some(SyslogTarget::Node(ats_id)),
                                );
                            }
                            (None, Some(new_src)) => {
                                let new_name = self
                                    .devices
                                    .get(&new_src)
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| format!("Node#{}", new_src.0));
                                self.push_syslog(
                                    SyslogSeverity::Info,
                                    "POWER",
                                    ats_name,
                                    format!("ATS power restored on feed {new_name}"),
                                    Some(SyslogTarget::Node(ats_id)),
                                );
                            }
                            (None, None) => {}
                        }
                    }
                }
            }
        }

        if trigger_dhcp {
            for (nid, dev_name, msg) in breaker_syslog {
                self.push_syslog(
                    SyslogSeverity::Critical,
                    "POWER",
                    dev_name,
                    msg,
                    Some(SyslogTarget::Node(nid)),
                );
            }
            for (nid, dev_name) in depleted_ups_syslog {
                self.push_syslog(
                    SyslogSeverity::Critical,
                    "POWER",
                    dev_name,
                    "UPS battery depleted (0%) - output lost",
                    Some(SyslogTarget::Node(nid)),
                );
            }
            let ups_states: Vec<(NodeId, String, bool, bool, f32)> = self
                .devices
                .values()
                .filter(|d| d.kind == NodeKind::Ups)
                .map(|d| {
                    (
                        d.id,
                        d.name.clone(),
                        d.power.is_powered,
                        d.power.on_battery,
                        d.power.battery_pct,
                    )
                })
                .collect();
            for (uid, uname, is_on, on_bat, pct) in ups_states {
                let was_on_bat = prev_on_battery.get(&uid).copied().unwrap_or(false);
                let prev_pct = prev_battery_pct.get(&uid).copied().unwrap_or(pct);
                if !was_on_bat && on_bat {
                    self.push_syslog(
                        SyslogSeverity::Warn,
                        "POWER",
                        uname.clone(),
                        format!("UPS switched to battery backup ({pct:.0}% remaining)"),
                        Some(SyslogTarget::Node(uid)),
                    );
                } else if was_on_bat && !on_bat && is_on {
                    self.push_syslog(
                        SyslogSeverity::Info,
                        "POWER",
                        uname.clone(),
                        format!("UPS returned to mains power ({pct:.0}% battery)"),
                        Some(SyslogTarget::Node(uid)),
                    );
                }
                if on_bat && pct > 0.0 && pct <= 25.0 {
                    if !self.ups_low_warned.contains(&uid) || prev_pct > 25.0 {
                        self.ups_low_warned.insert(uid);
                        self.push_syslog(
                            SyslogSeverity::Warn,
                            "POWER",
                            uname,
                            format!("UPS battery low ({pct:.0}% remaining)"),
                            Some(SyslogTarget::Node(uid)),
                        );
                    }
                } else if pct > 30.0 || !on_bat {
                    self.ups_low_warned.remove(&uid);
                }
            }
        }

        // Track physical link fault transitions (MediaMismatch / ExceedsMaxReach) for LINK syslog
        let link_ids_for_health: Vec<LinkId> = self.links.keys().copied().collect();
        for lid in link_ids_for_health {
            let health = self.link_health(lid);
            let code = match &health {
                LinkHealth::MediaMismatch { .. } => 1u8,
                LinkHealth::ExceedsMaxReach { .. } => 2u8,
                LinkHealth::Ok | LinkHealth::AdminDown => 0u8,
            };
            let prev = self.link_fault_state.insert(lid, code).unwrap_or(0);
            if trigger_dhcp && code != 0 && code != prev {
                let label = self.link_label(lid);
                if let Some(reason) = health.reason() {
                    self.push_syslog(
                        SyslogSeverity::Critical,
                        "LINK",
                        label,
                        reason.to_string(),
                        Some(SyslogTarget::Link(lid)),
                    );
                }
            }
        }

        // Clear volatile RAM (MAC/ARP tables & pending queues) on devices that just lost power,
        // and collect devices that just transitioned from unpowered -> powered for auto-DHCP.
        let mut newly_powered: Vec<NodeId> = Vec::new();
        let mut newly_unpowered: Vec<NodeId> = Vec::new();
        for (&id, d) in self.devices.iter_mut() {
            let was_on = prev_powered.get(&id).copied().unwrap_or(false);
            if was_on && !d.power.is_powered {
                newly_unpowered.push(id);
                d.mac_table.clear();
                d.arp_cache.clear();
                d.pending_arp.clear();
                d.pending_dns_pings.clear();
                for p in &mut d.ports {
                    p.dhcp_discover_sent = false;
                    p.dhcp_request_sent = false;
                    p.dhcp_renewing = false;
                }
            } else if !was_on && d.power.is_powered {
                newly_powered.push(id);
            }
        }
        for nid in newly_unpowered {
            self.lb_sessions.retain(|&(id, _), _| id != nid);
            self.nat_sessions.retain(|&(id, _), _| id != nid);
            self.pf_reverse_sessions.retain(|&(id, _), _| id != nid);
        }

        for (nid, reason, quick_fix) in tripped_events.into_iter().chain(battery_empty_events) {
            self.record_drop_with_fix(nid, "-", "-", "POWER", "POWER", &reason, quick_fix);
        }

        self.recompute_stp_internal(trigger_dhcp);
        self.probe_lb_health();
        self.recompute_ospf_internal(trigger_dhcp);
        self.recompute_wan_failover_internal(trigger_dhcp);
        self.recompute_vpn_tunnels_internal(trigger_dhcp);

        if trigger_dhcp {
            for nid in newly_powered {
                self.try_auto_dhcp_for_device(nid);
            }
        }
    }

    /// Deterministically recompute IEEE 802.1D Spanning Tree Protocol (STP) roles across powered
    /// L2 switches and detect any unblocked Layer 2 switching loops (`active_storm_loops`),
    /// then reconverge OSPF, WAN failover, and VPN tunnels if L2 forwarding paths changed.
    pub fn recompute_stp(&mut self) {
        self.recompute_stp_internal(true);
        self.recompute_ospf_internal(true);
        self.recompute_wan_failover_internal(true);
        self.recompute_vpn_tunnels_internal(true);
    }

    fn recompute_stp_internal(&mut self, emit_events: bool) {
        let prev_blocking: BTreeMap<(NodeId, PortId), bool> = self
            .devices
            .values()
            .filter(|d| d.kind.is_layer2_switch())
            .flat_map(|d| {
                d.ports
                    .iter()
                    .map(move |p| ((d.id, p.id), p.stp_role.is_blocking()))
            })
            .collect();
        let prev_root: BTreeMap<NodeId, Option<NodeId>> = self
            .devices
            .values()
            .filter(|d| d.kind.is_layer2_switch())
            .map(|d| (d.id, d.stp_root_bridge))
            .collect();
        let prev_storms = std::mem::take(&mut self.active_storm_loops);

        for dev in self.devices.values_mut() {
            dev.stp_is_root = false;
            dev.stp_root_bridge = None;
            for p in &mut dev.ports {
                p.stp_role = PortStpRole::Forwarding;
            }
        }

        let powered_switches: BTreeSet<NodeId> = self
            .devices
            .values()
            .filter(|d| d.kind.is_layer2_switch() && d.is_powered())
            .map(|d| d.id)
            .collect();

        if powered_switches.is_empty() {
            return;
        }

        #[derive(Clone, Copy)]
        struct SwEdge {
            link_id: LinkId,
            node_a: NodeId,
            port_a: PortId,
            node_b: NodeId,
            port_b: PortId,
            cost: u64,
        }

        let mut all_sw_edges: Vec<SwEdge> = Vec::new();
        let mut stp_edges: Vec<SwEdge> = Vec::new();
        for link in self.links.values() {
            if !powered_switches.contains(&link.node_a) || !powered_switches.contains(&link.node_b)
            {
                continue;
            }
            if !self.link_health(link.id).is_ok() {
                continue;
            }
            let a_up = self
                .devices
                .get(&link.node_a)
                .and_then(|d| d.port(link.port_a))
                .is_some_and(|p| p.admin_up);
            let b_up = self
                .devices
                .get(&link.node_b)
                .and_then(|d| d.port(link.port_b))
                .is_some_and(|p| p.admin_up);
            if !a_up || !b_up {
                continue;
            }
            let edge = SwEdge {
                link_id: link.id,
                node_a: link.node_a,
                port_a: link.port_a,
                node_b: link.node_b,
                port_b: link.port_b,
                cost: link.latency_ticks.max(1),
            };
            all_sw_edges.push(edge);
            if self.devices[&link.node_a].stp_enabled && self.devices[&link.node_b].stp_enabled {
                stp_edges.push(edge);
            }
        }

        // Step A: Run deterministic STP on every connected component of STP-enabled powered switches.
        let stp_switches: BTreeSet<NodeId> = powered_switches
            .iter()
            .copied()
            .filter(|nid| self.devices[nid].stp_enabled)
            .collect();

        let mut stp_adj: BTreeMap<NodeId, Vec<(NodeId, PortId, PortId, LinkId, u64)>> =
            BTreeMap::new();
        for e in &stp_edges {
            stp_adj
                .entry(e.node_a)
                .or_default()
                .push((e.node_b, e.port_a, e.port_b, e.link_id, e.cost));
            stp_adj
                .entry(e.node_b)
                .or_default()
                .push((e.node_a, e.port_b, e.port_a, e.link_id, e.cost));
        }

        let mut stp_sw_ports: BTreeSet<(NodeId, PortId)> = BTreeSet::new();
        let mut stp_visited: BTreeSet<NodeId> = BTreeSet::new();

        for &start in &stp_switches {
            if !stp_visited.insert(start) {
                continue;
            }
            let mut comp: Vec<NodeId> = vec![start];
            let mut q: VecDeque<NodeId> = VecDeque::new();
            q.push_back(start);
            while let Some(u) = q.pop_front() {
                if let Some(nbrs) = stp_adj.get(&u) {
                    for &(v, _, _, _, _) in nbrs {
                        if stp_visited.insert(v) {
                            comp.push(v);
                            q.push_back(v);
                        }
                    }
                }
            }
            comp.sort_by_key(|n| n.0);

            // Root Bridge = lowest (stp_priority, node_id.0)
            let root_id = comp
                .iter()
                .copied()
                .min_by_key(|nid| (self.devices[nid].stp_priority, nid.0))
                .unwrap_or(start);

            for &nid in &comp {
                if let Some(d) = self.devices.get_mut(&nid) {
                    d.stp_is_root = nid == root_id;
                    d.stp_root_bridge = Some(root_id);
                }
            }

            // Deterministic Dijkstra from root_id using link cost `latency_ticks.max(1)`
            let mut dist: BTreeMap<NodeId, u64> = BTreeMap::new();
            let mut parent: BTreeMap<NodeId, (NodeId, PortId, PortId, LinkId, (u16, u64, u64))> =
                BTreeMap::new();
            let mut settled: BTreeSet<NodeId> = BTreeSet::new();
            dist.insert(root_id, 0);

            while settled.len() < comp.len() {
                let next = comp
                    .iter()
                    .copied()
                    .filter(|nid| !settled.contains(nid))
                    .filter_map(|nid| {
                        let d = *dist.get(&nid)?;
                        let p = self.devices[&nid].stp_priority;
                        Some(((d, p, nid.0), nid))
                    })
                    .min_by_key(|(k, _)| *k)
                    .map(|(_, nid)| nid);

                let Some(u) = next else {
                    break;
                };
                settled.insert(u);
                let du = dist[&u];
                let u_prio = self.devices[&u].stp_priority;

                if let Some(nbrs) = stp_adj.get(&u) {
                    for &(v, port_u, port_v, link_id, cost) in nbrs {
                        if settled.contains(&v) {
                            continue;
                        }
                        let cand_d = du.saturating_add(cost);
                        let cand_tie = (u_prio, u.0, link_id.0);
                        let better = match dist.get(&v) {
                            None => true,
                            Some(&cur_d) => {
                                if cand_d < cur_d {
                                    true
                                } else if cand_d == cur_d {
                                    parent
                                        .get(&v)
                                        .is_none_or(|(_, _, _, _, cur_tie)| cand_tie < *cur_tie)
                                } else {
                                    false
                                }
                            }
                        };
                        if better {
                            dist.insert(v, cand_d);
                            parent.insert(v, (u, port_u, port_v, link_id, cand_tie));
                        }
                    }
                }
            }

            let mut tree_links: BTreeSet<LinkId> = BTreeSet::new();
            for (&v, &(u, port_u, port_v, link_id, _)) in &parent {
                tree_links.insert(link_id);
                stp_sw_ports.insert((u, port_u));
                stp_sw_ports.insert((v, port_v));
                if let Some(p) = self.devices.get_mut(&v).and_then(|d| d.port_mut(port_v)) {
                    p.stp_role = PortStpRole::Root;
                }
                if let Some(p) = self.devices.get_mut(&u).and_then(|d| d.port_mut(port_u)) {
                    p.stp_role = PortStpRole::Designated;
                }
            }

            let comp_set: BTreeSet<NodeId> = comp.iter().copied().collect();
            for e in &stp_edges {
                if !comp_set.contains(&e.node_a) || !comp_set.contains(&e.node_b) {
                    continue;
                }
                if tree_links.contains(&e.link_id) {
                    continue;
                }
                stp_sw_ports.insert((e.node_a, e.port_a));
                stp_sw_ports.insert((e.node_b, e.port_b));
                let rank_a = (
                    dist.get(&e.node_a).copied().unwrap_or(u64::MAX),
                    self.devices[&e.node_a].stp_priority,
                    e.node_a.0,
                );
                let rank_b = (
                    dist.get(&e.node_b).copied().unwrap_or(u64::MAX),
                    self.devices[&e.node_b].stp_priority,
                    e.node_b.0,
                );
                let (desg_n, desg_p, blk_n, blk_p) = if rank_a <= rank_b {
                    (e.node_a, e.port_a, e.node_b, e.port_b)
                } else {
                    (e.node_b, e.port_b, e.node_a, e.port_a)
                };
                if let Some(p) = self
                    .devices
                    .get_mut(&desg_n)
                    .and_then(|d| d.port_mut(desg_p))
                {
                    p.stp_role = PortStpRole::Designated;
                }
                if let Some(p) = self.devices.get_mut(&blk_n).and_then(|d| d.port_mut(blk_p)) {
                    p.stp_role = PortStpRole::Blocking;
                }
            }

            // Host/router/connected non-STP-switch ports on STP-enabled switches = Designated
            for &nid in &comp {
                let edge_ports: Vec<PortId> = self.devices[&nid]
                    .ports
                    .iter()
                    .filter(|p| {
                        p.admin_up
                            && !stp_sw_ports.contains(&(nid, p.id))
                            && p.link_id.is_some_and(|lid| self.link_health(lid).is_ok())
                    })
                    .map(|p| p.id)
                    .collect();
                for pid in edge_ports {
                    if let Some(p) = self.devices.get_mut(&nid).and_then(|d| d.port_mut(pid)) {
                        p.stp_role = PortStpRole::Designated;
                    }
                }
            }
        }

        // Step B: Detect any remaining unblocked cycles in the full powered L2 switch graph.
        let active_edges: Vec<SwEdge> = all_sw_edges
            .iter()
            .copied()
            .filter(|e| {
                let a_blk = self
                    .devices
                    .get(&e.node_a)
                    .and_then(|d| d.port(e.port_a))
                    .is_some_and(|p| p.stp_role.is_blocking());
                let b_blk = self
                    .devices
                    .get(&e.node_b)
                    .and_then(|d| d.port(e.port_b))
                    .is_some_and(|p| p.stp_role.is_blocking());
                !a_blk && !b_blk
            })
            .collect();

        let mut full_adj: BTreeMap<NodeId, Vec<(NodeId, LinkId)>> = BTreeMap::new();
        for e in &active_edges {
            full_adj
                .entry(e.node_a)
                .or_default()
                .push((e.node_b, e.link_id));
            full_adj
                .entry(e.node_b)
                .or_default()
                .push((e.node_a, e.link_id));
        }

        let mut seen_comp: BTreeSet<NodeId> = BTreeSet::new();
        for &start in &powered_switches {
            if !seen_comp.insert(start) {
                continue;
            }
            let mut comp_nodes: BTreeSet<NodeId> = BTreeSet::new();
            comp_nodes.insert(start);
            let mut q: VecDeque<NodeId> = VecDeque::new();
            q.push_back(start);
            while let Some(u) = q.pop_front() {
                if let Some(nbrs) = full_adj.get(&u) {
                    for &(v, _) in nbrs {
                        if seen_comp.insert(v) {
                            comp_nodes.insert(v);
                            q.push_back(v);
                        }
                    }
                }
            }

            let comp_edges: Vec<SwEdge> = active_edges
                .iter()
                .copied()
                .filter(|e| comp_nodes.contains(&e.node_a) && comp_nodes.contains(&e.node_b))
                .collect();

            if comp_edges.len() < comp_nodes.len() {
                continue;
            }

            // Edge e = (u, v) belongs to a cycle iff u can still reach v in G \ {e}.
            let mut cycle_links: Vec<LinkId> = Vec::new();
            let mut cycle_nodes_set: BTreeSet<NodeId> = BTreeSet::new();
            for e in &comp_edges {
                let mut vis: BTreeSet<NodeId> = BTreeSet::new();
                let mut bq: VecDeque<NodeId> = VecDeque::new();
                vis.insert(e.node_a);
                bq.push_back(e.node_a);
                let mut reaches = false;
                while let Some(u) = bq.pop_front() {
                    if u == e.node_b {
                        reaches = true;
                        break;
                    }
                    if let Some(nbrs) = full_adj.get(&u) {
                        for &(v, lid) in nbrs {
                            if lid == e.link_id {
                                continue;
                            }
                            if vis.insert(v) {
                                bq.push_back(v);
                            }
                        }
                    }
                }
                if reaches {
                    cycle_links.push(e.link_id);
                    cycle_nodes_set.insert(e.node_a);
                    cycle_nodes_set.insert(e.node_b);
                }
            }

            if !cycle_links.is_empty() {
                cycle_links.sort_by_key(|l| l.0);
                let switch_nodes: Vec<NodeId> = cycle_nodes_set.into_iter().collect();
                let detected_tick = prev_storms
                    .iter()
                    .find(|s| s.switch_nodes == switch_nodes && s.loop_links == cycle_links)
                    .map(|s| s.detected_tick)
                    .unwrap_or(self.current_tick);
                self.active_storm_loops.push(StormLoopInfo {
                    switch_nodes,
                    loop_links: cycle_links,
                    detected_tick,
                });
            }
        }

        // Step C: TCN MAC table flush across affected components when STP blocking state changes.
        let mut changed_switches: BTreeSet<NodeId> = BTreeSet::new();
        let mut stp_port_logs: Vec<(SyslogSeverity, NodeId, String, String)> = Vec::new();
        for dev in self.devices.values() {
            if !dev.kind.is_layer2_switch() {
                continue;
            }
            if prev_root.get(&dev.id).copied().flatten() != dev.stp_root_bridge {
                changed_switches.insert(dev.id);
            }
            for p in &dev.ports {
                let was_blk = prev_blocking.get(&(dev.id, p.id)).copied().unwrap_or(false);
                let now_blk = p.stp_role.is_blocking();
                if was_blk != now_blk {
                    changed_switches.insert(dev.id);
                    if emit_events {
                        if now_blk {
                            stp_port_logs.push((
                                SyslogSeverity::Warn,
                                dev.id,
                                dev.name.clone(),
                                format!("STP blocked port {} (loop prevention)", p.name),
                            ));
                        } else if dev.is_powered() && p.link_id.is_some() {
                            stp_port_logs.push((
                                SyslogSeverity::Info,
                                dev.id,
                                dev.name.clone(),
                                format!(
                                    "STP unblocked port {} (now {})",
                                    p.name,
                                    p.stp_role.short_code()
                                ),
                            ));
                        }
                    }
                }
            }
        }
        if !changed_switches.is_empty() {
            let mut to_flush: BTreeSet<NodeId> = BTreeSet::new();
            let mut q: VecDeque<NodeId> = VecDeque::new();
            for &nid in &changed_switches {
                if to_flush.insert(nid) {
                    q.push_back(nid);
                }
            }
            while let Some(u) = q.pop_front() {
                if let Some(nbrs) = full_adj.get(&u) {
                    for &(v, _) in nbrs {
                        if to_flush.insert(v) {
                            q.push_back(v);
                        }
                    }
                }
            }
            for nid in to_flush {
                if let Some(dev) = self.devices.get_mut(&nid) {
                    dev.mac_table.clear();
                }
            }
        }

        if emit_events {
            for (sev, nid, name, msg) in stp_port_logs {
                self.push_syslog(sev, "STP", name, msg, Some(SyslogTarget::Node(nid)));
            }
            let new_storms: Vec<(Option<NodeId>, String, String)> = self
                .active_storm_loops
                .iter()
                .filter(|s| {
                    !prev_storms
                        .iter()
                        .any(|ps| ps.switch_nodes == s.switch_nodes && ps.loop_links == s.loop_links)
                })
                .map(|s| {
                    let first = s.switch_nodes.first().copied();
                    let src_name = first
                        .and_then(|nid| self.devices.get(&nid))
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| "Switch".into());
                    let msg = self.storm_loop_message(&s.switch_nodes);
                    (first, src_name, msg)
                })
                .collect();
            for (first, src_name, msg) in new_storms {
                self.push_syslog(
                    SyslogSeverity::Critical,
                    "STP",
                    src_name,
                    msg,
                    first.map(SyslogTarget::Node),
                );
            }
        }
    }

    /// Recompute 1-Click OSPF dynamic routes across all powered OSPF-enabled devices,
    /// emitting convergence ripples and `OSPF` learned events whenever a router's table changes.
    pub fn recompute_ospf(&mut self) {
        self.recompute_ospf_internal(true);
    }

    fn recompute_ospf_internal(&mut self, emit_events: bool) {
        let prev_routes: BTreeMap<NodeId, Vec<RouteEntry>> = self
            .devices
            .iter()
            .map(|(&id, d)| (id, d.routing_table.ospf_routes.clone()))
            .collect();

        // Group powered OSPF-enabled devices by area; clear disabled/unpowered devices.
        let mut by_area: BTreeMap<u32, Vec<NodeId>> = BTreeMap::new();
        let all_ids: Vec<NodeId> = self.devices.keys().copied().collect();
        for nid in all_ids {
            let active = self.devices.get(&nid).is_some_and(|d| {
                d.supports_ospf() && d.ospf.enabled && d.is_powered()
            });
            if active {
                let area = self.devices[&nid].ospf.area;
                by_area.entry(area).or_default().push(nid);
            } else if let Some(dev) = self.devices.get_mut(&nid) {
                dev.routing_table.ospf_routes.clear();
            }
        }

        let mut converged: Vec<(NodeId, u32, usize, Vec<Ipv4Addr>)> = Vec::new();

        for (area, routers) in by_area {
            // Build deterministic weighted adjacency map for this area.
            let mut adj: BTreeMap<NodeId, Vec<OspfNeighborEdge>> = BTreeMap::new();
            for &r in &routers {
                adj.insert(r, self.discover_ospf_neighbors(r, area));
            }

            // Collect advertised directly-connected subnets per router (physical + VLAN sub-interfaces).
            let mut router_subnets: BTreeMap<NodeId, Vec<(Ipv4Addr, Ipv4Addr)>> = BTreeMap::new();
            for &r in &routers {
                let mut subs: BTreeSet<(Ipv4Addr, Ipv4Addr)> = BTreeSet::new();
                if let Some(dev) = self.devices.get(&r) {
                    for p in &dev.ports {
                        if !p.admin_up {
                            continue;
                        }
                        if let Some(lid) = p.link_id {
                            if !self.link_health(lid).is_ok() {
                                continue;
                            }
                        }
                        if let (Some(ip), Some(mask)) = (p.ip, p.subnet_mask) {
                            subs.insert((ip.network_addr(mask), mask));
                        }
                        for sub in &p.sub_interfaces {
                            subs.insert((sub.ip.network_addr(sub.subnet_mask), sub.subnet_mask));
                        }
                    }
                }
                router_subnets.insert(r, subs.into_iter().collect());
            }

            for &src in &routers {
                // Deterministic Dijkstra from `src` weighted by cumulative `link.latency_ticks.max(1)`.
                let mut dist: BTreeMap<NodeId, u64> = BTreeMap::new();
                let mut first_hop: BTreeMap<NodeId, (PortId, Ipv4Addr, NodeId)> = BTreeMap::new();
                let mut settled: BTreeSet<NodeId> = BTreeSet::new();
                dist.insert(src, 0);

                while settled.len() < routers.len() {
                    let next = routers
                        .iter()
                        .copied()
                        .filter(|nid| !settled.contains(nid))
                        .filter_map(|nid| Some((*dist.get(&nid)?, nid.0, nid)))
                        .min_by_key(|&(d, id, _)| (d, id))
                        .map(|(_, _, nid)| nid);

                    let Some(u) = next else {
                        break;
                    };
                    settled.insert(u);
                    let du = dist[&u];

                    if let Some(nbrs) = adj.get(&u) {
                        for edge in nbrs {
                            if settled.contains(&edge.to) {
                                continue;
                            }
                            let cand_d = du.saturating_add(edge.cost);
                            let cand_fh = if u == src {
                                (edge.out_port, edge.next_hop, edge.to)
                            } else if let Some(&fh) = first_hop.get(&u) {
                                fh
                            } else {
                                continue;
                            };
                            let better = match dist.get(&edge.to) {
                                None => true,
                                Some(&cur_d) => {
                                    if cand_d < cur_d {
                                        true
                                    } else if cand_d == cur_d {
                                        first_hop.get(&edge.to).is_none_or(|cur_fh| {
                                            (cand_fh.2 .0, cand_fh.0 .0)
                                                < (cur_fh.2 .0, cur_fh.0 .0)
                                        })
                                    } else {
                                        false
                                    }
                                }
                            };
                            if better {
                                dist.insert(edge.to, cand_d);
                                first_hop.insert(edge.to, cand_fh);
                            }
                        }
                    }
                }

                // Exclude `src`'s own directly connected subnets.
                let own_subs: BTreeSet<(Ipv4Addr, Ipv4Addr)> = router_subnets
                    .get(&src)
                    .map(|v| v.iter().copied().collect())
                    .unwrap_or_default();

                // Deduplicate remote subnets by best `(cost, first_hop_node, out_port)`.
                let mut best_for_sub: BTreeMap<
                    (Ipv4Addr, Ipv4Addr),
                    (u64, NodeId, PortId, Ipv4Addr),
                > = BTreeMap::new();

                for (&dst, &cost) in &dist {
                    if dst == src {
                        continue;
                    }
                    let Some(&(out_port, next_hop, fh_node)) = first_hop.get(&dst) else {
                        continue;
                    };
                    if let Some(dst_subs) = router_subnets.get(&dst) {
                        for &(net, mask) in dst_subs {
                            if own_subs.contains(&(net, mask)) {
                                continue;
                            }
                            let cand = (cost, fh_node, out_port, next_hop);
                            let better = best_for_sub.get(&(net, mask)).is_none_or(|cur| {
                                (cand.0, cand.1 .0, cand.2 .0) < (cur.0, cur.1 .0, cur.2 .0)
                            });
                            if better {
                                best_for_sub.insert((net, mask), cand);
                            }
                        }
                    }
                }

                let mut new_routes: Vec<RouteEntry> = best_for_sub
                    .into_iter()
                    .map(|((net, mask), (cost, _, out_port, next_hop))| RouteEntry {
                        destination: net,
                        mask,
                        next_hop: Some(next_hop),
                        out_port: Some(out_port),
                        metric: cost.min(u32::MAX as u64) as u32,
                        origin: RouteOrigin::Ospf,
                    })
                    .collect();
                new_routes.sort_by_key(|r| (r.destination, r.mask.mask_prefix_len(), r.metric));

                let old_routes = prev_routes.get(&src);
                let changed = old_routes.is_none_or(|old| *old != new_routes);
                let mut stale_next_hops: Vec<Ipv4Addr> = Vec::new();
                if changed {
                    if let Some(old) = old_routes {
                        for r in old {
                            if let Some(nh) = r.next_hop {
                                stale_next_hops.push(nh);
                            }
                        }
                    }
                    for r in &new_routes {
                        if let Some(nh) = r.next_hop {
                            stale_next_hops.push(nh);
                        }
                    }
                }
                let count = new_routes.len();
                if let Some(dev) = self.devices.get_mut(&src) {
                    dev.routing_table.ospf_routes = new_routes;
                    if changed {
                        for nh in &stale_next_hops {
                            dev.arp_cache.entries.remove(nh);
                        }
                    }
                }
                if changed {
                    converged.push((src, area, count, stale_next_hops));
                }
            }
        }

        if emit_events {
            for (router_id, area, route_count, _) in converged {
                let (router_name, router_ip) = self
                    .devices
                    .get(&router_id)
                    .map(|d| {
                        (
                            d.name.clone(),
                            d.primary_ip()
                                .map(|ip| ip.to_string())
                                .unwrap_or_else(|| "0.0.0.0".into()),
                        )
                    })
                    .unwrap_or_else(|| (format!("Node#{}", router_id.0), "0.0.0.0".into()));
                let msg = format!("OSPF area {area} converged ({route_count} dynamic route(s))");
                self.push_ripple(router_id, PacketVisualKind::Ospf);
                self.emit_event(
                    &router_ip,
                    "224.0.0.5",
                    "OSPF",
                    router_id,
                    "ospf0",
                    SimAction::Learned,
                    &msg,
                    PacketVisualKind::Ospf,
                );
                self.push_syslog(
                    SyslogSeverity::Info,
                    "OSPF",
                    router_name,
                    msg,
                    Some(SyslogTarget::Node(router_id)),
                );
            }
        }
    }

    fn match_ospf_peering(
        port_u: &Port,
        peer_dev: &Device,
        peer_port: &Port,
        cur_vlan: Option<u16>,
    ) -> Option<(Ipv4Addr, Option<u16>)> {
        if let Some(vid) = cur_vlan {
            if let (Some(su), Some(sv)) = (port_u.sub_interface(vid), peer_port.sub_interface(vid)) {
                if su.ip.in_same_subnet(sv.ip, su.subnet_mask)
                    || sv.ip.in_same_subnet(su.ip, sv.subnet_mask)
                {
                    return Some((sv.ip, Some(vid)));
                }
            }
            if let (Some(su), Some(v_ip), Some(v_mask)) =
                (port_u.sub_interface(vid), peer_port.ip, peer_port.subnet_mask)
            {
                if su.ip.in_same_subnet(v_ip, su.subnet_mask)
                    || v_ip.in_same_subnet(su.ip, v_mask)
                {
                    return Some((v_ip, Some(vid)));
                }
            }
            if let (Some(u_ip), Some(u_mask), Some(sv)) =
                (port_u.ip, port_u.subnet_mask, peer_port.sub_interface(vid))
            {
                if u_ip.in_same_subnet(sv.ip, u_mask) || sv.ip.in_same_subnet(u_ip, sv.subnet_mask)
                {
                    return Some((sv.ip, None));
                }
            }
            if let (Some(u_ip), Some(u_mask), Some(v_ip), Some(v_mask)) = (
                port_u.ip,
                port_u.subnet_mask,
                peer_port.ip,
                peer_port.subnet_mask,
            ) {
                if u_ip.in_same_subnet(v_ip, u_mask) || v_ip.in_same_subnet(u_ip, v_mask) {
                    return Some((v_ip, None));
                }
            }
            if port_u.ip.is_none() || peer_port.ip.is_none() {
                if let Some(sv) = peer_port.sub_interface(vid) {
                    let tag = port_u.sub_interface(vid).map(|_| vid);
                    return Some((sv.ip, tag));
                }
                if let Some(nh) = peer_port.ip.or_else(|| peer_dev.primary_ip()) {
                    return Some((nh, None));
                }
            }
            return None;
        }

        // Direct link or Trunk path
        if let (Some(u_ip), Some(u_mask), Some(v_ip), Some(v_mask)) = (
            port_u.ip,
            port_u.subnet_mask,
            peer_port.ip,
            peer_port.subnet_mask,
        ) {
            if u_ip.in_same_subnet(v_ip, u_mask) || v_ip.in_same_subnet(u_ip, v_mask) {
                return Some((v_ip, None));
            }
        }
        for su in &port_u.sub_interfaces {
            if let Some(sv) = peer_port.sub_interface(su.vlan_id) {
                if su.ip.in_same_subnet(sv.ip, su.subnet_mask)
                    || sv.ip.in_same_subnet(su.ip, sv.subnet_mask)
                {
                    return Some((sv.ip, Some(su.vlan_id)));
                }
            }
        }
        if port_u.ip.is_none() || peer_port.ip.is_none() {
            if let Some(nh) = peer_port.ip.or_else(|| peer_dev.primary_ip()) {
                return Some((nh, None));
            }
        }
        None
    }

    fn discover_ospf_neighbors(&self, src: NodeId, area: u32) -> Vec<OspfNeighborEdge> {
        let Some(src_dev) = self.devices.get(&src) else {
            return Vec::new();
        };
        if !src_dev.is_powered() || !src_dev.supports_ospf() || !src_dev.ospf.enabled {
            return Vec::new();
        }

        let mut edges: Vec<OspfNeighborEdge> = Vec::new();
        for port_u in &src_dev.ports {
            if !port_u.admin_up || port_u.stp_role.is_blocking() {
                continue;
            }
            let Some(first_lid) = port_u.link_id else {
                continue;
            };
            if !self.link_health(first_lid).is_ok() {
                continue;
            }
            let Some(first_link) = self.links.get(&first_lid) else {
                continue;
            };
            let Some((first_nid, first_pid)) = first_link.other_end(src, port_u.id) else {
                continue;
            };
            let first_cost = first_link.latency_ticks.max(1);

            let init_vlans: Vec<Option<u16>> = self
                .devices
                .get(&first_nid)
                .and_then(|d| {
                    if d.kind.is_layer2_switch() {
                        match &d.port(first_pid)?.vlan_mode {
                            PortVlanMode::Access(v) => Some(vec![Some(*v)]),
                            PortVlanMode::Trunk { allowed, .. } if allowed.is_empty() => {
                                Some(vec![None])
                            }
                            PortVlanMode::Trunk { allowed, .. } => {
                                Some(allowed.iter().copied().map(Some).collect())
                            }
                        }
                    } else {
                        Some(vec![None])
                    }
                })
                .unwrap_or_else(|| vec![None]);

            let mut best_cost: BTreeMap<(NodeId, PortId, Option<u16>), u64> = BTreeMap::new();
            let mut settled: BTreeSet<(NodeId, PortId, Option<u16>)> = BTreeSet::new();
            for v in init_vlans {
                best_cost.insert((first_nid, first_pid, v), first_cost);
            }

            let mut found_peers: BTreeMap<NodeId, OspfNeighborEdge> = BTreeMap::new();

            while let Some((&state, &cost)) = best_cost
                .iter()
                .filter(|(k, _)| !settled.contains(*k))
                .min_by_key(|&(k, &c)| (c, k.0 .0, k.1 .0, k.2))
            {
                settled.insert(state);
                let (cur_nid, cur_in_pid, cur_vlan) = state;
                if cur_nid == src {
                    continue;
                }
                let Some(cur_dev) = self.devices.get(&cur_nid) else {
                    continue;
                };
                if !cur_dev.is_powered() {
                    continue;
                }
                let Some(cur_port) = cur_dev.port(cur_in_pid) else {
                    continue;
                };
                if !cur_port.admin_up || cur_port.stp_role.is_blocking() {
                    continue;
                }

                if cur_dev.supports_ospf() && cur_dev.ospf.enabled && cur_dev.ospf.area == area {
                    if let Some((next_hop, vlan_tag)) =
                        Self::match_ospf_peering(port_u, cur_dev, cur_port, cur_vlan)
                    {
                        let cand = OspfNeighborEdge {
                            to: cur_nid,
                            out_port: port_u.id,
                            peer_port: cur_in_pid,
                            next_hop,
                            cost,
                            vlan_tag,
                        };
                        let better = found_peers.get(&cur_nid).is_none_or(|e| {
                            (cand.cost, cand.peer_port.0) < (e.cost, e.peer_port.0)
                        });
                        if better {
                            found_peers.insert(cur_nid, cand);
                        }
                    }
                    continue;
                }

                if cur_dev.kind.is_layer2_switch() {
                    for out_p in &cur_dev.ports {
                        if out_p.id == cur_in_pid || !out_p.admin_up || out_p.stp_role.is_blocking()
                        {
                            continue;
                        }
                        let egress_vlans: Vec<Option<u16>> = match (cur_vlan, &out_p.vlan_mode) {
                            (Some(v), _) => {
                                if !out_p.vlan_mode.allows_vlan(v) {
                                    continue;
                                }
                                vec![Some(v)]
                            }
                            (None, PortVlanMode::Access(v)) => {
                                if !cur_port.vlan_mode.allows_vlan(*v) {
                                    continue;
                                }
                                vec![Some(*v)]
                            }
                            (None, PortVlanMode::Trunk { allowed, .. }) => {
                                if allowed.is_empty() {
                                    vec![None]
                                } else {
                                    let matching: Vec<Option<u16>> = allowed
                                        .iter()
                                        .copied()
                                        .filter(|&v| cur_port.vlan_mode.allows_vlan(v))
                                        .map(Some)
                                        .collect();
                                    if matching.is_empty() {
                                        continue;
                                    }
                                    matching
                                }
                            }
                        };
                        let Some(lid) = out_p.link_id else {
                            continue;
                        };
                        if !self.link_health(lid).is_ok() {
                            continue;
                        }
                        let Some(link) = self.links.get(&lid) else {
                            continue;
                        };
                        let Some((next_nid, next_pid)) = link.other_end(cur_nid, out_p.id) else {
                            continue;
                        };
                        if next_nid == src {
                            continue;
                        }
                        let Some(next_dev) = self.devices.get(&next_nid) else {
                            continue;
                        };
                        let Some(next_port) = next_dev.port(next_pid) else {
                            continue;
                        };
                        if !next_dev.is_powered()
                            || !next_port.admin_up
                            || next_port.stp_role.is_blocking()
                        {
                            continue;
                        }
                        let cand_cost = cost.saturating_add(link.latency_ticks.max(1));
                        for ev in egress_vlans {
                            let next_vlans: Vec<Option<u16>> = if next_dev.kind.is_layer2_switch() {
                                match (&next_port.vlan_mode, ev) {
                                    (PortVlanMode::Access(v), Some(cv)) if *v != cv => continue,
                                    (PortVlanMode::Access(v), _) => vec![Some(*v)],
                                    (PortVlanMode::Trunk { .. }, Some(cv)) => {
                                        if !next_port.vlan_mode.allows_vlan(cv) {
                                            continue;
                                        }
                                        vec![Some(cv)]
                                    }
                                    (PortVlanMode::Trunk { allowed, .. }, None) => {
                                        if allowed.is_empty() {
                                            vec![None]
                                        } else {
                                            allowed.iter().copied().map(Some).collect()
                                        }
                                    }
                                }
                            } else {
                                vec![ev]
                            };
                            for nv in next_vlans {
                                let next_state = (next_nid, next_pid, nv);
                                if settled.contains(&next_state) {
                                    continue;
                                }
                                if best_cost
                                    .get(&next_state)
                                    .is_none_or(|&prev| cand_cost < prev)
                                {
                                    best_cost.insert(next_state, cand_cost);
                                }
                            }
                        }
                    }
                }
            }

            edges.extend(found_peers.into_values());
        }

        edges.sort_by_key(|e| (e.cost, e.to.0, e.out_port.0, e.peer_port.0));
        edges
    }

    /// Emit subtle periodic `OSPF-HELLO` frames across up links between adjacent same-area OSPF routers.
    fn tick_ospf_hellos(&mut self) {
        if self.in_flight.len() >= 48 {
            return;
        }
        let now = self.current_tick;
        let ospf_routers: Vec<(NodeId, u32, Ipv4Addr)> = self
            .devices
            .values()
            .filter(|d| d.supports_ospf() && d.ospf.enabled && d.is_powered())
            .filter(|d| {
                (now.wrapping_add(d.id.0.wrapping_mul(13))) % OSPF_HELLO_INTERVAL_TICKS == 0
            })
            .map(|d| (d.id, d.ospf.area, d.primary_ip().unwrap_or(Ipv4Addr::UNSPECIFIED)))
            .collect();

        for (router_id, area, router_ip) in ospf_routers {
            let neighbors = self.discover_ospf_neighbors(router_id, area);
            let mut sent_ports: BTreeSet<PortId> = BTreeSet::new();
            for edge in neighbors {
                if !sent_ports.insert(edge.out_port) {
                    continue;
                }
                let Some((src_mac, link_id)) = self
                    .devices
                    .get(&router_id)
                    .and_then(|d| d.port(edge.out_port))
                    .and_then(|p| Some((p.mac, p.link_id?)))
                else {
                    continue;
                };
                // Skip if the link already has frames in flight so hellos never congest data traffic.
                if self
                    .in_flight
                    .iter()
                    .any(|f| f.link_id == link_id && f.from_node == router_id)
                {
                    continue;
                }
                let Some(dst_mac) = self
                    .devices
                    .get(&edge.to)
                    .and_then(|d| d.port(edge.peer_port))
                    .map(|p| p.mac)
                else {
                    continue;
                };
                let frame = EthernetFrame {
                    id: self.alloc_packet_id(),
                    src_mac,
                    dst_mac,
                    vlan_tag: edge.vlan_tag,
                    encrypted: false,
                    ethertype: EtherType::Ipv4,
                    payload: L2Payload::Ipv4(Ipv4Packet {
                        src_ip: router_ip,
                        dst_ip: Ipv4Addr::new(224, 0, 0, 5),
                        ttl: 1,
                        protocol: IpProtocol::Ospf,
                        payload: L3Payload::Ospf(OspfPacket {
                            area,
                            router_id: router_ip,
                            origin_node: router_id,
                        }),
                    }),
                };
                let _ = self.enqueue_frame_on_port(router_id, edge.out_port, frame);
            }
        }
    }

    /// Clear any automation-forced Backup WAN override on `node_id` and immediately recompute WAN failover & VPN paths.
    pub fn clear_forced_wan_backup(&mut self, node_id: NodeId) {
        if self.forced_wan_backup.remove(&node_id).is_some() {
            self.recompute_wan_failover_internal(true);
            self.recompute_vpn_tunnels_internal(true);
        }
    }

    /// Recompute Primary / Backup WAN Failover state across all supported devices,
    /// emitting `WAN-FO` or `BGP-WAN` transition events when the active path changes.
    pub fn recompute_wan_failover(&mut self) {
        self.recompute_wan_failover_internal(true);
    }

    fn recompute_wan_failover_internal(&mut self, emit_events: bool) {
        // Drop forced backup overrides for deleted devices or devices whose WAN failover was removed
        self.forced_wan_backup.retain(|&nid, _| {
            self.devices
                .get(&nid)
                .is_some_and(|d| d.supports_wan_failover() && d.wan_failover.is_some())
        });

        let candidates: Vec<(NodeId, Option<PortId>, Option<PortId>, Option<u32>, WanActivePath, bool)> = self
            .devices
            .values()
            .filter(|d| d.supports_wan_failover())
            .filter_map(|d| {
                let wf = d.wan_failover.as_ref()?;
                Some((
                    d.id,
                    wf.primary_port,
                    wf.backup_port,
                    wf.optional_bgp_asn,
                    wf.active_path,
                    d.is_powered(),
                ))
            })
            .collect();

        let mut transitions: Vec<(NodeId, Option<PortId>, Option<u32>, WanActivePath, WanActivePath)> =
            Vec::new();

        for (nid, primary_port, backup_port, optional_bgp_asn, old_path, powered) in candidates {
            if primary_port.is_none() && backup_port.is_none() {
                self.forced_wan_backup.remove(&nid);
                if let Some(wf) = self
                    .devices
                    .get_mut(&nid)
                    .and_then(|d| d.wan_failover.as_mut())
                {
                    wf.active_path = WanActivePath::Down;
                }
                continue;
            }

            let primary_up = powered
                && primary_port.is_some_and(|p| self.wan_port_reaches_upstream(nid, p));
            let backup_ok = powered
                && backup_port.is_some_and(|p| self.wan_port_reaches_upstream(nid, p));

            // Automatically clear automation-forced Backup WAN if user reconfigures WAN ports
            // or bounces/re-enables the Primary WAN link.
            let mut clear_forced = false;
            if let Some(state) = self.forced_wan_backup.get_mut(&nid) {
                if state.primary_port != primary_port
                    || state.backup_port != backup_port
                    || backup_port.is_none()
                {
                    clear_forced = true;
                } else if !primary_up {
                    state.primary_seen_down = true;
                } else if state.primary_seen_down {
                    clear_forced = true;
                }
            }
            if clear_forced {
                self.forced_wan_backup.remove(&nid);
            }

            let forced_backup = self.forced_wan_backup.contains_key(&nid);
            let new_path = if forced_backup {
                if backup_ok {
                    WanActivePath::Backup
                } else if primary_up {
                    WanActivePath::Primary
                } else {
                    WanActivePath::Down
                }
            } else if primary_up {
                WanActivePath::Primary
            } else if backup_ok {
                WanActivePath::Backup
            } else {
                WanActivePath::Down
            };

            if new_path != old_path {
                if let Some(dev) = self.devices.get_mut(&nid) {
                    if let Some(wf) = &mut dev.wan_failover {
                        wf.active_path = new_path;
                    }
                    // Evict stale next-hop ARP entries so failover immediately resolves the new upstream port MAC.
                    dev.arp_cache.clear();
                }
                let active_port = match new_path {
                    WanActivePath::Primary => primary_port,
                    WanActivePath::Backup => backup_port,
                    WanActivePath::Down => None,
                };
                transitions.push((nid, active_port, optional_bgp_asn, old_path, new_path));
            }
        }

        if !transitions.is_empty() {
            // Prune Cloud return routes whose port/link/peer is no longer healthy.
            let stale_cloud_keys: Vec<(NodeId, Ipv4Addr)> = self
                .cloud_return_routes
                .iter()
                .filter_map(|(&(cid, ip), &(cport, _, _, _))| {
                    let ok = self
                        .devices
                        .get(&cid)
                        .and_then(|d| d.port(cport))
                        .is_some_and(|p| {
                            p.admin_up
                                && p.link_id.is_some_and(|lid| {
                                    self.link_health(lid).is_ok()
                                        && self
                                            .links
                                            .get(&lid)
                                            .and_then(|l| l.other_end(cid, cport))
                                            .and_then(|(peer_nid, peer_pid)| {
                                                let peer = self.devices.get(&peer_nid)?;
                                                Some(
                                                    peer.is_powered()
                                                        && peer
                                                            .port(peer_pid)
                                                            .is_some_and(|pp| pp.admin_up),
                                                )
                                            })
                                            .unwrap_or(false)
                                })
                        });
                    if ok {
                        None
                    } else {
                        Some((cid, ip))
                    }
                })
                .collect();
            for key in stale_cloud_keys {
                self.cloud_return_routes.remove(&key);
            }
        }

        if emit_events {
            for (nid, active_port, bgp_asn, old_path, new_path) in transitions {
                let port_name = active_port
                    .and_then(|pid| self.devices.get(&nid).and_then(|d| d.port(pid)))
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "wan".into());
                let src_ip = self
                    .devices
                    .get(&nid)
                    .and_then(|d| {
                        active_port
                            .and_then(|pid| d.port(pid).and_then(|p| p.ip))
                            .or_else(|| d.primary_ip())
                    })
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "0.0.0.0".into());
                let proto = if bgp_asn.is_some() {
                    "BGP-WAN"
                } else {
                    "WAN-FO"
                };
                let reason = match bgp_asn {
                    Some(asn) => format!(
                        "BGP AS{asn} WAN failover: {} -> {} ({port_name})",
                        old_path.label(),
                        new_path.label()
                    ),
                    None => format!(
                        "WAN failover: {} -> {} ({port_name})",
                        old_path.label(),
                        new_path.label()
                    ),
                };
                let (action, visual) = if new_path == WanActivePath::Down {
                    (SimAction::Dropped, PacketVisualKind::ErrorOrDrop)
                } else {
                    (SimAction::Learned, PacketVisualKind::Service)
                };
                self.emit_event(
                    &src_ip,
                    "0.0.0.0/0",
                    proto,
                    nid,
                    &port_name,
                    action,
                    &reason,
                    visual,
                );
                self.push_ripple(nid, visual);
                let dev_name = self
                    .devices
                    .get(&nid)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| format!("Node#{}", nid.0));
                let severity = match new_path {
                    WanActivePath::Down => SyslogSeverity::Critical,
                    WanActivePath::Backup => SyslogSeverity::Warn,
                    WanActivePath::Primary => SyslogSeverity::Info,
                };
                self.push_syslog(
                    severity,
                    "LINK",
                    dev_name,
                    reason,
                    Some(SyslogTarget::Node(nid)),
                );
            }
        }
    }

    fn is_wan_transit_kind(kind: NodeKind) -> bool {
        kind.is_wan_modem() || kind.is_layer2_switch() || kind == NodeKind::DdosWaf
    }

    /// Check whether `port_id` on `node_id` has a healthy, powered path through any WAN bridge/modem
    /// (`CableModem`, `CmtsDslam`, `CellularModem`, `SatelliteTerminal`, `MediaConverter`, `PatchPanel`,
    /// `Switch`, `DdosWaf`) reaching a powered `Cloud` or upstream L3 peer.
    fn wan_port_reaches_upstream(&self, node_id: NodeId, port_id: PortId) -> bool {
        let Some(dev) = self.devices.get(&node_id) else {
            return false;
        };
        if !dev.is_powered() {
            return false;
        }
        let Some(port) = dev.port(port_id) else {
            return false;
        };
        if !port.admin_up || port.stp_role.is_blocking() {
            return false;
        }
        let Some(lid) = port.link_id else {
            return false;
        };
        if !self.link_health(lid).is_ok() {
            return false;
        }
        let Some(link) = self.links.get(&lid) else {
            return false;
        };
        let Some((first_nid, first_pid)) = link.other_end(node_id, port_id) else {
            return false;
        };

        let mut visited: BTreeSet<NodeId> = BTreeSet::new();
        let mut queue: VecDeque<(NodeId, PortId)> = VecDeque::new();
        visited.insert(node_id);
        visited.insert(first_nid);
        queue.push_back((first_nid, first_pid));

        while let Some((cur, in_pid)) = queue.pop_front() {
            let Some(cdev) = self.devices.get(&cur) else {
                continue;
            };
            if !cdev.is_powered() {
                continue;
            }
            let Some(in_port) = cdev.port(in_pid) else {
                continue;
            };
            if !in_port.admin_up || in_port.stp_role.is_blocking() {
                continue;
            }

            if cdev.kind == NodeKind::Cloud || cdev.supports_wan_failover() {
                return true;
            }

            if Self::is_wan_transit_kind(cdev.kind) {
                for p in &cdev.ports {
                    if p.id == in_pid || !p.admin_up || p.stp_role.is_blocking() {
                        continue;
                    }
                    let Some(plid) = p.link_id else {
                        continue;
                    };
                    if !self.link_health(plid).is_ok() {
                        continue;
                    }
                    let Some(plink) = self.links.get(&plid) else {
                        continue;
                    };
                    let Some((next_nid, next_pid)) = plink.other_end(cur, p.id) else {
                        continue;
                    };
                    if visited.insert(next_nid) {
                        queue.push_back((next_nid, next_pid));
                    }
                }
            }
        }
        false
    }

    /// Create a Site-to-Site encrypted VPN tunnel between `node_a` and `node_b`,
    /// auto-discovering each router's private/LAN subnets (excluding WAN/Cloud-facing links).
    pub fn add_vpn_tunnel(
        &mut self,
        node_a: NodeId,
        node_b: NodeId,
        name: Option<String>,
    ) -> Result<VpnTunnelId, String> {
        if node_a == node_b {
            return Err("Cannot create a VPN tunnel from a device to itself".into());
        }
        let name_a = {
            let da = self
                .devices
                .get(&node_a)
                .ok_or_else(|| "Source VPN device not found".to_string())?;
            if !da.supports_vpn() {
                return Err(format!(
                    "{} does not support Site-to-Site VPN (use Router, Firewall, or Modular Core Switch)",
                    da.name
                ));
            }
            da.name.clone()
        };
        let name_b = {
            let db = self
                .devices
                .get(&node_b)
                .ok_or_else(|| "Peer VPN device not found".to_string())?;
            if !db.supports_vpn() {
                return Err(format!(
                    "{} does not support Site-to-Site VPN (use Router, Firewall, or Modular Core Switch)",
                    db.name
                ));
            }
            db.name.clone()
        };

        let duplicate = self.vpn_tunnels.values().any(|t| {
            (t.node_a == node_a && t.node_b == node_b) || (t.node_a == node_b && t.node_b == node_a)
        });
        if duplicate {
            return Err(format!(
                "A VPN tunnel between {name_a} and {name_b} already exists"
            ));
        }

        let subnets_a = self.discover_vpn_lan_subnets(node_a);
        let subnets_b = self.discover_vpn_lan_subnets(node_b);

        let id = VpnTunnelId(self.next_vpn_tunnel_id);
        self.next_vpn_tunnel_id += 1;
        let tunnel = VpnTunnel {
            id,
            name: name.unwrap_or_else(|| format!("{name_a} <-> {name_b}")),
            node_a,
            node_b,
            subnets_a,
            subnets_b,
            enabled: true,
            active: false,
        };
        self.vpn_tunnels.insert(id, tunnel);
        self.recompute_vpn_tunnels();
        Ok(id)
    }

    /// Remove a Site-to-Site VPN tunnel and immediately recompute VPN routes.
    pub fn remove_vpn_tunnel(&mut self, id: VpnTunnelId) {
        if self.vpn_tunnels.remove(&id).is_some() {
            self.recompute_vpn_tunnels();
        }
    }

    /// Recompute active status and symmetric `RouteOrigin::Vpn` routes for all Site-to-Site VPN tunnels.
    pub fn recompute_vpn_tunnels(&mut self) {
        self.recompute_vpn_tunnels_internal(true);
    }

    fn recompute_vpn_tunnels_internal(&mut self, emit_events: bool) {
        for dev in self.devices.values_mut() {
            dev.routing_table.vpn_routes.clear();
        }

        let tunnel_ids: Vec<VpnTunnelId> = self.vpn_tunnels.keys().copied().collect();
        let mut status_changes: Vec<(VpnTunnelId, NodeId, NodeId, bool)> = Vec::new();
        let mut new_vpn_routes: BTreeMap<NodeId, Vec<RouteEntry>> = BTreeMap::new();

        for tid in tunnel_ids {
            let Some((node_a, node_b, enabled, was_active, subs_a_cfg, subs_b_cfg)) =
                self.vpn_tunnels.get(&tid).map(|t| {
                    (
                        t.node_a,
                        t.node_b,
                        t.enabled,
                        t.active,
                        t.subnets_a.clone(),
                        t.subnets_b.clone(),
                    )
                })
            else {
                continue;
            };

            let both_ready = enabled
                && self
                    .devices
                    .get(&node_a)
                    .is_some_and(|d| d.supports_vpn() && d.is_powered())
                && self
                    .devices
                    .get(&node_b)
                    .is_some_and(|d| d.supports_vpn() && d.is_powered());

            let path_ab = if both_ready {
                self.next_vpn_underlay_hop(node_a, node_b)
            } else {
                None
            };
            let path_ba = if both_ready && path_ab.is_some() {
                self.next_vpn_underlay_hop(node_b, node_a)
            } else {
                None
            };

            let is_active = path_ab.is_some() && path_ba.is_some();
            if let Some(t) = self.vpn_tunnels.get_mut(&tid) {
                t.active = is_active;
            }

            if is_active {
                let (out_a, hop_a_node, hop_a_port) = path_ab.unwrap();
                let (out_b, hop_b_node, hop_b_port) = path_ba.unwrap();

                let eff_a = if subs_a_cfg.is_empty() {
                    self.discover_vpn_lan_subnets(node_a)
                } else {
                    subs_a_cfg
                };
                let eff_b = if subs_b_cfg.is_empty() {
                    self.discover_vpn_lan_subnets(node_b)
                } else {
                    subs_b_cfg
                };

                let next_hop_a = self.vpn_hop_display_ip(hop_a_node, hop_a_port, node_b);
                let next_hop_b = self.vpn_hop_display_ip(hop_b_node, hop_b_port, node_a);

                let own_a = self.directly_connected_subnets(node_a);
                let own_b = self.directly_connected_subnets(node_b);

                for sub in &eff_b {
                    if own_a.contains(&(sub.network, sub.mask)) {
                        continue;
                    }
                    new_vpn_routes.entry(node_a).or_default().push(RouteEntry {
                        destination: sub.network,
                        mask: sub.mask,
                        next_hop: next_hop_a,
                        out_port: Some(out_a),
                        metric: 1,
                        origin: RouteOrigin::Vpn,
                    });
                }

                for sub in &eff_a {
                    if own_b.contains(&(sub.network, sub.mask)) {
                        continue;
                    }
                    new_vpn_routes.entry(node_b).or_default().push(RouteEntry {
                        destination: sub.network,
                        mask: sub.mask,
                        next_hop: next_hop_b,
                        out_port: Some(out_b),
                        metric: 1,
                        origin: RouteOrigin::Vpn,
                    });
                }
            }

            if is_active != was_active {
                status_changes.push((tid, node_a, node_b, is_active));
            }
        }

        for (nid, mut routes) in new_vpn_routes {
            routes.sort_by_key(|r| (r.destination, r.mask.mask_prefix_len()));
            routes.dedup_by(|a, b| a.destination == b.destination && a.mask == b.mask);
            if let Some(dev) = self.devices.get_mut(&nid) {
                dev.routing_table.vpn_routes = routes;
            }
        }

        if emit_events {
            for (tid, node_a, node_b, is_active) in status_changes {
                let name_a = self
                    .devices
                    .get(&node_a)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| format!("Node#{}", node_a.0));
                let name_b = self
                    .devices
                    .get(&node_b)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| format!("Node#{}", node_b.0));
                let ip_a = self
                    .devices
                    .get(&node_a)
                    .and_then(|d| d.primary_ip())
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "0.0.0.0".into());
                let ip_b = self
                    .devices
                    .get(&node_b)
                    .and_then(|d| d.primary_ip())
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "0.0.0.0".into());
                if is_active {
                    self.emit_event(
                        &ip_a,
                        &ip_b,
                        "VPN-ENC",
                        node_a,
                        "vpn0",
                        SimAction::Learned,
                        &format!("Site-to-Site VPN {tid} UP ({name_a} <-> {name_b})"),
                        PacketVisualKind::Vpn,
                    );
                    self.push_ripple(node_a, PacketVisualKind::Vpn);
                    self.push_ripple(node_b, PacketVisualKind::Vpn);
                } else {
                    self.emit_event(
                        &ip_a,
                        &ip_b,
                        "VPN-ENC",
                        node_a,
                        "vpn0",
                        SimAction::Dropped,
                        &format!("Site-to-Site VPN {tid} DOWN ({name_a} <-> {name_b})"),
                        PacketVisualKind::ErrorOrDrop,
                    );
                }
            }
        }
    }

    fn directly_connected_subnets(&self, node_id: NodeId) -> BTreeSet<(Ipv4Addr, Ipv4Addr)> {
        let mut set = BTreeSet::new();
        if let Some(dev) = self.devices.get(&node_id) {
            for p in &dev.ports {
                if !p.admin_up {
                    continue;
                }
                if let (Some(ip), Some(mask)) = (p.ip, p.subnet_mask) {
                    set.insert((ip.network_addr(mask), mask));
                }
                for sub in &p.sub_interfaces {
                    set.insert((sub.ip.network_addr(sub.subnet_mask), sub.subnet_mask));
                }
            }
        }
        set
    }

    fn vpn_hop_display_ip(
        &self,
        hop_node: NodeId,
        hop_port: PortId,
        peer_endpoint: NodeId,
    ) -> Option<Ipv4Addr> {
        self.devices
            .get(&hop_node)
            .and_then(|d| d.port(hop_port).and_then(|p| p.ip).or_else(|| d.primary_ip()))
            .or_else(|| self.devices.get(&peer_endpoint).and_then(|d| d.primary_ip()))
    }

    fn is_wan_facing_port(&self, node_id: NodeId, port: &Port) -> bool {
        let Some(dev) = self.devices.get(&node_id) else {
            return false;
        };
        if dev.firewall.wan_port == Some(port.id) {
            return true;
        }
        if let Some(wf) = &dev.wan_failover {
            if wf.primary_port == Some(port.id) || wf.backup_port == Some(port.id) {
                return true;
            }
        }
        if port.name.starts_with("wan") {
            return true;
        }
        if let Some(lid) = port.link_id {
            if let Some(link) = self.links.get(&lid) {
                if link.color == CableColor::Red {
                    return true;
                }
                if let Some((other_nid, _)) = link.other_end(node_id, port.id) {
                    if let Some(other_dev) = self.devices.get(&other_nid) {
                        if other_dev.kind == NodeKind::Cloud
                            || other_dev.kind.is_wan_modem()
                            || other_dev.kind == NodeKind::DdosWaf
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// Auto-discover private/LAN subnets on `node_id` (excluding WAN/Cloud-facing link subnets).
    fn discover_vpn_lan_subnets(&self, node_id: NodeId) -> Vec<SubnetCidr> {
        let Some(dev) = self.devices.get(&node_id) else {
            return Vec::new();
        };
        let mut lan_subs: BTreeSet<SubnetCidr> = BTreeSet::new();
        let mut all_subs: BTreeSet<SubnetCidr> = BTreeSet::new();

        for p in &dev.ports {
            if !p.admin_up {
                continue;
            }
            let is_wan = self.is_wan_facing_port(node_id, p);
            if let (Some(ip), Some(mask)) = (p.ip, p.subnet_mask) {
                let cidr = SubnetCidr::new(ip, mask);
                all_subs.insert(cidr);
                if !is_wan {
                    lan_subs.insert(cidr);
                }
            }
            for sub in &p.sub_interfaces {
                let cidr = SubnetCidr::new(sub.ip, sub.subnet_mask);
                all_subs.insert(cidr);
                if !is_wan {
                    lan_subs.insert(cidr);
                }
            }
        }

        if !lan_subs.is_empty() {
            lan_subs.into_iter().collect()
        } else {
            all_subs.into_iter().collect()
        }
    }

    fn effective_vpn_subnets(&self, tunnel: &VpnTunnel, is_side_a: bool) -> Vec<SubnetCidr> {
        let cfg = if is_side_a {
            &tunnel.subnets_a
        } else {
            &tunnel.subnets_b
        };
        if !cfg.is_empty() {
            cfg.clone()
        } else {
            let nid = if is_side_a {
                tunnel.node_a
            } else {
                tunnel.node_b
            };
            self.discover_vpn_lan_subnets(nid)
        }
    }

    /// Find lowest-latency healthy powered underlay path from `src` to `dst` across Cloud,
    /// WAN modems, L2 switches, WAFs, or transit routers.
    fn find_vpn_underlay_path(
        &self,
        src: NodeId,
        dst: NodeId,
    ) -> Option<Vec<(NodeId, PortId, NodeId, PortId)>> {
        if src == dst {
            return None;
        }
        if !self.devices.get(&src).is_some_and(|d| d.is_powered())
            || !self.devices.get(&dst).is_some_and(|d| d.is_powered())
        {
            return None;
        }

        let mut dist: BTreeMap<NodeId, u64> = BTreeMap::new();
        let mut prev: BTreeMap<NodeId, (NodeId, PortId, PortId)> = BTreeMap::new();
        let mut settled: BTreeSet<NodeId> = BTreeSet::new();
        dist.insert(src, 0);

        while let Some((&u, &du)) = dist
            .iter()
            .filter(|(nid, _)| !settled.contains(*nid))
            .min_by_key(|&(nid, &c)| (c, nid.0))
        {
            if u == dst {
                break;
            }
            settled.insert(u);
            let Some(udev) = self.devices.get(&u) else {
                continue;
            };
            let is_transit = u == src
                || udev.kind == NodeKind::Cloud
                || udev.kind.is_wan_modem()
                || udev.kind.is_layer2_switch()
                || udev.kind == NodeKind::DdosWaf
                || udev.supports_vpn();
            if !is_transit || !udev.is_powered() {
                continue;
            }

            // If a WAN failover device has an active path, avoid routing VPN over its inactive standby port.
            let inactive_failover_ports: (Option<PortId>, Option<PortId>) =
                if let Some(wf) = &udev.wan_failover {
                    if wf.primary_port.is_some() || wf.backup_port.is_some() {
                        match wf.active_path {
                            WanActivePath::Primary => (wf.backup_port, None),
                            WanActivePath::Backup => (wf.primary_port, None),
                            WanActivePath::Down => (wf.primary_port, wf.backup_port),
                        }
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };

            for p in &udev.ports {
                if !p.admin_up || p.stp_role.is_blocking() {
                    continue;
                }
                if inactive_failover_ports.0 == Some(p.id)
                    || inactive_failover_ports.1 == Some(p.id)
                {
                    continue;
                }
                let Some(lid) = p.link_id else {
                    continue;
                };
                if !self.link_health(lid).is_ok() {
                    continue;
                }
                let Some(link) = self.links.get(&lid) else {
                    continue;
                };
                let Some((v, vp)) = link.other_end(u, p.id) else {
                    continue;
                };
                if settled.contains(&v) {
                    continue;
                }
                let Some(vdev) = self.devices.get(&v) else {
                    continue;
                };
                if !vdev.is_powered() {
                    continue;
                }
                if !vdev
                    .port(vp)
                    .is_some_and(|port| port.admin_up && !port.stp_role.is_blocking())
                {
                    continue;
                }
                // Also avoid entering a WAN failover device through its inactive standby port.
                if let Some(wf) = &vdev.wan_failover {
                    if wf.primary_port.is_some() || wf.backup_port.is_some() {
                        let v_inactive = match wf.active_path {
                            WanActivePath::Primary => wf.backup_port == Some(vp),
                            WanActivePath::Backup => wf.primary_port == Some(vp),
                            WanActivePath::Down => {
                                wf.primary_port == Some(vp) || wf.backup_port == Some(vp)
                            }
                        };
                        if v_inactive {
                            continue;
                        }
                    }
                }
                let v_ok = v == dst
                    || vdev.kind == NodeKind::Cloud
                    || vdev.kind.is_wan_modem()
                    || vdev.kind.is_layer2_switch()
                    || vdev.kind == NodeKind::DdosWaf
                    || vdev.supports_vpn();
                if !v_ok {
                    continue;
                }

                let cand = du.saturating_add(link.latency_ticks.max(1));
                let better = dist.get(&v).is_none_or(|&cur| cand < cur);
                if better {
                    dist.insert(v, cand);
                    prev.insert(v, (u, p.id, vp));
                }
            }
        }

        if !prev.contains_key(&dst) {
            return None;
        }

        let mut hops = Vec::new();
        let mut cur = dst;
        while cur != src {
            let &(u, up, vp) = prev.get(&cur)?;
            hops.push((u, up, cur, vp));
            cur = u;
        }
        hops.reverse();
        Some(hops)
    }

    /// Return `(egress_port_on_src, next_l3_node, next_l3_ingress_port)` along the VPN underlay
    /// from `src` toward `dst`, skipping transparent L2 switches and WAN modems.
    fn next_vpn_underlay_hop(
        &self,
        src: NodeId,
        dst: NodeId,
    ) -> Option<(PortId, NodeId, PortId)> {
        let path = self.find_vpn_underlay_path(src, dst)?;
        let out_port = path.first()?.1;
        for &(_, _, to_node, to_port) in &path {
            if to_node == dst {
                return Some((out_port, to_node, to_port));
            }
            if let Some(d) = self.devices.get(&to_node) {
                if !d.kind.is_layer2_switch() && !d.kind.is_wan_modem() {
                    return Some((out_port, to_node, to_port));
                }
            }
        }
        let last = path.last()?;
        Some((out_port, last.2, last.3))
    }

    /// Given a VPN endpoint `node_id` forwarding to `dst_ip`, find the peer VPN endpoint `NodeId`.
    fn vpn_peer_for_destination(&self, node_id: NodeId, dst_ip: Ipv4Addr) -> Option<NodeId> {
        let mut best: Option<(u32, NodeId)> = None;
        for t in self.vpn_tunnels.values() {
            if !t.enabled || !t.active {
                continue;
            }
            let (peer_id, peer_subs) = if t.node_a == node_id {
                (t.node_b, self.effective_vpn_subnets(t, false))
            } else if t.node_b == node_id {
                (t.node_a, self.effective_vpn_subnets(t, true))
            } else {
                continue;
            };
            for sub in peer_subs {
                if sub.contains(dst_ip) {
                    let plen = sub.mask.mask_prefix_len();
                    if best.is_none_or(|(bp, _)| plen > bp) {
                        best = Some((plen, peer_id));
                    }
                }
            }
        }
        best.map(|(_, peer)| peer)
    }

    /// True if `node_id` is the destination endpoint of an active VPN tunnel that should decrypt `ip_pkt`.
    fn is_vpn_destination_endpoint(
        &self,
        node_id: NodeId,
        src_ip: Ipv4Addr,
        dst_ip: Ipv4Addr,
    ) -> Option<(VpnTunnelId, NodeId)> {
        let dev = self.devices.get(&node_id)?;
        let mut fallback: Option<(VpnTunnelId, NodeId)> = None;
        for t in self.vpn_tunnels.values() {
            if !t.enabled || !t.active {
                continue;
            }
            let (local_subs, peer_id, peer_subs) = if t.node_a == node_id {
                (
                    self.effective_vpn_subnets(t, true),
                    t.node_b,
                    self.effective_vpn_subnets(t, false),
                )
            } else if t.node_b == node_id {
                (
                    self.effective_vpn_subnets(t, false),
                    t.node_a,
                    self.effective_vpn_subnets(t, true),
                )
            } else {
                continue;
            };

            let dst_matches_local = local_subs.iter().any(|s| s.contains(dst_ip))
                || dev.has_ip(dst_ip)
                || self.find_interface_for_subnet(dev, dst_ip).is_some();
            if dst_matches_local {
                if peer_subs.iter().any(|s| s.contains(src_ip)) {
                    return Some((t.id, peer_id));
                }
                if fallback.is_none() {
                    fallback = Some((t.id, peer_id));
                }
            }
        }
        fallback
    }

    /// For a transit node (e.g. `Cloud` or ISP router) receiving an `encrypted: true` VPN frame,
    /// determine which active VPN endpoint owns `dst_ip`.
    fn find_vpn_target_endpoint(
        &self,
        cur_node: NodeId,
        src_ip: Ipv4Addr,
        dst_ip: Ipv4Addr,
    ) -> Option<NodeId> {
        let mut fallback: Option<(u32, NodeId)> = None;
        for t in self.vpn_tunnels.values() {
            if !t.enabled || !t.active {
                continue;
            }
            let subs_a = self.effective_vpn_subnets(t, true);
            let subs_b = self.effective_vpn_subnets(t, false);

            // Check side B as destination (originated from side A)
            if t.node_b != cur_node {
                let dst_b = subs_b
                    .iter()
                    .filter(|s| s.contains(dst_ip))
                    .map(|s| s.mask.mask_prefix_len())
                    .max();
                if let Some(plen) = dst_b {
                    if subs_a.iter().any(|s| s.contains(src_ip)) {
                        return Some(t.node_b);
                    }
                    if fallback.is_none_or(|(bp, _)| plen > bp) {
                        fallback = Some((plen, t.node_b));
                    }
                }
            }
            // Check side A as destination (originated from side B)
            if t.node_a != cur_node {
                let dst_a = subs_a
                    .iter()
                    .filter(|s| s.contains(dst_ip))
                    .map(|s| s.mask.mask_prefix_len())
                    .max();
                if let Some(plen) = dst_a {
                    if subs_b.iter().any(|s| s.contains(src_ip)) {
                        return Some(t.node_a);
                    }
                    if fallback.is_none_or(|(bp, _)| plen > bp) {
                        fallback = Some((plen, t.node_a));
                    }
                }
            }
        }
        fallback.map(|(_, nid)| nid)
    }

    /// Transmit an encrypted Site-to-Site VPN frame (`encrypted = true`, `VPN-ENC` / `PacketVisualKind::Vpn`)
    /// from `node_id` along the underlay path toward `target_endpoint`.
    fn transmit_vpn_frame(
        &mut self,
        node_id: NodeId,
        target_endpoint: NodeId,
        ip_pkt: Ipv4Packet,
        is_generated: bool,
    ) -> Result<(), String> {
        let src_ip_str = ip_pkt.src_ip.to_string();
        let dst_ip_str = ip_pkt.dst_ip.to_string();
        let peer_name = self
            .devices
            .get(&target_endpoint)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| format!("Node#{}", target_endpoint.0));

        let Some((out_port, next_l3_node, next_l3_port)) =
            self.next_vpn_underlay_hop(node_id, target_endpoint)
        else {
            let reason = format!("VPN tunnel peer {peer_name} is unreachable");
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                "vpn0",
                "VPN-ENC",
                &reason,
            );
            return Err(reason);
        };

        let Some((src_mac, port_name)) = self
            .devices
            .get(&node_id)
            .and_then(|d| d.port(out_port))
            .map(|p| (p.mac, p.name.clone()))
        else {
            return Err("VPN egress port not found".into());
        };
        let Some(dst_mac) = self
            .devices
            .get(&next_l3_node)
            .and_then(|d| d.port(next_l3_port))
            .map(|p| p.mac)
        else {
            return Err("VPN next-hop MAC not found".into());
        };

        let frame = EthernetFrame {
            id: self.alloc_packet_id(),
            src_mac,
            dst_mac,
            vlan_tag: None,
            encrypted: true,
            ethertype: EtherType::Ipv4,
            payload: L2Payload::Ipv4(ip_pkt),
        };

        match self.enqueue_frame_on_port(node_id, out_port, frame) {
            Ok(()) => {
                self.emit_event(
                    &src_ip_str,
                    &dst_ip_str,
                    "VPN-ENC",
                    node_id,
                    &port_name,
                    if is_generated {
                        SimAction::Generated
                    } else {
                        SimAction::Forwarded
                    },
                    &format!("Encrypted VPN tunnel packet -> {peer_name} via {port_name}"),
                    PacketVisualKind::Vpn,
                );
                Ok(())
            }
            Err(reason) => {
                let fix = self.link_quick_fix_for_port(node_id, out_port);
                self.record_drop_with_fix(
                    node_id,
                    &src_ip_str,
                    &dst_ip_str,
                    &port_name,
                    "VPN-ENC",
                    &reason,
                    fix,
                );
                Err(reason)
            }
        }
    }

    /// Configure a Router-on-a-Stick 802.1Q VLAN gateway sub-interface (and optional per-VLAN DHCP pool)
    /// on a supported L3 device port (`Router`, `Firewall`, `ModularCoreSwitch`).
    pub fn add_vlan_gateway(
        &mut self,
        router_id: NodeId,
        port_id: PortId,
        vlan_id: u16,
        gateway_ip: Ipv4Addr,
        subnet_mask: Ipv4Addr,
        enable_dhcp: bool,
    ) -> Result<String, String> {
        if vlan_id == 0 || vlan_id > 4094 {
            return Err("VLAN ID must be between 1 and 4094".into());
        }
        if !subnet_mask.is_valid_subnet_mask() {
            return Err(format!("Invalid subnet mask {subnet_mask}"));
        }
        let dev = self
            .devices
            .get_mut(&router_id)
            .ok_or_else(|| "Router device not found".to_string())?;
        if !dev.supports_vlan_subinterfaces() {
            return Err(format!(
                "{} does not support VLAN sub-interfaces (use a Router, Firewall, or Modular Core Switch)",
                dev.name
            ));
        }
        let dev_name = dev.name.clone();
        let dns_ip = if dev.dns_server.as_ref().is_some_and(|d| d.enabled) {
            Some(gateway_ip)
        } else {
            None
        };
        let port = dev
            .port_mut(port_id)
            .ok_or_else(|| format!("Port not found on {dev_name}"))?;
        let port_name = port.name.clone();
        port.vlan_mode = PortVlanMode::trunk_all();

        let dhcp_pool = if enable_dhcp {
            Some(DhcpServerConfig::default_for_lan(
                gateway_ip,
                subnet_mask,
                dns_ip,
            ))
        } else {
            None
        };

        let sub = VlanSubInterface {
            vlan_id,
            ip: gateway_ip,
            subnet_mask,
            dhcp_pool,
        };
        if let Some(existing) = port.sub_interface_mut(vlan_id) {
            let preserved_leases = if enable_dhcp
                && existing.ip == gateway_ip
                && existing.subnet_mask == subnet_mask
            {
                existing
                    .dhcp_pool
                    .as_ref()
                    .map(|p| p.leases.clone())
                    .unwrap_or_default()
            } else {
                BTreeMap::new()
            };
            let preserved_dns = if dns_ip.is_none() {
                existing.dhcp_pool.as_ref().and_then(|p| p.dns_server)
            } else {
                None
            };
            *existing = sub;
            if let Some(pool) = &mut existing.dhcp_pool {
                pool.leases = preserved_leases;
                if pool.dns_server.is_none() {
                    pool.dns_server = preserved_dns;
                }
            }
        } else {
            port.sub_interfaces.push(sub);
            port.sub_interfaces.sort_by_key(|s| s.vlan_id);
        }

        let prefix = subnet_mask.mask_prefix_len();
        let dhcp_note = if enable_dhcp { " with DHCP pool" } else { "" };
        self.recompute_ospf_internal(true);
        self.recompute_vpn_tunnels_internal(true);
        Ok(format!(
            "Configured VLAN {vlan_id} gateway {gateway_ip}/{prefix} on {dev_name}:{port_name} (Trunk){dhcp_note}"
        ))
    }

    fn storm_loop_message(&self, switch_nodes: &[NodeId]) -> String {
        let name_at = |idx: usize| {
            switch_nodes
                .get(idx)
                .and_then(|nid| self.devices.get(nid))
                .map(|d| d.name.as_str())
                .unwrap_or("Switch")
        };
        if switch_nodes.len() >= 2 {
            format!(
                "Switch loop / broadcast storm detected between {} and {}",
                name_at(0),
                name_at(1)
            )
        } else if switch_nodes.len() == 1 {
            format!("Switch loop / broadcast storm detected on {}", name_at(0))
        } else {
            "Switch loop / broadcast storm detected".to_string()
        }
    }

    pub fn connect_ports(
        &mut self,
        node_a: NodeId,
        port_a: PortId,
        node_b: NodeId,
        port_b: PortId,
    ) -> Result<LinkId, String> {
        self.connect_ports_with_color(node_a, port_a, node_b, port_b, CableColor::Cyan)
    }

    pub fn connect_ports_with_color(
        &mut self,
        node_a: NodeId,
        port_a: PortId,
        node_b: NodeId,
        port_b: PortId,
        color: CableColor,
    ) -> Result<LinkId, String> {
        if node_a == node_b {
            return Err("Cannot connect a device to itself".into());
        }
        {
            let da = self
                .devices
                .get(&node_a)
                .ok_or_else(|| "Source device not found".to_string())?;
            let pa = da
                .port(port_a)
                .ok_or_else(|| "Source port not found".to_string())?;
            if pa.link_id.is_some() {
                return Err(format!("{}:{} is already connected", da.name, pa.name));
            }
        }
        {
            let db = self
                .devices
                .get(&node_b)
                .ok_or_else(|| "Target device not found".to_string())?;
            let pb = db
                .port(port_b)
                .ok_or_else(|| "Target port not found".to_string())?;
            if pb.link_id.is_some() {
                return Err(format!("{}:{} is already connected", db.name, pb.name));
            }
        }

        let link_id = LinkId(self.next_link_id);
        self.next_link_id += 1;

        let link = Link {
            id: link_id,
            node_a,
            port_a,
            node_b,
            port_b,
            latency_ticks: color.default_latency_ticks(),
            up: true,
            color,
            waypoints: Vec::new(),
            current_mbps: 0.0,
            utilization_pct: 0.0,
            saturated_drops: 0,
        };
        self.links.insert(link_id, link);

        if let Some(pa) = self.devices.get_mut(&node_a).and_then(|d| d.port_mut(port_a)) {
            pa.link_id = Some(link_id);
        }
        if let Some(pb) = self.devices.get_mut(&node_b).and_then(|d| d.port_mut(port_b)) {
            pb.link_id = Some(link_id);
        }

        self.recompute_power_grid(false);
        self.try_auto_dhcp_on_port(node_a, port_a);
        self.try_auto_dhcp_on_port(node_b, port_b);
        Ok(link_id)
    }

    /// Change a patch cable's physical type, updating its default wire latency and recomputing PoE.
    pub fn set_link_color(&mut self, link_id: LinkId, color: CableColor) {
        let endpoints = if let Some(link) = self.links.get_mut(&link_id) {
            link.color = color;
            link.latency_ticks = color.default_latency_ticks();
            link.saturated_drops = 0;
            let cap = color.spec().bandwidth_mbps;
            link.utilization_pct = if cap > 0.0 {
                (link.current_mbps / cap * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            Some((link.node_a, link.port_a, link.node_b, link.port_b))
        } else {
            None
        };
        self.recompute_power_grid(false);
        if let Some((na, pa, nb, pb)) = endpoints {
            if self.link_health(link_id).is_ok() {
                self.try_auto_dhcp_on_port(na, pa);
                self.try_auto_dhcp_on_port(nb, pb);
            }
        }
    }

    /// Approximate world-space center of a device (accounting for rack U-slot coordinates).
    pub fn device_world_pos(&self, node_id: NodeId) -> Vec2 {
        let Some(dev) = self.devices.get(&node_id) else {
            return Vec2::new(0.0, 0.0);
        };
        if let Some(rm) = dev.rack_mount {
            if let Some(rack) = self.racks.get(&rm.rack_id) {
                let slot_h = 52.0_f32;
                let rack_top = rack.position.y - (rack.u_slots as f32 * slot_h) * 0.5;
                let h_u = dev.rack_units().unwrap_or(1) as f32;
                let y = rack_top + ((rm.slot_u.saturating_sub(1) as f32) + h_u * 0.5) * slot_h;
                return Vec2::new(rack.position.x, y);
            }
        }
        dev.position
    }

    /// Total world-space run length of a cable (including any user waypoints).
    pub fn link_length_px(&self, link_id: LinkId) -> f32 {
        let Some(link) = self.links.get(&link_id) else {
            return 0.0;
        };
        let start = self.device_world_pos(link.node_a);
        let end = self.device_world_pos(link.node_b);
        let mut prev = start;
        let mut total = 0.0_f32;
        for &wp in &link.waypoints {
            total += ((wp.x - prev.x).powi(2) + (wp.y - prev.y).powi(2)).sqrt();
            prev = wp;
        }
        total += ((end.x - prev.x).powi(2) + (end.y - prev.y).powi(2)).sqrt();
        total
    }

    /// Evaluate physical-layer health of a link: carrier, optical port media match, and max cable reach.
    pub fn link_health(&self, link_id: LinkId) -> LinkHealth {
        let Some(link) = self.links.get(&link_id) else {
            return LinkHealth::AdminDown;
        };
        if !link.up {
            return LinkHealth::AdminDown;
        }
        let spec = link.color.spec();

        // Check Fibre Channel optical port compatibility (`fc0` requires Optical Fiber)
        let port_a_name = self
            .devices
            .get(&link.node_a)
            .and_then(|d| d.port(link.port_a))
            .map(|p| p.name.as_str())
            .unwrap_or("");
        let port_b_name = self
            .devices
            .get(&link.node_b)
            .and_then(|d| d.port(link.port_b))
            .map(|p| p.name.as_str())
            .unwrap_or("");
        let needs_optical =
            port_a_name.starts_with("fc") || port_b_name.starts_with("fc");
        if needs_optical && !spec.is_optical {
            let fc_port = if port_a_name.starts_with("fc") {
                port_a_name
            } else {
                port_b_name
            };
            return LinkHealth::MediaMismatch {
                reason: format!(
                    "Media mismatch: {fc_port} is an optical Fibre Channel port — use Orange Fiber (not {})",
                    spec.standard
                ),
            };
        }

        // Check InfiniBand high-speed fabric port compatibility (`ib*` requires Orange Fiber or Violet DAC)
        let needs_ib_fabric =
            port_a_name.starts_with("ib") || port_b_name.starts_with("ib");
        if needs_ib_fabric && !matches!(link.color, CableColor::Orange | CableColor::Violet) {
            let ib_port = if port_a_name.starts_with("ib") {
                port_a_name
            } else {
                port_b_name
            };
            return LinkHealth::MediaMismatch {
                reason: format!(
                    "Media mismatch: {ib_port} is an InfiniBand OSFP/QSFP port — use Orange Fiber or Violet DAC (not {})",
                    spec.standard
                ),
            };
        }

        // Check maximum physical cable reach / signal attenuation
        if let Some(max_px) = spec.max_reach_px {
            let len_px = self.link_length_px(link_id);
            if len_px > max_px {
                let run_m = link.color.format_run_meters(len_px);
                return LinkHealth::ExceedsMaxReach {
                    length_px: len_px,
                    max_px,
                    reason: format!(
                        "Signal lost: {} run ({run_m}) exceeded {} max reach — switch to Cat6A or Fiber",
                        spec.standard, spec.max_reach_label
                    ),
                };
            }
        }

        LinkHealth::Ok
    }

    /// If a link connects an energized PoE PSE port to a PoE PD but the wire type blocks PoE delivery,
    /// returns a concise explanation for the canvas / Inspector.
    pub fn link_poe_issue(&self, link_id: LinkId) -> Option<String> {
        let link = self.links.get(&link_id)?;
        if !link.up {
            return None;
        }
        let da = self.devices.get(&link.node_a)?;
        let db = self.devices.get(&link.node_b)?;
        let pa = da.port(link.port_a)?;
        let pb = db.port(link.port_b)?;

        let (pse, pse_port, pd) =
            if da.kind.is_poe_pse() && da.kind.port_supplies_poe(&pa.name) && db.kind.is_poe_pd() {
                (da, pa, db)
            } else if db.kind.is_poe_pse()
                && db.kind.port_supplies_poe(&pb.name)
                && da.kind.is_poe_pd()
            {
                (db, pb, da)
            } else {
                return None;
            };

        if !pse.is_powered() || !pse_port.admin_up || !pd.power.power_switch {
            return None;
        }
        let draw = pd.power_draw_watts();
        let spec = link.color.spec();
        if spec.poe_max_watts < draw {
            if spec.poe_max_watts == 0 {
                return Some(format!(
                    "{} carries no PoE power (0W) — switch to Cat6/Cat6A for {} ({draw}W)",
                    spec.standard, pd.name
                ));
            }
            return Some(format!(
                "{} PoE limit ({}W) < {} draw ({draw}W) — upgrade to Cat6/Cat6A",
                spec.standard, spec.poe_max_watts, pd.name
            ));
        }
        None
    }

    pub fn disconnect_link(&mut self, link_id: LinkId) {
        if let Some(link) = self.links.remove(&link_id) {
            if let Some(da) = self.devices.get_mut(&link.node_a) {
                if let Some(pa) = da.port_mut(link.port_a) {
                    pa.link_id = None;
                    pa.dhcp_discover_sent = false;
                    pa.dhcp_request_sent = false;
                    pa.dhcp_renewing = false;
                }
                da.mac_table.remove_port(link.port_a);
                da.pending_arp.retain(|p| p.out_port_id != link.port_a);
            }
            if let Some(db) = self.devices.get_mut(&link.node_b) {
                if let Some(pb) = db.port_mut(link.port_b) {
                    pb.link_id = None;
                    pb.dhcp_discover_sent = false;
                    pb.dhcp_request_sent = false;
                    pb.dhcp_renewing = false;
                }
                db.mac_table.remove_port(link.port_b);
                db.pending_arp.retain(|p| p.out_port_id != link.port_b);
            }
            self.automation_rules.retain(|_, r| match r.trigger {
                RuleTrigger::LinkDown(lid) | RuleTrigger::LinkCongested { link: lid, .. } => {
                    lid != link_id
                }
                _ => true,
            });
            self.cloud_return_routes.retain(|&(nid, _), &mut (pid, _, _, _)| {
                !((nid == link.node_a && pid == link.port_a)
                    || (nid == link.node_b && pid == link.port_b))
            });
            self.syslog_debounce
                .remove(&("LINK_SAT".to_string(), link_id.0));
            self.in_flight.retain(|f| f.link_id != link_id);
            self.link_bw_entries.retain(|&(lid, _), _| lid != link_id);
            self.link_fault_state.remove(&link_id);
            self.recompute_power_grid(false);
        }
    }

    /// If `link_id` is actively delivering Power over Ethernet from an energized PSE to a PD,
    /// returns `Some((pse_node_id, pd_node_id, watts))`.
    pub fn link_poe_watts(&self, link_id: LinkId) -> Option<(NodeId, NodeId, u32)> {
        let link = self.links.get(&link_id)?;
        if !link.up {
            return None;
        }
        let da = self.devices.get(&link.node_a)?;
        let db = self.devices.get(&link.node_b)?;
        if da.power.powered_via_poe && da.power.poe_source_node == Some(db.id) {
            Some((db.id, da.id, da.power_draw_watts()))
        } else if db.power.powered_via_poe && db.power.poe_source_node == Some(da.id) {
            Some((da.id, db.id, db.power_draw_watts()))
        } else {
            None
        }
    }

    pub fn clear_all(&mut self) {
        self.current_tick = 0;
        self.racks.clear();
        self.devices.clear();
        self.links.clear();
        self.power_links.clear();
        self.zones.clear();
        self.notes.clear();
        self.flows.clear();
        self.ambient_traffic_enabled = false;
        self.vpn_tunnels.clear();
        self.automation_rules.clear();
        self.in_flight.clear();
        self.events.clear();
        self.syslog.clear();
        self.visual_drops.clear();
        self.visual_ripples.clear();
        self.active_storm_loops.clear();
        self.storm_switch_visits.clear();
        self.storm_packet_counts.clear();
        self.link_bw_entries.clear();
        self.ambient_packets.clear();
        self.flow_last_tick.clear();
        self.lb_sessions.clear();
        self.nat_sessions.clear();
        self.pf_reverse_sessions.clear();
        self.cloud_return_routes.clear();
        self.ats_active_feed.clear();
        self.ups_low_warned.clear();
        self.link_fault_state.clear();
        self.ddos_seen_ticks.clear();
        self.forced_wan_backup.clear();
        self.syslog_debounce.clear();
        self.dhcp_pending_offers.clear();
        self.next_rack_id = 1;
        self.next_node_id = 1;
        self.next_port_id = 1;
        self.next_link_id = 1;
        self.next_power_link_id = 1;
        self.next_zone_id = 1;
        self.next_note_id = 1;
        self.next_flow_id = 1;
        self.next_vpn_tunnel_id = 1;
        self.next_rule_id = 1;
        self.next_packet_id = 1;
        self.next_event_id = 1;
        self.next_syslog_id = 1;
        self.next_flight_id = 1;
        self.next_visual_id = 1;
        self.next_mac_seq = 1;
        self.next_traffic_seq = 1;
        self.next_ephemeral_port = 49152;
    }

    pub fn zone(&self, id: ZoneId) -> Option<&FloorZone> {
        self.zones.get(&id)
    }

    pub fn zone_mut(&mut self, id: ZoneId) -> Option<&mut FloorZone> {
        self.zones.get_mut(&id)
    }

    pub fn add_zone(
        &mut self,
        title: impl Into<String>,
        position: Vec2,
        size: Vec2,
        color: ZoneColor,
    ) -> ZoneId {
        let id = ZoneId(self.next_zone_id);
        self.next_zone_id += 1;
        let zone = FloorZone {
            id,
            title: title.into(),
            position,
            size,
            color,
        };
        self.zones.insert(id, zone);
        id
    }

    pub fn remove_zone(&mut self, id: ZoneId) {
        self.zones.remove(&id);
    }

    pub fn note(&self, id: NoteId) -> Option<&StickyNote> {
        self.notes.get(&id)
    }

    pub fn note_mut(&mut self, id: NoteId) -> Option<&mut StickyNote> {
        self.notes.get_mut(&id)
    }

    pub fn add_note(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        position: Vec2,
        color: ZoneColor,
    ) -> NoteId {
        let id = NoteId(self.next_note_id);
        self.next_note_id += 1;
        let note = StickyNote {
            id,
            title: title.into(),
            body: body.into(),
            position,
            color,
        };
        self.notes.insert(id, note);
        id
    }

    pub fn remove_note(&mut self, id: NoteId) {
        self.notes.remove(&id);
    }

    /// Assign sequential `/24` IPv4 addresses to unconfigured Layer-3-capable devices in `node_ids`,
    /// skipping L2 switches, passive hardware, pure power sources, devices with 0 ports, and devices
    /// that already have an IP on any port. Avoids colliding with any host octet already used on
    /// `prefix` across `self.devices`. Returns the count of newly configured devices.
    pub fn auto_assign_ips(
        &mut self,
        node_ids: &[NodeId],
        prefix: [u8; 3],
        start_host: u8,
        gateway: Option<Ipv4Addr>,
    ) -> usize {
        let mut used_hosts: BTreeSet<u8> = BTreeSet::new();
        for dev in self.devices.values() {
            for port in &dev.ports {
                if let Some(ip) = port.ip {
                    if ip.0[0] == prefix[0] && ip.0[1] == prefix[1] && ip.0[2] == prefix[2] {
                        used_hosts.insert(ip.0[3]);
                    }
                }
                for sub in &port.sub_interfaces {
                    if sub.ip.0[0] == prefix[0]
                        && sub.ip.0[1] == prefix[1]
                        && sub.ip.0[2] == prefix[2]
                    {
                        used_hosts.insert(sub.ip.0[3]);
                    }
                }
            }
            if let Some(vip) = dev.lb_config.as_ref().and_then(|c| c.vip) {
                if vip.0[0] == prefix[0] && vip.0[1] == prefix[1] && vip.0[2] == prefix[2] {
                    used_hosts.insert(vip.0[3]);
                }
            }
        }

        let mut next_host: u16 = start_host.max(1) as u16;
        let mut configured = 0usize;

        for &nid in node_ids {
            let Some(dev) = self.devices.get_mut(&nid) else {
                continue;
            };
            if dev.kind.is_layer2_switch()
                || dev.kind.is_passive()
                || matches!(
                    dev.kind,
                    NodeKind::PowerSource | NodeKind::CircuitBreaker | NodeKind::DieselGenerator
                )
            {
                continue;
            }
            if dev.ports.is_empty()
                || dev
                    .ports
                    .iter()
                    .any(|p| p.ip.is_some() || !p.sub_interfaces.is_empty())
            {
                continue;
            }

            while next_host <= 254 && used_hosts.contains(&(next_host as u8)) {
                next_host += 1;
            }
            if next_host > 254 {
                break;
            }

            let host = next_host as u8;
            next_host += 1;
            used_hosts.insert(host);

            if let Some(port) = dev.ports.iter_mut().find(|p| p.ip.is_none()) {
                port.set_static_ip(
                    Ipv4Addr::new(prefix[0], prefix[1], prefix[2], host),
                    Ipv4Addr::MASK_24,
                );
                if dev.default_gateway.is_none() && !dev.kind.is_router_like() {
                    dev.default_gateway = gateway;
                    dev.dhcp_leased_gateway = None;
                }
                configured += 1;
            }
        }

        configured
    }

    /// Scan all devices and links for live electrical, physical-layer, PoE, and network faults.
    pub fn collect_faults(&self) -> Vec<SimFault> {
        let mut faults = Vec::new();

        for storm in &self.active_storm_loops {
            let Some(&first_node) = storm.switch_nodes.first() else {
                continue;
            };
            let msg = self.storm_loop_message(&storm.switch_nodes);
            let switch_list: Vec<&str> = storm
                .switch_nodes
                .iter()
                .filter_map(|nid| self.devices.get(nid).map(|d| d.name.as_str()))
                .collect();
            faults.push(SimFault {
                target: FaultTarget::Node(first_node),
                title: msg.clone(),
                detail: format!(
                    "{msg} (loop switches: {}) - enable STP to block the redundant link",
                    switch_list.join(", ")
                ),
                is_critical: true,
                quick_fix: Some(QuickFix::EnableStpOnSwitches {
                    nodes: storm.switch_nodes.clone(),
                }),
            });
        }

        for d in self.devices.values() {
            if d.power.tripped {
                faults.push(SimFault {
                    target: FaultTarget::Node(d.id),
                    title: format!("{} — Main Breaker Tripped", d.name),
                    detail: format!(
                        "Overload exceeded {}W capacity — reset breaker in Inspector",
                        d.power.max_watts
                    ),
                    is_critical: true,
                    quick_fix: Some(QuickFix::ResetBreaker {
                        node: d.id,
                        circuit: None,
                    }),
                });
            }

            if d.kind == NodeKind::CircuitBreaker {
                for c in &d.power.circuits {
                    if c.tripped {
                        faults.push(SimFault {
                            target: FaultTarget::Node(d.id),
                            title: format!("{} — Branch {} Tripped", d.name, c.label),
                            detail: format!(
                                "Circuit CB-{} exceeded {}W limit — reset branch breaker",
                                c.slot, c.max_watts
                            ),
                            is_critical: true,
                            quick_fix: Some(QuickFix::ResetBreaker {
                                node: d.id,
                                circuit: Some(c.slot),
                            }),
                        });
                    }
                }
            }

            if !d.power.tripped
                && !d.is_powered()
                && !d.kind.is_passive()
                && d.kind != NodeKind::Cloud
            {
                let detail = if !d.power.power_switch {
                    "Power switch is OFF".to_string()
                } else if d.kind.is_poe_pd() {
                    format!(
                        "Needs {} Ethernet feed from an energized PoE Switch or Injector",
                        d.kind.poe_standard_label().unwrap_or("PoE")
                    )
                } else {
                    "No live AC power feed connected".to_string()
                };
                faults.push(SimFault {
                    target: FaultTarget::Node(d.id),
                    title: format!("{} — Unpowered", d.name),
                    detail,
                    is_critical: false,
                    quick_fix: None,
                });
            }

            // Network diagnostics for powered end devices connected to a LAN
            if d.kind.is_end_device() && d.is_powered() {
                let has_connected_port = d.ports.iter().any(|p| p.admin_up && p.link_id.is_some());
                if d.primary_ip().is_none() && has_connected_port {
                    if let Some(router_id) = self.find_lan_dhcp_router_for_node(d.id) {
                        let router_dhcp_enabled = self.devices.get(&router_id).is_some_and(|r| {
                            r.dhcp_server.as_ref().is_some_and(|c| c.enabled)
                                || r.ports.iter().any(|p| {
                                    p.sub_interfaces
                                        .iter()
                                        .any(|s| s.dhcp_pool.as_ref().is_some_and(|c| c.enabled))
                                })
                        });
                        let router_name = self
                            .devices
                            .get(&router_id)
                            .map(|r| r.name.as_str())
                            .unwrap_or("Router");
                        if !router_dhcp_enabled {
                            faults.push(SimFault {
                                target: FaultTarget::Node(d.id),
                                title: format!("{} — No IPv4 Address", d.name),
                                detail: format!(
                                    "Connected to LAN with {router_name}, but DHCP Server is disabled"
                                ),
                                is_critical: false,
                                quick_fix: Some(QuickFix::EnableDhcpOnRouter { router: router_id }),
                            });
                        }
                    }
                } else if d.primary_ip().is_some() && d.default_gateway.is_none() {
                    if let Some((router_id, gw_ip)) = self.find_lan_gateway_for_node(d.id) {
                        let router_name = self
                            .devices
                            .get(&router_id)
                            .map(|r| r.name.as_str())
                            .unwrap_or("Router");
                        faults.push(SimFault {
                            target: FaultTarget::Node(d.id),
                            title: format!("{} — Missing Default Gateway", d.name),
                            detail: format!(
                                "Cannot reach remote subnets — set Default Gateway to {gw_ip} ({router_name})"
                            ),
                            is_critical: false,
                            quick_fix: Some(QuickFix::SetDefaultGateway {
                                node: d.id,
                                gateway: gw_ip,
                            }),
                        });
                    }
                }
            }
        }

        for link in self.links.values() {
            let name_a = self
                .devices
                .get(&link.node_a)
                .map(|d| d.name.as_str())
                .unwrap_or("?");
            let name_b = self
                .devices
                .get(&link.node_b)
                .map(|d| d.name.as_str())
                .unwrap_or("?");
            let link_label = format!("{name_a} <-> {name_b}");

            match self.link_health(link.id) {
                LinkHealth::MediaMismatch { reason } => {
                    let fix = self
                        .recommended_cable_for_link(link.id)
                        .map(|color| QuickFix::SwitchLinkCable {
                            link: link.id,
                            color,
                        });
                    faults.push(SimFault {
                        target: FaultTarget::Link(link.id),
                        title: format!("{link_label} — Media Mismatch"),
                        detail: reason,
                        is_critical: true,
                        quick_fix: fix,
                    });
                }
                LinkHealth::ExceedsMaxReach { reason, .. } => {
                    let fix = self
                        .recommended_cable_for_link(link.id)
                        .map(|color| QuickFix::SwitchLinkCable {
                            link: link.id,
                            color,
                        });
                    faults.push(SimFault {
                        target: FaultTarget::Link(link.id),
                        title: format!("{link_label} — Max Reach Exceeded"),
                        detail: reason,
                        is_critical: true,
                        quick_fix: fix,
                    });
                }
                LinkHealth::Ok | LinkHealth::AdminDown => {}
            }

            if let Some(issue) = self.link_poe_issue(link.id) {
                let fix = self
                    .recommended_cable_for_link(link.id)
                    .map(|color| QuickFix::SwitchLinkCable {
                        link: link.id,
                        color,
                    });
                faults.push(SimFault {
                    target: FaultTarget::Link(link.id),
                    title: format!("{link_label} — PoE Cable Mismatch"),
                    detail: issue,
                    is_critical: false,
                    quick_fix: fix,
                });
            }

            if link.utilization_pct >= 95.0 && link.saturated_drops > 0 {
                let spec = link.color.spec();
                let upgrade =
                    self.upgrade_cable_for_saturation(link.id, spec.bandwidth_mbps + 1.0);
                faults.push(SimFault {
                    target: FaultTarget::Link(link.id),
                    title: format!("{link_label} - Link Saturated"),
                    detail: format!(
                        "{} ({}) saturated at {:.0}% ({} packet(s) dropped) - upgrade cable to {}",
                        spec.standard,
                        spec.speed_label,
                        link.utilization_pct,
                        link.saturated_drops,
                        upgrade.short_type()
                    ),
                    is_critical: false,
                    quick_fix: Some(QuickFix::SwitchLinkCable {
                        link: link.id,
                        color: upgrade,
                    }),
                });
            }
        }

        faults.sort_by_key(|f| !f.is_critical);
        faults
    }

    /// Apply a guided one-click [`QuickFix`] repair action to the live topology.
    pub fn apply_quick_fix(&mut self, fix: QuickFix) -> Result<String, String> {
        match fix {
            QuickFix::SetDefaultGateway { node, gateway } => {
                let dev = self
                    .devices
                    .get_mut(&node)
                    .ok_or_else(|| "Target device not found".to_string())?;
                dev.default_gateway = Some(gateway);
                dev.dhcp_leased_gateway = None;
                Ok(format!(
                    "Set default gateway on {} to {gateway}",
                    dev.name
                ))
            }
            QuickFix::EnableDhcpOnRouter { router } => {
                let (rtr_name, gw_ip, mask, dns_ip) = {
                    let dev = self
                        .devices
                        .get_mut(&router)
                        .ok_or_else(|| "Router device not found".to_string())?;
                    // Pick first configured connected port, else first configured port, else assign 192.168.1.1/24
                    let configured = dev
                        .ports
                        .iter()
                        .filter(|p| p.ip.is_some())
                        .max_by_key(|p| p.link_id.is_some())
                        .map(|p| (p.ip.unwrap(), p.subnet_mask.unwrap_or(Ipv4Addr::MASK_24)));
                    let (gw, mask) = if let Some((ip, m)) = configured {
                        (ip, m)
                    } else {
                        let fallback_ip = Ipv4Addr::new(192, 168, 1, 1);
                        let fallback_mask = Ipv4Addr::MASK_24;
                        let target_idx = dev
                            .ports
                            .iter()
                            .position(|p| p.link_id.is_some())
                            .or_else(|| (!dev.ports.is_empty()).then_some(0));
                        if let Some(idx) = target_idx {
                            dev.ports[idx].set_static_ip(fallback_ip, fallback_mask);
                        }
                        (fallback_ip, fallback_mask)
                    };
                    let dns_ip = if dev.dns_server.as_ref().is_some_and(|d| d.enabled) {
                        Some(gw)
                    } else {
                        dev.dhcp_server.as_ref().and_then(|c| c.dns_server)
                    };
                    if let Some(cfg) = &mut dev.dhcp_server {
                        cfg.enabled = true;
                        if cfg.gateway.is_none() {
                            cfg.gateway = Some(gw);
                        }
                        if cfg.dns_server.is_none() && dns_ip.is_some() {
                            cfg.dns_server = dns_ip;
                        }
                    } else {
                        dev.dhcp_server = Some(DhcpServerConfig::default_for_lan(gw, mask, dns_ip));
                    }
                    (dev.name.clone(), gw, mask, dns_ip)
                };

                let (pool_start, pool_end) = self
                    .devices
                    .get(&router)
                    .and_then(|d| d.dhcp_server.as_ref())
                    .map(|c| (c.pool_start, c.pool_end))
                    .unwrap_or((
                        Ipv4Addr::new(gw_ip.0[0], gw_ip.0[1], gw_ip.0[2], 100),
                        Ipv4Addr::new(gw_ip.0[0], gw_ip.0[1], gw_ip.0[2], 200),
                    ));
                let _ = (mask, dns_ip);

                // Kick off DHCP discovery on any unconfigured powered dhcp_client endpoints on this LAN
                let lan_clients: Vec<NodeId> = self
                    .l2_reachable_nodes(router)
                    .into_iter()
                    .filter(|&nid| {
                        nid != router
                            && self.devices.get(&nid).is_some_and(|d| {
                                d.kind.is_end_device()
                                    && d.is_powered()
                                    && d.primary_ip().is_none()
                                    && d.ports.iter().any(|p| {
                                        p.dhcp_client && p.admin_up && p.link_id.is_some()
                                    })
                            })
                    })
                    .collect();

                let mut triggered = 0usize;
                for cid in lan_clients {
                    if self.renew_dhcp(cid).is_ok() {
                        triggered += 1;
                    }
                }

                if triggered > 0 {
                    Ok(format!(
                        "Enabled DHCP on {rtr_name} ({pool_start}-{pool_end}) and triggered discovery on {triggered} device(s)"
                    ))
                } else {
                    Ok(format!(
                        "Enabled DHCP server on {rtr_name} ({pool_start}-{pool_end})"
                    ))
                }
            }
            QuickFix::SwitchLinkCable { link, color } => {
                if !self.links.contains_key(&link) {
                    return Err("Link not found".into());
                }
                self.set_link_color(link, color);
                Ok(format!(
                    "Switched cable to {} ({})",
                    color.short_type(),
                    color.spec().standard
                ))
            }
            QuickFix::ResetBreaker { node, circuit } => {
                let dev_name = self
                    .devices
                    .get(&node)
                    .map(|d| d.name.clone())
                    .ok_or_else(|| "Breaker device not found".to_string())?;
                match circuit {
                    Some(slot) => {
                        let Some(dev) = self.devices.get_mut(&node) else {
                            return Err("Breaker device not found".into());
                        };
                        if let Some(c) = dev.power.circuits.iter_mut().find(|c| c.slot == slot) {
                            c.tripped = false;
                            c.enabled = true;
                        } else {
                            return Err(format!("Branch breaker CB-{slot} not found on {dev_name}"));
                        }
                        self.recompute_power_grid(false);
                        Ok(format!("Reset branch breaker CB-{slot} on {dev_name}"))
                    }
                    None => {
                        self.reset_all_breakers(node);
                        Ok(format!("Reset breaker on {dev_name}"))
                    }
                }
            }
            QuickFix::EnableStpOnSwitches { nodes } => {
                let mut targets: BTreeSet<NodeId> = nodes.into_iter().collect();
                for storm in &self.active_storm_loops {
                    for &nid in &storm.switch_nodes {
                        targets.insert(nid);
                    }
                }
                let mut enabled_names: Vec<String> = Vec::new();
                for nid in targets {
                    if let Some(dev) = self.devices.get_mut(&nid) {
                        if dev.kind.is_layer2_switch() {
                            dev.stp_enabled = true;
                            dev.mac_table.clear();
                            enabled_names.push(dev.name.clone());
                        }
                    }
                }
                if enabled_names.is_empty() {
                    return Err("No Layer 2 switches found to enable STP".into());
                }
                self.recompute_stp();
                let blocked_count: usize = self
                    .devices
                    .values()
                    .filter(|d| d.kind.is_layer2_switch() && d.stp_enabled)
                    .flat_map(|d| d.ports.iter())
                    .filter(|p| p.stp_role.is_blocking())
                    .count();
                Ok(format!(
                    "Enabled STP on {} ({blocked_count} redundant port(s) blocked)",
                    enabled_names.join(", ")
                ))
            }
        }
    }

    /// Return all nodes reachable from `start_node` within the same L2 broadcast domain
    /// (traversing powered L2 switches over healthy, STP-forwarding, VLAN-compatible links).
    fn l2_reachable_nodes(&self, start_node: NodeId) -> Vec<NodeId> {
        let mut visited_states: BTreeSet<(NodeId, Option<u16>)> = BTreeSet::new();
        let mut found_set: BTreeSet<NodeId> = BTreeSet::new();
        let mut queue: VecDeque<(NodeId, Option<u16>)> = VecDeque::new();
        visited_states.insert((start_node, None));
        found_set.insert(start_node);
        queue.push_back((start_node, None));
        let mut found = Vec::new();

        while let Some((cur, cur_vlan)) = queue.pop_front() {
            let Some(dev) = self.devices.get(&cur) else {
                continue;
            };
            // Expand neighbors from start_node and from powered L2 switches
            let can_traverse =
                cur == start_node || (dev.kind.is_layer2_switch() && dev.is_powered());
            if !can_traverse {
                continue;
            }
            for port in &dev.ports {
                if !port.admin_up || port.stp_role.is_blocking() {
                    continue;
                }
                if dev.kind.is_layer2_switch() {
                    if let Some(v) = cur_vlan {
                        if !port.vlan_mode.allows_vlan(v) {
                            continue;
                        }
                    }
                }
                let Some(lid) = port.link_id else {
                    continue;
                };
                if !self.link_health(lid).is_ok() {
                    continue;
                }
                let Some(link) = self.links.get(&lid) else {
                    continue;
                };
                let Some((other_nid, other_pid)) = link.other_end(cur, port.id) else {
                    continue;
                };
                let Some(other_dev) = self.devices.get(&other_nid) else {
                    continue;
                };
                let Some(other_port) = other_dev.port(other_pid) else {
                    continue;
                };
                if !other_port.admin_up || other_port.stp_role.is_blocking() {
                    continue;
                }

                // Determine effective VLAN carried into `other_port`
                let next_vlan = if other_dev.kind.is_layer2_switch() {
                    match (&other_port.vlan_mode, cur_vlan) {
                        (PortVlanMode::Access(v), Some(cv)) if *v != cv => continue,
                        (PortVlanMode::Access(v), _) => Some(*v),
                        (PortVlanMode::Trunk { .. }, Some(cv)) => {
                            if !other_port.vlan_mode.allows_vlan(cv) {
                                continue;
                            }
                            Some(cv)
                        }
                        (PortVlanMode::Trunk { .. }, None) => None,
                    }
                } else {
                    cur_vlan
                };

                if found_set.insert(other_nid) {
                    found.push(other_nid);
                }
                if other_dev.kind.is_layer2_switch()
                    && other_dev.is_powered()
                    && visited_states.insert((other_nid, next_vlan))
                {
                    queue.push_back((other_nid, next_vlan));
                }
            }
        }
        found
    }

    /// Find an L2-reachable router/gateway on the same IPv4 subnet as `node_id`.
    fn find_lan_gateway_for_node(&self, node_id: NodeId) -> Option<(NodeId, Ipv4Addr)> {
        let dev = self.devices.get(&node_id)?;
        let node_subnets: Vec<(Ipv4Addr, Ipv4Addr)> = dev
            .ports
            .iter()
            .filter(|p| p.admin_up && p.link_id.is_some())
            .filter_map(|p| Some((p.ip?, p.subnet_mask?)))
            .collect();
        if node_subnets.is_empty() {
            return None;
        }
        let mut best: Option<(u8, NodeId, Ipv4Addr)> = None;
        for nid in self.l2_reachable_nodes(node_id) {
            let Some(cand) = self.devices.get(&nid) else {
                continue;
            };
            if !cand.kind.is_router_like() || !cand.is_powered() {
                continue;
            }
            let prio = match cand.kind {
                NodeKind::Router => 0,
                NodeKind::Firewall => 1,
                NodeKind::ModularCoreSwitch => 2,
                _ => 3,
            };
            for p in &cand.ports {
                if !p.admin_up || p.link_id.is_none() {
                    continue;
                }
                if let Some(cip) = p.ip {
                    if node_subnets
                        .iter()
                        .any(|&(nip, nmask)| nip.in_same_subnet(cip, nmask) && nip != cip)
                    {
                        if best.is_none_or(|(bp, _, _)| prio < bp) {
                            best = Some((prio, nid, cip));
                        }
                    }
                }
                for sub in &p.sub_interfaces {
                    let cip = sub.ip;
                    if node_subnets
                        .iter()
                        .any(|&(nip, nmask)| nip.in_same_subnet(cip, nmask) && nip != cip)
                    {
                        if best.is_none_or(|(bp, _, _)| prio < bp) {
                            best = Some((prio, nid, cip));
                        }
                    }
                }
            }
        }
        best.map(|(_, nid, ip)| (nid, ip))
    }

    /// Find an L2-reachable powered router/DHCP-capable device on the same LAN as `node_id`.
    fn find_lan_dhcp_router_for_node(&self, node_id: NodeId) -> Option<NodeId> {
        let mut best: Option<(u8, NodeId)> = None;
        for nid in self.l2_reachable_nodes(node_id) {
            let Some(cand) = self.devices.get(&nid) else {
                continue;
            };
            if !cand.is_powered() || !cand.supports_dhcp_server() {
                continue;
            }
            let prio = match cand.kind {
                NodeKind::Router => 0,
                NodeKind::Firewall => 1,
                NodeKind::ModularCoreSwitch => 2,
                NodeKind::Server => 3,
                _ => 4,
            };
            if best.is_none_or(|(bp, _)| prio < bp) {
                best = Some((prio, nid));
            }
        }
        best.map(|(_, nid)| nid)
    }

    /// Recommend a compatible [`CableColor`] to fix a physical media, reach, or PoE fault on `link_id`.
    fn recommended_cable_for_link(&self, link_id: LinkId) -> Option<CableColor> {
        let link = self.links.get(&link_id)?;
        let da = self.devices.get(&link.node_a)?;
        let db = self.devices.get(&link.node_b)?;
        let pa = da.port(link.port_a)?;
        let pb = db.port(link.port_b)?;

        let needs_optical = pa.name.starts_with("fc") || pb.name.starts_with("fc");
        if needs_optical {
            return Some(CableColor::Orange);
        }
        let needs_ib = pa.name.starts_with("ib") || pb.name.starts_with("ib");
        if needs_ib {
            return Some(CableColor::Orange);
        }

        let len_px = self.link_length_px(link_id);
        let poe_draw = if da.kind.is_poe_pse() && da.kind.port_supplies_poe(&pa.name) && db.kind.is_poe_pd() {
            Some(db.power_draw_watts())
        } else if db.kind.is_poe_pse() && db.kind.port_supplies_poe(&pb.name) && da.kind.is_poe_pd() {
            Some(da.power_draw_watts())
        } else {
            None
        };

        if let Some(draw) = poe_draw {
            if draw <= 60 && len_px <= 1200.0 {
                return Some(CableColor::Cyan);
            }
            if draw <= 90 && len_px <= 1400.0 {
                return Some(CableColor::Yellow);
            }
        }

        // Long reach or general non-PoE mismatch -> Orange Optical Fiber (100G, unlimited reach)
        Some(CableColor::Orange)
    }

    /// Recommend a higher-bandwidth cable to resolve bandwidth saturation on `link_id`.
    fn upgrade_cable_for_saturation(&self, link_id: LinkId, needed_mbps: f32) -> CableColor {
        let Some(link) = self.links.get(&link_id) else {
            return CableColor::Yellow;
        };
        let is_poe_link = self.link_poe_watts(link_id).is_some();
        let len_px = self.link_length_px(link_id);
        let cur_cap = link.color.spec().bandwidth_mbps;
        if is_poe_link && len_px <= 1400.0 {
            return CableColor::Yellow;
        }
        if cur_cap < 10_000.0 && needed_mbps <= 10_000.0 && len_px <= 1400.0 {
            CableColor::Yellow
        } else {
            CableColor::Orange
        }
    }

    /// Return a `SwitchLinkCable` quick fix if `port_id`'s link has a physical media, reach, or saturation fault.
    fn link_quick_fix_for_port(&self, node_id: NodeId, port_id: PortId) -> Option<QuickFix> {
        let lid = self
            .devices
            .get(&node_id)
            .and_then(|d| d.port(port_id))
            .and_then(|p| p.link_id)?;
        match self.link_health(lid) {
            LinkHealth::MediaMismatch { .. } | LinkHealth::ExceedsMaxReach { .. } => {
                self.recommended_cable_for_link(lid)
                    .map(|color| QuickFix::SwitchLinkCable { link: lid, color })
            }
            LinkHealth::Ok => {
                let link = self.links.get(&lid)?;
                if link.utilization_pct >= 95.0 && link.saturated_drops > 0 {
                    let color =
                        self.upgrade_cable_for_saturation(lid, link.color.spec().bandwidth_mbps + 1.0);
                    Some(QuickFix::SwitchLinkCable { link: lid, color })
                } else {
                    None
                }
            }
            LinkHealth::AdminDown => None,
        }
    }

    /// Total active electrical draw (Watts) across all energized non-supply devices plus the own
    /// overhead draw of energized `Ups`, `Pdu`, and `Ats` units (zero double-counting).
    pub fn total_active_watts(&self) -> u32 {
        self.devices
            .values()
            .filter(|d| {
                d.is_powered()
                    && (!d.kind.can_supply_power()
                        || matches!(d.kind, NodeKind::Ups | NodeKind::Pdu | NodeKind::Ats))
            })
            .map(|d| d.power_draw_watts())
            .fold(0u32, u32::saturating_add)
    }

    /// Reset transient runtime state (in-flight frames, MAC/ARP tables, DHCP leases, logs, link stats, LB/NAT sessions) while keeping topology.
    pub fn reset_runtime_state(&mut self) {
        self.current_tick = 0;
        self.in_flight.clear();
        self.events.clear();
        self.syslog.clear();
        self.visual_drops.clear();
        self.visual_ripples.clear();
        self.active_storm_loops.clear();
        self.storm_switch_visits.clear();
        self.storm_packet_counts.clear();
        self.link_bw_entries.clear();
        self.ambient_packets.clear();
        self.flow_last_tick.clear();
        self.lb_sessions.clear();
        self.nat_sessions.clear();
        self.pf_reverse_sessions.clear();
        self.cloud_return_routes.clear();
        self.ats_active_feed.clear();
        self.ups_low_warned.clear();
        self.link_fault_state.clear();
        self.ddos_seen_ticks.clear();
        self.forced_wan_backup.clear();
        self.syslog_debounce.clear();
        self.dhcp_pending_offers.clear();
        self.next_syslog_id = 1;
        self.next_traffic_seq = 1;
        self.next_ephemeral_port = 49152;
        for link in self.links.values_mut() {
            link.current_mbps = 0.0;
            link.utilization_pct = 0.0;
            link.saturated_drops = 0;
        }
        for d in self.devices.values_mut() {
            d.reset_runtime_state();
        }
        for t in self.vpn_tunnels.values_mut() {
            t.active = false;
        }
        for r in self.automation_rules.values_mut() {
            r.last_fired_tick = None;
            r.fire_count = 0;
        }
        self.recompute_power_grid_internal(false, false);
    }

    /// Produce a clean persistent clone of `dev` for JSON export or clipboard serialization,
    /// stripping ephemeral DHCP leases and runtime caches so serde round-trips never convert
    /// leased addresses/gateway/DNS into static configuration.
    fn sanitize_device_for_serialization(dev: &Device) -> Device {
        let mut clean = dev.clone();
        clean.default_gateway = dev.static_default_gateway();
        clean.dhcp_leased_gateway = None;
        clean.dns_server_ip = dev.static_dns_server_ip();
        clean.dhcp_leased_dns = None;
        clean.arp_cache.clear();
        clean.mac_table.clear();
        clean.pending_arp.clear();
        clean.pending_dns_pings.clear();
        clean.routing_table.ospf_routes.clear();
        clean.routing_table.vpn_routes.clear();
        if let Some(wf) = &mut clean.wan_failover {
            wf.active_path = WanActivePath::default();
        }
        if let Some(dhcp) = &mut clean.dhcp_server {
            dhcp.leases.clear();
        }
        if let Some(lb) = &mut clean.lb_config {
            lb.clear_runtime_state();
        }
        for p in &mut clean.ports {
            if p.dhcp_client {
                p.ip = None;
                p.subnet_mask = None;
            }
            p.stp_role = PortStpRole::Forwarding;
            p.last_activity_tick = None;
            p.dhcp_discover_sent = false;
            p.dhcp_request_sent = false;
            p.dhcp_renewing = false;
            for sub in &mut p.sub_interfaces {
                if let Some(pool) = &mut sub.dhcp_pool {
                    pool.leases.clear();
                }
            }
        }
        clean
    }

    pub fn export_json(&self, name: impl Into<String>) -> Result<String, String> {
        let topo = TopologyFile {
            version: TopologyFile::CURRENT_VERSION,
            name: name.into(),
            racks: self.racks.values().cloned().collect(),
            devices: self
                .devices
                .values()
                .map(Self::sanitize_device_for_serialization)
                .collect(),
            links: self.links.values().cloned().collect(),
            power_links: self.power_links.values().cloned().collect(),
            zones: self.zones.values().cloned().collect(),
            notes: self.notes.values().cloned().collect(),
            flows: self.flows.values().cloned().collect(),
            ambient_traffic_enabled: self.ambient_traffic_enabled,
            vpn_tunnels: self.vpn_tunnels.values().cloned().collect(),
            automation_rules: self.automation_rules.values().cloned().collect(),
        };
        serde_json::to_string_pretty(&topo).map_err(|e| format!("Failed to serialize topology: {e}"))
    }

    pub fn import_json(&mut self, json: &str) -> Result<(), String> {
        let cleaned = json.trim_start_matches('\u{feff}').trim();
        let topo: TopologyFile = serde_json::from_str(cleaned)
            .map_err(|e| format!("Failed to parse topology JSON: {e}"))?;

        self.clear_all();

        let mut max_rack = 0u64;
        let mut max_node = 0u64;
        let mut max_port = 0u64;
        let mut max_link = 0u64;
        let mut max_plink = 0u64;
        let mut max_zone = 0u64;
        let mut max_note = 0u64;
        let mut max_flow = 0u64;
        let mut max_vpn = 0u64;
        let mut max_rule = 0u64;
        let mut max_mac_seq = 0u64;

        for rack in topo.racks {
            max_rack = max_rack.max(rack.id.0);
            self.racks.insert(rack.id, rack);
        }

        for zone in topo.zones {
            max_zone = max_zone.max(zone.id.0);
            self.zones.insert(zone.id, zone);
        }

        for note in topo.notes {
            max_note = max_note.max(note.id.0);
            self.notes.insert(note.id, note);
        }

        for mut dev in topo.devices {
            max_node = max_node.max(dev.id.0);
            if let Some(m) = dev.rack_mount {
                if !self.racks.contains_key(&m.rack_id) {
                    dev.rack_mount = None;
                }
            }
            for p in &mut dev.ports {
                max_port = max_port.max(p.id.0);
                if p.mac.0[0] == 0x02 && p.mac.0[1] == 0xAF && p.mac.0[2] == 0x10 {
                    let seq = ((p.mac.0[3] as u64) << 16)
                        | ((p.mac.0[4] as u64) << 8)
                        | (p.mac.0[5] as u64);
                    max_mac_seq = max_mac_seq.max(seq);
                }
                p.link_id = None;
                p.stp_role = PortStpRole::Forwarding;
                p.last_activity_tick = None;
                p.dhcp_discover_sent = false;
                p.dhcp_request_sent = false;
                p.dhcp_renewing = false;
                for sub in &mut p.sub_interfaces {
                    if let Some(pool) = &mut sub.dhcp_pool {
                        pool.leases.clear();
                    }
                }
            }
            let valid_ports: BTreeSet<PortId> = dev.ports.iter().map(|p| p.id).collect();
            for r in &mut dev.routing_table.routes {
                if let Some(pid) = r.out_port {
                    if !valid_ports.contains(&pid) {
                        r.out_port = None;
                    }
                }
            }
            if let Some(wp) = dev.firewall.wan_port {
                if !valid_ports.contains(&wp) {
                    dev.firewall.wan_port = None;
                }
            }
            if let Some(wf) = &mut dev.wan_failover {
                if let Some(p) = wf.primary_port {
                    if !valid_ports.contains(&p) {
                        wf.primary_port = None;
                    }
                }
                if let Some(b) = wf.backup_port {
                    if !valid_ports.contains(&b) {
                        wf.backup_port = None;
                    }
                }
                wf.active_path = WanActivePath::default();
            }
            if dev.kind.can_supply_power() && dev.power.max_watts == 0 {
                dev.power = PowerState::default_for(dev.kind);
            }
            if dev.kind.is_poe_pse() && dev.power.poe_budget_watts == 0 {
                dev.power.poe_budget_watts = PowerState::default_for(dev.kind).poe_budget_watts;
            }
            if dev.kind == NodeKind::CircuitBreaker && dev.power.circuits.is_empty() {
                dev.power.circuits = BreakerCircuit::default_panel_circuits();
            }
            dev.power.battery_pct = if dev.power.battery_pct.is_finite() {
                dev.power.battery_pct.clamp(0.0, 100.0)
            } else {
                100.0
            };
            if let Some(dhcp) = &mut dev.dhcp_server {
                dhcp.leases.clear();
            }
            if dev.kind == NodeKind::LoadBalancer && dev.lb_config.is_none() {
                dev.lb_config = Some(LoadBalancerConfig::default());
            }
            if let Some(lb) = &mut dev.lb_config {
                lb.clear_runtime_state();
            }
            dev.mac_table.clear();
            dev.arp_cache.clear();
            dev.routing_table.ospf_routes.clear();
            dev.routing_table.vpn_routes.clear();
            dev.stp_is_root = false;
            dev.stp_root_bridge = None;
            dev.pending_arp.clear();
            dev.pending_dns_pings.clear();
            dev.next_icmp_seq = 1;
            dev.next_dns_id = 1;
            dev.dhcp_leased_gateway = None;
            dev.dhcp_leased_dns = None;
            self.devices.insert(dev.id, dev);
        }

        for mut link in topo.links {
            max_link = max_link.max(link.id.0);
            link.current_mbps = 0.0;
            link.utilization_pct = 0.0;
            link.saturated_drops = 0;
            if link.node_a == link.node_b {
                continue;
            }
            if let (Some(da), Some(db)) = (
                self.devices.get(&link.node_a),
                self.devices.get(&link.node_b),
            ) {
                if da.port(link.port_a).is_some_and(|p| p.link_id.is_none())
                    && db.port(link.port_b).is_some_and(|p| p.link_id.is_none())
                {
                    if let Some(pa) = self
                        .devices
                        .get_mut(&link.node_a)
                        .and_then(|d| d.port_mut(link.port_a))
                    {
                        pa.link_id = Some(link.id);
                    }
                    if let Some(pb) = self
                        .devices
                        .get_mut(&link.node_b)
                        .and_then(|d| d.port_mut(link.port_b))
                    {
                        pb.link_id = Some(link.id);
                    }
                    self.links.insert(link.id, link);
                }
            }
        }

        let mut used_panel_slots: BTreeMap<NodeId, BTreeSet<u8>> = BTreeMap::new();
        for mut pl in topo.power_links {
            max_plink = max_plink.max(pl.id.0);
            if self.devices.contains_key(&pl.source_node)
                && self.devices.contains_key(&pl.target_node)
            {
                if self
                    .devices
                    .get(&pl.source_node)
                    .is_some_and(|d| d.kind == NodeKind::CircuitBreaker)
                {
                    let used = used_panel_slots.entry(pl.source_node).or_default();
                    let valid_slot = pl
                        .source_circuit
                        .filter(|s| (1..=6).contains(s) && !used.contains(s));
                    let chosen = valid_slot.or_else(|| (1..=6).find(|s| !used.contains(s)));
                    if let Some(s) = chosen {
                        used.insert(s);
                        pl.source_circuit = Some(s);
                    }
                }
                self.power_links.insert(pl.id, pl);
            }
        }

        for mut flow in topo.flows {
            max_flow = max_flow.max(flow.id.0);
            if self.devices.contains_key(&flow.src_node) {
                flow.rate_mbps = if flow.rate_mbps.is_finite() {
                    flow.rate_mbps.clamp(0.0, 1_000_000.0)
                } else {
                    0.0
                };
                flow.interval_ticks = flow.interval_ticks.max(1);
                self.flows.insert(flow.id, flow);
            }
        }
        self.ambient_traffic_enabled = topo.ambient_traffic_enabled;

        for mut tunnel in topo.vpn_tunnels {
            max_vpn = max_vpn.max(tunnel.id.0);
            tunnel.active = false;
            if self.devices.contains_key(&tunnel.node_a) && self.devices.contains_key(&tunnel.node_b)
            {
                self.vpn_tunnels.insert(tunnel.id, tunnel);
            }
        }

        for mut rule in topo.automation_rules {
            max_rule = max_rule.max(rule.id.0);
            rule.last_fired_tick = None;
            rule.fire_count = 0;
            let trigger_valid = match &mut rule.trigger {
                RuleTrigger::NodeLostPower(n)
                | RuleTrigger::BreakerTripped(n)
                | RuleTrigger::DdosDetected(n) => self.devices.contains_key(n),
                RuleTrigger::UpsBatteryBelow { ups, pct } => {
                    if !pct.is_finite() {
                        *pct = 20.0;
                    }
                    self.devices.contains_key(ups)
                }
                RuleTrigger::LinkDown(lid) => self.links.contains_key(lid),
                RuleTrigger::LinkCongested { link, pct } => {
                    if !pct.is_finite() {
                        *pct = 90.0;
                    }
                    self.links.contains_key(link)
                }
            };
            let action_valid = match &rule.action {
                RuleAction::SetPowerSwitch { node, .. }
                | RuleAction::ResetAllBreakers(node)
                | RuleAction::ToggleWafShield { node, .. }
                | RuleAction::SwitchWanToBackup(node) => self.devices.contains_key(node),
                RuleAction::LogNocAlert(_) => true,
            };
            if trigger_valid && action_valid {
                self.automation_rules.insert(rule.id, rule);
            }
        }

        self.next_rack_id = max_rack + 1;
        self.next_node_id = max_node + 1;
        self.next_port_id = max_port + 1;
        self.next_link_id = max_link + 1;
        self.next_power_link_id = max_plink + 1;
        self.next_zone_id = max_zone + 1;
        self.next_note_id = max_note + 1;
        self.next_flow_id = max_flow + 1;
        self.next_vpn_tunnel_id = max_vpn + 1;
        self.next_rule_id = max_rule + 1;
        self.next_mac_seq = max_mac_seq.max(max_port).saturating_add(1);
        self.recompute_power_grid_internal(false, false);
        Ok(())
    }

    /// Capture the current editable topology state for Undo / Redo.
    pub fn snapshot(&self) -> TopologySnapshot {
        TopologySnapshot {
            racks: self.racks.clone(),
            devices: self.devices.clone(),
            links: self.links.clone(),
            power_links: self.power_links.clone(),
            zones: self.zones.clone(),
            notes: self.notes.clone(),
            flows: self.flows.clone(),
            ambient_traffic_enabled: self.ambient_traffic_enabled,
            vpn_tunnels: self.vpn_tunnels.clone(),
            automation_rules: self.automation_rules.clone(),
            next_rack_id: self.next_rack_id,
            next_node_id: self.next_node_id,
            next_port_id: self.next_port_id,
            next_link_id: self.next_link_id,
            next_power_link_id: self.next_power_link_id,
            next_zone_id: self.next_zone_id,
            next_note_id: self.next_note_id,
            next_flow_id: self.next_flow_id,
            next_vpn_tunnel_id: self.next_vpn_tunnel_id,
            next_rule_id: self.next_rule_id,
            next_mac_seq: self.next_mac_seq,
        }
    }

    /// Restore a previously captured topology snapshot, clearing transient in-flight visuals.
    pub fn restore_snapshot(&mut self, snap: &TopologySnapshot) {
        self.racks = snap.racks.clone();
        self.devices = snap.devices.clone();
        self.links = snap.links.clone();
        self.power_links = snap.power_links.clone();
        self.zones = snap.zones.clone();
        self.notes = snap.notes.clone();
        self.flows = snap.flows.clone();
        self.ambient_traffic_enabled = snap.ambient_traffic_enabled;
        self.vpn_tunnels = snap.vpn_tunnels.clone();
        self.automation_rules = snap.automation_rules.clone();
        self.next_rack_id = snap.next_rack_id;
        self.next_node_id = snap.next_node_id;
        self.next_port_id = snap.next_port_id;
        self.next_link_id = snap.next_link_id;
        self.next_power_link_id = snap.next_power_link_id;
        self.next_zone_id = snap.next_zone_id;
        self.next_note_id = snap.next_note_id;
        self.next_flow_id = snap.next_flow_id;
        self.next_vpn_tunnel_id = snap.next_vpn_tunnel_id;
        self.next_rule_id = snap.next_rule_id;
        self.next_mac_seq = snap.next_mac_seq;

        self.in_flight.clear();
        self.visual_drops.clear();
        self.visual_ripples.clear();
        self.active_storm_loops.clear();
        self.storm_switch_visits.clear();
        self.storm_packet_counts.clear();
        self.link_bw_entries.clear();
        self.ambient_packets.clear();
        self.flow_last_tick.clear();
        self.lb_sessions.clear();
        self.nat_sessions.clear();
        self.pf_reverse_sessions.clear();
        self.cloud_return_routes.clear();
        self.ats_active_feed.clear();
        self.ups_low_warned.clear();
        self.link_fault_state.clear();
        self.ddos_seen_ticks.clear();
        self.forced_wan_backup.clear();
        self.syslog_debounce.clear();
        self.dhcp_pending_offers.clear();
        for link in self.links.values_mut() {
            link.current_mbps = 0.0;
            link.utilization_pct = 0.0;
            link.saturated_drops = 0;
        }
        for dev in self.devices.values_mut() {
            dev.pending_arp.clear();
            dev.pending_dns_pings.clear();
            dev.routing_table.ospf_routes.clear();
            dev.routing_table.vpn_routes.clear();
            if let Some(wf) = &mut dev.wan_failover {
                wf.active_path = WanActivePath::default();
            }
            if let Some(lb) = &mut dev.lb_config {
                lb.clear_runtime_state();
            }
            for p in &mut dev.ports {
                p.dhcp_discover_sent = false;
                p.dhcp_request_sent = false;
                p.dhcp_renewing = false;
            }
        }
        for t in self.vpn_tunnels.values_mut() {
            t.active = false;
        }
        for r in self.automation_rules.values_mut() {
            r.last_fired_tick = None;
            r.fire_count = 0;
        }
        self.recompute_power_grid_internal(false, false);
    }

    /// Copy the selected racks and devices (plus any devices inside selected racks and
    /// any patch cables / power cords connecting two copied devices) into a [`ClipboardData`].
    pub fn copy_selection(&self, rack_ids: &[RackId], node_ids: &[NodeId]) -> ClipboardData {
        self.copy_selection_options(rack_ids, node_ids, true)
    }

    /// Copy the selected racks and devices into a [`ClipboardData`], optionally omitting
    /// all patch cables and AC power cords when `include_cables` is `false`.
    pub fn copy_selection_options(
        &self,
        rack_ids: &[RackId],
        node_ids: &[NodeId],
        include_cables: bool,
    ) -> ClipboardData {
        let selected_rack_set: BTreeSet<RackId> = rack_ids
            .iter()
            .copied()
            .filter(|rid| self.racks.contains_key(rid))
            .collect();

        let mut copied_node_set: BTreeSet<NodeId> = BTreeSet::new();
        for &nid in node_ids {
            if self.devices.contains_key(&nid) {
                copied_node_set.insert(nid);
            }
        }
        for dev in self.devices.values() {
            if let Some(m) = dev.rack_mount {
                if selected_rack_set.contains(&m.rack_id) {
                    copied_node_set.insert(dev.id);
                }
            }
        }

        let racks: Vec<Rack> = selected_rack_set
            .iter()
            .filter_map(|rid| self.racks.get(rid).cloned())
            .collect();

        let devices: Vec<Device> = copied_node_set
            .iter()
            .filter_map(|nid| self.devices.get(nid).map(Self::sanitize_device_for_serialization))
            .collect();

        let links: Vec<Link> = if include_cables {
            self.links
                .values()
                .filter(|l| {
                    copied_node_set.contains(&l.node_a) && copied_node_set.contains(&l.node_b)
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        let power_links: Vec<PowerLink> = if include_cables {
            self.power_links
                .values()
                .filter(|pl| {
                    copied_node_set.contains(&pl.source_node)
                        && copied_node_set.contains(&pl.target_node)
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        // Compute world-space bounding-box center for placement during paste.
        let mut bounds = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        let include_pt = |b: &mut (f32, f32, f32, f32), p: Vec2| {
            b.0 = b.0.min(p.x);
            b.1 = b.1.max(p.x);
            b.2 = b.2.min(p.y);
            b.3 = b.3.max(p.y);
        };

        for r in &racks {
            include_pt(&mut bounds, r.position);
        }
        for d in &devices {
            if d.rack_mount.is_none() {
                include_pt(&mut bounds, d.position);
            }
        }
        if !bounds.0.is_finite() {
            for d in &devices {
                if let Some(m) = d.rack_mount {
                    if let Some(r) = self.racks.get(&m.rack_id) {
                        include_pt(&mut bounds, r.position);
                    }
                }
            }
        }

        let anchor = if bounds.0.is_finite() {
            Vec2::new((bounds.0 + bounds.1) * 0.5, (bounds.2 + bounds.3) * 0.5)
        } else {
            Vec2::new(0.0, 0.0)
        };

        ClipboardData {
            racks,
            devices,
            links,
            power_links,
            anchor,
        }
    }

    /// Paste a [`ClipboardData`] payload shifted by `delta` in world coordinates.
    /// Generates fresh unique IDs, MAC addresses, and names while preserving configuration,
    /// rack mounting, and internal patch cables & AC power cords.
    pub fn paste_clipboard(
        &mut self,
        clip: &ClipboardData,
        delta: Vec2,
        preferred_rack: Option<RackId>,
    ) -> PasteResult {
        let mut result = PasteResult::default();
        if clip.is_empty() {
            return result;
        }

        let mut existing_rack_names: BTreeSet<String> =
            self.racks.values().map(|r| r.name.clone()).collect();
        let mut existing_dev_names: BTreeSet<String> =
            self.devices.values().map(|d| d.name.clone()).collect();

        let mut rack_map: BTreeMap<RackId, RackId> = BTreeMap::new();
        for orig_rack in &clip.racks {
            let new_rid = RackId(self.next_rack_id);
            self.next_rack_id += 1;
            let new_name = next_unique_copy_name(&existing_rack_names, &orig_rack.name);
            existing_rack_names.insert(new_name.clone());

            let new_rack = Rack {
                id: new_rid,
                name: new_name,
                position: Vec2::new(orig_rack.position.x + delta.x, orig_rack.position.y + delta.y),
                u_slots: orig_rack.u_slots,
            };
            self.racks.insert(new_rid, new_rack);
            rack_map.insert(orig_rack.id, new_rid);
            result.racks.push(new_rid);
        }

        let mut node_map: BTreeMap<NodeId, NodeId> = BTreeMap::new();
        let mut port_map: BTreeMap<(NodeId, PortId), PortId> = BTreeMap::new();

        for orig_dev in &clip.devices {
            // Determine target rack mount or floor placement.
            let (target_mount, target_pos, is_top_level) = if let Some(m) = orig_dev.rack_mount {
                if let Some(&new_rid) = rack_map.get(&m.rack_id) {
                    let rpos = self.racks[&new_rid].position;
                    (
                        Some(RackMount {
                            rack_id: new_rid,
                            slot_u: m.slot_u,
                        }),
                        rpos,
                        false,
                    )
                } else {
                    // Individually copied rack-mounted hardware: find an open slot in preferred/original/any rack.
                    let height_u = orig_dev.rack_units().unwrap_or(1);
                    let slot_found = preferred_rack
                        .and_then(|rid| self.first_available_slot(rid, height_u).map(|u| (rid, u)))
                        .or_else(|| {
                            self.first_available_slot(m.rack_id, height_u)
                                .map(|u| (m.rack_id, u))
                        })
                        .or_else(|| {
                            self.racks.keys().find_map(|&rid| {
                                self.first_available_slot(rid, height_u).map(|u| (rid, u))
                            })
                        });
                    if let Some((rid, slot_u)) = slot_found {
                        let rpos = self.racks[&rid].position;
                        (Some(RackMount { rack_id: rid, slot_u }), rpos, true)
                    } else {
                        result.skipped_rack_devices += 1;
                        continue;
                    }
                }
            } else {
                (
                    None,
                    Vec2::new(orig_dev.position.x + delta.x, orig_dev.position.y + delta.y),
                    true,
                )
            };

            let new_nid = NodeId(self.next_node_id);
            self.next_node_id += 1;

            let new_name = next_unique_copy_name(&existing_dev_names, &orig_dev.name);
            existing_dev_names.insert(new_name.clone());
            let new_hostname = new_name.to_lowercase();

            let mut new_ports = Vec::with_capacity(orig_dev.ports.len());
            for orig_port in &orig_dev.ports {
                let new_pid = PortId(self.next_port_id);
                self.next_port_id += 1;
                let new_mac = MacAddr::from_seq(self.next_mac_seq);
                self.next_mac_seq += 1;
                port_map.insert((orig_dev.id, orig_port.id), new_pid);

                let mut new_subs = orig_port.sub_interfaces.clone();
                for sub in &mut new_subs {
                    if let Some(pool) = &mut sub.dhcp_pool {
                        pool.leases.clear();
                    }
                }

                new_ports.push(Port {
                    id: new_pid,
                    name: orig_port.name.clone(),
                    mac: new_mac,
                    ip: if orig_port.dhcp_client { None } else { orig_port.ip },
                    subnet_mask: if orig_port.dhcp_client {
                        None
                    } else {
                        orig_port.subnet_mask
                    },
                    link_id: None,
                    admin_up: orig_port.admin_up,
                    dhcp_client: orig_port.dhcp_client,
                    vlan_mode: orig_port.vlan_mode.clone(),
                    sub_interfaces: new_subs,
                    stp_role: PortStpRole::Forwarding,
                    last_activity_tick: None,
                    dhcp_discover_sent: false,
                    dhcp_request_sent: false,
                    dhcp_renewing: false,
                });
            }

            let mut new_routes = orig_dev.routing_table.clone();
            new_routes.ospf_routes.clear();
            new_routes.vpn_routes.clear();
            for route in &mut new_routes.routes {
                if let Some(old_pid) = route.out_port {
                    route.out_port = port_map.get(&(orig_dev.id, old_pid)).copied();
                }
            }

            let mut new_wan_failover = orig_dev.wan_failover.clone();
            if let Some(wf) = &mut new_wan_failover {
                if let Some(old_p) = wf.primary_port {
                    wf.primary_port = port_map.get(&(orig_dev.id, old_p)).copied();
                }
                if let Some(old_b) = wf.backup_port {
                    wf.backup_port = port_map.get(&(orig_dev.id, old_b)).copied();
                }
                wf.active_path = WanActivePath::default();
            }

            let mut new_power = orig_dev.power.clone();
            new_power.is_powered = false;
            new_power.powered_via_poe = false;
            new_power.poe_source_node = None;
            new_power.poe_load_watts = 0;
            new_power.current_load_watts = 0;
            new_power.on_battery = false;
            for c in &mut new_power.circuits {
                c.current_load_watts = 0;
            }

            let mut new_dhcp = orig_dev.dhcp_server.clone();
            if let Some(cfg) = &mut new_dhcp {
                cfg.leases.clear();
            }

            let mut new_firewall = orig_dev.firewall.clone();
            if let Some(old_wan) = new_firewall.wan_port {
                new_firewall.wan_port = port_map.get(&(orig_dev.id, old_wan)).copied();
            }

            let mut new_lb = orig_dev.lb_config.clone();
            if let Some(lb) = &mut new_lb {
                lb.clear_runtime_state();
            }

            let new_dev = Device {
                id: new_nid,
                kind: orig_dev.kind,
                name: new_name,
                hostname: new_hostname,
                position: target_pos,
                rack_mount: target_mount,
                ports: new_ports,
                default_gateway: orig_dev.static_default_gateway(),
                server_role: orig_dev.server_role,
                nas_config: orig_dev.nas_config.clone(),
                power: new_power,
                mac_table: MacTable::default(),
                arp_cache: ArpCache::default(),
                routing_table: new_routes,
                ospf: orig_dev.ospf,
                wan_failover: new_wan_failover,
                firewall: new_firewall,
                dhcp_server: new_dhcp,
                dns_server: orig_dev.dns_server.clone(),
                dns_server_ip: orig_dev.static_dns_server_ip(),
                lb_config: new_lb,
                ddos_mitigation: orig_dev.ddos_mitigation,
                stp_enabled: orig_dev.stp_enabled,
                stp_priority: orig_dev.stp_priority,
                stp_is_root: false,
                stp_root_bridge: None,
                pending_arp: Vec::new(),
                pending_dns_pings: Vec::new(),
                terminal_lines: Vec::new(),
                next_icmp_seq: 1,
                next_dns_id: 1,
                dhcp_leased_gateway: None,
                dhcp_leased_dns: None,
            };

            self.devices.insert(new_nid, new_dev);
            node_map.insert(orig_dev.id, new_nid);
            result.all_nodes.push(new_nid);
            if is_top_level {
                result.top_level_nodes.push(new_nid);
            }
        }

        // Recreate internal patch cables between pasted devices
        for orig_link in &clip.links {
            let (Some(&new_a), Some(&new_b)) = (
                node_map.get(&orig_link.node_a),
                node_map.get(&orig_link.node_b),
            ) else {
                continue;
            };
            let (Some(&new_pa), Some(&new_pb)) = (
                port_map.get(&(orig_link.node_a, orig_link.port_a)),
                port_map.get(&(orig_link.node_b, orig_link.port_b)),
            ) else {
                continue;
            };

            let new_lid = LinkId(self.next_link_id);
            self.next_link_id += 1;

            let shifted_waypoints: Vec<Vec2> = orig_link
                .waypoints
                .iter()
                .map(|wp| Vec2::new(wp.x + delta.x, wp.y + delta.y))
                .collect();

            if let Some(pa) = self.devices.get_mut(&new_a).and_then(|d| d.port_mut(new_pa)) {
                pa.link_id = Some(new_lid);
            }
            if let Some(pb) = self.devices.get_mut(&new_b).and_then(|d| d.port_mut(new_pb)) {
                pb.link_id = Some(new_lid);
            }

            self.links.insert(
                new_lid,
                Link {
                    id: new_lid,
                    node_a: new_a,
                    port_a: new_pa,
                    node_b: new_b,
                    port_b: new_pb,
                    latency_ticks: orig_link.latency_ticks,
                    up: orig_link.up,
                    color: orig_link.color,
                    waypoints: shifted_waypoints,
                    current_mbps: 0.0,
                    utilization_pct: 0.0,
                    saturated_drops: 0,
                },
            );
            result.links.push(new_lid);
        }

        // Recreate internal AC power cords between pasted devices
        for orig_pl in &clip.power_links {
            let (Some(&new_src), Some(&new_dst)) = (
                node_map.get(&orig_pl.source_node),
                node_map.get(&orig_pl.target_node),
            ) else {
                continue;
            };
            let new_plid = PowerLinkId(self.next_power_link_id);
            self.next_power_link_id += 1;

            let shifted_waypoints: Vec<Vec2> = orig_pl
                .waypoints
                .iter()
                .map(|wp| Vec2::new(wp.x + delta.x, wp.y + delta.y))
                .collect();

            self.power_links.insert(
                new_plid,
                PowerLink {
                    id: new_plid,
                    source_node: new_src,
                    target_node: new_dst,
                    source_circuit: orig_pl.source_circuit,
                    waypoints: shifted_waypoints,
                },
            );
            result.power_links.push(new_plid);
        }

        self.recompute_power_grid_internal(false, false);
        result
    }

    /// Trigger a manual DHCP lease discovery/renewal on a powered client device.
    pub fn renew_dhcp(&mut self, node_id: NodeId) -> Result<String, String> {
        let (dev_name, is_powered, is_switch, candidate_ports) = {
            let Some(dev) = self.devices.get(&node_id) else {
                return Err("Device not found".into());
            };
            let dhcp_linked: Vec<PortId> = dev
                .ports
                .iter()
                .filter(|p| p.dhcp_client && p.admin_up && p.link_id.is_some())
                .map(|p| p.id)
                .collect();
            let fallback_linked: Vec<PortId> = if dhcp_linked.is_empty() {
                dev.ports
                    .iter()
                    .find(|p| {
                        p.admin_up
                            && p.link_id.is_some()
                            && Port::is_dhcp_eligible_port_name(&p.name)
                    })
                    .map(|p| vec![p.id])
                    .unwrap_or_default()
            } else {
                dhcp_linked
            };
            (
                dev.name.clone(),
                dev.is_powered(),
                dev.kind.is_layer2_switch(),
                fallback_linked,
            )
        };

        if !is_powered {
            return Err(format!(
                "'{dev_name}' has no power (connect a power cord before renewing DHCP)"
            ));
        }
        if is_switch {
            return Err(format!(
                "Switch '{dev_name}' is Layer 2 only (no DHCP client)"
            ));
        }
        if candidate_ports.is_empty() {
            return Err(format!(
                "'{dev_name}' has no connected network interface for DHCP"
            ));
        }

        let mut sent_names: Vec<String> = Vec::new();
        let mut last_err: Option<String> = None;
        for pid in candidate_ports {
            if let Some(p) = self.devices.get_mut(&node_id).and_then(|d| d.port_mut(pid)) {
                p.dhcp_client = true;
                p.dhcp_renewing = true;
                p.dhcp_discover_sent = false;
                p.dhcp_request_sent = false;
            }
            match self.send_dhcp_discover(node_id, pid) {
                Ok(pname) => sent_names.push(pname),
                Err(e) => last_err = Some(e),
            }
        }

        if sent_names.is_empty() {
            Err(last_err.unwrap_or_else(|| format!("Failed to send DHCP Discover on {dev_name}")))
        } else {
            Ok(format!(
                "DHCP Discover sent on {dev_name}:{}",
                sent_names.join(", ")
            ))
        }
    }

    fn try_auto_dhcp_for_device(&mut self, node_id: NodeId) {
        let port_ids: Vec<PortId> = self
            .devices
            .get(&node_id)
            .filter(|d| d.is_powered() && !d.kind.is_layer2_switch())
            .map(|d| {
                d.ports
                    .iter()
                    .filter(|p| {
                        p.dhcp_client
                            && p.ip.is_none()
                            && p.admin_up
                            && p.link_id.is_some()
                            && !p.dhcp_discover_sent
                    })
                    .map(|p| p.id)
                    .collect()
            })
            .unwrap_or_default();
        for pid in port_ids {
            self.try_auto_dhcp_on_port(node_id, pid);
        }
    }

    fn try_auto_dhcp_on_port(&mut self, node_id: NodeId, port_id: PortId) {
        let eligible = self.devices.get(&node_id).is_some_and(|d| {
            d.is_powered()
                && !d.kind.is_layer2_switch()
                && d.port(port_id).is_some_and(|p| {
                    p.dhcp_client
                        && p.ip.is_none()
                        && p.admin_up
                        && p.link_id.is_some()
                        && !p.dhcp_discover_sent
                })
        });
        if !eligible {
            return;
        }
        // Only auto-trigger when the physical link is currently healthy
        let link_ok = self
            .devices
            .get(&node_id)
            .and_then(|d| d.port(port_id))
            .and_then(|p| p.link_id)
            .is_some_and(|lid| self.link_health(lid).is_ok());
        if !link_ok {
            return;
        }
        let _ = self.send_dhcp_discover(node_id, port_id);
    }

    fn send_dhcp_discover(&mut self, node_id: NodeId, port_id: PortId) -> Result<String, String> {
        let Some((port_name, port_mac)) = self
            .devices
            .get(&node_id)
            .and_then(|d| d.port(port_id))
            .map(|p| (p.name.clone(), p.mac))
        else {
            return Err("Interface not found".into());
        };

        let frame = EthernetFrame {
            id: self.alloc_packet_id(),
            src_mac: port_mac,
            dst_mac: MacAddr::BROADCAST,
            vlan_tag: None,
            encrypted: false,
            ethertype: EtherType::Ipv4,
            payload: L2Payload::Ipv4(Ipv4Packet {
                src_ip: Ipv4Addr::UNSPECIFIED,
                dst_ip: Ipv4Addr::BROADCAST,
                ttl: 64,
                protocol: IpProtocol::Udp,
                payload: L3Payload::Dhcp(DhcpPacket {
                    op: DhcpOp::Discover,
                    client_mac: port_mac,
                    client_node: node_id,
                    client_port: port_id,
                    offered_ip: None,
                    subnet_mask: None,
                    gateway: None,
                    dns_server: None,
                    server_ip: None,
                }),
            }),
        };

        match self.enqueue_frame_on_port(node_id, port_id, frame) {
            Ok(()) => {
                if let Some(p) = self.devices.get_mut(&node_id).and_then(|d| d.port_mut(port_id)) {
                    p.dhcp_discover_sent = true;
                    p.dhcp_request_sent = false;
                }
                self.emit_event(
                    "0.0.0.0",
                    "255.255.255.255",
                    "DHCP-DISC",
                    node_id,
                    &port_name,
                    SimAction::Generated,
                    &format!("Broadcast DHCP Discover from {port_mac} requesting IPv4 lease"),
                    PacketVisualKind::Service,
                );
                Ok(port_name)
            }
            Err(reason) => {
                let fix = self.link_quick_fix_for_port(node_id, port_id);
                self.record_drop_with_fix(
                    node_id,
                    "0.0.0.0",
                    "255.255.255.255",
                    &port_name,
                    "DHCP-DISC",
                    &reason,
                    fix,
                );
                Err(reason)
            }
        }
    }

    /// Ping a target IPv4 address OR hostname (resolving hostnames via DNS first).
    pub fn send_ping_by_name(&mut self, src_node: NodeId, target: &str) -> Result<String, String> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err("Usage: ping <ipv4-or-hostname>".into());
        }
        if let Ok(ip) = Ipv4Addr::from_str(trimmed) {
            self.send_ping(src_node, ip)?;
            return Ok(format!("PING {ip}"));
        }
        self.dispatch_dns_query(src_node, trimmed, false)
    }

    /// Query the configured DNS server for `hostname` and display the result in the terminal.
    pub fn send_nslookup(&mut self, src_node: NodeId, hostname: &str) -> Result<String, String> {
        let trimmed = hostname.trim();
        if trimmed.is_empty() {
            return Err("Usage: nslookup <hostname>".into());
        }
        self.dispatch_dns_query(src_node, trimmed, true)
    }

    fn dispatch_dns_query(
        &mut self,
        src_node: NodeId,
        hostname: &str,
        is_nslookup: bool,
    ) -> Result<String, String> {
        let (node_kind, node_name, is_powered, has_any_ip, explicit_dns, default_gw, query_id) = {
            let Some(dev) = self.devices.get_mut(&src_node) else {
                return Err("Source device not found".into());
            };
            let qid = dev.next_dns_id.max(1);
            dev.next_dns_id = qid.wrapping_add(1).max(1);
            (
                dev.kind,
                dev.name.clone(),
                dev.is_powered(),
                dev.primary_ip().is_some(),
                dev.dns_server_ip,
                dev.default_gateway,
                qid,
            )
        };

        if !is_powered {
            let reason = format!("'{node_name}' has no power (plug in a power cord)");
            self.record_drop_at_node(src_node, "-", hostname, "PWR", "DNS-QRY", &reason);
            return Err(reason);
        }
        if node_kind.is_layer2_switch() {
            let reason = format!("Switch '{node_name}' is Layer 2 only (no IPv4/DNS stack)");
            self.record_drop_at_node(src_node, "-", hostname, "-", "DNS-QRY", &reason);
            return Err(reason);
        }
        if !has_any_ip {
            let fix = self
                .find_lan_dhcp_router_for_node(src_node)
                .map(|router| QuickFix::EnableDhcpOnRouter { router });
            let reason = format!("'{node_name}' has no IPv4 address configured");
            self.record_drop_with_fix(src_node, "-", hostname, "-", "DNS-QRY", &reason, fix);
            return Err(reason);
        }

        // Choose explicit dns_server_ip, or fall back to default_gateway if that gateway has DNS enabled
        let dns_server_ip = explicit_dns.or_else(|| {
            let gw = default_gw?;
            let gw_has_dns = self.devices.values().any(|d| {
                d.is_powered()
                    && d.has_ip(gw)
                    && d.dns_server.as_ref().is_some_and(|cfg| cfg.enabled)
            });
            if gw_has_dns {
                Some(gw)
            } else {
                None
            }
        });

        let Some(dns_ip) = dns_server_ip else {
            let src_ip_str = self
                .devices
                .get(&src_node)
                .and_then(|d| d.primary_ip())
                .map(|ip| ip.to_string())
                .unwrap_or_else(|| "-".into());
            let fix = if default_gw.is_none() {
                self.find_lan_gateway_for_node(src_node)
                    .map(|(_, gw)| QuickFix::SetDefaultGateway {
                        node: src_node,
                        gateway: gw,
                    })
            } else {
                None
            };
            let reason = format!(
                "No DNS server configured on '{node_name}' — set a DNS Server IP or enable DNS on your router"
            );
            self.record_drop_with_fix(
                src_node,
                &src_ip_str,
                hostname,
                "-",
                "DNS-QRY",
                &reason,
                fix,
            );
            return Err(reason);
        };

        // Loopback DNS query (e.g., running ping/nslookup directly on the DNS server router itself)
        if self.devices.get(&src_node).is_some_and(|d| d.has_ip(dns_ip)) {
            let enabled = self
                .devices
                .get(&src_node)
                .and_then(|d| d.dns_server.as_ref())
                .is_some_and(|cfg| cfg.enabled);
            if !enabled {
                let reason = format!("DNS Server is disabled on '{node_name}'");
                self.record_drop_at_node(
                    src_node,
                    &dns_ip.to_string(),
                    &dns_ip.to_string(),
                    "lo0",
                    "DNS-QRY",
                    &reason,
                );
                return Err(reason);
            }
            let resolved = self.resolve_dns_name(src_node, hostname);
            self.emit_event(
                &dns_ip.to_string(),
                &dns_ip.to_string(),
                "DNS-QRY",
                src_node,
                "lo0",
                SimAction::Delivered,
                &format!("Local DNS query for '{hostname}'"),
                PacketVisualKind::Service,
            );
            self.complete_dns_resolution(src_node, "lo0", dns_ip, dns_ip, hostname, resolved, is_nslookup);
            return Ok(format!("Local DNS query completed for '{hostname}'"));
        }

        match self.resolve_route(src_node, dns_ip) {
            RouteResolution::NoRoute => {
                let src_ip_str = self.devices[&src_node]
                    .primary_ip()
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "-".into());
                let (reason, fix) = self.no_route_reason_and_fix(src_node, dns_ip);
                self.record_drop_with_fix(
                    src_node,
                    &src_ip_str,
                    &dns_ip.to_string(),
                    "-",
                    "DNS-QRY",
                    &reason,
                    fix,
                );
                Err(reason)
            }
            RouteResolution::Resolved {
                out_port,
                next_hop,
                vlan_tag,
                src_ip,
                vpn_peer,
            } => {
                let Some(src_ip) = src_ip else {
                    let reason = "Selected egress interface has no IPv4 address".to_string();
                    self.record_drop_at_node(
                        src_node,
                        "-",
                        &dns_ip.to_string(),
                        "-",
                        "DNS-QRY",
                        &reason,
                    );
                    return Err(reason);
                };

                let now = self.current_tick;
                if let Some(d) = self.devices.get_mut(&src_node) {
                    d.pending_dns_pings.push(PendingDnsPing {
                        query_id,
                        hostname: hostname.to_string(),
                        dns_server_ip: dns_ip,
                        queued_tick: now,
                        timeout_tick: now.saturating_add(DNS_TIMEOUT_TICKS),
                        is_nslookup,
                    });
                    if is_nslookup {
                        d.push_terminal_line(format!(
                            "Server:  {dns_ip} (querying '{hostname}'...)"
                        ));
                    } else {
                        d.push_terminal_line(format!(
                            "Resolving '{hostname}' via DNS server {dns_ip}..."
                        ));
                    }
                }

                let ip_pkt = Ipv4Packet {
                    src_ip,
                    dst_ip: dns_ip,
                    ttl: 64,
                    protocol: IpProtocol::Udp,
                    payload: L3Payload::Dns(DnsPacket {
                        id: query_id,
                        kind: DnsKind::Query {
                            name: hostname.to_string(),
                        },
                        origin_node: src_node,
                        is_nslookup,
                    }),
                };

                let send_res = if let Some(peer_id) = vpn_peer {
                    self.transmit_vpn_frame(src_node, peer_id, ip_pkt, true)
                } else {
                    self.transmit_ipv4_on_port(
                        src_node,
                        out_port,
                        next_hop,
                        vlan_tag,
                        Some(src_ip),
                        ip_pkt,
                        true,
                    )
                };
                if let Err(e) = send_res {
                    if let Some(d) = self.devices.get_mut(&src_node) {
                        d.pending_dns_pings.retain(|p| p.query_id != query_id);
                    }
                    return Err(e);
                }

                Ok(format!("DNS query sent for '{hostname}' to {dns_ip}"))
            }
        }
    }

    fn no_route_reason_and_fix(&self, node_id: NodeId, dst_ip: Ipv4Addr) -> (String, Option<QuickFix>) {
        let dev_name = self
            .devices
            .get(&node_id)
            .map(|d| d.name.as_str())
            .unwrap_or("Device");
        let missing_gw = self
            .devices
            .get(&node_id)
            .is_some_and(|d| d.default_gateway.is_none());
        if let Some((_, gw_ip)) = self.find_lan_gateway_for_node(node_id) {
            let reason = if missing_gw {
                format!(
                    "No route to {dst_ip}: '{dev_name}' has no Default Gateway (router available at {gw_ip})"
                )
            } else {
                format!(
                    "No route to {dst_ip}: Default Gateway on '{dev_name}' is unreachable (router on subnet is {gw_ip})"
                )
            };
            (
                reason,
                Some(QuickFix::SetDefaultGateway {
                    node: node_id,
                    gateway: gw_ip,
                }),
            )
        } else {
            (format!("No route to host {dst_ip}"), None)
        }
    }

    /// Dispatch an ICMP Echo Request from `src_node` to `dst_node`'s first configured IPv4 address.
    pub fn send_ping_between_nodes(
        &mut self,
        src_node: NodeId,
        dst_node: NodeId,
    ) -> Result<(), String> {
        let Some(target) = self.devices.get(&dst_node) else {
            return Err("Target device does not exist".into());
        };
        let target_name = target.name.clone();
        let Some(dst_ip) = target.primary_ip() else {
            let fix = self
                .find_lan_dhcp_router_for_node(dst_node)
                .map(|router| QuickFix::EnableDhcpOnRouter { router });
            let reason = format!("Target '{target_name}' has no IPv4 address configured");
            self.record_drop_with_fix(dst_node, "-", "-", "-", "ICMP-REQ", &reason, fix);
            return Err(reason);
        };
        self.send_ping(src_node, dst_ip)
    }

    /// Dispatch a standard ICMP Echo Request (TTL=64) from `src_node` to `dst_ip`.
    pub fn send_ping(&mut self, src_node: NodeId, dst_ip: Ipv4Addr) -> Result<(), String> {
        self.dispatch_icmp_probe(src_node, dst_ip, 64, false)
    }

    /// Dispatch a traceroute (starting at TTL=1) from `src_node` to `dst_ip`.
    pub fn send_traceroute(&mut self, src_node: NodeId, dst_ip: Ipv4Addr) -> Result<(), String> {
        if let Some(d) = self.devices.get_mut(&src_node) {
            d.push_terminal_line(format!(
                "traceroute to {dst_ip}, {MAX_TRACEROUTE_HOPS} hops max"
            ));
        }
        self.dispatch_icmp_probe(src_node, dst_ip, 1, true)
    }

    fn dispatch_icmp_probe(
        &mut self,
        src_node: NodeId,
        dst_ip: Ipv4Addr,
        ttl: u8,
        is_traceroute: bool,
    ) -> Result<(), String> {
        let (node_kind, node_name, is_powered, has_any_ip, is_self_ip, seq) = {
            let Some(dev) = self.devices.get_mut(&src_node) else {
                return Err("Source device not found".into());
            };
            let seq = dev.next_icmp_seq;
            dev.next_icmp_seq = dev.next_icmp_seq.wrapping_add(1).max(1);
            (
                dev.kind,
                dev.name.clone(),
                dev.is_powered(),
                dev.primary_ip().is_some(),
                dev.has_ip(dst_ip),
                seq,
            )
        };

        if !is_powered {
            let reason = format!("'{node_name}' has no power (plug in a power cord)");
            self.record_drop_at_node(src_node, "-", &dst_ip.to_string(), "PWR", "ICMP-REQ", &reason);
            if let Some(d) = self.devices.get_mut(&src_node) {
                d.push_terminal_line(format!("Error: {reason}"));
            }
            return Err(reason);
        }

        if node_kind.is_layer2_switch() {
            let reason = format!("Switch '{node_name}' is Layer 2 only (no IPv4 stack)");
            self.record_drop_at_node(src_node, "-", &dst_ip.to_string(), "-", "ICMP-REQ", &reason);
            return Err(reason);
        }

        if !has_any_ip {
            let fix = self
                .find_lan_dhcp_router_for_node(src_node)
                .map(|router| QuickFix::EnableDhcpOnRouter { router });
            let reason = format!("'{node_name}' has no IPv4 address configured");
            self.record_drop_with_fix(
                src_node,
                "-",
                &dst_ip.to_string(),
                "-",
                "ICMP-REQ",
                &reason,
                fix,
            );
            if let Some(d) = self.devices.get_mut(&src_node) {
                d.push_terminal_line(format!("ping: {reason}"));
            }
            return Err(reason);
        }

        if is_self_ip {
            let ip_str = dst_ip.to_string();
            self.emit_event(
                &ip_str,
                &ip_str,
                "ICMP-REP",
                src_node,
                "lo0",
                SimAction::Delivered,
                "Loopback ping reply (0 ticks)",
                PacketVisualKind::IcmpReply,
            );
            self.push_ripple(src_node, PacketVisualKind::IcmpReply);
            if let Some(d) = self.devices.get_mut(&src_node) {
                d.push_terminal_line(format!(
                    "64 bytes from {dst_ip}: icmp_seq={seq} ttl=64 time=0 ticks (loopback)"
                ));
            }
            return Ok(());
        }

        match self.resolve_route(src_node, dst_ip) {
            RouteResolution::NoRoute => {
                let src_ip_str = self.devices[&src_node]
                    .primary_ip()
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "-".into());
                let (reason, fix) = self.no_route_reason_and_fix(src_node, dst_ip);
                self.record_drop_with_fix(
                    src_node,
                    &src_ip_str,
                    &dst_ip.to_string(),
                    "-",
                    if is_traceroute { "TRACEROUTE" } else { "ICMP-REQ" },
                    &reason,
                    fix,
                );
                if let Some(d) = self.devices.get_mut(&src_node) {
                    d.push_terminal_line(format!("connect: {reason}"));
                }
                Err(reason)
            }
            RouteResolution::Resolved {
                out_port,
                next_hop,
                vlan_tag,
                src_ip,
                vpn_peer,
            } => {
                let Some(src_ip) = src_ip else {
                    let reason = "Selected egress interface has no IPv4 address".to_string();
                    self.record_drop_at_node(
                        src_node,
                        "-",
                        &dst_ip.to_string(),
                        "-",
                        "ICMP-REQ",
                        &reason,
                    );
                    return Err(reason);
                };

                if !is_traceroute {
                    if let Some(d) = self.devices.get_mut(&src_node) {
                        d.push_terminal_line(format!("PING {dst_ip} from {src_ip} (seq={seq})"));
                    }
                }

                let icmp = IcmpPacket {
                    kind: IcmpKind::EchoRequest,
                    identifier: src_node.0 as u16,
                    sequence: seq,
                    origin_node: src_node,
                    is_traceroute,
                    traceroute_target: if is_traceroute { Some(dst_ip) } else { None },
                    sent_ttl: ttl,
                    sent_tick: self.current_tick,
                };
                let ip_pkt = Ipv4Packet {
                    src_ip,
                    dst_ip,
                    ttl,
                    protocol: IpProtocol::Icmp,
                    payload: L3Payload::Icmp(icmp),
                };

                if let Some(peer_id) = vpn_peer {
                    self.transmit_vpn_frame(src_node, peer_id, ip_pkt, true)
                } else {
                    self.transmit_ipv4_on_port(
                        src_node,
                        out_port,
                        next_hop,
                        vlan_tag,
                        Some(src_ip),
                        ip_pkt,
                        true,
                    )
                }
            }
        }
    }

    /// Add a recurring synthetic traffic flow to the topology.
    pub fn add_traffic_flow(
        &mut self,
        name: String,
        src_node: NodeId,
        dst_ip: Ipv4Addr,
        kind: TrafficKind,
        rate_mbps: f32,
        interval_ticks: u64,
    ) -> FlowId {
        let id = FlowId(self.next_flow_id);
        self.next_flow_id += 1;
        let flow = TrafficFlow {
            id,
            name,
            src_node,
            dst_ip,
            kind,
            rate_mbps: if rate_mbps.is_finite() {
                rate_mbps.clamp(0.0, 1_000_000.0)
            } else {
                0.0
            },
            interval_ticks: interval_ticks.max(1),
            enabled: true,
        };
        self.flows.insert(id, flow);
        id
    }

    /// Remove a recurring traffic flow.
    pub fn remove_traffic_flow(&mut self, id: FlowId) {
        self.flows.remove(&id);
        self.flow_last_tick.remove(&id);
    }

    /// Enable or pause a recurring traffic flow.
    pub fn set_traffic_flow_enabled(&mut self, id: FlowId, enabled: bool) {
        if let Some(flow) = self.flows.get_mut(&id) {
            flow.enabled = enabled;
        }
        if !enabled {
            self.flow_last_tick.remove(&id);
        }
    }

    /// Auto-pick a sensible source & destination for `kind` and spawn a recurring traffic flow.
    pub fn spawn_quick_flow(&mut self, kind: TrafficKind) -> Result<(FlowId, String), String> {
        let has_healthy_link = |sim: &Simulation, dev: &Device| -> bool {
            dev.ports
                .iter()
                .any(|p| p.admin_up && p.link_id.is_some_and(|lid| sim.link_health(lid).is_ok()))
        };

        let is_eligible_source = |sim: &Simulation, dev: &Device| -> bool {
            dev.is_powered()
                && !dev.kind.is_layer2_switch()
                && !dev.kind.is_passive()
                && !dev.kind.is_power_device()
                && has_healthy_link(sim, dev)
                && (dev.primary_ip().is_some() || dev.kind == NodeKind::Cloud)
        };

        let target_ip_for = |dev: &Device| -> Option<Ipv4Addr> {
            if dev.kind == NodeKind::LoadBalancer {
                dev.lb_config
                    .as_ref()
                    .and_then(|c| c.vip)
                    .or_else(|| dev.primary_ip())
            } else if dev.kind == NodeKind::Cloud {
                dev.primary_ip().or(Some(Ipv4Addr::new(8, 8, 8, 8)))
            } else {
                dev.primary_ip()
            }
        };

        let pick_target = |sim: &Simulation,
                           priorities: &[fn(&Device) -> bool]|
         -> Option<(NodeId, Ipv4Addr, String)> {
            for pred in priorities {
                for dev in sim.devices.values() {
                    if !dev.is_powered() || !has_healthy_link(sim, dev) || !pred(dev) {
                        continue;
                    }
                    if let Some(ip) = target_ip_for(dev) {
                        return Some((dev.id, ip, dev.name.clone()));
                    }
                }
            }
            None
        };

        let pick_source = |sim: &Simulation,
                           exclude_node: NodeId,
                           dst_ip: Ipv4Addr,
                           priorities: &[fn(&Device) -> bool]|
         -> Option<(NodeId, String)> {
            // Prefer a source that can currently route to `dst_ip`, then fall back to any eligible source.
            for require_route in [true, false] {
                for pred in priorities {
                    for dev in sim.devices.values() {
                        if dev.id == exclude_node || !is_eligible_source(sim, dev) || !pred(dev) {
                            continue;
                        }
                        if require_route
                            && matches!(sim.resolve_route(dev.id, dst_ip), RouteResolution::NoRoute)
                        {
                            continue;
                        }
                        return Some((dev.id, dev.name.clone()));
                    }
                }
            }
            None
        };

        let is_client_endpoint: fn(&Device) -> bool = |d| {
            matches!(
                d.kind,
                NodeKind::Pc
                    | NodeKind::Laptop
                    | NodeKind::Workstation
                    | NodeKind::ThinClient
                    | NodeKind::Smartphone
                    | NodeKind::Tablet
                    | NodeKind::SingleBoardPc
                    | NodeKind::PosTerminal
                    | NodeKind::Kiosk
                    | NodeKind::SmartTv
                    | NodeKind::GameConsole
            )
        };
        let is_any_endpoint: fn(&Device) -> bool = |d| d.kind.is_end_device();
        let is_any_ipv4: fn(&Device) -> bool = |_| true;
        let is_camera: fn(&Device) -> bool =
            |d| matches!(d.kind, NodeKind::IpCamera | NodeKind::PtzCamera);
        let is_server: fn(&Device) -> bool = |d| d.kind == NodeKind::Server;
        let is_web_server: fn(&Device) -> bool =
            |d| d.kind == NodeKind::Server && d.server_role == Some(ServerRole::Web);
        let is_app_server: fn(&Device) -> bool =
            |d| d.kind == NodeKind::Server && d.server_role == Some(ServerRole::App);
        let is_lb: fn(&Device) -> bool = |d| d.kind == NodeKind::LoadBalancer;
        let is_waf: fn(&Device) -> bool = |d| d.kind == NodeKind::DdosWaf;
        let is_cloud: fn(&Device) -> bool = |d| d.kind == NodeKind::Cloud;
        let is_nvr: fn(&Device) -> bool = |d| d.kind == NodeKind::Nvr;
        let is_storage: fn(&Device) -> bool = |d| d.kind.is_storage();
        let is_backup_storage: fn(&Device) -> bool = |d| {
            matches!(
                d.kind,
                NodeKind::Nas
                    | NodeKind::BackupAppliance
                    | NodeKind::San
                    | NodeKind::ObjectStorage
                    | NodeKind::DiskShelf
            )
        };
        let is_ai_node: fn(&Device) -> bool = |d| d.kind == NodeKind::AiTrainingNode;
        let is_router_or_fw: fn(&Device) -> bool =
            |d| matches!(d.kind, NodeKind::Router | NodeKind::Firewall | NodeKind::ModularCoreSwitch);

        let (src_id, src_name, dst_ip, dst_name) = match kind {
            TrafficKind::HttpWeb => {
                let (tid, tip, tname) = pick_target(
                    self,
                    &[is_lb, is_web_server, is_app_server, is_server, is_cloud],
                )
                .ok_or_else(|| {
                    "Need a powered Load Balancer, Web Server, or Cloud with an IPv4 address for HTTP traffic"
                        .to_string()
                })?;
                let (sid, sname) = pick_source(
                    self,
                    tid,
                    tip,
                    &[is_client_endpoint, is_any_endpoint, is_any_ipv4],
                )
                .ok_or_else(|| {
                    "Need a powered wired PC/endpoint with an IPv4 address to send HTTP traffic"
                        .to_string()
                })?;
                (sid, sname, tip, tname)
            }
            TrafficKind::VideoStream => {
                let (tid, tip, tname) = pick_target(
                    self,
                    &[is_nvr, is_storage, is_server, is_client_endpoint],
                )
                .ok_or_else(|| {
                    "Need a powered NVR, Storage, or Server with an IPv4 address to receive Video Stream"
                        .to_string()
                })?;
                let (sid, sname) = pick_source(
                    self,
                    tid,
                    tip,
                    &[is_camera, is_client_endpoint, is_server, is_any_ipv4],
                )
                .ok_or_else(|| {
                    "Need a powered wired Camera or endpoint with an IPv4 address to stream Video"
                        .to_string()
                })?;
                (sid, sname, tip, tname)
            }
            TrafficKind::BulkBackup => {
                let (tid, tip, tname) =
                    pick_target(self, &[is_backup_storage, is_storage, is_server]).ok_or_else(
                        || {
                            "Need a powered NAS, SAN, Backup Appliance, or Server with an IPv4 address for Bulk Backup"
                                .to_string()
                        },
                    )?;
                let (sid, sname) = pick_source(
                    self,
                    tid,
                    tip,
                    &[is_server, is_client_endpoint, is_any_endpoint, is_any_ipv4],
                )
                .ok_or_else(|| {
                    "Need a powered wired Server or PC with an IPv4 address to run Bulk Backup"
                        .to_string()
                })?;
                (sid, sname, tip, tname)
            }
            TrafficKind::AiClusterSync => {
                let first_ai = self
                    .devices
                    .values()
                    .find(|d| is_ai_node(d) && is_eligible_source(self, d))
                    .map(|d| (d.id, d.name.clone()));
                if let Some((sid, sname)) = first_ai {
                    let target = self
                        .devices
                        .values()
                        .filter(|d| {
                            d.id != sid
                                && d.is_powered()
                                && has_healthy_link(self, d)
                                && (is_ai_node(d) || is_storage(d) || is_server(d))
                        })
                        .find_map(|d| target_ip_for(d).map(|ip| (d.id, ip, d.name.clone())));
                    let (_, tip, tname) = target.ok_or_else(|| {
                        "Need a second AI Node, Storage, or Server with an IPv4 address for AI Cluster Sync"
                            .to_string()
                    })?;
                    (sid, sname, tip, tname)
                } else {
                    let (tid, tip, tname) =
                        pick_target(self, &[is_storage, is_server]).ok_or_else(|| {
                            "Need a powered AI Node, Storage, or Server with an IPv4 address for AI Cluster Sync"
                                .to_string()
                        })?;
                    let (sid, sname) =
                        pick_source(self, tid, tip, &[is_server, is_client_endpoint, is_any_ipv4])
                            .ok_or_else(|| {
                                "Need a powered wired Server or Workstation with an IPv4 address for AI Sync"
                                    .to_string()
                            })?;
                    (sid, sname, tip, tname)
                }
            }
            TrafficKind::DdosFlood => {
                // Prefer Cloud as attacker; target Web/LB/WAF/Router/Server.
                let cloud_src = self
                    .devices
                    .values()
                    .find(|d| is_cloud(d) && is_eligible_source(self, d))
                    .map(|d| (d.id, d.name.clone()));
                if let Some((sid, sname)) = cloud_src {
                    // If a WAF exists and has a server/LB behind it, targeting the server sends flood THROUGH the WAF;
                    // otherwise targeting WAF/LB/Router/Server directly hits the perimeter.
                    let has_waf = self
                        .devices
                        .values()
                        .any(|d| is_waf(d) && d.is_powered() && has_healthy_link(self, d));
                    let target_prios: &[fn(&Device) -> bool] = if has_waf {
                        &[is_lb, is_web_server, is_server, is_waf, is_router_or_fw, is_any_ipv4]
                    } else {
                        &[is_waf, is_lb, is_web_server, is_router_or_fw, is_server, is_any_ipv4]
                    };
                    let mut chosen = None;
                    for pred in target_prios {
                        for dev in self.devices.values() {
                            if dev.id == sid || !dev.is_powered() || !has_healthy_link(self, dev) || !pred(dev) {
                                continue;
                            }
                            if let Some(ip) = target_ip_for(dev) {
                                chosen = Some((dev.id, ip, dev.name.clone()));
                                break;
                            }
                        }
                        if chosen.is_some() {
                            break;
                        }
                    }
                    let (_, tip, tname) = chosen.ok_or_else(|| {
                        "Need a powered target (WAF, Load Balancer, Router, or Server) with an IPv4 address"
                            .to_string()
                    })?;
                    (sid, sname, tip, tname)
                } else {
                    let (tid, tip, tname) = pick_target(
                        self,
                        &[is_waf, is_lb, is_web_server, is_router_or_fw, is_server],
                    )
                    .ok_or_else(|| {
                        "Need a powered WAF, Load Balancer, Router, or Server with an IPv4 address for DDoS Flood"
                            .to_string()
                    })?;
                    let (sid, sname) = pick_source(
                        self,
                        tid,
                        tip,
                        &[is_cloud, is_client_endpoint, is_any_endpoint, is_any_ipv4],
                    )
                    .ok_or_else(|| {
                        "Need a powered Cloud or wired host with an IPv4 address to launch DDoS Flood"
                            .to_string()
                    })?;
                    (sid, sname, tip, tname)
                }
            }
        };

        let rate = kind.default_rate_mbps();
        let interval = kind.default_interval_ticks();
        let flow_name = format!("{}: {} -> {}", kind.short_tag(), src_name, dst_name);
        let fid = self.add_traffic_flow(flow_name.clone(), src_id, dst_ip, kind, rate, interval);
        let summary = format!(
            "Started {} flow {} -> {} ({dst_ip}) at {:.0} Mbps",
            kind.label(),
            src_name,
            dst_name,
            rate
        );
        Ok((fid, summary))
    }

    /// Send a single synthetic application traffic packet from `src_node` to `dst_ip`.
    pub fn send_traffic_packet(
        &mut self,
        src_node: NodeId,
        dst_ip: Ipv4Addr,
        kind: TrafficKind,
        rate_mbps: f32,
        flow_id: Option<FlowId>,
    ) -> Result<(), String> {
        self.send_traffic_packet_internal(
            src_node,
            dst_ip,
            kind,
            kind.default_dst_port(),
            rate_mbps,
            flow_id,
            false,
        )
    }

    /// Send a single synthetic application traffic packet to an explicit L4 destination port (useful for Port Forwarding).
    pub fn send_traffic_packet_to_port(
        &mut self,
        src_node: NodeId,
        dst_ip: Ipv4Addr,
        kind: TrafficKind,
        dst_port: u16,
        rate_mbps: f32,
        flow_id: Option<FlowId>,
    ) -> Result<(), String> {
        self.send_traffic_packet_internal(
            src_node, dst_ip, kind, dst_port, rate_mbps, flow_id, false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn send_traffic_packet_internal(
        &mut self,
        src_node: NodeId,
        dst_ip: Ipv4Addr,
        kind: TrafficKind,
        dst_port: u16,
        rate_mbps: f32,
        flow_id: Option<FlowId>,
        is_ambient: bool,
    ) -> Result<(), String> {
        let (node_kind, node_name, is_powered, fallback_ip, is_self_ip) = {
            let Some(dev) = self.devices.get(&src_node) else {
                return Err("Source device not found".into());
            };
            let ip = dev
                .primary_ip()
                .or_else(|| (dev.kind == NodeKind::Cloud).then_some(Ipv4Addr::new(8, 8, 8, 8)));
            (dev.kind, dev.name.clone(), dev.is_powered(), ip, dev.has_ip(dst_ip))
        };

        if !is_powered {
            return Err(format!("'{node_name}' has no power"));
        }
        if node_kind.is_layer2_switch() || node_kind.is_passive() {
            return Err(format!("'{node_name}' is Layer 2 only (no IPv4 stack)"));
        }
        let Some(default_src_ip) = fallback_ip else {
            return Err(format!("'{node_name}' has no IPv4 address configured"));
        };
        if is_self_ip {
            return Err("Source and destination IP are on the same device".into());
        }

        match self.resolve_route(src_node, dst_ip) {
            RouteResolution::NoRoute => {
                let (reason, fix) = self.no_route_reason_and_fix(src_node, dst_ip);
                if !is_ambient {
                    self.record_drop_with_fix(
                        src_node,
                        &default_src_ip.to_string(),
                        &dst_ip.to_string(),
                        "-",
                        kind.short_tag(),
                        &reason,
                        fix,
                    );
                }
                Err(reason)
            }
            RouteResolution::Resolved {
                out_port,
                next_hop,
                vlan_tag,
                src_ip,
                vpn_peer,
            } => {
                let src_ip = src_ip.unwrap_or(default_src_ip);
                let seq = self.next_traffic_seq;
                self.next_traffic_seq = self.next_traffic_seq.wrapping_add(1).max(1);
                let src_port = self.alloc_ephemeral_port();
                let mbps_weight = if !rate_mbps.is_finite() || rate_mbps <= 0.0 {
                    0
                } else {
                    rate_mbps.clamp(1.0, 1_000_000.0).round() as u32
                };

                let ip_pkt = Ipv4Packet {
                    src_ip,
                    dst_ip,
                    ttl: 64,
                    protocol: kind.default_protocol(),
                    payload: L3Payload::Traffic(TrafficPacket {
                        flow_id,
                        kind,
                        is_reply: false,
                        src_port,
                        dst_port,
                        mbps_weight,
                        origin_node: src_node,
                        sequence: seq,
                    }),
                };

                if let Some(peer_id) = vpn_peer {
                    self.transmit_vpn_frame(src_node, peer_id, ip_pkt, true)
                } else {
                    self.transmit_ipv4_on_port_internal(
                        src_node,
                        out_port,
                        next_hop,
                        vlan_tag,
                        Some(src_ip),
                        ip_pkt,
                        true,
                        is_ambient,
                    )
                }
            }
        }
    }

    fn alloc_ephemeral_port(&mut self) -> u16 {
        let port = self.next_ephemeral_port;
        self.next_ephemeral_port = if port >= 65500 { 49152 } else { port + 1 };
        port
    }

    /// Discover powered `Server` devices with configured IPv4 addresses and populate a Load Balancer's backend pool.
    pub fn discover_lb_backends(&mut self, lb_node: NodeId) -> Result<usize, String> {
        let (lb_own_ips, lb_vip) = {
            let Some(dev) = self.devices.get(&lb_node) else {
                return Err("Load Balancer device not found".into());
            };
            if dev.kind != NodeKind::LoadBalancer {
                return Err(format!("{} is not a Load Balancer", dev.name));
            }
            let mut own: BTreeSet<Ipv4Addr> = BTreeSet::new();
            for p in &dev.ports {
                if let Some(ip) = p.ip {
                    own.insert(ip);
                }
                for sub in &p.sub_interfaces {
                    own.insert(sub.ip);
                }
            }
            let vip = dev.lb_config.as_ref().and_then(|c| c.vip);
            if let Some(v) = vip {
                own.insert(v);
            }
            (own, vip)
        };

        let mut discovered: Vec<Ipv4Addr> = Vec::new();
        for dev in self.devices.values() {
            if dev.id == lb_node || dev.kind != NodeKind::Server || !dev.is_powered() {
                continue;
            }
            let ip_opt = dev
                .ports
                .iter()
                .filter_map(|p| p.ip)
                .find(|ip| !lb_own_ips.contains(ip) && Some(*ip) != lb_vip);
            if let Some(ip) = ip_opt {
                if !discovered.contains(&ip) {
                    discovered.push(ip);
                }
            }
        }

        let count = discovered.len();
        if let Some(lb) = self.devices.get_mut(&lb_node) {
            let cfg = lb.lb_config.get_or_insert_with(LoadBalancerConfig::default);
            if !discovered.is_empty() {
                cfg.backends = discovered;
            }
        }
        self.probe_lb_health();
        Ok(count)
    }

    /// Probe health of every configured backend IP on every `NodeKind::LoadBalancer` in the topology.
    pub fn probe_lb_health(&mut self) {
        let lb_backends: Vec<(NodeId, Vec<Ipv4Addr>)> = self
            .devices
            .values()
            .filter(|d| d.kind == NodeKind::LoadBalancer)
            .filter_map(|d| Some((d.id, d.lb_config.as_ref()?.backends.clone())))
            .collect();

        for (lb_id, backends) in lb_backends {
            let mut results: BTreeMap<Ipv4Addr, bool> = BTreeMap::new();
            for ip in backends {
                let is_healthy = self.is_backend_ip_healthy_for_lb(lb_id, ip);
                results.insert(ip, is_healthy);
            }
            if let Some(cfg) = self
                .devices
                .get_mut(&lb_id)
                .and_then(|d| d.lb_config.as_mut())
            {
                cfg.healthy = results;
            }
        }
    }

    fn is_backend_ip_healthy_for_lb(&self, lb_id: NodeId, backend_ip: Ipv4Addr) -> bool {
        let Some(lb_dev) = self.devices.get(&lb_id) else {
            return false;
        };
        if !lb_dev.is_powered() {
            return false;
        }
        let Some(dev) = self.devices.values().find(|d| d.has_ip(backend_ip)) else {
            return false;
        };
        if !dev.is_powered() {
            return false;
        }
        // Check the specific port owning `backend_ip` if found, otherwise any port on the device.
        let matching_port = dev.ports.iter().find(|p| {
            p.ip == Some(backend_ip) || p.sub_interfaces.iter().any(|s| s.ip == backend_ip)
        });
        let check_port = |p: &Port| -> bool {
            if !p.admin_up || p.stp_role.is_blocking() {
                return false;
            }
            let Some(lid) = p.link_id else {
                return false;
            };
            if !self.link_health(lid).is_ok() {
                return false;
            }
            if let Some(link) = self.links.get(&lid) {
                if let Some((other_nid, other_pid)) = link.other_end(dev.id, p.id) {
                    if let Some(other_dev) = self.devices.get(&other_nid) {
                        if !other_dev.is_powered() {
                            return false;
                        }
                        if !other_dev
                            .port(other_pid)
                            .is_some_and(|op| op.admin_up && !op.stp_role.is_blocking())
                        {
                            return false;
                        }
                    }
                }
            }
            true
        };
        let port_ok = match matching_port {
            Some(p) => check_port(p),
            None => dev.ports.iter().any(check_port),
        };
        if !port_ok {
            return false;
        }
        // Verify reachability from this Load Balancer (either L2-reachable or via a healthy routed egress port)
        if self.l2_reachable_nodes(lb_id).contains(&dev.id) {
            return true;
        }
        if self.find_interface_for_subnet(lb_dev, backend_ip).is_none() {
            if let RouteResolution::Resolved { out_port, .. } = self.resolve_route(lb_id, backend_ip)
            {
                return lb_dev.port(out_port).is_some_and(|p| {
                    p.admin_up
                        && !p.stp_role.is_blocking()
                        && p.link_id.is_some_and(|lid| self.link_health(lid).is_ok())
                });
            }
        }
        false
    }

    fn tick_traffic_flows(&mut self) {
        let now = self.current_tick;

        // 1. Scheduled user/quick flows
        let flow_list: Vec<TrafficFlow> = self
            .flows
            .values()
            .filter(|f| f.enabled)
            .cloned()
            .collect();

        for flow in flow_list {
            let interval = flow.interval_ticks.max(1);
            let should_fire = match self.flow_last_tick.get(&flow.id) {
                None => true,
                Some(&last) => now.saturating_sub(last) >= interval,
            };
            if should_fire {
                self.flow_last_tick.insert(flow.id, now);
                let _ = self.send_traffic_packet(
                    flow.src_node,
                    flow.dst_ip,
                    flow.kind,
                    flow.rate_mbps,
                    Some(flow.id),
                );
            }
        }

        // 2. Ambient background traffic (smooth, staggered, bounded)
        if !self.ambient_traffic_enabled || self.in_flight.len() >= 48 {
            return;
        }

        let has_healthy_link = |dev: &Device| -> bool {
            dev.ports
                .iter()
                .any(|p| p.admin_up && p.link_id.is_some_and(|lid| self.link_health(lid).is_ok()))
        };

        let nvr_target: Option<(NodeId, Ipv4Addr)> = self
            .devices
            .values()
            .find(|d| {
                d.kind == NodeKind::Nvr
                    && d.is_powered()
                    && has_healthy_link(d)
                    && d.primary_ip().is_some()
            })
            .and_then(|d| Some((d.id, d.primary_ip()?)));

        let web_target: Option<(NodeId, Ipv4Addr)> = self
            .devices
            .values()
            .find(|d| {
                d.kind == NodeKind::LoadBalancer
                    && d.is_powered()
                    && has_healthy_link(d)
                    && (d.lb_config.as_ref().and_then(|c| c.vip).is_some()
                        || d.primary_ip().is_some())
            })
            .and_then(|d| {
                let ip = d
                    .lb_config
                    .as_ref()
                    .and_then(|c| c.vip)
                    .or_else(|| d.primary_ip())?;
                Some((d.id, ip))
            })
            .or_else(|| {
                self.devices
                    .values()
                    .find(|d| {
                        d.kind == NodeKind::Server
                            && matches!(
                                d.server_role,
                                Some(ServerRole::Web) | Some(ServerRole::App)
                            )
                            && d.is_powered()
                            && has_healthy_link(d)
                            && d.primary_ip().is_some()
                    })
                    .and_then(|d| Some((d.id, d.primary_ip()?)))
            })
            .or_else(|| {
                self.devices
                    .values()
                    .find(|d| {
                        d.kind == NodeKind::Server
                            && d.is_powered()
                            && has_healthy_link(d)
                            && d.primary_ip().is_some()
                    })
                    .and_then(|d| Some((d.id, d.primary_ip()?)))
            });

        let mut ambient_jobs: Vec<(NodeId, Ipv4Addr, TrafficKind, f32)> = Vec::new();
        for dev in self.devices.values() {
            if !dev.is_powered() || !has_healthy_link(dev) || dev.primary_ip().is_none() {
                continue;
            }
            // Stagger emission deterministically by NodeId
            if (now.wrapping_add(dev.id.0.wrapping_mul(7))) % AMBIENT_TRAFFIC_INTERVAL != 0 {
                continue;
            }
            if matches!(dev.kind, NodeKind::IpCamera | NodeKind::PtzCamera) {
                if let Some((nvr_id, nvr_ip)) = nvr_target {
                    if nvr_id != dev.id
                        && !matches!(self.resolve_route(dev.id, nvr_ip), RouteResolution::NoRoute)
                    {
                        ambient_jobs.push((dev.id, nvr_ip, TrafficKind::VideoStream, 15.0));
                    }
                }
            } else if dev.kind.is_end_device()
                && !dev.kind.is_storage()
                && dev.kind != NodeKind::Server
                && !dev.kind.is_poe_pd()
            {
                if let Some((web_id, web_ip)) = web_target {
                    if web_id != dev.id
                        && !matches!(self.resolve_route(dev.id, web_ip), RouteResolution::NoRoute)
                    {
                        ambient_jobs.push((dev.id, web_ip, TrafficKind::HttpWeb, 8.0));
                    }
                }
            }
        }

        for (src_id, dst_ip, kind, rate) in ambient_jobs {
            if self.in_flight.len() >= 48 {
                break;
            }
            let _ = self.send_traffic_packet_internal(
                src_id,
                dst_ip,
                kind,
                kind.default_dst_port(),
                rate,
                None,
                true,
            );
        }
    }

    fn update_link_utilization(&mut self) {
        let now = self.current_tick;

        // Prune expired bandwidth stream entries
        for entries in self.link_bw_entries.values_mut() {
            entries.retain(|_, &mut (_, expire_tick)| expire_tick > now);
        }
        self.link_bw_entries.retain(|_, entries| !entries.is_empty());

        let link_ids: Vec<LinkId> = self.links.keys().copied().collect();
        for lid in link_ids {
            let healthy = self.link_health(lid).is_ok();
            let Some((node_a, node_b, cap)) = self
                .links
                .get(&lid)
                .map(|l| (l.node_a, l.node_b, l.color.spec().bandwidth_mbps))
            else {
                continue;
            };

            if !healthy {
                self.link_bw_entries.remove(&(lid, node_a));
                self.link_bw_entries.remove(&(lid, node_b));
                if let Some(link) = self.links.get_mut(&lid) {
                    link.current_mbps = 0.0;
                    link.utilization_pct = 0.0;
                }
                continue;
            }

            let dir_a: f32 = self
                .link_bw_entries
                .get(&(lid, node_a))
                .map(|m| m.values().map(|&(mbps, _)| mbps).sum())
                .unwrap_or(0.0);
            let dir_b: f32 = self
                .link_bw_entries
                .get(&(lid, node_b))
                .map(|m| m.values().map(|&(mbps, _)| mbps).sum())
                .unwrap_or(0.0);
            let raw_mbps = dir_a.max(dir_b).min(cap);

            if let Some(link) = self.links.get_mut(&lid) {
                if raw_mbps > 0.0 {
                    link.current_mbps = raw_mbps;
                } else if link.current_mbps > 0.0 {
                    link.current_mbps *= 0.7;
                    if link.current_mbps < 0.5 {
                        link.current_mbps = 0.0;
                    }
                }
                link.utilization_pct = if cap > 0.0 {
                    (link.current_mbps / cap * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
            }
        }
    }

    /// Advance the simulation clock by exactly 1 deterministic tick.
    pub fn step(&mut self) {
        self.current_tick += 1;
        let now = self.current_tick;

        // 0. Update electrical power grid, UPS battery drain/charge, overload breakers, STP & LB health.
        self.recompute_power_grid(true);

        // 0.5. Emit scheduled traffic flows, ambient background streams & periodic OSPF Hello pulses.
        self.tick_traffic_flows();
        self.tick_ospf_hellos();

        // 1. Deliver all frames whose arrival tick has been reached.
        let mut arrived = Vec::new();
        let mut remaining = Vec::with_capacity(self.in_flight.len());
        for flight in self.in_flight.drain(..) {
            if flight.arrive_tick <= now {
                arrived.push(flight);
            } else {
                remaining.push(flight);
            }
        }
        self.in_flight = remaining;

        for flight in arrived {
            self.deliver_frame(flight);
        }

        // 1.5. Recompute rolling per-link bandwidth utilization & decay idle links to 0.
        self.update_link_utilization();

        // 2. Check ARP cache expiration, pending ARP timeouts, and pending DNS timeouts across all devices.
        let node_ids: Vec<NodeId> = self.devices.keys().copied().collect();
        for nid in node_ids {
            let mut timed_out = Vec::new();
            let mut timed_out_dns = Vec::new();
            if let Some(dev) = self.devices.get_mut(&nid) {
                dev.arp_cache.expire(now);
                let mut keep = Vec::new();
                for pending in dev.pending_arp.drain(..) {
                    if now >= pending.timeout_tick {
                        timed_out.push(pending);
                    } else {
                        keep.push(pending);
                    }
                }
                dev.pending_arp = keep;

                let mut keep_dns = Vec::new();
                for pending in dev.pending_dns_pings.drain(..) {
                    if now >= pending.timeout_tick {
                        timed_out_dns.push(pending);
                    } else {
                        keep_dns.push(pending);
                    }
                }
                dev.pending_dns_pings = keep_dns;
            }
            for pending in timed_out {
                let port_name = self
                    .devices
                    .get(&nid)
                    .and_then(|d| d.port(pending.out_port_id))
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "-".into());
                let reason = format!("ARP timeout waiting for {}", pending.next_hop_ip);
                self.emit_event(
                    &pending.ipv4.src_ip.to_string(),
                    &pending.ipv4.dst_ip.to_string(),
                    "ARP-REQ",
                    nid,
                    &port_name,
                    SimAction::TimedOut,
                    &reason,
                    PacketVisualKind::ErrorOrDrop,
                );
                self.push_drop(nid, reason.clone());
                if let Some(d) = self.devices.get_mut(&nid) {
                    d.push_terminal_line(format!("Request timed out ({reason})"));
                }
            }
            for pending in timed_out_dns {
                let src_ip_str = self
                    .devices
                    .get(&nid)
                    .and_then(|d| d.primary_ip())
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "-".into());
                let reason = format!(
                    "DNS lookup timed out waiting for {} to resolve '{}'",
                    pending.dns_server_ip, pending.hostname
                );
                self.emit_event(
                    &src_ip_str,
                    &pending.dns_server_ip.to_string(),
                    "DNS-QRY",
                    nid,
                    "-",
                    SimAction::TimedOut,
                    &reason,
                    PacketVisualKind::ErrorOrDrop,
                );
                self.push_drop(nid, reason.clone());
                if let Some(d) = self.devices.get_mut(&nid) {
                    d.push_terminal_line(format!("Request timed out ({reason})"));
                }
            }
        }

        // 3. Prune expired visual markers and stale LB/NAT translation sessions so memory stays bounded.
        self.visual_drops
            .retain(|d| now.saturating_sub(d.tick) <= 65);
        self.visual_ripples
            .retain(|r| now.saturating_sub(r.tick) <= 40);
        self.lb_sessions
            .retain(|_, s| now.saturating_sub(s.created_tick) <= SESSION_TIMEOUT_TICKS);
        self.nat_sessions
            .retain(|_, s| now.saturating_sub(s.created_tick) <= SESSION_TIMEOUT_TICKS);
        self.pf_reverse_sessions
            .retain(|_, s| now.saturating_sub(s.created_tick) <= SESSION_TIMEOUT_TICKS);
        if self.ambient_packets.len() > 256 {
            let cutoff = self.next_packet_id.saturating_sub(128);
            self.ambient_packets.retain(|pid| pid.0 >= cutoff);
        }
        self.ddos_seen_ticks
            .retain(|_, &mut t| now.saturating_sub(t) <= DDOS_DETECT_WINDOW_TICKS);
        self.dhcp_pending_offers
            .retain(|_, &mut (_, exp)| exp > now);
        self.syslog_debounce
            .retain(|_, &mut t| now.saturating_sub(t) <= 120);
        self.cloud_return_routes
            .retain(|_, &mut (_, _, _, last_seen)| now.saturating_sub(last_seen) <= 2400);
        if self.storm_packet_counts.len() > 512 {
            let cutoff = self.next_packet_id.saturating_sub(128);
            self.storm_switch_visits
                .retain(|&(_, pid, _), _| pid.0 >= cutoff);
            self.storm_packet_counts
                .retain(|&(pid, _), _| pid.0 >= cutoff);
        }

        // 4. Deterministically evaluate all enabled If-Then NOC automation rules in RuleId order.
        self.evaluate_automation_rules();
    }

    /// Advance the simulation by `ticks` consecutive ticks.
    pub fn step_n(&mut self, ticks: u64) {
        for _ in 0..ticks {
            self.step();
        }
    }

    fn deliver_frame(&mut self, flight: InFlightFrame) {
        let now = self.current_tick;
        let Some((node_kind, node_name, is_powered, port_name, port_mac, port_admin_up)) =
            self.devices.get_mut(&flight.to_node).and_then(|d| {
                let kind = d.kind;
                let name = d.name.clone();
                let powered = d.is_powered();
                d.port_mut(flight.to_port).map(|p| {
                    if powered {
                        p.last_activity_tick = Some(now);
                    }
                    (kind, name, powered, p.name.clone(), p.mac, p.admin_up)
                })
            })
        else {
            return;
        };

        if !is_powered {
            let (s_ip, d_ip) = flight.frame.src_dst_ip_labels();
            self.record_drop_at_node(
                flight.to_node,
                &s_ip,
                &d_ip,
                &port_name,
                flight.frame.protocol_label(),
                &format!("Device '{node_name}' has no power"),
            );
            return;
        }

        if !port_admin_up {
            let (s_ip, d_ip) = flight.frame.src_dst_ip_labels();
            self.record_drop_at_node(
                flight.to_node,
                &s_ip,
                &d_ip,
                &port_name,
                flight.frame.protocol_label(),
                "Ingress port is administratively down",
            );
            return;
        }

        if node_kind.is_layer2_switch() {
            self.handle_switch_ingress(flight.to_node, flight.to_port, &port_name, flight.frame);
        } else if node_kind.is_wan_modem() {
            let local_to_modem = self.devices.get(&flight.to_node).is_some_and(|d| {
                match &flight.frame.payload {
                    L2Payload::Arp(arp) => d.has_ip(arp.target_ip),
                    L2Payload::Ipv4(ip) => {
                        !flight.frame.encrypted
                            && d.has_ip(ip.dst_ip)
                            && (flight.frame.dst_mac.is_broadcast()
                                || flight.frame.dst_mac == port_mac)
                    }
                }
            });
            if local_to_modem {
                self.handle_l3_ingress(
                    flight.to_node,
                    flight.to_port,
                    &port_name,
                    port_mac,
                    flight.frame,
                );
            } else {
                self.handle_wan_modem_bridge(
                    flight.to_node,
                    flight.to_port,
                    &port_name,
                    flight.frame,
                );
            }
        } else {
            self.handle_l3_ingress(
                flight.to_node,
                flight.to_port,
                &port_name,
                port_mac,
                flight.frame,
            );
        }
    }

    /// Transparently bridge/forward WAN traffic (ARP, IPv4, encrypted VPN) across transit modems
    /// (`CableModem`, `CmtsDslam`, `CellularModem`, `SatelliteTerminal`) between routers and `Cloud`.
    fn handle_wan_modem_bridge(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        frame: EthernetFrame,
    ) {
        let now = self.current_tick;
        let (src_ip, dst_ip) = frame.src_dst_ip_labels();
        let proto = frame.protocol_label();
        let visual = frame.visual_kind();

        if let Some(dev) = self.devices.get_mut(&node_id) {
            dev.mac_table.learn(1, frame.src_mac, in_port, now);
        }

        let known_out = if frame.dst_mac.is_broadcast() {
            None
        } else {
            self.devices
                .get(&node_id)
                .and_then(|d| d.mac_table.lookup(1, frame.dst_mac))
                .filter(|&pid| {
                    pid != in_port
                        && self.devices.get(&node_id).and_then(|d| d.port(pid)).is_some_and(|p| {
                            p.admin_up && p.link_id.is_some_and(|lid| self.link_health(lid).is_ok())
                        })
                })
        };

        if let Some(out_port) = known_out {
            let out_name = self.port_name(node_id, out_port);
            if self.enqueue_frame_on_port(node_id, out_port, frame).is_ok() {
                self.emit_event(
                    &src_ip,
                    &dst_ip,
                    proto,
                    node_id,
                    &out_name,
                    SimAction::Forwarded,
                    &format!("WAN modem bridged frame -> {out_name}"),
                    visual,
                );
            }
            return;
        }

        let out_ports: Vec<(PortId, String)> = self
            .devices
            .get(&node_id)
            .map(|d| {
                d.ports
                    .iter()
                    .filter(|p| {
                        p.id != in_port
                            && p.admin_up
                            && p.link_id.is_some_and(|lid| self.link_health(lid).is_ok())
                    })
                    .map(|p| (p.id, p.name.clone()))
                    .collect()
            })
            .unwrap_or_default();

        if out_ports.is_empty() {
            self.record_drop_at_node(
                node_id,
                &src_ip,
                &dst_ip,
                in_port_name,
                proto,
                "WAN modem has no active upstream/downstream link",
            );
            return;
        }

        let mut sent_any = false;
        for (pid, _) in &out_ports {
            if self
                .enqueue_frame_on_port(node_id, *pid, frame.clone())
                .is_ok()
            {
                sent_any = true;
            }
        }
        if sent_any {
            self.emit_event(
                &src_ip,
                &dst_ip,
                proto,
                node_id,
                in_port_name,
                if out_ports.len() == 1 {
                    SimAction::Forwarded
                } else {
                    SimAction::Flooded
                },
                &format!("WAN modem bridged frame out {} port(s)", out_ports.len()),
                visual,
            );
        }
    }

    fn handle_switch_ingress(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        frame: EthernetFrame,
    ) {
        let now = self.current_tick;
        let (src_ip, dst_ip) = frame.src_dst_ip_labels();
        let proto = frame.protocol_label();
        let visual = frame.visual_kind();

        // Step 0: Check STP blocking & 802.1Q ingress VLAN mode
        let Some((in_is_blocking, in_vlan_mode)) = self
            .devices
            .get(&node_id)
            .and_then(|d| d.port(in_port))
            .map(|p| (p.stp_role.is_blocking(), p.vlan_mode.clone()))
        else {
            return;
        };

        if in_is_blocking {
            // STP Blocking ports NEVER learn or forward frames.
            return;
        }

        let vlan_id = match &in_vlan_mode {
            PortVlanMode::Access(v) => {
                if let Some(tag) = frame.vlan_tag {
                    if tag != *v {
                        self.record_drop_at_node(
                            node_id,
                            &src_ip,
                            &dst_ip,
                            in_port_name,
                            proto,
                            &format!(
                                "802.1Q VLAN mismatch: tagged VLAN {tag} rejected on Access port (VLAN {v})"
                            ),
                        );
                        return;
                    }
                }
                *v
            }
            PortVlanMode::Trunk { native, .. } => {
                let vid = frame.vlan_tag.unwrap_or(*native);
                if !in_vlan_mode.allows_vlan(vid) {
                    self.record_drop_at_node(
                        node_id,
                        &src_ip,
                        &dst_ip,
                        in_port_name,
                        proto,
                        &format!("VLAN {vid} not allowed on Trunk port {in_port_name}"),
                    );
                    return;
                }
                vid
            }
        };

        // Step 1: Runtime L2 broadcast/loop storm detection & strict visual burst cap
        let visit_key = (node_id, frame.id, vlan_id);
        let prev_visits = self.storm_switch_visits.get(&visit_key).copied().unwrap_or(0);
        if prev_visits >= 1 {
            let count_key = (frame.id, vlan_id);
            let total_storm = self.storm_packet_counts.entry(count_key).or_insert(0);
            *total_storm = total_storm.saturating_add(1);
            let storm_count = *total_storm;
            self.storm_switch_visits
                .insert(visit_key, prev_visits.saturating_add(1));

            let (storm_nodes, loop_links) = self
                .active_storm_loops
                .iter()
                .find(|s| s.switch_nodes.contains(&node_id))
                .map(|s| {
                    (
                        s.switch_nodes.clone(),
                        s.loop_links.iter().copied().collect::<BTreeSet<LinkId>>(),
                    )
                })
                .unwrap_or_else(|| (vec![node_id], BTreeSet::new()));

            if prev_visits == 1 && storm_count <= MAX_STORM_FRAMES_PER_PACKET {
                let reason = self.storm_loop_message(&storm_nodes);
                let quick_fix = Some(QuickFix::EnableStpOnSwitches { nodes: storm_nodes });
                self.record_drop_with_fix(
                    node_id,
                    &src_ip,
                    &dst_ip,
                    in_port_name,
                    proto,
                    &reason,
                    quick_fix,
                );
                self.push_ripple(node_id, PacketVisualKind::ErrorOrDrop);

                // Emit a strictly capped visual burst along loop links (max 2 burst frames per packet)
                if storm_count <= 2 && self.in_flight.len() < 32 {
                    let burst_ports: Vec<(PortId, PortVlanMode)> = self
                        .devices
                        .get(&node_id)
                        .map(|d| {
                            d.ports
                                .iter()
                                .filter(|p| {
                                    p.id != in_port
                                        && p.admin_up
                                        && !p.stp_role.is_blocking()
                                        && p.vlan_mode.allows_vlan(vlan_id)
                                        && p.link_id.is_some_and(|lid| loop_links.contains(&lid))
                                })
                                .map(|p| (p.id, p.vlan_mode.clone()))
                                .collect()
                        })
                        .unwrap_or_default();
                    for (pid, out_mode) in burst_ports.into_iter().take(1) {
                        if let Some(out_frame) =
                            prepare_switch_egress_frame(&frame, &out_mode, vlan_id)
                        {
                            let _ = self.enqueue_frame_on_port_with_visual(
                                node_id,
                                pid,
                                out_frame,
                                PacketVisualKind::ErrorOrDrop,
                            );
                        }
                    }
                }
            }
            return;
        }
        self.storm_switch_visits.insert(visit_key, 1);
        if self.storm_switch_visits.len() > 512 {
            let cutoff = self.next_packet_id.saturating_sub(128);
            self.storm_switch_visits
                .retain(|&(_, pid, _), _| pid.0 >= cutoff);
            self.storm_packet_counts
                .retain(|&(pid, _), _| pid.0 >= cutoff);
        }

        // Step 2: Dynamic VLAN-scoped source MAC learning
        let learned = self
            .devices
            .get_mut(&node_id)
            .map(|d| d.mac_table.learn(vlan_id, frame.src_mac, in_port, now))
            .unwrap_or(false);

        if learned {
            self.emit_event(
                &src_ip,
                &dst_ip,
                proto,
                node_id,
                in_port_name,
                SimAction::Learned,
                &format!(
                    "Learned MAC {} (VLAN {vlan_id}) on {in_port_name}",
                    frame.src_mac
                ),
                visual,
            );
        }

        // Step 3: Forwarding decision (known unicast vs flood within `vlan_id`)
        let known_out_port = if frame.dst_mac.is_broadcast() {
            None
        } else {
            self.devices
                .get(&node_id)
                .and_then(|d| d.mac_table.lookup(vlan_id, frame.dst_mac))
        };

        if let Some(out_port) = known_out_port {
            if out_port == in_port {
                self.emit_event(
                    &src_ip,
                    &dst_ip,
                    proto,
                    node_id,
                    in_port_name,
                    SimAction::Dropped,
                    "Destination MAC is on ingress port (filtered)",
                    PacketVisualKind::ErrorOrDrop,
                );
                return;
            }
            let Some((out_name, out_blocking, out_mode)) = self
                .devices
                .get(&node_id)
                .and_then(|d| d.port(out_port))
                .map(|p| (p.name.clone(), p.stp_role.is_blocking(), p.vlan_mode.clone()))
            else {
                return;
            };
            if out_blocking {
                return;
            }
            let Some(out_frame) = prepare_switch_egress_frame(&frame, &out_mode, vlan_id) else {
                self.record_drop_at_node(
                    node_id,
                    &src_ip,
                    &dst_ip,
                    &out_name,
                    proto,
                    &format!("Egress port {out_name} does not allow VLAN {vlan_id}"),
                );
                return;
            };
            match self.enqueue_frame_on_port(node_id, out_port, out_frame) {
                Ok(()) => {
                    self.emit_event(
                        &src_ip,
                        &dst_ip,
                        proto,
                        node_id,
                        &out_name,
                        SimAction::Forwarded,
                        &format!(
                            "Switched unicast {} (VLAN {vlan_id}) -> {out_name}",
                            frame.dst_mac
                        ),
                        visual,
                    );
                }
                Err(reason) => {
                    let fix = self.link_quick_fix_for_port(node_id, out_port);
                    self.record_drop_with_fix(
                        node_id, &src_ip, &dst_ip, &out_name, proto, &reason, fix,
                    );
                }
            }
            return;
        }

        // Flood out all other connected, admin_up, non-blocking ports allowing `vlan_id`
        let flood_ports: Vec<(PortId, String, PortVlanMode)> = self
            .devices
            .get(&node_id)
            .map(|d| {
                d.ports
                    .iter()
                    .filter(|p| {
                        p.id != in_port
                            && p.admin_up
                            && p.link_id.is_some()
                            && !p.stp_role.is_blocking()
                            && p.vlan_mode.allows_vlan(vlan_id)
                    })
                    .map(|p| (p.id, p.name.clone(), p.vlan_mode.clone()))
                    .collect()
            })
            .unwrap_or_default();

        if flood_ports.is_empty() {
            self.record_drop_at_node(
                node_id,
                &src_ip,
                &dst_ip,
                in_port_name,
                proto,
                &format!("No other connected ports in VLAN {vlan_id} to flood"),
            );
            return;
        }

        let flood_reason = if frame.dst_mac.is_broadcast() {
            format!(
                "Broadcast (VLAN {vlan_id}) flooded out {} port(s)",
                flood_ports.len()
            )
        } else {
            format!(
                "Unknown unicast {} (VLAN {vlan_id}) flooded out {} port(s)",
                frame.dst_mac,
                flood_ports.len()
            )
        };
        let mut sent_any = false;
        let mut last_err: Option<(PortId, String, String)> = None;
        for (pid, pname, out_mode) in &flood_ports {
            let Some(out_frame) = prepare_switch_egress_frame(&frame, out_mode, vlan_id) else {
                continue;
            };
            match self.enqueue_frame_on_port(node_id, *pid, out_frame) {
                Ok(()) => sent_any = true,
                Err(reason) => last_err = Some((*pid, pname.clone(), reason)),
            }
        }
        if !sent_any {
            if let Some((pid, pname, reason)) = last_err {
                if !reason.contains("disconnected") {
                    let fix = self.link_quick_fix_for_port(node_id, pid);
                    self.record_drop_with_fix(
                        node_id, &src_ip, &dst_ip, &pname, proto, &reason, fix,
                    );
                }
            }
        }
        if sent_any {
            self.emit_event(
                &src_ip,
                &dst_ip,
                proto,
                node_id,
                in_port_name,
                SimAction::Flooded,
                &flood_reason,
                visual,
            );
        }
    }

    fn handle_l3_ingress(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        in_port_mac: MacAddr,
        frame: EthernetFrame,
    ) {
        // L2 MAC destination filter
        if !frame.dst_mac.is_broadcast() && frame.dst_mac != in_port_mac {
            return;
        }

        // Resolve receiving physical interface vs 802.1Q VLAN sub-interface
        let (iface_ip, iface_mask, iface_vlan_tag, iface_label) = {
            let Some(port) = self.devices.get(&node_id).and_then(|d| d.port(in_port)) else {
                return;
            };
            match frame.vlan_tag {
                Some(vid) => {
                    if let Some(sub) = port.sub_interface(vid) {
                        (
                            Some(sub.ip),
                            Some(sub.subnet_mask),
                            Some(vid),
                            format!("{in_port_name}.{vid}"),
                        )
                    } else {
                        let (s_ip, d_ip) = frame.src_dst_ip_labels();
                        self.record_drop_at_node(
                            node_id,
                            &s_ip,
                            &d_ip,
                            in_port_name,
                            frame.protocol_label(),
                            &format!(
                                "Dropped 802.1Q VLAN {vid} frame: no VLAN {vid} sub-interface on {in_port_name}"
                            ),
                        );
                        return;
                    }
                }
                None => {
                    let native_vid = match port.vlan_mode {
                        PortVlanMode::Trunk { native, .. } => native,
                        PortVlanMode::Access(v) => v,
                    };
                    if port.ip.is_some() {
                        (port.ip, port.subnet_mask, None, in_port_name.to_string())
                    } else if let Some(sub_n) = port.sub_interface(native_vid) {
                        (
                            Some(sub_n.ip),
                            Some(sub_n.subnet_mask),
                            None,
                            format!("{in_port_name}.{native_vid}"),
                        )
                    } else {
                        (None, None, None, in_port_name.to_string())
                    }
                }
            }
        };

        match frame.payload {
            L2Payload::Arp(arp) => {
                self.handle_arp_packet(
                    node_id,
                    in_port,
                    &iface_label,
                    in_port_mac,
                    iface_ip,
                    iface_mask,
                    iface_vlan_tag,
                    arp,
                );
            }
            L2Payload::Ipv4(ip_pkt) => {
                self.handle_ipv4_packet(
                    node_id,
                    in_port,
                    &iface_label,
                    in_port_mac,
                    frame.src_mac,
                    iface_ip,
                    iface_vlan_tag,
                    frame.encrypted,
                    ip_pkt,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_arp_packet(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        in_port_mac: MacAddr,
        iface_ip: Option<Ipv4Addr>,
        iface_mask: Option<Ipv4Addr>,
        in_vlan_tag: Option<u16>,
        arp: ArpPacket,
    ) {
        let now = self.current_tick;

        let (is_lb_target, is_nat_wan_target, is_cloud_target, is_unnumbered_ospf_target) = {
            let lb_t = self.devices.get(&node_id).is_some_and(|d| {
                d.kind == NodeKind::LoadBalancer
                    && (d.lb_config.as_ref().and_then(|c| c.vip) == Some(arp.target_ip)
                        || d.has_ip(arp.target_ip))
            });
            let nat_t = self.devices.get(&node_id).is_some_and(|d| {
                d.kind.is_router_like()
                    && d.firewall.nat_enabled
                    && self.resolve_wan_port(node_id) == Some(in_port)
                    && self.wan_ip_for_nat(node_id, in_port) == arp.target_ip
            });
            let cloud_t = self.devices.get(&node_id).is_some_and(|d| {
                d.kind == NodeKind::Cloud && arp.target_ip == Ipv4Addr::new(8, 8, 8, 8)
            });
            let ospf_t = iface_ip.is_none()
                && self.devices.get(&node_id).is_some_and(|d| {
                    d.supports_ospf() && d.ospf.enabled && d.has_ip(arp.target_ip)
                });
            (lb_t, nat_t, cloud_t, ospf_t)
        };
        let owns_target = iface_ip == Some(arp.target_ip)
            || is_lb_target
            || is_nat_wan_target
            || is_cloud_target
            || is_unnumbered_ospf_target;

        // Learn sender's IP -> MAC mapping into ARP cache (opportunistic learning if same subnet or direct reply)
        let should_learn = arp.op == ArpOp::Reply
            || owns_target
            || matches!(
                (iface_ip, iface_mask),
                (Some(pip), Some(mask)) if pip.in_same_subnet(arp.sender_ip, mask)
            );

        if should_learn {
            if let Some(d) = self.devices.get_mut(&node_id) {
                d.arp_cache.insert(arp.sender_ip, arp.sender_mac, now);
            }
        }

        match arp.op {
            ArpOp::Request => {
                if owns_target {
                    // Send ARP Reply back to requester (preserving 802.1Q VLAN tag)
                    let reply_frame = EthernetFrame {
                        id: self.alloc_packet_id(),
                        src_mac: in_port_mac,
                        dst_mac: arp.sender_mac,
                        vlan_tag: in_vlan_tag,
                        encrypted: false,
                        ethertype: EtherType::Arp,
                        payload: L2Payload::Arp(ArpPacket {
                            op: ArpOp::Reply,
                            sender_mac: in_port_mac,
                            sender_ip: arp.target_ip,
                            target_mac: arp.sender_mac,
                            target_ip: arp.sender_ip,
                        }),
                    };
                    if self
                        .enqueue_frame_on_port(node_id, in_port, reply_frame)
                        .is_ok()
                    {
                        self.emit_event(
                            &arp.target_ip.to_string(),
                            &arp.sender_ip.to_string(),
                            "ARP-REP",
                            node_id,
                            in_port_name,
                            SimAction::Generated,
                            &format!("Replied {} is at {}", arp.target_ip, in_port_mac),
                            PacketVisualKind::Arp,
                        );
                    }
                }
            }
            ArpOp::Reply => {
                self.emit_event(
                    &arp.sender_ip.to_string(),
                    &arp.target_ip.to_string(),
                    "ARP-REP",
                    node_id,
                    in_port_name,
                    SimAction::ArpResolved,
                    &format!("Resolved {} -> {}", arp.sender_ip, arp.sender_mac),
                    PacketVisualKind::Arp,
                );
                self.push_ripple(node_id, PacketVisualKind::Arp);
                self.flush_pending_arp(node_id, arp.sender_ip, arp.sender_mac, in_vlan_tag);
            }
        }
    }

    fn flush_pending_arp(
        &mut self,
        node_id: NodeId,
        resolved_ip: Ipv4Addr,
        resolved_mac: MacAddr,
        in_vlan_tag: Option<u16>,
    ) {
        let mut ready = Vec::new();
        if let Some(dev) = self.devices.get_mut(&node_id) {
            let mut keep = Vec::new();
            for p in dev.pending_arp.drain(..) {
                let native_vid = dev
                    .ports
                    .iter()
                    .find(|port| port.id == p.out_port_id)
                    .map(|port| match port.vlan_mode {
                        PortVlanMode::Trunk { native, .. } => native,
                        PortVlanMode::Access(v) => v,
                    })
                    .unwrap_or(1);
                if p.next_hop_ip == resolved_ip
                    && p.vlan_tag.unwrap_or(native_vid) == in_vlan_tag.unwrap_or(native_vid)
                {
                    ready.push(p);
                } else {
                    keep.push(p);
                }
            }
            dev.pending_arp = keep;
        }

        for pending in ready {
            let Some((src_mac, port_name)) = self
                .devices
                .get(&node_id)
                .and_then(|d| d.port(pending.out_port_id))
                .map(|p| (p.mac, p.name.clone()))
            else {
                continue;
            };
            let egress_label = match pending.vlan_tag {
                Some(vid) => format!("{port_name}.{vid}"),
                None => port_name,
            };
            let src_ip = pending.ipv4.src_ip.to_string();
            let dst_ip = pending.ipv4.dst_ip.to_string();
            let frame = EthernetFrame {
                id: pending.packet_id,
                src_mac,
                dst_mac: resolved_mac,
                vlan_tag: pending.vlan_tag,
                encrypted: pending.encrypted,
                ethertype: EtherType::Ipv4,
                payload: L2Payload::Ipv4(pending.ipv4),
            };
            let proto = frame.protocol_label();
            let visual = frame.visual_kind();
            match self.enqueue_frame_on_port(node_id, pending.out_port_id, frame) {
                Ok(()) => {
                    self.emit_event(
                        &src_ip,
                        &dst_ip,
                        proto,
                        node_id,
                        &egress_label,
                        SimAction::Forwarded,
                        &format!("Dispatched queued packet to {resolved_ip} ({resolved_mac})"),
                        visual,
                    );
                }
                Err(reason) => {
                    let fix = self.link_quick_fix_for_port(node_id, pending.out_port_id);
                    self.record_drop_with_fix(
                        node_id,
                        &src_ip,
                        &dst_ip,
                        &egress_label,
                        proto,
                        &reason,
                        fix,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_ipv4_packet(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        in_port_mac: MacAddr,
        in_src_mac: MacAddr,
        iface_ip: Option<Ipv4Addr>,
        in_vlan_tag: Option<u16>,
        in_encrypted: bool,
        mut ip_pkt: Ipv4Packet,
    ) {
        // Handle link-local DHCPv4 messages directly before unicast IP destination checks
        if let L3Payload::Dhcp(dhcp) = ip_pkt.payload {
            self.handle_dhcp_packet(
                node_id,
                in_port,
                in_port_name,
                in_port_mac,
                in_vlan_tag,
                ip_pkt.src_ip,
                dhcp,
            );
            return;
        }

        // Consume periodic OSPF-HELLO pulses cleanly without spamming drops
        if let L3Payload::Ospf(_) = ip_pkt.payload {
            return;
        }

        // Handle Site-to-Site encrypted VPN tunnel frames: decrypt at destination endpoint,
        // or forward encrypted across transit nodes & Cloud!
        let mut was_vpn_decrypted = false;
        if in_encrypted {
            let src_ip_str = ip_pkt.src_ip.to_string();
            let dst_ip_str = ip_pkt.dst_ip.to_string();
            if let Some((tid, peer_id)) =
                self.is_vpn_destination_endpoint(node_id, ip_pkt.src_ip, ip_pkt.dst_ip)
            {
                let peer_name = self
                    .devices
                    .get(&peer_id)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| format!("Node#{}", peer_id.0));
                self.emit_event(
                    &src_ip_str,
                    &dst_ip_str,
                    "VPN-ENC",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!("Decrypted VPN tunnel {tid} packet from {peer_name}"),
                    PacketVisualKind::Vpn,
                );
                was_vpn_decrypted = true;
            } else {
                if ip_pkt.ttl <= 1 {
                    self.record_drop_at_node(
                        node_id,
                        &src_ip_str,
                        &dst_ip_str,
                        in_port_name,
                        "VPN-ENC",
                        "TTL expired (0)",
                    );
                    return;
                }
                ip_pkt.ttl -= 1;
                if let Some(target_endpoint) =
                    self.find_vpn_target_endpoint(node_id, ip_pkt.src_ip, ip_pkt.dst_ip)
                {
                    let _ = self.transmit_vpn_frame(node_id, target_endpoint, ip_pkt, false);
                } else {
                    self.record_drop_at_node(
                        node_id,
                        &src_ip_str,
                        &dst_ip_str,
                        in_port_name,
                        "VPN-ENC",
                        &format!("No active VPN tunnel endpoint for {}", ip_pkt.dst_ip),
                    );
                }
                return;
            }
        }

        let fw_proto = match &ip_pkt.payload {
            L3Payload::Icmp(_) => FirewallProtocol::Icmp,
            L3Payload::Dns(_)
            | L3Payload::Dhcp(_)
            | L3Payload::Traffic(_)
            | L3Payload::Ospf(_) => FirewallProtocol::Any,
        };

        let (node_kind, is_local_dest, firewall_verdict, ddos_mitigation, nat_enabled) = {
            let Some(dev) = self.devices.get(&node_id) else {
                return;
            };
            let verdict = if dev.kind.has_firewall_acl() {
                Some(dev.firewall.evaluate(ip_pkt.src_ip, ip_pkt.dst_ip, fw_proto))
            } else {
                None
            };
            let local = dev.has_ip(ip_pkt.dst_ip)
                || (dev.kind == NodeKind::Cloud && ip_pkt.dst_ip == Ipv4Addr::new(8, 8, 8, 8));
            (
                dev.kind,
                local,
                verdict,
                dev.ddos_mitigation,
                dev.firewall.nat_enabled,
            )
        };

        // Cloud learns return path to any router/WAN source IP so replies route back seamlessly
        if node_kind == NodeKind::Cloud {
            let now = self.current_tick;
            if let Some(cloud) = self.devices.get_mut(&node_id) {
                cloud.arp_cache.insert(ip_pkt.src_ip, in_src_mac, now);
            }
            self.cloud_return_routes.insert(
                (node_id, ip_pkt.src_ip),
                (in_port, in_src_mac, in_vlan_tag, now),
            );
        }

        let src_ip_str = ip_pkt.src_ip.to_string();
        let dst_ip_str = ip_pkt.dst_ip.to_string();
        let proto_label = ip_pkt.protocol_label();

        // Track recent DDoS flood sightings for automation rules (before WAF drop or local delivery)
        if matches!(&ip_pkt.payload, L3Payload::Traffic(t) if t.kind == TrafficKind::DdosFlood) {
            self.ddos_seen_ticks.insert(node_id, self.current_tick);
        }

        // DDoS Scrubber / WAF Shield inspection before local delivery or forwarding
        if node_kind == NodeKind::DdosWaf && ddos_mitigation {
            if matches!(&ip_pkt.payload, L3Payload::Traffic(t) if t.kind == TrafficKind::DdosFlood) {
                let reason = "WAF scrubbed DDoS flood";
                self.emit_event(
                    &src_ip_str,
                    &dst_ip_str,
                    proto_label,
                    node_id,
                    in_port_name,
                    SimAction::Blocked,
                    reason,
                    PacketVisualKind::ErrorOrDrop,
                );
                self.push_drop(node_id, reason.to_string());
                if self.should_emit_debounced_syslog("WAF_DDOS", node_id.0, 30) {
                    let dev_name = self
                        .devices
                        .get(&node_id)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| format!("Node#{}", node_id.0));
                    self.push_syslog(
                        SyslogSeverity::Warn,
                        "WAF",
                        dev_name,
                        format!("WAF scrubbed DDoS flood ({src_ip_str} -> {dst_ip_str})"),
                        Some(SyslogTarget::Node(node_id)),
                    );
                }
                return;
            }
        }

        // Firewall inspection before delivery or forwarding
        if let Some((FirewallAction::Deny, rule_desc)) = firewall_verdict {
            let reason = format!("Blocked by firewall ({rule_desc})");
            self.emit_event(
                &src_ip_str,
                &dst_ip_str,
                proto_label,
                node_id,
                in_port_name,
                SimAction::Blocked,
                &reason,
                PacketVisualKind::ErrorOrDrop,
            );
            self.push_drop(node_id, reason);
            return;
        }

        // Load Balancer (ADC) intercept: reverse-translate backend replies or balance requests to healthy backends
        if node_kind == NodeKind::LoadBalancer {
            if self.try_handle_lb_reply(node_id, in_port_name, &ip_pkt) {
                return;
            }
            if self.try_handle_lb_request(node_id, in_port, in_port_name, iface_ip, in_vlan_tag, &ip_pkt) {
                return;
            }
        }

        // Inbound NAT reverse-translation & Port Forwarding on WAN interface (before local delivery)
        if node_kind.is_router_like() && nat_enabled && !was_vpn_decrypted {
            if self.try_handle_nat_inbound(node_id, in_port, in_port_name, &ip_pkt) {
                return;
            }
        }

        // Local delivery to this host/router
        if is_local_dest {
            self.handle_local_ipv4(node_id, in_port_name, ip_pkt);
            return;
        }

        // End devices do not forward packets not addressed to them
        if !node_kind.is_router_like() {
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                in_port_name,
                proto_label,
                "Packet not addressed to this host (forwarding disabled)",
            );
            return;
        }

        // Layer 3 Routing: decrement TTL
        if ip_pkt.ttl <= 1 {
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                in_port_name,
                proto_label,
                "TTL expired (0)",
            );

            // Generate ICMP Time Exceeded back to source (avoiding loops on error messages)
            if let L3Payload::Icmp(orig_icmp) = ip_pkt.payload {
                if matches!(orig_icmp.kind, IcmpKind::EchoRequest) {
                    if let Some(router_ip) = iface_ip.or_else(|| {
                        self.devices.get(&node_id).and_then(|d| {
                            d.port(in_port)
                                .and_then(|p| p.ip)
                                .or_else(|| d.primary_ip())
                        })
                    }) {
                        let ttl_reply = Ipv4Packet {
                            src_ip: router_ip,
                            dst_ip: ip_pkt.src_ip,
                            ttl: 64,
                            protocol: IpProtocol::Icmp,
                            payload: L3Payload::Icmp(IcmpPacket {
                                kind: IcmpKind::TimeExceeded,
                                identifier: orig_icmp.identifier,
                                sequence: orig_icmp.sequence,
                                origin_node: orig_icmp.origin_node,
                                is_traceroute: orig_icmp.is_traceroute,
                                traceroute_target: orig_icmp.traceroute_target,
                                sent_ttl: orig_icmp.sent_ttl,
                                sent_tick: orig_icmp.sent_tick,
                            }),
                        };
                        if let RouteResolution::Resolved {
                            out_port,
                            next_hop,
                            vlan_tag,
                            src_ip,
                            vpn_peer,
                        } = self.resolve_route(node_id, ttl_reply.dst_ip)
                        {
                            if let Some(peer_id) = vpn_peer {
                                let _ =
                                    self.transmit_vpn_frame(node_id, peer_id, ttl_reply, true);
                            } else {
                                let _ = self.transmit_ipv4_on_port(
                                    node_id, out_port, next_hop, vlan_tag, src_ip, ttl_reply, true,
                                );
                            }
                        }
                    }
                }
            }
            return;
        }

        ip_pkt.ttl -= 1;

        match self.resolve_route(node_id, ip_pkt.dst_ip) {
            RouteResolution::NoRoute => {
                self.record_drop_at_node(
                    node_id,
                    &src_ip_str,
                    &dst_ip_str,
                    in_port_name,
                    proto_label,
                    &format!("No route to host {}", ip_pkt.dst_ip),
                );
            }
            RouteResolution::Resolved {
                out_port,
                next_hop,
                vlan_tag,
                mut src_ip,
                vpn_peer,
            } => {
                if let Some(peer_id) = vpn_peer {
                    // Site-to-Site VPN route: skip NAT masquerade and encrypt toward peer endpoint!
                    let _ = self.transmit_vpn_frame(node_id, peer_id, ip_pkt, false);
                } else {
                    // Outbound LAN -> WAN NAT masquerade (or Port Forward reverse SNAT)
                    if nat_enabled {
                        if let Some(nat_src) = self.apply_nat_outbound(
                            node_id,
                            in_port,
                            out_port,
                            in_vlan_tag,
                            &mut ip_pkt,
                        ) {
                            src_ip = Some(nat_src);
                        }
                    }
                    let _ = self.transmit_ipv4_on_port(
                        node_id, out_port, next_hop, vlan_tag, src_ip, ip_pkt, false,
                    );
                }
            }
        }
    }

    fn l2_port_reaches_node(&self, start_node: NodeId, target_node: NodeId) -> Option<PortId> {
        let start_dev = self.devices.get(&start_node)?;
        for start_port in &start_dev.ports {
            if !start_port.admin_up || start_port.stp_role.is_blocking() {
                continue;
            }
            let Some(lid) = start_port.link_id else {
                continue;
            };
            if !self.link_health(lid).is_ok() {
                continue;
            }
            let Some(link) = self.links.get(&lid) else {
                continue;
            };
            let Some((first_nid, first_pid)) = link.other_end(start_node, start_port.id) else {
                continue;
            };
            if first_nid == target_node {
                return Some(start_port.id);
            }
            let Some(first_dev) = self.devices.get(&first_nid) else {
                continue;
            };
            if !first_dev.is_powered()
                || !first_dev.kind.is_layer2_switch()
                || !first_dev
                    .port(first_pid)
                    .is_some_and(|p| p.admin_up && !p.stp_role.is_blocking())
            {
                continue;
            }
            // BFS through powered L2 switches attached to this port
            let mut visited: BTreeSet<NodeId> = BTreeSet::new();
            let mut queue: VecDeque<NodeId> = VecDeque::new();
            visited.insert(start_node);
            visited.insert(first_nid);
            queue.push_back(first_nid);
            while let Some(cur) = queue.pop_front() {
                let Some(cdev) = self.devices.get(&cur) else {
                    continue;
                };
                for p in &cdev.ports {
                    if !p.admin_up || p.stp_role.is_blocking() {
                        continue;
                    }
                    let Some(plid) = p.link_id else {
                        continue;
                    };
                    if !self.link_health(plid).is_ok() {
                        continue;
                    }
                    let Some(plink) = self.links.get(&plid) else {
                        continue;
                    };
                    let Some((next_nid, next_pid)) = plink.other_end(cur, p.id) else {
                        continue;
                    };
                    if next_nid == target_node {
                        return Some(start_port.id);
                    }
                    if let Some(ndev) = self.devices.get(&next_nid) {
                        if ndev.is_powered()
                            && ndev.kind.is_layer2_switch()
                            && ndev
                                .port(next_pid)
                                .is_some_and(|np| np.admin_up && !np.stp_role.is_blocking())
                            && visited.insert(next_nid)
                        {
                            queue.push_back(next_nid);
                        }
                    }
                }
            }
        }
        None
    }

    fn resolve_lb_backend_route(
        &self,
        lb_node: NodeId,
        backend_ip: Ipv4Addr,
        vip_or_lb_ip: Ipv4Addr,
    ) -> RouteResolution {
        if let Some(backend_dev) = self.devices.values().find(|d| d.has_ip(backend_ip)) {
            if let Some(out_port) = self.l2_port_reaches_node(lb_node, backend_dev.id) {
                let src_ip = self
                    .devices
                    .get(&lb_node)
                    .and_then(|lb| {
                        lb.port(out_port)
                            .and_then(|p| p.ip)
                            .or_else(|| lb.primary_ip())
                    })
                    .or(Some(vip_or_lb_ip));
                return RouteResolution::Resolved {
                    out_port,
                    next_hop: backend_ip,
                    vlan_tag: None,
                    src_ip,
                    vpn_peer: None,
                };
            }
        }
        self.resolve_route(lb_node, backend_ip)
    }

    fn try_handle_lb_reply(
        &mut self,
        node_id: NodeId,
        in_port_name: &str,
        ip_pkt: &Ipv4Packet,
    ) -> bool {
        let key = match &ip_pkt.payload {
            L3Payload::Icmp(icmp) if icmp.kind == IcmpKind::EchoReply => LbSessionKey::Icmp {
                backend_ip: ip_pkt.src_ip,
                identifier: icmp.identifier,
                sequence: icmp.sequence,
            },
            L3Payload::Traffic(t) if t.is_reply => LbSessionKey::Traffic {
                backend_ip: ip_pkt.src_ip,
                client_port: t.dst_port,
                server_port: t.src_port,
            },
            _ => return false,
        };

        let Some(session) = self.lb_sessions.remove(&(node_id, key)) else {
            return false;
        };

        let mut translated = ip_pkt.clone();
        translated.src_ip = session.vip_ip;
        translated.dst_ip = session.orig_client_ip;
        if translated.ttl <= 1 {
            self.record_drop_at_node(
                node_id,
                &translated.src_ip.to_string(),
                &translated.dst_ip.to_string(),
                in_port_name,
                translated.protocol_label(),
                "TTL expired (0)",
            );
            return true;
        }
        translated.ttl -= 1;

        let route = match self.resolve_route(node_id, translated.dst_ip) {
            RouteResolution::Resolved {
                out_port,
                next_hop,
                vlan_tag,
                src_ip,
                vpn_peer,
            } => RouteResolution::Resolved {
                out_port,
                next_hop,
                vlan_tag,
                src_ip: src_ip.or(Some(session.vip_ip)),
                vpn_peer,
            },
            RouteResolution::NoRoute => RouteResolution::Resolved {
                out_port: session.in_port,
                next_hop: session.orig_client_ip,
                vlan_tag: session.in_vlan_tag,
                src_ip: Some(session.vip_ip),
                vpn_peer: None,
            },
        };

        if let RouteResolution::Resolved {
            out_port,
            next_hop,
            vlan_tag,
            src_ip,
            vpn_peer,
        } = route
        {
            if let Some(peer_id) = vpn_peer {
                let _ = self.transmit_vpn_frame(node_id, peer_id, translated, false);
            } else {
                let _ = self.transmit_ipv4_on_port(
                    node_id, out_port, next_hop, vlan_tag, src_ip, translated, false,
                );
            }
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn try_handle_lb_request(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        iface_ip: Option<Ipv4Addr>,
        in_vlan_tag: Option<u16>,
        ip_pkt: &Ipv4Packet,
    ) -> bool {
        let is_balanceable = matches!(
            &ip_pkt.payload,
            L3Payload::Icmp(icmp) if icmp.kind == IcmpKind::EchoRequest
        ) || matches!(&ip_pkt.payload, L3Payload::Traffic(t) if !t.is_reply);
        if !is_balanceable {
            return false;
        }

        let (matches_vip, has_backends) = {
            let Some(dev) = self.devices.get(&node_id) else {
                return false;
            };
            let Some(cfg) = dev.lb_config.as_ref() else {
                return false;
            };
            let hit = if let Some(vip) = cfg.vip {
                ip_pkt.dst_ip == vip
            } else {
                dev.has_ip(ip_pkt.dst_ip) && !cfg.backends.is_empty()
            };
            (hit, !cfg.backends.is_empty())
        };

        if !matches_vip {
            return false;
        }

        let src_ip_str = ip_pkt.src_ip.to_string();
        let dst_ip_str = ip_pkt.dst_ip.to_string();
        let proto_label = ip_pkt.protocol_label();

        if !has_backends {
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                in_port_name,
                proto_label,
                "Load Balancer: no backend servers configured",
            );
            return true;
        }

        // Refresh health before scheduling so power/link failover is instantaneous
        self.probe_lb_health();

        let chosen = {
            let Some(cfg) = self
                .devices
                .get_mut(&node_id)
                .and_then(|d| d.lb_config.as_mut())
            else {
                return true;
            };
            let selected = match cfg.algorithm {
                LoadBalancerAlgorithm::RoundRobin => {
                    let len = cfg.backends.len();
                    let start = cfg.rr_cursor % len;
                    let mut picked = None;
                    for offset in 0..len {
                        let idx = (start + offset) % len;
                        let cand = cfg.backends[idx];
                        if cfg.healthy.get(&cand).copied().unwrap_or(false) {
                            cfg.rr_cursor = (idx + 1) % len;
                            picked = Some(cand);
                            break;
                        }
                    }
                    picked
                }
                LoadBalancerAlgorithm::LeastLoad => cfg
                    .backends
                    .iter()
                    .copied()
                    .filter(|ip| cfg.healthy.get(ip).copied().unwrap_or(false))
                    .min_by_key(|ip| cfg.request_counts.get(ip).copied().unwrap_or(0)),
            };
            if let Some(backend) = selected {
                *cfg.request_counts.entry(backend).or_insert(0) += 1;
            }
            selected
        };

        let Some(backend_ip) = chosen else {
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                in_port_name,
                proto_label,
                "Load Balancer: no healthy backend servers available",
            );
            return true;
        };

        let vip_or_lb_ip = ip_pkt.dst_ip;
        match self.resolve_lb_backend_route(node_id, backend_ip, vip_or_lb_ip) {
            RouteResolution::NoRoute => {
                self.record_drop_at_node(
                    node_id,
                    &src_ip_str,
                    &dst_ip_str,
                    in_port_name,
                    proto_label,
                    &format!("Load Balancer: no route to backend {backend_ip}"),
                );
            }
            RouteResolution::Resolved {
                out_port,
                next_hop,
                vlan_tag,
                src_ip,
                vpn_peer,
            } => {
                let snat_ip = src_ip.or(iface_ip).unwrap_or(vip_or_lb_ip);
                let session_key = match &ip_pkt.payload {
                    L3Payload::Icmp(icmp) => LbSessionKey::Icmp {
                        backend_ip,
                        identifier: icmp.identifier,
                        sequence: icmp.sequence,
                    },
                    L3Payload::Traffic(t) => LbSessionKey::Traffic {
                        backend_ip,
                        client_port: t.src_port,
                        server_port: t.dst_port,
                    },
                    _ => return true,
                };
                self.lb_sessions.insert(
                    (node_id, session_key),
                    LbSession {
                        orig_client_ip: ip_pkt.src_ip,
                        vip_ip: vip_or_lb_ip,
                        in_port,
                        in_vlan_tag,
                        created_tick: self.current_tick,
                    },
                );

                let mut translated = ip_pkt.clone();
                translated.src_ip = snat_ip;
                translated.dst_ip = backend_ip;
                translated.ttl = translated.ttl.saturating_sub(1).max(1);

                if let Some(peer_id) = vpn_peer {
                    let _ = self.transmit_vpn_frame(node_id, peer_id, translated, false);
                } else {
                    let _ = self.transmit_ipv4_on_port(
                        node_id,
                        out_port,
                        next_hop,
                        vlan_tag,
                        Some(snat_ip),
                        translated,
                        false,
                    );
                }
            }
        }
        true
    }

    fn resolve_wan_port(&self, node_id: NodeId) -> Option<PortId> {
        let dev = self.devices.get(&node_id)?;
        // 0. Active Primary/Backup WAN Failover uplink (takes precedence when configured)
        if let Some(wf) = &dev.wan_failover {
            if wf.primary_port.is_some() || wf.backup_port.is_some() {
                return match wf.active_path {
                    WanActivePath::Primary => wf.primary_port,
                    WanActivePath::Backup => wf.backup_port,
                    WanActivePath::Down => None,
                };
            }
        }
        // 1. Explicit user-configured WAN interface
        if let Some(wp) = dev.firewall.wan_port {
            if dev
                .port(wp)
                .is_some_and(|p| p.admin_up && p.link_id.is_some_and(|lid| self.link_health(lid).is_ok()))
            {
                return Some(wp);
            }
        }

        // Helper to inspect peer across a connected healthy port
        let port_peer = |p: &Port| -> Option<(LinkId, CableColor, NodeId, NodeKind)> {
            if !p.admin_up {
                return None;
            }
            let lid = p.link_id?;
            if !self.link_health(lid).is_ok() {
                return None;
            }
            let link = self.links.get(&lid)?;
            let (other_nid, _) = link.other_end(node_id, p.id)?;
            let other_dev = self.devices.get(&other_nid)?;
            Some((lid, link.color, other_nid, other_dev.kind))
        };

        // 2. Direct link to Cloud
        for p in &dev.ports {
            if let Some((_, _, _, NodeKind::Cloud)) = port_peer(p) {
                return Some(p.id);
            }
        }

        // 3. Direct link to WAN/edge appliance, Red WAN cable, or port named `wan*`
        for p in &dev.ports {
            if let Some((_, color, _, peer_kind)) = port_peer(p) {
                if matches!(
                    peer_kind,
                    NodeKind::DdosWaf
                        | NodeKind::CableModem
                        | NodeKind::CellularModem
                        | NodeKind::SatelliteTerminal
                        | NodeKind::CmtsDslam
                ) || color == CableColor::Red
                    || p.name.starts_with("wan")
                {
                    return Some(p.id);
                }
            }
        }

        // 4. Default route `0.0.0.0/0` interface
        if let Some(route) = dev
            .routing_table
            .routes
            .iter()
            .find(|r| r.destination == Ipv4Addr::UNSPECIFIED && r.mask == Ipv4Addr::UNSPECIFIED)
        {
            if let Some(op) = route.out_port {
                if dev.port(op).is_some_and(|p| p.admin_up && p.link_id.is_some()) {
                    return Some(op);
                }
            }
            if let Some(nh) = route.next_hop {
                if let Some((op, _, _)) = self.find_interface_for_subnet(dev, nh) {
                    return Some(op);
                }
            }
        }

        // 5. BFS up to 4 hops to find a port leading toward a `NodeKind::Cloud`
        for p in &dev.ports {
            let Some((_, _, first_nid, _)) = port_peer(p) else {
                continue;
            };
            let mut visited: BTreeSet<NodeId> = BTreeSet::new();
            let mut queue: VecDeque<(NodeId, u8)> = VecDeque::new();
            visited.insert(node_id);
            visited.insert(first_nid);
            queue.push_back((first_nid, 1));
            while let Some((cur, depth)) = queue.pop_front() {
                if let Some(cdev) = self.devices.get(&cur) {
                    if cdev.kind == NodeKind::Cloud {
                        return Some(p.id);
                    }
                    if depth >= 4 {
                        continue;
                    }
                    for cp in &cdev.ports {
                        let Some(clid) = cp.link_id else {
                            continue;
                        };
                        if !cp.admin_up || !self.link_health(clid).is_ok() {
                            continue;
                        }
                        if let Some(clink) = self.links.get(&clid) {
                            if let Some((next_nid, _)) = clink.other_end(cur, cp.id) {
                                if visited.insert(next_nid) {
                                    queue.push_back((next_nid, depth + 1));
                                }
                            }
                        }
                    }
                }
            }
        }

        None
    }

    fn wan_ip_for_nat(&self, node_id: NodeId, wan_port: PortId) -> Ipv4Addr {
        if let Some(ip) = self
            .devices
            .get(&node_id)
            .and_then(|d| d.port(wan_port))
            .and_then(|p| p.ip)
        {
            return ip;
        }
        // Synthetic RFC 5737 public WAN IP for 1-click NAT when WAN port has no manual IP yet
        let host = ((node_id.0 % 200) + 10) as u8;
        Ipv4Addr::new(203, 0, 113, host)
    }

    fn nat_wan_next_hop(&self, node_id: NodeId, wan_port: PortId, dst_ip: Ipv4Addr) -> Ipv4Addr {
        let Some(lid) = self
            .devices
            .get(&node_id)
            .and_then(|d| d.port(wan_port))
            .and_then(|p| p.link_id)
        else {
            return dst_ip;
        };
        if !self.link_health(lid).is_ok() {
            return dst_ip;
        }
        let Some((first_nid, first_pid)) =
            self.links.get(&lid).and_then(|l| l.other_end(node_id, wan_port))
        else {
            return dst_ip;
        };

        let mut visited: BTreeSet<NodeId> = BTreeSet::new();
        let mut queue: VecDeque<(NodeId, PortId)> = VecDeque::new();
        visited.insert(node_id);
        visited.insert(first_nid);
        queue.push_back((first_nid, first_pid));

        while let Some((cur, in_pid)) = queue.pop_front() {
            let Some(peer_dev) = self.devices.get(&cur) else {
                continue;
            };
            if !peer_dev.is_powered() {
                continue;
            }
            if peer_dev.kind.is_layer2_switch() || peer_dev.kind.is_wan_modem() {
                for p in &peer_dev.ports {
                    if p.id == in_pid || !p.admin_up || p.stp_role.is_blocking() {
                        continue;
                    }
                    let Some(plid) = p.link_id else {
                        continue;
                    };
                    if !self.link_health(plid).is_ok() {
                        continue;
                    }
                    if let Some((next_nid, next_pid)) =
                        self.links.get(&plid).and_then(|l| l.other_end(cur, p.id))
                    {
                        if visited.insert(next_nid) {
                            queue.push_back((next_nid, next_pid));
                        }
                    }
                }
                continue;
            }
            if peer_dev.kind == NodeKind::Cloud {
                if peer_dev.has_ip(dst_ip) || dst_ip == Ipv4Addr::new(8, 8, 8, 8) {
                    return dst_ip;
                }
                return peer_dev
                    .primary_ip()
                    .unwrap_or(Ipv4Addr::new(8, 8, 8, 8));
            }
            if let Some(peer_ip) = peer_dev.port(in_pid).and_then(|p| p.ip) {
                return peer_ip;
            }
        }
        dst_ip
    }

    fn try_handle_nat_inbound(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        ip_pkt: &Ipv4Packet,
    ) -> bool {
        let Some(wan_port) = self.resolve_wan_port(node_id) else {
            return false;
        };
        if in_port != wan_port {
            return false;
        }
        let wan_ip = self.wan_ip_for_nat(node_id, wan_port);
        if ip_pkt.dst_ip != wan_ip {
            return false;
        }

        // 1. Match active outbound NAT translation session
        let nat_key = match &ip_pkt.payload {
            L3Payload::Icmp(icmp)
                if matches!(
                    icmp.kind,
                    IcmpKind::EchoReply
                        | IcmpKind::TimeExceeded
                        | IcmpKind::DestinationUnreachable { .. }
                ) =>
            {
                Some(NatSessionKey::Icmp {
                    wan_ip,
                    identifier: icmp.identifier,
                })
            }
            L3Payload::Traffic(t) if t.is_reply => Some(NatSessionKey::Traffic {
                wan_ip,
                client_port: t.dst_port,
                server_port: t.src_port,
            }),
            L3Payload::Dns(dns) if matches!(dns.kind, DnsKind::Response { .. }) => {
                Some(NatSessionKey::Dns {
                    wan_ip,
                    query_id: dns.id,
                    origin_node: dns.origin_node,
                })
            }
            _ => None,
        };

        if let Some(key) = nat_key {
            if let Some(session) = self.nat_sessions.get(&(node_id, key)).copied() {
                let mut translated = ip_pkt.clone();
                translated.dst_ip = session.orig_src_ip;
                if translated.ttl <= 1 {
                    self.record_drop_at_node(
                        node_id,
                        &translated.src_ip.to_string(),
                        &translated.dst_ip.to_string(),
                        in_port_name,
                        translated.protocol_label(),
                        "TTL expired (0)",
                    );
                    return true;
                }
                translated.ttl -= 1;

                let route = match self.resolve_route(node_id, translated.dst_ip) {
                    RouteResolution::Resolved {
                        out_port,
                        next_hop,
                        vlan_tag,
                        src_ip,
                        vpn_peer,
                    } => RouteResolution::Resolved {
                        out_port,
                        next_hop,
                        vlan_tag,
                        src_ip,
                        vpn_peer,
                    },
                    RouteResolution::NoRoute => RouteResolution::Resolved {
                        out_port: session.lan_port,
                        next_hop: session.orig_src_ip,
                        vlan_tag: session.orig_vlan,
                        src_ip: self
                            .devices
                            .get(&node_id)
                            .and_then(|d| d.port(session.lan_port))
                            .and_then(|p| p.ip),
                        vpn_peer: None,
                    },
                };

                if let RouteResolution::Resolved {
                    out_port,
                    next_hop,
                    vlan_tag,
                    src_ip,
                    vpn_peer,
                } = route
                {
                    if let Some(peer_id) = vpn_peer {
                        let _ = self.transmit_vpn_frame(node_id, peer_id, translated, false);
                    } else {
                        let _ = self.transmit_ipv4_on_port(
                            node_id, out_port, next_hop, vlan_tag, src_ip, translated, false,
                        );
                    }
                }
                return true;
            }
        }

        // 2. Match enabled Port Forwarding rule for unsolicited inbound traffic
        if let L3Payload::Traffic(t) = &ip_pkt.payload {
            if !t.is_reply {
                let matched_rule = self.devices.get(&node_id).and_then(|d| {
                    d.firewall
                        .port_forwards
                        .iter()
                        .find(|r| r.enabled && r.external_port == t.dst_port)
                        .cloned()
                });
                if let Some(rule) = matched_rule {
                    let mut translated = ip_pkt.clone();
                    translated.dst_ip = rule.internal_ip;
                    if let L3Payload::Traffic(ref mut tt) = translated.payload {
                        tt.dst_port = rule.internal_port;
                    }
                    if translated.ttl <= 1 {
                        self.record_drop_at_node(
                            node_id,
                            &translated.src_ip.to_string(),
                            &translated.dst_ip.to_string(),
                            in_port_name,
                            translated.protocol_label(),
                            "TTL expired (0)",
                        );
                        return true;
                    }
                    translated.ttl -= 1;

                    self.pf_reverse_sessions.insert(
                        (
                            node_id,
                            PfReverseKey {
                                internal_ip: rule.internal_ip,
                                internal_port: rule.internal_port,
                                remote_ip: ip_pkt.src_ip,
                                remote_port: t.src_port,
                            },
                        ),
                        PfReverseSession {
                            wan_ip,
                            external_port: rule.external_port,
                            created_tick: self.current_tick,
                        },
                    );

                    match self.resolve_route(node_id, rule.internal_ip) {
                        RouteResolution::Resolved {
                            out_port,
                            next_hop,
                            vlan_tag,
                            src_ip,
                            vpn_peer,
                        } => {
                            if let Some(peer_id) = vpn_peer {
                                let _ =
                                    self.transmit_vpn_frame(node_id, peer_id, translated, false);
                            } else {
                                let _ = self.transmit_ipv4_on_port(
                                    node_id, out_port, next_hop, vlan_tag, src_ip, translated,
                                    false,
                                );
                            }
                        }
                        RouteResolution::NoRoute => {
                            self.record_drop_at_node(
                                node_id,
                                &translated.src_ip.to_string(),
                                &translated.dst_ip.to_string(),
                                in_port_name,
                                translated.protocol_label(),
                                &format!("Port forward target {} unreachable", rule.internal_ip),
                            );
                        }
                    }
                    return true;
                }
            }
        }

        false
    }

    fn apply_nat_outbound(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        out_port: PortId,
        in_vlan_tag: Option<u16>,
        ip_pkt: &mut Ipv4Packet,
    ) -> Option<Ipv4Addr> {
        let wan_port = self.resolve_wan_port(node_id)?;
        if out_port != wan_port || in_port == wan_port {
            return None;
        }
        let wan_ip = self.wan_ip_for_nat(node_id, wan_port);

        // Check if this is a reply to an inbound Port Forward rule
        if let L3Payload::Traffic(t) = &mut ip_pkt.payload {
            if t.is_reply {
                let pf_key = PfReverseKey {
                    internal_ip: ip_pkt.src_ip,
                    internal_port: t.src_port,
                    remote_ip: ip_pkt.dst_ip,
                    remote_port: t.dst_port,
                };
                if let Some(pf_sess) = self.pf_reverse_sessions.get(&(node_id, pf_key)).copied() {
                    ip_pkt.src_ip = pf_sess.wan_ip;
                    t.src_port = pf_sess.external_port;
                    return Some(pf_sess.wan_ip);
                }
            }
        }

        // Standard outbound LAN -> WAN masquerade
        let session = NatSession {
            orig_src_ip: ip_pkt.src_ip,
            orig_vlan: in_vlan_tag,
            lan_port: in_port,
            created_tick: self.current_tick,
        };
        let key_opt = match &ip_pkt.payload {
            L3Payload::Icmp(icmp) => Some(NatSessionKey::Icmp {
                wan_ip,
                identifier: icmp.identifier,
            }),
            L3Payload::Traffic(t) => Some(NatSessionKey::Traffic {
                wan_ip,
                client_port: t.src_port,
                server_port: t.dst_port,
            }),
            L3Payload::Dns(dns) => Some(NatSessionKey::Dns {
                wan_ip,
                query_id: dns.id,
                origin_node: dns.origin_node,
            }),
            L3Payload::Dhcp(_) | L3Payload::Ospf(_) => None,
        };
        if let Some(key) = key_opt {
            self.nat_sessions.insert((node_id, key), session);
        }
        ip_pkt.src_ip = wan_ip;
        Some(wan_ip)
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_dhcp_packet(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        in_port_mac: MacAddr,
        in_vlan_tag: Option<u16>,
        src_ip: Ipv4Addr,
        dhcp: DhcpPacket,
    ) {
        match dhcp.op {
            DhcpOp::Discover => {
                if dhcp.client_node == node_id {
                    return;
                }
                let Some((cfg, server_ip)) = self.devices.get(&node_id).and_then(|d| {
                    if let Some(vid) = in_vlan_tag {
                        let sub = d.port(in_port)?.sub_interface(vid)?;
                        let cfg = sub.dhcp_pool.as_ref().filter(|c| c.enabled)?.clone();
                        Some((cfg, sub.ip))
                    } else if let Some(cfg) = d.dhcp_server.as_ref().filter(|c| c.enabled) {
                        let sip = d
                            .port(in_port)
                            .and_then(|p| p.ip)
                            .or(cfg.gateway)
                            .or_else(|| d.primary_ip())
                            .unwrap_or(Ipv4Addr::UNSPECIFIED);
                        Some((cfg.clone(), sip))
                    } else {
                        let port = d.port(in_port)?;
                        if port.ip.is_none() {
                            let native_vid = match port.vlan_mode {
                                PortVlanMode::Trunk { native, .. } => native,
                                PortVlanMode::Access(v) => v,
                            };
                            let sub_n = port.sub_interface(native_vid)?;
                            let cfg = sub_n.dhcp_pool.as_ref().filter(|c| c.enabled)?.clone();
                            Some((cfg, sub_n.ip))
                        } else {
                            None
                        }
                    }
                }) else {
                    // Not a DHCP server for this VLAN/LAN — silently ignore broadcast Discover
                    return;
                };

                let Some(offered_ip) = self.allocate_dhcp_ip(node_id, &cfg, dhcp.client_mac) else {
                    self.record_drop_at_node(
                        node_id,
                        &src_ip.to_string(),
                        "255.255.255.255",
                        in_port_name,
                        "DHCP-DISC",
                        "DHCP pool exhausted — no free IPv4 addresses available",
                    );
                    return;
                };
                self.dhcp_pending_offers.insert(
                    (node_id, dhcp.client_mac),
                    (offered_ip, self.current_tick.saturating_add(120)),
                );

                self.emit_event(
                    &src_ip.to_string(),
                    "255.255.255.255",
                    "DHCP-DISC",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!(
                        "DHCP Discover from {} — offering {offered_ip}",
                        dhcp.client_mac
                    ),
                    PacketVisualKind::Service,
                );

                let gateway = cfg
                    .gateway
                    .or_else(|| (server_ip != Ipv4Addr::UNSPECIFIED).then_some(server_ip));
                let offer = EthernetFrame {
                    id: self.alloc_packet_id(),
                    src_mac: in_port_mac,
                    dst_mac: dhcp.client_mac,
                    vlan_tag: in_vlan_tag,
                    encrypted: false,
                    ethertype: EtherType::Ipv4,
                    payload: L2Payload::Ipv4(Ipv4Packet {
                        src_ip: server_ip,
                        dst_ip: offered_ip,
                        ttl: 64,
                        protocol: IpProtocol::Udp,
                        payload: L3Payload::Dhcp(DhcpPacket {
                            op: DhcpOp::Offer,
                            client_mac: dhcp.client_mac,
                            client_node: dhcp.client_node,
                            client_port: dhcp.client_port,
                            offered_ip: Some(offered_ip),
                            subnet_mask: Some(cfg.subnet_mask),
                            gateway,
                            dns_server: cfg.dns_server,
                            server_ip: Some(server_ip),
                        }),
                    }),
                };

                if self
                    .enqueue_frame_on_port(node_id, in_port, offer)
                    .is_ok()
                {
                    let prefix = cfg.subnet_mask.mask_prefix_len();
                    self.emit_event(
                        &server_ip.to_string(),
                        &offered_ip.to_string(),
                        "DHCP-OFFR",
                        node_id,
                        in_port_name,
                        SimAction::Generated,
                        &format!("Offered {offered_ip}/{prefix} to {}", dhcp.client_mac),
                        PacketVisualKind::Service,
                    );
                }
            }
            DhcpOp::Offer => {
                if in_port_mac != dhcp.client_mac {
                    return;
                }
                let Some(offered_ip) = dhcp.offered_ip else {
                    return;
                };
                let should_accept = self
                    .devices
                    .get(&node_id)
                    .and_then(|d| d.port(in_port))
                    .is_some_and(|p| {
                        p.dhcp_client
                            && (p.ip.is_none() || p.dhcp_renewing)
                            && !p.dhcp_request_sent
                    });
                if !should_accept {
                    return;
                }

                let srv_str = dhcp
                    .server_ip
                    .unwrap_or(src_ip)
                    .to_string();
                self.emit_event(
                    &srv_str,
                    &offered_ip.to_string(),
                    "DHCP-OFFR",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!("Received DHCP Offer {offered_ip} from {srv_str}"),
                    PacketVisualKind::Service,
                );

                let req = EthernetFrame {
                    id: self.alloc_packet_id(),
                    src_mac: in_port_mac,
                    dst_mac: MacAddr::BROADCAST,
                    vlan_tag: in_vlan_tag,
                    encrypted: false,
                    ethertype: EtherType::Ipv4,
                    payload: L2Payload::Ipv4(Ipv4Packet {
                        src_ip: Ipv4Addr::UNSPECIFIED,
                        dst_ip: Ipv4Addr::BROADCAST,
                        ttl: 64,
                        protocol: IpProtocol::Udp,
                        payload: L3Payload::Dhcp(DhcpPacket {
                            op: DhcpOp::Request,
                            client_mac: in_port_mac,
                            client_node: node_id,
                            client_port: in_port,
                            offered_ip: Some(offered_ip),
                            subnet_mask: dhcp.subnet_mask,
                            gateway: dhcp.gateway,
                            dns_server: dhcp.dns_server,
                            server_ip: dhcp.server_ip,
                        }),
                    }),
                };

                if self.enqueue_frame_on_port(node_id, in_port, req).is_ok() {
                    if let Some(p) = self.devices.get_mut(&node_id).and_then(|d| d.port_mut(in_port)) {
                        p.dhcp_request_sent = true;
                    }
                    self.emit_event(
                        "0.0.0.0",
                        "255.255.255.255",
                        "DHCP-REQ",
                        node_id,
                        in_port_name,
                        SimAction::Generated,
                        &format!("Requesting offered IP {offered_ip} from {srv_str}"),
                        PacketVisualKind::Service,
                    );
                }
            }
            DhcpOp::Request => {
                if dhcp.client_node == node_id {
                    return;
                }
                let Some(requested_ip) = dhcp.offered_ip else {
                    return;
                };
                let Some((cfg, server_ip, matches_server, sub_vlan_target)) =
                    self.devices.get(&node_id).and_then(|d| {
                        if let Some(vid) = in_vlan_tag {
                            let sub = d.port(in_port)?.sub_interface(vid)?;
                            let cfg = sub.dhcp_pool.as_ref().filter(|c| c.enabled)?.clone();
                            let sip = sub.ip;
                            let matches = dhcp.server_ip.is_none_or(|target| {
                                target == sip || cfg.gateway == Some(target)
                            });
                            Some((cfg, sip, matches, Some(vid)))
                        } else if let Some(cfg) = d.dhcp_server.as_ref().filter(|c| c.enabled) {
                            let sip = d
                                .port(in_port)
                                .and_then(|p| p.ip)
                                .or(cfg.gateway)
                                .or_else(|| d.primary_ip())
                                .unwrap_or(Ipv4Addr::UNSPECIFIED);
                            let matches = dhcp.server_ip.is_none_or(|target| {
                                target == sip || d.has_ip(target) || cfg.gateway == Some(target)
                            });
                            Some((cfg.clone(), sip, matches, None))
                        } else {
                            let port = d.port(in_port)?;
                            if port.ip.is_none() {
                                let native_vid = match port.vlan_mode {
                                    PortVlanMode::Trunk { native, .. } => native,
                                    PortVlanMode::Access(v) => v,
                                };
                                let sub_n = port.sub_interface(native_vid)?;
                                let cfg = sub_n.dhcp_pool.as_ref().filter(|c| c.enabled)?.clone();
                                let sip = sub_n.ip;
                                let matches = dhcp.server_ip.is_none_or(|target| {
                                    target == sip || cfg.gateway == Some(target)
                                });
                                Some((cfg, sip, matches, Some(native_vid)))
                            } else {
                                None
                            }
                        }
                    })
                else {
                    return;
                };
                if !matches_server {
                    return;
                }

                // Validate requested IP is in pool and not owned by another MAC
                let start = cfg.pool_start.to_u32();
                let end = cfg.pool_end.to_u32();
                let req_u32 = requested_ip.to_u32();
                let in_pool = start <= end && (start..=end).contains(&req_u32);
                let leased_to_other = cfg
                    .leases
                    .iter()
                    .any(|(&mac, &ip)| ip == requested_ip && mac != dhcp.client_mac);
                let static_conflict = self.devices.values().any(|d| {
                    d.lb_config.as_ref().and_then(|c| c.vip) == Some(requested_ip)
                        || d.ports.iter().any(|p| {
                            (p.ip == Some(requested_ip) && p.mac != dhcp.client_mac)
                                || p.sub_interfaces.iter().any(|s| s.ip == requested_ip)
                        })
                });
                if !in_pool || leased_to_other || static_conflict {
                    self.record_drop_at_node(
                        node_id,
                        "0.0.0.0",
                        "255.255.255.255",
                        in_port_name,
                        "DHCP-REQ",
                        &format!("DHCP Request rejected: {requested_ip} is unavailable"),
                    );
                    return;
                }

                // Commit lease in server's runtime lease table
                self.dhcp_pending_offers.remove(&(node_id, dhcp.client_mac));
                if let Some(d) = self.devices.get_mut(&node_id) {
                    if let Some(vid) = sub_vlan_target {
                        if let Some(pool) = d
                            .port_mut(in_port)
                            .and_then(|p| p.sub_interface_mut(vid))
                            .and_then(|s| s.dhcp_pool.as_mut())
                        {
                            pool.leases.insert(dhcp.client_mac, requested_ip);
                        }
                    } else if let Some(dhcp_cfg) = &mut d.dhcp_server {
                        dhcp_cfg.leases.insert(dhcp.client_mac, requested_ip);
                    }
                }

                self.emit_event(
                    "0.0.0.0",
                    "255.255.255.255",
                    "DHCP-REQ",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!("Committed lease {requested_ip} -> {}", dhcp.client_mac),
                    PacketVisualKind::Service,
                );

                let gateway = cfg
                    .gateway
                    .or_else(|| (server_ip != Ipv4Addr::UNSPECIFIED).then_some(server_ip));
                let ack = EthernetFrame {
                    id: self.alloc_packet_id(),
                    src_mac: in_port_mac,
                    dst_mac: dhcp.client_mac,
                    vlan_tag: in_vlan_tag,
                    encrypted: false,
                    ethertype: EtherType::Ipv4,
                    payload: L2Payload::Ipv4(Ipv4Packet {
                        src_ip: server_ip,
                        dst_ip: requested_ip,
                        ttl: 64,
                        protocol: IpProtocol::Udp,
                        payload: L3Payload::Dhcp(DhcpPacket {
                            op: DhcpOp::Ack,
                            client_mac: dhcp.client_mac,
                            client_node: dhcp.client_node,
                            client_port: dhcp.client_port,
                            offered_ip: Some(requested_ip),
                            subnet_mask: Some(cfg.subnet_mask),
                            gateway,
                            dns_server: cfg.dns_server,
                            server_ip: Some(server_ip),
                        }),
                    }),
                };

                if self.enqueue_frame_on_port(node_id, in_port, ack).is_ok() {
                    self.emit_event(
                        &server_ip.to_string(),
                        &requested_ip.to_string(),
                        "DHCP-ACK",
                        node_id,
                        in_port_name,
                        SimAction::Generated,
                        &format!("Acknowledged DHCP lease {requested_ip} to {}", dhcp.client_mac),
                        PacketVisualKind::Service,
                    );
                }
            }
            DhcpOp::Ack => {
                if in_port_mac != dhcp.client_mac {
                    return;
                }
                let Some(leased_ip) = dhcp.offered_ip else {
                    return;
                };
                let mask = dhcp.subnet_mask.unwrap_or(Ipv4Addr::MASK_24);

                let applied = if let Some(dev) = self.devices.get_mut(&node_id) {
                    let can_apply = dev
                        .port(in_port)
                        .is_some_and(|p| p.dhcp_client && (p.ip.is_none() || p.dhcp_renewing));
                    if !can_apply {
                        false
                    } else {
                        if let Some(p) = dev.port_mut(in_port) {
                            p.ip = Some(leased_ip);
                            p.subnet_mask = Some(mask);
                            p.dhcp_renewing = false;
                            p.dhcp_request_sent = false;
                        }
                        dev.default_gateway = dhcp.gateway;
                        dev.dhcp_leased_gateway = dhcp.gateway;
                        dev.dns_server_ip = dhcp.dns_server;
                        dev.dhcp_leased_dns = dhcp.dns_server;
                        let gw_str = dhcp
                            .gateway
                            .map(|ip| ip.to_string())
                            .unwrap_or_else(|| "none".into());
                        let dns_str = dhcp
                            .dns_server
                            .map(|ip| ip.to_string())
                            .unwrap_or_else(|| "none".into());
                        dev.push_terminal_line(format!(
                            "DHCP lease bound on {in_port_name}: {leased_ip}/{} (gw {gw_str}, dns {dns_str})",
                            mask.mask_prefix_len()
                        ));
                        true
                    }
                } else {
                    false
                };

                if applied {
                    let srv_str = dhcp.server_ip.unwrap_or(src_ip).to_string();
                    let gw_str = dhcp
                        .gateway
                        .map(|ip| ip.to_string())
                        .unwrap_or_else(|| "none".into());
                    let dns_str = dhcp
                        .dns_server
                        .map(|ip| ip.to_string())
                        .unwrap_or_else(|| "none".into());
                    self.emit_event(
                        &srv_str,
                        &leased_ip.to_string(),
                        "DHCP-ACK",
                        node_id,
                        in_port_name,
                        SimAction::Delivered,
                        &format!(
                            "DHCP lease acquired: {leased_ip}/{} (gw {gw_str}, dns {dns_str})",
                            mask.mask_prefix_len()
                        ),
                        PacketVisualKind::Service,
                    );
                    let dev_name = self
                        .devices
                        .get(&node_id)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| format!("Node#{}", node_id.0));
                    self.push_syslog(
                        SyslogSeverity::Info,
                        "DHCP",
                        dev_name,
                        format!(
                            "DHCP-ACK bound {leased_ip}/{} on {in_port_name} (gw {gw_str}, dns {dns_str})",
                            mask.mask_prefix_len()
                        ),
                        Some(SyslogTarget::Node(node_id)),
                    );
                    self.push_ripple(node_id, PacketVisualKind::Service);
                }
            }
        }
    }

    fn allocate_dhcp_ip(
        &self,
        server_node: NodeId,
        cfg: &DhcpServerConfig,
        client_mac: MacAddr,
    ) -> Option<Ipv4Addr> {
        let start = cfg.pool_start.to_u32();
        let end = cfg.pool_end.to_u32();
        if start > end {
            return None;
        }

        // Collect all IPs currently used by other ports/sub-interfaces or leased to other MACs
        let mut used: BTreeSet<u32> = BTreeSet::new();
        for dev in self.devices.values() {
            for p in &dev.ports {
                if p.mac != client_mac {
                    if let Some(ip) = p.ip {
                        used.insert(ip.to_u32());
                    }
                }
                for sub in &p.sub_interfaces {
                    used.insert(sub.ip.to_u32());
                }
            }
            if let Some(vip) = dev.lb_config.as_ref().and_then(|c| c.vip) {
                used.insert(vip.to_u32());
            }
        }
        if let Some(gw) = cfg.gateway {
            used.insert(gw.to_u32());
        }
        if let Some(srv) = self.devices.get(&server_node) {
            for p in &srv.ports {
                if let Some(ip) = p.ip {
                    used.insert(ip.to_u32());
                }
                for sub in &p.sub_interfaces {
                    used.insert(sub.ip.to_u32());
                }
            }
        }
        for (&mac, &ip) in &cfg.leases {
            if mac != client_mac {
                used.insert(ip.to_u32());
            }
        }
        for (&(srv_id, mac), &(ip, expire_tick)) in &self.dhcp_pending_offers {
            if srv_id == server_node && mac != client_mac && expire_tick > self.current_tick {
                used.insert(ip.to_u32());
            }
        }

        // Reuse existing lease for this client MAC if still valid and free
        if let Some(&existing) = cfg.leases.get(&client_mac) {
            let u = existing.to_u32();
            if (start..=end).contains(&u) && !used.contains(&u) {
                return Some(existing);
            }
        }

        let mask_u32 = cfg.subnet_mask.to_u32();
        for u in start..=end {
            if used.contains(&u) {
                continue;
            }
            // Skip subnet network and broadcast addresses on masks narrower than /31
            if mask_u32 != 0 && mask_u32 < 0xFFFF_FFFE {
                let net = u & mask_u32;
                let bcast = net | !mask_u32;
                if u == net || u == bcast {
                    continue;
                }
            }
            return Some(Ipv4Addr::from_u32(u));
        }
        None
    }

    fn resolve_dns_name(&self, server_node: NodeId, query: &str) -> Option<Ipv4Addr> {
        let cfg = self
            .devices
            .get(&server_node)
            .and_then(|d| d.dns_server.as_ref())
            .filter(|c| c.enabled)?;

        let q_exact = query.trim().trim_end_matches('.').to_ascii_lowercase();
        let q_norm = normalize_dns_label(query);
        if q_norm.is_empty() {
            return None;
        }

        // 1. Custom static records (exact case-insensitive first, then normalized .lan/.local match)
        for rec in &cfg.records {
            if rec.hostname.trim().trim_end_matches('.').to_ascii_lowercase() == q_exact {
                return Some(rec.ip);
            }
        }
        for rec in &cfg.records {
            if normalize_dns_label(&rec.hostname) == q_norm {
                return Some(rec.ip);
            }
        }

        // 2. Auto-registered LAN devices (prefer powered devices with an IP)
        if cfg.auto_register_lan {
            let mut fallback: Option<Ipv4Addr> = None;
            for dev in self.devices.values() {
                let Some(ip) = dev
                    .primary_ip()
                    .or_else(|| dev.lb_config.as_ref().and_then(|c| c.vip))
                else {
                    continue;
                };
                if normalize_dns_label(&dev.name) == q_norm
                    || normalize_dns_label(&dev.hostname) == q_norm
                {
                    if dev.is_powered() {
                        return Some(ip);
                    }
                    if fallback.is_none() {
                        fallback = Some(ip);
                    }
                }
            }
            if fallback.is_some() {
                return fallback;
            }
        }

        None
    }

    fn handle_dns_packet(
        &mut self,
        node_id: NodeId,
        in_port_name: &str,
        src_ip: Ipv4Addr,
        dst_ip: Ipv4Addr,
        dns: DnsPacket,
    ) {
        let src_str = src_ip.to_string();
        let dst_str = dst_ip.to_string();
        match dns.kind {
            DnsKind::Query { name } => {
                let enabled = self
                    .devices
                    .get(&node_id)
                    .and_then(|d| d.dns_server.as_ref())
                    .is_some_and(|c| c.enabled);
                if !enabled {
                    let dev_name = self
                        .devices
                        .get(&node_id)
                        .map(|d| d.name.as_str())
                        .unwrap_or("Device");
                    self.record_drop_at_node(
                        node_id,
                        &src_str,
                        &dst_str,
                        in_port_name,
                        "DNS-QRY",
                        &format!("DNS query for '{name}' dropped: DNS Server is disabled on '{dev_name}'"),
                    );
                    return;
                }

                let resolved_ip = self.resolve_dns_name(node_id, &name);
                let result_desc = resolved_ip
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "NXDOMAIN".into());
                self.emit_event(
                    &src_str,
                    &dst_str,
                    "DNS-QRY",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!("DNS query for '{name}' -> {result_desc}"),
                    PacketVisualKind::Service,
                );

                let reply = Ipv4Packet {
                    src_ip: dst_ip,
                    dst_ip: src_ip,
                    ttl: 64,
                    protocol: IpProtocol::Udp,
                    payload: L3Payload::Dns(DnsPacket {
                        id: dns.id,
                        kind: DnsKind::Response {
                            name,
                            ip: resolved_ip,
                        },
                        origin_node: dns.origin_node,
                        is_nslookup: dns.is_nslookup,
                    }),
                };

                match self.resolve_route(node_id, reply.dst_ip) {
                    RouteResolution::Resolved {
                        out_port,
                        next_hop,
                        vlan_tag,
                        src_ip,
                        vpn_peer,
                    } => {
                        if let Some(peer_id) = vpn_peer {
                            let _ = self.transmit_vpn_frame(node_id, peer_id, reply, true);
                        } else {
                            let _ = self.transmit_ipv4_on_port(
                                node_id, out_port, next_hop, vlan_tag, src_ip, reply, true,
                            );
                        }
                    }
                    RouteResolution::NoRoute => {
                        let (reason, fix) = self.no_route_reason_and_fix(node_id, reply.dst_ip);
                        self.record_drop_with_fix(
                            node_id,
                            &dst_str,
                            &src_str,
                            in_port_name,
                            "DNS-RES",
                            &reason,
                            fix,
                        );
                    }
                }
            }
            DnsKind::Response { name, ip } => {
                // Pop matching pending DNS entry on this client
                let matched_pending = self.devices.get_mut(&node_id).and_then(|d| {
                    d.pending_dns_pings
                        .iter()
                        .position(|p| p.query_id == dns.id)
                        .map(|idx| d.pending_dns_pings.remove(idx))
                });
                let is_nslookup = matched_pending
                    .as_ref()
                    .map(|p| p.is_nslookup)
                    .unwrap_or(dns.is_nslookup);
                self.complete_dns_resolution(
                    node_id,
                    in_port_name,
                    src_ip,
                    dst_ip,
                    &name,
                    ip,
                    is_nslookup,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn complete_dns_resolution(
        &mut self,
        node_id: NodeId,
        in_port_name: &str,
        dns_server_ip: Ipv4Addr,
        client_ip: Ipv4Addr,
        name: &str,
        resolved_ip: Option<Ipv4Addr>,
        is_nslookup: bool,
    ) {
        let srv_str = dns_server_ip.to_string();
        let cli_str = client_ip.to_string();
        match resolved_ip {
            Some(ip) => {
                let reason = if is_nslookup {
                    format!("DNS resolved '{name}' -> {ip}")
                } else {
                    format!("DNS resolved '{name}' -> {ip} (sending ICMP ping)")
                };
                self.emit_event(
                    &srv_str,
                    &cli_str,
                    "DNS-RES",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &reason,
                    PacketVisualKind::Service,
                );
                self.push_ripple(node_id, PacketVisualKind::Service);
                if let Some(d) = self.devices.get_mut(&node_id) {
                    if is_nslookup {
                        d.push_terminal_line(format!("Name:    {name}"));
                        d.push_terminal_line(format!("Address: {ip}"));
                    } else {
                        d.push_terminal_line(format!("Resolved {name} -> {ip}"));
                    }
                }
                if !is_nslookup {
                    let _ = self.send_ping(node_id, ip);
                }
            }
            None => {
                let reason = format!("DNS lookup failed: host '{name}' not found");
                self.record_drop_at_node(
                    node_id,
                    &srv_str,
                    &cli_str,
                    in_port_name,
                    "DNS-RES",
                    &reason,
                );
                if let Some(d) = self.devices.get_mut(&node_id) {
                    if is_nslookup {
                        d.push_terminal_line(format!(
                            "** server can't find {name}: NXDOMAIN"
                        ));
                    } else {
                        d.push_terminal_line(format!("ping: {reason}"));
                    }
                }
            }
        }
    }

    fn handle_local_ipv4(&mut self, node_id: NodeId, in_port_name: &str, ip_pkt: Ipv4Packet) {
        let src_str = ip_pkt.src_ip.to_string();
        let dst_str = ip_pkt.dst_ip.to_string();
        let proto_label = ip_pkt.protocol_label();
        let visual = ip_pkt.visual_kind();
        let icmp = match ip_pkt.payload {
            L3Payload::Icmp(icmp) => icmp,
            L3Payload::Dns(dns) => {
                self.handle_dns_packet(node_id, in_port_name, ip_pkt.src_ip, ip_pkt.dst_ip, dns);
                return;
            }
            L3Payload::Traffic(traffic) => {
                let reason = if traffic.is_reply {
                    format!(
                        "{} reply delivered from {}:{} (seq={})",
                        traffic.kind.label(),
                        ip_pkt.src_ip,
                        traffic.src_port,
                        traffic.sequence
                    )
                } else {
                    format!(
                        "{} delivered from {}:{} -> :{} ({} Mbps, seq={})",
                        traffic.kind.label(),
                        ip_pkt.src_ip,
                        traffic.src_port,
                        traffic.dst_port,
                        traffic.mbps_weight,
                        traffic.sequence
                    )
                };
                self.emit_event(
                    &src_str,
                    &dst_str,
                    proto_label,
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &reason,
                    visual,
                );
                self.push_ripple(node_id, visual);

                // Send lightweight HTTP reply so bidirectional Load Balancer & NAT flows complete visibly
                if traffic.kind == TrafficKind::HttpWeb && !traffic.is_reply {
                    let reply = Ipv4Packet {
                        src_ip: ip_pkt.dst_ip,
                        dst_ip: ip_pkt.src_ip,
                        ttl: 64,
                        protocol: IpProtocol::Tcp,
                        payload: L3Payload::Traffic(TrafficPacket {
                            flow_id: traffic.flow_id,
                            kind: TrafficKind::HttpWeb,
                            is_reply: true,
                            src_port: traffic.dst_port,
                            dst_port: traffic.src_port,
                            mbps_weight: 1,
                            origin_node: node_id,
                            sequence: traffic.sequence,
                        }),
                    };
                    if let RouteResolution::Resolved {
                        out_port,
                        next_hop,
                        vlan_tag,
                        src_ip,
                        vpn_peer,
                    } = self.resolve_route(node_id, reply.dst_ip)
                    {
                        if let Some(peer_id) = vpn_peer {
                            let _ = self.transmit_vpn_frame(node_id, peer_id, reply, true);
                        } else {
                            let _ = self.transmit_ipv4_on_port(
                                node_id, out_port, next_hop, vlan_tag, src_ip, reply, true,
                            );
                        }
                    }
                }
                return;
            }
            L3Payload::Dhcp(_) | L3Payload::Ospf(_) => return,
        };

        match icmp.kind {
            IcmpKind::EchoRequest => {
                self.emit_event(
                    &src_str,
                    &dst_str,
                    if icmp.is_traceroute {
                        "TRACEROUTE"
                    } else {
                        "ICMP-REQ"
                    },
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!("Echo Request delivered (seq={}, ttl={})", icmp.sequence, ip_pkt.ttl),
                    PacketVisualKind::IcmpRequest,
                );
                self.push_ripple(node_id, PacketVisualKind::IcmpRequest);

                // Send Echo Reply back
                let reply = Ipv4Packet {
                    src_ip: ip_pkt.dst_ip,
                    dst_ip: ip_pkt.src_ip,
                    ttl: 64,
                    protocol: IpProtocol::Icmp,
                    payload: L3Payload::Icmp(IcmpPacket {
                        kind: IcmpKind::EchoReply,
                        identifier: icmp.identifier,
                        sequence: icmp.sequence,
                        origin_node: icmp.origin_node,
                        is_traceroute: icmp.is_traceroute,
                        traceroute_target: icmp.traceroute_target,
                        sent_ttl: icmp.sent_ttl,
                        sent_tick: icmp.sent_tick,
                    }),
                };
                match self.resolve_route(node_id, reply.dst_ip) {
                    RouteResolution::Resolved {
                        out_port,
                        next_hop,
                        vlan_tag,
                        src_ip,
                        vpn_peer,
                    } => {
                        if let Some(peer_id) = vpn_peer {
                            let _ = self.transmit_vpn_frame(node_id, peer_id, reply, true);
                        } else {
                            let _ = self.transmit_ipv4_on_port(
                                node_id, out_port, next_hop, vlan_tag, src_ip, reply, true,
                            );
                        }
                    }
                    RouteResolution::NoRoute => {
                        let (reason, fix) = self.no_route_reason_and_fix(node_id, reply.dst_ip);
                        self.record_drop_with_fix(
                            node_id,
                            &dst_str,
                            &src_str,
                            in_port_name,
                            "ICMP-REP",
                            &reason,
                            fix,
                        );
                    }
                }
            }
            IcmpKind::EchoReply => {
                let rtt = self.current_tick.saturating_sub(icmp.sent_tick);
                self.emit_event(
                    &src_str,
                    &dst_str,
                    "ICMP-REP",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!(
                        "Echo Reply from {} (seq={}, ttl={}, rtt={} ticks)",
                        ip_pkt.src_ip, icmp.sequence, ip_pkt.ttl, rtt
                    ),
                    PacketVisualKind::IcmpReply,
                );
                self.push_ripple(node_id, PacketVisualKind::IcmpReply);
                if let Some(d) = self.devices.get_mut(&node_id) {
                    if icmp.is_traceroute {
                        d.push_terminal_line(format!(
                            " {:>2}  {}  {} ticks [destination reached]",
                            icmp.sent_ttl, ip_pkt.src_ip, rtt
                        ));
                    } else {
                        d.push_terminal_line(format!(
                            "64 bytes from {}: icmp_seq={} ttl={} time={} ticks",
                            ip_pkt.src_ip, icmp.sequence, ip_pkt.ttl, rtt
                        ));
                    }
                }
            }
            IcmpKind::TimeExceeded => {
                let rtt = self.current_tick.saturating_sub(icmp.sent_tick);
                self.emit_event(
                    &src_str,
                    &dst_str,
                    "ICMP-TTL",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!("Time Exceeded from {} (hop {})", ip_pkt.src_ip, icmp.sent_ttl),
                    PacketVisualKind::ErrorOrDrop,
                );
                self.push_ripple(node_id, PacketVisualKind::ErrorOrDrop);
                if let Some(d) = self.devices.get_mut(&node_id) {
                    if icmp.is_traceroute {
                        d.push_terminal_line(format!(
                            " {:>2}  {}  {} ticks",
                            icmp.sent_ttl, ip_pkt.src_ip, rtt
                        ));
                    } else {
                        d.push_terminal_line(format!(
                            "From {}: Time to live exceeded",
                            ip_pkt.src_ip
                        ));
                    }
                }

                // If traceroute, dispatch next TTL hop automatically
                if icmp.is_traceroute {
                    if let Some(target_ip) = icmp.traceroute_target {
                        let next_ttl = icmp.sent_ttl.saturating_add(1);
                        if next_ttl <= MAX_TRACEROUTE_HOPS {
                            let _ = self.dispatch_icmp_probe(node_id, target_ip, next_ttl, true);
                        }
                    }
                }
            }
            IcmpKind::DestinationUnreachable { reason } => {
                self.emit_event(
                    &src_str,
                    &dst_str,
                    "ICMP-UNR",
                    node_id,
                    in_port_name,
                    SimAction::Delivered,
                    &format!("Destination Unreachable from {}: {reason}", ip_pkt.src_ip),
                    PacketVisualKind::ErrorOrDrop,
                );
                self.push_drop(node_id, format!("Unreachable: {reason}"));
                if let Some(d) = self.devices.get_mut(&node_id) {
                    d.push_terminal_line(format!(
                        "From {}: Destination Unreachable ({reason})",
                        ip_pkt.src_ip
                    ));
                }
            }
        }
    }

    fn resolve_route(&self, node_id: NodeId, dst_ip: Ipv4Addr) -> RouteResolution {
        let Some(dev) = self.devices.get(&node_id) else {
            return RouteResolution::NoRoute;
        };

        // 1. Directly connected subnets (physical ports & 802.1Q VLAN sub-interfaces).
        //    Prefer longest prefix match, then connected ports.
        if let Some((out_port, vlan_tag, src_ip)) = self.find_interface_for_subnet(dev, dst_ip) {
            return RouteResolution::Resolved {
                out_port,
                next_hop: dst_ip,
                vlan_tag,
                src_ip: Some(src_ip),
                vpn_peer: None,
            };
        }

        let has_wan_failover = dev.supports_wan_failover()
            && dev
                .wan_failover
                .as_ref()
                .is_some_and(|wf| wf.primary_port.is_some() || wf.backup_port.is_some());

        // 2. Routing table (Static, Site-to-Site VPN, and OSPF dynamic routes -- longest-prefix-match)
        if let Some(route) = dev.routing_table.lookup(dst_ip) {
            let skip_static_default_for_failover = has_wan_failover
                && route.destination == Ipv4Addr::UNSPECIFIED
                && route.mask == Ipv4Addr::UNSPECIFIED;
            if !skip_static_default_for_failover {
                let vpn_peer = if route.origin == RouteOrigin::Vpn {
                    self.vpn_peer_for_destination(node_id, dst_ip)
                } else {
                    None
                };
                let next_hop = route.next_hop.unwrap_or(dst_ip);
                if let Some(out_port) = route.out_port {
                    let (vlan_tag, src_ip) = if vpn_peer.is_some() {
                        // Prefer a private/LAN IP on this endpoint so peer replies match the VPN tunnel subnet.
                        let lan_ip = dev
                            .ports
                            .iter()
                            .filter(|p| p.admin_up && !self.is_wan_facing_port(node_id, p))
                            .find_map(|p| {
                                p.ip.or_else(|| p.sub_interfaces.first().map(|s| s.ip))
                            })
                            .or_else(|| dev.primary_ip());
                        (None, lan_ip)
                    } else {
                        dev.port(out_port)
                            .map(|p| {
                                if let Some(sub) = p
                                    .sub_interfaces
                                    .iter()
                                    .filter(|s| s.ip.in_same_subnet(next_hop, s.subnet_mask))
                                    .max_by_key(|s| s.subnet_mask.mask_prefix_len())
                                {
                                    (Some(sub.vlan_id), Some(sub.ip))
                                } else {
                                    (None, p.ip.or_else(|| dev.primary_ip()))
                                }
                            })
                            .unwrap_or((None, None))
                    };
                    return RouteResolution::Resolved {
                        out_port,
                        next_hop,
                        vlan_tag,
                        src_ip,
                        vpn_peer,
                    };
                }
                if let Some((out_port, vlan_tag, src_ip)) =
                    self.find_interface_for_subnet(dev, next_hop)
                {
                    return RouteResolution::Resolved {
                        out_port,
                        next_hop,
                        vlan_tag,
                        src_ip: Some(src_ip),
                        vpn_peer,
                    };
                }
            }
        }

        // 3. Default gateway
        if let Some(gw) = dev.default_gateway {
            if let Some((out_port, vlan_tag, src_ip)) = self.find_interface_for_subnet(dev, gw) {
                return RouteResolution::Resolved {
                    out_port,
                    next_hop: gw,
                    vlan_tag,
                    src_ip: Some(src_ip),
                    vpn_peer: None,
                };
            }
        }

        // 3.5. Primary / Backup WAN Failover default route (0.0.0.0/0 -> active WAN uplink)
        if has_wan_failover {
            if let Some(wf) = &dev.wan_failover {
                let active_port = match wf.active_path {
                    WanActivePath::Primary => wf.primary_port,
                    WanActivePath::Backup => wf.backup_port,
                    WanActivePath::Down => None,
                };
                if let Some(wan_port) = active_port {
                    let next_hop = self.nat_wan_next_hop(node_id, wan_port, dst_ip);
                    let src_ip = if dev.firewall.nat_enabled {
                        Some(self.wan_ip_for_nat(node_id, wan_port))
                    } else {
                        dev.port(wan_port)
                            .and_then(|p| p.ip)
                            .or_else(|| dev.primary_ip())
                    };
                    return RouteResolution::Resolved {
                        out_port: wan_port,
                        next_hop,
                        vlan_tag: None,
                        src_ip,
                        vpn_peer: None,
                    };
                }
                return RouteResolution::NoRoute;
            }
        }

        // 4a. 1-Click NAT auto-WAN default route for non-local destinations (e.g. 8.8.8.8)
        if dev.kind.is_router_like() && dev.firewall.nat_enabled {
            if let Some(wan_port) = self.resolve_wan_port(node_id) {
                let next_hop = self.nat_wan_next_hop(node_id, wan_port, dst_ip);
                let src_ip = Some(self.wan_ip_for_nat(node_id, wan_port));
                return RouteResolution::Resolved {
                    out_port: wan_port,
                    next_hop,
                    vlan_tag: None,
                    src_ip,
                    vpn_peer: None,
                };
            }
        }

        // 4b. Cloud return-path routing (replies back to requesting WAN routers) and WAN peer forwarding
        if dev.kind == NodeKind::Cloud {
            if let Some(&(out_port, _, vlan_tag, _)) =
                self.cloud_return_routes.get(&(node_id, dst_ip))
            {
                if dev.port(out_port).is_some_and(|p| {
                    p.admin_up && p.link_id.is_some_and(|lid| self.link_health(lid).is_ok())
                }) {
                    let src_ip = dev
                        .port(out_port)
                        .and_then(|p| p.ip)
                        .or_else(|| dev.primary_ip())
                        .or(Some(Ipv4Addr::new(8, 8, 8, 8)));
                    return RouteResolution::Resolved {
                        out_port,
                        next_hop: dst_ip,
                        vlan_tag,
                        src_ip,
                        vpn_peer: None,
                    };
                }
            }
            for p in dev.ports.iter().filter(|p| p.admin_up) {
                let Some(lid) = p.link_id else {
                    continue;
                };
                if !self.link_health(lid).is_ok() {
                    continue;
                }
                let next_hop = self
                    .links
                    .get(&lid)
                    .and_then(|link| link.other_end(node_id, p.id))
                    .and_then(|(peer_nid, peer_pid)| {
                        let peer_dev = self.devices.get(&peer_nid)?;
                        if peer_dev.kind.is_layer2_switch() || peer_dev.kind.is_wan_modem() {
                            return Some(dst_ip);
                        }
                        if let Some(pip) = peer_dev.port(peer_pid).and_then(|pp| pp.ip) {
                            return Some(pip);
                        }
                        if peer_dev.kind.is_router_like() && peer_dev.firewall.nat_enabled {
                            return Some(self.wan_ip_for_nat(peer_nid, peer_pid));
                        }
                        None
                    })
                    .unwrap_or(dst_ip);
                let src_ip = p
                    .ip
                    .or_else(|| dev.primary_ip())
                    .or(Some(Ipv4Addr::new(8, 8, 8, 8)));
                return RouteResolution::Resolved {
                    out_port: p.id,
                    next_hop,
                    vlan_tag: None,
                    src_ip,
                    vpn_peer: None,
                };
            }
        }

        RouteResolution::NoRoute
    }

    fn find_interface_for_subnet(
        &self,
        dev: &Device,
        target_ip: Ipv4Addr,
    ) -> Option<(PortId, Option<u16>, Ipv4Addr)> {
        let inactive_wan_ports: (Option<PortId>, Option<PortId>) =
            if dev.supports_wan_failover() {
                if let Some(wf) = &dev.wan_failover {
                    if wf.primary_port.is_some() || wf.backup_port.is_some() {
                        match wf.active_path {
                            WanActivePath::Primary => (wf.backup_port, None),
                            WanActivePath::Backup => (wf.primary_port, None),
                            WanActivePath::Down => (wf.primary_port, wf.backup_port),
                        }
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

        let mut best: Option<(PortId, Option<u16>, Ipv4Addr, u32, bool, bool)> = None;
        for p in dev.ports.iter().filter(|p| p.admin_up) {
            if inactive_wan_ports.0 == Some(p.id) || inactive_wan_ports.1 == Some(p.id) {
                continue;
            }
            let connected = p.link_id.is_some();
            let healthy = p.link_id.is_some_and(|lid| self.link_health(lid).is_ok());
            if let (Some(ip), Some(mask)) = (p.ip, p.subnet_mask) {
                if ip.in_same_subnet(target_ip, mask) {
                    let cand = (p.id, None, ip, mask.mask_prefix_len(), healthy, connected);
                    if best.is_none_or(|b| (cand.3, cand.4, cand.5) > (b.3, b.4, b.5)) {
                        best = Some(cand);
                    }
                }
            }
            for sub in &p.sub_interfaces {
                if sub.ip.in_same_subnet(target_ip, sub.subnet_mask) {
                    let cand = (
                        p.id,
                        Some(sub.vlan_id),
                        sub.ip,
                        sub.subnet_mask.mask_prefix_len(),
                        healthy,
                        connected,
                    );
                    if best.is_none_or(|b| (cand.3, cand.4, cand.5) > (b.3, b.4, b.5)) {
                        best = Some(cand);
                    }
                }
            }
        }
        best.map(|(pid, vlan, ip, _, _, _)| (pid, vlan, ip))
    }

    #[allow(clippy::too_many_arguments)]
    fn transmit_ipv4_on_port(
        &mut self,
        node_id: NodeId,
        out_port: PortId,
        next_hop: Ipv4Addr,
        vlan_tag: Option<u16>,
        iface_ip: Option<Ipv4Addr>,
        ip_pkt: Ipv4Packet,
        is_generated: bool,
    ) -> Result<(), String> {
        self.transmit_ipv4_on_port_internal(
            node_id,
            out_port,
            next_hop,
            vlan_tag,
            iface_ip,
            ip_pkt,
            is_generated,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn transmit_ipv4_on_port_internal(
        &mut self,
        node_id: NodeId,
        out_port: PortId,
        next_hop: Ipv4Addr,
        vlan_tag: Option<u16>,
        iface_ip: Option<Ipv4Addr>,
        ip_pkt: Ipv4Packet,
        is_generated: bool,
        is_ambient: bool,
    ) -> Result<(), String> {
        let src_ip_str = ip_pkt.src_ip.to_string();
        let dst_ip_str = ip_pkt.dst_ip.to_string();
        let proto_label = ip_pkt.protocol_label();
        let visual = ip_pkt.visual_kind();

        let (port_name, port_mac, port_ip, link_id, admin_up) = {
            let Some(p) = self.devices.get(&node_id).and_then(|d| d.port(out_port)) else {
                return Err("Egress port not found".into());
            };
            (p.name.clone(), p.mac, p.ip, p.link_id, p.admin_up)
        };
        let egress_label = match vlan_tag {
            Some(vid) => format!("{port_name}.{vid}"),
            None => port_name.clone(),
        };

        if !admin_up {
            let reason = format!("Interface {egress_label} is administratively down");
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                &egress_label,
                proto_label,
                &reason,
            );
            return Err(reason);
        }

        let Some(lid) = link_id else {
            let reason = format!("Cable disconnected on {egress_label}");
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                &egress_label,
                proto_label,
                &reason,
            );
            if let Some(d) = self.devices.get_mut(&node_id) {
                d.push_terminal_line(format!("Error: {reason}"));
            }
            return Err(reason);
        };

        if !self.links.get(&lid).is_some_and(|l| l.up) {
            let reason = format!("Link on {egress_label} is down");
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                &egress_label,
                proto_label,
                &reason,
            );
            return Err(reason);
        }

        // ARP Cache lookup for `next_hop`
        let cached_mac = self
            .devices
            .get(&node_id)
            .and_then(|d| d.arp_cache.lookup(next_hop, self.current_tick));

        if let Some(dst_mac) = cached_mac {
            let pkt_id = self.alloc_packet_id();
            if is_ambient {
                self.ambient_packets.insert(pkt_id);
            }
            let frame = EthernetFrame {
                id: pkt_id,
                src_mac: port_mac,
                dst_mac,
                vlan_tag,
                encrypted: false,
                ethertype: EtherType::Ipv4,
                payload: L2Payload::Ipv4(ip_pkt),
            };
            match self.enqueue_frame_on_port(node_id, out_port, frame) {
                Ok(()) => {
                    self.emit_event(
                        &src_ip_str,
                        &dst_ip_str,
                        proto_label,
                        node_id,
                        &egress_label,
                        if is_generated {
                            SimAction::Generated
                        } else {
                            SimAction::Forwarded
                        },
                        &format!("Sent to next-hop {next_hop} ({dst_mac}) via {egress_label}"),
                        visual,
                    );
                    Ok(())
                }
                Err(reason) => {
                    let fix = self.link_quick_fix_for_port(node_id, out_port);
                    self.record_drop_with_fix(
                        node_id,
                        &src_ip_str,
                        &dst_ip_str,
                        &egress_label,
                        proto_label,
                        &reason,
                        fix,
                    );
                    Err(reason)
                }
            }
        } else {
            // Avoid stacking duplicate queued packets for the same recurring flow while ARP is resolving
            let flow_id_opt = match &ip_pkt.payload {
                L3Payload::Traffic(t) => t.flow_id,
                _ => None,
            };
            if let Some(fid) = flow_id_opt {
                let dup_pending = self.devices.get(&node_id).is_some_and(|d| {
                    d.pending_arp.iter().any(|p| {
                        p.next_hop_ip == next_hop
                            && p.vlan_tag == vlan_tag
                            && matches!(&p.ipv4.payload, L3Payload::Traffic(t) if t.flow_id == Some(fid))
                    })
                });
                if dup_pending {
                    return Ok(());
                }
            }

            // ARP miss: queue the IPv4 packet and broadcast an ARP Request
            let pkt_id = self.alloc_packet_id();
            if is_ambient {
                self.ambient_packets.insert(pkt_id);
            }
            let now = self.current_tick;
            let already_waiting = self.devices.get(&node_id).is_some_and(|d| {
                d.pending_arp
                    .iter()
                    .any(|p| p.next_hop_ip == next_hop && p.vlan_tag == vlan_tag)
            });

            if let Some(dev) = self.devices.get_mut(&node_id) {
                if dev.pending_arp.len() >= 64 {
                    dev.pending_arp.remove(0);
                }
                dev.pending_arp.push(PendingArpPacket {
                    packet_id: pkt_id,
                    next_hop_ip: next_hop,
                    out_port_id: out_port,
                    vlan_tag,
                    encrypted: false,
                    ipv4: ip_pkt,
                    queued_tick: now,
                    timeout_tick: now.saturating_add(ARP_TIMEOUT_TICKS),
                });
            }

            if !already_waiting {
                let sender_ip = iface_ip.or(port_ip).unwrap_or(Ipv4Addr::UNSPECIFIED);
                let arp_frame = EthernetFrame {
                    id: self.alloc_packet_id(),
                    src_mac: port_mac,
                    dst_mac: MacAddr::BROADCAST,
                    vlan_tag,
                    encrypted: false,
                    ethertype: EtherType::Arp,
                    payload: L2Payload::Arp(ArpPacket {
                        op: ArpOp::Request,
                        sender_mac: port_mac,
                        sender_ip,
                        target_mac: MacAddr::ZERO,
                        target_ip: next_hop,
                    }),
                };
                match self.enqueue_frame_on_port(node_id, out_port, arp_frame) {
                    Ok(()) => {
                        self.emit_event(
                            &sender_ip.to_string(),
                            &next_hop.to_string(),
                            "ARP-REQ",
                            node_id,
                            &egress_label,
                            SimAction::Generated,
                            &format!("Who has {next_hop}? Queued packet pending ARP"),
                            PacketVisualKind::Arp,
                        );
                    }
                    Err(reason) => {
                        if let Some(dev) = self.devices.get_mut(&node_id) {
                            dev.pending_arp
                                .retain(|p| !(p.next_hop_ip == next_hop && p.vlan_tag == vlan_tag));
                        }
                        let fix = self.link_quick_fix_for_port(node_id, out_port);
                        self.record_drop_with_fix(
                            node_id,
                            &sender_ip.to_string(),
                            &next_hop.to_string(),
                            &egress_label,
                            "ARP-REQ",
                            &reason,
                            fix,
                        );
                        return Err(reason);
                    }
                }
            }
            Ok(())
        }
    }

    fn enqueue_frame_on_port(
        &mut self,
        from_node: NodeId,
        from_port: PortId,
        frame: EthernetFrame,
    ) -> Result<(), String> {
        let visual = frame.visual_kind();
        self.enqueue_frame_on_port_with_visual(from_node, from_port, frame, visual)
    }

    fn enqueue_frame_on_port_with_visual(
        &mut self,
        from_node: NodeId,
        from_port: PortId,
        frame: EthernetFrame,
        visual: PacketVisualKind,
    ) -> Result<(), String> {
        let now = self.current_tick;
        let port_name = self.port_name(from_node, from_port);
        let Some(link_id) = self
            .devices
            .get(&from_node)
            .and_then(|d| d.port(from_port))
            .filter(|p| p.admin_up)
            .and_then(|p| p.link_id)
        else {
            return Err(format!("Cable disconnected on {port_name}"));
        };

        let Some(link) = self.links.get(&link_id).cloned() else {
            return Err(format!("Cable disconnected on {port_name}"));
        };

        // Enforce physical-layer link health (carrier up, optical port media match, max cable reach)
        match self.link_health(link_id) {
            LinkHealth::Ok => {}
            LinkHealth::AdminDown => {
                return Err(format!("Cable disconnected (carrier down) on {port_name}"));
            }
            LinkHealth::MediaMismatch { reason } => {
                return Err(reason);
            }
            LinkHealth::ExceedsMaxReach { reason, .. } => {
                return Err(reason);
            }
        }

        // Enforce per-cable bandwidth saturation for weighted traffic frames, and in-flight cap
        let spec = link.color.spec();
        let traffic_info = match &frame.payload {
            L2Payload::Ipv4(ip) => match &ip.payload {
                L3Payload::Traffic(t) if t.mbps_weight > 0 => {
                    let stream_key = if let Some(fid) = t.flow_id {
                        LinkStreamKey::Flow(fid, t.is_reply)
                    } else if self.ambient_packets.contains(&frame.id) {
                        LinkStreamKey::Ambient(t.origin_node, ip.dst_ip, t.kind, t.is_reply)
                    } else {
                        LinkStreamKey::OneShot(frame.id)
                    };
                    let hold_ticks = if let Some(fid) = t.flow_id {
                        self.flows
                            .get(&fid)
                            .map(|f| (f.interval_ticks.saturating_mul(2)).max(36))
                            .unwrap_or(40)
                    } else if self.ambient_packets.contains(&frame.id) {
                        AMBIENT_TRAFFIC_INTERVAL.saturating_add(12)
                    } else {
                        36
                    };
                    Some((stream_key, t.mbps_weight as f32, hold_ticks))
                }
                _ => None,
            },
            _ => None,
        };

        if let Some((stream_key, weight_mbps, hold_ticks)) = traffic_info {
            let cap = spec.bandwidth_mbps;
            let expire_tick = now.saturating_add(hold_ticks);
            let dir_entries = self.link_bw_entries.entry((link_id, from_node)).or_default();
            dir_entries.retain(|_, &mut (_, exp)| exp > now);
            let other_mbps: f32 = dir_entries
                .iter()
                .filter(|&(&k, _)| k != stream_key)
                .map(|(_, &(m, _))| m)
                .sum();
            let offered_mbps = other_mbps + weight_mbps;

            if offered_mbps > cap {
                let carried = (cap - other_mbps).max(0.0);
                dir_entries.insert(stream_key, (carried, expire_tick));
                if let Some(l) = self.links.get_mut(&link_id) {
                    l.saturated_drops = l.saturated_drops.saturating_add(1);
                    l.current_mbps = cap;
                    l.utilization_pct = 100.0;
                }
                if self.should_emit_debounced_syslog("LINK_SAT", link_id.0, 40) {
                    let label = self.link_label(link_id);
                    self.push_syslog(
                        SyslogSeverity::Warn,
                        "LINK",
                        label,
                        format!(
                            "Link saturated ({offered_mbps:.0}/{cap:.0} Mbps on {}) - dropping packets",
                            spec.standard
                        ),
                        Some(SyslogTarget::Link(link_id)),
                    );
                }
                return Err(format!(
                    "Link saturated ({offered_mbps:.0}/{cap:.0} Mbps on {}) - upgrade cable",
                    spec.standard
                ));
            } else {
                dir_entries.insert(stream_key, (weight_mbps, expire_tick));
                let dir_total = other_mbps + weight_mbps;
                if let Some(l) = self.links.get_mut(&link_id) {
                    l.current_mbps = l.current_mbps.max(dir_total).min(cap);
                    l.utilization_pct = if cap > 0.0 {
                        (l.current_mbps / cap * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    };
                }
            }
        }

        let active_dir = self
            .in_flight
            .iter()
            .filter(|f| f.link_id == link_id && f.from_node == from_node)
            .count();
        let frame_cap = if traffic_info.is_some() {
            spec.max_in_flight.max(8)
        } else {
            spec.max_in_flight
        };
        if active_dir >= frame_cap {
            return Err(format!(
                "Link congested on {port_name}: {} ({}) saturated ({}/{} frames in flight)",
                spec.standard, spec.speed_label, active_dir, spec.max_in_flight
            ));
        }

        let Some((to_node, to_port)) = link.other_end(from_node, from_port) else {
            return Err(format!("Invalid link endpoint on {port_name}"));
        };

        if let Some(p) = self
            .devices
            .get_mut(&from_node)
            .and_then(|d| d.port_mut(from_port))
        {
            p.last_activity_tick = Some(now);
        }

        let flight_id = self.next_flight_id;
        self.next_flight_id += 1;

        self.in_flight.push(InFlightFrame {
            id: flight_id,
            link_id,
            from_node,
            from_port,
            to_node,
            to_port,
            depart_tick: now,
            arrive_tick: now.saturating_add(link.latency_ticks.max(1)),
            frame,
            visual,
        });
        Ok(())
    }

    fn record_drop_at_node(
        &mut self,
        node_id: NodeId,
        src_ip: &str,
        dst_ip: &str,
        port_name: &str,
        protocol: &str,
        reason: &str,
    ) {
        self.record_drop_with_fix(node_id, src_ip, dst_ip, port_name, protocol, reason, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn record_drop_with_fix(
        &mut self,
        node_id: NodeId,
        src_ip: &str,
        dst_ip: &str,
        port_name: &str,
        protocol: &str,
        reason: &str,
        quick_fix: Option<QuickFix>,
    ) {
        self.emit_event_with_fix(
            src_ip,
            dst_ip,
            protocol,
            node_id,
            port_name,
            SimAction::Dropped,
            reason,
            PacketVisualKind::ErrorOrDrop,
            quick_fix,
        );
        self.push_drop(node_id, reason.to_string());
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_event(
        &mut self,
        src_ip: &str,
        dst_ip: &str,
        protocol: &str,
        node_id: NodeId,
        port_name: &str,
        action: SimAction,
        reason: &str,
        visual: PacketVisualKind,
    ) {
        self.emit_event_with_fix(
            src_ip, dst_ip, protocol, node_id, port_name, action, reason, visual, None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_event_with_fix(
        &mut self,
        src_ip: &str,
        dst_ip: &str,
        protocol: &str,
        node_id: NodeId,
        port_name: &str,
        action: SimAction,
        reason: &str,
        visual: PacketVisualKind,
        quick_fix: Option<QuickFix>,
    ) {
        let node_name = self
            .devices
            .get(&node_id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| format!("Node#{}", node_id.0));
        let id = self.next_event_id;
        self.next_event_id += 1;
        self.events.push(SimEvent {
            id,
            tick: self.current_tick,
            src_ip: src_ip.to_string(),
            dst_ip: dst_ip.to_string(),
            protocol: protocol.to_string(),
            node_id,
            node_name,
            port_name: port_name.to_string(),
            action,
            reason: reason.to_string(),
            visual,
            quick_fix,
        });
        if self.events.len() > MAX_EVENTS {
            let excess = self.events.len() - MAX_EVENTS;
            self.events.drain(0..excess);
        }
    }

    fn push_drop(&mut self, node_id: NodeId, reason: String) {
        let id = self.next_visual_id;
        self.next_visual_id += 1;
        self.visual_drops.push(VisualDrop {
            id,
            tick: self.current_tick,
            node_id,
            reason,
        });
        if self.visual_drops.len() > 256 {
            let excess = self.visual_drops.len() - 256;
            self.visual_drops.drain(0..excess);
        }
    }

    fn push_ripple(&mut self, node_id: NodeId, visual: PacketVisualKind) {
        let id = self.next_visual_id;
        self.next_visual_id += 1;
        self.visual_ripples.push(VisualRipple {
            id,
            tick: self.current_tick,
            node_id,
            visual,
        });
        if self.visual_ripples.len() > 256 {
            let excess = self.visual_ripples.len() - 256;
            self.visual_ripples.drain(0..excess);
        }
    }

    fn port_name(&self, node_id: NodeId, port_id: PortId) -> String {
        self.devices
            .get(&node_id)
            .and_then(|d| d.port(port_id))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| format!("p{}", port_id.0))
    }

    fn alloc_packet_id(&mut self) -> PacketId {
        let id = PacketId(self.next_packet_id);
        self.next_packet_id += 1;
        id
    }

    fn link_label(&self, link_id: LinkId) -> String {
        let Some(link) = self.links.get(&link_id) else {
            return format!("Link#{}", link_id.0);
        };
        let name_a = self
            .devices
            .get(&link.node_a)
            .map(|d| d.name.as_str())
            .unwrap_or("?");
        let name_b = self
            .devices
            .get(&link.node_b)
            .map(|d| d.name.as_str())
            .unwrap_or("?");
        format!("{name_a} <-> {name_b}")
    }

    fn should_emit_debounced_syslog(
        &mut self,
        tag: &str,
        entity_id: u64,
        window_ticks: u64,
    ) -> bool {
        let key = (tag.to_string(), entity_id);
        let allow = self
            .syslog_debounce
            .get(&key)
            .is_none_or(|&last_t| self.current_tick.saturating_sub(last_t) >= window_ticks);
        if allow {
            self.syslog_debounce.insert(key, self.current_tick);
        }
        allow
    }

    /// Append a structured operational syslog record (bounded to `MAX_SYSLOG_ENTRIES`).
    pub fn push_syslog(
        &mut self,
        severity: SyslogSeverity,
        category: impl Into<String>,
        source_name: impl Into<String>,
        message: impl Into<String>,
        target: Option<SyslogTarget>,
    ) {
        let id = self.next_syslog_id;
        self.next_syslog_id += 1;
        self.syslog.push_back(SyslogEntry {
            id,
            tick: self.current_tick,
            severity,
            category: category.into(),
            source_name: source_name.into(),
            message: message.into(),
            target,
        });
        while self.syslog.len() > MAX_SYSLOG_ENTRIES {
            self.syslog.pop_front();
        }
    }

    /// Compute live fleet-wide NOC KPIs, fault counts, and top utilized links.
    pub fn noc_summary(&self) -> NocSummary {
        let mut total_devices = 0usize;
        let mut devices_up = 0usize;
        let mut devices_down = 0usize;
        for d in self.devices.values() {
            if d.kind.is_passive() {
                continue;
            }
            total_devices += 1;
            if d.is_powered() {
                devices_up += 1;
            } else {
                devices_down += 1;
            }
        }
        let fleet_up_pct = if total_devices == 0 {
            100.0
        } else {
            (devices_up as f32 / total_devices as f32) * 100.0
        };

        let total_active_watts = self.total_active_watts();

        let active_flows_count = self.flows.values().filter(|f| f.enabled).count();
        let configured_flows_mbps: f32 = self
            .flows
            .values()
            .filter(|f| f.enabled)
            .map(|f| {
                if f.rate_mbps.is_finite() {
                    f.rate_mbps.max(0.0)
                } else {
                    0.0
                }
            })
            .sum();
        let active_flows_mbps = if configured_flows_mbps > 0.0 {
            configured_flows_mbps
        } else if self.ambient_traffic_enabled {
            self.links
                .values()
                .filter(|l| l.up)
                .map(|l| l.current_mbps)
                .fold(0.0_f32, f32::max)
        } else {
            0.0
        };

        let faults = self.collect_faults();
        let active_fault_count = faults.len();
        let critical_fault_count = faults.iter().filter(|f| f.is_critical).count();

        let mut top_links: Vec<LinkUtilizationSummary> = self
            .links
            .values()
            .filter(|l| l.up)
            .map(|l| {
                let spec = l.color.spec();
                LinkUtilizationSummary {
                    link_id: l.id,
                    label: self.link_label(l.id),
                    speed_label: spec.speed_label,
                    current_mbps: l.current_mbps,
                    bandwidth_mbps: spec.bandwidth_mbps,
                    utilization_pct: l.utilization_pct,
                    saturated_drops: l.saturated_drops,
                }
            })
            .collect();
        top_links.sort_by(|a, b| {
            b.utilization_pct
                .total_cmp(&a.utilization_pct)
                .then_with(|| b.current_mbps.total_cmp(&a.current_mbps))
                .then_with(|| b.link_id.cmp(&a.link_id))
        });
        top_links.truncate(8);

        NocSummary {
            total_devices,
            devices_up,
            devices_down,
            fleet_up_pct,
            total_active_watts,
            active_flows_count,
            active_flows_mbps,
            active_fault_count,
            critical_fault_count,
            top_links,
        }
    }

    /// Add a visual If-Then NOC automation rule persisted with the topology.
    pub fn add_automation_rule(
        &mut self,
        name: String,
        mut trigger: RuleTrigger,
        action: RuleAction,
        cooldown_ticks: u64,
    ) -> RuleId {
        match &mut trigger {
            RuleTrigger::LinkCongested { pct, .. } => {
                *pct = if pct.is_finite() {
                    pct.clamp(0.0, 100.0)
                } else {
                    90.0
                };
            }
            RuleTrigger::UpsBatteryBelow { pct, .. } => {
                *pct = if pct.is_finite() {
                    pct.clamp(0.0, 100.0)
                } else {
                    20.0
                };
            }
            _ => {}
        }
        let id = RuleId(self.next_rule_id);
        self.next_rule_id += 1;
        let final_name = if name.trim().is_empty() {
            format!("Rule {id}")
        } else {
            name.trim().to_string()
        };
        self.automation_rules.insert(
            id,
            AutomationRule {
                id,
                name: final_name,
                enabled: true,
                trigger,
                action,
                cooldown_ticks,
                last_fired_tick: None,
                fire_count: 0,
            },
        );
        id
    }

    /// Remove an automation rule by ID.
    pub fn remove_automation_rule(&mut self, id: RuleId) {
        if let Some(removed) = self.automation_rules.remove(&id) {
            if let RuleAction::SwitchWanToBackup(node) = removed.action {
                let still_forced_by_rule = self.automation_rules.values().any(|r| {
                    r.enabled && matches!(r.action, RuleAction::SwitchWanToBackup(n) if n == node)
                });
                if !still_forced_by_rule {
                    self.clear_forced_wan_backup(node);
                }
            }
        }
    }

    /// Enable or disable an existing automation rule.
    pub fn set_automation_rule_enabled(&mut self, id: RuleId, enabled: bool) {
        let mut wan_node_to_check = None;
        if let Some(rule) = self.automation_rules.get_mut(&id) {
            rule.enabled = enabled;
            if !enabled {
                if let RuleAction::SwitchWanToBackup(node) = rule.action {
                    wan_node_to_check = Some(node);
                }
            }
        }
        if let Some(node) = wan_node_to_check {
            let still_forced_by_rule = self.automation_rules.values().any(|r| {
                r.enabled && matches!(r.action, RuleAction::SwitchWanToBackup(n) if n == node)
            });
            if !still_forced_by_rule {
                self.clear_forced_wan_backup(node);
            }
        }
    }

    fn rule_trigger_matches(&self, trigger: &RuleTrigger) -> bool {
        match *trigger {
            RuleTrigger::NodeLostPower(nid) => self
                .devices
                .get(&nid)
                .is_some_and(|dev| !dev.is_powered()),
            RuleTrigger::BreakerTripped(nid) => self.devices.get(&nid).is_some_and(|dev| {
                dev.power.tripped || dev.power.circuits.iter().any(|c| c.tripped)
            }),
            RuleTrigger::LinkDown(lid) => match self.links.get(&lid) {
                None => false,
                Some(link) => {
                    if !link.up || !self.link_health(lid).is_ok() {
                        return true;
                    }
                    let a_up = self.devices.get(&link.node_a).is_some_and(|d| {
                        d.is_powered() && d.port(link.port_a).is_some_and(|p| p.admin_up)
                    });
                    let b_up = self.devices.get(&link.node_b).is_some_and(|d| {
                        d.is_powered() && d.port(link.port_b).is_some_and(|p| p.admin_up)
                    });
                    !a_up || !b_up
                }
            },
            RuleTrigger::LinkCongested { link, pct } => self
                .links
                .get(&link)
                .is_some_and(|l| l.up && l.utilization_pct >= pct),
            RuleTrigger::DdosDetected(nid) => {
                self.devices.contains_key(&nid)
                    && self.ddos_seen_ticks.get(&nid).is_some_and(|&t| {
                        self.current_tick.saturating_sub(t) <= DDOS_DETECT_WINDOW_TICKS
                    })
            }
            RuleTrigger::UpsBatteryBelow { ups, pct } => self
                .devices
                .get(&ups)
                .is_some_and(|dev| dev.kind == NodeKind::Ups && dev.power.battery_pct <= pct),
        }
    }

    fn rule_trigger_context(&self, trigger: &RuleTrigger) -> (String, Option<SyslogTarget>) {
        match *trigger {
            RuleTrigger::NodeLostPower(nid)
            | RuleTrigger::BreakerTripped(nid)
            | RuleTrigger::DdosDetected(nid)
            | RuleTrigger::UpsBatteryBelow { ups: nid, .. } => {
                let name = self
                    .devices
                    .get(&nid)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| format!("Node#{}", nid.0));
                (name, Some(SyslogTarget::Node(nid)))
            }
            RuleTrigger::LinkDown(lid) | RuleTrigger::LinkCongested { link: lid, .. } => {
                let target = self.links.contains_key(&lid).then_some(SyslogTarget::Link(lid));
                (self.link_label(lid), target)
            }
        }
    }

    /// Evaluate all enabled automation rules in deterministic `RuleId` order at the end of `step()`.
    fn evaluate_automation_rules(&mut self) {
        let now = self.current_tick;
        let rule_ids: Vec<RuleId> = self.automation_rules.keys().copied().collect();

        for rid in rule_ids {
            let Some((rule_name, trigger, action, cooldown_ticks, last_fired_tick)) = self
                .automation_rules
                .get(&rid)
                .filter(|r| r.enabled)
                .map(|r| {
                    (
                        r.name.clone(),
                        r.trigger.clone(),
                        r.action.clone(),
                        r.cooldown_ticks,
                        r.last_fired_tick,
                    )
                })
            else {
                continue;
            };

            let cooldown_ready =
                last_fired_tick.is_none_or(|t| now.saturating_sub(t) >= cooldown_ticks);
            if !cooldown_ready {
                continue;
            }

            if !self.rule_trigger_matches(&trigger) {
                continue;
            }

            // Skip dangling action targets cleanly without firing or emitting bogus syslog
            let target_exists = match &action {
                RuleAction::SetPowerSwitch { node, .. }
                | RuleAction::ResetAllBreakers(node)
                | RuleAction::ToggleWafShield { node, .. }
                | RuleAction::SwitchWanToBackup(node) => self.devices.contains_key(node),
                RuleAction::LogNocAlert(_) => true,
            };
            if !target_exists {
                continue;
            }

            if let Some(rule) = self.automation_rules.get_mut(&rid) {
                rule.last_fired_tick = Some(now);
                rule.fire_count = rule.fire_count.saturating_add(1);
            }

            match action {
                RuleAction::SetPowerSwitch { node, on } => {
                    let Some((dev_name, prev_on)) = self
                        .devices
                        .get(&node)
                        .map(|d| (d.name.clone(), d.power.power_switch))
                    else {
                        continue;
                    };
                    if prev_on != on {
                        if let Some(dev) = self.devices.get_mut(&node) {
                            dev.power.power_switch = on;
                        }
                        self.recompute_power_grid(false);
                        self.push_syslog(
                            SyslogSeverity::Warn,
                            "AUTO",
                            dev_name.clone(),
                            format!(
                                "Rule {rid} ({rule_name}): set {dev_name} power switch {}",
                                if on { "ON" } else { "OFF" }
                            ),
                            Some(SyslogTarget::Node(node)),
                        );
                    }
                }
                RuleAction::ResetAllBreakers(node) => {
                    let Some((dev_name, needs_reset)) = self.devices.get(&node).map(|d| {
                        (
                            d.name.clone(),
                            d.power.tripped
                                || !d.power.power_switch
                                || d.power.circuits.iter().any(|c| c.tripped),
                        )
                    }) else {
                        continue;
                    };
                    if needs_reset {
                        self.reset_all_breakers(node);
                        self.push_syslog(
                            SyslogSeverity::Warn,
                            "AUTO",
                            dev_name.clone(),
                            format!("Rule {rid} ({rule_name}): reset all breakers on {dev_name}"),
                            Some(SyslogTarget::Node(node)),
                        );
                    }
                }
                RuleAction::ToggleWafShield { node, on } => {
                    let Some((dev_name, prev_on)) = self
                        .devices
                        .get(&node)
                        .map(|d| (d.name.clone(), d.ddos_mitigation))
                    else {
                        continue;
                    };
                    if prev_on != on {
                        if let Some(dev) = self.devices.get_mut(&node) {
                            dev.ddos_mitigation = on;
                        }
                        self.push_syslog(
                            SyslogSeverity::Warn,
                            "AUTO",
                            dev_name.clone(),
                            format!(
                                "Rule {rid} ({rule_name}): set WAF shield on {dev_name} {}",
                                if on { "ON" } else { "OFF" }
                            ),
                            Some(SyslogTarget::Node(node)),
                        );
                    }
                }
                RuleAction::SwitchWanToBackup(node) => {
                    let Some((dev_name, primary_port, backup_port, prev_path)) =
                        self.devices.get(&node).map(|d| {
                            (
                                d.name.clone(),
                                d.wan_failover.as_ref().and_then(|wf| wf.primary_port),
                                d.wan_failover.as_ref().and_then(|wf| wf.backup_port),
                                d.wan_failover
                                    .as_ref()
                                    .map(|wf| wf.active_path)
                                    .unwrap_or(WanActivePath::Down),
                            )
                        })
                    else {
                        continue;
                    };
                    let already_forced = self.forced_wan_backup.contains_key(&node);
                    let primary_up = primary_port
                        .is_some_and(|p| self.wan_port_reaches_upstream(node, p));
                    self.forced_wan_backup.insert(
                        node,
                        ForcedWanBackupState {
                            primary_port,
                            backup_port,
                            primary_seen_down: !primary_up,
                        },
                    );
                    if !already_forced || prev_path != WanActivePath::Backup {
                        self.recompute_wan_failover_internal(true);
                        self.recompute_vpn_tunnels_internal(true);
                        self.push_syslog(
                            SyslogSeverity::Warn,
                            "AUTO",
                            dev_name.clone(),
                            format!(
                                "Rule {rid} ({rule_name}): switched {dev_name} WAN failover to BACKUP"
                            ),
                            Some(SyslogTarget::Node(node)),
                        );
                    }
                }
                RuleAction::LogNocAlert(msg) => {
                    let (src_name, target) = self.rule_trigger_context(&trigger);
                    let alert = if msg.trim().is_empty() {
                        format!("Rule {rid} ({rule_name}) alert triggered")
                    } else {
                        format!("Rule {rid} ({rule_name}): {}", msg.trim())
                    };
                    self.push_syslog(SyslogSeverity::Critical, "AUTO", src_name, alert, target);
                }
            }
        }
    }

    /// Execute a 1-click infrastructure provisioning playbook atomically against the topology.
    pub fn execute_playbook(&mut self, kind: PlaybookKind) -> Result<String, String> {
        match kind {
            PlaybookKind::ConfigureLanDhcpDns => self.playbook_configure_lan_dhcp_dns(),
            PlaybookKind::EnableOspfEverywhere => self.playbook_enable_ospf_everywhere(),
            PlaybookKind::IsolateCamerasVlan20 => self.playbook_isolate_cameras_vlan20(),
            PlaybookKind::EnableEdgeNatAndWaf => self.playbook_enable_edge_nat_and_waf(),
        }
    }

    fn playbook_configure_lan_dhcp_dns(&mut self) -> Result<String, String> {
        let mut router_ids: Vec<NodeId> = self
            .devices
            .values()
            .filter(|d| {
                matches!(
                    d.kind,
                    NodeKind::Router | NodeKind::Firewall | NodeKind::ModularCoreSwitch
                )
            })
            .map(|d| d.id)
            .collect();
        if router_ids.is_empty() {
            router_ids = self
                .devices
                .values()
                .filter(|d| d.supports_dhcp_server())
                .map(|d| d.id)
                .collect();
        }
        if router_ids.is_empty() {
            return Err("No Router, Firewall, or DHCP-capable server found in topology".into());
        }

        let mut used_ips: BTreeSet<Ipv4Addr> = BTreeSet::new();
        for dev in self.devices.values() {
            for p in &dev.ports {
                if let Some(ip) = p.ip {
                    used_ips.insert(ip);
                }
                for sub in &p.sub_interfaces {
                    used_ips.insert(sub.ip);
                }
            }
        }

        // Step 1: Ensure every target router has a LAN interface IP (auto-filling 192.168.1.1/24 if unconfigured).
        let mut router_gws: Vec<(NodeId, Ipv4Addr, Ipv4Addr)> = Vec::new();
        let mut assigned_any_router_ip = false;
        let mut next_lan_octet: u8 = 1;

        for &rid in &router_ids {
            let lan_choice = self.devices.get(&rid).and_then(|dev| {
                // Prefer eth0 / lan0 if configured, else connected non-WAN port with IP, else any port with IP
                let preferred = dev
                    .ports
                    .iter()
                    .find(|p| {
                        (p.name == "eth0" || p.name == "lan0")
                            && p.ip.is_some()
                            && !self.is_wan_facing_port(rid, p)
                    })
                    .or_else(|| {
                        dev.ports
                            .iter()
                            .find(|p| {
                                p.link_id.is_some()
                                    && p.ip.is_some()
                                    && !self.is_wan_facing_port(rid, p)
                            })
                    })
                    .or_else(|| {
                        dev.ports
                            .iter()
                            .find(|p| p.ip.is_some() && !self.is_wan_facing_port(rid, p))
                    })
                    .or_else(|| dev.ports.iter().find(|p| p.ip.is_some()));
                preferred.map(|p| (p.id, p.ip.unwrap(), p.subnet_mask.unwrap_or(Ipv4Addr::MASK_24)))
            });

            let (gw_ip, mask) = if let Some((_, ip, mask)) = lan_choice {
                (ip, mask)
            } else {
                let mut candidate = Ipv4Addr::new(192, 168, next_lan_octet, 1);
                while used_ips.contains(&candidate) && next_lan_octet < 250 {
                    next_lan_octet += 1;
                    candidate = Ipv4Addr::new(192, 168, next_lan_octet, 1);
                }
                used_ips.insert(candidate);
                let target_port_id = self.devices.get(&rid).and_then(|dev| {
                    dev.ports
                        .iter()
                        .find(|p| {
                            (p.name == "eth0" || p.name == "lan0")
                                && !self.is_wan_facing_port(rid, p)
                        })
                        .or_else(|| {
                            dev.ports
                                .iter()
                                .find(|p| p.link_id.is_some() && !self.is_wan_facing_port(rid, p))
                        })
                        .or_else(|| dev.ports.first())
                        .map(|p| p.id)
                });
                if let Some(pid) = target_port_id {
                    if let Some(p) = self.devices.get_mut(&rid).and_then(|d| d.port_mut(pid)) {
                        p.set_static_ip(candidate, Ipv4Addr::MASK_24);
                        assigned_any_router_ip = true;
                    }
                }
                (candidate, Ipv4Addr::MASK_24)
            };
            router_gws.push((rid, gw_ip, mask));
        }

        // Step 2: Detect dedicated DNS Servers (`ServerRole::Dns`) and enable Auto-DNS on them.
        let dedicated_dns_ids: Vec<NodeId> = self
            .devices
            .values()
            .filter(|d| d.kind == NodeKind::Server && d.server_role == Some(ServerRole::Dns))
            .map(|d| d.id)
            .collect();

        let mut dedicated_dns_ips: Vec<(NodeId, Ipv4Addr)> = Vec::new();
        for &dns_id in &dedicated_dns_ids {
            let existing_ip = self.devices.get(&dns_id).and_then(|d| d.primary_ip());
            let dns_ip = if let Some(ip) = existing_ip {
                ip
            } else {
                let reachable = self.l2_reachable_nodes(dns_id);
                let (_, gw_ip, mask) = router_gws
                    .iter()
                    .copied()
                    .find(|(rid, _, _)| reachable.contains(rid))
                    .unwrap_or(router_gws[0]);
                let [a, b, c, _] = gw_ip.0;
                let mut host_ip = Ipv4Addr::new(a, b, c, 53);
                if used_ips.contains(&host_ip) {
                    for h in 2..=254 {
                        let cand = Ipv4Addr::new(a, b, c, h);
                        if !used_ips.contains(&cand) {
                            host_ip = cand;
                            break;
                        }
                    }
                }
                used_ips.insert(host_ip);
                if let Some(dev) = self.devices.get_mut(&dns_id) {
                    let target_idx = dev
                        .ports
                        .iter()
                        .position(|p| {
                            p.link_id.is_some() && Port::is_dhcp_eligible_port_name(&p.name)
                        })
                        .or_else(|| (!dev.ports.is_empty()).then_some(0));
                    if let Some(idx) = target_idx {
                        dev.ports[idx].set_static_ip(host_ip, mask);
                    }
                    if dev.default_gateway.is_none() {
                        dev.default_gateway = Some(gw_ip);
                        dev.dhcp_leased_gateway = None;
                    }
                }
                host_ip
            };
            if let Some(dev) = self.devices.get_mut(&dns_id) {
                if let Some(cfg) = &mut dev.dns_server {
                    cfg.enabled = true;
                    cfg.auto_register_lan = true;
                } else {
                    dev.dns_server = Some(DnsServerConfig::default_enabled());
                }
            }
            dedicated_dns_ips.push((dns_id, dns_ip));
        }

        // Step 3: Enable DHCP pools + Auto-DNS fallback on routers and point DHCP DNS option cleanly.
        let mut router_dns_map: BTreeMap<NodeId, Ipv4Addr> = BTreeMap::new();
        for &(rid, gw_ip, mask) in &router_gws {
            let reachable = self.l2_reachable_nodes(rid);
            let dns_ip = dedicated_dns_ips
                .iter()
                .find(|(did, _)| reachable.contains(did))
                .or_else(|| dedicated_dns_ips.first())
                .map(|(_, ip)| *ip)
                .unwrap_or(gw_ip);

            if let Some(dev) = self.devices.get_mut(&rid) {
                if dedicated_dns_ips.is_empty() && dev.supports_dns_server() {
                    if let Some(cfg) = &mut dev.dns_server {
                        cfg.enabled = true;
                        cfg.auto_register_lan = true;
                    } else {
                        dev.dns_server = Some(DnsServerConfig::default_enabled());
                    }
                }
                if let Some(cfg) = &mut dev.dhcp_server {
                    cfg.enabled = true;
                    if cfg.gateway.is_none() {
                        cfg.gateway = Some(gw_ip);
                    }
                    if !cfg.pool_start.in_same_subnet(gw_ip, mask) {
                        let [a, b, c, _] = gw_ip.0;
                        cfg.pool_start = Ipv4Addr::new(a, b, c, 100);
                        cfg.pool_end = Ipv4Addr::new(a, b, c, 200);
                        cfg.subnet_mask = mask;
                    }
                    cfg.dns_server = Some(dns_ip);
                } else {
                    dev.dhcp_server = Some(DhcpServerConfig::default_for_lan(
                        gw_ip,
                        mask,
                        Some(dns_ip),
                    ));
                }
                for p in &mut dev.ports {
                    for sub in &mut p.sub_interfaces {
                        if let Some(pool) = &mut sub.dhcp_pool {
                            if pool.dns_server.is_none() {
                                pool.dns_server = Some(dns_ip);
                            }
                        }
                    }
                }
            }
            router_dns_map.insert(rid, dns_ip);
        }

        // Step 4: Configure endpoints (set dns_server_ip, enable dhcp_client on unconfigured hosts, renew DHCP).
        let endpoint_ids: Vec<NodeId> = self
            .devices
            .values()
            .filter(|d| d.kind.is_end_device())
            .map(|d| d.id)
            .collect();

        let fallback_dns = dedicated_dns_ips
            .first()
            .map(|(_, ip)| *ip)
            .or_else(|| router_dns_map.values().next().copied());

        let mut clients_to_renew: Vec<NodeId> = Vec::new();
        for eid in endpoint_ids {
            let reachable = self.l2_reachable_nodes(eid);
            let lan_dns = router_dns_map
                .iter()
                .find(|(rid, _)| reachable.contains(rid))
                .map(|(_, &ip)| ip)
                .or(fallback_dns);
            let lan_gw = self.find_lan_gateway_for_node(eid).map(|(_, gw)| gw);

            let should_renew = if let Some(dev) = self.devices.get_mut(&eid) {
                if let Some(dip) = lan_dns {
                    dev.dns_server_ip = Some(dip);
                    dev.dhcp_leased_dns = None;
                }
                if dev.primary_ip().is_none() {
                    let target_idx = dev
                        .ports
                        .iter()
                        .position(|p| {
                            p.link_id.is_some() && Port::is_dhcp_eligible_port_name(&p.name)
                        })
                        .or_else(|| {
                            dev.ports
                                .iter()
                                .position(|p| Port::is_dhcp_eligible_port_name(&p.name))
                        });
                    if let Some(idx) = target_idx {
                        dev.ports[idx].dhcp_client = true;
                    }
                    dev.is_powered()
                        && dev
                            .ports
                            .iter()
                            .any(|p| p.dhcp_client && p.admin_up && p.link_id.is_some())
                } else {
                    if dev.default_gateway.is_none() {
                        if let Some(gw) = lan_gw {
                            dev.default_gateway = Some(gw);
                            dev.dhcp_leased_gateway = None;
                        }
                    }
                    false
                }
            } else {
                false
            };

            if should_renew {
                clients_to_renew.push(eid);
            }
        }

        if assigned_any_router_ip {
            self.recompute_ospf_internal(true);
            self.recompute_vpn_tunnels_internal(true);
        }

        let mut renewed = 0usize;
        for cid in clients_to_renew {
            if self.renew_dhcp(cid).is_ok() {
                renewed += 1;
            }
        }

        let summary = format!(
            "Configured LAN DHCP & Auto-DNS on {} router(s) (triggered DHCP on {renewed} endpoint(s))",
            router_gws.len()
        );
        self.push_syslog(
            SyslogSeverity::Info,
            "AUTO",
            "PLAYBOOK",
            summary.clone(),
            router_gws.first().map(|&(rid, _, _)| SyslogTarget::Node(rid)),
        );
        Ok(summary)
    }

    fn playbook_enable_ospf_everywhere(&mut self) -> Result<String, String> {
        let ospf_nodes: Vec<NodeId> = self
            .devices
            .values()
            .filter(|d| d.supports_ospf())
            .map(|d| d.id)
            .collect();
        if ospf_nodes.is_empty() {
            return Err("No OSPF-capable devices (Router, Firewall, or Modular Core Switch) found".into());
        }
        for &nid in &ospf_nodes {
            if let Some(dev) = self.devices.get_mut(&nid) {
                dev.ospf = OspfConfig {
                    enabled: true,
                    area: 0,
                };
            }
        }
        self.recompute_ospf();
        self.recompute_vpn_tunnels();
        let total_routes: usize = ospf_nodes
            .iter()
            .filter_map(|nid| self.devices.get(nid))
            .map(|d| d.routing_table.ospf_routes.len())
            .sum();
        let summary = format!(
            "Enabled OSPF Area 0 on {} L3 device(s) ({total_routes} dynamic route(s) converged)",
            ospf_nodes.len()
        );
        self.push_syslog(
            SyslogSeverity::Info,
            "AUTO",
            "PLAYBOOK",
            summary.clone(),
            ospf_nodes.first().copied().map(SyslogTarget::Node),
        );
        Ok(summary)
    }

    fn playbook_isolate_cameras_vlan20(&mut self) -> Result<String, String> {
        let camera_nodes: BTreeSet<NodeId> = self
            .devices
            .values()
            .filter(|d| matches!(d.kind, NodeKind::IpCamera | NodeKind::PtzCamera | NodeKind::Nvr))
            .map(|d| d.id)
            .collect();
        if camera_nodes.is_empty() {
            return Err("No IP Cameras, PTZ Cameras, or NVRs found in topology".into());
        }

        // Step 1: Identify switch ports directly facing cameras/NVRs and tag them Access(20).
        let mut cam_switch_ports: Vec<(NodeId, PortId)> = Vec::new();
        let mut seed_switches: BTreeSet<NodeId> = BTreeSet::new();
        for link in self.links.values() {
            let a_is_sw = self
                .devices
                .get(&link.node_a)
                .is_some_and(|d| d.kind.is_layer2_switch());
            let b_is_sw = self
                .devices
                .get(&link.node_b)
                .is_some_and(|d| d.kind.is_layer2_switch());
            if a_is_sw && camera_nodes.contains(&link.node_b) {
                cam_switch_ports.push((link.node_a, link.port_a));
                seed_switches.insert(link.node_a);
            } else if b_is_sw && camera_nodes.contains(&link.node_a) {
                cam_switch_ports.push((link.node_b, link.port_b));
                seed_switches.insert(link.node_b);
            }
        }

        if cam_switch_ports.is_empty() {
            return Err("No L2 switch ports connected to Cameras or NVRs".into());
        }

        for &(sw_id, pid) in &cam_switch_ports {
            if let Some(dev) = self.devices.get_mut(&sw_id) {
                if let Some(p) = dev.port_mut(pid) {
                    p.vlan_mode = PortVlanMode::Access(20);
                }
                dev.mac_table.remove_port(pid);
            }
        }

        // Step 2: Expand across switch-to-switch fabric to find all affected L2 switches.
        let mut affected_switches: BTreeSet<NodeId> = seed_switches.clone();
        let mut queue: VecDeque<NodeId> = seed_switches.into_iter().collect();
        while let Some(cur) = queue.pop_front() {
            for link in self.links.values() {
                if !link.up {
                    continue;
                }
                let other = if link.node_a == cur {
                    Some(link.node_b)
                } else if link.node_b == cur {
                    Some(link.node_a)
                } else {
                    None
                };
                if let Some(nid) = other {
                    if self
                        .devices
                        .get(&nid)
                        .is_some_and(|d| d.kind.is_layer2_switch())
                        && affected_switches.insert(nid)
                    {
                        queue.push_back(nid);
                    }
                }
            }
        }

        // Step 3: Set switch-to-switch links & switch-to-L3-router uplinks on affected switches to Trunk (All).
        // Group affected switches by connected component so multi-router fabrics get one primary VLAN 20 gateway per component.
        let mut sw_comp: BTreeMap<NodeId, NodeId> = BTreeMap::new();
        for &sw_start in &affected_switches {
            if sw_comp.contains_key(&sw_start) {
                continue;
            }
            let mut cq: VecDeque<NodeId> = VecDeque::new();
            sw_comp.insert(sw_start, sw_start);
            cq.push_back(sw_start);
            while let Some(cur) = cq.pop_front() {
                for link in self.links.values() {
                    if !link.up {
                        continue;
                    }
                    let other = if link.node_a == cur {
                        Some(link.node_b)
                    } else if link.node_b == cur {
                        Some(link.node_a)
                    } else {
                        None
                    };
                    if let Some(nid) = other {
                        if affected_switches.contains(&nid) && !sw_comp.contains_key(&nid) {
                            sw_comp.insert(nid, sw_start);
                            cq.push_back(nid);
                        }
                    }
                }
            }
        }

        let mut trunk_ports: Vec<(NodeId, PortId)> = Vec::new();
        let mut comp_l3_candidates: BTreeMap<NodeId, Vec<(NodeId, PortId)>> = BTreeMap::new();
        for link in self.links.values() {
            if !link.up {
                continue;
            }
            let a_aff = affected_switches.contains(&link.node_a);
            let b_aff = affected_switches.contains(&link.node_b);
            if a_aff && b_aff {
                trunk_ports.push((link.node_a, link.port_a));
                trunk_ports.push((link.node_b, link.port_b));
            } else if a_aff
                && self
                    .devices
                    .get(&link.node_b)
                    .is_some_and(|d| d.supports_vlan_subinterfaces())
            {
                trunk_ports.push((link.node_a, link.port_a));
                let root = sw_comp.get(&link.node_a).copied().unwrap_or(link.node_a);
                comp_l3_candidates
                    .entry(root)
                    .or_default()
                    .push((link.node_b, link.port_b));
            } else if b_aff
                && self
                    .devices
                    .get(&link.node_a)
                    .is_some_and(|d| d.supports_vlan_subinterfaces())
            {
                trunk_ports.push((link.node_b, link.port_b));
                let root = sw_comp.get(&link.node_b).copied().unwrap_or(link.node_b);
                comp_l3_candidates
                    .entry(root)
                    .or_default()
                    .push((link.node_a, link.port_a));
            }
        }

        // Select one deterministic primary L3 gateway per connected switch component (avoiding duplicate 192.168.20.1/24 IPs)
        let mut l3_uplinks: BTreeMap<NodeId, PortId> = BTreeMap::new();
        for cands in comp_l3_candidates.values() {
            let chosen = cands.iter().copied().min_by_key(|&(nid, pid)| {
                let dev = self.devices.get(&nid);
                let has_v20 = dev
                    .and_then(|d| d.port(pid))
                    .is_some_and(|p| p.sub_interface(20).is_some());
                let powered = dev.is_some_and(|d| d.is_powered());
                let kind_rank = match dev.map(|d| d.kind) {
                    Some(NodeKind::Router) => 0u8,
                    Some(NodeKind::Firewall) => 1u8,
                    Some(NodeKind::ModularCoreSwitch) => 2u8,
                    _ => 3u8,
                };
                (!has_v20, !powered, kind_rank, nid.0, pid.0)
            });
            if let Some((l3_id, l3_port)) = chosen {
                l3_uplinks.entry(l3_id).or_insert(l3_port);
            }
        }

        for &(sw_id, pid) in &trunk_ports {
            if let Some(dev) = self.devices.get_mut(&sw_id) {
                if let Some(p) = dev.port_mut(pid) {
                    p.vlan_mode = PortVlanMode::trunk_all();
                }
            }
        }
        for &sw_id in &affected_switches {
            if let Some(dev) = self.devices.get_mut(&sw_id) {
                dev.mac_table.clear();
            }
        }

        // Step 4: Configure VLAN 20 gateway 192.168.20.1/24 + DHCP pool on connected Router/Firewall/ModularCoreSwitch.
        let cam_gw = Ipv4Addr::new(192, 168, 20, 1);
        let mut gw_count = 0usize;
        for (&l3_id, &l3_port) in &l3_uplinks {
            if self
                .add_vlan_gateway(l3_id, l3_port, 20, cam_gw, Ipv4Addr::MASK_24, true)
                .is_ok()
            {
                if let Some(dev) = self.devices.get_mut(&l3_id) {
                    dev.arp_cache.clear();
                }
                gw_count += 1;
            }
        }

        self.recompute_stp();

        // Step 5: Clear stale ARP on isolated cameras/NVRs and trigger VLAN 20 DHCP leases if needed.
        let mut dhcp_triggered = 0usize;
        let cam_net = Ipv4Addr::new(192, 168, 20, 0);
        for &cam_id in &camera_nodes {
            let needs_dhcp = if let Some(dev) = self.devices.get_mut(&cam_id) {
                dev.arp_cache.clear();
                let in_v20 = dev
                    .primary_ip()
                    .is_some_and(|ip| ip.in_same_subnet(cam_net, Ipv4Addr::MASK_24));
                if in_v20 {
                    if dev.default_gateway.is_none() && gw_count > 0 {
                        dev.default_gateway = Some(cam_gw);
                        dev.dhcp_leased_gateway = None;
                    }
                    false
                } else if dev.primary_ip().is_none() || dev.ports.iter().any(|p| p.dhcp_client) {
                    gw_count > 0 && dev.is_powered()
                } else {
                    false
                }
            } else {
                false
            };
            if needs_dhcp && self.renew_dhcp(cam_id).is_ok() {
                dhcp_triggered += 1;
            }
        }

        let summary = format!(
            "Isolated {} camera/NVR port(s) on VLAN 20, trunked {} uplink port(s), added {} VLAN 20 gateway(s) (192.168.20.1/24, {dhcp_triggered} DHCP renew(s))",
            cam_switch_ports.len(),
            trunk_ports.len(),
            gw_count
        );
        self.push_syslog(
            SyslogSeverity::Info,
            "AUTO",
            "PLAYBOOK",
            summary.clone(),
            l3_uplinks
                .keys()
                .next()
                .copied()
                .or_else(|| affected_switches.iter().next().copied())
                .map(SyslogTarget::Node),
        );
        Ok(summary)
    }

    fn playbook_enable_edge_nat_and_waf(&mut self) -> Result<String, String> {
        let all_l3: Vec<NodeId> = self
            .devices
            .values()
            .filter(|d| d.supports_wan_failover())
            .map(|d| d.id)
            .collect();
        let edge_l3: Vec<NodeId> = all_l3
            .iter()
            .copied()
            .filter(|&nid| {
                self.resolve_wan_port(nid).is_some()
                    || self.devices.get(&nid).is_some_and(|d| {
                        d.wan_failover.is_some()
                            || d.ports
                                .iter()
                                .any(|p| p.link_id.is_some() && self.is_wan_facing_port(nid, p))
                    })
            })
            .collect();
        let nat_targets = if edge_l3.is_empty() { all_l3 } else { edge_l3 };

        let waf_targets: Vec<NodeId> = self
            .devices
            .values()
            .filter(|d| d.kind == NodeKind::DdosWaf)
            .map(|d| d.id)
            .collect();

        if nat_targets.is_empty() && waf_targets.is_empty() {
            return Err(
                "No edge Router, Firewall, Modular Core Switch, or DDoS/WAF appliance found".into(),
            );
        }

        for &nid in &nat_targets {
            if let Some(dev) = self.devices.get_mut(&nid) {
                dev.firewall.nat_enabled = true;
            }
        }
        for &nid in &waf_targets {
            if let Some(dev) = self.devices.get_mut(&nid) {
                dev.ddos_mitigation = true;
            }
        }

        self.recompute_wan_failover();

        let summary = format!(
            "Enabled NAT on {} edge device(s) and WAF shield ON for {} DDoS/WAF appliance(s)",
            nat_targets.len(),
            waf_targets.len()
        );
        self.push_syslog(
            SyslogSeverity::Info,
            "AUTO",
            "PLAYBOOK",
            summary.clone(),
            nat_targets
                .first()
                .copied()
                .or_else(|| waf_targets.first().copied())
                .map(SyslogTarget::Node),
        );
        Ok(summary)
    }
}

/// Apply 802.1Q egress VLAN filtering & tagging/untagging for a switch port.
fn prepare_switch_egress_frame(
    frame: &EthernetFrame,
    out_mode: &PortVlanMode,
    vlan_id: u16,
) -> Option<EthernetFrame> {
    if !out_mode.allows_vlan(vlan_id) {
        return None;
    }
    let mut out = frame.clone();
    out.vlan_tag = match out_mode {
        PortVlanMode::Access(_) => None,
        PortVlanMode::Trunk { native, .. } => {
            if vlan_id == *native {
                None
            } else {
                Some(vlan_id)
            }
        }
    };
    Some(out)
}

/// Normalize a hostname / DNS query for case-insensitive matching, stripping optional `.lan`/`.local` suffixes.
fn normalize_dns_label(raw: &str) -> String {
    let lower = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(stripped) = lower.strip_suffix(".lan") {
        stripped.to_string()
    } else if let Some(stripped) = lower.strip_suffix(".local") {
        stripped.to_string()
    } else {
        lower
    }
}

/// Generate a clean unique copy name (e.g. `PC-1` -> `PC-2`, `CORE-RACK-01` -> `CORE-RACK-02`,
/// `WEB-SRV` -> `WEB-SRV-2`) avoiding any collision in `existing`.
fn next_unique_copy_name(existing: &BTreeSet<String>, original: &str) -> String {
    if !existing.contains(original) {
        return original.to_string();
    }
    if let Some((prefix, suffix)) = original.rsplit_once('-') {
        if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
            let width = suffix.len();
            if let Ok(start) = suffix.parse::<usize>() {
                if start < 99_999 {
                    for n in start.saturating_add(1)..100_000 {
                        let candidate = format!("{prefix}-{n:0width$}");
                        if !existing.contains(&candidate) {
                            return candidate;
                        }
                    }
                }
            }
        }
    }
    for n in 2..100_000 {
        let candidate = format!("{original}-{n}");
        if !existing.contains(&candidate) {
            return candidate;
        }
    }
    format!("{original}-copy")
}
