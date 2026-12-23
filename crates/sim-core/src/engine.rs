use crate::device::{
    BreakerCircuit, Device, NasConfig, NodeKind, PendingArpPacket, Port, PowerState, RackMount,
    ServerRole,
};
use crate::events::{SimAction, SimEvent, VisualDrop, VisualRipple};
use crate::packet::{
    ArpOp, ArpPacket, EtherType, EthernetFrame, IcmpKind, IcmpPacket, IpProtocol, Ipv4Packet,
    L2Payload, L3Payload, PacketVisualKind,
};
use crate::tables::{
    ArpCache, FirewallAction, FirewallConfig, FirewallProtocol, MacTable, RoutingTable,
};
use crate::topology::{
    build_starter_topology, CableColor, ClipboardData, FaultTarget, FloorZone, Link, LinkHealth,
    PasteResult, PowerLink, Rack, SimFault, StickyNote, TopologyFile, TopologySnapshot, ZoneColor,
};
use crate::types::{
    Ipv4Addr, LinkId, MacAddr, NodeId, NoteId, PacketId, PortId, PowerLinkId, RackId, Vec2, ZoneId,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const ARP_TIMEOUT_TICKS: u64 = 80;
const MAX_EVENTS: usize = 2000;
const MAX_TRACEROUTE_HOPS: u8 = 12;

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
        let elapsed = (current_tick.saturating_sub(self.depart_tick)) as f32
            + sub_tick_alpha.clamp(0.0, 1.0);
        (elapsed / span).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Copy)]
enum RouteResolution {
    Resolved {
        out_port: PortId,
        next_hop: Ipv4Addr,
    },
    NoRoute,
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
    pub in_flight: Vec<InFlightFrame>,
    pub events: Vec<SimEvent>,
    pub visual_drops: Vec<VisualDrop>,
    pub visual_ripples: Vec<VisualRipple>,

    next_rack_id: u64,
    next_node_id: u64,
    next_port_id: u64,
    next_link_id: u64,
    next_power_link_id: u64,
    next_zone_id: u64,
    next_note_id: u64,
    next_packet_id: u64,
    next_event_id: u64,
    next_flight_id: u64,
    next_visual_id: u64,
    next_mac_seq: u64,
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
            in_flight: Vec::new(),
            events: Vec::new(),
            visual_drops: Vec::new(),
            visual_ripples: Vec::new(),
            next_rack_id: 1,
            next_node_id: 1,
            next_port_id: 1,
            next_link_id: 1,
            next_power_link_id: 1,
            next_zone_id: 1,
            next_note_id: 1,
            next_packet_id: 1,
            next_event_id: 1,
            next_flight_id: 1,
            next_visual_id: 1,
            next_mac_seq: 1,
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
        let rack_num = self.racks.len() + 1;
        let rack = Rack {
            id,
            name: name.unwrap_or_else(|| format!("RACK-{rack_num:02}")),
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
        let name = format!("{prefix}-{count_same}");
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

            ports.push(Port {
                id: pid,
                name: port_name.to_string(),
                mac,
                ip,
                subnet_mask,
                link_id: None,
                admin_up: true,
                last_activity_tick: None,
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
            firewall: FirewallConfig::default(),
            pending_arp: Vec::new(),
            terminal_lines: Vec::new(),
            next_icmp_seq: 1,
        };

        self.devices.insert(id, device);
        self.recompute_power_grid(false);
        id
    }

    pub fn remove_device(&mut self, node_id: NodeId) {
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
        self.devices.remove(&node_id);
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
        let prev_powered: BTreeMap<NodeId, bool> = self
            .devices
            .iter()
            .map(|(&id, d)| (id, d.power.is_powered))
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
        let mut tripped_events: Vec<(NodeId, String)> = Vec::new();
        let mut battery_empty_events: Vec<(NodeId, String)> = Vec::new();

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
                                *circuit_loads.entry((src_id, slot)).or_default() += kw;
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
                            tripped_events.push((
                                id,
                                format!(
                                    "Branch breaker {} tripped on {} ({cload}W > {}W)",
                                    c.label, d.name, c.max_watts
                                ),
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
                        tripped_events.push((
                            id,
                            format!(
                                "Power overload tripped {label} on {} ({load}W > {}W)",
                                d.name, d.power.max_watts
                            ),
                        ));
                    }
                }
            }

            if !any_tripped {
                // Only emit PoE budget drop events once the AC power grid has settled
                for (nid, reason) in poe_over_budget {
                    if prev_powered.get(&nid).copied().unwrap_or(false) {
                        tripped_events.push((nid, reason));
                    }
                }
                break;
            }
        }

        // Advance UPS battery charge/drain on simulation ticks
        if advance_battery {
            let mut depleted_any = false;
            for (&id, d) in self.devices.iter_mut() {
                if d.kind == NodeKind::Ups && d.power.is_powered {
                    if d.power.on_battery {
                        let drain = 0.025 + (d.power.current_load_watts as f32 / 1500.0) * 0.25;
                        d.power.battery_pct = (d.power.battery_pct - drain).max(0.0);
                        if d.power.battery_pct <= 0.0 {
                            depleted_any = true;
                            battery_empty_events
                                .push((id, format!("{} battery depleted (0%)", d.name)));
                        }
                    } else if d.power.battery_pct < 100.0 {
                        d.power.battery_pct = (d.power.battery_pct + 0.18).min(100.0);
                    }
                }
            }
            if depleted_any {
                self.recompute_power_grid(false);
            }
        }

        // Clear volatile RAM (MAC/ARP tables & pending queues) on devices that just lost power
        for (&id, d) in self.devices.iter_mut() {
            if prev_powered.get(&id).copied().unwrap_or(false) && !d.power.is_powered {
                d.mac_table.clear();
                d.arp_cache.clear();
                d.pending_arp.clear();
            }
        }

        for (nid, reason) in tripped_events.into_iter().chain(battery_empty_events) {
            self.record_drop_at_node(nid, "-", "-", "POWER", "POWER", &reason);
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
        };
        self.links.insert(link_id, link);

        if let Some(pa) = self.devices.get_mut(&node_a).and_then(|d| d.port_mut(port_a)) {
            pa.link_id = Some(link_id);
        }
        if let Some(pb) = self.devices.get_mut(&node_b).and_then(|d| d.port_mut(port_b)) {
            pb.link_id = Some(link_id);
        }

        self.recompute_power_grid(false);
        Ok(link_id)
    }

    /// Change a patch cable's physical type, updating its default wire latency and recomputing PoE.
    pub fn set_link_color(&mut self, link_id: LinkId, color: CableColor) {
        if let Some(link) = self.links.get_mut(&link_id) {
            link.color = color;
            link.latency_ticks = color.default_latency_ticks();
        }
        self.recompute_power_grid(false);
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
                }
                da.mac_table.remove_port(link.port_a);
            }
            if let Some(db) = self.devices.get_mut(&link.node_b) {
                if let Some(pb) = db.port_mut(link.port_b) {
                    pb.link_id = None;
                }
                db.mac_table.remove_port(link.port_b);
            }
            self.in_flight.retain(|f| f.link_id != link_id);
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
        self.in_flight.clear();
        self.events.clear();
        self.visual_drops.clear();
        self.visual_ripples.clear();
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
            if dev.ports.is_empty() || dev.ports.iter().any(|p| p.ip.is_some()) {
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
                port.ip = Some(Ipv4Addr::new(prefix[0], prefix[1], prefix[2], host));
                port.subnet_mask = Some(Ipv4Addr::MASK_24);
                if dev.default_gateway.is_none() && !dev.kind.is_router_like() {
                    dev.default_gateway = gateway;
                }
                configured += 1;
            }
        }

        configured
    }

    /// Scan all devices and links for live electrical, physical-layer, and PoE faults.
    pub fn collect_faults(&self) -> Vec<SimFault> {
        let mut faults = Vec::new();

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
                });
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
            let link_label = format!("{name_a} ↔ {name_b}");

            match self.link_health(link.id) {
                LinkHealth::MediaMismatch { reason } => {
                    faults.push(SimFault {
                        target: FaultTarget::Link(link.id),
                        title: format!("{link_label} — Media Mismatch"),
                        detail: reason,
                        is_critical: true,
                    });
                }
                LinkHealth::ExceedsMaxReach { reason, .. } => {
                    faults.push(SimFault {
                        target: FaultTarget::Link(link.id),
                        title: format!("{link_label} — Max Reach Exceeded"),
                        detail: reason,
                        is_critical: true,
                    });
                }
                LinkHealth::Ok | LinkHealth::AdminDown => {}
            }

            if let Some(issue) = self.link_poe_issue(link.id) {
                faults.push(SimFault {
                    target: FaultTarget::Link(link.id),
                    title: format!("{link_label} — PoE Cable Mismatch"),
                    detail: issue,
                    is_critical: false,
                });
            }
        }

        faults.sort_by_key(|f| !f.is_critical);
        faults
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

    /// Reset transient runtime state (in-flight frames, MAC/ARP tables, logs) while keeping topology.
    pub fn reset_runtime_state(&mut self) {
        self.current_tick = 0;
        self.in_flight.clear();
        self.events.clear();
        self.visual_drops.clear();
        self.visual_ripples.clear();
        for d in self.devices.values_mut() {
            d.mac_table.clear();
            d.arp_cache.clear();
            d.pending_arp.clear();
            d.next_icmp_seq = 1;
            d.power.tripped = false;
            for c in &mut d.power.circuits {
                c.tripped = false;
            }
            if d.kind == NodeKind::Ups {
                d.power.battery_pct = 100.0;
            }
            for p in &mut d.ports {
                p.last_activity_tick = None;
            }
        }
        self.recompute_power_grid(false);
    }

    pub fn export_json(&self, name: impl Into<String>) -> Result<String, String> {
        let topo = TopologyFile {
            version: TopologyFile::CURRENT_VERSION,
            name: name.into(),
            racks: self.racks.values().cloned().collect(),
            devices: self.devices.values().cloned().collect(),
            links: self.links.values().cloned().collect(),
            power_links: self.power_links.values().cloned().collect(),
            zones: self.zones.values().cloned().collect(),
            notes: self.notes.values().cloned().collect(),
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
                p.link_id = None;
                p.last_activity_tick = None;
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
            dev.pending_arp.clear();
            dev.next_icmp_seq = 1;
            self.devices.insert(dev.id, dev);
        }

        for link in topo.links {
            max_link = max_link.max(link.id.0);
            if let (Some(da), Some(db)) = (
                self.devices.get(&link.node_a),
                self.devices.get(&link.node_b),
            ) {
                if da.port(link.port_a).is_some() && db.port(link.port_b).is_some() {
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

        self.next_rack_id = max_rack + 1;
        self.next_node_id = max_node + 1;
        self.next_port_id = max_port + 1;
        self.next_link_id = max_link + 1;
        self.next_power_link_id = max_plink + 1;
        self.next_zone_id = max_zone + 1;
        self.next_note_id = max_note + 1;
        self.next_mac_seq = max_port + 10;
        self.recompute_power_grid(false);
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
            next_rack_id: self.next_rack_id,
            next_node_id: self.next_node_id,
            next_port_id: self.next_port_id,
            next_link_id: self.next_link_id,
            next_power_link_id: self.next_power_link_id,
            next_zone_id: self.next_zone_id,
            next_note_id: self.next_note_id,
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
        self.next_rack_id = snap.next_rack_id;
        self.next_node_id = snap.next_node_id;
        self.next_port_id = snap.next_port_id;
        self.next_link_id = snap.next_link_id;
        self.next_power_link_id = snap.next_power_link_id;
        self.next_zone_id = snap.next_zone_id;
        self.next_note_id = snap.next_note_id;
        self.next_mac_seq = snap.next_mac_seq;

        self.in_flight.clear();
        self.visual_drops.clear();
        self.visual_ripples.clear();
        for dev in self.devices.values_mut() {
            dev.pending_arp.clear();
        }
        self.recompute_power_grid(false);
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
            .filter_map(|nid| self.devices.get(nid).cloned())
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

                new_ports.push(Port {
                    id: new_pid,
                    name: orig_port.name.clone(),
                    mac: new_mac,
                    ip: orig_port.ip,
                    subnet_mask: orig_port.subnet_mask,
                    link_id: None,
                    admin_up: orig_port.admin_up,
                    last_activity_tick: None,
                });
            }

            let mut new_routes = orig_dev.routing_table.clone();
            for route in &mut new_routes.routes {
                if let Some(old_pid) = route.out_port {
                    route.out_port = port_map.get(&(orig_dev.id, old_pid)).copied();
                }
            }

            let mut new_power = orig_dev.power.clone();
            new_power.current_load_watts = 0;
            new_power.on_battery = false;

            let new_dev = Device {
                id: new_nid,
                kind: orig_dev.kind,
                name: new_name,
                hostname: new_hostname,
                position: target_pos,
                rack_mount: target_mount,
                ports: new_ports,
                default_gateway: orig_dev.default_gateway,
                server_role: orig_dev.server_role,
                nas_config: orig_dev.nas_config.clone(),
                power: new_power,
                mac_table: MacTable::default(),
                arp_cache: ArpCache::default(),
                routing_table: new_routes,
                firewall: orig_dev.firewall.clone(),
                pending_arp: Vec::new(),
                terminal_lines: Vec::new(),
                next_icmp_seq: 1,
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

        self.recompute_power_grid(false);
        result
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
            let reason = format!("Target '{target_name}' has no IPv4 address configured");
            self.record_drop_at_node(dst_node, "-", "-", "-", "ICMP-REQ", &reason);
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
            let reason = format!("'{node_name}' has no IPv4 address configured");
            self.record_drop_at_node(src_node, "-", &dst_ip.to_string(), "-", "ICMP-REQ", &reason);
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
                let reason = format!("No route to host {dst_ip}");
                self.record_drop_at_node(
                    src_node,
                    &src_ip_str,
                    &dst_ip.to_string(),
                    "-",
                    if is_traceroute { "TRACEROUTE" } else { "ICMP-REQ" },
                    &reason,
                );
                if let Some(d) = self.devices.get_mut(&src_node) {
                    d.push_terminal_line(format!("connect: {reason}"));
                }
                Err(reason)
            }
            RouteResolution::Resolved { out_port, next_hop } => {
                let Some(src_ip) = self.devices[&src_node]
                    .port(out_port)
                    .and_then(|p| p.ip)
                else {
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

                self.transmit_ipv4_on_port(src_node, out_port, next_hop, ip_pkt, true)
            }
        }
    }

    /// Advance the simulation clock by exactly 1 deterministic tick.
    pub fn step(&mut self) {
        self.current_tick += 1;
        let now = self.current_tick;

        // 0. Update electrical power grid, UPS battery drain/charge, and overload breakers.
        self.recompute_power_grid(true);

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

        // 2. Check ARP cache expiration and pending ARP timeouts across all devices.
        let node_ids: Vec<NodeId> = self.devices.keys().copied().collect();
        for nid in node_ids {
            let mut timed_out = Vec::new();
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
        }

        // 3. Prune expired visual markers so memory stays bounded.
        self.visual_drops
            .retain(|d| now.saturating_sub(d.tick) <= 65);
        self.visual_ripples
            .retain(|r| now.saturating_sub(r.tick) <= 40);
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

        // Step 1: Dynamic source MAC learning
        let learned = self
            .devices
            .get_mut(&node_id)
            .map(|d| d.mac_table.learn(frame.src_mac, in_port, now))
            .unwrap_or(false);

        if learned {
            self.emit_event(
                &src_ip,
                &dst_ip,
                proto,
                node_id,
                in_port_name,
                SimAction::Learned,
                &format!("Learned MAC {} on {}", frame.src_mac, in_port_name),
                visual,
            );
        }

        // Step 2: Forwarding decision (known unicast vs flood)
        let known_out_port = if frame.dst_mac.is_broadcast() {
            None
        } else {
            self.devices
                .get(&node_id)
                .and_then(|d| d.mac_table.lookup(frame.dst_mac))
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
            let out_name = self.port_name(node_id, out_port);
            match self.enqueue_frame_on_port(node_id, out_port, frame.clone()) {
                Ok(()) => {
                    self.emit_event(
                        &src_ip,
                        &dst_ip,
                        proto,
                        node_id,
                        &out_name,
                        SimAction::Forwarded,
                        &format!("Switched unicast {} -> {}", frame.dst_mac, out_name),
                        visual,
                    );
                }
                Err(reason) => {
                    self.record_drop_at_node(node_id, &src_ip, &dst_ip, &out_name, proto, &reason);
                }
            }
            return;
        }

        // Flood out all other connected admin_up ports
        let flood_ports: Vec<(PortId, String)> = self
            .devices
            .get(&node_id)
            .map(|d| {
                d.ports
                    .iter()
                    .filter(|p| p.id != in_port && p.admin_up && p.link_id.is_some())
                    .map(|p| (p.id, p.name.clone()))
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
                "No other connected ports to flood",
            );
            return;
        }

        let flood_reason = if frame.dst_mac.is_broadcast() {
            format!("Broadcast flooded out {} port(s)", flood_ports.len())
        } else {
            format!(
                "Unknown unicast {} flooded out {} port(s)",
                frame.dst_mac,
                flood_ports.len()
            )
        };
        let mut sent_any = false;
        let mut last_err: Option<(String, String)> = None;
        for (pid, pname) in &flood_ports {
            match self.enqueue_frame_on_port(node_id, *pid, frame.clone()) {
                Ok(()) => sent_any = true,
                Err(reason) => last_err = Some((pname.clone(), reason)),
            }
        }
        if !sent_any {
            if let Some((pname, reason)) = last_err {
                if !reason.contains("disconnected") {
                    self.record_drop_at_node(node_id, &src_ip, &dst_ip, &pname, proto, &reason);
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

        match frame.payload {
            L2Payload::Arp(arp) => {
                self.handle_arp_packet(node_id, in_port, in_port_name, in_port_mac, arp);
            }
            L2Payload::Ipv4(ip_pkt) => {
                self.handle_ipv4_packet(node_id, in_port, in_port_name, ip_pkt);
            }
        }
    }

    fn handle_arp_packet(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        in_port_mac: MacAddr,
        arp: ArpPacket,
    ) {
        let now = self.current_tick;
        let port_ip = self
            .devices
            .get(&node_id)
            .and_then(|d| d.port(in_port))
            .and_then(|p| p.ip);

        // Learn sender's IP -> MAC mapping into ARP cache (opportunistic learning if same subnet or direct reply)
        let should_learn = arp.op == ArpOp::Reply
            || port_ip == Some(arp.target_ip)
            || self
                .devices
                .get(&node_id)
                .and_then(|d| d.port(in_port))
                .and_then(|p| Some((p.ip?, p.subnet_mask?)))
                .is_some_and(|(pip, mask)| pip.in_same_subnet(arp.sender_ip, mask));

        if should_learn {
            if let Some(d) = self.devices.get_mut(&node_id) {
                d.arp_cache.insert(arp.sender_ip, arp.sender_mac, now);
            }
        }

        match arp.op {
            ArpOp::Request => {
                if port_ip == Some(arp.target_ip) {
                    // Send ARP Reply back to requester
                    let reply_frame = EthernetFrame {
                        id: self.alloc_packet_id(),
                        src_mac: in_port_mac,
                        dst_mac: arp.sender_mac,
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
                self.flush_pending_arp(node_id, arp.sender_ip, arp.sender_mac);
            }
        }
    }

    fn flush_pending_arp(&mut self, node_id: NodeId, resolved_ip: Ipv4Addr, resolved_mac: MacAddr) {
        let mut ready = Vec::new();
        if let Some(dev) = self.devices.get_mut(&node_id) {
            let mut keep = Vec::new();
            for p in dev.pending_arp.drain(..) {
                if p.next_hop_ip == resolved_ip {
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
            let src_ip = pending.ipv4.src_ip.to_string();
            let dst_ip = pending.ipv4.dst_ip.to_string();
            let frame = EthernetFrame {
                id: pending.packet_id,
                src_mac,
                dst_mac: resolved_mac,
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
                        &port_name,
                        SimAction::Forwarded,
                        &format!("Dispatched queued packet to {resolved_ip} ({resolved_mac})"),
                        visual,
                    );
                }
                Err(reason) => {
                    self.record_drop_at_node(
                        node_id,
                        &src_ip,
                        &dst_ip,
                        &port_name,
                        proto,
                        &reason,
                    );
                }
            }
        }
    }

    fn handle_ipv4_packet(
        &mut self,
        node_id: NodeId,
        in_port: PortId,
        in_port_name: &str,
        mut ip_pkt: Ipv4Packet,
    ) {
        let (node_kind, is_local_dest, firewall_verdict) = {
            let Some(dev) = self.devices.get(&node_id) else {
                return;
            };
            let verdict = if dev.kind.has_firewall_acl() {
                Some(dev.firewall.evaluate(
                    ip_pkt.src_ip,
                    ip_pkt.dst_ip,
                    FirewallProtocol::Icmp,
                ))
            } else {
                None
            };
            (dev.kind, dev.has_ip(ip_pkt.dst_ip), verdict)
        };

        let src_ip_str = ip_pkt.src_ip.to_string();
        let dst_ip_str = ip_pkt.dst_ip.to_string();
        let L3Payload::Icmp(ref icmp) = ip_pkt.payload;
        let proto_label = match icmp.kind {
            IcmpKind::EchoRequest if icmp.is_traceroute => "TRACEROUTE",
            IcmpKind::EchoRequest => "ICMP-REQ",
            IcmpKind::EchoReply => "ICMP-REP",
            IcmpKind::TimeExceeded => "ICMP-TTL",
            IcmpKind::DestinationUnreachable { .. } => "ICMP-UNR",
        };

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
            let L3Payload::Icmp(orig_icmp) = ip_pkt.payload;
            if matches!(orig_icmp.kind, IcmpKind::EchoRequest) {
                if let Some(router_ip) = self
                    .devices
                    .get(&node_id)
                    .and_then(|d| d.port(in_port).and_then(|p| p.ip).or_else(|| d.primary_ip()))
                {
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
                    if let RouteResolution::Resolved { out_port, next_hop } =
                        self.resolve_route(node_id, ttl_reply.dst_ip)
                    {
                        let _ = self.transmit_ipv4_on_port(
                            node_id, out_port, next_hop, ttl_reply, true,
                        );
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
            RouteResolution::Resolved { out_port, next_hop } => {
                let _ = self.transmit_ipv4_on_port(node_id, out_port, next_hop, ip_pkt, false);
            }
        }
    }

    fn handle_local_ipv4(&mut self, node_id: NodeId, in_port_name: &str, ip_pkt: Ipv4Packet) {
        let src_str = ip_pkt.src_ip.to_string();
        let dst_str = ip_pkt.dst_ip.to_string();
        let L3Payload::Icmp(icmp) = ip_pkt.payload;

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
                    RouteResolution::Resolved { out_port, next_hop } => {
                        let _ =
                            self.transmit_ipv4_on_port(node_id, out_port, next_hop, reply, true);
                    }
                    RouteResolution::NoRoute => {
                        self.record_drop_at_node(
                            node_id,
                            &dst_str,
                            &src_str,
                            in_port_name,
                            "ICMP-REP",
                            &format!("No route back to {}", reply.dst_ip),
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

        // 1. Directly connected subnets (bitwise subnet matching: ip & mask == target & mask)
        //    Prefer longest prefix match, then connected ports.
        let direct_match = dev
            .ports
            .iter()
            .filter(|p| p.admin_up)
            .filter_map(|p| {
                let (ip, mask) = (p.ip?, p.subnet_mask?);
                if ip.in_same_subnet(dst_ip, mask) {
                    Some((p.id, mask.mask_prefix_len(), p.link_id.is_some()))
                } else {
                    None
                }
            })
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)));

        if let Some((out_port, _, _)) = direct_match {
            return RouteResolution::Resolved {
                out_port,
                next_hop: dst_ip,
            };
        }

        // 2. Static routing table (longest-prefix-match)
        if let Some(route) = dev.routing_table.lookup(dst_ip) {
            let next_hop = route.next_hop.unwrap_or(dst_ip);
            if let Some(out_port) = route.out_port {
                return RouteResolution::Resolved { out_port, next_hop };
            }
            if let Some(out_port) = self.find_port_for_subnet(dev, next_hop) {
                return RouteResolution::Resolved { out_port, next_hop };
            }
        }

        // 3. Default gateway
        if let Some(gw) = dev.default_gateway {
            if let Some(out_port) = self.find_port_for_subnet(dev, gw) {
                return RouteResolution::Resolved {
                    out_port,
                    next_hop: gw,
                };
            }
        }

        RouteResolution::NoRoute
    }

    fn find_port_for_subnet(&self, dev: &Device, target_ip: Ipv4Addr) -> Option<PortId> {
        dev.ports
            .iter()
            .filter(|p| p.admin_up)
            .filter_map(|p| {
                let (ip, mask) = (p.ip?, p.subnet_mask?);
                if ip.in_same_subnet(target_ip, mask) {
                    Some((p.id, mask.mask_prefix_len(), p.link_id.is_some()))
                } else {
                    None
                }
            })
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)))
            .map(|(pid, _, _)| pid)
    }

    fn transmit_ipv4_on_port(
        &mut self,
        node_id: NodeId,
        out_port: PortId,
        next_hop: Ipv4Addr,
        ip_pkt: Ipv4Packet,
        is_generated: bool,
    ) -> Result<(), String> {
        let src_ip_str = ip_pkt.src_ip.to_string();
        let dst_ip_str = ip_pkt.dst_ip.to_string();
        let L3Payload::Icmp(ref icmp) = ip_pkt.payload;
        let proto_label = match icmp.kind {
            IcmpKind::EchoRequest if icmp.is_traceroute => "TRACEROUTE",
            IcmpKind::EchoRequest => "ICMP-REQ",
            IcmpKind::EchoReply => "ICMP-REP",
            IcmpKind::TimeExceeded => "ICMP-TTL",
            IcmpKind::DestinationUnreachable { .. } => "ICMP-UNR",
        };
        let visual = match icmp.kind {
            IcmpKind::EchoRequest => PacketVisualKind::IcmpRequest,
            IcmpKind::EchoReply => PacketVisualKind::IcmpReply,
            IcmpKind::TimeExceeded | IcmpKind::DestinationUnreachable { .. } => {
                PacketVisualKind::ErrorOrDrop
            }
        };

        let (port_name, port_mac, port_ip, link_id, admin_up) = {
            let Some(p) = self.devices.get(&node_id).and_then(|d| d.port(out_port)) else {
                return Err("Egress port not found".into());
            };
            (p.name.clone(), p.mac, p.ip, p.link_id, p.admin_up)
        };

        if !admin_up {
            let reason = format!("Interface {port_name} is administratively down");
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                &port_name,
                proto_label,
                &reason,
            );
            return Err(reason);
        }

        let Some(lid) = link_id else {
            let reason = format!("Cable disconnected on {port_name}");
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                &port_name,
                proto_label,
                &reason,
            );
            if let Some(d) = self.devices.get_mut(&node_id) {
                d.push_terminal_line(format!("Error: {reason}"));
            }
            return Err(reason);
        };

        if !self.links.get(&lid).is_some_and(|l| l.up) {
            let reason = format!("Link on {port_name} is down");
            self.record_drop_at_node(
                node_id,
                &src_ip_str,
                &dst_ip_str,
                &port_name,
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
            let frame = EthernetFrame {
                id: self.alloc_packet_id(),
                src_mac: port_mac,
                dst_mac,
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
                        &port_name,
                        if is_generated {
                            SimAction::Generated
                        } else {
                            SimAction::Forwarded
                        },
                        &format!("Sent to next-hop {next_hop} ({dst_mac}) via {port_name}"),
                        visual,
                    );
                    Ok(())
                }
                Err(reason) => {
                    self.record_drop_at_node(
                        node_id,
                        &src_ip_str,
                        &dst_ip_str,
                        &port_name,
                        proto_label,
                        &reason,
                    );
                    Err(reason)
                }
            }
        } else {
            // ARP miss: queue the IPv4 packet and broadcast an ARP Request
            let pkt_id = self.alloc_packet_id();
            let now = self.current_tick;
            let already_waiting = self
                .devices
                .get(&node_id)
                .is_some_and(|d| d.pending_arp.iter().any(|p| p.next_hop_ip == next_hop));

            if let Some(dev) = self.devices.get_mut(&node_id) {
                dev.pending_arp.push(PendingArpPacket {
                    packet_id: pkt_id,
                    next_hop_ip: next_hop,
                    out_port_id: out_port,
                    ipv4: ip_pkt,
                    queued_tick: now,
                    timeout_tick: now + ARP_TIMEOUT_TICKS,
                });
            }

            if !already_waiting {
                let sender_ip = port_ip.unwrap_or(Ipv4Addr::UNSPECIFIED);
                let arp_frame = EthernetFrame {
                    id: self.alloc_packet_id(),
                    src_mac: port_mac,
                    dst_mac: MacAddr::BROADCAST,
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
                            &port_name,
                            SimAction::Generated,
                            &format!("Who has {next_hop}? Queued packet pending ARP"),
                            PacketVisualKind::Arp,
                        );
                    }
                    Err(reason) => {
                        if let Some(dev) = self.devices.get_mut(&node_id) {
                            dev.pending_arp.retain(|p| p.next_hop_ip != next_hop);
                        }
                        self.record_drop_at_node(
                            node_id,
                            &sender_ip.to_string(),
                            &next_hop.to_string(),
                            &port_name,
                            "ARP-REQ",
                            &reason,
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

        // Enforce per-cable bandwidth / congestion cap
        let spec = link.color.spec();
        let active_dir = self
            .in_flight
            .iter()
            .filter(|f| f.link_id == link_id && f.from_node == from_node)
            .count();
        if active_dir >= spec.max_in_flight {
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

        let visual = frame.visual_kind();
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
            arrive_tick: now + link.latency_ticks.max(1),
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
        self.emit_event(
            src_ip,
            dst_ip,
            protocol,
            node_id,
            port_name,
            SimAction::Dropped,
            reason,
            PacketVisualKind::ErrorOrDrop,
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
            let start = suffix.parse::<usize>().unwrap_or(1);
            for n in (start + 1)..100_000 {
                let candidate = format!("{prefix}-{n:0width$}");
                if !existing.contains(&candidate) {
                    return candidate;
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
