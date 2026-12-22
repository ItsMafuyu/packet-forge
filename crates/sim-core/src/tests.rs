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
