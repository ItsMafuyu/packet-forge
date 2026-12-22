use crate::theme;
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use sim_core::{NodeKind, ServerRole};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteItemKind {
    Rack(u8),
    Device(NodeKind),
    Server(ServerRole),
}

impl PaletteItemKind {
    pub fn is_rack_mountable(self) -> bool {
        match self {
            PaletteItemKind::Rack(_) => false,
            PaletteItemKind::Server(_) => true,
            PaletteItemKind::Device(k) => k.is_rack_mountable(),
        }
    }

    pub fn rack_units(self) -> Option<u8> {
        match self {
            PaletteItemKind::Rack(_) => None,
            PaletteItemKind::Server(role) => Some(role.rack_units()),
            PaletteItemKind::Device(k) => k.rack_units(),
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            PaletteItemKind::Rack(_) => "Server Rack",
            PaletteItemKind::Server(r) => r.display_name(),
            PaletteItemKind::Device(k) => k.display_name(),
        }
    }
}

pub enum PaletteAction {
    None,
    StartDrag(PaletteItemKind),
    SpawnDefault(PaletteItemKind),
}

struct PaletteEntry {
    item: PaletteItemKind,
    title: &'static str,
    subtitle: &'static str,
    accent: Color32,
}

const RACK_CABINETS: &[PaletteEntry] = &[PaletteEntry {
    item: PaletteItemKind::Rack(8),
    title: "Server Rack",
    subtitle: "19\" cabinet • 4U–16U",
    accent: Color32::from_rgb(148, 163, 184),
}];

const NETWORK_RACK_HARDWARE: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Switch),
        title: "Switch (1U • 6P L2)",
        subtitle: "6x RJ45 • MAC learning",
        accent: theme::ACCENT_EMERALD,
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::CoreSwitch),
        title: "Switch 24P (2U • L2)",
        subtitle: "24x Gi RJ45 • High-Density",
        accent: Color32::from_rgb(34, 197, 94),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Router),
        title: "Router (1U • L3)",
        subtitle: "4x RJ45 • Routing + TTL",
        accent: theme::ACCENT_AMBER,
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Firewall),
        title: "Firewall (1U • ACL)",
        subtitle: "3x RJ45 • Allow/Deny",
        accent: theme::ACCENT_ROSE,
    },
];

const SERVER_HARDWARE: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::Web),
        title: "Web Server (1U)",
        subtitle: "2x RJ45 • HTTP / HTTPS",
        accent: theme::ACCENT_VIOLET,
    },
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::Database),
        title: "Database Server (2U)",
        subtitle: "2x RJ45 • SQL / NVMe",
        accent: theme::ACCENT_INDIGO,
    },
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::Dns),
        title: "DNS Server (1U)",
        subtitle: "2x RJ45 • DNS / DHCP",
        accent: Color32::from_rgb(96, 165, 250),
    },
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::App),
        title: "App Server (1U)",
        subtitle: "2x RJ45 • API / Compute",
        accent: theme::ACCENT_ORCHID,
    },
    PaletteEntry {
        item: PaletteItemKind::Server(ServerRole::Hypervisor),
        title: "Hypervisor (2U)",
        subtitle: "2x RJ45 • VM Host Cluster",
        accent: theme::ACCENT_FUCHSIA,
    },
];

const STORAGE_HARDWARE: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Nas),
        title: "NAS Storage (2U)",
        subtitle: "2x RJ45 • SMB/NFS RAID",
        accent: theme::ACCENT_TEAL,
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::San),
        title: "SAN Array (2U)",
        subtitle: "4x port • iSCSI / FC Block",
        accent: Color32::from_rgb(6, 182, 212),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::ObjectStorage),
        title: "Object Storage (1U)",
        subtitle: "2x RJ45 • S3 / Ceph Node",
        accent: Color32::from_rgb(45, 212, 191),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::DiskShelf),
        title: "JBOD Disk Shelf (2U)",
        subtitle: "3x port • 12-Bay Expansion",
        accent: Color32::from_rgb(56, 189, 248),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::BackupAppliance),
        title: "Backup / Tape Lib (2U)",
        subtitle: "2x RJ45 • LTO / Vault",
        accent: Color32::from_rgb(251, 146, 60),
    },
];

const POWER_HARDWARE: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PowerSource),
        title: "Wall Outlet (Mains)",
        subtitle: "4x AC out • 2400W Feed",
        accent: Color32::from_rgb(250, 204, 21),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Ups),
        title: "Rack UPS (2U)",
        subtitle: "4x AC out • Battery Backup",
        accent: Color32::from_rgb(234, 179, 8),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Pdu),
        title: "Rack PDU (1U)",
        subtitle: "8x AC out • Power Strip",
        accent: Color32::from_rgb(249, 115, 22),
    },
];

const POE_SOURCING: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PoeSwitch),
        title: "PoE+ Switch (1U • 6P)",
        subtitle: "6x PoE RJ45 • 180W Budget",
        accent: Color32::from_rgb(16, 185, 129),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PoeCoreSwitch),
        title: "PoE++ Switch 24P (2U)",
        subtitle: "24x PoE++ • 740W Budget",
        accent: Color32::from_rgb(20, 184, 166),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PoeInjector),
        title: "PoE++ Injector",
        subtitle: "data0→poe0 • 60W Midspan",
        accent: Color32::from_rgb(245, 158, 11),
    },
];

const POE_WIRELESS: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::WifiAp),
        title: "Wi-Fi 6 Access Point",
        subtitle: "802.3at PoE+ • 15W",
        accent: Color32::from_rgb(56, 189, 248),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::WirelessBridge),
        title: "PtP Wireless Bridge",
        subtitle: "802.3at PoE+ • 22W",
        accent: Color32::from_rgb(14, 165, 233),
    },
];

const POE_SECURITY: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::IpCamera),
        title: "IP Security Camera",
        subtitle: "802.3af PoE • 12W",
        accent: Color32::from_rgb(244, 63, 94),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PtzCamera),
        title: "PTZ Dome Camera",
        subtitle: "802.3bt PoE++ • 45W",
        accent: Color32::from_rgb(239, 68, 68),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::AccessController),
        title: "Door Access Ctrl",
        subtitle: "802.3at PoE+ • 18W",
        accent: Color32::from_rgb(251, 113, 133),
    },
];

const POE_VOICE: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::VoipPhone),
        title: "VoIP Desk Phone",
        subtitle: "802.3af PoE • 7W",
        accent: Color32::from_rgb(168, 85, 247),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::IpIntercom),
        title: "IP Intercom / Paging",
        subtitle: "802.3af PoE • 10W",
        accent: Color32::from_rgb(192, 132, 252),
    },
];

const POE_IOT_BUILDING: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::IotSensor),
        title: "IoT Sensor Hub",
        subtitle: "802.3af PoE • 4W",
        accent: Color32::from_rgb(74, 222, 128),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::PoeLighting),
        title: "PoE Smart LED Panel",
        subtitle: "802.3bt PoE++ • 35W",
        accent: Color32::from_rgb(253, 224, 71),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::DigitalSignage),
        title: "Digital Signage",
        subtitle: "802.3bt PoE++ • 50W",
        accent: Color32::from_rgb(99, 102, 241),
    },
];

const FLOOR_ENDPOINTS: &[PaletteEntry] = &[
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Pc),
        title: "PC / Workstation",
        subtitle: "1x eth0 • Desk endpoint",
        accent: theme::ACCENT_CYAN,
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Laptop),
        title: "Laptop",
        subtitle: "1x eth0 • Mobile host",
        accent: Color32::from_rgb(103, 232, 249),
    },
    PaletteEntry {
        item: PaletteItemKind::Device(NodeKind::Cloud),
        title: "Internet / Cloud",
        subtitle: "2x wan • Public 8.8.8.8",
        accent: Color32::from_rgb(96, 165, 250),
    },
];

pub fn show_palette(ui: &mut egui::Ui) -> PaletteAction {
    let mut action = PaletteAction::None;

    ui.add_space(4.0);
    ui.label(
        RichText::new("HARDWARE PALETTE")
            .size(11.5)
            .strong()
            .color(theme::TEXT_SECONDARY),
    );
    ui.label(
        RichText::new("Place racks, mount gear, run patch cables")
            .size(10.2)
            .color(theme::TEXT_MUTED),
    );
    ui.add_space(6.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        render_group(ui, "SERVER RACKS", None, RACK_CABINETS, &mut action);
        ui.add_space(8.0);
        render_group(
            ui,
            "NETWORK GEAR",
            Some("Rack 1U–2U"),
            NETWORK_RACK_HARDWARE,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "SERVERS",
            Some("Drop in Rack"),
            SERVER_HARDWARE,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "STORAGE",
            Some("Drop in Rack"),
            STORAGE_HARDWARE,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "POWER",
            Some("Mains / UPS / PDU"),
            POWER_HARDWARE,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "PoE SOURCING (PSE)",
            Some("Feeds Ethernet"),
            POE_SOURCING,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "PoE WIRELESS",
            Some("802.3at"),
            POE_WIRELESS,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "PoE SECURITY & ACCESS",
            Some("Cameras / Doors"),
            POE_SECURITY,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "PoE VOICE & COLLAB",
            Some("SIP / Paging"),
            POE_VOICE,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "PoE IoT & BUILDING",
            Some("Sensors / LED / Sign"),
            POE_IOT_BUILDING,
            &mut action,
        );
        ui.add_space(8.0);
        render_group(
            ui,
            "ENDPOINTS & WAN",
            Some("Floor"),
            FLOOR_ENDPOINTS,
            &mut action,
        );
        ui.add_space(10.0);

        egui::Frame::new()
            .fill(theme::BG_INPUT)
            .stroke(Stroke::new(1.0_f32, theme::BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new("PACKET LEGEND")
                        .size(10.0)
                        .strong()
                        .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                legend_row(ui, theme::ACCENT_BLUE, "ICMP Request / Trace");
                legend_row(ui, theme::ACCENT_GREEN, "ICMP Echo Reply");
                legend_row(ui, theme::ACCENT_YELLOW, "ARP Request / Reply");
                legend_row(ui, theme::ACCENT_RED, "Dropped / Error / TTL");
            });
    });

    action
}

fn render_group(
    ui: &mut egui::Ui,
    heading: &str,
    subhint: Option<&str>,
    items: &[PaletteEntry],
    action: &mut PaletteAction,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(heading)
                .size(10.5)
                .strong()
                .color(theme::TEXT_MUTED),
        );
        if let Some(hint) = subhint {
            ui.label(
                RichText::new(format!("• {hint}"))
                    .size(9.5)
                    .color(theme::TEXT_MUTED),
            );
        }
    });
    ui.add_space(3.0);

    for entry in items {
        let accent = entry.accent;
        let desired = Vec2::new(ui.available_width(), 44.0);
        let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());

        let bg = if response.hovered() || response.dragged() {
            theme::BG_CARD_HOVER
        } else {
            theme::BG_CARD
        };
        let border = if response.hovered() || response.dragged() {
            Stroke::new(1.2_f32, accent)
        } else {
            Stroke::new(1.0_f32, theme::BORDER_SUBTLE)
        };

        let p = ui.painter();
        p.rect(rect, CornerRadius::same(7), bg, border, egui::StrokeKind::Middle);

        let strip = Rect::from_min_size(
            Pos2::new(rect.left() + 1.0, rect.top() + 5.0),
            Vec2::new(3.5, rect.height() - 10.0),
        );
        p.rect_filled(strip, CornerRadius::same(2), accent);

        let icon_center = Pos2::new(rect.left() + 24.0, rect.center().y);
        match entry.item {
            PaletteItemKind::Rack(_) => draw_mini_rack_icon(p, icon_center, accent),
            PaletteItemKind::Server(role) => draw_mini_server_icon(p, icon_center, role, accent),
            PaletteItemKind::Device(kind) => draw_mini_device_icon(p, icon_center, kind, accent),
        }

        let text_left = rect.left() + 44.0;
        p.text(
            Pos2::new(text_left, rect.top() + 13.5),
            egui::Align2::LEFT_CENTER,
            entry.title,
            egui::FontId::proportional(12.0),
            theme::TEXT_PRIMARY,
        );
        p.text(
            Pos2::new(text_left, rect.top() + 29.0),
            egui::Align2::LEFT_CENTER,
            entry.subtitle,
            egui::FontId::proportional(10.0),
            theme::TEXT_MUTED,
        );

        if response.drag_started() {
            *action = PaletteAction::StartDrag(entry.item);
        } else if response.clicked() {
            *action = PaletteAction::SpawnDefault(entry.item);
        }
    }
}

fn legend_row(ui: &mut egui::Ui, color: Color32, label: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::hover());
        ui.painter().circle_filled(
            rect.center(),
            5.0,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 60),
        );
        ui.painter().circle_filled(rect.center(), 3.2, color);
        ui.label(RichText::new(label).size(10.5).color(theme::TEXT_SECONDARY));
    });
}

pub fn draw_mini_rack_icon(painter: &egui::Painter, c: Pos2, accent: Color32) {
    let s = Stroke::new(1.5_f32, accent);
    let r = Rect::from_center_size(c, Vec2::new(16.0, 22.0));
    painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
    for dy in [-6.0, -1.5, 3.0, 7.5] {
        painter.line_segment(
            [
                Pos2::new(r.left() + 3.0, c.y + dy),
                Pos2::new(r.right() - 3.0, c.y + dy),
            ],
            Stroke::new(1.1_f32, theme::BORDER_STRONG),
        );
    }
}

pub fn draw_mini_server_icon(
    painter: &egui::Painter,
    c: Pos2,
    role: ServerRole,
    accent: Color32,
) {
    let s = Stroke::new(1.5_f32, accent);
    match role {
        ServerRole::Web => {
            // Globe inside slim server frame
            painter.circle_stroke(c, 8.0, s);
            painter.line_segment([c + Vec2::new(-8.0, 0.0), c + Vec2::new(8.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(0.0, -8.0), c + Vec2::new(0.0, 8.0)], s);
        }
        ServerRole::Database => {
            // Stacked database cylinder / 2U platters
            for dy in [-5.5, 0.0, 5.5] {
                let r = Rect::from_center_size(c + Vec2::new(0.0, dy), Vec2::new(18.0, 4.5));
                painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            }
            painter.circle_filled(c + Vec2::new(6.0, -5.5), 1.3, theme::ACCENT_GREEN);
        }
        ServerRole::Dns => {
            // Name resolver tree / nodes
            painter.circle_stroke(c + Vec2::new(0.0, -5.5), 3.0, s);
            painter.circle_stroke(c + Vec2::new(-6.0, 5.5), 2.8, s);
            painter.circle_stroke(c + Vec2::new(6.0, 5.5), 2.8, s);
            painter.line_segment([c + Vec2::new(-1.5, -2.5), c + Vec2::new(-5.0, 3.0)], s);
            painter.line_segment([c + Vec2::new(1.5, -2.5), c + Vec2::new(5.0, 3.0)], s);
        }
        ServerRole::App => {
            // Compute blade with CPU pulse
            let r = Rect::from_center_size(c, Vec2::new(19.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-5.0, 2.0), c + Vec2::new(-2.0, -3.0)], s);
            painter.line_segment([c + Vec2::new(-2.0, -3.0), c + Vec2::new(2.0, 3.0)], s);
            painter.line_segment([c + Vec2::new(2.0, 3.0), c + Vec2::new(5.0, -1.0)], s);
        }
        ServerRole::Hypervisor | ServerRole::Generic => {
            // 2x2 VM grid inside chassis
            let r = Rect::from_center_size(c, Vec2::new(18.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-4.0, 4.0] {
                for dy in [-3.5, 3.5] {
                    let tile =
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(5.5, 4.5));
                    painter.rect_filled(
                        tile,
                        CornerRadius::same(1),
                        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 150),
                    );
                }
            }
        }
    }
}

pub fn draw_mini_device_icon(painter: &egui::Painter, c: Pos2, kind: NodeKind, accent: Color32) {
    let s = Stroke::new(1.5_f32, accent);
    match kind {
        NodeKind::Pc => {
            let screen = Rect::from_center_size(c + Vec2::new(0.0, -2.0), Vec2::new(18.0, 13.0));
            painter.rect_stroke(screen, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(0.0, 4.5), c + Vec2::new(0.0, 8.0)], s);
            painter.line_segment([c + Vec2::new(-6.0, 8.0), c + Vec2::new(6.0, 8.0)], s);
        }
        NodeKind::Laptop => {
            let screen = Rect::from_center_size(c + Vec2::new(0.0, -2.0), Vec2::new(16.0, 11.0));
            painter.rect_stroke(screen, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment(
                [c + Vec2::new(-11.0, 6.0), c + Vec2::new(11.0, 6.0)],
                Stroke::new(2.0_f32, accent),
            );
        }
        NodeKind::Server => draw_mini_server_icon(painter, c, ServerRole::Web, accent),
        NodeKind::Nas => {
            // Vertical 4-bay NAS enclosure
            let r = Rect::from_center_size(c, Vec2::new(20.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-6.0, -2.0, 2.0, 6.0] {
                painter.line_segment(
                    [c + Vec2::new(dx, -5.5), c + Vec2::new(dx, 3.0)],
                    Stroke::new(1.6_f32, accent),
                );
                painter.circle_filled(c + Vec2::new(dx, 5.5), 1.1, theme::ACCENT_GREEN);
            }
        }
        NodeKind::San => {
            // Dual-row block storage SAN array
            let r = Rect::from_center_size(c, Vec2::new(20.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-3.5, 3.5] {
                for dx in [-5.5, 0.0, 5.5] {
                    let cell = Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(4.0, 4.0));
                    painter.rect_filled(cell, CornerRadius::same(1), accent);
                }
            }
        }
        NodeKind::ObjectStorage => {
            // Stacked S3/Ceph object cubes
            let top = Rect::from_center_size(c + Vec2::new(0.0, -4.5), Vec2::new(10.0, 6.0));
            let bl = Rect::from_center_size(c + Vec2::new(-5.5, 4.0), Vec2::new(8.0, 6.0));
            let br = Rect::from_center_size(c + Vec2::new(5.5, 4.0), Vec2::new(8.0, 6.0));
            painter.rect_stroke(top, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.rect_stroke(bl, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.rect_stroke(br, CornerRadius::same(1), s, egui::StrokeKind::Middle);
        }
        NodeKind::DiskShelf => {
            // Dense 3x3 JBOD disk shelf matrix
            let r = Rect::from_center_size(c, Vec2::new(20.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-4.5, 0.0, 4.5] {
                for dx in [-6.0, -2.0, 2.0, 6.0] {
                    painter.circle_filled(c + Vec2::new(dx, dy), 1.3, accent);
                }
            }
        }
        NodeKind::BackupAppliance => {
            // Dual LTO tape reels inside library enclosure
            let r = Rect::from_center_size(c, Vec2::new(20.0, 15.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.circle_stroke(c + Vec2::new(-4.8, 0.0), 3.6, s);
            painter.circle_stroke(c + Vec2::new(4.8, 0.0), 3.6, s);
            painter.line_segment([c + Vec2::new(-4.8, -3.6), c + Vec2::new(4.8, -3.6)], s);
        }
        NodeKind::Switch => {
            let r = Rect::from_center_size(c, Vec2::new(20.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-6.0, -2.5), c + Vec2::new(6.0, -2.5)], s);
            painter.line_segment([c + Vec2::new(-6.0, 2.5), c + Vec2::new(6.0, 2.5)], s);
        }
        NodeKind::CoreSwitch => {
            // 2U high-density 24-port switch matrix icon
            let r = Rect::from_center_size(c, Vec2::new(22.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-4.0, 0.0, 4.0] {
                for dx in [-7.0, -3.5, 0.0, 3.5, 7.0] {
                    painter.rect_filled(
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(2.0, 2.0)),
                        CornerRadius::ZERO,
                        accent,
                    );
                }
            }
        }
        NodeKind::Router => {
            painter.circle_stroke(c, 9.0, s);
            painter.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(0.0, -5.0), c + Vec2::new(0.0, 5.0)], s);
        }
        NodeKind::Firewall => {
            let r = Rect::from_center_size(c, Vec2::new(18.0, 15.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-9.0, 0.0), c + Vec2::new(9.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(0.0, -7.5), c + Vec2::new(0.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(-4.0, 0.0), c + Vec2::new(-4.0, 7.5)], s);
            painter.line_segment([c + Vec2::new(4.0, 0.0), c + Vec2::new(4.0, 7.5)], s);
        }
        NodeKind::Cloud => {
            painter.circle_stroke(c + Vec2::new(-4.0, 1.0), 5.0, s);
            painter.circle_stroke(c + Vec2::new(3.5, 1.0), 5.5, s);
            painter.circle_stroke(c + Vec2::new(0.0, -3.5), 5.0, s);
        }
        NodeKind::PowerSource => {
            // Wall receptacle + lightning bolt
            let r = Rect::from_center_size(c, Vec2::new(16.0, 18.0));
            painter.rect_stroke(r, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(1.5, -5.5), c + Vec2::new(-2.5, 0.5)], s);
            painter.line_segment([c + Vec2::new(-2.5, 0.5), c + Vec2::new(2.5, 0.5)], s);
            painter.line_segment([c + Vec2::new(2.5, 0.5), c + Vec2::new(-1.5, 5.5)], s);
        }
        NodeKind::Ups => {
            // Rack battery unit with charge bars
            let r = Rect::from_center_size(c, Vec2::new(20.0, 14.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-5.5, -1.5, 2.5] {
                let bar = Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(2.8, 7.5));
                painter.rect_filled(bar, CornerRadius::same(1), theme::ACCENT_GREEN);
            }
            painter.circle_filled(c + Vec2::new(6.8, 0.0), 1.6, accent);
        }
        NodeKind::Pdu => {
            // Slim 1U multi-outlet power strip
            let r = Rect::from_center_size(c, Vec2::new(22.0, 9.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-7.0, -2.5, 2.0, 6.5] {
                let outlet = Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(2.8, 3.8));
                painter.rect_filled(outlet, CornerRadius::ZERO, accent);
            }
        }
        NodeKind::PoeSwitch => {
            // 1U Switch chassis with golden PoE lightning indicator
            let r = Rect::from_center_size(c, Vec2::new(21.0, 12.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dx in [-5.5, -1.5, 2.5] {
                painter.rect_filled(
                    Rect::from_center_size(c + Vec2::new(dx, 1.5), Vec2::new(2.6, 3.2)),
                    CornerRadius::ZERO,
                    accent,
                );
            }
            let bolt = Stroke::new(1.5_f32, theme::ACCENT_POWER_LIVE);
            painter.line_segment([c + Vec2::new(7.5, -4.0), c + Vec2::new(5.5, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(5.5, 0.2), c + Vec2::new(8.0, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(8.0, 0.2), c + Vec2::new(6.0, 4.2)], bolt);
        }
        NodeKind::PoeCoreSwitch => {
            // 2U 24-port PoE++ switch with high-density port grid + golden bolt
            let r = Rect::from_center_size(c, Vec2::new(22.0, 16.0));
            painter.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-4.0, 0.0, 4.0] {
                for dx in [-7.0, -3.5, 0.0] {
                    painter.rect_filled(
                        Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::new(2.0, 2.0)),
                        CornerRadius::ZERO,
                        accent,
                    );
                }
            }
            let bolt = Stroke::new(1.5_f32, theme::ACCENT_POWER_LIVE);
            painter.line_segment([c + Vec2::new(6.5, -5.0), c + Vec2::new(4.0, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(4.0, 0.2), c + Vec2::new(7.5, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(7.5, 0.2), c + Vec2::new(5.0, 5.2)], bolt);
        }
        NodeKind::PoeInjector => {
            // Compact midspan brick with data->poe bolt
            let r = Rect::from_center_size(c, Vec2::new(18.0, 13.0));
            painter.rect_stroke(r, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            let bolt = Stroke::new(1.6_f32, theme::ACCENT_POWER_LIVE);
            painter.line_segment([c + Vec2::new(1.0, -4.5), c + Vec2::new(-2.0, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(-2.0, 0.2), c + Vec2::new(2.0, 0.2)], bolt);
            painter.line_segment([c + Vec2::new(2.0, 0.2), c + Vec2::new(-1.0, 4.5)], bolt);
        }
        NodeKind::WifiAp => {
            // Ceiling saucer AP + radiating Wi-Fi arcs
            painter.circle_filled(c + Vec2::new(0.0, 4.5), 2.3, accent);
            for r in [5.5_f32, 9.5_f32] {
                let mut pts = Vec::new();
                for step in 0..=8 {
                    let a = -std::f32::consts::FRAC_PI_4 * 3.0
                        + (step as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                    pts.push(c + Vec2::new(a.cos() * r, 4.5 + a.sin() * r));
                }
                painter.add(egui::Shape::line(pts, s));
            }
        }
        NodeKind::WirelessBridge => {
            // Directional dish antenna + RF beam
            painter.circle_stroke(c + Vec2::new(-3.0, 0.0), 6.5, s);
            painter.line_segment([c + Vec2::new(-3.0, 0.0), c + Vec2::new(3.5, -5.0)], s);
            painter.circle_filled(c + Vec2::new(4.0, -5.5), 2.0, accent);
            painter.line_segment([c + Vec2::new(-6.0, 7.5), c + Vec2::new(0.0, 7.5)], s);
        }
        NodeKind::IpCamera => {
            // Bullet CCTV camera + lens hood
            let body = Rect::from_center_size(c + Vec2::new(-2.0, -1.0), Vec2::new(14.0, 9.0));
            painter.rect_stroke(body, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(5.0, -4.0), c + Vec2::new(9.5, -5.5)], s);
            painter.line_segment([c + Vec2::new(5.0, 2.0), c + Vec2::new(9.5, 3.5)], s);
            painter.line_segment([c + Vec2::new(9.5, -5.5), c + Vec2::new(9.5, 3.5)], s);
            painter.circle_filled(c + Vec2::new(-5.5, -1.0), 1.4, theme::ACCENT_RED);
        }
        NodeKind::PtzCamera => {
            // Dome PTZ housing + gimbal lens
            let mount = Rect::from_center_size(c + Vec2::new(0.0, -5.5), Vec2::new(18.0, 4.0));
            painter.rect_stroke(mount, CornerRadius::same(1), s, egui::StrokeKind::Middle);
            painter.circle_stroke(c + Vec2::new(0.0, 1.5), 7.0, s);
            painter.circle_filled(c + Vec2::new(1.5, 2.0), 2.6, accent);
        }
        NodeKind::AccessController => {
            // RFID badge reader pad + lock indicator
            let pad = Rect::from_center_size(c, Vec2::new(14.0, 19.0));
            painter.rect_stroke(pad, CornerRadius::same(3), s, egui::StrokeKind::Middle);
            painter.circle_filled(c + Vec2::new(0.0, -4.5), 2.0, theme::ACCENT_GREEN);
            for dy in [1.0, 4.5] {
                for dx in [-3.2, 0.0, 3.2] {
                    painter.circle_filled(c + Vec2::new(dx, dy), 1.0, accent);
                }
            }
        }
        NodeKind::VoipPhone => {
            // Desk IP phone base + handset
            let base = Rect::from_center_size(c + Vec2::new(1.5, 1.0), Vec2::new(15.0, 13.0));
            painter.rect_stroke(base, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            let handset = Rect::from_center_size(c + Vec2::new(-6.5, 0.5), Vec2::new(4.5, 16.0));
            painter.rect_filled(handset, CornerRadius::same(2), accent);
            let screen = Rect::from_center_size(c + Vec2::new(2.5, -2.0), Vec2::new(8.0, 4.5));
            painter.rect_stroke(screen, CornerRadius::same(1), s, egui::StrokeKind::Middle);
        }
        NodeKind::IpIntercom => {
            // Wall paging speaker grille + call button
            let box_r = Rect::from_center_size(c, Vec2::new(16.0, 18.0));
            painter.rect_stroke(box_r, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            for dy in [-5.0, -2.5, 0.0] {
                painter.line_segment(
                    [c + Vec2::new(-4.5, dy), c + Vec2::new(4.5, dy)],
                    Stroke::new(1.2_f32, accent),
                );
            }
            painter.circle_filled(c + Vec2::new(0.0, 4.8), 2.2, accent);
        }
        NodeKind::IotSensor => {
            // Compact telemetry sensor node with pulse dot
            painter.circle_stroke(c, 7.5, s);
            painter.circle_filled(c, 2.8, accent);
            for (dx, dy) in [(-10.0, 0.0), (10.0, 0.0), (0.0, -10.0), (0.0, 10.0)] {
                painter.circle_filled(c + Vec2::new(dx, dy), 1.2, accent);
            }
        }
        NodeKind::PoeLighting => {
            // Ceiling smart LED panel + light rays
            let panel = Rect::from_center_size(c + Vec2::new(0.0, -2.0), Vec2::new(18.0, 8.0));
            painter.rect_stroke(panel, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.rect_filled(
                panel.shrink(2.0),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 140),
            );
            for dx in [-5.0, 0.0, 5.0] {
                painter.line_segment([c + Vec2::new(dx, 3.5), c + Vec2::new(dx, 7.5)], s);
            }
        }
        NodeKind::DigitalSignage => {
            // Widescreen PoE++ display kiosk
            let screen = Rect::from_center_size(c + Vec2::new(0.0, -1.0), Vec2::new(20.0, 13.0));
            painter.rect_stroke(screen, CornerRadius::same(2), s, egui::StrokeKind::Middle);
            painter.line_segment([c + Vec2::new(-6.0, -3.5), c + Vec2::new(6.0, -3.5)], s);
            painter.line_segment([c + Vec2::new(-6.0, 0.5), c + Vec2::new(2.0, 0.5)], s);
            painter.line_segment([c + Vec2::new(-5.0, 7.5), c + Vec2::new(5.0, 7.5)], s);
        }
    }
}
