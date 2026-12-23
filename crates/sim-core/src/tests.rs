use crate::cli::execute_command;
use crate::device::NodeKind;
use crate::engine::Simulation;
use crate::events::SimAction;
use crate::tables::{FirewallAction, FirewallProtocol, FirewallRule, RouteEntry};
use crate::types::{Ipv4Addr, Vec2};

#[test]
fn test_subnet_bitwise_matching() {
    let ip_a = Ipv4Addr::new(192, 168, 1, 10);
    let ip_b = Ipv4Addr::new(192, 168, 1, 250);
    let ip_c = Ipv4Addr::new(192, 168, 2, 10);
    let mask_24 = Ipv4Addr::MASK_24;
    let mask_16 = Ipv4Addr::MASK_16;

    assert!(ip_a.in_same_subnet(ip_b, mask_24));
    assert!(!ip_a.in_same_subnet(ip_c, mask_24));
    assert!(ip_a.in_same_subnet(ip_c, mask_16));
    assert_eq!(ip_a.network_addr(mask_24), Ipv4Addr::new(192, 168, 1, 0));
    assert_eq!(mask_24.mask_prefix_len(), 24);
    assert!(mask_24.is_valid_subnet_mask());
    assert!(!Ipv4Addr::new(255, 0, 255, 0).is_valid_subnet_mask());
}

#[test]
fn test_switch_mac_learning_and_same_subnet_arp_ping() {
    let mut sim = Simulation::with_starter_topology();
    let pc1 = sim
        .devices
        .values()
        .find(|d| d.name == "PC-1")
        .unwrap()
        .id;
    let pc2 = sim
        .devices
        .values()
        .find(|d| d.name == "PC-2")
        .unwrap()
        .id;
    let sw1 = sim
        .devices
        .values()
        .find(|d| d.name == "SW-1")
        .unwrap()
        .id;

    // Ping PC-2 (192.168.1.11) from PC-1 (192.168.1.10) on the same subnet
    sim.send_ping_between_nodes(pc1, pc2).unwrap();
    sim.step_n(120);

    // Switch must have learned both PC-1 and PC-2 MACs
    let pc1_mac = sim.device(pc1).unwrap().ports[0].mac;
    let pc2_mac = sim.device(pc2).unwrap().ports[0].mac;
    let sw = sim.device(sw1).unwrap();
    assert!(sw.mac_table.lookup(pc1_mac).is_some());
    assert!(sw.mac_table.lookup(pc2_mac).is_some());

    // PC-1 must have resolved PC-2 via ARP
    assert_eq!(
        sim.device(pc1)
            .unwrap()
            .arp_cache
            .lookup(Ipv4Addr::new(192, 168, 1, 11), sim.current_tick),
        Some(pc2_mac)
    );

    // PC-1 must have received the ICMP Echo Reply
    let reply_delivered = sim.events.iter().any(|e| {
        e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    });
    assert!(reply_delivered, "Expected ICMP Echo Reply delivered to PC-1");
}

#[test]
fn test_end_to_end_cross_subnet_ping_starter_topology() {
    let mut sim = Simulation::with_starter_topology();
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let web = sim
        .devices
        .values()
        .find(|d| d.name == "WEB-SRV")
        .unwrap()
        .id;
    let rtr = sim
        .devices
        .values()
        .find(|d| d.name == "RTR-1")
        .unwrap()
        .id;

    sim.send_ping_between_nodes(pc1, web).unwrap();
    // Run enough ticks for ARP on Subnet A, routing, ARP on Subnet B, Echo Request, and Echo Reply
    sim.step_n(220);

    // Verify router cached both PC-1 and WEB-SRV MACs
    assert!(sim
        .device(rtr)
        .unwrap()
        .arp_cache
        .lookup(Ipv4Addr::new(192, 168, 1, 10), sim.current_tick)
        .is_some());
    assert!(sim
        .device(rtr)
        .unwrap()
        .arp_cache
        .lookup(Ipv4Addr::new(10, 0, 0, 10), sim.current_tick)
        .is_some());

    // Verify Echo Request reached WEB-SRV and Echo Reply returned to PC-1
    assert!(sim.events.iter().any(|e| {
        e.node_id == web && e.protocol == "ICMP-REQ" && e.action == SimAction::Delivered
    }));
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    }));
}

#[test]
fn test_arp_timeout_when_host_missing() {
    let mut sim = Simulation::with_starter_topology();
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;

    // Ping an unassigned IP on the local subnet
    sim.send_ping(pc1, Ipv4Addr::new(192, 168, 1, 99)).unwrap();
    sim.step_n(120);

    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == pc1 && e.action == SimAction::TimedOut),
        "Expected ARP timeout event for non-existent local host"
    );
}

#[test]
fn test_firewall_blocks_icmp_with_explicit_log() {
    let mut sim = Simulation::new();
    let pc = sim.add_device(NodeKind::Pc, Vec2::new(0.0, 0.0));
    let fw = sim.add_device(NodeKind::Firewall, Vec2::new(100.0, 0.0));
    let srv = sim.add_device(NodeKind::Server, Vec2::new(200.0, 0.0));
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(0.0, 100.0));
    sim.connect_power(mains, pc).unwrap();
    sim.connect_power(mains, fw).unwrap();
    sim.connect_power(mains, srv).unwrap();

    sim.device_mut(pc).unwrap().ports[0].ip = Some(Ipv4Addr::new(192, 168, 1, 10));
    sim.device_mut(pc).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(pc).unwrap().default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));

    {
        let f = sim.device_mut(fw).unwrap();
        f.ports[0].ip = Some(Ipv4Addr::new(192, 168, 1, 1));
        f.ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
        f.ports[1].ip = Some(Ipv4Addr::new(10, 0, 0, 1));
        f.ports[1].subnet_mask = Some(Ipv4Addr::MASK_24);
        f.firewall.rules.push(FirewallRule {
            id: 1,
            enabled: true,
            action: FirewallAction::Deny,
            src_ip: Some(Ipv4Addr::new(192, 168, 1, 0)),
            src_mask: Some(Ipv4Addr::MASK_24),
            dst_ip: Some(Ipv4Addr::new(10, 0, 0, 10)),
            dst_mask: Some(Ipv4Addr::BROADCAST),
            protocol: FirewallProtocol::Icmp,
            description: "Block LAN ping to server".into(),
        });
    }

    sim.device_mut(srv).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 0, 0, 10));
    sim.device_mut(srv).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(srv).unwrap().default_gateway = Some(Ipv4Addr::new(10, 0, 0, 1));

    let pc_p0 = sim.device(pc).unwrap().ports[0].id;
    let fw_p0 = sim.device(fw).unwrap().ports[0].id;
    let fw_p1 = sim.device(fw).unwrap().ports[1].id;
    let srv_p0 = sim.device(srv).unwrap().ports[0].id;

    sim.connect_ports(pc, pc_p0, fw, fw_p0).unwrap();
    sim.connect_ports(fw, fw_p1, srv, srv_p0).unwrap();

    sim.send_ping(pc, Ipv4Addr::new(10, 0, 0, 10)).unwrap();
    sim.step_n(120);

    assert!(sim
        .events
        .iter()
        .any(|e| e.node_id == fw && e.action == SimAction::Blocked));
    assert!(!sim
        .events
        .iter()
        .any(|e| e.node_id == srv && e.action == SimAction::Delivered));
}

#[test]
fn test_traceroute_and_ttl_expiry() {
    let mut sim = Simulation::with_starter_topology();
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let rtr = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;

    execute_command(&mut sim, pc1, "traceroute 10.0.0.10");
    sim.step_n(260);

    // Hop 1 should hit TTL expired on RTR-1
    assert!(sim.events.iter().any(|e| {
        e.node_id == rtr && e.action == SimAction::Dropped && e.reason.contains("TTL expired")
    }));
    // Terminal on PC-1 should record both router hop and destination reached
    let term = sim.device(pc1).unwrap().terminal_lines.join("\n");
    assert!(term.contains("192.168.1.1"), "Expected hop 1 in terminal:\n{term}");
    assert!(term.contains("10.0.0.10"), "Expected destination in terminal:\n{term}");
}

#[test]
fn test_static_routing_and_json_roundtrip() {
    let mut sim = Simulation::with_starter_topology();
    let rtr = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    sim.device_mut(rtr).unwrap().routing_table.add_route(RouteEntry {
        destination: Ipv4Addr::new(172, 16, 0, 0),
        mask: Ipv4Addr::MASK_16,
        next_hop: Some(Ipv4Addr::new(10, 0, 0, 2)),
        out_port: None,
        metric: 10,
    });

    // Add custom cable waypoint and verify JSON persistence
    let first_link_id = *sim.links.keys().next().unwrap();
    sim.links
        .get_mut(&first_link_id)
        .unwrap()
        .waypoints
        .push(Vec2::new(-50.0, 140.0));

    let json = sim.export_json("Test Topology").unwrap();
    let mut restored = Simulation::new();
    restored.import_json(&json).unwrap();

    assert_eq!(restored.racks.len(), sim.racks.len());
    assert_eq!(restored.devices.len(), sim.devices.len());
    assert_eq!(restored.links.len(), sim.links.len());
    assert_eq!(restored.links[&first_link_id].waypoints.len(), 1);
    assert_eq!(
        restored.links[&first_link_id].waypoints[0],
        Vec2::new(-50.0, 140.0)
    );
    let restored_rtr = restored.devices.values().find(|d| d.name == "RTR-1").unwrap();
    assert_eq!(restored_rtr.routing_table.routes.len(), 1);
    assert!(restored_rtr.rack_mount.is_some());
}

#[test]
fn test_rack_slot_mounting_and_overlap_checks() {
    let mut sim = Simulation::new();
    let rack = sim.add_rack(Some("TEST-RACK".into()), Vec2::new(0.0, 0.0), 4);

    // 1U switch at 1U succeeds
    let sw = sim.add_device_in_rack(NodeKind::Switch, rack, 1).unwrap();
    // Overlapping 1U router at 1U fails
    assert!(sim.add_device_in_rack(NodeKind::Router, rack, 1).is_err());
    // 2U NAS at 2U (occupies 2U-3U) succeeds
    let nas = sim.add_device_in_rack(NodeKind::Nas, rack, 2).unwrap();
    // Overlapping at 3U fails
    assert!(sim.add_device_in_rack(NodeKind::Firewall, rack, 3).is_err());
    // 2U Database server at 4U (would need 4U-5U > 4U) fails
    assert!(sim
        .add_server_in_rack(crate::ServerRole::Database, rack, 4)
        .is_err());
    // 1U Web server at 4U succeeds!
    let _web = sim
        .add_server_in_rack(crate::ServerRole::Web, rack, 4)
        .unwrap();
    // Non-rack-mountable PC rejected from rack
    assert!(sim.add_device_in_rack(NodeKind::Pc, rack, 1).is_err());

    assert_eq!(sim.lowest_occupied_u(rack), 4);
    assert!(sim.first_available_slot(rack, 1).is_none());

    // Moving 2U NAS up to 1U-2U works after removing switch
    sim.remove_device(sw);
    assert_eq!(sim.first_available_slot(rack, 1), Some(1));
    sim.move_device_to_rack_slot(nas, rack, 1).unwrap();
    assert_eq!(sim.device(nas).unwrap().rack_mount.unwrap().slot_u, 1);

    // 1U Object Storage fits into the remaining 3U slot and gets default storage config
    let obj = sim
        .add_device_in_rack(NodeKind::ObjectStorage, rack, 3)
        .unwrap();
    assert!(sim.device(obj).unwrap().nas_config.is_some());
    assert!(sim.device(obj).unwrap().kind.is_storage());
}

#[test]
fn test_power_grid_ups_battery_failover_and_overload_breaker() {
    let mut sim = Simulation::with_starter_topology();
    let mains = sim
        .devices
        .values()
        .find(|d| d.kind == NodeKind::PowerSource)
        .unwrap()
        .id;
    let ups = sim
        .devices
        .values()
        .find(|d| d.kind == NodeKind::Ups)
        .unwrap()
        .id;
    let pdu = sim
        .devices
        .values()
        .find(|d| d.kind == NodeKind::Pdu)
        .unwrap()
        .id;
    let web = sim
        .devices
        .values()
        .find(|d| d.name == "WEB-SRV")
        .unwrap()
        .id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;

    // Everything starts powered with real wattage summed up through PDU -> UPS -> MAINS
    assert!(sim.device(web).unwrap().is_powered());
    assert!(sim.device(pdu).unwrap().power.current_load_watts > 200);
    assert!(!sim.device(ups).unwrap().power.on_battery);

    // Cut Wall Mains breaker: PC-1 loses power, but UPS switches to battery & keeps WEB-SRV alive!
    sim.device_mut(mains).unwrap().power.power_switch = false;
    sim.step_n(5);
    assert!(!sim.device(pc1).unwrap().is_powered());
    assert!(sim.device(ups).unwrap().power.on_battery);
    assert!(sim.device(ups).unwrap().power.battery_pct < 100.0);
    assert!(sim.device(web).unwrap().is_powered());

    // Unpowered PC-1 cannot send pings
    assert!(sim.send_ping(pc1, Ipv4Addr::new(10, 0, 0, 10)).is_err());

    // Lower PDU max_watts below its active load -> breaker trips & drops WEB-SRV!
    sim.device_mut(pdu).unwrap().power.max_watts = 100;
    sim.step();
    assert!(sim.device(pdu).unwrap().power.tripped);
    assert!(!sim.device(web).unwrap().is_powered());
}

#[test]
fn test_snapshot_undo_redo_and_topology_eq() {
    let mut sim = Simulation::with_starter_topology();
    let snap0 = sim.snapshot();

    // Stepping simulation runtime ticks does not change structural topology equality
    sim.step_n(4);
    assert!(snap0.topology_eq(&sim.snapshot()));

    // Adding a device changes structural topology
    let pc = sim.add_device(NodeKind::Pc, Vec2::new(100.0, 200.0));
    let snap1 = sim.snapshot();
    assert!(!snap0.topology_eq(&snap1));
    assert!(sim.device(pc).is_some());

    // Restoring snap0 removes the newly added PC
    sim.restore_snapshot(&snap0);
    assert!(sim.device(pc).is_none());
    assert!(snap0.topology_eq(&sim.snapshot()));

    // Restoring snap1 brings it back (Redo)
    sim.restore_snapshot(&snap1);
    assert!(sim.device(pc).is_some());
    assert!(snap1.topology_eq(&sim.snapshot()));
}

#[test]
fn test_clipboard_copy_paste_rack_and_internal_cables() {
    let mut sim = Simulation::with_starter_topology();
    let orig_rack_id = *sim.racks.keys().next().unwrap();
    let orig_rack_count = sim.racks.len();
    let orig_dev_count = sim.devices.len();
    let orig_link_count = sim.links.len();
    let orig_plink_count = sim.power_links.len();

    // Copy the entire starter rack (6 mounted devices + intra-rack patch cables & power cords)
    let clip = sim.copy_selection(&[orig_rack_id], &[]);
    assert_eq!(clip.racks.len(), 1);
    assert_eq!(clip.devices.len(), 6);
    assert!(!clip.links.is_empty());
    assert!(!clip.power_links.is_empty());

    let pasted = sim.paste_clipboard(&clip, Vec2::new(420.0, 0.0), None);
    assert_eq!(pasted.racks.len(), 1);
    assert_eq!(pasted.all_nodes.len(), 6);
    assert_eq!(pasted.skipped_rack_devices, 0);
    assert_eq!(sim.racks.len(), orig_rack_count + 1);
    assert_eq!(sim.devices.len(), orig_dev_count + 6);
    assert_eq!(sim.links.len(), orig_link_count + clip.links.len());
    assert_eq!(
        sim.power_links.len(),
        orig_plink_count + clip.power_links.len()
    );

    // Verify new rack has unique name & shifted position, and all pasted MACs are unique
    let new_rack = sim.rack(pasted.racks[0]).unwrap();
    assert_eq!(new_rack.name, "CORE-RACK-02");
    assert!((new_rack.position.x - (115.0 + 420.0)).abs() < 0.01);

    let mut all_macs = std::collections::BTreeSet::new();
    for dev in sim.devices.values() {
        for p in &dev.ports {
            assert!(all_macs.insert(p.mac), "Duplicate MAC address after paste!");
        }
    }

    // Copy a single rack-mounted switch and paste it into an open slot in the starter rack
    let sw_id = sim
        .devices
        .values()
        .find(|d| d.name == "SW-1")
        .unwrap()
        .id;
    let sw_clip = sim.copy_selection(&[], &[sw_id]);
    let sw_pasted = sim.paste_clipboard(&sw_clip, Vec2::new(0.0, 0.0), Some(orig_rack_id));
    assert_eq!(sw_pasted.top_level_nodes.len(), 1);
    assert_eq!(sw_pasted.skipped_rack_devices, 0);
    let new_sw = sim.device(sw_pasted.top_level_nodes[0]).unwrap();
    assert_eq!(new_sw.rack_mount.unwrap().rack_id, orig_rack_id);
    assert_ne!(new_sw.name, "SW-1");

    // Copy the rack WITHOUT cables (Ctrl+Shift+C): rack & 6 mounted devices copy cleanly with 0 links/power cords
    let no_cables = sim.copy_selection_options(&[orig_rack_id], &[], false);
    assert_eq!(no_cables.racks.len(), 1);
    assert_eq!(no_cables.devices.len(), 7); // 6 original + pasted switch
    assert!(no_cables.links.is_empty());
    assert!(no_cables.power_links.is_empty());
    let pasted_bare = sim.paste_clipboard(&no_cables, Vec2::new(840.0, 0.0), None);
    assert_eq!(pasted_bare.racks.len(), 1);
    assert_eq!(pasted_bare.all_nodes.len(), 7);
    assert!(pasted_bare.links.is_empty());
    assert!(pasted_bare.power_links.is_empty());
}

#[test]
fn test_poe_switch_injector_budget_and_ping() {
    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-300.0, 0.0));
    let rack = sim.add_rack(Some("POE-RACK".into()), Vec2::new(0.0, 0.0), 4);
    let poe_sw = sim.add_device_in_rack(NodeKind::PoeSwitch, rack, 1).unwrap();
    let plain_sw = sim.add_device_in_rack(NodeKind::Switch, rack, 2).unwrap();
    let inj = sim.add_device(NodeKind::PoeInjector, Vec2::new(260.0, 0.0));

    let cam = sim.add_device(NodeKind::IpCamera, Vec2::new(-120.0, 180.0));
    let ap = sim.add_device(NodeKind::WifiAp, Vec2::new(60.0, 180.0));
    let ptz = sim.add_device(NodeKind::PtzCamera, Vec2::new(260.0, 180.0));

    // Power AC infrastructure
    sim.connect_power(mains, poe_sw).unwrap();
    sim.connect_power(mains, plain_sw).unwrap();
    sim.connect_power(mains, inj).unwrap();

    // PoE PD cannot take a direct AC cord
    assert!(sim.connect_power(mains, cam).is_err());

    // Plugging IP Camera into a non-PoE Switch leaves it unpowered
    let plain_p0 = sim.device(plain_sw).unwrap().ports[0].id;
    let cam_eth0 = sim.device(cam).unwrap().ports[0].id;
    let non_poe_link = sim.connect_ports(plain_sw, plain_p0, cam, cam_eth0).unwrap();
    assert!(!sim.device(cam).unwrap().is_powered());
    sim.disconnect_link(non_poe_link);

    // Plug IP Camera (12W) and Wi-Fi AP (15W) into PoE+ Switch -> both power up over Ethernet!
    let poe_p0 = sim.device(poe_sw).unwrap().ports[0].id;
    let poe_p1 = sim.device(poe_sw).unwrap().ports[1].id;
    let ap_eth0 = sim.device(ap).unwrap().ports[0].id;
    let cam_link = sim.connect_ports(poe_sw, poe_p0, cam, cam_eth0).unwrap();
    let _ap_link = sim.connect_ports(poe_sw, poe_p1, ap, ap_eth0).unwrap();

    assert!(sim.device(cam).unwrap().is_powered());
    assert!(sim.device(cam).unwrap().power.powered_via_poe);
    assert!(sim.device(ap).unwrap().is_powered());
    assert_eq!(sim.device(poe_sw).unwrap().power.poe_load_watts, 27); // 12W + 15W
    assert_eq!(sim.device(poe_sw).unwrap().power.current_load_watts, 82); // 55W own + 27W PoE
    assert_eq!(sim.link_poe_watts(cam_link), Some((poe_sw, cam, 12)));

    // Lower PoE Switch budget to 15W -> first port (12W cam) stays on, second port (15W AP) exceeds budget!
    sim.device_mut(poe_sw).unwrap().power.poe_budget_watts = 15;
    sim.recompute_power_grid(false);
    assert!(sim.device(cam).unwrap().is_powered());
    assert!(!sim.device(ap).unwrap().is_powered());

    // Restore budget and verify PoE++ Injector feeds a 45W PTZ Dome Camera via its poe0 port
    sim.device_mut(poe_sw).unwrap().power.poe_budget_watts = 180;
    sim.recompute_power_grid(false);
    let poe_p2 = sim.device(poe_sw).unwrap().ports[2].id;
    let inj_data = sim.device(inj).unwrap().port_by_name("data0").unwrap().id;
    let inj_poe = sim.device(inj).unwrap().port_by_name("poe0").unwrap().id;
    let ptz_eth0 = sim.device(ptz).unwrap().ports[0].id;
    sim.connect_ports(poe_sw, poe_p2, inj, inj_data).unwrap();
    sim.connect_ports(inj, inj_poe, ptz, ptz_eth0).unwrap();
    assert!(sim.device(ptz).unwrap().is_powered());
    assert_eq!(sim.device(inj).unwrap().power.poe_load_watts, 45);

    // Assign IPs and ping from IP Camera -> PTZ Dome Camera through PoE+ Switch -> PoE++ Injector!
    sim.device_mut(cam).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 10, 0, 10));
    sim.device_mut(cam).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(ptz).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 10, 0, 20));
    sim.device_mut(ptz).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.send_ping(cam, Ipv4Addr::new(10, 10, 0, 20)).unwrap();
    sim.step_n(200);
    assert!(sim.events.iter().any(|e| {
        e.node_id == cam
            && e.action == SimAction::Delivered
            && e.protocol == "ICMP-REP"
            && e.reason.contains("Echo Reply")
    }));

    // Verify full Save/Load JSON round-trip preserves PoE switch budget, power links, and PoE state
    let json = sim.export_json("poe-lab").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&format!("\u{feff}{json}")).unwrap();
    assert_eq!(reloaded.racks.len(), sim.racks.len());
    assert_eq!(reloaded.devices.len(), sim.devices.len());
    assert_eq!(reloaded.links.len(), sim.links.len());
    assert_eq!(reloaded.power_links.len(), sim.power_links.len());
    assert!(reloaded.device(cam).unwrap().is_powered());
    assert!(reloaded.device(ptz).unwrap().is_powered());
    assert_eq!(reloaded.device(poe_sw).unwrap().power.poe_budget_watts, 180);

    // Verify 2U 24-port high-capacity switches (standard & PoE++)
    let r2 = sim.add_rack(Some("CORE-SW-RACK".into()), Vec2::new(400.0, 0.0), 6);
    let csw = sim.add_device_in_rack(NodeKind::CoreSwitch, r2, 1).unwrap();
    let poe24 = sim.add_device_in_rack(NodeKind::PoeCoreSwitch, r2, 3).unwrap();
    assert_eq!(sim.device(csw).unwrap().ports.len(), 24);
    assert_eq!(sim.device(csw).unwrap().rack_units(), Some(2));
    assert_eq!(sim.device(poe24).unwrap().ports.len(), 24);
    assert_eq!(sim.device(poe24).unwrap().power.poe_budget_watts, 740);
}

#[test]
fn test_endpoint_variants_power_ping_and_json_roundtrip() {
    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-200.0, 0.0));
    let rack = sim.add_rack(Some("EDGE-RACK".into()), Vec2::new(0.0, 0.0), 6);
    let pdu = sim.add_device_in_rack(NodeKind::Pdu, rack, 1).unwrap();
    let sw = sim.add_device_in_rack(NodeKind::Switch, rack, 2).unwrap();
    sim.connect_power(mains, pdu).unwrap();
    sim.connect_power(pdu, sw).unwrap();

    // Verify all 12 new endpoint variants spawn as floor end-devices with expected ports & wattage
    let kinds = [
        (NodeKind::Workstation, 2usize, 350u32),
        (NodeKind::ThinClient, 1, 20),
        (NodeKind::Smartphone, 1, 5),
        (NodeKind::Tablet, 1, 12),
        (NodeKind::SingleBoardPc, 1, 10),
        (NodeKind::NetworkPrinter, 1, 120),
        (NodeKind::PosTerminal, 2, 45),
        (NodeKind::SmartTv, 1, 110),
        (NodeKind::GameConsole, 1, 180),
        (NodeKind::Kiosk, 1, 85),
        (NodeKind::IndustrialPlc, 2, 35),
        (NodeKind::EdgeNode, 2, 90),
    ];
    let mut ids = Vec::new();
    for (idx, (kind, expected_ports, expected_watts)) in kinds.iter().enumerate() {
        assert!(kind.is_end_device());
        assert!(!kind.is_rack_mountable());
        let id = sim.add_device(*kind, Vec2::new(200.0, idx as f32 * 100.0));
        let dev = sim.device(id).unwrap();
        assert_eq!(dev.ports.len(), *expected_ports);
        assert_eq!(dev.power_draw_watts(), *expected_watts);
        ids.push(id);
    }

    // Power & wire Pro Workstation <-> Switch <-> Industrial PLC and verify live ICMP ping
    let ws = ids[0];
    let plc = ids[10];
    sim.connect_power(pdu, ws).unwrap();
    sim.connect_power(pdu, plc).unwrap();
    let ws_p0 = sim.device(ws).unwrap().ports[0].id;
    let plc_p0 = sim.device(plc).unwrap().ports[0].id;
    let sw_p0 = sim.device(sw).unwrap().ports[0].id;
    let sw_p1 = sim.device(sw).unwrap().ports[1].id;
    sim.connect_ports(ws, ws_p0, sw, sw_p0).unwrap();
    sim.connect_ports(plc, plc_p0, sw, sw_p1).unwrap();
    sim.device_mut(ws).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 20, 0, 10));
    sim.device_mut(ws).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(plc).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 20, 0, 20));
    sim.device_mut(plc).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.send_ping(ws, Ipv4Addr::new(10, 20, 0, 20)).unwrap();
    sim.step_n(200);
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == ws && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered),
        "Expected ICMP-REP delivered between Workstation and IndustrialPlc"
    );

    // JSON round-trip preserves all new endpoint variants
    let json = sim.export_json("endpoints-showcase").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&json).unwrap();
    assert_eq!(reloaded.devices.len(), sim.devices.len());
    assert_eq!(reloaded.device(ws).unwrap().kind, NodeKind::Workstation);
    assert_eq!(reloaded.device(plc).unwrap().kind, NodeKind::IndustrialPlc);
}

#[test]
fn test_wire_types_latency_poe_reach_media_and_congestion() {
    use crate::{CableColor, LinkHealth};
    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-300.0, 0.0));
    let rack = sim.add_rack(Some("WIRE-LAB".into()), Vec2::new(0.0, 0.0), 8);
    let pdu = sim.add_device_in_rack(NodeKind::Pdu, rack, 1).unwrap();
    let poe_sw = sim.add_device_in_rack(NodeKind::PoeSwitch, rack, 2).unwrap();
    let san = sim.add_device_in_rack(NodeKind::San, rack, 3).unwrap();
    let cam = sim.add_device(NodeKind::IpCamera, Vec2::new(220.0, -80.0));
    let ptz = sim.add_device(NodeKind::PtzCamera, Vec2::new(220.0, 80.0));
    let pc = sim.add_device(NodeKind::Pc, Vec2::new(220.0, 180.0));

    sim.connect_power(mains, pdu).unwrap();
    sim.connect_power(pdu, poe_sw).unwrap();
    sim.connect_power(pdu, san).unwrap();
    sim.connect_power(pdu, pc).unwrap();

    // 1. PoE cable physics: Fiber (0W) blocks PoE, Cat5e (15W) powers 12W Cam but blocks 45W PTZ, Cat6A (90W) powers PTZ
    let sw_p0 = sim.device(poe_sw).unwrap().ports[0].id;
    let sw_p1 = sim.device(poe_sw).unwrap().ports[1].id;
    let sw_p2 = sim.device(poe_sw).unwrap().ports[2].id;
    let sw_p3 = sim.device(poe_sw).unwrap().ports[3].id;
    let cam_p0 = sim.device(cam).unwrap().ports[0].id;
    let ptz_p0 = sim.device(ptz).unwrap().ports[0].id;
    let pc_p0 = sim.device(pc).unwrap().ports[0].id;
    let san_fc0 = sim.device(san).unwrap().port_by_name("fc0").unwrap().id;

    let cam_link = sim
        .connect_ports_with_color(poe_sw, sw_p0, cam, cam_p0, CableColor::Orange)
        .unwrap();
    assert_eq!(sim.links[&cam_link].latency_ticks, 3);
    assert!(!sim.device(cam).unwrap().is_powered());
    assert!(sim.link_poe_issue(cam_link).is_some());

    // Switch camera link to Cat5e Mgmt (15W max) -> 12W IP Camera powers up!
    sim.set_link_color(cam_link, CableColor::Green);
    assert_eq!(sim.links[&cam_link].latency_ticks, 18);
    assert!(sim.device(cam).unwrap().is_powered());
    assert!(sim.link_poe_issue(cam_link).is_none());

    // Wire 45W PTZ camera with Cat5e Mgmt (15W max) -> blocked until upgraded to Cat6A (90W)!
    let ptz_link = sim
        .connect_ports_with_color(poe_sw, sw_p1, ptz, ptz_p0, CableColor::Green)
        .unwrap();
    assert!(!sim.device(ptz).unwrap().is_powered());
    assert!(sim.link_poe_issue(ptz_link).is_some());
    sim.set_link_color(ptz_link, CableColor::Yellow);
    assert_eq!(sim.links[&ptz_link].latency_ticks, 7);
    assert!(sim.device(ptz).unwrap().is_powered());

    // 2. Optical media matching: SAN fc0 rejects Cat6 copper, succeeds with Orange Fiber
    let fc_link = sim
        .connect_ports_with_color(poe_sw, sw_p2, san, san_fc0, CableColor::Cyan)
        .unwrap();
    assert!(matches!(
        sim.link_health(fc_link),
        LinkHealth::MediaMismatch { .. }
    ));
    sim.set_link_color(fc_link, CableColor::Orange);
    assert_eq!(sim.link_health(fc_link), LinkHealth::Ok);

    // 3. Distance / max reach attenuation: 25G DAC (5m / 550px) works close, fails at 900px, Fiber works at 900px
    let pc_link = sim
        .connect_ports_with_color(poe_sw, sw_p3, pc, pc_p0, CableColor::Violet)
        .unwrap();
    assert_eq!(sim.links[&pc_link].latency_ticks, 4);
    assert_eq!(sim.link_health(pc_link), LinkHealth::Ok);

    sim.device_mut(pc).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 50, 0, 10));
    sim.device_mut(pc).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(ptz).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 50, 0, 20));
    sim.device_mut(ptz).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);

    // Stretch PC far away (900px > 550px DAC limit) -> signal lost & ping fails!
    sim.device_mut(pc).unwrap().position = Vec2::new(900.0, 180.0);
    assert!(matches!(
        sim.link_health(pc_link),
        LinkHealth::ExceedsMaxReach { .. }
    ));
    assert!(sim.send_ping(pc, Ipv4Addr::new(10, 50, 0, 20)).is_err());

    // Switch long run to Orange Fiber (unlimited reach) -> ping delivers!
    sim.set_link_color(pc_link, CableColor::Orange);
    assert_eq!(sim.link_health(pc_link), LinkHealth::Ok);
    sim.send_ping(pc, Ipv4Addr::new(10, 50, 0, 20)).unwrap();
    sim.step_n(80);
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    }));

    // 4. Congestion limit on 100 Mbps Green Cat5e Mgmt (max 2 frames in flight per direction)
    sim.set_link_color(pc_link, CableColor::Green);
    // Bring PC within 100m copper limit so reach is OK and ARP is already cached
    sim.device_mut(pc).unwrap().position = Vec2::new(300.0, 180.0);
    assert!(sim.send_ping(pc, Ipv4Addr::new(10, 50, 0, 20)).is_ok());
    assert!(sim.send_ping(pc, Ipv4Addr::new(10, 50, 0, 20)).is_ok());
    // 3rd simultaneous frame on 100M link hits congestion cap!
    let congested = sim.send_ping(pc, Ipv4Addr::new(10, 50, 0, 20));
    assert!(congested.is_err());
    assert!(congested.unwrap_err().contains("congested"));
}

#[test]
fn test_28_new_hardware_variants_specs_4u_rack_and_json_roundtrip() {
    let mut sim = Simulation::new();
    let rack_4u = sim.add_rack(Some("CORE-8U".into()), Vec2::new(0.0, 0.0), 8);

    // Verify all 28 new variants have exact expected U-height, port count, and wattage
    let specs: [(NodeKind, Option<u8>, usize, u32); 28] = [
        (NodeKind::PatchPanel, Some(1), 12, 0),
        (NodeKind::BlankingPanel, Some(1), 0, 0),
        (NodeKind::CableManager, Some(1), 0, 0),
        (NodeKind::AggregationSwitch, Some(1), 12, 110),
        (NodeKind::ModularCoreSwitch, Some(4), 24, 420),
        (NodeKind::SanSwitch, Some(1), 8, 85),
        (NodeKind::MediaConverter, None, 2, 8),
        (NodeKind::TerminalServer, Some(1), 7, 30),
        (NodeKind::KvmSwitch, Some(1), 5, 25),
        (NodeKind::LoadBalancer, Some(1), 4, 95),
        (NodeKind::Nvr, Some(2), 4, 130),
        (NodeKind::WlanController, Some(1), 3, 70),
        (NodeKind::ConferencePhone, None, 1, 12),
        (NodeKind::VoipPbx, Some(1), 4, 55),
        (NodeKind::CableModem, None, 2, 15),
        (NodeKind::CmtsDslam, Some(2), 7, 220),
        (NodeKind::CellularModem, None, 2, 18),
        (NodeKind::SatelliteTerminal, None, 2, 75),
        (NodeKind::LoraGateway, None, 2, 14),
        (NodeKind::CircuitBreaker, None, 0, 0),
        (NodeKind::Ats, Some(1), 1, 10),
        (NodeKind::DieselGenerator, None, 1, 0),
        (NodeKind::CoolingUnit, None, 1, 650),
        (NodeKind::EnvSensorBar, Some(1), 1, 10),
        (NodeKind::AiTrainingNode, Some(4), 4, 1400),
        (NodeKind::Hsm, Some(1), 2, 65),
        (NodeKind::DdosWaf, Some(2), 3, 190),
        (NodeKind::PtpClock, Some(1), 3, 35),
    ];

    let mut spawned = Vec::new();
    for (idx, (kind, expected_u, expected_ports, expected_watts)) in specs.iter().enumerate() {
        assert_eq!(kind.rack_units(), *expected_u, "U-height mismatch for {kind:?}");
        let id = sim.add_device(*kind, Vec2::new(300.0 + (idx % 7) as f32 * 90.0, (idx / 7) as f32 * 90.0));
        let dev = sim.device(id).unwrap();
        assert_eq!(dev.ports.len(), *expected_ports, "Port count mismatch for {kind:?}");
        assert_eq!(dev.power_draw_watts(), *expected_watts, "Watts mismatch for {kind:?}");
        spawned.push((id, *kind));
    }

    // Verify passive hardware starts powered with 0W and rejects power cords
    for &kind in &[NodeKind::PatchPanel, NodeKind::BlankingPanel, NodeKind::CableManager] {
        assert!(kind.is_passive());
        assert!(!kind.requires_power_input());
        let id = spawned.iter().find(|(_, k)| *k == kind).unwrap().0;
        assert!(sim.device(id).unwrap().is_powered());
    }

    // Verify NVR storage config (RAID 5, 64 TB, 8 bays)
    let nvr_id = spawned.iter().find(|(_, k)| *k == NodeKind::Nvr).unwrap().0;
    let nvr_cfg = sim.device(nvr_id).unwrap().nas_config.as_ref().unwrap();
    assert_eq!(nvr_cfg.capacity_tb, 64);
    assert_eq!(nvr_cfg.drive_bays, 8);
    assert!(nvr_cfg.raid_level.contains("RAID 5"));

    // Verify PoE PDs
    assert!(NodeKind::ConferencePhone.is_poe_pd());
    assert_eq!(NodeKind::ConferencePhone.poe_standard_label(), Some("802.3af PoE"));
    assert!(NodeKind::LoraGateway.is_poe_pd());
    assert_eq!(NodeKind::LoraGateway.poe_standard_label(), Some("802.3at PoE+"));

    // Verify power devices max_watts and outlets
    let brk_id = spawned.iter().find(|(_, k)| *k == NodeKind::CircuitBreaker).unwrap().0;
    let ats_id = spawned.iter().find(|(_, k)| *k == NodeKind::Ats).unwrap().0;
    let gen_id = spawned.iter().find(|(_, k)| *k == NodeKind::DieselGenerator).unwrap().0;
    assert_eq!(sim.device(brk_id).unwrap().power.max_watts, 4800);
    assert_eq!(NodeKind::CircuitBreaker.max_power_outlets(), 6);
    assert_eq!(sim.device(ats_id).unwrap().power.max_watts, 2400);
    assert_eq!(NodeKind::Ats.max_power_outlets(), 6);
    assert_eq!(sim.device(gen_id).unwrap().power.max_watts, 12000);
    assert_eq!(NodeKind::DieselGenerator.max_power_outlets(), 6);
    assert!(sim.device(gen_id).unwrap().is_powered());
    assert!(!NodeKind::DieselGenerator.requires_power_input());

    // Verify 4U rack mounting (ModularCoreSwitch at 1U-4U, AiTrainingNode at 5U-8U)
    let core4u = sim
        .add_device_in_rack(NodeKind::ModularCoreSwitch, rack_4u, 1)
        .unwrap();
    assert_eq!(sim.device(core4u).unwrap().rack_units(), Some(4));
    // Slot 4U overlaps 1U-4U -> rejected
    assert!(sim.add_device_in_rack(NodeKind::PatchPanel, rack_4u, 4).is_err());
    // 4U AI node at 6U would exceed 8U -> rejected
    assert!(sim.add_device_in_rack(NodeKind::AiTrainingNode, rack_4u, 6).is_err());
    // 4U AI node at 5U occupies 5U-8U -> succeeds!
    let ai4u = sim
        .add_device_in_rack(NodeKind::AiTrainingNode, rack_4u, 5)
        .unwrap();
    assert_eq!(sim.lowest_occupied_u(rack_4u), 8);
    assert!(sim.first_available_slot(rack_4u, 1).is_none());

    // JSON round-trip preserves all 28 new variants + 4U rack mounts + NVR NasConfig
    let json = sim.export_json("enterprise-catalog-28").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&json).unwrap();
    assert_eq!(reloaded.devices.len(), sim.devices.len());
    assert_eq!(reloaded.device(core4u).unwrap().kind, NodeKind::ModularCoreSwitch);
    assert_eq!(reloaded.device(core4u).unwrap().rack_mount.unwrap().slot_u, 1);
    assert_eq!(reloaded.device(ai4u).unwrap().kind, NodeKind::AiTrainingNode);
    assert_eq!(reloaded.device(ai4u).unwrap().rack_mount.unwrap().slot_u, 5);
    assert_eq!(reloaded.device(nvr_id).unwrap().nas_config.as_ref().unwrap().capacity_tb, 64);
    assert!(reloaded.device(gen_id).unwrap().is_powered());
}

#[test]
fn test_ats_dual_input_failover_and_no_double_counting() {
    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-300.0, -80.0));
    let brk = sim.add_device(NodeKind::CircuitBreaker, Vec2::new(-150.0, -80.0));
    let generator = sim.add_device(NodeKind::DieselGenerator, Vec2::new(-300.0, 80.0));
    let mains2 = sim.add_device(NodeKind::PowerSource, Vec2::new(-300.0, 200.0));

    let rack = sim.add_rack(Some("PWR-RACK".into()), Vec2::new(50.0, 0.0), 8);
    let ats = sim.add_device_in_rack(NodeKind::Ats, rack, 1).unwrap();
    let ai = sim.add_device_in_rack(NodeKind::AiTrainingNode, rack, 2).unwrap();

    // Feed A: Mains -> CircuitBreaker -> ATS; Feed B: DieselGenerator -> ATS; ATS -> AI (1400W)
    sim.connect_power(mains, brk).unwrap();
    sim.connect_power(brk, ats).unwrap();
    // Duplicate same source -> target rejected
    assert!(sim.connect_power(brk, ats).is_err());
    // Second distinct feed accepted on ATS
    sim.connect_power(generator, ats).unwrap();
    // Third feed rejected (max 2 inputs on ATS)
    assert!(sim.connect_power(mains2, ats).is_err());
    // Power feedback loop through ATS rejected
    assert!(sim.connect_power(ats, brk).is_err());

    sim.connect_power(ats, ai).unwrap();

    // Total load = ATS (10W) + AI Training Node (1400W) = 1410W
    assert!(sim.device(ats).unwrap().is_powered());
    assert!(sim.device(ai).unwrap().is_powered());
    assert_eq!(sim.device(ats).unwrap().power.current_load_watts, 1410);
    // Primary feed (Mains -> Breaker) carries the full 1410W; Generator carries 0W (no double counting!)
    assert_eq!(sim.device(brk).unwrap().power.current_load_watts, 1410);
    assert_eq!(sim.device(mains).unwrap().power.current_load_watts, 1410);
    assert_eq!(sim.device(generator).unwrap().power.current_load_watts, 0);

    // Cut Mains power: ATS fails over seamlessly to DieselGenerator without dropping AI node!
    sim.device_mut(mains).unwrap().power.power_switch = false;
    sim.recompute_power_grid(false);
    assert!(!sim.device(brk).unwrap().is_powered());
    assert!(sim.device(ats).unwrap().is_powered());
    assert!(sim.device(ai).unwrap().is_powered());
    assert_eq!(sim.device(mains).unwrap().power.current_load_watts, 0);
    assert_eq!(sim.device(generator).unwrap().power.current_load_watts, 1410);

    // Restore Mains: ATS returns to primary feed and Generator load drops back to 0W
    sim.device_mut(mains).unwrap().power.power_switch = true;
    sim.recompute_power_grid(false);
    assert!(sim.device(ai).unwrap().is_powered());
    assert_eq!(sim.device(mains).unwrap().power.current_load_watts, 1410);
    assert_eq!(sim.device(generator).unwrap().power.current_load_watts, 0);

    // Cut both Mains and Generator -> ATS and AI node lose power
    sim.device_mut(mains).unwrap().power.power_switch = false;
    sim.device_mut(generator).unwrap().power.power_switch = false;
    sim.recompute_power_grid(false);
    assert!(!sim.device(ats).unwrap().is_powered());
    assert!(!sim.device(ai).unwrap().is_powered());
}

#[test]
fn test_patch_panel_passive_forwarding_san_switch_fc_and_ddos_waf_acl() {
    use crate::{CableColor, LinkHealth};
    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-300.0, 0.0));
    let rack = sim.add_rack(Some("NET-RACK".into()), Vec2::new(0.0, 0.0), 8);

    // 1. Passive PatchPanel forwards L2 traffic with NO power cord
    let pp = sim.add_device_in_rack(NodeKind::PatchPanel, rack, 1).unwrap();
    let pc1 = sim.add_device(NodeKind::Pc, Vec2::new(-180.0, -80.0));
    let pc2 = sim.add_device(NodeKind::Pc, Vec2::new(180.0, -80.0));
    assert!(sim.connect_power(mains, pp).is_err()); // Passive rejects AC cord
    assert!(sim.device(pp).unwrap().is_powered());
    sim.connect_power(mains, pc1).unwrap();
    sim.connect_power(mains, pc2).unwrap();

    sim.device_mut(pc1).unwrap().ports[0].ip = Some(Ipv4Addr::new(192, 168, 50, 10));
    sim.device_mut(pc1).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(pc2).unwrap().ports[0].ip = Some(Ipv4Addr::new(192, 168, 50, 20));
    sim.device_mut(pc2).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);

    let pc1_p0 = sim.device(pc1).unwrap().ports[0].id;
    let pc2_p0 = sim.device(pc2).unwrap().ports[0].id;
    let pp_p01 = sim.device(pp).unwrap().port_by_name("p01").unwrap().id;
    let pp_p02 = sim.device(pp).unwrap().port_by_name("p02").unwrap().id;
    sim.connect_ports(pc1, pc1_p0, pp, pp_p01).unwrap();
    sim.connect_ports(pp, pp_p02, pc2, pc2_p0).unwrap();

    sim.send_ping(pc1, Ipv4Addr::new(192, 168, 50, 20)).unwrap();
    sim.step_n(120);
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered),
        "Expected ICMP Echo Reply forwarded through passive PatchPanel"
    );

    // 2. SanSwitch optical FC media matching
    let sansw = sim.add_device_in_rack(NodeKind::SanSwitch, rack, 2).unwrap();
    let san = sim.add_device_in_rack(NodeKind::San, rack, 3).unwrap();
    let sansw_fc0 = sim.device(sansw).unwrap().port_by_name("fc0").unwrap().id;
    let san_fc0 = sim.device(san).unwrap().port_by_name("fc0").unwrap().id;
    let fc_link = sim
        .connect_ports_with_color(sansw, sansw_fc0, san, san_fc0, CableColor::Cyan)
        .unwrap();
    assert!(matches!(
        sim.link_health(fc_link),
        LinkHealth::MediaMismatch { .. }
    ));
    sim.set_link_color(fc_link, CableColor::Orange);
    assert_eq!(sim.link_health(fc_link), LinkHealth::Ok);

    // 3. DdosWaf evaluates Firewall ACL rules and blocks matching traffic
    let waf = sim.add_device_in_rack(NodeKind::DdosWaf, rack, 5).unwrap();
    let srv = sim.add_device(NodeKind::Hsm, Vec2::new(260.0, 100.0));
    let pdu = sim.add_device_in_rack(NodeKind::Pdu, rack, 7).unwrap();
    sim.connect_power(mains, pdu).unwrap();
    sim.connect_power(pdu, waf).unwrap();
    sim.connect_power(pdu, srv).unwrap();

    let client = sim.add_device(NodeKind::Laptop, Vec2::new(-200.0, 100.0));
    sim.connect_power(pdu, client).unwrap();
    sim.device_mut(client).unwrap().ports[0].ip = Some(Ipv4Addr::new(172, 20, 1, 10));
    sim.device_mut(client).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(client).unwrap().default_gateway = Some(Ipv4Addr::new(172, 20, 1, 1));

    {
        let w = sim.device_mut(waf).unwrap();
        w.ports[0].ip = Some(Ipv4Addr::new(172, 20, 1, 1)); // wan0
        w.ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
        w.ports[1].ip = Some(Ipv4Addr::new(10, 99, 0, 1)); // clean0
        w.ports[1].subnet_mask = Some(Ipv4Addr::MASK_24);
        w.firewall.rules.push(FirewallRule {
            id: 1,
            enabled: true,
            action: FirewallAction::Deny,
            src_ip: Some(Ipv4Addr::new(172, 20, 1, 0)),
            src_mask: Some(Ipv4Addr::MASK_24),
            dst_ip: Some(Ipv4Addr::new(10, 99, 0, 10)),
            dst_mask: Some(Ipv4Addr::BROADCAST),
            protocol: FirewallProtocol::Icmp,
            description: "WAF drop ICMP flood".into(),
        });
    }

    sim.device_mut(srv).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 99, 0, 10));
    sim.device_mut(srv).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(srv).unwrap().default_gateway = Some(Ipv4Addr::new(10, 99, 0, 1));

    let cl_p0 = sim.device(client).unwrap().ports[0].id;
    let waf_wan0 = sim.device(waf).unwrap().port_by_name("wan0").unwrap().id;
    let waf_clean0 = sim.device(waf).unwrap().port_by_name("clean0").unwrap().id;
    let srv_p0 = sim.device(srv).unwrap().ports[0].id;
    sim.connect_ports(client, cl_p0, waf, waf_wan0).unwrap();
    sim.connect_ports(waf, waf_clean0, srv, srv_p0).unwrap();

    sim.send_ping(client, Ipv4Addr::new(10, 99, 0, 10)).unwrap();
    sim.step_n(120);
    assert!(sim
        .events
        .iter()
        .any(|e| e.node_id == waf && e.action == SimAction::Blocked));
    assert!(!sim
        .events
        .iter()
        .any(|e| e.node_id == srv && e.action == SimAction::Delivered));
}

#[test]
fn test_infiniband_switch_fabric_and_ai_nodes() {
    use crate::{CableColor, LinkHealth};
    let mut sim = Simulation::new();
    let diesel_gen = sim.add_device(NodeKind::DieselGenerator, Vec2::new(-300.0, 0.0));
    let rack = sim.add_rack(Some("AI-CLUSTER".into()), Vec2::new(0.0, 0.0), 12);
    let ib_sw = sim.add_device_in_rack(NodeKind::InfinibandSwitch, rack, 1).unwrap();
    let ai1 = sim.add_device_in_rack(NodeKind::AiTrainingNode, rack, 2).unwrap();
    let ai2 = sim.add_device_in_rack(NodeKind::AiTrainingNode, rack, 6).unwrap();

    let dev = sim.device(ib_sw).unwrap();
    assert_eq!(dev.rack_units(), Some(1));
    assert_eq!(dev.ports.len(), 12);
    assert_eq!(dev.power_draw_watts(), 180);
    assert!(dev.kind.is_layer2_switch());

    sim.connect_power(diesel_gen, ib_sw).unwrap();
    sim.connect_power(diesel_gen, ai1).unwrap();
    sim.connect_power(diesel_gen, ai2).unwrap();

    let sw_ib0 = sim.device(ib_sw).unwrap().port_by_name("ib0").unwrap().id;
    let sw_ib1 = sim.device(ib_sw).unwrap().port_by_name("ib1").unwrap().id;
    let ai1_ib0 = sim.device(ai1).unwrap().port_by_name("ib0").unwrap().id;
    let ai2_ib0 = sim.device(ai2).unwrap().port_by_name("ib0").unwrap().id;

    // Cat6 copper on InfiniBand port flags MediaMismatch
    let l1 = sim
        .connect_ports_with_color(ai1, ai1_ib0, ib_sw, sw_ib0, CableColor::Cyan)
        .unwrap();
    assert!(matches!(sim.link_health(l1), LinkHealth::MediaMismatch { .. }));

    // Violet DAC & Orange Fiber are valid InfiniBand fabric links
    sim.set_link_color(l1, CableColor::Violet);
    assert_eq!(sim.link_health(l1), LinkHealth::Ok);
    let l2 = sim
        .connect_ports_with_color(ai2, ai2_ib0, ib_sw, sw_ib1, CableColor::Orange)
        .unwrap();
    assert_eq!(sim.link_health(l2), LinkHealth::Ok);

    // Ping between AI-1 and AI-2 across the InfiniBand switch
    sim.device_mut(ai1).unwrap().port_mut(ai1_ib0).unwrap().ip = Some(Ipv4Addr::new(10, 88, 0, 1));
    sim.device_mut(ai1).unwrap().port_mut(ai1_ib0).unwrap().subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(ai2).unwrap().port_mut(ai2_ib0).unwrap().ip = Some(Ipv4Addr::new(10, 88, 0, 2));
    sim.device_mut(ai2).unwrap().port_mut(ai2_ib0).unwrap().subnet_mask = Some(Ipv4Addr::MASK_24);

    sim.send_ping(ai1, Ipv4Addr::new(10, 88, 0, 2)).unwrap();
    sim.step_n(60);
    assert!(sim.events.iter().any(|e| {
        e.node_id == ai1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    }));
}

#[test]
fn test_circuit_breaker_panel_per_circuit_isolation_selective_trip_and_main_trip() {
    let mut sim = Simulation::new();
    let diesel_gen = sim.add_device(NodeKind::DieselGenerator, Vec2::new(-400.0, 0.0));
    let panel = sim.add_device(NodeKind::CircuitBreaker, Vec2::new(-180.0, 0.0));
    let rack = sim.add_rack(Some("BREAKER-LAB".into()), Vec2::new(160.0, 0.0), 12);
    let ai1 = sim.add_device_in_rack(NodeKind::AiTrainingNode, rack, 1).unwrap(); // 1400W
    let ai2 = sim.add_device_in_rack(NodeKind::AiTrainingNode, rack, 5).unwrap(); // 1400W
    let crac = sim.add_device(NodeKind::CoolingUnit, Vec2::new(420.0, 0.0)); // 650W

    sim.connect_power(diesel_gen, panel).unwrap();
    let pl_cb1 = sim.connect_power_on_circuit(panel, ai1, Some(1)).unwrap();
    let pl_cb2 = sim.connect_power_on_circuit(panel, crac, Some(2)).unwrap();
    let pl_cb3 = sim.connect_power_on_circuit(panel, ai2, Some(3)).unwrap();

    assert_eq!(sim.power_links[&pl_cb1].source_circuit, Some(1));
    assert_eq!(sim.power_links[&pl_cb2].source_circuit, Some(2));
    assert_eq!(sim.power_links[&pl_cb3].source_circuit, Some(3));
    assert!(sim.device(ai1).unwrap().is_powered());
    assert!(sim.device(crac).unwrap().is_powered());
    assert!(sim.device(ai2).unwrap().is_powered());
    assert_eq!(sim.device(panel).unwrap().power.circuits[0].current_load_watts, 1400);
    assert_eq!(sim.device(panel).unwrap().power.circuits[1].current_load_watts, 650);
    assert_eq!(sim.device(panel).unwrap().power.current_load_watts, 3450);

    // 1. Individual branch isolation: flip CB-2 OFF -> ONLY CRAC loses power, AI-1 & AI-2 stay live!
    sim.toggle_breaker_circuit(panel, 2).unwrap();
    assert!(!sim.device(crac).unwrap().is_powered());
    assert!(!sim.power_link_is_live(pl_cb2));
    assert!(sim.device(ai1).unwrap().is_powered());
    assert!(sim.power_link_is_live(pl_cb1));
    assert!(sim.device(ai2).unwrap().is_powered());
    assert_eq!(sim.device(panel).unwrap().power.current_load_watts, 2800);

    // Flip CB-2 back ON -> CRAC powers back on
    sim.toggle_breaker_circuit(panel, 2).unwrap();
    assert!(sim.device(crac).unwrap().is_powered());

    // 2. Selective coordination: lower CB-1 breaker limit to 1000W (< 1400W AI-1) ->
    //    ONLY CB-1 trips while Main Breaker, CB-2 (CRAC), and CB-3 (AI-2) stay online!
    sim.device_mut(panel).unwrap().power.circuits[0].max_watts = 1000;
    sim.recompute_power_grid(false);
    assert!(sim.device(panel).unwrap().power.circuits[0].tripped);
    assert!(!sim.device(panel).unwrap().power.tripped);
    assert!(!sim.device(ai1).unwrap().is_powered());
    assert!(sim.device(crac).unwrap().is_powered());
    assert!(sim.device(ai2).unwrap().is_powered());

    // Restore CB-1 to 1800W & reset via toggle_breaker_circuit -> AI-1 powers back up
    sim.device_mut(panel).unwrap().power.circuits[0].max_watts = 1800;
    sim.toggle_breaker_circuit(panel, 1).unwrap();
    assert!(!sim.device(panel).unwrap().power.circuits[0].tripped);
    assert!(sim.device(ai1).unwrap().is_powered());

    // 3. Main Breaker overload: lower Main Breaker limit to 3000W (< 3450W total across valid branches) ->
    //    Main Breaker trips, shutting down all branches until reset!
    sim.device_mut(panel).unwrap().power.max_watts = 3000;
    sim.recompute_power_grid(false);
    assert!(sim.device(panel).unwrap().power.tripped);
    assert!(!sim.device(ai1).unwrap().is_powered());
    assert!(!sim.device(crac).unwrap().is_powered());
    assert!(!sim.device(ai2).unwrap().is_powered());

    // Restore Main limit & reset_all_breakers -> everything powers back on + JSON round-trip preserves circuits!
    sim.device_mut(panel).unwrap().power.max_watts = 4800;
    sim.device_mut(panel).unwrap().power.circuits[1].label = "COOLING".into();
    sim.reset_all_breakers(panel);
    assert!(sim.device(ai1).unwrap().is_powered());
    assert!(sim.device(crac).unwrap().is_powered());

    let json = sim.export_json("breaker-panel-test").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&json).unwrap();
    assert_eq!(reloaded.device(panel).unwrap().power.circuits.len(), 6);
    assert_eq!(reloaded.device(panel).unwrap().power.circuits[1].label, "COOLING");
    assert_eq!(reloaded.power_links[&pl_cb2].source_circuit, Some(2));
}

#[test]
fn test_floor_zones_and_sticky_notes_crud_undo_redo_and_json() {
    use crate::ZoneColor;

    let mut sim = Simulation::new();
    let snap0 = sim.snapshot();

    let z1 = sim.add_zone(
        "DMZ Subnet",
        Vec2::new(100.0, 200.0),
        Vec2::new(420.0, 260.0),
        ZoneColor::Amber,
    );
    let n1 = sim.add_note(
        "VLAN 20",
        "All edge firewalls terminate here.",
        Vec2::new(-120.0, 80.0),
        ZoneColor::Violet,
    );

    assert_eq!(ZoneColor::ALL.len(), 6);
    assert_eq!(ZoneColor::Amber.label(), "Amber");
    assert_eq!(format!("{z1}"), "1");
    assert_eq!(format!("{n1}"), "1");
    assert_eq!(sim.zones.len(), 1);
    assert_eq!(sim.notes.len(), 1);
    assert_eq!(sim.zone(z1).unwrap().title, "DMZ Subnet");
    assert_eq!(sim.note(n1).unwrap().body, "All edge firewalls terminate here.");

    // Snapshot / Undo / Redo detects zone & note structural changes
    let snap1 = sim.snapshot();
    assert!(!snap0.topology_eq(&snap1));

    sim.remove_zone(z1);
    sim.remove_note(n1);
    assert!(sim.zones.is_empty());
    assert!(sim.notes.is_empty());
    assert!(snap0.topology_eq(&sim.snapshot()));

    // Redo restores both zone and note
    sim.restore_snapshot(&snap1);
    assert_eq!(sim.zones.len(), 1);
    assert_eq!(sim.notes.len(), 1);
    assert!(snap1.topology_eq(&sim.snapshot()));

    // JSON round-trip preserves zones, notes, and ID counters
    let json = sim.export_json("zones-and-notes").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&json).unwrap();
    assert_eq!(reloaded.zones.len(), 1);
    assert_eq!(reloaded.notes.len(), 1);
    assert_eq!(reloaded.zone(z1), sim.zone(z1));
    assert_eq!(reloaded.note(n1), sim.note(n1));

    // Next allocated IDs after import do not collide with existing IDs
    let z2 = reloaded.add_zone("Core", Vec2::new(0.0, 0.0), Vec2::new(200.0, 200.0), ZoneColor::Cyan);
    let n2 = reloaded.add_note("Ops", "Check BGP", Vec2::new(10.0, 10.0), ZoneColor::Emerald);
    assert_ne!(z2, z1);
    assert_ne!(n2, n1);
}

#[test]
fn test_auto_assign_ips_skips_switches_power_passive_and_existing_ips() {
    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-300.0, 0.0));
    let brk = sim.add_device(NodeKind::CircuitBreaker, Vec2::new(-220.0, 0.0));
    let diesel_gen = sim.add_device(NodeKind::DieselGenerator, Vec2::new(-300.0, 100.0));
    let rack = sim.add_rack(Some("IP-RACK".into()), Vec2::new(0.0, 0.0), 8);
    let sw = sim.add_device_in_rack(NodeKind::Switch, rack, 1).unwrap();
    let pp = sim.add_device_in_rack(NodeKind::PatchPanel, rack, 2).unwrap();
    let blank = sim.add_device_in_rack(NodeKind::BlankingPanel, rack, 3).unwrap();
    let rtr = sim.add_device_in_rack(NodeKind::Router, rack, 4).unwrap();
    let pc1 = sim.add_device(NodeKind::Pc, Vec2::new(200.0, -80.0));
    let pc2 = sim.add_device(NodeKind::Pc, Vec2::new(200.0, 0.0));
    let pc3 = sim.add_device(NodeKind::Pc, Vec2::new(200.0, 80.0));
    let existing = sim.add_device(NodeKind::Server, Vec2::new(200.0, 160.0));

    // Pre-assign 10.50.0.10 to `existing` and 10.50.0.11 to `pc1`
    sim.device_mut(existing).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 50, 0, 10));
    sim.device_mut(existing).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(pc1).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 50, 0, 11));
    sim.device_mut(pc1).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);

    let gw = Ipv4Addr::new(10, 50, 0, 1);
    let count = sim.auto_assign_ips(
        &[mains, brk, diesel_gen, sw, pp, blank, rtr, pc1, pc2, pc3],
        [10, 50, 0],
        10,
        Some(gw),
    );

    // Only rtr, pc2, pc3 should be configured (skips mains/brk/diesel_gen/sw/pp/blank and already-configured pc1)
    assert_eq!(count, 3);
    assert!(sim.device(sw).unwrap().primary_ip().is_none());
    assert!(sim.device(pp).unwrap().primary_ip().is_none());
    assert!(sim.device(diesel_gen).unwrap().primary_ip().is_none());

    // Host octets .10 and .11 were already used, so sequential assignment starts at .12, .13, .14
    assert_eq!(sim.device(rtr).unwrap().ports[0].ip, Some(Ipv4Addr::new(10, 50, 0, 12)));
    assert_eq!(sim.device(rtr).unwrap().ports[0].subnet_mask, Some(Ipv4Addr::MASK_24));
    assert_eq!(sim.device(rtr).unwrap().default_gateway, None); // router-like skips default gateway

    assert_eq!(sim.device(pc1).unwrap().ports[0].ip, Some(Ipv4Addr::new(10, 50, 0, 11)));
    assert_eq!(sim.device(pc2).unwrap().ports[0].ip, Some(Ipv4Addr::new(10, 50, 0, 13)));
    assert_eq!(sim.device(pc2).unwrap().default_gateway, Some(gw));
    assert_eq!(sim.device(pc3).unwrap().ports[0].ip, Some(Ipv4Addr::new(10, 50, 0, 14)));
    assert_eq!(sim.device(pc3).unwrap().default_gateway, Some(gw));
}

#[test]
fn test_collect_faults_and_total_active_watts() {
    use crate::{CableColor, FaultTarget};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, 0.0));
    let panel = sim.add_device(NodeKind::CircuitBreaker, Vec2::new(-160.0, 0.0));
    let rack = sim.add_rack(Some("FAULT-RACK".into()), Vec2::new(60.0, 0.0), 10);
    let ups = sim.add_device_in_rack(NodeKind::Ups, rack, 1).unwrap(); // 15W own
    let pdu = sim.add_device_in_rack(NodeKind::Pdu, rack, 3).unwrap(); // 5W own
    let poe_sw = sim.add_device_in_rack(NodeKind::PoeSwitch, rack, 4).unwrap(); // 55W own
    let san = sim.add_device_in_rack(NodeKind::San, rack, 5).unwrap(); // 240W own
    let cam = sim.add_device(NodeKind::IpCamera, Vec2::new(260.0, -60.0)); // 12W PoE
    let unpowered_pc = sim.add_device(NodeKind::Pc, Vec2::new(260.0, 120.0)); // 150W, unplugged
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(-320.0, 180.0)); // never flagged unpowered
    let _blank = sim.add_device_in_rack(NodeKind::BlankingPanel, rack, 8).unwrap(); // passive, never flagged

    sim.connect_power(mains, panel).unwrap();
    sim.connect_power_on_circuit(panel, ups, Some(1)).unwrap();
    sim.connect_power(ups, pdu).unwrap();
    sim.connect_power(pdu, poe_sw).unwrap();
    sim.connect_power(pdu, san).unwrap();

    // Active watts before PoE cam is powered: UPS(15) + PDU(5) + PoeSwitch(55) + SAN(240) = 315W (no double counting!)
    assert_eq!(sim.total_active_watts(), 315);

    // Media mismatch: SAN fc0 wired with Cat6 copper
    let sw_p0 = sim.device(poe_sw).unwrap().ports[0].id;
    let san_fc0 = sim.device(san).unwrap().port_by_name("fc0").unwrap().id;
    let fc_link = sim
        .connect_ports_with_color(poe_sw, sw_p0, san, san_fc0, CableColor::Cyan)
        .unwrap();

    // PoE cable mismatch: IP Camera wired with Fiber (0W PoE)
    let sw_p1 = sim.device(poe_sw).unwrap().ports[1].id;
    let cam_p0 = sim.device(cam).unwrap().ports[0].id;
    let cam_link = sim
        .connect_ports_with_color(poe_sw, sw_p1, cam, cam_p0, CableColor::Orange)
        .unwrap();

    // Trip branch CB-1 on panel by lowering its limit below 315W -> panel branch trips (critical)
    sim.device_mut(panel).unwrap().power.circuits[0].max_watts = 100;
    sim.recompute_power_grid(false);

    // UPS switches to battery so UPS + PDU + PoeSwitch + SAN remain energized (315W)!
    assert_eq!(sim.total_active_watts(), 315);

    let faults = sim.collect_faults();
    assert!(
        faults.iter().any(|f| f.target == FaultTarget::Node(panel) && f.is_critical),
        "Expected critical tripped branch breaker fault on panel"
    );
    assert!(
        faults.iter().any(|f| f.target == FaultTarget::Node(unpowered_pc) && !f.is_critical),
        "Expected non-critical unpowered fault on unplugged PC"
    );
    assert!(
        !faults.iter().any(|f| f.target == FaultTarget::Node(cloud)),
        "Cloud should never be reported as unpowered"
    );
    assert!(
        faults.iter().any(|f| f.target == FaultTarget::Link(fc_link) && f.is_critical),
        "Expected critical media mismatch fault on FC link"
    );
    assert!(
        faults.iter().any(|f| f.target == FaultTarget::Link(cam_link) && !f.is_critical),
        "Expected non-critical PoE cable mismatch fault on Fiber camera link"
    );

    // Fix camera cable to Cat6 -> camera powers up via PoE (+12W = 327W)
    sim.set_link_color(cam_link, CableColor::Cyan);
    assert_eq!(sim.total_active_watts(), 327);

    // Trip main breaker on PDU -> critical fault on PDU, downstream PoeSwitch/SAN/Cam drop
    sim.device_mut(pdu).unwrap().power.max_watts = 50;
    sim.recompute_power_grid(false);
    let faults2 = sim.collect_faults();
    assert!(
        faults2.iter().any(|f| f.target == FaultTarget::Node(pdu) && f.is_critical),
        "Expected critical tripped main breaker fault on PDU"
    );
    assert_eq!(sim.total_active_watts(), 15); // Only UPS (on battery) remains energized
}

#[test]
fn test_clipboard_data_serde_json_roundtrip() {
    use crate::ClipboardData;

    let sim = Simulation::with_starter_topology();
    let rack_id = *sim.racks.keys().next().unwrap();
    let clip = sim.copy_selection(&[rack_id], &[]);

    let json = serde_json::to_string_pretty(&clip).expect("ClipboardData should serialize to JSON");
    let decoded: ClipboardData =
        serde_json::from_str(&json).expect("ClipboardData should deserialize from JSON");

    assert_eq!(decoded.racks.len(), clip.racks.len());
    assert_eq!(decoded.devices.len(), clip.devices.len());
    assert_eq!(decoded.links.len(), clip.links.len());
    assert_eq!(decoded.power_links.len(), clip.power_links.len());
    assert_eq!(decoded.anchor, clip.anchor);

    // Verify deserialized template pastes cleanly into a fresh Simulation
    let mut fresh = Simulation::new();
    let pasted = fresh.paste_clipboard(&decoded, Vec2::new(0.0, 0.0), None);
    assert_eq!(pasted.racks.len(), 1);
    assert_eq!(pasted.all_nodes.len(), clip.devices.len());
    assert_eq!(pasted.links.len(), clip.links.len());
    assert_eq!(pasted.power_links.len(), clip.power_links.len());
}
