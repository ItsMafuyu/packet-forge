use crate::theme;
use egui::{Color32, CornerRadius, RichText, Stroke};
use sim_core::{NodeId, SimAction, Simulation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventFilter {
    All,
    Icmp,
    Arp,
    DropsOnly,
}

pub struct EventLogState {
    pub open: bool,
    pub filter: EventFilter,
    pub search: String,
    pub auto_scroll: bool,
}

impl Default for EventLogState {
    fn default() -> Self {
        Self {
            open: true,
            filter: EventFilter::All,
            search: String::new(),
            auto_scroll: true,
        }
    }
}

/// Draw the collapsible bottom packet inspector drawer. Returns `Some(NodeId)` if user clicks a row.
pub fn show_event_log_drawer(
    ctx: &egui::Context,
    sim: &mut Simulation,
    state: &mut EventLogState,
) -> Option<NodeId> {
    let mut focus_node: Option<NodeId> = None;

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

    let panel_height = if state.open { 205.0 } else { 30.0 };

    egui::TopBottomPanel::bottom("event_log_drawer")
        .resizable(state.open)
        .default_height(panel_height)
        .min_height(if state.open { 120.0 } else { 30.0 })
        .max_height(420.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG_PANEL)
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .inner_margin(egui::Margin::symmetric(10, 5)),
        )
        .show(ctx, |ui| {
            // Drawer header bar
            ui.horizontal(|ui| {
                let arrow = if state.open { "▼" } else { "▲" };
                if ui
                    .button(
                        RichText::new(format!("{arrow} LIVE PACKET INSPECTOR"))
                            .size(11.5)
                            .strong()
                            .color(theme::TEXT_PRIMARY),
                    )
                    .clicked()
                {
                    state.open = !state.open;
                }

                ui.label(
                    RichText::new(format!("{} events", sim.events.len()))
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                );

                if drop_count > 0 {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(239, 68, 68, 40))
                        .stroke(Stroke::new(1.0_f32, theme::ACCENT_RED))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(7, 1))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("{drop_count} drops"))
                                    .size(10.5)
                                    .strong()
                                    .color(theme::ACCENT_RED),
                            );
                        });
                }

                if state.open {
                    ui.separator();
                    ui.selectable_value(&mut state.filter, EventFilter::All, "All");
                    ui.selectable_value(&mut state.filter, EventFilter::Icmp, "ICMP");
                    ui.selectable_value(&mut state.filter, EventFilter::Arp, "ARP");
                    ui.selectable_value(&mut state.filter, EventFilter::DropsOnly, "Drops");

                    ui.separator();
                    ui.add(
                        egui::TextEdit::singleline(&mut state.search)
                            .hint_text(
                                RichText::new("Filter IP / node / reason...")
                                    .color(theme::TEXT_PLACEHOLDER),
                            )
                            .desired_width(170.0),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Clear Log").clicked() {
                            sim.events.clear();
                        }
                        ui.checkbox(&mut state.auto_scroll, "Auto-scroll");
                    });
                }
            });

            if !state.open {
                return;
            }

            ui.add_space(4.0);
            ui.separator();

            // Column Header
            egui::Grid::new("event_log_header")
                .num_columns(6)
                .spacing([10.0, 2.0])
                .min_col_width(50.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Tick")
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new("Source IP -> Dest IP")
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new("Protocol")
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new("Node / Port")
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new("Action")
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new("Reason")
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(theme::TEXT_MUTED),
                    );
                    ui.end_row();
                });

            ui.separator();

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
                            || e.protocol.to_lowercase().contains(&query)
                            || e.reason.to_lowercase().contains(&query)
                    }
                })
                .collect();

            egui::ScrollArea::vertical()
                .stick_to_bottom(state.auto_scroll)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.add_space(16.0);
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                RichText::new(
                                    "No packets logged yet. Select Ping Tool (or open a device Terminal) to send traffic!",
                                )
                                .color(theme::TEXT_MUTED),
                            );
                        });
                        return;
                    }

                    egui::Grid::new("event_log_rows")
                        .num_columns(6)
                        .striped(true)
                        .spacing([10.0, 3.0])
                        .min_col_width(50.0)
                        .show(ui, |ui| {
                            for ev in &filtered {
                                let proto_col = theme::packet_color(ev.visual);
                                let act_col = theme::action_color(ev.action);

                                ui.label(
                                    RichText::new(format!("[{:05}]", ev.tick))
                                        .monospace()
                                        .size(11.0)
                                        .color(theme::TEXT_MUTED),
                                );

                                ui.label(
                                    RichText::new(format!("{} -> {}", ev.src_ip, ev.dst_ip))
                                        .monospace()
                                        .size(11.0)
                                        .color(theme::TEXT_PRIMARY),
                                );

                                ui.label(
                                    RichText::new(&ev.protocol)
                                        .monospace()
                                        .strong()
                                        .size(11.0)
                                        .color(proto_col),
                                );

                                let node_btn = ui.selectable_label(
                                    false,
                                    RichText::new(format!("{}:{}", ev.node_name, ev.port_name))
                                        .monospace()
                                        .size(11.0)
                                        .color(theme::ACCENT_CYAN),
                                );
                                if node_btn.clicked() {
                                    focus_node = Some(ev.node_id);
                                }

                                ui.label(
                                    RichText::new(ev.action.to_string())
                                        .monospace()
                                        .strong()
                                        .size(11.0)
                                        .color(act_col),
                                );

                                ui.label(
                                    RichText::new(&ev.reason)
                                        .size(11.0)
                                        .color(theme::TEXT_SECONDARY),
                                );

                                ui.end_row();
                            }
                        });
                });
        });

    focus_node
}
