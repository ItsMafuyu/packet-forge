use crate::canvas::{show_canvas, CanvasState, LayerOpacity, ToolMode};
use crate::event_log::{show_event_log_drawer, EventLogState};
use crate::inspector::{InspectorAction, InspectorState};
use crate::palette::{show_palette, PaletteAction, PaletteItemKind};
use crate::theme;
use egui::{Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use sim_core::{CableColor, Simulation};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

/// Base tick rate at 1.0x simulation speed (ticks per second).
const BASE_TICKS_PER_SEC: f32 = 24.0;

enum FileDialogResult {
    Saved(Result<PathBuf, String>),
    Loaded(Result<(PathBuf, String), String>),
    Cancelled,
}

pub struct PacketForgeApp {
    sim: Simulation,
    playing: bool,
    speed_multiplier: f32,
    tick_accumulator: f32,
    last_frame_instant: Instant,

    tool_mode: ToolMode,
    active_cable_color: CableColor,
    layers: LayerOpacity,
    canvas: CanvasState,
    inspector: InspectorState,
    event_log: EventLogState,
    dragging_palette: Option<PaletteItemKind>,

    dialog_tx: Sender<FileDialogResult>,
    dialog_rx: Receiver<FileDialogResult>,
    dialog_open: bool,
}

impl PacketForgeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_dark_theme(&cc.egui_ctx);
        let sim = Simulation::with_starter_topology();
        let initial_rack = sim.racks.keys().next().copied();

        let mut canvas = CanvasState::default();
        canvas.selected_rack = initial_rack;
        let (dialog_tx, dialog_rx) = mpsc::channel();

        Self {
            sim,
            playing: true,
            speed_multiplier: 1.0,
            tick_accumulator: 0.0,
            last_frame_instant: Instant::now(),
            tool_mode: ToolMode::Select,
            active_cable_color: CableColor::Cyan,
            layers: LayerOpacity::all_full(),
            canvas,
            inspector: InspectorState::default(),
            event_log: EventLogState::default(),
            dragging_palette: None,
            dialog_tx,
            dialog_rx,
            dialog_open: false,
        }
    }

    fn advance_simulation_clock(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let dt = (now - self.last_frame_instant).as_secs_f32().min(0.1);
        self.last_frame_instant = now;

        if self.playing {
            let ticks_per_sec = BASE_TICKS_PER_SEC * self.speed_multiplier;
            self.tick_accumulator += dt * ticks_per_sec;

            let mut stepped = 0;
            while self.tick_accumulator >= 1.0 && stepped < 8 {
                self.sim.step();
                self.tick_accumulator -= 1.0;
                stepped += 1;
            }
            if self.tick_accumulator > 2.0 {
                self.tick_accumulator = 0.0;
            }

            if !self.sim.in_flight.is_empty()
                || !self.sim.visual_drops.is_empty()
                || !self.sim.visual_ripples.is_empty()
                || self.canvas.ping_source.is_some()
            {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(60));
            }
        }
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)) {
            if let Some(nid) = self.canvas.selected_node.take() {
                self.sim.remove_device(nid);
                self.inspector.invalidate_buffers();
            } else if let Some(lid) = self.canvas.selected_link.take() {
                self.sim.disconnect_link(lid);
            } else if let Some(plid) = self.canvas.selected_power_link.take() {
                self.sim.disconnect_power(plid);
            } else if let Some(rid) = self.canvas.selected_rack.take() {
                self.sim.remove_rack(rid);
                self.inspector.invalidate_buffers();
            }
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.playing = !self.playing;
        }

        // Number keys 1-4 quick-apply layer presets
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Num1) {
                self.layers = LayerOpacity::all_full();
            } else if i.key_pressed(egui::Key::Num2) {
                self.layers.solo_data();
            } else if i.key_pressed(egui::Key::Num3) {
                self.layers.solo_power();
            } else if i.key_pressed(egui::Key::Num4) {
                self.layers.solo_gear();
            }
        });
    }

    fn poll_file_dialog_results(&mut self, now_secs: f64) {
        while let Ok(res) = self.dialog_rx.try_recv() {
            self.dialog_open = false;
            match res {
                FileDialogResult::Saved(Ok(path)) => {
                    self.canvas.set_toast(
                        format!("Saved topology to {}", path.display()),
                        theme::ACCENT_GREEN,
                        now_secs,
                    );
                }
                FileDialogResult::Saved(Err(e)) => {
                    self.canvas.set_toast(e, theme::ACCENT_RED, now_secs);
                }
                FileDialogResult::Loaded(Ok((path, content))) => match self.sim.import_json(&content)
                {
                    Ok(()) => {
                        self.canvas.selected_rack = self.sim.racks.keys().next().copied();
                        self.canvas.selected_node = None;
                        self.canvas.selected_link = None;
                        self.canvas.selected_power_link = None;
                        self.canvas.cable_from = None;
                        self.canvas.power_from = None;
                        self.canvas.ping_source = None;
                        self.inspector.invalidate_buffers();
                        self.canvas.set_toast(
                            format!("Loaded topology from {}", path.display()),
                            theme::ACCENT_GREEN,
                            now_secs,
                        );
                    }
                    Err(e) => self.canvas.set_toast(e, theme::ACCENT_RED, now_secs),
                },
                FileDialogResult::Loaded(Err(e)) => {
                    self.canvas.set_toast(e, theme::ACCENT_RED, now_secs);
                }
                FileDialogResult::Cancelled => {}
            }
        }
    }

    fn save_topology_dialog(&mut self, ctx: &egui::Context, now_secs: f64) {
        if self.dialog_open {
            return;
        }
        let json = match self.sim.export_json("Packet Forge Topology") {
            Ok(j) => j,
            Err(e) => {
                self.canvas.set_toast(e, theme::ACCENT_RED, now_secs);
                return;
            }
        };

        self.dialog_open = true;
        let tx = self.dialog_tx.clone();
        let ctx_clone = ctx.clone();

        thread::spawn(move || {
            let outcome = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt.block_on(async move {
                    let handle = rfd::AsyncFileDialog::new()
                        .set_title("Save Packet Forge Topology")
                        .set_file_name("topology.json")
                        .add_filter("JSON Topology", &["json"])
                        .save_file()
                        .await;
                    match handle {
                        Some(file) => {
                            let path = file.path().to_path_buf();
                            match fs::write(&path, json) {
                                Ok(()) => FileDialogResult::Saved(Ok(path)),
                                Err(e) => FileDialogResult::Saved(Err(format!("Save failed: {e}"))),
                            }
                        }
                        None => FileDialogResult::Cancelled,
                    }
                }),
                Err(e) => FileDialogResult::Saved(Err(format!("Dialog runtime error: {e}"))),
            };
            let _ = tx.send(outcome);
            ctx_clone.request_repaint();
        });
    }

    fn load_topology_dialog(&mut self, ctx: &egui::Context, now_secs: f64) {
        if self.dialog_open {
            return;
        }
        let _ = now_secs;
        self.dialog_open = true;
        let tx = self.dialog_tx.clone();
        let ctx_clone = ctx.clone();

        thread::spawn(move || {
            let outcome = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt.block_on(async move {
                    let handle = rfd::AsyncFileDialog::new()
                        .set_title("Load Packet Forge Topology")
                        .add_filter("JSON Topology", &["json"])
                        .pick_file()
                        .await;
                    match handle {
                        Some(file) => {
                            let path = file.path().to_path_buf();
                            match fs::read_to_string(&path) {
                                Ok(content) => FileDialogResult::Loaded(Ok((path, content))),
                                Err(e) => {
                                    FileDialogResult::Loaded(Err(format!("Load failed: {e}")))
                                }
                            }
                        }
                        None => FileDialogResult::Cancelled,
                    }
                }),
                Err(e) => FileDialogResult::Loaded(Err(format!("Dialog runtime error: {e}"))),
            };
            let _ = tx.send(outcome);
            ctx_clone.request_repaint();
        });
    }

    fn spawn_from_palette_click(&mut self, item: PaletteItemKind, now_secs: f64) {
        match item {
            PaletteItemKind::Rack(u_slots) => {
                let offset = (self.sim.racks.len() as f32) * 390.0;
                let pos = sim_core::Vec2::new(-self.canvas.pan.x + offset, -self.canvas.pan.y);
                let rid = self.sim.add_rack(None, pos, u_slots);
                self.canvas.selected_rack = Some(rid);
                self.canvas.selected_node = None;
                self.canvas.selected_link = None;
            }
            item if item.is_rack_mountable() => {
                let height_u = item.rack_units().unwrap_or(1);
                // Prefer currently selected rack (or parent rack of selected node), else first rack with space
                let preferred_rack = self.canvas.selected_rack.or_else(|| {
                    self.canvas
                        .selected_node
                        .and_then(|nid| self.sim.device(nid)?.rack_mount.map(|m| m.rack_id))
                });

                let target = preferred_rack
                    .and_then(|rid| {
                        self.sim
                            .first_available_slot(rid, height_u)
                            .map(|slot| (rid, slot))
                    })
                    .or_else(|| {
                        self.sim.racks.keys().find_map(|&rid| {
                            self.sim
                                .first_available_slot(rid, height_u)
                                .map(|slot| (rid, slot))
                        })
                    });

                if let Some((rid, slot_u)) = target {
                    let add_res = match item {
                        PaletteItemKind::Server(role) => {
                            self.sim.add_server_in_rack(role, rid, slot_u)
                        }
                        PaletteItemKind::Device(kind) => {
                            self.sim.add_device_in_rack(kind, rid, slot_u)
                        }
                        PaletteItemKind::Rack(_) => unreachable!(),
                    };
                    match add_res {
                        Ok(nid) => {
                            self.canvas.selected_node = Some(nid);
                            self.canvas.selected_rack = None;
                            self.canvas.selected_link = None;
                            self.inspector.invalidate_buffers();
                            let rname = self.sim.racks[&rid].name.clone();
                            self.canvas.set_toast(
                                format!(
                                    "Mounted {} in {} at {}U",
                                    item.display_name(),
                                    rname,
                                    slot_u
                                ),
                                theme::ACCENT_EMERALD,
                                now_secs,
                            );
                        }
                        Err(e) => self.canvas.set_toast(e, theme::ACCENT_RED, now_secs),
                    }
                } else if self.sim.racks.is_empty() {
                    self.canvas.set_toast(
                        "Add a Server Rack first — rack hardware must be mounted in a Rack!",
                        theme::ACCENT_AMBER,
                        now_secs,
                    );
                } else {
                    self.canvas.set_toast(
                        format!(
                            "No open {height_u}U slot in existing racks — add another Server Rack!"
                        ),
                        theme::ACCENT_AMBER,
                        now_secs,
                    );
                }
            }
            PaletteItemKind::Device(kind) => {
                let offset = (self.sim.devices.len() as f32 % 6.0) * 28.0 - 70.0;
                let pos = sim_core::Vec2::new(
                    -self.canvas.pan.x - 240.0 + offset,
                    -self.canvas.pan.y + offset * 0.6,
                );
                let nid = self.sim.add_device(kind, pos);
                self.canvas.selected_node = Some(nid);
                self.canvas.selected_rack = None;
                self.canvas.selected_link = None;
                self.inspector.invalidate_buffers();
            }
            PaletteItemKind::Server(_) => {}
        }
    }

    fn show_top_toolbar(&mut self, ctx: &egui::Context) {
        let now_secs = ctx.input(|i| i.time);

        egui::TopBottomPanel::top("top_toolbar")
            .exact_height(44.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("◈ PACKET FORGE")
                            .strong()
                            .size(14.0)
                            .color(theme::ACCENT_CYAN),
                    );
                    ui.separator();

                    let play_label = if self.playing { "⏸ Pause" } else { "▶ Play" };
                    let play_col = if self.playing {
                        theme::ACCENT_EMERALD
                    } else {
                        theme::ACCENT_AMBER
                    };
                    if ui
                        .button(RichText::new(play_label).strong().color(play_col))
                        .clicked()
                    {
                        self.playing = !self.playing;
                    }

                    if ui
                        .button("⏭ Step")
                        .on_hover_text("Advance simulation clock by exactly 1 tick")
                        .clicked()
                    {
                        self.playing = false;
                        self.tick_accumulator = 0.0;
                        self.sim.step();
                    }

                    ui.add(
                        egui::Slider::new(&mut self.speed_multiplier, 0.25..=4.0)
                            .text("Speed")
                            .suffix("x")
                            .fixed_decimals(2),
                    );

                    egui::Frame::new()
                        .fill(theme::BG_INPUT)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("T:{:05}", self.sim.current_tick))
                                    .monospace()
                                    .strong()
                                    .size(11.5)
                                    .color(theme::ACCENT_CYAN),
                            );
                        });

                    ui.separator();

                    // Cursor Tool Modes
                    if ui
                        .selectable_label(self.tool_mode == ToolMode::Select, "↖ Select")
                        .clicked()
                    {
                        self.tool_mode = ToolMode::Select;
                        self.canvas.ping_source = None;
                        self.canvas.power_from = None;
                    }
                    if ui
                        .selectable_label(
                            self.tool_mode == ToolMode::PatchCable,
                            RichText::new("🔌 Patch").color(
                                if self.tool_mode == ToolMode::PatchCable {
                                    Color32::WHITE
                                } else {
                                    theme::cable_color(self.active_cable_color)
                                },
                            ),
                        )
                        .on_hover_text("Connect RJ45 Ethernet patch cables")
                        .clicked()
                    {
                        self.tool_mode = ToolMode::PatchCable;
                        self.canvas.ping_source = None;
                        self.canvas.power_from = None;
                    }

                    // Patch cable jacket color swatches
                    for c in CableColor::ALL {
                        let col = theme::cable_color(c);
                        let active = self.active_cable_color == c;
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::click());
                        ui.painter().circle_filled(r.center(), 5.0, col);
                        if active {
                            ui.painter().circle_stroke(
                                r.center(),
                                6.8,
                                Stroke::new(1.6_f32, Color32::WHITE),
                            );
                        }
                        if resp.on_hover_text(c.label()).clicked() {
                            self.active_cable_color = c;
                            self.tool_mode = ToolMode::PatchCable;
                            self.canvas.ping_source = None;
                            self.canvas.power_from = None;
                        }
                    }

                    if ui
                        .selectable_label(
                            self.tool_mode == ToolMode::PowerCord,
                            RichText::new("⚡ Power").color(
                                if self.tool_mode == ToolMode::PowerCord {
                                    Color32::WHITE
                                } else {
                                    theme::ACCENT_POWER_LIVE
                                },
                            ),
                        )
                        .on_hover_text("Plug AC power cords from Wall Outlet / UPS / PDU to devices")
                        .clicked()
                    {
                        self.tool_mode = ToolMode::PowerCord;
                        self.canvas.cable_from = None;
                        self.canvas.ping_source = None;
                    }

                    let ping_btn = ui.selectable_label(
                        self.tool_mode == ToolMode::Ping,
                        RichText::new("📡 Ping").color(if self.tool_mode == ToolMode::Ping {
                            Color32::WHITE
                        } else {
                            theme::ACCENT_BLUE
                        }),
                    );
                    if ping_btn.clicked() {
                        self.tool_mode = ToolMode::Ping;
                        self.canvas.cable_from = None;
                        self.canvas.power_from = None;
                    }

                    // Right-aligned topology controls
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(!self.dialog_open, egui::Button::new("Load"))
                            .on_hover_text("Load topology .json")
                            .clicked()
                        {
                            self.load_topology_dialog(ctx, now_secs);
                        }
                        if ui
                            .add_enabled(!self.dialog_open, egui::Button::new("Save"))
                            .on_hover_text("Save topology .json")
                            .clicked()
                        {
                            self.save_topology_dialog(ctx, now_secs);
                        }
                        if ui
                            .button("Clear")
                            .on_hover_text("Remove all racks, devices, and patch cables")
                            .clicked()
                        {
                            self.sim.clear_all();
                            self.canvas.selected_rack = None;
                            self.canvas.selected_node = None;
                            self.canvas.selected_link = None;
                            self.canvas.selected_power_link = None;
                            self.canvas.cable_from = None;
                            self.canvas.power_from = None;
                            self.canvas.ping_source = None;
                            self.inspector.invalidate_buffers();
                        }
                        if ui
                            .button("Starter Rack")
                            .on_hover_text("Reload pre-configured 8U Core Rack + 2 PCs")
                            .clicked()
                        {
                            self.sim = Simulation::with_starter_topology();
                            self.canvas.selected_rack = self.sim.racks.keys().next().copied();
                            self.canvas.selected_node = None;
                            self.canvas.selected_link = None;
                            self.canvas.selected_power_link = None;
                            self.canvas.cable_from = None;
                            self.canvas.power_from = None;
                            self.canvas.ping_source = None;
                            self.canvas.reset_view();
                            self.inspector.invalidate_buffers();
                            self.canvas.set_toast(
                                "Starter Rack loaded — try Ping Tool: PC-1 -> WEB-SRV!",
                                theme::ACCENT_CYAN,
                                now_secs,
                            );
                        }
                        if ui
                            .button("Reset Sim")
                            .on_hover_text("Clear caches, logs, and in-flight packets")
                            .clicked()
                        {
                            self.sim.reset_runtime_state();
                            self.tick_accumulator = 0.0;
                        }
                        if ui
                            .button("Center")
                            .on_hover_text("Reset canvas pan & zoom")
                            .clicked()
                        {
                            self.canvas.reset_view();
                        }
                    });
                });
            });
    }
}

impl eframe::App for PacketForgeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.advance_simulation_clock(ctx);
        self.handle_global_shortcuts(ctx);
        let now_secs = ctx.input(|i| i.time);
        self.poll_file_dialog_results(now_secs);

        // 1. Top Toolbar
        self.show_top_toolbar(ctx);

        // 2. Bottom Collapsible Event Log Drawer
        if let Some(clicked_node) = show_event_log_drawer(ctx, &mut self.sim, &mut self.event_log) {
            self.canvas.selected_node = Some(clicked_node);
            self.canvas.selected_rack = None;
            self.canvas.selected_link = None;
        }

        // 3. Left Hardware Palette Sidebar
        egui::SidePanel::left("hardware_palette")
            .resizable(true)
            .default_width(225.0)
            .min_width(195.0)
            .max_width(280.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .show(ctx, |ui| match show_palette(ui) {
                PaletteAction::None => {}
                PaletteAction::StartDrag(item) => {
                    self.dragging_palette = Some(item);
                }
                PaletteAction::SpawnDefault(item) => {
                    self.spawn_from_palette_click(item, now_secs);
                }
            });

        // 4. Right Context-Aware Inspector Panel
        egui::SidePanel::right("right_inspector")
            .resizable(true)
            .default_width(315.0)
            .min_width(265.0)
            .max_width(460.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .show(ctx, |ui| {
                match self.inspector.show(
                    ui,
                    &mut self.sim,
                    self.canvas.selected_rack,
                    self.canvas.selected_node,
                    self.canvas.selected_link,
                    self.canvas.selected_power_link,
                ) {
                    InspectorAction::None => {}
                    InspectorAction::SelectNode(nid) => {
                        self.canvas.selected_node = Some(nid);
                        self.canvas.selected_rack = None;
                        self.canvas.selected_link = None;
                        self.canvas.selected_power_link = None;
                    }
                    InspectorAction::SelectRack(rid) => {
                        self.canvas.selected_rack = Some(rid);
                        self.canvas.selected_node = None;
                        self.canvas.selected_link = None;
                        self.canvas.selected_power_link = None;
                    }
                    InspectorAction::DeleteNode(nid) => {
                        self.sim.remove_device(nid);
                        self.canvas.selected_node = None;
                        self.inspector.invalidate_buffers();
                    }
                    InspectorAction::DeleteRack(rid) => {
                        self.sim.remove_rack(rid);
                        self.canvas.selected_rack = None;
                        self.inspector.invalidate_buffers();
                    }
                    InspectorAction::DeleteLink(lid) => {
                        self.sim.disconnect_link(lid);
                        self.canvas.selected_link = None;
                    }
                    InspectorAction::DeletePowerLink(plid) => {
                        self.sim.disconnect_power(plid);
                        self.canvas.selected_power_link = None;
                    }
                    InspectorAction::StartPingFrom(nid) => {
                        self.tool_mode = ToolMode::Ping;
                        self.canvas.ping_source = Some(nid);
                    }
                    InspectorAction::EnsurePlaying => {
                        self.playing = true;
                        ctx.request_repaint();
                    }
                }
            });

        // 5. Center Interactive Infinite Canvas
        let sub_tick_alpha = if self.playing {
            self.tick_accumulator.clamp(0.0, 1.0)
        } else {
            0.0
        };

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let outcome = show_canvas(
                    ui,
                    &mut self.sim,
                    &mut self.canvas,
                    self.tool_mode,
                    self.active_cable_color,
                    &mut self.layers,
                    sub_tick_alpha,
                    &mut self.dragging_palette,
                );
                if outcome.triggered_ping {
                    self.playing = true;
                    ctx.request_repaint();
                }
                if outcome.topology_changed {
                    self.inspector.invalidate_buffers();
                }
            });
    }
}
