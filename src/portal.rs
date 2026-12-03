use std::time::{Duration, Instant};

use eframe::egui::*;
use easytier::proto::api::{
    config::ConfigPatchAction,
    instance::VpnPortalInfo,
    manage::{NetworkInstanceRunningInfo, VpnPortalClientConfig},
};
use tokio::sync::mpsc::UnboundedSender;

use crate::{backend::Command, form, i18n::I18n, storage, theme::{self, icon}};

pub struct Portal {
    pub open: bool,
    pub info: Option<VpnPortalInfo>,
    pub instance_id: String,
    name: String,
    address: String,
    groups: Vec<String>,
    adding: bool,
    selected: Option<String>,
    endpoint: String,
    remove: Option<String>,
    last_refresh: Instant,
    error: Option<String>,
}

impl Default for Portal {
    fn default() -> Self {
        Self {
            open: false, info: None, instance_id: String::new(),
            name: String::new(), address: String::new(), groups: vec![],
            adding: false, selected: None, endpoint: String::new(),
            remove: None, last_refresh: Instant::now(), error: None,
        }
    }
}

impl Portal {
    pub fn open(id: String) -> Self {
        Self { instance_id: id, open: true, ..Default::default() }
    }

    pub fn show(&mut self, ctx: &Context, tr: &I18n, tx: &UnboundedSender<Command>, node: Option<&NetworkInstanceRunningInfo>, readonly: bool) {
        if !self.open { return; }
        if self.last_refresh.elapsed() > Duration::from_secs(3) {
            let _ = tx.send(Command::Portal(self.instance_id.clone()));
            self.last_refresh = Instant::now();
        }
        let mut open = true;
        Window::new(tr.t("vpn_portal_devices")).open(&mut open)
            .default_width(620.0).max_height(520.0)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                if let Some(error) = &self.error { ui.colored_label(theme::RED, error); }
                let Some(info) = &self.info else { ui.spinner(); return; };
                ui.weak(tr.t("vpn_portal_devices_help"));
                ui.label(format!("{}: {}", tr.t("vpn_portal_listener"), info.listener.as_deref().unwrap_or_default()));
                ui.add_enabled_ui(!readonly && info.clients.len() < 64, |ui| {
                    if theme::button(ui, icon::PLUS, &tr.t("vpn_portal_add_client"), theme::GREEN).clicked() {
                        self.adding = true;
                        self.name = format!("device-{}", &uuid::Uuid::new_v4().to_string()[..8]);
                        self.address = suggest_address(node, info).unwrap_or_default();
                        self.groups.clear();
                    }
                });
                ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    if info.clients.is_empty() { ui.weak(tr.t("vpn_portal_no_clients")); }
                    for client in &info.clients {
                        Frame::none().inner_margin(8.0).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.strong(&client.name);
                                ui.label(&client.virtual_ip);
                                let state = match client.state {
                                    1 => "offline", 2 => "connecting", 3 => "online", 4 => "error", _ => "unspecified",
                                };
                                theme::tag(ui, &tr.t(&format!("vpn_portal_state_{state}")), client.state == 3);
                                if theme::text_button(ui, icon::FILE, &tr.t("vpn_portal_client_config")).clicked() {
                                    self.selected = Some(client.name.clone());
                                    self.endpoint.clear();
                                    self.error = None;
                                }
                                if !readonly && theme::text_button(ui, icon::TRASH, "").clicked() { self.remove = Some(client.name.clone()); }
                            });
                            if let Some(error) = &client.error { ui.colored_label(theme::RED, error); }
                        });
                        ui.separator();
                    }
                });
            });
        self.open = open;
        if self.adding {
            let mut open = true;
            Window::new(tr.t("vpn_portal_add_client")).open(&mut open).default_width(410.0).collapsible(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                    form::labeled_string(ui, tr, "vpn_portal_client_name", &mut self.name);
                    form::labeled_string(ui, tr, "vpn_portal_client_virtual_ip", &mut self.address);
                    form::list_field(ui, tr, "vpn_portal_client_groups", &mut self.groups, "group");
                    let valid = valid_name(&self.name) && self.info.as_ref().is_none_or(|info| !info.clients.iter().any(|c| c.name == self.name))
                        && valid_address(&self.address) && self.info.as_ref().is_none_or(|info| !info.clients.iter().any(|c| c.virtual_ip.split('/').next() == self.address.split('/').next()));
                    ui.add_enabled_ui(valid, |ui| {
                        if theme::button(ui, icon::SAVE, &tr.t("vpn_portal_generate_config"), theme::GREEN).clicked() {
                            let _ = tx.send(Command::PortalPatch(self.instance_id.clone(), ConfigPatchAction::Add, Some(VpnPortalClientConfig {
                                name: self.name.clone(), virtual_ip: self.address.clone(), groups: self.groups.clone(),
                            })));
                            self.adding = false;
                        }
                    });
                });
            self.adding &= open;
        }
        if let Some(name) = self.remove.clone() {
            Window::new(tr.t("vpn_portal_remove_client")).collapsible(false).resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                    ui.label(tr.t("vpn_portal_remove_confirm"));
                    ui.label(&name);
                    ui.horizontal(|ui| {
                        if theme::secondary(ui, icon::CLOSE, &tr.t("web.common.cancel")).clicked() { self.remove = None; }
                        if theme::button(ui, icon::TRASH, &tr.t("vpn_portal_remove_client"), theme::RED).clicked() {
                            let _ = tx.send(Command::PortalPatch(self.instance_id.clone(), ConfigPatchAction::Remove,
                                Some(VpnPortalClientConfig { name: name.clone(), ..Default::default() })));
                            self.remove = None;
                        }
                    });
                });
        }
        self.config_dialog(ctx, tr, node);
    }

    fn config_dialog(&mut self, ctx: &Context, tr: &I18n, node: Option<&NetworkInstanceRunningInfo>) {
        let Some(selected) = &self.selected else { return };
        let Some(client) = self.info.as_ref().and_then(|info| info.clients.iter().find(|client| &client.name == selected)) else { return };
        let mut open = true;
        Window::new(format!("{} — {}", tr.t("vpn_portal_connect_device"), client.name)).open(&mut open)
            .default_width(510.0).max_height(560.0).anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let default = self.info.as_ref().and_then(|info| {
                    let listener = info.listener.as_deref()?;
                    let url = url::Url::parse(&format!("wg://{listener}")).ok()
                        .or_else(|| url::Url::parse(listener).ok())?;
                    let port = url.port()?;
                    let host = url.host_str()?;
                    let host = if host == "0.0.0.0" || host == "[::]" {
                        node?.my_node_info.as_ref()?.ips.as_ref()?.public_ipv4?.to_string()
                    } else { host.into() };
                    Some(format!("{host}:{port}"))
                }).unwrap_or_default();
                ui.label(tr.t("vpn_portal_server_endpoint"));
                ui.add_sized([ui.available_width(), 30.0], TextEdit::singleline(&mut self.endpoint).hint_text(&default));
                let endpoint = if self.endpoint.trim().is_empty() { default } else { self.endpoint.trim().into() };
                let valid = url::Url::parse(&format!("wg://{endpoint}")).is_ok_and(|url|
                    url.host_str().is_some_and(|host| host != "0.0.0.0" && host != "[::]") && url.port().is_some_and(|port| port > 0));
                if !valid { ui.colored_label(theme::RED, tr.t("vpn_portal_endpoint_required")); }
                let config = client.client_config.lines().map(|line| {
                    if line.trim_start().starts_with("Endpoint") { format!("Endpoint = {endpoint}") }
                    else { line.into() }
                }).collect::<Vec<String>>().join("\n");
                if valid {
                    if let Ok(code) = qrcode::QrCode::new(config.as_bytes()) {
                        ui.vertical_centered(|ui| {
                            let size = 220.0;
                            let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
                            let painter = ui.painter_at(rect);
                            painter.rect_filled(rect, 0.0, Color32::WHITE);
                            let cell = size / (code.width() + 8) as f32;
                            for y in 0..code.width() {
                                for x in 0..code.width() {
                                    if code[(x, y)] == qrcode::Color::Dark {
                                        let origin = rect.min + vec2((x + 4) as f32 * cell, (y + 4) as f32 * cell);
                                        painter.rect_filled(Rect::from_min_size(origin, vec2(cell + 0.2, cell + 0.2)), 0.0, Color32::BLACK);
                                    }
                                }
                            }
                        });
                    }
                }
                ui.weak(tr.t("vpn_portal_scan_help"));
                ui.add_enabled_ui(valid, |ui| {
                    ui.horizontal(|ui| {
                        if theme::button(ui, icon::DOWNLOAD, &tr.t("vpn_portal_download_config"), theme::GREEN).clicked() {
                            if let Some(path) = rfd::FileDialog::new().add_filter("WireGuard", &["conf"]).set_file_name(format!("{}.conf", client.name)).save_file() {
                                if let Err(error) = storage::atomic_write(&path, config.as_bytes()) { self.error = Some(error.to_string()); }
                            }
                        }
                        if theme::secondary(ui, icon::FILE, &tr.t("vpn_portal_copy_client_config")).clicked() { ctx.copy_text(config.clone()); }
                    });
                });
                CollapsingHeader::new(tr.t("vpn_portal_show_config")).show(ui, |ui| {
                    let mut text = config.clone();
                    ui.add(TextEdit::multiline(&mut text).code_editor().desired_width(f32::INFINITY).desired_rows(8).interactive(false));
                });
            });
        if !open { self.selected = None; }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 63 && name.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && name.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn valid_address(value: &str) -> bool {
    value.split_once('/').is_some_and(|(ip, prefix)|
        ip.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| !ip.is_unspecified() && !ip.is_multicast())
            && prefix.parse::<u8>().is_ok_and(|prefix| (1..=32).contains(&prefix)))
}

fn suggest_address(node: Option<&NetworkInstanceRunningInfo>, portal: &VpnPortalInfo) -> Option<String> {
    let address = node?.my_node_info.as_ref()?.virtual_ipv4?;
    let raw = address.to_string();
    let (ip, prefix) = raw.split_once('/')?;
    let ip = u32::from(ip.parse::<std::net::Ipv4Addr>().ok()?);
    let prefix = prefix.parse::<u32>().ok()?;
    let mask = u32::MAX.checked_shl(32 - prefix).unwrap_or(0);
    let base = ip & mask;
    for offset in 2..256 {
        let candidate = std::net::Ipv4Addr::from(base + offset);
        if u32::from(candidate) == ip || (u32::from(candidate) & mask) != base { continue; }
        if !portal.clients.iter().any(|client| client.virtual_ip.starts_with(&format!("{candidate}/"))) {
            return Some(format!("{candidate}/{prefix}"));
        }
    }
    None
}
