use crate::event_log::EventLogAction;
use crate::theme;
use egui::{Color32, CornerRadius, RichText, Stroke};
use sim_core::{
    AutomationRule, LinkId, LinkUtilizationSummary, NodeId, NodeKind, PlaybookKind, RuleAction,
    RuleId, RuleTrigger, Simulation, SyslogSeverity, SyslogTarget,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyslogFilter {
    #[default]
    All,
    Info,
    Warn,
    Critical,
}

impl SyslogFilter {
    fn label(self) -> &'static str {
        match self {
            SyslogFilter::All => "All",
            SyslogFilter::Info => "INFO",
            SyslogFilter::Warn => "WARN",
            SyslogFilter::Critical => "CRIT",
        }
    }

    fn matches(self, severity: SyslogSeverity) -> bool {
        match self {
            SyslogFilter::All => true,
            SyslogFilter::Info => severity == SyslogSeverity::Info,
            SyslogFilter::Warn => severity == SyslogSeverity::Warn,
            SyslogFilter::Critical => severity == SyslogSeverity::Critical,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TriggerKindDraft {
    #[default]
    NodeLostPower,
    BreakerTripped,
    LinkDown,
    LinkCongested,
    DdosDetected,
    UpsBatteryBelow,
}

impl TriggerKindDraft {
    pub const ALL: [TriggerKindDraft; 6] = [
        TriggerKindDraft::NodeLostPower,
        TriggerKindDraft::BreakerTripped,
        TriggerKindDraft::LinkDown,
        TriggerKindDraft::LinkCongested,
        TriggerKindDraft::DdosDetected,
        TriggerKindDraft::UpsBatteryBelow,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TriggerKindDraft::NodeLostPower => "Node Lost Power",
            TriggerKindDraft::BreakerTripped => "Breaker Tripped",
            TriggerKindDraft::LinkDown => "Link Down",
            TriggerKindDraft::LinkCongested => "Link Congested",
            TriggerKindDraft::DdosDetected => "DDoS Detected",
            TriggerKindDraft::UpsBatteryBelow => "UPS Battery Below",
        }
    }

    fn uses_link(self) -> bool {
        matches!(
            self,
            TriggerKindDraft::LinkDown | TriggerKindDraft::LinkCongested
        )
    }

    fn uses_pct(self) -> bool {
        matches!(
            self,
            TriggerKindDraft::LinkCongested | TriggerKindDraft::UpsBatteryBelow
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActionKindDraft {
    #[default]
    SetPowerSwitch,
    ResetAllBreakers,
    ToggleWafShield,
    SwitchWanToBackup,
    LogNocAlert,
}

impl ActionKindDraft {
    pub const ALL: [ActionKindDraft; 5] = [
        ActionKindDraft::SetPowerSwitch,
        ActionKindDraft::ResetAllBreakers,
        ActionKindDraft::ToggleWafShield,
        ActionKindDraft::SwitchWanToBackup,
        ActionKindDraft::LogNocAlert,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ActionKindDraft::SetPowerSwitch => "Set Power Switch",
            ActionKindDraft::ResetAllBreakers => "Reset All Breakers",
            ActionKindDraft::ToggleWafShield => "Toggle WAF Shield",
            ActionKindDraft::SwitchWanToBackup => "Switch WAN to Backup",
            ActionKindDraft::LogNocAlert => "Log NOC Alert",
        }
    }
}

pub struct NocPanelState {
    pub syslog_filter: SyslogFilter,
    pub syslog_search: String,
    pub syslog_auto_scroll: bool,
    pub rule_name: String,
    pub trigger_kind: TriggerKindDraft,
    pub trigger_node: Option<NodeId>,
    pub trigger_link: Option<LinkId>,
    pub trigger_pct: f32,
    pub action_kind: ActionKindDraft,
    pub action_node: Option<NodeId>,
    pub action_on: bool,
    pub action_alert_msg: String,
    pub cooldown_ticks: u64,
}

impl Default for NocPanelState {
    fn default() -> Self {
        Self {
            syslog_filter: SyslogFilter::All,
            syslog_search: String::new(),
            syslog_auto_scroll: true,
            rule_name: String::new(),
            trigger_kind: TriggerKindDraft::NodeLostPower,
            trigger_node: None,
            trigger_link: None,
            trigger_pct: 80.0,
            action_kind: ActionKindDraft::SetPowerSwitch,
            action_node: None,
            action_on: true,
            action_alert_msg: "NOC threshold alert".to_string(),
            cooldown_ticks: 60,
        }
    }
}

fn severity_color(severity: SyslogSeverity) -> Color32 {
    match severity {
        SyslogSeverity::Info => theme::ACCENT_CYAN,
        SyslogSeverity::Warn => theme::ACCENT_AMBER,
        SyslogSeverity::Critical => theme::ACCENT_RED,
    }
}

fn playbook_accent(kind: PlaybookKind) -> Color32 {
    match kind {
        PlaybookKind::ConfigureLanDhcpDns => theme::ACCENT_CYAN,
        PlaybookKind::EnableOspfEverywhere => theme::ACCENT_EMERALD,
        PlaybookKind::IsolateCamerasVlan20 => theme::ACCENT_TEAL,
        PlaybookKind::EnableEdgeNatAndWaf => theme::ACCENT_ROSE,
    }
}

fn paint_status_dot(ui: &mut egui::Ui, color: Color32, radius: f32) {
    let diameter = (radius * 2.0) + 2.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(diameter, diameter), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

fn render_kpi_card(
    ui: &mut egui::Ui,
    title: &str,
    value: &str,
    subtitle: &str,
    accent: Color32,
) {
    egui::Frame::new()
        .fill(theme::BG_CARD)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                paint_status_dot(ui, accent, 3.5);
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .size(10.0)
                            .strong()
                            .color(theme::TEXT_SECONDARY),
                    )
                    .truncate(),
                );
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new(value)
                        .size(14.5)
                        .strong()
                        .color(accent),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(subtitle)
                            .size(10.5)
                            .color(theme::TEXT_MUTED),
                    )
                    .truncate(),
                );
            });
        });
}

fn syslog_filter_chip(ui: &mut egui::Ui, current: &mut SyslogFilter, target: SyslogFilter) {
    let selected = *current == target;
    let accent = match target {
        SyslogFilter::All => theme::ACCENT_CYAN,
        SyslogFilter::Info => theme::ACCENT_CYAN,
        SyslogFilter::Warn => theme::ACCENT_AMBER,
        SyslogFilter::Critical => theme::ACCENT_RED,
    };
    let fill = if selected {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 38)
    } else {
        theme::BG_CARD
    };
    let stroke = if selected {
        Stroke::new(1.0_f32, accent)
    } else {
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
    };
    let text_col = if selected { Color32::WHITE } else { accent };
    if ui
        .add(
            egui::Button::new(RichText::new(target.label()).size(10.5).strong().color(text_col))
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(4))
                .min_size(egui::vec2(32.0, 20.0)),
        )
        .clicked()
    {
        *current = target;
    }
}

fn render_link_util_row(ui: &mut egui::Ui, item: &LinkUtilizationSummary) -> EventLogAction {
    let mut action = EventLogAction::None;
    let bar_col = if item.utilization_pct >= 85.0 || item.saturated_drops > 0 {
        theme::ACCENT_RED
    } else if item.utilization_pct >= 55.0 {
        theme::ACCENT_AMBER
    } else {
        theme::ACCENT_CYAN
    };

    egui::Frame::new()
        .fill(theme::BG_CARD)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(7, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let jump_reserve = 46.0_f32;
                let speed_reserve = 52.0_f32;
                let label_w = (ui.available_width() - jump_reserve - speed_reserve).max(20.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(label_w, 17.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_clip_rect(ui.max_rect());
                        ui.add(
                            egui::Label::new(
                                RichText::new(&item.label)
                                    .size(11.0)
                                    .strong()
                                    .color(theme::TEXT_PRIMARY),
                            )
                            .truncate(),
                        );
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let jump_resp = ui
                        .scope(|ui| {
                            ui.spacing_mut().button_padding = egui::vec2(6.0, 1.0);
                            ui.add(
                                egui::Button::new(
                                    RichText::new("Jump")
                                        .size(10.0)
                                        .strong()
                                        .color(theme::ACCENT_CYAN),
                                )
                                .fill(Color32::from_rgba_unmultiplied(56, 189, 248, 26))
                                .stroke(Stroke::new(1.0_f32, theme::ACCENT_CYAN))
                                .corner_radius(CornerRadius::same(4))
                                .min_size(egui::vec2(38.0, 17.0)),
                            )
                        })
                        .inner;
                    if jump_resp.clicked() {
                        action = EventLogAction::JumpToLink(item.link_id);
                    }
                    ui.label(
                        RichText::new(item.speed_label)
                            .monospace()
                            .size(9.5)
                            .color(theme::TEXT_MUTED),
                    );
                });
            });

            ui.add_space(2.0);
            let bar_w = ui.available_width().max(20.0);
            let (bar_rect, _) =
                ui.allocate_exact_size(egui::vec2(bar_w, 5.5), egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(bar_rect, CornerRadius::same(3), theme::BG_INPUT);
            let frac = (item.utilization_pct / 100.0).clamp(0.0, 1.0);
            if frac > 0.001 {
                let fill_w = (bar_rect.width() * frac).max(3.0);
                let fill_rect = egui::Rect::from_min_size(
                    bar_rect.min,
                    egui::vec2(fill_w, bar_rect.height()),
                );
                painter.rect_filled(fill_rect, CornerRadius::same(3), bar_col);
            }

            ui.add_space(1.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{:.0} Mbps ({:.0}%)",
                        item.current_mbps, item.utilization_pct
                    ))
                    .monospace()
                    .size(10.0)
                    .color(if item.utilization_pct > 0.5 {
                        bar_col
                    } else {
                        theme::TEXT_SECONDARY
                    }),
                );
                if item.saturated_drops > 0 {
                    ui.label(
                        RichText::new(format!("• {} drops", item.saturated_drops))
                            .monospace()
                            .size(10.0)
                            .strong()
                            .color(theme::ACCENT_RED),
                    );
                }
            });
        });

    action
}

/// Render the NOC & Syslog tab inside the bottom drawer.
pub fn show_noc_syslog_tab(
    ui: &mut egui::Ui,
    sim: &mut Simulation,
    state: &mut NocPanelState,
) -> EventLogAction {
    let mut action = EventLogAction::None;
    let summary = sim.noc_summary();

    // Top KPI Strip (4 compact dark-slate cards across width)
    let (fleet_val, fleet_sub, fleet_col) = if summary.total_devices == 0 {
        ("--".to_string(), "0 devices".to_string(), theme::TEXT_MUTED)
    } else {
        let col = if summary.devices_down == 0 {
            theme::ACCENT_EMERALD
        } else if summary.fleet_up_pct < 50.0 {
            theme::ACCENT_RED
        } else {
            theme::ACCENT_AMBER
        };
        (
            format!("{:.0}%", summary.fleet_up_pct),
            format!("{}/{} up", summary.devices_up, summary.total_devices),
            col,
        )
    };
    let watts_col = if summary.total_active_watts > 0 {
        theme::ACCENT_AMBER
    } else {
        theme::ACCENT_CYAN
    };
    let alerts_col = if summary.active_fault_count == 0 {
        theme::ACCENT_EMERALD
    } else if summary.critical_fault_count > 0 {
        theme::ACCENT_RED
    } else {
        theme::ACCENT_AMBER
    };

    ui.columns(4, |cols| {
        render_kpi_card(
            &mut cols[0],
            "FLEET UP %",
            &fleet_val,
            &fleet_sub,
            fleet_col,
        );
        render_kpi_card(
            &mut cols[1],
            "TOTAL WATTS",
            &format!("{} W", summary.total_active_watts),
            &format!("{} powered", summary.devices_up),
            watts_col,
        );
        render_kpi_card(
            &mut cols[2],
            "THROUGHPUT",
            &format!("{:.0} Mbps", summary.active_flows_mbps),
            &format!("{} flow(s)", summary.active_flows_count),
            theme::ACCENT_CYAN,
        );
        render_kpi_card(
            &mut cols[3],
            "ACTIVE ALERTS",
            &format!("{}", summary.active_fault_count),
            &format!("{} crit", summary.critical_fault_count),
            alerts_col,
        );
    });

    ui.add_space(4.0);

    // Split body: Left (~36%) Top Utilized Links, Right (~64%) Syslog Stream
    let body_h = ui.available_height().max(36.0);
    let total_w = ui.available_width().max(320.0);
    let gap = 8.0_f32;
    let max_left = (total_w - gap - 160.0).max(150.0).min(440.0);
    let left_w = ((total_w - gap) * 0.36).clamp(150.0_f32.min(max_left), max_left);
    let right_w = (total_w - gap - left_w).max(150.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;

        // Left column: TOP UTILIZED LINKS
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, body_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(theme::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_height((body_h - 10.0).max(24.0));

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("TOP UTILIZED LINKS")
                                    .size(10.5)
                                    .strong()
                                    .color(theme::TEXT_SECONDARY),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!("{} active", summary.top_links.len()))
                                            .size(10.0)
                                            .color(theme::TEXT_MUTED),
                                    );
                                },
                            );
                        });
                        ui.add_space(4.0);

                        let list_h = ui.available_height().max(14.0);
                        egui::ScrollArea::vertical()
                            .id_salt("noc_top_links_scroll")
                            .min_scrolled_height(0.0)
                            .max_height(list_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if summary.top_links.is_empty() {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(
                                            "No active links yet. Connect devices to monitor link utilization.",
                                        )
                                        .size(11.0)
                                        .color(theme::TEXT_MUTED),
                                    );
                                } else {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    for item in &summary.top_links {
                                        let row_act = render_link_util_row(ui, item);
                                        if row_act != EventLogAction::None {
                                            action = row_act;
                                        }
                                    }
                                }
                            });
                    });
            },
        );

        // Right column: SYSLOG STREAM
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, body_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(theme::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_height((body_h - 10.0).max(24.0));

                        let mut clear_syslog = false;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            ui.label(
                                RichText::new("SYSLOG STREAM")
                                    .size(10.5)
                                    .strong()
                                    .color(theme::TEXT_SECONDARY),
                            );
                            syslog_filter_chip(ui, &mut state.syslog_filter, SyslogFilter::All);
                            syslog_filter_chip(ui, &mut state.syslog_filter, SyslogFilter::Info);
                            syslog_filter_chip(ui, &mut state.syslog_filter, SyslogFilter::Warn);
                            syslog_filter_chip(
                                ui,
                                &mut state.syslog_filter,
                                SyslogFilter::Critical,
                            );

                            let clear_reserve = if state.syslog_search.is_empty() {
                                54.0_f32
                            } else {
                                78.0_f32
                            };
                            let search_w =
                                (ui.available_width() - clear_reserve).clamp(48.0, 180.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut state.syslog_search)
                                    .hint_text(
                                        RichText::new("Search syslog...")
                                            .color(theme::TEXT_PLACEHOLDER),
                                    )
                                    .desired_width(search_w),
                            );
                            if !state.syslog_search.is_empty()
                                && ui
                                    .small_button(
                                        RichText::new("x")
                                            .size(11.0)
                                            .color(theme::TEXT_SECONDARY),
                                    )
                                    .on_hover_text("Clear search")
                                    .clicked()
                            {
                                state.syslog_search.clear();
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Clear")
                                                    .size(10.5)
                                                    .color(theme::TEXT_PRIMARY),
                                            )
                                            .fill(theme::BG_CARD)
                                            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(egui::vec2(42.0, 20.0)),
                                        )
                                        .clicked()
                                    {
                                        clear_syslog = true;
                                    }
                                },
                            );
                        });
                        if clear_syslog {
                            sim.syslog.clear();
                        }

                        ui.add_space(4.0);

                        let query = state.syslog_search.trim().to_ascii_lowercase();
                        let filtered: Vec<_> = sim
                            .syslog
                            .iter()
                            .filter(|e| state.syslog_filter.matches(e.severity))
                            .filter(|e| {
                                if query.is_empty() {
                                    true
                                } else {
                                    e.category.to_ascii_lowercase().contains(&query)
                                        || e.source_name.to_ascii_lowercase().contains(&query)
                                        || e.message.to_ascii_lowercase().contains(&query)
                                        || e.severity.label().to_ascii_lowercase().contains(&query)
                                }
                            })
                            .collect();

                        let stream_h = ui.available_height().max(14.0);
                        egui::ScrollArea::vertical()
                            .id_salt("noc_syslog_scroll")
                            .min_scrolled_height(0.0)
                            .stick_to_bottom(state.syslog_auto_scroll)
                            .max_height(stream_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if filtered.is_empty() {
                                    ui.add_space(4.0);
                                    let empty_msg = if sim.syslog.is_empty() {
                                        "No syslog entries yet. Power faults, OSPF/STP changes, WAF blocks, DHCP leases, and automation alerts appear here."
                                    } else {
                                        "No syslog entries match the active severity filter or search."
                                    };
                                    ui.label(
                                        RichText::new(empty_msg)
                                            .size(11.0)
                                            .color(theme::TEXT_MUTED),
                                    );
                                    return;
                                }

                                ui.spacing_mut().item_spacing.y = 2.0;
                                for (idx, entry) in filtered.iter().enumerate() {
                                    let sev_col = severity_color(entry.severity);
                                    let row_bg = if idx % 2 == 1 {
                                        Color32::from_rgba_unmultiplied(24, 34, 52, 130)
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    egui::Frame::new()
                                        .fill(row_bg)
                                        .corner_radius(CornerRadius::same(3))
                                        .inner_margin(egui::Margin::symmetric(6, 2))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                ui.label(
                                                    RichText::new(format!(
                                                        "[T:{:05}]",
                                                        entry.tick
                                                    ))
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(theme::TEXT_MUTED),
                                                );

                                                egui::Frame::new()
                                                    .fill(Color32::from_rgba_unmultiplied(
                                                        sev_col.r(),
                                                        sev_col.g(),
                                                        sev_col.b(),
                                                        30,
                                                    ))
                                                    .stroke(Stroke::new(1.0_f32, sev_col))
                                                    .corner_radius(CornerRadius::same(3))
                                                    .inner_margin(egui::Margin::symmetric(4, 0))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(entry.severity.label())
                                                                .monospace()
                                                                .strong()
                                                                .size(9.5)
                                                                .color(sev_col),
                                                        );
                                                    });

                                                ui.label(
                                                    RichText::new(&entry.category)
                                                        .monospace()
                                                        .strong()
                                                        .size(10.5)
                                                        .color(theme::TEXT_SECONDARY),
                                                );

                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(84.0, 17.0),
                                                    egui::Layout::left_to_right(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.set_clip_rect(ui.max_rect());
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&entry.source_name)
                                                                    .monospace()
                                                                    .size(10.5)
                                                                    .color(theme::ACCENT_CYAN),
                                                            )
                                                            .truncate(),
                                                        );
                                                    },
                                                );

                                                let jump_reserve = if entry.target.is_some() {
                                                    48.0_f32
                                                } else {
                                                    4.0_f32
                                                };
                                                let msg_w = (ui.available_width() - jump_reserve)
                                                    .max(0.0);
                                                if msg_w >= 16.0 {
                                                    ui.allocate_ui_with_layout(
                                                        egui::vec2(msg_w, 17.0),
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.set_clip_rect(ui.max_rect());
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(&entry.message)
                                                                        .size(11.0)
                                                                        .color(theme::TEXT_PRIMARY),
                                                                )
                                                                .truncate(),
                                                            );
                                                        },
                                                    );
                                                }

                                                if let Some(target) = entry.target {
                                                    let target_exists = match target {
                                                        SyslogTarget::Node(nid) => {
                                                            sim.devices.contains_key(&nid)
                                                        }
                                                        SyslogTarget::Link(lid) => {
                                                            sim.links.contains_key(&lid)
                                                        }
                                                    };
                                                    let btn_col = if target_exists {
                                                        theme::ACCENT_CYAN
                                                    } else {
                                                        theme::TEXT_MUTED
                                                    };
                                                    let jump_resp = ui
                                                        .scope(|ui| {
                                                            ui.spacing_mut().button_padding =
                                                                egui::vec2(6.0, 1.0);
                                                            ui.add_enabled(
                                                                target_exists,
                                                                egui::Button::new(
                                                                    RichText::new("Jump")
                                                                        .size(10.0)
                                                                        .strong()
                                                                        .color(btn_col),
                                                                )
                                                                .fill(
                                                                    Color32::from_rgba_unmultiplied(
                                                                        btn_col.r(),
                                                                        btn_col.g(),
                                                                        btn_col.b(),
                                                                        26,
                                                                    ),
                                                                )
                                                                .stroke(Stroke::new(
                                                                    1.0_f32, btn_col,
                                                                ))
                                                                .corner_radius(CornerRadius::same(
                                                                    4,
                                                                ))
                                                                .min_size(egui::vec2(38.0, 17.0)),
                                                            )
                                                            .on_disabled_hover_text(
                                                                "Target device or link was deleted",
                                                            )
                                                        })
                                                        .inner;
                                                    if jump_resp.clicked() && target_exists {
                                                        action = match target {
                                                            SyslogTarget::Node(nid) => {
                                                                EventLogAction::JumpToNode(nid)
                                                            }
                                                            SyslogTarget::Link(lid) => {
                                                                EventLogAction::JumpToLink(lid)
                                                            }
                                                        };
                                                    }
                                                }
                                            });
                                        });
                                }
                            });
                    });
            },
        );
    });

    action
}

fn format_node_name(sim: &Simulation, nid: NodeId) -> String {
    sim.devices
        .get(&nid)
        .map(|d| d.name.clone())
        .unwrap_or_else(|| "[Deleted Device]".to_string())
}

fn format_link_label(sim: &Simulation, lid: LinkId) -> String {
    sim.links
        .get(&lid)
        .map(|l| {
            let a = sim
                .devices
                .get(&l.node_a)
                .map(|d| d.name.as_str())
                .unwrap_or("[Deleted]");
            let b = sim
                .devices
                .get(&l.node_b)
                .map(|d| d.name.as_str())
                .unwrap_or("[Deleted]");
            format!("{a} <-> {b}")
        })
        .unwrap_or_else(|| "[Deleted Link]".to_string())
}

fn rule_has_missing_target(sim: &Simulation, rule: &AutomationRule) -> bool {
    let trigger_missing = match &rule.trigger {
        RuleTrigger::NodeLostPower(nid)
        | RuleTrigger::BreakerTripped(nid)
        | RuleTrigger::DdosDetected(nid)
        | RuleTrigger::UpsBatteryBelow { ups: nid, .. } => !sim.devices.contains_key(nid),
        RuleTrigger::LinkDown(lid) | RuleTrigger::LinkCongested { link: lid, .. } => {
            !sim.links.contains_key(lid)
        }
    };
    let action_missing = match &rule.action {
        RuleAction::SetPowerSwitch { node, .. }
        | RuleAction::ResetAllBreakers(node)
        | RuleAction::ToggleWafShield { node, .. }
        | RuleAction::SwitchWanToBackup(node) => !sim.devices.contains_key(node),
        RuleAction::LogNocAlert(_) => false,
    };
    trigger_missing || action_missing
}

fn trigger_node_priority(kind: TriggerKindDraft, dev_kind: NodeKind) -> u8 {
    match kind {
        TriggerKindDraft::NodeLostPower => match dev_kind {
            NodeKind::PowerSource => 0,
            NodeKind::Ups | NodeKind::Pdu | NodeKind::Ats | NodeKind::DieselGenerator => 1,
            _ => 2,
        },
        TriggerKindDraft::BreakerTripped => match dev_kind {
            NodeKind::CircuitBreaker => 0,
            NodeKind::Pdu | NodeKind::Ups => 1,
            _ => 2,
        },
        TriggerKindDraft::DdosDetected => match dev_kind {
            NodeKind::DdosWaf => 0,
            NodeKind::Firewall | NodeKind::Router | NodeKind::LoadBalancer => 1,
            _ => 2,
        },
        TriggerKindDraft::UpsBatteryBelow => match dev_kind {
            NodeKind::Ups => 0,
            _ => 2,
        },
        TriggerKindDraft::LinkDown | TriggerKindDraft::LinkCongested => 2,
    }
}

fn action_node_priority(sim: &Simulation, kind: ActionKindDraft, nid: NodeId) -> u8 {
    let Some(dev) = sim.devices.get(&nid) else {
        return 3;
    };
    match kind {
        ActionKindDraft::SetPowerSwitch => match dev.kind {
            NodeKind::DieselGenerator => 0,
            NodeKind::PowerSource | NodeKind::Pdu | NodeKind::Ups | NodeKind::Ats => 1,
            _ => 2,
        },
        ActionKindDraft::ResetAllBreakers => match dev.kind {
            NodeKind::CircuitBreaker => 0,
            NodeKind::Pdu | NodeKind::Ups => 1,
            _ => 2,
        },
        ActionKindDraft::ToggleWafShield => match dev.kind {
            NodeKind::DdosWaf => 0,
            NodeKind::Firewall => 1,
            _ => 2,
        },
        ActionKindDraft::SwitchWanToBackup => {
            if dev.wan_failover.is_some() {
                0
            } else if matches!(
                dev.kind,
                NodeKind::Router | NodeKind::Firewall | NodeKind::ModularCoreSwitch
            ) {
                1
            } else {
                2
            }
        }
        ActionKindDraft::LogNocAlert => 2,
    }
}

fn sorted_trigger_nodes(sim: &Simulation, kind: TriggerKindDraft) -> Vec<(NodeId, String)> {
    let mut items: Vec<(u8, String, NodeId)> = sim
        .devices
        .values()
        .filter(|d| !d.kind.is_passive())
        .map(|d| {
            (
                trigger_node_priority(kind, d.kind),
                format!("{} ({})", d.name, d.kind.short_prefix()),
                d.id,
            )
        })
        .collect();
    items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    items.into_iter().map(|(_, label, id)| (id, label)).collect()
}

fn sorted_action_nodes(sim: &Simulation, kind: ActionKindDraft) -> Vec<(NodeId, String)> {
    let mut items: Vec<(u8, String, NodeId)> = sim
        .devices
        .values()
        .filter(|d| !d.kind.is_passive())
        .map(|d| {
            (
                action_node_priority(sim, kind, d.id),
                format!("{} ({})", d.name, d.kind.short_prefix()),
                d.id,
            )
        })
        .collect();
    items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    items.into_iter().map(|(_, label, id)| (id, label)).collect()
}

fn sorted_links(sim: &Simulation) -> Vec<(LinkId, String)> {
    sim.links
        .keys()
        .copied()
        .map(|lid| (lid, format_link_label(sim, lid)))
        .collect()
}

fn format_rule_summary(sim: &Simulation, rule: &AutomationRule) -> String {
    let when_str = match &rule.trigger {
        RuleTrigger::NodeLostPower(nid) => format!("{} lost power", format_node_name(sim, *nid)),
        RuleTrigger::BreakerTripped(nid) => {
            format!("{} breaker tripped", format_node_name(sim, *nid))
        }
        RuleTrigger::LinkDown(lid) => format!("Link {} down", format_link_label(sim, *lid)),
        RuleTrigger::LinkCongested { link, pct } => {
            format!("Link {} >= {:.0}%", format_link_label(sim, *link), pct)
        }
        RuleTrigger::DdosDetected(nid) => format!("{} DDoS detected", format_node_name(sim, *nid)),
        RuleTrigger::UpsBatteryBelow { ups, pct } => {
            format!("{} battery <= {:.0}%", format_node_name(sim, *ups), pct)
        }
    };
    let then_str = match &rule.action {
        RuleAction::SetPowerSwitch { node, on } => format!(
            "{} power {}",
            format_node_name(sim, *node),
            if *on { "ON" } else { "OFF" }
        ),
        RuleAction::ResetAllBreakers(nid) => {
            format!("Reset breakers on {}", format_node_name(sim, *nid))
        }
        RuleAction::ToggleWafShield { node, on } => format!(
            "{} WAF shield {}",
            format_node_name(sim, *node),
            if *on { "ON" } else { "OFF" }
        ),
        RuleAction::SwitchWanToBackup(nid) => {
            format!("WAN failover to backup on {}", format_node_name(sim, *nid))
        }
        RuleAction::LogNocAlert(msg) => format!("Alert \"{}\"", msg),
    };
    format!("WHEN {when_str} -> THEN {then_str}")
}

/// Render the Automation & Playbooks tab inside the bottom drawer.
pub fn show_automation_tab(
    ui: &mut egui::Ui,
    sim: &mut Simulation,
    state: &mut NocPanelState,
) -> EventLogAction {
    let mut action = EventLogAction::None;

    let body_h = ui.available_height().max(40.0);
    let total_w = ui.available_width().max(320.0);
    let gap = 8.0_f32;
    let max_left = (total_w - gap - 150.0).max(160.0).min(960.0);
    let left_w = ((total_w - gap) * 0.58).clamp(160.0_f32.min(max_left), max_left);
    let right_w = (total_w - gap - left_w).max(150.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;

        // Left column (~58%): IF-THEN AUTOMATION RULES
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, body_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(theme::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_height((body_h - 10.0).max(24.0));

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("IF-THEN AUTOMATION RULES")
                                    .size(10.5)
                                    .strong()
                                    .color(theme::TEXT_SECONDARY),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} rule(s)",
                                            sim.automation_rules.len()
                                        ))
                                        .size(10.0)
                                        .color(theme::TEXT_MUTED),
                                    );
                                },
                            );
                        });
                        ui.add_space(4.0);

                        let scroll_h = ui.available_height().max(16.0);
                        egui::ScrollArea::vertical()
                            .id_salt("noc_automation_rules_scroll")
                            .min_scrolled_height(0.0)
                            .max_height(scroll_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Reconcile ALL draft targets against current topology so deleted
                                // or passive devices/links never linger in dropdown state.
                                let trig_nodes = sorted_trigger_nodes(sim, state.trigger_kind);
                                if state
                                    .trigger_node
                                    .is_none_or(|nid| !trig_nodes.iter().any(|(id, _)| *id == nid))
                                {
                                    state.trigger_node = trig_nodes.first().map(|(id, _)| *id);
                                }
                                let links = sorted_links(sim);
                                if state
                                    .trigger_link
                                    .is_none_or(|lid| !links.iter().any(|(id, _)| *id == lid))
                                {
                                    state.trigger_link = links.first().map(|(id, _)| *id);
                                }
                                let act_nodes = sorted_action_nodes(sim, state.action_kind);
                                if state
                                    .action_node
                                    .is_none_or(|nid| !act_nodes.iter().any(|(id, _)| *id == nid))
                                {
                                    state.action_node = act_nodes.first().map(|(id, _)| *id);
                                }

                                // Compact no-code Rule Builder card
                                egui::Frame::new()
                                    .fill(theme::BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.spacing_mut().item_spacing.y = 4.0;

                                        // Row 1: WHEN trigger
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            egui::Frame::new()
                                                .fill(Color32::from_rgba_unmultiplied(
                                                    251, 191, 36, 30,
                                                ))
                                                .stroke(Stroke::new(1.0_f32, theme::ACCENT_AMBER))
                                                .corner_radius(CornerRadius::same(3))
                                                .inner_margin(egui::Margin::symmetric(5, 1))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new("WHEN")
                                                            .monospace()
                                                            .strong()
                                                            .size(10.0)
                                                            .color(theme::ACCENT_AMBER),
                                                    );
                                                });

                                            let prev_trigger_kind = state.trigger_kind;
                                            egui::ComboBox::from_id_salt("noc_rule_trigger_kind")
                                                .selected_text(state.trigger_kind.label())
                                                .width(138.0)
                                                .show_ui(ui, |ui| {
                                                    for kind in TriggerKindDraft::ALL {
                                                        ui.selectable_value(
                                                            &mut state.trigger_kind,
                                                            kind,
                                                            kind.label(),
                                                        );
                                                    }
                                                });
                                            if state.trigger_kind != prev_trigger_kind {
                                                match state.trigger_kind {
                                                    TriggerKindDraft::LinkCongested => {
                                                        state.trigger_pct = 80.0;
                                                    }
                                                    TriggerKindDraft::UpsBatteryBelow => {
                                                        state.trigger_pct = 25.0;
                                                    }
                                                    _ => {}
                                                }
                                                let refreshed =
                                                    sorted_trigger_nodes(sim, state.trigger_kind);
                                                state.trigger_node =
                                                    refreshed.first().map(|(id, _)| *id);
                                                if state.trigger_kind.uses_link() {
                                                    state.trigger_link =
                                                        links.first().map(|(id, _)| *id);
                                                }
                                            }

                                            if state.trigger_kind.uses_link() {
                                                let selected_label = state
                                                    .trigger_link
                                                    .map(|lid| format_link_label(sim, lid))
                                                    .unwrap_or_else(|| "(no links)".to_string());
                                                egui::ComboBox::from_id_salt(
                                                    "noc_rule_trigger_link",
                                                )
                                                .selected_text(selected_label)
                                                .width(160.0)
                                                .show_ui(ui, |ui| {
                                                    for (lid, label) in &links {
                                                        ui.selectable_value(
                                                            &mut state.trigger_link,
                                                            Some(*lid),
                                                            label.as_str(),
                                                        );
                                                    }
                                                });
                                            } else {
                                                let selected_label = state
                                                    .trigger_node
                                                    .map(|nid| format_node_name(sim, nid))
                                                    .unwrap_or_else(|| "(no devices)".to_string());
                                                egui::ComboBox::from_id_salt(
                                                    "noc_rule_trigger_node",
                                                )
                                                .selected_text(selected_label)
                                                .width(150.0)
                                                .show_ui(ui, |ui| {
                                                    for (nid, label) in &trig_nodes {
                                                        ui.selectable_value(
                                                            &mut state.trigger_node,
                                                            Some(*nid),
                                                            label.as_str(),
                                                        );
                                                    }
                                                });
                                            }

                                            if state.trigger_kind.uses_pct() {
                                                let cmp = if state.trigger_kind
                                                    == TriggerKindDraft::LinkCongested
                                                {
                                                    ">="
                                                } else {
                                                    "<="
                                                };
                                                ui.label(
                                                    RichText::new(cmp)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(theme::TEXT_SECONDARY),
                                                );
                                                ui.add(
                                                    egui::DragValue::new(&mut state.trigger_pct)
                                                        .range(0.0_f32..=100.0_f32)
                                                        .speed(1.0_f64)
                                                        .max_decimals(0)
                                                        .suffix("%"),
                                                );
                                            }
                                        });

                                        // Row 2: THEN action
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            egui::Frame::new()
                                                .fill(Color32::from_rgba_unmultiplied(
                                                    52, 211, 153, 30,
                                                ))
                                                .stroke(Stroke::new(1.0_f32, theme::ACCENT_EMERALD))
                                                .corner_radius(CornerRadius::same(3))
                                                .inner_margin(egui::Margin::symmetric(5, 1))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new("THEN")
                                                            .monospace()
                                                            .strong()
                                                            .size(10.0)
                                                            .color(theme::ACCENT_EMERALD),
                                                    );
                                                });

                                            let prev_action_kind = state.action_kind;
                                            egui::ComboBox::from_id_salt("noc_rule_action_kind")
                                                .selected_text(state.action_kind.label())
                                                .width(150.0)
                                                .show_ui(ui, |ui| {
                                                    for kind in ActionKindDraft::ALL {
                                                        ui.selectable_value(
                                                            &mut state.action_kind,
                                                            kind,
                                                            kind.label(),
                                                        );
                                                    }
                                                });
                                            if state.action_kind != prev_action_kind {
                                                let refreshed =
                                                    sorted_action_nodes(sim, state.action_kind);
                                                state.action_node =
                                                    refreshed.first().map(|(id, _)| *id);
                                            }

                                            if state.action_kind == ActionKindDraft::LogNocAlert {
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut state.action_alert_msg,
                                                    )
                                                    .hint_text(
                                                        RichText::new("Alert message...")
                                                            .color(theme::TEXT_PLACEHOLDER),
                                                    )
                                                    .desired_width(175.0),
                                                );
                                            } else {
                                                let selected_label = state
                                                    .action_node
                                                    .map(|nid| format_node_name(sim, nid))
                                                    .unwrap_or_else(|| "(no devices)".to_string());
                                                egui::ComboBox::from_id_salt(
                                                    "noc_rule_action_node",
                                                )
                                                .selected_text(selected_label)
                                                .width(150.0)
                                                .show_ui(ui, |ui| {
                                                    for (nid, label) in &act_nodes {
                                                        ui.selectable_value(
                                                            &mut state.action_node,
                                                            Some(*nid),
                                                            label.as_str(),
                                                        );
                                                    }
                                                });

                                                if matches!(
                                                    state.action_kind,
                                                    ActionKindDraft::SetPowerSwitch
                                                        | ActionKindDraft::ToggleWafShield
                                                ) {
                                                    let state_col = if state.action_on {
                                                        theme::ACCENT_EMERALD
                                                    } else {
                                                        theme::ACCENT_ROSE
                                                    };
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new(if state.action_on {
                                                                    "ON"
                                                                } else {
                                                                    "OFF"
                                                                })
                                                                .monospace()
                                                                .strong()
                                                                .size(10.5)
                                                                .color(state_col),
                                                            )
                                                            .fill(Color32::from_rgba_unmultiplied(
                                                                state_col.r(),
                                                                state_col.g(),
                                                                state_col.b(),
                                                                30,
                                                            ))
                                                            .stroke(Stroke::new(1.0_f32, state_col))
                                                            .corner_radius(CornerRadius::same(4))
                                                            .min_size(egui::vec2(38.0, 20.0)),
                                                        )
                                                        .clicked()
                                                    {
                                                        state.action_on = !state.action_on;
                                                    }
                                                }
                                            }
                                        });

                                        // Row 3: Rule name + Cooldown + Add Rule button
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.rule_name)
                                                    .hint_text(
                                                        RichText::new("Rule name (optional)")
                                                            .color(theme::TEXT_PLACEHOLDER),
                                                    )
                                                    .desired_width(145.0),
                                            );
                                            ui.label(
                                                RichText::new("Cooldown")
                                                    .size(10.5)
                                                    .color(theme::TEXT_SECONDARY),
                                            );
                                            ui.add(
                                                egui::DragValue::new(&mut state.cooldown_ticks)
                                                    .range(1_u64..=10_000_u64)
                                                    .speed(5.0_f64)
                                                    .suffix("t"),
                                            );

                                            let draft_check = build_rule_from_draft(sim, state);
                                            let can_add = draft_check.is_ok();
                                            let add_btn = egui::Button::new(
                                                RichText::new("+ Add Rule")
                                                    .size(11.0)
                                                    .strong()
                                                    .color(if can_add {
                                                        Color32::WHITE
                                                    } else {
                                                        theme::TEXT_MUTED
                                                    }),
                                            )
                                            .fill(if can_add {
                                                Color32::from_rgba_unmultiplied(56, 189, 248, 56)
                                            } else {
                                                theme::BG_INPUT
                                            })
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                if can_add {
                                                    theme::ACCENT_CYAN
                                                } else {
                                                    theme::BORDER_SUBTLE
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(4));
                                            let add_resp = ui.add_enabled(can_add, add_btn);
                                            let add_resp = if let Err(reason) = &draft_check {
                                                add_resp.on_disabled_hover_text(reason.as_str())
                                            } else {
                                                add_resp
                                            };
                                            if add_resp.clicked() {
                                                if let Ok((trigger, rule_action)) = draft_check {
                                                    let rid = sim.add_automation_rule(
                                                        state.rule_name.clone(),
                                                        trigger,
                                                        rule_action,
                                                        state.cooldown_ticks,
                                                    );
                                                    state.rule_name.clear();
                                                    action = EventLogAction::Toast(
                                                        format!("Added automation rule {rid}"),
                                                        theme::ACCENT_EMERALD,
                                                    );
                                                }
                                            }
                                            if let Err(reason) = build_rule_from_draft(sim, state) {
                                                ui.label(
                                                    RichText::new(reason)
                                                        .size(10.0)
                                                        .color(theme::ACCENT_AMBER),
                                                );
                                            }
                                        });
                                    });

                                ui.add_space(6.0);

                                // Active rules list
                                if sim.automation_rules.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "No automation rules yet. Create a WHEN -> THEN rule above to automate failover, breaker resets, WAF shields, or NOC alerts.",
                                        )
                                        .size(11.0)
                                        .color(theme::TEXT_MUTED),
                                    );
                                } else {
                                    let rule_snapshots: Vec<(
                                        RuleId,
                                        String,
                                        bool,
                                        String,
                                        u64,
                                        u64,
                                        bool,
                                    )> = sim
                                        .automation_rules
                                        .values()
                                        .map(|r| {
                                            (
                                                r.id,
                                                r.name.clone(),
                                                r.enabled,
                                                format_rule_summary(sim, r),
                                                r.fire_count,
                                                r.cooldown_ticks,
                                                rule_has_missing_target(sim, r),
                                            )
                                        })
                                        .collect();

                                    let mut toggles: Vec<(RuleId, bool)> = Vec::new();
                                    let mut delete_id: Option<RuleId> = None;

                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    for (
                                        rid,
                                        name,
                                        mut enabled,
                                        summary_text,
                                        fires,
                                        cooldown,
                                        missing_target,
                                    ) in rule_snapshots
                                    {
                                        let card_fill = if enabled && !missing_target {
                                            theme::BG_CARD
                                        } else {
                                            Color32::from_rgba_unmultiplied(17, 24, 39, 180)
                                        };
                                        let card_border = if missing_target {
                                            theme::ACCENT_AMBER
                                        } else {
                                            theme::BORDER_SUBTLE
                                        };
                                        egui::Frame::new()
                                            .fill(card_fill)
                                            .stroke(Stroke::new(1.0_f32, card_border))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(egui::Margin::symmetric(7, 4))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    if ui.checkbox(&mut enabled, "").changed() {
                                                        toggles.push((rid, enabled));
                                                    }

                                                    let right_reserve = if missing_target {
                                                        224.0_f32
                                                    } else {
                                                        166.0_f32
                                                    };
                                                    let text_w =
                                                        (ui.available_width() - right_reserve)
                                                            .max(32.0);
                                                    ui.allocate_ui_with_layout(
                                                        egui::vec2(text_w, 18.0),
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.set_clip_rect(ui.max_rect());
                                                            let full_line =
                                                                format!("{name} • {summary_text}");
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(full_line)
                                                                        .size(11.0)
                                                                        .color(
                                                                            if missing_target {
                                                                                theme::ACCENT_AMBER
                                                                            } else if enabled {
                                                                                theme::TEXT_PRIMARY
                                                                            } else {
                                                                                theme::TEXT_MUTED
                                                                            },
                                                                        ),
                                                                )
                                                                .truncate(),
                                                            );
                                                        },
                                                    );

                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(
                                                                        RichText::new("x")
                                                                            .size(10.5)
                                                                            .strong()
                                                                            .color(
                                                                                theme::ACCENT_RED,
                                                                            ),
                                                                    )
                                                                    .fill(
                                                                        Color32::from_rgba_unmultiplied(
                                                                            239, 68, 68, 24,
                                                                        ),
                                                                    )
                                                                    .stroke(Stroke::new(
                                                                        1.0_f32,
                                                                        theme::ACCENT_RED,
                                                                    ))
                                                                    .corner_radius(
                                                                        CornerRadius::same(4),
                                                                    )
                                                                    .min_size(egui::vec2(
                                                                        20.0, 18.0,
                                                                    )),
                                                                )
                                                                .on_hover_text("Delete rule")
                                                                .clicked()
                                                            {
                                                                delete_id = Some(rid);
                                                            }

                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "cd {cooldown}t"
                                                                ))
                                                                .monospace()
                                                                .size(9.5)
                                                                .color(theme::TEXT_MUTED),
                                                            );

                                                            let fire_col = if fires > 0 {
                                                                theme::ACCENT_EMERALD
                                                            } else {
                                                                theme::TEXT_MUTED
                                                            };
                                                            egui::Frame::new()
                                                                .fill(
                                                                    Color32::from_rgba_unmultiplied(
                                                                        fire_col.r(),
                                                                        fire_col.g(),
                                                                        fire_col.b(),
                                                                        26,
                                                                    ),
                                                                )
                                                                .stroke(Stroke::new(
                                                                    1.0_f32, fire_col,
                                                                ))
                                                                .corner_radius(CornerRadius::same(
                                                                    4,
                                                                ))
                                                                .inner_margin(
                                                                    egui::Margin::symmetric(5, 0),
                                                                )
                                                                .show(ui, |ui| {
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "fired {fires}x"
                                                                        ))
                                                                        .monospace()
                                                                        .size(9.5)
                                                                        .color(fire_col),
                                                                    );
                                                                });

                                                            if missing_target {
                                                                egui::Frame::new()
                                                                    .fill(
                                                                        Color32::from_rgba_unmultiplied(
                                                                            251, 191, 36, 28,
                                                                        ),
                                                                    )
                                                                    .stroke(Stroke::new(
                                                                        1.0_f32,
                                                                        theme::ACCENT_AMBER,
                                                                    ))
                                                                    .corner_radius(
                                                                        CornerRadius::same(4),
                                                                    )
                                                                    .inner_margin(
                                                                        egui::Margin::symmetric(
                                                                            5, 0,
                                                                        ),
                                                                    )
                                                                    .show(ui, |ui| {
                                                                        ui.label(
                                                                            RichText::new(
                                                                                "MISSING",
                                                                            )
                                                                            .monospace()
                                                                            .strong()
                                                                            .size(9.2)
                                                                            .color(
                                                                                theme::ACCENT_AMBER,
                                                                            ),
                                                                        )
                                                                        .on_hover_text(
                                                                            "Target device or link was deleted",
                                                                        );
                                                                    });
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                    }

                                    for (rid, en) in toggles {
                                        sim.set_automation_rule_enabled(rid, en);
                                    }
                                    if let Some(rid) = delete_id {
                                        sim.remove_automation_rule(rid);
                                        action = EventLogAction::Toast(
                                            format!("Removed automation rule {rid}"),
                                            theme::TEXT_SECONDARY,
                                        );
                                    }
                                }
                            });
                    });
            },
        );

        // Right column (~42%): PROVISIONING PLAYBOOKS shelf
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, body_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(theme::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_height((body_h - 10.0).max(24.0));

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("PROVISIONING PLAYBOOKS")
                                    .size(10.5)
                                    .strong()
                                    .color(theme::TEXT_SECONDARY),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new("1-click • Undoable")
                                            .size(10.0)
                                            .color(theme::TEXT_MUTED),
                                    );
                                },
                            );
                        });
                        ui.add_space(4.0);

                        let shelf_h = ui.available_height().max(16.0);
                        egui::ScrollArea::vertical()
                            .id_salt("noc_playbooks_scroll")
                            .min_scrolled_height(0.0)
                            .max_height(shelf_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                for kind in PlaybookKind::ALL {
                                    let accent = playbook_accent(kind);
                                    egui::Frame::new()
                                        .fill(theme::BG_CARD)
                                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(egui::Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                paint_status_dot(ui, accent, 3.5);
                                                let btn_reserve = 50.0_f32;
                                                let title_w =
                                                    (ui.available_width() - btn_reserve).max(40.0);
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(title_w, 18.0),
                                                    egui::Layout::left_to_right(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.set_clip_rect(ui.max_rect());
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(kind.title())
                                                                    .size(11.5)
                                                                    .strong()
                                                                    .color(theme::TEXT_PRIMARY),
                                                            )
                                                            .truncate(),
                                                        );
                                                    },
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        let run_resp = ui
                                                            .scope(|ui| {
                                                                ui.spacing_mut().button_padding =
                                                                    egui::vec2(8.0, 1.5);
                                                                ui.add(
                                                                    egui::Button::new(
                                                                        RichText::new("Run")
                                                                            .size(10.5)
                                                                            .strong()
                                                                            .color(accent),
                                                                    )
                                                                    .fill(
                                                                        Color32::from_rgba_unmultiplied(
                                                                            accent.r(),
                                                                            accent.g(),
                                                                            accent.b(),
                                                                            32,
                                                                        ),
                                                                    )
                                                                    .stroke(Stroke::new(
                                                                        1.0_f32, accent,
                                                                    ))
                                                                    .corner_radius(
                                                                        CornerRadius::same(4),
                                                                    )
                                                                    .min_size(egui::vec2(
                                                                        40.0, 19.0,
                                                                    )),
                                                                )
                                                            })
                                                            .inner;
                                                        if run_resp.clicked() {
                                                            action =
                                                                EventLogAction::ExecutePlaybook(
                                                                    kind,
                                                                );
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(1.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(kind.description())
                                                        .size(10.5)
                                                        .color(theme::TEXT_SECONDARY),
                                                )
                                                .truncate(),
                                            );
                                        });
                                }
                            });
                    });
            },
        );
    });

    action
}

fn build_rule_from_draft(
    sim: &Simulation,
    state: &NocPanelState,
) -> Result<(RuleTrigger, RuleAction), String> {
    let valid_node = |opt: Option<NodeId>, msg: &str| -> Result<NodeId, String> {
        let nid = opt.ok_or_else(|| msg.to_string())?;
        if sim.devices.get(&nid).is_some_and(|d| !d.kind.is_passive()) {
            Ok(nid)
        } else {
            Err(msg.to_string())
        }
    };
    let valid_link = |opt: Option<LinkId>, msg: &str| -> Result<LinkId, String> {
        let lid = opt.ok_or_else(|| msg.to_string())?;
        if sim.links.contains_key(&lid) {
            Ok(lid)
        } else {
            Err(msg.to_string())
        }
    };

    let trigger = match state.trigger_kind {
        TriggerKindDraft::NodeLostPower => {
            let nid = valid_node(state.trigger_node, "Add a device to select a trigger target")?;
            RuleTrigger::NodeLostPower(nid)
        }
        TriggerKindDraft::BreakerTripped => {
            let nid = valid_node(state.trigger_node, "Add a device to select a breaker trigger")?;
            RuleTrigger::BreakerTripped(nid)
        }
        TriggerKindDraft::LinkDown => {
            let lid = valid_link(state.trigger_link, "Connect a cable to select a link trigger")?;
            RuleTrigger::LinkDown(lid)
        }
        TriggerKindDraft::LinkCongested => {
            let lid = valid_link(
                state.trigger_link,
                "Connect a cable to select a congestion trigger",
            )?;
            RuleTrigger::LinkCongested {
                link: lid,
                pct: state.trigger_pct.clamp(0.0, 100.0),
            }
        }
        TriggerKindDraft::DdosDetected => {
            let nid = valid_node(state.trigger_node, "Add a device to select a DDoS trigger")?;
            RuleTrigger::DdosDetected(nid)
        }
        TriggerKindDraft::UpsBatteryBelow => {
            let nid = valid_node(state.trigger_node, "Add a UPS device to select a battery trigger")?;
            RuleTrigger::UpsBatteryBelow {
                ups: nid,
                pct: state.trigger_pct.clamp(0.0, 100.0),
            }
        }
    };

    let rule_action = match state.action_kind {
        ActionKindDraft::SetPowerSwitch => {
            let nid = valid_node(state.action_node, "Add a device to select a power action target")?;
            RuleAction::SetPowerSwitch {
                node: nid,
                on: state.action_on,
            }
        }
        ActionKindDraft::ResetAllBreakers => {
            let nid = valid_node(state.action_node, "Add a device to select a breaker target")?;
            RuleAction::ResetAllBreakers(nid)
        }
        ActionKindDraft::ToggleWafShield => {
            let nid = valid_node(state.action_node, "Add a device to select a WAF target")?;
            RuleAction::ToggleWafShield {
                node: nid,
                on: state.action_on,
            }
        }
        ActionKindDraft::SwitchWanToBackup => {
            let nid = valid_node(state.action_node, "Add a router to select a WAN target")?;
            RuleAction::SwitchWanToBackup(nid)
        }
        ActionKindDraft::LogNocAlert => {
            let msg = state.action_alert_msg.trim();
            if msg.is_empty() {
                return Err("Enter a non-empty NOC alert message".to_string());
            }
            RuleAction::LogNocAlert(msg.to_string())
        }
    };

    Ok((trigger, rule_action))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_log::{show_event_log_drawer, BottomDrawerTab, EventLogState};

    #[test]
    fn noc_syslog_tab_renders_kpis_links_and_syslog_cleanly() {
        let mut sim = Simulation::with_starter_topology();
        let any_node = *sim.devices.keys().next().unwrap();
        let any_link = *sim.links.keys().next().unwrap();
        sim.push_syslog(
            SyslogSeverity::Info,
            "DHCP",
            "RTR-1",
            "Assigned 192.168.1.100 to PC-1",
            Some(SyslogTarget::Node(any_node)),
        );
        sim.push_syslog(
            SyslogSeverity::Warn,
            "POWER",
            "UPS-1",
            "Running on battery (25%)",
            Some(SyslogTarget::Node(any_node)),
        );
        sim.push_syslog(
            SyslogSeverity::Critical,
            "LINK",
            "SW-1",
            "Uplink congested above 90%",
            Some(SyslogTarget::Link(any_link)),
        );

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut state = EventLogState {
            open: true,
            active_tab: BottomDrawerTab::NocSyslog,
            ..Default::default()
        };

        for filter in [
            SyslogFilter::All,
            SyslogFilter::Info,
            SyslogFilter::Warn,
            SyslogFilter::Critical,
        ] {
            state.noc.syslog_filter = filter;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1280.0, 800.0),
            ));
            let mut out = EventLogAction::None;
            let _ = ctx.run(raw, |ctx| {
                out = show_event_log_drawer(ctx, &mut sim, &mut state);
            });
            assert_eq!(out, EventLogAction::None);
        }
    }

    #[test]
    fn automation_tab_renders_builder_rules_and_playbooks_cleanly() {
        let mut sim = Simulation::with_starter_topology();
        let mains = sim
            .devices
            .values()
            .find(|d| d.kind == NodeKind::PowerSource)
            .map(|d| d.id)
            .unwrap();
        let ups = sim
            .devices
            .values()
            .find(|d| d.kind == NodeKind::Ups)
            .map(|d| d.id)
            .unwrap();
        let any_link = *sim.links.keys().next().unwrap();

        sim.add_automation_rule(
            "Mains Alert".to_string(),
            RuleTrigger::NodeLostPower(mains),
            RuleAction::LogNocAlert("Mains offline".to_string()),
            60,
        );
        sim.add_automation_rule(
            "Uplink Monitor".to_string(),
            RuleTrigger::LinkCongested {
                link: any_link,
                pct: 85.0,
            },
            RuleAction::SetPowerSwitch {
                node: ups,
                on: true,
            },
            45,
        );

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut state = EventLogState {
            open: true,
            active_tab: BottomDrawerTab::Automation,
            ..Default::default()
        };

        // Render across multiple draft trigger/action configurations to ensure no panics
        for (tk, ak) in [
            (
                TriggerKindDraft::NodeLostPower,
                ActionKindDraft::SetPowerSwitch,
            ),
            (
                TriggerKindDraft::LinkCongested,
                ActionKindDraft::LogNocAlert,
            ),
            (
                TriggerKindDraft::UpsBatteryBelow,
                ActionKindDraft::ToggleWafShield,
            ),
            (
                TriggerKindDraft::BreakerTripped,
                ActionKindDraft::ResetAllBreakers,
            ),
            (
                TriggerKindDraft::DdosDetected,
                ActionKindDraft::SwitchWanToBackup,
            ),
        ] {
            state.noc.trigger_kind = tk;
            state.noc.action_kind = ak;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1280.0, 800.0),
            ));
            let mut out = EventLogAction::None;
            let _ = ctx.run(raw, |ctx| {
                out = show_event_log_drawer(ctx, &mut sim, &mut state);
            });
            assert_eq!(out, EventLogAction::None);
        }
    }

    #[test]
    fn noc_and_automation_tabs_handle_empty_topology_cleanly() {
        let mut sim = Simulation::new();
        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);

        for tab in [BottomDrawerTab::NocSyslog, BottomDrawerTab::Automation] {
            let mut state = EventLogState {
                open: true,
                active_tab: tab,
                ..Default::default()
            };
            for tk in TriggerKindDraft::ALL {
                for ak in ActionKindDraft::ALL {
                    state.noc.trigger_kind = tk;
                    state.noc.action_kind = ak;
                    let mut raw = egui::RawInput::default();
                    raw.screen_rect = Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::Vec2::new(1000.0, 700.0),
                    ));
                    let mut out = EventLogAction::None;
                    let _ = ctx.run(raw, |ctx| {
                        out = show_event_log_drawer(ctx, &mut sim, &mut state);
                    });
                    assert_eq!(out, EventLogAction::None);
                    assert!(
                        build_rule_from_draft(&sim, &state.noc).is_err(),
                        "empty topology should disallow creating rule for {tk:?}/{ak:?}"
                    );
                }
            }
            assert_eq!(state.noc.trigger_node, None);
            assert_eq!(state.noc.trigger_link, None);
            assert_eq!(state.noc.action_node, None);
        }
    }

    #[test]
    fn noc_and_automation_resilient_to_deleted_targets() {
        let mut sim = Simulation::with_starter_topology();
        let node_id = *sim.devices.keys().next().unwrap();
        let link_id = *sim.links.keys().next().unwrap();

        let r1 = sim.add_automation_rule(
            "Power Watch".to_string(),
            RuleTrigger::NodeLostPower(node_id),
            RuleAction::SetPowerSwitch {
                node: node_id,
                on: true,
            },
            30,
        );
        let r2 = sim.add_automation_rule(
            "Link Watch".to_string(),
            RuleTrigger::LinkDown(link_id),
            RuleAction::LogNocAlert("Link dropped".to_string()),
            30,
        );
        sim.push_syslog(
            SyslogSeverity::Critical,
            "LINK",
            "SW-1",
            "Deleted link event",
            Some(SyslogTarget::Link(link_id)),
        );
        sim.push_syslog(
            SyslogSeverity::Warn,
            "POWER",
            "DEV-1",
            "Deleted node event",
            Some(SyslogTarget::Node(node_id)),
        );

        let mut state = EventLogState {
            open: true,
            active_tab: BottomDrawerTab::Automation,
            ..Default::default()
        };
        state.noc.trigger_node = Some(node_id);
        state.noc.trigger_link = Some(link_id);
        state.noc.action_node = Some(node_id);

        // Delete the referenced link and device
        sim.disconnect_link(link_id);
        sim.remove_device(node_id);

        // Also inject stale rules targeting non-existent IDs (e.g. from an imported topology)
        let stale_node = NodeId(99_999);
        let stale_link = LinkId(88_888);
        let r_stale_node = sim.add_automation_rule(
            "Stale Node Rule".to_string(),
            RuleTrigger::NodeLostPower(stale_node),
            RuleAction::SetPowerSwitch {
                node: stale_node,
                on: true,
            },
            30,
        );
        let r_stale_link = sim.add_automation_rule(
            "Stale Link Rule".to_string(),
            RuleTrigger::LinkDown(stale_link),
            RuleAction::LogNocAlert("Link dropped".to_string()),
            30,
        );

        // Verify summaries never display broken raw IDs
        let s1 = format_rule_summary(&sim, &sim.automation_rules[&r_stale_node]);
        let s2 = format_rule_summary(&sim, &sim.automation_rules[&r_stale_link]);
        assert!(s1.contains("[Deleted Device]"), "unexpected summary: {s1}");
        assert!(!s1.contains("Node#"), "must not expose raw Node# ID: {s1}");
        assert!(s2.contains("[Deleted Link]"), "unexpected summary: {s2}");
        assert!(!s2.contains("Link#"), "must not expose raw Link# ID: {s2}");
        assert!(rule_has_missing_target(&sim, &sim.automation_rules[&r_stale_node]));
        assert!(rule_has_missing_target(&sim, &sim.automation_rules[&r_stale_link]));
        let _ = (r1, r2);

        // Render both tabs and confirm stale draft targets are reconciled away cleanly
        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        for tab in [BottomDrawerTab::Automation, BottomDrawerTab::NocSyslog] {
            state.active_tab = tab;
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1000.0, 700.0),
            ));
            let _ = ctx.run(raw, |ctx| {
                let _ = show_event_log_drawer(ctx, &mut sim, &mut state);
            });
        }
        assert_ne!(state.noc.trigger_node, Some(node_id));
        assert_ne!(state.noc.trigger_link, Some(link_id));
        assert_ne!(state.noc.action_node, Some(node_id));
    }

    #[test]
    fn noc_drawer_layout_stable_at_narrow_1000px_and_min_120px_height() {
        let mut sim = Simulation::with_starter_topology();
        let any_node = *sim.devices.keys().next().unwrap();
        let any_link = *sim.links.keys().next().unwrap();
        for i in 0..12 {
            sim.push_syslog(
                SyslogSeverity::Warn,
                "POWER",
                "VERY-LONG-SOURCE-HOSTNAME-01",
                format!("Verbose syslog entry #{i} with long diagnostic payload to test truncation and Jump visibility"),
                Some(SyslogTarget::Node(any_node)),
            );
        }
        sim.add_automation_rule(
            "Long Automation Rule Name".to_string(),
            RuleTrigger::LinkCongested {
                link: any_link,
                pct: 80.0,
            },
            RuleAction::LogNocAlert("Congestion".to_string()),
            1200,
        );

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);

        for tab in [BottomDrawerTab::NocSyslog, BottomDrawerTab::Automation] {
            let mut state = EventLogState {
                open: true,
                active_tab: tab,
                ..Default::default()
            };
            let mut heights = Vec::new();
            for _ in 0..10 {
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1000.0, 120.0),
                ));
                let _ = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let used = match tab {
                            BottomDrawerTab::NocSyslog => {
                                show_noc_syslog_tab(ui, &mut sim, &mut state.noc);
                                ui.min_rect().height()
                            }
                            BottomDrawerTab::Automation => {
                                show_automation_tab(ui, &mut sim, &mut state.noc);
                                ui.min_rect().height()
                            }
                            BottomDrawerTab::PacketInspector => 0.0,
                        };
                        heights.push(used);
                    });
                });
            }
            let settled = heights[2];
            let last = *heights.last().unwrap();
            assert!(
                (last - settled).abs() < 1.0,
                "{tab:?}: layout height drifted at 1000x120! {heights:?}"
            );
            assert!(
                last <= 135.0,
                "{tab:?}: layout expanded excessively at 1000x120: {last}"
            );
        }
    }
}
