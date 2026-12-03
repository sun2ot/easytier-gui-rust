use anyhow::Result;
use easytier::common::config::{ConfigLoader, NetworkConfig, NetworkConfigExt, TomlConfigLoader};

pub const FLAG_FIELDS: &[(&str, bool)] = &[
    ("disable_encryption", false), ("disable_ipv6", false), ("latency_first", false),
    ("enable_exit_node", false), ("no_tun", false), ("use_smoltcp", false),
    ("disable_p2p", false), ("relay_all_peer_rpc", false),
    ("disable_udp_hole_punching", false), ("multi_thread", true), ("bind_device", true),
    ("enable_kcp_proxy", false), ("disable_kcp_input", false), ("proxy_forward_by_system", false),
    ("enable_magic_dns", false), ("enable_private_mode", false),
    ("enable_quic_proxy", false), ("disable_quic_input", false),
    ("disable_sym_hole_punching", false), ("p2p_only", false), ("disable_tcp_hole_punching", false),
    ("lazy_p2p", false), ("need_p2p", false), ("disable_upnp", false),
    ("disable_relay_data", false), ("enable_udp_broadcast_relay", false),
    ("prefer_peer_relay", false), ("enable_udp_fec", false), ("enable_udp_fec_kcp", false),
    ("enable_udp_fec_quic", false), ("ipv6_public_addr_auto", false),
];

pub fn new_network() -> NetworkConfig {
    NetworkConfig {
        instance_id: Some(uuid::Uuid::new_v4().to_string()),
        network_name: Some("easytier".into()),
        network_secret: Some(String::new()),
        dhcp: Some(true),
        virtual_ipv4: Some(String::new()),
        network_length: Some(24),
        networking_method: Some(1),
        listener_urls: vec![
            "tcp://0.0.0.0:11010".into(), "udp://0.0.0.0:11010".into(),
            "wg://0.0.0.0:11011".into(),
        ],
        multi_thread: Some(true),
        bind_device: Some(true),
        socks5_port: Some(1080),
        ..Default::default()
    }
}

pub fn generate_toml(config: &NetworkConfig) -> Result<String> {
    Ok(config.gen_config()?.dump())
}

pub fn parse_toml(raw: &str, id: Option<&str>) -> Result<NetworkConfig> {
    let loader = TomlConfigLoader::new_from_str(raw)?;
    let mut config = NetworkConfig::new_from_config(&loader)?;
    if let Some(id) = id {
        config.instance_id = Some(id.to_owned());
    }
    Ok(config)
}

pub fn format_bytes(bytes: f64) -> String {
    if bytes.abs() < 1024.0 { return format!("{bytes:.0} B"); }
    let units = ["KiB", "MiB", "GiB", "TiB"];
    let mut n = bytes / 1024.0;
    let mut index = 0;
    while n >= 1024.0 && index < units.len() - 1 { n /= 1024.0; index += 1; }
    format!("{n:.1} {}", units[index])
}

pub fn nat_name(nat: i32) -> &'static str {
    match nat {
        1 => "Open Internet", 2 => "No PAT", 3 => "Full Cone",
        4 => "Restricted", 5 => "Port Restricted", 6 => "Symmetric",
        7 => "Symmetric UDP Firewall", 8 => "Symmetric Easy Inc", 9 => "Symmetric Easy Dec",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_form_generates_real_core_toml_and_round_trips() -> Result<()> {
        let mut config = new_network();
        config.network_name = Some("native-roundtrip".into());
        config.network_secret = Some("test-secret".into());
        config.peer_urls = vec!["tcp://127.0.0.1:11010".into()];
        config.proxy_cidrs = vec!["192.168.50.0/24".into()];
        config.no_tun = Some(true);
        let raw = generate_toml(&config)?;
        let parsed = parse_toml(&raw, config.instance_id.as_deref())?;
        assert_eq!(parsed.network_name, config.network_name);
        assert_eq!(parsed.network_secret, config.network_secret);
        assert_eq!(parsed.peer_urls, config.peer_urls);
        assert_eq!(parsed.proxy_cidrs, config.proxy_cidrs);
        assert_eq!(parsed.no_tun, Some(true));
        assert!(parse_toml("invalid = [", None).is_err());
        Ok(())
    }
}
