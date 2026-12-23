use crate::canvas::{
    apply_align, show_canvas, translate_selection_group, CanvasCapabilities, CanvasContextAction,
    CanvasState, ToolMode, WireOpacity,
};
use crate::event_log::{show_event_log_drawer, EventLogState};
use crate::file_dialog::{default_packet_forge_dir, FileBrowserDialog, FileDialogAction};
use crate::inspector::{InspectorAction, InspectorState};
use crate::palette::{show_palette, PaletteAction, PaletteItemKind, PaletteState, PaletteTab};
use crate::quick_jump::{QuickJumpAction, QuickJumpDialog};
use crate::templates::{self, TemplateRef};
use crate::theme;
use egui::{
    Align2, Color32, CornerRadius, Key, KeyboardShortcut, Modifiers, Order, RichText, Sense,
    Stroke, TextEdit,
};
use sim_core::{
    CableColor, ClipboardData, NodeId, RackId, Simulation, TopologySnapshot, ZoneColor,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Base tick rate at 1.0x simulation speed (ticks per second).
const BASE_TICKS_PER_SEC: f32 = 24.0;
const MAX_UNDO_HISTORY: usize = 100;
const CLIPBOARD_PREFIX: &str = "PACKET_FORGE_CLIPBOARD_V1:";

const SHORTCUT_UNDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
const SHORTCUT_REDO_Y: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
const SHORTCUT_REDO_SHIFT_Z: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z);
const SHORTCUT_COPY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::C);
const SHORTCUT_COPY_NO_CABLES: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::C);
const SHORTCUT_CUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::X);
const SHORTCUT_PASTE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::V);
const SHORTCUT_DUPLICATE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
const SHORTCUT_SELECT_ALL: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::A);
const SHORTCUT_SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
const SHORTCUT_SAVE_AS: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::S);
const SHORTCUT_LOAD: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const SHORTCUT_NEW: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::N);
const SHORTCUT_RESET_VIEW: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num0);
const SHORTCUT_FIT_VIEW: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Num1);
const SHORTCUT_QUICK_JUMP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::K);

pub struct PacketForgeApp {
    sim: Simulation,
    playing: bool,
    speed_multiplier: f32,
    tick_accumulator: f32,
    last_frame_instant: Instant,

    tool_mode: ToolMode,
    active_cable_color: CableColor,
    wire_opacity: WireOpacity,
    canvas: CanvasState,
    inspector: InspectorState,
    event_log: EventLogState,
    palette_state: PaletteState,
    dragging_palette: Option<PaletteItemKind>,

    file_browser: FileBrowserDialog,
    quick_jump: QuickJumpDialog,
    save_template_modal: Option<String>,
    save_template_focus_once: bool,
    current_file: Option<PathBuf>,
    untitled_label: &'static str,
    last_dialog_dir: PathBuf,
    last_window_title: String,
    app_icon: Option<egui::TextureHandle>,

    undo_stack: Vec<TopologySnapshot>,
    redo_stack: Vec<TopologySnapshot>,
    committed_snapshot: TopologySnapshot,
    saved_snapshot: TopologySnapshot,
    clipboard: Option<ClipboardData>,
    paste_cascade: u32,
    last_paste_world: Option<sim_core::Vec2>,
    show_shortcuts_modal: bool,
}

impl PacketForgeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_file: Option<PathBuf>) -> Self {
        theme::apply_dark_theme(&cc.egui_ctx);
        let sim = Simulation::with_starter_topology();
        let initial_rack = sim.racks.keys().next().copied();
        let committed_snapshot = sim.snapshot();
        let saved_snapshot = committed_snapshot.clone();

        let mut canvas = CanvasState::default();
        if let Some(rid) = initial_rack {
            canvas.select_single_rack(rid);
        }
        let app_icon = image::load_from_memory(crate::APP_ICON_PNG).ok().map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx.load_texture(
                "packet_forge_app_icon",
                color_img,
                egui::TextureOptions::LINEAR,
            )
        });

        let mut app = Self {
            sim,
            playing: false,
            speed_multiplier: 1.0,
            tick_accumulator: 0.0,
            last_frame_instant: Instant::now(),
            tool_mode: ToolMode::Select,
            active_cable_color: CableColor::Cyan,
            wire_opacity: WireOpacity::all_full(),
            canvas,
            inspector: InspectorState::default(),
            event_log: EventLogState::default(),
            palette_state: PaletteState::default(),
            dragging_palette: None,
            file_browser: FileBrowserDialog::default(),
            quick_jump: QuickJumpDialog::default(),
            save_template_modal: None,
            save_template_focus_once: false,
            current_file: None,
            untitled_label: "Starter Rack",
            last_dialog_dir: default_packet_forge_dir(),
            last_window_title: String::new(),
            app_icon,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            committed_snapshot,
            saved_snapshot,
            clipboard: None,
            paste_cascade: 0,
            last_paste_world: None,
            show_shortcuts_modal: false,
        };

        if let Some(path) = initial_file {
            match fs::read_to_string(&path) {
                Ok(content) => {
                    app.load_topology_from_content(&cc.egui_ctx, path, &content, 0.0);
                }
                Err(e) => {
                    app.canvas
                        .set_toast(format!("Failed to open file: {e}"), theme::ACCENT_RED, 0.0);
                }
            }
        }
        app.sync_window_title(&cc.egui_ctx);
        app
    }

    fn compute_window_title(&self) -> String {
        let is_dirty = !self.committed_snapshot.topology_eq(&self.saved_snapshot);
        let star = if is_dirty { "*" } else { "" };
        if let Some(path) = &self.current_file {
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("topology.json");
            format!("{star}{fname} — Packet Forge")
        } else {
            format!("Packet Forge — {star}{}", self.untitled_label)
        }
    }

    fn sync_window_title(&mut self, ctx: &egui::Context) {
        let title = self.compute_window_title();
        if title != self.last_window_title {
            self.last_window_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn load_topology_from_content(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        content: &str,
        now_secs: f64,
    ) {
        match self.sim.import_json(content) {
            Ok(()) => {
                self.playing = false;
                self.tick_accumulator = 0.0;
                self.canvas.clear_selection();
                if let Some(rid) = self.sim.racks.keys().next().copied() {
                    self.canvas.select_single_rack(rid);
                }
                self.canvas.cable_from = None;
                self.canvas.power_from = None;
                self.canvas.ping_source = None;
                self.canvas.context_menu = None;
                self.canvas.port_picker = None;
                self.canvas.fit_to_topology(&self.sim);
                self.inspector.invalidate_buffers();

                if let Some(parent) = path.parent() {
                    if parent.is_dir() {
                        self.last_dialog_dir = parent.to_path_buf();
                    }
                }
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("topology.json")
                    .to_string();
                self.current_file = Some(path);
                let snap = self.sim.snapshot();
                self.undo_stack.clear();
                self.redo_stack.clear();
                self.committed_snapshot = snap.clone();
                self.saved_snapshot = snap;
                self.sync_window_title(ctx);
                self.canvas.set_toast(
                    format!("Loaded {fname}"),
                    theme::ACCENT_GREEN,
                    now_secs,
                );
            }
            Err(e) => self.canvas.set_toast(e, theme::ACCENT_RED, now_secs),
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context, now_secs: f64) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Some(path) = file.path {
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                {
                    match fs::read_to_string(&path) {
                        Ok(content) => {
                            self.load_topology_from_content(ctx, path, &content, now_secs);
                        }
                        Err(e) => {
                            self.canvas
                                .set_toast(format!("Load failed: {e}"), theme::ACCENT_RED, now_secs);
                        }
                    }
                    break;
                }
            }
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

    fn commit_history_if_changed(&mut self, ctx: &egui::Context) {
        let arrow_held = ctx.input(|i| {
            i.keys_down.contains(&Key::ArrowLeft)
                || i.keys_down.contains(&Key::ArrowRight)
                || i.keys_down.contains(&Key::ArrowUp)
                || i.keys_down.contains(&Key::ArrowDown)
        });
        let editing_in_progress = ctx.wants_keyboard_input()
            || ctx.input(|i| i.pointer.any_down())
            || self.canvas.is_mutating_drag_active()
            || self.dragging_palette.is_some()
            || arrow_held;

        if editing_in_progress {
            return;
        }

        let current = self.sim.snapshot();
        if !current.topology_eq(&self.committed_snapshot) {
            let prev = std::mem::replace(&mut self.committed_snapshot, current);
            self.undo_stack.push(prev);
            if self.undo_stack.len() > MAX_UNDO_HISTORY {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
        }
    }

    fn perform_undo(&mut self, now_secs: f64) {
        // Flush any pending uncommitted topology change before undoing
        let current = self.sim.snapshot();
        if !current.topology_eq(&self.committed_snapshot) {
            let prev = std::mem::replace(&mut self.committed_snapshot, current);
            self.undo_stack.push(prev);
        }

        let Some(prev) = self.undo_stack.pop() else {
            self.canvas
                .set_toast("Nothing to undo", theme::TEXT_SECONDARY, now_secs);
            return;
        };
        self.redo_stack.push(self.sim.snapshot());
        self.sim.restore_snapshot(&prev);
        self.committed_snapshot = self.sim.snapshot();
        self.canvas.prune_missing(&self.sim);
        self.inspector.invalidate_buffers();
        self.canvas.set_toast(
            format!("Undo ({} left)", self.undo_stack.len()),
            theme::ACCENT_CYAN,
            now_secs,
        );
    }

    fn perform_redo(&mut self, now_secs: f64) {
        let Some(next) = self.redo_stack.pop() else {
            self.canvas
                .set_toast("Nothing to redo", theme::TEXT_SECONDARY, now_secs);
            return;
        };
        self.undo_stack.push(self.sim.snapshot());
        self.sim.restore_snapshot(&next);
        self.committed_snapshot = self.sim.snapshot();
        self.canvas.prune_missing(&self.sim);
        self.inspector.invalidate_buffers();
        self.canvas.set_toast(
            format!("Redo ({} left)", self.redo_stack.len()),
            theme::ACCENT_CYAN,
            now_secs,
        );
    }

    fn selected_racks_and_nodes(&self) -> (Vec<RackId>, Vec<NodeId>) {
        let mut racks: Vec<RackId> = self.canvas.selected_racks.iter().copied().collect();
        if racks.is_empty() {
            if let Some(rid) = self.canvas.selected_rack {
                racks.push(rid);
            }
        }
        let mut nodes: Vec<NodeId> = self.canvas.selected_nodes.iter().copied().collect();
        if nodes.is_empty() {
            if let Some(nid) = self.canvas.selected_node {
                nodes.push(nid);
            }
        }
        (racks, nodes)
    }

    fn copy_current_selection(
        &mut self,
        ctx: &egui::Context,
        include_cables: bool,
        now_secs: f64,
    ) -> bool {
        let (racks, nodes) = self.selected_racks_and_nodes();
        if racks.is_empty() && nodes.is_empty() {
            self.canvas.set_toast(
                "Select one or more racks or devices to copy",
                theme::TEXT_SECONDARY,
                now_secs,
            );
            return false;
        }
        let clip = self
            .sim
            .copy_selection_options(&racks, &nodes, include_cables);
        if clip.is_empty() {
            return false;
        }
        let verb = if include_cables {
            "Copied"
        } else {
            "Copied (no cables)"
        };
        let msg = format_clipboard_summary(
            verb,
            clip.racks.len(),
            clip.devices.len(),
            clip.links.len(),
        );
        // Sync to egui's clipboard so `egui-winit` always emits `Event::Paste` on Ctrl+V!
        if let Ok(json) = serde_json::to_string(&clip) {
            ctx.copy_text(format!("{CLIPBOARD_PREFIX}{json}"));
        }
        self.clipboard = Some(clip);
        self.paste_cascade = 0;
        self.last_paste_world = None;
        self.canvas.set_toast(msg, theme::ACCENT_CYAN, now_secs);
        true
    }

    fn cut_current_selection(&mut self, ctx: &egui::Context, now_secs: f64) {
        if self.copy_current_selection(ctx, true, now_secs) {
            self.delete_current_selection(now_secs);
            self.canvas
                .set_toast("Cut selection to clipboard", theme::ACCENT_AMBER, now_secs);
        }
    }

    fn paste_clipboard_at(
        &mut self,
        paste_text: Option<&str>,
        target_world: Option<sim_core::Vec2>,
        preferred_rack: Option<RackId>,
        now_secs: f64,
    ) {
        let parsed_from_text = paste_text
            .and_then(|s| s.strip_prefix(CLIPBOARD_PREFIX))
            .and_then(|json| serde_json::from_str::<ClipboardData>(json).ok());

        let Some(clip) = parsed_from_text.or_else(|| self.clipboard.clone()) else {
            self.canvas
                .set_toast("Clipboard is empty", theme::TEXT_SECONDARY, now_secs);
            return;
        };

        let delta = if let Some(world) = target_world {
            let same_spot = self.last_paste_world.is_some_and(|prev| {
                (prev.x - world.x).abs() < 4.0 && (prev.y - world.y).abs() < 4.0
            });
            if same_spot {
                self.paste_cascade = self.paste_cascade.saturating_add(1);
            } else {
                self.paste_cascade = 0;
                self.last_paste_world = Some(world);
            }
            let nudge = (self.paste_cascade as f32) * 28.0;
            sim_core::Vec2::new(
                world.x - clip.anchor.x + nudge,
                world.y - clip.anchor.y + nudge,
            )
        } else {
            self.paste_cascade = self.paste_cascade.saturating_add(1);
            let step = (self.paste_cascade as f32) * 38.0;
            sim_core::Vec2::new(step, step)
        };

        let pref_rack = preferred_rack
            .or(self.canvas.selected_rack)
            .or_else(|| {
                self.canvas
                    .selected_node
                    .and_then(|nid| self.sim.device(nid)?.rack_mount.map(|m| m.rack_id))
            });

        let pasted = self.sim.paste_clipboard(&clip, delta, pref_rack);
        if pasted.racks.is_empty() && pasted.all_nodes.is_empty() {
            if pasted.skipped_rack_devices > 0 {
                self.canvas.set_toast(
                    "No open rack U-slot available to paste rack hardware — add a Server Rack first!",
                    theme::ACCENT_AMBER,
                    now_secs,
                );
            }
            return;
        }

        self.canvas
            .set_multi_selection(pasted.racks.clone(), pasted.top_level_nodes.clone());
        self.inspector.invalidate_buffers();

        let mut msg = format_clipboard_summary(
            "Pasted",
            pasted.racks.len(),
            pasted.all_nodes.len(),
            pasted.links.len(),
        );
        if pasted.skipped_rack_devices > 0 {
            msg.push_str(&format!(
                " ({} skipped: no open rack slot)",
                pasted.skipped_rack_devices
            ));
        }
        self.canvas.set_toast(
            msg,
            if pasted.skipped_rack_devices > 0 {
                theme::ACCENT_AMBER
            } else {
                theme::ACCENT_EMERALD
            },
            now_secs,
        );
    }

    fn duplicate_current_selection(&mut self, now_secs: f64) {
        let (racks, nodes) = self.selected_racks_and_nodes();
        if racks.is_empty() && nodes.is_empty() {
            return;
        }
        let clip = self.sim.copy_selection(&racks, &nodes);
        if clip.is_empty() {
            return;
        }
        let pref_rack = self.canvas.selected_rack.or_else(|| {
            self.canvas
                .selected_node
                .and_then(|nid| self.sim.device(nid)?.rack_mount.map(|m| m.rack_id))
        });
        let pasted = self
            .sim
            .paste_clipboard(&clip, sim_core::Vec2::new(42.0, 42.0), pref_rack);
        if pasted.racks.is_empty() && pasted.all_nodes.is_empty() {
            if pasted.skipped_rack_devices > 0 {
                self.canvas.set_toast(
                    "No open rack U-slot available to duplicate rack hardware!",
                    theme::ACCENT_AMBER,
                    now_secs,
                );
            }
            return;
        }
        self.canvas
            .set_multi_selection(pasted.racks.clone(), pasted.top_level_nodes.clone());
        self.inspector.invalidate_buffers();
        let msg = format_clipboard_summary(
            "Duplicated",
            pasted.racks.len(),
            pasted.all_nodes.len(),
            pasted.links.len(),
        );
        self.canvas.set_toast(msg, theme::ACCENT_EMERALD, now_secs);
    }

    fn select_all_canvas(&mut self, now_secs: f64) {
        let racks: Vec<RackId> = self.sim.racks.keys().copied().collect();
        let floor_nodes: Vec<NodeId> = self
            .sim
            .devices
            .values()
            .filter(|d| d.rack_mount.is_none())
            .map(|d| d.id)
            .collect();
        if racks.is_empty() && floor_nodes.is_empty() {
            return;
        }
        self.canvas.set_multi_selection(racks.clone(), floor_nodes.clone());
        self.canvas.set_toast(
            format!(
                "Selected all ({} rack(s), {} floor device(s))",
                racks.len(),
                floor_nodes.len()
            ),
            theme::ACCENT_CYAN,
            now_secs,
        );
    }

    fn delete_current_selection(&mut self, now_secs: f64) {
        let (racks, nodes) = self.selected_racks_and_nodes();
        if !racks.is_empty() || !nodes.is_empty() {
            let count = racks.len() + nodes.len();
            for nid in nodes {
                if self.sim.device(nid).is_some() {
                    self.sim.remove_device(nid);
                }
            }
            for rid in racks {
                if self.sim.rack(rid).is_some() {
                    self.sim.remove_rack(rid);
                }
            }
            self.canvas.clear_selection();
            self.inspector.invalidate_buffers();
            if count > 1 {
                self.canvas.set_toast(
                    format!("Deleted {count} selected items"),
                    theme::TEXT_SECONDARY,
                    now_secs,
                );
            }
        } else if let Some(lid) = self.canvas.selected_link.take() {
            self.sim.disconnect_link(lid);
        } else if let Some(plid) = self.canvas.selected_power_link.take() {
            self.sim.disconnect_power(plid);
        } else if let Some(zid) = self.canvas.selected_zone.take() {
            self.sim.remove_zone(zid);
            self.inspector.invalidate_buffers();
        } else if let Some(nid) = self.canvas.selected_note.take() {
            self.sim.remove_note(nid);
            self.inspector.invalidate_buffers();
        }
    }

    fn nudge_selection(&mut self, delta: egui::Vec2) {
        let (racks, nodes) = self.selected_racks_and_nodes();
        let floor_nodes: Vec<NodeId> = nodes
            .into_iter()
            .filter(|nid| self.sim.device(*nid).is_some_and(|d| d.rack_mount.is_none()))
            .collect();
        if !racks.is_empty() || !floor_nodes.is_empty() {
            translate_selection_group(&mut self.sim, &racks, &floor_nodes, delta);
        } else if let Some(zid) = self.canvas.selected_zone {
            if let Some(zone) = self.sim.zone_mut(zid) {
                zone.position.x += delta.x;
                zone.position.y += delta.y;
            }
        } else if let Some(nid) = self.canvas.selected_note {
            if let Some(note) = self.sim.note_mut(nid) {
                note.position.x += delta.x;
                note.position.y += delta.y;
            }
        }
    }

    fn viewport_center_world(&self) -> sim_core::Vec2 {
        let p = self
            .canvas
            .screen_to_world(self.canvas.last_canvas_rect, self.canvas.last_canvas_rect.center());
        sim_core::Vec2::new(p.x, p.y)
    }

    fn snap_world_if_enabled(&self, pos: sim_core::Vec2) -> sim_core::Vec2 {
        if self.canvas.snap_to_grid {
            sim_core::Vec2::new((pos.x / 20.0).round() * 20.0, (pos.y / 20.0).round() * 20.0)
        } else {
            pos
        }
    }

    fn add_floor_zone_at(&mut self, world_pos: sim_core::Vec2, now_secs: f64) {
        let idx = self.sim.zones.len();
        let title = format!("ZONE {}", idx + 1);
        let color = ZoneColor::ALL[idx % ZoneColor::ALL.len()];
        let pos = self.snap_world_if_enabled(world_pos);
        let zid = self
            .sim
            .add_zone(title.clone(), pos, sim_core::Vec2::new(420.0, 280.0), color);
        self.canvas.select_single_zone(zid);
        self.inspector.invalidate_buffers();
        self.canvas
            .set_toast(format!("Added Floor Zone \"{title}\""), theme::ACCENT_CYAN, now_secs);
    }

    fn add_sticky_note_at(&mut self, world_pos: sim_core::Vec2, now_secs: f64) {
        let idx = self.sim.notes.len();
        let title = format!("Note {}", idx + 1);
        let pos = self.snap_world_if_enabled(world_pos);
        let nid = self
            .sim
            .add_note(title.clone(), "", pos, ZoneColor::Amber);
        self.canvas.select_single_note(nid);
        self.inspector.invalidate_buffers();
        self.canvas.set_toast(
            format!("Added Sticky Note \"{title}\""),
            theme::ACCENT_AMBER,
            now_secs,
        );
    }

    fn stamp_template_at(
        &mut self,
        tpl: &TemplateRef,
        target_world: Option<sim_core::Vec2>,
        now_secs: f64,
    ) {
        let clip = match templates::load_template_clipboard(tpl) {
            Ok(c) => c,
            Err(e) => {
                self.canvas
                    .set_toast(format!("Template load failed: {e}"), theme::ACCENT_RED, now_secs);
                return;
            }
        };
        let world = self.snap_world_if_enabled(
            target_world.unwrap_or_else(|| self.viewport_center_world()),
        );
        let delta = sim_core::Vec2::new(world.x - clip.anchor.x, world.y - clip.anchor.y);
        let pasted = self.sim.paste_clipboard(&clip, delta, None);
        if pasted.racks.is_empty() && pasted.all_nodes.is_empty() {
            self.canvas.set_toast(
                "Template could not be stamped (no valid items or open rack slots)",
                theme::ACCENT_AMBER,
                now_secs,
            );
            return;
        }
        self.canvas
            .set_multi_selection(pasted.racks.clone(), pasted.top_level_nodes.clone());
        self.inspector.invalidate_buffers();
        let msg = format_clipboard_summary(
            "Stamped template:",
            pasted.racks.len(),
            pasted.all_nodes.len(),
            pasted.links.len(),
        );
        self.canvas.set_toast(msg, theme::ACCENT_EMERALD, now_secs);
    }

    fn open_save_template_modal(&mut self, now_secs: f64) {
        let (racks, nodes) = self.selected_racks_and_nodes();
        if racks.is_empty() && nodes.is_empty() {
            self.canvas.set_toast(
                "Select one or more racks or devices to save as a template",
                theme::ACCENT_AMBER,
                now_secs,
            );
            return;
        }
        let default_name = if racks.len() == 1 && nodes.is_empty() {
            self.sim
                .racks
                .get(&racks[0])
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "Custom Rack".to_string())
        } else if nodes.len() == 1 && racks.is_empty() {
            self.sim
                .devices
                .get(&nodes[0])
                .map(|d| d.name.clone())
                .unwrap_or_else(|| "Custom Device".to_string())
        } else {
            "Custom Sub-Topology".to_string()
        };
        self.save_template_modal = Some(default_name);
        self.save_template_focus_once = true;
    }

    fn node_world_pos(&self, nid: NodeId) -> Option<sim_core::Vec2> {
        let dev = self.sim.devices.get(&nid)?;
        if let Some(m) = dev.rack_mount {
            if let Some(rack) = self.sim.racks.get(&m.rack_id) {
                return Some(rack.position);
            }
        }
        Some(dev.position)
    }

    fn handle_quick_jump_action(
        &mut self,
        ctx: &egui::Context,
        action: QuickJumpAction,
        now_secs: f64,
    ) {
        match action {
            QuickJumpAction::None => {}
            QuickJumpAction::JumpToNode(nid) => {
                if let Some(pos) = self.node_world_pos(nid) {
                    let name = self
                        .sim
                        .devices
                        .get(&nid)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| format!("Node #{}", nid.0));
                    self.canvas.select_single_node(nid);
                    self.canvas
                        .focus_world_pos(pos, Some(self.canvas.zoom.max(0.95)));
                    self.inspector.invalidate_buffers();
                    self.canvas
                        .set_toast(format!("Jumped to {name}"), theme::ACCENT_CYAN, now_secs);
                }
            }
            QuickJumpAction::JumpToRack(rid) => {
                if let Some(rack) = self.sim.racks.get(&rid) {
                    let pos = rack.position;
                    let name = rack.name.clone();
                    self.canvas.select_single_rack(rid);
                    self.canvas
                        .focus_world_pos(pos, Some(self.canvas.zoom.max(0.9)));
                    self.inspector.invalidate_buffers();
                    self.canvas
                        .set_toast(format!("Jumped to {name}"), theme::ACCENT_CYAN, now_secs);
                }
            }
            QuickJumpAction::JumpToLink(lid) => {
                if let Some(link) = self.sim.links.get(&lid) {
                    let pa = self.node_world_pos(link.node_a);
                    let pb = self.node_world_pos(link.node_b);
                    let focus = match (pa, pb) {
                        (Some(a), Some(b)) => {
                            sim_core::Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
                        }
                        (Some(a), None) | (None, Some(a)) => a,
                        (None, None) => sim_core::Vec2::new(0.0, 0.0),
                    };
                    let a_name = self
                        .sim
                        .devices
                        .get(&link.node_a)
                        .map(|d| d.name.as_str())
                        .unwrap_or("?");
                    let b_name = self
                        .sim
                        .devices
                        .get(&link.node_b)
                        .map(|d| d.name.as_str())
                        .unwrap_or("?");
                    let toast = format!("Jumped to cable {a_name} ↔ {b_name}");
                    self.canvas.select_single_link(lid);
                    self.canvas
                        .focus_world_pos(focus, Some(self.canvas.zoom.max(0.9)));
                    self.canvas.set_toast(toast, theme::ACCENT_CYAN, now_secs);
                }
            }
            QuickJumpAction::JumpToZone(zid) => {
                if let Some(zone) = self.sim.zones.get(&zid) {
                    let pos = zone.position;
                    let title = zone.title.clone();
                    self.canvas.select_single_zone(zid);
                    self.canvas
                        .focus_world_pos(pos, Some(self.canvas.zoom.clamp(0.75, 1.2)));
                    self.inspector.invalidate_buffers();
                    self.canvas.set_toast(
                        format!("Jumped to zone \"{title}\""),
                        theme::ACCENT_CYAN,
                        now_secs,
                    );
                }
            }
            QuickJumpAction::JumpToNote(nid) => {
                if let Some(note) = self.sim.notes.get(&nid) {
                    let pos = note.position;
                    let title = note.title.clone();
                    self.canvas.select_single_note(nid);
                    self.canvas
                        .focus_world_pos(pos, Some(self.canvas.zoom.max(0.95)));
                    self.inspector.invalidate_buffers();
                    self.canvas.set_toast(
                        format!("Jumped to note \"{title}\""),
                        theme::ACCENT_AMBER,
                        now_secs,
                    );
                }
            }
            QuickJumpAction::AddFloorZone => {
                self.add_floor_zone_at(self.viewport_center_world(), now_secs);
            }
            QuickJumpAction::AddStickyNote => {
                self.add_sticky_note_at(self.viewport_center_world(), now_secs);
            }
            QuickJumpAction::ToggleGridSnap => {
                self.canvas.snap_to_grid = !self.canvas.snap_to_grid;
                self.canvas.set_toast(
                    if self.canvas.snap_to_grid {
                        "Grid Snap ON (20px — hold Alt to bypass)"
                    } else {
                        "Grid Snap OFF"
                    },
                    theme::ACCENT_CYAN,
                    now_secs,
                );
            }
            QuickJumpAction::ToggleMinimap => {
                self.canvas.show_minimap = !self.canvas.show_minimap;
                self.canvas.set_toast(
                    if self.canvas.show_minimap {
                        "Minimap shown"
                    } else {
                        "Minimap hidden"
                    },
                    theme::ACCENT_CYAN,
                    now_secs,
                );
            }
            QuickJumpAction::FitToScreen => {
                self.canvas.fit_to_topology(&self.sim);
            }
            QuickJumpAction::ResetView => {
                self.canvas.reset_view();
            }
            QuickJumpAction::OpenSaveAs => {
                self.save_as_topology_dialog(ctx, now_secs);
            }
            QuickJumpAction::OpenLoad => {
                self.load_topology_dialog(ctx, now_secs);
            }
            QuickJumpAction::SaveSelectionAsTemplate => {
                self.open_save_template_modal(now_secs);
            }
        }
    }

    fn show_save_template_modal(&mut self, ctx: &egui::Context, now_secs: f64) {
        let Some(mut name_buf) = self.save_template_modal.clone() else {
            return;
        };

        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.save_template_modal = None;
            self.save_template_focus_once = false;
            return;
        }

        let (racks, nodes) = self.selected_racks_and_nodes();
        let preview_clip = self.sim.copy_selection_options(&racks, &nodes, true);

        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("packet_forge_save_template_backdrop"))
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
                    self.save_template_modal = None;
                    self.save_template_focus_once = false;
                }
            });

        if self.save_template_modal.is_none() {
            return;
        }

        let mut confirm_save = false;
        let mut cancel = false;

        egui::Area::new(egui::Id::new("packet_forge_save_template_modal"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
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
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(390.0_f32.min(screen.width() - 32.0));

                        ui.label(
                            RichText::new("SAVE SELECTION AS TEMPLATE")
                                .strong()
                                .size(12.0)
                                .color(theme::ACCENT_CYAN),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format_clipboard_summary(
                                "Includes:",
                                preview_clip.racks.len(),
                                preview_clip.devices.len(),
                                preview_clip.links.len(),
                            ))
                            .size(11.5)
                            .color(theme::TEXT_SECONDARY),
                        );
                        ui.add_space(8.0);

                        ui.label(
                            RichText::new("Template Name")
                                .size(11.0)
                                .color(theme::TEXT_SECONDARY),
                        );
                        ui.add_space(3.0);
                        let resp = egui::Frame::new()
                            .fill(theme::BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, theme::ACCENT_CYAN))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.add(
                                    TextEdit::singleline(&mut name_buf)
                                        .hint_text("e.g. Edge DMZ Pod")
                                        .frame(false)
                                        .desired_width(f32::INFINITY),
                                )
                            })
                            .inner;
                        if self.save_template_focus_once {
                            resp.request_focus();
                            self.save_template_focus_once = false;
                        }
                        if resp.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)) {
                            confirm_save = true;
                        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                            confirm_save = true;
                        }

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "Saves to {}",
                                templates::templates_dir().display()
                            ))
                            .monospace()
                            .size(10.0)
                            .color(theme::TEXT_MUTED),
                        );

                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let can_save =
                                        !name_buf.trim().is_empty() && !preview_clip.is_empty();
                                    if ui
                                        .add_enabled(
                                            can_save,
                                            egui::Button::new(
                                                RichText::new("Save Template")
                                                    .strong()
                                                    .color(theme::ACCENT_EMERALD),
                                            ),
                                        )
                                        .clicked()
                                    {
                                        confirm_save = true;
                                    }
                                    if ui.button("Cancel").clicked() {
                                        cancel = true;
                                    }
                                },
                            );
                        });
                    });
            });

        if cancel {
            self.save_template_modal = None;
            self.save_template_focus_once = false;
        } else if confirm_save {
            let trimmed = name_buf.trim();
            if trimmed.is_empty() {
                self.save_template_modal = Some(name_buf);
            } else if preview_clip.is_empty() {
                self.save_template_modal = None;
                self.canvas.set_toast(
                    "Nothing selected to save as template",
                    theme::ACCENT_AMBER,
                    now_secs,
                );
            } else {
                match templates::save_custom_template(trimmed, &preview_clip) {
                    Ok(_) => {
                        self.palette_state.templates_dirty = true;
                        self.palette_state.active_tab = PaletteTab::Templates;
                        self.save_template_modal = None;
                        self.canvas.set_toast(
                            format!("Saved template \"{trimmed}\""),
                            theme::ACCENT_EMERALD,
                            now_secs,
                        );
                    }
                    Err(e) => {
                        self.save_template_modal = Some(name_buf);
                        self.canvas.set_toast(
                            format!("Template save failed: {e}"),
                            theme::ACCENT_RED,
                            now_secs,
                        );
                    }
                }
            }
        } else {
            self.save_template_modal = Some(name_buf);
        }
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        if self.file_browser.open
            || self.quick_jump.open
            || self.save_template_modal.is_some()
        {
            return;
        }
        let now_secs = ctx.input(|i| i.time);

        // Save, Save As & Load work globally even if an inspector field is focused
        let (want_save_as, want_save, want_load, want_f1) = ctx.input_mut(|i| {
            let save_as = i.consume_shortcut(&SHORTCUT_SAVE_AS);
            let save = !save_as && i.consume_shortcut(&SHORTCUT_SAVE);
            (
                save_as,
                save,
                i.consume_shortcut(&SHORTCUT_LOAD),
                i.key_pressed(Key::F1),
            )
        });
        if want_save_as {
            self.save_as_topology_dialog(ctx, now_secs);
            return;
        }
        if want_save {
            self.save_current_or_prompt(ctx, now_secs);
            return;
        }
        if want_load {
            self.load_topology_dialog(ctx, now_secs);
            return;
        }
        if want_f1 {
            self.show_shortcuts_modal = !self.show_shortcuts_modal;
            return;
        }

        // Escape cancels modals, popups, active tool states, or clears selection
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.show_shortcuts_modal {
                self.show_shortcuts_modal = false;
                return;
            }
            if !ctx.wants_keyboard_input() {
                let had_transient = self.canvas.context_menu.is_some()
                    || self.canvas.port_picker.is_some()
                    || self.canvas.cable_from.is_some()
                    || self.canvas.power_from.is_some()
                    || self.canvas.ping_source.is_some()
                    || self.canvas.box_select.is_some()
                    || self.canvas.is_mutating_drag_active()
                    || self.dragging_palette.is_some();

                self.canvas.context_menu = None;
                self.canvas.port_picker = None;
                self.canvas.cable_from = None;
                self.canvas.power_from = None;
                self.canvas.ping_source = None;
                self.canvas.box_select = None;
                self.canvas.dragging_multi = None;
                self.canvas.dragging_rack = None;
                self.canvas.dragging_floor_node = None;
                self.canvas.dragging_rack_node = None;
                self.canvas.dragging_zone = None;
                self.canvas.resizing_zone = None;
                self.canvas.dragging_note = None;
                self.canvas.dragging_cable_waypoint = None;
                self.canvas.dragging_power_waypoint = None;
                self.canvas.dragging_template = None;
                self.dragging_palette = None;

                if !had_transient {
                    if self.tool_mode != ToolMode::Select {
                        self.tool_mode = ToolMode::Select;
                    } else {
                        self.canvas.clear_selection();
                    }
                }
                return;
            }
        }

        if ctx.wants_keyboard_input() {
            return;
        }

        // Command-modified shortcuts (Ctrl/Cmd + ...)
        let (
            quick_jump,
            redo,
            undo,
            copy_no_cables,
            copy,
            cut,
            paste,
            paste_text,
            dup,
            sel_all,
            clear_new,
            reset_view,
            fit_view,
        ) = ctx.input_mut(|i| {
            let quick_jump = i.consume_shortcut(&SHORTCUT_QUICK_JUMP);
            let redo = i.consume_shortcut(&SHORTCUT_REDO_SHIFT_Z)
                || i.consume_shortcut(&SHORTCUT_REDO_Y);
            let undo = !redo && i.consume_shortcut(&SHORTCUT_UNDO);
            let has_copy_event = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
            let copy_no_cables = i.consume_shortcut(&SHORTCUT_COPY_NO_CABLES)
                || (has_copy_event && i.modifiers.shift);
            let copy = !copy_no_cables
                && (i.consume_shortcut(&SHORTCUT_COPY) || has_copy_event);
            let cut = i.consume_shortcut(&SHORTCUT_CUT)
                || i.events.iter().any(|e| matches!(e, egui::Event::Cut));
            let paste_text = i.events.iter().find_map(|e| match e {
                egui::Event::Paste(s) => Some(s.clone()),
                _ => None,
            });
            let paste = paste_text.is_some() || i.consume_shortcut(&SHORTCUT_PASTE);
            let dup = i.consume_shortcut(&SHORTCUT_DUPLICATE);
            let sel_all = i.consume_shortcut(&SHORTCUT_SELECT_ALL);
            let clear_new = i.consume_shortcut(&SHORTCUT_NEW);
            let reset_view = i.consume_shortcut(&SHORTCUT_RESET_VIEW);
            let fit_view = i.consume_shortcut(&SHORTCUT_FIT_VIEW);
            (
                quick_jump,
                redo,
                undo,
                copy_no_cables,
                copy,
                cut,
                paste,
                paste_text,
                dup,
                sel_all,
                clear_new,
                reset_view,
                fit_view,
            )
        });

        if quick_jump {
            self.canvas.context_menu = None;
            self.quick_jump.open_all();
            return;
        }

        if undo {
            self.canvas.context_menu = None;
            self.perform_undo(now_secs);
            return;
        }
        if redo {
            self.canvas.context_menu = None;
            self.perform_redo(now_secs);
            return;
        }
        if copy_no_cables {
            self.canvas.context_menu = None;
            self.copy_current_selection(ctx, false, now_secs);
            return;
        }
        if copy {
            self.canvas.context_menu = None;
            self.copy_current_selection(ctx, true, now_secs);
            return;
        }
        if cut {
            self.canvas.context_menu = None;
            self.cut_current_selection(ctx, now_secs);
            return;
        }
        if paste {
            self.canvas.context_menu = None;
            let pointer_screen = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.latest_pos()));
            let (target_world, hovered_rack) = match pointer_screen {
                Some(sp) if self.canvas.last_canvas_rect.contains(sp) => {
                    let wp = self.canvas.screen_to_world(self.canvas.last_canvas_rect, sp);
                    let rack = self.canvas.rack_at_world_pos(&self.sim, wp);
                    (Some(sim_core::Vec2::new(wp.x, wp.y)), rack)
                }
                _ => {
                    // Pointer outside canvas -> center in current canvas viewport
                    let center_wp = self.canvas.screen_to_world(
                        self.canvas.last_canvas_rect,
                        self.canvas.last_canvas_rect.center(),
                    );
                    (Some(sim_core::Vec2::new(center_wp.x, center_wp.y)), None)
                }
            };
            self.paste_clipboard_at(paste_text.as_deref(), target_world, hovered_rack, now_secs);
            return;
        }
        if dup {
            self.canvas.context_menu = None;
            self.duplicate_current_selection(now_secs);
            return;
        }
        if sel_all {
            self.canvas.context_menu = None;
            self.select_all_canvas(now_secs);
            return;
        }
        if clear_new {
            self.canvas.context_menu = None;
            self.sim.clear_all();
            self.current_file = None;
            self.untitled_label = "Untitled";
            self.canvas.clear_selection();
            self.canvas.cable_from = None;
            self.canvas.power_from = None;
            self.canvas.ping_source = None;
            self.inspector.invalidate_buffers();
            self.canvas
                .set_toast("Cleared canvas (Ctrl+Z to undo)", theme::TEXT_SECONDARY, now_secs);
            return;
        }
        if reset_view {
            self.canvas.reset_view();
            return;
        }
        if fit_view {
            self.canvas.fit_to_topology(&self.sim);
            return;
        }

        // Delete / Backspace
        if ctx.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace)) {
            self.canvas.context_menu = None;
            self.delete_current_selection(now_secs);
            return;
        }

        // Zoom In / Zoom Out (works with or without Ctrl)
        let (zoom_in, zoom_out) = ctx.input(|i| {
            let allow_zoom_mods = !i.modifiers.alt;
            (
                allow_zoom_mods && (i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals)),
                allow_zoom_mods && i.key_pressed(Key::Minus),
            )
        });
        if zoom_in {
            self.canvas.zoom = (self.canvas.zoom * 1.18).clamp(0.35, 2.3);
            return;
        }
        if zoom_out {
            self.canvas.zoom = (self.canvas.zoom / 1.18).clamp(0.35, 2.3);
            return;
        }

        // Arrow key nudging (10px, or 40px with Shift)
        let nudge = ctx.input(|i| {
            if i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt {
                return egui::Vec2::ZERO;
            }
            let step = if i.modifiers.shift { 40.0 } else { 10.0 };
            let mut d = egui::Vec2::ZERO;
            if i.key_pressed(Key::ArrowLeft) {
                d.x -= step;
            }
            if i.key_pressed(Key::ArrowRight) {
                d.x += step;
            }
            if i.key_pressed(Key::ArrowUp) {
                d.y -= step;
            }
            if i.key_pressed(Key::ArrowDown) {
                d.y += step;
            }
            d
        });
        if nudge != egui::Vec2::ZERO {
            self.nudge_selection(nudge);
            return;
        }

        // Help modal toggle (?)
        if ctx.input(|i| {
            !i.modifiers.command
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && (i.key_pressed(Key::Questionmark)
                    || (i.modifiers.shift && i.key_pressed(Key::Slash)))
        }) {
            self.show_shortcuts_modal = !self.show_shortcuts_modal;
            return;
        }

        // Unmodified single-key shortcuts (tools, play/pause, step, view, log)
        let no_mods = ctx.input(|i| {
            !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.shift
        });
        if !no_mods {
            return;
        }

        ctx.input(|i| {
            if i.key_pressed(Key::Space) {
                self.playing = !self.playing;
            } else if i.key_pressed(Key::Period) {
                self.playing = false;
                self.tick_accumulator = 0.0;
                self.sim.step();
            } else if i.key_pressed(Key::Num1) || i.key_pressed(Key::V) {
                self.tool_mode = ToolMode::Select;
                self.canvas.ping_source = None;
                self.canvas.power_from = None;
            } else if i.key_pressed(Key::Num2) || i.key_pressed(Key::C) {
                self.tool_mode = ToolMode::PatchCable;
                self.canvas.ping_source = None;
                self.canvas.power_from = None;
            } else if i.key_pressed(Key::Num3) || i.key_pressed(Key::E) {
                self.tool_mode = ToolMode::PowerCord;
                self.canvas.cable_from = None;
                self.canvas.ping_source = None;
            } else if i.key_pressed(Key::Num4) || i.key_pressed(Key::P) {
                self.tool_mode = ToolMode::Ping;
                self.canvas.cable_from = None;
                self.canvas.power_from = None;
            } else if i.key_pressed(Key::F) {
                self.canvas.fit_to_topology(&self.sim);
            } else if i.key_pressed(Key::Home) {
                self.canvas.reset_view();
            } else if i.key_pressed(Key::R) {
                self.sim.reset_runtime_state();
                self.tick_accumulator = 0.0;
                self.canvas
                    .set_toast("Simulation runtime state reset", theme::TEXT_SECONDARY, now_secs);
            } else if i.key_pressed(Key::L) {
                self.event_log.open = !self.event_log.open;
            } else if i.key_pressed(Key::G) {
                self.canvas.snap_to_grid = !self.canvas.snap_to_grid;
                self.canvas.set_toast(
                    if self.canvas.snap_to_grid {
                        "Grid Snap ON (20px — hold Alt to bypass)"
                    } else {
                        "Grid Snap OFF"
                    },
                    theme::ACCENT_CYAN,
                    now_secs,
                );
            } else if i.key_pressed(Key::M) {
                self.canvas.show_minimap = !self.canvas.show_minimap;
                self.canvas.set_toast(
                    if self.canvas.show_minimap {
                        "Minimap shown"
                    } else {
                        "Minimap hidden"
                    },
                    theme::ACCENT_CYAN,
                    now_secs,
                );
            }
        });
    }

    fn save_to_path(&mut self, ctx: &egui::Context, mut path: PathBuf, now_secs: f64) {
        if path.extension().is_none() {
            path.set_extension("json");
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                let _ = fs::create_dir_all(parent);
            }
            if parent.is_dir() {
                self.last_dialog_dir = parent.to_path_buf();
            }
        }
        let topo_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Packet Forge Topology");
        match self.sim.export_json(topo_name) {
            Ok(json) => match fs::write(&path, json) {
                Ok(()) => {
                    let fname = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("topology.json")
                        .to_string();
                    self.current_file = Some(path);
                    self.saved_snapshot = self.sim.snapshot();
                    self.committed_snapshot = self.saved_snapshot.clone();
                    self.sync_window_title(ctx);
                    self.canvas
                        .set_toast(format!("Saved {fname}"), theme::ACCENT_GREEN, now_secs);
                }
                Err(e) => {
                    self.canvas
                        .set_toast(format!("Save failed: {e}"), theme::ACCENT_RED, now_secs);
                }
            },
            Err(e) => self.canvas.set_toast(e, theme::ACCENT_RED, now_secs),
        }
    }

    /// Save immediately to the currently open `.json` file (if any), otherwise open Save As window.
    fn save_current_or_prompt(&mut self, ctx: &egui::Context, now_secs: f64) {
        if let Some(path) = self.current_file.clone() {
            self.save_to_path(ctx, path, now_secs);
        } else {
            self.save_as_topology_dialog(ctx, now_secs);
        }
    }

    fn save_as_topology_dialog(&mut self, _ctx: &egui::Context, _now_secs: f64) {
        let default_name = self
            .current_file
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("topology.json")
            .to_string();
        let start_dir = self
            .current_file
            .as_deref()
            .and_then(|p| p.parent())
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.last_dialog_dir.clone());
        self.file_browser
            .open_save_as(Some(&start_dir), &default_name);
    }

    fn load_topology_dialog(&mut self, _ctx: &egui::Context, _now_secs: f64) {
        let start_dir = self
            .current_file
            .as_deref()
            .and_then(|p| p.parent())
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.last_dialog_dir.clone());
        self.file_browser.open_load(Some(&start_dir));
    }

    fn spawn_from_palette_click(&mut self, item: PaletteItemKind, now_secs: f64) {
        match item {
            PaletteItemKind::Rack(u_slots) => {
                let offset = (self.sim.racks.len() as f32) * 390.0;
                let pos = sim_core::Vec2::new(-self.canvas.pan.x + offset, -self.canvas.pan.y);
                let rid = self.sim.add_rack(None, pos, u_slots);
                self.canvas.select_single_rack(rid);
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
                            self.canvas.select_single_node(nid);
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
                self.canvas.select_single_node(nid);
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
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
                ui.spacing_mut().interact_size.y = 24.0;

                ui.horizontal_centered(|ui| {
                    // 1. Brand + Playback
                    if let Some(tex) = &self.app_icon {
                        ui.image((tex.id(), egui::vec2(22.0, 22.0)));
                    }
                    ui.label(
                        RichText::new("PACKET FORGE")
                            .strong()
                            .size(13.5)
                            .color(theme::ACCENT_CYAN),
                    );
                    if let Some(path) = &self.current_file {
                        let is_dirty = !self.committed_snapshot.topology_eq(&self.saved_snapshot);
                        let fname = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("topology.json");
                        let pill_txt = if is_dirty {
                            format!("*{fname}")
                        } else {
                            fname.to_string()
                        };
                        egui::Frame::new()
                            .fill(theme::BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(egui::Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(pill_txt)
                                        .monospace()
                                        .size(10.5)
                                        .color(if is_dirty {
                                            theme::ACCENT_AMBER
                                        } else {
                                            theme::TEXT_SECONDARY
                                        }),
                                )
                                .on_hover_text(path.display().to_string());
                            });
                    }

                    ui.separator();

                    let play_label = if self.playing { "Pause" } else { "Play" };
                    let play_col = if self.playing {
                        theme::ACCENT_EMERALD
                    } else {
                        theme::ACCENT_AMBER
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(play_label).strong().color(play_col))
                                .min_size(egui::vec2(0.0, 24.0)),
                        )
                        .on_hover_text("Play / Pause simulation (Space)")
                        .clicked()
                    {
                        self.playing = !self.playing;
                    }

                    if ui
                        .add(egui::Button::new("Step").min_size(egui::vec2(0.0, 24.0)))
                        .on_hover_text("Advance simulation clock by exactly 1 tick (.)")
                        .clicked()
                    {
                        self.playing = false;
                        self.tick_accumulator = 0.0;
                        self.sim.step();
                    }

                    ui.spacing_mut().slider_width = 56.0;
                    ui.add(
                        egui::Slider::new(&mut self.speed_multiplier, 0.25..=4.0)
                            .suffix("x")
                            .fixed_decimals(1),
                    )
                    .on_hover_text("Simulation speed multiplier");

                    egui::Frame::new()
                        .fill(theme::BG_INPUT)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(egui::Margin::symmetric(7, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("T:{:05}", self.sim.current_tick))
                                    .monospace()
                                    .strong()
                                    .size(11.0)
                                    .color(theme::ACCENT_CYAN),
                            );
                        });

                    ui.separator();

                    // 2. Edit & Tools
                    if ui
                        .add_enabled(
                            !self.undo_stack.is_empty(),
                            egui::Button::new("Undo").min_size(egui::vec2(0.0, 24.0)),
                        )
                        .on_hover_text(format!("Undo (Ctrl+Z) — {} step(s)", self.undo_stack.len()))
                        .clicked()
                    {
                        self.perform_undo(now_secs);
                    }
                    if ui
                        .add_enabled(
                            !self.redo_stack.is_empty(),
                            egui::Button::new("Redo").min_size(egui::vec2(0.0, 24.0)),
                        )
                        .on_hover_text(format!(
                            "Redo (Ctrl+Y / Ctrl+Shift+Z) — {} step(s)",
                            self.redo_stack.len()
                        ))
                        .clicked()
                    {
                        self.perform_redo(now_secs);
                    }

                    ui.separator();

                    let is_select = self.tool_mode == ToolMode::Select;
                    if ui
                        .selectable_label(
                            is_select,
                            RichText::new("Select").color(if is_select {
                                Color32::WHITE
                            } else {
                                theme::TEXT_PRIMARY
                            }),
                        )
                        .on_hover_text("Select, drag box select, & move items (1 or V)")
                        .clicked()
                    {
                        self.tool_mode = ToolMode::Select;
                        self.canvas.ping_source = None;
                        self.canvas.power_from = None;
                    }

                    let is_patch = self.tool_mode == ToolMode::PatchCable;
                    if ui
                        .selectable_label(
                            is_patch,
                            RichText::new("Patch").color(if is_patch {
                                Color32::WHITE
                            } else {
                                theme::cable_color(self.active_cable_color)
                            }),
                        )
                        .on_hover_text("Connect RJ45 Ethernet patch cables (2 or C)")
                        .clicked()
                    {
                        self.tool_mode = ToolMode::PatchCable;
                        self.canvas.ping_source = None;
                        self.canvas.power_from = None;
                    }

                    // Semantic cable type selector (each cable type has real speed, latency, PoE & reach specs)
                    let active_spec = self.active_cable_color.spec();
                    egui::ComboBox::from_id_salt("toolbar_cable_type")
                        .width(96.0)
                        .selected_text(
                            RichText::new(format!(
                                "• {} {}",
                                self.active_cable_color.short_type(),
                                active_spec.speed_label.replace("bps", "")
                            ))
                            .color(theme::cable_color(self.active_cable_color))
                            .strong(),
                        )
                        .show_ui(ui, |ui| {
                            ui.set_min_width(275.0);
                            for c in CableColor::ALL {
                                let col = theme::cable_color(c);
                                if ui
                                    .selectable_value(
                                        &mut self.active_cable_color,
                                        c,
                                        RichText::new(format!("• {}", c.label())).color(col),
                                    )
                                    .clicked()
                                {
                                    self.tool_mode = ToolMode::PatchCable;
                                    self.canvas.ping_source = None;
                                    self.canvas.power_from = None;
                                }
                            }
                        });

                    let is_power = self.tool_mode == ToolMode::PowerCord;
                    if ui
                        .selectable_label(
                            is_power,
                            RichText::new("⚡ Power").color(if is_power {
                                Color32::WHITE
                            } else {
                                theme::ACCENT_POWER_LIVE
                            }),
                        )
                        .on_hover_text(
                            "Plug AC power cords from Wall Outlet / UPS / PDU to devices (3 or E)",
                        )
                        .clicked()
                    {
                        self.tool_mode = ToolMode::PowerCord;
                        self.canvas.cable_from = None;
                        self.canvas.ping_source = None;
                    }

                    let is_ping = self.tool_mode == ToolMode::Ping;
                    if ui
                        .selectable_label(
                            is_ping,
                            RichText::new("Ping").color(if is_ping {
                                Color32::WHITE
                            } else {
                                theme::ACCENT_BLUE
                            }),
                        )
                        .on_hover_text("Dispatch animated ICMP Ping between devices (4 or P)")
                        .clicked()
                    {
                        self.tool_mode = ToolMode::Ping;
                        self.canvas.cable_from = None;
                        self.canvas.power_from = None;
                    }

                    ui.separator();

                    // 3. Canvas QoL & Telemetry
                    let snap_on = self.canvas.snap_to_grid;
                    if ui
                        .selectable_label(
                            snap_on,
                            RichText::new("Snap").color(if snap_on {
                                Color32::WHITE
                            } else {
                                theme::TEXT_SECONDARY
                            }),
                        )
                        .on_hover_text(
                            "Toggle 20px Grid Snap (G — hold Alt while dragging to bypass)",
                        )
                        .clicked()
                    {
                        self.canvas.snap_to_grid = !self.canvas.snap_to_grid;
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Find").strong().color(theme::ACCENT_CYAN),
                            )
                            .min_size(egui::vec2(0.0, 24.0)),
                        )
                        .on_hover_text("Quick Jump & Commands (Ctrl+K)")
                        .clicked()
                    {
                        self.quick_jump.open_all();
                    }

                    // Live Power & Health Pill
                    let total_watts = self.sim.total_active_watts();
                    let faults = self.sim.collect_faults();
                    let has_critical = faults.iter().any(|f| f.is_critical);
                    let (pill_text, pill_col, pill_bg, pill_tip) = if faults.is_empty() {
                        (
                            format!("⚡ {total_watts}W • OK"),
                            theme::ACCENT_EMERALD,
                            Color32::from_rgba_unmultiplied(52, 211, 153, 24),
                            format!(
                                "Total active load: {total_watts}W • All breakers, power feeds & links healthy (click to inspect)"
                            ),
                        )
                    } else {
                        let col = if has_critical {
                            theme::ACCENT_RED
                        } else {
                            theme::ACCENT_AMBER
                        };
                        let bg = if has_critical {
                            Color32::from_rgba_unmultiplied(239, 68, 68, 28)
                        } else {
                            Color32::from_rgba_unmultiplied(251, 191, 36, 26)
                        };
                        let preview: Vec<String> = faults
                            .iter()
                            .take(4)
                            .map(|f| format!("• {}", f.title))
                            .collect();
                        let extra = if faults.len() > 4 {
                            format!("\n... +{} more", faults.len() - 4)
                        } else {
                            String::new()
                        };
                        (
                            format!("⚡ {total_watts}W • ! {}", faults.len()),
                            col,
                            bg,
                            format!(
                                "Total active load: {total_watts}W\n{} active fault(s) — click to jump:\n{}{}",
                                faults.len(),
                                preview.join("\n"),
                                extra
                            ),
                        )
                    };
                    let health_resp = ui
                        .add(
                            egui::Button::new(
                                RichText::new(pill_text)
                                    .monospace()
                                    .strong()
                                    .size(11.0)
                                    .color(pill_col),
                            )
                            .fill(pill_bg)
                            .stroke(Stroke::new(1.0_f32, pill_col))
                            .corner_radius(CornerRadius::same(5))
                            .min_size(egui::vec2(0.0, 24.0)),
                        )
                        .on_hover_text(pill_tip);
                    if health_resp.clicked() {
                        self.quick_jump.open_faults();
                    }

                    // 4. Right-aligned File & View
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let help_open = self.show_shortcuts_modal;
                        if ui
                            .selectable_label(
                                help_open,
                                RichText::new("?").strong().color(if help_open {
                                    Color32::WHITE
                                } else {
                                    theme::TEXT_SECONDARY
                                }),
                            )
                            .on_hover_text("Keyboard Shortcuts (? or F1)")
                            .clicked()
                        {
                            self.show_shortcuts_modal = !self.show_shortcuts_modal;
                        }

                        ui.menu_button("View v", |ui| {
                            ui.set_min_width(196.0);
                            if ui.button("Fit / Center (F)").clicked() {
                                self.canvas.fit_to_topology(&self.sim);
                                ui.close_menu();
                            }
                            if ui.button("Reset Zoom (Ctrl+0)").clicked() {
                                self.canvas.reset_view();
                                ui.close_menu();
                            }
                            ui.separator();
                            let snap_lbl = if self.canvas.snap_to_grid {
                                "Toggle Grid Snap (G)  • ON"
                            } else {
                                "Toggle Grid Snap (G)  • OFF"
                            };
                            if ui.button(snap_lbl).clicked() {
                                self.canvas.snap_to_grid = !self.canvas.snap_to_grid;
                                self.canvas.set_toast(
                                    if self.canvas.snap_to_grid {
                                        "Grid Snap ON (20px — hold Alt to bypass)"
                                    } else {
                                        "Grid Snap OFF"
                                    },
                                    theme::ACCENT_CYAN,
                                    now_secs,
                                );
                                ui.close_menu();
                            }
                            let map_lbl = if self.canvas.show_minimap {
                                "Toggle Minimap (M)  • ON"
                            } else {
                                "Toggle Minimap (M)  • OFF"
                            };
                            if ui.button(map_lbl).clicked() {
                                self.canvas.show_minimap = !self.canvas.show_minimap;
                                self.canvas.set_toast(
                                    if self.canvas.show_minimap {
                                        "Minimap shown"
                                    } else {
                                        "Minimap hidden"
                                    },
                                    theme::ACCENT_CYAN,
                                    now_secs,
                                );
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Keyboard Shortcuts (?)").clicked() {
                                self.show_shortcuts_modal = !self.show_shortcuts_modal;
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("File v", |ui| {
                            ui.set_min_width(176.0);
                            if ui.button("Save As... (Ctrl+Shift+S)").clicked() {
                                self.save_as_topology_dialog(ctx, now_secs);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Starter Rack").clicked() {
                                self.sim = Simulation::with_starter_topology();
                                self.current_file = None;
                                self.untitled_label = "Starter Rack";
                                self.saved_snapshot = self.sim.snapshot();
                                self.canvas.clear_selection();
                                if let Some(rid) = self.sim.racks.keys().next().copied() {
                                    self.canvas.select_single_rack(rid);
                                }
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
                                ui.close_menu();
                            }
                            if ui.button("Reset Sim (R)").clicked() {
                                self.sim.reset_runtime_state();
                                self.tick_accumulator = 0.0;
                                self.canvas.set_toast(
                                    "Simulation runtime state reset",
                                    theme::TEXT_SECONDARY,
                                    now_secs,
                                );
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .button(RichText::new("Clear Canvas (Ctrl+N)").color(theme::ACCENT_ROSE))
                                .clicked()
                            {
                                self.sim.clear_all();
                                self.current_file = None;
                                self.untitled_label = "Untitled";
                                self.canvas.clear_selection();
                                self.canvas.cable_from = None;
                                self.canvas.power_from = None;
                                self.canvas.ping_source = None;
                                self.inspector.invalidate_buffers();
                                ui.close_menu();
                            }
                        });

                        if ui
                            .add(egui::Button::new("Load").min_size(egui::vec2(0.0, 24.0)))
                            .on_hover_text("Load topology .json (Ctrl+O, or drag & drop .json)")
                            .clicked()
                        {
                            self.load_topology_dialog(ctx, now_secs);
                        }

                        let save_tip = match &self.current_file {
                            Some(p) => format!("Save to {} (Ctrl+S)", p.display()),
                            None => "Save topology .json (Ctrl+S)".to_string(),
                        };
                        if ui
                            .add(egui::Button::new("Save").min_size(egui::vec2(0.0, 24.0)))
                            .on_hover_text(save_tip)
                            .clicked()
                        {
                            self.save_current_or_prompt(ctx, now_secs);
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
        self.handle_dropped_files(ctx, now_secs);

        // 1. Top Toolbar
        self.show_top_toolbar(ctx);

        // 2. Bottom Collapsible Event Log Drawer
        if let Some(clicked_node) = show_event_log_drawer(ctx, &mut self.sim, &mut self.event_log) {
            self.canvas.select_single_node(clicked_node);
        }

        // 3. Left Hardware Palette Sidebar
        egui::SidePanel::left("hardware_palette")
            .resizable(true)
            .default_width(248.0)
            .min_width(215.0)
            .max_width(330.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .show(ctx, |ui| match show_palette(ui, &mut self.palette_state) {
                PaletteAction::None => {}
                PaletteAction::StartDrag(item) => {
                    self.dragging_palette = Some(item);
                }
                PaletteAction::SpawnDefault(item) => {
                    self.spawn_from_palette_click(item, now_secs);
                }
                PaletteAction::SpawnTemplate(tpl) => {
                    self.stamp_template_at(&tpl, None, now_secs);
                }
                PaletteAction::StartDragTemplate(tpl) => {
                    self.canvas.dragging_template = Some(tpl);
                }
                PaletteAction::SaveSelectionAsTemplate => {
                    self.open_save_template_modal(now_secs);
                }
                PaletteAction::AddFloorZone => {
                    self.add_floor_zone_at(self.viewport_center_world(), now_secs);
                }
                PaletteAction::AddStickyNote => {
                    self.add_sticky_note_at(self.viewport_center_world(), now_secs);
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
                    self.canvas.selected_zone,
                    self.canvas.selected_note,
                    &self.canvas.selected_racks,
                    &self.canvas.selected_nodes,
                ) {
                    InspectorAction::None => {}
                    InspectorAction::SelectNode(nid) => {
                        self.canvas.select_single_node(nid);
                    }
                    InspectorAction::SelectRack(rid) => {
                        self.canvas.select_single_rack(rid);
                    }
                    InspectorAction::DeleteNode(nid) => {
                        self.sim.remove_device(nid);
                        self.canvas.clear_selection();
                        self.inspector.invalidate_buffers();
                    }
                    InspectorAction::DeleteRack(rid) => {
                        self.sim.remove_rack(rid);
                        self.canvas.clear_selection();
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
                    InspectorAction::DeleteZone(zid) => {
                        self.sim.remove_zone(zid);
                        self.canvas.clear_selection();
                        self.inspector.invalidate_buffers();
                    }
                    InspectorAction::DeleteNote(nid) => {
                        self.sim.remove_note(nid);
                        self.canvas.clear_selection();
                        self.inspector.invalidate_buffers();
                    }
                    InspectorAction::StartPingFrom(nid) => {
                        self.tool_mode = ToolMode::Ping;
                        self.canvas.ping_source = Some(nid);
                    }
                    InspectorAction::EnsurePlaying => {
                        self.playing = true;
                        ctx.request_repaint();
                    }
                    InspectorAction::CopySelection => {
                        self.copy_current_selection(ctx, true, now_secs);
                    }
                    InspectorAction::CutSelection => {
                        self.cut_current_selection(ctx, now_secs);
                    }
                    InspectorAction::DuplicateSelection => {
                        self.duplicate_current_selection(now_secs);
                    }
                    InspectorAction::DeleteMultiSelection => {
                        self.delete_current_selection(now_secs);
                    }
                    InspectorAction::ClearSelection => {
                        self.canvas.clear_selection();
                    }
                    InspectorAction::SaveSelectionAsTemplate => {
                        self.open_save_template_modal(now_secs);
                    }
                    InspectorAction::Toast(msg, col) => {
                        self.canvas.set_toast(msg, col, now_secs);
                    }
                }
            });

        // 5. Center Interactive Infinite Canvas
        let sub_tick_alpha = if self.playing {
            self.tick_accumulator.clamp(0.0, 1.0)
        } else {
            0.0
        };

        let caps = CanvasCapabilities {
            can_undo: !self.undo_stack.is_empty(),
            can_redo: !self.redo_stack.is_empty(),
            has_clipboard: self.clipboard.as_ref().is_some_and(|c| !c.is_empty()),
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
                    &mut self.wire_opacity,
                    sub_tick_alpha,
                    &mut self.dragging_palette,
                    caps,
                );
                if outcome.triggered_ping {
                    self.playing = true;
                    ctx.request_repaint();
                }
                if outcome.topology_changed {
                    self.inspector.invalidate_buffers();
                }
                if let Some((tpl, world_pos)) = outcome.drop_template {
                    self.stamp_template_at(&tpl, Some(world_pos), now_secs);
                }
                if let Some(action) = outcome.context_action {
                    match action {
                        CanvasContextAction::Copy => {
                            self.copy_current_selection(ctx, true, now_secs);
                        }
                        CanvasContextAction::CopyWithoutCables => {
                            self.copy_current_selection(ctx, false, now_secs);
                        }
                        CanvasContextAction::Cut => {
                            self.cut_current_selection(ctx, now_secs);
                        }
                        CanvasContextAction::PasteAt {
                            world_pos,
                            target_rack,
                        } => {
                            self.paste_clipboard_at(None, Some(world_pos), target_rack, now_secs);
                        }
                        CanvasContextAction::Duplicate => {
                            self.duplicate_current_selection(now_secs);
                        }
                        CanvasContextAction::SelectAll => {
                            self.select_all_canvas(now_secs);
                        }
                        CanvasContextAction::DeleteSelection => {
                            self.delete_current_selection(now_secs);
                        }
                        CanvasContextAction::Undo => {
                            self.perform_undo(now_secs);
                        }
                        CanvasContextAction::Redo => {
                            self.perform_redo(now_secs);
                        }
                        CanvasContextAction::StartPingFrom(nid) => {
                            self.tool_mode = ToolMode::Ping;
                            self.canvas.ping_source = Some(nid);
                            self.canvas.select_single_node(nid);
                        }
                        CanvasContextAction::TogglePower(nid) => {
                            if let Some(dev) = self.sim.device_mut(nid) {
                                dev.power.power_switch = !dev.power.power_switch;
                                if dev.power.power_switch {
                                    dev.power.tripped = false;
                                }
                                let state_txt = if dev.power.power_switch { "ON" } else { "OFF" };
                                let dname = dev.name.clone();
                                self.sim.recompute_power_grid(false);
                                self.canvas.set_toast(
                                    format!("{dname} power switched {state_txt}"),
                                    theme::ACCENT_POWER_LIVE,
                                    now_secs,
                                );
                            }
                        }
                        CanvasContextAction::ResetCableWaypoints(lid) => {
                            if let Some(link) = self.sim.links.get_mut(&lid) {
                                link.waypoints.clear();
                                self.canvas.set_toast(
                                    "Reset patch cable routing",
                                    theme::ACCENT_CYAN,
                                    now_secs,
                                );
                            }
                        }
                        CanvasContextAction::ResetPowerWaypoints(plid) => {
                            if let Some(pl) = self.sim.power_links.get_mut(&plid) {
                                pl.waypoints.clear();
                                self.canvas.set_toast(
                                    "Reset power cord routing",
                                    theme::ACCENT_POWER_LIVE,
                                    now_secs,
                                );
                            }
                        }
                        CanvasContextAction::FitToScreen => {
                            self.canvas.fit_to_topology(&self.sim);
                        }
                        CanvasContextAction::ResetView => {
                            self.canvas.reset_view();
                        }
                        CanvasContextAction::AddZoneAt(pos) => {
                            self.add_floor_zone_at(pos, now_secs);
                        }
                        CanvasContextAction::AddNoteAt(pos) => {
                            self.add_sticky_note_at(pos, now_secs);
                        }
                        CanvasContextAction::SaveSelectionAsTemplate => {
                            self.open_save_template_modal(now_secs);
                        }
                        CanvasContextAction::AlignSelection(op) => {
                            if apply_align(&mut self.sim, &self.canvas, op) {
                                self.canvas.set_toast(
                                    "Aligned selection",
                                    theme::ACCENT_CYAN,
                                    now_secs,
                                );
                            }
                        }
                    }
                }
            });

        // 6. Floating Packet Forge Modals (Quick Jump, Save Template, File Browser, Shortcuts)
        let qj_action = self.quick_jump.show(ctx, &self.sim);
        if qj_action != QuickJumpAction::None {
            self.handle_quick_jump_action(ctx, qj_action, now_secs);
        }
        self.show_save_template_modal(ctx, now_secs);

        match self.file_browser.show(ctx) {
            FileDialogAction::None | FileDialogAction::Cancelled => {}
            FileDialogAction::ConfirmSave(path) => {
                self.save_to_path(ctx, path, now_secs);
            }
            FileDialogAction::ConfirmLoad(path) => match fs::read_to_string(&path) {
                Ok(content) => {
                    self.load_topology_from_content(ctx, path, &content, now_secs);
                }
                Err(e) => {
                    self.canvas
                        .set_toast(format!("Load failed: {e}"), theme::ACCENT_RED, now_secs);
                }
            },
        }
        self.show_shortcuts_window(ctx);

        // 7. Auto-commit any completed topology mutation to the Undo/Redo history stack
        self.commit_history_if_changed(ctx);

        // 8. Keep OS window title synced with active `.json` filename & unsaved indicator
        self.sync_window_title(ctx);
    }
}

impl PacketForgeApp {
    fn show_shortcuts_window(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts_modal {
            return;
        }
        let mut open = self.show_shortcuts_modal;
        let default_size = egui::vec2(480.0, 460.0);
        let screen = ctx.screen_rect();
        let default_pos = egui::pos2(
            (screen.center().x - default_size.x * 0.5).max(screen.left() + 16.0),
            (screen.center().y - default_size.y * 0.5).max(screen.top() + 52.0),
        );

        egui::Window::new("Keyboard Shortcuts")
            .id(egui::Id::new("packet_forge_shortcuts_window"))
            .open(&mut open)
            .movable(true)
            .collapsible(true)
            .resizable(true)
            .constrain(true)
            .default_pos(default_pos)
            .default_size(default_size)
            .min_width(340.0)
            .min_height(220.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    shortcut_section(
                        ui,
                        "EDITING & HISTORY",
                        &[
                            ("Ctrl+Z", "Undo last topology edit"),
                            ("Ctrl+Y / Ctrl+Shift+Z", "Redo"),
                            ("Ctrl+C", "Copy selected racks, devices & internal cables"),
                            ("Ctrl+Shift+C", "Copy selected racks & devices WITHOUT cables"),
                            ("Ctrl+X", "Cut selection"),
                            ("Ctrl+V", "Paste clipboard at mouse cursor (or Right-Click -> Paste Here)"),
                            ("Ctrl+D", "Duplicate selection in place"),
                            ("Ctrl+A", "Select all racks & floor devices"),
                            ("Delete / Backspace", "Delete selected item(s) or cable"),
                            ("Arrow Keys / Shift+Arrow", "Nudge selected items (10px / 40px)"),
                            ("Esc", "Close menu, cancel tool, or clear selection"),
                        ],
                    );
                    ui.add_space(8.0);
                    shortcut_section(
                        ui,
                        "MOUSE & SELECTION",
                        &[
                            ("Left-Drag (empty canvas)", "Drag box select (Marquee)"),
                            ("Shift + Left-Drag", "Additive box select"),
                            ("Alt + Drag", "Temporarily bypass Grid Snap while dragging"),
                            ("Shift / Ctrl + Click", "Toggle rack or device in multi-selection"),
                            ("Right-Click", "Context menu (Copy, Cut, Paste Here, Delete...)"),
                            ("Right-Drag / Middle-Drag", "Pan canvas"),
                            ("Mouse Wheel", "Zoom centered on cursor"),
                        ],
                    );
                    ui.add_space(8.0);
                    shortcut_section(
                        ui,
                        "TOOLS & SIMULATION",
                        &[
                            ("1 or V", "Select tool"),
                            ("2 or C", "Patch Cable tool"),
                            ("3 or E", "AC Power Cord tool"),
                            ("4 or P", "Ping tool"),
                            ("Space", "Play / Pause simulation"),
                            (".", "Step forward 1 simulation tick"),
                            ("R", "Reset simulation runtime caches & logs"),
                            ("L", "Toggle bottom Live Packet Inspector"),
                        ],
                    );
                    ui.add_space(8.0);
                    shortcut_section(
                        ui,
                        "FILE & VIEWPORT",
                        &[
                            ("Ctrl+K", "Quick Jump & Command Palette (devices, IPs, faults, commands)"),
                            ("G", "Toggle 20px Grid Snap"),
                            ("M", "Toggle interactive corner Minimap"),
                            ("Ctrl+S", "Save topology (or Save As if untitled)"),
                            ("Ctrl+Shift+S", "Save topology as a new .json file"),
                            ("Ctrl+O", "Load topology (.json) — or drag & drop file"),
                            ("Ctrl+N", "Clear canvas (undoable)"),
                            ("F or Ctrl+1", "Fit topology to screen"),
                            ("Ctrl+0 or Home", "Reset zoom (100%) & center view"),
                            ("+ / -", "Zoom in / Zoom out"),
                            ("? or F1", "Toggle this shortcuts guide"),
                        ],
                    );
                });
            });
        self.show_shortcuts_modal = open;
    }
}

fn shortcut_section(ui: &mut egui::Ui, title: &str, rows: &[(&str, &str)]) {
    ui.label(
        RichText::new(title)
            .size(10.5)
            .strong()
            .color(theme::ACCENT_CYAN),
    );
    ui.add_space(3.0);
    egui::Frame::new()
        .fill(theme::BG_CARD)
        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            egui::Grid::new(title)
                .num_columns(2)
                .spacing(egui::vec2(16.0, 5.0))
                .show(ui, |ui| {
                    for &(keys, desc) in rows {
                        ui.label(
                            RichText::new(keys)
                                .monospace()
                                .strong()
                                .size(11.0)
                                .color(theme::TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(desc)
                                .size(11.5)
                                .color(theme::TEXT_SECONDARY),
                        );
                        ui.end_row();
                    }
                });
        });
}

fn format_clipboard_summary(verb: &str, racks: usize, devices: usize, links: usize) -> String {
    let mut parts = Vec::new();
    if racks > 0 {
        let s = if racks == 1 { "" } else { "s" };
        parts.push(format!("{racks} rack{s}"));
    }
    if devices > 0 {
        let s = if devices == 1 { "" } else { "s" };
        parts.push(format!("{devices} device{s}"));
    }
    if links > 0 {
        let s = if links == 1 { "" } else { "s" };
        parts.push(format!("{links} cable{s}"));
    }
    if parts.is_empty() {
        verb.to_string()
    } else {
        format!("{verb} {}", parts.join(", "))
    }
}
