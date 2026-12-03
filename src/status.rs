use std::{collections::VecDeque, time::Instant};

use eframe::egui::*;
use easytier::proto::api::manage::NetworkInstanceRunningInfo;
use serde_json::Value;

use crate::{health::NetworkHealth, i18n::I18n, model, theme::{self, icon}};

#[derive(Default)]
pub struct Status {
    pub show_details: bool,
    pub show_events: bool,
    history: VecDeque<(f64, f64)>,
    previous: Option<(Instant, f64, f64)>,
    selected: Option<String>,
    rates: (f64, f64),
}

pub enum Action { None, Stop, Portal }

impl Status {
    pub fn observe(&mut self, id: Option<&str>, info: Option<&NetworkInstanceRunningInfo>) {
        if self.selected.as_deref() != id {
            self.selected = id.map(str::to_owned);
            self.history.clear();
            self.previous = None;
            self.rates = (0.0, 0.0);
        }
        let Some(info) = info else { return };
        let mut tx = 0.0;
        let mut rx = 0.0;
        for peer in &info.peers {
            let value = serde_json::to_value(peer).unwrap_or_default();
            if let Some(conns) = value.get("conns").and_then(Value::as_array) {
                for conn in conns {
                    tx += number(&conn["stats"]["tx_bytes"]).unwrap_or_default();
                    rx += number(&conn["stats"]["rx_bytes"]).unwrap_or_default();
                }
            }
        }
        let now = Instant::now();
        if let Some((previous, old_tx, old_rx)) = self.previous {
            let dt = now.duration_since(previous).as_secs_f64();
            if dt < 0.8 { return; }
            self.rates = (((tx - old_tx).max(0.0)) / dt, ((rx - old_rx).max(0.0)) / dt);
        }
        self.previous = Some((now, tx, rx));
        self.history.push_back(self.rates);
        while self.history.len() > 120 { self.history.pop_front(); }
    }

    pub fn show(&mut self, ui: &mut Ui, info: Option<&NetworkInstanceRunningInfo>, health: &NetworkHealth, tr: &I18n, readonly: bool, portal_enabled: bool) -> Action {
        let mut action = Action::None;
        ui.horizontal(|ui| {
            theme::icon(ui, icon::CHART, 19.0, theme::GREEN);
            ui.heading(tr.t("web.device_management.network_status"));
        });
        ui.add_space(8.0);
        Self::health_banner(ui, health, tr);
        let Some(info) = info else {
            ui.spinner(); ui.label(tr.t("web.device_management.loading_network_status"));
            return action;
        };
        if let Some(error) = info.error_msg.as_ref().filter(|e| !e.is_empty()) {
            theme::panel(ui, &tr.t("error_msg"), |ui| { ui.colored_label(theme::RED, error); });
        } else {
            theme::panel(ui, &tr.t("my_node_info"), |ui| {
                self.chart(ui, tr);
                ui.add_space(7.0);
                let details_label = tr.t(if self.show_details { "hide_node_details" } else { "show_node_details" });
                if ui.add_sized([ui.available_width(), 28.0], Button::new(theme::job(
                    if self.show_details { icon::UP } else { icon::DOWN }, &details_label, ui.visuals().text_color(),
                ))).clicked() { self.show_details = !self.show_details; }
                if self.show_details {
                    if let Some(node) = &info.my_node_info {
                        ui.horizontal_wrapped(|ui| {
                            chip(ui, &format!("Peer ID: {}", node.peer_id));
                            if !info.dev_name.is_empty() { chip(ui, &format!("TUN Device Name: {}", info.dev_name)); }
                            if let Some(ip) = node.virtual_ipv4 { chip(ui, &format!("Virtual IPv4: {ip}")); }
                            if let Some(ip) = node.virtual_ipv6 { chip(ui, &format!("Virtual IPv6: {ip}")); }
                            if let Some(ips) = &node.ips {
                                for (index, ip) in ips.interface_ipv4s.iter().enumerate() { chip(ui, &format!("Local IPv4 {index}: {ip}")); }
                                for (index, ip) in ips.interface_ipv6s.iter().enumerate() { chip(ui, &format!("Local IPv6 {index}: {ip}")); }
                                if let Some(ip) = ips.public_ipv4 { chip(ui, &format!("Public IP: {ip}")); }
                            }
                            if let Some(stun) = &node.stun_info { chip(ui, &format!("NAT: {}", model::nat_name(stun.udp_nat_type))); }
                            for listener in &node.listeners { chip(ui, &listener.url); }
                        });
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if portal_enabled && theme::button(ui, "", &tr.t("vpn_portal_devices"), theme::BLUE).clicked() { action = Action::Portal; }
                    if theme::button(ui, "", &tr.t("show_event_log"), theme::BLUE).clicked() { self.show_events = true; }
                });
            });
            theme::divider(ui);
            theme::panel(ui, &format!("{}  {}", tr.t("peer_info"), info.peer_route_pairs.len()), |ui| {
                ScrollArea::horizontal().id_salt("peers_scroll").show(ui, |ui| {
                    Grid::new("peers").striped(true).spacing(vec2(15.0, 11.0)).min_col_width(36.0).show(ui, |ui| {
                        for header in ["virtual_ipv4", "hostname", "route_cost", "tunnel_proto", "latency", "upload_bytes", "download_bytes", "loss_rate", "nat_type", "status.version"] {
                            ui.strong(tr.t(header));
                        }
                        ui.end_row();
                        if let Some(node) = &info.my_node_info {
                            if let Some(ip) = node.virtual_ipv4 { ui.label(ip.to_string()); }
                            else { ui.colored_label(theme::RED, tr.text("未获取 IP", "No IP assigned")); }
                            ui.label(&node.hostname); ui.label(tr.t("status.local"));
                            for _ in 0..5 { ui.label(""); }
                            ui.label(node.stun_info.as_ref().map(|s| model::nat_name(s.udp_nat_type)).unwrap_or_default());
                            ui.label(&node.version); ui.end_row();
                        }
                        for pair in &info.peer_route_pairs {
                            let value = serde_json::to_value(pair).unwrap_or_default();
                            let route = &value["route"];
                            let conns = value["peer"]["conns"].as_array().cloned().unwrap_or_default();
                            let address = pair.route.as_ref().and_then(|r| r.ipv4_addr).map(|ip| ip.to_string()).unwrap_or_default();
                            ui.label(address);
                            ui.label(route["hostname"].as_str().unwrap_or_default());
                            let cost = number(&route["cost"]).unwrap_or_default() as i32;
                            ui.label(match cost { 0 => tr.t("status.local"), 1 => "p2p".into(), n => format!("relay({n})") });
                            let mut protocols = conns.iter().filter_map(|conn| conn["tunnel"]["tunnel_type"].as_str()).collect::<Vec<_>>();
                            protocols.sort_unstable(); protocols.dedup();
                            ui.label(protocols.join(","));
                            let latency = conns.iter().filter_map(|conn| number(&conn["stats"]["latency_us"])).min_by(f64::total_cmp);
                            ui.label(latency.map(|us| format!("{:.0}ms", (us / 1000.0).ceil())).unwrap_or_default());
                            for field in ["tx_bytes", "rx_bytes"] {
                                let bytes = conns.iter().filter_map(|conn| number(&conn["stats"][field])).sum::<f64>();
                                ui.label(if bytes > 0.0 { model::format_bytes(bytes) } else { String::new() });
                            }
                            ui.label(conns.first().map(|conn| format!("{:.0}%", number(&conn["loss_rate"]).unwrap_or_default() * 100.0)).unwrap_or_default());
                            ui.label(pair.route.as_ref().and_then(|r| r.stun_info.as_ref()).map(|s| model::nat_name(s.udp_nat_type)).unwrap_or_default());
                            ui.label(route["version"].as_str().filter(|s| !s.is_empty()).unwrap_or("unknown"));
                            ui.end_row();
                        }
                    });
                });
            });
        }
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            ui.add_enabled_ui(!readonly, |ui| {
                if theme::button(ui, icon::POWER, &tr.t("web.device_management.disable_network"), theme::RED).clicked() { action = Action::Stop; }
            });
        });
        if self.show_events {
            let mut open = true;
            Window::new(tr.t("event_log")).open(&mut open).default_width(650.0).default_height(380.0)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ui.ctx(), |ui| {
                    ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                        if info.events.is_empty() { ui.weak(tr.text("暂无事件", "No events yet")); }
                        for (index, raw) in info.events.iter().enumerate() {
                            ui.push_id(index, |ui| {
                                let event: Value = serde_json::from_str(raw).unwrap_or(Value::String(raw.clone()));
                                Frame::none().inner_margin(8.0).show(ui, |ui| {
                                    if let Some(time) = event["time"].as_str() { ui.weak(time); }
                                    if let Some(value) = event.get("event") {
                                        let text = if let Some(map) = value.as_object() {
                                            map.iter().map(|(name, detail)| format!("{}: {}", tr.t(&format!("event.{name}")), detail)).collect::<Vec<_>>().join("\n")
                                        } else { value.to_string() };
                                        ui.label(text);
                                    } else { ui.label(raw); }
                                });
                                ui.separator();
                            });
                        }
                    });
                });
            self.show_events = open;
        }
        action
    }

    fn health_banner(ui: &mut Ui, health: &NetworkHealth, tr: &I18n) {
        let (color, message) = match health {
            NetworkHealth::AddressAssigned(ip) => (theme::GREEN, tr.text(
                &format!("已分配虚拟 IP：{ip}。节点连通性仍以实际访问结果为准。"),
                &format!("Virtual IP assigned: {ip}. Verify reachability by accessing the peer."),
            )),
            NetworkHealth::PermissionRequired => (theme::RED, tr.text(
                "缺少管理员权限：无法创建 TUN 虚拟网卡。本机尚不能通过虚拟网络访问其他设备，请完全退出后以管理员身份重新运行。",
                "Administrator privileges are required to create the TUN adapter. Exit and run the application as administrator.",
            )),
            NetworkHealth::WaitingForIpv4 => (theme::RED, tr.text(
                "虚拟网卡尚未就绪：本机未获取 IPv4 地址。即使节点已连接、有收发流量，也不代表本机已可通过虚拟网络通信。请检查管理员权限及事件日志。",
                "Virtual interface is not ready: no IPv4 address has been assigned. Peer connections and traffic do not imply that this PC can use the virtual network. Check privileges and event logs.",
            )),
            NetworkHealth::WaitingForIpv6 => (theme::RED, tr.text(
                "虚拟网卡尚未就绪：本机尚未获取 IPv6 地址。",
                "Virtual interface is not ready: no IPv6 address has been assigned.",
            )),
            NetworkHealth::AdapterMissing(ip) => (theme::RED, tr.text(
                &format!("内核报告了虚拟 IP {ip}，但操作系统网卡中未找到该地址。本机网络尚未就绪。"),
                &format!("The core reports {ip}, but the address is missing from OS adapters. The local interface is not ready."),
            )),
            NetworkHealth::AdapterCheckFailed(error) => (theme::RED, tr.text(
                &format!("无法确认操作系统虚拟网卡状态：{error}"),
                &format!("Cannot verify the OS virtual interface: {error}"),
            )),
            NetworkHealth::NoTun => (theme::BLUE, tr.text(
                "当前为无 TUN 模式：不会创建本机虚拟网卡，不能直接依靠虚拟 IP 访问其他设备。需要直接组网时，请关闭高级设置中的“无 TUN 模式”。",
                "No-TUN mode: no OS virtual adapter is created. Disable No-TUN in advanced settings to use the virtual network from this PC.",
            )),
            NetworkHealth::AddressNotConfigured => (theme::RED, tr.text(
                "本机没有虚拟 IP：请启用 DHCP，或在基础设置中填写静态虚拟 IPv4 地址。",
                "No virtual IP: enable DHCP or configure a static virtual IPv4 address.",
            )),
            NetworkHealth::ConfigurationUnavailable => (theme::BLUE, tr.text("正在读取网络配置，尚未确认虚拟网卡是否就绪。", "Loading configuration; virtual interface readiness is not confirmed.")),
            NetworkHealth::Initializing => (theme::BLUE, tr.text("正在启动，等待虚拟网卡和 IP 状态。", "Starting; waiting for the virtual interface and IP status.")),
            NetworkHealth::Stopped => (theme::MUTED, tr.t("network_stopped")),
            NetworkHealth::RuntimeError(error) => (theme::RED, error.clone()),
        };
        Frame::none().fill(color.gamma_multiply(0.08)).stroke(Stroke::new(1.0_f32, color.gamma_multiply(0.45)))
            .rounding(6.0).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(message).color(color));
            });
        ui.add_space(8.0);
    }

    fn chart(&self, ui: &mut Ui, tr: &I18n) {
        let dark = ui.visuals().dark_mode;
        let bg = if dark { Color32::from_rgb(24, 39, 68) } else { Color32::from_rgb(238, 242, 255) };
        Frame::none().fill(bg).stroke(Stroke::new(1.0_f32, if dark { Color32::from_rgb(30, 64, 175) } else { Color32::from_rgb(191, 219, 254) }))
            .rounding(9.0).inner_margin(12.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() / 2.0 - 155.0).max(0.0));
                    ui.colored_label(theme::GREEN, format!("● {}: {}/s", tr.t("upload"), model::format_bytes(self.rates.0)));
                    ui.add_space(15.0);
                    ui.colored_label(theme::BLUE, format!("● {}: {}/s", tr.t("download"), model::format_bytes(self.rates.1)));
                });
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 100.0), Sense::hover());
                let painter = ui.painter_at(rect);
                let left = rect.left() + 30.0;
                let right = rect.right() - 5.0;
                let top = rect.top() + 8.0;
                let bottom = rect.bottom() - 12.0;
                let max = self.history.iter().map(|(tx, rx)| tx.max(*rx)).fold(1.0f64, f64::max);
                for row in 0..=4 {
                    let y = top + (bottom - top) * row as f32 / 4.0;
                    painter.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(0.5_f32, theme::MUTED.gamma_multiply(0.22)));
                    painter.text(pos2(left - 5.0, y), Align2::RIGHT_CENTER, format!("{:.0}", max * (1.0 - row as f64 / 4.0)), FontId::proportional(9.0), theme::MUTED);
                }
                for (index, color) in [(0, theme::GREEN), (1, theme::BLUE)] {
                    let points = self.history.iter().enumerate().map(|(n, rates)| {
                        let value = if index == 0 { rates.0 } else { rates.1 };
                        pos2(left + (right - left) * n as f32 / (self.history.len().max(2) - 1) as f32,
                            bottom - ((value / max) as f32) * (bottom - top))
                    }).collect::<Vec<_>>();
                    if points.len() > 1 { painter.add(Shape::line(points, Stroke::new(1.5_f32, color))); }
                }
                response.on_hover_text(tr.text("实时流量，每秒更新；最多保留 120 个采样点", "Live traffic, updated every second; up to 120 samples"));
            });
    }
}

fn chip(ui: &mut Ui, label: &str) {
    Frame::none().fill(ui.visuals().faint_bg_color).rounding(12.0).inner_margin(vec2(8.0, 4.0))
        .show(ui, |ui| { ui.label(RichText::new(label).size(10.5)); });
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str().and_then(|n| n.parse().ok()))
}
