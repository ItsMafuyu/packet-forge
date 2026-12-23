use sim_core::{CableColor, ClipboardData, Ipv4Addr, NodeId, NodeKind, RackId, Simulation, Vec2};
use std::fs;
use std::path::{Path, PathBuf};

/// Identifies either a built-in prefab sub-topology or a user-saved custom `.json` template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateRef {
    Builtin(&'static str),
    Custom(PathBuf),
}

/// Display metadata for a prefab template shown in the Hardware Palette `Templates` tab.
#[derive(Debug, Clone)]
pub struct TemplateEntry {
    pub id: TemplateRef,
    pub name: String,
    pub subtitle: String,
    pub badge: String,
    pub is_custom: bool,
}

/// Directory storing user-saved custom templates: `~/Downloads/Data/Packet Forge/Templates`.
/// Creates the directory automatically if it does not already exist.
pub fn templates_dir() -> PathBuf {
    let dir = crate::file_dialog::default_packet_forge_dir().join("Templates");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Return the 5 built-in prefab sub-topology entries.
pub fn builtin_templates() -> Vec<TemplateEntry> {
    vec![
        TemplateEntry {
            id: TemplateRef::Builtin("core_rack"),
            name: "Core Network Rack (8U)".into(),
            subtitle: "PDU • Patch • 24P SW • Router • Firewall".into(),
            badge: "8U".into(),
            is_custom: false,
        },
        TemplateEntry {
            id: TemplateRef::Builtin("branch_closet"),
            name: "Branch PoE Closet (6U)".into(),
            subtitle: "UPS • PoE+ SW • Router • Wi-Fi AP • Cam".into(),
            badge: "6U+2".into(),
            is_custom: false,
        },
        TemplateEntry {
            id: TemplateRef::Builtin("storage_pod"),
            name: "Storage & SAN Pod (8U)".into(),
            subtitle: "PDU • FC SAN SW • NAS • SAN • Tape Lib".into(),
            badge: "8U".into(),
            is_custom: false,
        },
        TemplateEntry {
            id: TemplateRef::Builtin("ai_gpu_pod"),
            name: "8×GPU AI Cluster Pod (10U)".into(),
            subtitle: "ATS • InfiniBand NDR • 2× 4U GPU Nodes".into(),
            badge: "10U".into(),
            is_custom: false,
        },
        TemplateEntry {
            id: TemplateRef::Builtin("redundant_power"),
            name: "Redundant A/B Power Plant".into(),
            subtitle: "Mains • Diesel Gen • Breaker • ATS + UPS".into(),
            badge: "4U+3".into(),
            is_custom: false,
        },
    ]
}

/// Scan `templates_dir()` for user-saved `*.json` custom templates.
pub fn list_custom_templates() -> Vec<TemplateEntry> {
    let dir = templates_dir();
    list_custom_templates_in_dir(&dir)
}

fn list_custom_templates_in_dir(dir: &Path) -> Vec<TemplateEntry> {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_json = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));
        if !is_json {
            continue;
        }

        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Custom Template".into());

        let (subtitle, badge) = match load_custom_clipboard_file(&path) {
            Ok(clip) => {
                let racks = clip.racks.len();
                let devices = clip.devices.len();
                let cables = clip.links.len() + clip.power_links.len();
                let mut parts = Vec::new();
                if racks > 0 {
                    parts.push(format!("{racks} {}", if racks == 1 { "rack" } else { "racks" }));
                }
                if devices > 0 {
                    parts.push(format!(
                        "{devices} {}",
                        if devices == 1 { "dev" } else { "devs" }
                    ));
                }
                if cables > 0 {
                    parts.push(format!(
                        "{cables} {}",
                        if cables == 1 { "wire" } else { "wires" }
                    ));
                }
                let sub = if parts.is_empty() {
                    "Empty template".into()
                } else {
                    parts.join(" • ")
                };
                let b = if racks > 0 {
                    format!("{racks}R/{devices}D")
                } else {
                    format!("{devices}D")
                };
                (sub, b)
            }
            Err(_) => ("Saved custom template".into(), "JSON".into()),
        };

        entries.push(TemplateEntry {
            id: TemplateRef::Custom(path),
            name,
            subtitle,
            badge,
            is_custom: true,
        });
    }

    entries.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    entries
}

/// Load a template's [`ClipboardData`] payload for stamping onto the canvas via `Simulation::paste_clipboard`.
pub fn load_template_clipboard(id: &TemplateRef) -> Result<ClipboardData, String> {
    match id {
        TemplateRef::Builtin(key) => build_builtin_clipboard(key),
        TemplateRef::Custom(path) => load_custom_clipboard_file(path),
    }
}

fn load_custom_clipboard_file(path: &Path) -> Result<ClipboardData, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read template '{}': {e}", path.display()))?;
    let cleaned = raw.trim_start_matches('\u{feff}').trim();
    let clip: ClipboardData = serde_json::from_str(cleaned)
        .map_err(|e| format!("Invalid template JSON '{}': {e}", path.display()))?;
    if clip.is_empty() {
        return Err("Template contains no racks or devices".into());
    }
    Ok(clip)
}

/// Sanitize a human template name into a safe `.json` filename stem.
fn sanitize_template_filename(name: &str) -> String {
    let trimmed = name.trim();
    let stripped = trimmed
        .strip_suffix(".json")
        .or_else(|| trimmed.strip_suffix(".JSON"))
        .unwrap_or(trimmed);

    let mut out = String::with_capacity(stripped.len());
    let mut prev_sep = false;
    for ch in stripped.chars() {
        let forbidden = matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            || ch.is_control();
        if forbidden {
            if !prev_sep && !out.is_empty() {
                out.push('-');
                prev_sep = true;
            }
        } else {
            out.push(ch);
            prev_sep = false;
        }
    }

    let cleaned = out.trim_matches(|c: char| c.is_whitespace() || c == '.' || c == '-');
    if cleaned.is_empty() {
        "custom-template".into()
    } else {
        cleaned.chars().take(80).collect()
    }
}

/// Save a [`ClipboardData`] selection as a reusable custom `.json` template in `templates_dir()`.
pub fn save_custom_template(name: &str, data: &ClipboardData) -> Result<PathBuf, String> {
    let dir = templates_dir();
    save_custom_template_in_dir(&dir, name, data)
}

fn save_custom_template_in_dir(
    dir: &Path,
    name: &str,
    data: &ClipboardData,
) -> Result<PathBuf, String> {
    if data.is_empty() {
        return Err("Select at least one rack or device before saving a template".into());
    }
    fs::create_dir_all(dir)
        .map_err(|e| format!("Could not create templates directory '{}': {e}", dir.display()))?;

    let stem = sanitize_template_filename(name);
    let path = dir.join(format!("{stem}.json"));
    let json = serde_json::to_string_pretty(data)
        .map_err(|e| format!("Failed to serialize template: {e}"))?;
    fs::write(&path, json)
        .map_err(|e| format!("Failed to write template '{}': {e}", path.display()))?;
    Ok(path)
}

/// Delete a user-saved custom template `.json` file from disk.
pub fn delete_custom_template(path: &Path) -> Result<(), String> {
    fs::remove_file(path)
        .map_err(|e| format!("Failed to delete template '{}': {e}", path.display()))
}

fn extract_all_as_clipboard(sim: &Simulation) -> ClipboardData {
    let all_racks: Vec<RackId> = sim.racks.keys().copied().collect();
    let all_nodes: Vec<NodeId> = sim.devices.keys().copied().collect();
    sim.copy_selection_options(&all_racks, &all_nodes, true)
}

fn port_id_by_name(sim: &Simulation, node: NodeId, port_name: &str) -> sim_core::PortId {
    sim.devices[&node]
        .port_by_name(port_name)
        .unwrap_or_else(|| panic!("port {port_name} missing on node {:?}", node))
        .id
}

fn build_builtin_clipboard(key: &str) -> Result<ClipboardData, String> {
    match key {
        "core_rack" => Ok(build_core_rack_template()),
        "branch_closet" => Ok(build_branch_closet_template()),
        "storage_pod" => Ok(build_storage_pod_template()),
        "ai_gpu_pod" => Ok(build_ai_gpu_pod_template()),
        "redundant_power" => Ok(build_redundant_power_template()),
        other => Err(format!("Unknown built-in template '{other}'")),
    }
}

/// 1. Core Network Rack (8U):
/// 8U Rack + Rack PDU (1U) + Patch Panel (2U) + 24P Switch (3U-4U) + Router (5U) + Firewall (6U),
/// pre-wired with PDU power cords & Yellow/Red/Cyan patch cables.
fn build_core_rack_template() -> ClipboardData {
    let mut sim = Simulation::new();
    let rack = sim.add_rack(Some("CORE-RACK-01".into()), Vec2::new(0.0, 0.0), 8);

    let pdu = sim
        .add_device_in_rack(NodeKind::Pdu, rack, 1)
        .expect("PDU fits at 1U");
    let pp = sim
        .add_device_in_rack(NodeKind::PatchPanel, rack, 2)
        .expect("Patch Panel fits at 2U");
    let csw = sim
        .add_device_in_rack(NodeKind::CoreSwitch, rack, 3)
        .expect("24P Switch fits at 3U-4U");
    let rtr = sim
        .add_device_in_rack(NodeKind::Router, rack, 5)
        .expect("Router fits at 5U");
    let fw = sim
        .add_device_in_rack(NodeKind::Firewall, rack, 6)
        .expect("Firewall fits at 6U");

    if let Some(d) = sim.device_mut(pdu) {
        d.name = "PDU-CORE-1".into();
        d.hostname = "pdu-core-1".into();
    }
    if let Some(d) = sim.device_mut(pp) {
        d.name = "PP-CORE-1".into();
        d.hostname = "pp-core-1".into();
    }
    if let Some(d) = sim.device_mut(csw) {
        d.name = "CSW-CORE-1".into();
        d.hostname = "csw-core-1".into();
    }
    if let Some(d) = sim.device_mut(rtr) {
        d.name = "RTR-CORE-1".into();
        d.hostname = "rtr-core-1".into();
        d.default_gateway = Some(Ipv4Addr::new(10, 0, 0, 1));
        if let Some(p0) = d.ports.get_mut(0) {
            p0.ip = Some(Ipv4Addr::new(10, 0, 1, 1));
            p0.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
        if let Some(p1) = d.ports.get_mut(1) {
            p1.ip = Some(Ipv4Addr::new(10, 0, 0, 2));
            p1.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }
    if let Some(d) = sim.device_mut(fw) {
        d.name = "FW-EDGE-1".into();
        d.hostname = "fw-edge-1".into();
        if let Some(lan) = d.ports.iter_mut().find(|p| p.name == "lan0") {
            lan.ip = Some(Ipv4Addr::new(10, 0, 0, 1));
            lan.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
        if let Some(dmz) = d.ports.iter_mut().find(|p| p.name == "dmz0") {
            dmz.ip = Some(Ipv4Addr::new(172, 16, 10, 1));
            dmz.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Power cords from 1U Rack PDU to active networking hardware
    let _ = sim.connect_power(pdu, csw);
    let _ = sim.connect_power(pdu, rtr);
    let _ = sim.connect_power(pdu, fw);

    // Patch cables: Cyan (Patch Panel -> Switch), Yellow (Switch -> Router uplink), Red (Router -> Firewall)
    let pp_p01 = port_id_by_name(&sim, pp, "p01");
    let pp_p02 = port_id_by_name(&sim, pp, "p02");
    let csw_gi1 = port_id_by_name(&sim, csw, "gi0/1");
    let csw_gi2 = port_id_by_name(&sim, csw, "gi0/2");
    let csw_gi24 = port_id_by_name(&sim, csw, "gi0/24");
    let rtr_eth0 = port_id_by_name(&sim, rtr, "eth0");
    let rtr_eth1 = port_id_by_name(&sim, rtr, "eth1");
    let fw_lan0 = port_id_by_name(&sim, fw, "lan0");

    let _ = sim.connect_ports_with_color(pp, pp_p01, csw, csw_gi1, CableColor::Cyan);
    let _ = sim.connect_ports_with_color(pp, pp_p02, csw, csw_gi2, CableColor::Cyan);
    let _ = sim.connect_ports_with_color(csw, csw_gi24, rtr, rtr_eth0, CableColor::Yellow);
    let _ = sim.connect_ports_with_color(rtr, rtr_eth1, fw, fw_lan0, CableColor::Red);

    extract_all_as_clipboard(&sim)
}

/// 2. Branch PoE Closet (6U):
/// 6U Rack + PoE+ Switch (1U) + Router (2U) + Rack UPS (5U-6U) + floor Wi-Fi 6 AP & IP Camera,
/// pre-wired with UPS power + Cat6 PoE.
fn build_branch_closet_template() -> ClipboardData {
    let mut sim = Simulation::new();
    let rack = sim.add_rack(Some("BRANCH-CLOSET-01".into()), Vec2::new(-120.0, 0.0), 6);

    let poe_sw = sim
        .add_device_in_rack(NodeKind::PoeSwitch, rack, 1)
        .expect("PoE+ Switch fits at 1U");
    let rtr = sim
        .add_device_in_rack(NodeKind::Router, rack, 2)
        .expect("Router fits at 2U");
    let ups = sim
        .add_device_in_rack(NodeKind::Ups, rack, 5)
        .expect("Rack UPS fits at 5U-6U");

    let ap = sim.add_device(NodeKind::WifiAp, Vec2::new(220.0, -90.0));
    let cam = sim.add_device(NodeKind::IpCamera, Vec2::new(220.0, 90.0));

    if let Some(d) = sim.device_mut(poe_sw) {
        d.name = "POE-SW-1".into();
        d.hostname = "poe-sw-1".into();
    }
    if let Some(d) = sim.device_mut(rtr) {
        d.name = "RTR-BRANCH-1".into();
        d.hostname = "rtr-branch-1".into();
        if let Some(p0) = d.ports.get_mut(0) {
            p0.ip = Some(Ipv4Addr::new(192, 168, 10, 1));
            p0.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }
    if let Some(d) = sim.device_mut(ups) {
        d.name = "UPS-BRANCH-1".into();
        d.hostname = "ups-branch-1".into();
    }
    if let Some(d) = sim.device_mut(ap) {
        d.name = "AP-WIFI6-1".into();
        d.hostname = "ap-wifi6-1".into();
        d.default_gateway = Some(Ipv4Addr::new(192, 168, 10, 1));
        if let Some(p0) = d.ports.first_mut() {
            p0.ip = Some(Ipv4Addr::new(192, 168, 10, 20));
            p0.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }
    if let Some(d) = sim.device_mut(cam) {
        d.name = "CAM-ENTRY-1".into();
        d.hostname = "cam-entry-1".into();
        d.default_gateway = Some(Ipv4Addr::new(192, 168, 10, 1));
        if let Some(p0) = d.ports.first_mut() {
            p0.ip = Some(Ipv4Addr::new(192, 168, 10, 21));
            p0.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Power from Rack UPS to PoE+ Switch & Router (AP & Camera receive PoE over Cat6!)
    let _ = sim.connect_power(ups, poe_sw);
    let _ = sim.connect_power(ups, rtr);

    // Uplink + Cat6 PoE runs
    let sw_fa1 = port_id_by_name(&sim, poe_sw, "fa0/1");
    let sw_fa2 = port_id_by_name(&sim, poe_sw, "fa0/2");
    let sw_fa3 = port_id_by_name(&sim, poe_sw, "fa0/3");
    let rtr_eth0 = port_id_by_name(&sim, rtr, "eth0");
    let ap_eth0 = port_id_by_name(&sim, ap, "eth0");
    let cam_eth0 = port_id_by_name(&sim, cam, "eth0");

    let _ = sim.connect_ports_with_color(poe_sw, sw_fa1, rtr, rtr_eth0, CableColor::Yellow);
    let _ = sim.connect_ports_with_color(poe_sw, sw_fa2, ap, ap_eth0, CableColor::Cyan);
    let _ = sim.connect_ports_with_color(poe_sw, sw_fa3, cam, cam_eth0, CableColor::Cyan);

    extract_all_as_clipboard(&sim)
}

/// 3. Storage & SAN Pod (8U):
/// 8U Rack + PDU (1U) + SAN Fiber Switch (2U) + NAS (3U-4U) + SAN Array (5U-6U) + Backup Tape Lib (7U-8U),
/// pre-wired with Orange Fiber (`fc0`) & PDU power.
fn build_storage_pod_template() -> ClipboardData {
    let mut sim = Simulation::new();
    let rack = sim.add_rack(Some("STORAGE-POD-01".into()), Vec2::new(0.0, 0.0), 8);

    let pdu = sim
        .add_device_in_rack(NodeKind::Pdu, rack, 1)
        .expect("PDU fits at 1U");
    let san_sw = sim
        .add_device_in_rack(NodeKind::SanSwitch, rack, 2)
        .expect("SAN Fiber Switch fits at 2U");
    let nas = sim
        .add_device_in_rack(NodeKind::Nas, rack, 3)
        .expect("NAS fits at 3U-4U");
    let san = sim
        .add_device_in_rack(NodeKind::San, rack, 5)
        .expect("SAN Array fits at 5U-6U");
    let tape = sim
        .add_device_in_rack(NodeKind::BackupAppliance, rack, 7)
        .expect("Backup Tape Lib fits at 7U-8U");

    if let Some(d) = sim.device_mut(pdu) {
        d.name = "PDU-STOR-1".into();
        d.hostname = "pdu-stor-1".into();
    }
    if let Some(d) = sim.device_mut(san_sw) {
        d.name = "SANSW-FC-1".into();
        d.hostname = "sansw-fc-1".into();
    }
    if let Some(d) = sim.device_mut(nas) {
        d.name = "NAS-POOL-1".into();
        d.hostname = "nas-pool-1".into();
        if let Some(p0) = d.ports.first_mut() {
            p0.ip = Some(Ipv4Addr::new(10, 10, 0, 10));
            p0.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }
    if let Some(d) = sim.device_mut(san) {
        d.name = "SAN-ARRAY-1".into();
        d.hostname = "san-array-1".into();
        if let Some(fc) = d.ports.iter_mut().find(|p| p.name == "fc0") {
            fc.ip = Some(Ipv4Addr::new(10, 10, 0, 20));
            fc.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }
    if let Some(d) = sim.device_mut(tape) {
        d.name = "TAPE-LIB-1".into();
        d.hostname = "tape-lib-1".into();
        if let Some(p0) = d.ports.first_mut() {
            p0.ip = Some(Ipv4Addr::new(10, 10, 0, 30));
            p0.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Power from PDU to all storage gear
    let _ = sim.connect_power(pdu, san_sw);
    let _ = sim.connect_power(pdu, nas);
    let _ = sim.connect_power(pdu, san);
    let _ = sim.connect_power(pdu, tape);

    // Orange Optical Fiber fabric links (`fc0`..`fc2`)
    let sw_fc0 = port_id_by_name(&sim, san_sw, "fc0");
    let sw_fc1 = port_id_by_name(&sim, san_sw, "fc1");
    let sw_fc2 = port_id_by_name(&sim, san_sw, "fc2");
    let san_fc0 = port_id_by_name(&sim, san, "fc0");
    let nas_eth0 = port_id_by_name(&sim, nas, "eth0");
    let tape_eth0 = port_id_by_name(&sim, tape, "eth0");

    let _ = sim.connect_ports_with_color(san_sw, sw_fc0, san, san_fc0, CableColor::Orange);
    let _ = sim.connect_ports_with_color(san_sw, sw_fc1, nas, nas_eth0, CableColor::Orange);
    let _ = sim.connect_ports_with_color(san_sw, sw_fc2, tape, tape_eth0, CableColor::Orange);

    extract_all_as_clipboard(&sim)
}

/// 4. 8×GPU AI Cluster Pod (10U):
/// 10U Rack + Dual-Feed ATS (1U) + InfiniBand NDR Switch (2U) + 2× 4U AI Training Nodes (3U-6U, 7U-10U),
/// pre-wired with Violet DAC on `ib0` & ATS power.
fn build_ai_gpu_pod_template() -> ClipboardData {
    let mut sim = Simulation::new();
    let rack = sim.add_rack(Some("AI-GPU-POD-01".into()), Vec2::new(0.0, 0.0), 10);

    let ats = sim
        .add_device_in_rack(NodeKind::Ats, rack, 1)
        .expect("ATS fits at 1U");
    let ib_sw = sim
        .add_device_in_rack(NodeKind::InfinibandSwitch, rack, 2)
        .expect("InfiniBand Switch fits at 2U");
    let gpu1 = sim
        .add_device_in_rack(NodeKind::AiTrainingNode, rack, 3)
        .expect("AI Node 1 fits at 3U-6U");
    let gpu2 = sim
        .add_device_in_rack(NodeKind::AiTrainingNode, rack, 7)
        .expect("AI Node 2 fits at 7U-10U");

    if let Some(d) = sim.device_mut(ats) {
        d.name = "ATS-AI-1".into();
        d.hostname = "ats-ai-1".into();
        // High-density 4800W ATS capacity so 2×1400W GPU nodes + 180W IB switch never trip it
        d.power.max_watts = 4800;
    }
    if let Some(d) = sim.device_mut(ib_sw) {
        d.name = "IBSW-NDR-1".into();
        d.hostname = "ibsw-ndr-1".into();
    }
    if let Some(d) = sim.device_mut(gpu1) {
        d.name = "GPU-NODE-01".into();
        d.hostname = "gpu-node-01".into();
        if let Some(p) = d.ports.iter_mut().find(|p| p.name == "ib0") {
            p.ip = Some(Ipv4Addr::new(10, 200, 0, 11));
            p.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }
    if let Some(d) = sim.device_mut(gpu2) {
        d.name = "GPU-NODE-02".into();
        d.hostname = "gpu-node-02".into();
        if let Some(p) = d.ports.iter_mut().find(|p| p.name == "ib0") {
            p.ip = Some(Ipv4Addr::new(10, 200, 0, 12));
            p.subnet_mask = Some(Ipv4Addr::MASK_24);
        }
    }

    // Power from Dual-Feed ATS to InfiniBand NDR Switch & both 8×GPU Training Nodes
    let _ = sim.connect_power(ats, ib_sw);
    let _ = sim.connect_power(ats, gpu1);
    let _ = sim.connect_power(ats, gpu2);

    // Violet DAC Twinax RDMA fabric cables on `ib0`
    let sw_ib0 = port_id_by_name(&sim, ib_sw, "ib0");
    let sw_ib1 = port_id_by_name(&sim, ib_sw, "ib1");
    let gpu1_ib0 = port_id_by_name(&sim, gpu1, "ib0");
    let gpu2_ib0 = port_id_by_name(&sim, gpu2, "ib0");

    let _ = sim.connect_ports_with_color(ib_sw, sw_ib0, gpu1, gpu1_ib0, CableColor::Violet);
    let _ = sim.connect_ports_with_color(ib_sw, sw_ib1, gpu2, gpu2_ib0, CableColor::Violet);

    extract_all_as_clipboard(&sim)
}

/// 5. Redundant A/B Power Plant:
/// Wall Outlet (Mains) + Diesel Generator + Circuit Breaker Panel + 4U Power Rack
/// containing 1U ATS + 2U UPS, pre-wired for full A/B dual-feed failover.
fn build_redundant_power_template() -> ClipboardData {
    let mut sim = Simulation::new();

    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, -95.0));
    let generator = sim.add_device(NodeKind::DieselGenerator, Vec2::new(-320.0, 95.0));
    let breaker = sim.add_device(NodeKind::CircuitBreaker, Vec2::new(-120.0, -95.0));

    let rack = sim.add_rack(Some("PWR-RACK-01".into()), Vec2::new(150.0, 0.0), 4);
    let ats = sim
        .add_device_in_rack(NodeKind::Ats, rack, 1)
        .expect("ATS fits at 1U");
    let ups = sim
        .add_device_in_rack(NodeKind::Ups, rack, 2)
        .expect("UPS fits at 2U-3U");

    if let Some(d) = sim.device_mut(mains) {
        d.name = "MAINS-FEED-A".into();
        d.hostname = "mains-feed-a".into();
    }
    if let Some(d) = sim.device_mut(generator) {
        d.name = "GEN-STBY-B".into();
        d.hostname = "gen-stby-b".into();
    }
    if let Some(d) = sim.device_mut(breaker) {
        d.name = "BRK-PANEL-A".into();
        d.hostname = "brk-panel-a".into();
        if let Some(cb1) = d.power.circuits.iter_mut().find(|c| c.slot == 1) {
            cb1.label = "ATS-A".into();
            cb1.max_watts = 2400;
        }
    }
    if let Some(d) = sim.device_mut(ats) {
        d.name = "ATS-AB-1".into();
        d.hostname = "ats-ab-1".into();
    }
    if let Some(d) = sim.device_mut(ups) {
        d.name = "UPS-CLEAN-1".into();
        d.hostname = "ups-clean-1".into();
    }

    // Feed A (Primary): Wall Outlet -> Circuit Breaker Panel (CB-1) -> ATS
    let _ = sim.connect_power(mains, breaker);
    let _ = sim.connect_power_on_circuit(breaker, ats, Some(1));
    // Feed B (Backup): Diesel Generator -> ATS (dual-input automatic failover)
    let _ = sim.connect_power(generator, ats);
    // Protected bus: ATS -> Rack UPS (4 clean outlets ready for racks/equipment)
    let _ = sim.connect_power(ats, ups);

    extract_all_as_clipboard(&sim)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::LinkHealth;

    #[test]
    fn all_five_builtin_templates_build_paste_and_have_healthy_links() {
        let builtins = builtin_templates();
        assert_eq!(builtins.len(), 5, "expected exactly 5 built-in prefab templates");

        let expected_keys = [
            "core_rack",
            "branch_closet",
            "storage_pod",
            "ai_gpu_pod",
            "redundant_power",
        ];
        for (entry, &expected_key) in builtins.iter().zip(&expected_keys) {
            assert_eq!(entry.id, TemplateRef::Builtin(expected_key));
            assert!(!entry.is_custom);

            let clip = load_template_clipboard(&entry.id)
                .unwrap_or_else(|e| panic!("failed loading builtin '{expected_key}': {e}"));
            assert!(!clip.is_empty(), "builtin '{expected_key}' should not be empty");
            assert!(
                !clip.power_links.is_empty(),
                "builtin '{expected_key}' should include pre-wired power cords"
            );

            // Verify clean paste into a fresh simulation with zero skipped devices & all links healthy
            let mut sim = Simulation::new();
            let paste = sim.paste_clipboard(&clip, Vec2::new(100.0, 50.0), None);
            assert_eq!(paste.skipped_rack_devices, 0);
            assert_eq!(paste.racks.len(), clip.racks.len());
            assert_eq!(paste.all_nodes.len(), clip.devices.len());
            assert_eq!(paste.links.len(), clip.links.len());
            assert_eq!(paste.power_links.len(), clip.power_links.len());

            for &lid in &paste.links {
                assert_eq!(
                    sim.link_health(lid),
                    LinkHealth::Ok,
                    "link {:?} in template '{expected_key}' is not LinkHealth::Ok",
                    lid
                );
            }
            for dev in sim.devices.values() {
                assert!(
                    !dev.power.tripped,
                    "device {} in template '{expected_key}' tripped its breaker",
                    dev.name
                );
            }
        }
    }

    #[test]
    fn custom_template_save_list_load_delete_roundtrip() {
        let unique = format!(
            "packet_forge_tpl_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let temp_dir = std::env::temp_dir().join(unique);
        let clip = load_template_clipboard(&TemplateRef::Builtin("core_rack")).unwrap();

        let saved_path =
            save_custom_template_in_dir(&temp_dir, "My Core / Pod: v1", &clip).unwrap();
        assert!(saved_path.exists());
        assert_eq!(
            saved_path.file_name().and_then(|n| n.to_str()),
            Some("My Core - Pod- v1.json")
        );

        let listed = list_custom_templates_in_dir(&temp_dir);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].is_custom);
        assert_eq!(listed[0].id, TemplateRef::Custom(saved_path.clone()));

        let loaded = load_template_clipboard(&listed[0].id).unwrap();
        assert_eq!(loaded.racks.len(), clip.racks.len());
        assert_eq!(loaded.devices.len(), clip.devices.len());
        assert_eq!(loaded.links.len(), clip.links.len());
        assert_eq!(loaded.power_links.len(), clip.power_links.len());

        delete_custom_template(&saved_path).unwrap();
        assert!(!saved_path.exists());
        assert!(list_custom_templates_in_dir(&temp_dir).is_empty());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn redundant_power_template_fails_over_cleanly_to_generator() {
        let clip = load_template_clipboard(&TemplateRef::Builtin("redundant_power")).unwrap();
        let mut sim = Simulation::new();
        sim.paste_clipboard(&clip, Vec2::new(0.0, 0.0), None);

        let ups_id = sim
            .devices
            .values()
            .find(|d| d.kind == NodeKind::Ups)
            .unwrap()
            .id;
        let mains_id = sim
            .devices
            .values()
            .find(|d| d.kind == NodeKind::PowerSource)
            .unwrap()
            .id;
        assert!(sim.devices[&ups_id].is_powered());
        assert!(!sim.devices[&ups_id].power.on_battery);

        // Cut utility mains -> ATS should automatically fail over to Diesel Generator!
        sim.device_mut(mains_id).unwrap().power.power_switch = false;
        sim.recompute_power_grid(false);
        assert!(sim.devices[&ups_id].is_powered());
        assert!(!sim.devices[&ups_id].power.on_battery);
    }
}
