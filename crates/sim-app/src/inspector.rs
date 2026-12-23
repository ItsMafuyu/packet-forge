use crate::canvas::{apply_align_selection, zone_accent_color, AlignOp};
use crate::palette::{draw_mini_device_icon, draw_mini_rack_icon, draw_mini_server_icon};
use crate::theme;
use egui::{Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use sim_core::cli::execute_command;
use sim_core::{
    CableColor, FirewallAction, FirewallProtocol, FirewallRule, Ipv4Addr, LinkId, NasConfig,
    NodeId, NodeKind, NoteId, PortId, PowerLinkId, RackId, RouteEntry, ServerRole, Simulation,
    ZoneColor, ZoneId,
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
    gateway_buffer: (Option<NodeId>, String),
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
    /// Third octet (`10.0.<subnet>.10+/24`) for one-click Quick Auto-IP
    auto_ip_subnet: u8,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            tab: InspectorTab::Config,
            port_buffers: HashMap::new(),
            gateway_buffer: (None, String::new()),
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
            auto_ip_subnet: 10,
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
    Toast(String, Color32),
}

impl InspectorState {
    pub fn invalidate_buffers(&mut self) {
        self.port_buffers.clear();
        self.gateway_buffer = (None, String::new());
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
                ui.label(RichText::new("10.0.").monospace().size(11.5));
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
                let gw = Some(Ipv4Addr::new(10, 0, self.auto_ip_subnet, 1));
                let n = sim.auto_assign_ips(&target_nodes, [10, 0, self.auto_ip_subnet], 10, gw);
                self.invalidate_buffers();
                if n > 0 {
                    action = InspectorAction::Toast(
                        format!(
                            "Auto-assigned IPs to {n} device(s) on 10.0.{}.10+/24",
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
        let lowest_u = sim.lowest_occupied_u(rack_id).max(4);

        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::hover());
            draw_mini_rack_icon(ui.painter(), rect.center(), theme::TEXT_SECONDARY);
            ui.vertical(|ui| {
                let name = sim.racks[&rack_id].name.clone();
                let u_slots = sim.racks[&rack_id].u_slots;
                ui.label(
                    RichText::new(name)
                        .strong()
                        .size(14.5)
                        .color(theme::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(format!("19\" Equipment Rack • {u_slots}U"))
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
                            ui.add(egui::Slider::new(&mut rack.u_slots, lowest_u..=16).suffix("U"));
                        });
                    }
                });

                ui.add_space(6.0);
                section_frame(ui, "RACK QUICK ACTIONS", |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Subnet: 10.0.").monospace().size(11.0));
                        ui.add(
                            egui::DragValue::new(&mut self.auto_ip_subnet)
                                .range(0..=255)
                                .speed(0.25),
                        );
                        ui.label(RichText::new(".Y/24").monospace().size(11.0));
                    });
                    ui.add_space(4.0);
                    let ip_btn_lbl = format!(
                        "Auto-Assign Rack IPs (10.0.{}.Y/24)",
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
                        let gw = Some(Ipv4Addr::new(10, 0, self.auto_ip_subnet, 1));
                        let n = sim.auto_assign_ips(
                            &rack_nodes,
                            [10, 0, self.auto_ip_subnet],
                            10,
                            gw,
                        );
                        self.invalidate_buffers();
                        if n > 0 {
                            action = InspectorAction::Toast(
                                format!(
                                    "Auto-assigned IPs to {n} device(s) on 10.0.{}.10+/24",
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
                    let u_slots = sim.racks[&rack_id].u_slots;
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

        ui.add_space(4.0);
        ui.label(
            RichText::new("PATCH CABLE INSPECTOR")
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
                    sim_core::LinkHealth::MediaMismatch { reason }
                    | sim_core::LinkHealth::ExceedsMaxReach { reason, .. } => {
                        egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(239, 68, 68, 24))
                            .stroke(Stroke::new(1.0_f32, theme::ACCENT_RED))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(6.0)
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("⚠ {reason}"))
                                        .size(10.8)
                                        .strong()
                                        .color(theme::ACCENT_RED),
                                );
                            });
                    }
                }
                ui.add_space(4.0);

                if let Some((pse_name, pd_name, w)) = poe_info {
                    ui.label(
                        RichText::new(format!("⚡ Active PoE: {w}W ({pse_name} -> {pd_name})"))
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(theme::ACCENT_POWER_LIVE),
                    );
                    ui.add_space(4.0);
                } else if let Some(issue) = poe_issue {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(245, 158, 11, 24))
                        .stroke(Stroke::new(1.0_f32, theme::ACCENT_AMBER))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("⚡ {issue}"))
                                    .size(10.5)
                                    .strong()
                                    .color(theme::ACCENT_AMBER),
                            );
                        });
                    ui.add_space(4.0);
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
                    });
                ui.add_space(6.0);

                let mut carrier_toggled = false;
                let mut changed_color: Option<CableColor> = None;
                if let Some(l) = sim.links.get_mut(&link_id) {
                    if ui
                        .checkbox(&mut l.up, "Patch Cable Connected (Carrier Up)")
                        .changed()
                    {
                        carrier_toggled = true;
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
                        ui.add(egui::Slider::new(&mut l.latency_ticks, 2..=40));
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
                if let Some(new_col) = changed_color {
                    sim.set_link_color(link_id, new_col);
                }

                ui.add_space(10.0);
                if ui
                    .button(RichText::new("Unplug Patch Cable").color(theme::ACCENT_RED))
                    .clicked()
                {
                    action = InspectorAction::DeleteLink(link_id);
                }
                if carrier_toggled {
                    sim.recompute_power_grid(false);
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

        let (kind, server_role, dev_name, display_type, accent, mount_info) = {
            let d = &sim.devices[&node_id];
            let mount = d.rack_mount.and_then(|m| {
                let r = sim.racks.get(&m.rack_id)?;
                Some((m.rack_id, r.name.clone(), m.slot_u, d.rack_units().unwrap_or(1)))
            });
            (
                d.kind,
                d.server_role,
                d.name.clone(),
                d.display_type(),
                theme::device_accent_for(d),
                mount,
            )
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

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, InspectorTab::Config, "Config");
            ui.selectable_value(&mut self.tab, InspectorTab::Tables, "Tables");
            ui.selectable_value(&mut self.tab, InspectorTab::Terminal, "Terminal");
        });
        ui.separator();

        match self.tab {
            InspectorTab::Config => self.show_config_tab(ui, sim, node_id),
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

    fn show_config_tab(&mut self, ui: &mut egui::Ui, sim: &mut Simulation, node_id: NodeId) {
        let mut disconnect_links = Vec::new();
        let mut disconnect_power_links = Vec::new();
        let mut recompute_power = false;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let kind = sim.devices[&node_id].kind;

                // Identity section
                section_frame(ui, "IDENTITY", |ui| {
                    let dev = sim.device_mut(node_id).unwrap();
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
                                    // Verify rack space if switching from 1U -> 2U
                                    let fits = if let Some(m) = dev.rack_mount {
                                        // Check against simulation after releasing borrow below
                                        let _ = m;
                                        role.rack_units() <= current_role.rack_units()
                                    } else {
                                        true
                                    };
                                    if fits {
                                        dev.server_role = Some(role);
                                    } else {
                                        // Checked outside mutable borrow right below
                                        dev.server_role = Some(role);
                                    }
                                }
                                ui.end_row();
                            }
                        });

                    if !dev.kind.is_layer2_switch()
                        && !dev.kind.is_passive()
                        && !dev.ports.is_empty()
                    {
                        ui.add_space(4.0);
                        if self.gateway_buffer.0 != Some(node_id) {
                            self.gateway_buffer = (
                                Some(node_id),
                                dev.default_gateway
                                    .map(|ip| ip.to_string())
                                    .unwrap_or_default(),
                            );
                        }
                        ui.horizontal(|ui| {
                            ui.label("Default GW:");
                            let gw_valid = self.gateway_buffer.1.trim().is_empty()
                                || Ipv4Addr::from_str(&self.gateway_buffer.1).is_ok();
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
                                } else if let Ok(ip) = Ipv4Addr::from_str(t) {
                                    dev.default_gateway = Some(ip);
                                }
                            }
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
                            if let Some(d) = sim.device_mut(node_id) {
                                d.server_role = Some(ServerRole::Web);
                            }
                            ui.label(
                                RichText::new("Need an empty slot below to switch to a 2U server role.")
                                    .size(10.5)
                                    .color(theme::ACCENT_AMBER),
                            );
                        }
                    }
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
                        let dev = sim.device_mut(node_id).unwrap();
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
                        let (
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
                        ) = {
                            let d = &sim.devices[&node_id];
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
                                recompute_power = true;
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
                                        "PoE Feed: ⚡ {pse_name} ({std_lbl} • {own_w}W)"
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
                                        RichText::new(format!("  ⚡ {pd_name} ({pd_w}W)"))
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
                                                "  {feed_lbl}: ⚡ {src_name} ({st_txt})"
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
                                            "AC Inputs: Unplugged (connect up to 2 power sources with ⚡ Power Cord)",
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
                                        RichText::new(format!("AC Input: ⚡ {src_name}"))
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
                                        "AC Input: Unplugged (use ⚡ Power Cord tool to connect)",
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
                                            RichText::new(format!("⚡ {dname} ({dw}W)"))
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

                ui.add_space(6.0);

                // Interfaces section (skip for Wall Outlet which has no Ethernet ports)
                if !sim.devices[&node_id].ports.is_empty() {
                section_frame(ui, "INTERFACES / PORTS", |ui| {
                    let port_infos: Vec<_> = sim.devices[&node_id]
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
                            (p.id, p.name.clone(), p.mac, p.ip, p.subnet_mask, p.admin_up, peer)
                        })
                        .collect();

                    for (pid, pname, mac, ip, mask, mut admin_up, peer) in port_infos {
                        let buf = self.port_buffers.entry(pid).or_insert_with(|| {
                            (
                                ip.map(|v| v.to_string()).unwrap_or_default(),
                                mask.map(|v| v.to_string()).unwrap_or_default(),
                            )
                        });

                        egui::Frame::new()
                            .fill(theme::BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(7.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let led_color = if !admin_up {
                                        theme::ACCENT_RED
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
                                                if let Some(p) = sim
                                                    .device_mut(node_id)
                                                    .and_then(|d| d.port_mut(pid))
                                                {
                                                    p.admin_up = admin_up;
                                                }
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

                                if !kind.is_layer2_switch() {
                                    ui.add_space(2.0);
                                    egui::Grid::new(format!("port_cfg_{}", pid.0))
                                        .num_columns(2)
                                        .spacing([6.0, 4.0])
                                        .show(ui, |ui| {
                                            ui.label(RichText::new("IPv4:").size(11.0));
                                            let ip_ok = buf.0.trim().is_empty()
                                                || Ipv4Addr::from_str(&buf.0).is_ok();
                                            let ip_resp = ui.add(
                                                egui::TextEdit::singleline(&mut buf.0)
                                                    .hint_text(placeholder("e.g. 192.168.1.10"))
                                                    .desired_width(140.0)
                                                    .text_color(if ip_ok {
                                                        theme::TEXT_PRIMARY
                                                    } else {
                                                        theme::ACCENT_RED
                                                    }),
                                            );
                                            if ip_resp.changed() {
                                                if let Some(p) = sim
                                                    .device_mut(node_id)
                                                    .and_then(|d| d.port_mut(pid))
                                                {
                                                    let t = buf.0.trim();
                                                    if t.is_empty() {
                                                        p.ip = None;
                                                    } else if let Ok(parsed) = Ipv4Addr::from_str(t)
                                                    {
                                                        p.ip = Some(parsed);
                                                        if p.subnet_mask.is_none() {
                                                            p.subnet_mask = Some(Ipv4Addr::MASK_24);
                                                            buf.1 = Ipv4Addr::MASK_24.to_string();
                                                        }
                                                    }
                                                }
                                            }
                                            ui.end_row();

                                            ui.label(RichText::new("Mask:").size(11.0));
                                            let mask_ok = buf.1.trim().is_empty()
                                                || Ipv4Addr::from_str(&buf.1)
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
                                                if let Some(p) = sim
                                                    .device_mut(node_id)
                                                    .and_then(|d| d.port_mut(pid))
                                                {
                                                    let t = buf.1.trim();
                                                    if t.is_empty() {
                                                        p.subnet_mask = None;
                                                    } else if let Ok(parsed) = Ipv4Addr::from_str(t)
                                                    {
                                                        if parsed.is_valid_subnet_mask() {
                                                            p.subnet_mask = Some(parsed);
                                                        }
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

                // Static Routing Table for Router / Firewall / Cloud
                if kind.is_router_like() {
                    ui.add_space(6.0);
                    section_frame(ui, "STATIC ROUTING TABLE", |ui| {
                        let mut remove_idx = None;
                        if let Some(dev) = sim.device(node_id) {
                            if dev.routing_table.routes.is_empty() {
                                ui.label(
                                    RichText::new(
                                        "No static routes (directly connected subnets route automatically).",
                                    )
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                                );
                            } else {
                                for (idx, r) in dev.routing_table.routes.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let nh = r
                                            .next_hop
                                            .map(|ip| ip.to_string())
                                            .unwrap_or_else(|| "direct".into());
                                        ui.label(
                                            RichText::new(format!(
                                                "{}/{} via {}",
                                                r.destination,
                                                r.prefix_len(),
                                                nh
                                            ))
                                            .monospace()
                                            .size(11.0),
                                        );
                                        if ui.small_button("×").clicked() {
                                            remove_idx = Some(idx);
                                        }
                                    });
                                }
                            }
                        }
                        if let Some(idx) = remove_idx {
                            if let Some(dev) = sim.device_mut(node_id) {
                                dev.routing_table.routes.remove(idx);
                            }
                        }

                        ui.add_space(4.0);
                        egui::Grid::new("add_route_grid")
                            .num_columns(2)
                            .spacing([6.0, 4.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Dest:").size(11.0));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.route_dest)
                                        .hint_text(placeholder("e.g. 172.16.0.0")),
                                );
                                ui.end_row();
                                ui.label(RichText::new("Mask:").size(11.0));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.route_mask)
                                        .hint_text(placeholder("e.g. 255.255.255.0")),
                                );
                                ui.end_row();
                                ui.label(RichText::new("Next Hop:").size(11.0));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.route_nexthop)
                                        .hint_text(placeholder("e.g. 10.0.0.2")),
                                );
                                ui.end_row();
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
                                        });
                                    }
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
                                    if ui.small_button("×").clicked() {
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
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.fw_src)
                                        .hint_text(placeholder("any or 192.168.1.0/24")),
                                );
                                ui.end_row();
                                ui.label(RichText::new("Dst CIDR:").size(11.0));
                                ui.add(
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
    }

    fn show_tables_tab(&mut self, ui: &mut egui::Ui, sim: &mut Simulation, node_id: NodeId) {
        let now = sim.current_tick;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let kind = sim.devices[&node_id].kind;

                if kind.is_layer2_switch() {
                    section_frame(ui, "MAC ADDRESS TABLE (CAM)", |ui| {
                        let entries: Vec<_> = sim.devices[&node_id]
                            .mac_table
                            .entries
                            .iter()
                            .map(|(mac, e)| {
                                let pname = sim.devices[&node_id]
                                    .port(e.port_id)
                                    .map(|p| p.name.clone())
                                    .unwrap_or_else(|| "?".into());
                                (*mac, pname, e.learned_tick)
                            })
                            .collect();

                        if entries.is_empty() {
                            ui.label(
                                RichText::new("Empty — send traffic through this switch to learn MACs.")
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        } else {
                            egui::Grid::new("mac_tbl")
                                .num_columns(3)
                                .striped(true)
                                .spacing([8.0, 3.0])
                                .show(ui, |ui| {
                                    ui.label(RichText::new("MAC").strong().monospace().size(10.5));
                                    ui.label(RichText::new("Port").strong().monospace().size(10.5));
                                    ui.label(RichText::new("Tick").strong().monospace().size(10.5));
                                    ui.end_row();
                                    for (mac, pname, tick) in entries {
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
                                sim.device_mut(node_id).unwrap().mac_table.clear();
                            }
                        }
                    });
                } else {
                    section_frame(ui, "ARP CACHE", |ui| {
                        let entries: Vec<_> = sim.devices[&node_id]
                            .arp_cache
                            .entries
                            .iter()
                            .map(|(ip, e)| (*ip, e.mac, e.expires_tick.saturating_sub(now)))
                            .collect();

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
                                sim.device_mut(node_id).unwrap().arp_cache.clear();
                            }
                        }
                    });

                    ui.add_space(6.0);
                    let pending_count = sim.devices[&node_id].pending_arp.len();
                    if pending_count > 0 {
                        section_frame(ui, "PENDING ARP QUEUE", |ui| {
                            for p in &sim.devices[&node_id].pending_arp {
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
                }
            });
    }

    /// Returns true if a traffic-generating command (`ping`/`traceroute`) was run.
    fn show_terminal_tab(&mut self, ui: &mut egui::Ui, sim: &mut Simulation, node_id: NodeId) -> bool {
        let mut generated_traffic = false;

        // Quick command buttons
        ui.horizontal_wrapped(|ui| {
            for cmd in ["ip addr", "arp -a", "route", "help"] {
                if ui.small_button(cmd).clicked() {
                    execute_command(sim, node_id, cmd);
                }
            }
            if sim.devices[&node_id].kind.is_layer2_switch() {
                if ui.small_button("mac").clicked() {
                    execute_command(sim, node_id, "mac");
                }
            } else {
                if ui.small_button("ping 10.0.0.10").clicked() {
                    execute_command(sim, node_id, "ping 10.0.0.10");
                    generated_traffic = true;
                }
                if ui.small_button("traceroute 10.0.0.10").clicked() {
                    execute_command(sim, node_id, "traceroute 10.0.0.10");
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
                        let lines = &sim.devices[&node_id].terminal_lines;
                        if lines.is_empty() {
                            ui.label(
                                RichText::new("Simulated CLI ready. Try: ping 10.0.0.10, traceroute 10.0.0.10, ip addr, arp -a, route")
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                        for line in lines {
                            let color = if line.contains("bytes from") || line.contains("[destination reached]") {
                                theme::ACCENT_GREEN
                            } else if line.contains("timed out") || line.contains("No route") || line.contains("Error:") {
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
            let host = sim.devices[&node_id].hostname.clone();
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
                    .hint_text(placeholder("ping <ip> | traceroute <ip> | ip addr"))
                    .desired_width(ui.available_width() - 48.0),
            );
            let submit =
                (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || ui.button("Run").clicked();
            if submit && !self.terminal_input.trim().is_empty() {
                let cmd = std::mem::take(&mut self.terminal_input);
                let lower = cmd.trim().to_lowercase();
                if lower.starts_with("ping") || lower.starts_with("traceroute") {
                    generated_traffic = true;
                }
                execute_command(sim, node_id, &cmd);
                resp.request_focus();
            }
        });

        generated_traffic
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
        let ip = Ipv4Addr::from_str(ip_part)?;
        let prefix: u32 = prefix_part
            .parse()
            .map_err(|_| format!("Invalid CIDR prefix '/{prefix_part}'"))?;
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
