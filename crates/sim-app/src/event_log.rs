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

    let panel_height = if state.open { 205.0 } else { 32.0 };

    egui::TopBottomPanel::bottom("event_log_drawer")
        .resizable(state.open)
        .default_height(panel_height)
        .min_height(if state.open { 120.0 } else { 32.0 })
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
                ui.spacing_mut().item_spacing.x = 6.0;
                let chevron = if state.open { "v" } else { ">" };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{chevron} LIVE PACKET INSPECTOR"))
                                .size(11.0)
                                .strong()
                                .color(theme::TEXT_PRIMARY),
                        )
                        .fill(theme::BG_CARD)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(5)),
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
                        .fill(Color32::from_rgba_unmultiplied(239, 68, 68, 34))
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
                    filter_tab(ui, &mut state.filter, EventFilter::All, "All");
                    filter_tab(ui, &mut state.filter, EventFilter::Icmp, "ICMP");
                    filter_tab(ui, &mut state.filter, EventFilter::Arp, "ARP");
                    filter_tab(ui, &mut state.filter, EventFilter::DropsOnly, "Drops");

                    ui.separator();
                    ui.add(
                        egui::TextEdit::singleline(&mut state.search)
                            .hint_text(
                                RichText::new("Filter IP / node / reason...")
                                    .color(theme::TEXT_PLACEHOLDER),
                            )
                            .desired_width(170.0),
                    );
                    if !state.search.is_empty()
                        && ui
                            .small_button(RichText::new("×").size(12.0).color(theme::TEXT_SECONDARY))
                            .on_hover_text("Clear filter")
                            .clicked()
                    {
                        state.search.clear();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                    });
                }
            });

            if !state.open {
                return;
            }

            ui.add_space(5.0);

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
                                        let node_btn = ui.selectable_label(
                                            false,
                                            RichText::new(format!(
                                                "{}:{}",
                                                ev.node_name, ev.port_name
                                            ))
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::ACCENT_CYAN),
                                        );
                                        if node_btn.clicked() {
                                            focus_node = Some(ev.node_id);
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
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&ev.reason)
                                                .size(11.0)
                                                .color(theme::TEXT_SECONDARY),
                                        )
                                        .truncate(),
                                    );
                                });
                            });
                    }
                });
        });

    focus_node
}
