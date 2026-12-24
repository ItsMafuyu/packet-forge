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

    // Switch must have learned both PC-1 and PC-2 MACs on default VLAN 1
    let pc1_mac = sim.device(pc1).unwrap().ports[0].mac;
    let pc2_mac = sim.device(pc2).unwrap().ports[0].mac;
    let sw = sim.device(sw1).unwrap();
    assert!(sw.mac_table.lookup(1, pc1_mac).is_some());
    assert!(sw.mac_table.lookup(1, pc2_mac).is_some());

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
fn test_starter_topology_unified_lan_subnet_and_ping() {
    let mut sim = Simulation::with_starter_topology();
    let rtr = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let pc2 = sim.devices.values().find(|d| d.name == "PC-2").unwrap().id;
    let web = sim
        .devices
        .values()
        .find(|d| d.name == "WEB-SRV")
        .unwrap()
        .id;
    let nas = sim.devices.values().find(|d| d.name == "NAS-1").unwrap().id;

    let lan_net = Ipv4Addr::new(192, 168, 1, 0);
    for (nid, expected_ip) in [
        (rtr, Ipv4Addr::new(192, 168, 1, 1)),
        (pc1, Ipv4Addr::new(192, 168, 1, 10)),
        (pc2, Ipv4Addr::new(192, 168, 1, 11)),
        (web, Ipv4Addr::new(192, 168, 1, 20)),
        (nas, Ipv4Addr::new(192, 168, 1, 50)),
    ] {
        let ip = sim.device(nid).unwrap().primary_ip().unwrap();
        assert_eq!(ip, expected_ip);
        assert!(ip.in_same_subnet(lan_net, Ipv4Addr::MASK_24));
    }

    // Ping PC-1 -> WEB-SRV directly across SW-1 on 192.168.1.0/24
    sim.send_ping_between_nodes(pc1, web).unwrap();
    sim.step_n(120);
    assert!(sim.events.iter().any(|e| {
        e.node_id == web && e.protocol == "ICMP-REQ" && e.action == SimAction::Delivered
    }));
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    }));
}

#[test]
fn test_end_to_end_cross_subnet_ping_starter_topology() {
    let mut sim = Simulation::with_starter_topology();
    let rack1 = *sim.racks.keys().next().unwrap();
    let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let rtr = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;

    // Attach a DMZ server on a second subnet (10.0.0.0/24) to RTR-1:eth1 to verify cross-subnet routing
    let dmz = sim.add_server_in_rack(crate::ServerRole::App, rack1, 5).unwrap();
    sim.connect_power(pdu1, dmz).unwrap();
    {
        let r = sim.device_mut(rtr).unwrap();
        r.ports[1].ip = Some(Ipv4Addr::new(10, 0, 0, 1));
        r.ports[1].subnet_mask = Some(Ipv4Addr::MASK_24);
    }
    {
        let d = sim.device_mut(dmz).unwrap();
        d.ports[0].ip = Some(Ipv4Addr::new(10, 0, 0, 10));
        d.ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
        d.default_gateway = Some(Ipv4Addr::new(10, 0, 0, 1));
    }
    let rtr_eth1 = sim.devices[&rtr].ports[1].id;
    let dmz_eth0 = sim.devices[&dmz].ports[0].id;
    sim.connect_ports(rtr, rtr_eth1, dmz, dmz_eth0).unwrap();

    sim.send_ping_between_nodes(pc1, dmz).unwrap();
    // Run enough ticks for ARP on Subnet A, routing, ARP on Subnet B, Echo Request, and Echo Reply
    sim.step_n(220);

    // Verify router cached both PC-1 and DMZ server MACs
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

    // Verify Echo Request reached DMZ server and Echo Reply returned to PC-1
    assert!(sim.events.iter().any(|e| {
        e.node_id == dmz && e.protocol == "ICMP-REQ" && e.action == SimAction::Delivered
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
    let rack1 = *sim.racks.keys().next().unwrap();
    let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let rtr = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;

    // Attach a remote host on 10.0.0.10/24 behind RTR-1:eth1 so traceroute traverses 2 hops
    let remote = sim.add_server_in_rack(crate::ServerRole::App, rack1, 5).unwrap();
    sim.connect_power(pdu1, remote).unwrap();
    sim.device_mut(rtr).unwrap().ports[1].ip = Some(Ipv4Addr::new(10, 0, 0, 1));
    sim.device_mut(rtr).unwrap().ports[1].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(remote).unwrap().ports[0].ip = Some(Ipv4Addr::new(10, 0, 0, 10));
    sim.device_mut(remote).unwrap().ports[0].subnet_mask = Some(Ipv4Addr::MASK_24);
    sim.device_mut(remote).unwrap().default_gateway = Some(Ipv4Addr::new(10, 0, 0, 1));
    let rtr_eth1 = sim.devices[&rtr].ports[1].id;
    let rem_eth0 = sim.devices[&remote].ports[0].id;
    sim.connect_ports(rtr, rtr_eth1, remote, rem_eth0).unwrap();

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
        origin: crate::RouteOrigin::Static,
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

#[test]
fn test_dhcp_four_step_dora_handshake_and_lease_assignment() {
    use crate::PacketVisualKind;

    let mut sim = Simulation::with_starter_topology();
    let mains = sim
        .devices
        .values()
        .find(|d| d.kind == NodeKind::PowerSource)
        .unwrap()
        .id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;

    // Verify Starter Rack pre-enables DHCP & DNS on RTR-1 while keeping PC-1 static
    assert!(sim
        .device(rtr1)
        .unwrap()
        .dhcp_server
        .as_ref()
        .is_some_and(|c| c.enabled));
    assert!(sim
        .device(rtr1)
        .unwrap()
        .dns_server
        .as_ref()
        .is_some_and(|c| c.enabled && c.auto_register_lan));
    assert!(!sim.device(pc1).unwrap().ports[0].dhcp_client);
    assert_eq!(
        sim.device(pc1).unwrap().dns_server_ip,
        Some(Ipv4Addr::new(192, 168, 1, 1))
    );

    // Reserve .100 statically on a dummy unconnected device so allocator proves it skips static conflicts
    let static_holder = sim.add_device(NodeKind::Laptop, Vec2::new(-500.0, 200.0));
    sim.device_mut(static_holder).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 1, 100), Ipv4Addr::MASK_24);

    // Drop a brand-new PC -> defaults to dhcp_client = true on eth0
    let new_pc = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -240.0));
    assert!(sim.device(new_pc).unwrap().ports[0].dhcp_client);
    assert!(sim.device(new_pc).unwrap().primary_ip().is_none());

    // Power & patch into SW-1:fa0/6 -> emits DHCP-DISC automatically
    sim.connect_power(mains, new_pc).unwrap();
    let pc_eth0 = sim.device(new_pc).unwrap().ports[0].id;
    let sw_free = sim.device(sw1).unwrap().first_free_port().unwrap();
    sim.connect_ports(new_pc, pc_eth0, sw1, sw_free).unwrap();

    // Exactly one DHCP-DISC generated right away (no discover storm)
    assert_eq!(
        sim.events
            .iter()
            .filter(|e| e.node_id == new_pc && e.protocol == "DHCP-DISC")
            .count(),
        1
    );

    // Advance simulation so all 4 DORA hops traverse SW-1 <-> RTR-1
    sim.step_n(120);

    for proto in ["DHCP-DISC", "DHCP-OFFR", "DHCP-REQ", "DHCP-ACK"] {
        assert!(
            sim.events
                .iter()
                .any(|e| e.protocol == proto && e.visual == PacketVisualKind::Service),
            "Expected {proto} event with PacketVisualKind::Service"
        );
    }

    // New PC received .101 (skipping .100 static conflict), /24 mask, gateway, and DNS!
    let dev = sim.device(new_pc).unwrap();
    let expected_ip = Ipv4Addr::new(192, 168, 1, 101);
    assert_eq!(dev.ports[0].ip, Some(expected_ip));
    assert_eq!(dev.ports[0].subnet_mask, Some(Ipv4Addr::MASK_24));
    assert_eq!(dev.default_gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
    assert_eq!(dev.dns_server_ip, Some(Ipv4Addr::new(192, 168, 1, 1)));

    let pc_mac = dev.ports[0].mac;
    assert_eq!(
        sim.device(rtr1)
            .unwrap()
            .dhcp_server
            .as_ref()
            .unwrap()
            .leases
            .get(&pc_mac),
        Some(&expected_ip)
    );

    // Newly leased PC can immediately ping PC-1
    sim.send_ping_between_nodes(new_pc, pc1).unwrap();
    sim.step_n(120);
    assert!(sim.events.iter().any(|e| {
        e.node_id == new_pc && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    }));

    // Manual renew_dhcp re-runs DORA and retains the same lease for this MAC
    sim.renew_dhcp(new_pc).unwrap();
    sim.step_n(120);
    assert_eq!(sim.device(new_pc).unwrap().ports[0].ip, Some(expected_ip));

    // Also verify power-restoration DHCP trigger: link BEFORE power, then power on!
    let power_later_pc = sim.add_device(NodeKind::Laptop, Vec2::new(-300.0, -340.0));
    // Add a 2nd switch port via a free switch? SW-1 has 6 ports (fa0/1..5 used + fa0/6 used by new_pc),
    // so disconnect new_pc temporarily or attach via a cascaded SW-2 to also verify multi-hop L2 switch flooding!
    let rack1 = *sim.racks.keys().next().unwrap();
    let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
    let sw2 = sim.add_device_in_rack(NodeKind::Switch, rack1, 8).unwrap();
    sim.connect_power(pdu1, sw2).unwrap();
    let sw1_p0_old_link = sim.device(new_pc).unwrap().ports[0].link_id.unwrap();
    sim.disconnect_link(sw1_p0_old_link);
    let sw1_fa6 = sim.device(sw1).unwrap().first_free_port().unwrap();
    let sw2_fa1 = sim.device(sw2).unwrap().ports[0].id;
    let sw2_fa2 = sim.device(sw2).unwrap().ports[1].id;
    sim.connect_ports(sw1, sw1_fa6, sw2, sw2_fa1).unwrap();
    let lap_eth0 = sim.device(power_later_pc).unwrap().ports[0].id;
    sim.connect_ports(power_later_pc, lap_eth0, sw2, sw2_fa2)
        .unwrap();
    // Unpowered -> no DHCP yet
    assert!(sim.device(power_later_pc).unwrap().primary_ip().is_none());
    // Power on -> transitions unpowered -> powered -> auto-DHCP across SW-2 -> SW-1 -> RTR-1!
    sim.connect_power(pdu1, power_later_pc).unwrap();
    sim.step_n(160);
    assert_eq!(
        sim.device(power_later_pc).unwrap().ports[0].ip,
        Some(Ipv4Addr::new(192, 168, 1, 102))
    );

    // reset_runtime_state clears live DHCP leases on the server
    sim.reset_runtime_state();
    assert!(sim
        .device(rtr1)
        .unwrap()
        .dhcp_server
        .as_ref()
        .unwrap()
        .leases
        .is_empty());
}

#[test]
fn test_dhcp_static_ip_override_and_undo_hygiene_topology_eq() {
    use crate::DhcpServerConfig;

    let mut sim = Simulation::with_starter_topology();
    let mains = sim
        .devices
        .values()
        .find(|d| d.kind == NodeKind::PowerSource)
        .unwrap()
        .id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;

    // Add & wire a DHCP client PC
    let new_pc = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -240.0));
    sim.connect_power(mains, new_pc).unwrap();
    let pc_eth0 = sim.device(new_pc).unwrap().ports[0].id;
    let sw_free = sim.device(sw1).unwrap().first_free_port().unwrap();
    sim.connect_ports(new_pc, pc_eth0, sw1, sw_free).unwrap();

    // Capture snapshot BEFORE DHCP lease allocation completes
    let snap_before_lease = sim.snapshot();
    assert!(sim.device(new_pc).unwrap().ports[0].ip.is_none());
    assert!(sim
        .device(rtr1)
        .unwrap()
        .dhcp_server
        .as_ref()
        .unwrap()
        .leases
        .is_empty());

    // Step simulation so DHCP DORA completes and server records a live lease
    sim.step_n(120);
    assert_eq!(
        sim.device(new_pc).unwrap().ports[0].ip,
        Some(Ipv4Addr::new(192, 168, 1, 100))
    );
    assert_eq!(
        sim.device(rtr1)
            .unwrap()
            .dhcp_server
            .as_ref()
            .unwrap()
            .leases
            .len(),
        1
    );

    // Undo hygiene: live DHCP lease allocation MUST NOT mark topology dirty!
    let snap_after_lease = sim.snapshot();
    assert!(
        snap_before_lease.topology_eq(&snap_after_lease),
        "Live DHCP lease allocation must not break TopologySnapshot::topology_eq()"
    );

    // Direct DhcpServerConfig PartialEq check: ignores leases, compares persistent config fields
    let mut cfg_a = DhcpServerConfig::default_for_lan(
        Ipv4Addr::new(192, 168, 1, 1),
        Ipv4Addr::MASK_24,
        Some(Ipv4Addr::new(192, 168, 1, 1)),
    );
    let mut cfg_b = cfg_a.clone();
    cfg_b.leases.insert(
        sim.device(new_pc).unwrap().ports[0].mac,
        Ipv4Addr::new(192, 168, 1, 100),
    );
    assert_eq!(cfg_a, cfg_b);
    cfg_a.pool_end = Ipv4Addr::new(192, 168, 1, 150);
    assert_ne!(cfg_a, cfg_b);

    // Static IP override flips dhcp_client = false and IS detected by topology_eq()
    sim.device_mut(new_pc).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 1, 77), Ipv4Addr::MASK_24);
    assert!(!sim.device(new_pc).unwrap().ports[0].dhcp_client);
    assert_eq!(
        sim.device(new_pc).unwrap().ports[0].ip,
        Some(Ipv4Addr::new(192, 168, 1, 77))
    );
    assert!(!snap_after_lease.topology_eq(&sim.snapshot()));

    // Persistent config changes (dns_server_ip, dhcp_server pool, dns_server toggle) ARE detected
    let snap_static = sim.snapshot();
    sim.device_mut(pc1).unwrap().dns_server_ip = Some(Ipv4Addr::new(8, 8, 8, 8));
    assert!(!snap_static.topology_eq(&sim.snapshot()));
    sim.device_mut(pc1).unwrap().dns_server_ip = Some(Ipv4Addr::new(192, 168, 1, 1));
    assert!(snap_static.topology_eq(&sim.snapshot()));

    sim.device_mut(rtr1)
        .unwrap()
        .dns_server
        .as_mut()
        .unwrap()
        .auto_register_lan = false;
    assert!(!snap_static.topology_eq(&sim.snapshot()));
}

#[test]
fn test_dns_hostname_ping_nslookup_custom_records_and_timeout() {
    use crate::{DnsRecord, PacketVisualKind};

    let mut sim = Simulation::with_starter_topology();
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let web = sim
        .devices
        .values()
        .find(|d| d.name == "WEB-SRV")
        .unwrap()
        .id;
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;

    // 1. CLI `ping web-srv` sends real DNS-QRY / DNS-RES and completes ICMP Echo Reply!
    execute_command(&mut sim, pc1, "ping web-srv");
    sim.step_n(240);

    assert!(sim.events.iter().any(|e| {
        e.protocol == "DNS-QRY" && e.visual == PacketVisualKind::Service
    }));
    assert!(sim.events.iter().any(|e| {
        e.protocol == "DNS-RES"
            && e.node_id == pc1
            && e.action == SimAction::Delivered
            && e.visual == PacketVisualKind::Service
    }));
    assert!(sim.events.iter().any(|e| {
        e.node_id == web && e.protocol == "ICMP-REQ" && e.action == SimAction::Delivered
    }));
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    }));
    let term1 = sim.device(pc1).unwrap().terminal_lines.join("\n");
    assert!(term1.contains("192.168.1.20"), "Expected resolved IP in terminal:\n{term1}");

    // 2. CLI `nslookup nas-1.lan` resolves NAS-1 (192.168.1.50) via real DNS packets
    execute_command(&mut sim, pc1, "nslookup nas-1.lan");
    sim.step_n(120);
    let term2 = sim.device(pc1).unwrap().terminal_lines.join("\n");
    assert!(
        term2.contains("Name:    nas-1.lan") && term2.contains("Address: 192.168.1.50"),
        "Expected nslookup output in terminal:\n{term2}"
    );

    // 3. Case-insensitive hostname matching (`WEB-01.LAN`) and custom static A-record
    sim.device_mut(rtr1)
        .unwrap()
        .dns_server
        .as_mut()
        .unwrap()
        .records
        .push(DnsRecord {
            hostname: "portal.corp".into(),
            ip: Ipv4Addr::new(192, 168, 1, 20),
        });
    sim.send_nslookup(pc1, "portal.corp").unwrap();
    sim.send_nslookup(pc1, "WEB-01.LAN").unwrap();
    sim.step_n(120);
    let term3 = sim.device(pc1).unwrap().terminal_lines.join("\n");
    assert!(term3.contains("Name:    portal.corp"));
    assert!(term3.contains("Name:    WEB-01.LAN"));

    // 4. Unknown host produces clean NXDOMAIN drop
    sim.send_ping_by_name(pc1, "ghost-host").unwrap();
    sim.step_n(120);
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc1
            && e.protocol == "DNS-RES"
            && e.action == SimAction::Dropped
            && e.reason.contains("DNS lookup failed")
    }));

    // 4b. Fallback to default_gateway when dns_server_ip is None and gateway has DNS enabled
    sim.device_mut(pc1).unwrap().dns_server_ip = None;
    sim.send_nslookup(pc1, "web-srv").unwrap();
    sim.step_n(120);
    let term_fb = sim.device(pc1).unwrap().terminal_lines.join("\n");
    assert!(
        term_fb.contains("Name:    web-srv") && term_fb.contains("Address: 192.168.1.20"),
        "Expected DNS fallback via default_gateway:\n{term_fb}"
    );

    // 5. Unreachable DNS server expires pending_dns_pings with TimedOut event
    sim.device_mut(pc1).unwrap().dns_server_ip = Some(Ipv4Addr::new(192, 168, 1, 250));
    sim.send_ping_by_name(pc1, "timeout-host").unwrap();
    assert!(!sim.device(pc1).unwrap().pending_dns_pings.is_empty());
    sim.step_n(200);
    assert!(sim.device(pc1).unwrap().pending_dns_pings.is_empty());
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc1 && e.protocol == "DNS-QRY" && e.action == SimAction::TimedOut
    }));
}

#[test]
fn test_guided_diagnostics_and_apply_quick_fix_all_variants() {
    use crate::{CableColor, LinkHealth, QuickFix};

    // 1. Missing Default Gateway quick fix (both on SimFault and on SimEvent drop!)
    let mut sim = Simulation::with_starter_topology();
    let rack1 = *sim.racks.keys().next().unwrap();
    let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;

    let dmz = sim.add_server_in_rack(crate::ServerRole::App, rack1, 5).unwrap();
    sim.connect_power(pdu1, dmz).unwrap();
    sim.device_mut(rtr1).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(10, 0, 0, 1), Ipv4Addr::MASK_24);
    sim.device_mut(dmz).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 0, 0, 10), Ipv4Addr::MASK_24);
    sim.device_mut(dmz).unwrap().default_gateway = Some(Ipv4Addr::new(10, 0, 0, 1));
    let rtr_eth1 = sim.device(rtr1).unwrap().ports[1].id;
    let dmz_eth0 = sim.device(dmz).unwrap().ports[0].id;
    sim.connect_ports(rtr1, rtr_eth1, dmz, dmz_eth0).unwrap();

    // Remove PC-1's gateway -> fault & drop event both attach SetDefaultGateway
    sim.device_mut(pc1).unwrap().default_gateway = None;
    let gw_fault = sim
        .collect_faults()
        .into_iter()
        .find(|f| f.quick_fix == Some(QuickFix::SetDefaultGateway {
            node: pc1,
            gateway: Ipv4Addr::new(192, 168, 1, 1),
        }));
    assert!(gw_fault.is_some(), "Expected missing gateway fault with QuickFix");

    assert!(sim.send_ping(pc1, Ipv4Addr::new(10, 0, 0, 10)).is_err());
    let drop_fix = sim
        .events
        .iter()
        .rev()
        .find_map(|e| e.quick_fix.clone())
        .expect("Expected SetDefaultGateway QuickFix on no-route drop event");
    assert_eq!(drop_fix.label(), "Set Gateway 192.168.1.1");

    // Apply QuickFix -> ping now succeeds cross-subnet!
    sim.apply_quick_fix(drop_fix).unwrap();
    assert_eq!(
        sim.device(pc1).unwrap().default_gateway,
        Some(Ipv4Addr::new(192, 168, 1, 1))
    );
    sim.send_ping(pc1, Ipv4Addr::new(10, 0, 0, 10)).unwrap();
    sim.step_n(220);
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    }));

    // 2. SwitchLinkCable quick fix on Fibre Channel media mismatch
    let mut lab = Simulation::new();
    let mains = lab.add_device(NodeKind::PowerSource, Vec2::new(-300.0, 0.0));
    let panel = lab.add_device(NodeKind::CircuitBreaker, Vec2::new(-160.0, 0.0));
    let rack = lab.add_rack(Some("FIX-RACK".into()), Vec2::new(60.0, 0.0), 10);
    let sw = lab.add_device_in_rack(NodeKind::Switch, rack, 1).unwrap();
    let rtr = lab.add_device_in_rack(NodeKind::Router, rack, 2).unwrap();
    let san = lab.add_device_in_rack(NodeKind::San, rack, 3).unwrap();
    let pc = lab.add_device(NodeKind::Pc, Vec2::new(260.0, 0.0));

    lab.connect_power(mains, panel).unwrap();
    lab.connect_power_on_circuit(panel, sw, Some(1)).unwrap();
    lab.connect_power_on_circuit(panel, rtr, Some(2)).unwrap();
    lab.connect_power_on_circuit(panel, san, Some(3)).unwrap();
    lab.connect_power_on_circuit(panel, pc, Some(4)).unwrap();

    lab.device_mut(rtr).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 77, 0, 1), Ipv4Addr::MASK_24);

    let sw_p0 = lab.device(sw).unwrap().ports[0].id;
    let sw_p1 = lab.device(sw).unwrap().ports[1].id;
    let sw_p2 = lab.device(sw).unwrap().ports[2].id;
    let rtr_p0 = lab.device(rtr).unwrap().ports[0].id;
    let pc_p0 = lab.device(pc).unwrap().ports[0].id;
    let san_fc0 = lab.device(san).unwrap().port_by_name("fc0").unwrap().id;

    lab.connect_ports(sw, sw_p0, rtr, rtr_p0).unwrap();
    lab.connect_ports(sw, sw_p1, pc, pc_p0).unwrap();
    let fc_link = lab
        .connect_ports_with_color(sw, sw_p2, san, san_fc0, CableColor::Cyan)
        .unwrap();
    assert!(matches!(lab.link_health(fc_link), LinkHealth::MediaMismatch { .. }));

    let cable_fix = lab
        .collect_faults()
        .into_iter()
        .find_map(|f| match f.quick_fix {
            Some(q @ QuickFix::SwitchLinkCable { .. }) => Some(q),
            _ => None,
        })
        .expect("Expected SwitchLinkCable QuickFix for FC mismatch");
    lab.apply_quick_fix(cable_fix).unwrap();
    assert_eq!(lab.links[&fc_link].color, CableColor::Orange);
    assert_eq!(lab.links[&fc_link].latency_ticks, 3);
    assert_eq!(lab.link_health(fc_link), LinkHealth::Ok);

    // 3. EnableDhcpOnRouter quick fix enables DHCP on RTR and immediately pulls lease on PC!
    let dhcp_fix = lab
        .collect_faults()
        .into_iter()
        .find_map(|f| match f.quick_fix {
            Some(q @ QuickFix::EnableDhcpOnRouter { .. }) => Some(q),
            _ => None,
        })
        .expect("Expected EnableDhcpOnRouter QuickFix for unconfigured LAN PC");
    assert_eq!(dhcp_fix.label(), "Enable DHCP on Router");
    lab.apply_quick_fix(dhcp_fix).unwrap();
    lab.step_n(120);
    assert_eq!(
        lab.device(pc).unwrap().ports[0].ip,
        Some(Ipv4Addr::new(10, 77, 0, 100))
    );
    assert_eq!(
        lab.device(pc).unwrap().default_gateway,
        Some(Ipv4Addr::new(10, 77, 0, 1))
    );

    // 4. ResetBreaker quick fix on overloaded branch circuit CB-3 (SAN 240W > 100W)
    lab.device_mut(panel).unwrap().power.circuits[2].max_watts = 100;
    lab.recompute_power_grid(false);
    assert!(lab.device(panel).unwrap().power.circuits[2].tripped);
    assert!(!lab.device(san).unwrap().is_powered());

    let breaker_fix = lab
        .collect_faults()
        .into_iter()
        .find_map(|f| match f.quick_fix {
            Some(q @ QuickFix::ResetBreaker { circuit: Some(3), .. }) => Some(q),
            _ => None,
        })
        .expect("Expected ResetBreaker QuickFix for tripped CB-3");
    assert_eq!(breaker_fix.label(), "Reset Breaker CB-3");
    lab.device_mut(panel).unwrap().power.circuits[2].max_watts = 1800;
    lab.apply_quick_fix(breaker_fix).unwrap();
    assert!(!lab.device(panel).unwrap().power.circuits[2].tripped);
    assert!(lab.device(san).unwrap().is_powered());

    // 5. Phase 2 STP quick fix enables STP on the switch
    let stp_fix = QuickFix::EnableStpOnSwitches { nodes: vec![sw] };
    assert_eq!(stp_fix.label(), "Enable STP");
    let msg = lab.apply_quick_fix(stp_fix).unwrap();
    assert!(msg.contains("Enabled STP"));
    assert!(lab.device(sw).unwrap().stp_enabled);
}

#[test]
fn test_legacy_v3_json_deserialization_backwards_compat() {
    use crate::SimEvent;

    // Hermetic legacy v3 JSON omitting all Phase 1 fields (dhcp_client, dhcp_server, dns_server, dns_server_ip)
    let legacy_v3 = r#"{
      "version": 3,
      "name": "legacy-v3-fixture",
      "racks": [],
      "devices": [
        {
          "id": 1,
          "kind": "Pc",
          "name": "PC-LEGACY",
          "hostname": "pc-legacy",
          "position": { "x": 0.0, "y": 0.0 },
          "ports": [
            {
              "id": 1,
              "name": "eth0",
              "mac": "02:AF:10:00:00:01",
              "ip": "192.168.10.5",
              "subnet_mask": "255.255.255.0",
              "link_id": null,
              "admin_up": true
            }
          ],
          "default_gateway": "192.168.10.1",
          "server_role": null,
          "power": {
            "power_switch": true,
            "max_watts": 0,
            "poe_budget_watts": 0,
            "battery_pct": 100.0,
            "tripped": false
          }
        },
        {
          "id": 2,
          "kind": "Router",
          "name": "RTR-LEGACY",
          "hostname": "rtr-legacy",
          "position": { "x": 180.0, "y": 0.0 },
          "ports": [
            {
              "id": 2,
              "name": "eth0",
              "mac": "02:AF:10:00:00:02",
              "ip": "192.168.10.1",
              "subnet_mask": "255.255.255.0",
              "link_id": null,
              "admin_up": true
            }
          ],
          "default_gateway": null,
          "server_role": null,
          "power": {
            "power_switch": true,
            "max_watts": 0,
            "poe_budget_watts": 0,
            "battery_pct": 100.0,
            "tripped": false
          }
        }
      ],
      "links": [
        {
          "id": 1,
          "node_a": 1,
          "port_a": 1,
          "node_b": 2,
          "port_b": 2,
          "latency_ticks": 12,
          "up": true
        }
      ]
    }"#;

    let mut sim = Simulation::new();
    sim.import_json(legacy_v3)
        .expect("Legacy v3 JSON must deserialize cleanly");
    assert_eq!(sim.devices.len(), 2);
    let pc = sim
        .devices
        .values()
        .find(|d| d.name == "PC-LEGACY")
        .unwrap();
    assert!(!pc.ports[0].dhcp_client, "Legacy v3 ports must default dhcp_client to false");
    assert!(pc.dhcp_server.is_none());
    assert!(pc.dns_server.is_none());
    assert!(pc.dns_server_ip.is_none());

    // Legacy SimEvent JSON without quick_fix field must deserialize with quick_fix = None
    let legacy_ev_json = r#"{
      "id": 1,
      "tick": 10,
      "src_ip": "192.168.1.10",
      "dst_ip": "192.168.1.20",
      "protocol": "ICMP-REQ",
      "node_id": 1,
      "node_name": "PC-1",
      "port_name": "eth0",
      "action": "Generated",
      "reason": "Sent",
      "visual": "IcmpRequest"
    }"#;
    let ev: SimEvent = serde_json::from_str(legacy_ev_json).unwrap();
    assert!(ev.quick_fix.is_none());

    // If real user legacy v3 topology exists on disk, verify it loads cleanly too
    let disk_path =
        std::path::Path::new("/home/Mafuyu/Downloads/Data/Packet Forge/basic cloud storage data center.json");
    if disk_path.exists() {
        let raw = std::fs::read_to_string(disk_path).expect("read legacy disk JSON");
        let mut disk_sim = Simulation::new();
        disk_sim
            .import_json(&raw)
            .expect("Disk legacy v3 topology must deserialize cleanly");
        assert!(!disk_sim.devices.is_empty());
        assert!(disk_sim
            .devices
            .values()
            .all(|d| d.ports.iter().all(|p| !p.dhcp_client)));
    }
}

#[test]
fn test_vlan_same_vlan_ping_succeeds_and_cross_vlan_isolated() {
    use crate::PortVlanMode;

    // Verify PortVlanMode helper labels & allow rules
    assert_eq!(PortVlanMode::default(), PortVlanMode::Access(1));
    assert_eq!(PortVlanMode::Access(1).short_label(), "V1");
    assert_eq!(PortVlanMode::Access(10).short_label(), "V10");
    assert_eq!(PortVlanMode::Access(20).short_label(), "V20");
    assert_eq!(PortVlanMode::trunk_all().short_label(), "TRK");
    assert_eq!(PortVlanMode::Access(1).display_label(), "VLAN 1 (Default)");
    assert_eq!(PortVlanMode::Access(10).display_label(), "VLAN 10 (Staff)");
    assert_eq!(PortVlanMode::Access(20).display_label(), "VLAN 20 (Cameras)");
    assert_eq!(PortVlanMode::Access(30).display_label(), "VLAN 30 (Guest)");
    assert_eq!(PortVlanMode::Access(99).display_label(), "VLAN 99 (Mgmt)");
    assert_eq!(PortVlanMode::Access(42).display_label(), "VLAN 42");
    assert_eq!(PortVlanMode::trunk_all().display_label(), "Trunk (All)");
    let restricted = PortVlanMode::Trunk {
        native: 1,
        allowed: vec![10, 20],
    };
    assert_eq!(restricted.display_label(), "Trunk (10,20)");
    assert!(restricted.allows_vlan(10));
    assert!(restricted.allows_vlan(20));
    assert!(!restricted.allows_vlan(30));
    assert!(PortVlanMode::trunk_all().allows_vlan(99));

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-300.0, 0.0));
    let sw = sim.add_device(NodeKind::Switch, Vec2::new(0.0, 0.0));
    let pc1 = sim.add_device(NodeKind::Pc, Vec2::new(-180.0, -100.0));
    let pc2 = sim.add_device(NodeKind::Pc, Vec2::new(-180.0, 100.0));
    let pc3 = sim.add_device(NodeKind::Pc, Vec2::new(180.0, 0.0));

    sim.connect_power(mains, sw).unwrap();
    sim.connect_power(mains, pc1).unwrap();
    sim.connect_power(mains, pc2).unwrap();
    sim.connect_power(mains, pc3).unwrap();

    // Put all 3 PCs on the same IPv4 subnet so only L2 VLAN boundaries separate them!
    sim.device_mut(pc1).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 10, 10, 10), Ipv4Addr::MASK_24);
    sim.device_mut(pc2).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 10, 10, 20), Ipv4Addr::MASK_24);
    sim.device_mut(pc3).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 10, 10, 30), Ipv4Addr::MASK_24);

    // SW ports: fa0/1 -> VLAN 10 (PC-1), fa0/2 -> VLAN 10 (PC-2), fa0/3 -> VLAN 20 (PC-3)
    {
        let sw_dev = sim.device_mut(sw).unwrap();
        sw_dev.ports[0].vlan_mode = PortVlanMode::Access(10);
        sw_dev.ports[1].vlan_mode = PortVlanMode::Access(10);
        sw_dev.ports[2].vlan_mode = PortVlanMode::Access(20);
    }

    let sw_p0 = sim.device(sw).unwrap().ports[0].id;
    let sw_p1 = sim.device(sw).unwrap().ports[1].id;
    let sw_p2 = sim.device(sw).unwrap().ports[2].id;
    let pc1_p0 = sim.device(pc1).unwrap().ports[0].id;
    let pc2_p0 = sim.device(pc2).unwrap().ports[0].id;
    let pc3_p0 = sim.device(pc3).unwrap().ports[0].id;

    sim.connect_ports(pc1, pc1_p0, sw, sw_p0).unwrap();
    sim.connect_ports(pc2, pc2_p0, sw, sw_p1).unwrap();
    sim.connect_ports(pc3, pc3_p0, sw, sw_p2).unwrap();

    // 1. Same-VLAN ping (PC-1 -> PC-2 on VLAN 10) succeeds!
    sim.send_ping(pc1, Ipv4Addr::new(10, 10, 10, 20)).unwrap();
    sim.step_n(120);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
        }),
        "Same-VLAN ping (VLAN 10 -> VLAN 10) must succeed"
    );

    let pc1_mac = sim.device(pc1).unwrap().ports[0].mac;
    let pc2_mac = sim.device(pc2).unwrap().ports[0].mac;
    let pc3_mac = sim.device(pc3).unwrap().ports[0].mac;
    assert_eq!(sim.device(sw).unwrap().mac_table.lookup(10, pc1_mac), Some(sw_p0));
    assert_eq!(sim.device(sw).unwrap().mac_table.lookup(10, pc2_mac), Some(sw_p1));
    assert_eq!(sim.device(sw).unwrap().mac_table.lookup(20, pc1_mac), None);

    // CLI `mac` command displays the VLAN column cleanly (pure ASCII)
    let mac_out = execute_command(&mut sim, sw, "mac").join("\n");
    assert!(mac_out.contains("VLAN") && mac_out.contains("10"));
    assert!(mac_out.is_ascii());

    // 2. Cross-VLAN ping (PC-1 on VLAN 10 -> PC-3 on VLAN 20) is strictly isolated!
    sim.events.clear();
    sim.send_ping(pc1, Ipv4Addr::new(10, 10, 10, 30)).unwrap();
    sim.step_n(140);
    assert!(
        !sim.events.iter().any(|e| e.node_id == pc3),
        "PC-3 on VLAN 20 must never receive frames from VLAN 10"
    );
    assert!(
        !sim.events.iter().any(|e| {
            e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
        }),
        "Cross-VLAN ping without a router must not succeed"
    );
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == pc1 && e.action == SimAction::TimedOut),
        "PC-1 ARP for isolated VLAN 20 host should time out"
    );
    assert_eq!(sim.device(sw).unwrap().mac_table.lookup(10, pc3_mac), None);
}

#[test]
fn test_router_on_a_stick_inter_vlan_routing_and_per_vlan_dhcp() {
    use crate::{DnsServerConfig, PortVlanMode};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, 0.0));
    let rtr = sim.add_device(NodeKind::Router, Vec2::new(0.0, -140.0));
    let sw = sim.add_device(NodeKind::Switch, Vec2::new(0.0, 40.0));
    let pc10 = sim.add_device(NodeKind::Pc, Vec2::new(-180.0, 180.0));
    let pc20 = sim.add_device(NodeKind::Pc, Vec2::new(180.0, 180.0));

    sim.connect_power(mains, rtr).unwrap();
    sim.connect_power(mains, sw).unwrap();
    sim.connect_power(mains, pc10).unwrap();
    sim.connect_power(mains, pc20).unwrap();

    // Non-L3 device rejects add_vlan_gateway
    let sw_p0 = sim.device(sw).unwrap().ports[0].id;
    assert!(sim
        .add_vlan_gateway(sw, sw_p0, 10, Ipv4Addr::new(10, 10, 10, 1), Ipv4Addr::MASK_24, true)
        .is_err());
    assert!(sim.device(rtr).unwrap().supports_vlan_subinterfaces());
    assert!(!sim.device(sw).unwrap().supports_vlan_subinterfaces());

    // Enable DNS on RTR-1 and configure Router-on-a-Stick VLAN 10 & VLAN 20 gateways with DHCP on eth0
    sim.device_mut(rtr).unwrap().dns_server = Some(DnsServerConfig::default_enabled());
    let rtr_eth0 = sim.device(rtr).unwrap().ports[0].id;
    let msg10 = sim
        .add_vlan_gateway(
            rtr,
            rtr_eth0,
            10,
            Ipv4Addr::new(10, 10, 10, 1),
            Ipv4Addr::MASK_24,
            true,
        )
        .unwrap();
    let msg20 = sim
        .add_vlan_gateway(
            rtr,
            rtr_eth0,
            20,
            Ipv4Addr::new(10, 10, 20, 1),
            Ipv4Addr::MASK_24,
            true,
        )
        .unwrap();
    assert!(msg10.contains("VLAN 10") && msg10.contains("10.10.10.1/24"));
    assert!(msg20.contains("VLAN 20") && msg20.contains("10.10.20.1/24"));
    assert_eq!(sim.device(rtr).unwrap().ports[0].vlan_mode, PortVlanMode::trunk_all());
    assert_eq!(sim.device(rtr).unwrap().ports[0].sub_interfaces.len(), 2);

    // Configure SW-1 ports: fa0/1 -> Access(10), fa0/2 -> Access(20), fa0/3 -> Trunk (All)
    {
        let sw_dev = sim.device_mut(sw).unwrap();
        sw_dev.ports[0].vlan_mode = PortVlanMode::Access(10);
        sw_dev.ports[1].vlan_mode = PortVlanMode::Access(20);
        sw_dev.ports[2].vlan_mode = PortVlanMode::trunk_all();
    }
    let sw_fa1 = sim.device(sw).unwrap().ports[0].id;
    let sw_fa2 = sim.device(sw).unwrap().ports[1].id;
    let sw_fa3 = sim.device(sw).unwrap().ports[2].id;
    let pc10_p0 = sim.device(pc10).unwrap().ports[0].id;
    let pc20_p0 = sim.device(pc20).unwrap().ports[0].id;

    // Connect single Trunk cable between SW-1 and RTR-1, then connect DHCP-client PCs
    sim.connect_ports(sw, sw_fa3, rtr, rtr_eth0).unwrap();
    sim.connect_ports(pc10, pc10_p0, sw, sw_fa1).unwrap();
    sim.connect_ports(pc20, pc20_p0, sw, sw_fa2).unwrap();

    // Advance ticks so both PCs receive per-VLAN DHCP leases over the Trunk!
    sim.step_n(160);
    assert_eq!(
        sim.device(pc10).unwrap().ports[0].ip,
        Some(Ipv4Addr::new(10, 10, 10, 100))
    );
    assert_eq!(
        sim.device(pc10).unwrap().default_gateway,
        Some(Ipv4Addr::new(10, 10, 10, 1))
    );
    assert_eq!(
        sim.device(pc10).unwrap().dns_server_ip,
        Some(Ipv4Addr::new(10, 10, 10, 1))
    );
    assert_eq!(
        sim.device(pc20).unwrap().ports[0].ip,
        Some(Ipv4Addr::new(10, 10, 20, 100))
    );
    assert_eq!(
        sim.device(pc20).unwrap().default_gateway,
        Some(Ipv4Addr::new(10, 10, 20, 1))
    );
    assert_eq!(
        sim.device(pc20).unwrap().dns_server_ip,
        Some(Ipv4Addr::new(10, 10, 20, 1))
    );

    // Inter-VLAN ping over the single Trunk cable: PC-1 (VLAN 10) <-> PC-2 (VLAN 20)
    sim.send_ping_between_nodes(pc10, pc20).unwrap();
    sim.step_n(220);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc20 && e.protocol == "ICMP-REQ" && e.action == SimAction::Delivered
        }),
        "Expected ICMP-REQ delivered to VLAN 20 host via Router-on-a-Stick"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc10 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
        }),
        "Expected ICMP-REP delivered back to VLAN 10 host via Router-on-a-Stick"
    );

    // Per-VLAN DNS resolution over Trunk: PC-1 resolves `pc-2` via 10.10.10.1!
    sim.send_nslookup(pc10, "pc-2").unwrap();
    sim.step_n(120);
    let term = sim.device(pc10).unwrap().terminal_lines.join("\n");
    assert!(
        term.contains("Address: 10.10.20.100"),
        "Expected per-VLAN DNS resolution to find PC-2:\n{term}"
    );

    // reset_runtime_state clears per-VLAN DHCP leases on every sub-interface
    assert_eq!(
        sim.device(rtr).unwrap().ports[0].sub_interfaces[0]
            .dhcp_pool
            .as_ref()
            .unwrap()
            .leases
            .len(),
        1
    );
    sim.reset_runtime_state();
    assert!(sim.device(rtr).unwrap().ports[0].sub_interfaces[0]
        .dhcp_pool
        .as_ref()
        .unwrap()
        .leases
        .is_empty());
    assert!(sim.device(rtr).unwrap().ports[0].sub_interfaces[1]
        .dhcp_pool
        .as_ref()
        .unwrap()
        .leases
        .is_empty());
}

#[test]
fn test_stp_three_switch_triangle_storm_detection_quickfix_and_failover() {
    use crate::{FaultTarget, PacketVisualKind, PortStpRole, QuickFix};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-360.0, 0.0));
    let pdu = sim.add_device(NodeKind::Pdu, Vec2::new(-220.0, 0.0));
    let sw1 = sim.add_device(NodeKind::Switch, Vec2::new(0.0, -120.0));
    let sw2 = sim.add_device(NodeKind::Switch, Vec2::new(-120.0, 80.0));
    let sw3 = sim.add_device(NodeKind::Switch, Vec2::new(120.0, 80.0));
    let pc1 = sim.add_device(NodeKind::Pc, Vec2::new(0.0, -240.0));
    let pc2 = sim.add_device(NodeKind::Pc, Vec2::new(-240.0, 180.0));
    let pc3 = sim.add_device(NodeKind::Pc, Vec2::new(240.0, 180.0));

    sim.connect_power(mains, pdu).unwrap();
    for nid in [sw1, sw2, sw3, pc1, pc2, pc3] {
        sim.connect_power(pdu, nid).unwrap();
    }

    sim.device_mut(pc1).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 50, 10), Ipv4Addr::MASK_24);
    sim.device_mut(pc2).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 50, 20), Ipv4Addr::MASK_24);
    sim.device_mut(pc3).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 50, 30), Ipv4Addr::MASK_24);

    // Wire 3-switch triangle: SW-1 <-> SW-2 <-> SW-3 <-> SW-1
    let sw1_p0 = sim.device(sw1).unwrap().ports[0].id;
    let sw1_p1 = sim.device(sw1).unwrap().ports[1].id;
    let sw1_p2 = sim.device(sw1).unwrap().ports[2].id;
    let sw2_p0 = sim.device(sw2).unwrap().ports[0].id;
    let sw2_p1 = sim.device(sw2).unwrap().ports[1].id;
    let sw2_p2 = sim.device(sw2).unwrap().ports[2].id;
    let sw3_p0 = sim.device(sw3).unwrap().ports[0].id;
    let sw3_p1 = sim.device(sw3).unwrap().ports[1].id;
    let sw3_p2 = sim.device(sw3).unwrap().ports[2].id;
    let pc1_p0 = sim.device(pc1).unwrap().ports[0].id;
    let pc2_p0 = sim.device(pc2).unwrap().ports[0].id;
    let pc3_p0 = sim.device(pc3).unwrap().ports[0].id;

    let _l12 = sim.connect_ports(sw1, sw1_p0, sw2, sw2_p0).unwrap();
    let _l23 = sim.connect_ports(sw2, sw2_p1, sw3, sw3_p0).unwrap();
    assert!(sim.active_storm_loops.is_empty(), "Chain of 3 switches has no loop");

    let l13 = sim.connect_ports(sw1, sw1_p1, sw3, sw3_p1).unwrap();
    sim.connect_ports(pc1, pc1_p0, sw1, sw1_p2).unwrap();
    sim.connect_ports(pc2, pc2_p0, sw2, sw2_p2).unwrap();
    sim.connect_ports(pc3, pc3_p0, sw3, sw3_p2).unwrap();

    // 1. Unblocked loop detected immediately with critical fault & EnableStpOnSwitches QuickFix
    assert_eq!(sim.active_storm_loops.len(), 1);
    assert_eq!(sim.active_storm_loops[0].switch_nodes, vec![sw1, sw2, sw3]);
    assert_eq!(sim.active_storm_loops[0].loop_links.len(), 3);

    let storm_fault = sim
        .collect_faults()
        .into_iter()
        .find(|f| {
            f.is_critical
                && f.target == FaultTarget::Node(sw1)
                && f.title == "Switch loop / broadcast storm detected between SW-1 and SW-2"
                && matches!(f.quick_fix, Some(QuickFix::EnableStpOnSwitches { .. }))
        })
        .expect("Expected critical broadcast storm fault with EnableStpOnSwitches QuickFix");

    // 2. Runtime broadcast storm stays strictly bounded (never blows up in_flight!)
    sim.send_ping(pc1, Ipv4Addr::new(192, 168, 50, 99)).unwrap(); // broadcasts ARP Request
    let mut max_in_flight = 0usize;
    let mut saw_visual_drop = false;
    for _ in 0..120 {
        sim.step();
        max_in_flight = max_in_flight.max(sim.in_flight.len());
        if !sim.visual_drops.is_empty() {
            saw_visual_drop = true;
        }
    }
    assert!(
        max_in_flight <= 16,
        "Broadcast storm must be strictly capped (observed max_in_flight={max_in_flight})"
    );
    assert!(sim.in_flight.is_empty(), "Capped storm frames must drain cleanly");
    assert!(saw_visual_drop, "Expected VisualDrop emitted on looping switch");
    assert!(
        sim.events.iter().any(|e| {
            e.action == SimAction::Dropped
                && e.visual == PacketVisualKind::ErrorOrDrop
                && e.reason.contains("Switch loop / broadcast storm detected between SW-1 and SW-2")
                && matches!(e.quick_fix, Some(QuickFix::EnableStpOnSwitches { .. }))
        }),
        "Expected storm drop SimEvent with EnableStpOnSwitches QuickFix"
    );

    // 3. Apply QuickFix::EnableStpOnSwitches -> elects SW-1 Root & blocks EXACTLY 1 redundant port!
    let fix = storm_fault.quick_fix.unwrap();
    let msg = sim.apply_quick_fix(fix).unwrap();
    assert!(msg.contains("Enabled STP"));
    assert!(sim.active_storm_loops.is_empty());
    assert!(
        !sim.collect_faults()
            .iter()
            .any(|f| f.title.contains("broadcast storm")),
        "Storm fault must clear once STP is enabled"
    );

    assert!(sim.device(sw1).unwrap().stp_is_root);
    assert!(!sim.device(sw2).unwrap().stp_is_root);
    assert!(!sim.device(sw3).unwrap().stp_is_root);
    assert_eq!(sim.device(sw2).unwrap().stp_root_bridge, Some(sw1));
    assert_eq!(sim.device(sw3).unwrap().stp_root_bridge, Some(sw1));

    let blocked_ports: Vec<(crate::NodeId, crate::PortId)> = [sw1, sw2, sw3]
        .iter()
        .flat_map(|&nid| {
            sim.device(nid)
                .unwrap()
                .ports
                .iter()
                .filter(|p| p.stp_role.is_blocking())
                .map(move |p| (nid, p.id))
        })
        .collect();
    assert_eq!(
        blocked_ports.len(),
        1,
        "3-switch triangle with STP must block EXACTLY 1 port, found: {blocked_ports:?}"
    );
    assert_eq!(blocked_ports[0], (sw3, sw3_p0));
    assert_eq!(PortStpRole::Blocking.short_code(), "BLK");
    assert_eq!(PortStpRole::Root.short_code(), "ROOT");
    assert_eq!(PortStpRole::Designated.short_code(), "DESG");
    assert_eq!(PortStpRole::Forwarding.short_code(), "FWD");

    // Ping succeeds cleanly across the STP-protected triangle!
    // (3 hops * 12 ticks = 36 ticks/way; ARP req/rep + ICMP req/rep = 144 ticks)
    sim.events.clear();
    sim.send_ping(pc1, Ipv4Addr::new(192, 168, 50, 30)).unwrap();
    sim.step_n(180);
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
    }));
    assert!(!sim.events.iter().any(|e| e.reason.contains("broadcast storm")));

    // 4. Failover via link disconnect: cut SW-1 <-> SW-3 -> SW-3:fa0/1 flips Blocking -> Root!
    sim.disconnect_link(l13);
    assert_eq!(
        sim.device(sw3).unwrap().port(sw3_p0).unwrap().stp_role,
        PortStpRole::Root
    );
    let blocked_after_cut: usize = [sw1, sw2, sw3]
        .iter()
        .flat_map(|&nid| sim.device(nid).unwrap().ports.iter())
        .filter(|p| p.stp_role.is_blocking())
        .count();
    assert_eq!(blocked_after_cut, 0, "Redundant port must unblock on active link cut");

    // Also test cold-ARP ping across the 4-hop failover path (PC-1 -> SW-1 -> SW-2 -> SW-3 -> PC-3)!
    sim.device_mut(pc1).unwrap().arp_cache.clear();
    sim.events.clear();
    sim.send_ping(pc1, Ipv4Addr::new(192, 168, 50, 30)).unwrap();
    sim.step_n(220);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
        }),
        "Cold-ARP ping PC-1 -> PC-3 must succeed via SW-1 -> SW-2 -> SW-3 after failover"
    );

    // 5. Failover via Root Bridge power loss: reconnect SW-1 <-> SW-3 (1 port blocks again), then kill SW-1!
    sim.connect_ports(sw1, sw1_p1, sw3, sw3_p1).unwrap();
    assert!(sim.device(sw3).unwrap().port(sw3_p0).unwrap().stp_role.is_blocking());

    sim.device_mut(sw1).unwrap().power.power_switch = false;
    sim.recompute_power_grid(false);
    assert!(!sim.device(sw1).unwrap().is_powered());
    assert!(sim.device(sw2).unwrap().stp_is_root, "SW-2 must become Root when SW-1 loses power");
    assert_eq!(
        sim.device(sw3).unwrap().port(sw3_p0).unwrap().stp_role,
        PortStpRole::Root
    );

    sim.events.clear();
    sim.send_ping(pc2, Ipv4Addr::new(192, 168, 50, 30)).unwrap();
    sim.step_n(180);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc2 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
        }),
        "Ping PC-2 -> PC-3 must succeed immediately after SW-1 power loss failover"
    );

    // 6. Custom STP bridge priority elects SW-3 as Root Bridge
    sim.device_mut(sw1).unwrap().power.power_switch = true;
    sim.device_mut(sw3).unwrap().stp_priority = 4096;
    sim.recompute_power_grid(false);
    assert!(sim.device(sw3).unwrap().stp_is_root);
    assert_eq!(sim.device(sw1).unwrap().stp_root_bridge, Some(sw3));
    assert_eq!(sim.device(sw2).unwrap().stp_root_bridge, Some(sw3));
}

#[test]
fn test_phase2_legacy_v3_json_compat_and_undo_hygiene_topology_eq() {
    use crate::{MacAddr, PortStpRole, PortVlanMode};

    // 1. Legacy v3 JSON (including legacy mac_table key, omitting all Phase 2 fields)
    let legacy_v3 = r#"{
      "version": 3,
      "name": "legacy-v3-phase2-compat",
      "racks": [],
      "devices": [
        {
          "id": 1,
          "kind": "Switch",
          "name": "SW-LEGACY",
          "hostname": "sw-legacy",
          "position": { "x": 0.0, "y": 0.0 },
          "ports": [
            {
              "id": 1,
              "name": "fa0/1",
              "mac": "02:AF:10:00:00:01",
              "ip": null,
              "subnet_mask": null,
              "link_id": null,
              "admin_up": true
            }
          ],
          "default_gateway": null,
          "server_role": null,
          "mac_table": { "entries": {} },
          "power": {
            "power_switch": true,
            "max_watts": 0,
            "poe_budget_watts": 0,
            "battery_pct": 100.0,
            "tripped": false
          }
        },
        {
          "id": 2,
          "kind": "Router",
          "name": "RTR-LEGACY",
          "hostname": "rtr-legacy",
          "position": { "x": 200.0, "y": 0.0 },
          "ports": [
            {
              "id": 2,
              "name": "eth0",
              "mac": "02:AF:10:00:00:02",
              "ip": "192.168.1.1",
              "subnet_mask": "255.255.255.0",
              "link_id": null,
              "admin_up": true
            }
          ],
          "default_gateway": null,
          "server_role": null,
          "power": {
            "power_switch": true,
            "max_watts": 0,
            "poe_budget_watts": 0,
            "battery_pct": 100.0,
            "tripped": false
          }
        }
      ],
      "links": []
    }"#;

    let mut sim = Simulation::new();
    sim.import_json(legacy_v3)
        .expect("Legacy v3 JSON with mac_table and no Phase 2 fields must load cleanly");

    let sw = sim.devices.values().find(|d| d.name == "SW-LEGACY").unwrap();
    assert_eq!(sw.ports[0].vlan_mode, PortVlanMode::Access(1));
    assert!(sw.ports[0].sub_interfaces.is_empty());
    assert!(!sw.stp_enabled);
    assert_eq!(sw.stp_priority, 32768);
    assert_eq!(sw.ports[0].stp_role, PortStpRole::Forwarding);

    let rtr = sim.devices.values().find(|d| d.name == "RTR-LEGACY").unwrap();
    assert_eq!(rtr.ports[0].vlan_mode, PortVlanMode::Access(1));
    assert!(rtr.ports[0].sub_interfaces.is_empty());

    // 2. Undo hygiene (`TopologySnapshot::topology_eq`)
    let sw_id = sim.devices.values().find(|d| d.name == "SW-LEGACY").unwrap().id;
    let rtr_id = sim.devices.values().find(|d| d.name == "RTR-LEGACY").unwrap().id;
    let rtr_p0 = sim.device(rtr_id).unwrap().ports[0].id;
    sim.add_vlan_gateway(
        rtr_id,
        rtr_p0,
        10,
        Ipv4Addr::new(10, 10, 10, 1),
        Ipv4Addr::MASK_24,
        true,
    )
    .unwrap();

    let snap_base = sim.snapshot();

    // Mutating runtime-only fields (stp_role, stp_is_root, stp_root_bridge, mac_table, sub_interface DHCP leases)
    // MUST NOT mark topology dirty!
    {
        let sw_mut = sim.device_mut(sw_id).unwrap();
        let sw_p0 = sw_mut.ports[0].id;
        sw_mut.stp_is_root = true;
        sw_mut.stp_root_bridge = Some(sw_id);
        sw_mut.ports[0].stp_role = PortStpRole::Blocking;
        sw_mut
            .mac_table
            .learn(10, MacAddr::new(0x02, 0x00, 0x00, 0x00, 0x00, 0x99), sw_p0, 42);
    }
    sim.device_mut(rtr_id).unwrap().ports[0].sub_interfaces[0]
        .dhcp_pool
        .as_mut()
        .unwrap()
        .leases
        .insert(
            MacAddr::new(0x02, 0x00, 0x00, 0x00, 0x00, 0x99),
            Ipv4Addr::new(10, 10, 10, 100),
        );
    assert!(
        snap_base.topology_eq(&sim.snapshot()),
        "Runtime STP/MAC/sub-interface DHCP lease changes must not pollute topology_eq()"
    );

    // Mutating editable Phase 2 config fields MUST be detected by topology_eq()!
    sim.device_mut(sw_id).unwrap().ports[0].vlan_mode = PortVlanMode::Access(20);
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(sw_id).unwrap().ports[0].vlan_mode = PortVlanMode::Access(1);
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(sw_id).unwrap().stp_enabled = true;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(sw_id).unwrap().stp_enabled = false;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(sw_id).unwrap().stp_priority = 4096;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(sw_id).unwrap().stp_priority = 32768;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(rtr_id).unwrap().ports[0].sub_interfaces[0].ip = Ipv4Addr::new(10, 10, 10, 254);
    assert!(!snap_base.topology_eq(&sim.snapshot()));

    // 3. Full JSON round-trip preserves Phase 2 config while omitting runtime MAC/STP/leases!
    sim.device_mut(sw_id).unwrap().ports[0].vlan_mode = PortVlanMode::Access(20);
    sim.device_mut(sw_id).unwrap().stp_enabled = true;
    sim.device_mut(sw_id).unwrap().stp_priority = 4096;
    let json = sim.export_json("phase2-roundtrip").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&json).unwrap();
    let sw_re = reloaded.device(sw_id).unwrap();
    assert_eq!(sw_re.ports[0].vlan_mode, PortVlanMode::Access(20));
    assert!(sw_re.stp_enabled);
    assert_eq!(sw_re.stp_priority, 4096);
    assert!(sw_re.mac_table.entries.is_empty());

    let rtr_re = reloaded.device(rtr_id).unwrap();
    assert_eq!(rtr_re.ports[0].vlan_mode, PortVlanMode::trunk_all());
    assert_eq!(rtr_re.ports[0].sub_interfaces.len(), 1);
    assert_eq!(rtr_re.ports[0].sub_interfaces[0].vlan_id, 10);
    assert_eq!(
        rtr_re.ports[0].sub_interfaces[0].ip,
        Ipv4Addr::new(10, 10, 10, 254)
    );
    assert!(rtr_re.ports[0].sub_interfaces[0]
        .dhcp_pool
        .as_ref()
        .unwrap()
        .leases
        .is_empty());
}

#[test]
fn test_phase3_load_balancer_round_robin_least_load_and_power_failover() {
    use crate::{LoadBalancerAlgorithm, PacketVisualKind, ServerRole, TrafficKind};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, 0.0));
    let brk = sim.add_device(NodeKind::CircuitBreaker, Vec2::new(-180.0, 0.0));
    let rack = sim.add_rack(Some("LB-RACK".into()), Vec2::new(60.0, 0.0), 8);
    let sw = sim.add_device_in_rack(NodeKind::Switch, rack, 1).unwrap();
    let lb = sim.add_device_in_rack(NodeKind::LoadBalancer, rack, 2).unwrap();
    let web1 = sim.add_server_in_rack(ServerRole::Web, rack, 3).unwrap();
    let web2 = sim.add_server_in_rack(ServerRole::Web, rack, 4).unwrap();
    let pc = sim.add_device(NodeKind::Pc, Vec2::new(-180.0, 140.0));

    // Power wiring: Mains -> Breaker panel; WEB-1 on CB-1 so tripping/switching CB-1 kills only WEB-1
    sim.connect_power(mains, brk).unwrap();
    sim.connect_power_on_circuit(brk, web1, Some(1)).unwrap();
    sim.connect_power_on_circuit(brk, web2, Some(2)).unwrap();
    sim.connect_power_on_circuit(brk, lb, Some(3)).unwrap();
    sim.connect_power_on_circuit(brk, sw, Some(4)).unwrap();
    sim.connect_power_on_circuit(brk, pc, Some(5)).unwrap();

    let vip = Ipv4Addr::new(192, 168, 1, 100);
    let web1_ip = Ipv4Addr::new(192, 168, 1, 21);
    let web2_ip = Ipv4Addr::new(192, 168, 1, 22);

    sim.device_mut(pc).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 1, 10), Ipv4Addr::MASK_24);
    sim.device_mut(lb).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 1, 5), Ipv4Addr::MASK_24);
    sim.device_mut(lb)
        .unwrap()
        .lb_config
        .as_mut()
        .expect("LoadBalancer gets default lb_config")
        .vip = Some(vip);
    sim.device_mut(web1).unwrap().ports[0].set_static_ip(web1_ip, Ipv4Addr::MASK_24);
    sim.device_mut(web2).unwrap().ports[0].set_static_ip(web2_ip, Ipv4Addr::MASK_24);

    let pc_p0 = sim.device(pc).unwrap().ports[0].id;
    let lb_p0 = sim.device(lb).unwrap().ports[0].id;
    let w1_p0 = sim.device(web1).unwrap().ports[0].id;
    let w2_p0 = sim.device(web2).unwrap().ports[0].id;
    let sw_p0 = sim.device(sw).unwrap().ports[0].id;
    let sw_p1 = sim.device(sw).unwrap().ports[1].id;
    let sw_p2 = sim.device(sw).unwrap().ports[2].id;
    let sw_p3 = sim.device(sw).unwrap().ports[3].id;

    sim.connect_ports(pc, pc_p0, sw, sw_p0).unwrap();
    sim.connect_ports(lb, lb_p0, sw, sw_p1).unwrap();
    sim.connect_ports(web1, w1_p0, sw, sw_p2).unwrap();
    sim.connect_ports(web2, w2_p0, sw, sw_p3).unwrap();

    // 1. Auto-discover backends finds both WEB-1 and WEB-2 (excluding LB's own IP/VIP) and probes them healthy
    let count = sim.discover_lb_backends(lb).unwrap();
    assert_eq!(count, 2);
    {
        let cfg = sim.device(lb).unwrap().lb_config.as_ref().unwrap();
        assert_eq!(cfg.backends, vec![web1_ip, web2_ip]);
        assert_eq!(cfg.healthy.get(&web1_ip), Some(&true));
        assert_eq!(cfg.healthy.get(&web2_ip), Some(&true));
    }

    // 2. Round-Robin balances 4 HTTP requests evenly (2 to WEB-1, 2 to WEB-2) and replies return from VIP
    for _ in 0..4 {
        sim.send_traffic_packet(pc, vip, TrafficKind::HttpWeb, 15.0, None)
            .unwrap();
        sim.step_n(120);
    }

    {
        let cfg = sim.device(lb).unwrap().lb_config.as_ref().unwrap();
        assert_eq!(cfg.request_counts.get(&web1_ip), Some(&2));
        assert_eq!(cfg.request_counts.get(&web2_ip), Some(&2));
    }
    let w1_delivered = sim
        .events
        .iter()
        .filter(|e| e.node_id == web1 && e.protocol == "HTTP" && e.action == SimAction::Delivered)
        .count();
    let w2_delivered = sim
        .events
        .iter()
        .filter(|e| e.node_id == web2 && e.protocol == "HTTP" && e.action == SimAction::Delivered)
        .count();
    let pc_replies = sim
        .events
        .iter()
        .filter(|e| {
            e.node_id == pc
                && e.protocol == "HTTP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == vip.to_string()
                && e.visual == PacketVisualKind::Http
        })
        .count();
    assert_eq!(w1_delivered, 2, "Expected 2 HTTP requests delivered to WEB-1");
    assert_eq!(w2_delivered, 2, "Expected 2 HTTP requests delivered to WEB-2");
    assert_eq!(pc_replies, 4, "Expected all 4 HTTP replies transparently returned from VIP");

    // 3. Open branch breaker CB-1 (cuts power to WEB-1) -> health immediately turns false, 100% fails over to WEB-2!
    sim.toggle_breaker_circuit(brk, 1).unwrap();
    assert!(!sim.device(web1).unwrap().is_powered());
    assert_eq!(
        sim.device(lb)
            .unwrap()
            .lb_config
            .as_ref()
            .unwrap()
            .healthy
            .get(&web1_ip),
        Some(&false)
    );
    assert_eq!(
        sim.device(lb)
            .unwrap()
            .lb_config
            .as_ref()
            .unwrap()
            .healthy
            .get(&web2_ip),
        Some(&true)
    );

    sim.events.clear();
    for _ in 0..4 {
        sim.send_traffic_packet(pc, vip, TrafficKind::HttpWeb, 15.0, None)
            .unwrap();
        sim.step_n(120);
    }

    {
        let cfg = sim.device(lb).unwrap().lb_config.as_ref().unwrap();
        assert_eq!(cfg.request_counts.get(&web1_ip), Some(&2), "Dead WEB-1 must receive 0 new requests");
        assert_eq!(cfg.request_counts.get(&web2_ip), Some(&6), "Healthy WEB-2 must absorb 100% of failover traffic");
    }
    let pc_failover_replies = sim
        .events
        .iter()
        .filter(|e| {
            e.node_id == pc
                && e.protocol == "HTTP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == vip.to_string()
        })
        .count();
    assert_eq!(pc_failover_replies, 4);

    // 4. Also verify ICMP ping to VIP works and LeastLoad picks recovered WEB-1 (count 2 < 6)
    sim.toggle_breaker_circuit(brk, 1).unwrap();
    assert!(sim.device(web1).unwrap().is_powered());
    sim.device_mut(lb)
        .unwrap()
        .lb_config
        .as_mut()
        .unwrap()
        .algorithm = LoadBalancerAlgorithm::LeastLoad;
    sim.events.clear();
    sim.send_ping(pc, vip).unwrap();
    sim.step_n(160);
    assert_eq!(
        sim.device(lb)
            .unwrap()
            .lb_config
            .as_ref()
            .unwrap()
            .request_counts
            .get(&web1_ip),
        Some(&3),
        "LeastLoad should route next request to recovered WEB-1 (2 < 6)"
    );
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc
            && e.protocol == "ICMP-REP"
            && e.action == SimAction::Delivered
            && e.src_ip == vip.to_string()
    }));
}

#[test]
fn test_phase3_one_click_nat_cloud_ping_and_port_forwarding() {
    use crate::{CableColor, PortForwardRule, TrafficKind};

    let mut sim = Simulation::with_starter_topology();
    let rtr = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let web = sim.devices.values().find(|d| d.name == "WEB-SRV").unwrap().id;

    // Add Cloud (default 8.8.8.8/24 on wan0) and patch directly into RTR-1:eth1 (no WAN IP configured!)
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(420.0, -100.0));
    let rtr_eth1 = sim.device(rtr).unwrap().ports[1].id;
    let cloud_wan0 = sim.device(cloud).unwrap().ports[0].id;
    sim.connect_ports_with_color(rtr, rtr_eth1, cloud, cloud_wan0, CableColor::Red)
        .unwrap();

    // 1-Click NAT enabled on RTR-1
    sim.device_mut(rtr).unwrap().firewall.nat_enabled = true;

    // 1. PC-1 (192.168.1.10) pings 8.8.8.8 on Cloud -> NAT translates outbound & returns ICMP Echo Reply!
    sim.send_ping(pc1, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
    sim.step_n(240);

    let cloud_saw_nat_req = sim.events.iter().any(|e| {
        e.node_id == cloud
            && e.protocol == "ICMP-REQ"
            && e.action == SimAction::Delivered
            && e.src_ip != "192.168.1.10"
            && e.dst_ip == "8.8.8.8"
    });
    assert!(
        cloud_saw_nat_req,
        "Cloud must receive masqueraded WAN source IP, not private 192.168.1.10"
    );

    let pc1_got_reply = sim.events.iter().any(|e| {
        e.node_id == pc1
            && e.protocol == "ICMP-REP"
            && e.action == SimAction::Delivered
            && e.src_ip == "8.8.8.8"
            && e.dst_ip == "192.168.1.10"
    });
    assert!(
        pc1_got_reply,
        "PC-1 (192.168.1.10) must receive ICMP Echo Reply back from 8.8.8.8 via 1-Click NAT"
    );

    // 2. Outbound HTTP from PC-1 -> Cloud (8.8.8.8) also completes bidirectionally
    sim.events.clear();
    sim.send_traffic_packet(pc1, Ipv4Addr::new(8, 8, 8, 8), TrafficKind::HttpWeb, 20.0, None)
        .unwrap();
    sim.step_n(220);
    assert!(sim.events.iter().any(|e| {
        e.node_id == cloud && e.protocol == "HTTP" && e.action == SimAction::Delivered
    }));
    assert!(sim.events.iter().any(|e| {
        e.node_id == pc1
            && e.protocol == "HTTP-REP"
            && e.action == SimAction::Delivered
            && e.src_ip == "8.8.8.8"
    }));

    // 3. Explicit WAN IP + Inbound Port Forwarding (203.0.113.2:8080 -> WEB-SRV 192.168.1.20:80)
    let wan_ip = Ipv4Addr::new(203, 0, 113, 2);
    sim.device_mut(rtr).unwrap().ports[1].set_static_ip(wan_ip, Ipv4Addr::MASK_24);
    sim.device_mut(rtr).unwrap().firewall.wan_port = Some(rtr_eth1);
    sim.device_mut(rtr).unwrap().firewall.port_forwards.push(PortForwardRule {
        id: 1,
        enabled: true,
        external_port: 8080,
        internal_ip: Ipv4Addr::new(192, 168, 1, 20),
        internal_port: 80,
        description: "Public Web".into(),
    });

    sim.events.clear();
    sim.send_traffic_packet_to_port(cloud, wan_ip, TrafficKind::HttpWeb, 8080, 20.0, None)
        .unwrap();
    sim.step_n(240);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == web
                && e.protocol == "HTTP"
                && e.action == SimAction::Delivered
                && e.reason.contains("-> :80")
        }),
        "Expected port-forwarded HTTP delivered to WEB-SRV on internal port 80"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == cloud
                && e.protocol == "HTTP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == wan_ip.to_string()
        }),
        "Expected HTTP-REP translated back to WAN IP for Cloud"
    );
}

#[test]
fn test_phase3_ddos_waf_scrubs_flood_and_passes_http() {
    use crate::{CableColor, PacketVisualKind, ServerRole, TrafficKind};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, 0.0));
    let rack = sim.add_rack(Some("EDGE-RACK".into()), Vec2::new(40.0, 0.0), 6);
    let waf = sim.add_device_in_rack(NodeKind::DdosWaf, rack, 1).unwrap();
    let web = sim.add_server_in_rack(ServerRole::Web, rack, 3).unwrap();
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(-260.0, -120.0));

    sim.connect_power(mains, waf).unwrap();
    sim.connect_power(mains, web).unwrap();

    // Default ddos_mitigation is true on DdosWaf
    assert!(sim.device(waf).unwrap().ddos_mitigation);

    {
        let w = sim.device_mut(waf).unwrap();
        w.ports[0].set_static_ip(Ipv4Addr::new(8, 8, 8, 1), Ipv4Addr::MASK_24); // wan0
        w.ports[1].set_static_ip(Ipv4Addr::new(192, 168, 10, 1), Ipv4Addr::MASK_24); // clean0
    }
    let web_ip = Ipv4Addr::new(192, 168, 10, 20);
    {
        let srv = sim.device_mut(web).unwrap();
        srv.ports[0].set_static_ip(web_ip, Ipv4Addr::MASK_24);
        srv.default_gateway = Some(Ipv4Addr::new(192, 168, 10, 1));
    }

    let cloud_wan0 = sim.device(cloud).unwrap().ports[0].id;
    let waf_wan0 = sim.device(waf).unwrap().port_by_name("wan0").unwrap().id;
    let waf_clean0 = sim.device(waf).unwrap().port_by_name("clean0").unwrap().id;
    let web_eth0 = sim.device(web).unwrap().ports[0].id;

    sim.connect_ports_with_color(cloud, cloud_wan0, waf, waf_wan0, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(waf, waf_clean0, web, web_eth0, CableColor::Yellow)
        .unwrap();

    // 1. DdosFlood from Cloud -> WEB-SRV is scrubbed at DdosWaf with exact reason & VisualDrop
    sim.send_traffic_packet(cloud, web_ip, TrafficKind::DdosFlood, 500.0, None)
        .unwrap();
    sim.step_n(120);

    assert!(
        sim.events.iter().any(|e| {
            e.node_id == waf
                && e.action == SimAction::Blocked
                && e.visual == PacketVisualKind::ErrorOrDrop
                && e.reason == "WAF scrubbed DDoS flood"
                && e.protocol == "DDOS"
        }),
        "Expected WAF to block DdosFlood with exact reason 'WAF scrubbed DDoS flood'"
    );
    assert!(
        !sim.events
            .iter()
            .any(|e| e.node_id == web && e.protocol == "DDOS" && e.action == SimAction::Delivered),
        "WEB-SRV must NOT receive scrubbed DDoS flood packets"
    );

    // 2. Legitimate HttpWeb passes cleanly through DdosWaf to WEB-SRV and replies back to Cloud
    sim.events.clear();
    sim.send_traffic_packet(cloud, web_ip, TrafficKind::HttpWeb, 25.0, None)
        .unwrap();
    sim.step_n(160);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == web && e.protocol == "HTTP" && e.action == SimAction::Delivered
        }),
        "Expected legitimate HttpWeb forwarded through WAF to WEB-SRV"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == cloud && e.protocol == "HTTP-REP" && e.action == SimAction::Delivered
        }),
        "Expected HTTP-REP returned cleanly to Cloud"
    );

    // 3. Disabling ddos_mitigation lets DdosFlood reach WEB-SRV
    sim.device_mut(waf).unwrap().ddos_mitigation = false;
    sim.events.clear();
    sim.send_traffic_packet(cloud, web_ip, TrafficKind::DdosFlood, 500.0, None)
        .unwrap();
    sim.step_n(120);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == web && e.protocol == "DDOS" && e.action == SimAction::Delivered
        }),
        "When WAF shield is OFF, DDoS flood should pass through to WEB-SRV"
    );
}

#[test]
fn test_phase3_link_saturation_quickfix_upgrade_and_ambient_traffic() {
    use crate::{CableColor, FaultTarget, PacketVisualKind, QuickFix, TrafficKind};

    // Verify exact CableSpec::bandwidth_mbps across all 6 cable types
    assert_eq!(CableColor::Cyan.spec().bandwidth_mbps, 1000.0);
    assert_eq!(CableColor::Yellow.spec().bandwidth_mbps, 10_000.0);
    assert_eq!(CableColor::Green.spec().bandwidth_mbps, 100.0);
    assert_eq!(CableColor::Violet.spec().bandwidth_mbps, 25_000.0);
    assert_eq!(CableColor::Orange.spec().bandwidth_mbps, 100_000.0);
    assert_eq!(CableColor::Red.spec().bandwidth_mbps, 10_000.0);

    let mut sim = Simulation::with_starter_topology();
    let nas = sim.devices.values().find(|d| d.name == "NAS-1").unwrap().id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let nas_link_id = sim
        .links
        .values()
        .find(|l| (l.node_a == sw1 && l.node_b == nas) || (l.node_a == nas && l.node_b == sw1))
        .unwrap()
        .id;
    assert_eq!(sim.links[&nas_link_id].color, CableColor::Green);

    // 1. Spawn BulkBackup flow (150 Mbps > 100 Mbps Cat5e Green cable to NAS-1)
    let (fid, summary) = sim.spawn_quick_flow(TrafficKind::BulkBackup).unwrap();
    assert!(summary.contains("Bulk Backup"));
    assert_eq!(sim.flows[&fid].rate_mbps, 150.0);

    sim.step_n(140);

    let nas_link = &sim.links[&nas_link_id];
    assert!(
        nas_link.utilization_pct >= 95.0,
        "Expected Cat5e link utilization >= 95%, got {}",
        nas_link.utilization_pct
    );
    assert!(
        nas_link.saturated_drops > 0,
        "Expected saturation drops on 100 Mbps Cat5e link under 150 Mbps backup flow"
    );

    // Saturation drop event must include QuickFix::SwitchLinkCable
    assert!(
        sim.events.iter().any(|e| {
            e.action == SimAction::Dropped
                && e.visual == PacketVisualKind::ErrorOrDrop
                && e.reason.contains("Link saturated")
                && matches!(
                    e.quick_fix,
                    Some(QuickFix::SwitchLinkCable { link, color: CableColor::Yellow })
                    if link == nas_link_id
                )
        }),
        "Expected saturation drop SimEvent with SwitchLinkCable QuickFix"
    );

    // collect_faults() must surface a warning fault with SwitchLinkCable QuickFix
    let sat_fault = sim
        .collect_faults()
        .into_iter()
        .find(|f| {
            f.target == FaultTarget::Link(nas_link_id)
                && !f.is_critical
                && matches!(
                    f.quick_fix,
                    Some(QuickFix::SwitchLinkCable { link, color: CableColor::Yellow })
                    if link == nas_link_id
                )
        })
        .expect("Expected warning SimFault for saturated Cat5e link");

    // 2. Apply QuickFix::SwitchLinkCable -> upgrades to Yellow Cat6A (10 Gbps) and clears saturation!
    sim.apply_quick_fix(sat_fault.quick_fix.unwrap()).unwrap();
    assert_eq!(sim.links[&nas_link_id].color, CableColor::Yellow);
    assert_eq!(sim.links[&nas_link_id].saturated_drops, 0);
    assert!(
        !sim.collect_faults()
            .iter()
            .any(|f| f.target == FaultTarget::Link(nas_link_id) && f.title.contains("Saturated")),
        "Saturation fault must clear immediately on cable upgrade"
    );

    sim.events.clear();
    sim.step_n(80);
    assert_eq!(sim.links[&nas_link_id].saturated_drops, 0);
    assert!(
        sim.links[&nas_link_id].utilization_pct > 0.5 && sim.links[&nas_link_id].utilization_pct < 5.0,
        "Expected ~1.5% utilization on 10G Cat6A link, got {}",
        sim.links[&nas_link_id].utilization_pct
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == nas && e.protocol == "BACKUP" && e.action == SimAction::Delivered
        }),
        "Backup packets must deliver cleanly to NAS-1 after cable upgrade"
    );

    // 3. Disabling the flow decays link utilization cleanly back to 0.0
    sim.set_traffic_flow_enabled(fid, false);
    sim.step_n(90);
    assert_eq!(sim.links[&nas_link_id].current_mbps, 0.0);
    assert_eq!(sim.links[&nas_link_id].utilization_pct, 0.0);

    // 4. Ambient traffic emits bounded light HTTP streams on Starter Topology
    sim.remove_traffic_flow(fid);
    sim.ambient_traffic_enabled = true;
    sim.events.clear();
    sim.step_n(120);
    assert!(
        sim.events.iter().any(|e| e.protocol == "HTTP" && e.action == SimAction::Delivered),
        "Expected ambient traffic to emit HTTP requests from PCs to WEB-SRV"
    );
    assert!(sim.in_flight.len() < 48);
}

#[test]
fn test_phase3_legacy_v3_json_compat_and_undo_hygiene_topology_eq() {
    use crate::{FlowId, LoadBalancerAlgorithm, PortForwardRule, TrafficKind};

    // 1. Legacy v3 JSON omitting all Phase 3 fields loads cleanly with safe defaults
    let legacy_v3 = r#"{
      "version": 3,
      "name": "legacy-v3-phase3-compat",
      "racks": [],
      "devices": [
        {
          "id": 1,
          "kind": "LoadBalancer",
          "name": "LB-LEGACY",
          "hostname": "lb-legacy",
          "position": { "x": 0.0, "y": 0.0 },
          "ports": [
            {
              "id": 1,
              "name": "vip0",
              "mac": "02:AF:10:00:00:11",
              "ip": "192.168.1.5",
              "subnet_mask": "255.255.255.0",
              "link_id": null,
              "admin_up": true
            }
          ],
          "default_gateway": null,
          "server_role": null,
          "power": {
            "power_switch": true,
            "max_watts": 0,
            "poe_budget_watts": 0,
            "battery_pct": 100.0,
            "tripped": false
          }
        },
        {
          "id": 2,
          "kind": "DdosWaf",
          "name": "WAF-LEGACY",
          "hostname": "waf-legacy",
          "position": { "x": 200.0, "y": 0.0 },
          "ports": [
            {
              "id": 2,
              "name": "wan0",
              "mac": "02:AF:10:00:00:12",
              "ip": "203.0.113.1",
              "subnet_mask": "255.255.255.0",
              "link_id": null,
              "admin_up": true
            }
          ],
          "default_gateway": null,
          "server_role": null,
          "firewall": {
            "default_policy": "Allow",
            "rules": []
          },
          "power": {
            "power_switch": true,
            "max_watts": 0,
            "poe_budget_watts": 0,
            "battery_pct": 100.0,
            "tripped": false
          }
        }
      ],
      "links": [
        {
          "id": 1,
          "node_a": 1,
          "port_a": 1,
          "node_b": 2,
          "port_b": 2,
          "latency_ticks": 12,
          "up": true
        }
      ]
    }"#;

    let mut sim = Simulation::new();
    sim.import_json(legacy_v3)
        .expect("Legacy v3 JSON omitting all Phase 3 fields must load cleanly");

    assert!(sim.flows.is_empty());
    assert!(!sim.ambient_traffic_enabled);
    let lb_id = sim.devices.values().find(|d| d.name == "LB-LEGACY").unwrap().id;
    let waf_id = sim.devices.values().find(|d| d.name == "WAF-LEGACY").unwrap().id;
    let link_id = *sim.links.keys().next().unwrap();

    assert!(sim.device(lb_id).unwrap().lb_config.is_some());
    assert!(sim.device(waf_id).unwrap().ddos_mitigation);
    assert!(!sim.device(waf_id).unwrap().firewall.nat_enabled);
    assert!(sim.device(waf_id).unwrap().firewall.wan_port.is_none());
    assert!(sim.device(waf_id).unwrap().firewall.port_forwards.is_empty());
    assert_eq!(sim.links[&link_id].current_mbps, 0.0);
    assert_eq!(sim.links[&link_id].utilization_pct, 0.0);
    assert_eq!(sim.links[&link_id].saturated_drops, 0);

    // 2. Undo hygiene: runtime Phase 3 metrics MUST NOT mark topology_eq() dirty!
    let snap_base = sim.snapshot();
    {
        let link = sim.links.get_mut(&link_id).unwrap();
        link.current_mbps = 750.0;
        link.utilization_pct = 75.0;
        link.saturated_drops = 9;
    }
    {
        let lb_cfg = sim.device_mut(lb_id).unwrap().lb_config.as_mut().unwrap();
        lb_cfg.healthy.insert(Ipv4Addr::new(192, 168, 1, 21), true);
        lb_cfg.request_counts.insert(Ipv4Addr::new(192, 168, 1, 21), 42);
        lb_cfg.rr_cursor = 5;
    }
    assert!(
        snap_base.topology_eq(&sim.snapshot()),
        "Runtime link utilization and LB health/request_counts must NOT pollute topology_eq()"
    );

    // 3. Persistent Phase 3 config edits MUST be detected by topology_eq()!
    let fid = sim.add_traffic_flow(
        "Test Flow".into(),
        lb_id,
        Ipv4Addr::new(203, 0, 113, 1),
        TrafficKind::HttpWeb,
        25.0,
        20,
    );
    assert_eq!(fid, FlowId(1));
    assert_eq!(fid.to_string(), "F1");
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.remove_traffic_flow(fid);
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.ambient_traffic_enabled = true;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.ambient_traffic_enabled = false;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(lb_id).unwrap().lb_config.as_mut().unwrap().vip =
        Some(Ipv4Addr::new(192, 168, 1, 100));
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(lb_id).unwrap().lb_config.as_mut().unwrap().vip = None;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(lb_id)
        .unwrap()
        .lb_config
        .as_mut()
        .unwrap()
        .algorithm = LoadBalancerAlgorithm::LeastLoad;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(lb_id)
        .unwrap()
        .lb_config
        .as_mut()
        .unwrap()
        .algorithm = LoadBalancerAlgorithm::RoundRobin;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(waf_id).unwrap().ddos_mitigation = false;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(waf_id).unwrap().ddos_mitigation = true;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(waf_id).unwrap().firewall.nat_enabled = true;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(waf_id).unwrap().firewall.nat_enabled = false;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(waf_id)
        .unwrap()
        .firewall
        .port_forwards
        .push(PortForwardRule {
            id: 1,
            enabled: true,
            external_port: 443,
            internal_ip: Ipv4Addr::new(192, 168, 1, 20),
            internal_port: 8443,
            description: "HTTPS".into(),
        });
    assert!(!snap_base.topology_eq(&sim.snapshot()));

    // 4. Full JSON round-trip preserves Phase 3 config while skipping runtime metrics
    sim.ambient_traffic_enabled = true;
    sim.add_traffic_flow(
        "Persisted Flow".into(),
        lb_id,
        Ipv4Addr::new(203, 0, 113, 1),
        TrafficKind::VideoStream,
        40.0,
        16,
    );
    {
        let lb_cfg = sim.device_mut(lb_id).unwrap().lb_config.as_mut().unwrap();
        lb_cfg.vip = Some(Ipv4Addr::new(192, 168, 1, 100));
        lb_cfg.algorithm = LoadBalancerAlgorithm::LeastLoad;
        lb_cfg.backends.push(Ipv4Addr::new(192, 168, 1, 21));
    }
    sim.device_mut(waf_id).unwrap().firewall.nat_enabled = true;
    sim.device_mut(waf_id).unwrap().ddos_mitigation = false;

    let json = sim.export_json("phase3-roundtrip").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&json).unwrap();

    assert!(reloaded.ambient_traffic_enabled);
    assert_eq!(reloaded.flows.len(), 1);
    let lb_re = reloaded.device(lb_id).unwrap().lb_config.as_ref().unwrap();
    assert_eq!(lb_re.vip, Some(Ipv4Addr::new(192, 168, 1, 100)));
    assert_eq!(lb_re.algorithm, LoadBalancerAlgorithm::LeastLoad);
    assert_eq!(lb_re.backends, vec![Ipv4Addr::new(192, 168, 1, 21)]);
    assert!(lb_re.request_counts.is_empty());
    assert_eq!(lb_re.rr_cursor, 0);

    let waf_re = reloaded.device(waf_id).unwrap();
    assert!(waf_re.firewall.nat_enabled);
    assert!(!waf_re.ddos_mitigation);
    assert_eq!(waf_re.firewall.port_forwards.len(), 1);
    assert_eq!(waf_re.firewall.port_forwards[0].external_port, 443);

    assert_eq!(reloaded.links[&link_id].current_mbps, 0.0);
    assert_eq!(reloaded.links[&link_id].utilization_pct, 0.0);
    assert_eq!(reloaded.links[&link_id].saturated_drops, 0);
}

#[test]
fn test_phase4_ospf_three_router_triangle_fiber_preference_ripple_and_reconvergence() {
    use crate::{CableColor, PacketVisualKind, RouteOrigin};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-360.0, 0.0));
    let pdu = sim.add_device(NodeKind::Pdu, Vec2::new(-220.0, 0.0));
    let r1 = sim.add_device(NodeKind::Router, Vec2::new(0.0, -140.0));
    let r2 = sim.add_device(NodeKind::Router, Vec2::new(-160.0, 100.0));
    let r3 = sim.add_device(NodeKind::Router, Vec2::new(160.0, 100.0));
    let pc1 = sim.add_device(NodeKind::Pc, Vec2::new(0.0, -280.0));
    let pc2 = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, 180.0));
    let pc3 = sim.add_device(NodeKind::Pc, Vec2::new(300.0, 180.0));

    sim.connect_power(mains, pdu).unwrap();
    for nid in [r1, r2, r3, pc1, pc2, pc3] {
        sim.connect_power(pdu, nid).unwrap();
    }

    // Configure LANs + transit links:
    // R1 <-> R3: Orange 100G Fiber (3t)
    // R1 <-> R2: Cyan 1G Cat6 (12t)
    // R2 <-> R3: Cyan 1G Cat6 (12t)
    {
        let d = sim.device_mut(r1).unwrap();
        d.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::MASK_24);
        d.ports[1].set_static_ip(Ipv4Addr::new(10, 0, 13, 1), Ipv4Addr::MASK_24);
        d.ports[2].set_static_ip(Ipv4Addr::new(10, 0, 12, 1), Ipv4Addr::MASK_24);
    }
    {
        let d = sim.device_mut(r2).unwrap();
        d.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 2, 1), Ipv4Addr::MASK_24);
        d.ports[1].set_static_ip(Ipv4Addr::new(10, 0, 12, 2), Ipv4Addr::MASK_24);
        d.ports[2].set_static_ip(Ipv4Addr::new(10, 0, 23, 1), Ipv4Addr::MASK_24);
    }
    {
        let d = sim.device_mut(r3).unwrap();
        d.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 3, 1), Ipv4Addr::MASK_24);
        d.ports[1].set_static_ip(Ipv4Addr::new(10, 0, 13, 2), Ipv4Addr::MASK_24);
        d.ports[2].set_static_ip(Ipv4Addr::new(10, 0, 23, 2), Ipv4Addr::MASK_24);
    }
    {
        let d = sim.device_mut(pc1).unwrap();
        d.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 10), Ipv4Addr::MASK_24);
        d.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
    }
    {
        let d = sim.device_mut(pc2).unwrap();
        d.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 2, 10), Ipv4Addr::MASK_24);
        d.default_gateway = Some(Ipv4Addr::new(192, 168, 2, 1));
    }
    {
        let d = sim.device_mut(pc3).unwrap();
        d.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 3, 10), Ipv4Addr::MASK_24);
        d.default_gateway = Some(Ipv4Addr::new(192, 168, 3, 1));
    }

    // Add a VLAN sub-interface on R3:eth0 to confirm OSPF advertises VLAN sub-interfaces too
    let r3_eth0 = sim.device(r3).unwrap().ports[0].id;
    sim.add_vlan_gateway(
        r3,
        r3_eth0,
        30,
        Ipv4Addr::new(10, 30, 0, 1),
        Ipv4Addr::MASK_24,
        false,
    )
    .unwrap();

    let r1_p0 = sim.device(r1).unwrap().ports[0].id;
    let r1_p1 = sim.device(r1).unwrap().ports[1].id;
    let r1_p2 = sim.device(r1).unwrap().ports[2].id;
    let r2_p0 = sim.device(r2).unwrap().ports[0].id;
    let r2_p1 = sim.device(r2).unwrap().ports[1].id;
    let r2_p2 = sim.device(r2).unwrap().ports[2].id;
    let r3_p0 = sim.device(r3).unwrap().ports[0].id;
    let r3_p1 = sim.device(r3).unwrap().ports[1].id;
    let r3_p2 = sim.device(r3).unwrap().ports[2].id;
    let pc1_p0 = sim.device(pc1).unwrap().ports[0].id;
    let pc2_p0 = sim.device(pc2).unwrap().ports[0].id;
    let pc3_p0 = sim.device(pc3).unwrap().ports[0].id;

    sim.connect_ports_with_color(pc1, pc1_p0, r1, r1_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(pc2, pc2_p0, r2, r2_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(pc3, pc3_p0, r3, r3_p0, CableColor::Cyan)
        .unwrap();
    let fiber_r1_r3 = sim
        .connect_ports_with_color(r1, r1_p1, r3, r3_p1, CableColor::Orange)
        .unwrap();
    let cat6_r1_r2 = sim
        .connect_ports_with_color(r1, r1_p2, r2, r2_p1, CableColor::Cyan)
        .unwrap();
    let cat6_r2_r3 = sim
        .connect_ports_with_color(r2, r2_p2, r3, r3_p2, CableColor::Cyan)
        .unwrap();

    // Enable 1-Click OSPF Area 0 on all 3 routers
    for nid in [r1, r2, r3] {
        sim.device_mut(nid).unwrap().ospf.enabled = true;
        sim.device_mut(nid).unwrap().ospf.area = 0;
    }
    sim.events.clear();
    sim.visual_ripples.clear();
    sim.recompute_ospf();

    // 1. Verify OSPF convergence ripple + SimEvent emitted
    assert!(
        sim.visual_ripples
            .iter()
            .any(|r| r.node_id == r1 && r.visual == PacketVisualKind::Ospf),
        "Expected PacketVisualKind::Ospf convergence ripple on R1"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == r1
                && e.action == SimAction::Learned
                && e.protocol == "OSPF"
                && e.visual == PacketVisualKind::Ospf
        }),
        "Expected OSPF Learned SimEvent on R1"
    );

    // 2. Verify R1 chooses direct Orange 100G Fiber (metric 3) to R3 (192.168.3.0/24 & VLAN 30 10.30.0.0/24)
    {
        let r1_dev = sim.device(r1).unwrap();
        let route_r3 = r1_dev
            .routing_table
            .lookup(Ipv4Addr::new(192, 168, 3, 10))
            .expect("R1 must learn 192.168.3.0/24 via OSPF");
        assert_eq!(route_r3.origin, RouteOrigin::Ospf);
        assert_eq!(route_r3.out_port, Some(r1_p1), "R1 must choose Fiber port to R3");
        assert_eq!(route_r3.next_hop, Some(Ipv4Addr::new(10, 0, 13, 2)));
        assert_eq!(route_r3.metric, 3);

        let route_vlan30 = r1_dev
            .routing_table
            .lookup(Ipv4Addr::new(10, 30, 0, 50))
            .expect("R1 must learn R3 VLAN 30 sub-interface subnet via OSPF");
        assert_eq!(route_vlan30.origin, RouteOrigin::Ospf);
        assert_eq!(route_vlan30.metric, 3);
    }

    // CLI `route` command shows pure-ASCII [OSPF] badge
    let route_out = execute_command(&mut sim, r1, "route").join("\n");
    assert!(route_out.contains("[OSPF]"), "Expected [OSPF] in CLI route:\n{route_out}");
    assert!(route_out.is_ascii());

    // 3. Ping PC-1 -> PC-3 traverses Fiber directly (R1 -> R3, NOT R2)
    sim.events.clear();
    sim.send_ping(pc1, Ipv4Addr::new(192, 168, 3, 10)).unwrap();
    sim.step_n(160);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
        }),
        "PC-1 -> PC-3 ping must succeed over OSPF Fiber path"
    );
    assert!(
        !sim.events
            .iter()
            .any(|e| e.node_id == r2 && (e.protocol == "ICMP-REQ" || e.protocol == "ICMP-REP")),
        "Traffic must take lower-cost Orange Fiber R1<->R3 and bypass R2"
    );

    // Verify 2-hop Fiber (3+3=6) also beats 1-hop slow Cyan Cat6 copper (12)!
    sim.set_link_color(fiber_r1_r3, CableColor::Cyan); // 12t
    sim.set_link_color(cat6_r1_r2, CableColor::Orange); // 3t
    sim.set_link_color(cat6_r2_r3, CableColor::Orange); // 3t
    {
        let r1_dev = sim.device(r1).unwrap();
        let route_via_r2 = r1_dev
            .routing_table
            .lookup(Ipv4Addr::new(192, 168, 3, 10))
            .unwrap();
        assert_eq!(
            route_via_r2.out_port,
            Some(r1_p2),
            "2-hop 100G Fiber (cost 6) must beat 1-hop 1G Cat6 (cost 12)"
        );
        assert_eq!(route_via_r2.metric, 6);
    }
    // Restore original triangle: Fiber on R1<->R3 (3t), Cat6 on R1<->R2 (12t) & R2<->R3 (12t)
    sim.set_link_color(fiber_r1_r3, CableColor::Orange);
    sim.set_link_color(cat6_r1_r2, CableColor::Cyan);
    sim.set_link_color(cat6_r2_r3, CableColor::Cyan);

    // 4. Periodic OSPF-HELLO pulses appear in flight without generating any drops
    sim.events.clear();
    let mut saw_ospf_hello = false;
    for _ in 0..70 {
        sim.step();
        if sim.in_flight.iter().any(|f| {
            f.visual == PacketVisualKind::Ospf && f.frame.protocol_label() == "OSPF-HELLO"
        }) {
            saw_ospf_hello = true;
        }
    }
    assert!(saw_ospf_hello, "Expected periodic animated OSPF-HELLO frames between peers");
    assert!(
        !sim.events.iter().any(|e| e.action == SimAction::Dropped),
        "OSPF-HELLO pulses must be consumed cleanly without any drop spam"
    );

    // 5. Cut the Orange Fiber link -> OSPF emits convergence ripple and reconverges onto Cat6 backup via R2!
    sim.events.clear();
    sim.visual_ripples.clear();
    sim.disconnect_link(fiber_r1_r3);

    assert!(
        sim.visual_ripples
            .iter()
            .any(|r| r.node_id == r1 && r.visual == PacketVisualKind::Ospf),
        "Expected OSPF convergence ripple on R1 after Fiber link cut"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == r1
                && e.action == SimAction::Learned
                && e.protocol == "OSPF"
                && e.visual == PacketVisualKind::Ospf
        }),
        "Expected OSPF reconvergence Learned event on R1"
    );
    {
        let r1_dev = sim.device(r1).unwrap();
        let backup_route = r1_dev
            .routing_table
            .lookup(Ipv4Addr::new(192, 168, 3, 10))
            .expect("R1 must reconverge 192.168.3.0/24 via R2");
        assert_eq!(backup_route.origin, RouteOrigin::Ospf);
        assert_eq!(backup_route.out_port, Some(r1_p2));
        assert_eq!(backup_route.next_hop, Some(Ipv4Addr::new(10, 0, 12, 2)));
        assert_eq!(backup_route.metric, 24);
    }

    // Ping PC-1 -> PC-3 continues succeeding across the Cat6 backup path (R1 -> R2 -> R3 -> PC-3)!
    sim.events.clear();
    sim.send_ping(pc1, Ipv4Addr::new(192, 168, 3, 10)).unwrap();
    sim.step_n(260);
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == r2 && e.protocol == "ICMP-REQ" && e.action == SimAction::Forwarded),
        "Reconverged ping must traverse backup router R2"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered
        }),
        "PC-1 -> PC-3 ping must continue succeeding after Fiber link cut via OSPF reconvergence"
    );
}

#[test]
fn test_phase4_wan_failover_primary_fiber_to_backup_cellular_and_failback() {
    use crate::{CableColor, WanActivePath, WanFailoverConfig};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-380.0, 0.0));
    let pdu = sim.add_device(NodeKind::Pdu, Vec2::new(-240.0, 0.0));
    let pc = sim.add_device(NodeKind::Pc, Vec2::new(-120.0, 140.0));
    let rtr = sim.add_device(NodeKind::Router, Vec2::new(0.0, 0.0));
    let fiber_modem = sim.add_device(NodeKind::CableModem, Vec2::new(180.0, -90.0));
    let cell_modem = sim.add_device(NodeKind::CellularModem, Vec2::new(180.0, 90.0));
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(360.0, 0.0));

    sim.connect_power(mains, pdu).unwrap();
    for nid in [pc, rtr, fiber_modem, cell_modem] {
        sim.connect_power(pdu, nid).unwrap();
    }

    {
        let p = sim.device_mut(pc).unwrap();
        p.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 10), Ipv4Addr::MASK_24);
        p.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
    }
    {
        let r = sim.device_mut(rtr).unwrap();
        r.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::MASK_24);
        r.firewall.nat_enabled = true;
    }

    let pc_eth0 = sim.device(pc).unwrap().ports[0].id;
    let rtr_eth0 = sim.device(rtr).unwrap().ports[0].id;
    let rtr_primary = sim.device(rtr).unwrap().ports[1].id;
    let rtr_backup = sim.device(rtr).unwrap().ports[2].id;
    let fm_eth0 = sim.device(fiber_modem).unwrap().port_by_name("eth0").unwrap().id;
    let fm_wan0 = sim.device(fiber_modem).unwrap().port_by_name("wan0").unwrap().id;
    let cm_eth0 = sim.device(cell_modem).unwrap().port_by_name("eth0").unwrap().id;
    let cm_wan0 = sim.device(cell_modem).unwrap().port_by_name("wan0").unwrap().id;
    let cloud_wan0 = sim.device(cloud).unwrap().port_by_name("wan0").unwrap().id;
    let cloud_wan1 = sim.device(cloud).unwrap().port_by_name("wan1").unwrap().id;

    sim.connect_ports_with_color(pc, pc_eth0, rtr, rtr_eth0, CableColor::Cyan)
        .unwrap();
    let primary_link = sim
        .connect_ports_with_color(rtr, rtr_primary, fiber_modem, fm_eth0, CableColor::Orange)
        .unwrap();
    sim.connect_ports_with_color(fiber_modem, fm_wan0, cloud, cloud_wan0, CableColor::Orange)
        .unwrap();
    sim.connect_ports_with_color(rtr, rtr_backup, cell_modem, cm_eth0, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(cell_modem, cm_wan0, cloud, cloud_wan1, CableColor::Red)
        .unwrap();

    // Configure Primary Fiber -> Backup 5G Cellular WAN Failover with optional BGP ASN 65001
    sim.device_mut(rtr).unwrap().wan_failover = Some(WanFailoverConfig {
        primary_port: Some(rtr_primary),
        backup_port: Some(rtr_backup),
        optional_bgp_asn: Some(65001),
        active_path: WanActivePath::Primary,
    });
    sim.recompute_wan_failover();
    assert_eq!(
        sim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Primary
    );
    assert_eq!(WanActivePath::Primary.label(), "PRIMARY");
    assert_eq!(WanActivePath::Backup.label(), "BACKUP");
    assert_eq!(WanActivePath::Down.label(), "DOWN");

    // CLI `route` displays [WAN] and BGP AS65001 in pure ASCII
    let cli_routes = execute_command(&mut sim, rtr, "route").join("\n");
    assert!(cli_routes.contains("[WAN]") && cli_routes.contains("BGP AS65001"));
    assert!(cli_routes.is_ascii());

    // 1. Ping 192.168.1.10 -> 8.8.8.8 succeeds over Primary Fiber (CableModem)
    sim.events.clear();
    sim.send_ping(pc, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
    sim.step_n(260);
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == fiber_modem && e.action == SimAction::Forwarded),
        "Primary ping must traverse CableModem"
    );
    assert!(
        !sim.events
            .iter()
            .any(|e| e.node_id == cell_modem && e.action == SimAction::Forwarded),
        "Backup CellularModem must stay idle while Primary is up"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "8.8.8.8"
                && e.dst_ip == "192.168.1.10"
        }),
        "PC-1 must receive ICMP Echo Reply from 8.8.8.8 via Primary WAN"
    );

    // 2. Drop Primary Fiber link -> immediately fails over to Backup 5G Cellular with BGP-WAN event!
    sim.events.clear();
    sim.disconnect_link(primary_link);
    assert_eq!(
        sim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Backup
    );
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == rtr && e.protocol == "BGP-WAN" && e.reason.contains("BACKUP")),
        "Expected BGP-WAN transition event to BACKUP"
    );

    // Ping 192.168.1.10 -> 8.8.8.8 stays alive seamlessly via Backup CellularModem!
    sim.events.clear();
    sim.send_ping(pc, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
    sim.step_n(280);
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == cell_modem && e.action == SimAction::Forwarded),
        "Failover ping must traverse Backup CellularModem"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "8.8.8.8"
                && e.dst_ip == "192.168.1.10"
        }),
        "PC-1 must keep receiving ICMP Echo Replies from 8.8.8.8 via Backup 5G Cellular WAN"
    );

    // 3. Restore Primary Fiber link -> immediately fails back to Primary!
    sim.events.clear();
    sim.connect_ports_with_color(rtr, rtr_primary, fiber_modem, fm_eth0, CableColor::Orange)
        .unwrap();
    assert_eq!(
        sim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Primary
    );
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == rtr && e.protocol == "BGP-WAN" && e.reason.contains("PRIMARY")),
        "Expected BGP-WAN failback event to PRIMARY"
    );

    // Ping 192.168.1.10 -> 8.8.8.8 routes right back across Primary CableModem!
    sim.events.clear();
    sim.send_ping(pc, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
    sim.step_n(280);
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == fiber_modem && e.action == SimAction::Forwarded),
        "Failback ping must return to Primary CableModem"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "8.8.8.8"
                && e.dst_ip == "192.168.1.10"
        }),
        "PC-1 must receive ICMP Echo Reply from 8.8.8.8 after failback to Primary WAN"
    );

    // 4. Verify non-BGP WAN failover emits `WAN-FO` protocol and detects `Down` when both uplinks fail
    sim.device_mut(rtr)
        .unwrap()
        .wan_failover
        .as_mut()
        .unwrap()
        .optional_bgp_asn = None;
    sim.events.clear();
    sim.device_mut(fiber_modem).unwrap().power.power_switch = false;
    sim.device_mut(cell_modem).unwrap().power.power_switch = false;
    sim.recompute_power_grid(false);
    assert_eq!(
        sim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Down
    );
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == rtr && e.protocol == "WAN-FO" && e.reason.contains("DOWN")),
        "Expected WAN-FO event when both Primary and Backup uplinks are down"
    );
}

#[test]
fn test_phase4_site_to_site_vpn_across_cloud_encrypted_bidirectional() {
    use crate::{CableColor, PacketVisualKind, RouteOrigin, SubnetCidr, VpnTunnelId};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-380.0, 0.0));
    let pdu = sim.add_device(NodeKind::Pdu, Vec2::new(-240.0, 0.0));
    let pc_a = sim.add_device(NodeKind::Pc, Vec2::new(-220.0, -140.0));
    let rtr_a = sim.add_device(NodeKind::Router, Vec2::new(-80.0, -140.0));
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(100.0, 0.0));
    let rtr_b = sim.add_device(NodeKind::Router, Vec2::new(280.0, -140.0));
    let pc_b = sim.add_device(NodeKind::Pc, Vec2::new(420.0, -140.0));

    sim.connect_power(mains, pdu).unwrap();
    for nid in [pc_a, rtr_a, rtr_b, pc_b] {
        sim.connect_power(pdu, nid).unwrap();
    }

    // Site A: 192.168.1.0/24 + NAT enabled on WAN (VPN must skip NAT masquerade!)
    {
        let p = sim.device_mut(pc_a).unwrap();
        p.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 10), Ipv4Addr::MASK_24);
        p.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
    }
    {
        let r = sim.device_mut(rtr_a).unwrap();
        r.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::MASK_24);
        r.ports[1].set_static_ip(Ipv4Addr::new(203, 0, 113, 1), Ipv4Addr::MASK_24);
        r.firewall.nat_enabled = true;
    }

    // Site B: 192.168.2.0/24 + NAT enabled on WAN
    {
        let p = sim.device_mut(pc_b).unwrap();
        p.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 2, 10), Ipv4Addr::MASK_24);
        p.default_gateway = Some(Ipv4Addr::new(192, 168, 2, 1));
    }
    {
        let r = sim.device_mut(rtr_b).unwrap();
        r.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 2, 1), Ipv4Addr::MASK_24);
        r.ports[1].set_static_ip(Ipv4Addr::new(198, 51, 100, 1), Ipv4Addr::MASK_24);
        r.firewall.nat_enabled = true;
    }

    let pc_a_p0 = sim.device(pc_a).unwrap().ports[0].id;
    let rtr_a_p0 = sim.device(rtr_a).unwrap().ports[0].id;
    let rtr_a_p1 = sim.device(rtr_a).unwrap().ports[1].id;
    let cloud_wan0 = sim.device(cloud).unwrap().port_by_name("wan0").unwrap().id;
    let cloud_wan1 = sim.device(cloud).unwrap().port_by_name("wan1").unwrap().id;
    let rtr_b_p0 = sim.device(rtr_b).unwrap().ports[0].id;
    let rtr_b_p1 = sim.device(rtr_b).unwrap().ports[1].id;
    let pc_b_p0 = sim.device(pc_b).unwrap().ports[0].id;

    sim.connect_ports_with_color(pc_a, pc_a_p0, rtr_a, rtr_a_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(rtr_a, rtr_a_p1, cloud, cloud_wan0, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(rtr_b, rtr_b_p1, cloud, cloud_wan1, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(pc_b, pc_b_p0, rtr_b, rtr_b_p0, CableColor::Cyan)
        .unwrap();

    // Create Site-to-Site VPN tunnel between RTR-A and RTR-B across Cloud
    let tid = sim.add_vpn_tunnel(rtr_a, rtr_b, None).unwrap();
    assert_eq!(tid, VpnTunnelId(1));
    assert_eq!(tid.to_string(), "VPN-1");

    let tunnel = &sim.vpn_tunnels[&tid];
    assert!(tunnel.enabled);
    assert!(tunnel.active, "VPN tunnel across powered Cloud must be active");
    assert_eq!(
        tunnel.subnets_a,
        vec![SubnetCidr::new(Ipv4Addr::new(192, 168, 1, 0), Ipv4Addr::MASK_24)],
        "Auto-discovered Site A subnets must exclude WAN link 203.0.113.0/24"
    );
    assert_eq!(
        tunnel.subnets_b,
        vec![SubnetCidr::new(Ipv4Addr::new(192, 168, 2, 0), Ipv4Addr::MASK_24)],
        "Auto-discovered Site B subnets must exclude WAN link 198.51.100.0/24"
    );
    assert_eq!(tunnel.subnets_a[0].to_string(), "192.168.1.0/24");

    // Symmetric RouteOrigin::Vpn routes installed on both endpoints
    let r_a_to_b = sim
        .device(rtr_a)
        .unwrap()
        .routing_table
        .lookup(Ipv4Addr::new(192, 168, 2, 10))
        .expect("RTR-A must have VPN route to 192.168.2.0/24");
    assert_eq!(r_a_to_b.origin, RouteOrigin::Vpn);
    let r_b_to_a = sim
        .device(rtr_b)
        .unwrap()
        .routing_table
        .lookup(Ipv4Addr::new(192, 168, 1, 10))
        .expect("RTR-B must have VPN route to 192.168.1.0/24");
    assert_eq!(r_b_to_a.origin, RouteOrigin::Vpn);

    // CLI `route` displays [VPN] in pure ASCII
    let cli_out = execute_command(&mut sim, rtr_a, "route").join("\n");
    assert!(cli_out.contains("[VPN]"));
    assert!(cli_out.is_ascii());

    // 1. Site A -> Site B ping (192.168.1.10 -> 192.168.2.10): encrypted across Cloud, unencrypted on LANs!
    sim.events.clear();
    sim.send_ping(pc_a, Ipv4Addr::new(192, 168, 2, 10)).unwrap();

    let mut saw_encrypted_to_cloud = false;
    let mut saw_encrypted_from_cloud = false;
    let mut saw_lan_encrypted = false;
    for _ in 0..240 {
        sim.step();
        for f in &sim.in_flight {
            if f.from_node == rtr_a && f.to_node == cloud && f.frame.encrypted {
                assert_eq!(f.frame.protocol_label(), "VPN-ENC");
                assert_eq!(f.frame.visual_kind(), PacketVisualKind::Vpn);
                assert_eq!(f.visual, PacketVisualKind::Vpn);
                saw_encrypted_to_cloud = true;
            }
            if f.from_node == cloud && f.to_node == rtr_b && f.frame.encrypted {
                assert_eq!(f.frame.protocol_label(), "VPN-ENC");
                assert_eq!(f.visual, PacketVisualKind::Vpn);
                saw_encrypted_from_cloud = true;
            }
            if (f.from_node == rtr_b && f.to_node == pc_b)
                || (f.from_node == rtr_a && f.to_node == pc_a)
            {
                if f.frame.encrypted {
                    saw_lan_encrypted = true;
                }
            }
        }
    }

    assert!(saw_encrypted_to_cloud, "Expected encrypted VPN-ENC frame RTR-A -> Cloud");
    assert!(saw_encrypted_from_cloud, "Expected Cloud to keep VPN-ENC frame encrypted toward RTR-B");
    assert!(!saw_lan_encrypted, "Decrypted LAN frames must have encrypted == false");
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc_b
                && e.protocol == "ICMP-REQ"
                && e.action == SimAction::Delivered
                && e.src_ip == "192.168.1.10"
                && e.dst_ip == "192.168.2.10"
        }),
        "PC-B must receive un-NATed private ICMP-REQ from 192.168.1.10"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc_a
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "192.168.2.10"
                && e.dst_ip == "192.168.1.10"
        }),
        "PC-A must receive ICMP-REP from 192.168.2.10 across Site-to-Site VPN"
    );

    // 2. Reverse direction: Site B -> Site A ping (192.168.2.10 -> 192.168.1.10)
    sim.events.clear();
    sim.send_ping(pc_b, Ipv4Addr::new(192, 168, 1, 10)).unwrap();
    sim.step_n(240);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc_a
                && e.protocol == "ICMP-REQ"
                && e.action == SimAction::Delivered
                && e.src_ip == "192.168.2.10"
        }),
        "PC-A must receive reverse ICMP-REQ from PC-B across Site-to-Site VPN"
    );
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc_b
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "192.168.1.10"
        }),
        "PC-B must receive reverse ICMP-REP from PC-A across Site-to-Site VPN"
    );

    // 3. Regular public internet NAT ping (PC-A -> 8.8.8.8 on Cloud) still works alongside VPN!
    sim.events.clear();
    sim.send_ping(pc_a, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
    sim.step_n(240);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc_a
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "8.8.8.8"
        }),
        "Public internet NAT ping to 8.8.8.8 must keep working alongside active VPN tunnel"
    );

    // 4. Disabling and removing VPN tunnel clears routes cleanly
    sim.vpn_tunnels.get_mut(&tid).unwrap().enabled = false;
    sim.recompute_vpn_tunnels();
    assert!(!sim.vpn_tunnels[&tid].active);
    assert!(sim.device(rtr_a).unwrap().routing_table.vpn_routes.is_empty());

    sim.remove_vpn_tunnel(tid);
    assert!(sim.vpn_tunnels.is_empty());
}

#[test]
fn test_phase4_legacy_v3_json_compat_and_undo_hygiene_topology_eq() {
    use crate::{
        OspfConfig, PortId, RouteOrigin, RoutingTable, WanActivePath, WanFailoverConfig,
    };

    // 1. Verify NodeKind support predicates & RouteOrigin badges
    for k in [NodeKind::Router, NodeKind::Firewall, NodeKind::ModularCoreSwitch] {
        assert!(k.supports_ospf());
        assert!(k.supports_wan_failover());
        assert!(k.supports_vpn());
    }
    for k in [NodeKind::Pc, NodeKind::Switch, NodeKind::Server, NodeKind::Cloud] {
        assert!(!k.supports_ospf());
        assert!(!k.supports_wan_failover());
        assert!(!k.supports_vpn());
    }
    assert_eq!(RouteOrigin::Static.badge(), "[STATIC]");
    assert_eq!(RouteOrigin::Ospf.badge(), "[OSPF]");
    assert_eq!(RouteOrigin::WanFailover.badge(), "[WAN]");
    assert_eq!(RouteOrigin::Vpn.badge(), "[VPN]");

    // 2. Verify RoutingTable::lookup tie-break: LPM -> lowest metric -> Static > Vpn > Ospf
    let mut rt = RoutingTable::default();
    rt.ospf_routes.push(RouteEntry {
        destination: Ipv4Addr::new(10, 0, 0, 0),
        mask: Ipv4Addr::MASK_24,
        next_hop: Some(Ipv4Addr::new(10, 99, 0, 1)),
        out_port: Some(PortId(1)),
        metric: 10,
        origin: RouteOrigin::Ospf,
    });
    rt.vpn_routes.push(RouteEntry {
        destination: Ipv4Addr::new(10, 0, 0, 0),
        mask: Ipv4Addr::MASK_24,
        next_hop: Some(Ipv4Addr::new(10, 99, 0, 2)),
        out_port: Some(PortId(2)),
        metric: 10,
        origin: RouteOrigin::Vpn,
    });
    assert_eq!(
        rt.lookup(Ipv4Addr::new(10, 0, 0, 5)).unwrap().origin,
        RouteOrigin::Vpn,
        "Equal prefix & metric: Vpn must beat Ospf"
    );
    rt.routes.push(RouteEntry {
        destination: Ipv4Addr::new(10, 0, 0, 0),
        mask: Ipv4Addr::MASK_24,
        next_hop: Some(Ipv4Addr::new(10, 99, 0, 3)),
        out_port: Some(PortId(3)),
        metric: 10,
        origin: RouteOrigin::Static,
    });
    assert_eq!(
        rt.lookup(Ipv4Addr::new(10, 0, 0, 5)).unwrap().origin,
        RouteOrigin::Static,
        "Equal prefix & metric: Static must beat Vpn and Ospf"
    );
    assert_eq!(rt.all_routes().count(), 3);

    // 3. Legacy v3 JSON omitting ALL Phase 4 fields deserializes cleanly with defaults
    let legacy_v3 = r#"{
      "version": 3,
      "name": "legacy-v3-phase4-compat",
      "racks": [],
      "devices": [
        {
          "id": 1,
          "kind": "Router",
          "name": "RTR-A",
          "hostname": "rtr-a",
          "position": { "x": 0.0, "y": 0.0 },
          "ports": [
            {
              "id": 1,
              "name": "eth0",
              "mac": "02:AF:10:00:00:21",
              "ip": "192.168.1.1",
              "subnet_mask": "255.255.255.0",
              "link_id": null,
              "admin_up": true
            },
            {
              "id": 2,
              "name": "eth1",
              "mac": "02:AF:10:00:00:22",
              "ip": null,
              "subnet_mask": null,
              "link_id": null,
              "admin_up": true
            }
          ],
          "default_gateway": null,
          "server_role": null,
          "routing_table": {
            "routes": [
              {
                "destination": "172.16.0.0",
                "mask": "255.255.0.0",
                "next_hop": "192.168.1.254",
                "out_port": null,
                "metric": 10
              }
            ]
          },
          "power": {
            "power_switch": true,
            "max_watts": 0,
            "poe_budget_watts": 0,
            "battery_pct": 100.0,
            "tripped": false
          }
        },
        {
          "id": 2,
          "kind": "Router",
          "name": "RTR-B",
          "hostname": "rtr-b",
          "position": { "x": 240.0, "y": 0.0 },
          "ports": [
            {
              "id": 3,
              "name": "eth0",
              "mac": "02:AF:10:00:00:23",
              "ip": "192.168.2.1",
              "subnet_mask": "255.255.255.0",
              "link_id": null,
              "admin_up": true
            },
            {
              "id": 4,
              "name": "eth1",
              "mac": "02:AF:10:00:00:24",
              "ip": null,
              "subnet_mask": null,
              "link_id": null,
              "admin_up": true
            }
          ],
          "default_gateway": null,
          "server_role": null,
          "power": {
            "power_switch": true,
            "max_watts": 0,
            "poe_budget_watts": 0,
            "battery_pct": 100.0,
            "tripped": false
          }
        }
      ],
      "links": [
        {
          "id": 1,
          "node_a": 1,
          "port_a": 2,
          "node_b": 2,
          "port_b": 4,
          "latency_ticks": 3,
          "up": true
        }
      ]
    }"#;

    let mut sim = Simulation::new();
    sim.import_json(legacy_v3)
        .expect("Legacy v3 JSON omitting all Phase 4 fields must load cleanly");

    let rtr_a = sim.devices.values().find(|d| d.name == "RTR-A").unwrap().id;
    let rtr_b = sim.devices.values().find(|d| d.name == "RTR-B").unwrap().id;
    assert!(sim.vpn_tunnels.is_empty());
    assert_eq!(sim.device(rtr_a).unwrap().ospf, OspfConfig::default());
    assert!(sim.device(rtr_a).unwrap().wan_failover.is_none());
    assert_eq!(
        sim.device(rtr_a).unwrap().routing_table.routes[0].origin,
        RouteOrigin::Static
    );
    assert!(sim.device(rtr_a).unwrap().routing_table.ospf_routes.is_empty());
    assert!(sim.device(rtr_a).unwrap().routing_table.vpn_routes.is_empty());

    // Power both routers so live recompute can run
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-180.0, 0.0));
    sim.connect_power(mains, rtr_a).unwrap();
    sim.connect_power(mains, rtr_b).unwrap();

    let rtr_a_p1 = sim.device(rtr_a).unwrap().ports[1].id;
    let rtr_a_p0 = sim.device(rtr_a).unwrap().ports[0].id;
    sim.device_mut(rtr_a).unwrap().wan_failover = Some(WanFailoverConfig {
        primary_port: Some(rtr_a_p1),
        backup_port: None,
        optional_bgp_asn: Some(65100),
        active_path: WanActivePath::Primary,
    });
    let tid = sim.add_vpn_tunnel(rtr_a, rtr_b, Some("HQ-Branch".into())).unwrap();

    // 4. Undo hygiene (`TopologySnapshot::topology_eq`):
    //    Mutating runtime-only fields MUST NOT pollute topology_eq()!
    let snap_base = sim.snapshot();
    {
        let dev = sim.device_mut(rtr_a).unwrap();
        dev.routing_table.ospf_routes.push(RouteEntry {
            destination: Ipv4Addr::new(10, 88, 0, 0),
            mask: Ipv4Addr::MASK_24,
            next_hop: Some(Ipv4Addr::new(192, 168, 2, 1)),
            out_port: Some(rtr_a_p1),
            metric: 3,
            origin: RouteOrigin::Ospf,
        });
        dev.routing_table.vpn_routes.push(RouteEntry {
            destination: Ipv4Addr::new(10, 99, 0, 0),
            mask: Ipv4Addr::MASK_24,
            next_hop: Some(Ipv4Addr::new(192, 168, 2, 1)),
            out_port: Some(rtr_a_p1),
            metric: 1,
            origin: RouteOrigin::Vpn,
        });
        dev.wan_failover.as_mut().unwrap().active_path = WanActivePath::Down;
    }
    sim.vpn_tunnels.get_mut(&tid).unwrap().active = false;

    assert!(
        snap_base.topology_eq(&sim.snapshot()),
        "Runtime ospf_routes, vpn_routes, wan_failover.active_path, and VpnTunnel.active MUST NOT pollute topology_eq()"
    );

    // 5. Mutating persistent Phase 4 config MUST be detected by topology_eq()!
    sim.device_mut(rtr_a).unwrap().ospf.enabled = true;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(rtr_a).unwrap().ospf.enabled = false;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(rtr_a).unwrap().ospf.area = 5;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(rtr_a).unwrap().ospf.area = 0;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(rtr_a)
        .unwrap()
        .wan_failover
        .as_mut()
        .unwrap()
        .backup_port = Some(rtr_a_p0);
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(rtr_a)
        .unwrap()
        .wan_failover
        .as_mut()
        .unwrap()
        .backup_port = None;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.device_mut(rtr_a)
        .unwrap()
        .wan_failover
        .as_mut()
        .unwrap()
        .optional_bgp_asn = Some(65200);
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.device_mut(rtr_a)
        .unwrap()
        .wan_failover
        .as_mut()
        .unwrap()
        .optional_bgp_asn = Some(65100);
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.vpn_tunnels.get_mut(&tid).unwrap().enabled = false;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.vpn_tunnels.get_mut(&tid).unwrap().enabled = true;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    // 6. Full JSON save/load round-trip preserves Phase 4 persistent config & recomputes live state
    sim.device_mut(rtr_a).unwrap().ospf = OspfConfig { enabled: true, area: 2 };
    sim.device_mut(rtr_b).unwrap().ospf = OspfConfig { enabled: true, area: 2 };
    let json = sim.export_json("phase4-roundtrip").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&json).unwrap();

    assert_eq!(reloaded.device(rtr_a).unwrap().ospf, OspfConfig { enabled: true, area: 2 });
    assert_eq!(
        reloaded
            .device(rtr_a)
            .unwrap()
            .wan_failover
            .as_ref()
            .unwrap()
            .optional_bgp_asn,
        Some(65100)
    );
    assert_eq!(reloaded.vpn_tunnels.len(), 1);
    assert!(reloaded.vpn_tunnels[&tid].active);
    assert!(!reloaded.device(rtr_a).unwrap().routing_table.ospf_routes.is_empty());
    assert!(!reloaded.device(rtr_a).unwrap().routing_table.vpn_routes.is_empty());

    // Removing a VPN endpoint automatically prunes its VPN tunnels
    reloaded.remove_device(rtr_b);
    assert!(reloaded.vpn_tunnels.is_empty());
}

#[test]
fn test_phase5_automation_rules_generator_failover_cooldown_and_all_actions() {
    use crate::{
        CableColor, RuleAction, RuleId, RuleTrigger, ServerRole, SyslogSeverity, SyslogTarget,
        TrafficKind, WanActivePath, WanFailoverConfig,
    };

    // 1. Mains fails -> standby DieselGenerator turns ON, respects cooldown, re-arms after cooldown
    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, -80.0));
    let generator = sim.add_device(NodeKind::DieselGenerator, Vec2::new(-320.0, 80.0));
    let rack = sim.add_rack(Some("PWR-RACK".into()), Vec2::new(-40.0, 0.0), 8);
    let ats = sim.add_device_in_rack(NodeKind::Ats, rack, 1).unwrap();
    let srv = sim.add_server_in_rack(ServerRole::Web, rack, 2).unwrap();

    // Standby generator starts OFF
    sim.device_mut(generator).unwrap().power.power_switch = false;
    sim.connect_power(mains, ats).unwrap();
    sim.connect_power(generator, ats).unwrap();
    sim.connect_power(ats, srv).unwrap();

    assert!(sim.device(mains).unwrap().is_powered());
    assert!(!sim.device(generator).unwrap().is_powered());
    assert!(sim.device(srv).unwrap().is_powered());

    let gen_rule_id = sim.add_automation_rule(
        "Auto-Start Backup Generator".into(),
        RuleTrigger::NodeLostPower(mains),
        RuleAction::SetPowerSwitch {
            node: generator,
            on: true,
        },
        50,
    );
    assert_eq!(gen_rule_id, RuleId(1));
    assert_eq!(gen_rule_id.to_string(), "R1");

    // While Mains is ON, rule must NOT fire
    sim.step_n(10);
    assert_eq!(sim.automation_rules[&gen_rule_id].fire_count, 0);
    assert!(!sim.device(generator).unwrap().power.power_switch);
    assert!(!sim.device(generator).unwrap().is_powered());

    // Turn Mains OFF -> on next tick Mains loses power and rule starts DieselGenerator!
    sim.device_mut(mains).unwrap().power.power_switch = false;
    sim.step();
    assert!(!sim.device(mains).unwrap().is_powered());
    assert!(sim.device(generator).unwrap().power.power_switch);
    assert!(sim.device(generator).unwrap().is_powered());
    assert!(
        sim.device(srv).unwrap().is_powered(),
        "Server behind ATS must be powered by DieselGenerator once automation rule fires"
    );
    assert_eq!(sim.automation_rules[&gen_rule_id].fire_count, 1);
    let first_fire_tick = sim.automation_rules[&gen_rule_id]
        .last_fired_tick
        .expect("Rule should record last_fired_tick");
    assert!(
        sim.syslog.iter().any(|s| {
            s.category == "AUTO"
                && s.target == Some(SyslogTarget::Node(generator))
                && s.message.contains("power switch ON")
        }),
        "Expected AUTO syslog entry when rule starts backup generator"
    );

    // Must NOT re-fire during the 50-tick cooldown window (ticks +1..+49)
    sim.step_n(49);
    assert_eq!(
        sim.automation_rules[&gen_rule_id].fire_count, 1,
        "Rule must NOT re-fire before cooldown_ticks expires"
    );

    // On tick +50, cooldown expires -> rule re-arms and fires again while Mains is still OFF!
    sim.step();
    assert_eq!(
        sim.automation_rules[&gen_rule_id].fire_count, 2,
        "Rule should fire again once cooldown_ticks has elapsed"
    );
    assert_eq!(
        sim.automation_rules[&gen_rule_id].last_fired_tick,
        Some(first_fire_tick + 50)
    );

    // Disabling rule prevents further firing even after cooldown
    sim.set_automation_rule_enabled(gen_rule_id, false);
    sim.step_n(60);
    assert_eq!(sim.automation_rules[&gen_rule_id].fire_count, 2);
    sim.remove_automation_rule(gen_rule_id);
    assert!(sim.automation_rules.is_empty());

    // 2. BreakerTripped -> ResetAllBreakers
    let mut sim_brk = Simulation::new();
    let b_mains = sim_brk.add_device(NodeKind::PowerSource, Vec2::new(-280.0, 0.0));
    let brk = sim_brk.add_device(NodeKind::CircuitBreaker, Vec2::new(-120.0, 0.0));
    let pc = sim_brk.add_device(NodeKind::Pc, Vec2::new(60.0, 0.0));
    sim_brk.connect_power(b_mains, brk).unwrap();
    // Lower CB-1 limit to 100W so PC (150W) trips CB-1 immediately
    sim_brk.device_mut(brk).unwrap().power.circuits[0].max_watts = 100;
    sim_brk.connect_power_on_circuit(brk, pc, Some(1)).unwrap();
    assert!(sim_brk.device(brk).unwrap().power.circuits[0].tripped);
    assert!(!sim_brk.device(pc).unwrap().is_powered());

    // Raise CB-1 limit to 1800W (simulating load remediation) and let automation rule auto-reset CB-1
    sim_brk.device_mut(brk).unwrap().power.circuits[0].max_watts = 1800;
    let brk_rule = sim_brk.add_automation_rule(
        "Auto-Reset Breaker".into(),
        RuleTrigger::BreakerTripped(brk),
        RuleAction::ResetAllBreakers(brk),
        30,
    );
    sim_brk.step();
    assert_eq!(sim_brk.automation_rules[&brk_rule].fire_count, 1);
    assert!(!sim_brk.device(brk).unwrap().power.circuits[0].tripped);
    assert!(sim_brk.device(pc).unwrap().is_powered());

    // 3. DdosDetected -> ToggleWafShield { on: true }
    let mut sim_waf = Simulation::new();
    let w_mains = sim_waf.add_device(NodeKind::PowerSource, Vec2::new(-320.0, 0.0));
    let w_rack = sim_waf.add_rack(Some("WAF-RACK".into()), Vec2::new(40.0, 0.0), 6);
    let waf = sim_waf.add_device_in_rack(NodeKind::DdosWaf, w_rack, 1).unwrap();
    let web = sim_waf.add_server_in_rack(ServerRole::Web, w_rack, 3).unwrap();
    let cloud = sim_waf.add_device(NodeKind::Cloud, Vec2::new(-260.0, -120.0));
    sim_waf.connect_power(w_mains, waf).unwrap();
    sim_waf.connect_power(w_mains, web).unwrap();

    sim_waf.device_mut(waf).unwrap().ddos_mitigation = false;
    sim_waf.device_mut(waf).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(8, 8, 8, 1), Ipv4Addr::MASK_24);
    sim_waf.device_mut(waf).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(192, 168, 10, 1), Ipv4Addr::MASK_24);
    let web_ip = Ipv4Addr::new(192, 168, 10, 20);
    sim_waf.device_mut(web).unwrap().ports[0].set_static_ip(web_ip, Ipv4Addr::MASK_24);
    sim_waf.device_mut(web).unwrap().default_gateway = Some(Ipv4Addr::new(192, 168, 10, 1));

    let c_p0 = sim_waf.device(cloud).unwrap().ports[0].id;
    let waf_wan = sim_waf.device(waf).unwrap().port_by_name("wan0").unwrap().id;
    let waf_clean = sim_waf.device(waf).unwrap().port_by_name("clean0").unwrap().id;
    let web_p0 = sim_waf.device(web).unwrap().ports[0].id;
    sim_waf
        .connect_ports_with_color(cloud, c_p0, waf, waf_wan, CableColor::Red)
        .unwrap();
    sim_waf
        .connect_ports_with_color(waf, waf_clean, web, web_p0, CableColor::Yellow)
        .unwrap();

    let waf_rule = sim_waf.add_automation_rule(
        "Auto-Shield on DDoS".into(),
        RuleTrigger::DdosDetected(waf),
        RuleAction::ToggleWafShield {
            node: waf,
            on: true,
        },
        40,
    );
    sim_waf
        .send_traffic_packet(cloud, web_ip, TrafficKind::DdosFlood, 400.0, None)
        .unwrap();
    sim_waf.step_n(80);
    assert!(
        sim_waf.device(waf).unwrap().ddos_mitigation,
        "DdosDetected rule must turn WAF shield ON"
    );
    assert_eq!(sim_waf.automation_rules[&waf_rule].fire_count, 1);

    // Subsequent DDoS flood must now be scrubbed by WAF
    sim_waf.events.clear();
    sim_waf
        .send_traffic_packet(cloud, web_ip, TrafficKind::DdosFlood, 400.0, None)
        .unwrap();
    sim_waf.step_n(60);
    assert!(sim_waf
        .events
        .iter()
        .any(|e| e.node_id == waf && e.action == SimAction::Blocked && e.protocol == "DDOS"));

    // 4. UpsBatteryBelow -> SwitchWanToBackup + LogNocAlert
    let mut sim_wan = Simulation::new();
    let u_mains = sim_wan.add_device(NodeKind::PowerSource, Vec2::new(-340.0, 0.0));
    let u_rack = sim_wan.add_rack(Some("EDGE".into()), Vec2::new(0.0, 0.0), 8);
    let rtr = sim_wan.add_device_in_rack(NodeKind::Router, u_rack, 1).unwrap();
    let ups = sim_wan.add_device_in_rack(NodeKind::Ups, u_rack, 2).unwrap();
    let cell = sim_wan.add_device(NodeKind::CellularModem, Vec2::new(220.0, 90.0));
    let w_cloud = sim_wan.add_device(NodeKind::Cloud, Vec2::new(400.0, 0.0));

    sim_wan.connect_power(u_mains, ups).unwrap();
    sim_wan.connect_power(ups, rtr).unwrap();
    sim_wan.connect_power(ups, cell).unwrap();

    let r_p1 = sim_wan.device(rtr).unwrap().ports[1].id;
    let r_p2 = sim_wan.device(rtr).unwrap().ports[2].id;
    let c_w0 = sim_wan.device(w_cloud).unwrap().ports[0].id;
    let c_w1 = sim_wan.device(w_cloud).unwrap().ports[1].id;
    let cell_eth0 = sim_wan.device(cell).unwrap().port_by_name("eth0").unwrap().id;
    let cell_wan0 = sim_wan.device(cell).unwrap().port_by_name("wan0").unwrap().id;

    sim_wan
        .connect_ports_with_color(rtr, r_p1, w_cloud, c_w0, CableColor::Orange)
        .unwrap();
    sim_wan
        .connect_ports_with_color(rtr, r_p2, cell, cell_eth0, CableColor::Cyan)
        .unwrap();
    sim_wan
        .connect_ports_with_color(cell, cell_wan0, w_cloud, c_w1, CableColor::Red)
        .unwrap();

    sim_wan.device_mut(rtr).unwrap().wan_failover = Some(WanFailoverConfig {
        primary_port: Some(r_p1),
        backup_port: Some(r_p2),
        optional_bgp_asn: None,
        active_path: WanActivePath::Primary,
    });
    sim_wan.recompute_wan_failover();
    assert_eq!(
        sim_wan
            .device(rtr)
            .unwrap()
            .wan_failover
            .as_ref()
            .unwrap()
            .active_path,
        WanActivePath::Primary
    );

    let wan_rule = sim_wan.add_automation_rule(
        "UPS Low -> Backup WAN".into(),
        RuleTrigger::UpsBatteryBelow { ups, pct: 25.0 },
        RuleAction::SwitchWanToBackup(rtr),
        100,
    );
    let alert_rule = sim_wan.add_automation_rule(
        "UPS Low NOC Alert".into(),
        RuleTrigger::UpsBatteryBelow { ups, pct: 25.0 },
        RuleAction::LogNocAlert("UPS battery below 25% threshold".into()),
        100,
    );

    // Cut mains and set UPS battery near 25% so drain crosses <= 25%
    sim_wan.device_mut(u_mains).unwrap().power.power_switch = false;
    sim_wan.device_mut(ups).unwrap().power.battery_pct = 24.5;
    sim_wan.step();

    assert_eq!(sim_wan.automation_rules[&wan_rule].fire_count, 1);
    assert_eq!(sim_wan.automation_rules[&alert_rule].fire_count, 1);
    assert_eq!(
        sim_wan
            .device(rtr)
            .unwrap()
            .wan_failover
            .as_ref()
            .unwrap()
            .active_path,
        WanActivePath::Backup,
        "SwitchWanToBackup rule must force WAN failover to Backup path"
    );
    assert!(
        sim_wan.syslog.iter().any(|s| {
            s.severity == SyslogSeverity::Critical
                && s.category == "AUTO"
                && s.message.contains("UPS battery below 25% threshold")
        }),
        "LogNocAlert rule must emit Critical AUTO syslog"
    );
}

#[test]
fn test_phase5_all_four_provisioning_playbooks_ping_and_single_step_undo() {
    use crate::{CableColor, PlaybookKind, PortVlanMode};

    // Sanity check PlaybookKind metadata (pure ASCII UI strings)
    assert_eq!(PlaybookKind::ALL.len(), 4);
    for kind in PlaybookKind::ALL {
        assert!(!kind.title().is_empty());
        assert!(!kind.description().is_empty());
        assert!(kind.title().is_ascii());
        assert!(kind.description().is_ascii());
    }

    // --- Playbook 1: ConfigureLanDhcpDns ---
    {
        let mut sim = Simulation::new();
        let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, 0.0));
        let rack = sim.add_rack(Some("LAN-RACK".into()), Vec2::new(40.0, 0.0), 6);
        let rtr = sim.add_device_in_rack(NodeKind::Router, rack, 1).unwrap();
        let sw = sim.add_device_in_rack(NodeKind::Switch, rack, 2).unwrap();
        let pc1 = sim.add_device(NodeKind::Pc, Vec2::new(-160.0, -90.0));
        let pc2 = sim.add_device(NodeKind::Pc, Vec2::new(-160.0, 90.0));

        sim.connect_power(mains, rtr).unwrap();
        sim.connect_power(mains, sw).unwrap();
        sim.connect_power(mains, pc1).unwrap();
        sim.connect_power(mains, pc2).unwrap();

        // Start completely unconfigured (no IPs, DHCP client disabled on PC-1)
        sim.device_mut(pc1).unwrap().ports[0].dhcp_client = false;
        let r_p0 = sim.device(rtr).unwrap().ports[0].id;
        let sw_p0 = sim.device(sw).unwrap().ports[0].id;
        let sw_p1 = sim.device(sw).unwrap().ports[1].id;
        let sw_p2 = sim.device(sw).unwrap().ports[2].id;
        let pc1_p0 = sim.device(pc1).unwrap().ports[0].id;
        let pc2_p0 = sim.device(pc2).unwrap().ports[0].id;
        sim.connect_ports(rtr, r_p0, sw, sw_p0).unwrap();
        sim.connect_ports(pc1, pc1_p0, sw, sw_p1).unwrap();
        sim.connect_ports(pc2, pc2_p0, sw, sw_p2).unwrap();

        let snap_before = sim.snapshot();
        let msg = sim
            .execute_playbook(PlaybookKind::ConfigureLanDhcpDns)
            .unwrap();
        assert!(msg.contains("DHCP"));
        assert!(!snap_before.topology_eq(&sim.snapshot()));

        // Step so DHCP leases bind on PC-1 and PC-2
        sim.step_n(140);
        assert_eq!(
            sim.device(rtr).unwrap().primary_ip(),
            Some(Ipv4Addr::new(192, 168, 1, 1))
        );
        assert!(sim.device(pc1).unwrap().primary_ip().is_some());
        assert!(sim.device(pc2).unwrap().primary_ip().is_some());

        // Hostname ping via Auto-DNS succeeds end-to-end!
        sim.events.clear();
        let pc2_host = sim.device(pc2).unwrap().hostname.clone();
        sim.send_ping_by_name(pc1, &pc2_host).unwrap();
        sim.step_n(220);
        assert!(
            sim.events
                .iter()
                .any(|e| e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered),
            "PC-1 must ping PC-2 by hostname after ConfigureLanDhcpDns playbook"
        );

        // Single-step Undo restores exact pre-playbook topology
        sim.restore_snapshot(&snap_before);
        assert!(snap_before.topology_eq(&sim.snapshot()));
        assert!(sim.device(rtr).unwrap().dhcp_server.is_none());
        assert!(sim.device(rtr).unwrap().dns_server.is_none());
    }

    // --- Playbook 2: EnableOspfEverywhere ---
    {
        let mut sim = Simulation::new();
        let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-380.0, 0.0));
        let pdu = sim.add_device(NodeKind::Pdu, Vec2::new(-240.0, 0.0));
        let r1 = sim.add_device(NodeKind::Router, Vec2::new(-100.0, -80.0));
        let r2 = sim.add_device(NodeKind::Router, Vec2::new(100.0, -80.0));
        let r3 = sim.add_device(NodeKind::Router, Vec2::new(0.0, 80.0));
        let pc_a = sim.add_device(NodeKind::Pc, Vec2::new(-220.0, -140.0));
        let pc_b = sim.add_device(NodeKind::Pc, Vec2::new(220.0, -140.0));

        sim.connect_power(mains, pdu).unwrap();
        for n in [r1, r2, r3, pc_a, pc_b] {
            sim.connect_power(pdu, n).unwrap();
        }

        // Subnets: PC-A 10.1.0.10/24 <-> R1 (10.1.0.1), R1-R2 10.12.0.1/.2, R2-R3 10.23.0.1/.2, R1-R3 10.13.0.1/.2, R2 <-> PC-B 10.2.0.10/24
        sim.device_mut(pc_a).unwrap().ports[0]
            .set_static_ip(Ipv4Addr::new(10, 1, 0, 10), Ipv4Addr::MASK_24);
        sim.device_mut(pc_a).unwrap().default_gateway = Some(Ipv4Addr::new(10, 1, 0, 1));
        sim.device_mut(pc_b).unwrap().ports[0]
            .set_static_ip(Ipv4Addr::new(10, 2, 0, 10), Ipv4Addr::MASK_24);
        sim.device_mut(pc_b).unwrap().default_gateway = Some(Ipv4Addr::new(10, 2, 0, 1));

        sim.device_mut(r1).unwrap().ports[0]
            .set_static_ip(Ipv4Addr::new(10, 1, 0, 1), Ipv4Addr::MASK_24);
        sim.device_mut(r1).unwrap().ports[1]
            .set_static_ip(Ipv4Addr::new(10, 12, 0, 1), Ipv4Addr::MASK_24);
        sim.device_mut(r1).unwrap().ports[2]
            .set_static_ip(Ipv4Addr::new(10, 13, 0, 1), Ipv4Addr::MASK_24);

        sim.device_mut(r2).unwrap().ports[0]
            .set_static_ip(Ipv4Addr::new(10, 2, 0, 1), Ipv4Addr::MASK_24);
        sim.device_mut(r2).unwrap().ports[1]
            .set_static_ip(Ipv4Addr::new(10, 12, 0, 2), Ipv4Addr::MASK_24);
        sim.device_mut(r2).unwrap().ports[2]
            .set_static_ip(Ipv4Addr::new(10, 23, 0, 1), Ipv4Addr::MASK_24);

        sim.device_mut(r3).unwrap().ports[0]
            .set_static_ip(Ipv4Addr::new(10, 13, 0, 2), Ipv4Addr::MASK_24);
        sim.device_mut(r3).unwrap().ports[1]
            .set_static_ip(Ipv4Addr::new(10, 23, 0, 2), Ipv4Addr::MASK_24);

        let pca_p0 = sim.device(pc_a).unwrap().ports[0].id;
        let pcb_p0 = sim.device(pc_b).unwrap().ports[0].id;
        let r1_p0 = sim.device(r1).unwrap().ports[0].id;
        let r1_p1 = sim.device(r1).unwrap().ports[1].id;
        let r1_p2 = sim.device(r1).unwrap().ports[2].id;
        let r2_p0 = sim.device(r2).unwrap().ports[0].id;
        let r2_p1 = sim.device(r2).unwrap().ports[1].id;
        let r2_p2 = sim.device(r2).unwrap().ports[2].id;
        let r3_p0 = sim.device(r3).unwrap().ports[0].id;
        let r3_p1 = sim.device(r3).unwrap().ports[1].id;

        sim.connect_ports(pc_a, pca_p0, r1, r1_p0).unwrap();
        sim.connect_ports(pc_b, pcb_p0, r2, r2_p0).unwrap();
        sim.connect_ports_with_color(r1, r1_p1, r2, r2_p1, CableColor::Orange)
            .unwrap();
        sim.connect_ports(r1, r1_p2, r3, r3_p0).unwrap();
        sim.connect_ports(r2, r2_p2, r3, r3_p1).unwrap();

        let snap_before = sim.snapshot();
        sim.execute_playbook(PlaybookKind::EnableOspfEverywhere)
            .unwrap();
        assert!(!snap_before.topology_eq(&sim.snapshot()));
        assert!(sim.device(r1).unwrap().ospf.enabled);
        assert!(sim.device(r2).unwrap().ospf.enabled);
        assert!(sim.device(r3).unwrap().ospf.enabled);

        sim.send_ping(pc_a, Ipv4Addr::new(10, 2, 0, 10)).unwrap();
        sim.step_n(200);
        assert!(
            sim.events
                .iter()
                .any(|e| e.node_id == pc_a && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered),
            "Cross-router ping must succeed after EnableOspfEverywhere playbook"
        );

        sim.restore_snapshot(&snap_before);
        assert!(snap_before.topology_eq(&sim.snapshot()));
        assert!(!sim.device(r1).unwrap().ospf.enabled);
    }

    // --- Playbook 3: IsolateCamerasVlan20 ---
    {
        let mut sim = Simulation::with_starter_topology();
        let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
        let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
        let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
        let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;

        let cam_rack = sim.add_rack(Some("SEC-RACK".into()), Vec2::new(380.0, 0.0), 6);
        let poe_sw = sim.add_device_in_rack(NodeKind::PoeSwitch, cam_rack, 1).unwrap();
        let nvr = sim.add_device_in_rack(NodeKind::Nvr, cam_rack, 2).unwrap();
        let cam1 = sim.add_device(NodeKind::IpCamera, Vec2::new(560.0, -70.0));
        let ptz1 = sim.add_device(NodeKind::PtzCamera, Vec2::new(560.0, 70.0));

        sim.connect_power(pdu1, poe_sw).unwrap();
        sim.connect_power(pdu1, nvr).unwrap();

        let sw1_p5 = sim.device(sw1).unwrap().ports[5].id;
        let poe_p0 = sim.device(poe_sw).unwrap().ports[0].id;
        let poe_p1 = sim.device(poe_sw).unwrap().ports[1].id;
        let poe_p2 = sim.device(poe_sw).unwrap().ports[2].id;
        let poe_p3 = sim.device(poe_sw).unwrap().ports[3].id;
        let cam1_p0 = sim.device(cam1).unwrap().ports[0].id;
        let ptz1_p0 = sim.device(ptz1).unwrap().ports[0].id;
        let nvr_p0 = sim.device(nvr).unwrap().ports[0].id;

        sim.connect_ports_with_color(sw1, sw1_p5, poe_sw, poe_p0, CableColor::Yellow)
            .unwrap();
        sim.connect_ports_with_color(poe_sw, poe_p1, cam1, cam1_p0, CableColor::Cyan)
            .unwrap();
        sim.connect_ports_with_color(poe_sw, poe_p2, ptz1, ptz1_p0, CableColor::Yellow)
            .unwrap();
        sim.connect_ports_with_color(poe_sw, poe_p3, nvr, nvr_p0, CableColor::Cyan)
            .unwrap();

        assert!(sim.device(cam1).unwrap().is_powered());
        assert!(sim.device(ptz1).unwrap().is_powered());

        let snap_before = sim.snapshot();
        sim.execute_playbook(PlaybookKind::IsolateCamerasVlan20)
            .unwrap();
        assert!(!snap_before.topology_eq(&sim.snapshot()));

        // Verify camera/NVR switch ports are Access(20), uplinks are Trunk, router has VLAN 20 GW
        assert_eq!(
            sim.device(poe_sw).unwrap().port(poe_p1).unwrap().vlan_mode,
            PortVlanMode::Access(20)
        );
        assert_eq!(
            sim.device(poe_sw).unwrap().port(poe_p2).unwrap().vlan_mode,
            PortVlanMode::Access(20)
        );
        assert_eq!(
            sim.device(poe_sw).unwrap().port(poe_p3).unwrap().vlan_mode,
            PortVlanMode::Access(20)
        );
        assert_eq!(
            sim.device(poe_sw).unwrap().port(poe_p0).unwrap().vlan_mode,
            PortVlanMode::trunk_all()
        );
        assert_eq!(
            sim.device(sw1).unwrap().port(sw1_p5).unwrap().vlan_mode,
            PortVlanMode::trunk_all()
        );
        let rtr_eth0 = &sim.device(rtr1).unwrap().ports[0];
        assert_eq!(rtr_eth0.vlan_mode, PortVlanMode::trunk_all());
        assert_eq!(
            rtr_eth0.sub_interface(20).unwrap().ip,
            Ipv4Addr::new(192, 168, 20, 1)
        );

        // Step so CAM-1 and NVR acquire VLAN 20 DHCP leases (192.168.20.x)
        sim.step_n(180);
        let cam_ip = sim
            .device(cam1)
            .unwrap()
            .primary_ip()
            .expect("CAM-1 must acquire VLAN 20 DHCP IP");
        let nvr_ip = sim
            .device(nvr)
            .unwrap()
            .primary_ip()
            .expect("NVR must acquire VLAN 20 DHCP IP");
        assert!(cam_ip.in_same_subnet(Ipv4Addr::new(192, 168, 20, 0), Ipv4Addr::MASK_24));
        assert!(nvr_ip.in_same_subnet(Ipv4Addr::new(192, 168, 20, 0), Ipv4Addr::MASK_24));

        // Intra-VLAN 20 ping (CAM-1 -> NVR) and Inter-VLAN ping (PC-1 VLAN 1 -> CAM-1 VLAN 20) both succeed!
        sim.events.clear();
        sim.send_ping(cam1, nvr_ip).unwrap();
        sim.step_n(160);
        assert!(
            sim.events
                .iter()
                .any(|e| e.node_id == cam1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered),
            "CAM-1 must ping NVR within VLAN 20"
        );

        sim.events.clear();
        sim.send_ping(pc1, cam_ip).unwrap();
        sim.step_n(220);
        assert!(
            sim.events
                .iter()
                .any(|e| e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered),
            "PC-1 (VLAN 1) must ping CAM-1 (VLAN 20) via Router-on-a-Stick"
        );

        // Single-step Undo reverts all VLAN 20 tags, trunks, and sub-interface
        sim.restore_snapshot(&snap_before);
        assert!(snap_before.topology_eq(&sim.snapshot()));
        assert!(sim.device(rtr1).unwrap().ports[0].sub_interface(20).is_none());
        assert_eq!(
            sim.device(poe_sw).unwrap().port(poe_p1).unwrap().vlan_mode,
            PortVlanMode::Access(1)
        );
    }

    // --- Playbook 4: EnableEdgeNatAndWaf ---
    {
        let mut sim = Simulation::with_starter_topology();
        let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
        let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
        let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;

        let waf_rack = sim.add_rack(Some("EDGE-WAF".into()), Vec2::new(360.0, 0.0), 4);
        let waf = sim.add_device_in_rack(NodeKind::DdosWaf, waf_rack, 1).unwrap();
        let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(560.0, 0.0));
        sim.connect_power(pdu1, waf).unwrap();
        sim.device_mut(waf).unwrap().ddos_mitigation = false;

        let rtr_eth1 = sim.device(rtr1).unwrap().ports[1].id;
        let cloud_wan0 = sim.device(cloud).unwrap().ports[0].id;
        sim.connect_ports_with_color(rtr1, rtr_eth1, cloud, cloud_wan0, CableColor::Red)
            .unwrap();

        let snap_before = sim.snapshot();
        sim.execute_playbook(PlaybookKind::EnableEdgeNatAndWaf)
            .unwrap();
        assert!(!snap_before.topology_eq(&sim.snapshot()));
        assert!(sim.device(rtr1).unwrap().firewall.nat_enabled);
        assert!(sim.device(waf).unwrap().ddos_mitigation);

        sim.send_ping(pc1, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
        sim.step_n(220);
        assert!(
            sim.events
                .iter()
                .any(|e| e.node_id == pc1 && e.protocol == "ICMP-REP" && e.action == SimAction::Delivered),
            "PC-1 must ping Cloud 8.8.8.8 via NAT after EnableEdgeNatAndWaf playbook"
        );

        sim.restore_snapshot(&snap_before);
        assert!(snap_before.topology_eq(&sim.snapshot()));
        assert!(!sim.device(rtr1).unwrap().firewall.nat_enabled);
        assert!(!sim.device(waf).unwrap().ddos_mitigation);
    }
}

#[test]
fn test_phase5_noc_summary_and_syslog_capture_without_undo_pollution() {
    use crate::{
        CableColor, OspfConfig, RuleAction, RuleTrigger, SyslogSeverity, SyslogTarget, TrafficKind,
    };

    let mut sim = Simulation::with_starter_topology();
    let rack1 = *sim.racks.keys().next().unwrap();
    // Mount a passive PatchPanel in open 5U slot — must NOT be counted in total_devices!
    let _pp = sim.add_device_in_rack(NodeKind::PatchPanel, rack1, 5).unwrap();
    let pc2 = sim.devices.values().find(|d| d.name == "PC-2").unwrap().id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let mains1 = sim.devices.values().find(|d| d.name == "MAINS-1").unwrap().id;

    let summary0 = sim.noc_summary();
    assert_eq!(summary0.total_devices, 9, "Starter topology has 9 operational devices (excluding passive PatchPanel)");
    assert_eq!(summary0.devices_up, 9);
    assert_eq!(summary0.devices_down, 0);
    assert!((summary0.fleet_up_pct - 100.0).abs() < 0.01);
    assert_eq!(summary0.total_active_watts, sim.total_active_watts());
    assert_eq!(summary0.active_flows_count, 0);
    assert_eq!(summary0.active_flows_mbps, 0.0);
    assert_eq!(summary0.active_fault_count, 0);
    assert_eq!(summary0.critical_fault_count, 0);

    // Power off PC-2 -> fleet_up_pct & devices_down & active_fault_count update accurately
    sim.device_mut(pc2).unwrap().power.power_switch = false;
    sim.recompute_power_grid(false);
    let summary_down = sim.noc_summary();
    assert_eq!(summary_down.devices_up, 8);
    assert_eq!(summary_down.devices_down, 1);
    assert!((summary_down.fleet_up_pct - (8.0 / 9.0 * 100.0)).abs() < 0.1);
    assert!(summary_down.active_fault_count >= 1);
    sim.device_mut(pc2).unwrap().power.power_switch = true;
    sim.recompute_power_grid(false);

    // Spawn 150 Mbps BulkBackup over 100 Mbps Cat5e Green link -> top_links & LINK saturation syslog
    let _ = sim.spawn_quick_flow(TrafficKind::BulkBackup).unwrap();
    sim.step_n(120);
    let summary_flow = sim.noc_summary();
    assert_eq!(summary_flow.active_flows_count, 1);
    assert!((summary_flow.active_flows_mbps - 150.0).abs() < 0.01);
    assert!(!summary_flow.top_links.is_empty());
    assert!(summary_flow.top_links[0].label.contains(" <-> "));
    assert!(summary_flow.top_links[0].utilization_pct >= 95.0);
    assert!(summary_flow.top_links[0].saturated_drops > 0);
    assert!(
        sim.syslog
            .iter()
            .any(|s| s.category == "LINK" && s.severity == SyslogSeverity::Warn && matches!(s.target, Some(SyslogTarget::Link(_)))),
        "Expected LINK saturation syslog entry"
    );

    // DHCP lease syslog: add fresh DHCP client PC-3 and connect to SW-1
    let pc3 = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -240.0));
    sim.connect_power(mains1, pc3).unwrap();
    let pc3_p0 = sim.device(pc3).unwrap().ports[0].id;
    let sw1_p5 = sim.device(sw1).unwrap().ports[5].id;
    sim.connect_ports(pc3, pc3_p0, sw1, sw1_p5).unwrap();
    sim.step_n(140);
    assert!(
        sim.syslog.iter().any(|s| {
            s.category == "DHCP"
                && s.severity == SyslogSeverity::Info
                && s.target == Some(SyslogTarget::Node(pc3))
                && s.message.contains("DHCP-ACK")
        }),
        "Expected DHCP-ACK Info syslog entry"
    );

    // Separate focused checks for POWER breaker trip, STP storm+blocking, OSPF convergence, WAF debounce, and AUTO alert
    let mut sim_log = Simulation::new();
    let m = sim_log.add_device(NodeKind::PowerSource, Vec2::new(-340.0, 0.0));
    let brk = sim_log.add_device(NodeKind::CircuitBreaker, Vec2::new(-180.0, 0.0));
    let s1 = sim_log.add_device(NodeKind::Switch, Vec2::new(0.0, -80.0));
    let s2 = sim_log.add_device(NodeKind::Switch, Vec2::new(140.0, -80.0));
    let s3 = sim_log.add_device(NodeKind::Switch, Vec2::new(70.0, 40.0));
    let r1 = sim_log.add_device(NodeKind::Router, Vec2::new(0.0, 160.0));
    let r2 = sim_log.add_device(NodeKind::Router, Vec2::new(160.0, 160.0));
    let pdu = sim_log.add_device(NodeKind::Pdu, Vec2::new(-180.0, 140.0));
    let waf = sim_log.add_device(NodeKind::DdosWaf, Vec2::new(320.0, 0.0));
    let web = sim_log.add_device(NodeKind::Server, Vec2::new(460.0, 0.0));
    let cloud = sim_log.add_device(NodeKind::Cloud, Vec2::new(320.0, -140.0));

    sim_log.connect_power(m, brk).unwrap();
    sim_log.connect_power(m, pdu).unwrap();
    for n in [s1, s2, s3, r1, r2, waf, web] {
        sim_log.connect_power(pdu, n).unwrap();
    }

    // Breaker trip syslog
    let overload_pc = sim_log.add_device(NodeKind::Pc, Vec2::new(-180.0, -140.0));
    sim_log.device_mut(brk).unwrap().power.circuits[0].max_watts = 100;
    sim_log
        .connect_power_on_circuit(brk, overload_pc, Some(1))
        .unwrap();
    assert!(sim_log.syslog.iter().any(|s| {
        s.category == "POWER"
            && s.severity == SyslogSeverity::Critical
            && s.target == Some(SyslogTarget::Node(brk))
    }));

    // STP storm detection + STP blocking syslog
    let (s1p0, s1p1) = (sim_log.device(s1).unwrap().ports[0].id, sim_log.device(s1).unwrap().ports[1].id);
    let (s2p0, s2p1) = (sim_log.device(s2).unwrap().ports[0].id, sim_log.device(s2).unwrap().ports[1].id);
    let (s3p0, s3p1) = (sim_log.device(s3).unwrap().ports[0].id, sim_log.device(s3).unwrap().ports[1].id);
    sim_log.connect_ports(s1, s1p0, s2, s2p0).unwrap();
    sim_log.connect_ports(s2, s2p1, s3, s3p0).unwrap();
    sim_log.connect_ports(s3, s3p1, s1, s1p1).unwrap();
    assert!(sim_log.syslog.iter().any(|s| {
        s.category == "STP" && s.severity == SyslogSeverity::Critical
    }));
    for sw in [s1, s2, s3] {
        sim_log.device_mut(sw).unwrap().stp_enabled = true;
    }
    sim_log.recompute_stp();
    assert!(sim_log.syslog.iter().any(|s| {
        s.category == "STP"
            && s.severity == SyslogSeverity::Warn
            && s.message.contains("blocked")
    }));

    // OSPF convergence syslog
    sim_log.device_mut(r1).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 0, 1, 1), Ipv4Addr::MASK_24);
    sim_log.device_mut(r1).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(10, 0, 12, 1), Ipv4Addr::MASK_24);
    sim_log.device_mut(r2).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 0, 2, 1), Ipv4Addr::MASK_24);
    sim_log.device_mut(r2).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(10, 0, 12, 2), Ipv4Addr::MASK_24);
    let r1p1 = sim_log.device(r1).unwrap().ports[1].id;
    let r2p1 = sim_log.device(r2).unwrap().ports[1].id;
    sim_log.connect_ports(r1, r1p1, r2, r2p1).unwrap();
    sim_log.device_mut(r1).unwrap().ospf = OspfConfig { enabled: true, area: 0 };
    sim_log.device_mut(r2).unwrap().ospf = OspfConfig { enabled: true, area: 0 };
    sim_log.recompute_ospf();
    assert!(sim_log.syslog.iter().any(|s| {
        s.category == "OSPF"
            && s.severity == SyslogSeverity::Info
            && s.message.contains("converged")
    }));

    // WAF DDoS syslog (debounced across bursts!)
    sim_log.device_mut(waf).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(8, 8, 8, 1), Ipv4Addr::MASK_24);
    sim_log.device_mut(waf).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(172, 16, 0, 1), Ipv4Addr::MASK_24);
    sim_log.device_mut(web).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(172, 16, 0, 20), Ipv4Addr::MASK_24);
    let cl_p0 = sim_log.device(cloud).unwrap().ports[0].id;
    let w_p0 = sim_log.device(waf).unwrap().ports[0].id;
    let w_p1 = sim_log.device(waf).unwrap().ports[1].id;
    let wb_p0 = sim_log.device(web).unwrap().ports[0].id;
    sim_log
        .connect_ports_with_color(cloud, cl_p0, waf, w_p0, CableColor::Red)
        .unwrap();
    sim_log.connect_ports(waf, w_p1, web, wb_p0).unwrap();

    for _ in 0..4 {
        sim_log
            .send_traffic_packet(cloud, Ipv4Addr::new(172, 16, 0, 20), TrafficKind::DdosFlood, 200.0, None)
            .unwrap();
        sim_log.step_n(2);
    }
    sim_log.step_n(80);
    let waf_logs = sim_log
        .syslog
        .iter()
        .filter(|s| s.category == "WAF" && s.severity == SyslogSeverity::Warn)
        .count();
    assert_eq!(
        waf_logs, 1,
        "Debounced WAF DDoS burst within 30 ticks should emit 1 syslog line, got {waf_logs}"
    );

    // Undo hygiene: emitting syslog + firing LogNocAlert automation rule MUST NOT pollute topology_eq()!
    let rule_id = sim_log.add_automation_rule(
        "Breaker Alert".into(),
        RuleTrigger::BreakerTripped(brk),
        RuleAction::LogNocAlert("Circuit breaker tripped!".into()),
        60,
    );
    let snap_before_runtime = sim_log.snapshot();
    sim_log.step_n(5);
    sim_log.push_syslog(
        SyslogSeverity::Info,
        "NOC",
        "TEST",
        "Manual operator note",
        None,
    );
    assert_eq!(sim_log.automation_rules[&rule_id].fire_count, 1);
    assert!(sim_log
        .syslog
        .iter()
        .any(|s| s.category == "AUTO" && s.severity == SyslogSeverity::Critical));
    assert!(
        snap_before_runtime.topology_eq(&sim_log.snapshot()),
        "Runtime syslog and AutomationRule fire_count/last_fired_tick MUST NOT pollute topology_eq()"
    );

    // reset_runtime_state clears syslog and rule runtime counters
    sim_log.reset_runtime_state();
    assert!(sim_log.syslog.is_empty());
    assert_eq!(sim_log.automation_rules[&rule_id].fire_count, 0);
    assert_eq!(sim_log.automation_rules[&rule_id].last_fired_tick, None);
}

#[test]
fn test_phase5_json_roundtrip_and_legacy_v3_backwards_compat() {
    use crate::{
        CableColor, OspfConfig, PortVlanMode, RuleAction, RuleTrigger, SyslogSeverity, TrafficKind,
        WanActivePath, WanFailoverConfig,
    };

    // 1. Legacy v3 JSON omitting `automation_rules` loads cleanly
    let legacy_v3 = r#"{
      "version": 3,
      "name": "legacy-v3-pre-phase5",
      "devices": [
        {
          "id": 1,
          "kind": "Router",
          "name": "RTR-1",
          "hostname": "rtr-1",
          "position": { "x": 0.0, "y": 0.0 },
          "ports": [
            { "id": 1, "name": "eth0", "mac": "02:AF:10:00:00:01", "ip": "192.168.1.1", "subnet_mask": "255.255.255.0", "link_id": null, "admin_up": true }
          ],
          "default_gateway": null,
          "server_role": null
        }
      ],
      "links": []
    }"#;

    let mut legacy_sim = Simulation::new();
    legacy_sim
        .import_json(legacy_v3)
        .expect("Legacy v3 JSON without automation_rules must import cleanly");
    assert!(legacy_sim.automation_rules.is_empty());
    assert!(legacy_sim.syslog.is_empty());

    // 2. Full Phase 2 + 3 + 4 + 5 JSON round-trip preserves all persistent config and skips runtime state
    let mut sim = Simulation::with_starter_topology();
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let mains1 = sim.devices.values().find(|d| d.name == "MAINS-1").unwrap().id;

    // Add second router + Cloud + DieselGenerator for OSPF, WAN failover, VPN, VLAN, Flow, and Automation Rules
    let rtr2 = sim.add_device(NodeKind::Router, Vec2::new(420.0, 0.0));
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(260.0, -140.0));
    let generator = sim.add_device(NodeKind::DieselGenerator, Vec2::new(-300.0, 320.0));
    sim.device_mut(generator).unwrap().power.power_switch = false;
    sim.connect_power(mains1, rtr2).unwrap();

    sim.device_mut(rtr2).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 50, 0, 1), Ipv4Addr::MASK_24);
    sim.device_mut(rtr1).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(203, 0, 113, 1), Ipv4Addr::MASK_24);
    sim.device_mut(rtr2).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(203, 0, 113, 2), Ipv4Addr::MASK_24);

    let r1_p1 = sim.device(rtr1).unwrap().ports[1].id;
    let r1_p2 = sim.device(rtr1).unwrap().ports[2].id;
    let r2_p1 = sim.device(rtr2).unwrap().ports[1].id;
    let c_w0 = sim.device(cloud).unwrap().ports[0].id;
    let c_w1 = sim.device(cloud).unwrap().ports[1].id;
    let wan_link = sim
        .connect_ports_with_color(rtr1, r1_p1, cloud, c_w0, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(rtr2, r2_p1, cloud, c_w1, CableColor::Red)
        .unwrap();

    // Phase 2: VLAN + STP
    sim.device_mut(sw1).unwrap().stp_enabled = true;
    sim.device_mut(sw1).unwrap().ports[0].vlan_mode = PortVlanMode::Access(10);
    // Phase 3: Traffic flow
    let flow_id = sim.add_traffic_flow(
        "Web Stream".into(),
        pc1,
        Ipv4Addr::new(192, 168, 1, 20),
        TrafficKind::HttpWeb,
        25.0,
        20,
    );
    // Phase 4: OSPF + WAN failover + VPN
    sim.device_mut(rtr1).unwrap().ospf = OspfConfig { enabled: true, area: 0 };
    sim.device_mut(rtr2).unwrap().ospf = OspfConfig { enabled: true, area: 0 };
    sim.device_mut(rtr1).unwrap().wan_failover = Some(WanFailoverConfig {
        primary_port: Some(r1_p1),
        backup_port: Some(r1_p2),
        optional_bgp_asn: Some(65001),
        active_path: WanActivePath::Primary,
    });
    let vpn_id = sim.add_vpn_tunnel(rtr1, rtr2, Some("HQ-DR".into())).unwrap();

    // Phase 5: Automation Rules + runtime state that MUST be skipped in JSON & topology_eq()
    let r_power = sim.add_automation_rule(
        "Mains Failover".into(),
        RuleTrigger::NodeLostPower(mains1),
        RuleAction::SetPowerSwitch {
            node: generator,
            on: true,
        },
        45,
    );
    let r_link = sim.add_automation_rule(
        "WAN Link Alert".into(),
        RuleTrigger::LinkCongested {
            link: wan_link,
            pct: 85.0,
        },
        RuleAction::LogNocAlert("WAN uplink congested".into()),
        90,
    );

    let snap_base = sim.snapshot();
    // Mutating runtime fields only must NOT break topology_eq()
    {
        let rule = sim.automation_rules.get_mut(&r_power).unwrap();
        rule.last_fired_tick = Some(42);
        rule.fire_count = 7;
    }
    sim.push_syslog(
        SyslogSeverity::Warn,
        "AUTO",
        "TEST",
        "Runtime syslog line",
        None,
    );
    assert!(snap_base.topology_eq(&sim.snapshot()));

    // Mutating persistent rule fields MUST be detected by topology_eq()
    sim.set_automation_rule_enabled(r_power, false);
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.set_automation_rule_enabled(r_power, true);
    assert!(snap_base.topology_eq(&sim.snapshot()));

    sim.automation_rules.get_mut(&r_power).unwrap().cooldown_ticks = 120;
    assert!(!snap_base.topology_eq(&sim.snapshot()));
    sim.automation_rules.get_mut(&r_power).unwrap().cooldown_ticks = 45;
    assert!(snap_base.topology_eq(&sim.snapshot()));

    let json = sim.export_json("phase5-full-roundtrip").unwrap();
    assert!(json.contains("\"automation_rules\""));
    assert!(!json.contains("last_fired_tick"));
    assert!(!json.contains("fire_count"));
    assert!(!json.contains("Runtime syslog line"));

    let mut reloaded = Simulation::new();
    reloaded.import_json(&json).unwrap();

    // Verify all Phases 2-5 persisted accurately and runtime state was cleared cleanly
    assert!(reloaded.syslog.is_empty());
    assert_eq!(reloaded.automation_rules.len(), 2);
    assert_eq!(reloaded.automation_rules[&r_power].name, "Mains Failover");
    assert_eq!(reloaded.automation_rules[&r_power].cooldown_ticks, 45);
    assert_eq!(reloaded.automation_rules[&r_power].last_fired_tick, None);
    assert_eq!(reloaded.automation_rules[&r_power].fire_count, 0);
    assert_eq!(reloaded.automation_rules[&r_link].name, "WAN Link Alert");
    assert_eq!(reloaded.flows.len(), 1);
    assert!(reloaded.flows.contains_key(&flow_id));
    assert_eq!(reloaded.vpn_tunnels.len(), 1);
    assert!(reloaded.vpn_tunnels.contains_key(&vpn_id));
    assert!(reloaded.device(sw1).unwrap().stp_enabled);
    assert_eq!(
        reloaded.device(sw1).unwrap().ports[0].vlan_mode,
        PortVlanMode::Access(10)
    );
    assert_eq!(
        reloaded.device(rtr1).unwrap().ospf,
        OspfConfig { enabled: true, area: 0 }
    );
    assert_eq!(
        reloaded
            .device(rtr1)
            .unwrap()
            .wan_failover
            .as_ref()
            .unwrap()
            .optional_bgp_asn,
        Some(65001)
    );

    // Adding a new rule after import must allocate a fresh non-colliding RuleId
    let r_new = reloaded.add_automation_rule(
        "Post-Import Rule".into(),
        RuleTrigger::LinkDown(wan_link),
        RuleAction::SwitchWanToBackup(rtr1),
        60,
    );
    assert!(r_new.0 > r_link.0);
}


#[test]
fn test_bugfix_dangling_id_cleanup_on_delete_disconnect_clear_and_import() {
    use crate::{
        CableColor, LinkId, MacAddr, NodeId, PortId, RouteEntry, RouteOrigin, RuleAction,
        RuleTrigger, TrafficKind, WanActivePath, WanFailoverConfig,
    };

    let mut sim = Simulation::with_starter_topology();
    let mains = sim.devices.values().find(|d| d.name == "MAINS-1").unwrap().id;
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;

    // Add a DHCP PC that leases an IP, a second router + Cloud + VPN + Flow + Automation Rules
    let dhcp_pc = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -240.0));
    sim.connect_power(mains, dhcp_pc).unwrap();
    let dhcp_pc_p0 = sim.device(dhcp_pc).unwrap().ports[0].id;
    let dhcp_pc_mac = sim.device(dhcp_pc).unwrap().ports[0].mac;
    let sw_free = sim.device(sw1).unwrap().first_free_port().unwrap();
    let dhcp_link = sim.connect_ports(dhcp_pc, dhcp_pc_p0, sw1, sw_free).unwrap();
    sim.step_n(120);
    assert!(sim.device(dhcp_pc).unwrap().ports[0].ip.is_some());
    assert!(sim
        .device(rtr1)
        .unwrap()
        .dhcp_server
        .as_ref()
        .unwrap()
        .leases
        .contains_key(&dhcp_pc_mac));

    let rtr2 = sim.add_device(NodeKind::Router, Vec2::new(420.0, 0.0));
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(260.0, -140.0));
    let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
    sim.connect_power(pdu1, rtr2).unwrap();
    sim.device_mut(rtr2).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(10, 40, 0, 1), Ipv4Addr::MASK_24);
    let r1_p1 = sim.device(rtr1).unwrap().ports[1].id;
    let r2_p1 = sim.device(rtr2).unwrap().ports[1].id;
    let c_w0 = sim.device(cloud).unwrap().ports[0].id;
    let c_w1 = sim.device(cloud).unwrap().ports[1].id;
    let wan_link = sim
        .connect_ports_with_color(rtr1, r1_p1, cloud, c_w0, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(rtr2, r2_p1, cloud, c_w1, CableColor::Red)
        .unwrap();

    let vpn_id = sim.add_vpn_tunnel(rtr1, rtr2, None).unwrap();
    let flow_id = sim.add_traffic_flow(
        "DHCP PC HTTP".into(),
        dhcp_pc,
        Ipv4Addr::new(192, 168, 1, 20),
        TrafficKind::HttpWeb,
        20.0,
        10,
    );
    let r_link_down = sim.add_automation_rule(
        "WAN Link Down".into(),
        RuleTrigger::LinkDown(wan_link),
        RuleAction::LogNocAlert("WAN down!".into()),
        10,
    );
    let r_dhcp_link = sim.add_automation_rule(
        "DHCP Link Congested".into(),
        RuleTrigger::LinkCongested {
            link: dhcp_link,
            pct: 50.0,
        },
        RuleAction::LogNocAlert("DHCP link hot".into()),
        10,
    );
    let r_node_power = sim.add_automation_rule(
        "DHCP PC Power".into(),
        RuleTrigger::NodeLostPower(dhcp_pc),
        RuleAction::LogNocAlert("DHCP PC down".into()),
        10,
    );

    // 1. Disconnecting wan_link removes link-based automation rules so LinkDown does NOT false-fire!
    sim.disconnect_link(wan_link);
    assert!(
        !sim.automation_rules.contains_key(&r_link_down),
        "disconnect_link must remove automation rules referencing the deleted link"
    );

    // Manually insert dangling LinkDown & NodeLostPower rules -> evaluate_automation_rules must NOT false-fire!
    let dangling_link_rule = sim.add_automation_rule(
        "Dangling Link".into(),
        RuleTrigger::LinkDown(LinkId(99_999)),
        RuleAction::LogNocAlert("Should never fire".into()),
        1,
    );
    let dangling_node_rule = sim.add_automation_rule(
        "Dangling Node".into(),
        RuleTrigger::NodeLostPower(NodeId(99_999)),
        RuleAction::SetPowerSwitch {
            node: NodeId(99_998),
            on: true,
        },
        1,
    );
    let dangling_action_rule = sim.add_automation_rule(
        "Dangling Action".into(),
        RuleTrigger::NodeLostPower(pc1), // valid trigger if pc1 loses power, invalid action node
        RuleAction::SetPowerSwitch {
            node: NodeId(99_997),
            on: true,
        },
        1,
    );
    sim.syslog.clear();
    sim.step_n(10);
    assert_eq!(
        sim.automation_rules[&dangling_link_rule].fire_count, 0,
        "Deleted/missing LinkId MUST NOT false-fire RuleTrigger::LinkDown"
    );
    assert_eq!(sim.automation_rules[&dangling_node_rule].fire_count, 0);
    assert_eq!(sim.automation_rules[&dangling_action_rule].fire_count, 0);

    // 2. Removing dhcp_pc cleans flows, automation rules (node + attached link), MAC/ARP tables & DHCP leases!
    sim.remove_device(dhcp_pc);
    assert!(!sim.flows.contains_key(&flow_id));
    assert!(!sim.automation_rules.contains_key(&r_node_power));
    assert!(!sim.automation_rules.contains_key(&r_dhcp_link));
    assert!(
        !sim.device(rtr1)
            .unwrap()
            .dhcp_server
            .as_ref()
            .unwrap()
            .leases
            .contains_key(&dhcp_pc_mac),
        "remove_device must purge removed client MAC from router DHCP leases"
    );
    assert!(
        !sim.device(sw1)
            .unwrap()
            .mac_table
            .entries
            .keys()
            .any(|&(_, m)| m == dhcp_pc_mac),
        "remove_device must purge removed device MAC from switch CAM tables"
    );
    assert!(
        !sim.device(rtr1)
            .unwrap()
            .arp_cache
            .entries
            .values()
            .any(|e| e.mac == dhcp_pc_mac),
        "remove_device must purge removed device MAC from ARP caches"
    );

    // Removing rtr2 cleans VPN tunnel and clears vpn_routes on rtr1
    sim.remove_device(rtr2);
    assert!(!sim.vpn_tunnels.contains_key(&vpn_id));
    assert!(sim.device(rtr1).unwrap().routing_table.vpn_routes.is_empty());

    // Deleting PC-1 then adding a new PC must not produce a duplicate name ("PC-2")
    sim.remove_device(pc1);
    let fresh_pc = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -135.0));
    let names: Vec<&str> = sim.devices.values().map(|d| d.name.as_str()).collect();
    let unique_names: std::collections::BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(
        names.len(),
        unique_names.len(),
        "add_device must not create duplicate device names after deletion: {names:?}"
    );
    assert_ne!(sim.device(fresh_pc).unwrap().name, "PC-2");

    // 3. import_json sanitizes dangling PortIds, dangling automation rules, stale ARP cache & MAC seq
    {
        let r = sim.device_mut(rtr1).unwrap();
        r.firewall.wan_port = Some(PortId(88_888));
        r.wan_failover = Some(WanFailoverConfig {
            primary_port: Some(PortId(88_889)),
            backup_port: Some(r1_p1),
            optional_bgp_asn: None,
            active_path: WanActivePath::Primary,
        });
        r.routing_table.add_route(RouteEntry {
            destination: Ipv4Addr::new(172, 16, 0, 0),
            mask: Ipv4Addr::MASK_16,
            next_hop: Some(Ipv4Addr::new(192, 168, 1, 254)),
            out_port: Some(PortId(88_890)),
            metric: 1,
            origin: RouteOrigin::Static,
        });
        r.arp_cache
            .insert(Ipv4Addr::new(192, 168, 1, 99), MacAddr::new(0x02, 0xAF, 0x10, 0, 0, 0xFE), 0);
        // Set a high locally-administered MAC seq to verify import_json avoids future MAC collisions
        r.ports[3].mac = MacAddr::from_seq(5000);
    }
    let exported = sim.export_json("dangling-cleanup-test").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&exported).unwrap();

    let r_re = reloaded.device(rtr1).unwrap();
    assert_eq!(r_re.firewall.wan_port, None);
    assert_eq!(r_re.wan_failover.as_ref().unwrap().primary_port, None);
    assert_eq!(r_re.wan_failover.as_ref().unwrap().backup_port, Some(r1_p1));
    assert_eq!(r_re.routing_table.routes[0].out_port, None);
    assert!(
        r_re.arp_cache.entries.is_empty(),
        "import_json must clear stale ARP cache entries"
    );
    assert!(
        !reloaded.automation_rules.contains_key(&dangling_link_rule)
            && !reloaded.automation_rules.contains_key(&dangling_node_rule)
            && !reloaded.automation_rules.contains_key(&dangling_action_rule),
        "import_json must drop automation rules referencing missing nodes or links"
    );
    let post_import_pc = reloaded.add_device(NodeKind::Pc, Vec2::new(0.0, 0.0));
    assert_ne!(
        reloaded.device(post_import_pc).unwrap().ports[0].mac,
        MacAddr::from_seq(5000),
        "New devices spawned after import_json must not collide with imported MACs"
    );

    // 4. clear_all resets collections and ID allocators cleanly
    reloaded.clear_all();
    assert!(reloaded.devices.is_empty());
    assert!(reloaded.links.is_empty());
    assert!(reloaded.racks.is_empty());
    assert!(reloaded.automation_rules.is_empty());
    let first_after_clear = reloaded.add_device(NodeKind::Pc, Vec2::new(0.0, 0.0));
    assert_eq!(first_after_clear, NodeId(1));
}

#[test]
fn test_bugfix_copy_paste_port_remapping_dhcp_lease_and_runtime_cleanup() {
    use crate::{
        CableColor, DhcpServerConfig, MacAddr, PortId, PortStpRole, RouteEntry, RouteOrigin,
        WanActivePath, WanFailoverConfig,
    };

    let mut sim = Simulation::with_starter_topology();
    let rack_id = *sim.racks.keys().next().unwrap();
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let mains1 = sim.devices.values().find(|d| d.name == "MAINS-1").unwrap().id;

    let r_p0 = sim.device(rtr1).unwrap().ports[0].id;
    let r_p1 = sim.device(rtr1).unwrap().ports[1].id;
    let r_p2 = sim.device(rtr1).unwrap().ports[2].id;

    // Configure Phase 1-5 PortId references + runtime caches on RTR-1
    {
        let r = sim.device_mut(rtr1).unwrap();
        r.firewall.wan_port = Some(r_p1);
        r.wan_failover = Some(WanFailoverConfig {
            primary_port: Some(r_p1),
            backup_port: Some(r_p2),
            optional_bgp_asn: Some(65001),
            active_path: WanActivePath::Backup,
        });
        r.routing_table.add_route(RouteEntry {
            destination: Ipv4Addr::new(10, 99, 0, 0),
            mask: Ipv4Addr::MASK_24,
            next_hop: Some(Ipv4Addr::new(192, 168, 1, 254)),
            out_port: Some(r_p0),
            metric: 5,
            origin: RouteOrigin::Static,
        });
        // Bogus unmapped out_port should be cleared to None on paste
        r.routing_table.add_route(RouteEntry {
            destination: Ipv4Addr::new(10, 98, 0, 0),
            mask: Ipv4Addr::MASK_24,
            next_hop: Some(Ipv4Addr::new(192, 168, 1, 253)),
            out_port: Some(PortId(999_999)),
            metric: 5,
            origin: RouteOrigin::Static,
        });
        r.routing_table.ospf_routes.push(RouteEntry {
            destination: Ipv4Addr::new(10, 1, 0, 0),
            mask: Ipv4Addr::MASK_24,
            next_hop: Some(Ipv4Addr::new(10, 0, 0, 2)),
            out_port: Some(r_p1),
            metric: 3,
            origin: RouteOrigin::Ospf,
        });
        r.routing_table.vpn_routes.push(RouteEntry {
            destination: Ipv4Addr::new(10, 2, 0, 0),
            mask: Ipv4Addr::MASK_24,
            next_hop: Some(Ipv4Addr::new(10, 0, 0, 3)),
            out_port: Some(r_p1),
            metric: 1,
            origin: RouteOrigin::Vpn,
        });
    }
    sim.add_vlan_gateway(
        rtr1,
        r_p0,
        20,
        Ipv4Addr::new(192, 168, 20, 1),
        Ipv4Addr::MASK_24,
        true,
    )
    .unwrap();
    sim.device_mut(rtr1).unwrap().ports[0]
        .sub_interface_mut(20)
        .unwrap()
        .dhcp_pool
        .as_mut()
        .unwrap()
        .leases
        .insert(MacAddr::from_seq(777), Ipv4Addr::new(192, 168, 20, 100));

    // Add a LoadBalancer in rack with runtime health & counts, plus a DHCP client PC with active lease
    let lb = sim.add_device_in_rack(NodeKind::LoadBalancer, rack_id, 5).unwrap();
    {
        let cfg = sim.device_mut(lb).unwrap().lb_config.as_mut().unwrap();
        cfg.vip = Some(Ipv4Addr::new(192, 168, 1, 100));
        cfg.backends = vec![Ipv4Addr::new(192, 168, 1, 20)];
        cfg.healthy.insert(Ipv4Addr::new(192, 168, 1, 20), true);
        cfg.request_counts.insert(Ipv4Addr::new(192, 168, 1, 20), 42);
        cfg.rr_cursor = 1;
    }
    // Mark a switch port as Blocking to confirm paste clears stp_role
    sim.device_mut(sw1).unwrap().ports[0].stp_role = PortStpRole::Blocking;

    // Wire a DHCP PC so it receives a real DHCP lease + leased gateway/DNS
    let dhcp_pc = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -240.0));
    sim.connect_power(mains1, dhcp_pc).unwrap();
    let dpc_p0 = sim.device(dhcp_pc).unwrap().ports[0].id;
    let sw_free = sim.device(sw1).unwrap().first_free_port().unwrap();
    sim.connect_ports_with_color(dhcp_pc, dpc_p0, sw1, sw_free, CableColor::Cyan)
        .unwrap();
    sim.step_n(120);
    assert!(sim.device(dhcp_pc).unwrap().ports[0].ip.is_some());
    assert!(sim.device(dhcp_pc).unwrap().dhcp_leased_gateway.is_some());

    // Also test extreme numeric suffix name ("PC-18446744073709551615") does not panic on paste!
    let huge_name_pc = sim.add_device(NodeKind::Pc, Vec2::new(-450.0, -240.0));
    sim.device_mut(huge_name_pc).unwrap().name = format!("PC-{}", usize::MAX);

    // Copy rack + DHCP PC + huge-name PC, then paste
    let clip = sim.copy_selection(&[rack_id], &[dhcp_pc, huge_name_pc]);
    let pasted = sim.paste_clipboard(&clip, Vec2::new(500.0, 0.0), None);

    // Verify RTR-1 clone remapped ALL PortIds to its OWN new ports and cleared runtime caches!
    let rtr_clone_id = pasted
        .all_nodes
        .iter()
        .copied()
        .find(|&nid| sim.device(nid).unwrap().kind == NodeKind::Router)
        .unwrap();
    let rtr_clone = sim.device(rtr_clone_id).unwrap();
    let c_p0 = rtr_clone.ports[0].id;
    let c_p1 = rtr_clone.ports[1].id;
    let c_p2 = rtr_clone.ports[2].id;
    assert_ne!(c_p0, r_p0);
    assert_ne!(c_p1, r_p1);
    assert_ne!(c_p2, r_p2);
    assert_eq!(rtr_clone.firewall.wan_port, Some(c_p1));
    let wf = rtr_clone.wan_failover.as_ref().unwrap();
    assert_eq!(wf.primary_port, Some(c_p1));
    assert_eq!(wf.backup_port, Some(c_p2));
    assert_eq!(rtr_clone.routing_table.routes[0].out_port, Some(c_p0));
    assert_eq!(
        rtr_clone.routing_table.routes[1].out_port, None,
        "Unmapped PortId on static route must be cleared to None on paste"
    );
    assert!(rtr_clone.routing_table.ospf_routes.is_empty());
    assert!(rtr_clone.routing_table.vpn_routes.is_empty());
    assert!(rtr_clone
        .dhcp_server
        .as_ref()
        .unwrap()
        .leases
        .is_empty());
    assert!(rtr_clone.ports[0]
        .sub_interface(20)
        .unwrap()
        .dhcp_pool
        .as_ref()
        .unwrap()
        .leases
        .is_empty());

    // Verify LB clone cleared runtime health, request_counts, and rr_cursor
    let lb_clone_id = pasted
        .all_nodes
        .iter()
        .copied()
        .find(|&nid| sim.device(nid).unwrap().kind == NodeKind::LoadBalancer)
        .unwrap();
    let lb_clone_cfg = sim.device(lb_clone_id).unwrap().lb_config.as_ref().unwrap();
    assert!(lb_clone_cfg.request_counts.is_empty());
    assert_eq!(lb_clone_cfg.rr_cursor, 0);

    // Verify Switch clone reset stp_role to Forwarding
    let sw_clone_id = pasted
        .all_nodes
        .iter()
        .copied()
        .find(|&nid| sim.device(nid).unwrap().kind == NodeKind::Switch)
        .unwrap();
    assert_eq!(
        sim.device(sw_clone_id).unwrap().ports[0].stp_role,
        PortStpRole::Forwarding
    );

    // Verify DHCP PC clone did NOT copy the original leased IP/gateway/DNS!
    let dhcp_clone_id = pasted
        .top_level_nodes
        .iter()
        .copied()
        .find(|&nid| {
            let d = sim.device(nid).unwrap();
            d.kind == NodeKind::Pc && d.ports[0].dhcp_client && !d.name.contains(&usize::MAX.to_string())
        })
        .unwrap();
    let dhcp_clone = sim.device(dhcp_clone_id).unwrap();
    assert!(
        dhcp_clone.ports[0].ip.is_none(),
        "Pasted dhcp_client clone must NOT inherit original device's leased IP"
    );
    assert!(dhcp_clone.default_gateway.is_none());
    assert!(dhcp_clone.dns_server_ip.is_none());
    let _ = DhcpServerConfig::default();
}

#[test]
fn test_bugfix_vlan_dhcp_dns_ping_and_no_false_dhcp_fault() {
    use crate::{CableColor, DnsServerConfig, PortVlanMode};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-340.0, 0.0));
    let pdu = sim.add_device(NodeKind::Pdu, Vec2::new(-220.0, 0.0));
    let rtr = sim.add_device(NodeKind::Router, Vec2::new(0.0, -100.0));
    let sw = sim.add_device(NodeKind::Switch, Vec2::new(0.0, 40.0));
    let pc20 = sim.add_device(NodeKind::Pc, Vec2::new(-160.0, 140.0));
    let srv1 = sim.add_device(NodeKind::Server, Vec2::new(160.0, 140.0));

    sim.connect_power(mains, pdu).unwrap();
    for n in [rtr, sw, pc20, srv1] {
        sim.connect_power(pdu, n).unwrap();
    }

    // Router: top-level dhcp_server is NONE (disabled!), ONLY VLAN 20 sub-interface has DHCP pool enabled!
    // Auto-DNS is enabled on Router; VLAN 1 static IP on eth0 for SRV-1.
    {
        let r = sim.device_mut(rtr).unwrap();
        r.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::MASK_24);
        r.dhcp_server = None;
        r.dns_server = Some(DnsServerConfig::default_enabled());
    }
    let r_p0 = sim.device(rtr).unwrap().ports[0].id;
    sim.add_vlan_gateway(
        rtr,
        r_p0,
        20,
        Ipv4Addr::new(192, 168, 20, 1),
        Ipv4Addr::MASK_24,
        true,
    )
    .unwrap();

    // Configure SRV-1 statically on VLAN 1
    {
        let s = sim.device_mut(srv1).unwrap();
        s.name = "APP-1".into();
        s.hostname = "app-01.lan".into();
        s.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::MASK_24);
        s.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
    }

    let sw_p0 = sim.device(sw).unwrap().ports[0].id;
    let sw_p1 = sim.device(sw).unwrap().ports[1].id;
    let sw_p2 = sim.device(sw).unwrap().ports[2].id;
    let pc20_p0 = sim.device(pc20).unwrap().ports[0].id;
    let srv1_p0 = sim.device(srv1).unwrap().ports[0].id;

    sim.device_mut(sw).unwrap().port_mut(sw_p0).unwrap().vlan_mode = PortVlanMode::trunk_all();
    sim.device_mut(sw).unwrap().port_mut(sw_p1).unwrap().vlan_mode = PortVlanMode::Access(20);
    sim.device_mut(sw).unwrap().port_mut(sw_p2).unwrap().vlan_mode = PortVlanMode::Access(1);

    sim.connect_ports_with_color(rtr, r_p0, sw, sw_p0, CableColor::Yellow)
        .unwrap();
    sim.connect_ports_with_color(srv1, srv1_p0, sw, sw_p2, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(pc20, pc20_p0, sw, sw_p1, CableColor::Cyan)
        .unwrap();

    // BEFORE DHCP completes, collect_faults() must NOT falsely claim DHCP Server is disabled!
    let faults = sim.collect_faults();
    assert!(
        !faults.iter().any(|f| f.detail.contains("DHCP Server is disabled")),
        "collect_faults must recognize enabled VlanSubInterface DHCP pools: {faults:?}"
    );

    // Full 4-step DHCP DORA completes on VLAN 20
    sim.step_n(160);
    let leased_ip = sim
        .device(pc20)
        .unwrap()
        .ports[0]
        .ip
        .expect("PC on VLAN 20 must receive DHCP lease from eth0.20");
    assert!(leased_ip.in_same_subnet(Ipv4Addr::new(192, 168, 20, 0), Ipv4Addr::MASK_24));
    assert_eq!(
        sim.device(pc20).unwrap().default_gateway,
        Some(Ipv4Addr::new(192, 168, 20, 1))
    );
    assert_eq!(
        sim.device(pc20).unwrap().dns_server_ip,
        Some(Ipv4Addr::new(192, 168, 20, 1))
    );

    // DNS hostname ping from PC (VLAN 20) -> app-01.lan (VLAN 1) succeeds!
    sim.events.clear();
    sim.send_ping_by_name(pc20, "app-01.lan").unwrap();
    sim.step_n(260);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc20
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "192.168.1.20"
        }),
        "PC on VLAN 20 must resolve app-01.lan via DNS and receive ICMP-REP across Router-on-a-Stick"
    );
}

#[test]
fn test_bugfix_stp_ospf_reconvergence_and_vlan_restricted_peering() {
    use crate::{CableColor, OspfConfig, PortStpRole, PortVlanMode};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-380.0, 0.0));
    let pdu = sim.add_device(NodeKind::Pdu, Vec2::new(-240.0, 0.0));
    let r1 = sim.add_device(NodeKind::Router, Vec2::new(-160.0, -100.0));
    let r2 = sim.add_device(NodeKind::Router, Vec2::new(160.0, -100.0));
    let sw1 = sim.add_device(NodeKind::Switch, Vec2::new(-100.0, 40.0));
    let sw2 = sim.add_device(NodeKind::Switch, Vec2::new(100.0, 40.0));
    let sw3 = sim.add_device(NodeKind::Switch, Vec2::new(0.0, 160.0));

    sim.connect_power(mains, pdu).unwrap();
    for n in [r1, r2, sw1, sw2, sw3] {
        sim.connect_power(pdu, n).unwrap();
    }

    // Make SW-3 the STP Root Bridge so SW1 <-> SW2 becomes the BLOCKED redundant link!
    sim.device_mut(sw3).unwrap().stp_priority = 4096;
    for s in [sw1, sw2, sw3] {
        sim.device_mut(s).unwrap().stp_enabled = true;
    }

    // R1 (10.0.0.1/24 + LAN 10.1.0.1/24), R2 (10.0.0.2/24 + LAN 10.2.0.1/24)
    {
        let d = sim.device_mut(r1).unwrap();
        d.ports[0].set_static_ip(Ipv4Addr::new(10, 0, 0, 1), Ipv4Addr::MASK_24);
        d.ports[1].set_static_ip(Ipv4Addr::new(10, 1, 0, 1), Ipv4Addr::MASK_24);
        d.ospf = OspfConfig { enabled: true, area: 0 };
    }
    {
        let d = sim.device_mut(r2).unwrap();
        d.ports[0].set_static_ip(Ipv4Addr::new(10, 0, 0, 2), Ipv4Addr::MASK_24);
        d.ports[1].set_static_ip(Ipv4Addr::new(10, 2, 0, 1), Ipv4Addr::MASK_24);
        d.ospf = OspfConfig { enabled: true, area: 0 };
    }

    let r1_p0 = sim.device(r1).unwrap().ports[0].id;
    let r2_p0 = sim.device(r2).unwrap().ports[0].id;
    let sw1_p0 = sim.device(sw1).unwrap().ports[0].id;
    let sw1_p1 = sim.device(sw1).unwrap().ports[1].id;
    let sw1_p2 = sim.device(sw1).unwrap().ports[2].id;
    let sw2_p0 = sim.device(sw2).unwrap().ports[0].id;
    let sw2_p1 = sim.device(sw2).unwrap().ports[1].id;
    let sw2_p2 = sim.device(sw2).unwrap().ports[2].id;
    let sw3_p0 = sim.device(sw3).unwrap().ports[0].id;
    let sw3_p1 = sim.device(sw3).unwrap().ports[1].id;

    // R1 -> SW1 (12t), R2 -> SW2 (12t)
    sim.connect_ports_with_color(r1, r1_p0, sw1, sw1_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(r2, r2_p0, sw2, sw2_p0, CableColor::Cyan)
        .unwrap();
    // SW1 <-> SW2 fast Fiber (3t) -- will be BLOCKED by STP because SW3 is Root Bridge!
    let l_12 = sim
        .connect_ports_with_color(sw1, sw1_p1, sw2, sw2_p1, CableColor::Orange)
        .unwrap();
    // SW1 <-> SW3 (12t) and SW2 <-> SW3 (12t)
    let l_13 = sim
        .connect_ports_with_color(sw1, sw1_p2, sw3, sw3_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(sw2, sw2_p2, sw3, sw3_p1, CableColor::Cyan)
        .unwrap();

    // Confirm SW1 <-> SW2 has a Blocking port and OSPF skipped it (metric = 12 + 12 + 12 + 12 = 48, NOT 12 + 3 + 12 = 27)
    let sw12_blocked = sim.device(sw1).unwrap().port(sw1_p1).unwrap().stp_role
        == PortStpRole::Blocking
        || sim.device(sw2).unwrap().port(sw2_p1).unwrap().stp_role == PortStpRole::Blocking;
    assert!(sw12_blocked, "Expected STP to block SW1 <-> SW2 when SW3 is Root Bridge");
    let route_via_sw3 = sim
        .device(r1)
        .unwrap()
        .routing_table
        .lookup(Ipv4Addr::new(10, 2, 0, 10))
        .expect("R1 must learn 10.2.0.0/24 via OSPF");
    assert_eq!(
        route_via_sw3.metric, 48,
        "OSPF must skip STP-blocked SW1-SW2 link and compute cost via SW3 (48)"
    );

    // Cut SW1-SW3 and call recompute_stp() directly -> SW1-SW2 unblocks and OSPF IMMEDIATELY reconverges to metric 27!
    sim.links.get_mut(&l_13).unwrap().up = false;
    sim.recompute_stp();
    let route_after_unblock = sim
        .device(r1)
        .unwrap()
        .routing_table
        .lookup(Ipv4Addr::new(10, 2, 0, 10))
        .expect("R1 must keep 10.2.0.0/24 via unblocked SW1-SW2");
    assert_eq!(
        route_after_unblock.metric, 27,
        "recompute_stp() must immediately reconverge OSPF onto newly unblocked link (12+3+12=27)"
    );

    // Changing link latency directly and stepping reconverges OSPF metric
    sim.links.get_mut(&l_12).unwrap().latency_ticks = 20;
    sim.step();
    assert_eq!(
        sim.device(r1)
            .unwrap()
            .routing_table
            .lookup(Ipv4Addr::new(10, 2, 0, 10))
            .unwrap()
            .metric,
        44,
        "OSPF must reconverge when switch-link latency changes (12+20+12=44)"
    );

    // Restricted Trunk VLAN filtering: SW1:p0 Trunk allowing ONLY [20] must NOT peer with R2 on Access(10)
    sim.device_mut(sw1).unwrap().port_mut(sw1_p0).unwrap().vlan_mode = PortVlanMode::Trunk {
        native: 1,
        allowed: vec![20],
    };
    sim.device_mut(sw1).unwrap().port_mut(sw1_p1).unwrap().vlan_mode = PortVlanMode::trunk_all();
    sim.device_mut(sw2).unwrap().port_mut(sw2_p1).unwrap().vlan_mode = PortVlanMode::trunk_all();
    sim.device_mut(sw2).unwrap().port_mut(sw2_p0).unwrap().vlan_mode = PortVlanMode::Access(10);
    sim.recompute_ospf();
    assert!(
        sim.device(r1).unwrap().routing_table.ospf_routes.is_empty(),
        "OSPF must NOT peer across a restricted Trunk [20] into an Access(10) port"
    );
}

#[test]
fn test_bugfix_nat_vpn_wan_failover_and_traceroute_through_nat() {
    use crate::{CableColor, RuleAction, RuleTrigger, WanActivePath, WanFailoverConfig};

    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-420.0, 0.0));
    let pdu = sim.add_device(NodeKind::Pdu, Vec2::new(-300.0, 0.0));
    let pc_a = sim.add_device(NodeKind::Pc, Vec2::new(-240.0, -140.0));
    let rtr_a = sim.add_device(NodeKind::Router, Vec2::new(-80.0, -140.0));
    let fiber_modem = sim.add_device(NodeKind::CableModem, Vec2::new(60.0, -210.0));
    let cell_modem = sim.add_device(NodeKind::CellularModem, Vec2::new(60.0, -60.0));
    let isp_sw = sim.add_device(NodeKind::Switch, Vec2::new(190.0, -140.0));
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(310.0, -140.0));
    let rtr_b = sim.add_device(NodeKind::Router, Vec2::new(450.0, -140.0));
    let pc_b = sim.add_device(NodeKind::Pc, Vec2::new(590.0, -140.0));

    sim.connect_power(mains, pdu).unwrap();
    for n in [pc_a, rtr_a, fiber_modem, cell_modem, isp_sw, rtr_b, pc_b] {
        sim.connect_power(pdu, n).unwrap();
    }

    // Site A: 192.168.1.0/24, NAT ON, Primary WAN eth1 has IP in 8.8.8.0/24 (tests find_interface_for_subnet fix!)
    {
        let p = sim.device_mut(pc_a).unwrap();
        p.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 10), Ipv4Addr::MASK_24);
        p.default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
    }
    {
        let r = sim.device_mut(rtr_a).unwrap();
        r.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::MASK_24);
        r.ports[1].set_static_ip(Ipv4Addr::new(8, 8, 8, 1), Ipv4Addr::MASK_24);
        r.ports[2].set_static_ip(Ipv4Addr::new(198, 51, 100, 1), Ipv4Addr::MASK_24);
        r.firewall.nat_enabled = true;
    }
    // Site B: 192.168.2.0/24, NAT ON
    {
        let p = sim.device_mut(pc_b).unwrap();
        p.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 2, 10), Ipv4Addr::MASK_24);
        p.default_gateway = Some(Ipv4Addr::new(192, 168, 2, 1));
    }
    {
        let r = sim.device_mut(rtr_b).unwrap();
        r.ports[0].set_static_ip(Ipv4Addr::new(192, 168, 2, 1), Ipv4Addr::MASK_24);
        r.ports[1].set_static_ip(Ipv4Addr::new(203, 0, 113, 2), Ipv4Addr::MASK_24);
        r.firewall.nat_enabled = true;
    }

    let pc_a_p0 = sim.device(pc_a).unwrap().ports[0].id;
    let ra_p0 = sim.device(rtr_a).unwrap().ports[0].id;
    let ra_p1 = sim.device(rtr_a).unwrap().ports[1].id;
    let ra_p2 = sim.device(rtr_a).unwrap().ports[2].id;
    let fm_eth0 = sim.device(fiber_modem).unwrap().port_by_name("eth0").unwrap().id;
    let fm_wan0 = sim.device(fiber_modem).unwrap().port_by_name("wan0").unwrap().id;
    let cm_eth0 = sim.device(cell_modem).unwrap().port_by_name("eth0").unwrap().id;
    let cm_wan0 = sim.device(cell_modem).unwrap().port_by_name("wan0").unwrap().id;
    let isp_p0 = sim.device(isp_sw).unwrap().ports[0].id;
    let isp_p1 = sim.device(isp_sw).unwrap().ports[1].id;
    let isp_p2 = sim.device(isp_sw).unwrap().ports[2].id;
    let c_w0 = sim.device(cloud).unwrap().ports[0].id;
    let c_w1 = sim.device(cloud).unwrap().ports[1].id;
    let rb_p0 = sim.device(rtr_b).unwrap().ports[0].id;
    let rb_p1 = sim.device(rtr_b).unwrap().ports[1].id;
    let pc_b_p0 = sim.device(pc_b).unwrap().ports[0].id;

    sim.connect_ports_with_color(pc_a, pc_a_p0, rtr_a, ra_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(rtr_a, ra_p1, fiber_modem, fm_eth0, CableColor::Orange)
        .unwrap();
    sim.connect_ports_with_color(fiber_modem, fm_wan0, isp_sw, isp_p0, CableColor::Orange)
        .unwrap();
    sim.connect_ports_with_color(rtr_a, ra_p2, cell_modem, cm_eth0, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(cell_modem, cm_wan0, isp_sw, isp_p1, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(isp_sw, isp_p2, cloud, c_w0, CableColor::Orange)
        .unwrap();
    sim.connect_ports_with_color(rtr_b, rb_p1, cloud, c_w1, CableColor::Red)
        .unwrap();
    sim.connect_ports_with_color(pc_b, pc_b_p0, rtr_b, rb_p0, CableColor::Cyan)
        .unwrap();

    sim.device_mut(rtr_a).unwrap().wan_failover = Some(WanFailoverConfig {
        primary_port: Some(ra_p1),
        backup_port: Some(ra_p2),
        optional_bgp_asn: Some(65100),
        active_path: WanActivePath::Primary,
    });
    sim.recompute_wan_failover();
    let tid = sim.add_vpn_tunnel(rtr_a, rtr_b, None).unwrap();
    assert!(sim.vpn_tunnels[&tid].active);

    // Force Backup WAN while Primary Fiber is STILL physically UP via automation rule!
    let dummy_off = sim.add_device(NodeKind::Pc, Vec2::new(-500.0, 200.0));
    let _rule = sim.add_automation_rule(
        "Force Backup".into(),
        RuleTrigger::NodeLostPower(dummy_off),
        RuleAction::SwitchWanToBackup(rtr_a),
        100,
    );
    sim.step();
    assert_eq!(
        sim.device(rtr_a)
            .unwrap()
            .wan_failover
            .as_ref()
            .unwrap()
            .active_path,
        WanActivePath::Backup
    );
    assert!(
        sim.vpn_tunnels[&tid].active,
        "VPN must remain active over Backup WAN after failover"
    );

    // 1. VPN ping (PC-A -> PC-B): warm up ISP switch MAC table, then verify ping 2 traverses
    //    ONLY Backup cell_modem in BOTH directions and NEVER leaks back over inactive Primary fiber_modem!
    sim.send_ping(pc_a, Ipv4Addr::new(192, 168, 2, 10)).unwrap();
    sim.step_n(320);

    sim.events.clear();
    sim.send_ping(pc_a, Ipv4Addr::new(192, 168, 2, 10)).unwrap();
    sim.step_n(320);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc_a
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "192.168.2.10"
        }),
        "VPN ping must succeed bidirectionally over Backup WAN"
    );
    assert!(
        sim.events
            .iter()
            .any(|e| e.node_id == cell_modem && e.protocol == "VPN-ENC"),
        "VPN traffic must traverse Backup cell_modem"
    );
    assert!(
        !sim.events
            .iter()
            .any(|e| e.node_id == fiber_modem && e.protocol == "VPN-ENC"),
        "Return VPN traffic must NOT leak back over inactive Primary fiber_modem!"
    );

    // 2. Public NAT ping (PC-A -> 8.8.8.8): MUST succeed over Backup even though Primary eth1 is 8.8.8.1/24!
    sim.send_ping(pc_a, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
    sim.step_n(320);
    sim.events.clear();
    sim.send_ping(pc_a, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
    sim.step_n(320);
    assert!(
        sim.events.iter().any(|e| {
            e.node_id == pc_a
                && e.protocol == "ICMP-REP"
                && e.action == SimAction::Delivered
                && e.src_ip == "8.8.8.8"
        }),
        "NAT ping to 8.8.8.8 must fail over to Backup WAN even when Primary port has an IP in 8.8.8.0/24"
    );
    assert!(
        !sim.events.iter().any(|e| e.node_id == fiber_modem),
        "NAT ping to 8.8.8.8 must not use inactive Primary fiber_modem"
    );

    // 3. Traceroute through NAT router across an extra WAN router hop receives reverse-NATed ICMP TimeExceeded!
    let mut tr_sim = Simulation::new();
    let tr_mains = tr_sim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, 0.0));
    let tr_pc = tr_sim.add_device(NodeKind::Pc, Vec2::new(-180.0, 0.0));
    let tr_nat = tr_sim.add_device(NodeKind::Router, Vec2::new(-20.0, 0.0));
    let tr_isp = tr_sim.add_device(NodeKind::Router, Vec2::new(140.0, 0.0));
    let tr_cloud = tr_sim.add_device(NodeKind::Cloud, Vec2::new(300.0, 0.0));
    for n in [tr_pc, tr_nat, tr_isp] {
        tr_sim.connect_power(tr_mains, n).unwrap();
    }
    tr_sim.device_mut(tr_pc).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 1, 10), Ipv4Addr::MASK_24);
    tr_sim.device_mut(tr_pc).unwrap().default_gateway = Some(Ipv4Addr::new(192, 168, 1, 1));
    tr_sim.device_mut(tr_nat).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::MASK_24);
    tr_sim.device_mut(tr_nat).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(203, 0, 113, 2), Ipv4Addr::MASK_24);
    tr_sim.device_mut(tr_nat).unwrap().firewall.nat_enabled = true;
    tr_sim.device_mut(tr_isp).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(203, 0, 113, 1), Ipv4Addr::MASK_24);
    tr_sim.device_mut(tr_isp).unwrap().ports[1]
        .set_static_ip(Ipv4Addr::new(8, 8, 8, 1), Ipv4Addr::MASK_24);
    let p_pc0 = tr_sim.device(tr_pc).unwrap().ports[0].id;
    let p_n0 = tr_sim.device(tr_nat).unwrap().ports[0].id;
    let p_n1 = tr_sim.device(tr_nat).unwrap().ports[1].id;
    let p_i0 = tr_sim.device(tr_isp).unwrap().ports[0].id;
    let p_i1 = tr_sim.device(tr_isp).unwrap().ports[1].id;
    let p_c0 = tr_sim.device(tr_cloud).unwrap().ports[0].id;
    tr_sim.connect_ports(tr_pc, p_pc0, tr_nat, p_n0).unwrap();
    tr_sim
        .connect_ports_with_color(tr_nat, p_n1, tr_isp, p_i0, CableColor::Red)
        .unwrap();
    tr_sim
        .connect_ports_with_color(tr_isp, p_i1, tr_cloud, p_c0, CableColor::Red)
        .unwrap();

    tr_sim.send_traceroute(tr_pc, Ipv4Addr::new(8, 8, 8, 8)).unwrap();
    tr_sim.step_n(400);
    let tr_term = tr_sim.device(tr_pc).unwrap().terminal_lines.join("\n");
    assert!(
        tr_term.contains("203.0.113.1") && tr_term.contains("8.8.8.8") && tr_term.contains("destination reached"),
        "Traceroute through NAT must reverse-NAT ICMP TimeExceeded from ISP hop and reach 8.8.8.8:\n{tr_term}"
    );
}

#[test]
fn test_bugfix_lb_health_isolation_and_reset_runtime_state_completeness() {
    use crate::{
        CableColor, RuleAction, RuleTrigger, ServerRole, TrafficKind, WanActivePath,
        WanFailoverConfig,
    };

    let mut sim = Simulation::with_starter_topology();
    let rack = *sim.racks.keys().next().unwrap();
    let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let web1 = sim.devices.values().find(|d| d.name == "WEB-SRV").unwrap().id;
    let mains1 = sim.devices.values().find(|d| d.name == "MAINS-1").unwrap().id;

    // Add LoadBalancer wired to SW-1
    let lb = sim.add_device_in_rack(NodeKind::LoadBalancer, rack, 5).unwrap();
    sim.connect_power(pdu1, lb).unwrap();
    sim.device_mut(lb).unwrap().ports[0]
        .set_static_ip(Ipv4Addr::new(192, 168, 1, 5), Ipv4Addr::MASK_24);
    sim.device_mut(lb).unwrap().lb_config.as_mut().unwrap().vip =
        Some(Ipv4Addr::new(192, 168, 1, 100));
    let lb_p0 = sim.device(lb).unwrap().ports[0].id;
    let sw1_p5 = sim.device(sw1).unwrap().first_free_port().unwrap();
    let lb_link = sim.connect_ports(lb, lb_p0, sw1, sw1_p5).unwrap();

    assert_eq!(sim.discover_lb_backends(lb).unwrap(), 1);
    let web1_ip = Ipv4Addr::new(192, 168, 1, 20);
    assert_eq!(
        sim.device(lb).unwrap().lb_config.as_ref().unwrap().healthy.get(&web1_ip),
        Some(&true)
    );

    // Cut LB <-> SW-1 uplink: WEB-1 is still wired to SW-1 and powered, yet ISOLATED from LB -> healthy MUST become false!
    sim.links.get_mut(&lb_link).unwrap().up = false;
    sim.probe_lb_health();
    assert_eq!(
        sim.device(lb).unwrap().lb_config.as_ref().unwrap().healthy.get(&web1_ip),
        Some(&false),
        "LB health probe must detect when LB uplink is isolated from backend subnet"
    );
    sim.links.get_mut(&lb_link).unwrap().up = true;
    sim.probe_lb_health();
    assert_eq!(
        sim.device(lb).unwrap().lb_config.as_ref().unwrap().healthy.get(&web1_ip),
        Some(&true)
    );

    // Add a DHCP PC, let it acquire a lease, saturate a 100M link, trigger an automation rule, force WAN backup
    let dhcp_pc = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -240.0));
    sim.connect_power(mains1, dhcp_pc).unwrap();
    let sw2 = sim.add_device_in_rack(NodeKind::Switch, rack, 8).unwrap();
    sim.connect_power(pdu1, sw2).unwrap();
    let web_link = sim.device(web1).unwrap().ports[0].link_id.unwrap();
    sim.set_link_color(web_link, CableColor::Green); // 100M link
    sim.send_traffic_packet(pc1, web1_ip, TrafficKind::BulkBackup, 250.0, None)
        .ok();
    sim.step_n(40);

    // Connect dhcp_pc -> sw2 -> lb_link's switch? Put sw2 on rtr1:eth2 or swap pc2 to sw2
    let pc2 = sim.devices.values().find(|d| d.name == "PC-2").unwrap().id;
    let pc2_link = sim.device(pc2).unwrap().ports[0].link_id.unwrap();
    sim.disconnect_link(pc2_link);
    let sw1_open = sim.device(sw1).unwrap().first_free_port().unwrap();
    let sw2_p0 = sim.device(sw2).unwrap().ports[0].id;
    let sw2_p1 = sim.device(sw2).unwrap().ports[1].id;
    let dpc_p0 = sim.device(dhcp_pc).unwrap().ports[0].id;
    sim.connect_ports(sw1, sw1_open, sw2, sw2_p0).unwrap();
    sim.connect_ports(dhcp_pc, dpc_p0, sw2, sw2_p1).unwrap();

    // Snapshot while DHCP-DISC is in flight, then restore_snapshot -> dhcp_discover_sent must be reset!
    let snap_in_flight = sim.snapshot();
    assert!(sim.device(dhcp_pc).unwrap().ports[0].dhcp_discover_sent);
    sim.restore_snapshot(&snap_in_flight);
    assert!(
        !sim.device(dhcp_pc).unwrap().ports[0].dhcp_discover_sent,
        "restore_snapshot clears in_flight frames so it must also clear dhcp_discover_sent"
    );

    // Acquire lease on dhcp_pc
    sim.renew_dhcp(dhcp_pc).unwrap();
    sim.step_n(160);
    assert!(sim.device(dhcp_pc).unwrap().ports[0].ip.is_some());
    assert!(sim.device(dhcp_pc).unwrap().dhcp_leased_gateway.is_some());
    assert!(sim.device(dhcp_pc).unwrap().dhcp_leased_dns.is_some());

    // Configure WAN failover on RTR-1 and force backup via automation rule
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(420.0, 0.0));
    let r_p1 = sim.device(rtr1).unwrap().ports[1].id;
    let r_p2 = sim.device(rtr1).unwrap().ports[2].id;
    let c_w0 = sim.device(cloud).unwrap().ports[0].id;
    let c_w1 = sim.device(cloud).unwrap().ports[1].id;
    sim.connect_ports_with_color(rtr1, r_p1, cloud, c_w0, CableColor::Orange)
        .unwrap();
    sim.connect_ports_with_color(rtr1, r_p2, cloud, c_w1, CableColor::Red)
        .unwrap();
    sim.device_mut(rtr1).unwrap().wan_failover = Some(WanFailoverConfig {
        primary_port: Some(r_p1),
        backup_port: Some(r_p2),
        optional_bgp_asn: None,
        active_path: WanActivePath::Primary,
    });
    sim.recompute_wan_failover();
    let off_node = sim.add_device(NodeKind::Server, Vec2::new(500.0, 200.0));
    let _ = ServerRole::Web;
    let rule_id = sim.add_automation_rule(
        "Force Backup".into(),
        RuleTrigger::NodeLostPower(off_node),
        RuleAction::SwitchWanToBackup(rtr1),
        50,
    );
    sim.step();
    assert_eq!(
        sim.device(rtr1).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Backup
    );
    assert_eq!(sim.automation_rules[&rule_id].fire_count, 1);

    // Now call reset_runtime_state(): EVERYTHING runtime must be cleanly reset while static configs stay intact!
    let snap_before_reset = sim.snapshot();
    sim.reset_runtime_state();

    assert_eq!(sim.current_tick, 0);
    assert!(sim.events.is_empty());
    assert!(sim.syslog.is_empty());
    assert!(sim.in_flight.is_empty());
    // DHCP client leased IP/mask/gateway/DNS MUST be cleared!
    let dpc = sim.device(dhcp_pc).unwrap();
    assert_eq!(
        dpc.ports[0].ip, None,
        "reset_runtime_state must clear leased IP on dhcp_client == true port"
    );
    assert_eq!(dpc.ports[0].subnet_mask, None);
    assert_eq!(dpc.default_gateway, None);
    assert_eq!(dpc.dns_server_ip, None);
    // Static PC-1 IP/gateway/DNS MUST be preserved!
    let static_pc1 = sim.device(pc1).unwrap();
    assert_eq!(static_pc1.ports[0].ip, Some(Ipv4Addr::new(192, 168, 1, 10)));
    assert_eq!(static_pc1.default_gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
    // Link utilization & saturated_drops MUST be cleared!
    for l in sim.links.values() {
        assert_eq!(l.current_mbps, 0.0);
        assert_eq!(l.utilization_pct, 0.0);
        assert_eq!(l.saturated_drops, 0);
    }
    // Automation counters & forced_wan_backup MUST be cleared (WAN returns to Primary)!
    assert_eq!(sim.automation_rules[&rule_id].fire_count, 0);
    assert_eq!(sim.automation_rules[&rule_id].last_fired_tick, None);
    assert_eq!(
        sim.device(rtr1).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Primary,
        "reset_runtime_state must clear forced_wan_backup so Primary WAN becomes active again"
    );
    assert!(
        snap_before_reset.topology_eq(&sim.snapshot()),
        "reset_runtime_state must not break TopologySnapshot::topology_eq()"
    );
}

#[test]
fn test_bugfix_automation_no_syslog_spam_and_switch_wan_recovery() {
    use crate::{CableColor, RuleAction, RuleTrigger, WanActivePath, WanFailoverConfig};

    // 1. SetPowerSwitch { on: true } must NOT spam AUTO syslog on every cooldown when already ON!
    let mut sim = Simulation::new();
    let mains = sim.add_device(NodeKind::PowerSource, Vec2::new(-200.0, 0.0));
    let generator = sim.add_device(NodeKind::DieselGenerator, Vec2::new(0.0, 0.0));
    sim.device_mut(generator).unwrap().power.power_switch = false;
    sim.device_mut(mains).unwrap().power.power_switch = false;

    let r_gen = sim.add_automation_rule(
        "Start Gen".into(),
        RuleTrigger::NodeLostPower(mains),
        RuleAction::SetPowerSwitch {
            node: generator,
            on: true,
        },
        20,
    );
    sim.step(); // fires once: generator false -> true (1 AUTO syslog)
    assert!(sim.device(generator).unwrap().power.power_switch);
    let auto_logs_first = sim.syslog.iter().filter(|s| s.category == "AUTO").count();
    assert_eq!(auto_logs_first, 1);

    // Step through 5 full cooldowns while generator is ALREADY ON -> zero additional AUTO syslog spam!
    sim.step_n(120);
    assert!(sim.automation_rules[&r_gen].fire_count >= 5);
    let auto_logs_after = sim.syslog.iter().filter(|s| s.category == "AUTO").count();
    assert_eq!(
        auto_logs_after, 1,
        "SetPowerSwitch must NOT spam AUTO syslog every cooldown when target is already ON"
    );

    // 2. SwitchWanToBackup recovery paths: rule disable, port bounce, WAN reconfigure, and backup failure
    let mut wsim = Simulation::new();
    let wmains = wsim.add_device(NodeKind::PowerSource, Vec2::new(-320.0, 0.0));
    let rtr = wsim.add_device(NodeKind::Router, Vec2::new(-80.0, 0.0));
    let cloud = wsim.add_device(NodeKind::Cloud, Vec2::new(160.0, 0.0));
    let trigger_pc = wsim.add_device(NodeKind::Pc, Vec2::new(-320.0, 140.0)); // unpowered -> triggers
    wsim.connect_power(wmains, rtr).unwrap();

    let p1 = wsim.device(rtr).unwrap().ports[1].id;
    let p2 = wsim.device(rtr).unwrap().ports[2].id;
    let c0 = wsim.device(cloud).unwrap().ports[0].id;
    let c1 = wsim.device(cloud).unwrap().ports[1].id;
    let l_pri = wsim
        .connect_ports_with_color(rtr, p1, cloud, c0, CableColor::Orange)
        .unwrap();
    let l_bak = wsim
        .connect_ports_with_color(rtr, p2, cloud, c1, CableColor::Red)
        .unwrap();
    let _ = l_pri;

    wsim.device_mut(rtr).unwrap().wan_failover = Some(WanFailoverConfig {
        primary_port: Some(p1),
        backup_port: Some(p2),
        optional_bgp_asn: None,
        active_path: WanActivePath::Primary,
    });
    wsim.recompute_wan_failover();
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Primary
    );

    let r_wan = wsim.add_automation_rule(
        "Force Backup".into(),
        RuleTrigger::NodeLostPower(trigger_pc),
        RuleAction::SwitchWanToBackup(rtr),
        100,
    );
    wsim.step();
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Backup
    );

    // (a) Disabling the SwitchWanToBackup rule recovers back to Primary!
    wsim.set_automation_rule_enabled(r_wan, false);
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Primary,
        "Disabling SwitchWanToBackup rule must recover WAN to Primary"
    );

    // Re-enable rule and trigger again -> forced Backup
    wsim.set_automation_rule_enabled(r_wan, true);
    wsim.step_n(101);
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Backup
    );

    // (b) If Backup fails while Primary is healthy, never strand router in Down!
    wsim.links.get_mut(&l_bak).unwrap().up = false;
    wsim.recompute_wan_failover();
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Primary,
        "Forced backup must fall back to healthy Primary if Backup link fails"
    );
    wsim.links.get_mut(&l_bak).unwrap().up = true;
    wsim.recompute_wan_failover();
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Backup
    );

    // (c) User bouncing/re-enabling Primary WAN port clears forced backup and recovers to Primary!
    wsim.device_mut(rtr).unwrap().port_mut(p1).unwrap().admin_up = false;
    wsim.recompute_wan_failover();
    wsim.device_mut(rtr).unwrap().port_mut(p1).unwrap().admin_up = true;
    wsim.recompute_wan_failover();
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Primary,
        "Bouncing/re-enabling Primary WAN port must recover from SwitchWanToBackup"
    );

    // (d) Reconfiguring WAN failover ports clears forced backup
    wsim.step_n(101);
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Backup
    );
    wsim.device_mut(rtr).unwrap().wan_failover.as_mut().unwrap().backup_port = None;
    wsim.recompute_wan_failover();
    assert_eq!(
        wsim.device(rtr).unwrap().wan_failover.as_ref().unwrap().active_path,
        WanActivePath::Primary
    );
}

#[test]
fn test_bugfix_playbooks_edge_cases_idempotency_and_multi_router_vlan20() {
    use crate::{CableColor, PlaybookKind, PortVlanMode};

    // 1. Empty topology: all 4 playbooks return clean Err with zero panics
    let mut empty = Simulation::new();
    for kind in PlaybookKind::ALL {
        assert!(
            empty.execute_playbook(kind).is_err(),
            "Playbook {kind:?} should return Err on empty topology"
        );
    }

    // 2. Starter Rack: idempotency when running playbooks twice
    let mut starter = Simulation::with_starter_topology();
    assert!(starter.execute_playbook(PlaybookKind::IsolateCamerasVlan20).is_err());
    for kind in [
        PlaybookKind::ConfigureLanDhcpDns,
        PlaybookKind::EnableOspfEverywhere,
        PlaybookKind::EnableEdgeNatAndWaf,
    ] {
        starter.execute_playbook(kind).unwrap();
        let snap1 = starter.snapshot();
        starter.execute_playbook(kind).unwrap();
        assert!(
            snap1.topology_eq(&starter.snapshot()),
            "Running {kind:?} twice must be idempotent"
        );
    }

    // 3. Multi-switch + multi-L3 (RTR-1 + FW-1 on same LAN) + PCs + Cameras + NVR
    let mut sim = Simulation::with_starter_topology();
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let rack1 = *sim.racks.keys().next().unwrap();

    // Add second L3 device (Firewall) + second switch (PoE Switch) + PC-3 + Camera + NVR
    let fw1 = sim.add_device_in_rack(NodeKind::Firewall, rack1, 5).unwrap();
    let cam_rack = sim.add_rack(Some("CAM-RACK".into()), Vec2::new(400.0, 0.0), 6);
    let poe_sw = sim.add_device_in_rack(NodeKind::PoeSwitch, cam_rack, 1).unwrap();
    let nvr = sim.add_device_in_rack(NodeKind::Nvr, cam_rack, 2).unwrap();
    let cam1 = sim.add_device(NodeKind::IpCamera, Vec2::new(580.0, -60.0));
    let pc3 = sim.add_device(NodeKind::Pc, Vec2::new(580.0, 80.0));
    sim.connect_power(pdu1, fw1).unwrap();
    sim.connect_power(pdu1, poe_sw).unwrap();
    sim.connect_power(pdu1, nvr).unwrap();
    sim.connect_power(pdu1, pc3).unwrap();

    let sw1_p5 = sim.device(sw1).unwrap().first_free_port().unwrap();
    let poe_p0 = sim.device(poe_sw).unwrap().ports[0].id;
    let poe_p1 = sim.device(poe_sw).unwrap().ports[1].id;
    let poe_p2 = sim.device(poe_sw).unwrap().ports[2].id;
    let poe_p3 = sim.device(poe_sw).unwrap().ports[3].id;
    let poe_p4 = sim.device(poe_sw).unwrap().ports[4].id;
    let fw_lan0 = sim.device(fw1).unwrap().port_by_name("lan0").unwrap().id;
    let cam1_p0 = sim.device(cam1).unwrap().ports[0].id;
    let nvr_p0 = sim.device(nvr).unwrap().ports[0].id;
    let pc3_p0 = sim.device(pc3).unwrap().ports[0].id;

    sim.connect_ports_with_color(sw1, sw1_p5, poe_sw, poe_p0, CableColor::Yellow)
        .unwrap();
    sim.connect_ports_with_color(poe_sw, poe_p1, cam1, cam1_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(poe_sw, poe_p2, nvr, nvr_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(poe_sw, poe_p3, pc3, pc3_p0, CableColor::Cyan)
        .unwrap();
    sim.connect_ports_with_color(poe_sw, poe_p4, fw1, fw_lan0, CableColor::Yellow)
        .unwrap();

    sim.execute_playbook(PlaybookKind::IsolateCamerasVlan20).unwrap();

    // PCs stay on Access(1), while Camera + NVR are isolated on Access(20)!
    assert_eq!(
        sim.device(sw1).unwrap().ports[0].vlan_mode,
        PortVlanMode::Access(1),
        "PC-1 switch port must stay on VLAN 1"
    );
    assert_eq!(
        sim.device(poe_sw).unwrap().port(poe_p3).unwrap().vlan_mode,
        PortVlanMode::Access(1),
        "PC-3 on PoE switch must stay on VLAN 1"
    );
    assert_eq!(
        sim.device(poe_sw).unwrap().port(poe_p1).unwrap().vlan_mode,
        PortVlanMode::Access(20)
    );
    assert_eq!(
        sim.device(poe_sw).unwrap().port(poe_p2).unwrap().vlan_mode,
        PortVlanMode::Access(20)
    );

    // Only ONE L3 gateway (RTR-1, NOT both RTR-1 and FW-1) gets 192.168.20.1/24 (zero duplicate IP conflict!)
    let v20_gw_count = [rtr1, fw1]
        .iter()
        .filter(|&&nid| {
            sim.device(nid)
                .unwrap()
                .ports
                .iter()
                .any(|p| p.sub_interface(20).is_some())
        })
        .count();
    assert_eq!(
        v20_gw_count, 1,
        "IsolateCamerasVlan20 must assign 192.168.20.1/24 to only one L3 gateway per switch fabric"
    );
    assert!(sim.device(rtr1).unwrap().ports[0].sub_interface(20).is_some());

    // Step so CAM-1 and NVR acquire VLAN 20 DHCP leases
    sim.step_n(200);
    let leases_before = sim.device(rtr1).unwrap().ports[0]
        .sub_interface(20)
        .unwrap()
        .dhcp_pool
        .as_ref()
        .unwrap()
        .leases
        .clone();
    assert_eq!(leases_before.len(), 2);

    // Running IsolateCamerasVlan20 a SECOND time is idempotent AND preserves live VLAN 20 leases!
    let snap_after_first = sim.snapshot();
    sim.execute_playbook(PlaybookKind::IsolateCamerasVlan20).unwrap();
    assert!(snap_after_first.topology_eq(&sim.snapshot()));
    assert_eq!(
        sim.device(rtr1).unwrap().ports[0]
            .sub_interface(20)
            .unwrap()
            .dhcp_pool
            .as_ref()
            .unwrap()
            .leases,
        leases_before,
        "Re-running IsolateCamerasVlan20 must preserve existing VLAN 20 DHCP leases"
    );
    let _ = pc1;
}

#[test]
fn test_bugfix_long_run_10000_ticks_memory_bounds_floats_and_cli() {
    use crate::cli::execute_command;
    use crate::{
        BreakerCircuit, CableColor, EthernetFrame, EtherType, IcmpKind, IcmpPacket, InFlightFrame,
        IpProtocol, Ipv4Packet, L2Payload, L3Payload, LinkId, MacAddr, NodeId, PacketId,
        PacketVisualKind, PortId, RuleAction, RuleTrigger, TrafficKind,
    };

    // 1. Arithmetic & NaN/Inf float guards
    let max_cb = BreakerCircuit {
        slot: 1,
        label: "MAX".into(),
        enabled: true,
        max_watts: u32::MAX,
        tripped: false,
        current_load_watts: 0,
    };
    assert_eq!(max_cb.amps_approx(), u32::MAX / 120);

    let dummy_frame = InFlightFrame {
        id: 1,
        link_id: LinkId(1),
        from_node: NodeId(1),
        from_port: PortId(1),
        to_node: NodeId(2),
        to_port: PortId(2),
        depart_tick: 10,
        arrive_tick: 20,
        frame: EthernetFrame {
            id: PacketId(1),
            src_mac: MacAddr::ZERO,
            dst_mac: MacAddr::BROADCAST,
            vlan_tag: None,
            encrypted: false,
            ethertype: EtherType::Ipv4,
            payload: L2Payload::Ipv4(Ipv4Packet {
                src_ip: Ipv4Addr::UNSPECIFIED,
                dst_ip: Ipv4Addr::BROADCAST,
                ttl: 64,
                protocol: IpProtocol::Icmp,
                payload: L3Payload::Icmp(IcmpPacket {
                    kind: IcmpKind::EchoRequest,
                    identifier: 1,
                    sequence: 1,
                    origin_node: NodeId(1),
                    is_traceroute: false,
                    traceroute_target: None,
                    sent_ttl: 64,
                    sent_tick: 10,
                }),
            }),
        },
        visual: PacketVisualKind::IcmpRequest,
    };
    assert!(dummy_frame.progress(15, f32::NAN).is_finite());
    assert!(dummy_frame.progress(15, f32::INFINITY).is_finite());

    // 2. 10,000-tick stress test with NAT + Cloud + WAF + DDoS + HTTP Flow + Ambient Traffic + Rules
    let mut sim = Simulation::with_starter_topology();
    let rtr1 = sim.devices.values().find(|d| d.name == "RTR-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;
    let pdu1 = sim.devices.values().find(|d| d.name == "PDU-1").unwrap().id;
    let waf_rack = sim.add_rack(Some("WAF".into()), Vec2::new(400.0, 0.0), 4);
    let waf = sim.add_device_in_rack(NodeKind::DdosWaf, waf_rack, 1).unwrap();
    let cloud = sim.add_device(NodeKind::Cloud, Vec2::new(600.0, 0.0));
    sim.connect_power(pdu1, waf).unwrap();
    sim.device_mut(rtr1).unwrap().firewall.nat_enabled = true;
    let r_p1 = sim.device(rtr1).unwrap().ports[1].id;
    let w_clean = sim.device(waf).unwrap().port_by_name("clean0").unwrap().id;
    let w_wan = sim.device(waf).unwrap().port_by_name("wan0").unwrap().id;
    let c_w0 = sim.device(cloud).unwrap().ports[0].id;
    sim.connect_ports_with_color(rtr1, r_p1, waf, w_clean, CableColor::Yellow)
        .unwrap();
    sim.connect_ports_with_color(waf, w_wan, cloud, c_w0, CableColor::Red)
        .unwrap();

    // NaN / Inf flow rates and rule thresholds are sanitized cleanly
    let nan_flow = sim.add_traffic_flow(
        "NaN Flow".into(),
        pc1,
        Ipv4Addr::new(8, 8, 8, 8),
        TrafficKind::HttpWeb,
        f32::NAN,
        10,
    );
    let inf_flow = sim.add_traffic_flow(
        "Inf Flow".into(),
        pc1,
        Ipv4Addr::new(8, 8, 8, 8),
        TrafficKind::HttpWeb,
        f32::INFINITY,
        10,
    );
    assert_eq!(sim.flows[&nan_flow].rate_mbps, 0.0);
    assert_eq!(sim.flows[&inf_flow].rate_mbps, 0.0);
    sim.remove_traffic_flow(nan_flow);
    sim.remove_traffic_flow(inf_flow);

    sim.add_traffic_flow(
        "HTTP".into(),
        pc1,
        Ipv4Addr::new(8, 8, 8, 8),
        TrafficKind::HttpWeb,
        30.0,
        25,
    );
    sim.add_traffic_flow(
        "DDoS".into(),
        cloud,
        Ipv4Addr::new(203, 0, 113, (rtr1.0 % 200 + 10) as u8),
        TrafficKind::DdosFlood,
        500.0,
        20,
    );
    let r_nan = sim.add_automation_rule(
        "NaN Pct".into(),
        RuleTrigger::UpsBatteryBelow {
            ups: NodeId(99),
            pct: f32::NAN,
        },
        RuleAction::LogNocAlert("alert".into()),
        60,
    );
    if let RuleTrigger::UpsBatteryBelow { pct, .. } = sim.automation_rules[&r_nan].trigger {
        assert!(pct.is_finite());
    }
    sim.ambient_traffic_enabled = true;

    sim.step_n(10_000);

    assert!(sim.events.len() <= 2000);
    assert!(sim.syslog.len() <= 500);
    assert!(sim.visual_drops.len() <= 256);
    assert!(sim.visual_ripples.len() <= 256);
    assert!(sim.in_flight.len() < 128);
    let summary = sim.noc_summary();
    assert!(summary.fleet_up_pct.is_finite());
    assert!(summary.active_flows_mbps.is_finite());
    for link in sim.links.values() {
        assert!(link.current_mbps.is_finite());
        assert!(link.utilization_pct.is_finite());
    }

    // 3. CLI edge cases: non-existent NodeId, VLAN sub-interfaces in `ip addr`, expired ARP hidden in `arp -a`, extra args usage
    assert_eq!(
        execute_command(&mut sim, NodeId(99_999), "ip addr"),
        vec!["Device not found".to_string()]
    );
    let r_p0 = sim.device(rtr1).unwrap().ports[0].id;
    sim.add_vlan_gateway(
        rtr1,
        r_p0,
        30,
        Ipv4Addr::new(192, 168, 30, 1),
        Ipv4Addr::MASK_24,
        false,
    )
    .unwrap();
    let ip_out = execute_command(&mut sim, rtr1, "ip addr").join("\n");
    assert!(ip_out.contains("vlan 30: inet 192.168.30.1/24"));

    // Insert an already-expired ARP entry -> `arp -a` must not display it!
    sim.device_mut(pc1).unwrap().arp_cache.entries.clear();
    sim.device_mut(pc1).unwrap().arp_cache.insert(
        Ipv4Addr::new(192, 168, 1, 250),
        MacAddr::from_seq(999),
        0,
    );
    let arp_out = execute_command(&mut sim, pc1, "arp -a").join("\n");
    assert!(
        arp_out.contains("ARP cache is empty"),
        "Expired ARP entries must not appear in `arp -a`: {arp_out}"
    );
    assert!(execute_command(&mut sim, pc1, "ping 1.2.3.4 extra")[0].starts_with("Usage:"));
    assert!(execute_command(&mut sim, pc1, "nslookup foo bar")[0].starts_with("Usage:"));
    assert!(execute_command(&mut sim, pc1, "traceroute 1.2.3.4 extra")[0].starts_with("Usage:"));
}


#[test]
fn test_bugfix_dhcp_lease_serialization_hygiene_clipboard_and_export_json() {
    use crate::{CableColor, ClipboardData};

    let mut sim = Simulation::with_starter_topology();
    let mains1 = sim.devices.values().find(|d| d.name == "MAINS-1").unwrap().id;
    let sw1 = sim.devices.values().find(|d| d.name == "SW-1").unwrap().id;
    let pc1 = sim.devices.values().find(|d| d.name == "PC-1").unwrap().id;

    // Add a DHCP client PC, wire it into Starter Rack, and let DHCP DORA + ping complete
    // so it has a live leased IP, leased gateway, leased DNS, and populated ARP cache!
    let dhcp_pc = sim.add_device(NodeKind::Pc, Vec2::new(-300.0, -240.0));
    sim.connect_power(mains1, dhcp_pc).unwrap();
    let dpc_p0 = sim.device(dhcp_pc).unwrap().ports[0].id;
    let sw_free = sim.device(sw1).unwrap().first_free_port().unwrap();
    sim.connect_ports_with_color(dhcp_pc, dpc_p0, sw1, sw_free, CableColor::Cyan)
        .unwrap();

    let snap_before_lease = sim.snapshot();
    sim.step_n(120);
    sim.send_ping_between_nodes(dhcp_pc, pc1).unwrap();
    sim.step_n(120);

    {
        let dev = sim.device(dhcp_pc).unwrap();
        assert!(dev.ports[0].dhcp_client);
        assert!(dev.ports[0].ip.is_some());
        assert_eq!(dev.default_gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(dev.dhcp_leased_gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(dev.dns_server_ip, Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(dev.dhcp_leased_dns, Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(!dev.arp_cache.entries.is_empty());
    }

    // 1. ClipboardData JSON round-trip (as used by Ctrl+C / Ctrl+V & custom templates in sim-app)
    let clip = sim.copy_selection(&[], &[dhcp_pc, pc1]);
    let clip_json = serde_json::to_string_pretty(&clip).unwrap();
    let decoded: ClipboardData = serde_json::from_str(&clip_json).unwrap();
    let pasted = sim.paste_clipboard(&decoded, Vec2::new(80.0, 80.0), None);
    assert_eq!(pasted.all_nodes.len(), 2);

    let dhcp_clone = pasted
        .all_nodes
        .iter()
        .map(|&id| sim.device(id).unwrap())
        .find(|d| d.ports[0].dhcp_client)
        .expect("Expected pasted DHCP client PC");
    assert_eq!(
        dhcp_clone.ports[0].ip, None,
        "Clipboard JSON round-trip must not leak leased IP onto dhcp_client clone"
    );
    assert_eq!(dhcp_clone.ports[0].subnet_mask, None);
    assert_eq!(
        dhcp_clone.default_gateway, None,
        "Clipboard JSON round-trip must not turn DHCP-leased gateway into static config"
    );
    assert_eq!(
        dhcp_clone.dns_server_ip, None,
        "Clipboard JSON round-trip must not turn DHCP-leased DNS into static config"
    );
    assert!(dhcp_clone.arp_cache.entries.is_empty());

    // Static PC-1 clone MUST still preserve its static IP, gateway, and DNS (with clean ARP cache)
    let static_clone = pasted
        .all_nodes
        .iter()
        .map(|&id| sim.device(id).unwrap())
        .find(|d| !d.ports[0].dhcp_client)
        .expect("Expected pasted static PC-1");
    assert_eq!(static_clone.ports[0].ip, Some(Ipv4Addr::new(192, 168, 1, 10)));
    assert_eq!(static_clone.default_gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
    assert_eq!(static_clone.dns_server_ip, Some(Ipv4Addr::new(192, 168, 1, 1)));
    assert!(static_clone.arp_cache.entries.is_empty());

    // Remove the two pasted clones so sim matches snap_before_lease structurally
    for nid in pasted.all_nodes {
        sim.remove_device(nid);
    }

    // 2. export_json / import_json round-trip after live DHCP lease
    let topo_json = sim.export_json("dhcp-hygiene-save").unwrap();
    let mut reloaded = Simulation::new();
    reloaded.import_json(&topo_json).unwrap();

    let dpc_re = reloaded.device(dhcp_pc).unwrap();
    assert!(dpc_re.ports[0].dhcp_client);
    assert_eq!(
        dpc_re.ports[0].ip, None,
        "export_json must not persist ephemeral DHCP-leased IP without server lease table"
    );
    assert_eq!(dpc_re.ports[0].subnet_mask, None);
    assert_eq!(
        dpc_re.default_gateway, None,
        "export_json must not convert DHCP-leased gateway into permanent static gateway"
    );
    assert_eq!(
        dpc_re.dns_server_ip, None,
        "export_json must not convert DHCP-leased DNS into permanent static DNS"
    );
    assert!(dpc_re.arp_cache.entries.is_empty());

    // Static PC-1 MUST remain intact across export_json / import_json
    let pc1_re = reloaded.device(pc1).unwrap();
    assert_eq!(pc1_re.ports[0].ip, Some(Ipv4Addr::new(192, 168, 1, 10)));
    assert_eq!(pc1_re.default_gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
    assert_eq!(pc1_re.dns_server_ip, Some(Ipv4Addr::new(192, 168, 1, 1)));

    // Structural equivalence with pre-lease snapshot holds cleanly!
    assert!(
        snap_before_lease.topology_eq(&reloaded.snapshot()),
        "Reloaded topology must match pre-lease snapshot without ephemeral DHCP config drift"
    );
}
