use crate::canvas::{
    apply_align, show_canvas, translate_selection_group, CanvasCapabilities, CanvasContextAction,
    CanvasState, ToolMode, WireOpacity,
};
use crate::event_log::{show_event_log_drawer, EventFilter, EventLogAction, EventLogState};
use crate::file_dialog::{default_packet_forge_dir, FileBrowserDialog, FileDialogAction};
use crate::inspector::{InspectorAction, InspectorState};
use crate::noc_panel::SyslogFilter;
use crate::palette::{show_palette, PaletteAction, PaletteItemKind, PaletteState, PaletteTab};
use crate::quick_jump::{QuickJumpAction, QuickJumpDialog};
use crate::templates::{self, TemplateRef};
use crate::theme;
use egui::{
    Align2, Color32, CornerRadius, Key, KeyboardShortcut, Modifiers, Order, RichText, Sense,
    Stroke, TextEdit,
};
use sim_core::{
    CableColor, ClipboardData, FlowId, Ipv4Addr, LinkId, NodeId, NodeKind, PlaybookKind, RackId,
    Simulation, TopologySnapshot, TrafficFlow, TrafficKind, ZoneColor,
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

struct TrafficPopoverState {
    open: bool,
    opened_this_frame: bool,
    anchor_rect: Option<egui::Rect>,
    builder_expanded: bool,
    custom_src_node: Option<NodeId>,
    custom_dst_ip: String,
    custom_kind: TrafficKind,
    custom_rate_mbps: f32,
}

impl Default for TrafficPopoverState {
    fn default() -> Self {
        Self {
            open: false,
            opened_this_frame: false,
            anchor_rect: None,
            builder_expanded: true,
            custom_src_node: None,
            custom_dst_ip: String::new(),
            custom_kind: TrafficKind::HttpWeb,
            custom_rate_mbps: TrafficKind::HttpWeb.default_rate_mbps(),
        }
    }
}

impl TrafficPopoverState {
    fn reset_drafts(&mut self) {
        self.opened_this_frame = false;
        self.custom_src_node = None;
        self.custom_dst_ip.clear();
        self.custom_kind = TrafficKind::HttpWeb;
        self.custom_rate_mbps = TrafficKind::HttpWeb.default_rate_mbps();
    }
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
    is_fullscreen: bool,
    traffic: TrafficPopoverState,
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
            is_fullscreen: false,
            traffic: TrafficPopoverState::default(),
        };

        if let Some(path) = initial_file {
            app.load_initial_file(&cc.egui_ctx, path);
        }
        app.sync_window_title(&cc.egui_ctx);
        app
    }

    fn load_initial_file(&mut self, ctx: &egui::Context, path: PathBuf) {
        let toast_now = ctx.input(|i| i.time) + 2.0;
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| path.display().to_string());
        match fs::read_to_string(&path) {
            Ok(content) => {
                self.load_topology_from_content(ctx, path, &content, toast_now);
            }
            Err(e) => {
                self.canvas.set_toast(
                    format!("Failed to open '{fname}': {e}"),
                    theme::ACCENT_RED,
                    toast_now,
                );
            }
        }
    }

    fn clear_canvas_transient_interactions(&mut self) {
        self.canvas.context_menu = None;
        self.canvas.port_picker = None;
        self.canvas.cable_from = None;
        self.canvas.power_from = None;
        self.canvas.power_from_circuit = None;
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
    }

    fn set_tool_mode(&mut self, mode: ToolMode) {
        self.tool_mode = mode;
        self.canvas.cable_from = None;
        self.canvas.power_from = None;
        self.canvas.power_from_circuit = None;
        self.canvas.ping_source = None;
        self.canvas.port_picker = None;
    }

    fn prune_dangling_ui_refs(&mut self) {
        self.canvas.prune_missing(&self.sim);
        self.canvas.power_from_circuit = None;
        self.canvas.port_picker = None;
        self.canvas.dragging_rack = None;
        self.canvas.dragging_floor_node = None;
        self.canvas.dragging_rack_node = None;
        self.canvas.dragging_cable_waypoint = None;
        self.canvas.dragging_power_waypoint = None;
        self.canvas.dragging_template = None;
        self.dragging_palette = None;

        if self
            .traffic
            .custom_src_node
            .is_some_and(|nid| !self.sim.devices.contains_key(&nid))
        {
            self.traffic.custom_src_node = None;
        }
        if self
            .event_log
            .noc
            .trigger_node
            .is_some_and(|nid| !self.sim.devices.contains_key(&nid))
        {
            self.event_log.noc.trigger_node = None;
        }
        if self
            .event_log
            .noc
            .trigger_link
            .is_some_and(|lid| !self.sim.links.contains_key(&lid))
        {
            self.event_log.noc.trigger_link = None;
        }
        if self
            .event_log
            .noc
            .action_node
            .is_some_and(|nid| !self.sim.devices.contains_key(&nid))
        {
            self.event_log.noc.action_node = None;
        }
    }

    fn reset_transient_ui_state(&mut self) {
        self.playing = false;
        self.tick_accumulator = 0.0;
        self.canvas.clear_selection();
        self.clear_canvas_transient_interactions();
        self.inspector.invalidate_buffers();
        self.traffic.open = false;
        self.traffic.reset_drafts();
        self.save_template_modal = None;
        self.save_template_focus_once = false;
        self.quick_jump.close();
        self.file_browser.open = false;
        self.event_log.search.clear();
        self.event_log.filter = EventFilter::All;
        self.event_log.noc.syslog_search.clear();
        self.event_log.noc.syslog_filter = SyslogFilter::All;
        self.event_log.noc.rule_name.clear();
        self.event_log.noc.trigger_node = None;
        self.event_log.noc.trigger_link = None;
        self.event_log.noc.action_node = None;
        self.paste_cascade = 0;
        self.last_paste_world = None;
    }

    fn reset_simulation_runtime(&mut self, now_secs: f64) {
        self.commit_undo_snapshot();
        self.sim.reset_runtime_state();
        self.tick_accumulator = 0.0;
        self.committed_snapshot = self.sim.snapshot();
        self.inspector.invalidate_buffers();
        self.canvas.set_toast(
            "Simulation runtime state reset",
            theme::TEXT_SECONDARY,
            now_secs,
        );
    }

    fn load_starter_rack(&mut self, ctx: &egui::Context, now_secs: f64) {
        self.sim = Simulation::with_starter_topology();
        self.current_file = None;
        self.untitled_label = "Starter Rack";
        self.reset_transient_ui_state();
        if let Some(rid) = self.sim.racks.keys().next().copied() {
            self.canvas.select_single_rack(rid);
        }
        self.canvas.reset_view();
        let snap = self.sim.snapshot();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.committed_snapshot = snap.clone();
        self.saved_snapshot = snap;
        self.sync_window_title(ctx);
        self.canvas.set_toast(
            "Starter Rack loaded — try Ping Tool: PC-1 -> WEB-SRV!",
            theme::ACCENT_CYAN,
            now_secs,
        );
    }

    fn clear_canvas_topology(&mut self, ctx: &egui::Context, now_secs: f64) {
        self.commit_undo_snapshot();
        self.sim.clear_all();
        self.commit_undo_snapshot();
        self.current_file = None;
        self.untitled_label = "Untitled";
        self.saved_snapshot = self.committed_snapshot.clone();
        self.reset_transient_ui_state();
        self.sync_window_title(ctx);
        self.canvas.set_toast(
            "Cleared canvas (Ctrl+Z to undo)",
            theme::TEXT_SECONDARY,
            now_secs,
        );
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
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("topology.json")
            .to_string();
        match self.sim.import_json(content) {
            Ok(()) => {
                self.reset_transient_ui_state();
                if let Some(rid) = self.sim.racks.keys().next().copied() {
                    self.canvas.select_single_rack(rid);
                }
                self.canvas.fit_to_topology(&self.sim);

                if let Some(parent) = path.parent() {
                    if parent.is_dir() {
                        self.last_dialog_dir = parent.to_path_buf();
                    }
                }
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
            Err(e) => self.canvas.set_toast(
                format!("Failed to load {fname}: {e}"),
                theme::ACCENT_RED,
                now_secs,
            ),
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
            let speed = if self.speed_multiplier.is_finite() {
                self.speed_multiplier.clamp(0.25, 4.0)
            } else {
                1.0
            };
            self.speed_multiplier = speed;
            let ticks_per_sec = BASE_TICKS_PER_SEC * speed;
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

    fn commit_undo_snapshot(&mut self) {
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

        self.commit_undo_snapshot();
    }

    fn perform_undo(&mut self, now_secs: f64) {
        // Flush any pending uncommitted topology change before undoing (clears stale redo branch)
        self.commit_undo_snapshot();

        let Some(prev) = self.undo_stack.pop() else {
            self.canvas
                .set_toast("Nothing to undo", theme::TEXT_SECONDARY, now_secs);
            return;
        };
        self.redo_stack.push(self.sim.snapshot());
        self.sim.restore_snapshot(&prev);
        self.committed_snapshot = self.sim.snapshot();
        self.prune_dangling_ui_refs();
        self.inspector.invalidate_buffers();
        self.canvas.set_toast(
            format!("Undo ({} left)", self.undo_stack.len()),
            theme::ACCENT_CYAN,
            now_secs,
        );
    }

    fn perform_redo(&mut self, now_secs: f64) {
        // If user diverged with an uncommitted edit, commit it first (which clears redo_stack)
        self.commit_undo_snapshot();

        let Some(next) = self.redo_stack.pop() else {
            self.canvas
                .set_toast("Nothing to redo", theme::TEXT_SECONDARY, now_secs);
            return;
        };
        self.undo_stack.push(self.sim.snapshot());
        if self.undo_stack.len() > MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.sim.restore_snapshot(&next);
        self.committed_snapshot = self.sim.snapshot();
        self.prune_dangling_ui_refs();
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
            self.prune_dangling_ui_refs();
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
            self.prune_dangling_ui_refs();
        } else if let Some(plid) = self.canvas.selected_power_link.take() {
            self.sim.disconnect_power(plid);
            self.prune_dangling_ui_refs();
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
            self.sim.recompute_power_grid(false);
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

    fn reset_cable_waypoints(&mut self, lid: LinkId, now_secs: f64) {
        if let Some(link) = self.sim.links.get_mut(&lid) {
            link.waypoints.clear();
            self.sim.recompute_power_grid(false);
            self.canvas.set_toast(
                "Reset patch cable routing",
                theme::ACCENT_CYAN,
                now_secs,
            );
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
        let preferred_rack = target_world
            .and_then(|wp| self.canvas.rack_at_world_pos(&self.sim, egui::pos2(wp.x, wp.y)))
            .or(self.canvas.selected_rack)
            .or_else(|| {
                self.canvas
                    .selected_node
                    .and_then(|nid| self.sim.device(nid)?.rack_mount.map(|m| m.rack_id))
            });
        let delta = sim_core::Vec2::new(world.x - clip.anchor.x, world.y - clip.anchor.y);
        self.commit_undo_snapshot();
        let pasted = self.sim.paste_clipboard(&clip, delta, preferred_rack);
        if pasted.racks.is_empty() && pasted.all_nodes.is_empty() {
            self.canvas.set_toast(
                "Template could not be stamped (no valid items or open rack slots)",
                theme::ACCENT_AMBER,
                now_secs,
            );
            return;
        }
        self.commit_undo_snapshot();
        self.canvas
            .set_multi_selection(pasted.racks.clone(), pasted.top_level_nodes.clone());
        self.inspector.invalidate_buffers();
        let mut msg = format_clipboard_summary(
            "Stamped template:",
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
        self.traffic.open = false;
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

    fn execute_quick_fix(
        &mut self,
        ctx: &egui::Context,
        fix: sim_core::QuickFix,
        now_secs: f64,
    ) {
        // Flush any pending uncommitted edit so the quick fix is its own Undo step
        self.commit_undo_snapshot();

        let in_flight_before = self.sim.in_flight.len();
        match self.sim.apply_quick_fix(fix) {
            Ok(msg) => {
                self.commit_undo_snapshot();
                self.inspector.invalidate_buffers();
                self.canvas.set_toast(msg, theme::ACCENT_EMERALD, now_secs);
                if self.sim.in_flight.len() > in_flight_before {
                    self.playing = true;
                    ctx.request_repaint();
                }
            }
            Err(err) => {
                self.canvas.set_toast(err, theme::ACCENT_RED, now_secs);
            }
        }
    }

    fn execute_playbook(
        &mut self,
        ctx: &egui::Context,
        kind: PlaybookKind,
        now_secs: f64,
    ) {
        // Flush any pending uncommitted edit so the playbook executes as 1 atomic Undo step
        self.commit_undo_snapshot();

        let in_flight_before = self.sim.in_flight.len();
        match self.sim.execute_playbook(kind) {
            Ok(msg) => {
                self.commit_undo_snapshot();
                self.inspector.invalidate_buffers();
                if self.sim.in_flight.len() > in_flight_before {
                    self.playing = true;
                    ctx.request_repaint();
                }
                self.canvas.set_toast(msg, theme::ACCENT_EMERALD, now_secs);
            }
            Err(err) => {
                self.canvas.set_toast(err, theme::ACCENT_AMBER, now_secs);
            }
        }
    }

    fn jump_to_node(&mut self, nid: NodeId, now_secs: f64) {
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

    fn jump_to_link(&mut self, lid: LinkId, now_secs: f64) {
        if let Some(link) = self.sim.links.get(&lid) {
            let pa = self.node_world_pos(link.node_a);
            let pb = self.node_world_pos(link.node_b);
            let focus = match (pa, pb) {
                (Some(a), Some(b)) => sim_core::Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5),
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
            let toast = format!("Jumped to cable {a_name} <-> {b_name}");
            self.canvas.select_single_link(lid);
            self.canvas
                .focus_world_pos(focus, Some(self.canvas.zoom.max(0.9)));
            self.canvas.set_toast(toast, theme::ACCENT_CYAN, now_secs);
        }
    }

    fn trigger_quick_flow(&mut self, ctx: &egui::Context, kind: TrafficKind, now_secs: f64) {
        self.commit_undo_snapshot();
        match self.sim.spawn_quick_flow(kind) {
            Ok((_flow_id, msg)) => {
                self.commit_undo_snapshot();
                self.playing = true;
                ctx.request_repaint();
                self.canvas.set_toast(msg, theme::ACCENT_EMERALD, now_secs);
            }
            Err(err) => {
                self.canvas.set_toast(err, theme::ACCENT_AMBER, now_secs);
            }
        }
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
                self.jump_to_node(nid, now_secs);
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
                self.jump_to_link(lid, now_secs);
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
            QuickJumpAction::ApplyQuickFix(fix) => {
                self.execute_quick_fix(ctx, fix, now_secs);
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

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        if let Some(fs) = ctx.input(|i| i.viewport().fullscreen) {
            self.is_fullscreen = fs;
        }
        self.is_fullscreen = !self.is_fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.is_fullscreen));
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        if let Some(fs) = ctx.input(|i| i.viewport().fullscreen) {
            self.is_fullscreen = fs;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F11)) {
            self.toggle_fullscreen(ctx);
            return;
        }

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
                i.consume_key(Modifiers::NONE, Key::F1),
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

        // Escape cancels open popups first (handled by egui), then modals, traffic popover, active tools, or selection
        if !ctx.memory(|m| m.any_popup_open()) && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.show_shortcuts_modal {
                ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                self.show_shortcuts_modal = false;
                return;
            }
            if self.traffic.open {
                ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                if let Some(fid) = ctx.memory(|m| m.focused()) {
                    ctx.memory_mut(|m| m.surrender_focus(fid));
                }
                self.traffic.open = false;
                return;
            }
            if !ctx.wants_keyboard_input() {
                ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
                let had_transient = self.canvas.context_menu.is_some()
                    || self.canvas.port_picker.is_some()
                    || self.canvas.cable_from.is_some()
                    || self.canvas.power_from.is_some()
                    || self.canvas.power_from_circuit.is_some()
                    || self.canvas.ping_source.is_some()
                    || self.canvas.box_select.is_some()
                    || self.canvas.is_mutating_drag_active()
                    || self.dragging_palette.is_some();

                self.clear_canvas_transient_interactions();

                if !had_transient {
                    if self.tool_mode != ToolMode::Select {
                        self.set_tool_mode(ToolMode::Select);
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
            self.traffic.open = false;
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
            self.clear_canvas_topology(ctx, now_secs);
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

        // Delete / Backspace (unmodified — never interferes with active text input)
        if ctx.input(|i| {
            !i.modifiers.command
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace))
        }) {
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
        let single_key = ctx.input(|i| {
            if i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt || i.modifiers.shift {
                return None;
            }
            const KEYS: [Key; 17] = [
                Key::Space,
                Key::Period,
                Key::Num1,
                Key::V,
                Key::Num2,
                Key::C,
                Key::Num3,
                Key::E,
                Key::Num4,
                Key::P,
                Key::F,
                Key::Home,
                Key::R,
                Key::L,
                Key::G,
                Key::M,
                Key::Escape,
            ];
            KEYS.into_iter().find(|&k| k != Key::Escape && i.key_pressed(k))
        });

        match single_key {
            Some(Key::Space) => {
                self.playing = !self.playing;
            }
            Some(Key::Period) => {
                self.playing = false;
                self.tick_accumulator = 0.0;
                self.sim.step();
            }
            Some(Key::Num1 | Key::V) => {
                self.set_tool_mode(ToolMode::Select);
            }
            Some(Key::Num2 | Key::C) => {
                self.set_tool_mode(ToolMode::PatchCable);
            }
            Some(Key::Num3 | Key::E) => {
                self.set_tool_mode(ToolMode::PowerCord);
            }
            Some(Key::Num4 | Key::P) => {
                self.set_tool_mode(ToolMode::Ping);
            }
            Some(Key::F) => {
                self.canvas.fit_to_topology(&self.sim);
            }
            Some(Key::Home) => {
                self.canvas.reset_view();
            }
            Some(Key::R) => {
                self.reset_simulation_runtime(now_secs);
            }
            Some(Key::L) => {
                self.event_log.open = !self.event_log.open;
            }
            Some(Key::G) => {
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
            Some(Key::M) => {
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
            _ => {}
        }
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
                    self.commit_undo_snapshot();
                    self.current_file = Some(path);
                    self.saved_snapshot = self.committed_snapshot.clone();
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
        self.traffic.open = false;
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
        self.traffic.open = false;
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
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ctx, |ui| {
                let avail_w = ui.available_width();
                let ultra_compact = avail_w < 1140.0;
                let compact = avail_w < 1340.0;
                ui.spacing_mut().item_spacing.x = if ultra_compact {
                    3.0
                } else if compact {
                    4.0
                } else {
                    5.0
                };
                ui.spacing_mut().button_padding = if ultra_compact {
                    egui::vec2(5.0, 4.0)
                } else if compact {
                    egui::vec2(6.5, 4.0)
                } else {
                    egui::vec2(8.0, 4.0)
                };
                ui.spacing_mut().interact_size.y = 24.0;

                ui.horizontal_centered(|ui| {
                    // 1. Brand + Playback
                    if let Some(tex) = &self.app_icon {
                        ui.image((tex.id(), egui::vec2(22.0, 22.0)))
                            .on_hover_text("Packet Forge");
                    }
                    if !compact {
                        ui.label(
                            RichText::new("PACKET FORGE")
                                .strong()
                                .size(13.5)
                                .color(theme::ACCENT_CYAN),
                        );
                    } else if !ultra_compact || self.app_icon.is_none() {
                        ui.label(
                            RichText::new("PF")
                                .strong()
                                .size(13.0)
                                .color(theme::ACCENT_CYAN),
                        )
                        .on_hover_text("Packet Forge");
                    }
                    if !compact {
                        if let Some(path) = &self.current_file {
                            let is_dirty =
                                !self.committed_snapshot.topology_eq(&self.saved_snapshot);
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
                                    ui.set_max_width(140.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(pill_txt)
                                                .monospace()
                                                .size(10.5)
                                                .color(if is_dirty {
                                                    theme::ACCENT_AMBER
                                                } else {
                                                    theme::TEXT_SECONDARY
                                                }),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(path.display().to_string());
                                });
                        }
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

                    if compact {
                        let speed_lbl = format!("{:.1}x", self.speed_multiplier);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(speed_lbl)
                                        .monospace()
                                        .size(11.0)
                                        .color(theme::TEXT_PRIMARY),
                                )
                                .min_size(egui::vec2(0.0, 24.0)),
                            )
                            .on_hover_text(
                                "Simulation speed multiplier (click to cycle 0.5x / 1.0x / 2.0x / 4.0x)",
                            )
                            .clicked()
                        {
                            self.speed_multiplier = next_speed_multiplier(self.speed_multiplier);
                        }
                    } else {
                        ui.spacing_mut().slider_width = 56.0;
                        ui.add(
                            egui::Slider::new(&mut self.speed_multiplier, 0.25..=4.0)
                                .suffix("x")
                                .fixed_decimals(1),
                        )
                        .on_hover_text("Simulation speed multiplier");
                    }

                    egui::Frame::new()
                        .fill(theme::BG_INPUT)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(egui::Margin::symmetric(if ultra_compact { 5 } else { 7 }, 3))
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
                        self.set_tool_mode(ToolMode::Select);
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
                        self.set_tool_mode(ToolMode::PatchCable);
                    }

                    // Semantic cable type selector (each cable type has real speed, latency, PoE & reach specs)
                    let active_spec = self.active_cable_color.spec();
                    let cable_cb_w = if ultra_compact {
                        68.0
                    } else if compact {
                        82.0
                    } else {
                        96.0
                    };
                    let cable_cb_txt = if ultra_compact {
                        format!("• {}", self.active_cable_color.short_type())
                    } else {
                        format!(
                            "• {} {}",
                            self.active_cable_color.short_type(),
                            active_spec.speed_label.replace("bps", "")
                        )
                    };
                    egui::ComboBox::from_id_salt("toolbar_cable_type")
                        .width(cable_cb_w)
                        .selected_text(
                            RichText::new(cable_cb_txt)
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
                                    self.set_tool_mode(ToolMode::PatchCable);
                                }
                            }
                        });

                    let is_power = self.tool_mode == ToolMode::PowerCord;
                    if ui
                        .selectable_label(
                            is_power,
                            RichText::new("Power").color(if is_power {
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
                        self.set_tool_mode(ToolMode::PowerCord);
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
                        self.set_tool_mode(ToolMode::Ping);
                    }

                    // Compact Phase 3 Traffic Generator & Ambient Streams popover trigger
                    let active_flows = self.sim.flows.values().filter(|f| f.enabled).count();
                    let traffic_active = self.sim.ambient_traffic_enabled || active_flows > 0;
                    let traffic_lbl =
                        traffic_toolbar_label(active_flows, self.sim.ambient_traffic_enabled);
                    let mut traffic_btn = egui::Button::new(
                        RichText::new(traffic_lbl)
                            .color(if self.traffic.open {
                                Color32::WHITE
                            } else if traffic_active {
                                theme::ACCENT_CYAN
                            } else {
                                theme::ACCENT_TEAL
                            })
                            .strong(),
                    )
                    .min_size(egui::vec2(0.0, 24.0));
                    if self.traffic.open {
                        traffic_btn = traffic_btn
                            .fill(Color32::from_rgba_unmultiplied(56, 189, 248, 48))
                            .stroke(Stroke::new(1.0_f32, theme::ACCENT_CYAN));
                    } else if traffic_active {
                        traffic_btn = traffic_btn
                            .fill(Color32::from_rgba_unmultiplied(20, 184, 166, 26))
                            .stroke(Stroke::new(1.0_f32, theme::ACCENT_TEAL));
                    }
                    let ambient_status = if self.sim.ambient_traffic_enabled {
                        "ON"
                    } else {
                        "OFF"
                    };
                    let traffic_resp = ui.add(traffic_btn).on_hover_text(format!(
                        "Synthetic Traffic Generator ({active_flows} active flow(s) • Ambient {ambient_status})"
                    ));
                    self.traffic.anchor_rect = Some(traffic_resp.rect);
                    if traffic_resp.clicked() {
                        self.traffic.open = !self.traffic.open;
                        if self.traffic.open {
                            self.traffic.opened_this_frame = true;
                        }
                    }

                    ui.separator();

                    // 3. Canvas QoL & Telemetry
                    if !ultra_compact {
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
                        self.traffic.open = false;
                        self.quick_jump.open_all();
                    }

                    // Live Power & Health Pill
                    let total_watts = self.sim.total_active_watts();
                    let faults = self.sim.collect_faults();
                    let has_critical = faults.iter().any(|f| f.is_critical);
                    let (pill_text, pill_col, pill_bg, pill_tip) = if faults.is_empty() {
                        (
                            if ultra_compact {
                                format!("{total_watts}W OK")
                            } else {
                                format!("{total_watts}W • OK")
                            },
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
                            if ultra_compact {
                                format!("{total_watts}W !{}", faults.len())
                            } else {
                                format!("{total_watts}W • !{}", faults.len())
                            },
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
                                    .size(if ultra_compact { 10.5 } else { 11.0 })
                                    .color(pill_col),
                            )
                            .fill(pill_bg)
                            .stroke(Stroke::new(1.0_f32, pill_col))
                            .corner_radius(CornerRadius::same(5))
                            .min_size(egui::vec2(0.0, 24.0)),
                        )
                        .on_hover_text(pill_tip);
                    if health_resp.clicked() {
                        self.traffic.open = false;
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

                        let view_lbl = if ultra_compact { "View" } else { "View v" };
                        ui.menu_button(view_lbl, |ui| {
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
                            let fs_lbl = if self.is_fullscreen {
                                "Toggle Fullscreen (F11)  • ON"
                            } else {
                                "Toggle Fullscreen (F11)  • OFF"
                            };
                            if ui.button(fs_lbl).clicked() {
                                self.toggle_fullscreen(ctx);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Keyboard Shortcuts (?)").clicked() {
                                self.show_shortcuts_modal = !self.show_shortcuts_modal;
                                ui.close_menu();
                            }
                        });

                        let file_lbl = if ultra_compact { "File" } else { "File v" };
                        ui.menu_button(file_lbl, |ui| {
                            ui.set_min_width(184.0);
                            if ui.button("Save (Ctrl+S)").clicked() {
                                self.save_current_or_prompt(ctx, now_secs);
                                ui.close_menu();
                            }
                            if ui.button("Save As... (Ctrl+Shift+S)").clicked() {
                                self.save_as_topology_dialog(ctx, now_secs);
                                ui.close_menu();
                            }
                            if ui.button("Load... (Ctrl+O)").clicked() {
                                self.load_topology_dialog(ctx, now_secs);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Starter Rack").clicked() {
                                self.load_starter_rack(ctx, now_secs);
                                ui.close_menu();
                            }
                            if ui.button("Reset Sim (R)").clicked() {
                                self.reset_simulation_runtime(now_secs);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .button(
                                    RichText::new("Clear Canvas (Ctrl+N)").color(theme::ACCENT_ROSE),
                                )
                                .clicked()
                            {
                                self.clear_canvas_topology(ctx, now_secs);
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

        // 2. Bottom Collapsible Event Log / NOC / Automation Drawer
        match show_event_log_drawer(ctx, &mut self.sim, &mut self.event_log) {
            EventLogAction::None => {}
            EventLogAction::FocusNode(clicked_node) => {
                self.canvas.select_single_node(clicked_node);
            }
            EventLogAction::JumpToNode(nid) => {
                self.jump_to_node(nid, now_secs);
            }
            EventLogAction::JumpToLink(lid) => {
                self.jump_to_link(lid, now_secs);
            }
            EventLogAction::ApplyQuickFix(fix) => {
                self.execute_quick_fix(ctx, fix, now_secs);
            }
            EventLogAction::ExecutePlaybook(kind) => {
                self.execute_playbook(ctx, kind, now_secs);
            }
            EventLogAction::Toast(msg, color) => {
                self.canvas.set_toast(msg, color, now_secs);
                self.commit_undo_snapshot();
            }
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
                        self.prune_dangling_ui_refs();
                        self.inspector.invalidate_buffers();
                    }
                    InspectorAction::DeleteRack(rid) => {
                        self.sim.remove_rack(rid);
                        self.canvas.clear_selection();
                        self.prune_dangling_ui_refs();
                        self.inspector.invalidate_buffers();
                    }
                    InspectorAction::DeleteLink(lid) => {
                        self.sim.disconnect_link(lid);
                        self.canvas.selected_link = None;
                        self.prune_dangling_ui_refs();
                    }
                    InspectorAction::DeletePowerLink(plid) => {
                        self.sim.disconnect_power(plid);
                        self.canvas.selected_power_link = None;
                        self.prune_dangling_ui_refs();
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
                        self.set_tool_mode(ToolMode::Ping);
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
                    InspectorAction::ApplyQuickFix(fix) => {
                        self.execute_quick_fix(ctx, fix, now_secs);
                    }
                    InspectorAction::RenewDhcp(nid) => match self.sim.renew_dhcp(nid) {
                        Ok(msg) => {
                            self.playing = true;
                            self.inspector.invalidate_buffers();
                            self.canvas.set_toast(msg, theme::ACCENT_TEAL, now_secs);
                            ctx.request_repaint();
                        }
                        Err(err) => {
                            self.canvas.set_toast(err, theme::ACCENT_AMBER, now_secs);
                        }
                    },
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
                let in_flight_before = self.sim.in_flight.len();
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
                } else if !self.playing && self.sim.in_flight.len() > in_flight_before {
                    let has_dhcp = self.sim.in_flight[in_flight_before..]
                        .iter()
                        .any(|pkt| pkt.frame.protocol_label().starts_with("DHCP"));
                    if has_dhcp {
                        self.canvas.set_toast(
                            "DHCP Discover queued (press Space to run)",
                            theme::ACCENT_TEAL,
                            now_secs,
                        );
                    }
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
                            self.set_tool_mode(ToolMode::Ping);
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
                                let in_flight_before = self.sim.in_flight.len();
                                self.sim.recompute_power_grid(false);
                                let dhcp_queued = !self.playing
                                    && self.sim.in_flight.len() > in_flight_before
                                    && self.sim.in_flight[in_flight_before..]
                                        .iter()
                                        .any(|pkt| pkt.frame.protocol_label().starts_with("DHCP"));
                                let toast = if dhcp_queued {
                                    format!(
                                        "{dname} power switched {state_txt} (DHCP Discover queued - press Space to run)"
                                    )
                                } else {
                                    format!("{dname} power switched {state_txt}")
                                };
                                self.canvas.set_toast(
                                    toast,
                                    theme::ACCENT_POWER_LIVE,
                                    now_secs,
                                );
                            }
                        }
                        CanvasContextAction::ResetCableWaypoints(lid) => {
                            self.reset_cable_waypoints(lid, now_secs);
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
        self.show_traffic_popover(ctx, now_secs);
        self.show_shortcuts_window(ctx);

        // 7. Auto-commit any completed topology mutation to the Undo/Redo history stack
        self.commit_history_if_changed(ctx);

        // 8. Keep OS window title synced with active `.json` filename & unsaved indicator
        self.sync_window_title(ctx);
    }
}

impl PacketForgeApp {
    fn show_traffic_popover(&mut self, ctx: &egui::Context, now_secs: f64) {
        if !self.traffic.open
            || self.file_browser.open
            || self.quick_jump.open
            || self.save_template_modal.is_some()
        {
            return;
        }

        let screen = ctx.screen_rect();
        let popover_w = 398.0_f32.min((screen.width() - 24.0).max(280.0));
        let raw_pos = self
            .traffic
            .anchor_rect
            .map(|r| egui::pos2(r.left(), r.bottom() + 6.0))
            .unwrap_or_else(|| egui::pos2(screen.left() + 420.0, screen.top() + 50.0));
        let clamped_x = raw_pos
            .x
            .min((screen.right() - popover_w - 12.0).max(screen.left() + 12.0))
            .max(screen.left() + 12.0);
        let clamped_y = raw_pos.y.max(screen.top() + 46.0);

        let source_candidates = collect_traffic_source_candidates(&self.sim);
        let target_candidates = collect_traffic_target_candidates(&self.sim);
        if self
            .traffic
            .custom_src_node
            .is_none_or(|nid| !source_candidates.iter().any(|(id, _)| *id == nid))
        {
            self.traffic.custom_src_node = source_candidates.first().map(|(id, _)| *id);
        }
        self.traffic.custom_rate_mbps =
            sanitize_flow_rate_mbps(self.traffic.custom_rate_mbps, self.traffic.custom_kind);

        let has_any_devices = !self.sim.devices.is_empty();
        let can_quick_spawn = self.sim.devices.len() >= 2 && !self.sim.links.is_empty();
        let has_custom_source = self.traffic.custom_src_node.is_some();
        let dst_trimmed = self.traffic.custom_dst_ip.trim().to_string();
        let dst_validation = validate_traffic_target_ip(&dst_trimmed);

        let flows_snapshot: Vec<TrafficFlow> = self.sim.flows.values().cloned().collect();
        let enabled_flows = flows_snapshot.iter().filter(|f| f.enabled).count();
        let total_flows = flows_snapshot.len();

        let mut close_requested = false;
        let mut quick_spawn_kind: Option<TrafficKind> = None;
        let mut add_custom_flow = false;
        let mut toggle_ambient: Option<bool> = None;
        let mut toggle_flow: Option<(FlowId, bool)> = None;
        let mut remove_flow: Option<FlowId> = None;
        let mut clear_all_flows = false;

        let popup_open_before = ctx.memory(|m| m.any_popup_open());

        let area_resp = egui::Area::new(egui::Id::new("packet_forge_traffic_popover"))
            .order(Order::Middle)
            .constrain(true)
            .fixed_pos(egui::pos2(clamped_x, clamped_y))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::BG_PANEL)
                    .stroke(Stroke::new(1.2_f32, theme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(10))
                    .shadow(egui::Shadow {
                        offset: [0, 10],
                        blur: 26,
                        spread: 2,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 175),
                    })
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(popover_w);

                        // Header
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("TRAFFIC GENERATOR")
                                    .strong()
                                    .size(11.5)
                                    .color(theme::ACCENT_CYAN),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("x")
                                                    .strong()
                                                    .size(11.0)
                                                    .color(theme::TEXT_SECONDARY),
                                            )
                                            .min_size(egui::vec2(22.0, 20.0)),
                                        )
                                        .on_hover_text("Close Traffic panel (Esc)")
                                        .clicked()
                                    {
                                        close_requested = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);

                        if !has_any_devices {
                            egui::Frame::new()
                                .fill(theme::BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, theme::ACCENT_AMBER))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(
                                            "Canvas is empty — add powered devices & cables to generate traffic.",
                                        )
                                        .size(10.5)
                                        .color(theme::ACCENT_AMBER),
                                    );
                                });
                            ui.add_space(6.0);
                        }

                        // 1. Ambient Traffic Toggle
                        let ambient_border = if self.sim.ambient_traffic_enabled {
                            theme::ACCENT_TEAL
                        } else {
                            theme::BORDER_SUBTLE
                        };
                        egui::Frame::new()
                            .fill(theme::BG_CARD)
                            .stroke(Stroke::new(1.0_f32, ambient_border))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let ambient_was_on = self.sim.ambient_traffic_enabled;
                                let mut ambient = ambient_was_on;
                                let cb = ui.checkbox(
                                    &mut ambient,
                                    RichText::new("Ambient Traffic")
                                        .strong()
                                        .size(12.0)
                                        .color(if ambient_was_on {
                                            theme::ACCENT_TEAL
                                        } else {
                                            theme::TEXT_PRIMARY
                                        }),
                                );
                                if cb.changed() {
                                    toggle_ambient = Some(ambient);
                                }
                                ui.label(
                                    RichText::new("Auto-streams Cameras -> NVR & PCs -> Web/LB")
                                        .size(10.5)
                                        .color(theme::TEXT_MUTED),
                                );
                            });

                        ui.add_space(8.0);

                        // 2. Quick Spawn Flows (4 compact 1-click buttons)
                        ui.label(
                            RichText::new("QUICK SPAWN")
                                .size(10.0)
                                .strong()
                                .color(theme::TEXT_SECONDARY),
                        );
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let quick_buttons = [
                                (
                                    "+ HTTP",
                                    TrafficKind::HttpWeb,
                                    theme::ACCENT_CYAN,
                                    "Spawn HTTP Web flow (Client -> LB / Web Server)",
                                ),
                                (
                                    "+ Video",
                                    TrafficKind::VideoStream,
                                    theme::ACCENT_TEAL,
                                    "Spawn Video Stream flow (Camera -> NVR / Storage)",
                                ),
                                (
                                    "+ Backup",
                                    TrafficKind::BulkBackup,
                                    theme::ACCENT_VIOLET,
                                    "Spawn Bulk Backup flow (Server/PC -> NAS / Storage)",
                                ),
                                (
                                    "+ DDoS Flood",
                                    TrafficKind::DdosFlood,
                                    theme::ACCENT_ROSE,
                                    "Spawn DDoS Flood from Cloud",
                                ),
                            ];
                            for (label, kind, accent, tip) in quick_buttons {
                                let hover = if can_quick_spawn {
                                    tip
                                } else {
                                    "Add at least 2 cabled devices to quick-spawn traffic"
                                };
                                if ui
                                    .add_enabled(
                                        can_quick_spawn,
                                        egui::Button::new(
                                            RichText::new(label).strong().size(11.0).color(accent),
                                        )
                                        .fill(Color32::from_rgba_unmultiplied(
                                            accent.r(),
                                            accent.g(),
                                            accent.b(),
                                            22,
                                        ))
                                        .stroke(Stroke::new(1.0_f32, accent))
                                        .corner_radius(CornerRadius::same(5))
                                        .min_size(egui::vec2(0.0, 24.0)),
                                    )
                                    .on_hover_text(hover)
                                    .on_disabled_hover_text(hover)
                                    .clicked()
                                {
                                    quick_spawn_kind = Some(kind);
                                }
                            }
                        });
                        if has_any_devices && !can_quick_spawn {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(
                                    "Add at least 2 cabled devices to enable 1-click Quick Spawn.",
                                )
                                .size(10.0)
                                .color(theme::TEXT_MUTED),
                            );
                        }

                        ui.add_space(8.0);

                        // 3. Custom Flow Builder (compact collapsible card)
                        egui::Frame::new()
                            .fill(theme::BG_CARD)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let hdr_txt = if self.traffic.builder_expanded {
                                    "v CUSTOM FLOW BUILDER"
                                } else {
                                    "> CUSTOM FLOW BUILDER"
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(hdr_txt)
                                                .size(10.0)
                                                .strong()
                                                .color(theme::TEXT_SECONDARY),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    self.traffic.builder_expanded = !self.traffic.builder_expanded;
                                }

                                if self.traffic.builder_expanded {
                                    ui.add_space(5.0);

                                    // Row 1: Source device dropdown
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Source")
                                                .size(11.0)
                                                .color(theme::TEXT_SECONDARY),
                                        );
                                        let src_selected = self
                                            .traffic
                                            .custom_src_node
                                            .and_then(|nid| {
                                                source_candidates
                                                    .iter()
                                                    .find(|(id, _)| *id == nid)
                                                    .map(|(_, lbl)| lbl.as_str())
                                            })
                                            .unwrap_or("No source device");
                                        egui::ComboBox::from_id_salt("traffic_custom_src")
                                            .width((ui.available_width() - 4.0).max(120.0))
                                            .selected_text(RichText::new(src_selected).size(11.0))
                                            .show_ui(ui, |ui| {
                                                ui.set_min_width(220.0);
                                                if source_candidates.is_empty() {
                                                    ui.label(
                                                        RichText::new("No eligible devices")
                                                            .size(11.0)
                                                            .color(theme::TEXT_MUTED),
                                                    );
                                                } else {
                                                    for (nid, label) in &source_candidates {
                                                        ui.selectable_value(
                                                            &mut self.traffic.custom_src_node,
                                                            Some(*nid),
                                                            label,
                                                        );
                                                    }
                                                }
                                            });
                                    });

                                    ui.add_space(4.0);

                                    // Row 2: Target IP input + Target device picker
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Target")
                                                .size(11.0)
                                                .color(theme::TEXT_SECONDARY),
                                        );
                                        let ip_edit = ui.add(
                                            TextEdit::singleline(&mut self.traffic.custom_dst_ip)
                                                .hint_text("192.168.1.10")
                                                .desired_width(148.0),
                                        );
                                        if ip_edit.lost_focus()
                                            && ctx.input(|i| i.key_pressed(Key::Enter))
                                        {
                                            add_custom_flow = true;
                                        }
                                        egui::ComboBox::from_id_salt("traffic_custom_dst_pick")
                                            .width((ui.available_width() - 4.0).max(96.0))
                                            .selected_text(
                                                RichText::new("Pick IP")
                                                    .size(11.0)
                                                    .color(theme::TEXT_SECONDARY),
                                            )
                                            .show_ui(ui, |ui| {
                                                ui.set_min_width(220.0);
                                                if target_candidates.is_empty() {
                                                    ui.label(
                                                        RichText::new("No devices with IPv4")
                                                            .size(11.0)
                                                            .color(theme::TEXT_MUTED),
                                                    );
                                                } else {
                                                    for (label, ip) in &target_candidates {
                                                        let ip_str = ip.to_string();
                                                        let selected =
                                                            self.traffic.custom_dst_ip.trim()
                                                                == ip_str;
                                                        if ui
                                                            .selectable_label(selected, label)
                                                            .clicked()
                                                        {
                                                            self.traffic.custom_dst_ip = ip_str;
                                                        }
                                                    }
                                                }
                                            });
                                    });

                                    if !dst_trimmed.is_empty() {
                                        if let Err(err_msg) = dst_validation {
                                            ui.add_space(2.0);
                                            ui.label(
                                                RichText::new(err_msg)
                                                    .size(10.0)
                                                    .color(theme::ACCENT_AMBER),
                                            );
                                        }
                                    }

                                    ui.add_space(4.0);

                                    // Row 3: Kind dropdown + Rate Mbps drag value + Add Flow button
                                    ui.horizontal(|ui| {
                                        let prev_kind = self.traffic.custom_kind;
                                        egui::ComboBox::from_id_salt("traffic_custom_kind")
                                            .width(92.0)
                                            .selected_text(
                                                RichText::new(traffic_kind_short_label(
                                                    self.traffic.custom_kind,
                                                ))
                                                .size(11.0)
                                                .color(traffic_kind_accent(
                                                    self.traffic.custom_kind,
                                                )),
                                            )
                                            .show_ui(ui, |ui| {
                                                for k in TrafficKind::ALL {
                                                    ui.selectable_value(
                                                        &mut self.traffic.custom_kind,
                                                        k,
                                                        RichText::new(traffic_kind_short_label(k))
                                                            .color(traffic_kind_accent(k)),
                                                    );
                                                }
                                            });
                                        if self.traffic.custom_kind != prev_kind {
                                            self.traffic.custom_rate_mbps =
                                                self.traffic.custom_kind.default_rate_mbps();
                                        }

                                        ui.add(
                                            egui::DragValue::new(&mut self.traffic.custom_rate_mbps)
                                                .range(1.0..=100_000.0)
                                                .speed(5.0)
                                                .suffix(" Mbps")
                                                .max_decimals(0),
                                        )
                                        .on_hover_text("Target traffic throughput in Mbps (1..100000)");
                                        self.traffic.custom_rate_mbps = sanitize_flow_rate_mbps(
                                            self.traffic.custom_rate_mbps,
                                            self.traffic.custom_kind,
                                        );

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let can_submit =
                                                    has_custom_source && dst_validation.is_ok();
                                                let disabled_tip = if !has_custom_source {
                                                    "Add a source device (PC, Server, Router, or Cloud) first"
                                                } else if let Err(msg) = dst_validation {
                                                    msg
                                                } else {
                                                    "Add custom synthetic traffic flow"
                                                };
                                                if ui
                                                    .add_enabled(
                                                        can_submit,
                                                        egui::Button::new(
                                                            RichText::new("+ Add Flow")
                                                                .strong()
                                                                .size(11.0)
                                                                .color(theme::ACCENT_EMERALD),
                                                        )
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            theme::ACCENT_EMERALD,
                                                        ))
                                                        .min_size(egui::vec2(0.0, 22.0)),
                                                    )
                                                    .on_disabled_hover_text(disabled_tip)
                                                    .clicked()
                                                {
                                                    add_custom_flow = true;
                                                }
                                            },
                                        );
                                    });
                                }
                            });

                        ui.add_space(8.0);

                        // 4. Active Flows List
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "ACTIVE FLOWS ({enabled_flows}/{total_flows})"
                                ))
                                .size(10.0)
                                .strong()
                                .color(theme::TEXT_SECONDARY),
                            );
                            if !flows_snapshot.is_empty() {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Clear All")
                                                        .size(10.5)
                                                        .color(theme::ACCENT_ROSE),
                                                )
                                                .min_size(egui::vec2(0.0, 20.0)),
                                            )
                                            .clicked()
                                        {
                                            clear_all_flows = true;
                                        }
                                    },
                                );
                            }
                        });
                        ui.add_space(3.0);

                        if flows_snapshot.is_empty() {
                            egui::Frame::new()
                                .fill(theme::BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(
                                            "No active flows. Use Quick Spawn or Custom Flow above.",
                                        )
                                        .size(10.5)
                                        .color(theme::TEXT_MUTED),
                                    );
                                });
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("traffic_active_flows_scroll")
                                .max_height(185.0)
                                .show(ui, |ui| {
                                    for flow in &flows_snapshot {
                                        let src_name = self
                                            .sim
                                            .devices
                                            .get(&flow.src_node)
                                            .map(|d| d.name.as_str())
                                            .unwrap_or("?");
                                        let kind_col = traffic_kind_accent(flow.kind);
                                        let row_border = if flow.enabled {
                                            theme::BORDER_STRONG
                                        } else {
                                            theme::BORDER_SUBTLE
                                        };
                                        let display_rate = if flow.rate_mbps.is_finite() {
                                            flow.rate_mbps.max(0.0)
                                        } else {
                                            0.0
                                        };
                                        egui::Frame::new()
                                            .fill(theme::BG_CARD)
                                            .stroke(Stroke::new(1.0_f32, row_border))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(egui::Margin::symmetric(7, 4))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    let mut enabled = flow.enabled;
                                                    if ui.checkbox(&mut enabled, "").changed() {
                                                        toggle_flow = Some((flow.id, enabled));
                                                    }
                                                    let (dot_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(8.0, 14.0),
                                                        Sense::hover(),
                                                    );
                                                    ui.painter().circle_filled(
                                                        dot_rect.center(),
                                                        3.2_f32,
                                                        if flow.enabled {
                                                            kind_col
                                                        } else {
                                                            theme::TEXT_MUTED
                                                        },
                                                    );
                                                    let summary = format!(
                                                        "{src_name} -> {} • {} • {:.0} Mbps",
                                                        flow.dst_ip,
                                                        traffic_kind_short_label(flow.kind),
                                                        display_rate
                                                    );
                                                    let txt_col = if flow.enabled {
                                                        theme::TEXT_PRIMARY
                                                    } else {
                                                        theme::TEXT_MUTED
                                                    };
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
                                                                            .color(
                                                                                theme::ACCENT_ROSE,
                                                                            ),
                                                                    )
                                                                    .min_size(egui::vec2(
                                                                        20.0, 18.0,
                                                                    )),
                                                                )
                                                                .on_hover_text("Remove flow")
                                                                .clicked()
                                                            {
                                                                remove_flow = Some(flow.id);
                                                            }
                                                            ui.with_layout(
                                                                egui::Layout::left_to_right(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(summary)
                                                                                .size(11.0)
                                                                                .color(txt_col),
                                                                        )
                                                                        .truncate(),
                                                                    )
                                                                    .on_hover_text(format!(
                                                                        "{} ({} • every {} ticks)",
                                                                        flow.name,
                                                                        flow.kind.label(),
                                                                        flow.interval_ticks
                                                                    ));
                                                                },
                                                            );
                                                        },
                                                    );
                                                });
                                            });
                                        ui.add_space(3.0);
                                    }
                                });
                        }
                    });
            });

        let popover_rect = area_resp.response.rect;
        let popup_open_after = ctx.memory(|m| m.any_popup_open());
        let just_opened = std::mem::take(&mut self.traffic.opened_this_frame);
        if !just_opened && !popup_open_before && !popup_open_after {
            let clicked_outside = ctx.input(|i| {
                if !i.pointer.any_pressed() {
                    return false;
                }
                let Some(pos) = i.pointer.interact_pos().or(i.pointer.press_origin()) else {
                    return false;
                };
                let in_popover = popover_rect.contains(pos);
                let in_anchor = self.traffic.anchor_rect.is_some_and(|r| r.contains(pos));
                !in_popover && !in_anchor
            });
            if clicked_outside {
                close_requested = true;
            }
        }

        if close_requested {
            self.traffic.open = false;
        }
        if let Some(enabled) = toggle_ambient {
            self.commit_undo_snapshot();
            self.sim.ambient_traffic_enabled = enabled;
            self.commit_undo_snapshot();
            if enabled {
                if !self.playing {
                    self.playing = true;
                    ctx.request_repaint();
                }
                self.canvas.set_toast(
                    "Ambient Traffic ON (auto-streaming)",
                    theme::ACCENT_TEAL,
                    now_secs,
                );
            } else {
                self.canvas.set_toast(
                    "Ambient Traffic OFF",
                    theme::TEXT_SECONDARY,
                    now_secs,
                );
            }
        }
        if let Some(kind) = quick_spawn_kind {
            self.trigger_quick_flow(ctx, kind, now_secs);
        }
        if add_custom_flow {
            if let Some(src_node) = self
                .traffic
                .custom_src_node
                .filter(|nid| self.sim.devices.contains_key(nid))
            {
                match validate_traffic_target_ip(self.traffic.custom_dst_ip.trim()) {
                    Ok(dst_ip) => {
                        let kind = self.traffic.custom_kind;
                        let rate_mbps =
                            sanitize_flow_rate_mbps(self.traffic.custom_rate_mbps, kind);
                        self.traffic.custom_rate_mbps = rate_mbps;
                        let src_name = self
                            .sim
                            .devices
                            .get(&src_node)
                            .map(|d| d.name.clone())
                            .unwrap_or_else(|| format!("Node #{}", src_node.0));
                        let flow_name = format!(
                            "{src_name} -> {dst_ip} ({})",
                            traffic_kind_short_label(kind)
                        );
                        self.commit_undo_snapshot();
                        self.sim.add_traffic_flow(
                            flow_name,
                            src_node,
                            dst_ip,
                            kind,
                            rate_mbps,
                            kind.default_interval_ticks(),
                        );
                        self.commit_undo_snapshot();
                        self.playing = true;
                        ctx.request_repaint();
                        self.canvas.set_toast(
                            format!(
                                "Added flow: {src_name} -> {dst_ip} ({} • {:.0} Mbps)",
                                traffic_kind_short_label(kind),
                                rate_mbps
                            ),
                            theme::ACCENT_EMERALD,
                            now_secs,
                        );
                    }
                    Err(err_msg) => {
                        self.canvas
                            .set_toast(err_msg, theme::ACCENT_AMBER, now_secs);
                    }
                }
            } else {
                self.canvas.set_toast(
                    "Select a source device first",
                    theme::ACCENT_AMBER,
                    now_secs,
                );
            }
        }
        if let Some((flow_id, enabled)) = toggle_flow {
            self.commit_undo_snapshot();
            self.sim.set_traffic_flow_enabled(flow_id, enabled);
            self.commit_undo_snapshot();
            if enabled && !self.playing {
                self.playing = true;
                ctx.request_repaint();
            }
        }
        if let Some(flow_id) = remove_flow {
            self.commit_undo_snapshot();
            self.sim.remove_traffic_flow(flow_id);
            self.commit_undo_snapshot();
        }
        if clear_all_flows {
            self.commit_undo_snapshot();
            let ids: Vec<FlowId> = self.sim.flows.keys().copied().collect();
            for id in ids {
                self.sim.remove_traffic_flow(id);
            }
            self.commit_undo_snapshot();
            self.canvas.set_toast(
                "Cleared all traffic flows",
                theme::TEXT_SECONDARY,
                now_secs,
            );
        }
    }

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
                            ("L", "Toggle bottom drawer (Packet Inspector / NOC & Syslog / Automation)"),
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
                            ("F11", "Toggle fullscreen"),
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

fn next_speed_multiplier(current: f32) -> f32 {
    if !current.is_finite() {
        return 1.0;
    }
    const PRESETS: [f32; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];
    PRESETS
        .iter()
        .copied()
        .find(|&p| p > current + 0.05)
        .unwrap_or(PRESETS[0])
}

fn sanitize_flow_rate_mbps(raw: f32, fallback_kind: TrafficKind) -> f32 {
    if raw.is_nan() {
        fallback_kind.default_rate_mbps().clamp(1.0, 100_000.0)
    } else {
        raw.clamp(1.0, 100_000.0)
    }
}

fn validate_traffic_target_ip(raw: &str) -> Result<Ipv4Addr, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a target IPv4 address (e.g. 192.168.1.10)");
    }
    let ip = trimmed
        .parse::<Ipv4Addr>()
        .map_err(|_| "Enter a valid target IPv4 address (e.g. 192.168.1.10)")?;
    if ip == Ipv4Addr::new(0, 0, 0, 0) {
        return Err("Target IP cannot be 0.0.0.0");
    }
    Ok(ip)
}

fn traffic_toolbar_label(active_flows: usize, ambient_enabled: bool) -> String {
    if active_flows > 0 {
        format!("Traffic ({active_flows}) v")
    } else if ambient_enabled {
        "Traffic • v".to_string()
    } else {
        "Traffic v".to_string()
    }
}

fn traffic_kind_short_label(kind: TrafficKind) -> &'static str {
    match kind {
        TrafficKind::HttpWeb => "HTTP",
        TrafficKind::VideoStream => "Video",
        TrafficKind::BulkBackup => "Backup",
        TrafficKind::AiClusterSync => "AI Sync",
        TrafficKind::DdosFlood => "DDoS",
    }
}

fn traffic_kind_accent(kind: TrafficKind) -> Color32 {
    match kind {
        TrafficKind::HttpWeb => theme::ACCENT_CYAN,
        TrafficKind::VideoStream => theme::ACCENT_TEAL,
        TrafficKind::BulkBackup => theme::ACCENT_VIOLET,
        TrafficKind::AiClusterSync => theme::ACCENT_INDIGO,
        TrafficKind::DdosFlood => theme::ACCENT_ROSE,
    }
}

fn collect_traffic_source_candidates(sim: &Simulation) -> Vec<(NodeId, String)> {
    let mut items: Vec<(bool, String, NodeId)> = sim
        .devices
        .values()
        .filter(|d| {
            !d.kind.is_passive() && !d.kind.is_power_device() && !d.kind.is_layer2_switch()
        })
        .map(|d| {
            let has_addr = d.primary_ip().is_some() || d.kind == NodeKind::Cloud;
            let label = if let Some(ip) = d.primary_ip() {
                format!("{} ({ip})", d.name)
            } else if d.kind == NodeKind::Cloud {
                format!("{} (WAN)", d.name)
            } else {
                d.name.clone()
            };
            (has_addr, label, d.id)
        })
        .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    items.into_iter().map(|(_, label, id)| (id, label)).collect()
}

fn collect_traffic_target_candidates(sim: &Simulation) -> Vec<(String, Ipv4Addr)> {
    let mut items: Vec<(String, Ipv4Addr)> = Vec::new();
    for dev in sim.devices.values() {
        if dev.kind == NodeKind::LoadBalancer {
            let vip = dev.lb_config.as_ref().and_then(|c| c.vip);
            if let Some(vip_ip) = vip {
                items.push((format!("{} VIP ({vip_ip})", dev.name), vip_ip));
            }
            if let Some(ip) = dev.primary_ip() {
                if Some(ip) != vip {
                    items.push((format!("{} ({ip})", dev.name), ip));
                }
            }
        } else if dev.kind == NodeKind::Cloud {
            let ip = dev.primary_ip().unwrap_or(Ipv4Addr::new(8, 8, 8, 8));
            items.push((format!("{} ({ip})", dev.name), ip));
        } else if let Some(ip) = dev.primary_ip() {
            items.push((format!("{} ({ip})", dev.name), ip));
        }
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traffic_toolbar_labels_reflect_active_state() {
        assert_eq!(traffic_toolbar_label(0, false), "Traffic v");
        assert_eq!(traffic_toolbar_label(0, true), "Traffic • v");
        assert_eq!(traffic_toolbar_label(2, false), "Traffic (2) v");
        assert_eq!(traffic_toolbar_label(3, true), "Traffic (3) v");
    }

    #[test]
    fn traffic_candidates_include_starter_devices_and_lb_vip() {
        let mut sim = Simulation::with_starter_topology();
        let lb_id = sim.add_device(NodeKind::LoadBalancer, sim_core::Vec2::new(0.0, 0.0));
        if let Some(lb) = sim.device_mut(lb_id) {
            lb.lb_config.as_mut().unwrap().vip = Some(Ipv4Addr::new(192, 168, 1, 100));
        }
        let sources = collect_traffic_source_candidates(&sim);
        assert!(
            sources.iter().any(|(_, lbl)| lbl.contains("PC-1")),
            "expected PC-1 in traffic source candidates"
        );
        let targets = collect_traffic_target_candidates(&sim);
        assert!(
            targets
                .iter()
                .any(|(lbl, ip)| lbl.contains("VIP") && *ip == Ipv4Addr::new(192, 168, 1, 100)),
            "expected LB VIP in traffic target candidates"
        );
    }

    #[test]
    fn traffic_flow_undo_hygiene_ignores_live_ticks() {
        let mut sim = Simulation::with_starter_topology();
        let baseline = sim.snapshot();

        // Spawning a quick flow changes topology_eq (creates an undo step)
        let (fid, _) = sim
            .spawn_quick_flow(TrafficKind::HttpWeb)
            .expect("starter topology should support quick HTTP flow");
        let after_add = sim.snapshot();
        assert!(!after_add.topology_eq(&baseline));

        // Running live traffic ticks must NOT trigger spurious undo steps
        for _ in 0..40 {
            sim.step();
        }
        let after_ticks = sim.snapshot();
        assert!(
            after_ticks.topology_eq(&after_add),
            "running traffic ticks must not dirty topology_eq()"
        );

        // Toggling ambient traffic or removing the flow DOES change topology_eq
        sim.ambient_traffic_enabled = true;
        let after_ambient = sim.snapshot();
        assert!(!after_ambient.topology_eq(&after_add));

        sim.remove_traffic_flow(fid);
        let after_remove = sim.snapshot();
        assert!(!after_remove.topology_eq(&after_ambient));
    }

    fn new_headless_app(sim: Simulation) -> PacketForgeApp {
        let committed_snapshot = sim.snapshot();
        let saved_snapshot = committed_snapshot.clone();
        PacketForgeApp {
            sim,
            playing: false,
            speed_multiplier: 1.0,
            tick_accumulator: 0.0,
            last_frame_instant: Instant::now(),
            tool_mode: ToolMode::Select,
            active_cable_color: CableColor::Cyan,
            wire_opacity: WireOpacity::all_full(),
            canvas: CanvasState::default(),
            inspector: InspectorState::default(),
            event_log: EventLogState::default(),
            palette_state: PaletteState::default(),
            dragging_palette: None,
            file_browser: FileBrowserDialog::default(),
            quick_jump: QuickJumpDialog::default(),
            save_template_modal: None,
            save_template_focus_once: false,
            current_file: None,
            untitled_label: "Test",
            last_dialog_dir: PathBuf::new(),
            last_window_title: String::new(),
            app_icon: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            committed_snapshot,
            saved_snapshot,
            clipboard: None,
            paste_cascade: 0,
            last_paste_world: None,
            show_shortcuts_modal: false,
            is_fullscreen: false,
            traffic: TrafficPopoverState::default(),
        }
    }

    #[test]
    fn playbook_records_single_undo_step_and_syslog_ticks_do_not_dirty_undo() {
        let ctx = egui::Context::default();
        let mut sim = Simulation::with_starter_topology();
        let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
        let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
        // Clear PC-1's IP so ConfigureLanDhcpDns must configure DHCP/DNS and queue DHCP Discover
        sim.device_mut(pc1).unwrap().ports[0].ip = None;
        sim.device_mut(pc1).unwrap().ports[0].subnet_mask = None;
        sim.device_mut(pc1).unwrap().ports[0].dhcp_client = false;

        let mut app = new_headless_app(sim);
        let pre_dhcp_playbook = app.sim.snapshot();
        assert!(app.undo_stack.is_empty());
        assert!(!app.playing);

        // 1. Running ConfigureLanDhcpDns records exactly 1 Undo step & wakes playing for queued DHCP
        app.execute_playbook(&ctx, PlaybookKind::ConfigureLanDhcpDns, 1.0);
        assert_eq!(app.undo_stack.len(), 1);
        assert!(app.playing, "DHCP Discover queued by playbook should wake playback");
        assert!(!app.sim.snapshot().topology_eq(&pre_dhcp_playbook));
        assert!(app
            .canvas
            .status_toast
            .as_ref()
            .is_some_and(|(_, col, _)| *col == theme::ACCENT_EMERALD));

        // Single undo restores the exact pre-playbook topology
        app.perform_undo(2.0);
        assert!(app.undo_stack.is_empty());
        assert_eq!(app.redo_stack.len(), 1);
        assert!(
            app.sim.snapshot().topology_eq(&pre_dhcp_playbook),
            "single undo must restore exact pre-playbook topology"
        );

        // 2. Running EnableOspfEverywhere also records 1 Undo step & cleanly restores on undo
        let pre_ospf = app.sim.snapshot();
        app.execute_playbook(&ctx, PlaybookKind::EnableOspfEverywhere, 3.0);
        assert_eq!(app.undo_stack.len(), 1);
        assert!(app.sim.device(rtr1).unwrap().ospf.enabled);
        assert!(!app.sim.snapshot().topology_eq(&pre_ospf));

        // 3. Running live simulation ticks emitting real syslog entries must NOT create spurious undo steps
        let _ = app
            .sim
            .spawn_quick_flow(TrafficKind::BulkBackup)
            .expect("starter topology supports BulkBackup flow");
        app.commit_undo_snapshot();
        let undo_len_before_ticks = app.undo_stack.len();
        let snap_before_ticks = app.sim.snapshot();
        let syslog_before = app.sim.syslog.len();

        for _ in 0..120 {
            app.sim.step();
        }
        assert!(
            app.sim.syslog.len() > syslog_before,
            "simulation ticks should emit real syslog entries (e.g., LINK saturation)"
        );
        app.commit_undo_snapshot();
        assert_eq!(
            app.undo_stack.len(),
            undo_len_before_ticks,
            "syslog entries emitted during simulation ticks must not create spurious undo steps"
        );
        assert!(app.sim.snapshot().topology_eq(&snap_before_ticks));

        // Undo the flow + undo the OSPF playbook cleanly restores pre_ospf
        app.perform_undo(4.0);
        app.perform_undo(5.0);
        assert!(app.sim.snapshot().topology_eq(&pre_ospf));
        assert!(!app.sim.device(rtr1).unwrap().ospf.enabled);
    }

    #[test]
    fn jump_to_node_and_link_select_and_focus_camera() {
        let sim = Simulation::with_starter_topology();
        let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
        let first_link = *sim.links.keys().next().expect("starter has links");

        let mut app = new_headless_app(sim);
        app.jump_to_node(rtr1, 1.0);
        assert_eq!(app.canvas.selected_node, Some(rtr1));
        assert!(app
            .canvas
            .status_toast
            .as_ref()
            .is_some_and(|(msg, _, _)| msg.contains("RTR-1")));

        app.jump_to_link(first_link, 2.0);
        assert_eq!(app.canvas.selected_link, Some(first_link));
        assert!(app
            .canvas
            .status_toast
            .as_ref()
            .is_some_and(|(msg, _, _)| msg.contains("<->")));
    }

    fn key_event(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn text_input_focus_blocks_single_key_and_clipboard_undo_shortcuts() {
        let ctx = egui::Context::default();
        let sim = Simulation::with_starter_topology();
        let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
        let mut app = new_headless_app(sim);

        // Push a real edit onto undo_stack so Ctrl+Z would visibly undo if not blocked
        let extra = app
            .sim
            .add_device(NodeKind::Pc, sim_core::Vec2::new(500.0, 500.0));
        app.commit_undo_snapshot();
        assert_eq!(app.undo_stack.len(), 1);
        app.canvas.select_single_node(pc1);

        let text_id = egui::Id::new("test_focused_text_input");
        let mut text_buf = String::from("hello");

        // Frame 1: render TextEdit and give it keyboard focus
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let resp = ui.add(TextEdit::singleline(&mut text_buf).id(text_id));
                resp.request_focus();
            });
        });
        assert!(
            ctx.wants_keyboard_input(),
            "focused TextEdit must report wants_keyboard_input() == true"
        );

        let dev_count_before = app.sim.devices.len();
        let snap_before = app.canvas.snap_to_grid;
        let log_open_before = app.event_log.open;
        let tick_before = app.sim.current_tick;

        // Every single-key & editing shortcut must be ignored while TextEdit holds focus
        let blocked_events = [
            key_event(Key::Space, Modifiers::NONE),
            key_event(Key::Delete, Modifiers::NONE),
            key_event(Key::Backspace, Modifiers::NONE),
            key_event(Key::G, Modifiers::NONE),
            key_event(Key::Num2, Modifiers::NONE),
            key_event(Key::C, Modifiers::NONE),
            key_event(Key::E, Modifiers::NONE),
            key_event(Key::P, Modifiers::NONE),
            key_event(Key::V, Modifiers::NONE),
            key_event(Key::L, Modifiers::NONE),
            key_event(Key::R, Modifiers::NONE),
            key_event(Key::Period, Modifiers::NONE),
            key_event(Key::Z, Modifiers::COMMAND),
            key_event(Key::Y, Modifiers::COMMAND),
            key_event(Key::C, Modifiers::COMMAND),
            key_event(Key::V, Modifiers::COMMAND),
            key_event(Key::X, Modifiers::COMMAND),
            key_event(Key::N, Modifiers::COMMAND),
        ];

        for ev in blocked_events {
            let input = egui::RawInput {
                events: vec![ev],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                app.handle_global_shortcuts(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let resp = ui.add(TextEdit::singleline(&mut text_buf).id(text_id));
                    resp.request_focus();
                });
            });
        }

        assert!(!app.playing, "Space in TextEdit must not toggle playback");
        assert_eq!(
            app.sim.devices.len(),
            dev_count_before,
            "Delete/Backspace/Ctrl+X/Ctrl+N in TextEdit must not delete nodes"
        );
        assert!(app.sim.devices.contains_key(&extra));
        assert_eq!(
            app.tool_mode,
            ToolMode::Select,
            "1-4/C/E/P/V in TextEdit must not switch tools"
        );
        assert_eq!(app.canvas.snap_to_grid, snap_before);
        assert_eq!(app.event_log.open, log_open_before);
        assert_eq!(app.sim.current_tick, tick_before);
        assert_eq!(
            app.undo_stack.len(),
            1,
            "Ctrl+Z in TextEdit must not hijack canvas undo"
        );
        assert!(
            app.clipboard.is_none(),
            "Ctrl+C in TextEdit must not hijack canvas clipboard"
        );

        // Surrender focus -> global shortcuts work cleanly again and clear tool transient state
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.memory_mut(|m| m.surrender_focus(text_id));
        });
        assert!(!ctx.wants_keyboard_input());

        app.canvas.cable_from = Some((pc1, app.sim.devices[&pc1].ports[0].id));
        app.canvas.power_from = Some(pc1);
        app.canvas.power_from_circuit = Some(2);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![key_event(Key::C, Modifiers::NONE)],
                ..Default::default()
            },
            |ctx| app.handle_global_shortcuts(ctx),
        );
        assert_eq!(app.tool_mode, ToolMode::PatchCable);
        assert!(app.canvas.cable_from.is_none());
        assert!(app.canvas.power_from.is_none());
        assert!(app.canvas.power_from_circuit.is_none());
    }

    #[test]
    fn save_preserves_pending_undo_reset_sim_preserves_history_and_undo_prunes_refs() {
        let ctx = egui::Context::default();
        let mut app = new_headless_app(Simulation::with_starter_topology());

        // Make an uncommitted topology edit, then save immediately (simulating Ctrl+S mid-edit)
        let extra = app
            .sim
            .add_device(NodeKind::Pc, sim_core::Vec2::new(420.0, 220.0));
        let unique = format!(
            "packet_forge_save_undo_test_{}_{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let save_path = std::env::temp_dir().join(unique);
        app.save_to_path(&ctx, save_path.clone(), 1.0);
        assert!(save_path.exists());
        assert_eq!(
            app.undo_stack.len(),
            1,
            "Ctrl+S mid-edit must flush uncommitted edit onto undo_stack"
        );
        assert!(
            app.committed_snapshot.topology_eq(&app.saved_snapshot),
            "just-saved topology must be clean (not dirty)"
        );
        assert!(!app.compute_window_title().starts_with('*'));

        // Attach transient UI references to the newly added device, then Undo
        app.canvas.select_single_node(extra);
        app.canvas.power_from_circuit = Some(3);
        app.traffic.custom_src_node = Some(extra);
        app.event_log.noc.trigger_node = Some(extra);
        app.event_log.noc.action_node = Some(extra);

        app.perform_undo(2.0);
        assert!(!app.sim.devices.contains_key(&extra));
        assert_eq!(app.canvas.selected_node, None);
        assert_eq!(app.canvas.power_from_circuit, None);
        assert_eq!(app.traffic.custom_src_node, None);
        assert_eq!(app.event_log.noc.trigger_node, None);
        assert_eq!(app.event_log.noc.action_node, None);
        assert_eq!(app.redo_stack.len(), 1);
        assert!(
            !app.committed_snapshot.topology_eq(&app.saved_snapshot),
            "undoing past saved state should mark file dirty"
        );
        assert!(app.compute_window_title().starts_with('*'));

        // Run simulation ticks, then Reset Sim -> must clear runtime state without corrupting Undo/Redo
        for _ in 0..20 {
            app.sim.step();
        }
        assert_eq!(app.sim.current_tick, 20);
        let undo_before_reset = app.undo_stack.len();
        let redo_before_reset = app.redo_stack.len();
        app.reset_simulation_runtime(3.0);
        assert_eq!(app.sim.current_tick, 0);
        assert_eq!(app.tick_accumulator, 0.0);
        assert_eq!(app.undo_stack.len(), undo_before_reset);
        assert_eq!(app.redo_stack.len(), redo_before_reset);

        // Redo still restores the extra device cleanly after Reset Sim
        app.perform_redo(4.0);
        assert!(app.sim.devices.contains_key(&extra));

        let _ = fs::remove_file(&save_path);
    }

    #[test]
    fn clear_starter_rack_and_load_reset_all_transient_ui_state_and_title() {
        let ctx = egui::Context::default();
        let mut app = new_headless_app(Simulation::with_starter_topology());
        let pc1 = app
            .sim
            .devices
            .values()
            .find(|d| d.name == "PC-1")
            .unwrap()
            .id;
        let first_link = *app.sim.links.keys().next().unwrap();

        let dirty_transient_ui = |app: &mut PacketForgeApp| {
            app.playing = true;
            app.tick_accumulator = 0.75;
            app.canvas.select_single_node(pc1);
            app.canvas.cable_from = Some((pc1, app.sim.devices[&pc1].ports[0].id));
            app.canvas.power_from = Some(pc1);
            app.canvas.power_from_circuit = Some(2);
            app.canvas.ping_source = Some(pc1);
            app.traffic.open = true;
            app.traffic.custom_src_node = Some(pc1);
            app.traffic.custom_dst_ip = "192.168.1.20".into();
            app.quick_jump.open_all();
            app.event_log.search = "icmp".into();
            app.event_log.filter = EventFilter::DropsOnly;
            app.event_log.noc.syslog_search = "link".into();
            app.event_log.noc.syslog_filter = SyslogFilter::Critical;
            app.event_log.noc.rule_name = "Draft rule".into();
            app.event_log.noc.trigger_node = Some(pc1);
            app.event_log.noc.trigger_link = Some(first_link);
            app.event_log.noc.action_node = Some(pc1);
        };

        let assert_transient_clean = |app: &PacketForgeApp| {
            assert!(!app.playing);
            assert_eq!(app.tick_accumulator, 0.0);
            assert!(app.canvas.cable_from.is_none());
            assert!(app.canvas.power_from.is_none());
            assert!(app.canvas.power_from_circuit.is_none());
            assert!(app.canvas.ping_source.is_none());
            assert!(!app.traffic.open);
            assert!(app.traffic.custom_src_node.is_none());
            assert!(app.traffic.custom_dst_ip.is_empty());
            assert!(!app.quick_jump.open);
            assert!(app.event_log.search.is_empty());
            assert_eq!(app.event_log.filter, EventFilter::All);
            assert!(app.event_log.noc.syslog_search.is_empty());
            assert_eq!(app.event_log.noc.syslog_filter, SyslogFilter::All);
            assert!(app.event_log.noc.rule_name.is_empty());
            assert!(app.event_log.noc.trigger_node.is_none());
            assert!(app.event_log.noc.trigger_link.is_none());
            assert!(app.event_log.noc.action_node.is_none());
        };

        // 1. Clear Canvas resets transient UI + dirty flag + title, while remaining Undoable!
        let exported_starter = app.sim.export_json("Starter").unwrap();
        dirty_transient_ui(&mut app);
        app.clear_canvas_topology(&ctx, 1.0);
        assert!(app.sim.devices.is_empty());
        assert!(app.canvas.selected_node.is_none());
        assert_transient_clean(&app);
        assert_eq!(app.compute_window_title(), "Packet Forge — Untitled");
        assert_eq!(app.undo_stack.len(), 1);
        app.perform_undo(1.5);
        assert!(!app.sim.devices.is_empty());

        // 2. Starter Rack resets transient UI + Undo/Redo + dirty flag + title
        dirty_transient_ui(&mut app);
        app.load_starter_rack(&ctx, 2.0);
        assert_transient_clean(&app);
        assert!(app.undo_stack.is_empty());
        assert!(app.redo_stack.is_empty());
        assert_eq!(app.compute_window_title(), "Packet Forge — Starter Rack");

        // 3. Load .json resets transient UI + Undo/Redo + dirty flag + title
        dirty_transient_ui(&mut app);
        app.load_topology_from_content(
            &ctx,
            PathBuf::from("/tmp/datacenter.json"),
            &exported_starter,
            3.0,
        );
        assert_transient_clean(&app);
        assert!(app.undo_stack.is_empty());
        assert!(app.redo_stack.is_empty());
        assert_eq!(app.compute_window_title(), "datacenter.json — Packet Forge");
    }

    #[test]
    fn traffic_popover_empty_single_starter_rate_clamp_validation_and_dismiss() {
        // Rate clamping must never produce 0, negative, NaN, or Inf Mbps
        assert_eq!(sanitize_flow_rate_mbps(0.0, TrafficKind::HttpWeb), 1.0);
        assert_eq!(sanitize_flow_rate_mbps(-25.0, TrafficKind::HttpWeb), 1.0);
        assert_eq!(
            sanitize_flow_rate_mbps(f32::NAN, TrafficKind::HttpWeb),
            TrafficKind::HttpWeb.default_rate_mbps()
        );
        assert_eq!(
            sanitize_flow_rate_mbps(f32::INFINITY, TrafficKind::HttpWeb),
            100_000.0
        );
        assert_eq!(
            sanitize_flow_rate_mbps(f32::NEG_INFINITY, TrafficKind::HttpWeb),
            1.0
        );
        assert_eq!(sanitize_flow_rate_mbps(250.0, TrafficKind::HttpWeb), 250.0);

        // Target IP validation
        assert!(validate_traffic_target_ip("").is_err());
        assert!(validate_traffic_target_ip("not-an-ip").is_err());
        assert!(validate_traffic_target_ip("0.0.0.0").is_err());
        assert_eq!(
            validate_traffic_target_ip(" 192.168.1.20 "),
            Ok(Ipv4Addr::new(192, 168, 1, 20))
        );

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));

        // 1. Empty topology (0 devices, 0 links) with NaN rate -> zero panics, rate sanitized
        let ctx_empty = egui::Context::default();
        let mut empty_app = new_headless_app(Simulation::new());
        empty_app.traffic.open = true;
        empty_app.traffic.custom_rate_mbps = f32::NAN;
        let _ = ctx_empty.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                empty_app.show_top_toolbar(ctx);
                empty_app.show_traffic_popover(ctx, 1.0);
            },
        );
        assert!(empty_app.traffic.custom_rate_mbps.is_finite());
        assert!(empty_app.traffic.custom_rate_mbps >= 1.0);
        assert!(empty_app.traffic.custom_src_node.is_none());

        // 2. Single-device topology -> zero panics, selects single source candidate
        let mut single_sim = Simulation::new();
        let solo = single_sim.add_device(NodeKind::Pc, sim_core::Vec2::new(0.0, 0.0));
        let mut single_app = new_headless_app(single_sim);
        single_app.traffic.open = true;
        let _ = ctx_empty.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                single_app.show_top_toolbar(ctx);
                single_app.show_traffic_popover(ctx, 2.0);
            },
        );
        assert_eq!(single_app.traffic.custom_src_node, Some(solo));

        // 3. Starter Rack -> renders cleanly, Escape dismisses, click-outside dismisses
        let ctx = egui::Context::default();
        let mut app = new_headless_app(Simulation::with_starter_topology());
        let _ = app.sim.spawn_quick_flow(TrafficKind::HttpWeb);
        app.traffic.open = true;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                app.show_top_toolbar(ctx);
                app.show_traffic_popover(ctx, 1.0);
            },
        );
        assert!(app.traffic.open);

        // Escape closes traffic popover
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![key_event(Key::Escape, Modifiers::NONE)],
                ..Default::default()
            },
            |ctx| {
                app.handle_global_shortcuts(ctx);
                app.show_top_toolbar(ctx);
                app.show_traffic_popover(ctx, 1.5);
            },
        );
        assert!(!app.traffic.open, "Escape must dismiss Traffic Popover");

        // Reopen, render one frame, then click far outside (bottom-right corner) -> dismisses!
        app.traffic.open = true;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                app.show_top_toolbar(ctx);
                app.show_traffic_popover(ctx, 2.0);
            },
        );
        assert!(app.traffic.open);

        let outside_pos = egui::pos2(1240.0, 760.0);
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![
                    egui::Event::PointerMoved(outside_pos),
                    egui::Event::PointerButton {
                        pos: outside_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                app.show_top_toolbar(ctx);
                app.show_traffic_popover(ctx, 2.5);
            },
        );
        assert!(
            !app.traffic.open,
            "clicking outside Traffic Popover must dismiss it"
        );
    }

    #[test]
    fn top_toolbar_fits_cleanly_at_1000px_min_width_and_1600px_with_long_filename() {
        for (width, height) in [(1000.0_f32, 620.0_f32), (1600.0_f32, 960.0_f32)] {
            let ctx = egui::Context::default();
            let mut app = new_headless_app(Simulation::with_starter_topology());
            app.current_file = Some(PathBuf::from(
                "/tmp/basic cloud storage data center enterprise topology.json",
            ));
            let _ = app.sim.spawn_quick_flow(TrafficKind::HttpWeb);
            let _ = app.sim.spawn_quick_flow(TrafficKind::BulkBackup);

            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    app.show_top_toolbar(ctx);
                },
            );

            let anchor = app
                .traffic
                .anchor_rect
                .expect("Traffic toolbar button should record its anchor rect");
            assert!(
                anchor.left() >= 0.0 && anchor.right() <= width,
                "Traffic button clipped at {width}px: {anchor:?}"
            );

            // Verify every painted shape inside the top toolbar stays within [0, width]
            // and no two toolbar text labels overlap horizontally (catches left/right bar collision!)
            let mut text_spans: Vec<(f32, f32)> = Vec::new();
            for clipped in &output.shapes {
                let bb = clipped.shape.visual_bounding_rect();
                if bb.is_finite() && bb.top() < 44.0 && bb.width() > 0.0 {
                    assert!(
                        bb.left() >= -1.0 && bb.right() <= width + 1.0,
                        "Toolbar shape overflowed at {width}px viewport: {bb:?}"
                    );
                    if matches!(clipped.shape, egui::Shape::Text(_)) {
                        text_spans.push((bb.left(), bb.right()));
                    }
                }
            }
            text_spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(
                text_spans.len() >= 10,
                "expected toolbar labels to be painted at {width}px"
            );
            for pair in text_spans.windows(2) {
                assert!(
                    pair[0].1 <= pair[1].0 + 1.0,
                    "Toolbar text overlap detected at {width}px: {:?} vs {:?}",
                    pair[0],
                    pair[1]
                );
            }
        }
    }

    #[test]
    fn cli_initial_file_handles_missing_corrupt_directory_and_valid_json_gracefully() {
        let ctx = egui::Context::default();
        let unique = format!(
            "packet_forge_cli_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let temp_dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&temp_dir).unwrap();

        // 1. Missing file -> graceful red toast mentioning filename, Starter Rack intact
        let mut app = new_headless_app(Simulation::with_starter_topology());
        app.untitled_label = "Starter Rack";
        let starter_dev_count = app.sim.devices.len();
        let missing = temp_dir.join("does_not_exist.json");
        app.load_initial_file(&ctx, missing);
        assert_eq!(app.sim.devices.len(), starter_dev_count);
        assert!(app.current_file.is_none());
        assert!(app.canvas.status_toast.as_ref().is_some_and(|(msg, col, _)| {
            *col == theme::ACCENT_RED && msg.contains("does_not_exist.json")
        }));

        // 2. Corrupt JSON file -> graceful red toast, Starter Rack intact
        let corrupt = temp_dir.join("corrupt_topo.json");
        fs::write(&corrupt, "{ invalid json !!!").unwrap();
        app.load_initial_file(&ctx, corrupt);
        assert_eq!(app.sim.devices.len(), starter_dev_count);
        assert!(app.current_file.is_none());
        assert!(app.canvas.status_toast.as_ref().is_some_and(|(msg, col, _)| {
            *col == theme::ACCENT_RED && msg.contains("corrupt_topo.json")
        }));

        // 3. Directory path -> graceful red toast, no panic
        app.load_initial_file(&ctx, temp_dir.clone());
        assert_eq!(app.sim.devices.len(), starter_dev_count);
        assert!(app
            .canvas
            .status_toast
            .as_ref()
            .is_some_and(|(_, col, _)| *col == theme::ACCENT_RED));

        // 4. Valid JSON file -> loads cleanly, updates current_file & title, shows green toast
        let valid = temp_dir.join("valid_lab.json");
        let json = app.sim.export_json("Valid Lab").unwrap();
        fs::write(&valid, json).unwrap();
        app.load_initial_file(&ctx, valid.clone());
        assert_eq!(app.current_file, Some(valid));
        assert_eq!(app.compute_window_title(), "valid_lab.json — Packet Forge");
        assert!(app.canvas.status_toast.as_ref().is_some_and(|(msg, col, _)| {
            *col == theme::ACCENT_GREEN && msg.contains("valid_lab.json")
        }));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn f11_fullscreen_and_shortcuts_modal_work_cleanly() {
        let ctx = egui::Context::default();
        let mut app = new_headless_app(Simulation::with_starter_topology());
        assert!(!app.is_fullscreen);
        assert!(!app.show_shortcuts_modal);

        // F11 toggles fullscreen on and off
        let _ = ctx.run(
            egui::RawInput {
                events: vec![key_event(Key::F11, Modifiers::NONE)],
                ..Default::default()
            },
            |ctx| app.handle_global_shortcuts(ctx),
        );
        assert!(app.is_fullscreen);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![key_event(Key::F11, Modifiers::NONE)],
                ..Default::default()
            },
            |ctx| app.handle_global_shortcuts(ctx),
        );
        assert!(!app.is_fullscreen);

        // F1 opens shortcuts modal, rendering it does not panic, Escape closes it
        let _ = ctx.run(
            egui::RawInput {
                events: vec![key_event(Key::F1, Modifiers::NONE)],
                ..Default::default()
            },
            |ctx| {
                app.handle_global_shortcuts(ctx);
                app.show_shortcuts_window(ctx);
            },
        );
        assert!(app.show_shortcuts_modal);

        let _ = ctx.run(
            egui::RawInput {
                events: vec![key_event(Key::Escape, Modifiers::NONE)],
                ..Default::default()
            },
            |ctx| {
                app.handle_global_shortcuts(ctx);
                app.show_shortcuts_window(ctx);
            },
        );
        assert!(!app.show_shortcuts_modal);
    }

    #[test]
    fn nudge_selection_and_reset_cable_waypoints_recompute_reach_and_poe() {
        use sim_core::LinkHealth;

        let mut sim = Simulation::new();
        let mains = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(-240.0, 0.0));
        let rack = sim.add_rack(Some("POE-RACK".into()), sim_core::Vec2::new(0.0, 0.0), 4);
        let sw = sim
            .add_device_in_rack(NodeKind::PoeSwitch, rack, 1)
            .expect("PoeSwitch fits");
        // Cyan Cat6 max_reach_px == 1200.0 and supports 60W PoE
        let cam = sim.add_device(NodeKind::IpCamera, sim_core::Vec2::new(1180.0, 0.0));
        sim.connect_power(mains, sw).expect("Mains -> PoeSwitch");
        let sw_p = sim.devices[&sw].ports[0].id;
        let cam_p = sim.devices[&cam].ports[0].id;
        let lid = sim
            .connect_ports_with_color(sw, sw_p, cam, cam_p, CableColor::Cyan)
            .expect("PoeSwitch -> IpCamera");

        assert_eq!(sim.link_health(lid), LinkHealth::Ok);
        assert!(
            sim.devices[&cam].is_powered(),
            "camera should start PoE-powered inside 1200px reach"
        );

        let mut app = new_headless_app(sim);
        app.canvas.select_single_node(cam);

        // 1. Nudge camera past 1200px Cat6 reach -> must immediately cut PoE power
        app.nudge_selection(egui::vec2(40.0, 0.0));
        assert!(matches!(
            app.sim.link_health(lid),
            LinkHealth::ExceedsMaxReach { .. }
        ));
        assert!(
            !app.sim.devices[&cam].is_powered(),
            "nudging camera beyond max reach must immediately recompute PoE power off"
        );

        // 2. Nudge camera back inside 1200px reach -> must immediately restore PoE power
        app.nudge_selection(egui::vec2(-40.0, 0.0));
        assert_eq!(app.sim.link_health(lid), LinkHealth::Ok);
        assert!(
            app.sim.devices[&cam].is_powered(),
            "nudging camera back inside max reach must immediately restore PoE power"
        );

        // 3. Add a long detour waypoint that exceeds reach -> ResetCableWaypoints must restore PoE!
        app.sim.device_mut(cam).unwrap().position = sim_core::Vec2::new(300.0, 0.0);
        app.sim
            .links
            .get_mut(&lid)
            .unwrap()
            .waypoints
            .push(sim_core::Vec2::new(150.0, 900.0));
        app.sim.recompute_power_grid(false);
        assert!(matches!(
            app.sim.link_health(lid),
            LinkHealth::ExceedsMaxReach { .. }
        ));
        assert!(!app.sim.devices[&cam].is_powered());

        app.reset_cable_waypoints(lid, 1.0);
        assert!(app.sim.links[&lid].waypoints.is_empty());
        assert_eq!(app.sim.link_health(lid), LinkHealth::Ok);
        assert!(
            app.sim.devices[&cam].is_powered(),
            "ResetCableWaypoints must immediately recompute link health & restore PoE power"
        );
    }
}
