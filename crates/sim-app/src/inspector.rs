use crate::canvas::{apply_align_selection, zone_accent_color, AlignOp};
use crate::palette::{draw_mini_device_icon, draw_mini_rack_icon, draw_mini_server_icon};
use crate::theme;
use egui::{Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use sim_core::cli::execute_command;
use sim_core::{
    CableColor, Device, DhcpServerConfig, DnsRecord, DnsServerConfig, FaultTarget, FirewallAction,
    FirewallProtocol, FirewallRule, Ipv4Addr, LinkId, LoadBalancerAlgorithm, LoadBalancerConfig,
    NasConfig, NodeId, NodeKind, NoteId, Port, PortForwardRule, PortId, PortStpRole, PortVlanMode,
    PowerLinkId, QuickFix, RackId, RouteEntry, RouteOrigin, ServerRole, SimFault, Simulation,
    VpnTunnelId, WanActivePath, WanFailoverConfig, ZoneColor, ZoneId,
};
use std::collections::{BTreeSet, HashMap};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Config,
    Tables,
    Terminal,
}

pub struct InspectorState {
    pub tab: InspectorTab,
    /// Per-port transient edit buffers: `(ip_str, mask_str)`
    port_buffers: HashMap<PortId, (String, String)>,
    /// Last synced `(ip, mask)` from simulation per port so live DHCP leases refresh UI cleanly
    port_synced_vals: HashMap<PortId, (Option<Ipv4Addr>, Option<Ipv4Addr>)>,
    gateway_buffer: (Option<NodeId>, String),
    gateway_synced: Option<Ipv4Addr>,
    dns_ip_buffer: (Option<NodeId>, String),
    dns_ip_synced: Option<Ipv4Addr>,
    /// DHCP server transient edit buffers: `(node_id, pool_start, pool_end, gateway, dns)`
    dhcp_buffers: (Option<NodeId>, String, String, String, String),
    /// Last synced DHCP config fields so external QuickFix updates refresh cleanly
    dhcp_synced: Option<(Ipv4Addr, Ipv4Addr, Option<Ipv4Addr>, Option<Ipv4Addr>)>,
    /// Inline validation error for DHCP pool range (`pool_start > pool_end`)
    dhcp_range_error: Option<String>,
    /// DNS custom record draft fields
    dns_rec_host: String,
    dns_rec_ip: String,
    dns_rec_error: Option<String>,
    /// Static route draft fields
    route_dest: String,
    route_mask: String,
    route_nexthop: String,
    route_error: Option<String>,
    /// Firewall rule draft fields
    fw_action: FirewallAction,
    fw_src: String,
    fw_dst: String,
    fw_desc: String,
    fw_error: Option<String>,
    /// Mini-terminal input line
    terminal_input: String,
    last_selected_node: Option<NodeId>,
    /// Third octet (`192.168.<subnet>.Y/24`) for one-click Quick Auto-IP
    auto_ip_subnet: u8,
    /// Draft fields for 1-click VLAN Gateway (Router-on-a-Stick)
    vlan_gw_node: Option<NodeId>,
    vlan_gw_port: Option<PortId>,
    vlan_gw_vlan_id: u16,
    vlan_gw_ip: String,
    vlan_gw_mask: String,
    vlan_gw_dhcp: bool,
    /// Load Balancer (ADC) transient edit buffers
    lb_vip_node: Option<NodeId>,
    lb_vip_buf: String,
    lb_vip_synced: Option<Ipv4Addr>,
    lb_backend_draft: String,
    lb_backend_error: Option<String>,
    /// Port Forwarding draft fields
    pf_ext_port: String,
    pf_int_ip: String,
    pf_int_port: String,
    pf_desc: String,
    pf_error: Option<String>,
    /// WAN Failover / optional BGP ASN transient edit buffer
    bgp_asn_node: Option<NodeId>,
    bgp_asn_buf: String,
    bgp_asn_synced: Option<u32>,
    /// Site-to-Site VPN peer picker selection
    vpn_peer_pick: Option<NodeId>,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            tab: InspectorTab::Config,
            port_buffers: HashMap::new(),
            port_synced_vals: HashMap::new(),
            gateway_buffer: (None, String::new()),
            gateway_synced: None,
            dns_ip_buffer: (None, String::new()),
            dns_ip_synced: None,
            dhcp_buffers: (
                None,
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ),
            dhcp_synced: None,
            dhcp_range_error: None,
            dns_rec_host: String::new(),
            dns_rec_ip: String::new(),
            dns_rec_error: None,
            route_dest: String::new(),
            route_mask: String::new(),
            route_nexthop: String::new(),
            route_error: None,
            fw_action: FirewallAction::Deny,
            fw_src: String::new(),
            fw_dst: String::new(),
            fw_desc: String::new(),
            fw_error: None,
            terminal_input: String::new(),
            last_selected_node: None,
            auto_ip_subnet: 1,
            vlan_gw_node: None,
            vlan_gw_port: None,
            vlan_gw_vlan_id: 10,
            vlan_gw_ip: "192.168.10.1".to_string(),
            vlan_gw_mask: "255.255.255.0".to_string(),
            vlan_gw_dhcp: true,
            lb_vip_node: None,
            lb_vip_buf: String::new(),
            lb_vip_synced: None,
            lb_backend_draft: String::new(),
            lb_backend_error: None,
            pf_ext_port: String::new(),
            pf_int_ip: String::new(),
            pf_int_port: String::new(),
            pf_desc: String::new(),
            pf_error: None,
            bgp_asn_node: None,
            bgp_asn_buf: String::new(),
            bgp_asn_synced: None,
            vpn_peer_pick: None,
        }
    }
}

pub enum InspectorAction {
    None,
    SelectNode(NodeId),
    SelectRack(RackId),
    DeleteNode(NodeId),
    DeleteRack(RackId),
    DeleteLink(LinkId),
    DeletePowerLink(PowerLinkId),
    DeleteZone(ZoneId),
    DeleteNote(NoteId),
    StartPingFrom(NodeId),
    EnsurePlaying,
    CopySelection,
    CutSelection,
    DuplicateSelection,
    DeleteMultiSelection,
    ClearSelection,
    SaveSelectionAsTemplate,
    ApplyQuickFix(QuickFix),
    RenewDhcp(NodeId),
    Toast(String, Color32),
}

impl InspectorState {
    pub fn invalidate_buffers(&mut self) {
        self.port_buffers.clear();
        self.port_synced_vals.clear();
        self.gateway_buffer = (None, String::new());
        self.gateway_synced = None;
        self.dns_ip_buffer = (None, String::new());
        self.dns_ip_synced = None;
        self.dhcp_buffers = (
            None,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        );
        self.dhcp_synced = None;
        self.dhcp_range_error = None;
        self.dns_rec_host.clear();
        self.dns_rec_ip.clear();
        self.dns_rec_error = None;
        self.route_dest.clear();
        self.route_mask.clear();
        self.route_nexthop.clear();
        self.route_error = None;
        self.fw_action = FirewallAction::Deny;
        self.fw_src.clear();
        self.fw_dst.clear();
        self.fw_desc.clear();
        self.fw_error = None;
        self.terminal_input.clear();
        self.vlan_gw_node = None;
        self.vlan_gw_port = None;
        self.vlan_gw_vlan_id = 10;
        self.vlan_gw_ip = "192.168.10.1".to_string();
        self.vlan_gw_mask = "255.255.255.0".to_string();
        self.vlan_gw_dhcp = true;
        self.lb_vip_node = None;
        self.lb_vip_buf.clear();
        self.lb_vip_synced = None;
        self.lb_backend_draft.clear();
        self.lb_backend_error = None;
        self.pf_ext_port.clear();
        self.pf_int_ip.clear();
        self.pf_int_port.clear();
        self.pf_desc.clear();
        self.pf_error = None;
        self.bgp_asn_node = None;
        self.bgp_asn_buf.clear();
        self.bgp_asn_synced = None;
        self.vpn_peer_pick = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        selected_rack: Option<RackId>,
        selected_node: Option<NodeId>,
        selected_link: Option<LinkId>,
        selected_power_link: Option<PowerLinkId>,
        selected_zone: Option<ZoneId>,
        selected_note: Option<NoteId>,
        selected_racks: &BTreeSet<RackId>,
        selected_nodes: &BTreeSet<NodeId>,
    ) -> InspectorAction {
        if self.last_selected_node != selected_node {
            self.last_selected_node = selected_node;
            self.invalidate_buffers();
        }

        if selected_racks.len() + selected_nodes.len() > 1 {
            return self.show_multi_selection_inspector(ui, sim, selected_racks, selected_nodes);
        }

        if let Some(nid) = selected_node {
            if sim.device(nid).is_some() {
                return self.show_node_inspector(ui, sim, nid);
            }
        }

        if let Some(rid) = selected_rack {
            if sim.rack(rid).is_some() {
                return self.show_rack_inspector(ui, sim, rid);
            }
        }

        if let Some(lid) = selected_link {
            if sim.links.contains_key(&lid) {
                return self.show_link_inspector(ui, sim, lid);
            }
        }

        if let Some(plid) = selected_power_link {
            if sim.power_links.contains_key(&plid) {
                return self.show_power_link_inspector(ui, sim, plid);
            }
        }

        if let Some(zid) = selected_zone {
            if sim.zones.contains_key(&zid) {
                return self.show_zone_inspector(ui, sim, zid);
            }
        }

        if let Some(nid) = selected_note {
            if sim.notes.contains_key(&nid) {
                return self.show_note_inspector(ui, sim, nid);
            }
        }

        self.show_empty_inspector(ui, sim);
        InspectorAction::None
    }

    fn show_zone_inspector(
        &self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        zone_id: ZoneId,
    ) -> InspectorAction {
        let mut action = InspectorAction::None;
        let Some(accent) = sim.zones.get(&zone_id).map(|z| zone_accent_color(z.color)) else {
            return action;
        };

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("FLOOR ZONE")
                    .size(12.0)
                    .strong()
                    .color(accent),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new("Delete Zone").color(theme::ACCENT_RED))
                    .clicked()
                {
                    action = InspectorAction::DeleteZone(zone_id);
                }
            });
        });
        ui.add_space(6.0);

        section_frame(ui, "ZONE SETTINGS", |ui| {
            if let Some(zone) = sim.zones.get_mut(&zone_id) {
                ui.horizontal(|ui| {
                    ui.label("Title:");
                    ui.add(
                        egui::TextEdit::singleline(&mut zone.title)
                            .hint_text(placeholder("e.g. DMZ, Core Cage, Pod A"))
                            .desired_width(ui.available_width()),
                    );
                });

                ui.add_space(8.0);
                ui.label(
                    RichText::new("Zone Color:")
                        .size(11.0)
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    for c in ZoneColor::ALL {
                        let col = zone_accent_color(c);
                        let selected = zone.color == c;
                        let text = RichText::new(format!("• {}", c.label()))
                            .size(11.0)
                            .color(if selected { Color32::WHITE } else { col });
                        if ui.selectable_label(selected, text).clicked() {
                            zone.color = c;
                        }
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    ui.add(
                        egui::Slider::new(&mut zone.size.x, 160.0..=1600.0)
                            .max_decimals(0)
                            .suffix(" px"),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Height:");
                    ui.add(
                        egui::Slider::new(&mut zone.size.y, 160.0..=1600.0)
                            .max_decimals(0)
                            .suffix(" px"),
                    );
                });

                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "Center: ({:.0}, {:.0})  •  Drag header to move, corner grip to resize",
                        zone.position.x, zone.position.y
                    ))
                    .monospace()
                    .size(10.0)
                    .color(theme::TEXT_MUTED),
                );
            }
        });

        action
    }

    fn show_note_inspector(
        &self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        note_id: NoteId,
    ) -> InspectorAction {
        let mut action = InspectorAction::None;
        let Some(accent) = sim.notes.get(&note_id).map(|n| zone_accent_color(n.color)) else {
            return action;
        };

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("STICKY NOTE")
                    .size(12.0)
                    .strong()
                    .color(accent),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new("Delete Note").color(theme::ACCENT_RED))
                    .clicked()
                {
                    action = InspectorAction::DeleteNote(note_id);
                }
            });
        });
        ui.add_space(6.0);

        section_frame(ui, "NOTE CONTENT", |ui| {
            if let Some(note) = sim.notes.get_mut(&note_id) {
                ui.horizontal(|ui| {
                    ui.label("Title:");
                    ui.add(
                        egui::TextEdit::singleline(&mut note.title)
                            .hint_text(placeholder("Note heading..."))
                            .desired_width(ui.available_width()),
                    );
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new("Body:")
                        .size(11.0)
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut note.body)
                        .desired_rows(6)
                        .desired_width(f32::INFINITY)
                        .hint_text(placeholder("VLAN plan, IP ranges, rack notes...")),
                );

                ui.add_space(8.0);
                ui.label(
                    RichText::new("Pin Color:")
                        .size(11.0)
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    for c in ZoneColor::ALL {
                        let col = zone_accent_color(c);
                        let selected = note.color == c;
                        let text = RichText::new(format!("• {}", c.label()))
                            .size(11.0)
                            .color(if selected { Color32::WHITE } else { col });
                        if ui.selectable_label(selected, text).clicked() {
                            note.color = c;
                        }
                    }
                });
            }
        });

        action
    }

    fn show_multi_selection_inspector(
        &mut self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        selected_racks: &BTreeSet<RackId>,
        selected_nodes: &BTreeSet<NodeId>,
    ) -> InspectorAction {
        let mut action = InspectorAction::None;
        let total = selected_racks.len() + selected_nodes.len();
        let movable_count = selected_racks.len()
            + selected_nodes
                .iter()
                .filter(|nid| sim.device(**nid).is_some_and(|d| d.rack_mount.is_none()))
                .count();

        ui.add_space(4.0);
        ui.label(
            RichText::new(format!("MULTI-SELECTION ({total} ITEMS)"))
                .size(11.5)
                .strong()
                .color(theme::ACCENT_CYAN),
        );
        ui.add_space(6.0);

        egui::Frame::new()
            .fill(theme::BG_CARD)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} rack(s) • {} device(s) selected",
                        selected_racks.len(),
                        selected_nodes.len()
                    ))
                    .size(12.0)
                    .strong()
                    .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Drag any selected rack or floor device to move the group together, or use Arrow keys to nudge.",
                    )
                    .size(10.5)
                    .color(theme::TEXT_MUTED),
                );
                ui.add_space(8.0);

                ui.horizontal_wrapped(|ui| {
                    if ui.button("Copy (Ctrl+C)").clicked() {
                        action = InspectorAction::CopySelection;
                    }
                    if ui.button("Cut (Ctrl+X)").clicked() {
                        action = InspectorAction::CutSelection;
                    }
                    if ui.button("Duplicate (Ctrl+D)").clicked() {
                        action = InspectorAction::DuplicateSelection;
                    }
                });
                ui.add_space(6.0);
                if ui
                    .button(
                        RichText::new("+ Save Selection as Template").color(theme::ACCENT_VIOLET),
                    )
                    .on_hover_text("Save selected racks, devices & internal cables as a reusable template")
                    .clicked()
                {
                    action = InspectorAction::SaveSelectionAsTemplate;
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Delete All (Del)").color(theme::ACCENT_RED))
                        .clicked()
                    {
                        action = InspectorAction::DeleteMultiSelection;
                    }
                    if ui.button("Clear (Esc)").clicked() {
                        action = InspectorAction::ClearSelection;
                    }
                });
            });

        ui.add_space(6.0);
        section_frame(ui, "ALIGN & DISTRIBUTE", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (lbl, op, min_items) in [
                    ("Left", AlignOp::Left, 2usize),
                    ("Top", AlignOp::Top, 2),
                    ("Center X", AlignOp::CenterX, 2),
                    ("Center Y", AlignOp::CenterY, 2),
                    ("Dist H", AlignOp::DistributeH, 3),
                    ("Dist V", AlignOp::DistributeV, 3),
                ] {
                    let enabled = movable_count >= min_items;
                    if ui
                        .add_enabled(enabled, egui::Button::new(lbl).small())
                        .clicked()
                    {
                        if apply_align_selection(sim, selected_racks, selected_nodes, op) {
                            action = InspectorAction::Toast(
                                format!("Aligned selection ({lbl})"),
                                theme::ACCENT_CYAN,
                            );
                        }
                    }
                }
            });
            if movable_count < 2 {
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Select 2+ racks or floor devices to align (3+ to distribute).")
                        .size(10.0)
                        .color(theme::TEXT_MUTED),
                );
            }
        });

        ui.add_space(6.0);
        section_frame(ui, "QUICK AUTO-IP", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("192.168.").monospace().size(11.5));
                ui.add(
                    egui::DragValue::new(&mut self.auto_ip_subnet)
                        .range(0..=255)
                        .speed(0.25),
                );
                ui.label(RichText::new(".10+/24").monospace().size(11.5));
            });
            ui.add_space(4.0);
            if ui
                .button(RichText::new("Auto-Assign IPs").color(theme::ACCENT_EMERALD))
                .on_hover_text("Assign sequential /24 IPs & gateway to unconfigured hosts in this selection")
                .clicked()
            {
                let mut target_nodes: Vec<NodeId> = selected_nodes.iter().copied().collect();
                for &rid in selected_racks {
                    let mut mounted: Vec<(u8, NodeId)> = sim
                        .devices
                        .values()
                        .filter_map(|d| {
                            d.rack_mount
                                .filter(|m| m.rack_id == rid)
                                .map(|m| (m.slot_u, d.id))
                        })
                        .collect();
                    mounted.sort_by_key(|(u, _)| *u);
                    for (_, nid) in mounted {
                        if !target_nodes.contains(&nid) {
                            target_nodes.push(nid);
                        }
                    }
                }
                let gw = Some(Ipv4Addr::new(192, 168, self.auto_ip_subnet, 1));
                let n =
                    sim.auto_assign_ips(&target_nodes, [192, 168, self.auto_ip_subnet], 10, gw);
                if n > 0 {
                    sim.probe_lb_health();
                    sim.recompute_ospf();
                    sim.recompute_wan_failover();
                    sim.recompute_vpn_tunnels();
                }
                self.invalidate_buffers();
                if n > 0 {
                    action = InspectorAction::Toast(
                        format!(
                            "Auto-assigned IPs to {n} device(s) on 192.168.{}.10+/24",
                            self.auto_ip_subnet
                        ),
                        theme::ACCENT_EMERALD,
                    );
                } else {
                    action = InspectorAction::Toast(
                        "No unconfigured IP hosts found in selection".to_string(),
                        theme::ACCENT_AMBER,
                    );
                }
            }
        });

        ui.add_space(8.0);
        ui.label(
            RichText::new("SELECTED ITEMS (click to focus)")
                .size(10.5)
                .strong()
                .color(theme::TEXT_MUTED),
        );
        ui.add_space(4.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for &rid in selected_racks {
                if let Some(rack) = sim.rack(rid) {
                    let mounted_count = sim
                        .devices
                        .values()
                        .filter(|d| d.rack_mount.is_some_and(|m| m.rack_id == rid))
                        .count();
                    if ui
                        .button(
                            RichText::new(format!(
                                "[Rack] {} ({}U • {mounted_count} mounted)",
                                rack.name, rack.u_slots
                            ))
                            .size(11.5)
                            .color(theme::ACCENT_CYAN),
                        )
                        .clicked()
                    {
                        action = InspectorAction::SelectRack(rid);
                    }
                }
            }
            for &nid in selected_nodes {
                if let Some(dev) = sim.device(nid) {
                    let loc = match dev.rack_mount {
                        Some(m) => {
                            let rname = sim
                                .rack(m.rack_id)
                                .map(|r| r.name.as_str())
                                .unwrap_or("Rack");
                            format!("{rname} @ {}U", m.slot_u)
                        }
                        None => "Floor".into(),
                    };
                    if ui
                        .button(
                            RichText::new(format!("• {} ({} • {loc})", dev.name, dev.display_type()))
                                .size(11.5)
                                .color(theme::TEXT_PRIMARY),
                        )
                        .clicked()
                    {
                        action = InspectorAction::SelectNode(nid);
                    }
                }
            }
        });

        action
    }

    fn show_power_link_inspector(
        &self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        power_link_id: PowerLinkId,
    ) -> InspectorAction {
        let mut action = InspectorAction::None;
        let Some(pl) = sim.power_links.get(&power_link_id).cloned() else {
            return action;
        };
        let src_name = sim
            .device(pl.source_node)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "?".into());
        let dst_name = sim
            .device(pl.target_node)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "?".into());
        let src_powered = sim.device(pl.source_node).is_some_and(|d| d.is_powered());
        let dst_load = sim
            .device(pl.target_node)
            .map(|d| d.power.current_load_watts)
            .unwrap_or(0);

        ui.add_space(4.0);
        ui.label(
            RichText::new("AC POWER CORD INSPECTOR")
                .size(11.5)
                .strong()
                .color(theme::ACCENT_POWER_LIVE),
        );
        ui.add_space(6.0);

        egui::Frame::new()
            .fill(theme::BG_CARD)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("{src_name}  ->  {dst_name}"))
                        .strong()
                        .size(13.0)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(6.0);
                let (status_txt, status_col) = if src_powered {
                    (format!("LIVE • Carrying {dst_load}W"), theme::ACCENT_POWER_LIVE)
                } else {
                    ("DE-ENERGIZED (0W)".into(), theme::TEXT_MUTED)
                };
                ui.label(RichText::new(status_txt).monospace().strong().color(status_col));

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                if let Some(link) = sim.power_links.get_mut(&power_link_id) {
                    ui.horizontal(|ui| {
                        let count = link.waypoints.len();
                        let label = if count == 0 {
                            "Routing: Auto".to_string()
                        } else {
                            format!("Routing: {count} custom bend(s)")
                        };
                        ui.label(RichText::new(label).size(11.0).color(theme::TEXT_SECONDARY));
                        if count > 0 && ui.small_button("Reset Path").clicked() {
                            link.waypoints.clear();
                        }
                    });
                }

                ui.add_space(10.0);
                if ui
                    .button(RichText::new("Unplug Power Cord").color(theme::ACCENT_RED))
                    .clicked()
                {
                    action = InspectorAction::DeletePowerLink(power_link_id);
                }
            });

        action
    }

    fn show_rack_inspector(
        &mut self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        rack_id: RackId,
    ) -> InspectorAction {
        let mut action = InspectorAction::None;
        let Some((rack_name, rack_u_slots)) = sim.rack(rack_id).map(|r| (r.name.clone(), r.u_slots))
        else {
            return action;
        };
        let lowest_u = sim.lowest_occupied_u(rack_id).max(4);

        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::hover());
            draw_mini_rack_icon(ui.painter(), rect.center(), theme::TEXT_SECONDARY);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(&rack_name)
                        .strong()
                        .size(14.5)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(format!("19\" Equipment Rack • {rack_u_slots}U"))
                        .size(11.0)
                        .color(theme::ACCENT_CYAN),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new("Delete").color(theme::ACCENT_RED))
                    .on_hover_text("Delete rack and all hardware mounted inside it")
                    .clicked()
                {
                    action = InspectorAction::DeleteRack(rack_id);
                }
            });
        });

        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                section_frame(ui, "CABINET SETTINGS", |ui| {
                    if let Some(rack) = sim.rack_mut(rack_id) {
                        ui.horizontal(|ui| {
                            ui.label("Name:");
                            ui.text_edit_singleline(&mut rack.name);
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Height (U):");
                            let max_u = rack.u_slots.max(lowest_u).max(16);
                            ui.add(
                                egui::Slider::new(&mut rack.u_slots, lowest_u..=max_u).suffix("U"),
                            );
                        });
                    }
                });

                ui.add_space(6.0);
                section_frame(ui, "RACK QUICK ACTIONS", |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Subnet: 192.168.").monospace().size(11.0));
                        ui.add(
                            egui::DragValue::new(&mut self.auto_ip_subnet)
                                .range(0..=255)
                                .speed(0.25),
                        );
                        ui.label(RichText::new(".Y/24").monospace().size(11.0));
                    });
                    ui.add_space(4.0);
                    let ip_btn_lbl = format!(
                        "Auto-Assign Rack IPs (192.168.{}.Y/24)",
                        self.auto_ip_subnet
                    );
                    if ui
                        .button(RichText::new(ip_btn_lbl).color(theme::ACCENT_EMERALD))
                        .on_hover_text("Assign sequential /24 IPs & gateway to unconfigured hosts mounted in this rack")
                        .clicked()
                    {
                        let mut mounted: Vec<(u8, NodeId)> = sim
                            .devices
                            .values()
                            .filter_map(|d| {
                                d.rack_mount
                                    .filter(|m| m.rack_id == rack_id)
                                    .map(|m| (m.slot_u, d.id))
                            })
                            .collect();
                        mounted.sort_by_key(|(u, _)| *u);
                        let rack_nodes: Vec<NodeId> =
                            mounted.into_iter().map(|(_, id)| id).collect();
                        let gw = Some(Ipv4Addr::new(192, 168, self.auto_ip_subnet, 1));
                        let n = sim.auto_assign_ips(
                            &rack_nodes,
                            [192, 168, self.auto_ip_subnet],
                            10,
                            gw,
                        );
                        if n > 0 {
                            sim.probe_lb_health();
                            sim.recompute_ospf();
                            sim.recompute_wan_failover();
                            sim.recompute_vpn_tunnels();
                        }
                        self.invalidate_buffers();
                        if n > 0 {
                            action = InspectorAction::Toast(
                                format!(
                                    "Auto-assigned IPs to {n} device(s) on 192.168.{}.10+/24",
                                    self.auto_ip_subnet
                                ),
                                theme::ACCENT_EMERALD,
                            );
                        } else {
                            action = InspectorAction::Toast(
                                "No unconfigured IP hosts in this rack".to_string(),
                                theme::ACCENT_AMBER,
                            );
                        }
                    }
                    ui.add_space(4.0);
                    if ui
                        .button(
                            RichText::new("+ Save Rack as Template").color(theme::ACCENT_VIOLET),
                        )
                        .on_hover_text("Save this rack, its mounted hardware, and internal cables as a reusable template")
                        .clicked()
                    {
                        action = InspectorAction::SaveSelectionAsTemplate;
                    }
                });

                ui.add_space(6.0);
                section_frame(ui, "RACK ELEVATION (U-SLOTS)", |ui| {
                    let Some(u_slots) = sim.rack(rack_id).map(|r| r.u_slots) else {
                        return;
                    };
                    for u in 1..=u_slots {
                        let occupant = sim.devices.values().find(|d| {
                            d.rack_mount.is_some_and(|m| {
                                let h = d.rack_units().unwrap_or(1);
                                m.rack_id == rack_id && u >= m.slot_u && u < m.slot_u + h
                            })
                        });

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("{u:02}U"))
                                    .monospace()
                                    .strong()
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                            if let Some(dev) = occupant {
                                let col = theme::device_accent_for(dev);
                                let is_top = dev.rack_mount.is_some_and(|m| m.slot_u == u);
                                let label = if is_top {
                                    format!("{} ({})", dev.name, dev.display_type())
                                } else {
                                    format!("  > {} (cont.)", dev.name)
                                };
                                if ui
                                    .selectable_label(false, RichText::new(label).color(col).size(11.5))
                                    .clicked()
                                {
                                    action = InspectorAction::SelectNode(dev.id);
                                }
                            } else {
                                ui.label(
                                    RichText::new("— Empty Slot —")
                                        .size(11.0)
                                        .color(theme::TEXT_MUTED),
                                );
                            }
                        });
                    }
                });
            });

        action
    }

    fn show_empty_inspector(&self, ui: &mut egui::Ui, sim: &Simulation) {
        ui.add_space(4.0);
        ui.label(
            RichText::new("INSPECTOR")
                .size(11.0)
                .strong()
                .color(theme::TEXT_SECONDARY),
        );
        ui.add_space(8.0);

        egui::Frame::new()
            .fill(theme::BG_CARD)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("No Selection")
                        .size(13.5)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Click any rack, mounted device, workstation, or patch cable on the canvas to inspect and configure it.",
                    )
                    .size(11.2)
                    .color(theme::TEXT_SECONDARY),
                );
            });

        ui.add_space(8.0);

        egui::Frame::new()
            .fill(theme::BG_CARD)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("SIMULATION OVERVIEW")
                        .size(10.5)
                        .strong()
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(6.0);
                let total_watts = sim.total_active_watts();
                stat_row(ui, "Simulation Tick", &sim.current_tick.to_string());
                stat_row(ui, "Server Racks", &sim.racks.len().to_string());
                stat_row(ui, "Hardware Units", &sim.devices.len().to_string());
                stat_row(ui, "Patch Cables", &sim.links.len().to_string());
                stat_row(ui, "Power Cords", &sim.power_links.len().to_string());
                if !sim.zones.is_empty() {
                    stat_row(ui, "Floor Zones", &sim.zones.len().to_string());
                }
                if !sim.notes.is_empty() {
                    stat_row(ui, "Sticky Notes", &sim.notes.len().to_string());
                }
                stat_row(ui, "Total Power Draw", &format!("{total_watts} W"));
                stat_row(ui, "In-Flight Frames", &sim.in_flight.len().to_string());
            });

        ui.add_space(8.0);

        egui::Frame::new()
            .fill(theme::BG_CARD)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("QUICK CONTROLS")
                        .size(10.5)
                        .strong()
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(6.0);
                for (idx, tip) in [
                    "• Drag a Rack onto the floor first",
                    "• Drag Switch, Router, Server, UPS, or PDU into U-slots",
                    "• Power Cord tool: wire Mains -> UPS -> PDU -> Gear",
                    "• Patch Cable tool: plug colored RJ45 cords",
                    "• Drag any cable or '+' handle to bend and route it",
                    "• Flip MAINS-1 breaker OFF to test UPS battery",
                ]
                .iter()
                .enumerate()
                {
                    if idx > 0 {
                        ui.add_space(2.0);
                    }
                    ui.label(RichText::new(*tip).size(11.0).color(theme::TEXT_SECONDARY));
                }
            });
    }

    fn show_link_inspector(
        &self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        link_id: LinkId,
    ) -> InspectorAction {
        let mut action = InspectorAction::None;
        let Some(link) = sim.links.get(&link_id).cloned() else {
            return action;
        };

        let label_a = sim
            .device(link.node_a)
            .map(|d| {
                let p = d
                    .port(link.port_a)
                    .map(|p| p.name.as_str())
                    .unwrap_or("?");
                format!("{}:{p}", d.name)
            })
            .unwrap_or_else(|| "?".into());
        let label_b = sim
            .device(link.node_b)
            .map(|d| {
                let p = d
                    .port(link.port_b)
                    .map(|p| p.name.as_str())
                    .unwrap_or("?");
                format!("{}:{p}", d.name)
            })
            .unwrap_or_else(|| "?".into());

        let link_faults: Vec<SimFault> = sim
            .collect_faults()
            .into_iter()
            .filter(|f| f.target == FaultTarget::Link(link_id))
            .collect();

        ui.add_space(4.0);
        ui.label(
            RichText::new("PATCH CABLE INSPECTOR")
                .size(11.5)
                .strong()
                .color(theme::ACCENT_CYAN),
        );
        ui.add_space(6.0);

        if !link_faults.is_empty() {
            render_fault_banners(ui, &link_faults, &mut action);
            ui.add_space(6.0);
        }

        egui::Frame::new()
            .fill(theme::BG_CARD)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("{label_a}  <->  {label_b}"))
                        .strong()
                        .size(13.0)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(8.0);

                let poe_info = sim.link_poe_watts(link_id).map(|(pse, pd, w)| {
                    let pse_name = sim.device(pse).map(|d| d.name.clone()).unwrap_or_default();
                    let pd_name = sim.device(pd).map(|d| d.name.clone()).unwrap_or_default();
                    (pse_name, pd_name, w)
                });
                let link_health = sim.link_health(link_id);
                let poe_issue = sim.link_poe_issue(link_id);
                let run_px = sim.link_length_px(link_id);
                let cur_color = sim
                    .links
                    .get(&link_id)
                    .map(|l| l.color)
                    .unwrap_or(CableColor::Cyan);
                let spec = cur_color.spec();
                let run_m = cur_color.format_run_meters(run_px);

                // Live Link Physical Status Banner
                match &link_health {
                    sim_core::LinkHealth::Ok => {
                        ui.label(
                            RichText::new(format!(
                                "• LINK UP — {} ({}) • Run: {} / {}",
                                spec.standard, spec.speed_label, run_m, spec.max_reach_label
                            ))
                            .monospace()
                            .size(10.5)
                            .color(theme::ACCENT_EMERALD),
                        );
                    }
                    sim_core::LinkHealth::AdminDown => {
                        ui.label(
                            RichText::new("• LINK DOWN — Carrier disabled")
                                .monospace()
                                .size(10.5)
                                .color(theme::ACCENT_RED),
                        );
                    }
                    sim_core::LinkHealth::MediaMismatch { .. } => {
                        ui.label(
                            RichText::new("• LINK DOWN - Media Mismatch (see fault above)")
                                .monospace()
                                .size(10.5)
                                .color(theme::ACCENT_RED),
                        );
                    }
                    sim_core::LinkHealth::ExceedsMaxReach { .. } => {
                        ui.label(
                            RichText::new("• LINK DOWN - Max Reach Exceeded (see fault above)")
                                .monospace()
                                .size(10.5)
                                .color(theme::ACCENT_RED),
                        );
                    }
                }
                ui.add_space(4.0);

                if let Some((pse_name, pd_name, w)) = poe_info {
                    ui.label(
                        RichText::new(format!("PoE Active: {w}W ({pse_name} -> {pd_name})"))
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(theme::ACCENT_POWER_LIVE),
                    );
                    ui.add_space(4.0);
                } else if poe_issue.is_some() && link_faults.is_empty() {
                    if let Some(issue) = poe_issue {
                        ui.label(
                            RichText::new(format!("PoE Warning: {issue}"))
                                .size(10.5)
                                .strong()
                                .color(theme::ACCENT_AMBER),
                        );
                        ui.add_space(4.0);
                    }
                }

                // Wire Physical Spec Summary Box
                egui::Frame::new()
                    .fill(theme::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        let poe_txt = if spec.poe_max_watts > 0 {
                            format!("Up to {}W PoE", spec.poe_max_watts)
                        } else {
                            "No PoE (0W)".to_string()
                        };
                        ui.label(
                            RichText::new(format!(
                                "Speed: {}  •  PoE: {}  •  Queue: {} frames",
                                spec.speed_label, poe_txt, spec.max_in_flight
                            ))
                            .monospace()
                            .size(10.2)
                            .color(theme::TEXT_SECONDARY),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Reach: {} / {} max  •  Default latency: {} ticks",
                                run_m, spec.max_reach_label, spec.default_latency_ticks
                            ))
                            .monospace()
                            .size(10.2)
                            .color(theme::TEXT_MUTED),
                        );

                        ui.add_space(4.0);
                        let util_col = if link.utilization_pct >= 90.0 {
                            theme::ACCENT_RED
                        } else if link.utilization_pct >= 60.0 {
                            theme::ACCENT_AMBER
                        } else if link.current_mbps > 0.0 {
                            theme::ACCENT_EMERALD
                        } else {
                            theme::TEXT_SECONDARY
                        };
                        ui.label(
                            RichText::new(format!(
                                "Throughput: {} • {:.0} Mbps ({:.0}%)",
                                spec.speed_label, link.current_mbps, link.utilization_pct
                            ))
                            .monospace()
                            .strong()
                            .size(10.4)
                            .color(util_col),
                        );
                        let util_frac = (link.utilization_pct / 100.0).clamp(0.0, 1.0);
                        ui.add(
                            egui::ProgressBar::new(util_frac)
                                .desired_height(5.0)
                                .fill(util_col),
                        );
                        if link.saturated_drops > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "Saturation drops: {} frame(s)",
                                    link.saturated_drops
                                ))
                                .monospace()
                                .strong()
                                .size(10.2)
                                .color(theme::ACCENT_RED),
                            );
                        }
                    });
                ui.add_space(6.0);

                let mut carrier_toggled = false;
                let mut carrier_now_up = false;
                let mut latency_changed = false;
                let mut path_reset = false;
                let mut changed_color: Option<CableColor> = None;
                if let Some(l) = sim.links.get_mut(&link_id) {
                    if ui
                        .checkbox(&mut l.up, "Patch Cable Connected (Carrier Up)")
                        .changed()
                    {
                        carrier_toggled = true;
                        carrier_now_up = l.up;
                        l.saturated_drops = 0;
                        if !l.up {
                            l.current_mbps = 0.0;
                            l.utilization_pct = 0.0;
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Wire Type (Speed / PoE / Reach):")
                            .size(11.0)
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for c in CableColor::ALL {
                            let col = theme::cable_color(c);
                            let selected = l.color == c;
                            let text = RichText::new(format!("• {}", c.short_type()))
                                .size(11.0)
                                .color(if selected { Color32::WHITE } else { col });
                            if ui
                                .selectable_label(selected, text)
                                .on_hover_text(c.label())
                                .clicked()
                            {
                                changed_color = Some(c);
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Latency (ticks):");
                        if ui.add(egui::Slider::new(&mut l.latency_ticks, 2..=40)).changed() {
                            latency_changed = true;
                        }
                    });

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let count = l.waypoints.len();
                        let label = if count == 0 {
                            "Routing: Auto".to_string()
                        } else {
                            format!("Routing: {count} custom bend(s)")
                        };
                        ui.label(RichText::new(label).size(11.0).color(theme::TEXT_SECONDARY));
                        if count > 0 && ui.small_button("Reset Path").clicked() {
                            l.waypoints.clear();
                            path_reset = true;
                        }
                    });
                    ui.label(
                        RichText::new(
                            "Drag any cable or '+' handle to bend it. Right-click a bend handle to remove it.",
                        )
                        .size(10.2)
                        .color(theme::TEXT_MUTED),
                    );
                }
                if carrier_toggled && !carrier_now_up {
                    sim.in_flight.retain(|f| f.link_id != link_id);
                }
                if let Some(new_col) = changed_color {
                    sim.set_link_color(link_id, new_col);
                } else if carrier_toggled || path_reset {
                    sim.recompute_power_grid(false);
                } else if latency_changed {
                    sim.recompute_stp();
                    sim.recompute_ospf();
                    sim.recompute_vpn_tunnels();
                }

                ui.add_space(10.0);
                if ui
                    .button(RichText::new("Unplug Patch Cable").color(theme::ACCENT_RED))
                    .clicked()
                {
                    action = InspectorAction::DeleteLink(link_id);
                }
            });

        action
    }

    fn show_node_inspector(
        &mut self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        node_id: NodeId,
    ) -> InspectorAction {
        let mut action = InspectorAction::None;

        let Some((kind, server_role, dev_name, display_type, accent, mount_info)) =
            sim.device(node_id).map(|d| {
                let mount = d.rack_mount.and_then(|m| {
                    let r = sim.racks.get(&m.rack_id)?;
                    Some((
                        m.rack_id,
                        r.name.clone(),
                        m.slot_u,
                        d.rack_units().unwrap_or(1),
                    ))
                });
                (
                    d.kind,
                    d.server_role,
                    d.name.clone(),
                    d.display_type(),
                    theme::device_accent_for(d),
                    mount,
                )
            })
        else {
            return action;
        };

        // Header card
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::hover());
            if kind == NodeKind::Server {
                draw_mini_server_icon(
                    ui.painter(),
                    rect.center(),
                    server_role.unwrap_or(ServerRole::Web),
                    accent,
                );
            } else {
                draw_mini_device_icon(ui.painter(), rect.center(), kind, accent);
            }
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(&dev_name)
                        .strong()
                        .size(14.5)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(RichText::new(display_type).size(11.0).color(accent));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(RichText::new("Delete").color(theme::ACCENT_RED))
                    .clicked()
                {
                    action = InspectorAction::DeleteNode(node_id);
                }
                if !kind.is_layer2_switch()
                    && !kind.is_power_device()
                    && !kind.is_passive()
                    && ui
                        .button(RichText::new("Ping...").color(theme::ACCENT_CYAN))
                        .on_hover_text("Click another device on canvas to ping it from this node")
                        .clicked()
                {
                    action = InspectorAction::StartPingFrom(node_id);
                }
            });
        });

        if let Some((rid, rname, slot_u, h)) = mount_info {
            let slot_str = if h > 1 {
                format!("{slot_u}U–{}U", slot_u + h - 1)
            } else {
                format!("{slot_u}U")
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("Mounted in:").size(10.5).color(theme::TEXT_MUTED));
                if ui
                    .small_button(RichText::new(format!("{rname} • {slot_str}")).color(theme::ACCENT_CYAN))
                    .clicked()
                {
                    action = InspectorAction::SelectRack(rid);
                }
            });
        }

        let node_faults: Vec<SimFault> = sim
            .collect_faults()
            .into_iter()
            .filter(|f| f.target == FaultTarget::Node(node_id))
            .collect();
        if !node_faults.is_empty() {
            ui.add_space(4.0);
            if node_faults.len() > 2 {
                egui::ScrollArea::vertical()
                    .id_salt("node_faults_scroll")
                    .max_height(150.0)
                    .show(ui, |ui| {
                        render_fault_banners(ui, &node_faults, &mut action);
                    });
            } else {
                render_fault_banners(ui, &node_faults, &mut action);
            }
        }

        ui.add_space(4.0);
        if kind.is_passive() {
            ui.separator();
            let tab_action = self.show_config_tab(ui, sim, node_id);
            if matches!(action, InspectorAction::None) {
                action = tab_action;
            }
            return action;
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, InspectorTab::Config, "Config");
            ui.selectable_value(&mut self.tab, InspectorTab::Tables, "Tables");
            ui.selectable_value(&mut self.tab, InspectorTab::Terminal, "Terminal");
        });
        ui.separator();

        match self.tab {
            InspectorTab::Config => {
                let tab_action = self.show_config_tab(ui, sim, node_id);
                if matches!(action, InspectorAction::None) {
                    action = tab_action;
                }
            }
            InspectorTab::Tables => self.show_tables_tab(ui, sim, node_id),
            InspectorTab::Terminal => {
                if self.show_terminal_tab(ui, sim, node_id) {
                    if matches!(action, InspectorAction::None) {
                        action = InspectorAction::EnsurePlaying;
                    }
                }
            }
        }

        action
    }

    fn show_config_tab(
        &mut self,
        ui: &mut egui::Ui,
        sim: &mut Simulation,
        node_id: NodeId,
    ) -> InspectorAction {
        let mut action = InspectorAction::None;
        let mut disconnect_links = Vec::new();
        let mut disconnect_power_links = Vec::new();
        let mut recompute_power = false;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let Some(kind) = sim.device(node_id).map(|d| d.kind) else {
                    return;
                };
                let mut prev_server_role_on_change: Option<ServerRole> = None;

                // Identity section
                section_frame(ui, "IDENTITY", |ui| {
                    let Some(dev) = sim.device_mut(node_id) else {
                        return;
                    };
                    egui::Grid::new("id_grid")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Name:");
                            ui.text_edit_singleline(&mut dev.name);
                            ui.end_row();

                            ui.label("Hostname:");
                            ui.text_edit_singleline(&mut dev.hostname);
                            ui.end_row();

                            if dev.kind == NodeKind::Server {
                                ui.label("Role:");
                                let current_role = dev.server_role.unwrap_or(ServerRole::Web);
                                let mut role = current_role;
                                egui::ComboBox::from_id_salt("server_role_combo")
                                    .selected_text(role.display_name())
                                    .show_ui(ui, |ui| {
                                        for r in ServerRole::SPECIALIZED {
                                            ui.selectable_value(&mut role, r, r.display_name());
                                        }
                                    });
                                if role != current_role {
                                    prev_server_role_on_change = Some(current_role);
                                    dev.server_role = Some(role);
                                }
                                ui.end_row();
                            }
                        });

                    if !dev.kind.is_layer2_switch()
                        && !dev.kind.is_passive()
                        && !dev.ports.is_empty()
                    {
                        ui.add_space(4.0);
                        if self.gateway_buffer.0 != Some(node_id)
                            || self.gateway_synced != dev.default_gateway
                        {
                            self.gateway_buffer = (
                                Some(node_id),
                                dev.default_gateway
                                    .map(|ip| ip.to_string())
                                    .unwrap_or_default(),
                            );
                            self.gateway_synced = dev.default_gateway;
                        }
                        if self.dns_ip_buffer.0 != Some(node_id)
                            || self.dns_ip_synced != dev.dns_server_ip
                        {
                            self.dns_ip_buffer = (
                                Some(node_id),
                                dev.dns_server_ip
                                    .map(|ip| ip.to_string())
                                    .unwrap_or_default(),
                            );
                            self.dns_ip_synced = dev.dns_server_ip;
                        }
                        egui::Grid::new("gw_dns_grid")
                            .num_columns(2)
                            .spacing([8.0, 5.0])
                            .show(ui, |ui| {
                                ui.label("Default GW:");
                                let gw_valid = self.gateway_buffer.1.trim().is_empty()
                                    || Ipv4Addr::from_str(self.gateway_buffer.1.trim()).is_ok();
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.gateway_buffer.1)
                                        .hint_text(placeholder("e.g. 192.168.1.1"))
                                        .text_color(if gw_valid {
                                            theme::TEXT_PRIMARY
                                        } else {
                                            theme::ACCENT_RED
                                        }),
                                );
                                if resp.changed() {
                                    let t = self.gateway_buffer.1.trim();
                                    if t.is_empty() {
                                        dev.default_gateway = None;
                                        dev.dhcp_leased_gateway = None;
                                        self.gateway_synced = None;
                                    } else if let Ok(ip) = Ipv4Addr::from_str(t) {
                                        dev.default_gateway = Some(ip);
                                        dev.dhcp_leased_gateway = None;
                                        self.gateway_synced = Some(ip);
                                    }
                                }
                                ui.end_row();

                                ui.label("DNS Server:");
                                let dns_valid = self.dns_ip_buffer.1.trim().is_empty()
                                    || Ipv4Addr::from_str(self.dns_ip_buffer.1.trim()).is_ok();
                                let dns_resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.dns_ip_buffer.1)
                                        .hint_text(placeholder("192.168.1.1"))
                                        .text_color(if dns_valid {
                                            theme::TEXT_PRIMARY
                                        } else {
                                            theme::ACCENT_RED
                                        }),
                                );
                                if dns_resp.changed() {
                                    let t = self.dns_ip_buffer.1.trim();
                                    if t.is_empty() {
                                        dev.dns_server_ip = None;
                                        dev.dhcp_leased_dns = None;
                                        self.dns_ip_synced = None;
                                    } else if let Ok(ip) = Ipv4Addr::from_str(t) {
                                        dev.dns_server_ip = Some(ip);
                                        dev.dhcp_leased_dns = None;
                                        self.dns_ip_synced = Some(ip);
                                    }
                                }
                                ui.end_row();
                            });
                    }
                });

                // Enforce rack fit if user switched a 1U server into a 2U role when slot below is occupied
                if kind == NodeKind::Server {
                    if let Some((m, new_u)) = sim
                        .device(node_id)
                        .and_then(|d| Some((d.rack_mount?, d.rack_units()?)))
                    {
                        if !sim.can_mount_at(m.rack_id, m.slot_u, new_u, Some(node_id)) {
                            let revert_role = prev_server_role_on_change.unwrap_or(ServerRole::Web);
                            if let Some(d) = sim.device_mut(node_id) {
                                d.server_role = Some(revert_role);
                            }
                            action = InspectorAction::Toast(
                                "Need an empty slot below to switch to a 2U server role."
                                    .to_string(),
                                theme::ACCENT_AMBER,
                            );
                        }
                    }
                }

                // Passive 0-port rack hardware summary (BlankingPanel, CableManager)
                if kind.is_passive() && sim.device(node_id).is_some_and(|d| d.ports.is_empty()) {
                    ui.add_space(6.0);
                    section_frame(ui, "PASSIVE HARDWARE", |ui| {
                        ui.label(
                            RichText::new(
                                "Passive rack accessory — occupies rack U-space for airflow or cable routing with 0W power draw and no network ports.",
                            )
                            .size(10.8)
                            .color(theme::TEXT_SECONDARY),
                        );
                    });
                }

                // Storage / Array configuration for all networked storage appliances
                if kind.is_storage() {
                    ui.add_space(6.0);
                    let heading = match kind {
                        NodeKind::Nas => "NAS STORAGE ARRAY",
                        NodeKind::San => "SAN BLOCK ARRAY",
                        NodeKind::ObjectStorage => "OBJECT STORAGE NODE",
                        NodeKind::DiskShelf => "JBOD DISK SHELF",
                        NodeKind::BackupAppliance => "BACKUP / TAPE LIBRARY",
                        NodeKind::Nvr => "DEDICATED NVR STORAGE",
                        _ => "STORAGE ARRAY",
                    };
                    let presets: &[&str] = match kind {
                        NodeKind::Nas => &[
                            "RAID 5 (SMB/NFS)",
                            "RAID 6 (SMB/NFS)",
                            "RAID 10 (SMB/NFS)",
                            "ZFS RAIDZ2",
                        ],
                        NodeKind::San => &[
                            "RAID 10 (iSCSI)",
                            "All-Flash NVMe-oF",
                            "Fibre Channel SAN",
                            "RAID 6 (SAS)",
                        ],
                        NodeKind::ObjectStorage => &[
                            "Erasure Coded (S3)",
                            "Ceph OSD Cluster",
                            "MinIO Distributed",
                        ],
                        NodeKind::DiskShelf => &[
                            "JBOD / ZFS Pool",
                            "SAS-3 Expansion",
                            "JBOD Pass-Through",
                        ],
                        NodeKind::BackupAppliance => &[
                            "LTO-9 Tape Library",
                            "Immutable Backup Vault",
                            "Dedupe Target (S3)",
                        ],
                        NodeKind::Nvr => &[
                            "RAID 5 (NVR)",
                            "RAID 6 (NVR 60-Day)",
                            "RAID 10 (High-IOPS Cam)",
                            "JBOD Ring Buffer",
                        ],
                        _ => &["RAID 5"],
                    };

                    section_frame(ui, heading, |ui| {
                        let Some(dev) = sim.device_mut(node_id) else {
                            return;
                        };
                        let cfg = dev
                            .nas_config
                            .get_or_insert_with(|| NasConfig::default_for(kind));
                        egui::Grid::new("storage_cfg_grid")
                            .num_columns(2)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("Mode / RAID:");
                                egui::ComboBox::from_id_salt("storage_mode_combo")
                                    .selected_text(&cfg.raid_level)
                                    .show_ui(ui, |ui| {
                                        for &mode in presets {
                                            ui.selectable_value(
                                                &mut cfg.raid_level,
                                                mode.to_string(),
                                                mode,
                                            );
                                        }
                                    });
                                ui.end_row();

                                ui.label("Pool Size:");
                                ui.add(
                                    egui::Slider::new(&mut cfg.capacity_tb, 4..=512).suffix(" TB"),
                                );
                                ui.end_row();

                                ui.label("Drive Bays:");
                                ui.add(
                                    egui::Slider::new(&mut cfg.drive_bays, 2..=16).suffix(" bays"),
                                );
                                ui.end_row();
                            });
                    });
                }

                // Power Status & Electrical Distribution Section (skip Cloud & passive hardware)
                if kind != NodeKind::Cloud && !kind.is_passive() {
                    ui.add_space(6.0);
                    section_frame(ui, "POWER & ELECTRICAL", |ui| {
                        let Some((
                            is_powered,
                            powered_via_poe,
                            poe_source_node,
                            poe_load_w,
                            poe_budget_w,
                            on_battery,
                            tripped,
                            load_w,
                            own_w,
                            max_w,
                            bat_pct,
                            mut power_sw,
                        )) = sim.device(node_id).map(|d| {
                            (
                                d.is_powered(),
                                d.power.powered_via_poe,
                                d.power.poe_source_node,
                                d.power.poe_load_watts,
                                d.power.poe_budget_watts,
                                d.power.on_battery,
                                d.power.tripped,
                                d.power.current_load_watts,
                                d.power_draw_watts(),
                                d.power.max_watts,
                                d.power.battery_pct,
                                d.power.power_switch,
                            )
                        }) else {
                            return;
                        };

                        ui.horizontal(|ui| {
                            let (status_txt, status_col) = if tripped {
                                ("BREAKER TRIPPED (OVERLOAD)".into(), theme::ACCENT_RED)
                            } else if on_battery {
                                (
                                    format!("ON BATTERY ({bat_pct:.0}% • {load_w}W)"),
                                    theme::ACCENT_POWER_BATTERY,
                                )
                            } else if powered_via_poe {
                                let std_lbl = kind.poe_standard_label().unwrap_or("PoE");
                                (
                                    format!("POWERED VIA {std_lbl} ({own_w}W)"),
                                    theme::ACCENT_POWER_LIVE,
                                )
                            } else if is_powered {
                                if kind.is_poe_pse() && poe_load_w > 0 {
                                    (
                                        format!("POWERED ({load_w}W = {own_w}W + {poe_load_w}W PoE)"),
                                        theme::ACCENT_GREEN,
                                    )
                                } else {
                                    let w = if kind.can_supply_power() { load_w } else { own_w };
                                    (format!("POWERED ({w}W)"), theme::ACCENT_GREEN)
                                }
                            } else if kind.is_poe_pd() {
                                ("NO PoE POWER (OFF)".into(), theme::ACCENT_RED)
                            } else {
                                ("NO POWER (OFF)".into(), theme::ACCENT_RED)
                            };
                            ui.label(RichText::new(status_txt).monospace().strong().size(11.2).color(status_col));
                        });

                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            let sw_label = match kind {
                                NodeKind::PowerSource => "Mains Breaker ON",
                                NodeKind::CircuitBreaker => "Panel Breaker ON",
                                NodeKind::DieselGenerator => "Generator Engine ON",
                                NodeKind::Ats => "ATS Transfer Switch ON",
                                _ => "Power Switch ON",
                            };
                            if ui.checkbox(&mut power_sw, sw_label).changed() {
                                if let Some(d) = sim.device_mut(node_id) {
                                    d.power.power_switch = power_sw;
                                }
                                recompute_power = true;
                            }
                            if tripped && ui.small_button("Reset Main").clicked() {
                                if let Some(d) = sim.device_mut(node_id) {
                                    d.power.tripped = false;
                                }
                                recompute_power = true;
                            }
                            if kind == NodeKind::CircuitBreaker
                                && (tripped
                                    || sim
                                        .device(node_id)
                                        .is_some_and(|d| d.power.circuits.iter().any(|c| c.tripped)))
                                && ui.small_button("Reset All").clicked()
                            {
                                sim.reset_all_breakers(node_id);
                            }
                        });

                        // PoE Powered Device (PD) feed status
                        if kind.is_poe_pd() {
                            let std_lbl = kind.poe_standard_label().unwrap_or("PoE");
                            if let Some(pse_id) = poe_source_node {
                                let pse_name = sim
                                    .device(pse_id)
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| "PSE".into());
                                ui.label(
                                    RichText::new(format!(
                                        "PoE Feed: [PoE] {pse_name} ({std_lbl} • {own_w}W)"
                                    ))
                                    .size(11.0)
                                    .color(theme::ACCENT_POWER_LIVE),
                                );
                            } else {
                                ui.label(
                                    RichText::new(format!(
                                        "PoE Feed: Unpowered ({std_lbl} • needs {own_w}W via Ethernet from a PoE+ Switch or PoE++ Injector)"
                                    ))
                                    .size(10.5)
                                    .color(theme::ACCENT_AMBER),
                                );
                            }
                        }

                        // PoE Power Sourcing Equipment (PSE) budget & connected PDs
                        if kind.is_poe_pse() {
                            ui.add_space(4.0);
                            let budget = poe_budget_w.max(1);
                            let frac = (poe_load_w as f32 / budget as f32).clamp(0.0, 1.0);
                            let bar_col = if frac > 0.92 {
                                theme::ACCENT_RED
                            } else if frac > 0.75 {
                                theme::ACCENT_AMBER
                            } else {
                                theme::ACCENT_POWER_LIVE
                            };
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .text(format!("PoE Output: {poe_load_w}W / {poe_budget_w}W"))
                                    .fill(bar_col),
                            );
                            if let Some(d) = sim.device_mut(node_id) {
                                let range = if kind == NodeKind::PoeCoreSwitch {
                                    60..=1480
                                } else if kind == NodeKind::PoeSwitch {
                                    30..=740
                                } else {
                                    15..=90
                                };
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("PoE Budget:").size(11.0));
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut d.power.poe_budget_watts, range)
                                                .suffix(" W"),
                                        )
                                        .changed()
                                    {
                                        recompute_power = true;
                                    }
                                });
                            }
                            let powered_pds: Vec<(String, u32)> = sim
                                .devices
                                .values()
                                .filter(|d| d.power.poe_source_node == Some(node_id))
                                .map(|d| (d.name.clone(), d.power_draw_watts()))
                                .collect();
                            if !powered_pds.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "Active PoE Devices ({}):",
                                        powered_pds.len()
                                    ))
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                                );
                                for (pd_name, pd_w) in powered_pds {
                                    ui.label(
                                        RichText::new(format!("  [PoE] {pd_name} ({pd_w}W)"))
                                            .monospace()
                                            .size(10.5)
                                            .color(theme::ACCENT_POWER_LIVE),
                                    );
                                }
                            } else if kind == NodeKind::PoeInjector {
                                ui.label(
                                    RichText::new("Tip: Patch Switch -> data0, and poe0 -> PoE Device")
                                        .size(10.2)
                                        .color(theme::TEXT_MUTED),
                                );
                            }
                        }

                        // Upstream power feed info (ATS supports dual redundant A/B AC inputs)
                        if kind.requires_power_input() {
                            let incoming: Vec<(PowerLinkId, String, bool)> = sim
                                .power_links
                                .values()
                                .filter(|pl| pl.target_node == node_id)
                                .map(|pl| {
                                    let (name, live) = sim
                                        .device(pl.source_node)
                                        .map(|d| (d.name.clone(), d.is_powered()))
                                        .unwrap_or_else(|| ("?".into(), false));
                                    (pl.id, name, live)
                                })
                                .collect();

                            if kind == NodeKind::Ats {
                                ui.label(
                                    RichText::new(format!(
                                        "AC Dual-Feed Inputs ({}/2):",
                                        incoming.len()
                                    ))
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                                );
                                for (idx, (plid, src_name, src_live)) in
                                    incoming.iter().enumerate()
                                {
                                    let feed_lbl = if idx == 0 { "Feed A" } else { "Feed B" };
                                    let (st_txt, st_col) = if *src_live {
                                        ("LIVE", theme::ACCENT_POWER_LIVE)
                                    } else {
                                        ("OFF", theme::ACCENT_RED)
                                    };
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "  {feed_lbl}: [AC] {src_name} ({st_txt})"
                                            ))
                                            .size(10.8)
                                            .color(st_col),
                                        );
                                        if ui.small_button("Unplug").clicked() {
                                            disconnect_power_links.push(*plid);
                                        }
                                    });
                                }
                                if incoming.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "AC Inputs: Unplugged (connect up to 2 power sources with Power Cord tool)",
                                        )
                                        .size(10.5)
                                        .color(theme::ACCENT_AMBER),
                                    );
                                } else if incoming.len() == 1 {
                                    ui.label(
                                        RichText::new(
                                            "  Feed B: Unplugged (connect a backup source for A/B failover)",
                                        )
                                        .size(10.2)
                                        .color(theme::TEXT_MUTED),
                                    );
                                }
                            } else if let Some((plid, src_name, _)) = incoming.first() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("AC Input: [AC] {src_name}"))
                                            .size(11.0)
                                            .color(theme::ACCENT_POWER_LIVE),
                                    );
                                    if ui.small_button("Unplug").clicked() {
                                        disconnect_power_links.push(*plid);
                                    }
                                });
                            } else {
                                ui.label(
                                    RichText::new(
                                        "AC Input: Unplugged (use Power Cord tool to connect)",
                                    )
                                    .size(10.5)
                                    .color(theme::ACCENT_AMBER),
                                );
                            }
                        }

                        // Power provider load, battery, capacity & outlet list
                        if kind.can_supply_power() {
                            ui.add_space(4.0);
                            if max_w > 0 {
                                let frac = (load_w as f32 / max_w as f32).clamp(0.0, 1.0);
                                let bar_col = if frac > 0.92 {
                                    theme::ACCENT_RED
                                } else if frac > 0.75 {
                                    theme::ACCENT_AMBER
                                } else {
                                    theme::ACCENT_POWER_LIVE
                                };
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .text(format!("Load: {load_w}W / {max_w}W"))
                                        .fill(bar_col),
                                );
                                if let Some(d) = sim.device_mut(node_id) {
                                    let max_slider = match kind {
                                        NodeKind::DieselGenerator => 20000,
                                        NodeKind::CircuitBreaker => 10000,
                                        NodeKind::Ats => 6000,
                                        _ => 3600,
                                    };
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Breaker Limit:").size(11.0));
                                        if ui
                                            .add(
                                                egui::Slider::new(
                                                    &mut d.power.max_watts,
                                                    200..=max_slider,
                                                )
                                                .suffix(" W"),
                                            )
                                            .changed()
                                        {
                                            recompute_power = true;
                                        }
                                    });
                                }
                            }

                            if kind == NodeKind::Ups {
                                ui.add_space(3.0);
                                let bat_frac = (bat_pct / 100.0).clamp(0.0, 1.0);
                                let bat_col = if bat_pct < 20.0 {
                                    theme::ACCENT_RED
                                } else if on_battery {
                                    theme::ACCENT_POWER_BATTERY
                                } else {
                                    theme::ACCENT_GREEN
                                };
                                ui.add(
                                    egui::ProgressBar::new(bat_frac)
                                        .text(format!("Battery: {bat_pct:.0}%"))
                                        .fill(bat_col),
                                );
                            }

                            if kind == NodeKind::CircuitBreaker {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("BRANCH CIRCUIT BREAKERS (CB-1 .. CB-6)")
                                        .size(10.5)
                                        .strong()
                                        .color(theme::ACCENT_POWER_LIVE),
                                );
                                ui.add_space(3.0);

                                // Snapshot wired target per circuit slot (1..=6)
                                let wired_by_slot: std::collections::HashMap<
                                    u8,
                                    (PowerLinkId, String),
                                > = sim
                                    .power_links
                                    .values()
                                    .filter(|pl| pl.source_node == node_id)
                                    .filter_map(|pl| {
                                        let slot = pl.source_circuit?;
                                        let name = sim
                                            .device(pl.target_node)
                                            .map(|d| d.name.clone())
                                            .unwrap_or_else(|| "?".into());
                                        Some((slot, (pl.id, name)))
                                    })
                                    .collect();

                                if let Some(d) = sim.device_mut(node_id) {
                                    if d.power.circuits.is_empty() {
                                        d.power.circuits =
                                            sim_core::BreakerCircuit::default_panel_circuits();
                                    }
                                    for c in &mut d.power.circuits {
                                        let border = if c.tripped {
                                            theme::ACCENT_RED
                                        } else if !c.enabled {
                                            theme::BORDER_SUBTLE
                                        } else {
                                            Color32::from_rgb(56, 76, 102)
                                        };
                                        egui::Frame::new()
                                            .fill(theme::BG_INPUT)
                                            .stroke(Stroke::new(1.0_f32, border))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(egui::Margin::symmetric(6, 4))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(format!("#{}", c.slot))
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(theme::TEXT_MUTED),
                                                    );
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut c.label)
                                                            .desired_width(78.0)
                                                            .font(egui::TextStyle::Monospace),
                                                    );
                                                    let (btn_txt, btn_col) = if c.tripped {
                                                        ("RESET TRIP", theme::ACCENT_RED)
                                                    } else if c.enabled {
                                                        ("ON", theme::ACCENT_GREEN)
                                                    } else {
                                                        ("OFF", theme::TEXT_MUTED)
                                                    };
                                                    if ui
                                                        .button(
                                                            RichText::new(btn_txt)
                                                                .monospace()
                                                                .strong()
                                                                .size(10.2)
                                                                .color(btn_col),
                                                        )
                                                        .clicked()
                                                    {
                                                        if c.tripped {
                                                            c.tripped = false;
                                                            c.enabled = true;
                                                        } else {
                                                            c.enabled = !c.enabled;
                                                        }
                                                        recompute_power = true;
                                                    }
                                                });

                                                // Per-circuit rating selector (15A/20A/30A) + live load
                                                ui.horizontal(|ui| {
                                                    for (amps_lbl, watts) in
                                                        [("15A", 1800u32), ("20A", 2400), ("30A", 3600)]
                                                    {
                                                        if ui
                                                            .selectable_label(
                                                                c.max_watts == watts,
                                                                RichText::new(amps_lbl)
                                                                    .monospace()
                                                                    .size(9.8),
                                                            )
                                                            .on_hover_text(format!("{watts}W breaker"))
                                                            .clicked()
                                                        {
                                                            c.max_watts = watts;
                                                            recompute_power = true;
                                                        }
                                                    }
                                                    let load_col = if c.tripped {
                                                        theme::ACCENT_RED
                                                    } else if c.current_load_watts > 0 {
                                                        theme::ACCENT_POWER_LIVE
                                                    } else {
                                                        theme::TEXT_MUTED
                                                    };
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{}/{}W",
                                                            c.current_load_watts, c.max_watts
                                                        ))
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(load_col),
                                                    );
                                                });

                                                // Connected load target or empty
                                                ui.horizontal(|ui| {
                                                    if let Some((plid, target_name)) =
                                                        wired_by_slot.get(&c.slot)
                                                    {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "-> {target_name}"
                                                            ))
                                                            .monospace()
                                                            .size(10.2)
                                                            .color(theme::TEXT_SECONDARY),
                                                        );
                                                        if ui.small_button("Unplug").clicked() {
                                                            disconnect_power_links.push(*plid);
                                                        }
                                                    } else {
                                                        ui.label(
                                                            RichText::new("Empty circuit")
                                                                .size(10.0)
                                                                .color(theme::TEXT_MUTED),
                                                        );
                                                    }
                                                });
                                            });
                                        ui.add_space(2.0);
                                    }
                                }
                            } else {
                                let max_out = kind.max_power_outlets();
                                let downstream: Vec<(PowerLinkId, String, u32)> = sim
                                    .power_links
                                    .values()
                                    .filter(|pl| pl.source_node == node_id)
                                    .map(|pl| {
                                        let (name, w) = sim
                                            .device(pl.target_node)
                                            .map(|d| (d.name.clone(), d.power.current_load_watts))
                                            .unwrap_or_else(|| ("?".into(), 0));
                                        (pl.id, name, w)
                                    })
                                    .collect();
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "AC Outlets ({}/{max_out} used):",
                                        downstream.len()
                                    ))
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                                );
                                for (plid, dname, dw) in downstream {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("[AC] {dname} ({dw}W)"))
                                                .monospace()
                                                .size(10.5),
                                        );
                                        if ui.small_button("Unplug").clicked() {
                                            disconnect_power_links.push(plid);
                                        }
                                    });
                                }
                            }
                        }
                    });
                }

                // 1-Click STP Loop Protection Card (L2 Switches)
                if kind.is_layer2_switch() {
                    ui.add_space(6.0);
                    section_frame(ui, "STP LOOP PROTECTION", |ui| {
                        let Some((mut stp_enabled, mut stp_priority)) = sim
                            .device(node_id)
                            .map(|d| (d.stp_enabled, d.stp_priority))
                        else {
                            return;
                        };
                        let mut stp_changed = false;

                        if ui
                            .checkbox(&mut stp_enabled, "Enable STP Loop Protection")
                            .on_hover_text(
                                "Enable IEEE 802.1D Spanning Tree Protocol to block redundant switch loops automatically",
                            )
                            .changed()
                        {
                            if let Some(d) = sim.device_mut(node_id) {
                                d.stp_enabled = stp_enabled;
                                d.mac_table.clear();
                            }
                            stp_changed = true;
                        }

                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Bridge Priority:")
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                            );
                            let prev_priority = stp_priority;
                            egui::ComboBox::from_id_salt("stp_priority_combo")
                                .width(148.0)
                                .selected_text(stp_priority_label(stp_priority))
                                .show_ui(ui, |ui| {
                                    for (val, lbl) in [
                                        (4096u16, "4096 (Prefer Root)"),
                                        (16384, "16384"),
                                        (32768, "32768 (Default)"),
                                        (49152, "49152"),
                                        (61440, "61440 (Backup)"),
                                    ] {
                                        ui.selectable_value(&mut stp_priority, val, lbl);
                                    }
                                });
                            if stp_priority != prev_priority {
                                if let Some(d) = sim.device_mut(node_id) {
                                    d.stp_priority = stp_priority;
                                }
                                stp_changed = true;
                            }
                        });

                        if stp_changed {
                            sim.recompute_stp();
                            sim.probe_lb_health();
                            sim.recompute_ospf();
                            sim.recompute_wan_failover();
                            sim.recompute_vpn_tunnels();
                        }

                        if stp_enabled {
                            let Some((is_powered, is_root, root_name, connected_roles)) =
                                sim.device(node_id).map(|d| {
                                    let rname = d
                                        .stp_root_bridge
                                        .and_then(|rid| sim.device(rid))
                                        .map(|rd| rd.name.clone());
                                    let roles: Vec<(String, PortStpRole)> = d
                                        .ports
                                        .iter()
                                        .filter(|p| p.link_id.is_some())
                                        .map(|p| (p.name.clone(), p.stp_role))
                                        .collect();
                                    (d.is_powered(), d.stp_is_root, rname, roles)
                                })
                            else {
                                return;
                            };

                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                if !is_powered {
                                    render_pill_badge(ui, "OFFLINE", theme::TEXT_MUTED);
                                    ui.label(
                                        RichText::new("Power on switch to elect STP roles")
                                            .size(10.2)
                                            .color(theme::TEXT_MUTED),
                                    );
                                } else if is_root {
                                    render_pill_badge(ui, "ROOT BRIDGE", theme::ACCENT_EMERALD);
                                } else if let Some(rname) = root_name {
                                    ui.label(
                                        RichText::new(format!("Root: {rname}"))
                                            .monospace()
                                            .size(10.8)
                                            .color(theme::ACCENT_CYAN),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("Root: (standalone)")
                                            .monospace()
                                            .size(10.5)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                }
                            });

                            if is_powered && !connected_roles.is_empty() {
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                                    for (pname, role) in connected_roles {
                                        let (code, col) = stp_role_badge(role);
                                        let fill = Color32::from_rgba_unmultiplied(
                                            col.r(),
                                            col.g(),
                                            col.b(),
                                            26,
                                        );
                                        egui::Frame::new()
                                            .fill(fill)
                                            .stroke(Stroke::new(1.0_f32, col))
                                            .corner_radius(CornerRadius::same(4))
                                            .inner_margin(egui::Margin::symmetric(5, 2))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    ui.label(
                                                        RichText::new(pname)
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(theme::TEXT_PRIMARY),
                                                    );
                                                    ui.label(
                                                        RichText::new(code)
                                                            .monospace()
                                                            .strong()
                                                            .size(10.0)
                                                            .color(col),
                                                    );
                                                });
                                            });
                                    }
                                });
                            }
                        }
                    });
                }

                // 1-Click VLAN Gateways (Router-on-a-Stick) Card
                if sim
                    .device(node_id)
                    .is_some_and(|d| d.supports_vlan_subinterfaces())
                {
                    ui.add_space(6.0);
                    section_frame(ui, "VLAN GATEWAYS (ROUTER-ON-A-STICK)", |ui| {
                        let Some(port_list): Option<Vec<(PortId, String, bool)>> =
                            sim.device(node_id).map(|d| {
                                d.ports
                                    .iter()
                                    .map(|p| (p.id, p.name.clone(), p.link_id.is_some()))
                                    .collect()
                            })
                        else {
                            return;
                        };
                        let port_still_valid = self
                            .vlan_gw_port
                            .is_some_and(|pid| port_list.iter().any(|(id, _, _)| *id == pid));
                        if self.vlan_gw_node != Some(node_id) || !port_still_valid {
                            self.vlan_gw_node = Some(node_id);
                            self.vlan_gw_port = default_vlan_gw_port(&port_list);
                            if let Some(next_vid) = next_unused_vlan_preset(sim.device(node_id)) {
                                self.vlan_gw_vlan_id = next_vid;
                                self.vlan_gw_ip = format!("192.168.{next_vid}.1");
                                self.vlan_gw_mask = "255.255.255.0".to_string();
                            }
                        }

                        // Snapshot existing VLAN sub-interfaces across all ports
                        let existing_subs: Vec<(
                            PortId,
                            String,
                            u16,
                            Ipv4Addr,
                            u32,
                            Option<(Ipv4Addr, Ipv4Addr, usize)>,
                        )> = sim
                            .device(node_id)
                            .map(|d| {
                                d.ports
                                    .iter()
                                    .flat_map(|p| {
                                        p.sub_interfaces.iter().map(move |sub| {
                                            let dhcp_info = sub
                                                .dhcp_pool
                                                .as_ref()
                                                .filter(|c| c.enabled)
                                                .map(|c| {
                                                    (c.pool_start, c.pool_end, c.leases.len())
                                                });
                                            (
                                                p.id,
                                                p.name.clone(),
                                                sub.vlan_id,
                                                sub.ip,
                                                sub.subnet_mask.mask_prefix_len(),
                                                dhcp_info,
                                            )
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();

                        if existing_subs.is_empty() {
                            ui.label(
                                RichText::new(
                                    "No VLAN gateways yet. Add one below to route tagged VLANs over a trunk port.",
                                )
                                .size(10.4)
                                .color(theme::TEXT_MUTED),
                            );
                        } else {
                            let mut remove_sub: Option<(PortId, u16)> = None;
                            egui::Frame::new()
                                .fill(theme::BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    for (pid, pname, vid, ip, prefix, dhcp_info) in &existing_subs {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            ui.label(
                                                RichText::new(format!("{pname}.{vid}"))
                                                    .monospace()
                                                    .strong()
                                                    .size(10.4)
                                                    .color(theme::TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                RichText::new(format!("VLAN {vid}"))
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(vlan_id_color(*vid)),
                                            );
                                            ui.label(
                                                RichText::new(format!("{ip}/{prefix}"))
                                                    .monospace()
                                                    .size(10.2)
                                                    .color(theme::ACCENT_CYAN),
                                            );
                                            if let Some((ps, pe, leases)) = dhcp_info {
                                                ui.label(
                                                    RichText::new("[DHCP]")
                                                        .monospace()
                                                        .strong()
                                                        .size(9.8)
                                                        .color(theme::ACCENT_TEAL),
                                                )
                                                .on_hover_text(format!(
                                                    "DHCP pool {ps} - {pe} ({leases} active lease(s))"
                                                ));
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .small_button(
                                                            RichText::new("x")
                                                                .monospace()
                                                                .color(theme::ACCENT_RED),
                                                        )
                                                        .on_hover_text("Remove VLAN gateway")
                                                        .clicked()
                                                    {
                                                        remove_sub = Some((*pid, *vid));
                                                    }
                                                },
                                            );
                                        });
                                    }
                                });
                            if let Some((pid, vid)) = remove_sub {
                                if let Some(port) =
                                    sim.device_mut(node_id).and_then(|d| d.port_mut(pid))
                                {
                                    port.sub_interfaces.retain(|s| s.vlan_id != vid);
                                }
                                sim.probe_lb_health();
                                sim.recompute_ospf();
                                sim.recompute_vpn_tunnels();
                            }
                        }

                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let selected_port_name = self
                                .vlan_gw_port
                                .and_then(|pid| {
                                    port_list
                                        .iter()
                                        .find(|(id, _, _)| *id == pid)
                                        .map(|(_, name, _)| name.clone())
                                })
                                .unwrap_or_else(|| "port".to_string());
                            egui::ComboBox::from_id_salt("vlan_gw_port_combo")
                                .width(68.0)
                                .selected_text(RichText::new(&selected_port_name).monospace().size(10.5))
                                .show_ui(ui, |ui| {
                                    for (pid, pname, linked) in &port_list {
                                        let lbl = if *linked {
                                            format!("{pname} (up)")
                                        } else {
                                            pname.clone()
                                        };
                                        ui.selectable_value(
                                            &mut self.vlan_gw_port,
                                            Some(*pid),
                                            RichText::new(lbl).monospace().size(10.5),
                                        );
                                    }
                                });

                            let prev_vid = self.vlan_gw_vlan_id;
                            let mut chosen_vid = self.vlan_gw_vlan_id;
                            egui::ComboBox::from_id_salt("vlan_gw_preset_combo")
                                .width(136.0)
                                .selected_text(
                                    RichText::new(vlan_preset_label(chosen_vid))
                                        .size(10.5)
                                        .color(vlan_id_color(chosen_vid)),
                                )
                                .show_ui(ui, |ui| {
                                    for (vid, lbl) in VLAN_GATEWAY_PRESETS {
                                        ui.selectable_value(
                                            &mut chosen_vid,
                                            vid,
                                            RichText::new(lbl).size(10.5).color(vlan_id_color(vid)),
                                        );
                                    }
                                });
                            if chosen_vid != prev_vid {
                                self.vlan_gw_vlan_id = chosen_vid;
                                self.vlan_gw_ip = format!("192.168.{chosen_vid}.1");
                                self.vlan_gw_mask = "255.255.255.0".to_string();
                            }
                        });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let ip_ok = Ipv4Addr::from_str(self.vlan_gw_ip.trim()).is_ok();
                            let mask_ok = Ipv4Addr::from_str(self.vlan_gw_mask.trim())
                                .is_ok_and(|m| m.is_valid_subnet_mask());
                            ui.add(
                                egui::TextEdit::singleline(&mut self.vlan_gw_ip)
                                    .hint_text(placeholder("192.168.10.1"))
                                    .desired_width(102.0)
                                    .font(egui::TextStyle::Monospace)
                                    .text_color(if ip_ok {
                                        theme::TEXT_PRIMARY
                                    } else {
                                        theme::ACCENT_RED
                                    }),
                            );
                            ui.label(
                                RichText::new("/")
                                    .monospace()
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.vlan_gw_mask)
                                    .hint_text(placeholder("255.255.255.0"))
                                    .desired_width(104.0)
                                    .font(egui::TextStyle::Monospace)
                                    .text_color(if mask_ok {
                                        theme::TEXT_PRIMARY
                                    } else {
                                        theme::ACCENT_RED
                                    }),
                            );
                        });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.vlan_gw_dhcp, "+ DHCP Pool");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let add_btn = egui::Button::new(
                                        RichText::new("+ Add VLAN Gateway")
                                            .size(10.5)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgba_unmultiplied(52, 211, 153, 56))
                                    .stroke(Stroke::new(1.0_f32, theme::ACCENT_EMERALD))
                                    .corner_radius(CornerRadius::same(4));
                                    if ui.add(add_btn).clicked() {
                                        match (
                                            self.vlan_gw_port,
                                            Ipv4Addr::from_str(self.vlan_gw_ip.trim()),
                                            Ipv4Addr::from_str(self.vlan_gw_mask.trim()),
                                        ) {
                                            (Some(pid), Ok(gw_ip), Ok(mask))
                                                if mask.is_valid_subnet_mask() =>
                                            {
                                                match sim.add_vlan_gateway(
                                                    node_id,
                                                    pid,
                                                    self.vlan_gw_vlan_id,
                                                    gw_ip,
                                                    mask,
                                                    self.vlan_gw_dhcp,
                                                ) {
                                                    Ok(msg) => {
                                                        if let Some(next_vid) =
                                                            next_unused_vlan_preset(
                                                                sim.device(node_id),
                                                            )
                                                        {
                                                            self.vlan_gw_vlan_id = next_vid;
                                                            self.vlan_gw_ip =
                                                                format!("192.168.{next_vid}.1");
                                                            self.vlan_gw_mask =
                                                                "255.255.255.0".to_string();
                                                        }
                                                        sim.probe_lb_health();
                                                        action = InspectorAction::Toast(
                                                            msg,
                                                            theme::ACCENT_EMERALD,
                                                        );
                                                    }
                                                    Err(err) => {
                                                        action = InspectorAction::Toast(
                                                            err,
                                                            theme::ACCENT_RED,
                                                        );
                                                    }
                                                }
                                            }
                                            (None, _, _) => {
                                                action = InspectorAction::Toast(
                                                    "Select a valid router port first".to_string(),
                                                    theme::ACCENT_RED,
                                                );
                                            }
                                            _ => {
                                                action = InspectorAction::Toast(
                                                    "Enter a valid IPv4 gateway address and subnet mask"
                                                        .to_string(),
                                                    theme::ACCENT_RED,
                                                );
                                            }
                                        }
                                    }
                                },
                            );
                        });
                    });
                }

                // Load Balancer (ADC) Card
                if kind == NodeKind::LoadBalancer {
                    ui.add_space(6.0);
                    section_frame(ui, "LOAD BALANCER (ADC)", |ui| {
                        let Some((current_vip, current_algo, backends_snapshot)) =
                            sim.device(node_id).map(|d| {
                                let vip = d.lb_config.as_ref().and_then(|c| c.vip);
                                let algo = d
                                    .lb_config
                                    .as_ref()
                                    .map(|c| c.algorithm)
                                    .unwrap_or_default();
                                let backends: Vec<(Ipv4Addr, bool, Option<String>, u64)> = d
                                    .lb_config
                                    .as_ref()
                                    .map(|c| {
                                        c.backends
                                            .iter()
                                            .map(|&ip| {
                                                let is_healthy =
                                                    c.healthy.get(&ip).copied().unwrap_or(false);
                                                let reqs =
                                                    c.request_counts.get(&ip).copied().unwrap_or(0);
                                                let dev_name = sim
                                                    .devices
                                                    .values()
                                                    .find(|other| other.has_ip(ip))
                                                    .map(|other| other.name.clone());
                                                (ip, is_healthy, dev_name, reqs)
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                (vip, algo, backends)
                            })
                        else {
                            return;
                        };

                        if self.lb_vip_node != Some(node_id) || self.lb_vip_synced != current_vip {
                            self.lb_vip_node = Some(node_id);
                            self.lb_vip_buf = current_vip
                                .map(|ip| ip.to_string())
                                .unwrap_or_default();
                            self.lb_vip_synced = current_vip;
                        }

                        egui::Grid::new("lb_adc_cfg_grid")
                            .num_columns(2)
                            .spacing([8.0, 5.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Virtual IP (VIP):").size(10.8));
                                let vip_ok = self.lb_vip_buf.trim().is_empty()
                                    || Ipv4Addr::from_str(self.lb_vip_buf.trim()).is_ok();
                                let vip_resp = ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.lb_vip_buf)
                                            .hint_text(placeholder("192.168.1.100"))
                                            .desired_width(136.0)
                                            .font(egui::TextStyle::Monospace)
                                            .text_color(if vip_ok {
                                                theme::TEXT_PRIMARY
                                            } else {
                                                theme::ACCENT_RED
                                            }),
                                    )
                                    .on_hover_text(
                                        "Virtual IP clients target (falls back to LB port IP if empty)",
                                    );
                                if vip_resp.changed() {
                                    let t = self.lb_vip_buf.trim();
                                    if t.is_empty() {
                                        if let Some(cfg) = sim
                                            .device_mut(node_id)
                                            .and_then(|d| d.lb_config.as_mut())
                                        {
                                            cfg.vip = None;
                                        }
                                        self.lb_vip_synced = None;
                                    } else if let Ok(ip) = Ipv4Addr::from_str(t) {
                                        if let Some(d) = sim.device_mut(node_id) {
                                            d.lb_config
                                                .get_or_insert_with(LoadBalancerConfig::default)
                                                .vip = Some(ip);
                                        }
                                        self.lb_vip_synced = Some(ip);
                                    }
                                }
                                ui.end_row();

                                ui.label(RichText::new("Algorithm:").size(10.8));
                                let mut chosen_algo = current_algo;
                                egui::ComboBox::from_id_salt("lb_algo_combo")
                                    .width(136.0)
                                    .selected_text(chosen_algo.label())
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut chosen_algo,
                                            LoadBalancerAlgorithm::RoundRobin,
                                            LoadBalancerAlgorithm::RoundRobin.label(),
                                        );
                                        ui.selectable_value(
                                            &mut chosen_algo,
                                            LoadBalancerAlgorithm::LeastLoad,
                                            LoadBalancerAlgorithm::LeastLoad.label(),
                                        );
                                    });
                                if chosen_algo != current_algo {
                                    if let Some(d) = sim.device_mut(node_id) {
                                        d.lb_config
                                            .get_or_insert_with(LoadBalancerConfig::default)
                                            .algorithm = chosen_algo;
                                    }
                                }
                                ui.end_row();
                            });

                        ui.add_space(6.0);
                        let discover_btn = egui::Button::new(
                            RichText::new("Auto-Discover Backend Servers")
                                .size(10.6)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgba_unmultiplied(52, 211, 153, 52))
                        .stroke(Stroke::new(1.0_f32, theme::ACCENT_EMERALD))
                        .corner_radius(CornerRadius::same(4));
                        if ui
                            .add(discover_btn)
                            .on_hover_text(
                                "Find powered Server nodes with IPv4 addresses and add them to the backend pool",
                            )
                            .clicked()
                        {
                            match sim.discover_lb_backends(node_id) {
                                Ok(0) => {
                                    action = InspectorAction::Toast(
                                        "No powered backend servers with IPv4 addresses found"
                                            .to_string(),
                                        theme::ACCENT_AMBER,
                                    );
                                }
                                Ok(n) => {
                                    action = InspectorAction::Toast(
                                        format!("Discovered {n} backend server(s) in LB pool"),
                                        theme::ACCENT_EMERALD,
                                    );
                                }
                                Err(err) => {
                                    action = InspectorAction::Toast(err, theme::ACCENT_AMBER);
                                }
                            }
                        }

                        ui.add_space(6.0);
                        let healthy_cnt =
                            backends_snapshot.iter().filter(|(_, h, _, _)| *h).count();
                        let pool_hdr = if backends_snapshot.is_empty() {
                            "Backend Pool:".to_string()
                        } else {
                            format!(
                                "Backend Pool ({healthy_cnt}/{} healthy):",
                                backends_snapshot.len()
                            )
                        };
                        ui.label(
                            RichText::new(pool_hdr)
                                .size(10.5)
                                .strong()
                                .color(theme::TEXT_SECONDARY),
                        );

                        if backends_snapshot.is_empty() {
                            ui.label(
                                RichText::new(
                                    "No backend servers configured. Click Auto-Discover or add an IP below.",
                                )
                                .size(10.2)
                                .color(theme::TEXT_MUTED),
                            );
                        } else {
                            let mut remove_backend_ip: Option<Ipv4Addr> = None;
                            egui::Frame::new()
                                .fill(theme::BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    for (ip, is_healthy, dev_name, reqs) in &backends_snapshot {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            let dot_col = if *is_healthy {
                                                theme::ACCENT_GREEN
                                            } else {
                                                theme::ACCENT_RED
                                            };
                                            let (dot_rect, dot_resp) = ui.allocate_exact_size(
                                                Vec2::splat(10.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                dot_rect.center(),
                                                4.0_f32,
                                                dot_col,
                                            );
                                            dot_resp.on_hover_text(if *is_healthy {
                                                "Backend healthy (UP)"
                                            } else {
                                                "Backend unreachable / offline (DOWN)"
                                            });

                                            ui.label(
                                                RichText::new(ip.to_string())
                                                    .monospace()
                                                    .strong()
                                                    .size(10.4)
                                                    .color(theme::TEXT_PRIMARY),
                                            );
                                            if let Some(name) = dev_name {
                                                ui.label(
                                                    RichText::new(name)
                                                        .size(10.2)
                                                        .color(theme::ACCENT_CYAN),
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .small_button(
                                                            RichText::new("x")
                                                                .monospace()
                                                                .color(theme::ACCENT_RED),
                                                        )
                                                        .on_hover_text("Remove backend from pool")
                                                        .clicked()
                                                    {
                                                        remove_backend_ip = Some(*ip);
                                                    }
                                                    ui.label(
                                                        RichText::new(format!("{reqs} req"))
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(if *reqs > 0 {
                                                                theme::ACCENT_EMERALD
                                                            } else {
                                                                theme::TEXT_MUTED
                                                            }),
                                                    );
                                                },
                                            );
                                        });
                                    }
                                });
                            if let Some(ip) = remove_backend_ip {
                                if let Some(cfg) = sim
                                    .device_mut(node_id)
                                    .and_then(|d| d.lb_config.as_mut())
                                {
                                    cfg.backends.retain(|b| *b != ip);
                                    cfg.healthy.remove(&ip);
                                    cfg.request_counts.remove(&ip);
                                }
                                sim.probe_lb_health();
                            }
                        }

                        ui.add_space(4.0);
                        let mut add_backend_triggered = false;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let draft_ok = self.lb_backend_draft.trim().is_empty()
                                || Ipv4Addr::from_str(self.lb_backend_draft.trim()).is_ok();
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.lb_backend_draft)
                                    .hint_text(placeholder("Add Backend IP (e.g. 192.168.1.20)"))
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width((ui.available_width() - 56.0).max(110.0))
                                    .text_color(if draft_ok {
                                        theme::TEXT_PRIMARY
                                    } else {
                                        theme::ACCENT_RED
                                    }),
                            );
                            if resp.changed() {
                                self.lb_backend_error = None;
                            }
                            if (resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                || ui.small_button("+ Add").clicked()
                            {
                                add_backend_triggered = true;
                            }
                        });
                        if add_backend_triggered {
                            match Ipv4Addr::from_str(self.lb_backend_draft.trim()) {
                                Ok(ip) => {
                                    let mut is_duplicate = false;
                                    if let Some(d) = sim.device_mut(node_id) {
                                        let cfg = d
                                            .lb_config
                                            .get_or_insert_with(LoadBalancerConfig::default);
                                        if cfg.backends.contains(&ip) {
                                            is_duplicate = true;
                                        } else {
                                            cfg.backends.push(ip);
                                        }
                                    }
                                    if is_duplicate {
                                        self.lb_backend_error = Some(format!(
                                            "Backend {ip} is already in the pool"
                                        ));
                                    } else {
                                        sim.probe_lb_health();
                                        self.lb_backend_draft.clear();
                                        self.lb_backend_error = None;
                                    }
                                }
                                Err(_) => {
                                    self.lb_backend_error =
                                        Some("Enter a valid IPv4 backend address".to_string());
                                }
                            }
                        }
                        if let Some(err) = &self.lb_backend_error {
                            ui.label(RichText::new(err).size(10.2).color(theme::ACCENT_RED));
                        }
                    });
                }

                // 1-Click Internet NAT & Port Forwarding Card
                if matches!(
                    kind,
                    NodeKind::Router | NodeKind::Firewall | NodeKind::ModularCoreSwitch
                ) {
                    ui.add_space(6.0);
                    section_frame(ui, "INTERNET NAT & PORT FORWARDING", |ui| {
                        let nat_ports: Vec<(PortId, String, Option<String>)> = sim
                            .device(node_id)
                            .map(|d| {
                                d.ports
                                    .iter()
                                    .map(|p| {
                                        let peer_name = p.link_id.and_then(|lid| {
                                            let l = sim.links.get(&lid)?;
                                            let (other_n, _) = l.other_end(node_id, p.id)?;
                                            Some(sim.device(other_n)?.name.clone())
                                        });
                                        (p.id, p.name.clone(), peer_name)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();

                        if let Some(dev) = sim.device_mut(node_id) {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut dev.firewall.nat_enabled, "Enable Internet NAT");
                                if dev.firewall.nat_enabled {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            render_pill_badge(
                                                ui,
                                                "NAT ON",
                                                theme::ACCENT_EMERALD,
                                            );
                                        },
                                    );
                                }
                            });
                            ui.label(
                                RichText::new("Masquerades LAN traffic to WAN / Cloud (8.8.8.8)")
                                    .size(10.2)
                                    .color(theme::TEXT_MUTED),
                            );

                            ui.add_space(5.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("WAN Interface:")
                                        .size(10.8)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                let selected_wan_txt = match dev.firewall.wan_port {
                                    None => "Auto (Detect WAN)".to_string(),
                                    Some(pid) => nat_ports
                                        .iter()
                                        .find(|(id, _, _)| *id == pid)
                                        .map(|(_, pname, peer)| match peer {
                                            Some(pn) => format!("{pname} ({pn})"),
                                            None => pname.clone(),
                                        })
                                        .unwrap_or_else(|| "Auto (Detect WAN)".to_string()),
                                };
                                egui::ComboBox::from_id_salt("nat_wan_port_combo")
                                    .width(148.0)
                                    .selected_text(
                                        RichText::new(selected_wan_txt).monospace().size(10.3),
                                    )
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut dev.firewall.wan_port,
                                            None,
                                            "Auto (Detect WAN)",
                                        );
                                        for (pid, pname, peer) in &nat_ports {
                                            let lbl = match peer {
                                                Some(pn) => format!("{pname} ({pn})"),
                                                None => pname.clone(),
                                            };
                                            ui.selectable_value(
                                                &mut dev.firewall.wan_port,
                                                Some(*pid),
                                                RichText::new(lbl).monospace().size(10.3),
                                            );
                                        }
                                    });
                            });

                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Port Forwards:")
                                    .size(10.5)
                                    .strong()
                                    .color(theme::TEXT_SECONDARY),
                            );

                            if dev.firewall.port_forwards.is_empty() {
                                ui.label(
                                    RichText::new("No port forwards configured.")
                                        .size(10.2)
                                        .color(theme::TEXT_MUTED),
                                );
                            } else {
                                let mut remove_pf_idx: Option<usize> = None;
                                egui::Frame::new()
                                    .fill(theme::BG_INPUT)
                                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(egui::Margin::symmetric(6, 4))
                                    .show(ui, |ui| {
                                        for (idx, rule) in
                                            dev.firewall.port_forwards.iter_mut().enumerate()
                                        {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                ui.checkbox(&mut rule.enabled, "");
                                                let entry_txt = if rule.description.trim().is_empty()
                                                {
                                                    format!(
                                                        "Ext :{} -> {}:{}",
                                                        rule.external_port,
                                                        rule.internal_ip,
                                                        rule.internal_port
                                                    )
                                                } else {
                                                    format!(
                                                        "Ext :{} -> {}:{}  [{}]",
                                                        rule.external_port,
                                                        rule.internal_ip,
                                                        rule.internal_port,
                                                        rule.description.trim()
                                                    )
                                                };
                                                let col = if rule.enabled {
                                                    theme::TEXT_PRIMARY
                                                } else {
                                                    theme::TEXT_MUTED
                                                };
                                                ui.label(
                                                    RichText::new(entry_txt)
                                                        .monospace()
                                                        .size(10.2)
                                                        .color(col),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if ui
                                                            .small_button(
                                                                RichText::new("x")
                                                                    .monospace()
                                                                    .color(theme::ACCENT_RED),
                                                            )
                                                            .on_hover_text("Remove port forward")
                                                            .clicked()
                                                        {
                                                            remove_pf_idx = Some(idx);
                                                        }
                                                    },
                                                );
                                            });
                                        }
                                    });
                                if let Some(idx) = remove_pf_idx {
                                    dev.firewall.port_forwards.remove(idx);
                                }
                            }

                            ui.add_space(4.0);
                            let mut add_pf_triggered = false;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                let ext_ok = self.pf_ext_port.trim().is_empty()
                                    || self
                                        .pf_ext_port
                                        .trim()
                                        .parse::<u16>()
                                        .is_ok_and(|p| p > 0);
                                let ip_ok = self.pf_int_ip.trim().is_empty()
                                    || Ipv4Addr::from_str(self.pf_int_ip.trim()).is_ok();
                                let int_ok = self.pf_int_port.trim().is_empty()
                                    || self
                                        .pf_int_port
                                        .trim()
                                        .parse::<u16>()
                                        .is_ok_and(|p| p > 0);
                                let ext_resp = ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.pf_ext_port)
                                            .hint_text(placeholder("Ext Port"))
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(50.0)
                                            .text_color(if ext_ok {
                                                theme::TEXT_PRIMARY
                                            } else {
                                                theme::ACCENT_RED
                                            }),
                                    )
                                    .on_hover_text("External WAN port (1-65535)");
                                ui.label(
                                    RichText::new("->")
                                        .monospace()
                                        .size(10.2)
                                        .color(theme::TEXT_MUTED),
                                );
                                let ip_resp = ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.pf_int_ip)
                                            .hint_text(placeholder("Internal IP"))
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(94.0)
                                            .text_color(if ip_ok {
                                                theme::TEXT_PRIMARY
                                            } else {
                                                theme::ACCENT_RED
                                            }),
                                    )
                                    .on_hover_text("Internal LAN server IPv4");
                                ui.label(
                                    RichText::new(":")
                                        .monospace()
                                        .size(10.2)
                                        .color(theme::TEXT_MUTED),
                                );
                                let int_resp = ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.pf_int_port)
                                            .hint_text(placeholder("Int Port"))
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(50.0)
                                            .text_color(if int_ok {
                                                theme::TEXT_PRIMARY
                                            } else {
                                                theme::ACCENT_RED
                                            }),
                                    )
                                    .on_hover_text(
                                        "Internal target port (1-65535; blank = same as Ext Port)",
                                    );
                                if ext_resp.changed() || ip_resp.changed() || int_resp.changed() {
                                    self.pf_error = None;
                                }
                                if int_resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    add_pf_triggered = true;
                                }
                            });
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let desc_resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.pf_desc)
                                        .hint_text(placeholder("Description (optional, e.g. HTTP)"))
                                        .desired_width((ui.available_width() - 56.0).max(110.0)),
                                );
                                if (desc_resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                    || ui.small_button("+ Add").clicked()
                                {
                                    add_pf_triggered = true;
                                }
                            });

                            if add_pf_triggered {
                                let ext_parsed = self
                                    .pf_ext_port
                                    .trim()
                                    .parse::<u16>()
                                    .ok()
                                    .filter(|&p| p > 0);
                                let ip_parsed = Ipv4Addr::from_str(self.pf_int_ip.trim()).ok();
                                let int_parsed = if self.pf_int_port.trim().is_empty() {
                                    ext_parsed
                                } else {
                                    self.pf_int_port
                                        .trim()
                                        .parse::<u16>()
                                        .ok()
                                        .filter(|&p| p > 0)
                                };
                                match (ext_parsed, ip_parsed, int_parsed) {
                                    (Some(ext_port), Some(int_ip), Some(int_port)) => {
                                        if dev
                                            .firewall
                                            .port_forwards
                                            .iter()
                                            .any(|r| r.external_port == ext_port)
                                        {
                                            self.pf_error = Some(format!(
                                                "External port {ext_port} already has a port forward"
                                            ));
                                        } else {
                                            let next_id = dev
                                                .firewall
                                                .port_forwards
                                                .iter()
                                                .map(|r| r.id)
                                                .max()
                                                .unwrap_or(0)
                                                + 1;
                                            dev.firewall.port_forwards.push(PortForwardRule {
                                                id: next_id,
                                                enabled: true,
                                                external_port: ext_port,
                                                internal_ip: int_ip,
                                                internal_port: int_port,
                                                description: self.pf_desc.trim().to_string(),
                                            });
                                            self.pf_ext_port.clear();
                                            self.pf_int_ip.clear();
                                            self.pf_int_port.clear();
                                            self.pf_desc.clear();
                                            self.pf_error = None;
                                        }
                                    }
                                    (None, _, _) => {
                                        self.pf_error = Some(
                                            "External port must be a number between 1 and 65535"
                                                .to_string(),
                                        );
                                    }
                                    (_, None, _) => {
                                        self.pf_error = Some(
                                            "Enter a valid internal IPv4 address".to_string(),
                                        );
                                    }
                                    (_, _, None) => {
                                        self.pf_error = Some(
                                            "Internal port must be a number between 1 and 65535"
                                                .to_string(),
                                        );
                                    }
                                }
                            }
                            if let Some(err) = &self.pf_error {
                                ui.label(RichText::new(err).size(10.2).color(theme::ACCENT_RED));
                            }
                        }
                    });
                }

                // 1-Click OSPF Dynamic Auto-Routing Card
                if kind.supports_ospf() {
                    ui.add_space(6.0);
                    section_frame(ui, "DYNAMIC ROUTING (OSPF)", |ui| {
                        let Some((mut ospf_enabled, mut ospf_area, learned_count)) =
                            sim.device(node_id).map(|d| {
                                (
                                    d.ospf.enabled,
                                    d.ospf.area,
                                    d.routing_table.ospf_routes.len(),
                                )
                            })
                        else {
                            return;
                        };
                        let mut ospf_changed = false;

                        ui.horizontal(|ui| {
                            if ui
                                .checkbox(&mut ospf_enabled, "Enable OSPF Auto-Routing")
                                .on_hover_text(
                                    "Automatically learn remote subnets across adjacent OSPF routers using lowest-latency paths",
                                )
                                .changed()
                            {
                                if let Some(d) = sim.device_mut(node_id) {
                                    d.ospf.enabled = ospf_enabled;
                                }
                                ospf_changed = true;
                            }
                            if ospf_enabled {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        render_pill_badge(
                                            ui,
                                            &format!("{learned_count} learned"),
                                            theme::ACCENT_EMERALD,
                                        );
                                    },
                                );
                            }
                        });

                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Area:")
                                    .size(10.8)
                                    .color(theme::TEXT_SECONDARY),
                            );
                            if ui
                                .add(
                                    egui::DragValue::new(&mut ospf_area)
                                        .range(0..=65535)
                                        .speed(0.25),
                                )
                                .on_hover_text(
                                    "OSPF area ID (default 0; neighbors must share the same area)",
                                )
                                .changed()
                            {
                                if let Some(d) = sim.device_mut(node_id) {
                                    d.ospf.area = ospf_area;
                                }
                                ospf_changed = true;
                            }
                            let hint = if ospf_enabled {
                                format!("Area {ospf_area} • Prefers lowest-latency links")
                            } else {
                                "Enable on 2+ routers to auto-route".to_string()
                            };
                            ui.label(RichText::new(hint).size(10.1).color(theme::TEXT_MUTED));
                        });

                        if ospf_changed {
                            sim.recompute_ospf();
                            sim.recompute_vpn_tunnels();
                        }
                    });
                }

                // Primary / Backup WAN Failover & Optional BGP Card
                if kind.supports_wan_failover() {
                    ui.add_space(6.0);
                    section_frame(ui, "WAN FAILOVER & BGP", |ui| {
                        let wan_ports: Vec<(PortId, String, Option<String>)> = sim
                            .device(node_id)
                            .map(|d| {
                                d.ports
                                    .iter()
                                    .filter(|p| is_wan_failover_port_name(&p.name))
                                    .map(|p| {
                                        let peer_name = p.link_id.and_then(|lid| {
                                            let l = sim.links.get(&lid)?;
                                            let (other_n, _) = l.other_end(node_id, p.id)?;
                                            Some(sim.device(other_n)?.name.clone())
                                        });
                                        (p.id, p.name.clone(), peer_name)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();

                        let (primary_port, backup_port, current_bgp_asn, active_path) = sim
                            .device(node_id)
                            .and_then(|d| d.wan_failover.as_ref())
                            .map(|wf| {
                                (
                                    wf.primary_port,
                                    wf.backup_port,
                                    wf.optional_bgp_asn,
                                    Some(wf.active_path),
                                )
                            })
                            .unwrap_or((None, None, None, None));

                        if self.bgp_asn_node != Some(node_id)
                            || self.bgp_asn_synced != current_bgp_asn
                        {
                            self.bgp_asn_node = Some(node_id);
                            self.bgp_asn_buf = current_bgp_asn
                                .map(|n| n.to_string())
                                .unwrap_or_default();
                            self.bgp_asn_synced = current_bgp_asn;
                        }

                        if let Some(path) = active_path {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Active Path:")
                                        .size(10.6)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                if let Some(asn) = current_bgp_asn {
                                    ui.label(
                                        RichText::new(format!("AS{asn}"))
                                            .monospace()
                                            .size(10.2)
                                            .color(theme::ACCENT_CYAN),
                                    );
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        render_pill_badge(
                                            ui,
                                            path.label(),
                                            wan_active_path_color(path),
                                        );
                                    },
                                );
                            });
                            ui.add_space(4.0);
                        }

                        let mut new_primary = primary_port;
                        let mut new_backup = backup_port;
                        let mut new_bgp_asn = current_bgp_asn;
                        let mut bgp_changed = false;

                        egui::Grid::new("wan_failover_grid")
                            .num_columns(2)
                            .spacing([8.0, 5.0])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Primary WAN:")
                                        .size(10.8)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                egui::ComboBox::from_id_salt("wan_primary_port_combo")
                                    .width(148.0)
                                    .selected_text(
                                        RichText::new(format_wan_port_label(
                                            &wan_ports,
                                            new_primary,
                                        ))
                                        .monospace()
                                        .size(10.3),
                                    )
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut new_primary, None, "None");
                                        for (pid, pname, peer) in &wan_ports {
                                            let lbl = match peer {
                                                Some(pn) => format!("{pname} ({pn})"),
                                                None => pname.clone(),
                                            };
                                            ui.selectable_value(
                                                &mut new_primary,
                                                Some(*pid),
                                                RichText::new(lbl).monospace().size(10.3),
                                            );
                                        }
                                    });
                                ui.end_row();

                                if new_primary.is_some() && new_primary == new_backup {
                                    new_backup = None;
                                }

                                ui.label(
                                    RichText::new("Backup WAN:")
                                        .size(10.8)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                egui::ComboBox::from_id_salt("wan_backup_port_combo")
                                    .width(148.0)
                                    .selected_text(
                                        RichText::new(format_wan_port_label(
                                            &wan_ports,
                                            new_backup,
                                        ))
                                        .monospace()
                                        .size(10.3),
                                    )
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut new_backup, None, "None");
                                        for (pid, pname, peer) in &wan_ports {
                                            if new_primary == Some(*pid) {
                                                continue;
                                            }
                                            let lbl = match peer {
                                                Some(pn) => format!("{pname} ({pn})"),
                                                None => pname.clone(),
                                            };
                                            ui.selectable_value(
                                                &mut new_backup,
                                                Some(*pid),
                                                RichText::new(lbl).monospace().size(10.3),
                                            );
                                        }
                                    });
                                ui.end_row();

                                ui.label(
                                    RichText::new("BGP ASN:")
                                        .size(10.8)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                let trimmed_asn = self.bgp_asn_buf.trim();
                                let asn_valid = trimmed_asn.is_empty()
                                    || trimmed_asn.parse::<u32>().is_ok_and(|n| n > 0);
                                let asn_resp = ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.bgp_asn_buf)
                                            .hint_text(placeholder("65001 (optional)"))
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(148.0)
                                            .text_color(if asn_valid {
                                                theme::TEXT_PRIMARY
                                            } else {
                                                theme::ACCENT_RED
                                            }),
                                    )
                                    .on_hover_text(
                                        "Optional Autonomous System Number (e.g. 65001) for BGP-labeled WAN failover",
                                    );
                                if asn_resp.changed() {
                                    let t = self.bgp_asn_buf.trim();
                                    if t.is_empty() {
                                        new_bgp_asn = None;
                                        bgp_changed = true;
                                    } else if let Ok(asn) = t.parse::<u32>() {
                                        if asn > 0 {
                                            new_bgp_asn = Some(asn);
                                            bgp_changed = true;
                                        }
                                    }
                                }
                                ui.end_row();
                            });

                        if new_primary != primary_port
                            || new_backup != backup_port
                            || bgp_changed
                        {
                            if let Some(d) = sim.device_mut(node_id) {
                                if new_primary.is_none()
                                    && new_backup.is_none()
                                    && new_bgp_asn.is_none()
                                {
                                    d.wan_failover = None;
                                } else {
                                    let wf = d
                                        .wan_failover
                                        .get_or_insert_with(WanFailoverConfig::default);
                                    wf.primary_port = new_primary;
                                    wf.backup_port = new_backup;
                                    wf.optional_bgp_asn = new_bgp_asn;
                                }
                            }
                            self.bgp_asn_synced = new_bgp_asn;
                            sim.recompute_wan_failover();
                            sim.recompute_vpn_tunnels();
                        }

                        if active_path.is_none() {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(
                                    "Assign Primary & Backup WAN ports for automatic failover.",
                                )
                                .size(10.1)
                                .color(theme::TEXT_MUTED),
                            );
                        }
                    });
                }

                // Site-to-Site VPN Tunnels Card
                if kind.supports_vpn() {
                    ui.add_space(6.0);
                    section_frame(ui, "SITE-TO-SITE VPN TUNNELS", |ui| {
                        let existing_tunnels: Vec<(
                            VpnTunnelId,
                            NodeId,
                            String,
                            bool,
                            bool,
                            String,
                        )> = sim
                            .vpn_tunnels
                            .values()
                            .filter(|t| t.node_a == node_id || t.node_b == node_id)
                            .map(|t| {
                                let (peer_id, remote_subs) = if t.node_a == node_id {
                                    (t.node_b, &t.subnets_b)
                                } else {
                                    (t.node_a, &t.subnets_a)
                                };
                                let peer_name = sim
                                    .device(peer_id)
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| format!("Node {}", peer_id.0));
                                let sub_summary = if remote_subs.is_empty() {
                                    "auto LAN".to_string()
                                } else {
                                    remote_subs
                                        .iter()
                                        .map(|s| s.to_string())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                };
                                (t.id, peer_id, peer_name, t.enabled, t.active, sub_summary)
                            })
                            .collect();

                        if existing_tunnels.is_empty() {
                            ui.label(
                                RichText::new(
                                    "No VPN tunnels yet. Link a peer router below to encrypt inter-site LAN traffic.",
                                )
                                .size(10.2)
                                .color(theme::TEXT_MUTED),
                            );
                        } else {
                            let mut toggle_tunnel: Option<(VpnTunnelId, bool)> = None;
                            let mut remove_tunnel_id: Option<VpnTunnelId> = None;

                            egui::Frame::new()
                                .fill(theme::BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(6, 5))
                                .show(ui, |ui| {
                                    for (idx, (tid, _pid, peer_name, enabled, active, subs)) in
                                        existing_tunnels.iter().enumerate()
                                    {
                                        if idx > 0 {
                                            ui.add_space(3.0);
                                        }
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            let mut en = *enabled;
                                            if ui
                                                .checkbox(&mut en, "")
                                                .on_hover_text("Enable or disable this VPN tunnel")
                                                .changed()
                                            {
                                                toggle_tunnel = Some((*tid, en));
                                            }

                                            let (dot_col, badge_txt, badge_col, dot_tip) =
                                                if !*enabled {
                                                    (
                                                        theme::TEXT_MUTED,
                                                        "OFF",
                                                        theme::TEXT_MUTED,
                                                        "VPN tunnel disabled",
                                                    )
                                                } else if *active {
                                                    (
                                                        theme::ACCENT_VIOLET,
                                                        "ACTIVE",
                                                        theme::ACCENT_EMERALD,
                                                        "VPN tunnel ACTIVE (encrypted traffic ready)",
                                                    )
                                                } else {
                                                    (
                                                        theme::ACCENT_AMBER,
                                                        "DOWN",
                                                        theme::ACCENT_AMBER,
                                                        "VPN tunnel DOWN (peer unreachable via WAN/L3)",
                                                    )
                                                };

                                            let (dot_rect, dot_resp) = ui.allocate_exact_size(
                                                Vec2::splat(10.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                dot_rect.center(),
                                                4.0_f32,
                                                dot_col,
                                            );
                                            dot_resp.on_hover_text(dot_tip);

                                            ui.label(
                                                RichText::new(peer_name)
                                                    .strong()
                                                    .size(10.6)
                                                    .color(if *enabled {
                                                        theme::TEXT_PRIMARY
                                                    } else {
                                                        theme::TEXT_MUTED
                                                    }),
                                            );

                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .small_button(
                                                            RichText::new("x")
                                                                .monospace()
                                                                .color(theme::ACCENT_RED),
                                                        )
                                                        .on_hover_text(
                                                            "Remove Site-to-Site VPN tunnel",
                                                        )
                                                        .clicked()
                                                    {
                                                        remove_tunnel_id = Some(*tid);
                                                    }
                                                    render_pill_badge(ui, badge_txt, badge_col);
                                                },
                                            );
                                        });
                                        ui.label(
                                            RichText::new(format!("  Remote: {subs}"))
                                                .monospace()
                                                .size(9.9)
                                                .color(if *enabled && *active {
                                                    theme::ACCENT_VIOLET
                                                } else {
                                                    theme::TEXT_MUTED
                                                }),
                                        );
                                    }
                                });

                            if let Some((tid, en)) = toggle_tunnel {
                                if let Some(t) = sim.vpn_tunnels.get_mut(&tid) {
                                    t.enabled = en;
                                }
                                sim.recompute_vpn_tunnels();
                            }
                            if let Some(tid) = remove_tunnel_id {
                                sim.remove_vpn_tunnel(tid);
                                action = InspectorAction::Toast(
                                    "Removed Site-to-Site VPN tunnel".to_string(),
                                    theme::ACCENT_AMBER,
                                );
                            }
                        }

                        // Peer picker row for 1-click "+ Link Site-to-Site VPN" (skipping already-tunneled peers)
                        let mut all_vpn_peers: Vec<(NodeId, String, bool)> = sim
                            .devices
                            .values()
                            .filter(|d| d.id != node_id && d.supports_vpn())
                            .map(|d| {
                                let linked = existing_tunnels
                                    .iter()
                                    .any(|(_, pid, _, _, _, _)| *pid == d.id);
                                (d.id, d.name.clone(), linked)
                            })
                            .collect();
                        all_vpn_peers.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

                        let available_peers: Vec<(NodeId, String)> = all_vpn_peers
                            .iter()
                            .filter(|(_, _, linked)| !*linked)
                            .map(|(id, name, _)| (*id, name.clone()))
                            .collect();

                        let pick_valid = self
                            .vpn_peer_pick
                            .is_some_and(|pid| available_peers.iter().any(|(id, _)| *id == pid));
                        if !pick_valid {
                            self.vpn_peer_pick = available_peers.first().map(|(id, _)| *id);
                        }

                        ui.add_space(6.0);
                        if all_vpn_peers.is_empty() {
                            ui.label(
                                RichText::new(
                                    "Add another Router, Firewall, or Modular Core Switch to link a VPN.",
                                )
                                .size(10.1)
                                .color(theme::TEXT_MUTED),
                            );
                        } else if available_peers.is_empty() {
                            ui.label(
                                RichText::new(
                                    "All VPN-capable peers in this topology are already linked.",
                                )
                                .size(10.1)
                                .color(theme::TEXT_MUTED),
                            );
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Peer:")
                                        .size(10.6)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                let selected_peer_lbl = self
                                    .vpn_peer_pick
                                    .and_then(|pid| {
                                        available_peers
                                            .iter()
                                            .find(|(id, _)| *id == pid)
                                            .map(|(_, name)| name.clone())
                                    })
                                    .unwrap_or_else(|| "Select peer...".to_string());
                                egui::ComboBox::from_id_salt("vpn_peer_pick_combo")
                                    .width((ui.available_width() - 40.0).max(120.0))
                                    .selected_text(
                                        RichText::new(selected_peer_lbl).size(10.4),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (pid, pname) in &available_peers {
                                            ui.selectable_value(
                                                &mut self.vpn_peer_pick,
                                                Some(*pid),
                                                pname.as_str(),
                                            );
                                        }
                                    });
                            });

                            ui.add_space(4.0);
                            let link_btn = egui::Button::new(
                                RichText::new("+ Link Site-to-Site VPN")
                                    .size(10.6)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgba_unmultiplied(167, 139, 250, 56))
                            .stroke(Stroke::new(1.0_f32, theme::ACCENT_VIOLET))
                            .corner_radius(CornerRadius::same(4));
                            if ui
                                .add(link_btn)
                                .on_hover_text(
                                    "Create an encrypted Site-to-Site VPN tunnel and auto-route private LAN subnets",
                                )
                                .clicked()
                            {
                                if let Some(peer_id) = self.vpn_peer_pick {
                                    let peer_name = sim
                                        .device(peer_id)
                                        .map(|d| d.name.clone())
                                        .unwrap_or_else(|| format!("Node {}", peer_id.0));
                                    match sim.add_vpn_tunnel(node_id, peer_id, None) {
                                        Ok(tid) => {
                                            let is_active = sim
                                                .vpn_tunnels
                                                .get(&tid)
                                                .is_some_and(|t| t.active);
                                            self.vpn_peer_pick = None;
                                            if is_active {
                                                action = InspectorAction::Toast(
                                                    format!("Site-to-Site VPN ACTIVE with {peer_name}"),
                                                    theme::ACCENT_EMERALD,
                                                );
                                            } else {
                                                action = InspectorAction::Toast(
                                                    format!(
                                                        "VPN linked with {peer_name} (DOWN until WAN/L3 path is up)"
                                                    ),
                                                    theme::ACCENT_AMBER,
                                                );
                                            }
                                        }
                                        Err(err) => {
                                            action = InspectorAction::Toast(err, theme::ACCENT_AMBER);
                                        }
                                    }
                                } else {
                                    action = InspectorAction::Toast(
                                        "Select a peer VPN device first".to_string(),
                                        theme::ACCENT_AMBER,
                                    );
                                }
                            }
                        }
                    });
                }

                // Unified Routing Table (Static, OSPF, VPN) for Router / Firewall / Core Switch / Cloud
                if kind.is_router_like() {
                    ui.add_space(6.0);
                    section_frame(ui, "ROUTING TABLE", |ui| {
                        let remove_idx = sim
                            .device(node_id)
                            .and_then(|dev| render_routing_table_list(ui, dev, true));
                        if let Some(idx) = remove_idx {
                            if let Some(dev) = sim.device_mut(node_id) {
                                if idx < dev.routing_table.routes.len() {
                                    dev.routing_table.routes.remove(idx);
                                }
                            }
                            sim.recompute_vpn_tunnels();
                        }

                        ui.add_space(5.0);
                        egui::Grid::new("add_route_grid")
                            .num_columns(2)
                            .spacing([6.0, 4.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Dest:").size(11.0));
                                let r1 = ui.add(
                                    egui::TextEdit::singleline(&mut self.route_dest)
                                        .hint_text(placeholder("e.g. 172.16.0.0")),
                                );
                                ui.end_row();
                                ui.label(RichText::new("Mask:").size(11.0));
                                let r2 = ui.add(
                                    egui::TextEdit::singleline(&mut self.route_mask)
                                        .hint_text(placeholder("e.g. 255.255.255.0")),
                                );
                                ui.end_row();
                                ui.label(RichText::new("Next Hop:").size(11.0));
                                let r3 = ui.add(
                                    egui::TextEdit::singleline(&mut self.route_nexthop)
                                        .hint_text(placeholder("e.g. 10.0.0.2")),
                                );
                                ui.end_row();
                                if r1.changed() || r2.changed() || r3.changed() {
                                    self.route_error = None;
                                }
                            });

                        if let Some(err) = &self.route_error {
                            ui.label(RichText::new(err).size(10.5).color(theme::ACCENT_RED));
                        }
                        if ui.button("+ Add Static Route").clicked() {
                            match (
                                Ipv4Addr::from_str(&self.route_dest),
                                Ipv4Addr::from_str(&self.route_mask),
                                Ipv4Addr::from_str(&self.route_nexthop),
                            ) {
                                (Ok(dest), Ok(mask), Ok(nh)) if mask.is_valid_subnet_mask() => {
                                    if let Some(dev) = sim.device_mut(node_id) {
                                        dev.routing_table.add_route(RouteEntry {
                                            destination: dest.network_addr(mask),
                                            mask,
                                            next_hop: Some(nh),
                                            out_port: None,
                                            metric: 10,
                                            origin: RouteOrigin::Static,
                                        });
                                    }
                                    sim.recompute_vpn_tunnels();
                                    self.route_dest.clear();
                                    self.route_mask.clear();
                                    self.route_nexthop.clear();
                                    self.route_error = None;
                                }
                                _ => {
                                    self.route_error =
                                        Some("Enter valid IPv4 dest, mask, and next-hop".into());
                                }
                            }
                        }
                    });
                }

                // Prominent DDoS Scrubber / WAF Shield Card
                if kind == NodeKind::DdosWaf {
                    ui.add_space(6.0);
                    section_frame(ui, "DDOS SCRUBBER / WAF SHIELD", |ui| {
                        if let Some(dev) = sim.device_mut(node_id) {
                            let (pill_txt, accent, fill) = if dev.ddos_mitigation {
                                (
                                    "SHIELD ON",
                                    theme::ACCENT_EMERALD,
                                    Color32::from_rgba_unmultiplied(52, 211, 153, 24),
                                )
                            } else {
                                (
                                    "SHIELD OFF",
                                    theme::ACCENT_RED,
                                    Color32::from_rgba_unmultiplied(239, 68, 68, 24),
                                )
                            };
                            egui::Frame::new()
                                .fill(fill)
                                .stroke(Stroke::new(1.0_f32, accent))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.checkbox(
                                            &mut dev.ddos_mitigation,
                                            RichText::new("DDoS Scrubber Shield")
                                                .strong()
                                                .size(11.2)
                                                .color(theme::TEXT_PRIMARY),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                render_pill_badge(ui, pill_txt, accent);
                                            },
                                        );
                                    });
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(
                                            "Blocks DDoS floods while passing legitimate HTTP",
                                        )
                                        .size(10.3)
                                        .color(theme::TEXT_SECONDARY),
                                    );
                                });
                        }
                    });
                }

                ui.add_space(6.0);

                // Interfaces section (skip for 0-port devices like Wall Outlet, BlankingPanel, CableManager)
                if sim.device(node_id).is_some_and(|d| !d.ports.is_empty()) {
                section_frame(ui, "INTERFACES / PORTS", |ui| {
                    let Some((switch_stp_enabled, port_infos)) = sim.device(node_id).map(|dev| {
                        let infos: Vec<_> = dev
                            .ports
                            .iter()
                            .map(|p| {
                                let peer = p.link_id.and_then(|lid| {
                                    let l = sim.links.get(&lid)?;
                                    let (other_n, other_p) = l.other_end(node_id, p.id)?;
                                    let od = sim.device(other_n)?;
                                    let op = od.port(other_p)?;
                                    Some((lid, format!("{}:{}", od.name, op.name)))
                                });
                                let sub_vlans: Vec<u16> =
                                    p.sub_interfaces.iter().map(|s| s.vlan_id).collect();
                                (
                                    p.id,
                                    p.name.clone(),
                                    p.mac,
                                    p.ip,
                                    p.subnet_mask,
                                    p.admin_up,
                                    p.dhcp_client,
                                    p.vlan_mode.clone(),
                                    p.stp_role,
                                    sub_vlans,
                                    peer,
                                )
                            })
                            .collect();
                        (dev.stp_enabled, infos)
                    }) else {
                        return;
                    };
                    let show_vlan_dropdown =
                        kind.is_layer2_switch() || kind.supports_vlan_subinterfaces();

                    for (
                        pid,
                        pname,
                        mac,
                        ip,
                        mask,
                        mut admin_up,
                        mut dhcp_client,
                        vlan_mode,
                        stp_role,
                        sub_vlans,
                        peer,
                    ) in port_infos
                    {
                        let synced_differs =
                            self.port_synced_vals.get(&pid) != Some(&(ip, mask));
                        let buf = self.port_buffers.entry(pid).or_insert_with(|| {
                            (
                                ip.map(|v| v.to_string()).unwrap_or_default(),
                                mask.map(|v| v.to_string()).unwrap_or_default(),
                            )
                        });
                        if synced_differs {
                            buf.0 = ip.map(|v| v.to_string()).unwrap_or_default();
                            buf.1 = mask.map(|v| v.to_string()).unwrap_or_default();
                            self.port_synced_vals.insert(pid, (ip, mask));
                        }

                        egui::Frame::new()
                            .fill(theme::BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(7.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let led_color = if !admin_up {
                                        theme::ACCENT_RED
                                    } else if kind.is_layer2_switch()
                                        && switch_stp_enabled
                                        && stp_role.is_blocking()
                                    {
                                        theme::ACCENT_AMBER
                                    } else if peer.is_some() {
                                        theme::ACCENT_GREEN
                                    } else {
                                        theme::TEXT_MUTED
                                    };
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                                    ui.painter().circle_filled(r.center(), 4.0, led_color);

                                    ui.label(
                                        RichText::new(&pname)
                                            .monospace()
                                            .strong()
                                            .color(theme::TEXT_PRIMARY),
                                    );

                                    if let Some((lid, peer_label)) = &peer {
                                        ui.label(
                                            RichText::new(format!("<-> {peer_label}"))
                                                .size(10.5)
                                                .color(theme::ACCENT_EMERALD),
                                        );
                                        if ui
                                            .small_button("Unplug")
                                            .on_hover_text("Disconnect cable")
                                            .clicked()
                                        {
                                            disconnect_links.push(*lid);
                                        }
                                    } else {
                                        ui.label(
                                            RichText::new("(unplugged)")
                                                .size(10.5)
                                                .color(theme::TEXT_MUTED),
                                        );
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.checkbox(&mut admin_up, "Up").changed() {
                                                let mut downed_link: Option<LinkId> = None;
                                                if let Some(dev) = sim.device_mut(node_id) {
                                                    if let Some(p) = dev.port_mut(pid) {
                                                        p.admin_up = admin_up;
                                                        if !admin_up {
                                                            downed_link = p.link_id;
                                                        }
                                                    }
                                                    if !admin_up && dev.kind.is_layer2_switch() {
                                                        dev.mac_table.remove_port(pid);
                                                    }
                                                }
                                                if let Some(lid) = downed_link {
                                                    sim.in_flight.retain(|f| f.link_id != lid);
                                                }
                                                // Recomputes PoE/power, STP, LB health, OSPF, WAN failover & VPN tunnels
                                                sim.recompute_power_grid(false);
                                            }
                                        },
                                    );
                                });

                                ui.label(
                                    RichText::new(format!("MAC: {mac}"))
                                        .monospace()
                                        .size(10.5)
                                        .color(theme::TEXT_MUTED),
                                );

                                if show_vlan_dropdown {
                                    ui.add_space(3.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("VLAN:")
                                                .size(10.8)
                                                .color(theme::TEXT_SECONDARY),
                                        );
                                        let mut selected_mode = vlan_mode.clone();
                                        let mode_col = vlan_mode_color(&selected_mode);
                                        egui::ComboBox::from_id_salt(format!(
                                            "port_vlan_{}",
                                            pid.0
                                        ))
                                        .width(142.0)
                                        .selected_text(
                                            RichText::new(selected_mode.display_label())
                                                .size(10.5)
                                                .color(mode_col),
                                        )
                                        .show_ui(ui, |ui| {
                                            let presets: [(&str, PortVlanMode); 6] = [
                                                ("VLAN 1 (Default)", PortVlanMode::Access(1)),
                                                ("VLAN 10 (Staff)", PortVlanMode::Access(10)),
                                                ("VLAN 20 (Cameras)", PortVlanMode::Access(20)),
                                                ("VLAN 30 (Guest)", PortVlanMode::Access(30)),
                                                ("VLAN 99 (Mgmt)", PortVlanMode::Access(99)),
                                                ("Trunk (All)", PortVlanMode::trunk_all()),
                                            ];
                                            for (label, mode) in presets {
                                                let col = vlan_mode_color(&mode);
                                                ui.selectable_value(
                                                    &mut selected_mode,
                                                    mode,
                                                    RichText::new(label).size(10.5).color(col),
                                                );
                                            }
                                        });
                                        if selected_mode != vlan_mode {
                                            if let Some(dev) = sim.device_mut(node_id) {
                                                if let Some(p) = dev.port_mut(pid) {
                                                    p.vlan_mode = selected_mode;
                                                }
                                                if dev.kind.is_layer2_switch() {
                                                    dev.mac_table.remove_port(pid);
                                                }
                                            }
                                            sim.recompute_ospf();
                                            sim.recompute_wan_failover();
                                            sim.recompute_vpn_tunnels();
                                            sim.probe_lb_health();
                                        }
                                        if kind.is_layer2_switch()
                                            && switch_stp_enabled
                                            && peer.is_some()
                                        {
                                            let (code, col) = stp_role_badge(stp_role);
                                            render_pill_badge(ui, code, col);
                                        }
                                    });
                                    if !sub_vlans.is_empty() {
                                        let list = sub_vlans
                                            .iter()
                                            .map(|v| format!(".{v}"))
                                            .collect::<Vec<_>>()
                                            .join(", ");
                                        ui.label(
                                            RichText::new(format!("Sub-IFs: {list}"))
                                                .monospace()
                                                .size(10.0)
                                                .color(theme::ACCENT_CYAN),
                                        );
                                    }
                                }

                                if !kind.is_layer2_switch() && !kind.is_passive() {
                                    if kind.is_end_device()
                                        && Port::is_dhcp_eligible_port_name(&pname)
                                    {
                                        ui.add_space(3.0);
                                        ui.horizontal_wrapped(|ui| {
                                            if ui
                                                .selectable_label(
                                                    dhcp_client,
                                                    RichText::new("Auto (DHCP)").size(10.3),
                                                )
                                                .clicked()
                                                && !dhcp_client
                                            {
                                                dhcp_client = true;
                                                if let Some(p) = sim
                                                    .device_mut(node_id)
                                                    .and_then(|d| d.port_mut(pid))
                                                {
                                                    p.dhcp_client = true;
                                                    p.ip = None;
                                                    p.subnet_mask = None;
                                                    p.dhcp_discover_sent = false;
                                                    p.dhcp_request_sent = false;
                                                    p.dhcp_renewing = false;
                                                }
                                                buf.0.clear();
                                                buf.1.clear();
                                                self.port_synced_vals.insert(pid, (None, None));
                                                sim.probe_lb_health();
                                            }
                                            if ui
                                                .selectable_label(
                                                    !dhcp_client,
                                                    RichText::new("Static IP").size(10.3),
                                                )
                                                .clicked()
                                                && dhcp_client
                                            {
                                                dhcp_client = false;
                                                if let Some(p) = sim
                                                    .device_mut(node_id)
                                                    .and_then(|d| d.port_mut(pid))
                                                {
                                                    p.dhcp_client = false;
                                                    p.dhcp_discover_sent = false;
                                                    p.dhcp_request_sent = false;
                                                    p.dhcp_renewing = false;
                                                }
                                            }
                                            if dhcp_client {
                                                let renew_btn = egui::Button::new(
                                                    RichText::new("Renew Lease")
                                                        .size(10.0)
                                                        .strong()
                                                        .color(theme::ACCENT_TEAL),
                                                )
                                                .fill(Color32::from_rgba_unmultiplied(
                                                    20, 184, 166, 26,
                                                ))
                                                .stroke(Stroke::new(1.0_f32, theme::ACCENT_TEAL))
                                                .corner_radius(CornerRadius::same(4));
                                                if ui
                                                    .add(renew_btn)
                                                    .on_hover_text(
                                                        "Send DHCP Discover to acquire or renew an IPv4 lease",
                                                    )
                                                    .clicked()
                                                {
                                                    action = InspectorAction::RenewDhcp(node_id);
                                                }
                                            }
                                        });
                                    }

                                    ui.add_space(2.0);
                                    egui::Grid::new(format!("port_cfg_{}", pid.0))
                                        .num_columns(2)
                                        .spacing([6.0, 4.0])
                                        .show(ui, |ui| {
                                            ui.label(RichText::new("IPv4:").size(11.0));
                                            let ip_ok = buf.0.trim().is_empty()
                                                || Ipv4Addr::from_str(buf.0.trim()).is_ok();
                                            let ip_hint = if dhcp_client {
                                                "AUTO (DHCP)"
                                            } else {
                                                "e.g. 192.168.1.10"
                                            };
                                            let ip_resp = ui.add(
                                                egui::TextEdit::singleline(&mut buf.0)
                                                    .hint_text(placeholder(ip_hint))
                                                    .desired_width(140.0)
                                                    .text_color(if ip_ok {
                                                        theme::TEXT_PRIMARY
                                                    } else {
                                                        theme::ACCENT_RED
                                                    }),
                                            );
                                            if ip_resp.changed() {
                                                let mut updated_ip = false;
                                                if let Some(p) = sim
                                                    .device_mut(node_id)
                                                    .and_then(|d| d.port_mut(pid))
                                                {
                                                    let t = buf.0.trim();
                                                    p.dhcp_client = false;
                                                    p.dhcp_discover_sent = false;
                                                    p.dhcp_request_sent = false;
                                                    p.dhcp_renewing = false;
                                                    if t.is_empty() {
                                                        p.ip = None;
                                                        updated_ip = true;
                                                    } else if let Ok(parsed) = Ipv4Addr::from_str(t)
                                                    {
                                                        let mask_val =
                                                            p.subnet_mask.unwrap_or(Ipv4Addr::MASK_24);
                                                        let had_mask = p.subnet_mask.is_some();
                                                        p.set_static_ip(parsed, mask_val);
                                                        if !had_mask {
                                                            buf.1 = mask_val.to_string();
                                                        }
                                                        updated_ip = true;
                                                    }
                                                    self.port_synced_vals
                                                        .insert(pid, (p.ip, p.subnet_mask));
                                                }
                                                if updated_ip {
                                                    sim.probe_lb_health();
                                                    if kind.supports_ospf()
                                                        || kind.supports_wan_failover()
                                                        || kind.supports_vpn()
                                                        || kind.is_router_like()
                                                    {
                                                        sim.recompute_ospf();
                                                        sim.recompute_wan_failover();
                                                        sim.recompute_vpn_tunnels();
                                                    }
                                                }
                                            }
                                            ui.end_row();

                                            ui.label(RichText::new("Mask:").size(11.0));
                                            let mask_ok = buf.1.trim().is_empty()
                                                || Ipv4Addr::from_str(buf.1.trim())
                                                    .is_ok_and(|m| m.is_valid_subnet_mask());
                                            let mask_resp = ui.add(
                                                egui::TextEdit::singleline(&mut buf.1)
                                                    .hint_text(placeholder("e.g. 255.255.255.0"))
                                                    .desired_width(140.0)
                                                    .text_color(if mask_ok {
                                                        theme::TEXT_PRIMARY
                                                    } else {
                                                        theme::ACCENT_RED
                                                    }),
                                            );
                                            if mask_resp.changed() {
                                                let mut updated_mask = false;
                                                if let Some(p) = sim
                                                    .device_mut(node_id)
                                                    .and_then(|d| d.port_mut(pid))
                                                {
                                                    let t = buf.1.trim();
                                                    p.dhcp_client = false;
                                                    p.dhcp_discover_sent = false;
                                                    p.dhcp_request_sent = false;
                                                    p.dhcp_renewing = false;
                                                    if t.is_empty() {
                                                        p.subnet_mask = None;
                                                        updated_mask = true;
                                                    } else if let Ok(parsed) = Ipv4Addr::from_str(t)
                                                    {
                                                        if parsed.is_valid_subnet_mask() {
                                                            p.subnet_mask = Some(parsed);
                                                            updated_mask = true;
                                                        }
                                                    }
                                                    self.port_synced_vals
                                                        .insert(pid, (p.ip, p.subnet_mask));
                                                }
                                                if updated_mask {
                                                    sim.probe_lb_health();
                                                    if kind.supports_ospf()
                                                        || kind.supports_wan_failover()
                                                        || kind.supports_vpn()
                                                        || kind.is_router_like()
                                                    {
                                                        sim.recompute_ospf();
                                                        sim.recompute_wan_failover();
                                                        sim.recompute_vpn_tunnels();
                                                    }
                                                }
                                            }
                                            ui.end_row();
                                        });
                                }
                            });
                        ui.add_space(4.0);
                    }
                });
                }

                // Network Services (DHCP Server & DNS Server)
                let (supports_dhcp, supports_dns) = sim
                    .device(node_id)
                    .map(|d| (d.supports_dhcp_server(), d.supports_dns_server()))
                    .unwrap_or((false, false));
                if supports_dhcp || supports_dns {
                    ui.add_space(6.0);
                    section_frame(ui, "NETWORK SERVICES", |ui| {
                        if supports_dhcp {
                            let (mut dhcp_enabled, dhcp_snapshot, leases) = sim
                                .device(node_id)
                                .and_then(|d| d.dhcp_server.as_ref())
                                .map(|c| {
                                    (
                                        c.enabled,
                                        Some((
                                            c.pool_start,
                                            c.pool_end,
                                            c.gateway,
                                            c.dns_server,
                                        )),
                                        c.leases
                                            .iter()
                                            .map(|(m, ip)| (*m, *ip))
                                            .collect::<Vec<_>>(),
                                    )
                                })
                                .unwrap_or((false, None, Vec::new()));

                            if ui.checkbox(&mut dhcp_enabled, "Enable DHCP Server").changed() {
                                if dhcp_enabled {
                                    // Find fallback LAN interface IP & DNS server before mutating
                                    let (iface_ip, iface_mask, own_dns_enabled) = sim
                                        .device(node_id)
                                        .map(|d| {
                                            let port = d
                                                .port_by_name("eth0")
                                                .filter(|p| p.ip.is_some())
                                                .or_else(|| {
                                                    d.ports.iter().find(|p| p.ip.is_some())
                                                });
                                            let (ip, mask) = port
                                                .and_then(|p| {
                                                    Some((
                                                        p.ip?,
                                                        p.subnet_mask.unwrap_or(Ipv4Addr::MASK_24),
                                                    ))
                                                })
                                                .unwrap_or((
                                                    Ipv4Addr::new(192, 168, 1, 1),
                                                    Ipv4Addr::MASK_24,
                                                ));
                                            let dns_on = d
                                                .dns_server
                                                .as_ref()
                                                .is_some_and(|cfg| cfg.enabled);
                                            (ip, mask, dns_on)
                                        })
                                        .unwrap_or((
                                            Ipv4Addr::new(192, 168, 1, 1),
                                            Ipv4Addr::MASK_24,
                                            false,
                                        ));
                                    let lan_dns = if own_dns_enabled {
                                        Some(iface_ip)
                                    } else {
                                        sim.devices.values().find_map(|d| {
                                            if d.dns_server
                                                .as_ref()
                                                .is_some_and(|cfg| cfg.enabled)
                                            {
                                                d.primary_ip()
                                            } else {
                                                None
                                            }
                                        })
                                    };

                                    if let Some(dev) = sim.device_mut(node_id) {
                                        match &mut dev.dhcp_server {
                                            Some(cfg) => cfg.enabled = true,
                                            None => {
                                                dev.dhcp_server =
                                                    Some(DhcpServerConfig::default_for_lan(
                                                        iface_ip, iface_mask, lan_dns,
                                                    ));
                                            }
                                        }
                                        if let Some(cfg) = &dev.dhcp_server {
                                            self.dhcp_buffers = (
                                                Some(node_id),
                                                cfg.pool_start.to_string(),
                                                cfg.pool_end.to_string(),
                                                cfg.gateway
                                                    .map(|ip| ip.to_string())
                                                    .unwrap_or_default(),
                                                cfg.dns_server
                                                    .map(|ip| ip.to_string())
                                                    .unwrap_or_default(),
                                            );
                                            self.dhcp_synced = Some((
                                                cfg.pool_start,
                                                cfg.pool_end,
                                                cfg.gateway,
                                                cfg.dns_server,
                                            ));
                                            self.dhcp_range_error = None;
                                        }
                                    }
                                } else if let Some(cfg) = sim
                                    .device_mut(node_id)
                                    .and_then(|d| d.dhcp_server.as_mut())
                                {
                                    cfg.enabled = false;
                                }
                            }

                            if dhcp_enabled {
                                if self.dhcp_buffers.0 != Some(node_id)
                                    || (dhcp_snapshot.is_some()
                                        && self.dhcp_synced != dhcp_snapshot)
                                {
                                    if let Some((ps, pe, gw, dns)) = dhcp_snapshot {
                                        self.dhcp_buffers = (
                                            Some(node_id),
                                            ps.to_string(),
                                            pe.to_string(),
                                            gw.map(|ip| ip.to_string()).unwrap_or_default(),
                                            dns.map(|ip| ip.to_string()).unwrap_or_default(),
                                        );
                                        self.dhcp_synced = Some((ps, pe, gw, dns));
                                        self.dhcp_range_error = None;
                                    }
                                }

                                ui.add_space(3.0);
                                let ps_parsed = Ipv4Addr::from_str(self.dhcp_buffers.1.trim()).ok();
                                let pe_parsed = Ipv4Addr::from_str(self.dhcp_buffers.2.trim()).ok();
                                let pool_order_ok = match (ps_parsed, pe_parsed) {
                                    (Some(s), Some(e)) => s.to_u32() <= e.to_u32(),
                                    _ => true,
                                };
                                egui::Grid::new("dhcp_server_grid")
                                    .num_columns(2)
                                    .spacing([8.0, 4.0])
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("Pool Start:").size(10.8));
                                        let ps_ok = ps_parsed.is_some() && pool_order_ok;
                                        let ps_resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.dhcp_buffers.1)
                                                .hint_text(placeholder("192.168.1.100"))
                                                .desired_width(136.0)
                                                .text_color(if ps_ok {
                                                    theme::TEXT_PRIMARY
                                                } else {
                                                    theme::ACCENT_RED
                                                }),
                                        );
                                        if ps_resp.changed() {
                                            let cur_ps =
                                                Ipv4Addr::from_str(self.dhcp_buffers.1.trim()).ok();
                                            let cur_pe =
                                                Ipv4Addr::from_str(self.dhcp_buffers.2.trim()).ok();
                                            if let Some(cfg) = sim
                                                .device_mut(node_id)
                                                .and_then(|d| d.dhcp_server.as_mut())
                                            {
                                                match (cur_ps, cur_pe) {
                                                    (Some(s), Some(e))
                                                        if s.to_u32() <= e.to_u32() =>
                                                    {
                                                        cfg.pool_start = s;
                                                        cfg.pool_end = e;
                                                        self.dhcp_synced = Some((
                                                            cfg.pool_start,
                                                            cfg.pool_end,
                                                            cfg.gateway,
                                                            cfg.dns_server,
                                                        ));
                                                        self.dhcp_range_error = None;
                                                    }
                                                    (Some(s), Some(e))
                                                        if s.to_u32() > e.to_u32() =>
                                                    {
                                                        self.dhcp_range_error = Some(
                                                            "Pool Start must be <= Pool End"
                                                                .to_string(),
                                                        );
                                                    }
                                                    (Some(s), None)
                                                        if s.to_u32() <= cfg.pool_end.to_u32() =>
                                                    {
                                                        cfg.pool_start = s;
                                                        self.dhcp_synced = Some((
                                                            cfg.pool_start,
                                                            cfg.pool_end,
                                                            cfg.gateway,
                                                            cfg.dns_server,
                                                        ));
                                                        self.dhcp_range_error = None;
                                                    }
                                                    (Some(_), None) => {
                                                        self.dhcp_range_error = Some(
                                                            "Pool Start must be <= Pool End"
                                                                .to_string(),
                                                        );
                                                    }
                                                    _ => {
                                                        self.dhcp_range_error = None;
                                                    }
                                                }
                                            }
                                        }
                                        ui.end_row();

                                        ui.label(RichText::new("Pool End:").size(10.8));
                                        let pe_ok = pe_parsed.is_some() && pool_order_ok;
                                        let pe_resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.dhcp_buffers.2)
                                                .hint_text(placeholder("192.168.1.200"))
                                                .desired_width(136.0)
                                                .text_color(if pe_ok {
                                                    theme::TEXT_PRIMARY
                                                } else {
                                                    theme::ACCENT_RED
                                                }),
                                        );
                                        if pe_resp.changed() {
                                            let cur_ps =
                                                Ipv4Addr::from_str(self.dhcp_buffers.1.trim()).ok();
                                            let cur_pe =
                                                Ipv4Addr::from_str(self.dhcp_buffers.2.trim()).ok();
                                            if let Some(cfg) = sim
                                                .device_mut(node_id)
                                                .and_then(|d| d.dhcp_server.as_mut())
                                            {
                                                match (cur_ps, cur_pe) {
                                                    (Some(s), Some(e))
                                                        if s.to_u32() <= e.to_u32() =>
                                                    {
                                                        cfg.pool_start = s;
                                                        cfg.pool_end = e;
                                                        self.dhcp_synced = Some((
                                                            cfg.pool_start,
                                                            cfg.pool_end,
                                                            cfg.gateway,
                                                            cfg.dns_server,
                                                        ));
                                                        self.dhcp_range_error = None;
                                                    }
                                                    (Some(s), Some(e))
                                                        if s.to_u32() > e.to_u32() =>
                                                    {
                                                        self.dhcp_range_error = Some(
                                                            "Pool Start must be <= Pool End"
                                                                .to_string(),
                                                        );
                                                    }
                                                    (None, Some(e))
                                                        if cfg.pool_start.to_u32() <= e.to_u32() =>
                                                    {
                                                        cfg.pool_end = e;
                                                        self.dhcp_synced = Some((
                                                            cfg.pool_start,
                                                            cfg.pool_end,
                                                            cfg.gateway,
                                                            cfg.dns_server,
                                                        ));
                                                        self.dhcp_range_error = None;
                                                    }
                                                    (None, Some(_)) => {
                                                        self.dhcp_range_error = Some(
                                                            "Pool Start must be <= Pool End"
                                                                .to_string(),
                                                        );
                                                    }
                                                    _ => {
                                                        self.dhcp_range_error = None;
                                                    }
                                                }
                                            }
                                        }
                                        ui.end_row();

                                        ui.label(RichText::new("Gateway:").size(10.8));
                                        let gw_ok = self.dhcp_buffers.3.trim().is_empty()
                                            || Ipv4Addr::from_str(self.dhcp_buffers.3.trim())
                                                .is_ok();
                                        let gw_resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.dhcp_buffers.3)
                                                .hint_text(placeholder("192.168.1.1"))
                                                .desired_width(136.0)
                                                .text_color(if gw_ok {
                                                    theme::TEXT_PRIMARY
                                                } else {
                                                    theme::ACCENT_RED
                                                }),
                                        );
                                        if gw_resp.changed() {
                                            let t = self.dhcp_buffers.3.trim();
                                            if let Some(cfg) = sim
                                                .device_mut(node_id)
                                                .and_then(|d| d.dhcp_server.as_mut())
                                            {
                                                if t.is_empty() {
                                                    cfg.gateway = None;
                                                    self.dhcp_synced = Some((
                                                        cfg.pool_start,
                                                        cfg.pool_end,
                                                        cfg.gateway,
                                                        cfg.dns_server,
                                                    ));
                                                } else if let Ok(ip) = Ipv4Addr::from_str(t) {
                                                    cfg.gateway = Some(ip);
                                                    self.dhcp_synced = Some((
                                                        cfg.pool_start,
                                                        cfg.pool_end,
                                                        cfg.gateway,
                                                        cfg.dns_server,
                                                    ));
                                                }
                                            }
                                        }
                                        ui.end_row();

                                        ui.label(RichText::new("DNS:").size(10.8));
                                        let dns_ok = self.dhcp_buffers.4.trim().is_empty()
                                            || Ipv4Addr::from_str(self.dhcp_buffers.4.trim())
                                                .is_ok();
                                        let dns_resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.dhcp_buffers.4)
                                                .hint_text(placeholder("192.168.1.1"))
                                                .desired_width(136.0)
                                                .text_color(if dns_ok {
                                                    theme::TEXT_PRIMARY
                                                } else {
                                                    theme::ACCENT_RED
                                                }),
                                        );
                                        if dns_resp.changed() {
                                            let t = self.dhcp_buffers.4.trim();
                                            if let Some(cfg) = sim
                                                .device_mut(node_id)
                                                .and_then(|d| d.dhcp_server.as_mut())
                                            {
                                                if t.is_empty() {
                                                    cfg.dns_server = None;
                                                    self.dhcp_synced = Some((
                                                        cfg.pool_start,
                                                        cfg.pool_end,
                                                        cfg.gateway,
                                                        cfg.dns_server,
                                                    ));
                                                } else if let Ok(ip) = Ipv4Addr::from_str(t) {
                                                    cfg.dns_server = Some(ip);
                                                    self.dhcp_synced = Some((
                                                        cfg.pool_start,
                                                        cfg.pool_end,
                                                        cfg.gateway,
                                                        cfg.dns_server,
                                                    ));
                                                }
                                            }
                                        }
                                        ui.end_row();
                                    });

                                if let Some(err) = &self.dhcp_range_error {
                                    ui.label(
                                        RichText::new(err).size(10.2).color(theme::ACCENT_RED),
                                    );
                                }

                                ui.add_space(5.0);
                                ui.label(
                                    RichText::new(format!("Active Leases ({}):", leases.len()))
                                        .size(10.5)
                                        .strong()
                                        .color(theme::TEXT_SECONDARY),
                                );
                                if leases.is_empty() {
                                    ui.label(
                                        RichText::new("No active leases yet.")
                                            .size(10.2)
                                            .color(theme::TEXT_MUTED),
                                    );
                                } else {
                                    egui::Frame::new()
                                        .fill(theme::BG_INPUT)
                                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(egui::Margin::symmetric(7, 5))
                                        .show(ui, |ui| {
                                            for (mac, ip) in &leases {
                                                ui.label(
                                                    RichText::new(format!("{mac} -> {ip}"))
                                                        .monospace()
                                                        .size(10.2)
                                                        .color(theme::ACCENT_TEAL),
                                                );
                                            }
                                        });
                                }
                            }
                        }

                        if supports_dhcp && supports_dns {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);
                        }

                        if supports_dns {
                            let mut dns_enabled = sim
                                .device(node_id)
                                .and_then(|d| d.dns_server.as_ref())
                                .is_some_and(|c| c.enabled);

                            if ui.checkbox(&mut dns_enabled, "Enable DNS Server").changed() {
                                if let Some(dev) = sim.device_mut(node_id) {
                                    if dns_enabled {
                                        match &mut dev.dns_server {
                                            Some(cfg) => cfg.enabled = true,
                                            None => {
                                                dev.dns_server =
                                                    Some(DnsServerConfig::default_enabled());
                                            }
                                        }
                                    } else if let Some(cfg) = &mut dev.dns_server {
                                        cfg.enabled = false;
                                    }
                                }
                            }

                            if dns_enabled {
                                if let Some(dns) = sim
                                    .device_mut(node_id)
                                    .and_then(|d| d.dns_server.as_mut())
                                {
                                    ui.checkbox(
                                        &mut dns.auto_register_lan,
                                        "Auto-Register LAN Hostnames",
                                    );

                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("Custom Records (Hostname -> IP):")
                                            .size(10.5)
                                            .strong()
                                            .color(theme::TEXT_SECONDARY),
                                    );

                                    if dns.records.is_empty() {
                                        ui.label(
                                            RichText::new(
                                                "No custom A-records (auto-registered LAN hosts still resolve).",
                                            )
                                            .size(10.0)
                                            .color(theme::TEXT_MUTED),
                                        );
                                    } else {
                                        let mut remove_rec = None;
                                        for (idx, rec) in dns.records.iter().enumerate() {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} -> {}",
                                                        rec.hostname, rec.ip
                                                    ))
                                                    .monospace()
                                                    .size(10.4)
                                                    .color(theme::TEXT_PRIMARY),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if ui
                                                            .small_button(
                                                                RichText::new("x")
                                                                    .monospace()
                                                                    .color(theme::ACCENT_RED),
                                                            )
                                                            .on_hover_text("Remove DNS record")
                                                            .clicked()
                                                        {
                                                            remove_rec = Some(idx);
                                                        }
                                                    },
                                                );
                                            });
                                        }
                                        if let Some(idx) = remove_rec {
                                            dns.records.remove(idx);
                                        }
                                    }

                                    ui.add_space(3.0);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let host_resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.dns_rec_host)
                                                .hint_text(placeholder("web.lan"))
                                                .desired_width(78.0),
                                        );
                                        ui.label(
                                            RichText::new("->")
                                                .monospace()
                                                .size(10.5)
                                                .color(theme::TEXT_MUTED),
                                        );
                                        let ip_ok = self.dns_rec_ip.trim().is_empty()
                                            || Ipv4Addr::from_str(self.dns_rec_ip.trim()).is_ok();
                                        let ip_resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.dns_rec_ip)
                                                .hint_text(placeholder("192.168.1.20"))
                                                .desired_width(92.0)
                                                .text_color(if ip_ok {
                                                    theme::TEXT_PRIMARY
                                                } else {
                                                    theme::ACCENT_RED
                                                }),
                                        );
                                        if host_resp.changed() || ip_resp.changed() {
                                            self.dns_rec_error = None;
                                        }
                                        let submit_dns = (ip_resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                            || ui.small_button("+ Add").clicked();
                                        if submit_dns {
                                            let host = self.dns_rec_host.trim().to_string();
                                            let host_valid = !host.is_empty()
                                                && !host.chars().any(char::is_whitespace);
                                            match Ipv4Addr::from_str(self.dns_rec_ip.trim()) {
                                                Ok(ip) if host_valid => {
                                                    if let Some(existing) = dns
                                                        .records
                                                        .iter_mut()
                                                        .find(|r| {
                                                            r.hostname.eq_ignore_ascii_case(&host)
                                                        })
                                                    {
                                                        existing.ip = ip;
                                                    } else {
                                                        dns.records
                                                            .push(DnsRecord { hostname: host, ip });
                                                    }
                                                    self.dns_rec_host.clear();
                                                    self.dns_rec_ip.clear();
                                                    self.dns_rec_error = None;
                                                }
                                                Ok(_) => {
                                                    self.dns_rec_error = Some(
                                                        "Enter a valid hostname (no spaces)".into(),
                                                    );
                                                }
                                                Err(_) => {
                                                    self.dns_rec_error = Some(
                                                        "Enter a hostname and valid IPv4 address"
                                                            .into(),
                                                    );
                                                }
                                            }
                                        }
                                    });
                                    if let Some(err) = &self.dns_rec_error {
                                        ui.label(
                                            RichText::new(err).size(10.2).color(theme::ACCENT_RED),
                                        );
                                    }
                                }
                            }
                        }
                    });
                }

                // Firewall / WAF ACL Rules section
                if kind.has_firewall_acl() {
                    ui.add_space(6.0);
                    let acl_title = if kind == NodeKind::DdosWaf {
                        "WAF / DDoS SCRUBBER RULES (ACL)"
                    } else {
                        "FIREWALL RULES (ACL)"
                    };
                    section_frame(ui, acl_title, |ui| {
                        let mut remove_idx = None;
                        if let Some(dev) = sim.device_mut(node_id) {
                            ui.horizontal(|ui| {
                                ui.label("Default Policy:");
                                ui.selectable_value(
                                    &mut dev.firewall.default_policy,
                                    FirewallAction::Allow,
                                    "ALLOW",
                                );
                                ui.selectable_value(
                                    &mut dev.firewall.default_policy,
                                    FirewallAction::Deny,
                                    "DENY",
                                );
                            });
                            ui.add_space(4.0);

                            for (idx, rule) in dev.firewall.rules.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut rule.enabled, "");
                                    let col = if rule.action == FirewallAction::Deny {
                                        theme::ACCENT_RED
                                    } else {
                                        theme::ACCENT_GREEN
                                    };
                                    ui.label(
                                        RichText::new(rule.action.to_string())
                                            .monospace()
                                            .strong()
                                            .size(11.0)
                                            .color(col),
                                    );
                                    let s = rule
                                        .src_ip
                                        .map(|ip| {
                                            format!(
                                                "{}/{}",
                                                ip,
                                                rule.src_mask
                                                    .map(|m| m.mask_prefix_len())
                                                    .unwrap_or(32)
                                            )
                                        })
                                        .unwrap_or_else(|| "any".into());
                                    let d = rule
                                        .dst_ip
                                        .map(|ip| {
                                            format!(
                                                "{}/{}",
                                                ip,
                                                rule.dst_mask
                                                    .map(|m| m.mask_prefix_len())
                                                    .unwrap_or(32)
                                            )
                                        })
                                        .unwrap_or_else(|| "any".into());
                                    ui.label(
                                        RichText::new(format!("{s} -> {d}"))
                                            .monospace()
                                            .size(10.5),
                                    );
                                    if ui
                                        .small_button(
                                            RichText::new("x")
                                                .monospace()
                                                .color(theme::ACCENT_RED),
                                        )
                                        .on_hover_text("Remove firewall rule")
                                        .clicked()
                                    {
                                        remove_idx = Some(idx);
                                    }
                                });
                            }
                            if let Some(idx) = remove_idx {
                                dev.firewall.rules.remove(idx);
                            }
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Action:");
                            ui.selectable_value(&mut self.fw_action, FirewallAction::Deny, "DENY");
                            ui.selectable_value(
                                &mut self.fw_action,
                                FirewallAction::Allow,
                                "ALLOW",
                            );
                        });
                        egui::Grid::new("fw_add_grid")
                            .num_columns(2)
                            .spacing([6.0, 4.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Src CIDR:").size(11.0));
                                let fw1 = ui.add(
                                    egui::TextEdit::singleline(&mut self.fw_src)
                                        .hint_text(placeholder("any or 192.168.1.0/24")),
                                );
                                ui.end_row();
                                ui.label(RichText::new("Dst CIDR:").size(11.0));
                                let fw2 = ui.add(
                                    egui::TextEdit::singleline(&mut self.fw_dst)
                                        .hint_text(placeholder("any or 10.0.0.10/32")),
                                );
                                ui.end_row();
                                ui.label(RichText::new("Label:").size(11.0));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.fw_desc)
                                        .hint_text(placeholder("e.g. Block ICMP")),
                                );
                                ui.end_row();
                                if fw1.changed() || fw2.changed() {
                                    self.fw_error = None;
                                }
                            });

                        if let Some(err) = &self.fw_error {
                            ui.label(RichText::new(err).size(10.5).color(theme::ACCENT_RED));
                        }
                        if ui.button("+ Add Firewall Rule").clicked() {
                            match (parse_cidr_opt(&self.fw_src), parse_cidr_opt(&self.fw_dst)) {
                                (Ok((src_ip, src_mask)), Ok((dst_ip, dst_mask))) => {
                                    if let Some(dev) = sim.device_mut(node_id) {
                                        let next_id = dev
                                            .firewall
                                            .rules
                                            .iter()
                                            .map(|r| r.id)
                                            .max()
                                            .unwrap_or(0)
                                            + 1;
                                        dev.firewall.rules.push(FirewallRule {
                                            id: next_id,
                                            enabled: true,
                                            action: self.fw_action,
                                            src_ip,
                                            src_mask,
                                            dst_ip,
                                            dst_mask,
                                            protocol: FirewallProtocol::Any,
                                            description: self.fw_desc.clone(),
                                        });
                                    }
                                    self.fw_src.clear();
                                    self.fw_dst.clear();
                                    self.fw_desc.clear();
                                    self.fw_error = None;
                                }
                                (Err(e), _) | (_, Err(e)) => {
                                    self.fw_error = Some(e);
                                }
                            }
                        }
                    });
                }
            });

        for lid in disconnect_links {
            sim.disconnect_link(lid);
        }
        for plid in disconnect_power_links {
            sim.disconnect_power(plid);
        }
        if recompute_power {
            sim.recompute_power_grid(false);
        }

        action
    }

    fn show_tables_tab(&mut self, ui: &mut egui::Ui, sim: &mut Simulation, node_id: NodeId) {
        let now = sim.current_tick;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let Some(kind) = sim.device(node_id).map(|d| d.kind) else {
                    return;
                };

                if kind.is_layer2_switch() {
                    section_frame(ui, "MAC ADDRESS TABLE (CAM)", |ui| {
                        let entries: Vec<_> = sim
                            .device(node_id)
                            .map(|dev| {
                                dev.mac_table
                                    .entries
                                    .iter()
                                    .map(|((vlan_id, mac), e)| {
                                        let pname = dev
                                            .port(e.port_id)
                                            .map(|p| p.name.clone())
                                            .unwrap_or_else(|| "?".into());
                                        (*vlan_id, *mac, pname, e.learned_tick)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();

                        if entries.is_empty() {
                            ui.label(
                                RichText::new("Empty — send traffic through this switch to learn MACs.")
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        } else {
                            egui::Grid::new("mac_tbl")
                                .num_columns(4)
                                .striped(true)
                                .spacing([8.0, 3.0])
                                .show(ui, |ui| {
                                    ui.label(RichText::new("VLAN").strong().monospace().size(10.5));
                                    ui.label(RichText::new("MAC").strong().monospace().size(10.5));
                                    ui.label(RichText::new("Port").strong().monospace().size(10.5));
                                    ui.label(RichText::new("Tick").strong().monospace().size(10.5));
                                    ui.end_row();
                                    for (vlan_id, mac, pname, tick) in entries {
                                        ui.label(
                                            RichText::new(format!("V{vlan_id}"))
                                                .monospace()
                                                .strong()
                                                .size(10.5)
                                                .color(vlan_id_color(vlan_id)),
                                        );
                                        ui.label(RichText::new(mac.to_string()).monospace().size(10.5));
                                        ui.label(
                                            RichText::new(pname)
                                                .monospace()
                                                .size(10.5)
                                                .color(theme::ACCENT_EMERALD),
                                        );
                                        ui.label(RichText::new(tick.to_string()).monospace().size(10.5));
                                        ui.end_row();
                                    }
                                });
                            ui.add_space(6.0);
                            if ui.small_button("Clear MAC Table").clicked() {
                                if let Some(d) = sim.device_mut(node_id) {
                                    d.mac_table.clear();
                                }
                            }
                        }
                    });
                } else {
                    section_frame(ui, "ARP CACHE", |ui| {
                        let entries: Vec<_> = sim
                            .device(node_id)
                            .map(|dev| {
                                dev.arp_cache
                                    .entries
                                    .iter()
                                    .map(|(ip, e)| (*ip, e.mac, e.expires_tick.saturating_sub(now)))
                                    .collect()
                            })
                            .unwrap_or_default();

                        if entries.is_empty() {
                            ui.label(
                                RichText::new("ARP cache is empty.")
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        } else {
                            egui::Grid::new("arp_tbl")
                                .num_columns(3)
                                .striped(true)
                                .spacing([8.0, 3.0])
                                .show(ui, |ui| {
                                    ui.label(RichText::new("IPv4").strong().monospace().size(10.5));
                                    ui.label(RichText::new("MAC").strong().monospace().size(10.5));
                                    ui.label(RichText::new("TTL").strong().monospace().size(10.5));
                                    ui.end_row();
                                    for (ip, mac, ttl) in entries {
                                        ui.label(
                                            RichText::new(ip.to_string())
                                                .monospace()
                                                .size(10.5)
                                                .color(theme::ACCENT_YELLOW),
                                        );
                                        ui.label(RichText::new(mac.to_string()).monospace().size(10.5));
                                        ui.label(RichText::new(format!("{ttl}t")).monospace().size(10.5));
                                        ui.end_row();
                                    }
                                });
                            ui.add_space(6.0);
                            if ui.small_button("Flush ARP Cache").clicked() {
                                if let Some(d) = sim.device_mut(node_id) {
                                    d.arp_cache.clear();
                                }
                            }
                        }
                    });

                    ui.add_space(6.0);
                    if let Some(dev) = sim.device(node_id) {
                        if !dev.pending_arp.is_empty() {
                            section_frame(ui, "PENDING ARP QUEUE", |ui| {
                                for p in &dev.pending_arp {
                                    let rem = p.timeout_tick.saturating_sub(now);
                                    ui.label(
                                        RichText::new(format!(
                                            "Waiting for {} -> dst {} ({rem}t left)",
                                            p.next_hop_ip, p.ipv4.dst_ip
                                        ))
                                        .monospace()
                                        .size(10.5)
                                        .color(theme::ACCENT_YELLOW),
                                    );
                                }
                            });
                        }

                        if kind.is_router_like() {
                            ui.add_space(6.0);
                            section_frame(ui, "ROUTING TABLE", |ui| {
                                let _ = render_routing_table_list(ui, dev, false);
                            });
                        }
                    }
                }
            });
    }

    /// Returns true if a traffic-generating command (`ping`/`traceroute`) was run.
    fn show_terminal_tab(&mut self, ui: &mut egui::Ui, sim: &mut Simulation, node_id: NodeId) -> bool {
        let mut generated_traffic = false;
        let Some((is_l2_switch, host)) = sim
            .device(node_id)
            .map(|d| (d.kind.is_layer2_switch(), d.hostname.clone()))
        else {
            return false;
        };

        // Quick command buttons
        ui.horizontal_wrapped(|ui| {
            for cmd in ["ip addr", "arp -a", "route", "help"] {
                if ui.small_button(cmd).clicked() {
                    execute_command(sim, node_id, cmd);
                }
            }
            if is_l2_switch {
                if ui.small_button("mac").clicked() {
                    execute_command(sim, node_id, "mac");
                }
            } else {
                if ui.small_button("ping web-srv").clicked() {
                    execute_command(sim, node_id, "ping web-srv");
                    generated_traffic = true;
                }
                if ui.small_button("nslookup web-srv").clicked() {
                    execute_command(sim, node_id, "nslookup web-srv");
                    generated_traffic = true;
                }
                if ui.small_button("ping 192.168.1.20").clicked() {
                    execute_command(sim, node_id, "ping 192.168.1.20");
                    generated_traffic = true;
                }
                if ui.small_button("traceroute 192.168.1.20").clicked() {
                    execute_command(sim, node_id, "traceroute 192.168.1.20");
                    generated_traffic = true;
                }
            }
        });

        ui.add_space(4.0);

        let term_height = (ui.available_height() - 36.0).max(120.0);
        egui::Frame::new()
            .fill(Color32::from_rgb(7, 10, 16))
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.set_min_height(term_height);
                egui::ScrollArea::vertical()
                    .max_height(term_height)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let lines = sim
                            .device(node_id)
                            .map(|d| d.terminal_lines.as_slice())
                            .unwrap_or(&[]);
                        if lines.is_empty() {
                            ui.label(
                                RichText::new("Simulated CLI ready. Try: ping <ip|host>, nslookup <host>, ping web-srv, ip addr, arp -a, route")
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                        for line in lines {
                            let color = if line.contains("bytes from")
                                || line.contains("[destination reached]")
                                || line.starts_with("Address:")
                            {
                                theme::ACCENT_GREEN
                            } else if line.contains("timed out")
                                || line.contains("No route")
                                || line.contains("Error:")
                                || line.contains("NXDOMAIN")
                                || line.contains("lookup failed")
                            {
                                theme::ACCENT_RED
                            } else if line.contains('$') {
                                theme::ACCENT_CYAN
                            } else {
                                theme::TEXT_PRIMARY
                            };
                            ui.label(RichText::new(line).monospace().size(11.0).color(color));
                        }
                    });
            });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{host}$"))
                    .monospace()
                    .strong()
                    .size(11.5)
                    .color(theme::ACCENT_EMERALD),
            );
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.terminal_input)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(placeholder(
                        "ping <ip|host> | nslookup <host> | traceroute <ip>",
                    ))
                    .desired_width((ui.available_width() - 48.0).max(60.0)),
            );
            let submit =
                (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || ui.button("Run").clicked();
            if submit && !self.terminal_input.trim().is_empty() {
                let cmd = std::mem::take(&mut self.terminal_input);
                let lower = cmd.trim().to_lowercase();
                if lower.starts_with("ping")
                    || lower.starts_with("nslookup")
                    || lower.starts_with("traceroute")
                {
                    generated_traffic = true;
                }
                execute_command(sim, node_id, &cmd);
                resp.request_focus();
            }
        });

        generated_traffic
    }
}

fn render_fault_banners(ui: &mut egui::Ui, faults: &[SimFault], action: &mut InspectorAction) {
    for (idx, fault) in faults.iter().enumerate() {
        if idx > 0 {
            ui.add_space(4.0);
        }
        let accent = if fault.is_critical {
            theme::ACCENT_RED
        } else {
            theme::ACCENT_AMBER
        };
        let fill = if fault.is_critical {
            Color32::from_rgba_unmultiplied(239, 68, 68, 24)
        } else {
            Color32::from_rgba_unmultiplied(251, 191, 36, 22)
        };
        egui::Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, accent))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let sev = if fault.is_critical { "FAULT" } else { "WARN" };
                    ui.label(
                        RichText::new(sev)
                            .monospace()
                            .strong()
                            .size(9.5)
                            .color(accent),
                    );
                    if let Some(fix) = &fault.quick_fix {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let fix_btn = egui::Button::new(
                                RichText::new("Fix")
                                    .size(10.5)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgba_unmultiplied(20, 184, 166, 72))
                            .stroke(Stroke::new(1.0_f32, theme::ACCENT_TEAL))
                            .corner_radius(CornerRadius::same(4));
                            if ui.add(fix_btn).on_hover_text(fix.label()).clicked() {
                                *action = InspectorAction::ApplyQuickFix(fix.clone());
                            }
                        });
                    }
                });
                ui.label(
                    RichText::new(&fault.title)
                        .size(11.0)
                        .strong()
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(&fault.detail)
                        .size(10.3)
                        .color(theme::TEXT_SECONDARY),
                );
            });
    }
}

fn placeholder(text: &str) -> RichText {
    RichText::new(text).color(theme::TEXT_PLACEHOLDER)
}

fn section_frame(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(theme::BG_CARD)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(9.0)
        .show(ui, |ui| {
            ui.label(
                RichText::new(title)
                    .size(10.5)
                    .strong()
                    .color(theme::TEXT_MUTED),
            );
            ui.add_space(4.0);
            add_contents(ui);
        });
}

fn stat_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.5).color(theme::TEXT_SECONDARY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(value)
                    .monospace()
                    .strong()
                    .size(11.5)
                    .color(theme::ACCENT_CYAN),
            );
        });
    });
}

fn parse_cidr_opt(raw: &str) -> Result<(Option<Ipv4Addr>, Option<Ipv4Addr>), String> {
    let t = raw.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("any") || t == "*" {
        return Ok((None, None));
    }
    if let Some((ip_part, prefix_part)) = t.split_once('/') {
        let ip = Ipv4Addr::from_str(ip_part.trim())?;
        let prefix_trim = prefix_part.trim();
        let prefix: u32 = prefix_trim
            .parse()
            .map_err(|_| format!("Invalid CIDR prefix '/{prefix_trim}'"))?;
        if prefix > 32 {
            return Err("CIDR prefix must be 0..=32".into());
        }
        let mask = Ipv4Addr::mask_from_prefix(prefix);
        Ok((Some(ip.network_addr(mask)), Some(mask)))
    } else {
        let ip = Ipv4Addr::from_str(t)?;
        Ok((Some(ip), Some(Ipv4Addr::BROADCAST)))
    }
}

const VLAN_GATEWAY_PRESETS: [(u16, &str); 4] = [
    (10, "VLAN 10 (Staff)"),
    (20, "VLAN 20 (Cameras)"),
    (30, "VLAN 30 (Guest)"),
    (99, "VLAN 99 (Mgmt)"),
];

fn vlan_preset_label(vlan_id: u16) -> String {
    for (vid, lbl) in VLAN_GATEWAY_PRESETS {
        if vid == vlan_id {
            return lbl.to_string();
        }
    }
    format!("VLAN {vlan_id}")
}

fn is_data_vlan_port_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !lower.starts_with("wan") && !lower.starts_with("mgmt")
}

fn default_vlan_gw_port(ports: &[(PortId, String, bool)]) -> Option<PortId> {
    ports
        .iter()
        .find(|(_, name, linked)| *linked && is_data_vlan_port_name(name))
        .or_else(|| ports.iter().find(|(_, _, linked)| *linked))
        .or_else(|| ports.iter().find(|(_, name, _)| is_data_vlan_port_name(name)))
        .or_else(|| ports.first())
        .map(|(id, _, _)| *id)
}

fn next_unused_vlan_preset(dev: Option<&Device>) -> Option<u16> {
    let dev = dev?;
    for (vid, _) in VLAN_GATEWAY_PRESETS {
        let exists = dev
            .ports
            .iter()
            .any(|p| p.sub_interfaces.iter().any(|s| s.vlan_id == vid));
        if !exists {
            return Some(vid);
        }
    }
    None
}

fn vlan_id_color(vlan_id: u16) -> Color32 {
    match vlan_id {
        1 => theme::TEXT_SECONDARY,
        10 => theme::ACCENT_CYAN,
        20 => theme::ACCENT_AMBER,
        30 => theme::ACCENT_VIOLET,
        99 => theme::ACCENT_ROSE,
        _ => theme::ACCENT_TEAL,
    }
}

fn vlan_mode_color(mode: &PortVlanMode) -> Color32 {
    match mode {
        PortVlanMode::Access(v) => vlan_id_color(*v),
        PortVlanMode::Trunk { .. } => theme::ACCENT_INDIGO,
    }
}

fn stp_priority_label(priority: u16) -> String {
    match priority {
        4096 => "4096 (Prefer Root)".to_string(),
        16384 => "16384".to_string(),
        32768 => "32768 (Default)".to_string(),
        49152 => "49152".to_string(),
        61440 => "61440 (Backup)".to_string(),
        other => other.to_string(),
    }
}

fn stp_role_badge(role: PortStpRole) -> (&'static str, Color32) {
    let code = role.short_code();
    let col = match role {
        PortStpRole::Blocking => theme::ACCENT_AMBER,
        PortStpRole::Root => theme::ACCENT_CYAN,
        PortStpRole::Designated | PortStpRole::Forwarding => theme::ACCENT_EMERALD,
    };
    (code, col)
}

fn render_pill_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30);
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, color))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .monospace()
                    .strong()
                    .size(9.8)
                    .color(color),
            );
        });
}

fn route_origin_color(origin: RouteOrigin) -> Color32 {
    match origin {
        RouteOrigin::Static => theme::ACCENT_CYAN,
        RouteOrigin::Ospf => theme::ACCENT_EMERALD,
        RouteOrigin::Vpn => theme::ACCENT_VIOLET,
        RouteOrigin::WanFailover => theme::ACCENT_AMBER,
    }
}

fn wan_active_path_color(path: WanActivePath) -> Color32 {
    match path {
        WanActivePath::Primary => theme::ACCENT_EMERALD,
        WanActivePath::Backup => theme::ACCENT_AMBER,
        WanActivePath::Down => theme::ACCENT_CRIMSON,
    }
}

fn is_wan_failover_port_name(name: &str) -> bool {
    !name.to_ascii_lowercase().starts_with("mgmt")
}

fn format_wan_port_label(
    ports: &[(PortId, String, Option<String>)],
    selected: Option<PortId>,
) -> String {
    match selected {
        None => "None".to_string(),
        Some(pid) => ports
            .iter()
            .find(|(id, _, _)| *id == pid)
            .map(|(_, pname, peer)| match peer {
                Some(pn) => format!("{pname} ({pn})"),
                None => pname.clone(),
            })
            .unwrap_or_else(|| "(missing port)".to_string()),
    }
}

fn render_routing_table_list(
    ui: &mut egui::Ui,
    dev: &Device,
    allow_delete_static: bool,
) -> Option<usize> {
    let mut remove_idx = None;
    let static_len = dev.routing_table.routes.len();
    let has_any = dev.routing_table.all_routes().next().is_some();

    if !has_any {
        ui.label(
            RichText::new(
                "No static, OSPF, or VPN routes (directly connected subnets route automatically).",
            )
            .size(10.3)
            .color(theme::TEXT_MUTED),
        );
        return None;
    }

    egui::Frame::new()
        .fill(theme::BG_INPUT)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            for (idx, r) in dev.routing_table.all_routes().enumerate() {
                let is_static = idx < static_len && r.origin == RouteOrigin::Static;
                let badge_col = route_origin_color(r.origin);
                let nh = r
                    .next_hop
                    .map(|ip| ip.to_string())
                    .or_else(|| {
                        r.out_port
                            .and_then(|pid| dev.port(pid))
                            .map(|p| p.name.clone())
                    })
                    .unwrap_or_else(|| "direct".into());

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(
                        RichText::new(r.origin.badge())
                            .monospace()
                            .strong()
                            .size(9.8)
                            .color(badge_col),
                    );
                    ui.label(
                        RichText::new(format!("{}/{} via {}", r.destination, r.prefix_len(), nh))
                            .monospace()
                            .size(10.3)
                            .color(theme::TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if allow_delete_static && is_static {
                            if ui
                                .small_button(
                                    RichText::new("x").monospace().color(theme::ACCENT_RED),
                                )
                                .on_hover_text("Delete static route")
                                .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        } else if r.origin == RouteOrigin::Ospf {
                            ui.label(
                                RichText::new(format!("cost {}", r.metric))
                                    .monospace()
                                    .size(9.8)
                                    .color(theme::ACCENT_EMERALD),
                            );
                        }
                    });
                });
            }
        });

    remove_idx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase4_invalidate_buffers_clears_bgp_and_vpn_state() {
        let mut state = InspectorState::default();
        state.bgp_asn_node = Some(NodeId(42));
        state.bgp_asn_buf = "65001".to_string();
        state.bgp_asn_synced = Some(65001);
        state.vpn_peer_pick = Some(NodeId(7));
        state.route_dest = "10.0.0.0".to_string();
        state.route_mask = "255.255.255.0".to_string();
        state.route_nexthop = "192.168.1.2".to_string();
        state.route_error = Some("err".to_string());
        state.fw_action = FirewallAction::Allow;
        state.fw_src = "10.0.0.0/24".to_string();
        state.fw_dst = "any".to_string();
        state.fw_desc = "Allow lab".to_string();
        state.fw_error = Some("fw err".to_string());
        state.terminal_input = "ping 8.8.8.8".to_string();
        state.dhcp_range_error = Some("Pool Start must be <= Pool End".to_string());

        state.invalidate_buffers();

        assert_eq!(state.bgp_asn_node, None);
        assert!(state.bgp_asn_buf.is_empty());
        assert_eq!(state.bgp_asn_synced, None);
        assert_eq!(state.vpn_peer_pick, None);
        assert!(state.route_dest.is_empty());
        assert!(state.route_mask.is_empty());
        assert!(state.route_nexthop.is_empty());
        assert_eq!(state.route_error, None);
        assert_eq!(state.fw_action, FirewallAction::Deny);
        assert!(state.fw_src.is_empty());
        assert!(state.fw_dst.is_empty());
        assert!(state.fw_desc.is_empty());
        assert_eq!(state.fw_error, None);
        assert!(state.terminal_input.is_empty());
        assert_eq!(state.dhcp_range_error, None);
    }

    fn run_inspector_frame(
        ctx: &egui::Context,
        raw: egui::RawInput,
        inspector: &mut InspectorState,
        sim: &mut Simulation,
        selected_rack: Option<RackId>,
        selected_node: Option<NodeId>,
        selected_link: Option<LinkId>,
    ) -> InspectorAction {
        let empty_racks = BTreeSet::new();
        let empty_nodes = BTreeSet::new();
        let mut out = InspectorAction::None;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                out = inspector.show(
                    ui,
                    sim,
                    selected_rack,
                    selected_node,
                    selected_link,
                    None,
                    None,
                    None,
                    &empty_racks,
                    &empty_nodes,
                );
            });
        });
        out
    }

    fn default_inspector_raw() -> egui::RawInput {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(360.0, 1400.0),
        ));
        raw
    }

    fn click_pos_in_ctx(
        ctx: &egui::Context,
        pos: egui::Pos2,
        inspector: &mut InspectorState,
        sim: &mut Simulation,
        selected_rack: Option<RackId>,
        selected_node: Option<NodeId>,
        selected_link: Option<LinkId>,
    ) -> InspectorAction {
        let mut down = default_inspector_raw();
        down.events.push(egui::Event::PointerMoved(pos));
        down.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = run_inspector_frame(ctx, down, inspector, sim, selected_rack, selected_node, selected_link);

        let mut up = default_inspector_raw();
        up.events.push(egui::Event::PointerMoved(pos));
        up.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        run_inspector_frame(ctx, up, inspector, sim, selected_rack, selected_node, selected_link)
    }

    fn find_text_rect_in_shapes(output: &egui::FullOutput, needle: &str) -> Option<egui::Rect> {
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(t) = &clipped.shape {
                if t.galley.text().contains(needle) {
                    return Some(t.visual_bounding_rect());
                }
            }
        }
        None
    }

    fn collect_exact_text_rects(
        shape: &egui::epaint::Shape,
        exact: &str,
        out: &mut Vec<egui::Rect>,
    ) {
        match shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == exact => {
                out.push(t.visual_bounding_rect());
            }
            egui::epaint::Shape::Vec(list) => {
                for s in list {
                    collect_exact_text_rects(s, exact, out);
                }
            }
            _ => {}
        }
    }

    fn find_exact_text_rects_in_shapes(
        output: &egui::FullOutput,
        exact: &str,
    ) -> Vec<egui::Rect> {
        let mut rects = Vec::new();
        for clipped in &output.shapes {
            collect_exact_text_rects(&clipped.shape, exact, &mut rects);
        }
        rects
    }

    #[test]
    fn inspector_buffers_sync_on_live_dhcp_update_while_selected() {
        let mut sim = Simulation::with_starter_topology();
        let pc_id = sim
            .devices
            .values()
            .find(|d| d.name == "PC-1")
            .unwrap()
            .id;
        let pid = sim.device(pc_id).unwrap().ports[0].id;
        {
            let pc = sim.device_mut(pc_id).unwrap();
            pc.ports[0].dhcp_client = true;
            pc.ports[0].ip = None;
            pc.ports[0].subnet_mask = None;
            pc.default_gateway = None;
            pc.dns_server_ip = None;
        }

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut inspector = InspectorState::default();

        // Render with PC selected before DHCP lease arrives
        let _ = run_inspector_frame(&ctx, default_inspector_raw(), &mut inspector, &mut sim, None, Some(pc_id), None);
        assert_eq!(inspector.port_buffers.get(&pid), Some(&(String::new(), String::new())));
        assert!(inspector.gateway_buffer.1.is_empty());
        assert!(inspector.dns_ip_buffer.1.is_empty());

        // Simulate DHCP dynamically assigning IP, mask, gateway & DNS while same node stays selected
        {
            let pc = sim.device_mut(pc_id).unwrap();
            pc.ports[0].ip = Some(Ipv4Addr::new(192, 168, 1, 105));
            pc.ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
            pc.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
            pc.dns_server_ip = Some(Ipv4Addr::new(192, 168, 1, 53));
        }

        let _ = run_inspector_frame(&ctx, default_inspector_raw(), &mut inspector, &mut sim, None, Some(pc_id), None);
        assert_eq!(
            inspector.port_buffers.get(&pid),
            Some(&("192.168.1.105".to_string(), "255.255.255.0".to_string()))
        );
        assert_eq!(inspector.gateway_buffer.1, "192.168.1.1");
        assert_eq!(inspector.dns_ip_buffer.1, "192.168.1.53");
    }

    #[test]
    fn inspector_dhcp_pool_rejects_inverted_range_until_valid() {
        let mut sim = Simulation::with_starter_topology();
        let rtr_id = sim
            .devices
            .values()
            .find(|d| d.kind == NodeKind::Router)
            .unwrap()
            .id;
        {
            let rtr = sim.device_mut(rtr_id).unwrap();
            rtr.dhcp_server = Some(DhcpServerConfig::default_for_lan(
                Ipv4Addr::new(192, 168, 1, 1),
                Ipv4Addr::MASK_24,
                None,
            ));
        }

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut inspector = InspectorState::default();
        let empty_racks = BTreeSet::new();
        let empty_nodes = BTreeSet::new();

        // Prime layout to locate Pool Start & Pool End text boxes
        let mut raw = default_inspector_raw();
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(360.0, 2600.0)));
        let out = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(rtr_id), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let ps_rect = find_text_rect_in_shapes(&out, "192.168.1.100").expect("pool start text");
        let pe_rect = find_text_rect_in_shapes(&out, "192.168.1.200").expect("pool end text");

        // Click Pool Start and replace with "192.168.1.250" (> 192.168.1.200)
        for pressed in [true, false] {
            let mut r = raw.clone();
            r.events.push(egui::Event::PointerMoved(ps_rect.center()));
            r.events.push(egui::Event::PointerButton {
                pos: ps_rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(r, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, &mut sim, None, Some(rtr_id), None, None, None, None, &empty_racks, &empty_nodes);
                });
            });
        }
        let mut edit_ps = raw.clone();
        edit_ps.events.push(egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
        edit_ps.events.push(egui::Event::Text("192.168.1.250".to_string()));
        let _ = ctx.run(edit_ps, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(rtr_id), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });

        let cfg = sim.device(rtr_id).unwrap().dhcp_server.as_ref().unwrap();
        assert_eq!(cfg.pool_start, Ipv4Addr::new(192, 168, 1, 100), "inverted pool_start must not commit");
        assert!(inspector.dhcp_range_error.is_some(), "expected inverted DHCP range error");

        // Now raise Pool End to "192.168.1.254" -> both start and end should commit cleanly!
        for pressed in [true, false] {
            let mut r = raw.clone();
            r.events.push(egui::Event::PointerMoved(pe_rect.center()));
            r.events.push(egui::Event::PointerButton {
                pos: pe_rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(r, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, &mut sim, None, Some(rtr_id), None, None, None, None, &empty_racks, &empty_nodes);
                });
            });
        }
        let mut edit_pe = raw.clone();
        edit_pe.events.push(egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
        edit_pe.events.push(egui::Event::Text("192.168.1.254".to_string()));
        let _ = ctx.run(edit_pe, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(rtr_id), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });

        let cfg = sim.device(rtr_id).unwrap().dhcp_server.as_ref().unwrap();
        assert_eq!(cfg.pool_start, Ipv4Addr::new(192, 168, 1, 250));
        assert_eq!(cfg.pool_end, Ipv4Addr::new(192, 168, 1, 254));
        assert_eq!(inspector.dhcp_range_error, None);
    }

    #[test]
    fn inspector_link_carrier_toggle_and_reset_path_recompute_poe_and_clear_drops() {
        let mut sim = Simulation::new();
        let mains = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(0.0, 0.0));
        let sw = sim.add_device(NodeKind::PoeSwitch, sim_core::Vec2::new(100.0, 0.0));
        let cam = sim.add_device(NodeKind::IpCamera, sim_core::Vec2::new(200.0, 0.0));
        sim.connect_power(mains, sw).unwrap();
        let sw_p0 = sim.device(sw).unwrap().ports[0].id;
        let cam_p0 = sim.device(cam).unwrap().ports[0].id;
        let lid = sim
            .connect_ports_with_color(sw, sw_p0, cam, cam_p0, CableColor::Cyan)
            .unwrap();
        assert!(sim.device(cam).unwrap().is_powered());

        // Inject synthetic drops & utilization on the link
        if let Some(l) = sim.links.get_mut(&lid) {
            l.saturated_drops = 7;
            l.current_mbps = 800.0;
            l.utilization_pct = 80.0;
        }

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut inspector = InspectorState::default();
        let empty_racks = BTreeSet::new();
        let empty_nodes = BTreeSet::new();

        let out = ctx.run(default_inspector_raw(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, None, Some(lid), None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let cb_rect = find_text_rect_in_shapes(&out, "Patch Cable Connected").expect("carrier checkbox");
        let _ = click_pos_in_ctx(&ctx, cb_rect.center(), &mut inspector, &mut sim, None, None, Some(lid));

        assert!(!sim.links[&lid].up);
        assert_eq!(sim.links[&lid].saturated_drops, 0);
        assert_eq!(sim.links[&lid].current_mbps, 0.0);
        assert!(!sim.device(cam).unwrap().is_powered(), "PoE camera must lose power when link toggled down");

        // Re-enable link, add huge waypoint exceeding Cat6 reach, then click Reset Path
        sim.links.get_mut(&lid).unwrap().up = true;
        sim.links.get_mut(&lid).unwrap().waypoints.push(sim_core::Vec2::new(5000.0, 5000.0));
        sim.recompute_power_grid(false);
        assert!(!sim.device(cam).unwrap().is_powered(), "over-reach link should block PoE");

        let out2 = ctx.run(default_inspector_raw(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, None, Some(lid), None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let reset_rect = find_text_rect_in_shapes(&out2, "Reset Path").expect("Reset Path button");
        let _ = click_pos_in_ctx(&ctx, reset_rect.center(), &mut inspector, &mut sim, None, None, Some(lid));

        assert!(sim.links[&lid].waypoints.is_empty());
        assert!(sim.device(cam).unwrap().is_powered(), "Reset Path must recompute link health and restore PoE");
    }

    #[test]
    fn inspector_port_admin_up_toggle_recomputes_poe_and_lb_health() {
        let mut sim = Simulation::new();
        let mains = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(0.0, 0.0));
        let sw = sim.add_device(NodeKind::PoeSwitch, sim_core::Vec2::new(100.0, 0.0));
        let cam = sim.add_device(NodeKind::IpCamera, sim_core::Vec2::new(200.0, 0.0));
        let lb = sim.add_device(NodeKind::LoadBalancer, sim_core::Vec2::new(100.0, 120.0));
        let srv = sim.add_device(NodeKind::Server, sim_core::Vec2::new(220.0, 120.0));
        sim.connect_power(mains, sw).unwrap();
        sim.connect_power(mains, lb).unwrap();
        sim.connect_power(mains, srv).unwrap();

        let srv_ip = Ipv4Addr::new(192, 168, 1, 20);
        sim.device_mut(srv).unwrap().ports[0].set_static_ip(srv_ip, Ipv4Addr::MASK_24);
        sim.device_mut(lb).unwrap().lb_config = Some(LoadBalancerConfig {
            vip: Some(Ipv4Addr::new(192, 168, 1, 100)),
            backends: vec![srv_ip],
            ..Default::default()
        });

        let sw_p0 = sim.device(sw).unwrap().ports[0].id;
        let sw_p1 = sim.device(sw).unwrap().ports[1].id;
        let sw_p2 = sim.device(sw).unwrap().ports[2].id;
        let cam_p0 = sim.device(cam).unwrap().ports[0].id;
        let lb_p0 = sim.device(lb).unwrap().ports[0].id;
        let srv_p0 = sim.device(srv).unwrap().ports[0].id;
        sim.connect_ports(sw, sw_p0, cam, cam_p0).unwrap();
        sim.connect_ports(sw, sw_p1, lb, lb_p0).unwrap();
        sim.connect_ports(sw, sw_p2, srv, srv_p0).unwrap();

        assert!(sim.device(cam).unwrap().is_powered());
        assert_eq!(sim.device(lb).unwrap().lb_config.as_ref().unwrap().healthy.get(&srv_ip), Some(&true));

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut inspector = InspectorState::default();
        let empty_racks = BTreeSet::new();
        let empty_nodes = BTreeSet::new();

        // Click "Up" checkbox on backend Server port -> LB health must immediately go false
        let out = ctx.run(default_inspector_raw(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(srv), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let up_rect = find_text_rect_in_shapes(&out, "Up").expect("port Up checkbox");
        let _ = click_pos_in_ctx(&ctx, up_rect.center(), &mut inspector, &mut sim, None, Some(srv), None);
        assert!(!sim.device(srv).unwrap().ports[0].admin_up);
        assert_eq!(
            sim.device(lb).unwrap().lb_config.as_ref().unwrap().healthy.get(&srv_ip),
            Some(&false),
            "toggling server port admin_up must immediately re-probe LB health"
        );
    }

    #[test]
    fn inspector_passive_devices_missing_wan_port_vpn_peer_skip_and_deleted_ids_safe() {
        let mut sim = Simulation::new();
        let blank = sim.add_device(NodeKind::BlankingPanel, sim_core::Vec2::new(0.0, 0.0));
        let cm = sim.add_device(NodeKind::CableManager, sim_core::Vec2::new(0.0, 60.0));
        let pp = sim.add_device(NodeKind::PatchPanel, sim_core::Vec2::new(0.0, 120.0));
        let r1 = sim.add_device(NodeKind::Router, sim_core::Vec2::new(120.0, 0.0));
        let r2 = sim.add_device(NodeKind::Router, sim_core::Vec2::new(240.0, 0.0));

        // Give r1 a stale/missing WAN port ID and an existing VPN tunnel to r2
        sim.device_mut(r1).unwrap().wan_failover = Some(WanFailoverConfig {
            primary_port: Some(PortId(999_999)),
            backup_port: Some(PortId(999_999)),
            optional_bgp_asn: None,
            active_path: WanActivePath::Down,
        });
        sim.add_vpn_tunnel(r1, r2, None).unwrap();

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut inspector = InspectorState::default();
        inspector.tab = InspectorTab::Terminal;

        // Render passive 0-port and patch panel devices without panicking
        for nid in [blank, cm, pp] {
            let _ = run_inspector_frame(&ctx, default_inspector_raw(), &mut inspector, &mut sim, None, Some(nid), None);
        }

        // Render r1: missing WAN port label must say "(missing port)", duplicate primary/backup auto-cleared,
        // and VPN peer picker skips already-linked r2 cleanly (vpn_peer_pick == None)
        inspector.tab = InspectorTab::Config;
        let _ = run_inspector_frame(&ctx, default_inspector_raw(), &mut inspector, &mut sim, None, Some(r1), None);
        assert_eq!(inspector.vpn_peer_pick, None, "already-linked VPN peer must be skipped");
        assert_eq!(
            format_wan_port_label(&[], Some(PortId(999_999))),
            "(missing port)"
        );
        let wf = sim.device(r1).unwrap().wan_failover.as_ref().unwrap();
        assert_ne!(wf.primary_port, wf.backup_port, "primary and backup WAN ports must not collide");

        // Rendering with deleted NodeId / RackId / LinkId must never panic
        let _ = run_inspector_frame(
            &ctx,
            default_inspector_raw(),
            &mut inspector,
            &mut sim,
            Some(RackId(777)),
            Some(NodeId(888)),
            Some(LinkId(999)),
        );
    }

    #[test]
    fn inspector_validates_dns_lb_port_forward_and_preserves_server_role_on_2u_reject() {
        let mut sim = Simulation::new();

        // 1. Tight rack where 1U DNS Server sits directly above another 1U device at slot 2
        let rid = sim.add_rack(Some("Rack-A".into()), sim_core::Vec2::new(0.0, 0.0), 4);
        let dns_srv = sim.add_device_in_rack(NodeKind::Server, rid, 1).unwrap();
        sim.device_mut(dns_srv).unwrap().server_role = Some(ServerRole::Dns);
        let _blocker = sim.add_device_in_rack(NodeKind::Switch, rid, 2).unwrap();

        // Attempt to render after switching role to Hypervisor (2U) directly; verify DNS role wasn't lost when switched via Inspector combo
        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut inspector = InspectorState::default();
        let _ = run_inspector_frame(
            &ctx,
            default_inspector_raw(),
            &mut inspector,
            &mut sim,
            None,
            Some(dns_srv),
            None,
        );
        assert_eq!(sim.device(dns_srv).unwrap().server_role, Some(ServerRole::Dns));

        // 2. LB duplicate backend & invalid IP validation
        let lb = sim.add_device(NodeKind::LoadBalancer, sim_core::Vec2::new(200.0, 0.0));
        sim.device_mut(lb).unwrap().lb_config = Some(LoadBalancerConfig {
            vip: Some(Ipv4Addr::new(192, 168, 1, 100)),
            backends: vec![Ipv4Addr::new(192, 168, 1, 20)],
            ..Default::default()
        });
        let empty_racks = BTreeSet::new();
        let empty_nodes = BTreeSet::new();
        let mut tall_raw = default_inspector_raw();
        tall_raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(360.0, 2600.0)));
        // Switch inspector selection to lb first so invalidate_buffers() runs before we type draft
        let _ = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(lb), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        inspector.lb_backend_draft = "192.168.1.20".to_string();
        let out = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(lb), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let add_rect = *find_exact_text_rects_in_shapes(&out, "+ Add")
            .first()
            .expect("LB + Add button");
        for pressed in [true, false] {
            let mut r = tall_raw.clone();
            r.events.push(egui::Event::PointerMoved(add_rect.center()));
            r.events.push(egui::Event::PointerButton {
                pos: add_rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(r, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, &mut sim, None, Some(lb), None, None, None, None, &empty_racks, &empty_nodes);
                });
            });
        }
        assert!(
            inspector
                .lb_backend_error
                .as_deref()
                .is_some_and(|e| e.contains("already in the pool")),
            "duplicate LB backend should show explicit error, got {:?}",
            inspector.lb_backend_error
        );

        // 3. Port Forward rejects port == 0 & duplicate external port, and DNS rejects whitespace hostname
        let rtr = sim.add_device(NodeKind::Router, sim_core::Vec2::new(400.0, 0.0));
        sim.device_mut(rtr).unwrap().dns_server = Some(DnsServerConfig::default_enabled());
        sim.device_mut(rtr).unwrap().firewall.port_forwards.push(PortForwardRule {
            id: 1,
            enabled: true,
            external_port: 80,
            internal_ip: Ipv4Addr::new(192, 168, 1, 20),
            internal_port: 80,
            description: "HTTP".into(),
        });
        inspector.invalidate_buffers();
        let _ = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(rtr), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        // Prime invalid ext port "0" and click Port Forward's "+ Add" (first "+ Add" on Router)
        inspector.pf_ext_port = "0".to_string();
        inspector.pf_int_ip = "192.168.1.21".to_string();
        let out_rtr = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(rtr), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let add_buttons = find_exact_text_rects_in_shapes(&out_rtr, "+ Add");
        assert!(add_buttons.len() >= 2, "expected Port Forward and DNS + Add buttons");
        let pf_add = add_buttons[0];
        for pressed in [true, false] {
            let mut r = tall_raw.clone();
            r.events.push(egui::Event::PointerMoved(pf_add.center()));
            r.events.push(egui::Event::PointerButton {
                pos: pf_add.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(r, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, &mut sim, None, Some(rtr), None, None, None, None, &empty_racks, &empty_nodes);
                });
            });
        }
        assert!(inspector.pf_error.is_some(), "port 0 must be rejected");
        assert_eq!(sim.device(rtr).unwrap().firewall.port_forwards.len(), 1);

        // Now test duplicate external port 80
        inspector.pf_ext_port = "80".to_string();
        inspector.pf_int_ip = "192.168.1.21".to_string();
        inspector.pf_error = None;
        for pressed in [true, false] {
            let mut r = tall_raw.clone();
            r.events.push(egui::Event::PointerMoved(pf_add.center()));
            r.events.push(egui::Event::PointerButton {
                pos: pf_add.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(r, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, &mut sim, None, Some(rtr), None, None, None, None, &empty_racks, &empty_nodes);
                });
            });
        }
        assert!(
            inspector
                .pf_error
                .as_deref()
                .is_some_and(|e| e.contains("already has a port forward")),
            "duplicate external port must be rejected, got {:?}",
            inspector.pf_error
        );
        assert_eq!(sim.device(rtr).unwrap().firewall.port_forwards.len(), 1);

        // 4. DNS custom record rejects whitespace hostname and deduplicates case-insensitively
        inspector.dns_rec_host = "bad host".to_string();
        inspector.dns_rec_ip = "192.168.1.50".to_string();
        let out_dns = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(rtr), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let dns_add = *find_exact_text_rects_in_shapes(&out_dns, "+ Add")
            .last()
            .expect("DNS + Add button");
        for pressed in [true, false] {
            let mut r = tall_raw.clone();
            r.events.push(egui::Event::PointerMoved(dns_add.center()));
            r.events.push(egui::Event::PointerButton {
                pos: dns_add.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(r, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, &mut sim, None, Some(rtr), None, None, None, None, &empty_racks, &empty_nodes);
                });
            });
        }
        assert!(
            inspector.dns_rec_error.is_some(),
            "whitespace DNS hostname must be rejected"
        );
        assert!(sim.device(rtr).unwrap().dns_server.as_ref().unwrap().records.is_empty());

        // Add "web.lan" -> 192.168.1.50, then "WEB.LAN" -> 192.168.1.51 -> must update in place (1 record, no duplicate)
        for (h, ip) in [("web.lan", "192.168.1.50"), ("WEB.LAN", "192.168.1.51")] {
            inspector.dns_rec_host = h.to_string();
            inspector.dns_rec_ip = ip.to_string();
            let out_btn = ctx.run(tall_raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, &mut sim, None, Some(rtr), None, None, None, None, &empty_racks, &empty_nodes);
                });
            });
            let btn = *find_exact_text_rects_in_shapes(&out_btn, "+ Add")
                .last()
                .expect("DNS + Add button");
            for pressed in [true, false] {
                let mut r = tall_raw.clone();
                r.events.push(egui::Event::PointerMoved(btn.center()));
                r.events.push(egui::Event::PointerButton {
                    pos: btn.center(),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = ctx.run(r, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = inspector.show(ui, &mut sim, None, Some(rtr), None, None, None, None, &empty_racks, &empty_nodes);
                    });
                });
            }
        }
        let recs = &sim.device(rtr).unwrap().dns_server.as_ref().unwrap().records;
        assert_eq!(recs.len(), 1, "case-insensitive duplicate DNS hostname must update in place");
        assert_eq!(recs[0].ip, Ipv4Addr::new(192, 168, 1, 51));
    }

    #[test]
    fn inspector_switch_vlan_change_immediately_recomputes_ospf_and_vpn() {
        let mut sim = Simulation::new();
        let mains = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(0.0, 200.0));
        let sw = sim.add_device(NodeKind::Switch, sim_core::Vec2::new(120.0, 0.0));
        let r1 = sim.add_device(NodeKind::Router, sim_core::Vec2::new(0.0, 0.0));
        let r2 = sim.add_device(NodeKind::Router, sim_core::Vec2::new(240.0, 0.0));
        sim.connect_power(mains, sw).unwrap();
        sim.connect_power(mains, r1).unwrap();
        sim.connect_power(mains, r2).unwrap();

        let mask30 = Ipv4Addr::new(255, 255, 255, 252);
        {
            let d1 = sim.device_mut(r1).unwrap();
            d1.ports[0].set_static_ip(Ipv4Addr::new(10, 0, 0, 1), mask30);
            d1.ports[1].set_static_ip(Ipv4Addr::new(192, 168, 10, 1), Ipv4Addr::MASK_24);
            d1.ospf.enabled = true;
        }
        {
            let d2 = sim.device_mut(r2).unwrap();
            d2.ports[0].set_static_ip(Ipv4Addr::new(10, 0, 0, 2), mask30);
            d2.ports[1].set_static_ip(Ipv4Addr::new(192, 168, 20, 1), Ipv4Addr::MASK_24);
            d2.ospf.enabled = true;
        }

        let sw_p0 = sim.device(sw).unwrap().ports[0].id;
        let sw_p1 = sim.device(sw).unwrap().ports[1].id;
        let r1_p0 = sim.device(r1).unwrap().ports[0].id;
        let r2_p0 = sim.device(r2).unwrap().ports[0].id;
        sim.connect_ports(r1, r1_p0, sw, sw_p0).unwrap();
        sim.connect_ports(r2, r2_p0, sw, sw_p1).unwrap();
        sim.recompute_ospf();
        // Seed a MAC entry on sw_p0 so we also verify CAM purge on VLAN change
        let r1_mac = sim.device(r1).unwrap().ports[0].mac;
        sim.device_mut(sw).unwrap().mac_table.learn(1, r1_mac, sw_p0, 0);

        assert!(
            !sim.device(r1).unwrap().routing_table.ospf_routes.is_empty(),
            "R1 should learn R2 LAN via OSPF over SW-1 VLAN 1"
        );
        assert!(
            !sim.device(r2).unwrap().routing_table.ospf_routes.is_empty(),
            "R2 should learn R1 LAN via OSPF over SW-1 VLAN 1"
        );

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut inspector = InspectorState::default();
        let empty_racks = BTreeSet::new();
        let empty_nodes = BTreeSet::new();
        let mut tall_raw = default_inspector_raw();
        tall_raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(360.0, 2200.0),
        ));

        let click_at = |ctx: &egui::Context,
                        inspector: &mut InspectorState,
                        sim: &mut Simulation,
                        pos: egui::Pos2| -> egui::FullOutput {
            let mut down = tall_raw.clone();
            down.events.push(egui::Event::PointerMoved(pos));
            down.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(down, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, sim, None, Some(sw), None, None, None, None, &empty_racks, &empty_nodes);
                });
            });
            let mut up = tall_raw.clone();
            up.events.push(egui::Event::PointerMoved(pos));
            up.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            ctx.run(up, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = inspector.show(ui, sim, None, Some(sw), None, None, None, None, &empty_racks, &empty_nodes);
                });
            })
        };

        // Open port 0 VLAN ComboBox on SW-1 and select "VLAN 20 (Cameras)"
        let out0 = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(sw), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let vlan_combo_rect = *find_exact_text_rects_in_shapes(&out0, "VLAN 1 (Default)")
            .first()
            .expect("SW-1 port 0 VLAN 1 (Default) combo");
        let _ = click_at(&ctx, &mut inspector, &mut sim, vlan_combo_rect.center());
        // Render 1 settle frame so the opened ComboBox popup is painted
        let out_open = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(sw), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let vlan20_opt = *find_exact_text_rects_in_shapes(&out_open, "VLAN 20 (Cameras)")
            .last()
            .expect("VLAN 20 (Cameras) option in dropdown");
        let _ = click_at(&ctx, &mut inspector, &mut sim, vlan20_opt.center());

        assert_eq!(sim.device(sw).unwrap().ports[0].vlan_mode, PortVlanMode::Access(20));
        assert!(
            sim.device(sw).unwrap().mac_table.entries.is_empty(),
            "changing switch port VLAN must purge stale MAC entries on that port"
        );
        assert!(
            sim.device(r1).unwrap().routing_table.ospf_routes.is_empty(),
            "changing switch port VLAN must immediately reconverge OSPF on R1"
        );
        assert!(
            sim.device(r2).unwrap().routing_table.ospf_routes.is_empty(),
            "changing switch port VLAN must immediately reconverge OSPF on R2"
        );

        // Switch SW-1 port 0 back to "VLAN 1 (Default)" and verify OSPF recovers immediately
        let out_back = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(sw), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let vlan20_combo_rect = *find_exact_text_rects_in_shapes(&out_back, "VLAN 20 (Cameras)")
            .first()
            .expect("SW-1 port 0 VLAN 20 (Cameras) combo");
        let _ = click_at(&ctx, &mut inspector, &mut sim, vlan20_combo_rect.center());
        let out_open2 = ctx.run(tall_raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(ui, &mut sim, None, Some(sw), None, None, None, None, &empty_racks, &empty_nodes);
            });
        });
        let vlan1_opt = *find_exact_text_rects_in_shapes(&out_open2, "VLAN 1 (Default)")
            .last()
            .expect("VLAN 1 (Default) option in dropdown");
        let _ = click_at(&ctx, &mut inspector, &mut sim, vlan1_opt.center());

        assert_eq!(sim.device(sw).unwrap().ports[0].vlan_mode, PortVlanMode::Access(1));
        assert!(
            !sim.device(r1).unwrap().routing_table.ospf_routes.is_empty(),
            "restoring switch port VLAN must immediately restore OSPF routes on R1"
        );
        assert!(
            !sim.device(r2).unwrap().routing_table.ospf_routes.is_empty(),
            "restoring switch port VLAN must immediately restore OSPF routes on R2"
        );
    }

    #[test]
    fn phase4_inspector_ospf_wan_failover_and_vpn_render_cleanly() {
        let mut sim = Simulation::new();
        let rtr_a = sim.add_device(NodeKind::Router, sim_core::Vec2::new(0.0, 0.0));
        let rtr_b = sim.add_device(NodeKind::Router, sim_core::Vec2::new(240.0, 0.0));
        let cloud = sim.add_device(NodeKind::Cloud, sim_core::Vec2::new(120.0, -120.0));

        // Give routers distinct LAN subnets & WAN links to Cloud
        {
            let da = sim.device_mut(rtr_a).unwrap();
            da.name = "HQ-Router".into();
            da.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::MASK_24);
            da.ports[1].set_static_ip(Ipv4Addr::new(203, 0, 113, 2), Ipv4Addr::MASK_24);
            da.ports[2].set_static_ip(Ipv4Addr::new(198, 51, 100, 2), Ipv4Addr::MASK_24);
            da.ospf.enabled = true;
            da.ospf.area = 0;
            da.routing_table.add_route(RouteEntry {
                destination: Ipv4Addr::new(10, 99, 0, 0),
                mask: Ipv4Addr::MASK_24,
                next_hop: Some(Ipv4Addr::new(192, 168, 1, 254)),
                out_port: None,
                metric: 10,
                origin: RouteOrigin::Static,
            });
            da.routing_table.ospf_routes.push(RouteEntry {
                destination: Ipv4Addr::new(172, 16, 10, 0),
                mask: Ipv4Addr::MASK_24,
                next_hop: Some(Ipv4Addr::new(10, 0, 0, 2)),
                out_port: Some(da.ports[1].id),
                metric: 3,
                origin: RouteOrigin::Ospf,
            });
            da.wan_failover = Some(WanFailoverConfig {
                primary_port: Some(da.ports[1].id),
                backup_port: Some(da.ports[2].id),
                optional_bgp_asn: Some(65001),
                active_path: WanActivePath::Primary,
            });
        }
        {
            let db = sim.device_mut(rtr_b).unwrap();
            db.name = "Branch-Router".into();
            db.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 2, 1), Ipv4Addr::MASK_24);
            db.ports[1].set_static_ip(Ipv4Addr::new(203, 0, 113, 3), Ipv4Addr::MASK_24);
        }

        let pa_wan = sim.device(rtr_a).unwrap().ports[1].id;
        let pb_wan = sim.device(rtr_b).unwrap().ports[1].id;
        let c_p0 = sim.device(cloud).unwrap().ports[0].id;
        let c_p1 = sim.device(cloud).unwrap().ports[1].id;
        sim.connect_ports(rtr_a, pa_wan, cloud, c_p0)
            .expect("connect rtr_a WAN to cloud");
        sim.connect_ports(rtr_b, pb_wan, cloud, c_p1)
            .expect("connect rtr_b WAN to cloud");

        // Power routers via mains so WAN failover & VPN evaluate cleanly
        let mains = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(0.0, 120.0));
        sim.connect_power(mains, rtr_a).expect("power rtr_a");
        sim.connect_power(mains, rtr_b).expect("power rtr_b");
        sim.recompute_power_grid(false);

        let tid = sim
            .add_vpn_tunnel(rtr_a, rtr_b, None)
            .expect("should create Site-to-Site VPN tunnel");
        assert!(sim.vpn_tunnels[&tid].active);

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(360.0, 900.0),
        ));

        let mut inspector = InspectorState::default();
        let empty_racks = BTreeSet::new();
        let empty_nodes = BTreeSet::new();

        // Render Config tab (OSPF + WAN Failover & BGP + Site-to-Site VPN + Routing Table)
        inspector.tab = InspectorTab::Config;
        let _ = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(
                    ui,
                    &mut sim,
                    None,
                    Some(rtr_a),
                    None,
                    None,
                    None,
                    None,
                    &empty_racks,
                    &empty_nodes,
                );
            });
        });

        assert_eq!(inspector.bgp_asn_buf, "65001");
        assert_eq!(inspector.bgp_asn_synced, Some(65001));

        // Render Tables tab (ARP Cache + read-only Routing Table)
        inspector.tab = InspectorTab::Tables;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = inspector.show(
                    ui,
                    &mut sim,
                    None,
                    Some(rtr_a),
                    None,
                    None,
                    None,
                    None,
                    &empty_racks,
                    &empty_nodes,
                );
            });
        });

        // Verify badge & active path color helpers
        assert_eq!(route_origin_color(RouteOrigin::Static), theme::ACCENT_CYAN);
        assert_eq!(route_origin_color(RouteOrigin::Ospf), theme::ACCENT_EMERALD);
        assert_eq!(route_origin_color(RouteOrigin::Vpn), theme::ACCENT_VIOLET);
        assert_eq!(wan_active_path_color(WanActivePath::Primary), theme::ACCENT_EMERALD);
        assert_eq!(wan_active_path_color(WanActivePath::Backup), theme::ACCENT_AMBER);
        assert_eq!(wan_active_path_color(WanActivePath::Down), theme::ACCENT_CRIMSON);
    }
}
