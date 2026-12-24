use crate::palette::PaletteItemKind;
use crate::templates::TemplateRef;
use crate::theme;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use sim_core::{
    CableColor, Device, FloorZone, Link, LinkId, NodeId, NodeKind, NoteId, PacketVisualKind,
    PortId, PortVlanMode, PowerLink, PowerLinkId, Rack, RackId, ServerRole, Simulation,
    StickyNote, ZoneColor, ZoneId,
};
use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap, HashMap};

// 19-inch Rack Cabinet dimensions in world coordinates
const RACK_WIDTH: f32 = 348.0;
const RACK_HEADER_H: f32 = 34.0;
const RACK_FOOTER_H: f32 = 14.0;
const RACK_RAIL_W: f32 = 26.0;
const RACK_SLOT_H: f32 = 52.0;
const RACK_SLOT_PAD: f32 = 3.0;

// Grid snapping, Floor Zones, and Sticky Notes world geometry
const GRID_SNAP_STEP: f32 = 20.0;
const ZONE_HEADER_H: f32 = 24.0;
const ZONE_MIN_W: f32 = 140.0;
const ZONE_MIN_H: f32 = 100.0;
const NOTE_WORLD_W: f32 = 190.0;
const NOTE_WORLD_H: f32 = 110.0;
const NOTE_PIN_H: f32 = 7.0;

pub fn zone_accent_color(color: ZoneColor) -> Color32 {
    match color {
        ZoneColor::Cyan => theme::ACCENT_CYAN,
        ZoneColor::Emerald => theme::ACCENT_EMERALD,
        ZoneColor::Amber => theme::ACCENT_AMBER,
        ZoneColor::Violet => theme::ACCENT_VIOLET,
        ZoneColor::Rose => theme::ACCENT_ROSE,
        ZoneColor::Slate => Color32::from_rgb(148, 163, 184),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignOp {
    Left,
    Top,
    CenterX,
    CenterY,
    DistributeH,
    DistributeV,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMode {
    Select,
    PatchCable,
    PowerCord,
    Ping,
}

/// Per-color opacity controls (`0.0..=1.0`) exclusively for patch cables & AC power cords.
/// Hardware and racks always stay at 100% readability.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WireOpacity {
    pub cyan: f32,
    pub yellow: f32,
    pub green: f32,
    pub violet: f32,
    pub orange: f32,
    pub red: f32,
    pub power: f32,
    pub expanded: bool,
}

fn clamp_unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl WireOpacity {
    pub const fn all_full() -> Self {
        Self {
            cyan: 1.0,
            yellow: 1.0,
            green: 1.0,
            violet: 1.0,
            orange: 1.0,
            red: 1.0,
            power: 1.0,
            expanded: false,
        }
    }

    pub fn for_cable(&self, color: CableColor) -> f32 {
        clamp_unit(match color {
            CableColor::Cyan => self.cyan,
            CableColor::Yellow => self.yellow,
            CableColor::Green => self.green,
            CableColor::Violet => self.violet,
            CableColor::Orange => self.orange,
            CableColor::Red => self.red,
        })
    }

    pub fn for_cable_mut(&mut self, color: CableColor) -> &mut f32 {
        match color {
            CableColor::Cyan => &mut self.cyan,
            CableColor::Yellow => &mut self.yellow,
            CableColor::Green => &mut self.green,
            CableColor::Violet => &mut self.violet,
            CableColor::Orange => &mut self.orange,
            CableColor::Red => &mut self.red,
        }
    }

    pub fn is_all_full(&self) -> bool {
        self.cyan >= 0.99
            && self.yellow >= 0.99
            && self.green >= 0.99
            && self.violet >= 0.99
            && self.orange >= 0.99
            && self.red >= 0.99
            && self.power >= 0.99
    }

    pub fn is_all_hidden(&self) -> bool {
        self.cyan <= 0.01
            && self.yellow <= 0.01
            && self.green <= 0.01
            && self.violet <= 0.01
            && self.orange <= 0.01
            && self.red <= 0.01
            && self.power <= 0.01
    }

    pub fn set_all(&mut self, v: f32) {
        let v = clamp_unit(v);
        self.cyan = v;
        self.yellow = v;
        self.green = v;
        self.violet = v;
        self.orange = v;
        self.red = v;
        self.power = v;
    }

    pub fn solo_cable(&mut self, color: CableColor) {
        // Toggle back to all 100% if this color is already soloed
        let already_solo = self.for_cable(color) >= 0.99
            && self.power <= 0.20
            && CableColor::ALL
                .iter()
                .all(|&c| c == color || self.for_cable(c) <= 0.20);
        if already_solo {
            self.set_all(1.0);
        } else {
            self.set_all(0.14);
            *self.for_cable_mut(color) = 1.0;
        }
    }

    pub fn solo_power(&mut self) {
        let already_solo =
            self.power >= 0.99 && CableColor::ALL.iter().all(|&c| self.for_cable(c) <= 0.20);
        if already_solo {
            self.set_all(1.0);
        } else {
            self.set_all(0.14);
            self.power = 1.0;
        }
    }
}

fn fade_color(c: Color32, alpha: f32) -> Color32 {
    let alpha = clamp_unit(alpha);
    if alpha >= 0.999 {
        return c;
    }
    let a = ((c.a() as f32) * alpha).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn fade_stroke(s: Stroke, alpha: f32) -> Stroke {
    Stroke::new(s.width, fade_color(s.color, alpha))
}

pub struct PortPickerPopup {
    pub node_id: NodeId,
    pub screen_pos: Pos2,
}

#[derive(Debug, Clone, Copy)]
pub struct BoxSelectState {
    pub start_screen: Pos2,
    pub current_screen: Pos2,
    pub additive: bool,
}

#[derive(Debug, Clone)]
pub struct MultiDragState {
    pub last_world: Pos2,
    pub racks: Vec<RackId>,
    pub floor_nodes: Vec<NodeId>,
}

#[derive(Debug, Clone, Copy)]
pub struct CanvasContextMenu {
    pub screen_pos: Pos2,
    pub world_pos: Pos2,
    pub target_rack: Option<RackId>,
}

#[derive(Debug, Clone, Copy)]
pub struct CanvasCapabilities {
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_clipboard: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum CanvasContextAction {
    Copy,
    CopyWithoutCables,
    Cut,
    PasteAt {
        world_pos: sim_core::Vec2,
        target_rack: Option<RackId>,
    },
    Duplicate,
    SelectAll,
    DeleteSelection,
    Undo,
    Redo,
    StartPingFrom(NodeId),
    TogglePower(NodeId),
    ResetCableWaypoints(LinkId),
    ResetPowerWaypoints(PowerLinkId),
    FitToScreen,
    ResetView,
    AddZoneAt(sim_core::Vec2),
    AddNoteAt(sim_core::Vec2),
    SaveSelectionAsTemplate,
    AlignSelection(AlignOp),
}

pub struct CanvasState {
    pub pan: Vec2,
    pub zoom: f32,
    pub last_canvas_rect: Rect,
    pub selected_rack: Option<RackId>,
    pub selected_node: Option<NodeId>,
    pub selected_link: Option<LinkId>,
    pub selected_power_link: Option<PowerLinkId>,
    pub selected_zone: Option<ZoneId>,
    pub selected_note: Option<NoteId>,
    pub selected_racks: BTreeSet<RackId>,
    pub selected_nodes: BTreeSet<NodeId>,
    pub box_select: Option<BoxSelectState>,
    pub dragging_multi: Option<MultiDragState>,
    pub dragging_rack: Option<(RackId, Vec2)>,
    pub dragging_floor_node: Option<(NodeId, Vec2)>,
    pub dragging_rack_node: Option<NodeId>,
    pub dragging_zone: Option<(ZoneId, Vec2)>,
    pub resizing_zone: Option<ZoneId>,
    pub dragging_note: Option<(NoteId, Vec2)>,
    pub dragging_cable_waypoint: Option<(LinkId, usize)>,
    pub dragging_power_waypoint: Option<(PowerLinkId, usize)>,
    pub dragging_template: Option<TemplateRef>,
    pub snap_to_grid: bool,
    pub show_minimap: bool,
    pub secondary_drag_moved: bool,
    pub context_menu: Option<CanvasContextMenu>,
    pub cable_from: Option<(NodeId, PortId)>,
    pub power_from: Option<NodeId>,
    pub power_from_circuit: Option<u8>,
    pub ping_source: Option<NodeId>,
    pub port_picker: Option<PortPickerPopup>,
    pub status_toast: Option<(String, Color32, f64)>,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 1.0,
            last_canvas_rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0)),
            selected_rack: None,
            selected_node: None,
            selected_link: None,
            selected_power_link: None,
            selected_zone: None,
            selected_note: None,
            selected_racks: BTreeSet::new(),
            selected_nodes: BTreeSet::new(),
            box_select: None,
            dragging_multi: None,
            dragging_rack: None,
            dragging_floor_node: None,
            dragging_rack_node: None,
            dragging_zone: None,
            resizing_zone: None,
            dragging_note: None,
            dragging_cable_waypoint: None,
            dragging_power_waypoint: None,
            dragging_template: None,
            snap_to_grid: true,
            show_minimap: false,
            secondary_drag_moved: false,
            context_menu: None,
            cable_from: None,
            power_from: None,
            power_from_circuit: None,
            ping_source: None,
            port_picker: None,
            status_toast: None,
        }
    }
}

pub struct CanvasOutcome {
    pub triggered_ping: bool,
    pub topology_changed: bool,
    pub context_action: Option<CanvasContextAction>,
    pub drop_template: Option<(TemplateRef, sim_core::Vec2)>,
}

impl CanvasState {
    pub fn reset_view(&mut self) {
        self.pan = Vec2::ZERO;
        self.zoom = 1.0;
    }

    /// Center `world_pos` at the center of `self.last_canvas_rect` (and optionally set clamped zoom).
    pub fn focus_world_pos(&mut self, world_pos: sim_core::Vec2, target_zoom: Option<f32>) {
        if let Some(z) = target_zoom {
            self.zoom = z.clamp(0.35, 2.3);
        }
        let _ = self.last_canvas_rect;
        self.pan = Vec2::new(-world_pos.x, -world_pos.y);
    }

    pub fn fit_to_topology(&mut self, sim: &Simulation) {
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        for zone in sim.zones.values() {
            let hw = zone.size.x * 0.5;
            let hh = zone.size.y * 0.5;
            min_x = min_x.min(zone.position.x - hw);
            max_x = max_x.max(zone.position.x + hw);
            min_y = min_y.min(zone.position.y - hh);
            max_y = max_y.max(zone.position.y + hh);
        }
        for rack in sim.racks.values() {
            let hw = RACK_WIDTH * 0.5;
            let hh = rack_world_height(rack.u_slots) * 0.5;
            min_x = min_x.min(rack.position.x - hw);
            max_x = max_x.max(rack.position.x + hw);
            min_y = min_y.min(rack.position.y - hh);
            max_y = max_y.max(rack.position.y + hh);
        }
        for dev in sim.devices.values() {
            if dev.rack_mount.is_none() {
                let sz = floor_node_world_size(dev.kind) * 0.5;
                min_x = min_x.min(dev.position.x - sz.x);
                max_x = max_x.max(dev.position.x + sz.x);
                min_y = min_y.min(dev.position.y - sz.y);
                max_y = max_y.max(dev.position.y + sz.y);
            }
        }
        for note in sim.notes.values() {
            let hw = NOTE_WORLD_W * 0.5;
            let hh = NOTE_WORLD_H * 0.5;
            min_x = min_x.min(note.position.x - hw);
            max_x = max_x.max(note.position.x + hw);
            min_y = min_y.min(note.position.y - hh);
            max_y = max_y.max(note.position.y + hh);
        }

        if !min_x.is_finite() {
            self.reset_view();
            return;
        }

        let world_w = (max_x - min_x).max(200.0) + 120.0;
        let world_h = (max_y - min_y).max(160.0) + 140.0;
        let view_w = self.last_canvas_rect.width().max(320.0);
        let view_h = self.last_canvas_rect.height().max(240.0);

        self.zoom = (view_w / world_w).min(view_h / world_h).clamp(0.35, 1.5);
        self.pan = Vec2::new(-(min_x + max_x) * 0.5, -(min_y + max_y) * 0.5);
    }

    pub fn clear_selection(&mut self) {
        self.selected_rack = None;
        self.selected_node = None;
        self.selected_link = None;
        self.selected_power_link = None;
        self.selected_zone = None;
        self.selected_note = None;
        self.selected_racks.clear();
        self.selected_nodes.clear();
    }

    pub fn select_single_rack(&mut self, rid: RackId) {
        self.clear_selection();
        self.selected_rack = Some(rid);
        self.selected_racks.insert(rid);
    }

    pub fn select_single_node(&mut self, nid: NodeId) {
        self.clear_selection();
        self.selected_node = Some(nid);
        self.selected_nodes.insert(nid);
    }

    pub fn select_single_link(&mut self, lid: LinkId) {
        self.clear_selection();
        self.selected_link = Some(lid);
    }

    pub fn select_single_power_link(&mut self, plid: PowerLinkId) {
        self.clear_selection();
        self.selected_power_link = Some(plid);
    }

    pub fn select_single_zone(&mut self, zid: ZoneId) {
        self.clear_selection();
        self.selected_zone = Some(zid);
    }

    pub fn select_single_note(&mut self, nid: NoteId) {
        self.clear_selection();
        self.selected_note = Some(nid);
    }

    pub fn toggle_rack_in_selection(&mut self, rid: RackId) {
        self.selected_link = None;
        self.selected_power_link = None;
        self.selected_zone = None;
        self.selected_note = None;
        if !self.selected_racks.remove(&rid) {
            self.selected_racks.insert(rid);
        }
        self.sync_primary_from_sets();
    }

    pub fn toggle_node_in_selection(&mut self, nid: NodeId) {
        self.selected_link = None;
        self.selected_power_link = None;
        self.selected_zone = None;
        self.selected_note = None;
        if !self.selected_nodes.remove(&nid) {
            self.selected_nodes.insert(nid);
        }
        self.sync_primary_from_sets();
    }

    pub fn set_multi_selection(&mut self, racks: Vec<RackId>, nodes: Vec<NodeId>) {
        self.clear_selection();
        for rid in racks {
            self.selected_racks.insert(rid);
        }
        for nid in nodes {
            self.selected_nodes.insert(nid);
        }
        self.sync_primary_from_sets();
    }

    pub fn sync_primary_from_sets(&mut self) {
        let total = self.selected_racks.len() + self.selected_nodes.len();
        if total == 1 {
            self.selected_rack = self.selected_racks.iter().next().copied();
            self.selected_node = self.selected_nodes.iter().next().copied();
            self.selected_link = None;
            self.selected_power_link = None;
            self.selected_zone = None;
            self.selected_note = None;
        } else if total > 1 {
            self.selected_rack = None;
            self.selected_node = None;
            self.selected_link = None;
            self.selected_power_link = None;
            self.selected_zone = None;
            self.selected_note = None;
        } else {
            self.selected_rack = None;
            self.selected_node = None;
        }
    }

    pub fn is_rack_selected(&self, rid: RackId) -> bool {
        self.selected_racks.contains(&rid) || self.selected_rack == Some(rid)
    }

    pub fn is_node_selected(&self, nid: NodeId) -> bool {
        self.selected_nodes.contains(&nid) || self.selected_node == Some(nid)
    }

    pub fn is_multi_selection(&self) -> bool {
        self.selected_racks.len() + self.selected_nodes.len() > 1
    }

    pub fn has_copyable_selection(&self) -> bool {
        !self.selected_racks.is_empty()
            || !self.selected_nodes.is_empty()
            || self.selected_rack.is_some()
            || self.selected_node.is_some()
    }

    pub fn selection_count(&self) -> usize {
        let count = self.selected_racks.len() + self.selected_nodes.len();
        if count > 0 {
            count
        } else if self.selected_link.is_some()
            || self.selected_power_link.is_some()
            || self.selected_zone.is_some()
            || self.selected_note.is_some()
        {
            1
        } else {
            0
        }
    }

    pub fn is_mutating_drag_active(&self) -> bool {
        self.dragging_multi.is_some()
            || self.dragging_rack.is_some()
            || self.dragging_floor_node.is_some()
            || self.dragging_rack_node.is_some()
            || self.dragging_zone.is_some()
            || self.resizing_zone.is_some()
            || self.dragging_note.is_some()
            || self.dragging_cable_waypoint.is_some()
            || self.dragging_power_waypoint.is_some()
            || self.dragging_template.is_some()
    }

    pub fn prune_missing(&mut self, sim: &Simulation) {
        self.selected_racks.retain(|rid| sim.racks.contains_key(rid));
        self.selected_nodes
            .retain(|nid| sim.devices.contains_key(nid));
        if let Some(rid) = self.selected_rack {
            if !sim.racks.contains_key(&rid) {
                self.selected_rack = None;
            }
        }
        if let Some(nid) = self.selected_node {
            if !sim.devices.contains_key(&nid) {
                self.selected_node = None;
            }
        }
        if let Some(lid) = self.selected_link {
            if !sim.links.contains_key(&lid) {
                self.selected_link = None;
            }
        }
        if let Some(plid) = self.selected_power_link {
            if !sim.power_links.contains_key(&plid) {
                self.selected_power_link = None;
            }
        }
        if let Some(zid) = self.selected_zone {
            if !sim.zones.contains_key(&zid) {
                self.selected_zone = None;
            }
        }
        if let Some(nid) = self.selected_note {
            if !sim.notes.contains_key(&nid) {
                self.selected_note = None;
            }
        }
        if self.selected_link.is_none()
            && self.selected_power_link.is_none()
            && self.selected_zone.is_none()
            && self.selected_note.is_none()
        {
            self.sync_primary_from_sets();
        }
        self.cable_from = None;
        self.power_from = None;
        self.power_from_circuit = None;
        self.ping_source = None;
        self.port_picker = None;
        self.context_menu = None;
        self.box_select = None;
        self.dragging_multi = None;
        self.dragging_rack = None;
        self.dragging_floor_node = None;
        self.dragging_rack_node = None;
        self.dragging_zone = None;
        self.resizing_zone = None;
        self.dragging_note = None;
        self.dragging_cable_waypoint = None;
        self.dragging_power_waypoint = None;
        self.dragging_template = None;
    }

    pub fn set_toast(&mut self, msg: impl Into<String>, color: Color32, now_secs: f64) {
        self.status_toast = Some((msg.into(), color, now_secs + 3.8));
    }

    fn safe_zoom(&self) -> f32 {
        if self.zoom.is_finite() && self.zoom > 0.05 {
            self.zoom
        } else {
            1.0
        }
    }

    pub fn world_to_screen(&self, rect: Rect, world: Pos2) -> Pos2 {
        rect.center() + (world.to_vec2() + self.pan) * self.safe_zoom()
    }

    pub fn screen_to_world(&self, rect: Rect, screen: Pos2) -> Pos2 {
        ((screen - rect.center()) / self.safe_zoom() - self.pan).to_pos2()
    }

    pub fn rack_at_world_pos(&self, sim: &Simulation, world: Pos2) -> Option<RackId> {
        for (&rid, rack) in sim.racks.iter().rev() {
            let half_w = RACK_WIDTH * 0.5;
            let half_h = rack_world_height(rack.u_slots) * 0.5;
            if (world.x - rack.position.x).abs() <= half_w
                && (world.y - rack.position.y).abs() <= half_h
            {
                return Some(rid);
            }
        }
        None
    }
}

/// Sampled smooth screen-space curve for a patch cable (cubic Bezier when auto-routed,
/// or centripetal Catmull-Rom spline through every user-placed bend waypoint).
#[derive(Clone)]
struct CablePath {
    pts: Vec<Pos2>,
    cum_len: Vec<f32>,
    total_len: f32,
    /// Start index in `pts` for each control segment `0..num_segments`.
    seg_starts: Vec<usize>,
}

impl CablePath {
    /// Build a crisp structured orthogonal cable path with smooth rounded 90° elbows.
    fn from_orthogonal_rounded(raw_corners: &[Pos2], corner_radius: f32) -> Self {
        // Deduplicate nearly-identical consecutive points & remove collinear midpoints
        let mut corners: Vec<Pos2> = Vec::with_capacity(raw_corners.len());
        for &p in raw_corners {
            if !p.x.is_finite() || !p.y.is_finite() {
                continue;
            }
            if corners.last().is_none_or(|prev| prev.distance(p) > 0.5) {
                corners.push(p);
            }
        }
        // Collapse collinear triples so zero-length jogs never create kinks
        let mut clean: Vec<Pos2> = Vec::with_capacity(corners.len());
        for p in corners {
            while clean.len() >= 2 {
                let a = clean[clean.len() - 2];
                let b = clean[clean.len() - 1];
                let ab = b - a;
                let bc = p - b;
                let cross = (ab.x * bc.y - ab.y * bc.x).abs();
                if cross < 0.5 && ab.dot(bc) >= 0.0 {
                    clean.pop();
                } else {
                    break;
                }
            }
            clean.push(p);
        }

        if clean.len() < 2 {
            let p = clean.first().copied().unwrap_or(Pos2::ZERO);
            return Self::build(vec![p, p], vec![0]);
        }
        if clean.len() == 2 {
            return Self::build(vec![clean[0], clean[1]], vec![0]);
        }

        const ARC_STEPS: usize = 6;
        let mut pts: Vec<Pos2> = Vec::with_capacity(clean.len() * (ARC_STEPS + 1));
        pts.push(clean[0]);

        for i in 1..(clean.len() - 1) {
            let prev = clean[i - 1];
            let curr = clean[i];
            let next = clean[i + 1];

            let v_in = prev - curr;
            let v_out = next - curr;
            let len_in = v_in.length();
            let len_out = v_out.length();
            if len_in < 0.5 || len_out < 0.5 {
                pts.push(curr);
                continue;
            }

            let r = corner_radius.min(len_in * 0.45).min(len_out * 0.45);
            let p_start = curr + v_in * (r / len_in);
            let p_end = curr + v_out * (r / len_out);

            pts.push(p_start);
            for s in 1..=ARC_STEPS {
                let t = s as f32 / ARC_STEPS as f32;
                let u = 1.0 - t;
                // Quadratic Bezier fillet around the corner `curr`
                let q = Pos2::new(
                    u * u * p_start.x + 2.0 * u * t * curr.x + t * t * p_end.x,
                    u * u * p_start.y + 2.0 * u * t * curr.y + t * t * p_end.y,
                );
                pts.push(q);
            }
        }

        if let Some(&last) = clean.last() {
            pts.push(last);
        }
        Self::build(pts, vec![0])
    }

    fn from_waypoints(controls: Vec<Pos2>) -> Self {
        const SAMPLES_PER_SEG: usize = 14;
        let controls: Vec<Pos2> = controls
            .into_iter()
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .collect();
        let n = controls.len();
        if n < 2 {
            let p = controls.first().copied().unwrap_or(Pos2::ZERO);
            return Self::build(vec![p, p], vec![0]);
        }
        let mut pts = Vec::with_capacity((n - 1) * SAMPLES_PER_SEG + 1);
        let mut seg_starts = Vec::with_capacity(n - 1);

        for seg in 0..(n - 1) {
            seg_starts.push(pts.len());
            let p1 = controls[seg];
            let p2 = controls[seg + 1];
            let p0 = if seg == 0 {
                p1 + (p1 - p2)
            } else {
                controls[seg - 1]
            };
            let p3 = if seg + 2 >= n {
                p2 + (p2 - p1)
            } else {
                controls[seg + 2]
            };

            let count = if seg + 1 == n - 1 {
                SAMPLES_PER_SEG + 1
            } else {
                SAMPLES_PER_SEG
            };
            for i in 0..count {
                let t = i as f32 / SAMPLES_PER_SEG as f32;
                pts.push(eval_catmull_rom(p0, p1, p2, p3, t));
            }
        }
        Self::build(pts, seg_starts)
    }

    fn build(mut pts: Vec<Pos2>, seg_starts: Vec<usize>) -> Self {
        if pts.is_empty() {
            pts.push(Pos2::ZERO);
            pts.push(Pos2::ZERO);
        } else if pts.len() == 1 {
            pts.push(pts[0]);
        }
        let mut cum_len = Vec::with_capacity(pts.len());
        let mut acc = 0.0_f32;
        cum_len.push(0.0);
        for w in pts.windows(2) {
            let d = w[0].distance(w[1]);
            if d.is_finite() {
                acc += d;
            }
            cum_len.push(acc);
        }
        Self {
            pts,
            cum_len,
            total_len: acc.max(1e-4),
            seg_starts,
        }
    }

    fn start(&self) -> Pos2 {
        self.pts.first().copied().unwrap_or(Pos2::ZERO)
    }

    fn end(&self) -> Pos2 {
        self.pts.last().copied().unwrap_or(Pos2::ZERO)
    }

    /// Evaluate position at normalized arc-length fraction `t` in `[0.0, 1.0]`.
    fn eval(&self, t: f32) -> Pos2 {
        if self.pts.is_empty() {
            return Pos2::ZERO;
        }
        let t = clamp_unit(t);
        let target = t * self.total_len;
        let idx = match self
            .cum_len
            .binary_search_by(|v| v.partial_cmp(&target).unwrap_or(std::cmp::Ordering::Equal))
        {
            Ok(i) => return self.pts[i],
            Err(i) => i,
        };
        if idx == 0 {
            return self.start();
        }
        if idx >= self.pts.len() {
            return self.end();
        }
        let d0 = self.cum_len[idx - 1];
        let d1 = self.cum_len[idx];
        let span = (d1 - d0).max(1e-5);
        let frac = ((target - d0) / span).clamp(0.0, 1.0);
        self.pts[idx - 1].lerp(self.pts[idx], frac)
    }

    /// Evaluate midpoint along control segment `seg_idx` (for drawing `+` add-bend handles).
    fn segment_midpoint(&self, seg_idx: usize) -> Pos2 {
        let start_i = self.seg_starts.get(seg_idx).copied().unwrap_or(0);
        let end_i = self
            .seg_starts
            .get(seg_idx + 1)
            .copied()
            .unwrap_or_else(|| self.pts.len().saturating_sub(1));
        let mid_i = (start_i + end_i) / 2;
        self.pts.get(mid_i).copied().unwrap_or_else(|| self.eval(0.5))
    }

    /// Returns `(distance_px, control_segment_index)` closest to `p`.
    fn closest_segment(&self, p: Pos2) -> (f32, usize) {
        let mut best_d = f32::MAX;
        let mut best_pt_idx = 0usize;
        for (i, w) in self.pts.windows(2).enumerate() {
            let d = point_to_segment_dist(p, w[0], w[1]);
            if d < best_d {
                best_d = d;
                best_pt_idx = i;
            }
        }
        // Map sampled point index back to control segment index
        let mut seg = 0usize;
        for (s_idx, &start) in self.seg_starts.iter().enumerate() {
            if best_pt_idx >= start {
                seg = s_idx;
            }
        }
        (best_d, seg)
    }

    fn draw(&self, painter: &egui::Painter, stroke: Stroke, offset: Vec2) {
        if offset == Vec2::ZERO {
            painter.add(egui::Shape::line(self.pts.clone(), stroke));
        } else {
            let shifted: Vec<Pos2> = self.pts.iter().map(|&p| p + offset).collect();
            painter.add(egui::Shape::line(shifted, stroke));
        }
    }
}

fn eval_catmull_rom(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, t: f32) -> Pos2 {
    let t2 = t * t;
    let t3 = t2 * t;
    let x = 0.5
        * ((2.0 * p1.x)
            + (-p0.x + p2.x) * t
            + (2.0 * p0.x - 5.0 * p1.x + 4.0 * p2.x - p3.x) * t2
            + (-p0.x + 3.0 * p1.x - 3.0 * p2.x + p3.x) * t3);
    let y = 0.5
        * ((2.0 * p1.y)
            + (-p0.y + p2.y) * t
            + (2.0 * p0.y - 5.0 * p1.y + 4.0 * p2.y - p3.y) * t2
            + (-p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y) * t3);
    Pos2::new(x, y)
}

#[allow(clippy::too_many_arguments)]
pub fn show_canvas(
    ui: &mut egui::Ui,
    sim: &mut Simulation,
    state: &mut CanvasState,
    tool_mode: ToolMode,
    active_cable_color: CableColor,
    wire_opacity: &mut WireOpacity,
    sub_tick_alpha: f32,
    dragging_palette: &mut Option<PaletteItemKind>,
    caps: CanvasCapabilities,
) -> CanvasOutcome {
    let mut outcome = CanvasOutcome {
        triggered_ping: false,
        topology_changed: false,
        context_action: None,
        drop_template: None,
    };
    let sub_tick_alpha = clamp_unit(sub_tick_alpha);
    if !state.zoom.is_finite() || state.zoom <= 0.05 {
        state.zoom = 1.0;
    }
    if !state.pan.x.is_finite() || !state.pan.y.is_finite() {
        state.pan = Vec2::ZERO;
    }
    let grid_snap = state.snap_to_grid && !ui.input(|i| i.modifiers.alt);

    let power_alpha = if tool_mode == ToolMode::PowerCord {
        1.0
    } else {
        clamp_unit(wire_opacity.power)
    };
    let power_interactive = power_alpha >= 0.30 || tool_mode == ToolMode::PowerCord;
    let cable_alpha_for = |color: CableColor| -> f32 {
        if tool_mode == ToolMode::PatchCable && color == active_cable_color {
            1.0
        } else {
            wire_opacity.for_cable(color)
        }
    };

    let now_secs = ui.input(|i| i.time);
    let available = ui.available_rect_before_wrap();
    let (rect, response) = ui.allocate_exact_size(available.size(), Sense::click_and_drag());
    state.last_canvas_rect = rect;
    let painter = ui.painter_at(rect);

    // 1. Background + Infinite Scaled Grid
    painter.rect_filled(rect, CornerRadius::ZERO, theme::BG_CANVAS);
    draw_infinite_grid(&painter, rect, state);

    // 2. Zoom centered on cursor
    if response.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.01 {
            if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) {
                let before_world = state.screen_to_world(rect, pointer);
                let factor = (1.0 + scroll_y * 0.0018).clamp(0.82, 1.22);
                state.zoom = (state.zoom * factor).clamp(0.35, 2.3);
                let after_world = state.screen_to_world(rect, pointer);
                state.pan += after_world - before_world;
            }
        }
    }

    // 3. Pan with middle or right mouse drag (distinguishing right-drag pan from right-click menu)
    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    if ui.input(|i| i.pointer.secondary_pressed()) {
        state.secondary_drag_moved = false;
    }
    if response.dragged_by(egui::PointerButton::Middle) {
        state.pan += response.drag_delta() / state.safe_zoom();
        state.context_menu = None;
    }
    if response.dragged_by(egui::PointerButton::Secondary) {
        let delta = response.drag_delta();
        if delta.length_sq() > 0.25 {
            state.secondary_drag_moved = true;
            state.pan += delta / state.safe_zoom();
            state.context_menu = None;
        }
    }

    // Precompute screen rects of all Floor Zones, Sticky Notes, and Racks
    let zone_ids: Vec<ZoneId> = sim.zones.keys().copied().collect();
    let mut zone_rects: HashMap<ZoneId, Rect> = HashMap::with_capacity(zone_ids.len());
    for &zid in &zone_ids {
        let zone = &sim.zones[&zid];
        zone_rects.insert(zid, zone_screen_rect(rect, state, zone));
    }

    let note_ids: Vec<NoteId> = sim.notes.keys().copied().collect();
    let mut note_rects: HashMap<NoteId, Rect> = HashMap::with_capacity(note_ids.len());
    for &nid in &note_ids {
        let note = &sim.notes[&nid];
        note_rects.insert(nid, note_screen_rect(rect, state, note));
    }

    let rack_ids: Vec<RackId> = sim.racks.keys().copied().collect();
    let mut rack_rects: HashMap<RackId, Rect> = HashMap::with_capacity(rack_ids.len());
    for &rid in &rack_ids {
        let rack = &sim.racks[&rid];
        rack_rects.insert(rid, rack_screen_rect(rect, state, rack));
    }

    // Precompute screen rects of all devices (rack-mounted OR floor-standing), RJ45 port anchors, and AC power sockets
    let node_ids: Vec<NodeId> = sim.devices.keys().copied().collect();
    let mut node_rects: Vec<(NodeId, Rect)> = Vec::with_capacity(node_ids.len());
    let mut port_anchors: HashMap<(NodeId, PortId), Pos2> = HashMap::new();
    let mut power_anchors: HashMap<NodeId, Pos2> = HashMap::with_capacity(node_ids.len());

    for &nid in &node_ids {
        let dev = &sim.devices[&nid];
        let dev_rect = device_screen_rect(rect, state, dev, &rack_rects);
        node_rects.push((nid, dev_rect));

        if !dev.kind.is_passive() && (dev.kind.requires_power_input() || dev.kind.can_supply_power())
        {
            power_anchors.insert(nid, power_socket_screen_pos(dev, dev_rect, &rack_rects, state.zoom));
        }

        if dev.rack_mount.is_some() {
            for (idx, p) in dev.ports.iter().enumerate() {
                let anchor = rack_port_screen_pos(dev_rect, idx, dev.ports.len());
                port_anchors.insert((nid, p.id), anchor);
            }
        } else {
            for (idx, p) in dev.ports.iter().enumerate() {
                let anchor = floor_port_screen_pos(dev_rect, idx, dev.ports.len());
                port_anchors.insert((nid, p.id), anchor);
            }
        }
    }

    // Build fast lookup of device screen rects, text-protection obstacles, and non-overlapping wire lanes
    let node_rect_map: HashMap<NodeId, Rect> = node_rects.iter().copied().collect();
    let routing_scene = RoutingScene::build(sim, &rack_rects, &node_rect_map, state.zoom);
    let (data_lanes, device_gutter_slot) = assign_patch_cable_lanes(sim, &rack_rects, &node_rect_map);
    let power_lanes = assign_power_cord_lanes(sim);

    // Precompute routed curves for all patch cables (honoring custom waypoints)
    let mut link_curves: HashMap<LinkId, CablePath> = HashMap::with_capacity(sim.links.len());
    for link in sim.links.values() {
        if let (Some(&pa), Some(&pb)) = (
            port_anchors.get(&(link.node_a, link.port_a)),
            port_anchors.get(&(link.node_b, link.port_b)),
        ) {
            let lane = data_lanes.get(&link.id).copied().unwrap_or(0);
            let sub_a = device_gutter_slot
                .get(&(link.id, link.node_a))
                .copied()
                .unwrap_or(0);
            let sub_b = device_gutter_slot
                .get(&(link.id, link.node_b))
                .copied()
                .unwrap_or(0);
            let curve = compute_patch_cable_path(
                sim,
                link,
                pa,
                pb,
                &rack_rects,
                &node_rect_map,
                &routing_scene,
                lane,
                sub_a,
                sub_b,
                rect,
                state,
            );
            link_curves.insert(link.id, curve);
        }
    }

    // Precompute routed curves for all AC power cords (anchoring CircuitBreaker outputs to exact CB-1..CB-6 lugs!)
    let mut power_curves: HashMap<PowerLinkId, CablePath> =
        HashMap::with_capacity(sim.power_links.len());
    if power_alpha > 0.01 || tool_mode == ToolMode::PowerCord {
        for pl in sim.power_links.values() {
            let pa_opt = if let (Some(src_dev), Some(&src_rect), Some(slot)) = (
                sim.device(pl.source_node),
                node_rect_map.get(&pl.source_node),
                pl.source_circuit,
            ) {
                if src_dev.kind == NodeKind::CircuitBreaker && (1..=6).contains(&slot) {
                    Some(breaker_panel_layout(src_rect, state.zoom).2[(slot - 1) as usize])
                } else {
                    power_anchors.get(&pl.source_node).copied()
                }
            } else {
                power_anchors.get(&pl.source_node).copied()
            };
            if let (Some(pa), Some(&pb)) = (pa_opt, power_anchors.get(&pl.target_node)) {
                let lane = power_lanes.get(&pl.id).copied().unwrap_or(0);
                let curve = compute_power_cord_path(
                    sim,
                    pl,
                    pa,
                    pb,
                    &rack_rects,
                    &node_rect_map,
                    &routing_scene,
                    lane,
                    rect,
                    state,
                );
                power_curves.insert(pl.id, curve);
            }
        }
    }

    // Determine rack snap target if dragging rack-mountable hardware (from palette OR re-racking)
    let active_rack_drag_info: Option<(u8, Option<NodeId>)> = match *dragging_palette {
        Some(item) if item.is_rack_mountable() => item.rack_units().map(|h| (h, None)),
        _ => state
            .dragging_rack_node
            .and_then(|nid| sim.device(nid)?.rack_units().map(|h| (h, Some(nid)))),
    };

    let interact_pos = ui.input(|i| i.pointer.interact_pos()).or(pointer_pos);
    let snap_candidate: Option<(RackId, u8, u8, bool)> =
        active_rack_drag_info.and_then(|(height_u, ignore_node)| {
            let mp = interact_pos?;
            find_rack_slot_under_cursor(sim, &rack_rects, mp, height_u, ignore_node)
        });

    // 4. Handle Palette & Template Drag-and-Drop release
    if state.dragging_template.is_some() && ui.input(|i| i.pointer.any_released()) {
        if let Some(tpl) = state.dragging_template.take() {
            if let Some(mp) = interact_pos {
                if rect.contains(mp) {
                    let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                    outcome.drop_template = Some((tpl, sim_core::Vec2::new(world.x, world.y)));
                }
            }
        }
    }

    if let Some(item) = *dragging_palette {
        if ui.input(|i| i.pointer.any_released()) {
            if let Some(mp) = interact_pos {
                if rect.contains(mp) {
                    match item {
                        PaletteItemKind::Rack(u_slots) => {
                            let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                            let rid =
                                sim.add_rack(None, sim_core::Vec2::new(world.x, world.y), u_slots);
                            state.select_single_rack(rid);
                            outcome.topology_changed = true;
                            state.set_toast(
                                format!("Placed {u_slots}U Server Rack — now drag hardware into its U-slots!"),
                                theme::ACCENT_CYAN,
                                now_secs,
                            );
                        }
                        item if item.is_rack_mountable() => {
                            if let Some((rid, slot_u, _h, valid)) = snap_candidate {
                                if valid {
                                    let add_res = match item {
                                        PaletteItemKind::Server(role) => {
                                            sim.add_server_in_rack(role, rid, slot_u)
                                        }
                                        PaletteItemKind::Device(kind) => {
                                            sim.add_device_in_rack(kind, rid, slot_u)
                                        }
                                        PaletteItemKind::Rack(_) => unreachable!(),
                                    };
                                    match add_res {
                                        Ok(nid) => {
                                            state.select_single_node(nid);
                                            outcome.topology_changed = true;
                                            let rname = sim
                                                .rack(rid)
                                                .map(|r| r.name.clone())
                                                .unwrap_or_else(|| "Rack".into());
                                            state.set_toast(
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
                                        Err(e) => state.set_toast(e, theme::ACCENT_RED, now_secs),
                                    }
                                } else {
                                    state.set_toast(
                                        "That U-slot is occupied or too small for this hardware!",
                                        theme::ACCENT_RED,
                                        now_secs,
                                    );
                                }
                            } else {
                                state.set_toast(
                                    format!(
                                        "{} must be mounted inside a Rack U-slot! Place a Rack first.",
                                        item.display_name()
                                    ),
                                    theme::ACCENT_AMBER,
                                    now_secs,
                                );
                            }
                        }
                        PaletteItemKind::Device(kind) => {
                            let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                            let nid =
                                sim.add_device(kind, sim_core::Vec2::new(world.x, world.y));
                            state.select_single_node(nid);
                            outcome.topology_changed = true;
                        }
                        PaletteItemKind::Server(_) => unreachable!(),
                    }
                }
            }
            *dragging_palette = None;
        }
    }

    // Hit testing (nearest port wins so dense 24-port switches pick the exact jack under cursor)
    let hovered_port: Option<(NodeId, PortId, Pos2)> = pointer_pos.and_then(|mp| {
        let mut best: Option<(NodeId, PortId, Pos2, f32)> = None;
        for (&(nid, pid), &anchor) in &port_anchors {
            let dense = sim.device(nid).is_some_and(|d| d.ports.len() > 8);
            let hit_radius = if dense {
                (7.8 * state.zoom).clamp(5.0, 11.5)
            } else {
                (10.5 * state.zoom).clamp(7.0, 14.5)
            };
            let d = anchor.distance(mp);
            if d <= hit_radius && best.is_none_or(|(_, _, _, bd)| d < bd) {
                best = Some((nid, pid, anchor, d));
            }
        }
        best.map(|(nid, pid, anchor, _)| (nid, pid, anchor))
    });

    let hovered_power_socket: Option<(NodeId, Pos2)> = pointer_pos.and_then(|mp| {
        if !power_interactive {
            return None;
        }
        let hit_radius = (10.0 * state.zoom).clamp(7.0, 14.0);
        for (&nid, &anchor) in &power_anchors {
            if anchor.distance(mp) <= hit_radius {
                return Some((nid, anchor));
            }
        }
        None
    });

    let hovered_node: Option<NodeId> = pointer_pos.and_then(|mp| {
        node_rects
            .iter()
            .rev()
            .find(|(_, r)| r.contains(mp))
            .map(|(nid, _)| *nid)
    });

    // Hover hit-testing for individual CircuitBreaker branch terminal lugs (CB-1..CB-6 right edge)
    let hovered_breaker_lug: Option<(NodeId, u8, Pos2)> = if power_interactive {
        pointer_pos.and_then(|mp| {
            let mut best: Option<(NodeId, u8, Pos2, f32)> = None;
            let hit_r = (10.5 * state.zoom).clamp(8.0, 14.0);
            for (nid, r) in node_rects.iter().rev() {
                if sim.device(*nid).is_some_and(|d| d.kind == NodeKind::CircuitBreaker) {
                    let (_, _, lugs) = breaker_panel_layout(*r, state.zoom);
                    for (idx, &lug_pos) in lugs.iter().enumerate() {
                        let d = mp.distance(lug_pos);
                        if d <= hit_r && best.is_none_or(|(_, _, _, bd)| d < bd) {
                            best = Some((*nid, idx as u8 + 1, lug_pos, d));
                        }
                    }
                }
            }
            best.map(|(nid, slot, p, _)| (nid, slot, p))
        })
    } else {
        None
    };

    // Hover hit-testing for clickable Main Breaker & CB-1..CB-6 switches on CircuitBreaker panels
    let hovered_breaker_toggle: Option<(NodeId, Option<u8>)> = if tool_mode == ToolMode::Select
        && state.zoom >= 0.45
        && hovered_breaker_lug.is_none()
        && hovered_power_socket.is_none()
    {
        pointer_pos.and_then(|mp| {
            let nid = hovered_node?;
            let dev = sim.device(nid)?;
            if dev.kind != NodeKind::CircuitBreaker {
                return None;
            }
            let r = node_rect_map.get(&nid)?;
            let (main_rect, rows, _) = breaker_panel_layout(*r, state.zoom);
            if main_rect.contains(mp) {
                return Some((nid, None));
            }
            for (idx, row_r) in rows.iter().enumerate() {
                if row_r.contains(mp) {
                    return Some((nid, Some(idx as u8 + 1)));
                }
            }
            None
        })
    } else {
        None
    };

    let hovered_rack: Option<RackId> = pointer_pos.and_then(|mp| {
        rack_ids
            .iter()
            .rev()
            .find(|rid| rack_rects.get(rid).is_some_and(|r| r.contains(mp)))
            .copied()
    });

    let hovered_link: Option<(LinkId, usize)> =
        if hovered_port.is_none() && hovered_power_socket.is_none() {
            pointer_pos.and_then(|mp| {
                let mut best: Option<(LinkId, usize, f32)> = None;
                for (&lid, curve) in &link_curves {
                    let Some(link) = sim.links.get(&lid) else {
                        continue;
                    };
                    if cable_alpha_for(link.color) < 0.30 && state.selected_link != Some(lid) {
                        continue;
                    }
                    let (d, seg) = curve.closest_segment(mp);
                    if d < 9.0 && best.is_none_or(|(_, _, bd)| d < bd) {
                        best = Some((lid, seg, d));
                    }
                }
                if let Some((lid, seg, d)) = best {
                    if hovered_node.is_none() || state.selected_link == Some(lid) || d < 5.5 {
                        return Some((lid, seg));
                    }
                }
                None
            })
        } else {
            None
        };

    let hovered_power_link: Option<(PowerLinkId, usize)> = if power_interactive
        && hovered_port.is_none()
        && hovered_power_socket.is_none()
        && hovered_link.is_none()
    {
        pointer_pos.and_then(|mp| {
            let mut best: Option<(PowerLinkId, usize, f32)> = None;
            for (&plid, curve) in &power_curves {
                let (d, seg) = curve.closest_segment(mp);
                if d < 9.5 && best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((plid, seg, d));
                }
            }
            if let Some((plid, seg, d)) = best {
                if hovered_node.is_none() || state.selected_power_link == Some(plid) || d < 5.5 {
                    return Some((plid, seg));
                }
            }
            None
        })
    } else {
        None
    };

    // Hit-test existing waypoint handles & '+' midpoint handles on the currently selected cable or power cord
    let hovered_waypoint: Option<(LinkId, usize)> = state.selected_link.and_then(|lid| {
        let mp = pointer_pos?;
        let link = sim.links.get(&lid)?;
        for (idx, wp) in link.waypoints.iter().enumerate() {
            let sp = state.world_to_screen(rect, Pos2::new(wp.x, wp.y));
            if sp.distance(mp) <= 10.5 {
                return Some((lid, idx));
            }
        }
        None
    });

    let hovered_midpoint: Option<(LinkId, usize)> = if hovered_waypoint.is_none() {
        state.selected_link.and_then(|lid| {
            let mp = pointer_pos?;
            let curve = link_curves.get(&lid)?;
            let seg_count = curve.seg_starts.len();
            for seg_idx in 0..seg_count {
                let mid = curve.segment_midpoint(seg_idx);
                if mid.distance(mp) <= 10.5 {
                    return Some((lid, seg_idx));
                }
            }
            None
        })
    } else {
        None
    };

    let hovered_power_waypoint: Option<(PowerLinkId, usize)> = if power_interactive {
        state.selected_power_link.and_then(|plid| {
            let mp = pointer_pos?;
            let pl = sim.power_links.get(&plid)?;
            for (idx, wp) in pl.waypoints.iter().enumerate() {
                let sp = state.world_to_screen(rect, Pos2::new(wp.x, wp.y));
                if sp.distance(mp) <= 10.5 {
                    return Some((plid, idx));
                }
            }
            None
        })
    } else {
        None
    };

    let hovered_power_midpoint: Option<(PowerLinkId, usize)> =
        if power_interactive && hovered_power_waypoint.is_none() {
            state.selected_power_link.and_then(|plid| {
                let mp = pointer_pos?;
                let curve = power_curves.get(&plid)?;
                for seg_idx in 0..curve.seg_starts.len() {
                    let mid = curve.segment_midpoint(seg_idx);
                    if mid.distance(mp) <= 10.5 {
                        return Some((plid, seg_idx));
                    }
                }
                None
            })
        } else {
            None
        };

    // Hit-test Sticky Notes (rendered above zones/cables) & Floor Zones (rendered behind racks/cables)
    let hovered_note: Option<NoteId> = if hovered_port.is_none()
        && hovered_power_socket.is_none()
        && hovered_breaker_lug.is_none()
        && hovered_waypoint.is_none()
        && hovered_midpoint.is_none()
        && hovered_power_waypoint.is_none()
        && hovered_power_midpoint.is_none()
    {
        pointer_pos.and_then(|mp| {
            note_ids
                .iter()
                .rev()
                .find(|nid| note_rects.get(nid).is_some_and(|r| r.contains(mp)))
                .copied()
        })
    } else {
        None
    };

    let bg_free_for_zone = hovered_note.is_none()
        && hovered_node.is_none()
        && hovered_rack.is_none()
        && hovered_link.is_none()
        && hovered_power_link.is_none()
        && hovered_port.is_none()
        && hovered_power_socket.is_none()
        && hovered_breaker_lug.is_none()
        && hovered_waypoint.is_none()
        && hovered_midpoint.is_none()
        && hovered_power_waypoint.is_none()
        && hovered_power_midpoint.is_none();

    let hovered_zone_resize: Option<ZoneId> = if bg_free_for_zone {
        pointer_pos.and_then(|mp| {
            zone_ids
                .iter()
                .rev()
                .find(|zid| {
                    zone_rects
                        .get(zid)
                        .is_some_and(|r| zone_resize_handle_rect(*r, state.zoom).contains(mp))
                })
                .copied()
        })
    } else {
        None
    };

    let hovered_zone_header: Option<ZoneId> =
        if bg_free_for_zone && hovered_zone_resize.is_none() {
            pointer_pos.and_then(|mp| {
                zone_ids
                    .iter()
                    .rev()
                    .find(|zid| {
                        zone_rects
                            .get(zid)
                            .is_some_and(|r| zone_header_rect(*r, state.zoom).contains(mp))
                    })
                    .copied()
            })
        } else {
            None
        };

    let hovered_zone_body: Option<ZoneId> = if bg_free_for_zone {
        pointer_pos.and_then(|mp| {
            zone_ids
                .iter()
                .rev()
                .find(|zid| zone_rects.get(zid).is_some_and(|r| r.contains(mp)))
                .copied()
        })
    } else {
        None
    };

    // Cursor hint for interactive zone resize / drag handles
    if state.resizing_zone.is_some() || hovered_zone_resize.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    } else if state.dragging_zone.is_some() || state.dragging_note.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if tool_mode == ToolMode::Select
        && (hovered_zone_header.is_some() || hovered_note.is_some())
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }

    // 5. Handle Pointer Interactions
    let popup_open = state.port_picker.is_some();
    if !popup_open && dragging_palette.is_none() && state.dragging_template.is_none() {
        let modifiers = ui.input(|i| i.modifiers);
        let shift_or_cmd = modifiers.shift || modifiers.command;

        // Right-click: delete waypoint handle if directly on one, otherwise open Context Menu
        if response.clicked_by(egui::PointerButton::Secondary) && !state.secondary_drag_moved {
            state.box_select = None;
            if let Some((lid, wp_idx)) = hovered_waypoint {
                state.context_menu = None;
                let removed = if let Some(link) = sim.links.get_mut(&lid) {
                    if wp_idx < link.waypoints.len() {
                        link.waypoints.remove(wp_idx);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if removed {
                    sim.recompute_power_grid(false);
                    outcome.topology_changed = true;
                    state.set_toast("Removed cable bend point", theme::TEXT_SECONDARY, now_secs);
                }
            } else if let Some((plid, wp_idx)) = hovered_power_waypoint {
                state.context_menu = None;
                if let Some(pl) = sim.power_links.get_mut(&plid) {
                    if wp_idx < pl.waypoints.len() {
                        pl.waypoints.remove(wp_idx);
                        outcome.topology_changed = true;
                        state.set_toast(
                            "Removed power cord bend point",
                            theme::TEXT_SECONDARY,
                            now_secs,
                        );
                    }
                }
            } else if let Some(mp) = pointer_pos {
                // If right-clicking an unselected item, select it first (preserving multi-selection if already selected!)
                if let Some(nid) = hovered_note {
                    if state.selected_note != Some(nid) {
                        state.select_single_note(nid);
                    }
                } else if let Some(nid) = hovered_node {
                    if !state.is_node_selected(nid) {
                        state.select_single_node(nid);
                    }
                } else if let Some(rid) = hovered_rack {
                    if !state.is_rack_selected(rid) {
                        state.select_single_rack(rid);
                    }
                } else if let Some((lid, _)) = hovered_link {
                    if state.selected_link != Some(lid) {
                        state.select_single_link(lid);
                    }
                } else if let Some((plid, _)) = hovered_power_link {
                    if state.selected_power_link != Some(plid) {
                        state.select_single_power_link(plid);
                    }
                } else if let Some(zid) = hovered_zone_header.or(hovered_zone_body) {
                    if state.selected_zone != Some(zid) {
                        state.select_single_zone(zid);
                    }
                }
                state.context_menu = Some(CanvasContextMenu {
                    screen_pos: mp,
                    world_pos: state.screen_to_world(rect, mp),
                    target_rack: hovered_rack,
                });
            }
        }

        // Start Drag
        if response.drag_started_by(egui::PointerButton::Primary) {
            state.context_menu = None;
            if let Some(mp) = pointer_pos {
                if let Some((lid, wp_idx)) = hovered_waypoint {
                    state.dragging_cable_waypoint = Some((lid, wp_idx));
                } else if let Some((lid, seg_idx)) = hovered_midpoint {
                    let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                    if let Some(link) = sim.links.get_mut(&lid) {
                        let insert_at = seg_idx.min(link.waypoints.len());
                        link.waypoints
                            .insert(insert_at, sim_core::Vec2::new(world.x, world.y));
                        state.dragging_cable_waypoint = Some((lid, insert_at));
                    }
                } else if let Some((plid, wp_idx)) = hovered_power_waypoint {
                    state.dragging_power_waypoint = Some((plid, wp_idx));
                } else if let Some((plid, seg_idx)) = hovered_power_midpoint {
                    let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                    if let Some(pl) = sim.power_links.get_mut(&plid) {
                        let insert_at = seg_idx.min(pl.waypoints.len());
                        pl.waypoints
                            .insert(insert_at, sim_core::Vec2::new(world.x, world.y));
                        state.dragging_power_waypoint = Some((plid, insert_at));
                    }
                } else if tool_mode == ToolMode::Select
                    && hovered_port.is_none()
                    && hovered_power_socket.is_none()
                    && hovered_breaker_lug.is_none()
                {
                    if let Some(nid) = hovered_note {
                        if let Some(note) = sim.notes.get(&nid) {
                            let world_mouse = state.screen_to_world(rect, mp);
                            let note_pos = note.position;
                            state.select_single_note(nid);
                            state.dragging_note = Some((
                                nid,
                                Vec2::new(note_pos.x - world_mouse.x, note_pos.y - world_mouse.y),
                            ));
                        }
                    } else if let Some((lid, seg_idx)) = hovered_link {
                        let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                        state.select_single_link(lid);
                        if let Some(link) = sim.links.get_mut(&lid) {
                            let insert_at = seg_idx.min(link.waypoints.len());
                            link.waypoints
                                .insert(insert_at, sim_core::Vec2::new(world.x, world.y));
                            state.dragging_cable_waypoint = Some((lid, insert_at));
                        }
                    } else if let Some((plid, seg_idx)) = hovered_power_link {
                        let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                        state.select_single_power_link(plid);
                        if let Some(pl) = sim.power_links.get_mut(&plid) {
                            let insert_at = seg_idx.min(pl.waypoints.len());
                            pl.waypoints
                                .insert(insert_at, sim_core::Vec2::new(world.x, world.y));
                            state.dragging_power_waypoint = Some((plid, insert_at));
                        }
                    } else if let Some(nid) = hovered_node {
                        if let Some(dev) = sim.device(nid) {
                            let is_floor = dev.rack_mount.is_none();
                            let dev_pos = dev.position;
                            if is_floor && state.is_node_selected(nid) && state.is_multi_selection() {
                                let world_mouse = state.screen_to_world(rect, mp);
                                let racks: Vec<RackId> =
                                    state.selected_racks.iter().copied().collect();
                                let floor_nodes: Vec<NodeId> = state
                                    .selected_nodes
                                    .iter()
                                    .copied()
                                    .filter(|id| {
                                        sim.device(*id).is_some_and(|d| d.rack_mount.is_none())
                                    })
                                    .collect();
                                state.dragging_multi = Some(MultiDragState {
                                    last_world: world_mouse,
                                    racks,
                                    floor_nodes,
                                });
                            } else {
                                state.select_single_node(nid);
                                if !is_floor {
                                    state.dragging_rack_node = Some(nid);
                                } else {
                                    let world_mouse = state.screen_to_world(rect, mp);
                                    state.dragging_floor_node = Some((
                                        nid,
                                        Vec2::new(
                                            dev_pos.x - world_mouse.x,
                                            dev_pos.y - world_mouse.y,
                                        ),
                                    ));
                                }
                            }
                        }
                    } else if let Some(rid) = hovered_rack {
                        if state.is_rack_selected(rid) && state.is_multi_selection() {
                            let world_mouse = state.screen_to_world(rect, mp);
                            let racks: Vec<RackId> =
                                state.selected_racks.iter().copied().collect();
                            let floor_nodes: Vec<NodeId> = state
                                .selected_nodes
                                .iter()
                                .copied()
                                .filter(|id| {
                                    sim.device(*id).is_some_and(|d| d.rack_mount.is_none())
                                })
                                .collect();
                            state.dragging_multi = Some(MultiDragState {
                                last_world: world_mouse,
                                racks,
                                floor_nodes,
                            });
                        } else if let Some(rack) = sim.rack(rid) {
                            let world_mouse = state.screen_to_world(rect, mp);
                            let rack_pos = rack.position;
                            state.dragging_rack = Some((
                                rid,
                                Vec2::new(
                                    rack_pos.x - world_mouse.x,
                                    rack_pos.y - world_mouse.y,
                                ),
                            ));
                            state.select_single_rack(rid);
                        }
                    } else if let Some(zid) = hovered_zone_resize {
                        state.select_single_zone(zid);
                        state.resizing_zone = Some(zid);
                    } else if let Some(zid) = hovered_zone_header {
                        if let Some(zone) = sim.zones.get(&zid) {
                            let world_mouse = state.screen_to_world(rect, mp);
                            let zpos = zone.position;
                            state.select_single_zone(zid);
                            state.dragging_zone = Some((
                                zid,
                                Vec2::new(zpos.x - world_mouse.x, zpos.y - world_mouse.y),
                            ));
                        }
                    } else {
                        // Left-drag on empty canvas (or empty zone interior) -> Drag Box Select (Marquee)!
                        state.box_select = Some(BoxSelectState {
                            start_screen: mp,
                            current_screen: mp,
                            additive: modifiers.shift,
                        });
                    }
                }
            }
        }

        // Continue Drag
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(bs) = state.box_select.as_mut() {
                if let Some(mp) = pointer_pos {
                    bs.current_screen = mp;
                }
            } else if state.dragging_multi.is_some() {
                if let Some(mp) = pointer_pos {
                    let world_mouse = state.screen_to_world(rect, mp);
                    if let Some(md) = state.dragging_multi.as_mut() {
                        let raw_delta = world_mouse - md.last_world;
                        let delta = if grid_snap {
                            Vec2::new(
                                (raw_delta.x / GRID_SNAP_STEP).round() * GRID_SNAP_STEP,
                                (raw_delta.y / GRID_SNAP_STEP).round() * GRID_SNAP_STEP,
                            )
                        } else {
                            raw_delta
                        };
                        if delta != Vec2::ZERO {
                            if grid_snap {
                                md.last_world += delta;
                            } else {
                                md.last_world = world_mouse;
                            }
                            let moving_racks = md.racks.clone();
                            let moving_floors = md.floor_nodes.clone();
                            translate_selection_group(sim, &moving_racks, &moving_floors, delta);
                        }
                    }
                }
            } else if let Some((lid, wp_idx)) = state.dragging_cable_waypoint {
                if let Some(mp) = pointer_pos {
                    let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                    if let Some(link) = sim.links.get_mut(&lid) {
                        if let Some(wp) = link.waypoints.get_mut(wp_idx) {
                            wp.x = world.x;
                            wp.y = world.y;
                        }
                    }
                }
            } else if let Some((plid, wp_idx)) = state.dragging_power_waypoint {
                if let Some(mp) = pointer_pos {
                    let world = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                    if let Some(pl) = sim.power_links.get_mut(&plid) {
                        if let Some(wp) = pl.waypoints.get_mut(wp_idx) {
                            wp.x = world.x;
                            wp.y = world.y;
                        }
                    }
                }
            } else if let Some((rid, offset)) = state.dragging_rack {
                if let Some(mp) = pointer_pos {
                    let world_mouse = state.screen_to_world(rect, mp);
                    let new_x = snap_scalar(world_mouse.x + offset.x, grid_snap);
                    let new_y = snap_scalar(world_mouse.y + offset.y, grid_snap);
                    let delta = sim
                        .rack(rid)
                        .map(|r| Vec2::new(new_x - r.position.x, new_y - r.position.y))
                        .unwrap_or(Vec2::ZERO);
                    if delta != Vec2::ZERO {
                        translate_selection_group(sim, &[rid], &[], delta);
                    }
                }
            } else if let Some((nid, offset)) = state.dragging_floor_node {
                if let Some(mp) = pointer_pos {
                    let world_mouse = state.screen_to_world(rect, mp);
                    if let Some(dev) = sim.device_mut(nid) {
                        dev.position.x = snap_scalar(world_mouse.x + offset.x, grid_snap);
                        dev.position.y = snap_scalar(world_mouse.y + offset.y, grid_snap);
                    }
                }
            } else if let Some((zid, offset)) = state.dragging_zone {
                if let Some(mp) = pointer_pos {
                    let world_mouse = state.screen_to_world(rect, mp);
                    if let Some(zone) = sim.zones.get_mut(&zid) {
                        zone.position.x = snap_scalar(world_mouse.x + offset.x, grid_snap);
                        zone.position.y = snap_scalar(world_mouse.y + offset.y, grid_snap);
                    }
                }
            } else if let Some(zid) = state.resizing_zone {
                if let Some(mp) = pointer_pos {
                    let br = snap_world_pos(state.screen_to_world(rect, mp), grid_snap);
                    if let Some(zone) = sim.zones.get_mut(&zid) {
                        let top_left_x = zone.position.x - zone.size.x * 0.5;
                        let top_left_y = zone.position.y - zone.size.y * 0.5;
                        let new_w = (br.x - top_left_x).max(ZONE_MIN_W);
                        let new_h = (br.y - top_left_y).max(ZONE_MIN_H);
                        zone.size.x = new_w;
                        zone.size.y = new_h;
                        zone.position.x = top_left_x + new_w * 0.5;
                        zone.position.y = top_left_y + new_h * 0.5;
                    }
                }
            } else if let Some((nid, offset)) = state.dragging_note {
                if let Some(mp) = pointer_pos {
                    let world_mouse = state.screen_to_world(rect, mp);
                    if let Some(note) = sim.notes.get_mut(&nid) {
                        note.position.x = snap_scalar(world_mouse.x + offset.x, grid_snap);
                        note.position.y = snap_scalar(world_mouse.y + offset.y, grid_snap);
                    }
                }
            }
        }

        // Drop dragged items / finalize Drag Box Select
        if response.drag_stopped() {
            if let Some(bs) = state.box_select.take() {
                let sel_rect = Rect::from_two_pos(bs.start_screen, bs.current_screen);
                if sel_rect.width() > 3.0 || sel_rect.height() > 3.0 {
                    if !bs.additive {
                        state.clear_selection();
                    }
                    let (hit_racks, hit_nodes) = compute_box_selection(
                        sim,
                        sel_rect,
                        &rack_rects,
                        &node_rects,
                        state.zoom,
                    );
                    for rid in hit_racks {
                        state.selected_racks.insert(rid);
                    }
                    for nid in hit_nodes {
                        state.selected_nodes.insert(nid);
                    }
                    // Ensure no mounted node stays redundantly selected if its parent rack is also selected
                    let sel_racks_copy = state.selected_racks.clone();
                    state.selected_nodes.retain(|nid| {
                        sim.device(*nid)
                            .and_then(|d| d.rack_mount)
                            .is_none_or(|m| !sel_racks_copy.contains(&m.rack_id))
                    });
                    state.sync_primary_from_sets();
                }
            }
            let moved_anything = state.dragging_multi.is_some()
                || state.dragging_cable_waypoint.is_some()
                || state.dragging_power_waypoint.is_some()
                || state.dragging_rack.is_some()
                || state.dragging_floor_node.is_some()
                || state.dragging_rack_node.is_some();
            let moved_annotation = state.dragging_zone.is_some()
                || state.resizing_zone.is_some()
                || state.dragging_note.is_some();
            state.dragging_multi = None;
            state.dragging_cable_waypoint = None;
            state.dragging_power_waypoint = None;
            state.dragging_zone = None;
            state.resizing_zone = None;
            state.dragging_note = None;
            if let Some(nid) = state.dragging_rack_node.take() {
                if let Some((rid, slot_u, _h, valid)) = snap_candidate {
                    if valid {
                        if let Err(e) = sim.move_device_to_rack_slot(nid, rid, slot_u) {
                            state.set_toast(e, theme::ACCENT_RED, now_secs);
                        } else {
                            outcome.topology_changed = true;
                        }
                    } else {
                        state.set_toast(
                            "Target U-slot is occupied or does not fit",
                            theme::ACCENT_RED,
                            now_secs,
                        );
                    }
                } else {
                    state.set_toast(
                        "Rack hardware stays inside a rack — drop onto an open U-slot to move",
                        theme::ACCENT_AMBER,
                        now_secs,
                    );
                }
            }
            state.dragging_rack = None;
            state.dragging_floor_node = None;
            if moved_anything {
                sim.recompute_power_grid(false);
                outcome.topology_changed = true;
            }
            if moved_annotation {
                outcome.topology_changed = true;
            }
        }

        // Left Click
        if response.clicked_by(egui::PointerButton::Primary) {
            if state.context_menu.is_some() {
                state.context_menu = None;
            } else {
                match tool_mode {
                    ToolMode::Select => {
                        if let Some((nid, slot, _)) = hovered_breaker_lug {
                            if handle_power_click_with_circuit(sim, state, nid, Some(slot), now_secs)
                            {
                                outcome.topology_changed = true;
                            }
                        } else if let Some((nid, _)) = hovered_power_socket {
                            if handle_power_click_with_circuit(sim, state, nid, None, now_secs) {
                                outcome.topology_changed = true;
                            }
                        } else if let Some((nid, slot_opt)) = hovered_breaker_toggle {
                            let msg = match slot_opt {
                                None => sim.toggle_main_breaker(nid),
                                Some(slot) => sim.toggle_breaker_circuit(nid, slot),
                            };
                            if let Some(m) = msg {
                                let col = if m.contains("OFF") {
                                    theme::ACCENT_AMBER
                                } else {
                                    theme::ACCENT_GREEN
                                };
                                state.set_toast(m, col, now_secs);
                                outcome.topology_changed = true;
                            }
                            state.select_single_node(nid);
                            state.cable_from = None;
                            state.power_from = None;
                            state.power_from_circuit = None;
                        } else if let Some((nid, pid, _)) = hovered_port {
                            if handle_port_click(sim, state, nid, pid, active_cable_color, now_secs)
                            {
                                outcome.topology_changed = true;
                            }
                        } else if let Some(nid) = hovered_note {
                            state.select_single_note(nid);
                            state.cable_from = None;
                            state.power_from = None;
                            state.power_from_circuit = None;
                        } else if let Some((lid, _)) = hovered_link {
                            state.select_single_link(lid);
                            state.cable_from = None;
                            state.power_from = None;
                            state.power_from_circuit = None;
                        } else if let Some((plid, _)) = hovered_power_link {
                            state.select_single_power_link(plid);
                            state.cable_from = None;
                            state.power_from = None;
                            state.power_from_circuit = None;
                        } else if let Some(nid) = hovered_node {
                            if shift_or_cmd {
                                state.toggle_node_in_selection(nid);
                            } else {
                                state.select_single_node(nid);
                            }
                            state.cable_from = None;
                            state.power_from = None;
                            state.power_from_circuit = None;
                        } else if let Some(rid) = hovered_rack {
                            if shift_or_cmd {
                                state.toggle_rack_in_selection(rid);
                            } else {
                                state.select_single_rack(rid);
                            }
                            state.cable_from = None;
                            state.power_from = None;
                            state.power_from_circuit = None;
                        } else if let Some(zid) =
                            hovered_zone_header.or(hovered_zone_resize).or(hovered_zone_body)
                        {
                            state.select_single_zone(zid);
                            state.cable_from = None;
                            state.power_from = None;
                            state.power_from_circuit = None;
                        } else {
                            state.clear_selection();
                            state.cable_from = None;
                            state.power_from = None;
                            state.power_from_circuit = None;
                        }
                    }
                    ToolMode::PatchCable => {
                        if let Some((nid, pid, _)) = hovered_port {
                            if handle_port_click(sim, state, nid, pid, active_cable_color, now_secs)
                            {
                                outcome.topology_changed = true;
                            }
                        } else if let Some(nid) = hovered_node {
                            if let Some(dev) = sim.device(nid) {
                                if dev.ports.is_empty() {
                                    state.set_toast(
                                        format!("{} has no network ports", dev.name),
                                        theme::TEXT_SECONDARY,
                                        now_secs,
                                    );
                                } else if let Some(mp) = pointer_pos {
                                    state.port_picker = Some(PortPickerPopup {
                                        node_id: nid,
                                        screen_pos: mp,
                                    });
                                }
                            }
                        } else if let Some((lid, _)) = hovered_link {
                            state.select_single_link(lid);
                        } else {
                            state.cable_from = None;
                        }
                    }
                    ToolMode::PowerCord => {
                        if let Some((nid, slot, _)) = hovered_breaker_lug {
                            if handle_power_click_with_circuit(sim, state, nid, Some(slot), now_secs)
                            {
                                outcome.topology_changed = true;
                            }
                        } else if let Some((nid, _)) = hovered_power_socket {
                            if handle_power_click_with_circuit(sim, state, nid, None, now_secs) {
                                outcome.topology_changed = true;
                            }
                        } else if let Some(nid) = hovered_node {
                            if handle_power_click_with_circuit(sim, state, nid, None, now_secs) {
                                outcome.topology_changed = true;
                            }
                        } else if let Some((plid, _)) = hovered_power_link {
                            state.select_single_power_link(plid);
                        } else {
                            state.power_from = None;
                            state.power_from_circuit = None;
                        }
                    }
                    ToolMode::Ping => {
                        if let Some(nid) = hovered_node {
                            if let Some(src_id) = state.ping_source {
                                if src_id == nid {
                                    state.ping_source = None;
                                } else {
                                    let src_name = sim
                                        .device(src_id)
                                        .map(|d| d.name.clone())
                                        .unwrap_or_default();
                                    let dst_name = sim
                                        .device(nid)
                                        .map(|d| d.name.clone())
                                        .unwrap_or_default();
                                    match sim.send_ping_between_nodes(src_id, nid) {
                                        Ok(()) => {
                                            state.set_toast(
                                                format!("Ping dispatched: {src_name} -> {dst_name}"),
                                                theme::ACCENT_CYAN,
                                                now_secs,
                                            );
                                            outcome.triggered_ping = true;
                                        }
                                        Err(err) => {
                                            state.set_toast(err, theme::ACCENT_RED, now_secs);
                                            outcome.triggered_ping = true;
                                        }
                                    }
                                    state.ping_source = None;
                                }
                            } else if sim
                                .device(nid)
                                .is_some_and(|d| d.kind.is_layer2_switch())
                            {
                                state.set_toast(
                                    "Switches are Layer 2 only — pick an IP host or router as Ping source",
                                    theme::ACCENT_AMBER,
                                    now_secs,
                                );
                            } else {
                                state.ping_source = Some(nid);
                                state.select_single_node(nid);
                            }
                        } else {
                            state.ping_source = None;
                        }
                    }
                }
            }
        }
    }

    // 5.8. Draw Floor Zones FIRST (right after background grid, BEFORE racks & cables)
    for &zid in &zone_ids {
        let Some(zone) = sim.zones.get(&zid) else {
            continue;
        };
        let z_rect = zone_screen_rect(rect, state, zone);
        let is_selected = state.selected_zone == Some(zid);
        let is_hovered = hovered_zone_body == Some(zid)
            || hovered_zone_header == Some(zid)
            || hovered_zone_resize == Some(zid);
        let is_header_hot =
            hovered_zone_header == Some(zid) || state.dragging_zone.is_some_and(|(id, _)| id == zid);
        let is_resize_hot = hovered_zone_resize == Some(zid) || state.resizing_zone == Some(zid);
        draw_floor_zone(
            &painter,
            z_rect,
            zone,
            state.zoom,
            is_selected,
            is_hovered,
            is_header_hot,
            is_resize_hot,
        );
    }

    // 6. Draw 19-inch Rack Cabinets (always 100% readable)
    let is_dragging_rack_hw = active_rack_drag_info.is_some();
    for &rid in &rack_ids {
        let rack = &sim.racks[&rid];
        let r_rect = rack_rects[&rid];
        let is_selected = state.is_rack_selected(rid);
        let is_hovered = hovered_rack == Some(rid) && hovered_node.is_none();
        let snap_for_rack = snap_candidate
            .filter(|(sr, _, _, _)| *sr == rid)
            .map(|(_, u, h, valid)| (u, h, valid));

        draw_rack_cabinet(
            &painter,
            r_rect,
            rack,
            state.zoom,
            is_selected,
            is_hovered,
            is_dragging_rack_hw,
            snap_for_rack,
        );
    }

    // 7. Draw Expanding Visual Ripples (Delivery / ARP Resolved / OSPF Convergence)
    for ripple in &sim.visual_ripples {
        let Some(&r) = node_rect_map.get(&ripple.node_id) else {
            continue;
        };
        let age = sim.current_tick.saturating_sub(ripple.tick) as f32 + sub_tick_alpha;
        let t = (age / 38.0).clamp(0.0, 1.0);
        let alpha = ((1.0 - t) * 200.0) as u8;
        if alpha == 0 {
            continue;
        }
        let col = theme::packet_color(ripple.visual);
        let radius = (r.height() * 0.55) + t * 44.0 * state.zoom;
        painter.circle_stroke(
            r.center(),
            radius,
            Stroke::new(
                2.2_f32 * (1.0 - t * 0.5),
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha),
            ),
        );
        if ripple.visual == PacketVisualKind::Ospf {
            // Extra crisp expanding emerald ring so OSPF convergence stands out unmistakably
            let outer_radius = radius + (10.0 + t * 18.0) * state.zoom;
            let outer_alpha = ((1.0 - t) * 165.0) as u8;
            painter.circle_stroke(
                r.center(),
                outer_radius,
                Stroke::new(
                    1.6_f32 * (1.0 - t * 0.4),
                    Color32::from_rgba_unmultiplied(
                        theme::ACCENT_EMERALD.r(),
                        theme::ACCENT_EMERALD.g(),
                        theme::ACCENT_EMERALD.b(),
                        outer_alpha,
                    ),
                ),
            );
            let inner_glow = ((1.0 - t) * 32.0) as u8;
            painter.circle_filled(
                r.center(),
                radius * 0.92,
                Color32::from_rgba_unmultiplied(
                    theme::ACCENT_EMERALD.r(),
                    theme::ACCENT_EMERALD.g(),
                    theme::ACCENT_EMERALD.b(),
                    inner_glow,
                ),
            );
        }
    }

    // 8. Draw Devices (always 100% readable — wire opacity sliders only control wires!)
    for (nid, r) in &node_rects {
        let dev = &sim.devices[nid];
        let is_selected = state.is_node_selected(*nid);
        let is_hovered = hovered_node == Some(*nid);
        let is_ping_src = state.ping_source == Some(*nid);
        let is_being_reracked = state.dragging_rack_node == Some(*nid);
        let h_port = hovered_port
            .filter(|(hn, _, _)| *hn == *nid)
            .map(|(_, p, _)| p);
        let c_port = state
            .cable_from
            .filter(|(cn, _)| *cn == *nid)
            .map(|(_, p)| p);

        let outlets_used = if dev.kind.can_supply_power() {
            sim.power_outlets_used(*nid)
        } else {
            0
        };
        let ats_feeds = if dev.kind == NodeKind::Ats {
            let mut feeds = sim
                .power_links
                .values()
                .filter(|pl| pl.target_node == *nid)
                .map(|pl| sim.power_link_is_live(pl.id));
            (feeds.next(), feeds.next())
        } else {
            (None, None)
        };
        if dev.rack_mount.is_some() {
            draw_rack_mounted_device(
                &painter,
                *r,
                dev,
                outlets_used,
                ats_feeds,
                state.zoom,
                sim.current_tick,
                now_secs,
                is_selected,
                is_hovered,
                is_ping_src,
                is_being_reracked,
                h_port,
                c_port,
            );
        } else if dev.kind == NodeKind::CircuitBreaker {
            let h_toggle = hovered_breaker_toggle
                .filter(|(hn, _)| *hn == *nid)
                .map(|(_, s)| s);
            let h_lug = hovered_breaker_lug
                .filter(|(hn, _, _)| *hn == *nid)
                .map(|(_, s, _)| s);
            let src_lug = if state.power_from == Some(*nid) {
                state.power_from_circuit
            } else {
                None
            };
            draw_breaker_panel_cabinet(
                &painter,
                *r,
                sim,
                dev,
                outlets_used,
                state.zoom,
                is_selected,
                is_hovered,
                h_toggle,
                h_lug,
                src_lug,
                if tool_mode == ToolMode::PowerCord { 1.0 } else { power_alpha },
            );
        } else {
            draw_floor_device_card(
                &painter,
                *r,
                dev,
                outlets_used,
                state.zoom,
                sim.current_tick,
                now_secs,
                is_selected,
                is_hovered,
                is_ping_src,
                h_port,
                c_port,
            );
        }
    }

    if state.ping_source.is_some_and(|nid| node_rect_map.contains_key(&nid)) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }

    // 8.2. Draw AC Power Socket handles on devices (controlled exclusively by the Power layer!)
    if power_alpha > 0.01 || tool_mode == ToolMode::PowerCord {
        let sock_alpha = if tool_mode == ToolMode::PowerCord {
            1.0
        } else {
            power_alpha
        };
        for (nid, _) in &node_rects {
            let dev = &sim.devices[nid];
            if let Some(&pwr_pos) = power_anchors.get(nid) {
                let is_pwr_hot = hovered_power_socket.is_some_and(|(hn, _)| hn == *nid);
                let is_pwr_src = state.power_from == Some(*nid);
                let sock_r = (4.6 * state.zoom).clamp(3.2, 6.8);
                let sock_col = if dev.power.tripped {
                    theme::ACCENT_RED
                } else if dev.power.on_battery {
                    theme::ACCENT_POWER_BATTERY
                } else if dev.is_powered() {
                    theme::ACCENT_POWER_LIVE
                } else {
                    theme::ACCENT_POWER_DEAD
                };
                if is_pwr_hot || is_pwr_src {
                    painter.circle_filled(
                        pwr_pos,
                        sock_r * 2.0,
                        Color32::from_rgba_unmultiplied(250, 204, 21, 80),
                    );
                }
                painter.circle_filled(
                    pwr_pos,
                    sock_r + 1.3,
                    fade_color(theme::BG_CANVAS, sock_alpha),
                );
                painter.circle_filled(pwr_pos, sock_r, fade_color(sock_col, sock_alpha));
                if is_pwr_hot || is_pwr_src {
                    painter.circle_stroke(pwr_pos, sock_r + 2.0, Stroke::new(1.5_f32, Color32::WHITE));
                }
            }
        }
    }

    // 8.5. Draw AC Power Cords (routed down left power-bus rail, with layer opacity!)
    if power_alpha > 0.01 || tool_mode == ToolMode::PowerCord {
        let p_alpha = if tool_mode == ToolMode::PowerCord {
            1.0
        } else {
            power_alpha
        };
        for pl in sim.power_links.values() {
            let Some(curve) = power_curves.get(&pl.id) else {
                continue;
            };
            let is_selected = state.selected_power_link == Some(pl.id);
            let is_hovered = hovered_power_link.is_some_and(|(id, _)| id == pl.id);
            let eff_alpha = if is_selected { 1.0 } else { p_alpha };
            let live = sim.power_link_is_live(pl.id);
            let on_bat = sim
                .device(pl.source_node)
                .is_some_and(|d| d.power.on_battery);
            let branch_tripped = sim
                .device(pl.source_node)
                .filter(|d| d.kind == NodeKind::CircuitBreaker)
                .and_then(|d| {
                    let s = pl.source_circuit?;
                    d.power.circuits.iter().find(|c| c.slot == s)
                })
                .is_some_and(|c| c.tripped);

            let core_col = if is_selected {
                Color32::WHITE
            } else if branch_tripped {
                theme::ACCENT_RED
            } else if !live {
                theme::ACCENT_POWER_DEAD
            } else if on_bat {
                theme::ACCENT_POWER_BATTERY
            } else {
                theme::ACCENT_POWER_LIVE
            };

            let outer_w: f32 = if is_selected { 5.6 } else if is_hovered { 5.0 } else { 4.2 };
            let inner_w: f32 = if is_selected { 2.4 } else { 1.6 };

            // Heavy black/charcoal AC insulation jacket + glowing live electrical core
            curve.draw(
                &painter,
                fade_stroke(Stroke::new(outer_w, Color32::from_rgb(16, 20, 28)), eff_alpha),
                Vec2::ZERO,
            );
            if live || is_selected {
                let glow_alpha = if is_selected {
                    85
                } else {
                    (((now_secs * 3.5).sin() * 0.5 + 0.5) * 45.0 + 25.0) as u8
                };
                curve.draw(
                    &painter,
                    fade_stroke(
                        Stroke::new(
                            outer_w + 3.0,
                            Color32::from_rgba_unmultiplied(
                                core_col.r(),
                                core_col.g(),
                                core_col.b(),
                                glow_alpha,
                            ),
                        ),
                        eff_alpha,
                    ),
                    Vec2::ZERO,
                );
            }
            curve.draw(&painter, fade_stroke(Stroke::new(inner_w, core_col), eff_alpha), Vec2::ZERO);

            // Draggable bend handles when a Power Cord is selected
            if is_selected && power_interactive {
                for seg_idx in 0..curve.seg_starts.len() {
                    let mid = curve.segment_midpoint(seg_idx);
                    let is_mid_hot = hovered_power_midpoint == Some((pl.id, seg_idx));
                    let r = if is_mid_hot { 7.5 } else { 6.0 };
                    painter.circle_filled(
                        mid,
                        r,
                        Color32::from_rgba_unmultiplied(17, 24, 39, 230),
                    );
                    painter.circle_stroke(
                        mid,
                        r,
                        Stroke::new(
                            1.4_f32,
                            if is_mid_hot { Color32::WHITE } else { theme::ACCENT_POWER_LIVE },
                        ),
                    );
                    painter.text(
                        mid,
                        Align2::CENTER_CENTER,
                        "+",
                        FontId::monospace(10.5),
                        if is_mid_hot { Color32::WHITE } else { theme::ACCENT_POWER_LIVE },
                    );
                }
                for (wp_idx, wp) in pl.waypoints.iter().enumerate() {
                    let sp = state.world_to_screen(rect, Pos2::new(wp.x, wp.y));
                    let is_hot = hovered_power_waypoint == Some((pl.id, wp_idx))
                        || state.dragging_power_waypoint == Some((pl.id, wp_idx));
                    let r = if is_hot { 7.5 } else { 5.8 };
                    painter.circle_filled(sp, r, theme::ACCENT_POWER_LIVE);
                    painter.circle_stroke(sp, r, Stroke::new(2.0_f32, Color32::WHITE));
                }
            }

            if is_selected || is_hovered {
                let sname = sim
                    .device(pl.source_node)
                    .map(|d| d.name.as_str())
                    .unwrap_or("?");
                let dname = sim
                    .device(pl.target_node)
                    .map(|d| d.name.as_str())
                    .unwrap_or("?");
                let w = if live {
                    sim.device(pl.target_node)
                        .map(|d| d.power.current_load_watts)
                        .unwrap_or(0)
                } else {
                    0
                };
                let cb_tag = sim
                    .device(pl.source_node)
                    .filter(|d| d.kind == NodeKind::CircuitBreaker)
                    .and_then(|d| {
                        let s = pl.source_circuit?;
                        d.power.circuits.iter().find(|c| c.slot == s).map(|c| {
                            if c.tripped {
                                format!(" [{} TRIP]", c.label)
                            } else if !c.enabled {
                                format!(" [{} OFF]", c.label)
                            } else {
                                format!(" [{}]", c.label)
                            }
                        })
                    })
                    .unwrap_or_default();
                draw_pill_label(
                    &painter,
                    curve.eval(0.5),
                    &format!("AC {sname}{cb_tag} -> {dname} ({w}W)"),
                    core_col,
                );
            }
        }
    }

    // 9. Draw Colored Patch Cables ON TOP of faceplates (per-color wire opacity!)
    let mut has_saturated_link = false;
    for link in sim.links.values() {
        let Some(curve) = link_curves.get(&link.id) else {
            continue;
        };
        let is_selected = state.selected_link == Some(link.id);
        let is_hovered = hovered_link.is_some_and(|(lid, _)| lid == link.id);
        let color_alpha = cable_alpha_for(link.color);
        let eff_alpha = if is_selected { 1.0 } else { color_alpha };
        if eff_alpha <= 0.01 {
            continue;
        }
        let has_traffic = sim.in_flight.iter().any(|f| f.link_id == link.id);
        let health = sim.link_health(link.id);
        let poe_issue = sim.link_poe_issue(link.id);
        let spec = link.color.spec();
        let is_link_saturated =
            link.up && health.is_ok() && link.utilization_pct >= 90.0 && link.saturated_drops > 0;
        if is_link_saturated {
            has_saturated_link = true;
        }

        let jacket = theme::cable_color(link.color);
        let fault_cable = !health.is_ok();
        let base_color = if !link.up {
            Color32::from_rgb(120, 48, 56)
        } else if fault_cable {
            Color32::from_rgb(239, 68, 68)
        } else if is_selected {
            Color32::WHITE
        } else if is_hovered {
            Color32::from_rgb(
                jacket.r().saturating_add(45),
                jacket.g().saturating_add(45),
                jacket.b().saturating_add(45),
            )
        } else {
            Color32::from_rgba_unmultiplied(jacket.r(), jacket.g(), jacket.b(), 215)
        };

        // Distinct physical gauge per wire type (25G DAC thickest, Cat5e Mgmt slender, Fiber glowing core)
        let type_width_delta: f32 = match link.color {
            CableColor::Violet => 0.85,
            CableColor::Yellow | CableColor::Red => 0.35,
            CableColor::Orange => 0.25,
            CableColor::Cyan => 0.0,
            CableColor::Green => -0.35,
        };
        let width: f32 = (if is_selected {
            3.6
        } else if is_hovered || has_traffic {
            3.0
        } else {
            2.3
        } + type_width_delta)
            .max(1.5);

        curve.draw(
            &painter,
            fade_stroke(
                Stroke::new(width + 2.0, Color32::from_rgba_unmultiplied(0, 0, 0, 110)),
                eff_alpha,
            ),
            Vec2::new(0.0, 2.5),
        );

        if is_link_saturated {
            let sat_pulse = 0.5_f32 + 0.5_f32 * (now_secs * 6.0).sin() as f32;
            let sat_r = 251_u8.saturating_sub((12.0 * sat_pulse) as u8);
            let sat_g = 191_u8.saturating_sub((123.0 * sat_pulse) as u8);
            let sat_b = 36_u8.saturating_add((32.0 * sat_pulse) as u8);
            let sat_col = Color32::from_rgba_unmultiplied(
                sat_r,
                sat_g,
                sat_b,
                (55.0 + 75.0 * sat_pulse) as u8,
            );
            curve.draw(
                &painter,
                fade_stroke(
                    Stroke::new(width + 5.5_f32 + 2.0_f32 * sat_pulse, sat_col),
                    eff_alpha,
                ),
                Vec2::ZERO,
            );
        }

        if is_selected || has_traffic || fault_cable {
            let glow_col = if fault_cable {
                theme::ACCENT_RED
            } else {
                jacket
            };
            curve.draw(
                &painter,
                fade_stroke(
                    Stroke::new(
                        width + 4.5,
                        Color32::from_rgba_unmultiplied(glow_col.r(), glow_col.g(), glow_col.b(), 60),
                    ),
                    eff_alpha,
                ),
                Vec2::ZERO,
            );
        }
        curve.draw(
            &painter,
            fade_stroke(Stroke::new(width, base_color), eff_alpha),
            Vec2::ZERO,
        );
        // Optical Fiber luminous glass core highlight
        if spec.is_optical && health.is_ok() {
            curve.draw(
                &painter,
                fade_stroke(
                    Stroke::new(
                        (width * 0.36).max(0.8),
                        Color32::from_rgba_unmultiplied(255, 247, 237, 210),
                    ),
                    eff_alpha,
                ),
                Vec2::ZERO,
            );
        }

        let boot_r = (3.6 * state.zoom).clamp(2.5, 5.2);
        let boot_col = if health.is_ok() {
            jacket
        } else {
            theme::ACCENT_RED
        };
        let start_pt = curve.start();
        let end_pt = curve.end();
        painter.circle_filled(start_pt, boot_r + 1.0, fade_color(theme::BG_CANVAS, eff_alpha));
        painter.circle_filled(start_pt, boot_r, fade_color(boot_col, eff_alpha));
        painter.circle_filled(end_pt, boot_r + 1.0, fade_color(theme::BG_CANVAS, eff_alpha));
        painter.circle_filled(end_pt, boot_r, fade_color(boot_col, eff_alpha));

        if is_selected {
            for seg_idx in 0..curve.seg_starts.len() {
                let mid = curve.segment_midpoint(seg_idx);
                let is_mid_hot = hovered_midpoint == Some((link.id, seg_idx));
                let r = if is_mid_hot { 7.5 } else { 6.0 };
                painter.circle_filled(
                    mid,
                    r,
                    Color32::from_rgba_unmultiplied(17, 24, 39, if is_mid_hot { 245 } else { 190 }),
                );
                painter.circle_stroke(
                    mid,
                    r,
                    Stroke::new(
                        1.4_f32,
                        if is_mid_hot { Color32::WHITE } else { jacket },
                    ),
                );
                painter.text(
                    mid,
                    Align2::CENTER_CENTER,
                    "+",
                    FontId::monospace(10.5),
                    if is_mid_hot { Color32::WHITE } else { jacket },
                );
            }

            for (wp_idx, wp) in link.waypoints.iter().enumerate() {
                let sp = state.world_to_screen(rect, Pos2::new(wp.x, wp.y));
                let is_hot = hovered_waypoint == Some((link.id, wp_idx))
                    || state.dragging_cable_waypoint == Some((link.id, wp_idx));
                let r = if is_hot { 7.5 } else { 5.8 };
                painter.circle_filled(
                    sp,
                    r + 3.0,
                    Color32::from_rgba_unmultiplied(jacket.r(), jacket.g(), jacket.b(), 65),
                );
                painter.circle_filled(sp, r, jacket);
                painter.circle_stroke(sp, r, Stroke::new(2.0_f32, Color32::WHITE));
            }
        }

        if !link.up {
            let mid = curve.eval(0.5);
            painter.circle_filled(mid, 8.0, fade_color(theme::BG_CANVAS, eff_alpha));
            painter.circle_stroke(
                mid,
                8.0,
                fade_stroke(Stroke::new(1.5_f32, theme::ACCENT_RED), eff_alpha),
            );
            painter.text(
                mid,
                Align2::CENTER_CENTER,
                "×",
                FontId::proportional(12.0),
                fade_color(theme::ACCENT_RED, eff_alpha),
            );
        } else if !health.is_ok() {
            let mid = curve.eval(0.5);
            painter.circle_filled(mid, 8.5, fade_color(theme::BG_CANVAS, eff_alpha));
            painter.circle_stroke(
                mid,
                8.5,
                fade_stroke(Stroke::new(1.6_f32, theme::ACCENT_RED), eff_alpha),
            );
            painter.text(
                mid,
                Align2::CENTER_CENTER,
                "!",
                FontId::proportional(11.5),
                fade_color(theme::ACCENT_RED, eff_alpha),
            );
        } else if poe_issue.is_some() && !is_selected && !is_hovered {
            let mid = curve.eval(0.5);
            painter.circle_filled(mid, 8.0, fade_color(theme::BG_CANVAS, eff_alpha));
            painter.circle_stroke(
                mid,
                8.0,
                fade_stroke(Stroke::new(1.5_f32, theme::ACCENT_AMBER), eff_alpha),
            );
            let bolt = fade_stroke(Stroke::new(1.5_f32, theme::ACCENT_AMBER), eff_alpha);
            painter.line_segment([mid + Vec2::new(1.2, -4.4), mid + Vec2::new(-2.0, 0.3)], bolt);
            painter.line_segment([mid + Vec2::new(-2.0, 0.3), mid + Vec2::new(2.0, 0.3)], bolt);
            painter.line_segment([mid + Vec2::new(2.0, 0.3), mid + Vec2::new(-1.2, 4.4)], bolt);
        }

        if is_selected || is_hovered {
            let p_a_name = sim
                .device(link.node_a)
                .and_then(|d| d.port(link.port_a).map(|p| format!("{}:{}", d.name, p.name)))
                .unwrap_or_default();
            let p_b_name = sim
                .device(link.node_b)
                .and_then(|d| d.port(link.port_b).map(|p| format!("{}:{}", d.name, p.name)))
                .unwrap_or_default();
            draw_pill_label(&painter, curve.eval(0.16), &p_a_name, jacket);
            draw_pill_label(&painter, curve.eval(0.84), &p_b_name, jacket);
            let run_m = link.color.format_run_meters(sim.link_length_px(link.id));
            if let Some(badge) = health.short_badge() {
                draw_pill_label(
                    &painter,
                    curve.eval(0.5),
                    &format!("! {badge} ({run_m})"),
                    theme::ACCENT_RED,
                );
            } else if poe_issue.is_some() {
                let tag = if spec.poe_max_watts == 0 {
                    format!("! NO PoE ({})", link.color.short_type())
                } else {
                    format!("! PoE > {}W MAX", spec.poe_max_watts)
                };
                draw_pill_label(&painter, curve.eval(0.5), &tag, theme::ACCENT_AMBER);
            } else if let Some((_, _, poe_w)) = sim.link_poe_watts(link.id) {
                let (throughput, is_sat) = format_link_throughput(link);
                let label = if is_sat {
                    format!("{throughput} \u{2022} PoE {poe_w}W")
                } else {
                    format!("{throughput} \u{2022} {}t \u{2022} PoE {poe_w}W", link.latency_ticks)
                };
                let border = if is_sat && link.saturated_drops > 0 {
                    theme::ACCENT_RED
                } else if is_sat {
                    theme::ACCENT_AMBER
                } else {
                    theme::ACCENT_POWER_LIVE
                };
                draw_pill_label(&painter, curve.eval(0.5), &label, border);
            } else {
                let (throughput, is_sat) = format_link_throughput(link);
                let label = if is_sat {
                    format!("{} \u{2022} {throughput}", link.color.short_type())
                } else {
                    format!(
                        "{} \u{2022} {throughput} \u{2022} {}t \u{2022} {run_m}",
                        link.color.short_type(),
                        link.latency_ticks
                    )
                };
                let border = if is_sat && link.saturated_drops > 0 {
                    theme::ACCENT_RED
                } else if is_sat {
                    theme::ACCENT_AMBER
                } else {
                    jacket
                };
                draw_pill_label(&painter, curve.eval(0.5), &label, border);
            }
        } else if is_link_saturated {
            if state.zoom >= 0.55 && eff_alpha >= 0.35 {
                let mid = curve.eval(0.5);
                let sat_pulse = 0.5_f32 + 0.5_f32 * (now_secs * 6.0).sin() as f32;
                let border_col = if sat_pulse > 0.5 {
                    theme::ACCENT_RED
                } else {
                    theme::ACCENT_AMBER
                };
                let text_col = fade_color(Color32::from_rgb(254, 226, 226), eff_alpha);
                let galley =
                    painter.layout_no_wrap("SAT".to_string(), FontId::monospace(8.8), text_col);
                let badge_rect =
                    Rect::from_center_size(mid, galley.size() + Vec2::new(8.0, 4.0));
                painter.rect(
                    badge_rect,
                    CornerRadius::same(4),
                    fade_color(Color32::from_rgba_unmultiplied(69, 10, 10, 225), eff_alpha),
                    fade_stroke(Stroke::new(1.2_f32, border_col), eff_alpha),
                    StrokeKind::Middle,
                );
                painter.galley(badge_rect.center() - galley.size() * 0.5, galley, text_col);
            }
        } else if let Some((_, _, poe_w)) = sim.link_poe_watts(link.id) {
            if state.zoom >= 0.72 && eff_alpha >= 0.4 {
                let mid = curve.eval(0.5);
                let pr = (5.0 * state.zoom).clamp(3.6, 6.5);
                painter.circle_filled(
                    mid,
                    pr + 1.2,
                    fade_color(theme::BG_CANVAS, eff_alpha),
                );
                painter.circle_filled(
                    mid,
                    pr,
                    fade_color(theme::ACCENT_POWER_LIVE, eff_alpha),
                );
                if state.zoom >= 0.95 {
                    let _ = poe_w;
                }
            }
        }
    }
    if has_saturated_link {
        ui.ctx().request_repaint();
    }

    // 9.2. Pulsing Crimson/Amber Warning Arcs on Active Broadcast-Storm Loops
    draw_storm_loop_overlays(&painter, ui.ctx(), sim, &link_curves, state.zoom, now_secs);

    // 9.4. Crisp Port Micro-Badges (VLAN V10/V20/TRK + STP Amber BLK) drawn cleanly above cable boots
    draw_port_phase2_overlays(
        &painter,
        sim,
        &node_rects,
        state.dragging_rack_node,
        state.zoom,
    );

    // 9.5. Active Site-to-Site VPN Tunnel Arcs (dashed translucent violet Bezier + LOCK / VPN pill)
    draw_vpn_tunnel_overlays(
        &painter,
        sim,
        &node_rect_map,
        state.zoom,
        wire_opacity.for_cable(CableColor::Violet),
    );

    // 10. Live Patch-Cable / Power-Cord preview or Ping targeting line
    if let Some((from_n, from_p)) = state.cable_from {
        if let (Some(&start), Some(end)) = (port_anchors.get(&(from_n, from_p)), pointer_pos) {
            let snap_end = hovered_port.map(|(_, _, p)| p).unwrap_or(end);
            let spec = active_cable_color.spec();
            let start_w = sim.device_world_pos(from_n);
            let end_w = if let Some((hn, _, _)) = hovered_port {
                sim.device_world_pos(hn)
            } else {
                let p = state.screen_to_world(rect, snap_end);
                sim_core::Vec2::new(p.x, p.y)
            };
            let run_px = ((end_w.x - start_w.x).powi(2) + (end_w.y - start_w.y).powi(2)).sqrt();
            let over_reach = spec.max_reach_px.is_some_and(|m| run_px > m);
            let col = if over_reach {
                theme::ACCENT_RED
            } else {
                theme::cable_color(active_cable_color)
            };
            draw_dashed_line(&painter, start, snap_end, Stroke::new(2.4_f32, col));
            painter.circle_filled(start, 4.5, col);
            let run_m = active_cable_color.format_run_meters(run_px);
            let preview_txt = if over_reach {
                format!(
                    "! {} {run_m} > {} MAX",
                    active_cable_color.short_type(),
                    spec.max_reach_label
                )
            } else {
                format!(
                    "{} ({}) • {run_m} / {}",
                    active_cable_color.short_type(),
                    spec.speed_label,
                    spec.max_reach_label
                )
            };
            draw_pill_label(
                &painter,
                Pos2::new((start.x + snap_end.x) * 0.5, (start.y + snap_end.y) * 0.5 - 14.0),
                &preview_txt,
                col,
            );
        }
    }
    if let Some(from_pwr) = state.power_from {
        let start_opt = if let (Some(slot), Some(&src_rect)) =
            (state.power_from_circuit, node_rect_map.get(&from_pwr))
        {
            if sim
                .device(from_pwr)
                .is_some_and(|d| d.kind == NodeKind::CircuitBreaker)
                && (1..=6).contains(&slot)
            {
                Some(breaker_panel_layout(src_rect, state.zoom).2[(slot - 1) as usize])
            } else {
                power_anchors.get(&from_pwr).copied()
            }
        } else {
            power_anchors.get(&from_pwr).copied()
        };
        if let (Some(start), Some(end)) = (start_opt, pointer_pos) {
            let snap_end = hovered_breaker_lug
                .map(|(_, _, p)| p)
                .or_else(|| hovered_power_socket.map(|(_, p)| p))
                .or_else(|| hovered_node.and_then(|hn| power_anchors.get(&hn).copied()))
                .unwrap_or(end);
            draw_dashed_line(
                &painter,
                start,
                snap_end,
                Stroke::new(2.6_f32, theme::ACCENT_POWER_LIVE),
            );
            painter.circle_filled(start, 5.0, theme::ACCENT_POWER_LIVE);
            if let Some(slot) = state.power_from_circuit {
                draw_pill_label(
                    &painter,
                    Pos2::new((start.x + snap_end.x) * 0.5, (start.y + snap_end.y) * 0.5 - 14.0),
                    &format!("AC Circuit CB-{slot}"),
                    theme::ACCENT_POWER_LIVE,
                );
            }
        }
    }
    if tool_mode == ToolMode::Ping {
        if let Some(src_n) = state.ping_source {
            if let (Some((_, r)), Some(end)) =
                (node_rects.iter().find(|(id, _)| *id == src_n), pointer_pos)
            {
                let snap = hovered_node
                    .and_then(|hn| node_rects.iter().find(|(id, _)| *id == hn))
                    .map(|(_, hr)| hr.center())
                    .unwrap_or(end);
                draw_dashed_line(
                    &painter,
                    r.center(),
                    snap,
                    Stroke::new(2.0_f32, theme::ACCENT_BLUE),
                );
            }
        }
    }

    // 11. Animated In-Flight Packet Orbs gliding along Patch Cables (respecting each wire color's opacity!)
    let mut has_pulsing_orb = false;
    for flight in &sim.in_flight {
        let Some(base_curve) = link_curves.get(&flight.link_id) else {
            continue;
        };
        let Some(link) = sim.links.get(&flight.link_id) else {
            continue;
        };
        let p_alpha = cable_alpha_for(link.color);
        if p_alpha <= 0.01 {
            continue;
        }
        if matches!(flight.visual, PacketVisualKind::Ddos | PacketVisualKind::Ospf) {
            has_pulsing_orb = true;
        }

        let forward = flight.from_node == link.node_a && flight.from_port == link.port_a;
        let eval_dir = |u: f32| {
            let mapped = if forward { u } else { 1.0 - u };
            base_curve.eval(mapped)
        };

        let t = flight.progress(sim.current_tick, sub_tick_alpha);
        let col = fade_color(theme::packet_color(flight.visual), p_alpha);
        let core = fade_color(theme::packet_core_color(flight.visual), p_alpha);

        for step in [3, 2, 1] {
            let trail_t = (t - step as f32 * 0.042).max(0.0);
            let trail_pos = eval_dir(trail_t);
            let trail_alpha = (((115 - step * 28).max(15) as f32) * p_alpha).round() as u8;
            let trail_r = (5.4 - step as f32 * 1.1) * state.zoom.clamp(0.7, 1.3);
            let trail_col =
                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), trail_alpha);
            match flight.visual {
                PacketVisualKind::Video | PacketVisualKind::Vpn => {
                    draw_diamond_filled(&painter, trail_pos, trail_r * 1.05, trail_col);
                }
                PacketVisualKind::Backup => {
                    painter.rect_filled(
                        Rect::from_center_size(trail_pos, Vec2::splat(trail_r * 1.7)),
                        CornerRadius::same(1),
                        trail_col,
                    );
                }
                PacketVisualKind::Ospf => {
                    painter.circle_filled(trail_pos, trail_r * 0.9, trail_col);
                }
                _ => {
                    painter.circle_filled(trail_pos, trail_r, trail_col);
                }
            }
        }

        let pos = eval_dir(t);
        let orb_r = 6.2 * state.zoom.clamp(0.75, 1.35);
        draw_packet_orb(
            &painter,
            pos,
            orb_r,
            flight.visual,
            col,
            core,
            p_alpha,
            now_secs,
        );

        if state.zoom >= 0.58 && p_alpha >= 0.4 {
            let short_tag = packet_short_tag(flight.visual, flight.frame.protocol_label());
            draw_pill_label(
                &painter,
                pos + Vec2::new(0.0, -15.0 * state.zoom.clamp(0.8, 1.2)),
                short_tag,
                col,
            );
        }
    }
    if has_pulsing_orb {
        ui.ctx().request_repaint();
    }

    // 12. Visual Drop Shockwaves & Floating Drop Reason Pills
    for drop_ev in &sim.visual_drops {
        let Some(&r) = node_rect_map.get(&drop_ev.node_id) else {
            continue;
        };
        let age = sim.current_tick.saturating_sub(drop_ev.tick) as f32 + sub_tick_alpha;
        let t = (age / 65.0).clamp(0.0, 1.0);
        let alpha = ((1.0 - t) * 240.0) as u8;
        if alpha == 0 {
            continue;
        }

        let ring_r = (r.height() * 0.5) + (t * 36.0 * state.zoom);
        painter.circle_stroke(
            r.center(),
            ring_r,
            Stroke::new(
                2.5_f32,
                Color32::from_rgba_unmultiplied(239, 68, 68, alpha),
            ),
        );

        let badge_pos = Pos2::new(r.center().x, r.top() - 16.0 - t * 18.0);
        let label = format!("× {}", drop_ev.reason);
        let galley = painter.layout_no_wrap(label, FontId::proportional(11.0), Color32::WHITE);
        let pill_rect = Rect::from_center_size(badge_pos, galley.size() + Vec2::new(14.0, 7.0));
        painter.rect(
            pill_rect,
            CornerRadius::same(10),
            Color32::from_rgba_unmultiplied(127, 29, 29, alpha),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(239, 68, 68, alpha)),
            StrokeKind::Middle,
        );
        painter.galley(
            pill_rect.center() - galley.size() * 0.5,
            galley,
            Color32::from_rgba_unmultiplied(254, 226, 226, alpha),
        );
    }

    // 12.5. Floating Emerald "OSPF" Convergence Tags above expanding OSPF ripples
    for ripple in &sim.visual_ripples {
        if ripple.visual != PacketVisualKind::Ospf {
            continue;
        }
        let Some(&r) = node_rect_map.get(&ripple.node_id) else {
            continue;
        };
        let age = sim.current_tick.saturating_sub(ripple.tick) as f32 + sub_tick_alpha;
        let t = (age / 38.0).clamp(0.0, 1.0);
        let fade = (1.0 - t).clamp(0.0, 1.0);
        if fade <= 0.02 {
            continue;
        }
        let alpha = (fade * 235.0).round() as u8;
        let bg_alpha = (fade * 215.0).round() as u8;
        let tag_pos = Pos2::new(
            r.center().x,
            r.top() - (13.0 + t * 18.0) * state.zoom.clamp(0.75, 1.3),
        );
        let text_col = Color32::from_rgba_unmultiplied(167, 243, 208, alpha);
        let galley = painter.layout_no_wrap(
            "OSPF".to_string(),
            FontId::monospace(9.8),
            text_col,
        );
        let pill_rect = Rect::from_center_size(tag_pos, galley.size() + Vec2::new(10.0, 5.0));
        painter.rect(
            pill_rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(10, 32, 26, bg_alpha),
            Stroke::new(
                1.1_f32,
                Color32::from_rgba_unmultiplied(
                    theme::ACCENT_EMERALD.r(),
                    theme::ACCENT_EMERALD.g(),
                    theme::ACCENT_EMERALD.b(),
                    alpha,
                ),
            ),
            StrokeKind::Middle,
        );
        painter.galley(pill_rect.center() - galley.size() * 0.5, galley, text_col);
    }

    // 12.5. Draw Sticky Notes (crisp dark-card annotations on top of zones/cables, below HUD/menus)
    for &nid in &note_ids {
        let Some(note) = sim.notes.get(&nid) else {
            continue;
        };
        let n_rect = note_screen_rect(rect, state, note);
        let is_selected = state.selected_note == Some(nid);
        let is_hovered =
            hovered_note == Some(nid) || state.dragging_note.is_some_and(|(id, _)| id == nid);
        draw_sticky_note(&painter, n_rect, note, state.zoom, is_selected, is_hovered);
    }

    // 13. Ghost preview when dragging from palette, template, OR re-racking a mounted chassis
    if let Some(mp) = interact_pos {
        if rect.contains(mp) {
            if let Some(ref tpl) = state.dragging_template {
                draw_template_ghost(&painter, mp, tpl, state.zoom);
            } else if let Some(item) = *dragging_palette {
                draw_palette_ghost(&painter, mp, item, state.zoom, snap_candidate);
            } else if let Some(nid) = state.dragging_rack_node {
                if let Some(dev) = sim.device(nid) {
                    let ghost_item = if dev.kind == NodeKind::Server {
                        PaletteItemKind::Server(dev.server_role.unwrap_or(ServerRole::Web))
                    } else {
                        PaletteItemKind::Device(dev.kind)
                    };
                    draw_palette_ghost(&painter, mp, ghost_item, state.zoom, snap_candidate);
                }
            }
        }
    }

    // 14. Port hover tooltip
    if let Some((nid, pid, anchor)) = hovered_port {
        if let Some(dev) = sim.device(nid) {
            if let Some(port) = dev.port(pid) {
                let ip_str = port
                    .ip
                    .map(|ip| {
                        let pfx = port.subnet_mask.map(|m| m.mask_prefix_len()).unwrap_or(24);
                        format!("{ip}/{pfx}")
                    })
                    .unwrap_or_else(|| "L2 / No IP".into());
                let status = if !port.admin_up {
                    "ADMIN DOWN"
                } else if port.link_id.is_some() {
                    "PATCHED"
                } else {
                    "OPEN RJ45"
                };
                let mut parts = vec![format!("{}:{}", dev.name, port.name), ip_str];
                let vlan_vis = port_vlan_visual(dev, port);
                if vlan_vis.is_some() {
                    if !port.sub_interfaces.is_empty() {
                        let vids: Vec<String> = port
                            .sub_interfaces
                            .iter()
                            .map(|s| format!("V{}", s.vlan_id))
                            .collect();
                        parts.push(format!("TRK ({})", vids.join(",")));
                    } else {
                        parts.push(port.vlan_mode.display_label());
                    }
                }
                let is_stp_blocked =
                    dev.is_powered() && port.admin_up && port.stp_role.is_blocking();
                if dev.stp_enabled
                    && dev.is_powered()
                    && port.admin_up
                    && port.link_id.is_some()
                {
                    parts.push(format!("STP {}", port.stp_role.short_code()));
                }
                parts.push(status.to_string());
                let tip = parts.join(" • ");
                let border_col = if is_stp_blocked {
                    theme::ACCENT_AMBER
                } else if let Some((vcol, _)) = vlan_vis {
                    vcol
                } else {
                    theme::ACCENT_CYAN
                };
                draw_pill_label(&painter, anchor + Vec2::new(0.0, 20.0), &tip, border_col);
            }
        }
    }

    // 15. Port Picker Popup (clicking device body in Patch Cable Mode)
    let mut picked_port: Option<(NodeId, PortId)> = None;
    let mut close_picker = false;
    if let Some(picker) = &state.port_picker {
        if let Some(dev) = sim.device(picker.node_id) {
            if dev.ports.is_empty() {
                close_picker = true;
            } else {
                let min_x = rect.left() + 6.0;
                let max_x = (rect.right() - 205.0).max(min_x);
                let min_y = rect.top() + 6.0;
                let max_y = (rect.bottom() - 190.0).max(min_y);
                let popup_pos = Pos2::new(
                    picker.screen_pos.x.clamp(min_x, max_x),
                    picker.screen_pos.y.clamp(min_y, max_y),
                );
                egui::Area::new(egui::Id::new("port_picker_popup"))
                    .fixed_pos(popup_pos)
                    .constrain_to(rect)
                    .order(egui::Order::Foreground)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::new()
                            .fill(theme::BG_CARD)
                            .stroke(Stroke::new(1.5_f32, theme::cable_color(active_cable_color)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("Patch RJ45 — {}", dev.name))
                                            .strong()
                                            .size(12.0)
                                            .color(theme::cable_color(active_cable_color)),
                                    );
                                    if ui.small_button("×").clicked() {
                                        close_picker = true;
                                    }
                                });
                                ui.separator();
                                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                    for p in &dev.ports {
                                        let connected = p.link_id.is_some();
                                        let label = if connected {
                                            format!("{} (patched)", p.name)
                                        } else if let Some(ip) = p.ip {
                                            format!("{} ({})", p.name, ip)
                                        } else {
                                            format!("{} (open)", p.name)
                                        };
                                        let btn = ui.add_enabled(
                                            !connected,
                                            egui::Button::new(
                                                RichText::new(label).monospace().size(11.5),
                                            ),
                                        );
                                        if btn.clicked() {
                                            picked_port = Some((picker.node_id, p.id));
                                            close_picker = true;
                                        }
                                    }
                                });
                            });
                    });
            }
        } else {
            close_picker = true;
        }
    }
    if close_picker {
        state.port_picker = None;
    }
    if let Some((nid, pid)) = picked_port {
        if handle_port_click(sim, state, nid, pid, active_cable_color, now_secs) {
            outcome.topology_changed = true;
        }
    }

    // 15.5. Draw Drag Box Select (Marquee) overlay with live hit preview
    if let Some(bs) = state.box_select {
        let sel_rect = Rect::from_two_pos(bs.start_screen, bs.current_screen);
        if sel_rect.width() > 2.0 || sel_rect.height() > 2.0 {
            painter.rect(
                sel_rect,
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(56, 189, 248, 36),
                Stroke::new(1.5_f32, theme::ACCENT_CYAN),
                StrokeKind::Middle,
            );
            let (preview_racks, preview_nodes) =
                compute_box_selection(sim, sel_rect, &rack_rects, &node_rects, state.zoom);
            if !preview_racks.is_empty() || !preview_nodes.is_empty() {
                let mut parts = Vec::new();
                if !preview_racks.is_empty() {
                    let s = if preview_racks.len() == 1 { "" } else { "s" };
                    parts.push(format!("{} rack{s}", preview_racks.len()));
                }
                if !preview_nodes.is_empty() {
                    let s = if preview_nodes.len() == 1 { "" } else { "s" };
                    parts.push(format!("{} device{s}", preview_nodes.len()));
                }
                draw_pill_label(
                    &painter,
                    Pos2::new(sel_rect.center().x, sel_rect.bottom() + 14.0),
                    &parts.join(" • "),
                    theme::ACCENT_CYAN,
                );
            }
        }
    }

    // 15.8. Right-Click Context Menu
    if let Some(menu) = state.context_menu {
        if let Some(act) = show_context_menu(ui.ctx(), rect, sim, state, menu, caps) {
            outcome.context_action = Some(act);
            state.context_menu = None;
        }
    }

    // 16. Canvas Overlay HUD + Interactive Wire Opacity Mixer + Corner Minimap HUD
    draw_canvas_hud(
        &painter,
        ui.ctx(),
        rect,
        state,
        tool_mode,
        active_cable_color,
        now_secs,
    );
    show_wire_opacity_hud(ui.ctx(), rect, wire_opacity);
    show_minimap_hud(ui.ctx(), rect, sim, state, now_secs);

    outcome
}

/// Floating bottom-left canvas HUD with per-color opacity sliders strictly for wires
/// (each Cat6/Fiber patch cable jacket color + AC power cords). Hardware always stays 100% opaque.
fn show_wire_opacity_hud(ctx: &egui::Context, canvas_rect: Rect, wires: &mut WireOpacity) {
    let hud_h = if wires.expanded { 84.0_f32 } else { 32.0_f32 };
    let pos = Pos2::new(
        canvas_rect.left() + 10.0,
        (canvas_rect.bottom() - hud_h - 10.0).max(canvas_rect.top() + 8.0),
    );

    egui::Area::new(egui::Id::new("wire_opacity_hud"))
        .fixed_pos(pos)
        .constrain_to(canvas_rect)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(17, 24, 39, 238))
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.spacing_mut().slider_width = 48.0;
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);

                    // Header row
                    ui.horizontal(|ui| {
                        let arrow = if wires.expanded { "v" } else { ">" };
                        if ui
                            .small_button(
                                RichText::new(format!("{arrow} WIRE OPACITY"))
                                    .monospace()
                                    .strong()
                                    .size(10.5)
                                    .color(theme::TEXT_SECONDARY),
                            )
                            .clicked()
                        {
                            wires.expanded = !wires.expanded;
                        }

                        let all_full = wires.is_all_full();
                        let all_full_txt = if all_full {
                            RichText::new("All 100%")
                                .size(10.5)
                                .strong()
                                .color(Color32::WHITE)
                        } else {
                            RichText::new("All 100%")
                                .size(10.5)
                                .color(theme::TEXT_SECONDARY)
                        };
                        if ui
                            .selectable_label(all_full, all_full_txt)
                            .on_hover_text("Reset all wire colors to 100% opacity")
                            .clicked()
                        {
                            wires.set_all(1.0);
                        }
                        if ui
                            .small_button(
                                RichText::new("Dim All")
                                    .size(10.5)
                                    .color(theme::TEXT_SECONDARY),
                            )
                            .on_hover_text("Dim all wires to 15% opacity")
                            .clicked()
                        {
                            wires.set_all(0.15);
                        }
                        let all_hidden = wires.is_all_hidden();
                        if all_hidden {
                            if ui
                                .selectable_label(
                                    true,
                                    RichText::new("Show All")
                                        .size(10.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .on_hover_text("Show all wires (100% opacity)")
                                .clicked()
                            {
                                wires.set_all(1.0);
                            }
                        } else if ui
                            .small_button(
                                RichText::new("Hide All")
                                    .size(10.5)
                                    .color(theme::TEXT_SECONDARY),
                            )
                            .on_hover_text("Hide all wires (0% opacity)")
                            .clicked()
                        {
                            wires.set_all(0.0);
                        }
                    });

                    if !wires.expanded {
                        return;
                    }

                    ui.add_space(2.0);

                    // Row 1: LAN, Uplink, Mgmt, Power (each sorted by cable type & color-coded)
                    ui.horizontal(|ui| {
                        wire_color_slider(ui, wires, CableColor::Cyan);
                        ui.separator();
                        wire_color_slider(ui, wires, CableColor::Yellow);
                        ui.separator();
                        wire_color_slider(ui, wires, CableColor::Green);
                        ui.separator();

                        // AC Power cord cable type
                        let pwr_solo = wires.power >= 0.99
                            && CableColor::ALL.iter().all(|&c| wires.for_cable(c) <= 0.20);
                        if ui
                            .selectable_label(
                                pwr_solo,
                                RichText::new("• Power")
                                    .size(10.5)
                                    .strong()
                                    .color(if pwr_solo {
                                        Color32::WHITE
                                    } else {
                                        theme::ACCENT_POWER_LIVE
                                    }),
                            )
                            .on_hover_text("Click to solo AC Power cords (click again for All)")
                            .clicked()
                        {
                            wires.solo_power();
                        }
                        let mut pwr_pct = (wires.power * 100.0).round() as u32;
                        if ui
                            .add(
                                egui::Slider::new(&mut pwr_pct, 0..=100)
                                    .suffix("%")
                                    .max_decimals(0),
                            )
                            .on_hover_text("Opacity of AC Power cords")
                            .changed()
                        {
                            wires.power = pwr_pct as f32 / 100.0;
                        }
                    });

                    // Row 2: Server, Fiber, WAN
                    ui.horizontal(|ui| {
                        wire_color_slider(ui, wires, CableColor::Violet);
                        ui.separator();
                        wire_color_slider(ui, wires, CableColor::Orange);
                        ui.separator();
                        wire_color_slider(ui, wires, CableColor::Red);
                    });
                });
        });
}

fn wire_color_slider(ui: &mut egui::Ui, wires: &mut WireOpacity, color: CableColor) {
    let c32 = theme::cable_color(color);
    let is_solo = wires.for_cable(color) >= 0.99
        && wires.power <= 0.20
        && CableColor::ALL
            .iter()
            .all(|&c| c == color || wires.for_cable(c) <= 0.20);
    if ui
        .selectable_label(
            is_solo,
            RichText::new(format!("• {}", color.short_type()))
                .size(10.5)
                .strong()
                .color(if is_solo { Color32::WHITE } else { c32 }),
        )
        .on_hover_text(format!(
            "Click to solo {} cables (click again for All)",
            color.label()
        ))
        .clicked()
    {
        wires.solo_cable(color);
    }
    let val = wires.for_cable_mut(color);
    let mut pct = (*val * 100.0).round() as u32;
    if ui
        .add(
            egui::Slider::new(&mut pct, 0..=100)
                .suffix("%")
                .max_decimals(0),
        )
        .on_hover_text(format!("Opacity of {} cables", color.label()))
        .changed()
    {
        *val = pct as f32 / 100.0;
    }
}

fn handle_power_click_with_circuit(
    sim: &mut Simulation,
    state: &mut CanvasState,
    node_id: NodeId,
    clicked_circuit: Option<u8>,
    now_secs: f64,
) -> bool {
    if let Some(from_node) = state.power_from {
        if from_node == node_id {
            state.power_from = None;
            state.power_from_circuit = None;
            return false;
        }
        let (Some(from_kind), Some(to_kind)) = (
            sim.device(from_node).map(|d| d.kind),
            sim.device(node_id).map(|d| d.kind),
        ) else {
            state.power_from = None;
            state.power_from_circuit = None;
            return false;
        };
        let from_circuit = state.power_from_circuit;
        let both_relay = from_kind.can_supply_power()
            && from_kind.requires_power_input()
            && to_kind.can_supply_power()
            && to_kind.requires_power_input();

        let (mut src, mut dst, mut slot) = if from_kind.can_supply_power()
            && to_kind.requires_power_input()
        {
            (from_node, node_id, from_circuit)
        } else if to_kind.can_supply_power() && from_kind.requires_power_input() {
            (node_id, from_node, clicked_circuit)
        } else {
            (from_node, node_id, from_circuit)
        };

        // If connecting two pass-through power devices (e.g. ATS <-> UPS/Breaker) and the first
        // direction fails because `dst` already has a full input while `src` accepts another feed,
        // try the reverse direction seamlessly.
        let mut res = sim.connect_power_on_circuit(src, dst, slot);
        if res.is_err()
            && both_relay
            && sim.device(src).is_some_and(|d| d.kind == NodeKind::Ats)
            && sim.device(dst).is_some_and(|d| d.kind != NodeKind::Ats)
            && sim.power_input_link(dst).is_some()
        {
            std::mem::swap(&mut src, &mut dst);
            slot = if src == node_id {
                clicked_circuit
            } else {
                from_circuit
            };
            res = sim.connect_power_on_circuit(src, dst, slot);
        }

        let created = match res {
            Ok(plid) => {
                state.select_single_power_link(plid);
                let sname = sim
                    .device(src)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "?".into());
                let dname = sim
                    .device(dst)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "?".into());
                let cb_suffix = sim
                    .power_links
                    .get(&plid)
                    .and_then(|pl| pl.source_circuit)
                    .map(|s| format!(" [CB-{s}]"))
                    .unwrap_or_default();
                let ats_feed_count = if sim.device(dst).is_some_and(|d| d.kind == NodeKind::Ats) {
                    sim.power_links
                        .values()
                        .filter(|pl| pl.target_node == dst)
                        .count()
                } else {
                    0
                };
                let msg = if ats_feed_count >= 2 {
                    format!("AC Dual-feed ATS connected: {sname}{cb_suffix} -> {dname} (A/B Redundant)")
                } else {
                    format!("Power cord plugged: {sname}{cb_suffix} -> {dname}")
                };
                state.set_toast(msg, theme::ACCENT_POWER_LIVE, now_secs);
                true
            }
            Err(err) => {
                state.set_toast(err, theme::ACCENT_RED, now_secs);
                false
            }
        };
        state.power_from = None;
        state.power_from_circuit = None;
        created
    } else {
        let Some(dev) = sim.device(node_id) else {
            return false;
        };
        if dev.kind == NodeKind::Cloud {
            state.set_toast(
                "Cloud / Internet is externally powered",
                theme::TEXT_SECONDARY,
                now_secs,
            );
            return false;
        }
        if dev.kind.is_passive() {
            state.set_toast(
                format!("{} is passive hardware — no AC power required", dev.name),
                theme::TEXT_SECONDARY,
                now_secs,
            );
            return false;
        }
        if dev.kind.is_poe_pd() {
            state.set_toast(
                format!(
                    "{} is PoE-powered — connect an Ethernet patch cable from a PoE+ Switch or PoE++ Injector!",
                    dev.name
                ),
                theme::ACCENT_POWER_LIVE,
                now_secs,
            );
            return false;
        }
        state.power_from = Some(node_id);
        state.power_from_circuit = clicked_circuit;
        state.select_single_node(node_id);
        false
    }
}

fn handle_port_click(
    sim: &mut Simulation,
    state: &mut CanvasState,
    node_id: NodeId,
    port_id: PortId,
    cable_color: CableColor,
    now_secs: f64,
) -> bool {
    if let Some((from_node, from_port)) = state.cable_from {
        if from_node == node_id && from_port == port_id {
            state.cable_from = None;
            return false;
        }
        let created = match sim.connect_ports_with_color(
            from_node,
            from_port,
            node_id,
            port_id,
            cable_color,
        ) {
            Ok(lid) => {
                state.select_single_link(lid);
                let health = sim.link_health(lid);
                if let Some(reason) = health.reason() {
                    state.set_toast(format!("Warning: {reason}"), theme::ACCENT_RED, now_secs);
                } else if let Some(poe_issue) = sim.link_poe_issue(lid) {
                    state.set_toast(format!("PoE: {poe_issue}"), theme::ACCENT_AMBER, now_secs);
                } else {
                    state.set_toast(
                        format!("Plugged {}", cable_color.label()),
                        theme::cable_color(cable_color),
                        now_secs,
                    );
                }
                true
            }
            Err(err) => {
                state.set_toast(err, theme::ACCENT_RED, now_secs);
                false
            }
        };
        state.cable_from = None;
        created
    } else {
        let already_used = sim
            .device(node_id)
            .and_then(|d| d.port(port_id))
            .is_some_and(|p| p.link_id.is_some());
        if already_used {
            state.set_toast(
                "Port already has a patch cable — click the cable to unplug it",
                theme::ACCENT_AMBER,
                now_secs,
            );
        } else {
            state.cable_from = Some((node_id, port_id));
        }
        false
    }
}

fn rack_world_height(u_slots: u8) -> f32 {
    RACK_HEADER_H + u_slots as f32 * RACK_SLOT_H + RACK_FOOTER_H
}

fn rack_screen_rect(canvas_rect: Rect, state: &CanvasState, rack: &Rack) -> Rect {
    let center = state.world_to_screen(canvas_rect, Pos2::new(rack.position.x, rack.position.y));
    let size = Vec2::new(RACK_WIDTH, rack_world_height(rack.u_slots)) * state.zoom;
    Rect::from_center_size(center, size)
}

fn rack_slot_screen_rect(rack_rect: Rect, zoom: f32, start_u: u8, height_u: u8) -> Rect {
    let rail = RACK_RAIL_W * zoom;
    let header = RACK_HEADER_H * zoom;
    let slot_h = RACK_SLOT_H * zoom;
    let pad = RACK_SLOT_PAD * zoom;
    let h_u = height_u.max(1);

    let top = rack_rect.top() + header + (start_u.saturating_sub(1)) as f32 * slot_h + pad;
    let bottom = (top + h_u as f32 * slot_h - pad * 2.0).max(top + 1.0);
    Rect::from_min_max(
        Pos2::new(rack_rect.left() + rail, top),
        Pos2::new((rack_rect.right() - rail).max(rack_rect.left() + rail + 1.0), bottom),
    )
}

fn find_rack_slot_under_cursor(
    sim: &Simulation,
    rack_rects: &HashMap<RackId, Rect>,
    cursor: Pos2,
    height_u: u8,
    ignore_node: Option<NodeId>,
) -> Option<(RackId, u8, u8, bool)> {
    for (rid, rack) in &sim.racks {
        let Some(&r_rect) = rack_rects.get(rid) else {
            continue;
        };
        if !r_rect.contains(cursor) {
            continue;
        }
        let zoom = r_rect.width() / RACK_WIDTH;
        let bay_top = r_rect.top() + RACK_HEADER_H * zoom;
        let slot_h = RACK_SLOT_H * zoom;
        if !slot_h.is_finite() || slot_h <= 1e-3 {
            continue;
        }
        let rel_y = cursor.y - bay_top;
        if rel_y < -slot_h * 0.3 {
            continue;
        }
        let raw_u = ((rel_y / slot_h).floor() as i32 + 1)
            .clamp(1, rack.u_slots.saturating_sub(height_u.saturating_sub(1)).max(1) as i32)
            as u8;
        let valid = sim.can_mount_at(*rid, raw_u, height_u, ignore_node);
        return Some((*rid, raw_u, height_u, valid));
    }
    None
}

fn floor_node_world_size(kind: NodeKind) -> Vec2 {
    match kind {
        NodeKind::CircuitBreaker => Vec2::new(196.0, 218.0),
        NodeKind::Cloud => Vec2::new(146.0, 90.0),
        _ => Vec2::new(138.0, 90.0),
    }
}

/// Shared exact screen-space geometry for the 6-pole `CircuitBreaker` electrical load center:
/// returns `(main_breaker_rect, [cb1..cb6 row rects], [cb1..cb6 right-edge terminal lugs])`.
fn breaker_panel_layout(rect: Rect, zoom: f32) -> (Rect, [Rect; 6], [Pos2; 6]) {
    let pad_x = 9.0 * zoom;
    let main_rect = Rect::from_min_max(
        Pos2::new(rect.left() + pad_x, rect.top() + 26.0 * zoom),
        Pos2::new(rect.right() - pad_x, rect.top() + 50.0 * zoom),
    );
    let rows_top = rect.top() + 56.0 * zoom;
    let rows_bottom = rect.bottom() - 21.0 * zoom;
    let gap = 2.6 * zoom;
    let row_h = ((rows_bottom - rows_top - gap * 5.0) / 6.0).max(1.5);
    let mut rows = [Rect::NOTHING; 6];
    let mut lugs = [Pos2::ZERO; 6];
    for i in 0..6 {
        let y0 = rows_top + i as f32 * (row_h + gap);
        let r = Rect::from_min_max(
            Pos2::new(rect.left() + pad_x, y0),
            Pos2::new(rect.right() - pad_x, y0 + row_h),
        );
        rows[i] = r;
        lugs[i] = Pos2::new(rect.right(), r.center().y);
    }
    (main_rect, rows, lugs)
}

fn device_screen_rect(
    canvas_rect: Rect,
    state: &CanvasState,
    dev: &Device,
    rack_rects: &HashMap<RackId, Rect>,
) -> Rect {
    if let Some(mount) = dev.rack_mount {
        if let Some(&r_rect) = rack_rects.get(&mount.rack_id) {
            let h = dev.rack_units().unwrap_or(1);
            return rack_slot_screen_rect(r_rect, state.zoom, mount.slot_u, h);
        }
    }
    let center = state.world_to_screen(canvas_rect, Pos2::new(dev.position.x, dev.position.y));
    let size = floor_node_world_size(dev.kind) * state.zoom;
    Rect::from_center_size(center, size)
}

fn rack_dense_port_vertical_pads(total: usize, height: f32) -> (f32, f32) {
    if total <= 12 {
        (height * 0.05, height * 0.04)
    } else {
        (height * 0.09, height * 0.07)
    }
}

fn rack_dense_port_row_pitch(chassis_rect: Rect, total: usize) -> f32 {
    if total <= 8 {
        return chassis_rect.height();
    }
    let cols = if total <= 12 { 6usize } else { 8usize };
    let rows = total.div_ceil(cols).max(1);
    let (top_pad, bot_pad) = rack_dense_port_vertical_pads(total, chassis_rect.height());
    let usable_h = (chassis_rect.height() - top_pad - bot_pad).max(1.0);
    usable_h / rows as f32
}

/// Front-panel port positions on the right half of a rack-mounted chassis.
/// Supports single-row banks (up to 8 ports), compact 2×6 banks (12-port 1U panels/switches),
/// and multi-row high-density switch grids (e.g. 24 ports = 3×8).
fn rack_port_screen_pos(chassis_rect: Rect, index: usize, total: usize) -> Pos2 {
    if total > 8 {
        let cols = if total <= 12 { 6usize } else { 8usize };
        let rows = total.div_ceil(cols);
        let row = index / cols;
        let col = index % cols;
        let bank_left = chassis_rect.left() + chassis_rect.width() * 0.435;
        let bank_right = chassis_rect.right() - chassis_rect.width() * 0.035;
        let bank_w = (bank_right - bank_left).max(1.0);
        let x = bank_left + bank_w * ((col as f32 + 0.5) / cols as f32);

        let (top_pad, bot_pad) = rack_dense_port_vertical_pads(total, chassis_rect.height());
        let usable_h = (chassis_rect.height() - top_pad - bot_pad).max(1.0);
        let y = chassis_rect.top() + top_pad + usable_h * ((row as f32 + 0.5) / rows as f32);
        return Pos2::new(x, y);
    }

    let bank_left = chassis_rect.left() + chassis_rect.width() * 0.44;
    let bank_right = chassis_rect.right() - chassis_rect.width() * 0.05;
    let bank_w = (bank_right - bank_left).max(1.0);
    let x = if total <= 1 {
        (bank_left + bank_right) * 0.5
    } else {
        bank_left + bank_w * ((index as f32 + 0.5) / total as f32)
    };
    let y = chassis_rect.top() + chassis_rect.height() * 0.50;
    Pos2::new(x, y)
}

/// Bottom-edge RJ45 port positions for floor-standing PCs / Laptops / Cloud.
fn floor_port_screen_pos(node_rect: Rect, index: usize, total: usize) -> Pos2 {
    let margin = node_rect.width() * 0.2;
    let usable = (node_rect.width() - margin * 2.0).max(1.0);
    let x = if total <= 1 {
        node_rect.center().x
    } else {
        node_rect.left() + margin + usable * (index as f32 / (total - 1) as f32)
    };
    Pos2::new(x, node_rect.bottom())
}

fn power_socket_screen_pos(
    dev: &Device,
    dev_rect: Rect,
    rack_rects: &HashMap<RackId, Rect>,
    zoom: f32,
) -> Pos2 {
    if let Some(m) = dev.rack_mount {
        if let Some(&r_rect) = rack_rects.get(&m.rack_id) {
            return Pos2::new(r_rect.left() + 6.0 * zoom, dev_rect.center().y);
        }
    }
    if dev.kind == NodeKind::CircuitBreaker {
        // Incoming Mains/Generator feed enters the left side of the Main Breaker
        let (main_rect, _, _) = breaker_panel_layout(dev_rect, zoom);
        Pos2::new(dev_rect.left(), main_rect.center().y)
    } else if matches!(dev.kind, NodeKind::PowerSource | NodeKind::DieselGenerator) {
        Pos2::new(dev_rect.right(), dev_rect.center().y)
    } else {
        Pos2::new(dev_rect.left() + dev_rect.width() * 0.16, dev_rect.bottom())
    }
}

/// Deterministically assign non-overlapping parallel routing lanes per rack/corridor
/// and per-device horizontal gutter offsets so default patch cables never stack on top of each other.
fn assign_patch_cable_lanes(
    sim: &Simulation,
    rack_rects: &HashMap<RackId, Rect>,
    node_rects: &HashMap<NodeId, Rect>,
) -> (HashMap<LinkId, usize>, HashMap<(LinkId, NodeId), usize>) {
    let mut link_lanes: HashMap<LinkId, usize> = HashMap::new();
    let mut rack_right_counts: HashMap<RackId, usize> = HashMap::new();
    let mut rack_left_counts: HashMap<RackId, usize> = HashMap::new();
    let mut floor_count: usize = 0;

    let mut device_gutter_counts: HashMap<NodeId, usize> = HashMap::new();
    let mut device_gutter_slot: HashMap<(LinkId, NodeId), usize> = HashMap::new();

    for link in sim.links.values() {
        let mount_a = sim.device(link.node_a).and_then(|d| d.rack_mount);
        let mount_b = sim.device(link.node_b).and_then(|d| d.rack_mount);

        if mount_a.is_some() {
            let c = device_gutter_counts.entry(link.node_a).or_insert(0);
            device_gutter_slot.insert((link.id, link.node_a), *c);
            *c += 1;
        }
        if mount_b.is_some() {
            let c = device_gutter_counts.entry(link.node_b).or_insert(0);
            device_gutter_slot.insert((link.id, link.node_b), *c);
            *c += 1;
        }

        let lane = match (mount_a, mount_b) {
            (Some(ma), Some(mb)) if ma.rack_id == mb.rack_id => {
                let c = rack_right_counts.entry(ma.rack_id).or_insert(0);
                let idx = *c;
                *c += 1;
                idx
            }
            (Some(ma), None) => {
                let r_center_x = rack_rects
                    .get(&ma.rack_id)
                    .map(|r| r.center().x)
                    .unwrap_or(0.0);
                let f_x = node_rects
                    .get(&link.node_b)
                    .map(|r| r.center().x)
                    .unwrap_or(0.0);
                let map = if f_x < r_center_x {
                    &mut rack_left_counts
                } else {
                    &mut rack_right_counts
                };
                let c = map.entry(ma.rack_id).or_insert(0);
                let idx = *c;
                *c += 1;
                idx
            }
            (None, Some(mb)) => {
                let r_center_x = rack_rects
                    .get(&mb.rack_id)
                    .map(|r| r.center().x)
                    .unwrap_or(0.0);
                let f_x = node_rects
                    .get(&link.node_a)
                    .map(|r| r.center().x)
                    .unwrap_or(0.0);
                let map = if f_x < r_center_x {
                    &mut rack_left_counts
                } else {
                    &mut rack_right_counts
                };
                let c = map.entry(mb.rack_id).or_insert(0);
                let idx = *c;
                *c += 1;
                idx
            }
            (Some(ma), Some(_mb)) => {
                let c = rack_right_counts.entry(ma.rack_id).or_insert(0);
                let idx = *c;
                *c += 1;
                idx
            }
            (None, None) => {
                let idx = floor_count;
                floor_count += 1;
                idx
            }
        };
        link_lanes.insert(link.id, lane);
    }

    (link_lanes, device_gutter_slot)
}

fn assign_power_cord_lanes(sim: &Simulation) -> HashMap<PowerLinkId, usize> {
    let mut lanes: HashMap<PowerLinkId, usize> = HashMap::new();
    let mut rack_counts: HashMap<RackId, usize> = HashMap::new();
    let mut floor_count: usize = 0;

    for pl in sim.power_links.values() {
        let rack_id = sim
            .device(pl.target_node)
            .and_then(|d| d.rack_mount.map(|m| m.rack_id))
            .or_else(|| {
                sim.device(pl.source_node)
                    .and_then(|d| d.rack_mount.map(|m| m.rack_id))
            });
        let lane = if let Some(rid) = rack_id {
            let c = rack_counts.entry(rid).or_insert(0);
            let idx = *c;
            *c += 1;
            idx
        } else {
            let idx = floor_count;
            floor_count += 1;
            idx
        };
        lanes.insert(pl.id, lane);
    }
    lanes
}

/// Precomputed text-protection obstacle geometry shared across all wires in a frame.
struct RoutingScene {
    /// Keep-out rects for floor-standing devices (artwork + name + IP/wattage).
    floor_obstacles: Vec<Rect>,
    /// Whole-cabinet keep-out rects for racks that neither wire endpoint belongs to.
    rack_whole: HashMap<RackId, Rect>,
    /// Per-rack interior keep-out bands (header, footer, occupied chassis faceplates,
    /// and empty U-slot label bands), leaving the clean 6px inter-U seams open for wires.
    rack_interior_bands: HashMap<RackId, Vec<Rect>>,
}

impl RoutingScene {
    fn build(
        sim: &Simulation,
        rack_rects: &HashMap<RackId, Rect>,
        node_rects: &HashMap<NodeId, Rect>,
        zoom: f32,
    ) -> Self {
        let mut floor_obstacles = Vec::new();
        for (&nid, &r) in node_rects {
            if sim.device(nid).is_some_and(|d| d.rack_mount.is_none()) {
                floor_obstacles.push(r.expand(4.5 * zoom));
            }
        }

        let mut rack_whole = HashMap::with_capacity(rack_rects.len());
        let mut rack_interior_bands = HashMap::with_capacity(rack_rects.len());

        for (&rid, &r_rect) in rack_rects {
            rack_whole.insert(rid, r_rect.expand(4.5 * zoom));

            let mut bands = Vec::new();
            // Rack header bar (protects rack name & U-count title)
            bands.push(Rect::from_min_max(
                Pos2::new(r_rect.left() - 1.0 * zoom, r_rect.top() - 3.0 * zoom),
                Pos2::new(
                    r_rect.right() + 1.0 * zoom,
                    r_rect.top() + RACK_HEADER_H * zoom - 0.5 * zoom,
                ),
            ));
            // Rack footer strip
            bands.push(Rect::from_min_max(
                Pos2::new(
                    r_rect.left() - 1.0 * zoom,
                    r_rect.bottom() - RACK_FOOTER_H * zoom + 1.5 * zoom,
                ),
                Pos2::new(r_rect.right() + 1.0 * zoom, r_rect.bottom() + 2.5 * zoom),
            ));

            // Track occupied U-slots so each mounted device gets one unified keep-out band
            // (covering both its left rail U-number, faceplate identity text, and right port labels)
            let mut occupied_u: BTreeSet<u8> = BTreeSet::new();
            for dev in sim.devices.values() {
                if let Some(m) = dev.rack_mount {
                    if m.rack_id == rid {
                        let h = dev.rack_units().unwrap_or(1);
                        for u in m.slot_u..(m.slot_u.saturating_add(h)) {
                            occupied_u.insert(u);
                        }
                        if let Some(&dev_rect) = node_rects.get(&dev.id) {
                            bands.push(Rect::from_min_max(
                                Pos2::new(r_rect.left() + 0.5 * zoom, dev_rect.top() + 0.5 * zoom),
                                Pos2::new(
                                    r_rect.right() - 0.5 * zoom,
                                    dev_rect.bottom() - 0.5 * zoom,
                                ),
                            ));
                        }
                    }
                }
            }

            // Also protect unoccupied U-slots (their left rail "5U" & "EMPTY SLOT" labels)
            // while leaving the 6px seam between slots completely clear!
            if let Some(rack) = sim.rack(rid) {
                for u in 1..=rack.u_slots {
                    if !occupied_u.contains(&u) {
                        let slot_r = rack_slot_screen_rect(r_rect, zoom, u, 1);
                        bands.push(Rect::from_min_max(
                            Pos2::new(r_rect.left() + 0.5 * zoom, slot_r.top() + 0.5 * zoom),
                            Pos2::new(r_rect.right() - 0.5 * zoom, slot_r.bottom() - 0.5 * zoom),
                        ));
                    }
                }
            }

            rack_interior_bands.insert(rid, bands);
        }

        Self {
            floor_obstacles,
            rack_whole,
            rack_interior_bands,
        }
    }

    fn obstacles_for_wire(
        &self,
        rack_a: Option<RackId>,
        rack_b: Option<RackId>,
        exit_a: Pos2,
        exit_b: Pos2,
    ) -> Vec<Rect> {
        let mut obs = Vec::with_capacity(self.floor_obstacles.len() + self.rack_whole.len() * 6);
        for &r in &self.floor_obstacles {
            if !rect_strictly_contains(r, exit_a) && !rect_strictly_contains(r, exit_b) {
                obs.push(r);
            }
        }
        for (&rid, &whole) in &self.rack_whole {
            if rack_a == Some(rid) || rack_b == Some(rid) {
                if let Some(bands) = self.rack_interior_bands.get(&rid) {
                    for &b in bands {
                        if !rect_strictly_contains(b, exit_a) && !rect_strictly_contains(b, exit_b)
                        {
                            obs.push(b);
                        }
                    }
                }
            } else if !rect_strictly_contains(whole, exit_a)
                && !rect_strictly_contains(whole, exit_b)
            {
                obs.push(whole);
            }
        }
        obs
    }
}

fn rect_strictly_contains(r: Rect, p: Pos2) -> bool {
    p.x > r.left() && p.x < r.right() && p.y > r.top() && p.y < r.bottom()
}

fn segment_clear(a: Pos2, b: Pos2, obstacles: &[Rect]) -> bool {
    let eps = 0.25;
    if (a.y - b.y).abs() <= eps {
        let y = (a.y + b.y) * 0.5;
        let lo = a.x.min(b.x);
        let hi = a.x.max(b.x);
        for r in obstacles {
            if y > r.top() && y < r.bottom() && hi > r.left() && lo < r.right() {
                return false;
            }
        }
        true
    } else if (a.x - b.x).abs() <= eps {
        let x = (a.x + b.x) * 0.5;
        let lo = a.y.min(b.y);
        let hi = a.y.max(b.y);
        for r in obstacles {
            if x > r.left() && x < r.right() && hi > r.top() && lo < r.bottom() {
                return false;
            }
        }
        true
    } else {
        false
    }
}

#[derive(Copy, Clone)]
struct AStarNode {
    f_cost: f32,
    g_cost: f32,
    ix: usize,
    iy: usize,
    dir: u8, // 0 = start, 1 = horiz, 2 = vert
}

impl PartialEq for AStarNode {
    fn eq(&self, other: &Self) -> bool {
        self.f_cost.to_bits() == other.f_cost.to_bits()
            && self.ix == other.ix
            && self.iy == other.iy
            && self.dir == other.dir
    }
}
impl Eq for AStarNode {}

impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by f_cost, tie-break by g_cost
        other
            .f_cost
            .total_cmp(&self.f_cost)
            .then_with(|| other.g_cost.total_cmp(&self.g_cost))
    }
}

impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn dedup_sorted_coords(coords: &mut Vec<f32>, must_keep_a: f32, must_keep_b: f32, tol: f32) {
    coords.sort_by(|a, b| a.total_cmp(b));
    let mut out: Vec<f32> = Vec::with_capacity(coords.len());
    for &c in coords.iter() {
        if !c.is_finite() {
            continue;
        }
        let is_exact = (c - must_keep_a).abs() < 0.01 || (c - must_keep_b).abs() < 0.01;
        if let Some(&last) = out.last() {
            if (c - last).abs() < tol {
                if is_exact && (last - must_keep_a).abs() >= 0.01 && (last - must_keep_b).abs() >= 0.01 {
                    if let Some(slot) = out.last_mut() {
                        *slot = c;
                    }
                }
                continue;
            }
        }
        out.push(c);
    }
    // Guarantee exact start & goal coordinates are present
    for exact in [must_keep_a, must_keep_b] {
        if exact.is_finite() && !out.iter().any(|&v| (v - exact).abs() < 0.05) {
            out.push(exact);
        }
    }
    out.sort_by(|a, b| a.total_cmp(b));
    *coords = out;
}

/// Find the shortest orthogonal path between `start` and `goal` that avoids every
/// text/device keep-out rectangle in `obstacles`, preferring minimal bends.
fn route_orthogonal_shortest(
    start: Pos2,
    goal: Pos2,
    obstacles: &[Rect],
    extra_xs: &[f32],
    lane: usize,
    zoom: f32,
) -> Vec<Pos2> {
    if !start.x.is_finite() || !start.y.is_finite() || !goal.x.is_finite() || !goal.y.is_finite() {
        return vec![Pos2::ZERO, Pos2::ZERO];
    }
    // 1. Direct straight line fast-path (zero bends)
    if ((start.x - goal.x).abs() <= 1.0 || (start.y - goal.y).abs() <= 1.0)
        && segment_clear(start, goal, obstacles)
    {
        return vec![start, goal];
    }

    // 2. Single-elbow L-path fast-paths (minimum possible length & 1 bend!)
    let elbow_hv = Pos2::new(goal.x, start.y);
    let hv_ok = segment_clear(start, elbow_hv, obstacles) && segment_clear(elbow_hv, goal, obstacles);
    let elbow_vh = Pos2::new(start.x, goal.y);
    let vh_ok = segment_clear(start, elbow_vh, obstacles) && segment_clear(elbow_vh, goal, obstacles);

    match (hv_ok, vh_ok) {
        (true, false) => return vec![start, elbow_hv, goal],
        (false, true) => return vec![start, elbow_vh, goal],
        (true, true) => {
            // Both 1-bend L-paths are completely unobstructed — pick whichever stays further from obstacles
            let hv_dx = (goal.x - start.x).abs();
            let hv_dy = (goal.y - start.y).abs();
            return if hv_dx >= hv_dy {
                vec![start, elbow_hv, goal]
            } else {
                vec![start, elbow_vh, goal]
            };
        }
        (false, false) => {}
    }

    // 3. Sparse escape-grid A* around all text/device obstacles
    let lane_pad = (7.0 + (lane % 5) as f32 * 5.0) * zoom;
    let search_bounds = Rect::from_two_pos(start, goal).expand(180.0 * zoom);

    let mut xs = Vec::with_capacity(obstacles.len() * 2 + 8);
    let mut ys = Vec::with_capacity(obstacles.len() * 2 + 8);
    xs.push(start.x);
    xs.push(goal.x);
    xs.push((start.x + goal.x) * 0.5);
    ys.push(start.y);
    ys.push(goal.y);
    ys.push((start.y + goal.y) * 0.5);
    for &ex in extra_xs {
        xs.push(ex);
    }

    for r in obstacles {
        if !r.intersects(search_bounds) {
            continue;
        }
        xs.push(r.left() - lane_pad);
        xs.push(r.right() + lane_pad);
        ys.push(r.top() - lane_pad);
        ys.push(r.bottom() + lane_pad);
    }

    let merge_tol = 2.0 * zoom;
    dedup_sorted_coords(&mut xs, start.x, goal.x, merge_tol);
    dedup_sorted_coords(&mut ys, start.y, goal.y, merge_tol);

    // Cap grid density on very crowded boards so routing stays instant
    if xs.len() > 36 {
        let step = (xs.len() / 28).max(2);
        xs = xs
            .into_iter()
            .enumerate()
            .filter(|&(idx, v)| {
                idx % step == 0 || (v - start.x).abs() < 0.1 || (v - goal.x).abs() < 0.1
            })
            .map(|(_, v)| v)
            .collect();
    }
    if ys.len() > 36 {
        let step = (ys.len() / 28).max(2);
        ys = ys
            .into_iter()
            .enumerate()
            .filter(|&(idx, v)| {
                idx % step == 0 || (v - start.y).abs() < 0.1 || (v - goal.y).abs() < 0.1
            })
            .map(|(_, v)| v)
            .collect();
    }

    let nx = xs.len();
    let ny = ys.len();
    if nx == 0 || ny == 0 {
        return vec![start, goal];
    }
    let start_ix = xs
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - start.x).abs().total_cmp(&(b.1 - start.x).abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let start_iy = ys
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - start.y).abs().total_cmp(&(b.1 - start.y).abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let goal_ix = xs
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - goal.x).abs().total_cmp(&(b.1 - goal.x).abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let goal_iy = ys
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - goal.y).abs().total_cmp(&(b.1 - goal.y).abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);

    let state_count = nx * ny * 3;
    let state_idx = |ix: usize, iy: usize, dir: u8| -> usize { (iy * nx + ix) * 3 + dir as usize };

    let mut best_g = vec![f32::INFINITY; state_count];
    let mut parent: Vec<Option<usize>> = vec![None; state_count];
    let mut heap = BinaryHeap::new();

    let bend_penalty = 16.0 * zoom;
    let s_idx = state_idx(start_ix, start_iy, 0);
    best_g[s_idx] = 0.0;
    heap.push(AStarNode {
        f_cost: (goal.x - start.x).abs() + (goal.y - start.y).abs(),
        g_cost: 0.0,
        ix: start_ix,
        iy: start_iy,
        dir: 0,
    });

    let mut goal_state: Option<usize> = None;

    while let Some(cur) = heap.pop() {
        let cur_idx = state_idx(cur.ix, cur.iy, cur.dir);
        if cur.g_cost > best_g[cur_idx] + 1e-3 {
            continue;
        }
        if cur.ix == goal_ix && cur.iy == goal_iy {
            goal_state = Some(cur_idx);
            break;
        }

        let cur_pos = Pos2::new(xs[cur.ix], ys[cur.iy]);
        let neighbors: [(Option<usize>, Option<usize>, u8); 4] = [
            (cur.ix.checked_sub(1), Some(cur.iy), 1),
            (if cur.ix + 1 < nx { Some(cur.ix + 1) } else { None }, Some(cur.iy), 1),
            (Some(cur.ix), cur.iy.checked_sub(1), 2),
            (Some(cur.ix), if cur.iy + 1 < ny { Some(cur.iy + 1) } else { None }, 2),
        ];

        for (next_ix_opt, next_iy_opt, next_dir) in neighbors {
            let (Some(nix), Some(niy)) = (next_ix_opt, next_iy_opt) else {
                continue;
            };
            let next_pos = Pos2::new(xs[nix], ys[niy]);
            if !segment_clear(cur_pos, next_pos, obstacles) {
                continue;
            }
            let seg_len = (next_pos.x - cur_pos.x).abs() + (next_pos.y - cur_pos.y).abs();
            let turn = if cur.dir != 0 && cur.dir != next_dir {
                bend_penalty
            } else {
                0.0
            };
            let ng = cur.g_cost + seg_len + turn;
            let n_idx = state_idx(nix, niy, next_dir);
            if ng + 1e-3 < best_g[n_idx] {
                best_g[n_idx] = ng;
                parent[n_idx] = Some(cur_idx);
                let h = (xs[goal_ix] - next_pos.x).abs() + (ys[goal_iy] - next_pos.y).abs();
                heap.push(AStarNode {
                    f_cost: ng + h,
                    g_cost: ng,
                    ix: nix,
                    iy: niy,
                    dir: next_dir,
                });
            }
        }
    }

    if let Some(mut idx) = goal_state {
        let mut rev_pts = Vec::new();
        loop {
            let cell = idx / 3;
            let ix = cell % nx;
            let iy = cell / nx;
            rev_pts.push(Pos2::new(xs[ix], ys[iy]));
            match parent[idx] {
                Some(p) => idx = p,
                None => break,
            }
        }
        rev_pts.reverse();
        return rev_pts;
    }

    // Fallback if endpoints are completely boxed in by overlapping user placements
    vec![start, elbow_hv, goal]
}

#[allow(clippy::too_many_arguments)]
fn compute_power_cord_path(
    sim: &Simulation,
    pl: &PowerLink,
    pa: Pos2,
    pb: Pos2,
    rack_rects: &HashMap<RackId, Rect>,
    node_rects: &HashMap<NodeId, Rect>,
    scene: &RoutingScene,
    lane: usize,
    canvas_rect: Rect,
    state: &CanvasState,
) -> CablePath {
    if !pl.waypoints.is_empty() {
        let mut controls = Vec::with_capacity(pl.waypoints.len() + 2);
        controls.push(pa);
        for wp in &pl.waypoints {
            controls.push(state.world_to_screen(canvas_rect, Pos2::new(wp.x, wp.y)));
        }
        controls.push(pb);
        return CablePath::from_waypoints(controls);
    }

    let zoom = state.zoom;
    let radius = 7.5 * zoom;
    let dev_a = sim.device(pl.source_node);
    let dev_b = sim.device(pl.target_node);
    let mount_a = dev_a.and_then(|d| d.rack_mount);
    let mount_b = dev_b.and_then(|d| d.rack_mount);
    let lane_off = (lane % 5) as f32 * 5.5 * zoom;

    let power_exit = |nid: NodeId, p: Pos2, mount: Option<sim_core::RackMount>, kind: Option<NodeKind>, is_source: bool| -> Pos2 {
        if let Some(m) = mount {
            if let Some(&r_rect) = rack_rects.get(&m.rack_id) {
                return Pos2::new(r_rect.left() - (11.0 + lane_off) * zoom, p.y);
            }
        }
        if kind == Some(NodeKind::CircuitBreaker) {
            if let Some(&d_rect) = node_rects.get(&nid) {
                return if is_source {
                    Pos2::new(d_rect.right() + (10.0 + lane_off) * zoom, p.y)
                } else {
                    Pos2::new(d_rect.left() - (10.0 + lane_off) * zoom, p.y)
                };
            }
        }
        if matches!(
            kind,
            Some(NodeKind::PowerSource | NodeKind::DieselGenerator)
        ) {
            if let Some(&d_rect) = node_rects.get(&nid) {
                return Pos2::new(d_rect.right() + (9.0 + lane_off) * zoom, p.y);
            }
        }
        if let Some(&d_rect) = node_rects.get(&nid) {
            return Pos2::new(p.x, d_rect.bottom() + (9.0 + lane_off) * zoom);
        }
        p
    };

    let exit_a = power_exit(pl.source_node, pa, mount_a, dev_a.map(|d| d.kind), true);
    let exit_b = power_exit(pl.target_node, pb, mount_b, dev_b.map(|d| d.kind), false);

    // Same-rack power cords share the rack's dedicated left AC bus straight between sockets
    if let (Some(ma), Some(mb)) = (mount_a, mount_b) {
        if ma.rack_id == mb.rack_id {
            let bus_x = exit_a.x.min(exit_b.x);
            return CablePath::from_orthogonal_rounded(
                &[pa, Pos2::new(bus_x, pa.y), Pos2::new(bus_x, pb.y), pb],
                radius,
            );
        }
    }

    let obstacles = scene.obstacles_for_wire(
        mount_a.map(|m| m.rack_id),
        mount_b.map(|m| m.rack_id),
        exit_a,
        exit_b,
    );
    let mut extra_xs = Vec::new();
    if let Some(m) = mount_a {
        if let Some(&r_rect) = rack_rects.get(&m.rack_id) {
            extra_xs.push(r_rect.left() - (11.0 + lane_off) * zoom);
        }
    }
    if let Some(m) = mount_b {
        if let Some(&r_rect) = rack_rects.get(&m.rack_id) {
            extra_xs.push(r_rect.left() - (11.0 + lane_off) * zoom);
        }
    }

    let mid_pts = route_orthogonal_shortest(exit_a, exit_b, &obstacles, &extra_xs, lane, zoom);
    let mut full = Vec::with_capacity(mid_pts.len() + 2);
    full.push(pa);
    full.extend(mid_pts);
    full.push(pb);
    CablePath::from_orthogonal_rounded(&full, radius)
}

/// Build the most direct obstacle-avoiding orthogonal path for a patch cable without crossing
/// device names, IP labels, rack headers, or port banks:
/// - Custom user `waypoints`: smooth Catmull-Rom spline through every handle.
/// - Default automatic routing: shortest orthogonal path using clean inter-U rack seams and
///   unobstructed corridors around every text-bearing card & chassis.
#[allow(clippy::too_many_arguments)]
fn compute_patch_cable_path(
    sim: &Simulation,
    link: &Link,
    pa: Pos2,
    pb: Pos2,
    rack_rects: &HashMap<RackId, Rect>,
    node_rects: &HashMap<NodeId, Rect>,
    scene: &RoutingScene,
    lane: usize,
    sub_a: usize,
    sub_b: usize,
    canvas_rect: Rect,
    state: &CanvasState,
) -> CablePath {
    if !link.waypoints.is_empty() {
        let mut controls = Vec::with_capacity(link.waypoints.len() + 2);
        controls.push(pa);
        for wp in &link.waypoints {
            controls.push(state.world_to_screen(canvas_rect, Pos2::new(wp.x, wp.y)));
        }
        controls.push(pb);
        return CablePath::from_waypoints(controls);
    }

    let zoom = state.zoom;
    let radius = 6.5 * zoom;
    let mount_a = sim.device(link.node_a).and_then(|d| d.rack_mount);
    let mount_b = sim.device(link.node_b).and_then(|d| d.rack_mount);

    let port_exit = |nid: NodeId,
                     p: Pos2,
                     other_p: Pos2,
                     mount: Option<sim_core::RackMount>,
                     sub: usize|
     -> Pos2 {
        let Some(&d_rect) = node_rects.get(&nid) else {
            return p;
        };
        if let Some(m) = mount {
            let seam_jitter = ((sub % 3) as f32 - 1.0) * 1.2 * zoom;
            // Exit toward whichever horizontal U-slot seam (top vs bottom) is closer to the target!
            if other_p.y < d_rect.top() - 1.0 * zoom {
                let top_off = if m.slot_u == 1 {
                    2.0 * zoom
                } else {
                    3.0 * zoom + seam_jitter
                };
                Pos2::new(p.x, d_rect.top() - top_off)
            } else {
                Pos2::new(p.x, d_rect.bottom() + 3.0 * zoom + seam_jitter)
            }
        } else {
            let drop = (8.5 + (lane % 4) as f32 * 5.0) * zoom;
            Pos2::new(p.x, d_rect.bottom() + drop)
        }
    };

    let exit_a = port_exit(link.node_a, pa, pb, mount_a, sub_a);
    let exit_b = port_exit(link.node_b, pb, pa, mount_b, sub_b);

    // Adjacent same-rack devices (e.g. 1U Router <-> 2U Switch) share the exact same U-slot seam:
    // snap both exit points to the shared seam Y for a direct, single-seam patch jumper!
    let (exit_a, exit_b) = match (mount_a, mount_b) {
        (Some(ma), Some(mb)) if ma.rack_id == mb.rack_id && (exit_a.y - exit_b.y).abs() <= 7.0 * zoom => {
            let shared_y = (exit_a.y + exit_b.y) * 0.5;
            (Pos2::new(exit_a.x, shared_y), Pos2::new(exit_b.x, shared_y))
        }
        _ => (exit_a, exit_b),
    };

    let obstacles = scene.obstacles_for_wire(
        mount_a.map(|m| m.rack_id),
        mount_b.map(|m| m.rack_id),
        exit_a,
        exit_b,
    );

    // Provide crisp vertical escape corridors just outside any endpoint rack's right/left rails
    let mut extra_xs = Vec::new();
    let lane_off = (lane % 6) as f32 * 6.5 * zoom;
    for m in [mount_a, mount_b].into_iter().flatten() {
        if let Some(&r_rect) = rack_rects.get(&m.rack_id) {
            extra_xs.push(r_rect.right() + (12.0 + lane_off) * zoom);
            extra_xs.push(r_rect.left() - (16.0 + lane_off) * zoom);
        }
    }

    let mid_pts = route_orthogonal_shortest(exit_a, exit_b, &obstacles, &extra_xs, lane, zoom);
    let mut full = Vec::with_capacity(mid_pts.len() + 2);
    full.push(pa);
    full.extend(mid_pts);
    full.push(pb);
    CablePath::from_orthogonal_rounded(&full, radius)
}

#[allow(clippy::too_many_arguments)]
fn draw_rack_cabinet(
    painter: &egui::Painter,
    rect: Rect,
    rack: &Rack,
    zoom: f32,
    is_selected: bool,
    is_hovered: bool,
    show_drop_hints: bool,
    snap_preview: Option<(u8, u8, bool)>,
) {
    let rounding = CornerRadius::same((8.0 * zoom).clamp(4.0, 12.0) as u8);

    // Cabinet drop shadow
    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 6.0 * zoom)),
        rounding,
        Color32::from_rgba_unmultiplied(0, 0, 0, 115),
    );

    // Selection glow
    if is_selected {
        painter.rect_stroke(
            rect.expand(3.5),
            CornerRadius::same((10.0 * zoom).clamp(5.0, 14.0) as u8),
            Stroke::new(3.5_f32, Color32::from_rgba_unmultiplied(56, 189, 248, 70)),
            StrokeKind::Middle,
        );
    }

    // Outer steel enclosure
    let border = if is_selected {
        Stroke::new(2.0_f32, theme::ACCENT_CYAN)
    } else if is_hovered {
        Stroke::new(1.6_f32, theme::BORDER_STRONG)
    } else {
        Stroke::new(1.3_f32, Color32::from_rgb(55, 68, 92))
    };
    painter.rect(
        rect,
        rounding,
        Color32::from_rgb(13, 18, 28),
        border,
        StrokeKind::Middle,
    );

    // Left AC Power Bus Channel + Right Cat6 Cable-Management Raceway trays
    let left_bus = Rect::from_min_max(
        Pos2::new(rect.left() - 36.0 * zoom, rect.top() + RACK_HEADER_H * zoom),
        Pos2::new(rect.left() - 2.0 * zoom, rect.bottom() - RACK_FOOTER_H * zoom),
    );
    painter.rect_filled(
        left_bus,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(36, 30, 18, 95),
    );
    painter.rect_stroke(
        left_bus,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(120, 95, 30, 90)),
        StrokeKind::Middle,
    );

    let chan_rect = Rect::from_min_max(
        Pos2::new(rect.right() + 2.0 * zoom, rect.top() + RACK_HEADER_H * zoom),
        Pos2::new(rect.right() + 44.0 * zoom, rect.bottom() - RACK_FOOTER_H * zoom),
    );
    painter.rect_filled(
        chan_rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(20, 29, 46, 105),
    );
    painter.rect_stroke(
        chan_rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(55, 70, 95, 95)),
        StrokeKind::Middle,
    );

    // Top Header Bar (draggable handle)
    let header_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), RACK_HEADER_H * zoom));
    painter.rect_filled(
        header_rect,
        CornerRadius {
            nw: (8.0 * zoom).clamp(4.0, 12.0) as u8,
            ne: (8.0 * zoom).clamp(4.0, 12.0) as u8,
            sw: 0,
            se: 0,
        },
        Color32::from_rgb(24, 33, 49),
    );
    painter.line_segment(
        [header_rect.left_bottom(), header_rect.right_bottom()],
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
    );

    // Rack power LED + Title + U-count badge
    painter.circle_filled(
        Pos2::new(header_rect.left() + 14.0 * zoom, header_rect.center().y),
        3.4 * zoom,
        theme::ACCENT_EMERALD,
    );
    if zoom >= 0.45 {
        let u_label = format!("{}U • 19\"", rack.u_slots);
        let right_x = header_rect.right() - 10.0 * zoom;
        let left_x = header_rect.left() + 25.0 * zoom;
        let total_w = (right_x - left_x).max(8.0);
        let u_w = draw_fitted_text(
            painter,
            Pos2::new(right_x, header_rect.center().y),
            Align2::RIGHT_CENTER,
            &u_label,
            FontId::monospace((9.5 * zoom).clamp(4.8, 13.0)),
            theme::TEXT_MUTED,
            total_w * 0.42,
        );
        draw_fitted_text(
            painter,
            Pos2::new(left_x, header_rect.center().y),
            Align2::LEFT_CENTER,
            &rack.name,
            FontId::monospace((11.5 * zoom).clamp(5.2, 16.0)),
            theme::TEXT_PRIMARY,
            (total_w - u_w - 6.0 * zoom).max(8.0),
        );
    }

    // Left & Right vertical steel rails
    let rail_w = RACK_RAIL_W * zoom;
    let bay_top = rect.top() + RACK_HEADER_H * zoom;
    let bay_bottom = rect.bottom() - RACK_FOOTER_H * zoom;
    let left_rail = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, bay_top),
        Pos2::new(rect.left() + rail_w, bay_bottom),
    );
    let right_rail = Rect::from_min_max(
        Pos2::new(rect.right() - rail_w, bay_top),
        Pos2::new(rect.right() - 1.0, bay_bottom),
    );
    let rail_col = Color32::from_rgb(20, 27, 40);
    painter.rect_filled(left_rail, CornerRadius::ZERO, rail_col);
    painter.rect_filled(right_rail, CornerRadius::ZERO, rail_col);

    // Individual U-slot bays + rail hole notches + U numbering
    for u in 1..=rack.u_slots {
        let slot_r = rack_slot_screen_rect(rect, zoom, u, 1);

        // Dark recessed empty bay
        painter.rect(
            slot_r,
            CornerRadius::same(3),
            Color32::from_rgb(9, 13, 21),
            Stroke::new(
                1.0_f32,
                if show_drop_hints {
                    Color32::from_rgb(45, 65, 92)
                } else {
                    Color32::from_rgb(25, 34, 50)
                },
            ),
            StrokeKind::Middle,
        );

        // U label on left steel rail + tiny cage-nut holes on right steel rail
        if zoom >= 0.55 {
            painter.text(
                Pos2::new(left_rail.center().x, slot_r.center().y),
                Align2::CENTER_CENTER,
                format!("{u}U"),
                FontId::monospace((8.8 * zoom).clamp(6.0, 12.0)),
                theme::TEXT_MUTED,
            );
            for dy in [-10.0, 0.0, 10.0] {
                let hole = Rect::from_center_size(
                    Pos2::new(right_rail.center().x, slot_r.center().y + dy * zoom),
                    Vec2::splat(2.8 * zoom),
                );
                painter.rect_filled(hole, CornerRadius::ZERO, Color32::from_rgb(44, 56, 76));
            }
            if show_drop_hints {
                painter.text(
                    slot_r.center(),
                    Align2::CENTER_CENTER,
                    format!("DROP INTO {u}U"),
                    FontId::monospace((9.0 * zoom).clamp(6.5, 12.0)),
                    Color32::from_rgba_unmultiplied(100, 116, 139, 145),
                );
            }
        }
    }

    // Bottom cabinet base feet
    let footer = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, bay_bottom),
        Pos2::new(rect.right() - 1.0, rect.bottom() - 1.0),
    );
    painter.rect_filled(footer, CornerRadius::same(2), Color32::from_rgb(22, 30, 44));

    // Snap Preview Highlight when dragging rack hardware over this rack!
    if let Some((start_u, height_u, valid)) = snap_preview {
        let preview_r = rack_slot_screen_rect(rect, zoom, start_u, height_u);
        let col = if valid {
            theme::ACCENT_EMERALD
        } else {
            theme::ACCENT_RED
        };
        painter.rect(
            preview_r,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 55),
            Stroke::new(2.2_f32, col),
            StrokeKind::Middle,
        );
        let msg = if valid {
            if height_u > 1 {
                format!("SNAP TO {start_u}U–{}U", start_u + height_u - 1)
            } else {
                format!("SNAP TO {start_u}U")
            }
        } else {
            "SLOT OCCUPIED / TOO SMALL".into()
        };
        painter.text(
            preview_r.center(),
            Align2::CENTER_CENTER,
            msg,
            FontId::monospace((10.5 * zoom).clamp(7.0, 14.0)),
            Color32::WHITE,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rack_mounted_device(
    painter: &egui::Painter,
    rect: Rect,
    dev: &Device,
    outlets_used: usize,
    ats_feeds: (Option<bool>, Option<bool>),
    zoom: f32,
    current_tick: u64,
    now_secs: f64,
    is_selected: bool,
    is_hovered: bool,
    is_ping_src: bool,
    is_being_reracked: bool,
    hovered_port: Option<PortId>,
    cable_from_port: Option<PortId>,
) {
    let is_passive = dev.kind.is_passive();
    let is_powered = is_passive || dev.is_powered();
    let base_accent = theme::device_accent_for(dev);
    let accent = if is_powered {
        base_accent
    } else {
        Color32::from_rgb(75, 85, 102)
    };

    if is_ping_src {
        let pulse = ((now_secs * 5.0).sin() * 0.5 + 0.5) as f32;
        painter.rect_stroke(
            rect.expand(3.0 + pulse * 4.0),
            CornerRadius::same(6),
            Stroke::new(
                2.0_f32,
                Color32::from_rgba_unmultiplied(59, 130, 246, (210.0 - pulse * 90.0) as u8),
            ),
            StrokeKind::Middle,
        );
        draw_pill_label(
            painter,
            Pos2::new(rect.center().x, rect.top() - 11.0),
            "PING SOURCE — CLICK TARGET",
            theme::ACCENT_BLUE,
        );
    }

    // Rack mounting ears extending slightly onto the steel rails
    let ear_w = 8.0 * zoom;
    let left_ear = Rect::from_min_max(
        Pos2::new(rect.left() - ear_w, rect.top() + 3.0 * zoom),
        Pos2::new(rect.left(), rect.bottom() - 3.0 * zoom),
    );
    let right_ear = Rect::from_min_max(
        Pos2::new(rect.right(), rect.top() + 3.0 * zoom),
        Pos2::new(rect.right() + ear_w, rect.bottom() - 3.0 * zoom),
    );
    let ear_col = Color32::from_rgb(36, 46, 66);
    painter.rect_filled(left_ear, CornerRadius::same(2), ear_col);
    painter.rect_filled(right_ear, CornerRadius::same(2), ear_col);
    // Metallic rack screws
    for ear in [left_ear, right_ear] {
        painter.circle_filled(
            Pos2::new(ear.center().x, ear.top() + 6.0 * zoom),
            1.9 * zoom,
            Color32::from_rgb(148, 163, 184),
        );
        painter.circle_filled(
            Pos2::new(ear.center().x, ear.bottom() - 6.0 * zoom),
            1.9 * zoom,
            Color32::from_rgb(148, 163, 184),
        );
    }

    // Chassis front faceplate (dimmed when unpowered)
    let bg = if is_being_reracked {
        Color32::from_rgba_unmultiplied(24, 34, 52, 110)
    } else if !is_powered {
        Color32::from_rgb(14, 18, 27)
    } else if is_hovered {
        theme::BG_CARD_HOVER
    } else {
        theme::BG_CARD
    };
    let border = if is_selected {
        Stroke::new(2.0_f32, accent)
    } else if is_hovered {
        Stroke::new(1.5_f32, theme::BORDER_STRONG)
    } else {
        Stroke::new(1.1_f32, Color32::from_rgb(56, 72, 98))
    };
    painter.rect(rect, CornerRadius::same(4), bg, border, StrokeKind::Middle);

    // Dedicated full-width passive hardware faceplates (BlankingPanel & CableManager)
    if matches!(dev.kind, NodeKind::BlankingPanel | NodeKind::CableManager) {
        let plate_bg = if is_being_reracked {
            Color32::from_rgba_unmultiplied(24, 34, 52, 110)
        } else if is_hovered {
            Color32::from_rgb(28, 37, 52)
        } else {
            Color32::from_rgb(19, 26, 38)
        };
        painter.rect(rect, CornerRadius::same(4), plate_bg, border, StrokeKind::Middle);

        let inner = rect.shrink2(Vec2::new(10.0 * zoom, 5.0 * zoom));
        if dev.kind == NodeKind::BlankingPanel {
            // Perforated / louvered airflow blanking plate with subtle centered etch
            let vent_col = Color32::from_rgb(10, 14, 22);
            let vent_hi = Color32::from_rgb(36, 46, 64);
            let left_zone = Rect::from_min_max(
                inner.min,
                Pos2::new(rect.center().x - rect.width() * 0.24, inner.bottom()),
            );
            let right_zone = Rect::from_min_max(
                Pos2::new(rect.center().x + rect.width() * 0.24, inner.top()),
                inner.max,
            );
            for zone in [left_zone, right_zone] {
                if zone.width() > 8.0 * zoom && zone.height() > 8.0 * zoom {
                    let cols = 7usize;
                    let rows = 3usize;
                    let cw = zone.width() / cols as f32;
                    let rh = zone.height() / rows as f32;
                    for r in 0..rows {
                        for c_i in 0..cols {
                            let slat = Rect::from_center_size(
                                Pos2::new(
                                    zone.left() + (c_i as f32 + 0.5) * cw,
                                    zone.top() + (r as f32 + 0.5) * rh,
                                ),
                                Vec2::new((cw * 0.62).max(2.0), (rh * 0.36).max(1.5)),
                            );
                            painter.rect_filled(slat, CornerRadius::same(1), vent_col);
                            painter.line_segment(
                                [
                                    Pos2::new(slat.left(), slat.bottom()),
                                    Pos2::new(slat.right(), slat.bottom()),
                                ],
                                Stroke::new(0.8_f32, vent_hi),
                            );
                        }
                    }
                }
            }
            if zoom >= 0.45 {
                draw_fitted_text(
                    painter,
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "1U BLANKING PANEL",
                    FontId::monospace((8.8 * zoom).clamp(4.6, 12.5)),
                    Color32::from_rgb(108, 124, 148),
                    rect.width() * 0.44,
                );
            }
        } else {
            // 1U Cable Manager: horizontal brushed tray + 5 sculpted D-ring cable organizer loops
            let tray = Rect::from_center_size(
                rect.center(),
                Vec2::new(inner.width(), (14.0 * zoom).min(inner.height() * 0.55)),
            );
            painter.rect_filled(tray, CornerRadius::same(2), Color32::from_rgb(12, 17, 26));
            painter.line_segment(
                [
                    Pos2::new(tray.left(), tray.top()),
                    Pos2::new(tray.right(), tray.top()),
                ],
                Stroke::new(1.0_f32, Color32::from_rgb(52, 66, 88)),
            );
            painter.line_segment(
                [
                    Pos2::new(tray.left(), tray.bottom()),
                    Pos2::new(tray.right(), tray.bottom()),
                ],
                Stroke::new(1.0_f32, Color32::from_rgb(52, 66, 88)),
            );

            // Brush grommet vertical bristle lines inside tray
            let bristles = 28usize;
            for i in 1..bristles {
                let bx = tray.left() + tray.width() * (i as f32 / bristles as f32);
                painter.line_segment(
                    [
                        Pos2::new(bx, tray.top() + 1.5 * zoom),
                        Pos2::new(bx, tray.bottom() - 1.5 * zoom),
                    ],
                    Stroke::new(0.8_f32, Color32::from_rgb(26, 36, 52)),
                );
            }

            // 5 horizontal D-ring organizer loops evenly spaced across faceplate
            let rings = 5usize;
            for i in 0..rings {
                let rx = inner.left() + inner.width() * ((i as f32 + 0.5) / rings as f32);
                let ring_r = Rect::from_center_size(
                    Pos2::new(rx, rect.center().y),
                    Vec2::new((26.0 * zoom).min(inner.width() / 6.5), (22.0 * zoom).min(inner.height() * 0.85)),
                );
                painter.rect_stroke(
                    ring_r,
                    CornerRadius::same(4),
                    Stroke::new((1.6 * zoom).clamp(1.0_f32, 2.4_f32), Color32::from_rgb(112, 130, 156)),
                    StrokeKind::Middle,
                );
                // Top mounting clip tab on each D-ring
                let clip = Rect::from_center_size(
                    Pos2::new(rx, ring_r.top()),
                    Vec2::new(8.0 * zoom, 3.0 * zoom),
                );
                painter.rect_filled(clip, CornerRadius::same(1), Color32::from_rgb(72, 88, 112));
            }
            if zoom >= 0.52 {
                let lbl_bg = Rect::from_center_size(
                    Pos2::new(rect.center().x, rect.bottom() - 6.5 * zoom),
                    Vec2::new(98.0 * zoom, 8.5 * zoom),
                );
                painter.rect_filled(lbl_bg, CornerRadius::same(2), plate_bg);
                draw_fitted_text(
                    painter,
                    lbl_bg.center(),
                    Align2::CENTER_CENTER,
                    "1U CABLE MANAGER",
                    FontId::monospace((7.4 * zoom).clamp(4.2, 10.5)),
                    Color32::from_rgb(122, 138, 162),
                    lbl_bg.width() - 4.0 * zoom,
                );
            }
        }
        return;
    }

    // Left colored LED bezel strip
    let strip = Rect::from_min_size(
        Pos2::new(rect.left() + 2.0, rect.top() + 3.0 * zoom),
        Vec2::new((4.0 * zoom).max(2.0), rect.height() - 6.0 * zoom),
    );
    painter.rect_filled(strip, CornerRadius::same(2), accent);

    // Left faceplate identity section (Name + Role + IP + hardware accents)
    let text_x = rect.left() + 12.0 * zoom;
    if zoom >= 0.45 {
        let badge = match dev.kind {
            NodeKind::Server => dev
                .server_role
                .unwrap_or(ServerRole::Web)
                .rack_badge()
                .to_string(),
            NodeKind::Nas => {
                if let Some(cfg) = &dev.nas_config {
                    format!("2U NAS {}TB", cfg.capacity_tb)
                } else {
                    "2U NAS".into()
                }
            }
            NodeKind::San => {
                if let Some(cfg) = &dev.nas_config {
                    format!("2U SAN {}TB", cfg.capacity_tb)
                } else {
                    "2U SAN".into()
                }
            }
            NodeKind::ObjectStorage => {
                if let Some(cfg) = &dev.nas_config {
                    format!("1U S3 {}TB", cfg.capacity_tb)
                } else {
                    "1U OBJ".into()
                }
            }
            NodeKind::DiskShelf => {
                if let Some(cfg) = &dev.nas_config {
                    format!("2U JBOD {}TB", cfg.capacity_tb)
                } else {
                    "2U JBOD".into()
                }
            }
            NodeKind::BackupAppliance => {
                if let Some(cfg) = &dev.nas_config {
                    format!("2U LTO {}TB", cfg.capacity_tb)
                } else {
                    "2U BKP".into()
                }
            }
            NodeKind::Nvr => {
                if let Some(cfg) = &dev.nas_config {
                    format!("2U NVR {}TB", cfg.capacity_tb)
                } else {
                    "2U NVR".into()
                }
            }
            NodeKind::Switch => "1U L2".into(),
            NodeKind::CoreSwitch => "2U 24P".into(),
            NodeKind::ModularCoreSwitch => "4U CORE".into(),
            NodeKind::AggregationSwitch => "1U 12SFP".into(),
            NodeKind::SanSwitch => "1U 8P FC".into(),
            NodeKind::InfinibandSwitch => "1U 12P IB".into(),
            NodeKind::PatchPanel => "PASSIVE 12P".into(),
            NodeKind::PoeSwitch => "1U PoE+".into(),
            NodeKind::PoeCoreSwitch => "2U PoE++".into(),
            NodeKind::Router => "1U L3".into(),
            NodeKind::Firewall => "1U FW".into(),
            NodeKind::DdosWaf => "2U WAF".into(),
            NodeKind::LoadBalancer => "1U ADC".into(),
            NodeKind::WlanController => "1U WLC".into(),
            NodeKind::VoipPbx => "1U PBX".into(),
            NodeKind::TerminalServer => "1U TTY".into(),
            NodeKind::KvmSwitch => "1U KVM".into(),
            NodeKind::CmtsDslam => "2U CMTS".into(),
            NodeKind::EnvSensorBar => "1U ENV".into(),
            NodeKind::Hsm => "FIPS 140-3".into(),
            NodeKind::PtpClock => "1U PTP".into(),
            NodeKind::AiTrainingNode => "1400W GPU".into(),
            NodeKind::Ups => {
                if dev.power.on_battery {
                    format!("2U BAT {:.0}%", dev.power.battery_pct)
                } else {
                    format!("2U UPS {:.0}%", dev.power.battery_pct)
                }
            }
            NodeKind::Pdu => format!("1U PDU {}/8", outlets_used),
            NodeKind::Ats => format!("1U ATS {}/6", outlets_used),
            _ => "1U".into(),
        };
        let id_right = rect.left() + rect.width() * 0.415 - 4.0 * zoom;
        let row_w = (id_right - text_x).max(8.0);
        let badge_text = if !is_powered && !is_passive {
            if dev.power.tripped {
                "TRIPPED".to_string()
            } else {
                "NO PWR".to_string()
            }
        } else {
            badge
        };
        let badge_w = draw_fitted_text(
            painter,
            Pos2::new(id_right, rect.top() + 12.5 * zoom),
            Align2::RIGHT_CENTER,
            &badge_text,
            FontId::monospace((7.8 * zoom).clamp(4.4, 11.0)),
            if !is_powered && !is_passive {
                theme::ACCENT_RED
            } else {
                accent
            },
            row_w * 0.54,
        );
        let title_max_w = (row_w - badge_w - 5.0 * zoom).max(8.0);
        draw_fitted_text(
            painter,
            Pos2::new(text_x, rect.top() + 12.5 * zoom),
            Align2::LEFT_CENTER,
            &dev.name,
            FontId::proportional((11.8 * zoom).clamp(5.0, 16.5)),
            if is_powered {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
            title_max_w,
        );

        let sub = if dev.kind == NodeKind::PatchPanel {
            "12P RJ45 Pass-Through".into()
        } else if dev.kind == NodeKind::Ups {
            if dev.power.on_battery {
                format!("BAT • {}W/{}W", dev.power.current_load_watts, dev.power.max_watts)
            } else if is_powered {
                format!("ONLINE • {}W/{}W", dev.power.current_load_watts, dev.power.max_watts)
            } else {
                "OFFLINE • 0W".into()
            }
        } else if dev.kind == NodeKind::Pdu {
            format!("{}W / {}W", dev.power.current_load_watts, dev.power.max_watts)
        } else if dev.kind == NodeKind::Ats {
            format!(
                "{}W / {}W • {}/6 OUT",
                dev.power.current_load_watts, dev.power.max_watts, outlets_used
            )
        } else if matches!(dev.kind, NodeKind::PoeSwitch | NodeKind::PoeCoreSwitch) {
            format!(
                "PoE {}/{}W • {} MACs",
                dev.power.poe_load_watts,
                dev.power.poe_budget_watts,
                dev.mac_table.entries.len(),
            )
        } else if dev.kind == NodeKind::SanSwitch {
            format!(
                "FC Optical • {} MACs",
                dev.mac_table.entries.len(),
            )
        } else if dev.kind == NodeKind::InfinibandSwitch {
            format!(
                "400G NDR • {} MACs",
                dev.mac_table.entries.len(),
            )
        } else if dev.kind.is_layer2_switch() {
            format!(
                "{} MACs • {}W",
                dev.mac_table.entries.len(),
                if is_powered { dev.power_draw_watts() } else { 0 }
            )
        } else if let Some(ip) = dev.primary_ip() {
            let extra = dev.ports.iter().filter(|p| p.ip.is_some()).count();
            if extra > 1 {
                format!("{ip} (+{})", extra - 1)
            } else {
                ip.to_string()
            }
        } else if dev.kind.is_storage() {
            dev.nas_config
                .as_ref()
                .map(|c| c.raid_level.clone())
                .unwrap_or_else(|| "Unconfigured".into())
        } else {
            match dev.kind {
                NodeKind::DdosWaf => format!("WAF • {} ACL rules", dev.firewall.rules.len()),
                NodeKind::ModularCoreSwitch => format!(
                    "24P L3 Core • {}W",
                    if is_powered { dev.power_draw_watts() } else { 0 }
                ),
                NodeKind::AiTrainingNode => "8× GPU • NVLink • 1400W".into(),
                NodeKind::EnvSensorBar => "Rack Temp/RH Sensor".into(),
                NodeKind::PtpClock => "Grandmaster Clock".into(),
                NodeKind::Hsm => "Crypto Vault Module".into(),
                NodeKind::TerminalServer => "RS-232 Console (6×TTY)".into(),
                NodeKind::KvmSwitch => "4-Port Console KVM".into(),
                NodeKind::LoadBalancer => "L4/L7 ADC Balancer".into(),
                NodeKind::WlanController => "Wireless Controller".into(),
                NodeKind::VoipPbx => "SIP / FXO Gateway".into(),
                NodeKind::CmtsDslam => "DOCSIS / DSLAM".into(),
                _ => "Unconfigured".into(),
            }
        };

        let sub_y = if dev.rack_units().unwrap_or(1) == 1 {
            rect.top() + 24.5 * zoom
        } else {
            rect.top() + 28.0 * zoom
        };
        let show_stp_root = dev.kind.is_layer2_switch()
            && dev.stp_enabled
            && dev.stp_is_root
            && is_powered;
        if show_stp_root {
            let tag_font = FontId::monospace((6.8 * zoom).clamp(4.2, 9.8));
            let tag_max_w = (row_w * 0.46).max(12.0);
            let tag_galley =
                painter.layout_no_wrap("STP ROOT".to_string(), tag_font.clone(), theme::ACCENT_EMERALD);
            let tag_w = (tag_galley.size().x + 5.0 * zoom).min(tag_max_w);
            let tag_h = (9.6 * zoom).clamp(5.6, 13.5);
            let tag_rect = Rect::from_min_size(
                Pos2::new(text_x, sub_y - tag_h * 0.5),
                Vec2::new(tag_w, tag_h),
            );
            painter.rect(
                tag_rect,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(16, 185, 129, 34),
                Stroke::new(0.9_f32, theme::ACCENT_EMERALD),
                StrokeKind::Middle,
            );
            draw_fitted_text(
                painter,
                tag_rect.center(),
                Align2::CENTER_CENTER,
                "STP ROOT",
                tag_font,
                theme::ACCENT_EMERALD,
                (tag_w - 3.0 * zoom).max(6.0),
            );
            let rem_x = tag_rect.right() + 4.0 * zoom;
            let rem_w = (row_w - tag_w - 4.0 * zoom).max(0.0);
            if rem_w >= 12.0 {
                draw_fitted_text(
                    painter,
                    Pos2::new(rem_x, sub_y),
                    Align2::LEFT_CENTER,
                    &sub,
                    FontId::monospace((8.2 * zoom).clamp(4.4, 11.8)),
                    theme::TEXT_SECONDARY,
                    rem_w,
                );
            }
        } else {
            draw_fitted_text(
                painter,
                Pos2::new(text_x, sub_y),
                Align2::LEFT_CENTER,
                &sub,
                FontId::monospace((8.6 * zoom).clamp(4.4, 12.2)),
                theme::TEXT_SECONDARY,
                row_w,
            );
        }

        // Specialized front-panel hardware graphics in the lower bay (reflecting configured drive_bays!)
        let panel_w = row_w.max(10.0);
        match dev.kind {
            NodeKind::Nas => {
                // Exact configured drive_bays (2..=16) rendered as hot-swap HDD caddies with latch & LED
                let bays = dev
                    .nas_config
                    .as_ref()
                    .map(|c| c.drive_bays.clamp(2, 16))
                    .unwrap_or(6) as usize;
                let rows = if bays <= 8 { 1usize } else { 2usize };
                let cols = bays.div_ceil(rows);
                let bay_top = rect.top() + rect.height() * 0.44;
                let total_h = rect.height() * 0.48;
                let gap_x = (if cols > 6 { 2.0 } else { 3.0 }) * zoom;
                let gap_y = 2.5 * zoom;
                let caddy_w = ((panel_w - gap_x * (cols.saturating_sub(1)) as f32) / cols as f32)
                    .max(3.5 * zoom);
                let caddy_h = ((total_h - gap_y * (rows.saturating_sub(1)) as f32) / rows as f32)
                    .max(6.0 * zoom);
                for i in 0..bays {
                    let row = i / cols;
                    let col = i % cols;
                    let cx = text_x + col as f32 * (caddy_w + gap_x);
                    let cy = bay_top + row as f32 * (caddy_h + gap_y);
                    let caddy = Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(caddy_w, caddy_h));
                    painter.rect(
                        caddy,
                        CornerRadius::same(2),
                        Color32::from_rgb(10, 15, 24),
                        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                        StrokeKind::Middle,
                    );
                    if caddy_h >= 12.0 * zoom {
                        painter.line_segment(
                            [
                                Pos2::new(caddy.left() + 2.0 * zoom, caddy.top() + 4.5 * zoom),
                                Pos2::new(caddy.right() - 2.0 * zoom, caddy.top() + 4.5 * zoom),
                            ],
                            Stroke::new(1.2_f32, theme::BORDER_STRONG),
                        );
                    }
                    let active = is_powered && (current_tick / 6 + i as u64).is_multiple_of(3);
                    painter.circle_filled(
                        Pos2::new(caddy.center().x, caddy.bottom() - (3.5 * zoom).min(caddy_h * 0.3)),
                        (1.6 * zoom).min(caddy_w * 0.25),
                        if !is_powered {
                            Color32::from_rgb(35, 44, 58)
                        } else if active {
                            theme::ACCENT_GREEN
                        } else {
                            accent
                        },
                    );
                }
            }
            NodeKind::San => {
                // Exact configured drive_bays (2..=16) rendered as enterprise SAN NVMe sleds
                let bays = dev
                    .nas_config
                    .as_ref()
                    .map(|c| c.drive_bays.clamp(2, 16))
                    .unwrap_or(12) as usize;
                let rows = if bays <= 4 {
                    1usize
                } else if bays <= 10 {
                    2usize
                } else {
                    3usize
                };
                let cols = bays.div_ceil(rows);
                let start_y = rect.top() + rect.height() * 0.44;
                let total_h = rect.height() * 0.48;
                let gap = 2.2 * zoom;
                let cell_w = ((panel_w - gap * (cols.saturating_sub(1)) as f32) / cols as f32)
                    .max(4.0 * zoom);
                let cell_h = ((total_h - gap * (rows.saturating_sub(1)) as f32) / rows as f32)
                    .max(5.5 * zoom);
                for i in 0..bays {
                    let row = i / cols;
                    let col = i % cols;
                    let cx = text_x + col as f32 * (cell_w + gap);
                    let cy = start_y + row as f32 * (cell_h + gap);
                    let sled = Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(cell_w, cell_h));
                    painter.rect(
                        sled,
                        CornerRadius::same(2),
                        Color32::from_rgb(10, 16, 26),
                        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                        StrokeKind::Middle,
                    );
                    let hot = is_powered && (current_tick / 5 + i as u64).is_multiple_of(4);
                    painter.circle_filled(
                        Pos2::new(sled.right() - (2.8 * zoom).min(cell_w * 0.3), sled.center().y),
                        (1.4 * zoom).min(cell_h * 0.28),
                        if !is_powered {
                            Color32::from_rgb(35, 44, 58)
                        } else if hot {
                            theme::ACCENT_CYAN
                        } else {
                            theme::ACCENT_GREEN
                        },
                    );
                }
            }
            NodeKind::ObjectStorage => {
                // 1U Object storage node: exact configured drive_bays (2..=16) as compact front NVMe sleds
                let bays = dev
                    .nas_config
                    .as_ref()
                    .map(|c| c.drive_bays.clamp(2, 16))
                    .unwrap_or(4) as usize;
                let rows = if bays <= 8 { 1usize } else { 2usize };
                let cols = bays.div_ceil(rows);
                let gap_x = (if cols > 6 { 1.8 } else { 2.5 }) * zoom;
                let gap_y = 1.6 * zoom;
                let total_h = if rows == 1 { 6.0 * zoom } else { 10.5 * zoom };
                let start_y = rect.bottom() - total_h - 3.5 * zoom;
                let sled_w = ((panel_w - gap_x * (cols.saturating_sub(1)) as f32) / cols as f32)
                    .max(3.5 * zoom);
                let sled_h = ((total_h - gap_y * (rows.saturating_sub(1)) as f32) / rows as f32)
                    .max(3.5 * zoom);
                for i in 0..bays {
                    let row = i / cols;
                    let col = i % cols;
                    let sx = text_x + col as f32 * (sled_w + gap_x);
                    let sy = start_y + row as f32 * (sled_h + gap_y);
                    let sled = Rect::from_min_size(Pos2::new(sx, sy), Vec2::new(sled_w, sled_h));
                    painter.rect(
                        sled,
                        CornerRadius::same(1),
                        Color32::from_rgb(10, 16, 26),
                        Stroke::new(1.0_f32, if is_powered { accent } else { theme::BORDER_SUBTLE }),
                        StrokeKind::Middle,
                    );
                }
            }
            NodeKind::DiskShelf => {
                // Exact configured drive_bays (2..=16) rendered in an auto-balanced JBOD drive matrix
                let bays = dev
                    .nas_config
                    .as_ref()
                    .map(|c| c.drive_bays.clamp(2, 16))
                    .unwrap_or(12) as usize;
                let rows = if bays <= 4 {
                    1usize
                } else if bays <= 8 {
                    2usize
                } else if bays <= 12 {
                    3usize
                } else {
                    4usize
                };
                let cols = bays.div_ceil(rows);
                let start_y = rect.top() + rect.height() * 0.44;
                let total_h = rect.height() * 0.48;
                let gap = 2.2 * zoom;
                let cell_w = ((panel_w - gap * (cols.saturating_sub(1)) as f32) / cols as f32)
                    .max(4.0 * zoom);
                let cell_h = ((total_h - gap * (rows.saturating_sub(1)) as f32) / rows as f32)
                    .max(5.0 * zoom);
                for i in 0..bays {
                    let row = i / cols;
                    let col = i % cols;
                    let cx = text_x + col as f32 * (cell_w + gap);
                    let cy = start_y + row as f32 * (cell_h + gap);
                    let bay = Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(cell_w, cell_h));
                    painter.rect(
                        bay,
                        CornerRadius::same(1),
                        Color32::from_rgb(10, 15, 24),
                        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                        StrokeKind::Middle,
                    );
                    let led = if !is_powered {
                        Color32::from_rgb(35, 44, 58)
                    } else if (current_tick / 8 + i as u64).is_multiple_of(5) {
                        theme::ACCENT_AMBER
                    } else {
                        theme::ACCENT_GREEN
                    };
                    painter.circle_filled(
                        Pos2::new(bay.left() + (3.2 * zoom).min(cell_w * 0.3), bay.center().y),
                        (1.3 * zoom).min(cell_h * 0.28),
                        led,
                    );
                }
            }
            NodeKind::BackupAppliance => {
                // 2U LTO Tape Library: magazine showing exact configured tape cartridge slots + dual tape reels!
                let bays = dev
                    .nas_config
                    .as_ref()
                    .map(|c| c.drive_bays.clamp(2, 16))
                    .unwrap_or(8) as usize;
                let bay_y = rect.top() + rect.height() * 0.44;
                let mag_h = rect.height() * 0.47;
                let mag_w = (panel_w * 0.50).max(28.0 * zoom);
                let mag = Rect::from_min_size(Pos2::new(text_x, bay_y), Vec2::new(mag_w, mag_h));
                painter.rect(
                    mag,
                    CornerRadius::same(3),
                    Color32::from_rgb(10, 15, 24),
                    Stroke::new(1.1_f32, accent),
                    StrokeKind::Middle,
                );
                // Render exact `bays` tape cartridge slots inside the magazine
                let cols = if bays <= 8 { 1usize } else { 2usize };
                let rows = bays.div_ceil(cols);
                let pad = 3.0 * zoom;
                let gap = 1.6 * zoom;
                let inner_w = (mag_w - pad * 2.0).max(4.0);
                let inner_h = (mag_h - pad * 2.0).max(4.0);
                let slot_w = ((inner_w - gap * (cols.saturating_sub(1)) as f32) / cols as f32).max(2.0);
                let slot_h = ((inner_h - gap * (rows.saturating_sub(1)) as f32) / rows as f32).max(1.8);
                for i in 0..bays {
                    let row = i / cols;
                    let col = i % cols;
                    let sx = mag.left() + pad + col as f32 * (slot_w + gap);
                    let sy = mag.top() + pad + row as f32 * (slot_h + gap);
                    let cart = Rect::from_min_size(Pos2::new(sx, sy), Vec2::new(slot_w, slot_h));
                    painter.rect_filled(
                        cart,
                        CornerRadius::same(1),
                        if is_powered {
                            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 120)
                        } else {
                            Color32::from_rgb(35, 44, 58)
                        },
                    );
                }
                // Dual tape reels beside magazine
                let reels_left = mag.right() + 6.0 * zoom;
                let reels_w = (text_x + panel_w - reels_left).max(16.0 * zoom);
                let reel_y = bay_y + mag_h * 0.5;
                let reel_r = (reels_w * 0.21).min(mag_h * 0.36).max(3.5 * zoom);
                let r1 = Pos2::new(reels_left + reels_w * 0.26, reel_y);
                let r2 = Pos2::new(reels_left + reels_w * 0.74, reel_y);
                let rs = Stroke::new(1.4 * zoom, accent);
                painter.circle(r1, reel_r, Color32::from_rgb(10, 15, 24), rs);
                painter.circle(r2, reel_r, Color32::from_rgb(10, 15, 24), rs);
                painter.circle_filled(r1, (2.2 * zoom).min(reel_r * 0.35), accent);
                painter.circle_filled(r2, (2.2 * zoom).min(reel_r * 0.35), accent);
                painter.line_segment(
                    [r1 + Vec2::new(0.0, -reel_r), r2 + Vec2::new(0.0, -reel_r)],
                    Stroke::new(1.1 * zoom, theme::TEXT_SECONDARY),
                );
            }
            NodeKind::CoreSwitch | NodeKind::PoeCoreSwitch => {
                // 2U 24-port switch identity panel: live 3x8 port link-status mini-map + PoE load bar
                let start_y = rect.top() + rect.height() * 0.45;
                let map_h = if dev.kind == NodeKind::PoeCoreSwitch {
                    rect.height() * 0.30
                } else {
                    rect.height() * 0.42
                };
                let cols = 8usize;
                let rows = 3usize;
                let gap = 2.2 * zoom;
                let cell_w = ((panel_w - gap * (cols - 1) as f32) / cols as f32).max(3.0 * zoom);
                let cell_h = ((map_h - gap * (rows - 1) as f32) / rows as f32).max(3.0 * zoom);
                for (i, p) in dev.ports.iter().take(24).enumerate() {
                    let row = i / cols;
                    let col = i % cols;
                    let cx = text_x + col as f32 * (cell_w + gap);
                    let cy = start_y + row as f32 * (cell_h + gap);
                    let tile = Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(cell_w, cell_h));
                    let col_fill = if !is_powered {
                        Color32::from_rgb(24, 30, 42)
                    } else if p.admin_up && p.stp_role.is_blocking() {
                        theme::ACCENT_AMBER
                    } else if p.last_activity_tick.is_some_and(|t| current_tick.saturating_sub(t) <= 10) {
                        theme::ACCENT_CYAN
                    } else if p.link_id.is_some() {
                        theme::ACCENT_GREEN
                    } else {
                        Color32::from_rgb(28, 39, 58)
                    };
                    painter.rect_filled(tile, CornerRadius::same(1), col_fill);
                }
                if dev.kind == NodeKind::PoeCoreSwitch {
                    let bar_y = rect.bottom() - 12.0 * zoom;
                    let bar_bg = Rect::from_min_size(Pos2::new(text_x, bar_y), Vec2::new(panel_w, 6.0 * zoom));
                    painter.rect_filled(bar_bg, CornerRadius::same(2), Color32::from_rgb(20, 28, 44));
                    let frac = if dev.power.poe_budget_watts > 0 {
                        (dev.power.poe_load_watts as f32 / dev.power.poe_budget_watts as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    if is_powered && frac > 0.0 {
                        painter.rect_filled(
                            Rect::from_min_size(bar_bg.min, Vec2::new(bar_bg.width() * frac, bar_bg.height())),
                            CornerRadius::same(2),
                            theme::ACCENT_POWER_LIVE,
                        );
                    }
                }
            }
            NodeKind::Ups => {
                // 2U Rack UPS: illuminated LCD battery charge & load meter
                let lcd = Rect::from_min_size(
                    Pos2::new(text_x, rect.top() + rect.height() * 0.48),
                    Vec2::new(rect.width() * 0.36, rect.height() * 0.40),
                );
                painter.rect(
                    lcd,
                    CornerRadius::same(3),
                    Color32::from_rgb(8, 13, 22),
                    Stroke::new(1.1_f32, if is_powered { accent } else { theme::BORDER_SUBTLE }),
                    StrokeKind::Middle,
                );
                let bat_bar_bg = Rect::from_min_max(
                    Pos2::new(lcd.left() + 6.0 * zoom, lcd.top() + 7.0 * zoom),
                    Pos2::new(lcd.right() - 6.0 * zoom, lcd.top() + 16.0 * zoom),
                );
                painter.rect_filled(bat_bar_bg, CornerRadius::same(2), Color32::from_rgb(24, 34, 52));
                let frac = (dev.power.battery_pct / 100.0).clamp(0.0, 1.0);
                if frac > 0.0 {
                    let fill_r = Rect::from_min_size(
                        bat_bar_bg.min,
                        Vec2::new(bat_bar_bg.width() * frac, bat_bar_bg.height()),
                    );
                    let bcol = if dev.power.battery_pct < 20.0 {
                        theme::ACCENT_RED
                    } else if dev.power.on_battery {
                        theme::ACCENT_POWER_BATTERY
                    } else {
                        theme::ACCENT_GREEN
                    };
                    painter.rect_filled(fill_r, CornerRadius::same(2), bcol);
                }
                let load_bg = Rect::from_min_max(
                    Pos2::new(lcd.left() + 6.0 * zoom, lcd.bottom() - 13.0 * zoom),
                    Pos2::new(lcd.right() - 6.0 * zoom, lcd.bottom() - 6.0 * zoom),
                );
                painter.rect_filled(load_bg, CornerRadius::same(2), Color32::from_rgb(24, 34, 52));
                let lfrac = if dev.power.max_watts > 0 {
                    (dev.power.current_load_watts as f32 / dev.power.max_watts as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if is_powered && lfrac > 0.0 {
                    let fill_l = Rect::from_min_size(
                        load_bg.min,
                        Vec2::new(load_bg.width() * lfrac, load_bg.height()),
                    );
                    painter.rect_filled(fill_l, CornerRadius::same(2), theme::ACCENT_POWER_LIVE);
                }
            }
            NodeKind::Pdu => {
                // 1U Rack PDU: 8 physical AC outlet status indicators along bottom bar
                let y = rect.bottom() - 9.0 * zoom;
                for i in 0..8 {
                    let ox = text_x + i as f32 * 12.5 * zoom;
                    let outlet =
                        Rect::from_min_size(Pos2::new(ox, y), Vec2::new(9.5 * zoom, 5.5 * zoom));
                    let filled = i < outlets_used;
                    let col = if !is_powered {
                        Color32::from_rgb(28, 34, 46)
                    } else if filled {
                        theme::ACCENT_POWER_LIVE
                    } else {
                        Color32::from_rgb(45, 58, 78)
                    };
                    painter.rect_filled(outlet, CornerRadius::same(1), col);
                }
            }
            NodeKind::Server => match dev.server_role.unwrap_or(ServerRole::Web) {
                ServerRole::Database | ServerRole::Generic => {
                    // 4 horizontal enterprise NVMe drive sleds
                    let bay_y = rect.top() + rect.height() * 0.66;
                    for i in 0..4 {
                        let bx = text_x + i as f32 * 26.0 * zoom;
                        let bay = Rect::from_min_size(
                            Pos2::new(bx, bay_y),
                            Vec2::new(22.0 * zoom, 16.0 * zoom),
                        );
                        painter.rect(
                            bay,
                            CornerRadius::same(2),
                            Color32::from_rgb(11, 16, 26),
                            Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                            StrokeKind::Middle,
                        );
                        let blink = (current_tick / 7 + i as u64).is_multiple_of(2);
                        painter.circle_filled(
                            Pos2::new(bay.right() - 4.0 * zoom, bay.center().y),
                            1.7 * zoom,
                            if blink { theme::ACCENT_GREEN } else { accent },
                        );
                    }
                }
                ServerRole::Hypervisor => {
                    // 2x4 VM cluster status tiles pulsing gently
                    let start_y = rect.top() + rect.height() * 0.50;
                    for row in 0..2 {
                        for col in 0..4 {
                            let tx = text_x + col as f32 * 25.0 * zoom;
                            let ty = start_y + row as f32 * 16.0 * zoom;
                            let tile = Rect::from_min_size(
                                Pos2::new(tx, ty),
                                Vec2::new(21.0 * zoom, 12.0 * zoom),
                            );
                            let pulse = (current_tick / 10 + (row * 4 + col) as u64).is_multiple_of(3);
                            let fill = if pulse {
                                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 85)
                            } else {
                                Color32::from_rgb(13, 19, 31)
                            };
                            painter.rect(
                                tile,
                                CornerRadius::same(2),
                                fill,
                                Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                                StrokeKind::Middle,
                            );
                        }
                    }
                }
                ServerRole::Web | ServerRole::Dns | ServerRole::App => {
                    // Slim 1U blade: subtle ventilation dots along bottom edge
                    let dot_y = rect.bottom() - 7.0 * zoom;
                    for i in 0..8 {
                        painter.circle_filled(
                            Pos2::new(text_x + i as f32 * 7.0 * zoom, dot_y),
                            1.2 * zoom,
                            Color32::from_rgb(51, 65, 85),
                        );
                    }
                }
            },
            NodeKind::Nvr => {
                // 2U Dedicated NVR: dynamic visual drive bays from `nas_config` + pulsing red REC indicator!
                let bays = dev
                    .nas_config
                    .as_ref()
                    .map(|c| c.drive_bays.clamp(2, 16))
                    .unwrap_or(8) as usize;
                let rows = if bays <= 8 { 1usize } else { 2usize };
                let cols = bays.div_ceil(rows);
                let bay_top = rect.top() + rect.height() * 0.44;
                let total_h = rect.height() * 0.48;
                let gap_x = (if cols > 6 { 2.0 } else { 2.8 }) * zoom;
                let gap_y = 2.4 * zoom;
                let caddy_w = ((panel_w - gap_x * (cols.saturating_sub(1)) as f32) / cols as f32)
                    .max(3.5 * zoom);
                let caddy_h = ((total_h - gap_y * (rows.saturating_sub(1)) as f32) / rows as f32)
                    .max(6.0 * zoom);
                for i in 0..bays {
                    let row = i / cols;
                    let col = i % cols;
                    let cx = text_x + col as f32 * (caddy_w + gap_x);
                    let cy = bay_top + row as f32 * (caddy_h + gap_y);
                    let caddy = Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(caddy_w, caddy_h));
                    painter.rect(
                        caddy,
                        CornerRadius::same(2),
                        Color32::from_rgb(10, 15, 24),
                        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                        StrokeKind::Middle,
                    );
                    if caddy_h >= 12.0 * zoom {
                        painter.line_segment(
                            [
                                Pos2::new(caddy.left() + 2.0 * zoom, caddy.top() + 4.5 * zoom),
                                Pos2::new(caddy.right() - 2.0 * zoom, caddy.top() + 4.5 * zoom),
                            ],
                            Stroke::new(1.2_f32, accent),
                        );
                    }
                    let rec_active = is_powered && (current_tick / 5 + i as u64).is_multiple_of(3);
                    painter.circle_filled(
                        Pos2::new(
                            caddy.center().x,
                            caddy.bottom() - (3.5 * zoom).min(caddy_h * 0.3),
                        ),
                        (1.6 * zoom).min(caddy_w * 0.25),
                        if !is_powered {
                            Color32::from_rgb(35, 44, 58)
                        } else if rec_active {
                            theme::ACCENT_RED
                        } else {
                            theme::ACCENT_GREEN
                        },
                    );
                }
            }
            NodeKind::PatchPanel => {
                // 1U Passive Patch Panel: brushed steel designation strip with 12 index ticks
                let bar = Rect::from_min_size(
                    Pos2::new(text_x, rect.bottom() - 10.0 * zoom),
                    Vec2::new(panel_w, 6.0 * zoom),
                );
                painter.rect(
                    bar,
                    CornerRadius::same(1),
                    Color32::from_rgb(16, 22, 34),
                    Stroke::new(0.9_f32, Color32::from_rgb(71, 85, 105)),
                    StrokeKind::Middle,
                );
                for i in 0..12 {
                    let tx = bar.left() + bar.width() * ((i as f32 + 0.5) / 12.0);
                    painter.line_segment(
                        [
                            Pos2::new(tx, bar.top() + 1.5 * zoom),
                            Pos2::new(tx, bar.bottom() - 1.5 * zoom),
                        ],
                        Stroke::new(1.0_f32, Color32::from_rgb(100, 116, 139)),
                    );
                }
            }
            NodeKind::AggregationSwitch => {
                // 1U 12-port SFP+ Aggregation Switch: 12 miniature fiber link status LEDs
                let y = rect.bottom() - 8.0 * zoom;
                let step = (panel_w / 12.0).max(4.0 * zoom);
                for (i, p) in dev.ports.iter().take(12).enumerate() {
                    let cx = text_x + (i as f32 + 0.5) * step;
                    let col = if !is_powered {
                        Color32::from_rgb(28, 34, 46)
                    } else if p.admin_up && p.stp_role.is_blocking() {
                        theme::ACCENT_AMBER
                    } else if p.last_activity_tick.is_some_and(|t| current_tick.saturating_sub(t) <= 10) {
                        theme::ACCENT_CYAN
                    } else if p.link_id.is_some() {
                        theme::ACCENT_GREEN
                    } else {
                        Color32::from_rgb(45, 58, 78)
                    };
                    painter.rect_filled(
                        Rect::from_center_size(Pos2::new(cx, y), Vec2::new((step * 0.65).max(2.0), 4.0 * zoom)),
                        CornerRadius::same(1),
                        col,
                    );
                }
            }
            NodeKind::SanSwitch => {
                // 1U 8-port Fibre Channel SAN Switch: amber optical transceiver link bar
                let y = rect.bottom() - 8.5 * zoom;
                let step = (panel_w / 8.0).max(5.0 * zoom);
                for (i, p) in dev.ports.iter().take(8).enumerate() {
                    let cx = text_x + (i as f32 + 0.5) * step;
                    let col = if !is_powered {
                        Color32::from_rgb(28, 34, 46)
                    } else if p.last_activity_tick.is_some_and(|t| current_tick.saturating_sub(t) <= 10) {
                        Color32::from_rgb(251, 146, 60)
                    } else if p.link_id.is_some() {
                        theme::ACCENT_AMBER
                    } else {
                        Color32::from_rgb(48, 56, 74)
                    };
                    painter.rect_filled(
                        Rect::from_center_size(Pos2::new(cx, y), Vec2::new((step * 0.62).max(2.5), 4.5 * zoom)),
                        CornerRadius::same(1),
                        col,
                    );
                }
            }
            NodeKind::InfinibandSwitch => {
                // 1U 12-port InfiniBand NDR Switch: 12 lime/cyan OSFP RDMA lane indicators
                let y = rect.bottom() - 8.5 * zoom;
                let step = (panel_w / 12.0).max(3.5 * zoom);
                for (i, p) in dev.ports.iter().take(12).enumerate() {
                    let cx = text_x + (i as f32 + 0.5) * step;
                    let col = if !is_powered {
                        Color32::from_rgb(28, 34, 46)
                    } else if p.last_activity_tick.is_some_and(|t| current_tick.saturating_sub(t) <= 10) {
                        theme::ACCENT_CYAN
                    } else if p.link_id.is_some() {
                        Color32::from_rgb(132, 204, 22)
                    } else {
                        Color32::from_rgb(48, 56, 74)
                    };
                    painter.rect_filled(
                        Rect::from_center_size(Pos2::new(cx, y), Vec2::new((step * 0.65).max(2.0), 4.5 * zoom)),
                        CornerRadius::same(1),
                        col,
                    );
                }
            }
            NodeKind::TerminalServer => {
                // 1U Serial Console Server: 6 RS-232 TX/RX console activity indicators
                let y = rect.bottom() - 8.0 * zoom;
                for i in 0..6 {
                    let cx = text_x + (i as f32 + 0.5) * (panel_w / 6.0);
                    let blink = is_powered && (current_tick / 9 + i as u64).is_multiple_of(3);
                    painter.circle_filled(
                        Pos2::new(cx, y),
                        (1.8 * zoom).clamp(1.1, 2.8),
                        if !is_powered {
                            Color32::from_rgb(35, 44, 58)
                        } else if blink {
                            theme::ACCENT_CYAN
                        } else {
                            theme::ACCENT_GREEN
                        },
                    );
                }
            }
            NodeKind::KvmSwitch => {
                // 1U Rack KVM Switch: 4 backlit console channel selector keys
                let y = rect.bottom() - 9.5 * zoom;
                let gap = 3.0 * zoom;
                let kw = ((panel_w - gap * 3.0) / 4.0).max(8.0 * zoom);
                let active_ch = ((current_tick / 45) % 4) as usize;
                for i in 0..4 {
                    let kr = Rect::from_min_size(
                        Pos2::new(text_x + i as f32 * (kw + gap), y),
                        Vec2::new(kw, 6.0 * zoom),
                    );
                    let sel = is_powered && i == active_ch;
                    painter.rect(
                        kr,
                        CornerRadius::same(1),
                        if sel {
                            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 150)
                        } else {
                            Color32::from_rgb(16, 22, 34)
                        },
                        Stroke::new(0.9_f32, if sel { accent } else { theme::BORDER_SUBTLE }),
                        StrokeKind::Middle,
                    );
                }
            }
            NodeKind::LoadBalancer => {
                // 1U Load Balancer (ADC): dual balanced node throughput meters
                let y = rect.bottom() - 9.5 * zoom;
                let half = (panel_w - 4.0 * zoom) * 0.5;
                let wave = ((now_secs * 2.2).sin() * 0.14 + 0.62) as f32;
                for (i, frac) in [wave, (1.22 - wave).clamp(0.25, 0.88)].into_iter().enumerate() {
                    let br = Rect::from_min_size(
                        Pos2::new(text_x + i as f32 * (half + 4.0 * zoom), y),
                        Vec2::new(half, 5.5 * zoom),
                    );
                    painter.rect_filled(br, CornerRadius::same(2), Color32::from_rgb(16, 23, 36));
                    if is_powered {
                        painter.rect_filled(
                            Rect::from_min_size(br.min, Vec2::new(br.width() * frac, br.height())),
                            CornerRadius::same(2),
                            accent,
                        );
                    }
                }
            }
            NodeKind::WlanController => {
                // 1U Wireless LAN Controller: RF wave indicator + managed AP status dots
                let y = rect.bottom() - 8.0 * zoom;
                let dot_c = Pos2::new(text_x + 4.0 * zoom, y);
                painter.circle_filled(dot_c, 2.0 * zoom, if is_powered { theme::ACCENT_CYAN } else { Color32::from_rgb(40, 50, 66) });
                for i in 0..5 {
                    let dx = text_x + 16.0 * zoom + i as f32 * ((panel_w - 20.0 * zoom) / 5.0);
                    painter.circle_filled(
                        Pos2::new(dx, y),
                        (1.8 * zoom).clamp(1.1, 2.8),
                        if !is_powered {
                            Color32::from_rgb(35, 44, 58)
                        } else if (current_tick / 12 + i as u64).is_multiple_of(4) {
                            theme::ACCENT_CYAN
                        } else {
                            theme::ACCENT_GREEN
                        },
                    );
                }
            }
            NodeKind::VoipPbx => {
                // 1U PBX / VoIP Gateway: 4 SIP/FXO trunk channel LEDs
                let y = rect.bottom() - 9.0 * zoom;
                let gap = 3.0 * zoom;
                let lw = ((panel_w - gap * 3.0) / 4.0).max(8.0 * zoom);
                for i in 0..4 {
                    let lr = Rect::from_min_size(
                        Pos2::new(text_x + i as f32 * (lw + gap), y),
                        Vec2::new(lw, 5.0 * zoom),
                    );
                    let col = if !is_powered {
                        Color32::from_rgb(28, 34, 46)
                    } else if i < 2 {
                        theme::ACCENT_GREEN
                    } else if (current_tick / 15 + i as u64).is_multiple_of(2) {
                        accent
                    } else {
                        Color32::from_rgb(45, 58, 78)
                    };
                    painter.rect_filled(lr, CornerRadius::same(1), col);
                }
            }
            NodeKind::Ats => {
                // 1U Automatic Transfer Switch: live dual-feed "ATS A/B" status bar + load fill
                let pill_h = 11.0 * zoom;
                let bar = Rect::from_min_size(
                    Pos2::new(text_x, rect.bottom() - pill_h - 3.0 * zoom),
                    Vec2::new(panel_w, pill_h),
                );
                painter.rect(
                    bar,
                    CornerRadius::same(2),
                    Color32::from_rgb(9, 14, 24),
                    Stroke::new(1.0_f32, if is_powered { accent } else { theme::BORDER_SUBTLE }),
                    StrokeKind::Middle,
                );
                let (feed_a, feed_b) = ats_feeds;
                let col_a = match feed_a {
                    Some(true) => theme::ACCENT_GREEN,
                    Some(false) => theme::ACCENT_RED,
                    None => Color32::from_rgb(56, 68, 88),
                };
                let col_b = match feed_b {
                    Some(true) => theme::ACCENT_POWER_LIVE,
                    Some(false) => theme::ACCENT_RED,
                    None => Color32::from_rgb(56, 68, 88),
                };
                let pill_a = Rect::from_min_size(
                    Pos2::new(bar.left() + 2.5 * zoom, bar.top() + 2.0 * zoom),
                    Vec2::new((panel_w * 0.24).max(12.0 * zoom), pill_h - 4.0 * zoom),
                );
                let pill_b = Rect::from_min_size(
                    Pos2::new(pill_a.right() + 2.5 * zoom, bar.top() + 2.0 * zoom),
                    Vec2::new((panel_w * 0.24).max(12.0 * zoom), pill_h - 4.0 * zoom),
                );
                painter.rect_filled(
                    pill_a,
                    CornerRadius::same(1),
                    Color32::from_rgba_unmultiplied(col_a.r(), col_a.g(), col_a.b(), 55),
                );
                painter.rect_filled(
                    pill_b,
                    CornerRadius::same(1),
                    Color32::from_rgba_unmultiplied(col_b.r(), col_b.g(), col_b.b(), 55),
                );
                draw_fitted_text(
                    painter,
                    pill_a.center(),
                    Align2::CENTER_CENTER,
                    if feed_a == Some(true) { "A:ON" } else { "A:--" },
                    FontId::monospace((6.4 * zoom).clamp(4.0, 9.0)),
                    col_a,
                    pill_a.width() - 2.0 * zoom,
                );
                draw_fitted_text(
                    painter,
                    pill_b.center(),
                    Align2::CENTER_CENTER,
                    if feed_b == Some(true) { "B:ON" } else { "B:--" },
                    FontId::monospace((6.4 * zoom).clamp(4.0, 9.0)),
                    col_b,
                    pill_b.width() - 2.0 * zoom,
                );
                // Active load bar on right side of ATS status strip
                let load_r = Rect::from_min_max(
                    Pos2::new(pill_b.right() + 3.5 * zoom, bar.top() + 3.0 * zoom),
                    Pos2::new(bar.right() - 3.0 * zoom, bar.bottom() - 3.0 * zoom),
                );
                if load_r.width() > 6.0 * zoom {
                    painter.rect_filled(load_r, CornerRadius::same(1), Color32::from_rgb(24, 34, 52));
                    let lfrac = if dev.power.max_watts > 0 {
                        (dev.power.current_load_watts as f32 / dev.power.max_watts as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    if is_powered && lfrac > 0.0 {
                        painter.rect_filled(
                            Rect::from_min_size(load_r.min, Vec2::new(load_r.width() * lfrac, load_r.height())),
                            CornerRadius::same(1),
                            theme::ACCENT_POWER_LIVE,
                        );
                    }
                }
            }
            NodeKind::EnvSensorBar => {
                // 1U Rack Temp/Humidity Sensor Bar: live simulated "22.4°C • 44% RH" LCD telemetry pill!
                let pill_h = 11.5 * zoom;
                let lcd = Rect::from_min_size(
                    Pos2::new(text_x, rect.bottom() - pill_h - 3.0 * zoom),
                    Vec2::new(panel_w, pill_h),
                );
                painter.rect(
                    lcd,
                    CornerRadius::same(3),
                    Color32::from_rgb(7, 16, 24),
                    Stroke::new(1.0_f32, if is_powered { theme::ACCENT_TEAL } else { theme::BORDER_SUBTLE }),
                    StrokeKind::Middle,
                );
                let txt = if is_powered {
                    "22.4°C • 44% RH"
                } else {
                    "--.-°C • --% RH"
                };
                draw_fitted_text(
                    painter,
                    lcd.center(),
                    Align2::CENTER_CENTER,
                    txt,
                    FontId::monospace((7.2 * zoom).clamp(4.2, 10.2)),
                    if is_powered { theme::ACCENT_EMERALD } else { theme::TEXT_MUTED },
                    lcd.width() - 6.0 * zoom,
                );
            }
            NodeKind::PtpClock => {
                // 1U PTP Grandmaster Clock: live "GNSS LOCK • ±12ns" precision clock LCD readout!
                let pill_h = 11.5 * zoom;
                let lcd = Rect::from_min_size(
                    Pos2::new(text_x, rect.bottom() - pill_h - 3.0 * zoom),
                    Vec2::new(panel_w, pill_h),
                );
                painter.rect(
                    lcd,
                    CornerRadius::same(3),
                    Color32::from_rgb(8, 14, 24),
                    Stroke::new(1.0_f32, if is_powered { theme::ACCENT_CYAN } else { theme::BORDER_SUBTLE }),
                    StrokeKind::Middle,
                );
                let pps_pulse = is_powered && ((now_secs * 1.0).fract() < 0.35);
                painter.circle_filled(
                    Pos2::new(lcd.left() + 5.5 * zoom, lcd.center().y),
                    (1.9 * zoom).clamp(1.2, 2.8),
                    if !is_powered {
                        Color32::from_rgb(35, 44, 58)
                    } else if pps_pulse {
                        theme::ACCENT_GREEN
                    } else {
                        Color32::from_rgb(16, 84, 52)
                    },
                );
                let txt = if is_powered {
                    "GNSS LOCK • ±12ns"
                } else {
                    "HOLDOVER • NO PWR"
                };
                draw_fitted_text(
                    painter,
                    Pos2::new(lcd.left() + 10.5 * zoom, lcd.center().y),
                    Align2::LEFT_CENTER,
                    txt,
                    FontId::monospace((7.0 * zoom).clamp(4.1, 9.8)),
                    if is_powered { theme::ACCENT_CYAN } else { theme::TEXT_MUTED },
                    (lcd.width() - 13.5 * zoom).max(8.0),
                );
            }
            NodeKind::Hsm => {
                // 1U Hardware Security Module: tamper-evident key-slot + amber/green FIPS 140-3 LED!
                let bar_h = 11.0 * zoom;
                let bar = Rect::from_min_size(
                    Pos2::new(text_x, rect.bottom() - bar_h - 3.0 * zoom),
                    Vec2::new(panel_w, bar_h),
                );
                painter.rect(
                    bar,
                    CornerRadius::same(2),
                    Color32::from_rgb(10, 14, 22),
                    Stroke::new(1.0_f32, if is_powered { theme::ACCENT_AMBER } else { theme::BORDER_SUBTLE }),
                    StrokeKind::Middle,
                );
                // Dual physical tamper-evident keyway locks on left
                for i in 0..2 {
                    let kx = bar.left() + (6.5 + i as f32 * 9.5) * zoom;
                    let ky = bar.center().y;
                    painter.circle(
                        Pos2::new(kx, ky),
                        (2.8 * zoom).clamp(1.6, 4.0),
                        Color32::from_rgb(24, 30, 42),
                        Stroke::new(1.0_f32, theme::ACCENT_AMBER),
                    );
                    painter.line_segment(
                        [Pos2::new(kx, ky - 1.5 * zoom), Pos2::new(kx, ky + 1.5 * zoom)],
                        Stroke::new(1.1_f32, Color32::from_rgb(226, 232, 240)),
                    );
                }
                // Security LED + FIPS 140-3 label
                let led_x = bar.left() + 26.0 * zoom;
                let led_col = if !is_powered {
                    Color32::from_rgb(35, 44, 58)
                } else if (current_tick / 18).is_multiple_of(2) {
                    theme::ACCENT_GREEN
                } else {
                    theme::ACCENT_AMBER
                };
                painter.circle_filled(Pos2::new(led_x, bar.center().y), (2.0 * zoom).clamp(1.2, 3.0), led_col);
                draw_fitted_text(
                    painter,
                    Pos2::new(led_x + 5.0 * zoom, bar.center().y),
                    Align2::LEFT_CENTER,
                    if is_powered { "TAMPER OK • L3" } else { "VAULT SEALED" },
                    FontId::monospace((6.8 * zoom).clamp(4.0, 9.5)),
                    if is_powered { theme::ACCENT_AMBER } else { theme::TEXT_MUTED },
                    (bar.right() - led_x - 7.0 * zoom).max(8.0),
                );
            }
            NodeKind::CmtsDslam => {
                // 2U DOCSIS CMTS / DSLAM: 6 subscriber channel cards with TX/RX lock LEDs
                let start_y = rect.top() + rect.height() * 0.45;
                let total_h = rect.height() * 0.46;
                let cols = 6usize;
                let gap = 2.4 * zoom;
                let cw = ((panel_w - gap * (cols - 1) as f32) / cols as f32).max(5.0 * zoom);
                for i in 0..cols {
                    let cx = text_x + i as f32 * (cw + gap);
                    let card = Rect::from_min_size(Pos2::new(cx, start_y), Vec2::new(cw, total_h));
                    painter.rect(
                        card,
                        CornerRadius::same(2),
                        Color32::from_rgb(10, 15, 25),
                        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                        StrokeKind::Middle,
                    );
                    let ds_col = if is_powered { theme::ACCENT_CYAN } else { Color32::from_rgb(35, 44, 58) };
                    let us_col = if is_powered && (current_tick / 8 + i as u64).is_multiple_of(2) {
                        theme::ACCENT_GREEN
                    } else if is_powered {
                        accent
                    } else {
                        Color32::from_rgb(35, 44, 58)
                    };
                    painter.circle_filled(
                        Pos2::new(card.center().x, card.top() + total_h * 0.28),
                        (1.8 * zoom).min(cw * 0.25),
                        ds_col,
                    );
                    painter.circle_filled(
                        Pos2::new(card.center().x, card.top() + total_h * 0.68),
                        (1.8 * zoom).min(cw * 0.25),
                        us_col,
                    );
                }
            }
            NodeKind::DdosWaf => {
                // 2U DDoS Scrubber / WAF: vector shield emblem + live mitigation telemetry badge!
                let bay_top = rect.top() + rect.height() * 0.44;
                let bay_h = rect.height() * 0.48;
                let box_r = Rect::from_min_size(Pos2::new(text_x, bay_top), Vec2::new(panel_w, bay_h));
                painter.rect(
                    box_r,
                    CornerRadius::same(3),
                    Color32::from_rgb(12, 16, 26),
                    Stroke::new(1.1_f32, if is_powered { accent } else { theme::BORDER_SUBTLE }),
                    StrokeKind::Middle,
                );
                // Vector shield on left
                let sc = Pos2::new(box_r.left() + 14.0 * zoom, box_r.center().y);
                let sw = 8.0 * zoom;
                let sh = (bay_h * 0.36).min(11.0 * zoom);
                let shield_pts = vec![
                    Pos2::new(sc.x, sc.y - sh),
                    Pos2::new(sc.x + sw, sc.y - sh * 0.55),
                    Pos2::new(sc.x + sw * 0.78, sc.y + sh * 0.38),
                    Pos2::new(sc.x, sc.y + sh),
                    Pos2::new(sc.x - sw * 0.78, sc.y + sh * 0.38),
                    Pos2::new(sc.x - sw, sc.y - sh * 0.55),
                ];
                painter.add(egui::Shape::convex_polygon(
                    shield_pts,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 45 } else { 15 }),
                    Stroke::new((1.4 * zoom).clamp(1.0_f32, 2.2_f32), accent),
                ));
                // Live mitigation telemetry pill + scrubber load bar on right
                let info_x = box_r.left() + 26.0 * zoom;
                let info_w = (box_r.right() - info_x - 5.0 * zoom).max(10.0);
                let mit_txt = if !is_powered {
                    "SCRUBBER OFFLINE".to_string()
                } else {
                    format!("MITIGATION • {} ACL", dev.firewall.rules.len())
                };
                draw_fitted_text(
                    painter,
                    Pos2::new(info_x, box_r.top() + bay_h * 0.33),
                    Align2::LEFT_CENTER,
                    &mit_txt,
                    FontId::monospace((7.4 * zoom).clamp(4.2, 10.2)),
                    if is_powered { theme::ACCENT_GREEN } else { theme::TEXT_MUTED },
                    info_w,
                );
                let bar_bg = Rect::from_min_size(
                    Pos2::new(info_x, box_r.top() + bay_h * 0.62),
                    Vec2::new(info_w, (6.0 * zoom).min(bay_h * 0.24)),
                );
                painter.rect_filled(bar_bg, CornerRadius::same(2), Color32::from_rgb(24, 34, 52));
                if is_powered {
                    let clean_frac = (0.68 + 0.08 * (now_secs * 1.8).sin() as f32).clamp(0.4, 0.85);
                    painter.rect_filled(
                        Rect::from_min_size(bar_bg.min, Vec2::new(bar_bg.width() * clean_frac, bar_bg.height())),
                        CornerRadius::same(2),
                        theme::ACCENT_EMERALD,
                    );
                }
            }
            NodeKind::ModularCoreSwitch => {
                // 4U Modular Core Switch: Supervisor blade + 3 modular 8-port line cards + bottom fan tray!
                let top_y = rect.top() + 42.0 * zoom;
                let bot_y = rect.bottom() - 7.0 * zoom;
                let avail_h = (bot_y - top_y).max(20.0 * zoom);

                // Supervisor Engine Blade (top ~20% of lower bay)
                let sup_h = (avail_h * 0.21).max(14.0 * zoom);
                let sup_r = Rect::from_min_size(Pos2::new(text_x, top_y), Vec2::new(panel_w, sup_h));
                painter.rect(
                    sup_r,
                    CornerRadius::same(3),
                    Color32::from_rgb(10, 16, 28),
                    Stroke::new(1.1_f32, if is_powered { accent } else { theme::BORDER_SUBTLE }),
                    StrokeKind::Middle,
                );
                painter.circle_filled(
                    Pos2::new(sup_r.left() + 7.0 * zoom, sup_r.center().y),
                    (2.2 * zoom).clamp(1.3, 3.2),
                    if is_powered { theme::ACCENT_GREEN } else { Color32::from_rgb(35, 44, 58) },
                );
                painter.circle_filled(
                    Pos2::new(sup_r.left() + 13.5 * zoom, sup_r.center().y),
                    (2.2 * zoom).clamp(1.3, 3.2),
                    if is_powered { theme::ACCENT_CYAN } else { Color32::from_rgb(35, 44, 58) },
                );
                draw_fitted_text(
                    painter,
                    Pos2::new(sup_r.left() + 20.0 * zoom, sup_r.center().y),
                    Align2::LEFT_CENTER,
                    if is_powered { "SUP-1 ACTIVE" } else { "SUP-1 DOWN" },
                    FontId::monospace((7.6 * zoom).clamp(4.2, 10.5)),
                    if is_powered { theme::TEXT_PRIMARY } else { theme::TEXT_MUTED },
                    (sup_r.width() - 24.0 * zoom).max(10.0),
                );

                // 3 Modular Line-Card Blades (each showing 8 live port-status tiles!)
                let cards_top = sup_r.bottom() + 4.5 * zoom;
                let fan_h = (avail_h * 0.14).max(10.0 * zoom);
                let cards_h = (bot_y - fan_h - 4.5 * zoom - cards_top).max(20.0 * zoom);
                let card_gap = 3.5 * zoom;
                let card_h = ((cards_h - card_gap * 2.0) / 3.0).max(8.0 * zoom);
                for lc in 0..3 {
                    let cy = cards_top + lc as f32 * (card_h + card_gap);
                    let card_r = Rect::from_min_size(Pos2::new(text_x, cy), Vec2::new(panel_w, card_h));
                    painter.rect(
                        card_r,
                        CornerRadius::same(2),
                        Color32::from_rgb(13, 19, 32),
                        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                        StrokeKind::Middle,
                    );
                    let lbl_w = 22.0 * zoom;
                    draw_fitted_text(
                        painter,
                        Pos2::new(card_r.left() + 4.0 * zoom, card_r.center().y),
                        Align2::LEFT_CENTER,
                        &format!("LC{}", lc + 1),
                        FontId::monospace((6.8 * zoom).clamp(4.0, 9.5)),
                        theme::TEXT_MUTED,
                        lbl_w,
                    );
                    let led_left = card_r.left() + lbl_w + 3.0 * zoom;
                    let led_w_tot = (card_r.right() - led_left - 4.0 * zoom).max(12.0 * zoom);
                    let tile_gap = 2.0 * zoom;
                    let tile_w = ((led_w_tot - tile_gap * 7.0) / 8.0).max(2.0);
                    let tile_h_max = (10.0 * zoom).max(1.5);
                    let tile_h_min = (1.5 * zoom).max(1.0).min(tile_h_max);
                    let tile_h = (card_h * 0.44).clamp(tile_h_min, tile_h_max);
                    for col in 0..8 {
                        let p_idx = lc * 8 + col;
                        let tile = Rect::from_center_size(
                            Pos2::new(led_left + col as f32 * (tile_w + tile_gap) + tile_w * 0.5, card_r.center().y),
                            Vec2::new(tile_w, tile_h),
                        );
                        let col_fill = if !is_powered {
                            Color32::from_rgb(24, 30, 42)
                        } else if dev.ports.get(p_idx).is_some_and(|p| {
                            p.last_activity_tick.is_some_and(|t| current_tick.saturating_sub(t) <= 10)
                        }) {
                            theme::ACCENT_CYAN
                        } else if dev.ports.get(p_idx).is_some_and(|p| p.link_id.is_some()) {
                            theme::ACCENT_GREEN
                        } else {
                            Color32::from_rgb(30, 42, 62)
                        };
                        painter.rect_filled(tile, CornerRadius::same(1), col_fill);
                    }
                }

                // Bottom Fan-Tray / Redundant PSU Grille
                let fan_r = Rect::from_min_size(Pos2::new(text_x, bot_y - fan_h), Vec2::new(panel_w, fan_h));
                painter.rect(
                    fan_r,
                    CornerRadius::same(2),
                    Color32::from_rgb(10, 14, 22),
                    Stroke::new(0.9_f32, theme::BORDER_SUBTLE),
                    StrokeKind::Middle,
                );
                let slats = 12usize;
                for s_i in 0..slats {
                    let sx = fan_r.left() + 4.0 * zoom + s_i as f32 * ((fan_r.width() - 8.0 * zoom) / slats as f32);
                    painter.line_segment(
                        [
                            Pos2::new(sx, fan_r.top() + 2.5 * zoom),
                            Pos2::new(sx, fan_r.bottom() - 2.5 * zoom),
                        ],
                        Stroke::new(1.0_f32, Color32::from_rgb(42, 56, 78)),
                    );
                }
            }
            NodeKind::AiTrainingNode => {
                // 4U AI Training Node: dual-row 8× GPU turbine fans + glowing NVLink interconnect bar!
                let top_y = rect.top() + 42.0 * zoom;
                let bot_y = rect.bottom() - 7.0 * zoom;
                let avail_h = (bot_y - top_y).max(24.0 * zoom);

                let foot_h = (avail_h * 0.14).max(11.0 * zoom);
                let fan_zone = Rect::from_min_max(
                    Pos2::new(text_x, top_y),
                    Pos2::new(text_x + panel_w, bot_y - foot_h - 4.0 * zoom),
                );
                painter.rect(
                    fan_zone,
                    CornerRadius::same(3),
                    Color32::from_rgb(9, 13, 22),
                    Stroke::new(1.0_f32, if is_powered { accent } else { theme::BORDER_SUBTLE }),
                    StrokeKind::Middle,
                );

                // Horizontal NVLink interconnect bus bar splitting top 4 GPUs and bottom 4 GPUs
                let mid_y = fan_zone.center().y;
                let nv_col = if is_powered {
                    Color32::from_rgb(56, 189, 248)
                } else {
                    Color32::from_rgb(38, 48, 66)
                };
                painter.line_segment(
                    [
                        Pos2::new(fan_zone.left() + 5.0 * zoom, mid_y),
                        Pos2::new(fan_zone.right() - 5.0 * zoom, mid_y),
                    ],
                    Stroke::new((2.0 * zoom).clamp(1.0_f32, 3.0_f32), nv_col),
                );

                // 2 rows × 4 columns = 8× GPU turbine fan grilles
                let spin = if is_powered { (now_secs * 5.0) as f32 } else { 0.35_f32 };
                let cell_w = (fan_zone.width() - 8.0 * zoom) / 4.0;
                let cell_h = (fan_zone.height() - 10.0 * zoom) * 0.5;
                let fan_r = (cell_w.min(cell_h) * 0.42).max(4.0 * zoom);
                for row in 0..2 {
                    for col in 0..4 {
                        let fc = Pos2::new(
                            fan_zone.left() + 4.0 * zoom + (col as f32 + 0.5) * cell_w,
                            if row == 0 {
                                fan_zone.top() + 3.0 * zoom + cell_h * 0.5
                            } else {
                                fan_zone.bottom() - 3.0 * zoom - cell_h * 0.5
                            },
                        );
                        painter.circle(
                            fc,
                            fan_r,
                            Color32::from_rgb(15, 22, 36),
                            Stroke::new((1.2 * zoom).clamp(0.9_f32, 2.0_f32), if is_powered { accent } else { theme::BORDER_SUBTLE }),
                        );
                        // 4 angled turbine blades
                        for b in 0..4 {
                            let ang = spin + b as f32 * std::f32::consts::FRAC_PI_2;
                            let tip = fc + Vec2::new(ang.cos() * (fan_r * 0.78), ang.sin() * (fan_r * 0.78));
                            painter.line_segment(
                                [fc, tip],
                                Stroke::new((1.1 * zoom).clamp(0.8_f32, 1.8_f32), Color32::from_rgb(100, 116, 139)),
                            );
                        }
                        painter.circle_filled(
                            fc,
                            (fan_r * 0.28).max(1.5),
                            if is_powered { nv_col } else { Color32::from_rgb(45, 56, 74) },
                        );
                    }
                }

                // Bottom thermal/power telemetry strip
                let foot_r = Rect::from_min_size(Pos2::new(text_x, bot_y - foot_h), Vec2::new(panel_w, foot_h));
                painter.rect(
                    foot_r,
                    CornerRadius::same(2),
                    Color32::from_rgb(12, 18, 30),
                    Stroke::new(0.9_f32, theme::BORDER_SUBTLE),
                    StrokeKind::Middle,
                );
                draw_fitted_text(
                    painter,
                    foot_r.center(),
                    Align2::CENTER_CENTER,
                    if is_powered { "8× GPU • NVLINK • 1400W" } else { "8× GPU • OFFLINE" },
                    FontId::monospace((7.2 * zoom).clamp(4.2, 10.2)),
                    if is_powered { accent } else { theme::TEXT_MUTED },
                    foot_r.width() - 6.0 * zoom,
                );
            }
            _ => {}
        }
    }

    // Subtle divider between identity panel and RJ45/optical port bank
    let div_x = rect.left() + rect.width() * 0.42;
    painter.line_segment(
        [
            Pos2::new(div_x, rect.top() + 5.0 * zoom),
            Pos2::new(div_x, rect.bottom() - 5.0 * zoom),
        ],
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
    );

    // ModularCoreSwitch 4U right-side horizontal line-card dividers separating the 3×8 port rows
    if dev.kind == NodeKind::ModularCoreSwitch {
        let bank_left = rect.left() + rect.width() * 0.435;
        let bank_right = rect.right() - rect.width() * 0.035;
        let (top_pad, bot_pad) = rack_dense_port_vertical_pads(dev.ports.len(), rect.height());
        let usable_h = (rect.height() - top_pad - bot_pad).max(1.0);
        for sep in [1.0_f32 / 3.0_f32, 2.0_f32 / 3.0_f32] {
            let sy = rect.top() + top_pad + usable_h * sep;
            painter.line_segment(
                [Pos2::new(bank_left, sy), Pos2::new(bank_right, sy)],
                Stroke::new(1.0_f32, Color32::from_rgb(46, 60, 84)),
            );
        }
    }

    // Physical Front-Panel Port Bank (1-row <=8P, compact 2x6 12P 1U, and 3x8 24P switches)
    let bank = rack_port_bank_metrics(rect, dev.ports.len(), zoom);
    let is_12p = bank.is_12p;
    let is_24p = bank.is_24p;
    let is_dense = bank.is_dense;
    let jack_w = bank.jack_w;
    let jack_h = bank.jack_h;
    let slot_w = bank.slot_w;

    for (idx, p) in dev.ports.iter().enumerate() {
        let pos = rack_port_screen_pos(rect, idx, dev.ports.len());
        let is_port_hovered = hovered_port == Some(p.id);
        let is_cable_src = cable_from_port == Some(p.id);
        let recently_active = p
            .last_activity_tick
            .is_some_and(|t| current_tick.saturating_sub(t) <= 10);
        let is_optical = p.name.starts_with("fc")
            || p.name.starts_with("sfp")
            || p.name.starts_with("ib");
        let vlan_vis = port_vlan_visual(dev, p);
        let is_stp_blocked = is_powered && p.admin_up && p.stp_role.is_blocking();

        let led_color = if !is_powered {
            Color32::from_rgb(24, 30, 40)
        } else if !p.admin_up {
            theme::ACCENT_RED
        } else if is_stp_blocked {
            theme::ACCENT_AMBER
        } else if recently_active {
            theme::ACCENT_CYAN
        } else if p.link_id.is_some() {
            theme::ACCENT_GREEN
        } else {
            Color32::from_rgb(65, 78, 98)
        };

        // Recessed socket housing (optical SFP/FC duplex cage vs copper RJ45)
        let jack_rect = Rect::from_center_size(pos, Vec2::new(jack_w, jack_h));
        if let Some((vlan_col, _)) = vlan_vis {
            painter.rect_stroke(
                jack_rect.expand((1.3 * zoom).clamp(0.9, 2.0)),
                CornerRadius::same(3),
                Stroke::new(
                    (1.4 * zoom).clamp(1.0_f32, 2.0_f32),
                    Color32::from_rgba_unmultiplied(vlan_col.r(), vlan_col.g(), vlan_col.b(), 215),
                ),
                StrokeKind::Middle,
            );
        }
        let jack_stroke = if is_port_hovered || is_cable_src {
            Stroke::new(1.8_f32, Color32::WHITE)
        } else if let Some((vlan_col, _)) = vlan_vis {
            Stroke::new(1.3_f32, vlan_col)
        } else if is_stp_blocked {
            Stroke::new(1.3_f32, theme::ACCENT_AMBER)
        } else if is_optical {
            let opt_col = if p.name.starts_with("fc") {
                Color32::from_rgb(251, 146, 60)
            } else {
                theme::ACCENT_CYAN
            };
            Stroke::new(1.2_f32, if p.link_id.is_some() { opt_col } else { Color32::from_rgba_unmultiplied(opt_col.r(), opt_col.g(), opt_col.b(), 150) })
        } else if p.link_id.is_some() {
            Stroke::new(1.2_f32, theme::BORDER_STRONG)
        } else {
            Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
        };
        painter.rect(
            jack_rect,
            CornerRadius::same(2),
            Color32::from_rgb(8, 11, 18),
            jack_stroke,
            StrokeKind::Middle,
        );

        if is_optical {
            // Duplex LC optical twin-bore ferrule details inside SFP/FC cage
            let bore_w = (jack_w * 0.28).max(1.5);
            let bore_h = (jack_h * 0.46).max(1.5);
            let bore_col = Color32::from_rgb(26, 36, 54);
            painter.rect_filled(
                Rect::from_center_size(pos + Vec2::new(-jack_w * 0.20, 0.0), Vec2::new(bore_w, bore_h)),
                CornerRadius::ZERO,
                bore_col,
            );
            painter.rect_filled(
                Rect::from_center_size(pos + Vec2::new(jack_w * 0.20, 0.0), Vec2::new(bore_w, bore_h)),
                CornerRadius::ZERO,
                bore_col,
            );
        } else {
            // RJ45 top latch cutout hint
            let latch = Rect::from_center_size(
                Pos2::new(pos.x, jack_rect.top() + (1.8 * zoom).min(jack_h * 0.25)),
                Vec2::new(jack_w * 0.42, (2.2 * zoom).min(jack_h * 0.25)),
            );
            painter.rect_filled(latch, CornerRadius::ZERO, Color32::from_rgb(24, 34, 52));
        }

        // Link/Activity LED directly above the jack (shifted cleanly when a VLAN badge pill sits above)
        let has_vlan_pill = vlan_vis.is_some() && zoom >= 0.58 && slot_w >= 11.0;
        let led_off = if is_12p {
            2.4 * zoom
        } else if is_24p {
            3.0 * zoom
        } else if has_vlan_pill {
            3.4 * zoom
        } else {
            4.8 * zoom
        };
        let led_r = if has_vlan_pill && is_dense {
            (1.25 * zoom).clamp(0.9, 2.0)
        } else if is_12p {
            (1.35 * zoom).clamp(1.0, 2.2)
        } else if is_24p {
            (1.7 * zoom).clamp(1.1, 2.8)
        } else if has_vlan_pill {
            (1.9 * zoom).clamp(1.2, 3.0)
        } else {
            (2.4 * zoom).clamp(1.6, 3.8)
        };
        let led_pos = if has_vlan_pill && is_dense {
            let side_off = (1.7 * zoom).clamp(1.1, 2.5);
            Pos2::new(jack_rect.left() - side_off, jack_rect.top() + 2.0 * zoom)
        } else if has_vlan_pill {
            let (pill_h, pill_y, _) = rack_port_vlan_pill_layout(rect, jack_rect, &bank, zoom);
            let pill_bottom = pill_y + pill_h * 0.5;
            Pos2::new(pos.x, (pill_bottom + jack_rect.top()) * 0.5)
        } else {
            Pos2::new(pos.x, jack_rect.top() - led_off)
        };
        if recently_active || is_stp_blocked {
            painter.circle_filled(
                led_pos,
                led_r * 2.1,
                Color32::from_rgba_unmultiplied(led_color.r(), led_color.g(), led_color.b(), 85),
            );
        }
        painter.circle_filled(led_pos, led_r, led_color);

        // Port label directly beneath the jack (compact # on 12P/24P, full name on <=8P)
        if zoom >= 0.58 && slot_w >= 11.0 {
            let (lbl_y, font_sz) = rack_port_label_layout(jack_rect, &bank, zoom);
            // On ultra-compact 1U 12-port switches at low zoom (<0.65x), suppress only the tiny
            // row-0 port number when the jack directly below carries a VLAN micro-pill so the two
            // never collide vertically.
            let skip_for_lower_vlan = if is_12p && idx < 6 {
                let row_pitch = rack_dense_port_row_pitch(rect, dev.ports.len());
                let below_has_vlan = dev
                    .ports
                    .get(idx + 6)
                    .is_some_and(|bp| port_vlan_visual(dev, bp).is_some());
                if below_has_vlan {
                    let (below_pill_h, _, _) =
                        rack_port_vlan_pill_layout(rect, jack_rect, &bank, zoom);
                    let lbl_extent = (lbl_y + font_sz * 0.5) - jack_rect.bottom();
                    let pill_extent = below_pill_h + (0.9 * zoom).max(0.5);
                    (row_pitch - jack_h) < (lbl_extent + pill_extent + 0.5)
                } else {
                    false
                }
            } else {
                false
            };
            if !skip_for_lower_vlan {
                let lbl_owned;
                let lbl: &str = if is_dense {
                    lbl_owned = if dev.kind == NodeKind::PatchPanel {
                        format!("{:02}", idx + 1)
                    } else {
                        format!("{}", idx + 1)
                    };
                    &lbl_owned
                } else {
                    &p.name
                };
                draw_fitted_text(
                    painter,
                    Pos2::new(pos.x, lbl_y),
                    Align2::CENTER_CENTER,
                    lbl,
                    FontId::monospace(font_sz),
                    if is_port_hovered {
                        Color32::WHITE
                    } else {
                        theme::TEXT_MUTED
                    },
                    (slot_w - 2.5 * zoom).max(5.0),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_breaker_panel_cabinet(
    painter: &egui::Painter,
    rect: Rect,
    sim: &Simulation,
    dev: &Device,
    outlets_used: usize,
    zoom: f32,
    is_selected: bool,
    is_hovered: bool,
    hovered_toggle: Option<Option<u8>>,
    hovered_lug: Option<u8>,
    source_lug: Option<u8>,
    power_alpha: f32,
) {
    let is_powered = dev.is_powered();
    let any_branch_tripped = dev.power.circuits.iter().any(|c| c.tripped);
    let accent = if dev.power.tripped {
        theme::ACCENT_RED
    } else if any_branch_tripped {
        theme::ACCENT_AMBER
    } else if is_powered {
        theme::device_accent_for(dev)
    } else {
        Color32::from_rgb(75, 85, 102)
    };

    // Drop shadow
    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 4.0 * zoom)),
        CornerRadius::same(7),
        Color32::from_rgba_unmultiplied(0, 0, 0, 105),
    );

    // Outer NEMA steel enclosure
    let border_col = if is_selected {
        Color32::WHITE
    } else if dev.power.tripped {
        theme::ACCENT_RED
    } else if is_hovered {
        accent
    } else {
        Color32::from_rgb(78, 92, 114)
    };
    painter.rect(
        rect,
        CornerRadius::same(6),
        Color32::from_rgb(24, 31, 44),
        Stroke::new(if is_selected { 2.0_f32 } else { 1.3_f32 }, border_col),
        StrokeKind::Middle,
    );

    // Top industrial breaker stripe
    let top_strip = Rect::from_min_max(
        Pos2::new(rect.left() + 2.0, rect.top() + 1.0),
        Pos2::new(rect.right() - 2.0, rect.top() + (4.2 * zoom).max(2.5)),
    );
    painter.rect_filled(top_strip, CornerRadius::same(2), accent);

    // Header row: Name on left + Panel Status badge on right
    if zoom >= 0.42 {
        let header_y = rect.top() + 15.0 * zoom;
        let left_x = rect.left() + 9.0 * zoom;
        let right_x = rect.right() - 9.0 * zoom;
        let (status_txt, status_col) = if dev.power.tripped {
            ("MAIN TRIP".to_string(), theme::ACCENT_RED)
        } else if !dev.power.power_switch {
            ("MAIN OFF".to_string(), theme::TEXT_MUTED)
        } else if !is_powered {
            ("NO FEED".to_string(), theme::ACCENT_AMBER)
        } else if any_branch_tripped {
            ("TRIPPED!".to_string(), theme::ACCENT_RED)
        } else {
            (format!("{}W MAX", dev.power.max_watts), theme::ACCENT_POWER_LIVE)
        };
        let badge_w = draw_fitted_text(
            painter,
            Pos2::new(right_x, header_y),
            Align2::RIGHT_CENTER,
            &status_txt,
            FontId::monospace((8.2 * zoom).clamp(4.8, 11.0)),
            status_col,
            (rect.width() * 0.46).max(16.0),
        );
        draw_fitted_text(
            painter,
            Pos2::new(left_x, header_y),
            Align2::LEFT_CENTER,
            &dev.name,
            FontId::proportional((11.0 * zoom).clamp(5.2, 15.0)),
            if is_powered {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
            (right_x - left_x - badge_w - 6.0 * zoom).max(12.0),
        );
    }

    let (main_rect, rows, lugs) = breaker_panel_layout(rect, zoom);

    // 1. Main Breaker module (clickable)
    let main_hot = hovered_toggle == Some(None);
    let main_bg = if dev.power.tripped {
        Color32::from_rgba_unmultiplied(239, 68, 68, 42)
    } else if main_hot {
        Color32::from_rgb(36, 48, 68)
    } else {
        Color32::from_rgb(15, 21, 33)
    };
    let main_stroke = if main_hot {
        theme::ACCENT_CYAN
    } else if dev.power.tripped {
        theme::ACCENT_RED
    } else if is_powered {
        theme::ACCENT_POWER_LIVE
    } else {
        theme::BORDER_SUBTLE
    };
    painter.rect(
        main_rect,
        CornerRadius::same(4),
        main_bg,
        Stroke::new(if main_hot { 1.5_f32 } else { 1.0_f32 }, main_stroke),
        StrokeKind::Middle,
    );

    // Subtle live load bar along bottom of Main Breaker
    if is_powered && dev.power.max_watts > 0 {
        let frac = (dev.power.current_load_watts as f32 / dev.power.max_watts as f32).clamp(0.0, 1.0);
        let fill_col = if frac > 0.88 {
            theme::ACCENT_RED
        } else if frac > 0.72 {
            theme::ACCENT_AMBER
        } else {
            theme::ACCENT_POWER_LIVE
        };
        let bar = Rect::from_min_max(
            Pos2::new(main_rect.left() + 2.0, main_rect.bottom() - (2.6 * zoom).max(1.5)),
            Pos2::new(
                main_rect.left() + 2.0 + ((main_rect.width() - 4.0) * frac).max(0.0),
                main_rect.bottom() - 1.0,
            ),
        );
        painter.rect_filled(bar, CornerRadius::same(1), fill_col);
    }

    // Tactile Main Breaker toggle paddle on right side of main_rect
    let sw_w = (32.0 * zoom)
        .clamp(8.0, 44.0)
        .min((main_rect.width() * 0.45).max(4.0));
    let sw_h = (main_rect.height() - 6.0 * zoom)
        .max(2.5)
        .min(main_rect.height().max(2.5));
    let main_sw = Rect::from_min_size(
        Pos2::new(main_rect.right() - sw_w - 4.0 * zoom, main_rect.center().y - sw_h * 0.5),
        Vec2::new(sw_w, sw_h),
    );
    draw_breaker_toggle_switch(
        painter,
        main_sw,
        dev.power.power_switch,
        dev.power.tripped,
        is_powered,
        zoom,
    );

    if zoom >= 0.42 {
        let main_txt = format!("MAIN  {}W", dev.power.current_load_watts);
        draw_fitted_text(
            painter,
            Pos2::new(main_rect.left() + 6.0 * zoom, main_rect.center().y - 0.5 * zoom),
            Align2::LEFT_CENTER,
            &main_txt,
            FontId::monospace((8.8 * zoom).clamp(4.6, 12.0)),
            if dev.power.tripped {
                theme::ACCENT_RED
            } else if is_powered {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
            (main_sw.left() - main_rect.left() - 10.0 * zoom).max(12.0),
        );
    }

    // 2. Six individual Branch Circuit Breaker rows (CB-1..CB-6)
    for idx in 0..6 {
        let slot = idx as u8 + 1;
        let row_r = rows[idx];
        let lug_pos = lugs[idx];
        let circuit = dev.power.circuits.iter().find(|c| c.slot == slot);
        let (label, enabled, tripped, load_w, max_w, amps) = match circuit {
            Some(c) => (
                c.label.as_str(),
                c.enabled,
                c.tripped,
                c.current_load_watts,
                c.max_watts,
                c.amps_approx(),
            ),
            None => ("CB", true, false, 0, 1800, 15),
        };

        let wired_target = sim
            .power_links
            .values()
            .find(|pl| pl.source_node == dev.id && pl.source_circuit == Some(slot))
            .is_some();
        let row_hot = hovered_toggle == Some(Some(slot));
        let row_live = is_powered && enabled && !tripped;

        let row_bg = if tripped {
            Color32::from_rgba_unmultiplied(239, 68, 68, 38)
        } else if row_hot {
            Color32::from_rgb(35, 47, 68)
        } else if row_live && wired_target {
            Color32::from_rgb(17, 26, 40)
        } else {
            Color32::from_rgb(13, 18, 29)
        };
        let row_border = if row_hot {
            theme::ACCENT_CYAN
        } else if tripped {
            theme::ACCENT_RED
        } else if row_live && wired_target {
            Color32::from_rgb(56, 76, 102)
        } else {
            Color32::from_rgb(34, 44, 62)
        };
        painter.rect(
            row_r,
            CornerRadius::same(3),
            row_bg,
            Stroke::new(if row_hot { 1.3_f32 } else { 0.9_f32 }, row_border),
            StrokeKind::Middle,
        );

        // Per-circuit load fill bar along bottom of row
        if row_live && max_w > 0 && load_w > 0 {
            let frac = (load_w as f32 / max_w as f32).clamp(0.0, 1.0);
            let fcol = if frac > 0.85 {
                theme::ACCENT_AMBER
            } else {
                theme::ACCENT_GREEN
            };
            let bar = Rect::from_min_max(
                Pos2::new(row_r.left() + 1.5, row_r.bottom() - (2.0 * zoom).max(1.2)),
                Pos2::new(
                    row_r.left() + 1.5 + ((row_r.width() - 3.0) * frac).max(0.0),
                    row_r.bottom() - 0.5,
                ),
            );
            painter.rect_filled(bar, CornerRadius::same(1), fcol);
        }

        // Physical branch toggle switch on right side of row
        let bsw_w = (28.0 * zoom)
            .clamp(7.0, 38.0)
            .min((row_r.width() * 0.45).max(4.0));
        let bsw_h = (row_r.height() - 5.0 * zoom)
            .max(2.0)
            .min(row_r.height().max(2.0));
        let bsw_r = Rect::from_min_size(
            Pos2::new(row_r.right() - bsw_w - 3.5 * zoom, row_r.center().y - bsw_h * 0.5),
            Vec2::new(bsw_w, bsw_h),
        );
        draw_breaker_toggle_switch(painter, bsw_r, enabled, tripped, row_live, zoom);

        if zoom >= 0.45 {
            let load_str = if tripped {
                "TRIP".to_string()
            } else if !enabled {
                "OFF".to_string()
            } else if wired_target {
                format!("{load_w}W")
            } else {
                format!("{amps}A")
            };
            let load_col = if tripped {
                theme::ACCENT_RED
            } else if !enabled {
                theme::TEXT_MUTED
            } else if wired_target && row_live {
                theme::ACCENT_POWER_LIVE
            } else {
                theme::TEXT_MUTED
            };
            let load_w_px = draw_fitted_text(
                painter,
                Pos2::new(bsw_r.left() - 4.5 * zoom, row_r.center().y),
                Align2::RIGHT_CENTER,
                &load_str,
                FontId::monospace((7.6 * zoom).clamp(4.4, 10.5)),
                load_col,
                (row_r.width() * 0.28).max(10.0),
            );
            let name_max_w = (bsw_r.left() - row_r.left() - load_w_px - 11.0 * zoom).max(10.0);
            draw_fitted_text(
                painter,
                Pos2::new(row_r.left() + 5.0 * zoom, row_r.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::monospace((8.2 * zoom).clamp(4.6, 11.2)),
                if tripped {
                    theme::ACCENT_RED
                } else if row_live {
                    theme::TEXT_PRIMARY
                } else {
                    theme::TEXT_MUTED
                },
                name_max_w,
            );
        }

        // Right-edge per-circuit AC output terminal lug (CB-1..CB-6)
        if power_alpha > 0.01 {
            let is_lug_hot = hovered_lug == Some(slot);
            let is_lug_src = source_lug == Some(slot);
            let lug_r = (4.2 * zoom).clamp(2.8, 6.2);
            let lug_col = if tripped {
                theme::ACCENT_RED
            } else if !enabled {
                theme::ACCENT_POWER_DEAD
            } else if row_live && wired_target {
                theme::ACCENT_POWER_LIVE
            } else if row_live {
                Color32::from_rgb(160, 140, 75)
            } else {
                theme::ACCENT_POWER_DEAD
            };
            if is_lug_hot || is_lug_src {
                painter.circle_filled(
                    lug_pos,
                    lug_r * 1.9,
                    Color32::from_rgba_unmultiplied(250, 204, 21, 90),
                );
            }
            painter.circle_filled(
                lug_pos,
                lug_r + 1.1,
                fade_color(theme::BG_CANVAS, power_alpha),
            );
            painter.circle_filled(lug_pos, lug_r, fade_color(lug_col, power_alpha));
            if is_lug_hot || is_lug_src {
                painter.circle_stroke(lug_pos, lug_r + 1.8, Stroke::new(1.4_f32, Color32::WHITE));
            }
        }
    }

    // Footer status line
    if zoom >= 0.48 {
        let foot = format!("{outlets_used}/6 CIRCUITS • CLICK TO FLIP");
        draw_fitted_text(
            painter,
            Pos2::new(rect.center().x, rect.bottom() - 10.5 * zoom),
            Align2::CENTER_CENTER,
            &foot,
            FontId::monospace((7.2 * zoom).clamp(4.2, 9.8)),
            theme::TEXT_MUTED,
            (rect.width() - 14.0 * zoom).max(16.0),
        );
    }
}

/// Draw a miniature physical molded-case circuit breaker toggle switch (`ON` / `TRIP` / `OFF`).
fn draw_breaker_toggle_switch(
    painter: &egui::Painter,
    sw: Rect,
    enabled: bool,
    tripped: bool,
    live: bool,
    zoom: f32,
) {
    painter.rect(
        sw,
        CornerRadius::same(2),
        Color32::from_rgb(8, 12, 20),
        Stroke::new(0.9_f32, Color32::from_rgb(52, 65, 86)),
        StrokeKind::Middle,
    );
    let pad = 1.6 * zoom;
    let inner = sw.shrink(pad.min(sw.height() * 0.25).min(sw.width() * 0.25));
    let handle_w = (inner.width() * 0.46)
        .max(2.0)
        .min(inner.width().max(1.0));
    let (hx0, handle_col) = if tripped {
        // Center-tripped orange/red handle!
        (inner.center().x - handle_w * 0.5, theme::ACCENT_RED)
    } else if enabled {
        // Closed ON handle shifted left (toward busbar)
        (
            inner.left(),
            if live {
                theme::ACCENT_GREEN
            } else {
                Color32::from_rgb(65, 115, 85)
            },
        )
    } else {
        // Open OFF handle shifted right
        (inner.right() - handle_w, Color32::from_rgb(71, 85, 105))
    };
    let handle = Rect::from_min_max(
        Pos2::new(hx0, inner.top()),
        Pos2::new(hx0 + handle_w, inner.bottom()),
    );
    painter.rect_filled(handle, CornerRadius::same(1), handle_col);
}

fn draw_floor_device_card(
    painter: &egui::Painter,
    rect: Rect,
    dev: &Device,
    outlets_used: usize,
    zoom: f32,
    current_tick: u64,
    now_secs: f64,
    is_selected: bool,
    is_hovered: bool,
    is_ping_src: bool,
    hovered_port: Option<PortId>,
    cable_from_port: Option<PortId>,
) {
    let is_powered = dev.is_powered();
    let accent = if is_powered {
        theme::device_accent_for(dev)
    } else {
        Color32::from_rgb(75, 85, 102)
    };

    if is_ping_src {
        let pulse = ((now_secs * 5.0).sin() * 0.5 + 0.5) as f32;
        painter.rect_stroke(
            rect.expand(5.0 + pulse * 6.0),
            CornerRadius::same(12),
            Stroke::new(
                2.0_f32,
                Color32::from_rgba_unmultiplied(59, 130, 246, (180.0 - pulse * 90.0) as u8),
            ),
            StrokeKind::Middle,
        );
        draw_pill_label(
            painter,
            Pos2::new(rect.center().x, rect.top() - 12.0),
            "PING SOURCE — CLICK TARGET",
            theme::ACCENT_BLUE,
        );
    }

    let rounding = CornerRadius::same((9.0 * zoom).clamp(4.0, 14.0) as u8);
    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 4.0 * zoom)),
        rounding,
        Color32::from_rgba_unmultiplied(0, 0, 0, 95),
    );

    if is_selected {
        painter.rect_stroke(
            rect.expand(3.0),
            CornerRadius::same((11.0 * zoom).clamp(5.0, 15.0) as u8),
            Stroke::new(
                4.0_f32,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 65),
            ),
            StrokeKind::Middle,
        );
    }

    let fill = if !is_powered {
        Color32::from_rgb(14, 18, 27)
    } else if is_hovered {
        theme::BG_CARD_HOVER
    } else {
        theme::BG_CARD
    };
    let border = if is_selected {
        Stroke::new(2.0_f32, accent)
    } else if is_hovered {
        Stroke::new(1.5_f32, theme::BORDER_STRONG)
    } else {
        Stroke::new(1.1_f32, theme::BORDER_SUBTLE)
    };
    painter.rect(rect, rounding, fill, border, StrokeKind::Middle);

    let top_strip = Rect::from_min_size(
        Pos2::new(rect.left() + 6.0 * zoom, rect.top() + 1.0),
        Vec2::new((rect.width() - 12.0 * zoom).max(1.0), (3.0 * zoom).max(1.5)),
    );
    painter.rect_filled(top_strip, CornerRadius::same(2), accent);

    // Artwork
    let c = Pos2::new(rect.center().x, rect.top() + rect.height() * 0.34);
    let s = Stroke::new((1.7 * zoom).clamp(1.0, 2.5), accent);
    let fill_dark = Color32::from_rgb(13, 20, 34);
    match dev.kind {
        NodeKind::Pc => {
            let monitor =
                Rect::from_center_size(c + Vec2::new(0.0, -3.0 * zoom), Vec2::new(34.0, 23.0) * zoom);
            painter.rect(monitor, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.rect_filled(
                monitor.shrink(3.5 * zoom),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 28),
            );
            painter.line_segment([c + Vec2::new(0.0, 8.5 * zoom), c + Vec2::new(0.0, 14.0 * zoom)], s);
            painter.line_segment(
                [c + Vec2::new(-10.0 * zoom, 14.0 * zoom), c + Vec2::new(10.0 * zoom, 14.0 * zoom)],
                Stroke::new(2.0 * zoom, accent),
            );
        }
        NodeKind::Laptop => {
            let screen =
                Rect::from_center_size(c + Vec2::new(0.0, -2.0 * zoom), Vec2::new(30.0, 20.0) * zoom);
            painter.rect(screen, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.rect_filled(
                screen.shrink(3.0 * zoom),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 28 } else { 8 }),
            );
            let base =
                Rect::from_center_size(c + Vec2::new(0.0, 10.5 * zoom), Vec2::new(40.0, 4.5) * zoom);
            painter.rect(base, CornerRadius::same(2), fill_dark, s, StrokeKind::Middle);
        }
        NodeKind::Workstation => {
            // Pro dual-NIC workstation: widescreen monitor + full tower chassis with LED
            let monitor = Rect::from_center_size(
                c + Vec2::new(-7.0 * zoom, -2.5 * zoom),
                Vec2::new(26.0, 19.0) * zoom,
            );
            painter.rect(monitor, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.rect_filled(
                monitor.shrink(3.0 * zoom),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 34 } else { 8 }),
            );
            painter.line_segment(
                [c + Vec2::new(-7.0 * zoom, 7.0 * zoom), c + Vec2::new(-7.0 * zoom, 12.5 * zoom)],
                s,
            );
            painter.line_segment(
                [c + Vec2::new(-14.0 * zoom, 12.5 * zoom), c + Vec2::new(0.0, 12.5 * zoom)],
                s,
            );
            let tower = Rect::from_center_size(
                c + Vec2::new(14.5 * zoom, 0.0),
                Vec2::new(12.0, 27.0) * zoom,
            );
            painter.rect(tower, CornerRadius::same(2), fill_dark, s, StrokeKind::Middle);
            painter.circle_filled(
                c + Vec2::new(14.5 * zoom, -8.0 * zoom),
                2.0 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
            );
            for dy in [-1.0, 3.0, 7.0] {
                painter.line_segment(
                    [c + Vec2::new(10.5 * zoom, dy * zoom), c + Vec2::new(18.5 * zoom, dy * zoom)],
                    Stroke::new((1.1 * zoom).max(0.8), accent),
                );
            }
        }
        NodeKind::ThinClient => {
            // Compact horizontal VDI micro-appliance
            let chassis = Rect::from_center_size(c, Vec2::new(34.0, 16.0) * zoom);
            painter.rect(chassis, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.circle_filled(
                c + Vec2::new(-10.0 * zoom, 0.0),
                2.5 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
            );
            for dy in [-3.0, 0.0, 3.0] {
                painter.line_segment(
                    [c + Vec2::new(-3.0 * zoom, dy * zoom), c + Vec2::new(11.5 * zoom, dy * zoom)],
                    Stroke::new((1.2 * zoom).max(0.8), accent),
                );
            }
        }
        NodeKind::Smartphone => {
            // Handheld smartphone with illuminated display + home indicator
            let phone = Rect::from_center_size(c, Vec2::new(18.0, 30.0) * zoom);
            painter.rect(phone, CornerRadius::same(4), fill_dark, s, StrokeKind::Middle);
            let screen = Rect::from_center_size(c + Vec2::new(0.0, -0.5 * zoom), Vec2::new(13.5, 22.0) * zoom);
            painter.rect_filled(
                screen,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 36 } else { 8 }),
            );
            painter.line_segment(
                [c + Vec2::new(-3.5 * zoom, -12.5 * zoom), c + Vec2::new(3.5 * zoom, -12.5 * zoom)],
                Stroke::new((1.2 * zoom).max(0.8), accent),
            );
            painter.circle_filled(c + Vec2::new(0.0, 12.2 * zoom), 1.6 * zoom, accent);
        }
        NodeKind::Tablet => {
            // Landscape touchscreen slate
            let slate = Rect::from_center_size(c, Vec2::new(34.0, 23.0) * zoom);
            painter.rect(slate, CornerRadius::same(4), fill_dark, s, StrokeKind::Middle);
            let screen = Rect::from_center_size(c + Vec2::new(-1.5 * zoom, 0.0), Vec2::new(26.0, 18.0) * zoom);
            painter.rect_filled(
                screen,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 36 } else { 8 }),
            );
            painter.circle_filled(c + Vec2::new(14.0 * zoom, 0.0), 1.6 * zoom, accent);
        }
        NodeKind::SingleBoardPc => {
            // SBC PCB with SoC die, GPIO 2-row pin header & activity LED
            let pcb = Rect::from_center_size(c, Vec2::new(34.0, 23.0) * zoom);
            painter.rect(pcb, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            let soc = Rect::from_center_size(c + Vec2::new(-2.0 * zoom, 2.5 * zoom), Vec2::new(11.0, 11.0) * zoom);
            painter.rect_filled(
                soc,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 110 } else { 40 }),
            );
            painter.rect_stroke(soc, CornerRadius::same(2), s, StrokeKind::Middle);
            for i in 0..7 {
                let px = c.x + (-11.0 + i as f32 * 3.6) * zoom;
                painter.circle_filled(Pos2::new(px, c.y - 7.5 * zoom), 1.2 * zoom, theme::ACCENT_POWER_LIVE);
                painter.circle_filled(Pos2::new(px, c.y - 4.8 * zoom), 1.2 * zoom, theme::ACCENT_POWER_LIVE);
            }
            painter.circle_filled(
                c + Vec2::new(11.5 * zoom, 6.5 * zoom),
                2.0 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
            );
        }
        NodeKind::NetworkPrinter => {
            // Office laser MFP printer: paper feeder + chassis + output sheet
            let top_tray = Rect::from_center_size(c + Vec2::new(0.0, -10.0 * zoom), Vec2::new(18.0, 7.0) * zoom);
            painter.rect(top_tray, CornerRadius::same(2), fill_dark, s, StrokeKind::Middle);
            let body = Rect::from_center_size(c + Vec2::new(0.0, -1.0 * zoom), Vec2::new(34.0, 14.0) * zoom);
            painter.rect(body, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            let out_paper = Rect::from_center_size(c + Vec2::new(0.0, 9.5 * zoom), Vec2::new(18.0, 9.0) * zoom);
            painter.rect(out_paper, CornerRadius::same(1), fill_dark, s, StrokeKind::Middle);
            painter.line_segment(
                [c + Vec2::new(-5.5 * zoom, 8.0 * zoom), c + Vec2::new(5.5 * zoom, 8.0 * zoom)],
                Stroke::new((1.1 * zoom).max(0.8), accent),
            );
            painter.line_segment(
                [c + Vec2::new(-5.5 * zoom, 11.0 * zoom), c + Vec2::new(2.5 * zoom, 11.0 * zoom)],
                Stroke::new((1.1 * zoom).max(0.8), accent),
            );
            painter.circle_filled(
                c + Vec2::new(11.5 * zoom, -3.0 * zoom),
                2.0 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
            );
        }
        NodeKind::PosTerminal => {
            // Retail POS register screen + cash drawer + card reader
            let screen = Rect::from_center_size(c + Vec2::new(-4.0 * zoom, -5.0 * zoom), Vec2::new(24.0, 15.0) * zoom);
            painter.rect(screen, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.rect_filled(
                screen.shrink(2.5 * zoom),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 36 } else { 8 }),
            );
            let drawer = Rect::from_center_size(c + Vec2::new(-2.0 * zoom, 9.0 * zoom), Vec2::new(32.0, 8.0) * zoom);
            painter.rect(drawer, CornerRadius::same(2), fill_dark, s, StrokeKind::Middle);
            let reader = Rect::from_center_size(c + Vec2::new(13.5 * zoom, -3.0 * zoom), Vec2::new(6.5, 13.0) * zoom);
            painter.rect(reader, CornerRadius::same(2), fill_dark, s, StrokeKind::Middle);
            painter.circle_filled(
                c + Vec2::new(13.5 * zoom, -6.5 * zoom),
                1.5 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
            );
        }
        NodeKind::SmartTv => {
            // Wide flat-panel smart TV + subtle stand
            let tv = Rect::from_center_size(c + Vec2::new(0.0, -3.0 * zoom), Vec2::new(40.0, 22.0) * zoom);
            painter.rect(tv, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.rect_filled(
                tv.shrink(2.5 * zoom),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 36 } else { 8 }),
            );
            painter.line_segment([c + Vec2::new(0.0, 8.0 * zoom), c + Vec2::new(0.0, 13.0 * zoom)], s);
            painter.line_segment(
                [c + Vec2::new(-11.0 * zoom, 13.0 * zoom), c + Vec2::new(11.0 * zoom, 13.0 * zoom)],
                Stroke::new(2.0 * zoom, accent),
            );
        }
        NodeKind::GameConsole => {
            // Sleek gaming controller / console glyph
            let pad = Rect::from_center_size(c, Vec2::new(38.0, 20.0) * zoom);
            painter.rect(pad, CornerRadius::same(8), fill_dark, s, StrokeKind::Middle);
            painter.rect_filled(
                pad.shrink(3.5 * zoom),
                CornerRadius::same(6),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 24 } else { 6 }),
            );
            // D-pad on left
            painter.line_segment([c + Vec2::new(-12.0 * zoom, 0.0), c + Vec2::new(-5.0 * zoom, 0.0)], s);
            painter.line_segment([c + Vec2::new(-8.5 * zoom, -3.5 * zoom), c + Vec2::new(-8.5 * zoom, 3.5 * zoom)], s);
            // Face buttons on right
            painter.circle_filled(c + Vec2::new(6.5 * zoom, -3.0 * zoom), 2.0 * zoom, accent);
            painter.circle_filled(c + Vec2::new(11.0 * zoom, 0.0), 2.0 * zoom, theme::ACCENT_CYAN);
            painter.circle_filled(c + Vec2::new(6.5 * zoom, 3.0 * zoom), 2.0 * zoom, theme::ACCENT_GREEN);
        }
        NodeKind::Kiosk => {
            // Standing self-service touchscreen kiosk
            let head = Rect::from_center_size(c + Vec2::new(0.0, -5.0 * zoom), Vec2::new(22.0, 20.0) * zoom);
            painter.rect(head, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.rect_filled(
                head.shrink(3.0 * zoom),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 38 } else { 8 }),
            );
            let ped = Rect::from_center_size(c + Vec2::new(0.0, 9.5 * zoom), Vec2::new(14.0, 9.0) * zoom);
            painter.rect(ped, CornerRadius::same(2), fill_dark, s, StrokeKind::Middle);
            painter.line_segment(
                [c + Vec2::new(-13.0 * zoom, 14.5 * zoom), c + Vec2::new(13.0 * zoom, 14.5 * zoom)],
                Stroke::new(2.0 * zoom, accent),
            );
        }
        NodeKind::IndustrialPlc => {
            // DIN-rail modular PLC with I/O banks + status LEDs
            let chassis = Rect::from_center_size(c, Vec2::new(36.0, 25.0) * zoom);
            painter.rect(chassis, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-6.0 * zoom, -12.5 * zoom), c + Vec2::new(-6.0 * zoom, 12.5 * zoom)], s);
            painter.line_segment([c + Vec2::new(6.0 * zoom, -12.5 * zoom), c + Vec2::new(6.0 * zoom, 12.5 * zoom)], s);
            for dy in [-6.5, 0.0, 6.5] {
                painter.circle_filled(
                    c + Vec2::new(-12.0 * zoom, dy * zoom),
                    2.0 * zoom,
                    if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
                );
                painter.circle_filled(
                    c + Vec2::new(0.0, dy * zoom),
                    2.0 * zoom,
                    if is_powered { accent } else { theme::ACCENT_POWER_DEAD },
                );
                painter.circle_filled(
                    c + Vec2::new(12.0 * zoom, dy * zoom),
                    2.0 * zoom,
                    if is_powered { theme::ACCENT_CYAN } else { theme::ACCENT_POWER_DEAD },
                );
            }
        }
        NodeKind::EdgeNode => {
            // Rugged fanless edge AI compute box with top heatsink fins
            let box_r = Rect::from_center_size(c + Vec2::new(0.0, 2.5 * zoom), Vec2::new(36.0, 20.0) * zoom);
            painter.rect(box_r, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            for dx in [-14.0, -9.3, -4.6, 0.0, 4.6, 9.3, 14.0] {
                painter.line_segment(
                    [c + Vec2::new(dx * zoom, -13.0 * zoom), c + Vec2::new(dx * zoom, -7.5 * zoom)],
                    s,
                );
            }
            painter.circle_filled(
                c + Vec2::new(-11.0 * zoom, 2.5 * zoom),
                2.5 * zoom,
                if is_powered { theme::ACCENT_CYAN } else { theme::ACCENT_POWER_DEAD },
            );
            painter.line_segment(
                [c + Vec2::new(-4.0 * zoom, 0.0), c + Vec2::new(12.0 * zoom, 0.0)],
                Stroke::new((1.4 * zoom).max(0.9), accent),
            );
            painter.line_segment(
                [c + Vec2::new(-4.0 * zoom, 5.0 * zoom), c + Vec2::new(8.0 * zoom, 5.0 * zoom)],
                Stroke::new((1.4 * zoom).max(0.9), accent),
            );
        }
        NodeKind::Cloud => {
            painter.circle(c + Vec2::new(-9.0 * zoom, 3.0 * zoom), 8.5 * zoom, fill_dark, s);
            painter.circle(c + Vec2::new(9.0 * zoom, 3.0 * zoom), 9.0 * zoom, fill_dark, s);
            painter.circle(c + Vec2::new(0.0, -4.0 * zoom), 10.0 * zoom, fill_dark, s);
            painter.rect_filled(
                Rect::from_center_size(
                    c + Vec2::new(0.0, 4.0 * zoom),
                    Vec2::new(20.0 * zoom, 10.0 * zoom),
                ),
                CornerRadius::ZERO,
                fill_dark,
            );
        }
        NodeKind::PowerSource => {
            let box_r =
                Rect::from_center_size(c + Vec2::new(0.0, 0.0), Vec2::new(28.0, 28.0) * zoom);
            painter.rect(box_r, CornerRadius::same(4), fill_dark, s, StrokeKind::Middle);
            let bolt = Stroke::new(2.2 * zoom, accent);
            painter.line_segment([c + Vec2::new(2.5 * zoom, -9.0 * zoom), c + Vec2::new(-4.0 * zoom, 1.0 * zoom)], bolt);
            painter.line_segment([c + Vec2::new(-4.0 * zoom, 1.0 * zoom), c + Vec2::new(4.0 * zoom, 1.0 * zoom)], bolt);
            painter.line_segment([c + Vec2::new(4.0 * zoom, 1.0 * zoom), c + Vec2::new(-2.5 * zoom, 9.0 * zoom)], bolt);
        }
        NodeKind::PoeInjector => {
            let brick = Rect::from_center_size(c, Vec2::new(36.0, 20.0) * zoom);
            painter.rect(brick, CornerRadius::same(4), fill_dark, s, StrokeKind::Middle);
            let bolt = Stroke::new(2.0 * zoom, if is_powered { theme::ACCENT_POWER_LIVE } else { accent });
            painter.line_segment([c + Vec2::new(2.0 * zoom, -7.0 * zoom), c + Vec2::new(-3.0 * zoom, 0.5 * zoom)], bolt);
            painter.line_segment([c + Vec2::new(-3.0 * zoom, 0.5 * zoom), c + Vec2::new(3.0 * zoom, 0.5 * zoom)], bolt);
            painter.line_segment([c + Vec2::new(3.0 * zoom, 0.5 * zoom), c + Vec2::new(-2.0 * zoom, 7.0 * zoom)], bolt);
        }
        NodeKind::WifiAp => {
            // Ceiling Wi-Fi 6 AP disc + radiating arcs
            painter.circle_filled(c + Vec2::new(0.0, 7.0 * zoom), 3.6 * zoom, accent);
            for r in [8.5_f32, 14.5_f32, 20.5_f32] {
                let mut pts = Vec::new();
                for step in 0..=10 {
                    let a = -std::f32::consts::FRAC_PI_4 * 3.0
                        + (step as f32 / 10.0) * std::f32::consts::FRAC_PI_2;
                    pts.push(c + Vec2::new(a.cos() * r * zoom, 7.0 * zoom + a.sin() * r * zoom));
                }
                painter.add(egui::Shape::line(pts, s));
            }
        }
        NodeKind::WirelessBridge => {
            // Directional dish + feed horn + mast
            painter.circle(c + Vec2::new(-5.0 * zoom, -1.0 * zoom), 11.5 * zoom, fill_dark, s);
            painter.line_segment(
                [c + Vec2::new(-5.0 * zoom, -1.0 * zoom), c + Vec2::new(7.5 * zoom, -8.5 * zoom)],
                s,
            );
            painter.circle_filled(c + Vec2::new(8.5 * zoom, -9.0 * zoom), 3.0 * zoom, accent);
            painter.line_segment(
                [c + Vec2::new(-5.0 * zoom, 10.5 * zoom), c + Vec2::new(-5.0 * zoom, 15.0 * zoom)],
                s,
            );
            painter.line_segment(
                [c + Vec2::new(-12.0 * zoom, 15.0 * zoom), c + Vec2::new(2.0 * zoom, 15.0 * zoom)],
                s,
            );
        }
        NodeKind::IpCamera => {
            // Bullet security camera + lens + REC LED
            let body = Rect::from_center_size(c + Vec2::new(-4.0 * zoom, -1.0 * zoom), Vec2::new(24.0, 14.0) * zoom);
            painter.rect(body, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.line_segment([body.right_top() + Vec2::new(0.0, 2.0 * zoom), c + Vec2::new(16.0 * zoom, -9.0 * zoom)], s);
            painter.line_segment([body.right_bottom() - Vec2::new(0.0, 2.0 * zoom), c + Vec2::new(16.0 * zoom, 7.0 * zoom)], s);
            painter.line_segment([c + Vec2::new(16.0 * zoom, -9.0 * zoom), c + Vec2::new(16.0 * zoom, 7.0 * zoom)], s);
            painter.circle_filled(
                c + Vec2::new(-11.0 * zoom, -1.0 * zoom),
                2.2 * zoom,
                if is_powered { theme::ACCENT_RED } else { theme::TEXT_MUTED },
            );
        }
        NodeKind::PtzCamera => {
            // Dome PTZ housing + dark optical sphere + lens
            let mount = Rect::from_center_size(c + Vec2::new(0.0, -10.0 * zoom), Vec2::new(30.0, 6.0) * zoom);
            painter.rect(mount, CornerRadius::same(2), fill_dark, s, StrokeKind::Middle);
            painter.circle(c + Vec2::new(0.0, 2.0 * zoom), 12.0 * zoom, fill_dark, s);
            painter.circle_filled(c + Vec2::new(3.0 * zoom, 3.0 * zoom), 4.5 * zoom, accent);
            painter.circle_filled(c + Vec2::new(4.2 * zoom, 1.8 * zoom), 1.4 * zoom, Color32::WHITE);
        }
        NodeKind::AccessController => {
            // Wall RFID keypad / badge reader
            let pad = Rect::from_center_size(c, Vec2::new(22.0, 29.0) * zoom);
            painter.rect(pad, CornerRadius::same(4), fill_dark, s, StrokeKind::Middle);
            painter.circle_filled(
                c + Vec2::new(0.0, -7.5 * zoom),
                3.0 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::TEXT_MUTED },
            );
            for dy in [1.0, 6.5] {
                for dx in [-5.0, 0.0, 5.0] {
                    painter.circle_filled(c + Vec2::new(dx * zoom, dy * zoom), 1.6 * zoom, accent);
                }
            }
        }
        NodeKind::VoipPhone => {
            // Desk VoIP phone + LCD screen + handset
            let base = Rect::from_center_size(c + Vec2::new(3.0 * zoom, 1.0 * zoom), Vec2::new(26.0, 22.0) * zoom);
            painter.rect(base, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            let handset = Rect::from_center_size(c + Vec2::new(-11.5 * zoom, 0.5 * zoom), Vec2::new(7.5, 25.0) * zoom);
            painter.rect_filled(handset, CornerRadius::same(3), accent);
            let lcd = Rect::from_center_size(c + Vec2::new(4.0 * zoom, -4.0 * zoom), Vec2::new(14.0, 7.5) * zoom);
            painter.rect(lcd, CornerRadius::same(1), Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 45), s, StrokeKind::Middle);
            for dy in [3.5, 7.5] {
                for dx in [-1.5, 3.5, 8.5] {
                    painter.circle_filled(c + Vec2::new(dx * zoom, dy * zoom), 1.3 * zoom, theme::TEXT_SECONDARY);
                }
            }
        }
        NodeKind::IpIntercom => {
            // Wall paging intercom speaker + call button
            let box_r = Rect::from_center_size(c, Vec2::new(24.0, 28.0) * zoom);
            painter.rect(box_r, CornerRadius::same(4), fill_dark, s, StrokeKind::Middle);
            for dy in [-8.0, -4.0, 0.0] {
                painter.line_segment(
                    [c + Vec2::new(-7.0 * zoom, dy * zoom), c + Vec2::new(7.0 * zoom, dy * zoom)],
                    s,
                );
            }
            painter.circle_filled(c + Vec2::new(0.0, 7.5 * zoom), 3.6 * zoom, accent);
        }
        NodeKind::IotSensor => {
            // Environmental IoT sensor pod with telemetry ring
            painter.circle(c, 12.0 * zoom, fill_dark, s);
            painter.circle_filled(c, 4.5 * zoom, accent);
            for (dx, dy) in [(-16.0, 0.0), (16.0, 0.0), (0.0, -16.0), (0.0, 16.0)] {
                painter.circle_filled(c + Vec2::new(dx * zoom, dy * zoom), 2.0 * zoom, accent);
            }
        }
        NodeKind::PoeLighting => {
            // Ceiling PoE smart LED fixture + glowing diffuser + rays
            let panel = Rect::from_center_size(c + Vec2::new(0.0, -4.0 * zoom), Vec2::new(34.0, 11.0) * zoom);
            painter.rect(panel, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            if is_powered {
                painter.rect_filled(
                    panel.shrink(2.5 * zoom),
                    CornerRadius::same(1),
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 165),
                );
            }
            for dx in [-10.0, 0.0, 10.0] {
                painter.line_segment([c + Vec2::new(dx * zoom, 4.5 * zoom), c + Vec2::new(dx * zoom, 12.0 * zoom)], s);
            }
        }
        NodeKind::DigitalSignage => {
            // Widescreen PoE++ display monitor + content bars
            let screen = Rect::from_center_size(c + Vec2::new(0.0, -2.0 * zoom), Vec2::new(36.0, 22.0) * zoom);
            painter.rect(screen, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            painter.rect_filled(
                screen.shrink(3.0 * zoom),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_powered { 45 } else { 10 }),
            );
            painter.line_segment([c + Vec2::new(-11.0 * zoom, -6.0 * zoom), c + Vec2::new(11.0 * zoom, -6.0 * zoom)], s);
            painter.line_segment([c + Vec2::new(-11.0 * zoom, -0.5 * zoom), c + Vec2::new(4.0 * zoom, -0.5 * zoom)], s);
            painter.line_segment([c + Vec2::new(-8.0 * zoom, 12.5 * zoom), c + Vec2::new(8.0 * zoom, 12.5 * zoom)], s);
        }
        NodeKind::MediaConverter => {
            // Compact RJ45-to-SFP optical media converter box with split ports & conversion arrows
            let box_r = Rect::from_center_size(c, Vec2::new(38.0, 20.0) * zoom);
            painter.rect(box_r, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            let rj = Rect::from_center_size(c + Vec2::new(-11.0 * zoom, 0.0), Vec2::new(9.0, 9.0) * zoom);
            painter.rect(rj, CornerRadius::same(1), Color32::from_rgb(8, 12, 20), Stroke::new((1.2 * zoom).max(0.8_f32), theme::ACCENT_CYAN), StrokeKind::Middle);
            let sfp = Rect::from_center_size(c + Vec2::new(11.0 * zoom, 0.0), Vec2::new(10.0, 9.0) * zoom);
            painter.rect(sfp, CornerRadius::same(1), Color32::from_rgb(8, 12, 20), Stroke::new((1.2 * zoom).max(0.8_f32), Color32::from_rgb(251, 146, 60)), StrokeKind::Middle);
            // Bidirectional conversion arrows
            painter.line_segment([c + Vec2::new(-4.0 * zoom, -2.5 * zoom), c + Vec2::new(4.0 * zoom, -2.5 * zoom)], s);
            painter.line_segment([c + Vec2::new(-4.0 * zoom, 2.5 * zoom), c + Vec2::new(4.0 * zoom, 2.5 * zoom)], s);
            painter.circle_filled(
                c + Vec2::new(0.0, -7.0 * zoom),
                1.7 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
            );
        }
        NodeKind::ConferencePhone => {
            // Iconic 3-legged star conference speakerphone + center ring + mic pods
            let pts = [
                c + Vec2::new(0.0, -13.0 * zoom),
                c + Vec2::new(13.5 * zoom, 10.0 * zoom),
                c + Vec2::new(-13.5 * zoom, 10.0 * zoom),
            ];
            for p_arm in pts {
                painter.line_segment([c, p_arm], Stroke::new((4.8 * zoom).clamp(2.2_f32, 7.0_f32), fill_dark));
                painter.line_segment([c, p_arm], Stroke::new((1.8 * zoom).clamp(1.0_f32, 2.8_f32), accent));
                painter.circle(p_arm, 3.6 * zoom, fill_dark, s);
            }
            painter.circle(c, 7.8 * zoom, fill_dark, s);
            painter.circle_filled(
                c,
                3.4 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
            );
        }
        NodeKind::CableModem => {
            // Sleek DOCSIS cable modem tower + 4 front status LEDs + rear coax stub
            let body = Rect::from_center_size(c + Vec2::new(-1.0 * zoom, 0.0), Vec2::new(18.0, 28.0) * zoom);
            painter.rect(body, CornerRadius::same(4), fill_dark, s, StrokeKind::Middle);
            // Coax F-connector stub on right
            painter.line_segment([c + Vec2::new(8.0 * zoom, 5.0 * zoom), c + Vec2::new(14.0 * zoom, 5.0 * zoom)], s);
            painter.circle_filled(c + Vec2::new(14.5 * zoom, 5.0 * zoom), 2.0 * zoom, theme::ACCENT_AMBER);
            // 4 vertical status LEDs (PWR / DS / US / ONLINE)
            for (idx, dy) in [-8.0_f32, -3.0, 2.0, 7.0].into_iter().enumerate() {
                let col = if !is_powered {
                    theme::ACCENT_POWER_DEAD
                } else if idx == 0 || idx == 3 {
                    theme::ACCENT_GREEN
                } else {
                    theme::ACCENT_CYAN
                };
                painter.circle_filled(c + Vec2::new(-1.0 * zoom, dy * zoom), 1.8 * zoom, col);
            }
        }
        NodeKind::CellularModem => {
            // Rugged cellular failover modem with dual angled LTE/5G antennas + signal bars
            let box_r = Rect::from_center_size(c + Vec2::new(0.0, 5.0 * zoom), Vec2::new(34.0, 16.0) * zoom);
            painter.rect(box_r, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            // Dual LTE dipole antennas
            painter.line_segment([c + Vec2::new(-11.0 * zoom, -3.0 * zoom), c + Vec2::new(-14.5 * zoom, -14.5 * zoom)], Stroke::new((2.0 * zoom).clamp(1.1_f32, 3.0_f32), accent));
            painter.line_segment([c + Vec2::new(11.0 * zoom, -3.0 * zoom), c + Vec2::new(14.5 * zoom, -14.5 * zoom)], Stroke::new((2.0 * zoom).clamp(1.1_f32, 3.0_f32), accent));
            painter.circle_filled(c + Vec2::new(-14.5 * zoom, -14.5 * zoom), 1.8 * zoom, accent);
            painter.circle_filled(c + Vec2::new(14.5 * zoom, -14.5 * zoom), 1.8 * zoom, accent);
            // 4 ascending LTE signal strength bars
            for i in 0..4 {
                let bh = (3.5 + i as f32 * 2.1) * zoom;
                let bx = c.x + (-7.5 + i as f32 * 5.0) * zoom;
                let bar = Rect::from_min_max(
                    Pos2::new(bx - 1.5 * zoom, c.y + 9.5 * zoom - bh),
                    Pos2::new(bx + 1.5 * zoom, c.y + 9.5 * zoom),
                );
                painter.rect_filled(bar, CornerRadius::same(1), if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD });
            }
        }
        NodeKind::SatelliteTerminal => {
            // Phased-array LEO satellite dish panel on angled mast + upward orbital signal arcs
            let dish_pts = vec![
                c + Vec2::new(-15.0 * zoom, -6.5 * zoom),
                c + Vec2::new(11.0 * zoom, -11.5 * zoom),
                c + Vec2::new(15.0 * zoom, -2.5 * zoom),
                c + Vec2::new(-11.0 * zoom, 2.5 * zoom),
            ];
            painter.add(egui::Shape::convex_polygon(dish_pts, fill_dark, s));
            // Tripod mast below phased array
            painter.line_segment([c + Vec2::new(0.0, 0.5 * zoom), c + Vec2::new(0.0, 12.5 * zoom)], s);
            painter.line_segment([c + Vec2::new(0.0, 8.0 * zoom), c + Vec2::new(-10.0 * zoom, 14.0 * zoom)], s);
            painter.line_segment([c + Vec2::new(0.0, 8.0 * zoom), c + Vec2::new(10.0 * zoom, 14.0 * zoom)], s);
            // Upward LEO signal dot + tiny arc
            if is_powered {
                painter.circle_filled(c + Vec2::new(12.0 * zoom, -14.5 * zoom), 2.1 * zoom, theme::ACCENT_CYAN);
                painter.line_segment(
                    [c + Vec2::new(4.0 * zoom, -13.5 * zoom), c + Vec2::new(10.5 * zoom, -15.5 * zoom)],
                    Stroke::new((1.2 * zoom).max(0.8_f32), theme::ACCENT_CYAN),
                );
            }
        }
        NodeKind::LoraGateway => {
            // Outdoor RF / LoRaWAN gateway enclosure + vertical dipole antenna + radiating RF waves
            let box_r = Rect::from_center_size(c + Vec2::new(0.0, 7.0 * zoom), Vec2::new(22.0, 15.0) * zoom);
            painter.rect(box_r, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            // Vertical RF dipole mast
            let tip = c + Vec2::new(0.0, -13.0 * zoom);
            painter.line_segment([c + Vec2::new(0.0, -0.5 * zoom), tip], Stroke::new((2.0 * zoom).clamp(1.1_f32, 3.0_f32), accent));
            painter.circle_filled(tip, 2.4 * zoom, accent);
            // Left & right concentric RF wave arcs from dipole tip
            for side in [-1.0_f32, 1.0_f32] {
                for r in [6.5_f32, 11.5_f32] {
                    let mut pts = Vec::new();
                    for step in 0..=8 {
                        let a = -0.75 + (step as f32 / 8.0) * 1.5;
                        pts.push(tip + Vec2::new(side * a.cos() * r * zoom, a.sin() * r * zoom));
                    }
                    painter.add(egui::Shape::line(pts, Stroke::new((1.3 * zoom).max(0.8_f32), accent)));
                }
            }
            painter.circle_filled(
                c + Vec2::new(0.0, 7.0 * zoom),
                2.0 * zoom,
                if is_powered { theme::ACCENT_GREEN } else { theme::ACCENT_POWER_DEAD },
            );
        }
        NodeKind::CircuitBreaker => {
            // Industrial electrical circuit breaker panel with 2×3 breaker toggles + main breaker
            let panel = Rect::from_center_size(c, Vec2::new(28.0, 30.0) * zoom);
            painter.rect(panel, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            // Main breaker header bar
            let main_r = Rect::from_center_size(c + Vec2::new(0.0, -9.5 * zoom), Vec2::new(18.0, 4.5) * zoom);
            let main_col = if dev.power.tripped {
                theme::ACCENT_RED
            } else if is_powered {
                theme::ACCENT_POWER_LIVE
            } else {
                theme::ACCENT_POWER_DEAD
            };
            painter.rect_filled(main_r, CornerRadius::same(1), main_col);
            // 2 columns × 3 rows of individual branch circuit breaker toggles
            for row in 0..3 {
                let by = c.y + (-2.0 + row as f32 * 5.8) * zoom;
                for col in 0..2 {
                    let bx = c.x + if col == 0 { -6.0 * zoom } else { 6.0 * zoom };
                    let idx = row * 2 + col;
                    let used = idx < outlets_used;
                    let sw_r = Rect::from_center_size(Pos2::new(bx, by), Vec2::new(8.5, 3.6) * zoom);
                    let sw_col = if dev.power.tripped {
                        theme::ACCENT_RED
                    } else if is_powered && used {
                        theme::ACCENT_GREEN
                    } else if is_powered {
                        Color32::from_rgb(56, 72, 96)
                    } else {
                        Color32::from_rgb(30, 38, 52)
                    };
                    painter.rect_filled(sw_r, CornerRadius::same(1), sw_col);
                }
            }
        }
        NodeKind::DieselGenerator => {
            // Heavy industrial standby diesel generator canopy + exhaust stack + louver vent + power bolt
            let canopy = Rect::from_center_size(c + Vec2::new(0.0, 3.0 * zoom), Vec2::new(38.0, 20.0) * zoom);
            painter.rect(canopy, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            // Exhaust muffler stack on top-left
            let stack = Rect::from_center_size(c + Vec2::new(-11.0 * zoom, -10.5 * zoom), Vec2::new(5.5, 8.0) * zoom);
            painter.rect(stack, CornerRadius::same(1), fill_dark, s, StrokeKind::Middle);
            // Radiator louver slats on left
            for dy in [-1.5_f32, 2.5, 6.5] {
                painter.line_segment(
                    [c + Vec2::new(-14.5 * zoom, dy * zoom), c + Vec2::new(-3.5 * zoom, dy * zoom)],
                    Stroke::new((1.2 * zoom).max(0.8_f32), accent),
                );
            }
            // Lightning bolt on right half
            let bolt_col = if dev.power.tripped {
                theme::ACCENT_RED
            } else if is_powered {
                theme::ACCENT_POWER_LIVE
            } else {
                theme::ACCENT_POWER_DEAD
            };
            let bolt = Stroke::new((1.9 * zoom).clamp(1.1_f32, 2.8_f32), bolt_col);
            let bc = c + Vec2::new(9.0 * zoom, 3.0 * zoom);
            painter.line_segment([bc + Vec2::new(2.0 * zoom, -6.5 * zoom), bc + Vec2::new(-2.8 * zoom, 0.5 * zoom)], bolt);
            painter.line_segment([bc + Vec2::new(-2.8 * zoom, 0.5 * zoom), bc + Vec2::new(2.8 * zoom, 0.5 * zoom)], bolt);
            painter.line_segment([bc + Vec2::new(2.8 * zoom, 0.5 * zoom), bc + Vec2::new(-2.0 * zoom, 6.5 * zoom)], bolt);
        }
        NodeKind::CoolingUnit => {
            // Tall precision In-Row CRAC cabinet with dual cooling fans + louver grille
            let cab = Rect::from_center_size(c, Vec2::new(26.0, 30.0) * zoom);
            painter.rect(cab, CornerRadius::same(3), fill_dark, s, StrokeKind::Middle);
            let spin = if is_powered { (now_secs * 4.5) as f32 } else { 0.4_f32 };
            for dy in [-6.8_f32, 6.8_f32] {
                let fc = c + Vec2::new(0.0, dy * zoom);
                let fr = 5.4 * zoom;
                painter.circle(
                    fc,
                    fr,
                    Color32::from_rgb(10, 18, 30),
                    Stroke::new((1.2 * zoom).max(0.8_f32), if is_powered { theme::ACCENT_CYAN } else { theme::BORDER_SUBTLE }),
                );
                for b in 0..4 {
                    let ang = spin + b as f32 * std::f32::consts::FRAC_PI_2;
                    painter.line_segment(
                        [fc, fc + Vec2::new(ang.cos() * (fr * 0.78), ang.sin() * (fr * 0.78))],
                        Stroke::new((1.1 * zoom).max(0.8_f32), if is_powered { theme::ACCENT_CYAN } else { theme::TEXT_MUTED }),
                    );
                }
            }
        }
        _ => {}
    }

    // Subtle top-right status pill on PoE PDs and In-Row Cooling Units
    if dev.kind.is_poe_pd() && zoom >= 0.55 {
        let (tag, col) = if is_powered {
            (format!("PoE {}W", dev.power_draw_watts()), theme::ACCENT_POWER_LIVE)
        } else {
            ("NO PoE".into(), theme::ACCENT_RED)
        };
        draw_fitted_text(
            painter,
            Pos2::new(rect.right() - 6.0 * zoom, rect.top() + 12.0 * zoom),
            Align2::RIGHT_CENTER,
            &tag,
            FontId::monospace((8.0 * zoom).clamp(4.6, 11.0)),
            col,
            (rect.width() * 0.42).max(10.0),
        );
    } else if dev.kind == NodeKind::CoolingUnit && zoom >= 0.55 {
        let (tag, col) = if is_powered {
            ("COOL 18°C", theme::ACCENT_CYAN)
        } else {
            ("CRAC OFF", theme::ACCENT_RED)
        };
        draw_fitted_text(
            painter,
            Pos2::new(rect.right() - 6.0 * zoom, rect.top() + 12.0 * zoom),
            Align2::RIGHT_CENTER,
            tag,
            FontId::monospace((7.8 * zoom).clamp(4.5, 10.8)),
            col,
            (rect.width() * 0.42).max(10.0),
        );
    }

    if zoom >= 0.45 {
        let card_text_w = (rect.width() - 12.0 * zoom).max(10.0);
        draw_fitted_text(
            painter,
            Pos2::new(rect.center().x, rect.top() + rect.height() * 0.65),
            Align2::CENTER_CENTER,
            &dev.name,
            FontId::proportional((12.2 * zoom).clamp(5.0, 18.0)),
            if is_powered {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_MUTED
            },
            card_text_w,
        );
        let subtitle = if matches!(
            dev.kind,
            NodeKind::PowerSource | NodeKind::CircuitBreaker | NodeKind::DieselGenerator
        ) {
            let max_out = dev.kind.max_power_outlets();
            if dev.power.tripped {
                "BREAKER TRIPPED".into()
            } else if is_powered {
                format!(
                    "{}W / {}W ({}/{})",
                    dev.power.current_load_watts, dev.power.max_watts, outlets_used, max_out
                )
            } else if dev.kind == NodeKind::DieselGenerator {
                "GEN STANDBY (OFF)".into()
            } else if dev.kind == NodeKind::CircuitBreaker && dev.power.power_switch {
                "NO INPUT POWER".into()
            } else {
                "BREAKER OFF".into()
            }
        } else if dev.kind == NodeKind::CoolingUnit {
            if is_powered {
                dev.primary_ip()
                    .map(|ip| format!("{ip} • 650W"))
                    .unwrap_or_else(|| "CRAC ACTIVE • 650W".into())
            } else {
                "NO POWER".into()
            }
        } else if dev.kind == NodeKind::PoeInjector {
            if is_powered {
                format!("PoE {}/{}W", dev.power.poe_load_watts, dev.power.poe_budget_watts)
            } else {
                "NO AC POWER".into()
            }
        } else if !is_powered {
            if dev.kind.is_poe_pd() {
                "NEEDS PoE".into()
            } else {
                "NO POWER".into()
            }
        } else {
            dev.primary_ip()
                .map(|ip| ip.to_string())
                .unwrap_or_else(|| {
                    dev.kind
                        .poe_standard_label()
                        .unwrap_or("Unconfigured")
                        .to_string()
                })
        };
        draw_fitted_text(
            painter,
            Pos2::new(rect.center().x, rect.top() + rect.height() * 0.81),
            Align2::CENTER_CENTER,
            &subtitle,
            FontId::monospace((9.2 * zoom).clamp(4.4, 13.5)),
            if !is_powered {
                theme::ACCENT_RED
            } else {
                theme::TEXT_SECONDARY
            },
            card_text_w,
        );
    }

    // RJ45 port jacks along bottom edge
    let port_r = (4.8 * zoom).clamp(3.0, 7.0);
    for (idx, p) in dev.ports.iter().enumerate() {
        let pos = floor_port_screen_pos(rect, idx, dev.ports.len());
        let is_port_hovered = hovered_port == Some(p.id);
        let is_cable_src = cable_from_port == Some(p.id);
        let recently_active = p
            .last_activity_tick
            .is_some_and(|t| current_tick.saturating_sub(t) <= 10);
        let vlan_vis = port_vlan_visual(dev, p);
        let is_stp_blocked = is_powered && p.admin_up && p.stp_role.is_blocking();

        let led_color = if !is_powered {
            Color32::from_rgb(24, 30, 40)
        } else if !p.admin_up {
            theme::ACCENT_RED
        } else if is_stp_blocked {
            theme::ACCENT_AMBER
        } else if recently_active {
            theme::ACCENT_CYAN
        } else if p.link_id.is_some() {
            theme::ACCENT_GREEN
        } else {
            Color32::from_rgb(71, 85, 105)
        };

        if recently_active || is_stp_blocked || is_port_hovered || is_cable_src {
            painter.circle_filled(
                pos,
                port_r * 2.0,
                Color32::from_rgba_unmultiplied(led_color.r(), led_color.g(), led_color.b(), 75),
            );
        }

        painter.circle_filled(pos, port_r + 1.5, theme::BG_CANVAS);
        painter.circle_filled(pos, port_r, led_color);
        if let Some((vlan_col, _)) = vlan_vis {
            painter.circle_stroke(pos, port_r + 2.2, Stroke::new(1.6_f32, vlan_col));
        }
        if is_port_hovered || is_cable_src {
            painter.circle_stroke(pos, port_r + 2.8, Stroke::new(1.5_f32, Color32::WHITE));
        }

        let floor_slot_w = floor_port_slot_width(rect, dev.ports.len());
        if zoom >= 0.72 && floor_slot_w >= 14.0 {
            let lbl_y = floor_port_label_y(pos.y, port_r, vlan_vis.is_some(), zoom);
            draw_fitted_text(
                painter,
                Pos2::new(pos.x, lbl_y),
                Align2::CENTER_CENTER,
                &p.name,
                FontId::monospace((8.0 * zoom).clamp(4.6, 11.0)),
                theme::TEXT_MUTED,
                (floor_slot_w - 3.0 * zoom).max(8.0),
            );
        }
    }
}

fn snap_scalar(v: f32, enabled: bool) -> f32 {
    if enabled {
        (v / GRID_SNAP_STEP).round() * GRID_SNAP_STEP
    } else {
        v
    }
}

fn snap_world_pos(p: Pos2, enabled: bool) -> Pos2 {
    Pos2::new(snap_scalar(p.x, enabled), snap_scalar(p.y, enabled))
}

fn zone_screen_rect(canvas_rect: Rect, state: &CanvasState, zone: &FloorZone) -> Rect {
    let center = state.world_to_screen(canvas_rect, Pos2::new(zone.position.x, zone.position.y));
    let size = Vec2::new(zone.size.x.max(ZONE_MIN_W), zone.size.y.max(ZONE_MIN_H)) * state.zoom;
    Rect::from_center_size(center, size)
}

fn zone_header_rect(z_rect: Rect, zoom: f32) -> Rect {
    let h = (ZONE_HEADER_H * zoom)
        .clamp(14.0, 34.0)
        .min(z_rect.height() * 0.45);
    Rect::from_min_size(z_rect.min, Vec2::new(z_rect.width(), h))
}

fn zone_resize_handle_rect(z_rect: Rect, zoom: f32) -> Rect {
    let sz = (18.0 * zoom)
        .clamp(12.0, 24.0)
        .min(z_rect.width() * 0.35)
        .min(z_rect.height() * 0.35);
    Rect::from_min_max(
        Pos2::new(z_rect.right() - sz, z_rect.bottom() - sz),
        z_rect.max,
    )
}

fn note_screen_rect(canvas_rect: Rect, state: &CanvasState, note: &StickyNote) -> Rect {
    let center = state.world_to_screen(canvas_rect, Pos2::new(note.position.x, note.position.y));
    let size = Vec2::new(NOTE_WORLD_W, NOTE_WORLD_H) * state.zoom;
    Rect::from_center_size(center, size)
}

#[allow(clippy::too_many_arguments)]
fn draw_floor_zone(
    painter: &egui::Painter,
    rect: Rect,
    zone: &FloorZone,
    zoom: f32,
    is_selected: bool,
    is_hovered: bool,
    is_header_hot: bool,
    is_resize_hot: bool,
) {
    let accent = zone_accent_color(zone.color);
    let r_px = (9.0 * zoom).clamp(4.0, 12.0) as u8;
    let rounding = CornerRadius::same(r_px);

    // Subtle outer glow when selected
    if is_selected {
        painter.rect_stroke(
            rect.expand(3.0),
            CornerRadius::same(r_px.saturating_add(2)),
            Stroke::new(
                3.0_f32,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 55),
            ),
            StrokeKind::Middle,
        );
    }

    // Translucent tinted body fill
    let fill_alpha: u8 = if is_selected {
        32
    } else if is_hovered {
        26
    } else {
        22
    };
    let border_alpha: u8 = if is_selected {
        235
    } else if is_hovered {
        175
    } else {
        118
    };
    let border_col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), border_alpha);
    let border_w: f32 = if is_selected { 2.0_f32 } else { 1.5_f32 };

    painter.rect(
        rect,
        rounding,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), fill_alpha),
        Stroke::new(border_w, border_col),
        StrokeKind::Middle,
    );

    // Solid tinted header strip with bold uppercase title
    let header_r = zone_header_rect(rect, zoom);
    let header_alpha: u8 = if is_selected || is_header_hot { 82 } else { 54 };
    painter.rect_filled(
        header_r,
        CornerRadius {
            nw: r_px,
            ne: r_px,
            sw: 0,
            se: 0,
        },
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), header_alpha),
    );
    painter.line_segment(
        [header_r.left_bottom(), header_r.right_bottom()],
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 130),
        ),
    );

    // Accent dot + bold uppercase zone title
    let dot_r = (3.2 * zoom).clamp(2.0, 4.5);
    let dot_x = header_r.left() + (10.0 * zoom).clamp(6.0, 14.0);
    painter.circle_filled(Pos2::new(dot_x, header_r.center().y), dot_r, accent);

    let title_upper = if zone.title.trim().is_empty() {
        "FLOOR ZONE".to_string()
    } else {
        zone.title.to_uppercase()
    };
    let text_left = dot_x + dot_r + (6.0 * zoom).clamp(4.0, 8.0);
    let max_title_w = (header_r.right() - text_left - 8.0 * zoom).max(0.0);
    if max_title_w > 12.0 {
        draw_fitted_text(
            painter,
            Pos2::new(text_left, header_r.center().y),
            Align2::LEFT_CENTER,
            &title_upper,
            FontId::monospace((11.0 * zoom).clamp(7.5, 14.0)),
            Color32::from_rgba_unmultiplied(240, 246, 255, if is_selected { 255 } else { 235 }),
            max_title_w,
        );
    }

    // Bottom-right resize grip triangle when hovered or selected
    if is_hovered || is_selected || is_resize_hot {
        let grip = zone_resize_handle_rect(rect, zoom);
        let pad = (3.0 * zoom).clamp(2.0, 4.0);
        let br = Pos2::new(grip.right() - pad, grip.bottom() - pad);
        let tr = Pos2::new(grip.right() - pad, grip.top() + pad);
        let bl = Pos2::new(grip.left() + pad, grip.bottom() - pad);
        let grip_col = if is_resize_hot { Color32::WHITE } else { accent };
        painter.add(egui::Shape::convex_polygon(
            vec![tr, br, bl],
            Color32::from_rgba_unmultiplied(
                grip_col.r(),
                grip_col.g(),
                grip_col.b(),
                if is_resize_hot { 175 } else { 105 },
            ),
            Stroke::new(1.0_f32, grip_col),
        ));
    }
}

fn draw_sticky_note(
    painter: &egui::Painter,
    rect: Rect,
    note: &StickyNote,
    zoom: f32,
    is_selected: bool,
    is_hovered: bool,
) {
    let accent = zone_accent_color(note.color);
    let r_px = (7.0 * zoom).clamp(3.0, 10.0) as u8;
    let rounding = CornerRadius::same(r_px);

    // Drop shadow
    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 4.0 * zoom)),
        rounding,
        Color32::from_rgba_unmultiplied(0, 0, 0, 115),
    );

    if is_selected {
        painter.rect_stroke(
            rect.expand(3.0),
            CornerRadius::same(r_px.saturating_add(2)),
            Stroke::new(
                3.0_f32,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 70),
            ),
            StrokeKind::Middle,
        );
    }

    // Crisp dark note card background
    let border_col = if is_selected {
        accent
    } else if is_hovered {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 195)
    } else {
        theme::BORDER_STRONG
    };
    painter.rect(
        rect,
        rounding,
        Color32::from_rgb(20, 28, 43),
        Stroke::new(if is_selected { 2.0_f32 } else { 1.2_f32 }, border_col),
        StrokeKind::Middle,
    );

    // Colored top pin strip
    let pin_h = (NOTE_PIN_H * zoom).clamp(4.0, 10.0);
    let pin_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), pin_h));
    painter.rect_filled(
        pin_rect,
        CornerRadius {
            nw: r_px,
            ne: r_px,
            sw: 0,
            se: 0,
        },
        accent,
    );

    if zoom < 0.38 {
        return;
    }

    let pad_x = (8.0 * zoom).clamp(4.0, 12.0);
    let title_y = pin_rect.bottom() + (10.0 * zoom).clamp(6.0, 14.0);
    let title_text = if note.title.trim().is_empty() {
        "Sticky Note"
    } else {
        note.title.as_str()
    };
    draw_fitted_text(
        painter,
        Pos2::new(rect.left() + pad_x, title_y),
        Align2::LEFT_CENTER,
        title_text,
        FontId::proportional((11.5 * zoom).clamp(7.0, 15.0)),
        theme::TEXT_PRIMARY,
        (rect.width() - pad_x * 2.0).max(8.0),
    );

    // Wrapped muted body text clipped inside card
    if zoom >= 0.48 && !note.body.trim().is_empty() {
        let body_top = title_y + (9.0 * zoom).clamp(5.0, 13.0);
        let body_rect = Rect::from_min_max(
            Pos2::new(rect.left() + pad_x, body_top),
            Pos2::new(rect.right() - pad_x, rect.bottom() - (6.0 * zoom).clamp(3.0, 9.0)),
        );
        if body_rect.width() > 12.0 && body_rect.height() > 8.0 {
            let clipped = painter.with_clip_rect(body_rect);
            let galley = clipped.layout(
                note.body.clone(),
                FontId::proportional((10.0 * zoom).clamp(6.5, 13.0)),
                theme::TEXT_SECONDARY,
                body_rect.width(),
            );
            clipped.galley(body_rect.min, galley, theme::TEXT_SECONDARY);
        }
    }
}

fn draw_template_ghost(
    painter: &egui::Painter,
    pos: Pos2,
    tpl: &TemplateRef,
    zoom: f32,
) {
    let size = Vec2::new(220.0, 112.0) * zoom.clamp(0.7, 1.25);
    let r = Rect::from_center_size(pos, size);
    painter.rect(
        r,
        CornerRadius::same(9),
        Color32::from_rgba_unmultiplied(167, 139, 250, 34),
        Stroke::new(2.0_f32, theme::ACCENT_VIOLET),
        StrokeKind::Middle,
    );
    let label = match tpl {
        TemplateRef::Builtin(id) => match *id {
            "core_rack" => "Core Network Rack (8U)".to_string(),
            "branch_closet" => "Branch PoE Closet (6U)".to_string(),
            "storage_pod" => "Storage & SAN Pod (8U)".to_string(),
            "ai_gpu_pod" => "8×GPU AI Cluster Pod (10U)".to_string(),
            "redundant_power" => "Redundant A/B Power Plant".to_string(),
            other => other.to_string(),
        },
        TemplateRef::Custom(path) => path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Custom Template")
            .to_string(),
    };
    draw_fitted_text(
        painter,
        Pos2::new(r.center().x, r.center().y - 10.0),
        Align2::CENTER_CENTER,
        "Drop Template Here",
        FontId::monospace(12.0),
        Color32::WHITE,
        (r.width() - 16.0).max(20.0),
    );
    draw_fitted_text(
        painter,
        Pos2::new(r.center().x, r.center().y + 10.0),
        Align2::CENTER_CENTER,
        &label,
        FontId::proportional(11.0),
        theme::ACCENT_VIOLET,
        (r.width() - 16.0).max(20.0),
    );
}

fn show_minimap_hud(
    ctx: &egui::Context,
    canvas_rect: Rect,
    sim: &Simulation,
    state: &mut CanvasState,
    now_secs: f64,
) {
    let (outer_w, outer_h, margin_x, margin_y, anchor_x, anchor_y) = if state.show_minimap {
        (
            198.0_f32,
            148.0_f32,
            6_i8,
            5_i8,
            canvas_rect.right() - 208.0,
            canvas_rect.bottom() - 158.0,
        )
    } else {
        (
            84.0_f32,
            26.0_f32,
            6_i8,
            2_i8,
            canvas_rect.right() - 94.0,
            canvas_rect.bottom() - 36.0,
        )
    };
    let inner_w = outer_w - (margin_x as f32 * 2.0) - 2.0;
    let inner_h = outer_h - (margin_y as f32 * 2.0) - 2.0;

    let min_x_pos = canvas_rect.left() + 8.0;
    let max_x_pos = (canvas_rect.right() - outer_w - 8.0).max(min_x_pos);
    let min_y_pos = canvas_rect.top() + 8.0;
    let max_y_pos = (canvas_rect.bottom() - outer_h - 8.0).max(min_y_pos);
    let pos = Pos2::new(
        anchor_x.clamp(min_x_pos, max_x_pos),
        anchor_y.clamp(min_y_pos, max_y_pos),
    );

    egui::Area::new(egui::Id::new("canvas_minimap_hud"))
        .fixed_pos(pos)
        .constrain_to(canvas_rect)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(17, 24, 39, 238))
                .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(margin_x, margin_y))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.set_height(inner_h);
                    ui.set_max_height(inner_h);
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);

                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, 20.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new("MAP")
                                    .monospace()
                                    .strong()
                                    .size(10.0)
                                    .color(theme::TEXT_SECONDARY),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let toggle_lbl = if state.show_minimap { "–" } else { "+" };
                                    let tip = if state.show_minimap {
                                        "Collapse minimap (M)"
                                    } else {
                                        "Expand minimap (M)"
                                    };
                                    let btn = egui::Button::new(
                                        RichText::new(toggle_lbl)
                                            .monospace()
                                            .strong()
                                            .size(11.0)
                                            .color(theme::TEXT_PRIMARY),
                                    )
                                    .min_size(Vec2::new(20.0, 18.0));
                                    if ui.add(btn).on_hover_text(tip).clicked() {
                                        state.show_minimap = !state.show_minimap;
                                    }
                                },
                            );
                        },
                    );

                    if !state.show_minimap {
                        return;
                    }

                    let (map_rect, resp) =
                        ui.allocate_exact_size(Vec2::new(184.0, 112.0), Sense::click_and_drag());
                    let mp = ui.painter_at(map_rect);
                    mp.rect(
                        map_rect,
                        CornerRadius::same(5),
                        theme::BG_CANVAS,
                        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
                        StrokeKind::Middle,
                    );

                    // Compute world bounding box covering all zones, racks, devices, notes, and current viewport
                    let view_tl = state.screen_to_world(canvas_rect, canvas_rect.min);
                    let view_br = state.screen_to_world(canvas_rect, canvas_rect.max);
                    let mut min_x = view_tl.x.min(view_br.x);
                    let mut max_x = view_tl.x.max(view_br.x);
                    let mut min_y = view_tl.y.min(view_br.y);
                    let mut max_y = view_tl.y.max(view_br.y);

                    for z in sim.zones.values() {
                        let hw = z.size.x.max(ZONE_MIN_W) * 0.5;
                        let hh = z.size.y.max(ZONE_MIN_H) * 0.5;
                        min_x = min_x.min(z.position.x - hw);
                        max_x = max_x.max(z.position.x + hw);
                        min_y = min_y.min(z.position.y - hh);
                        max_y = max_y.max(z.position.y + hh);
                    }
                    for r in sim.racks.values() {
                        let hw = RACK_WIDTH * 0.5;
                        let hh = rack_world_height(r.u_slots) * 0.5;
                        min_x = min_x.min(r.position.x - hw);
                        max_x = max_x.max(r.position.x + hw);
                        min_y = min_y.min(r.position.y - hh);
                        max_y = max_y.max(r.position.y + hh);
                    }
                    for d in sim.devices.values() {
                        if d.rack_mount.is_none() {
                            let sz = floor_node_world_size(d.kind) * 0.5;
                            min_x = min_x.min(d.position.x - sz.x);
                            max_x = max_x.max(d.position.x + sz.x);
                            min_y = min_y.min(d.position.y - sz.y);
                            max_y = max_y.max(d.position.y + sz.y);
                        }
                    }
                    for n in sim.notes.values() {
                        min_x = min_x.min(n.position.x - NOTE_WORLD_W * 0.5);
                        max_x = max_x.max(n.position.x + NOTE_WORLD_W * 0.5);
                        min_y = min_y.min(n.position.y - NOTE_WORLD_H * 0.5);
                        max_y = max_y.max(n.position.y + NOTE_WORLD_H * 0.5);
                    }

                    let pad_x = ((max_x - min_x) * 0.10).max(80.0);
                    let pad_y = ((max_y - min_y) * 0.10).max(80.0);
                    min_x -= pad_x;
                    max_x += pad_x;
                    min_y -= pad_y;
                    max_y += pad_y;

                    let world_w = (max_x - min_x).max(200.0);
                    let world_h = (max_y - min_y).max(160.0);
                    let inner = map_rect.shrink(4.0);
                    let scale = (inner.width().max(1.0) / world_w)
                        .min(inner.height().max(1.0) / world_h)
                        .max(1e-5);
                    let world_cx = (min_x + max_x) * 0.5;
                    let world_cy = (min_y + max_y) * 0.5;
                    let map_center = inner.center();

                    let to_map = |wx: f32, wy: f32| -> Pos2 {
                        Pos2::new(
                            map_center.x + (wx - world_cx) * scale,
                            map_center.y + (wy - world_cy) * scale,
                        )
                    };

                    // 1. Floor Zones
                    for z in sim.zones.values() {
                        let c = to_map(z.position.x, z.position.y);
                        let sz = Vec2::new((z.size.x * scale).max(4.0), (z.size.y * scale).max(4.0));
                        let zr = Rect::from_center_size(c, sz);
                        let col = zone_accent_color(z.color);
                        mp.rect(
                            zr,
                            CornerRadius::same(2),
                            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 48),
                            Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 150),
                            ),
                            StrokeKind::Middle,
                        );
                    }

                    // 2. Racks
                    for (&rid, r) in &sim.racks {
                        let c = to_map(r.position.x, r.position.y);
                        let sz = Vec2::new(
                            (RACK_WIDTH * scale).max(4.0),
                            (rack_world_height(r.u_slots) * scale).max(5.0),
                        );
                        let rr = Rect::from_center_size(c, sz);
                        let sel = state.is_rack_selected(rid);
                        mp.rect(
                            rr,
                            CornerRadius::same(1),
                            Color32::from_rgba_unmultiplied(
                                148,
                                163,
                                184,
                                if sel { 185 } else { 115 },
                            ),
                            Stroke::new(
                                1.0_f32,
                                if sel {
                                    theme::ACCENT_CYAN
                                } else {
                                    Color32::from_rgb(176, 192, 214)
                                },
                            ),
                            StrokeKind::Middle,
                        );
                    }

                    // 3. Sticky Notes
                    for n in sim.notes.values() {
                        let c = to_map(n.position.x, n.position.y);
                        let sz = Vec2::new(
                            (NOTE_WORLD_W * scale).max(3.5),
                            (NOTE_WORLD_H * scale).max(2.5),
                        );
                        let col = zone_accent_color(n.color);
                        mp.rect_filled(
                            Rect::from_center_size(c, sz),
                            CornerRadius::same(1),
                            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 180),
                        );
                    }

                    // 4. Devices (accent dots; pulsing red dot if tripped or unpowered!)
                    let pulse = ((now_secs * 5.0).sin() * 0.5 + 0.5) as f32;
                    let mut has_fault_dot = false;
                    for (&nid, dev) in &sim.devices {
                        let wp = sim.device_world_pos(nid);
                        let pt = to_map(wp.x, wp.y);
                        let has_branch_trip = dev.kind == NodeKind::CircuitBreaker
                            && dev.power.circuits.iter().any(|c| c.tripped);
                        let unpowered = !dev.is_powered()
                            && !dev.kind.is_passive()
                            && dev.kind != NodeKind::Cloud;
                        let fault = dev.power.tripped || has_branch_trip || unpowered;
                        if fault {
                            has_fault_dot = true;
                            let halo_r = 3.2 + pulse * 2.4;
                            let halo_a = ((1.0 - pulse * 0.5) * 145.0) as u8;
                            mp.circle_filled(
                                pt,
                                halo_r,
                                Color32::from_rgba_unmultiplied(239, 68, 68, halo_a),
                            );
                            mp.circle_filled(pt, 2.4, theme::ACCENT_RED);
                        } else {
                            let dot_col = theme::device_accent_for(dev);
                            mp.circle_filled(pt, 2.1, dot_col);
                        }
                    }
                    if has_fault_dot {
                        ctx.request_repaint_after(std::time::Duration::from_millis(80));
                    }

                    // 5. Current Camera Viewport Rectangle
                    let vp_min = to_map(view_tl.x, view_tl.y);
                    let vp_max = to_map(view_br.x, view_br.y);
                    let vp_rect = Rect::from_two_pos(vp_min, vp_max).intersect(map_rect);
                    mp.rect(
                        vp_rect,
                        CornerRadius::same(2),
                        Color32::from_rgba_unmultiplied(56, 189, 248, 22),
                        Stroke::new(1.5_f32, theme::ACCENT_CYAN),
                        StrokeKind::Middle,
                    );

                    // 6. Click or drag inside minimap immediately pans camera
                    if resp.clicked() || resp.dragged() {
                        if let Some(p) = resp.interact_pointer_pos() {
                            let target_wx = world_cx + (p.x - map_center.x) / scale.max(1e-5);
                            let target_wy = world_cy + (p.y - map_center.y) / scale.max(1e-5);
                            state.pan = Vec2::new(-target_wx, -target_wy);
                        }
                    }
                });
        });
}

fn draw_palette_ghost(
    painter: &egui::Painter,
    pos: Pos2,
    item: PaletteItemKind,
    zoom: f32,
    snap: Option<(RackId, u8, u8, bool)>,
) {
    match item {
        PaletteItemKind::Rack(u) => {
            let r = Rect::from_center_size(pos, Vec2::new(RACK_WIDTH, rack_world_height(u)) * zoom);
            painter.rect(
                r,
                CornerRadius::same(8),
                Color32::from_rgba_unmultiplied(56, 189, 248, 22),
                Stroke::new(2.0_f32, theme::ACCENT_CYAN),
                StrokeKind::Middle,
            );
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                format!("+ {u}U SERVER RACK"),
                FontId::monospace(13.0),
                Color32::WHITE,
            );
        }
        item if item.is_rack_mountable() => {
            let h = item.rack_units().unwrap_or(1);
            let accent = match snap {
                Some((_, _, _, true)) => theme::ACCENT_EMERALD,
                Some((_, _, _, false)) => theme::ACCENT_RED,
                None => theme::ACCENT_AMBER,
            };
            let w = (RACK_WIDTH - 2.0 * RACK_RAIL_W) * zoom;
            let r = Rect::from_center_size(pos, Vec2::new(w, h as f32 * RACK_SLOT_H * zoom));
            painter.rect(
                r,
                CornerRadius::same(5),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 35),
                Stroke::new(2.0_f32, accent),
                StrokeKind::Middle,
            );
            let label = if snap.is_some() {
                format!("{} ({h}U)", item.display_name())
            } else {
                format!("{} ({h}U) — Drop into a Rack!", item.display_name())
            };
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(12.0),
                Color32::WHITE,
            );
        }
        PaletteItemKind::Device(kind) => {
            let accent = theme::device_accent(kind);
            let r = Rect::from_center_size(pos, floor_node_world_size(kind) * zoom);
            painter.rect(
                r,
                CornerRadius::same(9),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 35),
                Stroke::new(2.0_f32, accent),
                StrokeKind::Middle,
            );
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                format!("+ {}", kind.display_name()),
                FontId::proportional(12.5),
                Color32::WHITE,
            );
        }
        PaletteItemKind::Server(_) => {}
    }
}

fn draw_infinite_grid(painter: &egui::Painter, rect: Rect, state: &CanvasState) {
    let minor_world = 40.0;
    let minor_screen = minor_world * state.safe_zoom();
    if !minor_screen.is_finite() || minor_screen < 8.0 {
        return;
    }

    let top_left_w = state.screen_to_world(rect, rect.min);
    let bot_right_w = state.screen_to_world(rect, rect.max);
    if !top_left_w.x.is_finite()
        || !top_left_w.y.is_finite()
        || !bot_right_w.x.is_finite()
        || !bot_right_w.y.is_finite()
    {
        return;
    }

    let start_x = (top_left_w.x / minor_world).floor() as i32;
    let end_x = (bot_right_w.x / minor_world).ceil() as i32;
    let start_y = (top_left_w.y / minor_world).floor() as i32;
    let end_y = (bot_right_w.y / minor_world).ceil() as i32;
    if end_x.saturating_sub(start_x) > 512 || end_y.saturating_sub(start_y) > 512 {
        return;
    }

    for ix in start_x..=end_x {
        let wx = ix as f32 * minor_world;
        let sx = state.world_to_screen(rect, Pos2::new(wx, 0.0)).x;
        let col = if ix % 5 == 0 {
            theme::GRID_MAJOR
        } else {
            theme::GRID_MINOR
        };
        painter.line_segment(
            [Pos2::new(sx, rect.top()), Pos2::new(sx, rect.bottom())],
            Stroke::new(1.0_f32, col),
        );
    }

    for iy in start_y..=end_y {
        let wy = iy as f32 * minor_world;
        let sy = state.world_to_screen(rect, Pos2::new(0.0, wy)).y;
        let col = if iy % 5 == 0 {
            theme::GRID_MAJOR
        } else {
            theme::GRID_MINOR
        };
        painter.line_segment(
            [Pos2::new(rect.left(), sy), Pos2::new(rect.right(), sy)],
            Stroke::new(1.0_f32, col),
        );
    }
}

fn draw_canvas_hud(
    painter: &egui::Painter,
    ctx: &egui::Context,
    rect: Rect,
    state: &CanvasState,
    tool_mode: ToolMode,
    active_cable_color: CableColor,
    now_secs: f64,
) {
    let (hint, col) = match tool_mode {
        ToolMode::Select => (
            "SELECT • Drag empty space to box-select • Right-drag/Middle-drag to pan • Right-click for menu • ? for shortcuts".to_string(),
            theme::TEXT_SECONDARY,
        ),
        ToolMode::PatchCable => {
            let c = theme::cable_color(active_cable_color);
            if state.cable_from.is_some() {
                (
                    format!("PATCH CABLE ({}) • Click target RJ45 jack or device (Esc to cancel)", active_cable_color.label()),
                    c,
                )
            } else {
                (
                    format!("PATCH CABLE ({}) • Click source RJ45 jack or device", active_cable_color.label()),
                    c,
                )
            }
        }
        ToolMode::PowerCord => {
            if state.power_from.is_some() {
                (
                    "POWER CORD • Click target device (or UPS/PDU) to plug in (Esc to cancel)".to_string(),
                    theme::ACCENT_POWER_LIVE,
                )
            } else {
                (
                    "POWER CORD • Click Wall Outlet, UPS, or PDU, then click device to power".to_string(),
                    theme::ACCENT_POWER_LIVE,
                )
            }
        }
        ToolMode::Ping => {
            if state.ping_source.is_some() {
                ("PING TOOL • Now click destination device!".to_string(), theme::ACCENT_BLUE)
            } else {
                ("PING TOOL • Click source device, then target device".to_string(), theme::ACCENT_BLUE)
            }
        }
    };

    let max_hud_w = (rect.width() - 20.0).max(60.0);
    let galley = painter.layout_no_wrap(hint.clone(), FontId::proportional(10.0), col);
    let hud_w = (galley.size().x + 14.0).min(max_hud_w);
    let hud_h = galley.size().y + 7.0;
    let hud_rect = Rect::from_min_size(rect.min + Vec2::new(10.0, 8.0), Vec2::new(hud_w, hud_h));
    painter.rect(
        hud_rect,
        CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(15, 22, 36, 172),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(51, 65, 85, 135)),
        StrokeKind::Middle,
    );
    draw_fitted_text(
        painter,
        Pos2::new(hud_rect.left() + 7.0, hud_rect.center().y),
        Align2::LEFT_CENTER,
        &hint,
        FontId::proportional(10.0),
        col,
        (hud_w - 14.0).max(16.0),
    );

    let zoom_txt = format!("{:.0}%", state.safe_zoom() * 100.0);
    let zg = painter.layout_no_wrap(zoom_txt, FontId::monospace(10.5), theme::TEXT_MUTED);
    let zsize = zg.size() + Vec2::new(14.0, 8.0);
    let minimap_reserve = if state.show_minimap { 216.0 } else { 102.0 };
    let zrect = Rect::from_min_size(
        Pos2::new(
            (rect.right() - minimap_reserve - zsize.x).max(rect.left() + 10.0),
            (rect.bottom() - zsize.y - 10.0).max(rect.top() + 8.0),
        ),
        zsize,
    );
    painter.rect(
        zrect,
        CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(17, 24, 39, 200),
        Stroke::new(1.0_f32, theme::BORDER_SUBTLE),
        StrokeKind::Middle,
    );
    painter.galley(zrect.min + Vec2::new(7.0, 4.0), zg, theme::TEXT_MUTED);

    if let Some((msg, tcol, expires)) = &state.status_toast {
        if now_secs < *expires {
            let max_toast_w = (rect.width() - 32.0).max(80.0);
            let tg = painter.layout_no_wrap(msg.clone(), FontId::proportional(12.0), Color32::WHITE);
            let tw = (tg.size().x + 22.0).min(max_toast_w);
            let th = tg.size().y + 12.0;
            let mut toast_y = rect.top() + 24.0;
            if rect.center().x - tw * 0.5 < hud_rect.right() + 8.0 {
                toast_y = hud_rect.bottom() + th * 0.5 + 6.0;
            }
            let trect = Rect::from_center_size(Pos2::new(rect.center().x, toast_y), Vec2::new(tw, th));
            painter.rect(
                trect,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(17, 24, 39, 235),
                Stroke::new(1.5_f32, *tcol),
                StrokeKind::Middle,
            );
            draw_fitted_text(
                painter,
                trect.center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(12.0),
                *tcol,
                (tw - 18.0).max(20.0),
            );
            let remaining = (*expires - now_secs).clamp(0.05, 4.0);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
        }
    }
}

struct RackPortBankMetrics {
    is_12p: bool,
    is_24p: bool,
    is_dense: bool,
    jack_w: f32,
    jack_h: f32,
    slot_w: f32,
}

fn rack_port_bank_metrics(rect: Rect, port_count: usize, zoom: f32) -> RackPortBankMetrics {
    let is_12p = port_count > 8 && port_count <= 12;
    let is_24p = port_count > 12;
    let is_dense = port_count > 8;
    let jack_w = if is_12p {
        (13.5 * zoom).clamp(6.5, 19.0)
    } else if is_24p {
        (12.2 * zoom).clamp(6.0, 18.0)
    } else if port_count >= 7 {
        (14.2 * zoom).clamp(7.5, 20.5)
    } else {
        (16.5 * zoom).clamp(9.0, 24.0)
    };
    let jack_h = if is_12p {
        (6.8 * zoom).clamp(4.0, 10.5)
    } else if is_24p {
        (9.6 * zoom).clamp(5.0, 14.5)
    } else {
        (13.5 * zoom).clamp(8.0, 20.0)
    };
    let bank_cols = if is_12p {
        6usize
    } else if is_24p {
        8usize
    } else {
        port_count.max(1)
    };
    let bank_w = (rect.width() * if is_dense { 0.53 } else { 0.51 }).max(1.0);
    let slot_w = bank_w / bank_cols as f32;
    RackPortBankMetrics {
        is_12p,
        is_24p,
        is_dense,
        jack_w,
        jack_h,
        slot_w,
    }
}

fn rack_port_vlan_pill_layout(
    chassis_rect: Rect,
    jack_rect: Rect,
    bank: &RackPortBankMetrics,
    zoom: f32,
) -> (f32, f32, f32) {
    if !bank.is_dense {
        let h = (7.4 * zoom).clamp(4.6, 10.6);
        let y = chassis_rect.top() + (4.9 * zoom).max(h * 0.5 + 0.8);
        (h, y, (6.2 * zoom).clamp(4.2, 9.0))
    } else if bank.is_12p {
        let h = (5.0 * zoom).clamp(3.6, 7.6);
        let gap = (0.9 * zoom).max(0.5);
        (h, jack_rect.top() - h * 0.5 - gap, (4.8 * zoom).clamp(3.6, 7.2))
    } else {
        let h = (5.6 * zoom).clamp(4.0, 8.4);
        let gap = (1.0 * zoom).max(0.6);
        (h, jack_rect.top() - h * 0.5 - gap, (5.2 * zoom).clamp(3.8, 7.8))
    }
}

fn rack_port_label_layout(
    jack_rect: Rect,
    bank: &RackPortBankMetrics,
    zoom: f32,
) -> (f32, f32) {
    if bank.is_12p {
        let font_sz = (5.0 * zoom).clamp(3.8, 7.6);
        let gap = (0.9 * zoom).max(0.5);
        (jack_rect.bottom() + font_sz * 0.5 + gap, font_sz)
    } else if bank.is_24p {
        let font_sz = (6.0 * zoom).clamp(4.0, 9.0);
        let gap = (1.0 * zoom).max(0.6);
        (jack_rect.bottom() + font_sz * 0.5 + gap, font_sz)
    } else {
        let font_sz = (7.2 * zoom).clamp(4.4, 10.5);
        (jack_rect.bottom() + 6.5 * zoom, font_sz)
    }
}

fn rack_port_blk_pill_layout(bank: &RackPortBankMetrics, zoom: f32) -> (f32, f32) {
    if bank.is_12p {
        let h = (5.6 * zoom).clamp(3.8, 8.2).min(bank.jack_h + 0.4 * zoom);
        (h, (4.8 * zoom).clamp(3.6, 7.2))
    } else if bank.is_24p {
        let h = (7.8 * zoom).clamp(4.8, 11.2).min(bank.jack_h + 0.4 * zoom);
        (h, (5.8 * zoom).clamp(4.0, 8.4))
    } else {
        let h = (8.2 * zoom).clamp(5.4, 11.5);
        (h, (6.0 * zoom).clamp(4.2, 8.6))
    }
}

fn floor_port_slot_width(node_rect: Rect, port_count: usize) -> f32 {
    if port_count <= 1 {
        node_rect.width() * 0.60
    } else {
        (node_rect.width() * 0.60) / (port_count - 1) as f32
    }
}

fn floor_port_vlan_pill_layout(pos_y: f32, port_r: f32, zoom: f32) -> (f32, f32) {
    let pill_h = (7.4 * zoom).clamp(4.8, 10.5);
    let gap = (2.8 * zoom).max(1.8);
    (pill_h, pos_y + port_r + pill_h * 0.5 + gap)
}

fn floor_port_label_y(pos_y: f32, port_r: f32, has_vlan: bool, zoom: f32) -> f32 {
    if has_vlan {
        let (pill_h, pill_y) = floor_port_vlan_pill_layout(pos_y, port_r, zoom);
        pill_y + pill_h * 0.5 + (5.2 * zoom).max(3.5)
    } else {
        pos_y + 11.0 * zoom
    }
}

/// Returns `(ring_color, compact_badge_text)` when a port carries a non-default VLAN assignment
/// (`Access(vid != 1)`, `Trunk`, or active Router-on-a-Stick `sub_interfaces`).
/// Default `Access(1)` ports return `None` so Starter Rack stays visually clutter-free.
fn port_vlan_visual(dev: &Device, port: &sim_core::Port) -> Option<(Color32, String)> {
    let eligible = dev.kind.is_layer2_switch()
        || dev.supports_vlan_subinterfaces()
        || !port.sub_interfaces.is_empty()
        || matches!(port.vlan_mode, PortVlanMode::Trunk { .. });
    if !eligible {
        return None;
    }
    if matches!(port.vlan_mode, PortVlanMode::Trunk { .. }) || !port.sub_interfaces.is_empty() {
        Some((theme::vlan_trunk_color(), "TRK".to_string()))
    } else if let PortVlanMode::Access(vid) = port.vlan_mode {
        if vid != 1 {
            Some((theme::vlan_color(vid), port.vlan_mode.short_label()))
        } else {
            None
        }
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_port_micro_pill(
    painter: &egui::Painter,
    center: Pos2,
    text: &str,
    accent: Color32,
    max_w: f32,
    pill_h: f32,
    font_sz: f32,
    dot_color: Option<Color32>,
) {
    let text_col = Color32::from_rgb(
        accent.r().saturating_add(48),
        accent.g().saturating_add(48),
        accent.b().saturating_add(48),
    );
    let pad_x = (2.6 * (pill_h / 8.0)).clamp(1.6, 3.8);
    let dot_r = if dot_color.is_some() {
        (pill_h * 0.22).clamp(1.2, 2.3)
    } else {
        0.0
    };
    let dot_extra = if dot_color.is_some() {
        dot_r * 2.0 + pad_x * 0.7
    } else {
        0.0
    };
    let measured_w = painter
        .layout_no_wrap(text.to_string(), FontId::monospace(font_sz), text_col)
        .size()
        .x;
    let w = (measured_w + dot_extra + pad_x * 2.0)
        .min(max_w)
        .max((dot_extra + 5.0).min(max_w));
    let pill_rect = Rect::from_center_size(center, Vec2::new(w, pill_h));
    let bg = Color32::from_rgba_unmultiplied(11, 15, 23, 238);
    painter.rect(
        pill_rect,
        CornerRadius::same((pill_h * 0.35).clamp(2.0, 4.0) as u8),
        bg,
        Stroke::new(1.0_f32, accent),
        StrokeKind::Middle,
    );
    if let Some(dc) = dot_color {
        let dot_x = pill_rect.left() + pad_x + dot_r;
        painter.circle_filled(Pos2::new(dot_x, pill_rect.center().y), dot_r, dc);
        let text_left = dot_x + dot_r + pad_x * 0.55;
        let avail_w = (pill_rect.right() - pad_x * 0.6 - text_left).max(3.0);
        draw_fitted_text(
            painter,
            Pos2::new(text_left + avail_w * 0.5, pill_rect.center().y),
            Align2::CENTER_CENTER,
            text,
            FontId::monospace(font_sz),
            text_col,
            avail_w,
        );
    } else {
        let avail_w = (pill_rect.width() - pad_x * 1.2).max(3.0);
        draw_fitted_text(
            painter,
            pill_rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::monospace(font_sz),
            text_col,
            avail_w,
        );
    }
}

fn draw_port_phase2_overlays(
    painter: &egui::Painter,
    sim: &Simulation,
    node_rects: &[(NodeId, Rect)],
    dragging_rack_node: Option<NodeId>,
    zoom: f32,
) {
    for &(nid, rect) in node_rects {
        if dragging_rack_node == Some(nid) {
            continue;
        }
        let Some(dev) = sim.device(nid) else {
            continue;
        };
        if dev.kind == NodeKind::CircuitBreaker {
            continue;
        }
        let is_powered = dev.kind.is_passive() || dev.is_powered();
        if dev.rack_mount.is_some() {
            let bank = rack_port_bank_metrics(rect, dev.ports.len(), zoom);
            for (idx, p) in dev.ports.iter().enumerate() {
                let vlan_vis = port_vlan_visual(dev, p);
                let is_blocked = is_powered && p.admin_up && p.stp_role.is_blocking();
                if vlan_vis.is_none() && !is_blocked {
                    continue;
                }
                let pos = rack_port_screen_pos(rect, idx, dev.ports.len());
                let jack_rect = Rect::from_center_size(pos, Vec2::new(bank.jack_w, bank.jack_h));

                if let Some((vlan_col, ref vlan_lbl)) = vlan_vis {
                    if zoom >= 0.58 && bank.slot_w >= 11.0 {
                        let (pill_h, pill_y, font_sz) =
                            rack_port_vlan_pill_layout(rect, jack_rect, &bank, zoom);
                        draw_port_micro_pill(
                            painter,
                            Pos2::new(pos.x, pill_y),
                            vlan_lbl,
                            vlan_col,
                            (bank.slot_w - 1.8 * zoom).max(8.0),
                            pill_h,
                            font_sz,
                            None,
                        );
                    }
                }

                if is_blocked {
                    if zoom >= 0.58 && bank.slot_w >= 11.0 {
                        let (pill_h, font_sz) = rack_port_blk_pill_layout(&bank, zoom);
                        draw_port_micro_pill(
                            painter,
                            pos,
                            "BLK",
                            theme::ACCENT_AMBER,
                            (bank.slot_w - 1.2 * zoom).max(10.0),
                            pill_h,
                            font_sz,
                            Some(theme::ACCENT_AMBER),
                        );
                    } else {
                        let r = (3.4 * zoom).clamp(2.2, 4.6);
                        painter.circle_filled(pos, r + 1.2, theme::BG_CANVAS);
                        painter.circle_filled(pos, r, theme::ACCENT_AMBER);
                    }
                }
            }
        } else {
            let port_r = (4.8 * zoom).clamp(3.0, 7.0);
            let floor_slot_w = floor_port_slot_width(rect, dev.ports.len());
            for (idx, p) in dev.ports.iter().enumerate() {
                let vlan_vis = port_vlan_visual(dev, p);
                let is_blocked = is_powered && p.admin_up && p.stp_role.is_blocking();
                if vlan_vis.is_none() && !is_blocked {
                    continue;
                }
                let pos = floor_port_screen_pos(rect, idx, dev.ports.len());
                if let Some((vlan_col, ref vlan_lbl)) = vlan_vis {
                    if zoom >= 0.58 && floor_slot_w >= 12.0 {
                        let (pill_h, pill_y) = floor_port_vlan_pill_layout(pos.y, port_r, zoom);
                        draw_port_micro_pill(
                            painter,
                            Pos2::new(pos.x, pill_y),
                            vlan_lbl,
                            vlan_col,
                            (floor_slot_w - 2.0 * zoom).max(10.0),
                            pill_h,
                            (6.2 * zoom).clamp(4.2, 9.0),
                            None,
                        );
                    }
                }
                if is_blocked {
                    if zoom >= 0.58 && floor_slot_w >= 12.0 {
                        let pill_h = (7.8 * zoom)
                            .clamp(5.0, 11.0)
                            .min(port_r * 2.0 + 1.0 * zoom);
                        draw_port_micro_pill(
                            painter,
                            pos,
                            "BLK",
                            theme::ACCENT_AMBER,
                            (floor_slot_w - 1.5 * zoom).max(10.0),
                            pill_h,
                            (5.8 * zoom).clamp(4.0, 8.4),
                            Some(theme::ACCENT_AMBER),
                        );
                    } else {
                        painter.circle_filled(pos, port_r + 1.2, theme::BG_CANVAS);
                        painter.circle_filled(pos, port_r, theme::ACCENT_AMBER);
                    }
                }
            }
        }
    }
}

fn draw_storm_loop_overlays(
    painter: &egui::Painter,
    ctx: &egui::Context,
    sim: &Simulation,
    link_curves: &HashMap<LinkId, CablePath>,
    zoom: f32,
    now_secs: f64,
) {
    if sim.active_storm_loops.is_empty() {
        return;
    }

    let safe_time = if now_secs.is_finite() { now_secs } else { 0.0 };
    let pulse = 0.5_f32 + 0.5_f32 * (safe_time * 5.0).sin() as f32;
    let zoom_scale = if zoom.is_finite() {
        zoom.clamp(0.75, 1.35)
    } else {
        1.0
    };
    let warm_r = 239u8.saturating_add((12.0 * pulse) as u8);
    let warm_g = 68u8.saturating_add((123.0 * pulse) as u8);
    let warm_b = 68u8.saturating_sub((32.0 * pulse) as u8);

    let mut drawn_links: BTreeSet<LinkId> = BTreeSet::new();
    let mut drew_any_storm = false;
    for storm in &sim.active_storm_loops {
        for &loop_link_id in &storm.loop_links {
            if !drawn_links.insert(loop_link_id) {
                continue;
            }
            let Some(curve) = link_curves.get(&loop_link_id) else {
                continue;
            };
            drew_any_storm = true;
            // Wide pulsing crimson outer halo
            curve.draw(
                painter,
                Stroke::new(
                    (10.5_f32 + pulse * 5.5_f32) * zoom_scale,
                    Color32::from_rgba_unmultiplied(239, 68, 68, (34.0 + pulse * 54.0) as u8),
                ),
                Vec2::ZERO,
            );
            // Mid pulsing crimson-to-amber warning glow arc
            curve.draw(
                painter,
                Stroke::new(
                    (5.2_f32 + pulse * 2.6_f32) * zoom_scale,
                    Color32::from_rgba_unmultiplied(
                        warm_r,
                        warm_g,
                        warm_b,
                        (96.0 + pulse * 96.0) as u8,
                    ),
                ),
                Vec2::ZERO,
            );
            // Animated glowing energy arcs orbiting along the loop cable
            if curve.total_len > 1.0 {
                const ARC_COUNT: usize = 3;
                const ARC_SPAN: f32 = 0.085;
                let base_phase = (safe_time * 0.75).rem_euclid(1.0) as f32;
                for k in 0..ARC_COUNT {
                    let t0 = (base_phase + k as f32 / ARC_COUNT as f32).rem_euclid(1.0);
                    let t1 = (t0 + ARC_SPAN).min(1.0);
                    if t1 - t0 > 0.01 {
                        let seg_pts = [
                            curve.eval(t0),
                            curve.eval(t0 + (t1 - t0) * 0.33),
                            curve.eval(t0 + (t1 - t0) * 0.67),
                            curve.eval(t1),
                        ];
                        let arc_stroke = Stroke::new(
                            (2.4_f32 + pulse * 0.9_f32) * zoom_scale,
                            Color32::from_rgba_unmultiplied(
                                254,
                                215,
                                170,
                                (170.0 + pulse * 75.0) as u8,
                            ),
                        );
                        for w in seg_pts.windows(2) {
                            if w[0].distance_sq(w[1]) > 0.25 {
                                painter.line_segment([w[0], w[1]], arc_stroke);
                            }
                        }
                    }
                }
            }
        }

        // Compact pure-ASCII "LOOP / STORM" warning pill near the midpoint of the first loop link
        if let Some(first_curve) = storm
            .loop_links
            .iter()
            .find_map(|lid| link_curves.get(lid))
        {
            drew_any_storm = true;
            let mid = first_curve.eval(0.5);
            let pill_center = mid + Vec2::new(0.0, -16.0 * zoom_scale.clamp(0.8, 1.25));
            let text_col = Color32::from_rgb(254, 226, 226);
            let galley = painter.layout_no_wrap(
                "LOOP / STORM".to_string(),
                FontId::monospace(9.8),
                text_col,
            );
            let pill_rect =
                Rect::from_center_size(pill_center, galley.size() + Vec2::new(12.0, 6.0));
            painter.rect_stroke(
                pill_rect.expand(1.5 + pulse * 1.8),
                CornerRadius::same(7),
                Stroke::new(
                    1.5_f32,
                    Color32::from_rgba_unmultiplied(239, 68, 68, (55.0 + pulse * 85.0) as u8),
                ),
                StrokeKind::Middle,
            );
            painter.rect(
                pill_rect,
                CornerRadius::same(6),
                Color32::from_rgba_unmultiplied(69, 10, 10, (220.0 + pulse * 25.0) as u8),
                Stroke::new(1.4_f32, Color32::from_rgb(warm_r, warm_g, warm_b)),
                StrokeKind::Middle,
            );
            painter.galley(pill_rect.center() - galley.size() * 0.5, galley, text_col);
        }
    }
    if drew_any_storm {
        ctx.request_repaint();
    }
}

fn packet_short_tag(visual: PacketVisualKind, protocol_label: &str) -> &'static str {
    match visual {
        PacketVisualKind::IcmpRequest => "ICMP",
        PacketVisualKind::IcmpReply => "REPLY",
        PacketVisualKind::Arp => "ARP",
        PacketVisualKind::Service => {
            if protocol_label.starts_with("DHCP") {
                "DHCP"
            } else if protocol_label.starts_with("DNS") {
                "DNS"
            } else {
                "SVC"
            }
        }
        PacketVisualKind::Http => "HTTP",
        PacketVisualKind::Video => "VID",
        PacketVisualKind::Backup => {
            if protocol_label == "AI-SYNC" {
                "AI"
            } else {
                "BKP"
            }
        }
        PacketVisualKind::Ddos => "DDOS",
        PacketVisualKind::Ospf => "OSPF",
        PacketVisualKind::Vpn => "VPN-ENC",
        PacketVisualKind::ErrorOrDrop => "ERR",
    }
}

fn draw_vpn_tunnel_overlays(
    painter: &egui::Painter,
    sim: &Simulation,
    node_rect_map: &HashMap<NodeId, Rect>,
    zoom: f32,
    tunnel_alpha: f32,
) {
    let alpha = clamp_unit(tunnel_alpha);
    if alpha <= 0.01 || sim.vpn_tunnels.is_empty() {
        return;
    }

    let safe_zoom = if zoom.is_finite() && zoom > 0.05 {
        zoom
    } else {
        1.0
    };
    let zoom_scale = safe_zoom.clamp(0.7, 1.35);
    let glow_stroke = Stroke::new(
        5.6_f32 * zoom_scale,
        Color32::from_rgba_unmultiplied(167, 139, 250, (44.0 * alpha).round() as u8),
    );
    let dash_stroke = Stroke::new(
        2.2_f32 * zoom_scale,
        Color32::from_rgba_unmultiplied(192, 132, 252, (205.0 * alpha).round() as u8),
    );
    let anchor_fill = Color32::from_rgba_unmultiplied(167, 139, 250, (70.0 * alpha).round() as u8);
    let anchor_stroke = Stroke::new(
        1.2_f32 * zoom_scale,
        Color32::from_rgba_unmultiplied(233, 213, 255, (190.0 * alpha).round() as u8),
    );

    let dash_len = 10.0 * zoom_scale;
    let gap_len = 6.5 * zoom_scale;
    let mut pair_counts: HashMap<(NodeId, NodeId), usize> = HashMap::new();

    for tunnel in sim.vpn_tunnels.values() {
        if !tunnel.enabled || !tunnel.active {
            continue;
        }
        let (Some(&rect_a), Some(&rect_b)) = (
            node_rect_map.get(&tunnel.node_a),
            node_rect_map.get(&tunnel.node_b),
        ) else {
            continue;
        };

        // Canonicalize endpoint order for parallel-tunnel separation so (A,B) and (B,A) never stack
        let (n_lo, n_hi) = if tunnel.node_a <= tunnel.node_b {
            (tunnel.node_a, tunnel.node_b)
        } else {
            (tunnel.node_b, tunnel.node_a)
        };
        let (p0, p2) = if tunnel.node_a <= tunnel.node_b {
            (rect_a.center(), rect_b.center())
        } else {
            (rect_b.center(), rect_a.center())
        };
        let delta = p2 - p0;
        let dist = delta.length();
        if !dist.is_finite() || dist < 4.0 {
            continue;
        }

        let pair_idx = {
            let entry = pair_counts.entry((n_lo, n_hi)).or_insert(0);
            let cur = *entry;
            *entry += 1;
            cur
        };

        // Perpendicular normal arching smoothly upward (alternating/fanning for parallel same-pair tunnels)
        let base_perp = if delta.x >= 0.0 {
            Vec2::new(delta.y, -delta.x) / dist
        } else {
            Vec2::new(-delta.y, delta.x) / dist
        };
        let side_sign = if pair_idx % 2 == 1 { -1.0_f32 } else { 1.0_f32 };
        let tier = (pair_idx / 2) as f32;
        let base_lift = (dist * 0.25).clamp(38.0 * safe_zoom, 190.0 * safe_zoom);
        let lift = base_lift + tier * 38.0 * safe_zoom;
        let ctrl =
            Pos2::new((p0.x + p2.x) * 0.5, (p0.y + p2.y) * 0.5) + base_perp * (lift * side_sign);

        let eval_quad = |t: f32| -> Pos2 {
            let u = 1.0 - t;
            Pos2::new(
                u * u * p0.x + 2.0 * u * t * ctrl.x + t * t * p2.x,
                u * u * p0.y + 2.0 * u * t * ctrl.y + t * t * p2.y,
            )
        };

        let steps = ((dist / (6.0 * safe_zoom.max(0.45))) as usize).clamp(36, 128);
        let mut pts: Vec<Pos2> = Vec::with_capacity(steps + 1);
        let mut cum_len: Vec<f32> = Vec::with_capacity(steps + 1);
        let mut acc = 0.0_f32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let pt = eval_quad(t);
            if let Some(&prev) = pts.last() {
                acc += prev.distance(pt);
            }
            pts.push(pt);
            cum_len.push(acc);
        }
        let total_len = acc.max(1e-3);

        let eval_dist = |target: f32| -> Pos2 {
            let clamped = target.clamp(0.0, total_len);
            let idx = match cum_len
                .binary_search_by(|v| v.partial_cmp(&clamped).unwrap_or(Ordering::Equal))
            {
                Ok(i) => return pts[i],
                Err(i) => i,
            };
            if idx == 0 {
                return pts[0];
            }
            if idx >= pts.len() {
                return *pts.last().unwrap_or(&p2);
            }
            let d0 = cum_len[idx - 1];
            let d1 = cum_len[idx];
            let frac = ((clamped - d0) / (d1 - d0).max(1e-5)).clamp(0.0, 1.0);
            pts[idx - 1].lerp(pts[idx], frac)
        };

        // Sample crisp curved dashed segments along the Bezier arc
        let mut d = 0.0_f32;
        while d < total_len {
            let seg_end = (d + dash_len).min(total_len);
            if seg_end - d >= 1.5 {
                let mid_d = (d + seg_end) * 0.5;
                let seg_pts = vec![eval_dist(d), eval_dist(mid_d), eval_dist(seg_end)];
                painter.add(egui::Shape::line(seg_pts.clone(), glow_stroke));
                painter.add(egui::Shape::line(seg_pts, dash_stroke));
            }
            d += dash_len + gap_len;
        }

        // Subtle endpoint anchors on both gateway nodes
        for ep in [p0, p2] {
            painter.circle_filled(ep, 4.2 * zoom_scale, anchor_fill);
            painter.circle_stroke(ep, 5.2 * zoom_scale, anchor_stroke);
        }

        // Midpoint dark-slate pill with crisp vector lock glyph + pure-ASCII "LOCK / VPN"
        let apex = eval_quad(0.5);
        let text_col = Color32::from_rgba_unmultiplied(233, 213, 255, (240.0 * alpha).round() as u8);
        let galley = painter.layout_no_wrap(
            "LOCK / VPN".to_string(),
            FontId::monospace(9.5),
            text_col,
        );
        let lock_w = 10.0_f32;
        let pad_x = 10.0_f32;
        let pad_y = 6.0_f32;
        let pill_size = Vec2::new(
            lock_w + 4.0 + galley.size().x + pad_x,
            galley.size().y.max(11.0) + pad_y,
        );
        let pill_rect = Rect::from_center_size(apex, pill_size);

        painter.rect_stroke(
            pill_rect.expand(1.6),
            CornerRadius::same(8),
            Stroke::new(
                1.4_f32,
                Color32::from_rgba_unmultiplied(167, 139, 250, (62.0 * alpha).round() as u8),
            ),
            StrokeKind::Middle,
        );
        painter.rect(
            pill_rect,
            CornerRadius::same(7),
            Color32::from_rgba_unmultiplied(15, 22, 36, (232.0 * alpha).round() as u8),
            Stroke::new(
                1.2_f32,
                Color32::from_rgba_unmultiplied(167, 139, 250, (220.0 * alpha).round() as u8),
            ),
            StrokeKind::Middle,
        );

        // Tiny crisp vector padlock inside the pill (pure vector geometry, zero emoji)
        let lock_cx = pill_rect.left() + 10.0;
        let lock_cy = pill_rect.center().y;
        let lock_stroke = Stroke::new(
            1.1_f32,
            Color32::from_rgba_unmultiplied(192, 132, 252, (235.0 * alpha).round() as u8),
        );
        let body_rect = Rect::from_center_size(Pos2::new(lock_cx, lock_cy + 1.8), Vec2::new(6.8, 5.2));
        painter.rect_stroke(body_rect, CornerRadius::same(1), lock_stroke, StrokeKind::Middle);
        let shackle_pts: Vec<Pos2> = (0..=6)
            .map(|i| {
                let angle = std::f32::consts::PI * (1.0 + i as f32 / 6.0);
                Pos2::new(
                    lock_cx + angle.cos() * 2.2,
                    lock_cy - 0.8 + angle.sin() * 2.4,
                )
            })
            .collect();
        painter.add(egui::Shape::line(shackle_pts, lock_stroke));

        let text_pos = Pos2::new(
            pill_rect.left() + 17.0,
            pill_rect.center().y - galley.size().y * 0.5,
        );
        painter.galley(text_pos, galley, text_col);
    }
}

fn format_link_throughput(link: &Link) -> (String, bool) {
    let spec = link.color.spec();
    let mbps = if link.current_mbps.is_finite() && link.current_mbps > 0.0 {
        link.current_mbps
    } else {
        0.0
    };
    let pct = if link.utilization_pct.is_finite() && link.utilization_pct > 0.0 {
        link.utilization_pct.clamp(0.0, 999.0)
    } else {
        0.0
    };
    let is_saturated = link.up && (pct >= 95.0 || (pct >= 90.0 && link.saturated_drops > 0));
    let rate_str = if mbps >= 1000.0 {
        let gbps = mbps / 1000.0;
        if (gbps - gbps.round()).abs() < 0.05 {
            format!("{gbps:.0} Gbps")
        } else {
            format!("{gbps:.1} Gbps")
        }
    } else {
        format!("{mbps:.0} Mbps")
    };
    let util_str = format!("{rate_str} ({pct:.0}%)");
    if is_saturated {
        (
            format!("{} \u{2022} {util_str} \u{2022} SATURATED", spec.speed_label),
            true,
        )
    } else {
        (format!("{} \u{2022} {util_str}", spec.speed_label), false)
    }
}

fn draw_diamond_filled(painter: &egui::Painter, center: Pos2, radius: f32, fill: Color32) {
    let pts = vec![
        Pos2::new(center.x, center.y - radius),
        Pos2::new(center.x + radius, center.y),
        Pos2::new(center.x, center.y + radius),
        Pos2::new(center.x - radius, center.y),
    ];
    painter.add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));
}

fn draw_rotated_square(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    angle: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let mut pts = Vec::with_capacity(4);
    for k in 0..4 {
        let a = angle + (k as f32) * std::f32::consts::FRAC_PI_2;
        pts.push(Pos2::new(
            center.x + radius * a.cos(),
            center.y + radius * a.sin(),
        ));
    }
    painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
}

#[allow(clippy::too_many_arguments)]
fn draw_packet_orb(
    painter: &egui::Painter,
    pos: Pos2,
    orb_r: f32,
    visual: PacketVisualKind,
    col: Color32,
    core: Color32,
    p_alpha: f32,
    now_secs: f64,
) {
    let halo_col = Color32::from_rgba_unmultiplied(
        col.r(),
        col.g(),
        col.b(),
        (50.0 * p_alpha).round() as u8,
    );
    match visual {
        PacketVisualKind::Http => {
            let http_halo = Color32::from_rgba_unmultiplied(
                col.r(),
                col.g(),
                col.b(),
                (62.0 * p_alpha).round() as u8,
            );
            painter.circle_filled(pos, orb_r * 2.25, http_halo);
            painter.circle_stroke(
                pos,
                orb_r * 1.32,
                Stroke::new(1.0_f32, fade_color(core, 0.55 * p_alpha)),
            );
            painter.circle_filled(pos, orb_r, col);
            painter.circle_filled(pos, orb_r * 0.5, core);
        }
        PacketVisualKind::Video => {
            draw_diamond_filled(painter, pos, orb_r * 2.15, halo_col);
            let outer_pts = vec![
                Pos2::new(pos.x, pos.y - orb_r * 1.28),
                Pos2::new(pos.x + orb_r * 1.28, pos.y),
                Pos2::new(pos.x, pos.y + orb_r * 1.28),
                Pos2::new(pos.x - orb_r * 1.28, pos.y),
            ];
            painter.add(egui::Shape::convex_polygon(
                outer_pts,
                col,
                Stroke::new(0.9_f32, fade_color(core, 0.75 * p_alpha)),
            ));
            draw_diamond_filled(painter, pos, orb_r * 0.56, core);
        }
        PacketVisualKind::Backup => {
            let halo_rect = Rect::from_center_size(pos, Vec2::splat(orb_r * 3.5));
            painter.rect_filled(halo_rect, CornerRadius::same(4), halo_col);
            let body_rect = Rect::from_center_size(pos, Vec2::splat(orb_r * 1.95));
            painter.rect_filled(body_rect, CornerRadius::same(2), col);
            painter.rect_stroke(
                body_rect,
                CornerRadius::same(2),
                Stroke::new(0.9_f32, fade_color(core, 0.75 * p_alpha)),
                StrokeKind::Middle,
            );
            let core_rect = Rect::from_center_size(pos, Vec2::splat(orb_r * 0.88));
            painter.rect_filled(core_rect, CornerRadius::same(1), core);
        }
        PacketVisualKind::Ddos => {
            let pulse = 0.5_f32 + 0.5_f32 * (now_secs * 11.0).sin() as f32;
            let r = orb_r * (1.05_f32 + 0.28_f32 * pulse);
            let pulse_halo = Color32::from_rgba_unmultiplied(
                col.r(),
                col.g(),
                col.b(),
                ((48.0 + 58.0 * pulse) * p_alpha).round() as u8,
            );
            painter.circle_filled(pos, r * (2.15_f32 + 0.55_f32 * pulse), pulse_halo);
            painter.circle_stroke(
                pos,
                r * (1.58_f32 + 0.25_f32 * pulse),
                Stroke::new(
                    1.4_f32,
                    fade_color(col, (0.55_f32 + 0.45_f32 * pulse) * p_alpha),
                ),
            );
            let rot = (now_secs * 2.2) as f32;
            draw_rotated_square(painter, pos, r * 1.32, rot, col, Stroke::NONE);
            draw_rotated_square(
                painter,
                pos,
                r * 1.32,
                rot + std::f32::consts::FRAC_PI_4,
                col,
                Stroke::NONE,
            );
            painter.circle_filled(pos, r * 0.82, col);
            painter.circle_filled(pos, r * 0.46, core);
        }
        PacketVisualKind::Ospf => {
            let pulse = 0.5_f32 + 0.5_f32 * (now_secs * 5.0).sin() as f32;
            let pulse_halo = Color32::from_rgba_unmultiplied(
                col.r(),
                col.g(),
                col.b(),
                ((38.0 + 34.0 * pulse) * p_alpha).round() as u8,
            );
            painter.circle_filled(pos, orb_r * (1.85_f32 + 0.35_f32 * pulse), pulse_halo);
            painter.circle_stroke(
                pos,
                orb_r * (1.28_f32 + 0.24_f32 * pulse),
                Stroke::new(
                    1.1_f32,
                    fade_color(core, (0.45_f32 + 0.4_f32 * pulse) * p_alpha),
                ),
            );
            painter.circle_filled(pos, orb_r * 0.92, col);
            painter.circle_filled(pos, orb_r * 0.46, core);
        }
        PacketVisualKind::Vpn => {
            let vpn_halo = Color32::from_rgba_unmultiplied(
                col.r(),
                col.g(),
                col.b(),
                (66.0 * p_alpha).round() as u8,
            );
            painter.circle_filled(pos, orb_r * 2.25, vpn_halo);
            painter.circle_stroke(
                pos,
                orb_r * 1.52,
                Stroke::new(1.0_f32, fade_color(core, 0.55 * p_alpha)),
            );
            let shield_pts = vec![
                Pos2::new(pos.x, pos.y - orb_r * 1.25),
                Pos2::new(pos.x + orb_r * 1.15, pos.y - orb_r * 0.65),
                Pos2::new(pos.x + orb_r * 0.88, pos.y + orb_r * 0.55),
                Pos2::new(pos.x, pos.y + orb_r * 1.3),
                Pos2::new(pos.x - orb_r * 0.88, pos.y + orb_r * 0.55),
                Pos2::new(pos.x - orb_r * 1.15, pos.y - orb_r * 0.65),
            ];
            painter.add(egui::Shape::convex_polygon(
                shield_pts,
                col,
                Stroke::new(1.0_f32, fade_color(core, 0.85 * p_alpha)),
            ));
            draw_diamond_filled(painter, pos, orb_r * 0.52, core);
        }
        PacketVisualKind::IcmpRequest
        | PacketVisualKind::IcmpReply
        | PacketVisualKind::Arp
        | PacketVisualKind::Service
        | PacketVisualKind::ErrorOrDrop => {
            painter.circle_filled(pos, orb_r * 2.1, halo_col);
            painter.circle_filled(pos, orb_r, col);
            painter.circle_filled(pos, orb_r * 0.48, core);
        }
    }
}

fn draw_pill_label(painter: &egui::Painter, center: Pos2, text: &str, border_col: Color32) {
    let galley = painter.layout_no_wrap(text.to_string(), FontId::monospace(9.5), Color32::WHITE);
    let r = Rect::from_center_size(center, galley.size() + Vec2::new(10.0, 5.0));
    painter.rect(
        r,
        CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(11, 15, 23, 225),
        Stroke::new(1.0_f32, border_col),
        StrokeKind::Middle,
    );
    painter.galley(r.center() - galley.size() * 0.5, galley, Color32::WHITE);
}

/// Draw single-line text strictly within `max_width` pixels by gently scaling font size down
/// first and ellipsizing with `…` if still wider. Returns the rendered width in screen pixels.
fn draw_fitted_text(
    painter: &egui::Painter,
    anchor: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> f32 {
    if text.is_empty() || max_width <= 2.0 {
        return 0.0;
    }

    let mut chosen_font = font.clone();
    let mut galley = painter.layout_no_wrap(text.to_string(), chosen_font.clone(), color);

    if galley.size().x > max_width {
        let ratio = (max_width / galley.size().x).clamp(0.76, 1.0);
        let scaled_size = (font.size * ratio).max(4.2);
        if (scaled_size - chosen_font.size).abs() > 0.05 {
            chosen_font.size = scaled_size;
            galley = painter.layout_no_wrap(text.to_string(), chosen_font.clone(), color);
        }
    }

    if galley.size().x > max_width {
        let chars: Vec<char> = text.chars().collect();
        let mut lo = 0usize;
        let mut hi = chars.len();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let mut cand: String = chars[..mid].iter().collect();
            cand.push('…');
            let g = painter.layout_no_wrap(cand, chosen_font.clone(), color);
            if g.size().x <= max_width {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let truncated = if lo == 0 {
            "…".to_string()
        } else {
            let mut s: String = chars[..lo].iter().collect();
            s.push('…');
            s
        };
        galley = painter.layout_no_wrap(truncated, chosen_font, color);
    }

    let size = galley.size();
    let pos = align.anchor_size(anchor, size).min;
    painter.galley(pos, galley, color);
    size.x
}

fn point_to_segment_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = a + ab * t;
    p.distance(proj)
}

fn draw_dashed_line(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke) {
    let total = a.distance(b);
    if total < 1.0 {
        return;
    }
    let dir = (b - a) / total;
    let dash = 8.0;
    let gap = 6.0;
    let mut d = 0.0;
    while d < total {
        let seg_end = (d + dash).min(total);
        painter.line_segment([a + dir * d, a + dir * seg_end], stroke);
        d += dash + gap;
    }
}

/// Shift a group of racks and floor-standing devices by `delta` in world coordinates,
/// along with custom waypoints of any patch cables or AC power cords wholly inside the moving group.
pub fn translate_selection_group(
    sim: &mut Simulation,
    racks: &[RackId],
    floor_nodes: &[NodeId],
    delta: Vec2,
) {
    if delta == Vec2::ZERO || (racks.is_empty() && floor_nodes.is_empty()) {
        return;
    }

    let mut moving_racks = BTreeSet::new();
    for &rid in racks {
        if let Some(r) = sim.rack_mut(rid) {
            r.position.x += delta.x;
            r.position.y += delta.y;
            moving_racks.insert(rid);
        }
    }

    let mut moving_nodes = BTreeSet::new();
    for &nid in floor_nodes {
        if let Some(dev) = sim.device_mut(nid) {
            if dev.rack_mount.is_none() {
                dev.position.x += delta.x;
                dev.position.y += delta.y;
                moving_nodes.insert(nid);
            }
        }
    }
    for dev in sim.devices.values() {
        if let Some(m) = dev.rack_mount {
            if moving_racks.contains(&m.rack_id) {
                moving_nodes.insert(dev.id);
            }
        }
    }

    let internal_links: Vec<LinkId> = sim
        .links
        .values()
        .filter(|l| {
            !l.waypoints.is_empty()
                && moving_nodes.contains(&l.node_a)
                && moving_nodes.contains(&l.node_b)
        })
        .map(|l| l.id)
        .collect();
    for lid in internal_links {
        if let Some(l) = sim.links.get_mut(&lid) {
            for wp in &mut l.waypoints {
                wp.x += delta.x;
                wp.y += delta.y;
            }
        }
    }

    let internal_plinks: Vec<PowerLinkId> = sim
        .power_links
        .values()
        .filter(|pl| {
            !pl.waypoints.is_empty()
                && moving_nodes.contains(&pl.source_node)
                && moving_nodes.contains(&pl.target_node)
        })
        .map(|pl| pl.id)
        .collect();
    for plid in internal_plinks {
        if let Some(pl) = sim.power_links.get_mut(&plid) {
            for wp in &mut pl.waypoints {
                wp.x += delta.x;
                wp.y += delta.y;
            }
        }
    }
}

/// Align or evenly distribute multi-selected racks and floor-standing devices.
pub fn apply_align(sim: &mut Simulation, state: &CanvasState, op: AlignOp) -> bool {
    apply_align_selection(sim, &state.selected_racks, &state.selected_nodes, op)
}

/// Align or distribute a given set of racks and floor devices (also used by Inspector).
pub fn apply_align_selection(
    sim: &mut Simulation,
    selected_racks: &BTreeSet<RackId>,
    selected_nodes: &BTreeSet<NodeId>,
    op: AlignOp,
) -> bool {
    #[derive(Clone, Copy)]
    enum Target {
        Rack(RackId),
        FloorNode(NodeId),
    }

    struct Entry {
        target: Target,
        cx: f32,
        cy: f32,
        hw: f32,
        hh: f32,
    }

    let mut entries: Vec<Entry> = Vec::new();
    for &rid in selected_racks {
        if let Some(r) = sim.rack(rid) {
            entries.push(Entry {
                target: Target::Rack(rid),
                cx: r.position.x,
                cy: r.position.y,
                hw: RACK_WIDTH * 0.5,
                hh: rack_world_height(r.u_slots) * 0.5,
            });
        }
    }
    for &nid in selected_nodes {
        if let Some(d) = sim.device(nid) {
            if d.rack_mount.is_none() {
                let half = floor_node_world_size(d.kind) * 0.5;
                entries.push(Entry {
                    target: Target::FloorNode(nid),
                    cx: d.position.x,
                    cy: d.position.y,
                    hw: half.x,
                    hh: half.y,
                });
            }
        }
    }

    if entries.len() < 2 {
        return false;
    }

    let mut deltas: Vec<(Target, Vec2)> = Vec::with_capacity(entries.len());

    match op {
        AlignOp::Left => {
            let min_left = entries
                .iter()
                .map(|e| e.cx - e.hw)
                .fold(f32::INFINITY, f32::min);
            for e in &entries {
                let dx = (min_left + e.hw) - e.cx;
                deltas.push((e.target, Vec2::new(dx, 0.0)));
            }
        }
        AlignOp::Top => {
            let min_top = entries
                .iter()
                .map(|e| e.cy - e.hh)
                .fold(f32::INFINITY, f32::min);
            for e in &entries {
                let dy = (min_top + e.hh) - e.cy;
                deltas.push((e.target, Vec2::new(0.0, dy)));
            }
        }
        AlignOp::CenterX => {
            let min_left = entries
                .iter()
                .map(|e| e.cx - e.hw)
                .fold(f32::INFINITY, f32::min);
            let max_right = entries
                .iter()
                .map(|e| e.cx + e.hw)
                .fold(f32::NEG_INFINITY, f32::max);
            let target_cx = (min_left + max_right) * 0.5;
            for e in &entries {
                deltas.push((e.target, Vec2::new(target_cx - e.cx, 0.0)));
            }
        }
        AlignOp::CenterY => {
            let min_top = entries
                .iter()
                .map(|e| e.cy - e.hh)
                .fold(f32::INFINITY, f32::min);
            let max_bottom = entries
                .iter()
                .map(|e| e.cy + e.hh)
                .fold(f32::NEG_INFINITY, f32::max);
            let target_cy = (min_top + max_bottom) * 0.5;
            for e in &entries {
                deltas.push((e.target, Vec2::new(0.0, target_cy - e.cy)));
            }
        }
        AlignOp::DistributeH => {
            if entries.len() < 3 {
                return false;
            }
            entries.sort_by(|a, b| a.cx.total_cmp(&b.cx));
            let first = &entries[0];
            let last = &entries[entries.len() - 1];
            let total_w: f32 = entries.iter().map(|e| e.hw * 2.0).sum();
            let span = (last.cx + last.hw) - (first.cx - first.hw);
            let total_gap = span - total_w;
            if total_gap >= 0.0 {
                let gap = total_gap / (entries.len() - 1) as f32;
                let mut cursor = first.cx - first.hw;
                for e in &entries {
                    let target_cx = cursor + e.hw;
                    deltas.push((e.target, Vec2::new(target_cx - e.cx, 0.0)));
                    cursor += e.hw * 2.0 + gap;
                }
            } else {
                let start_cx = first.cx;
                let step = (last.cx - start_cx) / (entries.len() - 1) as f32;
                for (i, e) in entries.iter().enumerate() {
                    let target_cx = start_cx + step * i as f32;
                    deltas.push((e.target, Vec2::new(target_cx - e.cx, 0.0)));
                }
            }
        }
        AlignOp::DistributeV => {
            if entries.len() < 3 {
                return false;
            }
            entries.sort_by(|a, b| a.cy.total_cmp(&b.cy));
            let first = &entries[0];
            let last = &entries[entries.len() - 1];
            let total_h: f32 = entries.iter().map(|e| e.hh * 2.0).sum();
            let span = (last.cy + last.hh) - (first.cy - first.hh);
            let total_gap = span - total_h;
            if total_gap >= 0.0 {
                let gap = total_gap / (entries.len() - 1) as f32;
                let mut cursor = first.cy - first.hh;
                for e in &entries {
                    let target_cy = cursor + e.hh;
                    deltas.push((e.target, Vec2::new(0.0, target_cy - e.cy)));
                    cursor += e.hh * 2.0 + gap;
                }
            } else {
                let start_cy = first.cy;
                let step = (last.cy - start_cy) / (entries.len() - 1) as f32;
                for (i, e) in entries.iter().enumerate() {
                    let target_cy = start_cy + step * i as f32;
                    deltas.push((e.target, Vec2::new(0.0, target_cy - e.cy)));
                }
            }
        }
    }

    let mut moved = false;
    for (target, delta) in deltas {
        if !delta.x.is_finite() || !delta.y.is_finite() || delta.length_sq() <= 1e-4 {
            continue;
        }
        moved = true;
        match target {
            Target::Rack(rid) => translate_selection_group(sim, &[rid], &[], delta),
            Target::FloorNode(nid) => translate_selection_group(sim, &[], &[nid], delta),
        }
    }
    if moved {
        sim.recompute_power_grid(false);
    }
    moved
}

/// Determine which racks and devices fall inside a screen-space drag box (`sel_rect`).
/// Selecting a rack's header, ≥45% of its cabinet, or an empty rack selects the rack itself;
/// dragging strictly across specific mounted devices inside a rack selects those devices.
fn compute_box_selection(
    sim: &Simulation,
    sel_rect: Rect,
    rack_rects: &HashMap<RackId, Rect>,
    node_rects: &[(NodeId, Rect)],
    zoom: f32,
) -> (Vec<RackId>, Vec<NodeId>) {
    let mut hit_racks = Vec::new();
    let mut hit_rack_set = BTreeSet::new();

    for (&rid, &r_rect) in rack_rects {
        if !sel_rect.intersects(r_rect) {
            continue;
        }
        let header_rect = Rect::from_min_max(
            r_rect.min,
            Pos2::new(r_rect.right(), r_rect.top() + RACK_HEADER_H * zoom),
        );
        let overlap = sel_rect.intersect(r_rect);
        let overlap_area = overlap.width().max(0.0) * overlap.height().max(0.0);
        let rack_area = (r_rect.width() * r_rect.height()).max(1.0);
        let has_mounted = sim
            .devices
            .values()
            .any(|d| d.rack_mount.is_some_and(|m| m.rack_id == rid));

        if sel_rect.intersects(header_rect)
            || sel_rect.contains_rect(r_rect)
            || overlap_area >= rack_area * 0.45
            || !has_mounted
        {
            hit_racks.push(rid);
            hit_rack_set.insert(rid);
        }
    }

    let mut hit_nodes = Vec::new();
    for &(nid, dev_rect) in node_rects {
        if !sel_rect.intersects(dev_rect) {
            continue;
        }
        if let Some(dev) = sim.device(nid) {
            if let Some(m) = dev.rack_mount {
                if hit_rack_set.contains(&m.rack_id) {
                    continue;
                }
            }
            hit_nodes.push(nid);
        }
    }

    (hit_racks, hit_nodes)
}

fn show_context_menu(
    ctx: &egui::Context,
    canvas_rect: Rect,
    sim: &Simulation,
    state: &CanvasState,
    menu: CanvasContextMenu,
    caps: CanvasCapabilities,
) -> Option<CanvasContextAction> {
    let mut chosen: Option<CanvasContextAction> = None;
    let menu_w = 232.0;
    let approx_h = 415.0;
    let pos = Pos2::new(
        menu.screen_pos
            .x
            .clamp(canvas_rect.left() + 6.0, (canvas_rect.right() - menu_w - 6.0).max(canvas_rect.left() + 6.0)),
        menu.screen_pos
            .y
            .clamp(canvas_rect.top() + 6.0, (canvas_rect.bottom() - approx_h - 6.0).max(canvas_rect.top() + 6.0)),
    );

    let has_copyable = state.has_copyable_selection();
    let has_any_sel = state.selection_count() > 0;
    let single_node = if !state.is_multi_selection() {
        state.selected_node
    } else {
        None
    };

    egui::Area::new(egui::Id::new("canvas_context_menu"))
        .fixed_pos(pos)
        .constrain_to(canvas_rect)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_rgb(17, 24, 39))
                .stroke(Stroke::new(1.2_f32, Color32::from_rgb(56, 76, 108)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(6, 6))
                .show(ui, |ui| {
                    ui.set_width(menu_w);

                    // Header showing what is targeted
                    let title = if state.is_multi_selection() {
                        format!(
                            "SELECTION ({} items)",
                            state.selected_racks.len() + state.selected_nodes.len()
                        )
                    } else if let Some(nid) = state.selected_node {
                        sim.device(nid)
                            .map(|d| d.name.clone())
                            .unwrap_or_else(|| "DEVICE".into())
                    } else if let Some(rid) = state.selected_rack {
                        sim.rack(rid)
                            .map(|r| r.name.clone())
                            .unwrap_or_else(|| "RACK".into())
                    } else if state.selected_link.is_some() {
                        "PATCH CABLE".into()
                    } else if state.selected_power_link.is_some() {
                        "AC POWER CORD".into()
                    } else if let Some(zid) = state.selected_zone {
                        sim.zones
                            .get(&zid)
                            .map(|z| format!("ZONE: {}", z.title))
                            .unwrap_or_else(|| "FLOOR ZONE".into())
                    } else if let Some(nid) = state.selected_note {
                        sim.notes
                            .get(&nid)
                            .map(|n| format!("NOTE: {}", n.title))
                            .unwrap_or_else(|| "STICKY NOTE".into())
                    } else {
                        "CANVAS".into()
                    };
                    ui.label(
                        RichText::new(title)
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(theme::ACCENT_CYAN),
                    );
                    ui.separator();

                    if context_menu_row(ui, "Copy", "Ctrl+C", has_copyable, theme::TEXT_PRIMARY) {
                        chosen = Some(CanvasContextAction::Copy);
                    }
                    if context_menu_row(
                        ui,
                        "Copy (No Cables)",
                        "Ctrl+Shift+C",
                        has_copyable,
                        theme::TEXT_PRIMARY,
                    ) {
                        chosen = Some(CanvasContextAction::CopyWithoutCables);
                    }
                    if context_menu_row(ui, "Cut", "Ctrl+X", has_copyable, theme::TEXT_PRIMARY) {
                        chosen = Some(CanvasContextAction::Cut);
                    }
                    if context_menu_row(
                        ui,
                        "Paste Here",
                        "Ctrl+V",
                        caps.has_clipboard,
                        theme::TEXT_PRIMARY,
                    ) {
                        chosen = Some(CanvasContextAction::PasteAt {
                            world_pos: sim_core::Vec2::new(menu.world_pos.x, menu.world_pos.y),
                            target_rack: menu.target_rack,
                        });
                    }
                    if context_menu_row(
                        ui,
                        "Duplicate",
                        "Ctrl+D",
                        has_copyable,
                        theme::TEXT_PRIMARY,
                    ) {
                        chosen = Some(CanvasContextAction::Duplicate);
                    }
                    if has_copyable
                        && context_menu_row(
                            ui,
                            "Save Selection as Template",
                            "",
                            true,
                            theme::ACCENT_VIOLET,
                        )
                    {
                        chosen = Some(CanvasContextAction::SaveSelectionAsTemplate);
                    }

                    if state.is_multi_selection() {
                        ui.separator();
                        ui.label(
                            RichText::new("ALIGN...")
                                .monospace()
                                .strong()
                                .size(9.5)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                            for (lbl, op) in [
                                ("Left", AlignOp::Left),
                                ("Top", AlignOp::Top),
                                ("Center X", AlignOp::CenterX),
                                ("Center Y", AlignOp::CenterY),
                                ("Dist H", AlignOp::DistributeH),
                                ("Dist V", AlignOp::DistributeV),
                            ] {
                                if ui.small_button(lbl).clicked() {
                                    chosen = Some(CanvasContextAction::AlignSelection(op));
                                }
                            }
                        });
                    }

                    ui.separator();

                    let click_w = sim_core::Vec2::new(menu.world_pos.x, menu.world_pos.y);
                    if context_menu_row(
                        ui,
                        "Add Floor Zone Here",
                        "",
                        true,
                        theme::ACCENT_CYAN,
                    ) {
                        chosen = Some(CanvasContextAction::AddZoneAt(click_w));
                    }
                    if context_menu_row(
                        ui,
                        "Add Sticky Note Here",
                        "",
                        true,
                        theme::ACCENT_AMBER,
                    ) {
                        chosen = Some(CanvasContextAction::AddNoteAt(click_w));
                    }

                    ui.separator();

                    if context_menu_row(ui, "Undo", "Ctrl+Z", caps.can_undo, theme::TEXT_PRIMARY) {
                        chosen = Some(CanvasContextAction::Undo);
                    }
                    if context_menu_row(ui, "Redo", "Ctrl+Y", caps.can_redo, theme::TEXT_PRIMARY) {
                        chosen = Some(CanvasContextAction::Redo);
                    }

                    ui.separator();

                    // Context-specific device / cable actions
                    if let Some(nid) = single_node {
                        if let Some(dev) = sim.device(nid) {
                            if !dev.kind.is_layer2_switch()
                                && !dev.kind.is_power_device()
                                && !dev.kind.is_passive()
                            {
                                if context_menu_row(
                                    ui,
                                    "Ping from here...",
                                    "P",
                                    true,
                                    theme::ACCENT_BLUE,
                                ) {
                                    chosen = Some(CanvasContextAction::StartPingFrom(nid));
                                }
                            }
                            if dev.kind != NodeKind::Cloud && !dev.kind.is_passive() {
                                let pwr_lbl = if dev.power.power_switch {
                                    "Turn Power Off"
                                } else {
                                    "Turn Power On"
                                };
                                if context_menu_row(
                                    ui,
                                    pwr_lbl,
                                    "",
                                    true,
                                    theme::ACCENT_POWER_LIVE,
                                ) {
                                    chosen = Some(CanvasContextAction::TogglePower(nid));
                                }
                            }
                            ui.separator();
                        }
                    } else if let Some(lid) = state.selected_link {
                        if sim.links.get(&lid).is_some_and(|l| !l.waypoints.is_empty()) {
                            if context_menu_row(
                                ui,
                                "Reset Cable Routing",
                                "",
                                true,
                                theme::ACCENT_CYAN,
                            ) {
                                chosen = Some(CanvasContextAction::ResetCableWaypoints(lid));
                            }
                            ui.separator();
                        }
                    } else if let Some(plid) = state.selected_power_link {
                        if sim
                            .power_links
                            .get(&plid)
                            .is_some_and(|pl| !pl.waypoints.is_empty())
                        {
                            if context_menu_row(
                                ui,
                                "Reset Cord Routing",
                                "",
                                true,
                                theme::ACCENT_POWER_LIVE,
                            ) {
                                chosen = Some(CanvasContextAction::ResetPowerWaypoints(plid));
                            }
                            ui.separator();
                        }
                    }

                    if context_menu_row(
                        ui,
                        "Select All",
                        "Ctrl+A",
                        !sim.racks.is_empty() || !sim.devices.is_empty(),
                        theme::TEXT_PRIMARY,
                    ) {
                        chosen = Some(CanvasContextAction::SelectAll);
                    }
                    if context_menu_row(ui, "Fit to Screen", "F", true, theme::TEXT_SECONDARY) {
                        chosen = Some(CanvasContextAction::FitToScreen);
                    }
                    if context_menu_row(ui, "Reset View", "Ctrl+0", true, theme::TEXT_SECONDARY) {
                        chosen = Some(CanvasContextAction::ResetView);
                    }

                    if has_any_sel {
                        ui.separator();
                        if context_menu_row(ui, "Delete", "Del", true, theme::ACCENT_RED) {
                            chosen = Some(CanvasContextAction::DeleteSelection);
                        }
                    }
                });
        });

    chosen
}

fn context_menu_row(
    ui: &mut egui::Ui,
    label: &str,
    shortcut: &str,
    enabled: bool,
    color: Color32,
) -> bool {
    let text_col = if enabled { color } else { theme::TEXT_MUTED };
    let desired = Vec2::new(ui.available_width(), 24.0);
    let (row_rect, resp) = ui.allocate_exact_size(
        desired,
        if enabled { Sense::click() } else { Sense::hover() },
    );

    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::same(4), theme::BG_CARD_HOVER);
    }

    let left_pos = Pos2::new(row_rect.left() + 8.0, row_rect.center().y);
    ui.painter().text(
        left_pos,
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        text_col,
    );

    if !shortcut.is_empty() {
        let right_pos = Pos2::new(row_rect.right() - 8.0, row_rect.center().y);
        ui.painter().text(
            right_pos,
            Align2::RIGHT_CENTER,
            shortcut,
            FontId::monospace(10.5),
            if enabled {
                theme::TEXT_SECONDARY
            } else {
                theme::TEXT_MUTED
            },
        );
    }

    enabled && resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimap_and_wire_opacity_huds_stay_bounded_inside_canvas() {
        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0)));
        let canvas_rect = Rect::from_min_max(Pos2::new(220.0, 44.0), Pos2::new(1120.0, 860.0));
        let sim = Simulation::with_starter_topology();
        let mut state = CanvasState::default();
        let mut wires = WireOpacity::all_full();
        assert!(!state.show_minimap, "minimap should default to minimized");
        assert!(!wires.expanded, "wire opacity HUD should default to minimized");

        let minimap_id = egui::Id::new("canvas_minimap_hud");
        let wire_id = egui::Id::new("wire_opacity_hud");

        // 1. Expanded minimap & expanded wire opacity HUD
        state.show_minimap = true;
        wires.expanded = true;
        for _ in 0..8 {
            let _ = ctx.run(raw.clone(), |ctx| {
                show_wire_opacity_hud(ctx, canvas_rect, &mut wires);
                show_minimap_hud(ctx, canvas_rect, &sim, &mut state, 1.0);
            });
        }
        let mm_exp = ctx
            .memory(|m| m.area_rect(minimap_id))
            .expect("expanded minimap rect");
        assert!(
            (mm_exp.width() - 198.0).abs() <= 2.0 && (mm_exp.height() - 148.0).abs() <= 2.0,
            "expanded minimap should be ~198x148, got {:?}",
            mm_exp
        );
        assert!(
            canvas_rect.contains_rect(mm_exp),
            "expanded minimap {:?} escaped canvas {:?}",
            mm_exp,
            canvas_rect
        );

        let wo_exp = ctx
            .memory(|m| m.area_rect(wire_id))
            .expect("expanded wire opacity rect");
        assert!(
            canvas_rect.contains_rect(wo_exp),
            "expanded wire opacity HUD {:?} escaped canvas {:?}",
            wo_exp,
            canvas_rect
        );

        // 2. Collapsed minimap & collapsed wire opacity HUD
        state.show_minimap = false;
        wires.expanded = false;
        for _ in 0..8 {
            let _ = ctx.run(raw.clone(), |ctx| {
                show_wire_opacity_hud(ctx, canvas_rect, &mut wires);
                show_minimap_hud(ctx, canvas_rect, &sim, &mut state, 2.0);
            });
        }
        let mm_col = ctx
            .memory(|m| m.area_rect(minimap_id))
            .expect("collapsed minimap rect");
        assert!(
            (mm_col.width() - 84.0).abs() <= 2.0 && (mm_col.height() - 26.0).abs() <= 2.0,
            "collapsed minimap should be ~84x26, got {:?}",
            mm_col
        );
        assert!(
            canvas_rect.contains_rect(mm_col),
            "collapsed minimap {:?} escaped canvas {:?}",
            mm_col,
            canvas_rect
        );

        let wo_col = ctx
            .memory(|m| m.area_rect(wire_id))
            .expect("collapsed wire opacity rect");
        assert!(
            canvas_rect.contains_rect(wo_col),
            "collapsed wire opacity HUD {:?} escaped canvas {:?}",
            wo_col,
            canvas_rect
        );
    }

    #[test]
    fn phase2_vlan_colors_port_badges_stp_blk_and_storm_loop_render_cleanly() {
        // 1. Theme VLAN color helpers stay inside dark-slate accent palette
        assert_eq!(theme::vlan_color(1), theme::TEXT_MUTED);
        assert_eq!(theme::vlan_color(10), theme::ACCENT_BLUE);
        assert_eq!(theme::vlan_color(20), theme::ACCENT_TEAL);
        assert_eq!(theme::vlan_color(30), theme::ACCENT_AMBER);
        assert_eq!(theme::vlan_color(99), theme::ACCENT_PURPLE);
        assert_eq!(theme::vlan_trunk_color(), theme::ACCENT_PURPLE);
        assert_eq!(theme::vlan_color(42), theme::vlan_color(42));

        // 2. Starter Rack has zero VLAN visual clutter on default Access(1) ports
        let starter = Simulation::with_starter_topology();
        for dev in starter.devices.values() {
            for port in &dev.ports {
                assert!(
                    port_vlan_visual(dev, port).is_none(),
                    "starter port {}:{} should stay visually uncluttered",
                    dev.name,
                    port.name
                );
            }
        }

        // 3. Build a 3-switch triangle + router with VLAN 10, VLAN 20, Trunk, sub-interface & storm loop
        let mut sim = Simulation::new();
        let rack = sim.add_rack(Some("Rack A".into()), sim_core::Vec2::new(0.0, 0.0), 8);
        let sw1 = sim.add_device_in_rack(NodeKind::Switch, rack, 1).unwrap();
        let sw2 = sim.add_device_in_rack(NodeKind::Switch, rack, 2).unwrap();
        let sw3 = sim.add_device_in_rack(NodeKind::Switch, rack, 3).unwrap();
        let rtr = sim.add_device_in_rack(NodeKind::Router, rack, 4).unwrap();
        let pdu = sim.add_device_in_rack(NodeKind::Pdu, rack, 5).unwrap();
        let pwr = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(-320.0, 0.0));
        sim.connect_power(pwr, pdu).unwrap();
        for n in [sw1, sw2, sw3, rtr] {
            sim.connect_power(pdu, n).unwrap();
        }
        let port_id = |sim: &Simulation, nid: NodeId, idx: usize| sim.device(nid).unwrap().ports[idx].id;
        let sw1_p0 = port_id(&sim, sw1, 0);
        let sw1_p1 = port_id(&sim, sw1, 1);
        let sw1_p2 = port_id(&sim, sw1, 2);
        let sw1_p3 = port_id(&sim, sw1, 3);
        let sw1_p4 = port_id(&sim, sw1, 4);
        let sw2_p0 = port_id(&sim, sw2, 0);
        let sw2_p1 = port_id(&sim, sw2, 1);
        let sw3_p0 = port_id(&sim, sw3, 0);
        let sw3_p1 = port_id(&sim, sw3, 1);
        let rtr_p0 = port_id(&sim, rtr, 0);

        // Triangle links between SW-1, SW-2, SW-3 + trunk to RTR-1
        sim.connect_ports(sw1, sw1_p0, sw2, sw2_p0).unwrap();
        sim.connect_ports(sw2, sw2_p1, sw3, sw3_p0).unwrap();
        sim.connect_ports(sw3, sw3_p1, sw1, sw1_p1).unwrap();
        sim.connect_ports(sw1, sw1_p2, rtr, rtr_p0).unwrap();

        // Assign VLAN 10, VLAN 20, Trunk on SW-1 and Router-on-a-Stick sub-interface on RTR-1
        sim.device_mut(sw1).unwrap().port_mut(sw1_p0).unwrap().vlan_mode =
            PortVlanMode::trunk_all();
        sim.device_mut(sw1).unwrap().port_mut(sw1_p3).unwrap().vlan_mode =
            PortVlanMode::Access(10);
        sim.device_mut(sw1).unwrap().port_mut(sw1_p4).unwrap().vlan_mode =
            PortVlanMode::Access(20);
        sim.add_vlan_gateway(
            rtr,
            rtr_p0,
            10,
            sim_core::Ipv4Addr::new(192, 168, 10, 1),
            sim_core::Ipv4Addr::new(255, 255, 255, 0),
            true,
        )
        .unwrap();

        let sw1_dev = sim.device(sw1).unwrap();
        assert_eq!(
            port_vlan_visual(sw1_dev, sw1_dev.port(sw1_p0).unwrap()),
            Some((theme::vlan_trunk_color(), "TRK".to_string()))
        );
        assert_eq!(
            port_vlan_visual(sw1_dev, sw1_dev.port(sw1_p3).unwrap()),
            Some((theme::ACCENT_BLUE, "V10".to_string()))
        );
        assert_eq!(
            port_vlan_visual(sw1_dev, sw1_dev.port(sw1_p4).unwrap()),
            Some((theme::ACCENT_TEAL, "V20".to_string()))
        );
        let rtr_dev = sim.device(rtr).unwrap();
        assert_eq!(
            port_vlan_visual(rtr_dev, rtr_dev.port(rtr_p0).unwrap()),
            Some((theme::vlan_trunk_color(), "TRK".to_string()))
        );

        // With STP off, active_storm_loops must be populated and canvas requests smooth repaint
        assert!(
            !sim.active_storm_loops.is_empty(),
            "3-switch triangle without STP should register an active storm loop"
        );

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));
        raw.time = Some(1.25);
        let mut state = CanvasState::default();
        let mut wires = WireOpacity::all_full();
        let mut drag_pal = None;
        let caps = CanvasCapabilities {
            can_undo: false,
            can_redo: false,
            has_clipboard: false,
        };

        let out_storm = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.0,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(
            out_storm
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "active broadcast-storm loop should request immediate smooth repaint"
        );

        // Enable STP on all 3 switches -> 1 blocked port + 1 root switch, storm cleared, renders cleanly
        sim.apply_quick_fix(sim_core::QuickFix::EnableStpOnSwitches {
            nodes: vec![sw1, sw2, sw3],
        })
        .unwrap();
        assert!(sim.active_storm_loops.is_empty());
        assert!(sim.device(sw1).unwrap().stp_is_root);

        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.0,
                    &mut drag_pal,
                    caps,
                );
            });
        });
    }

    #[test]
    fn phase3_traffic_orbs_link_throughput_and_saturation_render_cleanly() {
        // 1. Verify Phase 3 theme packet colors and cores
        assert_eq!(theme::packet_color(PacketVisualKind::Http), theme::ACCENT_CYAN);
        assert_eq!(
            theme::packet_core_color(PacketVisualKind::Http),
            Color32::from_rgb(186, 230, 253)
        );
        assert_eq!(theme::packet_color(PacketVisualKind::Video), theme::ACCENT_TEAL);
        assert_eq!(
            theme::packet_core_color(PacketVisualKind::Video),
            Color32::from_rgb(153, 246, 228)
        );
        assert_eq!(theme::packet_color(PacketVisualKind::Backup), theme::ACCENT_VIOLET);
        assert_eq!(
            theme::packet_core_color(PacketVisualKind::Backup),
            Color32::from_rgb(221, 214, 254)
        );
        assert_eq!(
            theme::packet_color(PacketVisualKind::Ddos),
            Color32::from_rgb(244, 63, 94)
        );
        assert_eq!(
            theme::packet_core_color(PacketVisualKind::Ddos),
            Color32::from_rgb(254, 205, 211)
        );

        // 2. Verify packet orb short tags
        assert_eq!(packet_short_tag(PacketVisualKind::Http, "HTTP"), "HTTP");
        assert_eq!(packet_short_tag(PacketVisualKind::Http, "HTTP-REP"), "HTTP");
        assert_eq!(packet_short_tag(PacketVisualKind::Video, "VIDEO"), "VID");
        assert_eq!(packet_short_tag(PacketVisualKind::Backup, "BACKUP"), "BKP");
        assert_eq!(packet_short_tag(PacketVisualKind::Backup, "AI-SYNC"), "AI");
        assert_eq!(packet_short_tag(PacketVisualKind::Ddos, "DDOS"), "DDOS");

        // 3. Verify live Mbps link hover readout formatting
        let mut sim = Simulation::with_starter_topology();
        let lid = *sim.links.keys().next().expect("starter topology has links");
        {
            let link = sim.links.get_mut(&lid).unwrap();
            link.color = CableColor::Yellow;
            link.current_mbps = 340.0;
            link.utilization_pct = 3.4;
            link.saturated_drops = 0;
            let (label, sat) = format_link_throughput(link);
            assert_eq!(label, "10 Gbps \u{2022} 340 Mbps (3%)");
            assert!(!sat);

            link.color = CableColor::Green;
            link.current_mbps = 100.0;
            link.utilization_pct = 100.0;
            link.saturated_drops = 4;
            let (sat_label, is_sat) = format_link_throughput(link);
            assert_eq!(sat_label, "100 Mbps \u{2022} 100 Mbps (100%) \u{2022} SATURATED");
            assert!(is_sat);
        }

        // 4. Saturated link renders cleanly & requests smooth repaint for pulse highlight
        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));
        raw.time = Some(2.5);
        let mut state = CanvasState::default();
        let mut wires = WireOpacity::all_full();
        let mut drag_pal = None;
        let caps = CanvasCapabilities {
            can_undo: false,
            can_redo: false,
            has_clipboard: false,
        };
        let out_sat = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.5,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(
            out_sat
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "saturated link should request smooth repaint"
        );

        // 5. Clear saturation, emit HTTP/Video/Backup/AI/DDoS frames, verify DDoS triggers repaint
        {
            let link = sim.links.get_mut(&lid).unwrap();
            link.color = CableColor::Orange;
            link.current_mbps = 0.0;
            link.utilization_pct = 0.0;
            link.saturated_drops = 0;
        }
        let pc = sim
            .devices
            .values()
            .find(|d| d.kind == NodeKind::Pc)
            .map(|d| d.id)
            .expect("starter PC");
        let srv_ip = sim
            .devices
            .values()
            .find(|d| d.kind == NodeKind::Server)
            .and_then(|d| d.ports.first().and_then(|p| p.ip))
            .expect("starter Server IP");
        for kind in sim_core::TrafficKind::ALL {
            let _ = sim.send_traffic_packet(pc, srv_ip, kind, 25.0, None);
        }
        // Step a couple ticks so ARP resolves and traffic frames enter flight
        for _ in 0..40 {
            sim.step();
            if sim
                .in_flight
                .iter()
                .any(|f| f.visual == PacketVisualKind::Ddos)
            {
                break;
            }
        }
        let _ = sim.send_traffic_packet(pc, srv_ip, sim_core::TrafficKind::DdosFlood, 50.0, None);
        assert!(
            sim.in_flight
                .iter()
                .any(|f| f.visual == PacketVisualKind::Ddos),
            "expected a DDoS frame in flight"
        );
        let out_ddos = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.35,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(
            out_ddos
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "in-flight DDoS orb should request smooth repaint"
        );
    }

    #[test]
    fn phase4_ospf_vpn_orbs_tunnel_arc_and_ripple_render_cleanly() {
        use sim_core::Ipv4Addr;

        // 1. Verify Phase 4 theme packet colors and cores
        assert_eq!(theme::packet_color(PacketVisualKind::Ospf), theme::ACCENT_EMERALD);
        assert_eq!(
            theme::packet_core_color(PacketVisualKind::Ospf),
            Color32::from_rgb(167, 243, 208)
        );
        assert_eq!(theme::packet_color(PacketVisualKind::Vpn), theme::ACCENT_VIOLET);
        assert_eq!(
            theme::packet_core_color(PacketVisualKind::Vpn),
            Color32::from_rgb(233, 213, 255)
        );

        // 2. Verify packet orb short tags
        assert_eq!(packet_short_tag(PacketVisualKind::Ospf, "OSPF-HELLO"), "OSPF");
        assert_eq!(packet_short_tag(PacketVisualKind::Vpn, "VPN-ENC"), "VPN-ENC");

        // 3. Build topology with one rack-mounted Router, one floor-placed Router, and LAN PCs
        let mut sim = Simulation::new();
        let mains = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(-320.0, 200.0));
        let rack = sim.add_rack(
            Some("HQ Rack".to_string()),
            sim_core::Vec2::new(-180.0, 0.0),
            8,
        );
        let r1 = sim
            .add_device_in_rack(NodeKind::Router, rack, 1)
            .expect("mount r1");
        let r2 = sim.add_device(NodeKind::Router, sim_core::Vec2::new(220.0, 0.0));
        let pc_a = sim.add_device(NodeKind::Pc, sim_core::Vec2::new(-380.0, 0.0));
        let pc_b = sim.add_device(NodeKind::Pc, sim_core::Vec2::new(400.0, 0.0));

        for dev_id in [r1, r2, pc_a, pc_b] {
            let _ = sim.connect_power(mains, dev_id);
        }

        // Configure subnets: LAN A (192.168.1.0/24), Transit (10.0.0.0/30), LAN B (192.168.2.0/24)
        let mask24 = Ipv4Addr::new(255, 255, 255, 0);
        let mask30 = Ipv4Addr::new(255, 255, 255, 252);
        {
            let d = sim.device_mut(pc_a).unwrap();
            d.ports[0].ip = Some(Ipv4Addr::new(192, 168, 1, 10));
            d.ports[0].subnet_mask = Some(mask24);
            d.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
        }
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
        {
            let d = sim.device_mut(pc_b).unwrap();
            d.ports[0].ip = Some(Ipv4Addr::new(192, 168, 2, 10));
            d.ports[0].subnet_mask = Some(mask24);
            d.default_gateway = Some(Ipv4Addr::new(192, 168, 2, 1));
        }

        let r1_p0 = sim.devices[&r1].ports[0].id;
        let r1_p1 = sim.devices[&r1].ports[1].id;
        let r2_p0 = sim.devices[&r2].ports[0].id;
        let r2_p1 = sim.devices[&r2].ports[1].id;
        let pca_p0 = sim.devices[&pc_a].ports[0].id;
        let pcb_p0 = sim.devices[&pc_b].ports[0].id;

        sim.connect_ports_with_color(pc_a, pca_p0, r1, r1_p0, CableColor::Cyan)
            .expect("pc_a -> r1");
        sim.connect_ports_with_color(r1, r1_p1, r2, r2_p0, CableColor::Orange)
            .expect("r1 -> r2");
        sim.connect_ports_with_color(r2, r2_p1, pc_b, pcb_p0, CableColor::Cyan)
            .expect("r2 -> pc_b");

        // Trigger OSPF convergence ripple
        sim.recompute_ospf();
        assert!(
            sim.visual_ripples
                .iter()
                .any(|rp| rp.visual == PacketVisualKind::Ospf),
            "expected OSPF convergence ripple after recompute_ospf"
        );

        // Create active Site-to-Site VPN tunnel between rack-mounted r1 and floor-placed r2
        let tun_id = sim
            .add_vpn_tunnel(r1, r2, Some("HQ-Branch".to_string()))
            .expect("add vpn tunnel");
        assert!(
            sim.vpn_tunnels[&tun_id].active,
            "expected VPN tunnel to be active"
        );

        // Send a ping across the VPN tunnel and step until an encrypted VPN packet is in flight
        let _ = sim.send_ping(pc_a, Ipv4Addr::new(192, 168, 2, 10));
        let mut saw_vpn_flight = false;
        let mut saw_ospf_flight = false;
        for _ in 0..90 {
            sim.step();
            if sim.in_flight.iter().any(|f| f.visual == PacketVisualKind::Vpn) {
                saw_vpn_flight = true;
            }
            if sim.in_flight.iter().any(|f| f.visual == PacketVisualKind::Ospf) {
                saw_ospf_flight = true;
            }
            if saw_vpn_flight && saw_ospf_flight {
                break;
            }
        }
        assert!(saw_vpn_flight, "expected encrypted VPN frame in flight");
        // Ensure both OSPF ripple & in-flight rendering execute cleanly in headless egui
        sim.recompute_ospf();

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));
        raw.time = Some(3.0);
        let mut state = CanvasState::default();
        let mut wires = WireOpacity::all_full();
        let mut drag_pal = None;
        let caps = CanvasCapabilities {
            can_undo: false,
            can_redo: false,
            has_clipboard: false,
        };

        // Render with full wire opacity (draws VPN dashed Bezier arc + LOCK / VPN pill + OSPF ripple + orbs)
        let out_full = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.4,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(!out_full.shapes.is_empty());

        // Render with violet wire opacity at 0.0 (skips VPN overlay cleanly without panics)
        wires.violet = 0.0;
        let out_hidden = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.4,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(
            out_hidden.shapes.len() < out_full.shapes.len(),
            "hiding violet wire opacity should hide VPN tunnel overlay shapes"
        );
    }

    #[test]
    fn extreme_zoom_empty_canvas_overlapping_nodes_and_zero_length_links_never_panic_or_nan() {
        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));
        raw.time = Some(4.2);
        let caps = CanvasCapabilities {
            can_undo: true,
            can_redo: false,
            has_clipboard: true,
        };

        // 1. Completely empty canvas across extreme & degenerate zoom/pan/alpha values
        let mut empty_sim = Simulation::new();
        let mut state = CanvasState::default();
        let mut wires = WireOpacity::all_full();
        let mut drag_pal = None;
        for (zoom, alpha) in [
            (0.2_f32, 0.0_f32),
            (0.35, 0.5),
            (1.0, 1.0),
            (2.3, 0.25),
            (3.0, 0.9),
            (0.0, f32::NAN),
            (-1.5, f32::INFINITY),
            (f32::NAN, -0.5),
        ] {
            state.zoom = zoom;
            state.pan = if zoom.is_nan() {
                Vec2::new(f32::NAN, f32::INFINITY)
            } else {
                Vec2::ZERO
            };
            state.show_minimap = zoom >= 1.0;
            wires.expanded = zoom < 1.0;
            let _ = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = show_canvas(
                        ui,
                        &mut empty_sim,
                        &mut state,
                        ToolMode::Select,
                        CableColor::Cyan,
                        &mut wires,
                        alpha,
                        &mut drag_pal,
                        caps,
                    );
                });
            });
            assert!(state.zoom.is_finite() && state.zoom > 0.0);
            assert!(state.pan.x.is_finite() && state.pan.y.is_finite());
        }

        // 2. Crowded topology with ModularCoreSwitch (4U), CircuitBreaker, overlapping racks,
        //    overlapping floor nodes with a 0-length link + 0-length power cord, zone, sticky note
        let mut sim = Simulation::new();
        let rack_a = sim.add_rack(Some("Rack A".into()), sim_core::Vec2::new(0.0, 0.0), 12);
        let rack_b = sim.add_rack(Some("Rack B".into()), sim_core::Vec2::new(0.0, 0.0), 8);
        let mcs = sim
            .add_device_in_rack(NodeKind::ModularCoreSwitch, rack_a, 1)
            .expect("mount 4U ModularCoreSwitch");
        let _agg = sim
            .add_device_in_rack(NodeKind::AggregationSwitch, rack_a, 5)
            .expect("mount 12P AggregationSwitch");
        let _csw = sim
            .add_device_in_rack(NodeKind::CoreSwitch, rack_a, 6)
            .expect("mount 24P CoreSwitch");
        let _blank = sim
            .add_device_in_rack(NodeKind::BlankingPanel, rack_a, 8)
            .expect("mount BlankingPanel");
        let _cm = sim
            .add_device_in_rack(NodeKind::CableManager, rack_a, 9)
            .expect("mount CableManager");
        let _ats = sim
            .add_device_in_rack(NodeKind::Ats, rack_b, 1)
            .expect("mount ATS");
        let _cb = sim.add_device(NodeKind::CircuitBreaker, sim_core::Vec2::new(-280.0, 0.0));
        let pc1 = sim.add_device(NodeKind::Pc, sim_core::Vec2::new(320.0, 0.0));
        let pc2 = sim.add_device(NodeKind::Pc, sim_core::Vec2::new(320.0, 0.0));
        let pwr = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(320.0, 0.0));
        let p1 = sim.devices[&pc1].ports[0].id;
        let p2 = sim.devices[&pc2].ports[0].id;
        let _ = sim.connect_ports(pc1, p1, pc2, p2);
        let _ = sim.connect_power(pwr, pc1);
        let _ = sim.add_zone(
            "Core Zone",
            sim_core::Vec2::new(0.0, 0.0),
            sim_core::Vec2::new(400.0, 300.0),
            sim_core::ZoneColor::Cyan,
        );
        let _ = sim.add_note(
            "Note",
            "Rack layout notes",
            sim_core::Vec2::new(150.0, -180.0),
            sim_core::ZoneColor::Amber,
        );
        let _ = mcs;

        let mut state = CanvasState::default();
        state.show_minimap = true;
        state.context_menu = Some(CanvasContextMenu {
            screen_pos: Pos2::new(640.0, 400.0),
            world_pos: Pos2::ZERO,
            target_rack: Some(rack_a),
        });
        for zoom in [0.2_f32, 0.25, 0.35, 0.6, 1.0, 2.3, 3.0] {
            state.zoom = zoom;
            let out = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = show_canvas(
                        ui,
                        &mut sim,
                        &mut state,
                        ToolMode::Select,
                        CableColor::Cyan,
                        &mut wires,
                        0.2,
                        &mut drag_pal,
                        caps,
                    );
                });
            });
            assert!(!out.shapes.is_empty(), "expected shapes at zoom {zoom}");
        }
    }

    #[test]
    fn vpn_tunnel_overlays_handle_stacked_nodes_parallel_tunnels_and_wire_opacity() {
        let mut sim = Simulation::new();
        let r1 = sim.add_device(NodeKind::Router, sim_core::Vec2::new(0.0, 0.0));
        let r2 = sim.add_device(NodeKind::Router, sim_core::Vec2::new(0.0, 0.0));

        // Inject two active tunnels between stacked nodes (dist == 0.0 -> must not NaN/panic)
        sim.vpn_tunnels.insert(
            sim_core::VpnTunnelId(1),
            sim_core::VpnTunnel {
                id: sim_core::VpnTunnelId(1),
                name: "T1".into(),
                node_a: r1,
                node_b: r2,
                subnets_a: Vec::new(),
                subnets_b: Vec::new(),
                enabled: true,
                active: true,
            },
        );
        sim.vpn_tunnels.insert(
            sim_core::VpnTunnelId(2),
            sim_core::VpnTunnel {
                id: sim_core::VpnTunnelId(2),
                name: "T2".into(),
                node_a: r2,
                node_b: r1,
                subnets_a: Vec::new(),
                subnets_b: Vec::new(),
                enabled: true,
                active: true,
            },
        );

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));
        let mut state = CanvasState::default();
        let mut wires = WireOpacity::all_full();
        let mut drag_pal = None;
        let caps = CanvasCapabilities {
            can_undo: false,
            can_redo: false,
            has_clipboard: false,
        };

        // 1. Stacked routers (dist == 0) + NaN violet opacity -> zero panics
        wires.violet = f32::NAN;
        let _ = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.0,
                    &mut drag_pal,
                    caps,
                );
            });
        });

        // 2. Separate routers horizontally -> parallel tunnels fan apart cleanly & obey Hide/Show/Violet
        sim.device_mut(r1).unwrap().position = sim_core::Vec2::new(-200.0, 0.0);
        sim.device_mut(r2).unwrap().position = sim_core::Vec2::new(200.0, 0.0);
        wires.set_all(1.0);
        let out_show = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.0,
                    &mut drag_pal,
                    caps,
                );
            });
        });

        // Verify the two parallel same-pair tunnels render two distinct non-overlapping "LOCK / VPN" pills
        let vpn_pill_ys: Vec<f32> = out_show
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(ts) if ts.galley.text() == "LOCK / VPN" => Some(ts.pos.y),
                _ => None,
            })
            .collect();
        assert_eq!(
            vpn_pill_ys.len(),
            2,
            "expected two distinct LOCK / VPN pills for two parallel tunnels"
        );
        assert!(
            (vpn_pill_ys[0] - vpn_pill_ys[1]).abs() > 30.0,
            "parallel VPN tunnels should fan apart instead of overlapping: {:?}",
            vpn_pill_ys
        );

        wires.set_all(0.0);
        let out_hide = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.0,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(
            out_hide.shapes.len() < out_show.shapes.len(),
            "Hide All must hide VPN tunnel arcs"
        );
    }

    #[test]
    fn storm_loop_stale_ids_and_pulsing_orbs_repaint_hygiene() {
        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));
        raw.time = Some(5.0);
        let mut state = CanvasState::default();
        let mut wires = WireOpacity::all_full();
        let mut drag_pal = None;
        let caps = CanvasCapabilities {
            can_undo: false,
            can_redo: false,
            has_clipboard: false,
        };

        // 1. Idle Starter Topology (no packets, no storm, no saturation, minimap closed) -> no repaint leak!
        //    Warm up 3 initial layout frames so egui Areas settle, then verify steady-state frame does not repaint.
        let mut sim = Simulation::with_starter_topology();
        let mut out_idle = None;
        for frame in 0..4 {
            raw.time = Some(5.0 + frame as f64 * 0.1);
            out_idle = Some(ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = show_canvas(
                        ui,
                        &mut sim,
                        &mut state,
                        ToolMode::Select,
                        CableColor::Cyan,
                        &mut wires,
                        0.0,
                        &mut drag_pal,
                        caps,
                    );
                });
            }));
        }
        let out_idle = out_idle.unwrap();
        assert!(
            !out_idle
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "idle canvas must NOT leak continuous immediate repaints (got {:?})",
            out_idle
                .viewport_output
                .values()
                .map(|v| v.repaint_delay)
                .collect::<Vec<_>>()
        );

        // 2. Stale storm loop referencing a deleted LinkId -> renders cleanly and does NOT leak repaint!
        sim.active_storm_loops.push(sim_core::StormLoopInfo {
            switch_nodes: vec![NodeId(999_991), NodeId(999_992)],
            loop_links: vec![LinkId(999_999)],
            detected_tick: sim.current_tick,
        });
        let out_stale = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.0,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(
            !out_stale
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "stale storm loop IDs must NOT leak continuous immediate repaints"
        );
        sim.active_storm_loops.clear();

        // 3. Inject an in-flight OSPF pulsing orb + every other PacketVisualKind -> renders cleanly & OSPF requests repaint
        let first_link = sim.links.values().next().expect("starter has a link").clone();
        let all_visuals = [
            PacketVisualKind::IcmpRequest,
            PacketVisualKind::IcmpReply,
            PacketVisualKind::Arp,
            PacketVisualKind::Service,
            PacketVisualKind::Http,
            PacketVisualKind::Video,
            PacketVisualKind::Backup,
            PacketVisualKind::Ddos,
            PacketVisualKind::Ospf,
            PacketVisualKind::Vpn,
            PacketVisualKind::ErrorOrDrop,
        ];
        // First render ONLY Ospf to prove Ospf itself requests smooth repaint
        let dummy_frame = sim_core::EthernetFrame {
            id: sim_core::PacketId(1),
            src_mac: sim_core::MacAddr::new(2, 0, 0, 0, 0, 1),
            dst_mac: sim_core::MacAddr::new(2, 0, 0, 0, 0, 2),
            vlan_tag: None,
            encrypted: false,
            ethertype: sim_core::EtherType::Ipv4,
            payload: sim_core::L2Payload::Ipv4(sim_core::Ipv4Packet {
                src_ip: sim_core::Ipv4Addr::new(10, 0, 0, 1),
                dst_ip: sim_core::Ipv4Addr::new(224, 0, 0, 5),
                ttl: 1,
                protocol: sim_core::IpProtocol::Ospf,
                payload: sim_core::L3Payload::Ospf(sim_core::OspfPacket {
                    area: 0,
                    router_id: sim_core::Ipv4Addr::new(10, 0, 0, 1),
                    origin_node: first_link.node_a,
                }),
            }),
        };
        sim.in_flight.push(sim_core::InFlightFrame {
            id: 1,
            frame: dummy_frame.clone(),
            link_id: first_link.id,
            from_node: first_link.node_a,
            from_port: first_link.port_a,
            to_node: first_link.node_b,
            to_port: first_link.port_b,
            depart_tick: sim.current_tick,
            arrive_tick: sim.current_tick + 12,
            visual: PacketVisualKind::Ospf,
        });
        let out_ospf = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.5,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(
            out_ospf
                .viewport_output
                .values()
                .any(|v| v.repaint_delay.is_zero()),
            "in-flight pulsing OSPF orb should request smooth repaint"
        );

        // Now push all 11 visual variants simultaneously and render cleanly
        sim.in_flight.clear();
        for (i, vis) in all_visuals.into_iter().enumerate() {
            sim.in_flight.push(sim_core::InFlightFrame {
                id: (i + 2) as u64,
                frame: dummy_frame.clone(),
                link_id: first_link.id,
                from_node: first_link.node_a,
                from_port: first_link.port_a,
                to_node: first_link.node_b,
                to_port: first_link.port_b,
                depart_tick: sim.current_tick,
                arrive_tick: sim.current_tick + 12 + i as u64,
                visual: vis,
            });
        }
        let out_all = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show_canvas(
                    ui,
                    &mut sim,
                    &mut state,
                    ToolMode::Select,
                    CableColor::Cyan,
                    &mut wires,
                    0.5,
                    &mut drag_pal,
                    caps,
                );
            });
        });
        assert!(!out_all.shapes.is_empty());
    }

    #[test]
    fn port_overlays_have_zero_overlap_across_6p_12p_24p_router_and_floor_devices() {
        let zooms = [0.58_f32, 0.65, 0.8, 1.0, 1.5, 2.3];

        // 1. Rack-mounted switches & router: 4P Router (1U), 6P Switch (1U), 12P Agg (1U),
        //    24P CoreSwitch (2U), 24P ModularCoreSwitch (4U)
        let rack_cases = [
            ("4P Router 1U", 4usize, 1u8),
            ("6P Switch 1U", 6usize, 1u8),
            ("12P AggSwitch 1U", 12usize, 1u8),
            ("24P CoreSwitch 2U", 24usize, 2u8),
            ("24P ModularCore 4U", 24usize, 4u8),
        ];
        for (name, port_count, height_u) in rack_cases {
            for zoom in zooms {
                let chassis_h = height_u as f32 * RACK_SLOT_H * zoom - RACK_SLOT_PAD * 2.0 * zoom;
                let chassis_w = (RACK_WIDTH - 2.0 * RACK_RAIL_W) * zoom;
                let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(chassis_w, chassis_h));
                let bank = rack_port_bank_metrics(rect, port_count, zoom);
                if bank.slot_w < 11.0 {
                    continue;
                }
                let cols = if bank.is_12p {
                    6usize
                } else if bank.is_24p {
                    8usize
                } else {
                    port_count
                };
                let (blk_h, _) = rack_port_blk_pill_layout(&bank, zoom);

                for idx in 0..port_count {
                    let pos = rack_port_screen_pos(rect, idx, port_count);
                    let jack = Rect::from_center_size(pos, Vec2::new(bank.jack_w, bank.jack_h));
                    let (pill_h, pill_y, _) = rack_port_vlan_pill_layout(rect, jack, &bank, zoom);
                    let (lbl_y, lbl_font) = rack_port_label_layout(jack, &bank, zoom);

                    let vlan_top = pill_y - pill_h * 0.5;
                    let vlan_bot = pill_y + pill_h * 0.5;
                    let blk_top = pos.y - blk_h * 0.5;
                    let blk_bot = pos.y + blk_h * 0.5;
                    let lbl_top = lbl_y - lbl_font * 0.5;
                    let lbl_bot = lbl_y + lbl_font * 0.5;

                    assert!(
                        vlan_top >= rect.top() - 0.1,
                        "{name} z={zoom} p{idx}: VLAN pill top {vlan_top:.2} escaped chassis top"
                    );
                    assert!(
                        vlan_bot <= blk_top + 0.05,
                        "{name} z={zoom} p{idx}: VLAN pill bottom {vlan_bot:.2} overlapped BLK top {blk_top:.2}"
                    );
                    assert!(
                        blk_bot <= lbl_top + 0.05,
                        "{name} z={zoom} p{idx}: BLK bottom {blk_bot:.2} overlapped label top {lbl_top:.2}"
                    );
                    assert!(
                        lbl_bot <= rect.bottom() + 0.5,
                        "{name} z={zoom} p{idx}: label bottom {lbl_bot:.2} escaped chassis bottom {:.2}",
                        rect.bottom()
                    );

                    // Inter-row non-overlap check: row r label vs row r+1 VLAN pill
                    if bank.is_dense && idx + cols < port_count {
                        let lower_pos = rack_port_screen_pos(rect, idx + cols, port_count);
                        let lower_jack =
                            Rect::from_center_size(lower_pos, Vec2::new(bank.jack_w, bank.jack_h));
                        let (lower_pill_h, lower_pill_y, _) =
                            rack_port_vlan_pill_layout(rect, lower_jack, &bank, zoom);
                        let lower_vlan_top = lower_pill_y - lower_pill_h * 0.5;
                        let row_pitch = rack_dense_port_row_pitch(rect, port_count);
                        let lbl_extent = lbl_bot - jack.bottom();
                        let pill_extent = lower_pill_h + (0.9 * zoom).max(0.5);
                        let suppressed =
                            bank.is_12p && idx < 6 && (row_pitch - bank.jack_h) < (lbl_extent + pill_extent + 0.5);
                        if !suppressed {
                            assert!(
                                lbl_bot <= lower_vlan_top + 0.05,
                                "{name} z={zoom} p{idx}: row label bottom {lbl_bot:.2} overlapped lower VLAN pill top {lower_vlan_top:.2}"
                            );
                        }
                    }
                }
            }
        }

        // 2. Floor-placed devices (2-port MediaConverter & 4-port Router):
        //    VLAN pill must NEVER overlap card subtitle, BLK pill, or port name label!
        for port_count in [1usize, 2, 4] {
            for zoom in zooms {
                let sz = floor_node_world_size(NodeKind::Router) * zoom;
                let rect = Rect::from_min_size(Pos2::ZERO, sz);
                let port_r = (4.8 * zoom).clamp(3.0, 7.0);
                let sub_font = (9.2 * zoom).clamp(4.4, 13.5);
                let sub_bottom = rect.top() + rect.height() * 0.81 + sub_font * 0.5;

                let pos = floor_port_screen_pos(rect, 0, port_count);
                let (pill_h, pill_y) = floor_port_vlan_pill_layout(pos.y, port_r, zoom);
                let pill_top = pill_y - pill_h * 0.5;
                let pill_bot = pill_y + pill_h * 0.5;
                let blk_h = (7.8 * zoom)
                    .clamp(5.0, 11.0)
                    .min(port_r * 2.0 + 1.0 * zoom);
                let blk_bot = pos.y + blk_h * 0.5;
                let lbl_y = floor_port_label_y(pos.y, port_r, true, zoom);
                let lbl_font = (8.0 * zoom).clamp(4.6, 11.0);
                let lbl_top = lbl_y - lbl_font * 0.5;

                assert!(
                    pill_top > sub_bottom,
                    "floor {port_count}P z={zoom}: VLAN pill top {pill_top:.2} overlapped subtitle bottom {sub_bottom:.2}"
                );
                assert!(
                    pill_top > blk_bot,
                    "floor {port_count}P z={zoom}: VLAN pill top {pill_top:.2} overlapped BLK bottom {blk_bot:.2}"
                );
                assert!(
                    lbl_top >= pill_bot - 0.1,
                    "floor {port_count}P z={zoom}: port label top {lbl_top:.2} overlapped VLAN pill bottom {pill_bot:.2}"
                );
            }
        }
    }

    #[test]
    fn link_throughput_formatting_handles_zero_gbps_nan_and_idle_historical_drops() {
        let mut sim = Simulation::with_starter_topology();
        let lid = *sim.links.keys().next().expect("starter has link");

        {
            let link = sim.links.get_mut(&lid).unwrap();
            link.color = CableColor::Cyan;
            link.up = true;

            // 0 Mbps & negative zero / NaN hygiene
            link.current_mbps = -0.0;
            link.utilization_pct = f32::NAN;
            link.saturated_drops = 0;
            let (label, sat) = format_link_throughput(link);
            assert_eq!(label, "1 Gbps \u{2022} 0 Mbps (0%)");
            assert!(!sat);

            // Idle 0% link with historical drops must NOT falsely report SATURATED
            link.current_mbps = 0.0;
            link.utilization_pct = 0.0;
            link.saturated_drops = 12;
            let (label, sat) = format_link_throughput(link);
            assert_eq!(label, "1 Gbps \u{2022} 0 Mbps (0%)");
            assert!(!sat);

            // 1000+ Mbps formats cleanly in Gbps
            link.color = CableColor::Yellow;
            link.current_mbps = 2500.0;
            link.utilization_pct = 25.0;
            link.saturated_drops = 0;
            let (label, sat) = format_link_throughput(link);
            assert_eq!(label, "10 Gbps \u{2022} 2.5 Gbps (25%)");
            assert!(!sat);

            link.current_mbps = 10_000.0;
            link.utilization_pct = 100.0;
            link.saturated_drops = 3;
            let (label, sat) = format_link_throughput(link);
            assert_eq!(label, "10 Gbps \u{2022} 10 Gbps (100%) \u{2022} SATURATED");
            assert!(sat);
        }
    }

    #[test]
    fn interaction_hygiene_prune_missing_stale_power_from_and_topology_changed() {
        let mut sim = Simulation::new();
        let pwr = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(0.0, 0.0));
        let pc1 = sim.add_device(NodeKind::Pc, sim_core::Vec2::new(150.0, 0.0));
        let pc2 = sim.add_device(NodeKind::Pc, sim_core::Vec2::new(300.0, 0.0));
        let mut state = CanvasState::default();

        // 1. Stale power_from referencing deleted node must never panic and returns false
        state.power_from = Some(NodeId(999_999));
        state.power_from_circuit = Some(2);
        assert!(!handle_power_click_with_circuit(&mut sim, &mut state, pc1, None, 1.0));
        assert!(state.power_from.is_none());
        assert!(state.power_from_circuit.is_none());

        // 2. First power click starts pending cord (returns false), second completes it (returns true)
        assert!(!handle_power_click_with_circuit(&mut sim, &mut state, pwr, None, 2.0));
        assert_eq!(state.power_from, Some(pwr));
        assert!(handle_power_click_with_circuit(&mut sim, &mut state, pc1, None, 2.1));
        assert!(state.power_from.is_none());

        // 3. First port click sets cable_from (returns false), second connects cable (returns true)
        let p1 = sim.devices[&pc1].ports[0].id;
        let p2 = sim.devices[&pc2].ports[0].id;
        assert!(!handle_port_click(&mut sim, &mut state, pc1, p1, CableColor::Cyan, 3.0));
        assert_eq!(state.cable_from, Some((pc1, p1)));
        assert!(handle_port_click(&mut sim, &mut state, pc2, p2, CableColor::Cyan, 3.1));
        assert!(state.cable_from.is_none());

        // 4. prune_missing clears ALL transient drag, popup, and circuit state
        state.power_from_circuit = Some(3);
        state.port_picker = Some(PortPickerPopup {
            node_id: pc1,
            screen_pos: Pos2::new(100.0, 100.0),
        });
        state.dragging_rack = Some((RackId(1), Vec2::ZERO));
        state.dragging_floor_node = Some((pc1, Vec2::ZERO));
        state.dragging_rack_node = Some(pc1);
        state.dragging_cable_waypoint = Some((LinkId(1), 0));
        state.dragging_power_waypoint = Some((PowerLinkId(1), 0));
        state.dragging_template = Some(TemplateRef::Builtin("core_rack"));
        state.prune_missing(&sim);
        assert!(state.power_from_circuit.is_none());
        assert!(state.port_picker.is_none());
        assert!(state.dragging_rack.is_none());
        assert!(state.dragging_floor_node.is_none());
        assert!(state.dragging_rack_node.is_none());
        assert!(state.dragging_cable_waypoint.is_none());
        assert!(state.dragging_power_waypoint.is_none());
        assert!(state.dragging_template.is_none());
        assert!(!state.is_mutating_drag_active());
    }

    #[test]
    fn right_click_removing_cable_waypoint_recomputes_reach_and_poe_power() {
        let mut sim = Simulation::new();
        let mains = sim.add_device(NodeKind::PowerSource, sim_core::Vec2::new(-260.0, 0.0));
        let rack = sim.add_rack(Some("Edge Rack".into()), sim_core::Vec2::new(-80.0, 0.0), 4);
        let poe_sw = sim
            .add_device_in_rack(NodeKind::PoeSwitch, rack, 1)
            .expect("mount PoE switch");
        let cam = sim.add_device(NodeKind::IpCamera, sim_core::Vec2::new(200.0, 0.0));
        sim.connect_power(mains, poe_sw).expect("power PoE switch");

        let sw_p0 = sim.devices[&poe_sw].ports[0].id;
        let cam_p0 = sim.devices[&cam].ports[0].id;
        let lid = sim
            .connect_ports_with_color(poe_sw, sw_p0, cam, cam_p0, CableColor::Cyan)
            .expect("connect PoE camera");
        assert!(sim.link_health(lid).is_ok());
        assert!(sim.device(cam).unwrap().is_powered());

        // Add a long detour waypoint that exceeds Cat6 1200px reach -> camera loses PoE power
        let wp_world = sim_core::Vec2::new(100.0, 950.0);
        sim.links.get_mut(&lid).unwrap().waypoints.push(wp_world);
        sim.recompute_power_grid(false);
        assert!(
            !sim.link_health(lid).is_ok(),
            "detour waypoint should trigger ExceedsMaxReach"
        );
        assert!(
            !sim.device(cam).unwrap().is_powered(),
            "camera should lose PoE while link exceeds max reach"
        );

        let ctx = egui::Context::default();
        theme::apply_dark_theme(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let mut state = CanvasState::default();
        state.zoom = 0.5;
        state.pan = Vec2::new(0.0, -450.0);
        state.select_single_link(lid);
        let mut wires = WireOpacity::all_full();
        let mut drag_pal = None;
        let caps = CanvasCapabilities {
            can_undo: false,
            can_redo: false,
            has_clipboard: false,
        };

        // Frame 1: warm up canvas_rect and compute exact screen pos of waypoint
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        raw.time = Some(1.0);
        let _ = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let _ = show_canvas(
                        ui,
                        &mut sim,
                        &mut state,
                        ToolMode::Select,
                        CableColor::Cyan,
                        &mut wires,
                        0.0,
                        &mut drag_pal,
                        caps,
                    );
                });
        });

        let wp_screen =
            state.world_to_screen(state.last_canvas_rect, Pos2::new(wp_world.x, wp_world.y));
        assert!(
            state.last_canvas_rect.contains(wp_screen),
            "waypoint screen pos {wp_screen:?} must lie inside canvas {:?}",
            state.last_canvas_rect
        );

        // Frame 2: secondary mouse press on waypoint handle
        let mut raw_down = raw.clone();
        raw_down.time = Some(1.05);
        raw_down.events = vec![
            egui::Event::PointerMoved(wp_screen),
            egui::Event::PointerButton {
                pos: wp_screen,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(raw_down, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let _ = show_canvas(
                        ui,
                        &mut sim,
                        &mut state,
                        ToolMode::Select,
                        CableColor::Cyan,
                        &mut wires,
                        0.0,
                        &mut drag_pal,
                        caps,
                    );
                });
        });

        // Frame 3: secondary mouse release on waypoint handle -> deletes bend & recomputes power/reach
        let mut raw_up = raw;
        raw_up.time = Some(1.10);
        raw_up.events = vec![
            egui::Event::PointerMoved(wp_screen),
            egui::Event::PointerButton {
                pos: wp_screen,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let mut topology_changed = false;
        let _ = ctx.run(raw_up, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let out = show_canvas(
                        ui,
                        &mut sim,
                        &mut state,
                        ToolMode::Select,
                        CableColor::Cyan,
                        &mut wires,
                        0.0,
                        &mut drag_pal,
                        caps,
                    );
                    topology_changed = out.topology_changed;
                });
        });

        assert!(
            sim.links[&lid].waypoints.is_empty(),
            "right-clicking waypoint handle should remove bend point"
        );
        assert!(topology_changed, "removing waypoint should set topology_changed");
        assert!(
            sim.link_health(lid).is_ok(),
            "removing detour waypoint should restore link reach health"
        );
        assert!(
            sim.device(cam).unwrap().is_powered(),
            "removing detour waypoint should immediately restore PoE power via recompute_power_grid"
        );
    }
}
