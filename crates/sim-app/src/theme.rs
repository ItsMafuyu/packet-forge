use egui::{Color32, CornerRadius, Stroke, Style, Visuals};
use sim_core::{CableColor, Device, NodeKind, PacketVisualKind, ServerRole, SimAction};

pub const BG_CANVAS: Color32 = Color32::from_rgb(11, 15, 23);
pub const BG_PANEL: Color32 = Color32::from_rgb(17, 24, 39);
pub const BG_CARD: Color32 = Color32::from_rgb(24, 34, 52);
pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(31, 44, 68);
pub const BG_INPUT: Color32 = Color32::from_rgb(13, 19, 31);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(43, 56, 78);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(71, 93, 128);

pub const GRID_MINOR: Color32 = Color32::from_rgb(22, 30, 46);
pub const GRID_MAJOR: Color32 = Color32::from_rgb(32, 44, 66);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(226, 232, 240);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 163, 184);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(100, 116, 139);
pub const TEXT_PLACEHOLDER: Color32 = Color32::from_rgb(86, 100, 122);

pub const ACCENT_CYAN: Color32 = Color32::from_rgb(56, 189, 248);
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(59, 130, 246);
pub const ACCENT_GREEN: Color32 = Color32::from_rgb(34, 197, 94);
pub const ACCENT_YELLOW: Color32 = Color32::from_rgb(250, 204, 21);
pub const ACCENT_RED: Color32 = Color32::from_rgb(239, 68, 68);
pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(167, 139, 250);
pub const ACCENT_PURPLE: Color32 = ACCENT_VIOLET;
pub const ACCENT_INDIGO: Color32 = Color32::from_rgb(129, 140, 248);
pub const ACCENT_FUCHSIA: Color32 = Color32::from_rgb(232, 121, 249);
pub const ACCENT_ORCHID: Color32 = Color32::from_rgb(192, 132, 252);
pub const ACCENT_TEAL: Color32 = Color32::from_rgb(20, 184, 166);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(251, 191, 36);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
pub const ACCENT_ROSE: Color32 = Color32::from_rgb(251, 113, 133);
pub const ACCENT_CRIMSON: Color32 = Color32::from_rgb(244, 63, 94);

pub fn cable_color(color: CableColor) -> Color32 {
    match color {
        CableColor::Cyan => Color32::from_rgb(56, 189, 248),
        CableColor::Yellow => Color32::from_rgb(250, 204, 21),
        CableColor::Green => Color32::from_rgb(52, 211, 153),
        CableColor::Violet => Color32::from_rgb(167, 139, 250),
        CableColor::Orange => Color32::from_rgb(251, 146, 60),
        CableColor::Red => Color32::from_rgb(248, 113, 113),
    }
}

pub fn server_role_accent(role: ServerRole) -> Color32 {
    match role {
        ServerRole::Web => ACCENT_VIOLET,
        ServerRole::Database => ACCENT_INDIGO,
        ServerRole::Dns => Color32::from_rgb(96, 165, 250),
        ServerRole::App => ACCENT_ORCHID,
        ServerRole::Hypervisor => ACCENT_FUCHSIA,
        ServerRole::Generic => ACCENT_VIOLET,
    }
}

pub const ACCENT_POWER_LIVE: Color32 = Color32::from_rgb(250, 204, 21);
pub const ACCENT_POWER_BATTERY: Color32 = Color32::from_rgb(251, 146, 60);
pub const ACCENT_POWER_DEAD: Color32 = Color32::from_rgb(75, 85, 99);

pub fn device_accent(kind: NodeKind) -> Color32 {
    match kind {
        NodeKind::Pc => ACCENT_CYAN,
        NodeKind::Laptop => Color32::from_rgb(103, 232, 249),
        NodeKind::Workstation => Color32::from_rgb(56, 189, 248),
        NodeKind::ThinClient => Color32::from_rgb(125, 211, 252),
        NodeKind::Smartphone => Color32::from_rgb(165, 180, 252),
        NodeKind::Tablet => Color32::from_rgb(129, 140, 248),
        NodeKind::SingleBoardPc => Color32::from_rgb(74, 222, 128),
        NodeKind::NetworkPrinter => Color32::from_rgb(148, 163, 184),
        NodeKind::PosTerminal => Color32::from_rgb(52, 211, 153),
        NodeKind::SmartTv => Color32::from_rgb(99, 102, 241),
        NodeKind::GameConsole => Color32::from_rgb(192, 132, 252),
        NodeKind::Kiosk => Color32::from_rgb(45, 212, 191),
        NodeKind::IndustrialPlc => Color32::from_rgb(251, 191, 36),
        NodeKind::EdgeNode => Color32::from_rgb(249, 115, 22),
        NodeKind::Server => ACCENT_VIOLET,
        NodeKind::Nas => ACCENT_TEAL,
        NodeKind::San => Color32::from_rgb(6, 182, 212),
        NodeKind::ObjectStorage => Color32::from_rgb(45, 212, 191),
        NodeKind::DiskShelf => Color32::from_rgb(56, 189, 248),
        NodeKind::BackupAppliance => Color32::from_rgb(251, 146, 60),
        NodeKind::Switch => ACCENT_EMERALD,
        NodeKind::CoreSwitch => Color32::from_rgb(34, 197, 94),
        NodeKind::Router => ACCENT_AMBER,
        NodeKind::Firewall => ACCENT_ROSE,
        NodeKind::Cloud => Color32::from_rgb(96, 165, 250),
        NodeKind::PowerSource => Color32::from_rgb(250, 204, 21),
        NodeKind::Ups => Color32::from_rgb(234, 179, 8),
        NodeKind::Pdu => Color32::from_rgb(249, 115, 22),
        // PoE Sourcing (PSE)
        NodeKind::PoeSwitch => Color32::from_rgb(16, 185, 129),
        NodeKind::PoeCoreSwitch => Color32::from_rgb(20, 184, 166),
        NodeKind::PoeInjector => Color32::from_rgb(245, 158, 11),
        // PoE Wireless
        NodeKind::WifiAp => Color32::from_rgb(56, 189, 248),
        NodeKind::WirelessBridge => Color32::from_rgb(14, 165, 233),
        // PoE Security & Access
        NodeKind::IpCamera => Color32::from_rgb(244, 63, 94),
        NodeKind::PtzCamera => Color32::from_rgb(239, 68, 68),
        NodeKind::AccessController => Color32::from_rgb(251, 113, 133),
        // PoE Voice & Collab
        NodeKind::VoipPhone => Color32::from_rgb(168, 85, 247),
        NodeKind::IpIntercom => Color32::from_rgb(192, 132, 252),
        // PoE IoT & Building
        NodeKind::IotSensor => Color32::from_rgb(74, 222, 128),
        NodeKind::PoeLighting => Color32::from_rgb(253, 224, 71),
        NodeKind::DigitalSignage => Color32::from_rgb(99, 102, 241),
        // Rack Passive & Management
        NodeKind::PatchPanel => Color32::from_rgb(148, 163, 184),
        NodeKind::BlankingPanel => Color32::from_rgb(100, 116, 139),
        NodeKind::CableManager => Color32::from_rgb(120, 138, 162),
        NodeKind::TerminalServer => Color32::from_rgb(34, 211, 238),
        NodeKind::KvmSwitch => Color32::from_rgb(139, 92, 246),
        NodeKind::EnvSensorBar => Color32::from_rgb(45, 212, 191),
        // Network & Fabric
        NodeKind::AggregationSwitch => Color32::from_rgb(16, 185, 129),
        NodeKind::ModularCoreSwitch => Color32::from_rgb(34, 211, 126),
        NodeKind::SanSwitch => Color32::from_rgb(251, 146, 60),
        NodeKind::InfinibandSwitch => Color32::from_rgb(132, 204, 22),
        NodeKind::MediaConverter => Color32::from_rgb(245, 158, 11),
        NodeKind::LoadBalancer => Color32::from_rgb(59, 130, 246),
        NodeKind::WlanController => Color32::from_rgb(56, 189, 248),
        // Security & Timing
        NodeKind::DdosWaf => Color32::from_rgb(244, 63, 94),
        NodeKind::Hsm => Color32::from_rgb(234, 179, 8),
        NodeKind::PtpClock => Color32::from_rgb(192, 132, 252),
        // Compute & Storage
        NodeKind::AiTrainingNode => Color32::from_rgb(163, 230, 53),
        NodeKind::Nvr => Color32::from_rgb(248, 113, 113),
        // Power & Cooling
        NodeKind::CircuitBreaker => Color32::from_rgb(239, 98, 68),
        NodeKind::Ats => Color32::from_rgb(251, 191, 36),
        NodeKind::DieselGenerator => Color32::from_rgb(249, 115, 22),
        NodeKind::CoolingUnit => Color32::from_rgb(96, 215, 255),
        // Telecom, WAN & RF
        NodeKind::CableModem => Color32::from_rgb(14, 165, 233),
        NodeKind::CmtsDslam => Color32::from_rgb(99, 102, 241),
        NodeKind::CellularModem => Color32::from_rgb(52, 211, 153),
        NodeKind::SatelliteTerminal => Color32::from_rgb(129, 140, 248),
        NodeKind::VoipPbx => Color32::from_rgb(168, 85, 247),
        NodeKind::ConferencePhone => Color32::from_rgb(217, 70, 239),
        NodeKind::LoraGateway => Color32::from_rgb(74, 222, 128),
    }
}

pub fn device_accent_for(dev: &Device) -> Color32 {
    if dev.kind == NodeKind::Server {
        server_role_accent(dev.server_role.unwrap_or(ServerRole::Web))
    } else {
        device_accent(dev.kind)
    }
}

pub fn packet_color(kind: PacketVisualKind) -> Color32 {
    match kind {
        PacketVisualKind::IcmpRequest => ACCENT_BLUE,
        PacketVisualKind::IcmpReply => ACCENT_GREEN,
        PacketVisualKind::Arp => ACCENT_YELLOW,
        PacketVisualKind::Service => ACCENT_TEAL,
        PacketVisualKind::Http => ACCENT_CYAN,
        PacketVisualKind::Video => ACCENT_TEAL,
        PacketVisualKind::Backup => ACCENT_VIOLET,
        PacketVisualKind::Ddos => ACCENT_CRIMSON,
        PacketVisualKind::Ospf => ACCENT_EMERALD,
        PacketVisualKind::Vpn => ACCENT_VIOLET,
        PacketVisualKind::ErrorOrDrop => ACCENT_RED,
    }
}

pub fn packet_core_color(kind: PacketVisualKind) -> Color32 {
    match kind {
        PacketVisualKind::IcmpRequest => Color32::from_rgb(191, 219, 254),
        PacketVisualKind::IcmpReply => Color32::from_rgb(187, 247, 208),
        PacketVisualKind::Arp => Color32::from_rgb(254, 249, 195),
        PacketVisualKind::Service => Color32::from_rgb(153, 246, 228),
        PacketVisualKind::Http => Color32::from_rgb(186, 230, 253),
        PacketVisualKind::Video => Color32::from_rgb(153, 246, 228),
        PacketVisualKind::Backup => Color32::from_rgb(221, 214, 254),
        PacketVisualKind::Ddos => Color32::from_rgb(254, 205, 211),
        PacketVisualKind::Ospf => Color32::from_rgb(167, 243, 208),
        PacketVisualKind::Vpn => Color32::from_rgb(233, 213, 255),
        PacketVisualKind::ErrorOrDrop => Color32::from_rgb(254, 202, 202),
    }
}

pub fn action_color(action: SimAction) -> Color32 {
    match action {
        SimAction::Generated => ACCENT_CYAN,
        SimAction::Forwarded => ACCENT_BLUE,
        SimAction::Flooded => ACCENT_YELLOW,
        SimAction::Learned => ACCENT_EMERALD,
        SimAction::ArpResolved => ACCENT_YELLOW,
        SimAction::Delivered => ACCENT_GREEN,
        SimAction::Dropped | SimAction::Blocked | SimAction::TimedOut => ACCENT_RED,
    }
}

pub fn vlan_color(vlan_id: u16) -> Color32 {
    const EXTRA_VLAN_COLORS: [Color32; 5] = [
        ACCENT_CYAN,
        ACCENT_EMERALD,
        ACCENT_INDIGO,
        ACCENT_AMBER,
        ACCENT_PURPLE,
    ];
    match vlan_id {
        1 => TEXT_MUTED,
        10 => ACCENT_BLUE,
        20 => ACCENT_TEAL,
        30 => ACCENT_AMBER,
        99 => ACCENT_PURPLE,
        other => EXTRA_VLAN_COLORS[(other as usize) % EXTRA_VLAN_COLORS.len()],
    }
}

pub fn vlan_trunk_color() -> Color32 {
    ACCENT_PURPLE
}

pub fn apply_dark_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.dark_mode = true;
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = Color32::from_rgb(20, 28, 44);
    visuals.code_bg_color = BG_INPUT;
    visuals.override_text_color = None;
    visuals.hyperlink_color = ACCENT_CYAN;

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 52);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;

    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.menu_corner_radius = CornerRadius::same(6);

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    // Refined dark slate for buttons, slider rails, checkboxes, and inputs.
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(38, 52, 76);
    visuals.widgets.inactive.weak_bg_fill = BG_CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.2_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(50, 70, 102);
    visuals.widgets.hovered.weak_bg_fill = BG_CARD_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

    visuals.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 76);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 64);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);

    visuals.widgets.open.bg_fill = Color32::from_rgb(30, 45, 70);
    visuals.widgets.open.weak_bg_fill = BG_CARD_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.open.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.open.corner_radius = CornerRadius::same(5);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.slider_rail_height = 6.0;
    ctx.set_style(style);
}
