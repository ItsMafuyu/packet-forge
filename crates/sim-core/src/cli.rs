use crate::engine::Simulation;
use crate::types::{Ipv4Addr, NodeId};
use std::str::FromStr;

/// Execute a simulated CLI command inside a device's built-in mini-terminal.
///
/// Supported commands:
/// - `ping <ip>`
/// - `traceroute <ip>`
/// - `ip addr` (or `ifconfig`)
/// - `arp -a` (or `arp`)
/// - `route` (or `ip route`)
/// - `mac` (show Switch MAC table)
/// - `clear`
/// - `help`
pub fn execute_command(sim: &mut Simulation, node_id: NodeId, raw_cmd: &str) -> Vec<String> {
    let trimmed = raw_cmd.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let (prompt_host, is_powered) = sim
        .device(node_id)
        .map(|d| (d.hostname.clone(), d.is_powered()))
        .unwrap_or_else(|| ("node".into(), false));

    if let Some(d) = sim.device_mut(node_id) {
        d.push_terminal_line(format!("{prompt_host}$ {trimmed}"));
    }

    if !is_powered && trimmed != "clear" {
        let msg = "(Device has no power — connect a power cord from a Wall Outlet, UPS, or PDU)"
            .to_string();
        if let Some(d) = sim.device_mut(node_id) {
            d.push_terminal_line(msg.clone());
        }
        return vec![msg];
    }

    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    let output: Vec<String> = match parts.as_slice() {
        ["help"] | ["?"] => vec![
            "Available commands:".into(),
            "  ping <ipv4>        Send simulated ICMP Echo Request".into(),
            "  traceroute <ipv4>  Trace L3 hops (TTL=1, 2, ...)".into(),
            "  ip addr            Show interfaces, IPs, masks, MACs".into(),
            "  arp -a             Display ARP cache entries".into(),
            "  route              Display connected & static routes".into(),
            "  mac                Display L2 switch MAC table".into(),
            "  clear              Clear terminal output".into(),
        ],
        ["clear"] => {
            if let Some(d) = sim.device_mut(node_id) {
                d.terminal_lines.clear();
            }
            return Vec::new();
        }
        ["ping", target] => match Ipv4Addr::from_str(target) {
            Ok(ip) => match sim.send_ping(node_id, ip) {
                Ok(()) => Vec::new(),
                Err(e) => vec![format!("ping: {e}")],
            },
            Err(e) => vec![format!("ping: {e}")],
        },
        ["ping"] => vec!["Usage: ping <ipv4>".into()],
        ["traceroute", target] | ["tracert", target] => match Ipv4Addr::from_str(target) {
            Ok(ip) => match sim.send_traceroute(node_id, ip) {
                Ok(()) => Vec::new(),
                Err(e) => vec![format!("traceroute: {e}")],
            },
            Err(e) => vec![format!("traceroute: {e}")],
        },
        ["traceroute"] | ["tracert"] => vec!["Usage: traceroute <ipv4>".into()],
        ["ip", "addr"] | ["ip", "a"] | ["ifconfig"] => format_ip_addr(sim, node_id),
        ["arp", "-a"] | ["arp"] => format_arp_table(sim, node_id),
        ["route"] | ["route", "-n"] | ["ip", "route"] => format_route_table(sim, node_id),
        ["mac"] | ["show", "mac"] => format_mac_table(sim, node_id),
        _ => vec![format!(
            "Unknown command '{}'. Type 'help' for available commands.",
            parts[0]
        )],
    };

    if let Some(d) = sim.device_mut(node_id) {
        for line in &output {
            d.push_terminal_line(line.clone());
        }
    }
    output
}

fn format_ip_addr(sim: &Simulation, node_id: NodeId) -> Vec<String> {
    let Some(dev) = sim.device(node_id) else {
        return vec!["Device not found".into()];
    };
    let mut out = Vec::new();
    for (idx, p) in dev.ports.iter().enumerate() {
        let state = if !p.admin_up {
            "ADMIN_DOWN"
        } else if p.link_id.is_some() {
            "UP,LOWER_UP"
        } else {
            "NO-CARRIER"
        };
        out.push(format!("{}: {}: <{state}>", idx + 1, p.name));
        out.push(format!("    link/ether {}", p.mac));
        if let Some(ip) = p.ip {
            let prefix = p
                .subnet_mask
                .map(|m| m.mask_prefix_len())
                .unwrap_or(24);
            let mask_str = p
                .subnet_mask
                .map(|m| m.to_string())
                .unwrap_or_else(|| "255.255.255.0".into());
            out.push(format!("    inet {ip}/{prefix} mask {mask_str}"));
        }
    }
    if let Some(gw) = dev.default_gateway {
        out.push(format!("default gateway: {gw}"));
    }
    out
}

fn format_arp_table(sim: &Simulation, node_id: NodeId) -> Vec<String> {
    let Some(dev) = sim.device(node_id) else {
        return vec!["Device not found".into()];
    };
    if dev.arp_cache.entries.is_empty() {
        return vec!["(ARP cache is empty)".into()];
    }
    let mut out = vec![format!("{:<16} {:<19} {:<8}", "IP Address", "MAC Address", "Expires")];
    for (ip, entry) in &dev.arp_cache.entries {
        let rem = entry.expires_tick.saturating_sub(sim.current_tick);
        out.push(format!("{:<16} {:<19} {}t", ip.to_string(), entry.mac.to_string(), rem));
    }
    out
}

fn format_route_table(sim: &Simulation, node_id: NodeId) -> Vec<String> {
    let Some(dev) = sim.device(node_id) else {
        return vec!["Device not found".into()];
    };
    let mut out = vec![format!(
        "{:<16} {:<16} {:<16} {}",
        "Destination", "Mask", "Gateway", "Iface"
    )];
    // Connected routes
    for p in &dev.ports {
        if let (Some(ip), Some(mask)) = (p.ip, p.subnet_mask) {
            let net = ip.network_addr(mask);
            out.push(format!(
                "{:<16} {:<16} {:<16} {} (C)",
                net.to_string(),
                mask.to_string(),
                "0.0.0.0",
                p.name
            ));
        }
    }
    // Static routes
    for r in &dev.routing_table.routes {
        let gw = r
            .next_hop
            .map(|ip| ip.to_string())
            .unwrap_or_else(|| "0.0.0.0".into());
        let iface = r
            .out_port
            .and_then(|pid| dev.port(pid))
            .map(|p| p.name.as_str())
            .unwrap_or("auto");
        out.push(format!(
            "{:<16} {:<16} {:<16} {} (S)",
            r.destination.to_string(),
            r.mask.to_string(),
            gw,
            iface
        ));
    }
    // Default gateway
    if let Some(gw) = dev.default_gateway {
        out.push(format!(
            "{:<16} {:<16} {:<16} auto (G)",
            "0.0.0.0",
            "0.0.0.0",
            gw.to_string()
        ));
    }
    out
}

fn format_mac_table(sim: &Simulation, node_id: NodeId) -> Vec<String> {
    let Some(dev) = sim.device(node_id) else {
        return vec!["Device not found".into()];
    };
    if dev.mac_table.entries.is_empty() {
        return vec!["(MAC table is empty)".into()];
    }
    let mut out = vec![format!("{:<19} {:<10} {}", "MAC Address", "Port", "Learned Tick")];
    for (mac, entry) in &dev.mac_table.entries {
        let port_name = dev
            .port(entry.port_id)
            .map(|p| p.name.as_str())
            .unwrap_or("?");
        out.push(format!(
            "{:<19} {:<10} {}",
            mac.to_string(),
            port_name,
            entry.learned_tick
        ));
    }
    out
}
