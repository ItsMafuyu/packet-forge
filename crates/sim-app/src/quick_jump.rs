use crate::theme;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Key, Layout, Order, RichText, Sense, Stroke,
    TextEdit, Vec2,
};
use sim_core::{FaultTarget, LinkId, NodeId, NoteId, RackId, Simulation, ZoneColor, ZoneId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickJumpAction {
    None,
    JumpToNode(NodeId),
    JumpToRack(RackId),
    JumpToLink(LinkId),
    JumpToZone(ZoneId),
    JumpToNote(NoteId),
    AddFloorZone,
    AddStickyNote,
    ToggleGridSnap,
    ToggleMinimap,
    FitToScreen,
    ResetView,
    OpenSaveAs,
    OpenLoad,
    SaveSelectionAsTemplate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultSection {
    Faults,
    Devices,
    Racks,
    Zones,
    Notes,
    Commands,
}

impl ResultSection {
    fn header(self) -> &'static str {
        match self {
            ResultSection::Faults => "LIVE FAULTS",
            ResultSection::Devices => "DEVICES & IPS",
            ResultSection::Racks => "SERVER RACKS",
            ResultSection::Zones => "FLOOR ZONES",
            ResultSection::Notes => "STICKY NOTES",
            ResultSection::Commands => "QUICK COMMANDS",
        }
    }
}

struct QuickJumpItem {
    section: ResultSection,
    badge: String,
    badge_color: Color32,
    title: String,
    subtitle: String,
    shortcut: Option<&'static str>,
    action: QuickJumpAction,
    score: u32,
}

pub struct QuickJumpDialog {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub faults_only: bool,
    focus_once: bool,
}

impl Default for QuickJumpDialog {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            selected_idx: 0,
            faults_only: false,
            focus_once: false,
        }
    }
}

impl QuickJumpDialog {
    pub fn open_all(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected_idx = 0;
        self.faults_only = false;
        self.focus_once = true;
    }

    pub fn open_faults(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected_idx = 0;
        self.faults_only = true;
        self.focus_once = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_once = false;
    }

    pub fn show(&mut self, ctx: &egui::Context, sim: &Simulation) -> QuickJumpAction {
        if !self.open {
            return QuickJumpAction::None;
        }

        // Escape always closes immediately
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.close();
            return QuickJumpAction::None;
        }

        let faults = sim.collect_faults();
        let fault_count = faults.len();
        let items = build_items(sim, &faults, &self.query, self.faults_only);

        if items.is_empty() {
            self.selected_idx = 0;
        } else if self.selected_idx >= items.len() {
            self.selected_idx = items.len() - 1;
        }

        // Keyboard navigation (Up / Down / Enter)
        let mut keyboard_moved = false;
        let mut execute_selected = false;
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                if !items.is_empty() {
                    self.selected_idx = (self.selected_idx + 1) % items.len();
                    keyboard_moved = true;
                }
            } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                if !items.is_empty() {
                    self.selected_idx = if self.selected_idx == 0 {
                        items.len() - 1
                    } else {
                        self.selected_idx - 1
                    };
                    keyboard_moved = true;
                }
            } else if i.consume_key(egui::Modifiers::NONE, Key::Enter) && !items.is_empty() {
                execute_selected = true;
            }
        });

        let mut chosen = QuickJumpAction::None;
        if execute_selected {
            if let Some(item) = items.get(self.selected_idx) {
                chosen = item.action.clone();
                self.close();
                return chosen;
            }
        }

        // Dimmed click-outside backdrop
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("packet_forge_quick_jump_backdrop"))
            .order(Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(6, 10, 18, 155),
                );
                if resp.clicked() {
                    self.close();
                }
            });

        if !self.open {
            return QuickJumpAction::None;
        }

        let modal_w = 560.0_f32.min(screen.width() - 32.0).max(320.0);
        let top_y = screen.top() + (screen.height() * 0.13).clamp(52.0, 120.0);

        egui::Area::new(egui::Id::new("packet_forge_quick_jump_modal"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, top_y - screen.top()))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(Stroke::new(1.2_f32, theme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(10))
                    .shadow(egui::Shadow {
                        offset: [0, 10],
                        blur: 28,
                        spread: 2,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 180),
                    })
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(modal_w);

                        // Top header bar: title + All / Faults toggle + Close
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("QUICK JUMP")
                                    .strong()
                                    .size(11.5)
                                    .color(theme::ACCENT_CYAN),
                            );
                            egui::Frame::new()
                                .fill(theme::BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(egui::Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("Ctrl+K")
                                            .monospace()
                                            .size(9.5)
                                            .color(theme::TEXT_MUTED),
                                    );
                                });
                            ui.add_space(4.0);

                            if ui
                                .selectable_label(
                                    !self.faults_only,
                                    RichText::new("All").size(11.0).color(if !self.faults_only {
                                        Color32::WHITE
                                    } else {
                                        theme::TEXT_SECONDARY
                                    }),
                                )
                                .clicked()
                            {
                                self.faults_only = false;
                                self.selected_idx = 0;
                            }

                            let faults_label = if fault_count > 0 {
                                format!("⚠ Faults ({fault_count})")
                            } else {
                                "Faults (0)".to_string()
                            };
                            let faults_col = if self.faults_only {
                                Color32::WHITE
                            } else if fault_count > 0 {
                                theme::ACCENT_AMBER
                            } else {
                                theme::ACCENT_EMERALD
                            };
                            if ui
                                .selectable_label(
                                    self.faults_only,
                                    RichText::new(faults_label).size(11.0).color(faults_col),
                                )
                                .clicked()
                            {
                                self.faults_only = true;
                                self.selected_idx = 0;
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .small_button(RichText::new("×").size(13.0))
                                    .on_hover_text("Close (Esc)")
                                    .clicked()
                                {
                                    self.close();
                                }
                                ui.label(
                                    RichText::new(format!("{} result(s)", items.len()))
                                        .size(10.5)
                                        .color(theme::TEXT_MUTED),
                                );
                            });
                        });

                        ui.add_space(8.0);

                        // Search box
                        let hint = if self.faults_only {
                            "Filter live power, breaker & link faults..."
                        } else {
                            "Jump to device, IP (e.g. 10.0.1.10), rack, zone, note, fault, or command..."
                        };
                        let search_resp = egui::Frame::new()
                            .fill(theme::BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, theme::ACCENT_CYAN))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.add(
                                    TextEdit::singleline(&mut self.query)
                                        .hint_text(
                                            RichText::new(hint).color(theme::TEXT_PLACEHOLDER),
                                        )
                                        .frame(false)
                                        .desired_width(f32::INFINITY)
                                        .font(FontId::proportional(14.0)),
                                )
                            })
                            .inner;

                        if self.focus_once {
                            search_resp.request_focus();
                            self.focus_once = false;
                        }
                        if search_resp.changed() {
                            self.selected_idx = 0;
                        }

                        ui.add_space(8.0);

                        // Results list
                        let max_list_h = (screen.height() * 0.52).clamp(180.0, 400.0);
                        egui::ScrollArea::vertical()
                            .id_salt("quick_jump_results_scroll")
                            .max_height(max_list_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                if items.is_empty() {
                                    ui.add_space(18.0);
                                    ui.vertical_centered(|ui| {
                                        let empty_msg = if self.faults_only && fault_count == 0 {
                                            "No active power, breaker, or link faults!"
                                        } else {
                                            "No matching devices, IPs, racks, zones, notes, or commands."
                                        };
                                        let empty_col = if self.faults_only && fault_count == 0 {
                                            theme::ACCENT_EMERALD
                                        } else {
                                            theme::TEXT_MUTED
                                        };
                                        ui.label(RichText::new(empty_msg).size(12.5).color(empty_col));
                                    });
                                    ui.add_space(18.0);
                                    return;
                                }

                                let mut last_section: Option<ResultSection> = None;
                                for (idx, item) in items.iter().enumerate() {
                                    if last_section != Some(item.section) {
                                        if last_section.is_some() {
                                            ui.add_space(6.0);
                                        }
                                        ui.label(
                                            RichText::new(item.section.header())
                                                .size(10.0)
                                                .strong()
                                                .color(theme::TEXT_MUTED),
                                        );
                                        ui.add_space(2.0);
                                        last_section = Some(item.section);
                                    }

                                    let is_selected = idx == self.selected_idx;
                                    let row_h = 38.0;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), row_h),
                                        Sense::click(),
                                    );

                                    if is_selected && keyboard_moved {
                                        resp.scroll_to_me(Some(Align::Center));
                                    }

                                    let bg = if is_selected {
                                        Color32::from_rgba_unmultiplied(56, 189, 248, 34)
                                    } else if resp.hovered() {
                                        theme::BG_CARD_HOVER
                                    } else {
                                        theme::BG_CARD
                                    };
                                    let border = if is_selected {
                                        Stroke::new(1.2_f32, theme::ACCENT_CYAN)
                                    } else if resp.hovered() {
                                        Stroke::new(1.0_f32, theme::BORDER_STRONG)
                                    } else {
                                        Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
                                    };

                                    let painter = ui.painter();
                                    painter.rect(
                                        rect,
                                        CornerRadius::same(6),
                                        bg,
                                        border,
                                        egui::StrokeKind::Inside,
                                    );

                                    // Left accent bar for selected row
                                    if is_selected {
                                        let bar = egui::Rect::from_min_size(
                                            rect.min + Vec2::new(2.0, 5.0),
                                            Vec2::new(3.0, rect.height() - 10.0),
                                        );
                                        painter.rect_filled(
                                            bar,
                                            CornerRadius::same(2),
                                            theme::ACCENT_CYAN,
                                        );
                                    }

                                    // Badge pill on left
                                    let badge_w = 56.0;
                                    let badge_rect = egui::Rect::from_min_size(
                                        egui::pos2(rect.left() + 10.0, rect.center().y - 10.0),
                                        Vec2::new(badge_w, 20.0),
                                    );
                                    let badge_fill = Color32::from_rgba_unmultiplied(
                                        item.badge_color.r(),
                                        item.badge_color.g(),
                                        item.badge_color.b(),
                                        34,
                                    );
                                    painter.rect(
                                        badge_rect,
                                        CornerRadius::same(4),
                                        badge_fill,
                                        Stroke::new(1.0_f32, item.badge_color),
                                        egui::StrokeKind::Inside,
                                    );
                                    painter.text(
                                        badge_rect.center(),
                                        Align2::CENTER_CENTER,
                                        &item.badge,
                                        FontId::monospace(9.5),
                                        item.badge_color,
                                    );

                                    // Right shortcut pill (if any)
                                    let right_reserve = if let Some(sc) = item.shortcut {
                                        let sc_galley = painter.layout_no_wrap(
                                            sc.to_string(),
                                            FontId::monospace(10.0),
                                            theme::TEXT_SECONDARY,
                                        );
                                        let pill_w = sc_galley.size().x + 12.0;
                                        let pill_rect = egui::Rect::from_min_size(
                                            egui::pos2(
                                                rect.right() - pill_w - 10.0,
                                                rect.center().y - 9.5,
                                            ),
                                            Vec2::new(pill_w, 19.0),
                                        );
                                        painter.rect(
                                            pill_rect,
                                            CornerRadius::same(4),
                                            theme::BG_INPUT,
                                            Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                                            egui::StrokeKind::Inside,
                                        );
                                        painter.galley(
                                            egui::pos2(
                                                pill_rect.left() + 6.0,
                                                pill_rect.center().y - sc_galley.size().y * 0.5,
                                            ),
                                            sc_galley,
                                            theme::TEXT_SECONDARY,
                                        );
                                        pill_w + 18.0
                                    } else {
                                        12.0
                                    };

                                    let text_left = badge_rect.right() + 10.0;
                                    let text_max_w =
                                        (rect.right() - right_reserve - text_left).max(40.0);

                                    let clip_rect = egui::Rect::from_min_max(
                                        egui::pos2(text_left, rect.top() + 2.0),
                                        egui::pos2(text_left + text_max_w, rect.bottom() - 2.0),
                                    );
                                    let clipped_painter = painter.with_clip_rect(clip_rect);

                                    clipped_painter.text(
                                        egui::pos2(text_left, rect.top() + 12.5),
                                        Align2::LEFT_CENTER,
                                        &item.title,
                                        FontId::proportional(12.5),
                                        theme::TEXT_PRIMARY,
                                    );
                                    clipped_painter.text(
                                        egui::pos2(text_left, rect.bottom() - 10.5),
                                        Align2::LEFT_CENTER,
                                        &item.subtitle,
                                        FontId::proportional(10.5),
                                        theme::TEXT_SECONDARY,
                                    );

                                    if resp.hovered() && !keyboard_moved {
                                        self.selected_idx = idx;
                                    }
                                    if resp.clicked() {
                                        chosen = item.action.clone();
                                    }

                                    ui.add_space(3.0);
                                }
                            });

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Up/Down Navigate   Enter Jump / Run   Esc Close")
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                            );
                        });
                    });
            });

        if chosen != QuickJumpAction::None {
            self.close();
        }
        chosen
    }
}

fn zone_color_accent(c: ZoneColor) -> Color32 {
    match c {
        ZoneColor::Cyan => theme::ACCENT_CYAN,
        ZoneColor::Emerald => theme::ACCENT_EMERALD,
        ZoneColor::Amber => theme::ACCENT_AMBER,
        ZoneColor::Violet => theme::ACCENT_VIOLET,
        ZoneColor::Rose => theme::ACCENT_ROSE,
        ZoneColor::Slate => theme::TEXT_SECONDARY,
    }
}

/// Multi-token case-insensitive match scoring (higher = better match).
/// Returns `None` if any query token is missing from the combined haystack.
fn match_score(query: &str, primary: &str, secondary: &[&str]) -> Option<u32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(10);
    }

    let primary_low = primary.to_ascii_lowercase();
    let sec_joined = secondary
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");

    let mut score = 0_u32;
    for token in q.split_whitespace() {
        if primary_low == token {
            score += 120;
        } else if primary_low.starts_with(token) {
            score += 80;
        } else if primary_low.contains(token) {
            score += 50;
        } else if sec_joined.contains(token) {
            score += 30;
        } else {
            return None;
        }
    }
    Some(score)
}

fn build_items(
    sim: &Simulation,
    faults: &[sim_core::SimFault],
    query: &str,
    faults_only: bool,
) -> Vec<QuickJumpItem> {
    let mut out = Vec::new();

    // 1. Live Faults
    let mut fault_items = Vec::new();
    for fault in faults {
        let (target_extra, action) = match fault.target {
            FaultTarget::Node(nid) => {
                let extra = sim
                    .devices
                    .get(&nid)
                    .map(|d| {
                        let ips: Vec<String> = d
                            .ports
                            .iter()
                            .filter_map(|p| p.ip.map(|ip| ip.to_string()))
                            .collect();
                        format!("{} {} {}", d.name, d.hostname, ips.join(" "))
                    })
                    .unwrap_or_default();
                (extra, QuickJumpAction::JumpToNode(nid))
            }
            FaultTarget::Link(lid) => {
                let extra = sim
                    .links
                    .get(&lid)
                    .map(|l| {
                        let a = sim
                            .devices
                            .get(&l.node_a)
                            .map(|d| d.name.as_str())
                            .unwrap_or("?");
                        let b = sim
                            .devices
                            .get(&l.node_b)
                            .map(|d| d.name.as_str())
                            .unwrap_or("?");
                        format!("{a} {b} link cable")
                    })
                    .unwrap_or_default();
                (extra, QuickJumpAction::JumpToLink(lid))
            }
        };

        if let Some(score) = match_score(
            query,
            &fault.title,
            &[&fault.detail, &target_extra, "fault", "error", "warning"],
        ) {
            fault_items.push(QuickJumpItem {
                section: ResultSection::Faults,
                badge: if fault.is_critical {
                    "⚠ CRIT".to_string()
                } else {
                    "⚠ WARN".to_string()
                },
                badge_color: if fault.is_critical {
                    theme::ACCENT_RED
                } else {
                    theme::ACCENT_AMBER
                },
                title: fault.title.clone(),
                subtitle: fault.detail.clone(),
                shortcut: None,
                action,
                score: score + if fault.is_critical { 25 } else { 0 },
            });
        }
    }
    fault_items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    out.extend(fault_items);

    if faults_only {
        return out;
    }

    // 2. Devices (matches name, hostname, device type, and EVERY configured IP address!)
    let mut device_items = Vec::new();
    for dev in sim.devices.values() {
        let ips: Vec<String> = dev
            .ports
            .iter()
            .filter_map(|p| p.ip.map(|ip| ip.to_string()))
            .collect();
        let ip_joined = ips.join(", ");
        let dtype = dev.display_type();
        let loc = match dev.rack_mount {
            Some(m) => {
                let rname = sim
                    .racks
                    .get(&m.rack_id)
                    .map(|r| r.name.as_str())
                    .unwrap_or("Rack");
                format!("{rname} • {}U", m.slot_u)
            }
            None => "Floor".to_string(),
        };

        if let Some(score) = match_score(
            query,
            &dev.name,
            &[
                &dev.hostname,
                dtype,
                dev.kind.short_prefix(),
                &ip_joined,
                &loc,
            ],
        ) {
            let mut sub_parts = vec![dtype.to_string(), loc];
            if !dev.hostname.is_empty() && !dev.hostname.eq_ignore_ascii_case(&dev.name) {
                sub_parts.push(dev.hostname.clone());
            }
            if !ip_joined.is_empty() {
                sub_parts.push(ip_joined);
            }
            let badge = dev.kind.short_prefix().chars().take(6).collect::<String>();
            device_items.push(QuickJumpItem {
                section: ResultSection::Devices,
                badge,
                badge_color: theme::device_accent_for(dev),
                title: dev.name.clone(),
                subtitle: sub_parts.join("  •  "),
                shortcut: None,
                action: QuickJumpAction::JumpToNode(dev.id),
                score,
            });
        }
    }
    device_items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    out.extend(device_items);

    // 3. Racks (matches rack name & U-height)
    let mut rack_items = Vec::new();
    for rack in sim.racks.values() {
        let u_label = format!("{}U", rack.u_slots);
        let mounted_count = sim
            .devices
            .values()
            .filter(|d| d.rack_mount.is_some_and(|m| m.rack_id == rack.id))
            .count();
        if let Some(score) = match_score(query, &rack.name, &[&u_label, "rack", "cabinet"]) {
            rack_items.push(QuickJumpItem {
                section: ResultSection::Racks,
                badge: format!("{}U", rack.u_slots),
                badge_color: theme::ACCENT_CYAN,
                title: rack.name.clone(),
                subtitle: format!("{}U Server Rack  •  {} device(s)", rack.u_slots, mounted_count),
                shortcut: None,
                action: QuickJumpAction::JumpToRack(rack.id),
                score,
            });
        }
    }
    rack_items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    out.extend(rack_items);

    // 4. Floor Zones (matches title & color)
    let mut zone_items = Vec::new();
    for zone in sim.zones.values() {
        if let Some(score) = match_score(
            query,
            &zone.title,
            &["zone", "floor zone", "area", zone.color.label()],
        ) {
            zone_items.push(QuickJumpItem {
                section: ResultSection::Zones,
                badge: "ZONE".to_string(),
                badge_color: zone_color_accent(zone.color),
                title: zone.title.clone(),
                subtitle: format!(
                    "Floor Zone ({})  •  {:.0}×{:.0}",
                    zone.color.label(),
                    zone.size.x,
                    zone.size.y
                ),
                shortcut: None,
                action: QuickJumpAction::JumpToZone(zone.id),
                score,
            });
        }
    }
    zone_items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    out.extend(zone_items);

    // 5. Sticky Notes (matches title & note body)
    let mut note_items = Vec::new();
    for note in sim.notes.values() {
        if let Some(score) = match_score(
            query,
            &note.title,
            &[&note.body, "note", "sticky", note.color.label()],
        ) {
            let preview = note
                .body
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let subtitle = if preview.is_empty() {
                format!("Sticky Note ({})", note.color.label())
            } else {
                preview
            };
            note_items.push(QuickJumpItem {
                section: ResultSection::Notes,
                badge: "NOTE".to_string(),
                badge_color: zone_color_accent(note.color),
                title: note.title.clone(),
                subtitle,
                shortcut: None,
                action: QuickJumpAction::JumpToNote(note.id),
                score,
            });
        }
    }
    note_items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    out.extend(note_items);

    // 6. Quick Commands
    let commands: &[(&str, &str, &str, Option<&'static str>, QuickJumpAction)] = &[
        (
            "Add Floor Zone",
            "Create a colored floor zone box at viewport center",
            "zone area box annotation create new",
            None,
            QuickJumpAction::AddFloorZone,
        ),
        (
            "Add Sticky Note",
            "Place a movable sticky note at viewport center",
            "note annotation comment memo create new",
            None,
            QuickJumpAction::AddStickyNote,
        ),
        (
            "Toggle Grid Snap",
            "Toggle 20px world grid snapping (hold Alt while dragging to bypass)",
            "snap grid align toggle",
            Some("G"),
            QuickJumpAction::ToggleGridSnap,
        ),
        (
            "Toggle Minimap",
            "Show or hide the interactive corner overview minimap",
            "minimap map radar overview toggle",
            Some("M"),
            QuickJumpAction::ToggleMinimap,
        ),
        (
            "Fit Topology to Screen",
            "Zoom and center camera to frame all racks, devices & zones",
            "fit zoom frame all camera view",
            Some("F"),
            QuickJumpAction::FitToScreen,
        ),
        (
            "Reset Camera",
            "Reset zoom to 100% and return to world origin",
            "reset center view camera zoom 100",
            Some("Home"),
            QuickJumpAction::ResetView,
        ),
        (
            "Save Selection as Template",
            "Save currently selected racks & devices as a reusable prefab template",
            "template prefab save custom sub-topology",
            None,
            QuickJumpAction::SaveSelectionAsTemplate,
        ),
        (
            "Save As...",
            "Save topology to a new .json file",
            "save export json file",
            Some("Ctrl+Shift+S"),
            QuickJumpAction::OpenSaveAs,
        ),
        (
            "Load Topology...",
            "Open a saved .json topology file",
            "load open import json file",
            Some("Ctrl+O"),
            QuickJumpAction::OpenLoad,
        ),
    ];

    let mut cmd_items = Vec::new();
    for &(title, subtitle, keywords, shortcut, ref action) in commands {
        if let Some(score) = match_score(query, title, &[subtitle, keywords, "command"]) {
            cmd_items.push(QuickJumpItem {
                section: ResultSection::Commands,
                badge: "CMD".to_string(),
                badge_color: theme::ACCENT_VIOLET,
                title: title.to_string(),
                subtitle: subtitle.to_string(),
                shortcut,
                action: action.clone(),
                score,
            });
        }
    }
    cmd_items.sort_by(|a, b| b.score.cmp(&a.score));
    out.extend(cmd_items);

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::{Ipv4Addr, NodeKind, Vec2 as SimVec2};

    #[test]
    fn quick_jump_searches_ips_racks_zones_notes_faults_and_commands() {
        let mut sim = Simulation::with_starter_topology();
        // Add a floor zone and sticky note
        let zid = sim.add_zone(
            "Core Compute Zone",
            SimVec2::new(100.0, 200.0),
            SimVec2::new(400.0, 300.0),
            ZoneColor::Cyan,
        );
        let note_id = sim.add_note(
            "Maintenance Window",
            "Replace uplink fiber on Sunday",
            SimVec2::new(300.0, 100.0),
            ZoneColor::Amber,
        );
        // Add an unpowered PC with a specific secondary IP to trigger a live fault and IP search
        let nid = sim.add_device(NodeKind::Pc, SimVec2::new(-150.0, 50.0));
        if let Some(dev) = sim.device_mut(nid) {
            dev.ports[0].ip = Some(Ipv4Addr::new(10, 99, 42, 7));
        }

        let faults = sim.collect_faults();
        assert!(!faults.is_empty(), "expected unpowered PC fault");

        // Search by IP address
        let by_ip = build_items(&sim, &faults, "10.99.42.7", false);
        assert!(
            by_ip
                .iter()
                .any(|i| i.action == QuickJumpAction::JumpToNode(nid)),
            "should find device by configured IP address"
        );

        // Search faults_only returns ONLY fault items
        let only_faults = build_items(&sim, &faults, "", true);
        assert!(!only_faults.is_empty());
        assert!(only_faults
            .iter()
            .all(|i| i.section == ResultSection::Faults));

        // Search Floor Zone by title
        let by_zone = build_items(&sim, &faults, "Core Compute", false);
        assert!(by_zone
            .iter()
            .any(|i| i.action == QuickJumpAction::JumpToZone(zid)));

        // Search Sticky Note by body text
        let by_note = build_items(&sim, &faults, "uplink fiber", false);
        assert!(by_note
            .iter()
            .any(|i| i.action == QuickJumpAction::JumpToNote(note_id)));

        // Search Quick Command
        let by_cmd = build_items(&sim, &faults, "minimap", false);
        assert!(by_cmd
            .iter()
            .any(|i| i.action == QuickJumpAction::ToggleMinimap));
    }
}
