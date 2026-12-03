use easytier::{
    common::config::NetworkConfig,
    proto::api::manage::NetworkInstanceRunningInfo,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum NetworkHealth {
    #[default]
    Initializing,
    Stopped,
    RuntimeError(String),
    PermissionRequired,
    NoTun,
    WaitingForIpv4,
    WaitingForIpv6,
    AddressNotConfigured,
    ConfigurationUnavailable,
    AdapterMissing(String),
    AdapterCheckFailed(String),
    AddressAssigned(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AdapterProbe {
    #[default]
    NotChecked,
    Present,
    Missing,
    Failed(String),
}

pub fn evaluate(
    info: Option<&NetworkInstanceRunningInfo>,
    config: Option<&NetworkConfig>,
    local_permission_missing: bool,
    adapter: AdapterProbe,
) -> NetworkHealth {
    let Some(info) = info else { return NetworkHealth::Initializing };
    if let Some(error) = info.error_msg.as_ref().filter(|error| !error.is_empty()) {
        return NetworkHealth::RuntimeError(error.clone());
    }
    if !info.running { return NetworkHealth::Stopped; }
    let Some(config) = config else { return NetworkHealth::ConfigurationUnavailable };
    if config.no_tun == Some(true) { return NetworkHealth::NoTun; }
    if local_permission_missing { return NetworkHealth::PermissionRequired; }
    let Some(node) = &info.my_node_info else { return NetworkHealth::Initializing };
    let expects_ipv4 = config.dhcp.unwrap_or(config.dhcp_ipv4_cidr.is_some())
        || config.virtual_ipv4.as_ref().is_some_and(|address| !address.is_empty());
    let expects_ipv6 = config.dhcpv6.unwrap_or(config.dhcp_ipv6_cidr.is_some());
    if expects_ipv4 && node.virtual_ipv4.is_none() { return NetworkHealth::WaitingForIpv4; }
    if !expects_ipv4 && expects_ipv6 && node.virtual_ipv6.is_none() {
        return NetworkHealth::WaitingForIpv6;
    }
    let address = node.virtual_ipv4.map(|address| address.to_string())
        .or_else(|| node.virtual_ipv6.map(|address| address.to_string()));
    let Some(address) = address else { return NetworkHealth::AddressNotConfigured };
    match adapter {
        AdapterProbe::Missing => NetworkHealth::AdapterMissing(address),
        AdapterProbe::Failed(error) => NetworkHealth::AdapterCheckFailed(error),
        AdapterProbe::Present | AdapterProbe::NotChecked => NetworkHealth::AddressAssigned(address),
    }
}

pub fn probe_local_adapter(info: &NetworkInstanceRunningInfo) -> AdapterProbe {
    use network_interface::{NetworkInterface, NetworkInterfaceConfig};
    let Some(node) = &info.my_node_info else { return AdapterProbe::NotChecked };
    let ip = node.virtual_ipv4.map(|address| address.to_string())
        .or_else(|| node.virtual_ipv6.map(|address| address.to_string()))
        .and_then(|address| address.split('/').next()?.parse::<std::net::IpAddr>().ok());
    let Some(ip) = ip else { return AdapterProbe::NotChecked };
    match NetworkInterface::show() {
        Ok(interfaces) => {
            if interfaces.iter().any(|interface| interface.addr.iter().any(|address| address.ip() == ip)) {
                AdapterProbe::Present
            } else {
                AdapterProbe::Missing
            }
        }
        Err(error) => AdapterProbe::Failed(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easytier::proto::api::manage::MyNodeInfo;

    fn info(address: Option<&str>) -> NetworkInstanceRunningInfo {
        NetworkInstanceRunningInfo {
            running: true,
            my_node_info: Some(MyNodeInfo {
                virtual_ipv4: address.map(|ip| ip.parse().unwrap()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn running_core_and_peer_traffic_do_not_imply_virtual_ip_ready() {
        let config = crate::model::new_network();
        assert_eq!(evaluate(Some(&info(None)), Some(&config), false, AdapterProbe::NotChecked), NetworkHealth::WaitingForIpv4);
    }

    #[test]
    fn missing_privilege_is_reported_before_dhcp_can_appear_connected() {
        let config = crate::model::new_network();
        assert_eq!(evaluate(Some(&info(None)), Some(&config), true, AdapterProbe::NotChecked), NetworkHealth::PermissionRequired);
    }

    #[test]
    fn address_in_core_without_address_on_os_adapter_is_not_ready() {
        let config = crate::model::new_network();
        assert!(matches!(evaluate(Some(&info(Some("10.126.126.6/24"))), Some(&config), false, AdapterProbe::Missing), NetworkHealth::AdapterMissing(_)));
    }

    #[test]
    fn assigned_address_is_ready_only_after_successful_local_probe() {
        let config = crate::model::new_network();
        assert_eq!(evaluate(Some(&info(Some("10.126.126.6/24"))), Some(&config), false, AdapterProbe::Present), NetworkHealth::AddressAssigned("10.126.126.6/24".into()));
    }

    #[test]
    fn explicit_no_tun_mode_does_not_claim_an_os_interface() {
        let mut config = crate::model::new_network();
        config.no_tun = Some(true);
        assert_eq!(evaluate(Some(&info(Some("10.126.126.6/24"))), Some(&config), true, AdapterProbe::Missing), NetworkHealth::NoTun);
    }

    #[test]
    fn runtime_failure_and_missing_configuration_are_not_reported_as_success() {
        let mut info = info(Some("10.126.126.6/24"));
        info.error_msg = Some("Cannot create Wintun adapter".into());
        assert!(matches!(evaluate(Some(&info), None, false, AdapterProbe::Present), NetworkHealth::RuntimeError(_)));
        info.error_msg = None;
        assert_eq!(evaluate(Some(&info), None, false, AdapterProbe::Present), NetworkHealth::ConfigurationUnavailable);
    }
}
