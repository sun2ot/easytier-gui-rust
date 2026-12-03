use eframe::egui::*;
use easytier::{
    common::config::NetworkConfig,
    proto::{api::manage::{PortForwardConfig, VpnPortalConfig}, common::SecureModeConfig},
};

use crate::{acl::AclEditor, i18n::I18n, model, theme::{self, icon}};

pub struct Form {
    pub config: NetworkConfig,
    pub show_secret: bool,
    pub credential_mode: bool,
    pub credential: String,
    pub error: Option<String>,
    pub acl: AclEditor,
    limit_text: String,
}

impl Form {
    pub fn new(config: NetworkConfig) -> Self {
        let credential = if config.network_secret.as_deref().unwrap_or_default().is_empty() {
            config.secure_mode.as_ref().and_then(|mode| mode.local_private_key.clone()).unwrap_or_default()
        } else { String::new() };
        let limit_text = config.instance_recv_bps_limit.map(|n| n.to_string()).unwrap_or_default();
        Self {
            config, credential_mode: !credential.is_empty(), credential,
            show_secret: false, error: None, acl: AclEditor::default(), limit_text,
        }
    }

    pub fn value(&self) -> anyhow::Result<NetworkConfig> {
        let mut config = self.config.clone();
        if self.credential_mode {
            use base64::Engine;
            anyhow::ensure!(!self.credential.trim().is_empty(), "Temporary credential is empty");
            let key = base64::engine::general_purpose::STANDARD.decode(self.credential.trim())?;
            let key: [u8; 32] = key.try_into().map_err(|_| anyhow::anyhow!("Credential must contain a 32-byte X25519 private key"))?;
            let private = x25519_dalek::StaticSecret::from(key);
            let public = x25519_dalek::PublicKey::from(&private);
            config.secure_mode = Some(SecureModeConfig {
                enabled: true, local_private_key: Some(self.credential.trim().into()),
                local_public_key: Some(base64::engine::general_purpose::STANDARD.encode(public.as_bytes())),
            });
            config.network_secret = Some(String::new());
        }
        if self.limit_text.trim().is_empty() || self.limit_text.trim() == "0" {
            config.instance_recv_bps_limit = None;
        } else {
            config.instance_recv_bps_limit = Some(self.limit_text.trim().parse::<u64>()
                .map_err(|_| anyhow::anyhow!("Receive rate limit must be a positive 64-bit integer"))?);
        }
        Ok(config)
    }

    pub fn show(&mut self, ui: &mut Ui, tr: &I18n) -> bool {
        theme::panel(ui, &tr.t("basic_settings"), |ui| {
            ui.horizontal(|ui| {
                ui.label(tr.t("virtual_ipv4"));
                ui.checkbox(self.config.dhcp.get_or_insert(true), tr.t("virtual_ipv4_dhcp"));
            });
            ui.add_enabled_ui(!self.config.dhcp.unwrap_or(true), |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 80.0).max(40.0);
                    ui.add_sized([width, 30.0], TextEdit::singleline(self.config.virtual_ipv4.get_or_insert_default()).margin(vec2(9.0, 7.0)));
                    ui.label("/");
                    ui.add(DragValue::new(self.config.network_length.get_or_insert(24)).range(1..=32));
                });
            });
            ui.add_space(2.0);
            let two_columns = ui.available_width() > 510.0;
            let mut fields = |ui: &mut Ui, index: usize| {
                if index == 0 {
                    ui.label(tr.t("network_name"));
                    theme::input(ui, self.config.network_name.get_or_insert_default());
                    if !self.credential_mode {
                        let mut enabled = self.config.secure_mode.as_ref().is_some_and(|m| m.enabled);
                        if ui.checkbox(&mut enabled, tr.t("secure_mode")).on_hover_text(tr.t("secure_mode_hint")).changed() {
                            self.config.secure_mode = if enabled { Some(SecureModeConfig { enabled, ..Default::default() }) } else { None };
                        }
                    }
                } else {
                    ui.label(tr.t(if self.credential_mode { "credential_secret" } else { "network_secret" }));
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 32.0).max(30.0);
                        let value = if self.credential_mode { &mut self.credential } else { self.config.network_secret.get_or_insert_default() };
                        ui.add_sized([width, 30.0], TextEdit::singleline(value).password(!self.show_secret).margin(vec2(9.0, 7.0)));
                        if theme::text_button(ui, icon::EYE, "").on_hover_text(tr.text("显示／隐藏", "Show / hide")).clicked() {
                            self.show_secret = !self.show_secret;
                        }
                    });
                    if ui.link(tr.t(if self.credential_mode { "use_network_secret" } else { "use_credential" })).clicked() {
                        self.credential_mode = !self.credential_mode;
                        if !self.credential_mode {
                            self.credential.clear();
                            self.config.secure_mode = None;
                        }
                    }
                }
            };
            if two_columns {
                ui.columns(2, |columns| {
                    fields(&mut columns[0], 0);
                    fields(&mut columns[1], 1);
                });
            } else {
                fields(ui, 0);
                fields(ui, 1);
            }
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(tr.t("initial_nodes"));
                theme::icon(ui, icon::HELP, 12.0, theme::MUTED).on_hover_text(tr.t("initial_nodes_help"));
            });
            url_list(ui, "peer_urls", &mut self.config.peer_urls, tr, "add_initial_node", true);
        });
        theme::divider(ui);
        theme::collapsible(ui, "advanced", &tr.t("advanced_settings"), |ui| self.advanced(ui, tr));
        theme::divider(ui);
        theme::collapsible(ui, "port_forwards", &tr.t("port_forwards"), |ui| {
            ui.label(tr.t("port_forwards_help"));
            let mut remove = None;
            for (index, row) in self.config.port_forwards.iter_mut().enumerate() {
                ui.push_id(index, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ComboBox::from_id_salt("proto").selected_text(&row.proto).width(55.0).show_ui(ui, |ui| {
                            ui.selectable_value(&mut row.proto, "tcp".into(), "tcp");
                            ui.selectable_value(&mut row.proto, "udp".into(), "udp");
                        });
                        let width = ((ui.available_width() - 200.0) / 2.0).max(80.0);
                        ui.add_sized([width, 30.0], TextEdit::singleline(&mut row.bind_ip).hint_text(tr.t("port_forwards_bind_addr")));
                        ui.add(DragValue::new(&mut row.bind_port).range(1..=65535));
                        theme::icon(ui, icon::ARROW, 12.0, theme::MUTED);
                        ui.add_sized([width, 30.0], TextEdit::singleline(&mut row.dst_ip).hint_text(tr.t("port_forwards_dst_addr")));
                        ui.add(DragValue::new(&mut row.dst_port).range(1..=65535));
                        if theme::text_button(ui, icon::TRASH, "").clicked() { remove = Some(index); }
                    });
                });
            }
            if let Some(index) = remove { self.config.port_forwards.remove(index); }
            if theme::button(ui, icon::PLUS, &tr.t("port_forwards_add_btn"), theme::GREEN).clicked() {
                self.config.port_forwards.push(PortForwardConfig {
                    proto: "tcp".into(), bind_ip: "0.0.0.0".into(), bind_port: 8080,
                    dst_ip: "10.0.0.1".into(), dst_port: 80,
                });
            }
        });
        theme::divider(ui);
        theme::collapsible(ui, "acl", &tr.t("acl.title"), |ui| {
            self.acl.show(ui, &mut self.config.acl, tr);
        });
        ui.add_space(18.0);
        if let Some(error) = &self.error { ui.colored_label(theme::RED, error); }
        let mut run = false;
        ui.vertical_centered(|ui| {
            run = ui.add_enabled_ui(!self.credential_mode || !self.credential.trim().is_empty(), |ui| {
                theme::button(ui, icon::ARROW, &tr.t("run_network"), theme::GREEN).clicked()
            }).inner;
        });
        ui.add_space(12.0);
        run
    }

    fn advanced(&mut self, ui: &mut Ui, tr: &I18n) {
        ui.label(tr.t("flags_switch"));
        let mut json = serde_json::to_value(&self.config).unwrap_or_default();
        let mut changed = false;
        let columns = if ui.available_width() > 570.0 { 3 } else if ui.available_width() > 340.0 { 2 } else { 1 };
        Grid::new("flags").num_columns(columns).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
            for (index, (field, default)) in model::FLAG_FIELDS.iter().enumerate() {
                let mut checked = json.get(*field).and_then(serde_json::Value::as_bool).unwrap_or(*default);
                if ui.checkbox(&mut checked, tr.t(field)).on_hover_text(tr.t(&format!("{field}_help"))).changed() {
                    json[*field] = checked.into();
                    changed = true;
                }
                if (index + 1) % columns == 0 { ui.end_row(); }
            }
        });
        if changed {
            match serde_json::from_value(json) {
                Ok(config) => self.config = config,
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        labeled_string(ui, tr, "hostname", self.config.hostname.get_or_insert_default());
        list_field(ui, tr, "proxy_cidrs", &mut self.config.proxy_cidrs, "10.0.0.0/24");
        let mut portal = self.config.vpn_portal_config.as_ref().is_some_and(|cfg| cfg.enabled != Some(false));
        if ui.checkbox(&mut portal, tr.t("vpn_portal_enable")).changed() {
            if let Some(cfg) = self.config.vpn_portal_config.as_mut() {
                cfg.enabled = Some(portal);
            } else if portal {
                use base64::Engine;
                let private = x25519_dalek::StaticSecret::random();
                self.config.vpn_portal_config = Some(VpnPortalConfig {
                    wireguard_listen: "0.0.0.0:22022".into(),
                    wireguard_private_key: Some(base64::engine::general_purpose::STANDARD.encode(private.to_bytes())),
                    clients: vec![], enabled: Some(true),
                });
            }
        }
        ui.label(RichText::new(tr.t("vpn_portal_setup_help")).small().color(theme::MUTED));
        if portal {
            if let Some(portal) = self.config.vpn_portal_config.as_mut() {
                labeled_string(ui, tr, "vpn_portal_wireguard_listen", &mut portal.wireguard_listen);
            }
        }
        ui.label(tr.t("listener_urls"));
        url_list(ui, "listener_urls", &mut self.config.listener_urls, tr, "add_listener_url", false);
        labeled_string(ui, tr, "dev_name", self.config.dev_name.get_or_insert_default());
        ui.label(tr.t("mtu"));
        ui.horizontal(|ui| {
            let mut custom = self.config.mtu.is_some();
            if ui.checkbox(&mut custom, tr.text("自定义", "Custom")).changed() {
                self.config.mtu = if custom { Some(1380) } else { None };
            }
            if let Some(mtu) = self.config.mtu.as_mut() { ui.add(DragValue::new(mtu).range(400..=9000)); }
            else { ui.weak(tr.t("mtu_placeholder")); }
        });
        ui.label(tr.t("instance_recv_bps_limit"));
        ui.add(TextEdit::singleline(&mut self.limit_text)
            .hint_text(tr.t("instance_recv_bps_limit_placeholder")).desired_width(ui.available_width()));
        for (flag, field, values, enabled) in [
            ("enable_relay_network_whitelist", "relay_network_whitelist", &mut self.config.relay_network_whitelist, &mut self.config.enable_relay_network_whitelist),
            ("enable_manual_routes", "manual_routes", &mut self.config.routes, &mut self.config.enable_manual_routes),
        ] {
            ui.push_id(flag, |ui| {
                ui.checkbox(enabled.get_or_insert(false), tr.t(field)).on_hover_text(tr.t(&format!("{field}_help")));
                if enabled.unwrap_or(false) { string_list(ui, values, &tr.text("添加", "Add"), ""); }
            });
        }
        ui.checkbox(self.config.enable_socks5.get_or_insert(false), tr.t("socks5")).on_hover_text(tr.t("socks5_help"));
        if self.config.enable_socks5.unwrap_or(false) {
            ui.add(DragValue::new(self.config.socks5_port.get_or_insert(1080)).prefix("Port: ").range(1..=65535));
        }
        list_field(ui, tr, "exit_nodes", &mut self.config.exit_nodes, "192.168.8.8");
        ui.label(tr.t("mapped_listeners"));
        url_list(ui, "mapped_listeners", &mut self.config.mapped_listeners, tr, "add_mapped_listener", false);
    }
}

pub fn labeled_string(ui: &mut Ui, tr: &I18n, key: &str, value: &mut String) {
    ui.label(tr.t(key));
    theme::input(ui, value);
}

pub fn list_field(ui: &mut Ui, tr: &I18n, key: &str, values: &mut Vec<String>, placeholder: &str) {
    ui.label(tr.t(key));
    ui.push_id(key, |ui| string_list(ui, values, &tr.text("添加", "Add"), placeholder));
}

pub fn string_list(ui: &mut Ui, values: &mut Vec<String>, add: &str, placeholder: &str) {
    let mut remove = None;
    for (index, value) in values.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add_sized([(ui.available_width() - 34.0).max(10.0), 30.0], TextEdit::singleline(value).hint_text(placeholder).margin(vec2(9.0, 7.0)));
            if theme::text_button(ui, icon::TRASH, "").clicked() { remove = Some(index); }
        });
    }
    if let Some(index) = remove { values.remove(index); }
    if theme::secondary(ui, icon::PLUS, add).clicked() { values.push(String::new()); }
}

fn url_list(ui: &mut Ui, id: &str, values: &mut Vec<String>, tr: &I18n, add: &str, peers: bool) {
    ui.push_id(id, |ui| {
        let mut remove = None;
        for (index, value) in values.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                let (proto, address) = value.split_once("://").unwrap_or(("tcp", value));
                let mut proto = proto.to_owned();
                let mut address = address.to_owned();
                let before = (proto.clone(), address.clone());
                ui.horizontal(|ui| {
                    ComboBox::from_id_salt("protocol").selected_text(&proto).width(58.0).show_ui(ui, |ui| {
                        for name in ["tcp", "udp", "wg", "ws", "wss", "quic", "faketcp"].into_iter()
                            .chain(if peers { vec!["http", "https", "txt", "srv"] } else { vec![] })
                        {
                            ui.selectable_value(&mut proto, name.into(), name);
                        }
                    });
                    ui.add_sized([(ui.available_width() - 34.0).max(20.0), 30.0],
                        TextEdit::singleline(&mut address).hint_text(if peers { "node.example.com:11010" } else { "0.0.0.0:11010" }).margin(vec2(9.0, 7.0)));
                    if theme::text_button(ui, icon::TRASH, "").clicked() { remove = Some(index); }
                });
                if before != (proto.clone(), address.clone()) { *value = format!("{proto}://{address}"); }
            });
        }
        if let Some(index) = remove { values.remove(index); }
        if theme::secondary(ui, icon::PLUS, &tr.t(add)).clicked() { values.push("tcp://:11010".into()); }
    });
}
