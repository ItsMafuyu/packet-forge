use crate::noc_panel::{self, NocPanelState};
use crate::theme;
use egui::{Color32, CornerRadius, RichText, Stroke};
use sim_core::{LinkId, NodeId, PacketVisualKind, PlaybookKind, QuickFix, SimAction, Simulation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventFilter {
    All,
    Icmp,
    Arp,
    Service,
    Traffic,
    Routing,
    DropsOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BottomDrawerTab {
    #[default]
    PacketInspector,
    NocSyslog,
    Automation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventLogAction {
    None,
    FocusNode(NodeId),
    JumpToNode(NodeId),
    JumpToLink(LinkId),
    ApplyQuickFix(QuickFix),
    ExecutePlaybook(PlaybookKind),
    Toast(String, Color32),
}

pub struct EventLogState {
    pub open: bool,
    pub active_tab: BottomDrawerTab,
    pub filter: EventFilter,
    pub search: String,
    pub auto_scroll: bool,
    pub noc: NocPanelState,
}

impl Default for EventLogState {
    fn default() -> Self {
        Self {
            open: true,
            active_tab: BottomDrawerTab::PacketInspector,
            filter: EventFilter::All,
            search: String::new(),
            auto_scroll: true,
            noc: NocPanelState::default(),
        }
    }
}

const COL_TICK: f32 = 58.0;
const COL_FLOW: f32 = 215.0;
const COL_PROTO: f32 = 88.0;
const COL_NODE: f32 = 152.0;
const COL_ACTION: f32 = 86.0;
const COL_GAP: f32 = 10.0;

fn render_fixed_col(ui: &mut egui::Ui, width: f32, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 18.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_clip_rect(ui.max_rect());
            add_contents(ui);
        },
    );
}

fn filter_tab(ui: &mut egui::Ui, current: &mut EventFilter, target: EventFilter, label: &str) {
    let selected = *current == target;
    if ui
        .selectable_label(
            selected,
            RichText::new(label).size(11.0).color(if selected {
                Color32::WHITE
            } else {
                theme::TEXT_SECONDARY
            }),
        )
        .clicked()
    {
        *current = target;
    }
}

fn drawer_tab_button(
    ui: &mut egui::Ui,
    state: &mut EventLogState,
    tab: BottomDrawerTab,
    label: &str,
) {
    let selected = state.open && state.active_tab == tab;
    let fill = if selected {
        Color32::from_rgba_unmultiplied(56, 189, 248, 34)
    } else {
        theme::BG_CARD
    };
    let stroke = if selected {
        Stroke::new(1.0_f32, theme::ACCENT_CYAN)
    } else {
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
    };
    let text_col = if selected {
        Color32::WHITE
    } else {
        theme::TEXT_SECONDARY
    };
    if ui
        .add(
            egui::Button::new(RichText::new(label).size(11.0).strong().color(text_col))
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(5)),
        )
        .clicked()
    {
        state.active_tab = tab;
        state.open = true;
    }
}

fn header_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            34,
        ))
        .stroke(Stroke::new(1.0_f32, color))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(color));
        });
}

/// Draw the collapsible bottom Packet Inspector / NOC & Syslog / Automation drawer.
pub fn show_event_log_drawer(
    ctx: &egui::Context,
    sim: &mut Simulation,
    state: &mut EventLogState,
) -> EventLogAction {
    let mut action = EventLogAction::None;

    let drop_count = sim
        .events
        .iter()
        .filter(|e| {
            matches!(
                e.action,
                SimAction::Dropped | SimAction::Blocked | SimAction::TimedOut
            )
        })
        .count();
    let faults = sim.collect_faults();
    let active_fault_count = faults.len();
    let critical_fault_count = faults.iter().filter(|f| f.is_critical).count();
    let rule_count = sim.automation_rules.len();
    let enabled_rule_count = sim.automation_rules.values().filter(|r| r.enabled).count();

    let panel_height = if state.open { 245.0 } else { 34.0 };

    egui::TopBottomPanel::bottom("event_log_drawer")
        .resizable(state.open)
        .default_height(panel_height)
        .min_height(if state.open { 120.0 } else { 34.0 })
        .max_height(460.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG_PANEL)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .inner_margin(egui::Margin::symmetric(10, 5)),
        )
        .show(ctx, |ui| {
            // Drawer header bar: collapse toggle + 3 bottom-drawer tabs + quick status/actions
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let chevron = if state.open { "v" } else { ">" };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(chevron)
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        )
                        .fill(theme::BG_CARD)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(5))
                        .min_size(egui::vec2(24.0, 22.0)),
                    )
                    .on_hover_text("Collapse / Expand bottom drawer (L)")
                    .clicked()
                {
                    state.open = !state.open;
                }

                // Tab 1: Packet Inspector + event count & drop pill
                drawer_tab_button(
                    ui,
                    state,
                    BottomDrawerTab::PacketInspector,
                    "Packet Inspector",
                );
                ui.label(
                    RichText::new(format!("{} events", sim.events.len()))
                        .size(10.5)
                        .color(theme::TEXT_MUTED),
                );
                if drop_count > 0 {
                    header_badge(ui, &format!("{drop_count} drops"), theme::ACCENT_RED);
                }

                ui.separator();

                // Tab 2: NOC & Syslog + subtle fault badge if active_fault_count > 0
                drawer_tab_button(ui, state, BottomDrawerTab::NocSyslog, "NOC & Syslog");
                if active_fault_count > 0 {
                    let fault_col = if critical_fault_count > 0 {
                        theme::ACCENT_RED
                    } else {
                        theme::ACCENT_AMBER
                    };
                    header_badge(ui, &format!("{active_fault_count} faults"), fault_col);
                }

                ui.separator();

                // Tab 3: Automation + rule count badge if !sim.automation_rules.is_empty()
                drawer_tab_button(ui, state, BottomDrawerTab::Automation, "Automation");
                if rule_count > 0 {
                    header_badge(ui, &format!("{rule_count}"), theme::ACCENT_CYAN);
                }

                if state.open {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match state.active_tab {
                            BottomDrawerTab::PacketInspector => {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Clear Log")
                                                .size(11.0)
                                                .color(theme::TEXT_PRIMARY),
                                        )
                                        .fill(theme::BG_CARD)
                                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                        .corner_radius(CornerRadius::same(5)),
                                    )
                                    .clicked()
                                {
                                    sim.events.clear();
                                }
                                ui.checkbox(&mut state.auto_scroll, "Auto-scroll");
                            }
                            BottomDrawerTab::NocSyslog => {
                                ui.checkbox(&mut state.noc.syslog_auto_scroll, "Auto-scroll");
                                ui.label(
                                    RichText::new(format!(
                                        "Tick {:05} • {} syslog",
                                        sim.current_tick,
                                        sim.syslog.len()
                                    ))
                                    .monospace()
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                                );
                            }
                            BottomDrawerTab::Automation => {
                                ui.label(
                                    RichText::new(format!(
                                        "{enabled_rule_count}/{rule_count} active • {} playbooks",
                                        PlaybookKind::ALL.len()
                                    ))
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                                );
                            }
                        }
                    });
                }
            });

            if !state.open {
                return;
            }

            ui.add_space(5.0);

            match state.active_tab {
                BottomDrawerTab::PacketInspector => {
                    // Packet Inspector Filter Strip
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        filter_tab(ui, &mut state.filter, EventFilter::All, "All");
                        filter_tab(ui, &mut state.filter, EventFilter::Icmp, "ICMP");
                        filter_tab(ui, &mut state.filter, EventFilter::Arp, "ARP");
                        filter_tab(ui, &mut state.filter, EventFilter::Service, "DHCP/DNS");
                        filter_tab(ui, &mut state.filter, EventFilter::Traffic, "Traffic");
                        filter_tab(ui, &mut state.filter, EventFilter::Routing, "Routing");
                        filter_tab(ui, &mut state.filter, EventFilter::DropsOnly, "Drops");

                        ui.separator();
                        ui.add(
                            egui::TextEdit::singleline(&mut state.search)
                                .hint_text(
                                    RichText::new("Filter IP / node / reason...")
                                        .color(theme::TEXT_PLACEHOLDER),
                                )
                                .desired_width(190.0),
                        );
                        if !state.search.is_empty()
                            && ui
                                .small_button(
                                    RichText::new("x").size(12.0).color(theme::TEXT_SECONDARY),
                                )
                                .on_hover_text("Clear filter")
                                .clicked()
                        {
                            state.search.clear();
                        }
                    });

                    ui.add_space(4.0);

                    // Aligned Column Header Strip
                    egui::Frame::new()
                        .fill(theme::BG_CARD)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = COL_GAP;
                                render_fixed_col(ui, COL_TICK, |ui| {
                                    ui.label(
                                        RichText::new("Tick")
                                            .monospace()
                                            .strong()
                                            .size(10.5)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                });
                                render_fixed_col(ui, COL_FLOW, |ui| {
                                    ui.label(
                                        RichText::new("Source -> Dest")
                                            .monospace()
                                            .strong()
                                            .size(10.5)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                });
                                render_fixed_col(ui, COL_PROTO, |ui| {
                                    ui.label(
                                        RichText::new("Proto")
                                            .monospace()
                                            .strong()
                                            .size(10.5)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                });
                                render_fixed_col(ui, COL_NODE, |ui| {
                                    ui.label(
                                        RichText::new("Node / Port")
                                            .monospace()
                                            .strong()
                                            .size(10.5)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                });
                                render_fixed_col(ui, COL_ACTION, |ui| {
                                    ui.label(
                                        RichText::new("Action")
                                            .monospace()
                                            .strong()
                                            .size(10.5)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                });
                                ui.label(
                                    RichText::new("Reason")
                                        .monospace()
                                        .strong()
                                        .size(10.5)
                                        .color(theme::TEXT_SECONDARY),
                                );
                            });
                        });

                    ui.add_space(2.0);

                    let query = state.search.trim().to_lowercase();
                    let filtered: Vec<_> = sim
                        .events
                        .iter()
                        .filter(|e| match state.filter {
                            EventFilter::All => true,
                            EventFilter::Icmp => {
                                e.protocol.starts_with("ICMP") || e.protocol == "TRACEROUTE"
                            }
                            EventFilter::Arp => e.protocol.starts_with("ARP"),
                            EventFilter::Service => {
                                e.visual == PacketVisualKind::Service
                                    || e.protocol.starts_with("DHCP")
                                    || e.protocol.starts_with("DNS")
                            }
                            EventFilter::Traffic => {
                                matches!(
                                    e.visual,
                                    PacketVisualKind::Http
                                        | PacketVisualKind::Video
                                        | PacketVisualKind::Backup
                                        | PacketVisualKind::Ddos
                                ) || e.protocol.starts_with("HTTP")
                                    || matches!(
                                        e.protocol.as_str(),
                                        "VIDEO" | "BACKUP" | "AI-SYNC" | "DDOS"
                                    )
                            }
                            EventFilter::Routing => {
                                matches!(
                                    e.visual,
                                    PacketVisualKind::Ospf | PacketVisualKind::Vpn
                                ) || e.protocol.starts_with("OSPF")
                                    || e.protocol.starts_with("VPN")
                                    || e.protocol == "WAN-FO"
                                    || e.protocol == "BGP-WAN"
                            }
                            EventFilter::DropsOnly => matches!(
                                e.action,
                                SimAction::Dropped | SimAction::Blocked | SimAction::TimedOut
                            ),
                        })
                        .filter(|e| {
                            if query.is_empty() {
                                true
                            } else {
                                e.src_ip.to_lowercase().contains(&query)
                                    || e.dst_ip.to_lowercase().contains(&query)
                                    || e.node_name.to_lowercase().contains(&query)
                                    || e.port_name.to_lowercase().contains(&query)
                                    || e.protocol.to_lowercase().contains(&query)
                                    || e.action.to_string().to_lowercase().contains(&query)
                                    || e.reason.to_lowercase().contains(&query)
                            }
                        })
                        .collect();

                    egui::ScrollArea::vertical()
                        .id_salt("packet_inspector_events_scroll")
                        .min_scrolled_height(0.0)
                        .stick_to_bottom(state.auto_scroll)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if filtered.is_empty() {
                                ui.add_space(12.0);
                                ui.centered_and_justified(|ui| {
                                    let empty_msg = if sim.events.is_empty() {
                                        "No packets logged yet. Select Ping Tool (or open a device Terminal) to send traffic!"
                                    } else {
                                        "No events match the active filter or search query."
                                    };
                                    ui.label(RichText::new(empty_msg).color(theme::TEXT_MUTED));
                                });
                                return;
                            }

                            ui.spacing_mut().item_spacing.y = 1.0;
                            for (row_idx, ev) in filtered.iter().enumerate() {
                                let proto_col = theme::packet_color(ev.visual);
                                let act_col = theme::action_color(ev.action);
                                let row_bg = if row_idx % 2 == 1 {
                                    Color32::from_rgba_unmultiplied(24, 34, 52, 110)
                                } else {
                                    Color32::TRANSPARENT
                                };

                                egui::Frame::new()
                                    .fill(row_bg)
                                    .corner_radius(CornerRadius::same(3))
                                    .inner_margin(egui::Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = COL_GAP;
                                            render_fixed_col(ui, COL_TICK, |ui| {
                                                ui.label(
                                                    RichText::new(format!("[{:05}]", ev.tick))
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(theme::TEXT_MUTED),
                                                );
                                            });
                                            render_fixed_col(ui, COL_FLOW, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "{} -> {}",
                                                            ev.src_ip, ev.dst_ip
                                                        ))
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(theme::TEXT_PRIMARY),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                            render_fixed_col(ui, COL_PROTO, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&ev.protocol)
                                                            .monospace()
                                                            .strong()
                                                            .size(11.0)
                                                            .color(proto_col),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                            render_fixed_col(ui, COL_NODE, |ui| {
                                                let node_exists =
                                                    sim.devices.contains_key(&ev.node_id);
                                                let node_btn = ui.selectable_label(
                                                    false,
                                                    RichText::new(format!(
                                                        "{}:{}",
                                                        ev.node_name, ev.port_name
                                                    ))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(if node_exists {
                                                        theme::ACCENT_CYAN
                                                    } else {
                                                        theme::TEXT_MUTED
                                                    }),
                                                );
                                                if node_btn.clicked() && node_exists {
                                                    action = EventLogAction::FocusNode(ev.node_id);
                                                }
                                            });
                                            render_fixed_col(ui, COL_ACTION, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(ev.action.to_string())
                                                            .monospace()
                                                            .strong()
                                                            .size(11.0)
                                                            .color(act_col),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                            if let Some(fix) = ev.quick_fix.as_ref() {
                                                let rem_w = ui.available_width();
                                                let fix_reserve = 52.0_f32;
                                                let reason_w = (rem_w - fix_reserve).max(0.0);
                                                if reason_w >= 24.0 {
                                                    render_fixed_col(ui, reason_w, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&ev.reason)
                                                                    .size(11.0)
                                                                    .color(theme::TEXT_SECONDARY),
                                                            )
                                                            .truncate(),
                                                        );
                                                    });
                                                }
                                                let btn_col = if matches!(
                                                    ev.action,
                                                    SimAction::Dropped | SimAction::Blocked
                                                ) {
                                                    theme::ACCENT_EMERALD
                                                } else {
                                                    theme::ACCENT_AMBER
                                                };
                                                let fix_resp = ui
                                                    .scope(|ui| {
                                                        ui.spacing_mut().button_padding =
                                                            egui::vec2(6.0, 1.0);
                                                        ui.add(
                                                            egui::Button::new(
                                                                RichText::new("Fix")
                                                                    .size(10.0)
                                                                    .strong()
                                                                    .color(btn_col),
                                                            )
                                                            .fill(Color32::from_rgba_unmultiplied(
                                                                btn_col.r(),
                                                                btn_col.g(),
                                                                btn_col.b(),
                                                                30,
                                                            ))
                                                            .stroke(Stroke::new(1.0_f32, btn_col))
                                                            .corner_radius(CornerRadius::same(4))
                                                            .min_size(egui::vec2(34.0, 17.0)),
                                                        )
                                                        .on_hover_text(fix.label())
                                                    })
                                                    .inner;
                                                if fix_resp.clicked() {
                                                    action =
                                                        EventLogAction::ApplyQuickFix(fix.clone());
                                                }
                                            } else {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&ev.reason)
                                                            .size(11.0)
                                                            .color(theme::TEXT_SECONDARY),
                                                    )
                                                    .truncate(),
                                                );
                                            }
                                        });
                                    });
                            }
                        });
                }
                BottomDrawerTab::NocSyslog => {
                    action = noc_panel::show_noc_syslog_tab(ui, sim, &mut state.noc);
                }
                BottomDrawerTab::Automation => {
                    action = noc_panel::show_automation_tab(ui, sim, &mut state.noc);
                }
            }
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traffic_filter_renders_phase3_events_cleanly() {
        let mut sim = Simulation::with_starter_topology();
        let pc = sim
            .devices
            .values()
            .find(|d| d.kind == sim_core::NodeKind::Pc)
            .map(|d| d.id)
            .unwrap();
        let srv_ip = sim
            .devices
            .values()
            .find(|d| d.kind == sim_core::NodeKind::Server)
            .and_then(|d| d.ports.first().and_then(|p| p.ip))
            .unwrap();

        let _ = sim.send_traffic_packet(pc, srv_ip, sim_core::TrafficKind::HttpWeb, 25.0, None);
        let _ = sim.send_traffic_packet(pc, srv_ip, sim_core::TrafficKind::VideoStream, 40.0, None);
        let _ = sim.send_traffic_packet(pc, srv_ip, sim_core::TrafficKind::BulkBackup, 100.0, None);
        let _ = sim.send_traffic_packet(pc, srv_ip, sim_core::TrafficKind::DdosFlood, 50.0, None);
        for _ in 0..40 {
            sim.step();
        }
        assert!(sim.events.iter().any(|e| matches!(
            e.visual,
            PacketVisualKind::Http
                | PacketVisualKind::Video
                | PacketVisualKind::Backup
                | PacketVisualKind::Ddos
        )));

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        ));
        let mut state = EventLogState {
            open: true,
            filter: EventFilter::Traffic,
            search: String::new(),
            auto_scroll: true,
            ..Default::default()
        };
        let mut out_action = EventLogAction::None;
        let _ = ctx.run(raw, |ctx| {
            out_action = show_event_log_drawer(ctx, &mut sim, &mut state);
        });
        assert_eq!(out_action, EventLogAction::None);
    }

    #[test]
    fn routing_filter_renders_phase4_events_cleanly() {
        use sim_core::Ipv4Addr;

        let mut sim = Simulation::new();
        let mains = sim.add_device(sim_core::NodeKind::PowerSource, sim_core::Vec2::new(0.0, 200.0));
        let r1 = sim.add_device(sim_core::NodeKind::Router, sim_core::Vec2::new(-100.0, 0.0));
        let r2 = sim.add_device(sim_core::NodeKind::Router, sim_core::Vec2::new(100.0, 0.0));
        let _ = sim.connect_power(mains, r1);
        let _ = sim.connect_power(mains, r2);

        let mask24 = Ipv4Addr::new(255, 255, 255, 0);
        let mask30 = Ipv4Addr::new(255, 255, 255, 252);
        {
            let d = sim.device_mut(r1).unwrap();
            d.ports[0].ip = Some(Ipv4Addr::new(192, 168, 1, 1));
            d.ports[0].subnet_mask = Some(mask24);
            d.ports[1].ip = Some(Ipv4Addr::new(10, 0, 0, 1));
            d.ports[1].subnet_mask = Some(mask30);
            d.ospf.enabled = true;
        }
        {
            let d = sim.device_mut(r2).unwrap();
            d.ports[0].ip = Some(Ipv4Addr::new(10, 0, 0, 2));
            d.ports[0].subnet_mask = Some(mask30);
            d.ports[1].ip = Some(Ipv4Addr::new(192, 168, 2, 1));
            d.ports[1].subnet_mask = Some(mask24);
            d.ospf.enabled = true;
        }
        let r1_p1 = sim.devices[&r1].ports[1].id;
        let r2_p0 = sim.devices[&r2].ports[0].id;
        sim.connect_ports_with_color(r1, r1_p1, r2, r2_p0, sim_core::CableColor::Orange)
            .expect("connect r1-r2");
        sim.recompute_ospf();
        assert!(sim.events.iter().any(|e| e.visual == PacketVisualKind::Ospf));

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1280.0, 800.0),
        ));
        let mut state = EventLogState {
            open: true,
            filter: EventFilter::Routing,
            search: String::new(),
            auto_scroll: true,
            ..Default::default()
        };
        let mut out_action = EventLogAction::None;
        let _ = ctx.run(raw, |ctx| {
            out_action = show_event_log_drawer(ctx, &mut sim, &mut state);
        });
        assert_eq!(out_action, EventLogAction::None);
    }

    fn find_text_rect(output: &egui::FullOutput, needle: &str) -> Option<egui::Rect> {
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(t) = &clipped.shape {
                if t.galley.text() == needle {
                    return Some(t.visual_bounding_rect());
                }
            }
        }
        None
    }

    #[test]
    fn event_log_fix_button_emits_apply_quick_fix_without_row_collision() {
        use sim_core::Ipv4Addr;

        let mut sim = Simulation::with_starter_topology();
        let pc_id = sim
            .devices
            .values()
            .find(|d| d.name == "PC-1")
            .unwrap()
            .id;
        // Clear PC-1 default gateway and ping remote IP so engine logs a drop with QuickFix
        sim.device_mut(pc_id).unwrap().default_gateway = None;
        let _ = sim.send_ping(pc_id, Ipv4Addr::new(8, 8, 8, 8));
        let expected_fix = sim
            .events
            .iter()
            .rev()
            .find_map(|e| e.quick_fix.clone())
            .expect("expected drop event with QuickFix");

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut state = EventLogState {
            open: true,
            filter: EventFilter::DropsOnly,
            ..Default::default()
        };
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(1000.0, 600.0),
        ));

        let out = ctx.run(raw.clone(), |ctx| {
            let _ = show_event_log_drawer(ctx, &mut sim, &mut state);
        });
        let fix_rect = find_text_rect(&out, "Fix").expect("Fix button must be rendered");

        // Click the Fix button
        let mut press = raw.clone();
        press.events.push(egui::Event::PointerMoved(fix_rect.center()));
        press.events.push(egui::Event::PointerButton {
            pos: fix_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run(press, |ctx| {
            let _ = show_event_log_drawer(ctx, &mut sim, &mut state);
        });

        let mut release = raw;
        release.events.push(egui::Event::PointerMoved(fix_rect.center()));
        release.events.push(egui::Event::PointerButton {
            pos: fix_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut clicked_action = EventLogAction::None;
        let _ = ctx.run(release, |ctx| {
            clicked_action = show_event_log_drawer(ctx, &mut sim, &mut state);
        });
        assert_eq!(clicked_action, EventLogAction::ApplyQuickFix(expected_fix));
    }

    #[test]
    fn event_log_all_seven_filters_and_search_render_at_1000px_width() {
        let mut sim = Simulation::with_starter_topology();
        let pc_id = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
        let _ = sim.send_ping(pc_id, sim_core::Ipv4Addr::new(192, 168, 1, 20));
        for _ in 0..30 {
            sim.step();
        }

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut state = EventLogState {
            open: true,
            ..Default::default()
        };

        for filter in [
            EventFilter::All,
            EventFilter::Icmp,
            EventFilter::Arp,
            EventFilter::Service,
            EventFilter::Traffic,
            EventFilter::Routing,
            EventFilter::DropsOnly,
        ] {
            state.filter = filter;
            for q in ["", "PC-1", "eth0", "nonexistent_xyz_query"] {
                state.search = q.to_string();
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1000.0, 500.0),
                ));
                let mut out_action = EventLogAction::None;
                let _ = ctx.run(raw, |ctx| {
                    out_action = show_event_log_drawer(ctx, &mut sim, &mut state);
                });
                assert_eq!(out_action, EventLogAction::None);
            }
        }
    }
}
