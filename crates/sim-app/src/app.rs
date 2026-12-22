use crate::canvas::{
    show_canvas, translate_selection_group, CanvasCapabilities, CanvasContextAction, CanvasState,
    ToolMode, WireOpacity,
};
use crate::event_log::{show_event_log_drawer, EventLogState};
use crate::inspector::{InspectorAction, InspectorState};
use crate::palette::{show_palette, PaletteAction, PaletteItemKind};
use crate::theme;
use egui::{Color32, CornerRadius, Key, KeyboardShortcut, Modifiers, RichText, Stroke};
use sim_core::{CableColor, ClipboardData, NodeId, RackId, Simulation, TopologySnapshot};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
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
    wire_opacity: WireOpacity,
    canvas: CanvasState,
    inspector: InspectorState,
    event_log: EventLogState,
    dragging_palette: Option<PaletteItemKind>,

    dialog_tx: Sender<FileDialogResult>,
    dialog_rx: Receiver<FileDialogResult>,
    dialog_open: bool,
    current_file: Option<PathBuf>,
    untitled_label: &'static str,
    last_dialog_dir: Option<PathBuf>,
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
        let (dialog_tx, dialog_rx) = mpsc::channel();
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
            dragging_palette: None,
            dialog_tx,
            dialog_rx,
            dialog_open: false,
            current_file: None,
            untitled_label: "Starter Rack",
            last_dialog_dir: default_dialog_dir(),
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
                        self.last_dialog_dir = Some(parent.to_path_buf());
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
        }
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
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
                self.canvas.dragging_cable_waypoint = None;
                self.canvas.dragging_power_waypoint = None;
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
            }
        });
    }

    fn poll_file_dialog_results(&mut self, ctx: &egui::Context, now_secs: f64) {
        while let Ok(res) = self.dialog_rx.try_recv() {
            self.dialog_open = false;
            match res {
                FileDialogResult::Saved(Ok(path)) => {
                    if let Some(parent) = path.parent() {
                        if parent.is_dir() {
                            self.last_dialog_dir = Some(parent.to_path_buf());
                        }
                    }
                    let fname = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("topology.json")
                        .to_string();
                    self.current_file = Some(path);
                    self.saved_snapshot = self.sim.snapshot();
                    self.committed_snapshot = self.saved_snapshot.clone();
                    self.sync_window_title(ctx);
                    self.canvas.set_toast(
                        format!("Saved {fname}"),
                        theme::ACCENT_GREEN,
                        now_secs,
                    );
                }
                FileDialogResult::Saved(Err(e)) => {
                    self.canvas.set_toast(e, theme::ACCENT_RED, now_secs);
                }
                FileDialogResult::Loaded(Ok((path, content))) => {
                    self.load_topology_from_content(ctx, path, &content, now_secs);
                }
                FileDialogResult::Loaded(Err(e)) => {
                    self.canvas.set_toast(e, theme::ACCENT_RED, now_secs);
                }
                FileDialogResult::Cancelled => {}
            }
        }
    }

    /// Save immediately to the currently open `.json` file (if any), otherwise open Save As dialog.
    fn save_current_or_prompt(&mut self, ctx: &egui::Context, now_secs: f64) {
        if let Some(path) = self.current_file.clone() {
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
                        self.saved_snapshot = self.sim.snapshot();
                        self.committed_snapshot = self.saved_snapshot.clone();
                        self.sync_window_title(ctx);
                        self.canvas.set_toast(
                            format!("Saved {fname}"),
                            theme::ACCENT_GREEN,
                            now_secs,
                        );
                    }
                    Err(e) => {
                        self.canvas
                            .set_toast(format!("Save failed: {e}"), theme::ACCENT_RED, now_secs);
                    }
                },
                Err(e) => self.canvas.set_toast(e, theme::ACCENT_RED, now_secs),
            }
        } else {
            self.save_as_topology_dialog(ctx, now_secs);
        }
    }

    fn save_as_topology_dialog(&mut self, ctx: &egui::Context, now_secs: f64) {
        if self.dialog_open {
            return;
        }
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
            .or_else(|| self.last_dialog_dir.clone())
            .or_else(default_dialog_dir);

        // Snapshot current sim so we can stamp the chosen filename stem into `TopologyFile.name`
        let sim_clone = self.sim.clone();

        self.dialog_open = true;
        let tx = self.dialog_tx.clone();
        let ctx_clone = ctx.clone();
        let _ = now_secs;

        thread::spawn(move || {
            let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                match run_save_file_dialog(start_dir.as_deref(), &default_name) {
                    Ok(Some(mut path)) => {
                        if path.extension().is_none() {
                            path.set_extension("json");
                        }
                        let topo_name = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Packet Forge Topology");
                        match sim_clone.export_json(topo_name) {
                            Ok(json) => match fs::write(&path, json) {
                                Ok(()) => FileDialogResult::Saved(Ok(path)),
                                Err(e) => FileDialogResult::Saved(Err(format!("Save failed: {e}"))),
                            },
                            Err(e) => FileDialogResult::Saved(Err(e)),
                        }
                    }
                    Ok(None) => FileDialogResult::Cancelled,
                    Err(e) => FileDialogResult::Saved(Err(format!("Save dialog error: {e}"))),
                }
            })) {
                Ok(res) => res,
                Err(_) => FileDialogResult::Saved(Err("Save dialog crashed unexpectedly".into())),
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
        let start_dir = self
            .current_file
            .as_deref()
            .and_then(|p| p.parent())
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| self.last_dialog_dir.clone())
            .or_else(default_dialog_dir);

        self.dialog_open = true;
        let tx = self.dialog_tx.clone();
        let ctx_clone = ctx.clone();

        thread::spawn(move || {
            let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                match run_open_file_dialog(start_dir.as_deref()) {
                    Ok(Some(path)) => match fs::read_to_string(&path) {
                        Ok(content) => FileDialogResult::Loaded(Ok((path, content))),
                        Err(e) => FileDialogResult::Loaded(Err(format!("Load failed: {e}"))),
                    },
                    Ok(None) => FileDialogResult::Cancelled,
                    Err(e) => FileDialogResult::Loaded(Err(format!("Open dialog error: {e}"))),
                }
            })) {
                Ok(res) => res,
                Err(_) => FileDialogResult::Loaded(Err("Open dialog crashed unexpectedly".into())),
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
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(tex) = &self.app_icon {
                        ui.image((tex.id(), egui::vec2(24.0, 24.0)));
                    }
                    ui.label(
                        RichText::new("PACKET FORGE")
                            .strong()
                            .size(14.0)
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
                            .inner_margin(egui::Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(pill_txt)
                                        .monospace()
                                        .size(11.0)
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

                    let play_label = if self.playing { "⏸ Pause" } else { "▶ Play" };
                    let play_col = if self.playing {
                        theme::ACCENT_EMERALD
                    } else {
                        theme::ACCENT_AMBER
                    };
                    if ui
                        .button(RichText::new(play_label).strong().color(play_col))
                        .on_hover_text("Play / Pause simulation (Space)")
                        .clicked()
                    {
                        self.playing = !self.playing;
                    }

                    if ui
                        .button("⏭ Step")
                        .on_hover_text("Advance simulation clock by exactly 1 tick (.)")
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

                    // Undo / Redo buttons
                    if ui
                        .add_enabled(!self.undo_stack.is_empty(), egui::Button::new("↶"))
                        .on_hover_text(format!("Undo (Ctrl+Z) — {} step(s)", self.undo_stack.len()))
                        .clicked()
                    {
                        self.perform_undo(now_secs);
                    }
                    if ui
                        .add_enabled(!self.redo_stack.is_empty(), egui::Button::new("↷"))
                        .on_hover_text(format!(
                            "Redo (Ctrl+Y / Ctrl+Shift+Z) — {} step(s)",
                            self.redo_stack.len()
                        ))
                        .clicked()
                    {
                        self.perform_redo(now_secs);
                    }

                    ui.separator();

                    // Cursor Tool Modes
                    if ui
                        .selectable_label(self.tool_mode == ToolMode::Select, "↖ Select")
                        .on_hover_text("Select, drag box select, & move items (1 or V)")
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
                        .on_hover_text("Connect RJ45 Ethernet patch cables (2 or C)")
                        .clicked()
                    {
                        self.tool_mode = ToolMode::PatchCable;
                        self.canvas.ping_source = None;
                        self.canvas.power_from = None;
                    }

                    // Semantic cable type selector (each cable type has its own assigned color)
                    egui::ComboBox::from_id_salt("toolbar_cable_type")
                        .width(86.0)
                        .selected_text(
                            RichText::new(format!("● {}", self.active_cable_color.short_type()))
                                .color(theme::cable_color(self.active_cable_color))
                                .strong(),
                        )
                        .show_ui(ui, |ui| {
                            for c in CableColor::ALL {
                                let col = theme::cable_color(c);
                                if ui
                                    .selectable_value(
                                        &mut self.active_cable_color,
                                        c,
                                        RichText::new(format!("● {}", c.label())).color(col),
                                    )
                                    .clicked()
                                {
                                    self.tool_mode = ToolMode::PatchCable;
                                    self.canvas.ping_source = None;
                                    self.canvas.power_from = None;
                                }
                            }
                        });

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
                        .on_hover_text("Plug AC power cords from Wall Outlet / UPS / PDU to devices (3 or E)")
                        .clicked()
                    {
                        self.tool_mode = ToolMode::PowerCord;
                        self.canvas.cable_from = None;
                        self.canvas.ping_source = None;
                    }

                    let ping_btn = ui
                        .selectable_label(
                            self.tool_mode == ToolMode::Ping,
                            RichText::new("📡 Ping").color(if self.tool_mode == ToolMode::Ping {
                                Color32::WHITE
                            } else {
                                theme::ACCENT_BLUE
                            }),
                        )
                        .on_hover_text("Dispatch animated ICMP Ping between devices (4 or P)");
                    if ping_btn.clicked() {
                        self.tool_mode = ToolMode::Ping;
                        self.canvas.cable_from = None;
                        self.canvas.power_from = None;
                    }

                    // Right-aligned topology controls
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .selectable_label(self.show_shortcuts_modal, "?")
                            .on_hover_text("Keyboard Shortcuts (? or F1)")
                            .clicked()
                        {
                            self.show_shortcuts_modal = !self.show_shortcuts_modal;
                        }
                        if ui
                            .add_enabled(!self.dialog_open, egui::Button::new("Load"))
                            .on_hover_text("Load topology .json (Ctrl+O, or drag & drop .json)")
                            .clicked()
                        {
                            self.load_topology_dialog(ctx, now_secs);
                        }
                        if ui
                            .add_enabled(!self.dialog_open, egui::Button::new("Save As"))
                            .on_hover_text("Save topology to a new .json file (Ctrl+Shift+S)")
                            .clicked()
                        {
                            self.save_as_topology_dialog(ctx, now_secs);
                        }
                        let save_tip = match &self.current_file {
                            Some(p) => format!("Save to {} (Ctrl+S)", p.display()),
                            None => "Save topology .json (Ctrl+S)".to_string(),
                        };
                        if ui
                            .add_enabled(!self.dialog_open, egui::Button::new("Save"))
                            .on_hover_text(save_tip)
                            .clicked()
                        {
                            self.save_current_or_prompt(ctx, now_secs);
                        }
                        if ui
                            .button("Clear")
                            .on_hover_text("Remove all racks, devices, and patch cables (Ctrl+N)")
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
                        }
                        if ui
                            .button("Starter Rack")
                            .on_hover_text("Reload pre-configured 10U Core Rack + 2 PCs")
                            .clicked()
                        {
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
                        }
                        if ui
                            .button("Reset Sim")
                            .on_hover_text("Clear caches, logs, and in-flight packets (R)")
                            .clicked()
                        {
                            self.sim.reset_runtime_state();
                            self.tick_accumulator = 0.0;
                        }
                        if ui
                            .button("Center")
                            .on_hover_text("Reset canvas pan & zoom (Ctrl+0 / Home; F to Fit)")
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
        self.poll_file_dialog_results(ctx, now_secs);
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
                    }
                }
            });

        // 6. Optional Keyboard Shortcuts Cheat-Sheet Modal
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
        egui::Window::new("Keyboard Shortcuts")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .fixed_size(egui::Vec2::new(470.0, 460.0))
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
                            ("Ctrl+V", "Paste clipboard (or Right-Click -> Paste Here)"),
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

fn default_dialog_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let docs = home.join("Documents");
        if docs.is_dir() {
            return Some(docs);
        }
        if home.is_dir() {
            return Some(home);
        }
    }
    std::env::current_dir().ok()
}

fn is_kde_desktop() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .map(|v| v.to_ascii_uppercase().contains("KDE"))
        .unwrap_or(false)
}

fn try_kdialog_save(start_dir: Option<&Path>, default_name: &str) -> Option<Result<Option<PathBuf>, String>> {
    if !is_kde_desktop() {
        return None;
    }
    let start_arg = match start_dir {
        Some(dir) => dir.join(default_name),
        None => PathBuf::from(default_name),
    };
    let output = Command::new("kdialog")
        .arg("--title")
        .arg("Save Packet Forge Topology")
        .arg("--getsavefilename")
        .arg(start_arg)
        .arg("JSON Topology (*.json);;All Files (*)")
        .output()
        .ok()?;

    if output.status.success() {
        let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if chosen.is_empty() {
            Some(Ok(None))
        } else {
            Some(Ok(Some(PathBuf::from(chosen))))
        }
    } else {
        // Exit code 1 means user clicked Cancel in kdialog
        Some(Ok(None))
    }
}

fn try_kdialog_open(start_dir: Option<&Path>) -> Option<Result<Option<PathBuf>, String>> {
    if !is_kde_desktop() {
        return None;
    }
    let start_arg = start_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let output = Command::new("kdialog")
        .arg("--title")
        .arg("Load Packet Forge Topology")
        .arg("--getopenfilename")
        .arg(start_arg)
        .arg("JSON Topology (*.json);;All Files (*)")
        .output()
        .ok()?;

    if output.status.success() {
        let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if chosen.is_empty() {
            Some(Ok(None))
        } else {
            Some(Ok(Some(PathBuf::from(chosen))))
        }
    } else {
        Some(Ok(None))
    }
}

fn run_save_file_dialog(
    start_dir: Option<&Path>,
    default_name: &str,
) -> Result<Option<PathBuf>, String> {
    if let Some(res) = try_kdialog_save(start_dir, default_name) {
        return res;
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Dialog runtime error: {e}"))?;
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("Save Packet Forge Topology")
        .set_file_name(default_name)
        .add_filter("JSON Topology", &["json"])
        .add_filter("All Files", &["*"]);
    if let Some(dir) = start_dir {
        dialog = dialog.set_directory(dir);
    }
    let handle = rt.block_on(dialog.save_file());
    Ok(handle.map(|f| f.path().to_path_buf()))
}

fn run_open_file_dialog(start_dir: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if let Some(res) = try_kdialog_open(start_dir) {
        return res;
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Dialog runtime error: {e}"))?;
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("Load Packet Forge Topology")
        .add_filter("JSON Topology", &["json"])
        .add_filter("All Files", &["*"]);
    if let Some(dir) = start_dir {
        dialog = dialog.set_directory(dir);
    }
    let handle = rt.block_on(dialog.pick_file());
    Ok(handle.map(|f| f.path().to_path_buf()))
}
