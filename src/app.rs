use std::time::{Duration, Instant};

use eframe::egui::{self, *};
use easytier::common::config::NetworkConfig;
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    backend::{self, Command, Event, EventReceiver, Snapshot}, form::{self, Form}, i18n::I18n,
    model, platform, portal::Portal, status::{self, Status},
    storage::{self, Preferences, Profile}, theme::{self, icon},
};

pub struct App {
    tr: I18n,
    prefs: Preferences,
    profile: Profile,
    snapshot: Snapshot,
    tx: UnboundedSender<Command>,
    events: EventReceiver,
    runtime: Option<tokio::runtime::Runtime>,
    backend_task: Option<tokio::task::JoinHandle<()>>,
    form: Option<Form>,
    editing: bool,
    initialized: bool,
    busy: bool,
    notice: Option<(String, bool, Instant)>,
    mode_open: bool,
    mode_draft: Profile,
    autostart_hint: bool,
    config_server_open: bool,
    config_server: String,
    about_open: bool,
    toml_open: bool,
    toml: String,
    toml_error: Option<String>,
    delete_id: Option<String>,
    uninstall_open: bool,
    pending_export: bool,
    status: Status,
    portal: Portal,
    tray: Option<platform::Tray>,
    quitting: bool,
    log_level: String,
    screenshot: Option<std::path::PathBuf>,
    frames: u32,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, prefs: Preferences, no_tray: bool, screenshot: Option<std::path::PathBuf>) -> Self {
        theme::setup(&cc.egui_ctx);
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all()
            .thread_name("easytier-control").build().expect("Cannot create Tokio runtime");
        let (tx, events, backend_task) = backend::spawn(&runtime, cc.egui_ctx.clone(), prefs.clone());
        let tr = I18n::new(prefs.language.clone());
        let (tray, tray_error) = if no_tray { (None, None) } else {
            match platform::Tray::new(&tr, cc) { Ok(tray) => (Some(tray), None), Err(error) => (None, Some(error.to_string())) }
        };
        Self {
            profile: prefs.profile.clone(), mode_draft: prefs.profile.clone(), prefs, tr,
            snapshot: Snapshot::default(), tx, events, runtime: Some(runtime),
            backend_task: Some(backend_task), form: None, editing: false,
            initialized: false, busy: false,
            notice: tray_error.map(|error| (error, true, Instant::now())),
            mode_open: false, autostart_hint: false, config_server_open: false,
            config_server: String::new(), about_open: false, toml_open: false,
            toml: String::new(), toml_error: None, delete_id: None, uninstall_open: false,
            pending_export: false, status: Status::default(), portal: Portal::default(),
            tray, quitting: false, log_level: "warn".into(), screenshot, frames: 0,
        }
    }

    fn send(&mut self, command: Command) {
        if let Err(error) = self.tx.send(command) { self.error(error.to_string()); }
    }

    fn error(&mut self, message: String) {
        self.busy = false;
        self.notice = Some((message, true, Instant::now()));
    }

    fn notify(&mut self, message: String) {
        self.busy = false;
        self.notice = Some((message, false, Instant::now()));
    }

    fn receive(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Snapshot(snapshot) => {
                    self.status.observe(snapshot.selected.as_deref(), snapshot.info.as_ref());
                    self.initialized = true;
                    self.snapshot = *snapshot;
                }
                Event::Edit(config) => {
                    self.busy = false;
                    if self.pending_export {
                        self.pending_export = false;
                        self.export_config(&config);
                    } else {
                        self.form = Some(Form::new(*config));
                        self.editing = true;
                    }
                }
                Event::Saved { id, started } => {
                    self.snapshot.selected = Some(id);
                    if started { self.editing = false; self.form = None; }
                    self.notify(if started {
                        self.tr.text("已提交启动请求，正在检查虚拟网卡和 IP。", "Start requested; checking the virtual interface and IP.")
                    } else { self.tr.t("config_saved") });
                }
                Event::Profile(profile) => {
                    self.profile = *profile;
                    self.prefs.profile = self.profile.clone();
                    self.mode_open = false;
                    self.config_server_open = false;
                    self.busy = false;
                }
                Event::Portal(info) => { self.portal.info = Some(*info); self.busy = false; }
                Event::Error(message) => {
                    self.pending_export = false;
                    self.error(message);
                }
                Event::Notice(message) => self.notify(message),
            }
        }
    }

    fn create(&mut self) {
        self.busy = true;
        self.editing = false;
        self.form = None;
        self.send(Command::Create);
    }

    fn save_form(&mut self, start: bool) {
        let Some(form) = self.form.as_mut() else { return };
        match form.value().and_then(|cfg| { model::generate_toml(&cfg)?; Ok(cfg) }) {
            Ok(config) => { form.error = None; self.busy = true; self.send(Command::Save(Box::new(config), start)); }
            Err(error) => form.error = Some(format!("{error:#}")),
        }
    }

    fn import_config(&mut self) {
        if let Some(path) = rfd::FileDialog::new().add_filter("EasyTier TOML", &["toml"]).pick_file() {
            match std::fs::read_to_string(path).map_err(anyhow::Error::from)
                .and_then(|raw| model::parse_toml(&raw, self.snapshot.selected.as_deref()))
            {
                Ok(config) => {
                    self.form = Some(Form::new(config));
                    self.editing = true;
                    self.notify(self.tr.text("配置文件导入成功", "Configuration imported"));
                }
                Err(error) => self.error(format!("{error:#}")),
            }
        }
    }

    fn export_config(&mut self, config: &NetworkConfig) {
        match model::generate_toml(config) {
            Ok(raw) => {
                let name = format!("{}.toml", config.instance_id.as_deref().unwrap_or("easytier"));
                if let Some(path) = rfd::FileDialog::new().add_filter("EasyTier TOML", &["toml"]).set_file_name(name).save_file() {
                    match storage::atomic_write(&path, raw.as_bytes()) {
                        Ok(()) => self.notify(self.tr.text("配置已导出", "Configuration exported")),
                        Err(error) => self.error(format!("{error:#}")),
                    }
                }
            }
            Err(error) => self.error(format!("{error:#}")),
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let mut selected = self.snapshot.selected.clone();
        let old = selected.clone();
        let current = self.snapshot.networks.iter().find(|n| Some(&n.id) == selected.as_ref()).cloned();
        ui.horizontal(|ui| {
            let editing = self.editing;
            let button_label = if ui.available_width() > 640.0 {
                self.tr.t(if editing { "web.device_management.cancel_edit" } else { "web.device_management.create_new" })
            } else { String::new() };
            let reserved = if button_label.is_empty() { 86.0 } else { 160.0 };
            let combo_width = (ui.available_width() - reserved).max(100.0);
            Frame::none().stroke(Stroke::new(1.0_f32, theme::border(ui))).rounding(6.0).inner_margin(vec2(8.0, 3.0))
                .show(ui, |ui| {
                    ui.set_width(combo_width);
                    ui.label(RichText::new(self.tr.t("web.device_management.network")).size(9.5).color(theme::MUTED));
                    ComboBox::from_id_salt("network_select").width(combo_width - 4.0)
                        .selected_text(current.as_ref().map(|n| format!("{} ({})", n.name, n.id))
                            .unwrap_or_else(|| self.tr.t("web.device_management.select_network")))
                        .show_ui(ui, |ui| {
                            ui.set_min_width(combo_width);
                            for network in &self.snapshot.networks {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        if ui.selectable_value(&mut selected, Some(network.id.clone()), format!("{}: {}", self.tr.t("network_name"), network.name)).clicked() {
                                            ui.close_menu();
                                        }
                                        ui.label(RichText::new(&network.id).color(theme::MUTED).size(10.5));
                                    });
                                    theme::tag(ui, &self.tr.t(if network.running { "network_running" } else { "network_stopped" }), network.running);
                                });
                            }
                        });
                });
            if self.editing {
                if theme::secondary(ui, icon::CLOSE, &button_label).clicked() {
                    self.editing = false;
                    self.form = None;
                    if let Some(id) = self.snapshot.selected.clone() { self.send(Command::Select(id)); }
                }
            } else if theme::button(ui, icon::PLUS, &button_label, theme::GREEN).clicked() {
                self.create();
            }
            if current.is_some() && !self.editing {
                ui.menu_button(theme::job(icon::MORE, "", theme::PURPLE), |ui| {
                    if let Some(network) = current.as_ref() {
                        if network.running && network.permission & 1 == 0 {
                            if theme::text_button(ui, icon::PENCIL, &self.tr.t("web.device_management.edit_network")).clicked() {
                                self.send(Command::Edit(network.id.clone()));
                                ui.close_menu();
                            }
                        }
                        if theme::text_button(ui, icon::DOWNLOAD, &self.tr.t("web.device_management.export_config")).clicked() {
                            self.pending_export = true;
                            self.send(Command::Edit(network.id.clone()));
                            ui.close_menu();
                        }
                        if network.permission & 2 == 0 && theme::text_button(ui, icon::TRASH, &self.tr.t("web.device_management.delete_network")).clicked() {
                            self.delete_id = Some(network.id.clone());
                            ui.close_menu();
                        }
                    }
                });
            }
        });
        if old != selected {
            self.snapshot.selected = selected.clone();
            self.snapshot.info = None;
            self.form = None;
            self.editing = false;
            self.portal = Portal::default();
            if let Some(id) = selected { self.send(Command::Select(id)); }
        }
        ui.add_space(9.0);
    }

    fn content(&mut self, ui: &mut Ui) {
        if !self.initialized {
            ui.vertical_centered(|ui| { ui.add_space(80.0); ui.spinner(); });
            return;
        }
        if !self.snapshot.connected {
            ui.vertical_centered(|ui| {
                ui.add_space(48.0);
                theme::icon(ui, icon::SERVER, 36.0, theme::MUTED.gamma_multiply(0.55));
                ui.add_space(12.0);
                ui.heading(self.tr.t("client.not_running"));
                ui.add_space(8.0);
                if theme::button(ui, icon::REPLAY, &self.tr.t("client.retry"), theme::GREEN).clicked() {
                    self.busy = true;
                    self.send(Command::Reconnect);
                }
            });
            return;
        }
        self.header(ui);
        let network = self.snapshot.networks.iter().find(|n| Some(&n.id) == self.snapshot.selected.as_ref()).cloned();
        ScrollArea::vertical().id_salt(("content", self.snapshot.selected.clone(), self.editing))
            .auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.editing || network.as_ref().is_some_and(|n| !n.running) {
                    ui.horizontal(|ui| {
                        theme::icon(ui, icon::PLUS, 19.0, theme::GREEN);
                        ui.heading(self.tr.t("web.device_management.edit_network"));
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if theme::secondary(ui, icon::EDIT, &self.tr.t("web.device_management.edit_as_file")).clicked() {
                            if let Some(form) = &self.form {
                                match form.value().and_then(|cfg| model::generate_toml(&cfg)) {
                                    Ok(raw) => { self.toml = raw; self.toml_error = None; self.toml_open = true; }
                                    Err(error) => self.error(format!("{error:#}")),
                                }
                            }
                        }
                        if theme::button(ui, icon::UPLOAD, &self.tr.t("web.device_management.import_config"), theme::PURPLE).clicked() { self.import_config(); }
                        if network.as_ref().is_some_and(|n| !n.running) {
                            if theme::button(ui, icon::SAVE, &self.tr.t("web.device_management.save_config"), theme::GREEN).clicked() { self.save_form(false); }
                        }
                    });
                    theme::divider(ui);
                    if let Some(form) = self.form.as_mut() {
                        if form.show(ui, &self.tr) { self.save_form(true); }
                    } else { ui.spinner(); }
                } else if let Some(network) = network {
                    let portal_enabled = self.snapshot.config.as_ref().and_then(|config| config.vpn_portal_config.as_ref())
                        .is_some_and(|portal| portal.enabled != Some(false));
                    match self.status.show(ui, self.snapshot.info.as_ref(), &self.snapshot.health, &self.tr, network.permission & 2 != 0, portal_enabled) {
                        status::Action::Stop => {
                            self.busy = true;
                            self.send(Command::Stop(network.id));
                        }
                        status::Action::Portal => {
                            self.portal = Portal::open(network.id.clone());
                            self.send(Command::Portal(network.id));
                        }
                        status::Action::None => {}
                    }
                } else {
                    ui.vertical_centered(|ui| {
                        ui.add_space(36.0);
                        theme::icon(ui, icon::NETWORK, 36.0, theme::MUTED.gamma_multiply(0.55));
                        ui.add_space(13.0);
                        ui.label(RichText::new(self.tr.t("web.device_management.no_network_selected")).size(15.0));
                        ui.add_space(5.0);
                        ui.label(RichText::new(self.tr.t("web.device_management.select_existing_network_or_create_new")).color(theme::MUTED));
                        ui.add_space(12.0);
                        if theme::button(ui, icon::PLUS, &self.tr.t("web.device_management.create_network"), theme::GREEN).clicked() { self.create(); }
                    });
                }
            });
    }

    fn menu(&mut self, ui: &mut Ui, ctx: &Context) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if theme::text_button(ui, icon::LANGUAGE, &self.tr.t("exchange_language")).clicked() {
                self.tr.language = if self.tr.language == "cn" { "en".into() } else { "cn".into() };
                self.prefs.language = self.tr.language.clone();
                self.prefs.profile = self.profile.clone();
                self.prefs.selected = self.snapshot.selected.clone();
                if let Err(error) = self.prefs.save() { self.error(format!("{error:#}")); }
                if let Some(tray) = &mut self.tray { tray.set_language(&self.tr); }
            }
            let label = format!("{}: {}", self.tr.t("mode.switch_mode"), self.tr.t(&format!("mode.{}", self.profile.mode)));
            if theme::text_button(ui, icon::SYNC, &label).clicked() {
                self.mode_draft = self.profile.clone();
                self.autostart_hint = false;
                self.mode_open = true;
            }
            if theme::text_button(ui, icon::CLOCK, &self.tr.t("mode.autostart")).clicked() {
                self.mode_draft = self.profile.clone();
                self.mode_draft.mode = "service".into();
                self.autostart_hint = true;
                self.mode_open = true;
            }
            if self.profile.mode != "remote" {
                let status = if self.profile.config_server_url.is_empty() { "disconnected" } else if self.snapshot.web_connected { "connected" } else { "connecting" };
                let label = format!("{}{}", self.tr.t("config-server.title"), self.tr.t(&format!("config-server.{status}")));
                if theme::text_button(ui, icon::GLOBE, &label).clicked() {
                    self.config_server = self.profile.config_server_url.clone();
                    self.config_server_open = true;
                }
            }
            ui.menu_button(theme::job(icon::FILE, &self.tr.t("logging"), ui.visuals().text_color()), |ui| {
                for level in ["off", "warn", "info", "debug", "trace"] {
                    if ui.selectable_label(self.log_level == level, self.tr.t(&format!("logging_level_{level}"))).clicked() {
                        self.log_level = level.into();
                        self.send(Command::Logging(level.into()));
                        ui.close_menu();
                    }
                }
                ui.separator();
                if theme::text_button(ui, icon::FOLDER, &self.tr.t("logging_open_dir")).clicked() {
                    if let Err(error) = platform::open_path(&storage::data_dir().join("logs")) { self.error(format!("{error:#}")); }
                    ui.close_menu();
                }
                if ui.button(self.tr.t("logging_copy_dir")).clicked() {
                    ctx.copy_text(storage::data_dir().join("logs").to_string_lossy().into_owned());
                    ui.close_menu();
                }
            });
            if theme::text_button(ui, icon::ABOUT, &self.tr.t("about.title")).clicked() { self.about_open = true; }
            if theme::text_button(ui, icon::POWER, &self.tr.t("exit")).clicked() {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }

    fn dialogs(&mut self, ctx: &Context) {
        if self.mode_open {
            let mut open = true;
            let mut save = false;
            let mut cancel = false;
            Window::new(self.tr.t("mode.switch_mode")).open(&mut open).collapsible(false).resizable(false)
                .default_width(430.0).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                    if self.autostart_hint { ui.colored_label(theme::BLUE, self.tr.t("mode.autostart_hint")); ui.add_space(10.0); }
                    ui.horizontal(|ui| {
                        for mode in ["normal", "service", "remote"] {
                            ui.selectable_value(&mut self.mode_draft.mode, mode.into(), self.tr.t(&format!("mode.{mode}")));
                        }
                    });
                    ui.weak(self.tr.t(&format!("mode.{}_description", self.mode_draft.mode)));
                    ui.add_space(10.0);
                    match self.mode_draft.mode.as_str() {
                        "normal" => {
                            ui.checkbox(&mut self.mode_draft.enable_rpc_port_listen, self.tr.t("mode.enable_rpc_tcp_listen"));
                            if self.mode_draft.enable_rpc_port_listen {
                                ui.horizontal(|ui| {
                                    ui.label(self.tr.t("mode.rpc_listen_port"));
                                    ui.add(DragValue::new(&mut self.mode_draft.rpc_listen_port).range(1..=65535));
                                });
                            }
                        }
                        "service" => {
                            form::labeled_string(ui, &self.tr, "mode.config_dir", &mut self.mode_draft.config_dir);
                            form::labeled_string(ui, &self.tr, "mode.rpc_portal", &mut self.mode_draft.rpc_portal);
                            ui.horizontal(|ui| {
                                ui.label(self.tr.t("mode.log_level"));
                                ComboBox::from_id_salt("service_log_level").selected_text(&self.mode_draft.file_log_level).show_ui(ui, |ui| {
                                    for level in ["off", "warn", "info", "debug", "trace"] {
                                        ui.selectable_value(&mut self.mode_draft.file_log_level, level.into(), level);
                                    }
                                });
                            });
                            form::labeled_string(ui, &self.tr, "mode.log_dir", &mut self.mode_draft.file_log_dir);
                            ui.horizontal(|ui| {
                                ui.label(self.tr.t("mode.service_status"));
                                ui.colored_label(theme::GREEN, self.tr.t(&format!("mode.service_status_{}", self.snapshot.service_status.to_lowercase())));
                            });
                            ui.horizontal(|ui| {
                                if self.snapshot.service_status == "Running" && theme::text_button(ui, icon::POWER, &self.tr.t("mode.stop_service")).clicked() {
                                    self.send(Command::StopService); self.mode_open = false;
                                }
                                if self.snapshot.service_status != "NotInstalled" && theme::text_button(ui, icon::TRASH, &self.tr.t("mode.uninstall_service")).clicked() {
                                    self.uninstall_open = true;
                                }
                            });
                        }
                        "remote" => form::labeled_string(ui, &self.tr, "mode.remote_rpc_address", &mut self.mode_draft.remote_rpc_address),
                        _ => {}
                    }
                    theme::divider(ui);
                    ui.horizontal(|ui| {
                        cancel = theme::secondary(ui, icon::CLOSE, &self.tr.t("web.common.cancel")).clicked();
                        ui.add_enabled_ui(!self.busy, |ui| {
                            save = theme::button(ui, icon::SAVE, &self.tr.t("web.common.save"), theme::GREEN).clicked();
                        });
                        if self.busy { ui.spinner(); }
                    });
                });
            if save {
                match self.mode_draft.validate() {
                    Ok(()) => { self.busy = true; self.send(Command::Connect(Box::new(self.mode_draft.clone()))); }
                    Err(error) => self.error(format!("{error:#}")),
                }
            }
            if cancel || !open { self.mode_open = false; }
        }
        if self.config_server_open {
            let mut open = true;
            let mut save = false;
            Window::new(self.tr.t("config-server.title")).open(&mut open).collapsible(false)
                .default_width(420.0).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                    form::labeled_string(ui, &self.tr, "config-server.address", &mut self.config_server);
                    ui.weak(self.tr.t("config-server.description"));
                    if self.profile.mode == "service" { ui.colored_label(theme::BLUE, self.tr.t("config-server.update_service_confirm")); }
                    ui.add_enabled_ui(!self.busy, |ui| {
                        save = theme::button(ui, icon::SAVE, &self.tr.t("web.common.save"), theme::GREEN).clicked();
                    });
                });
            if save {
                let mut profile = self.profile.clone();
                profile.config_server_url = self.config_server.trim().into();
                self.busy = true;
                self.send(Command::Connect(Box::new(profile)));
            }
            if !open { self.config_server_open = false; }
        }
        if self.about_open {
            let mut open = true;
            Window::new(self.tr.t("about.title")).open(&mut open).collapsible(false)
                .default_width(530.0).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                    ui.heading(format!("Easytier - {}: {}", self.tr.t("about.version"), easytier::VERSION));
                    ui.label(self.tr.t("about.description"));
                    ui.add_space(8.0);
                    ui.weak(self.tr.text("原生 Rust 界面 · egui / eframe", "Native Rust UI · egui / eframe"));
                    ui.weak("EasyTier source: 42f076f2b1e5bdcf2d6db4afc8ec92605a634619");
                    ui.weak("LGPL-3.0-or-later · PrimeIcons MIT");
                });
            self.about_open = open;
        }
        if self.toml_open {
            let mut open = true;
            let mut apply = false;
            Window::new(self.tr.t("edit_config")).open(&mut open).collapsible(false)
                .default_width(650.0).default_height(420.0).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                    ScrollArea::both().max_height(350.0).show(ui, |ui| {
                        ui.add(TextEdit::multiline(&mut self.toml).code_editor().desired_width(f32::INFINITY).desired_rows(18));
                    });
                    if let Some(error) = &self.toml_error { ui.colored_label(theme::RED, error); }
                    ui.horizontal(|ui| {
                        if theme::secondary(ui, icon::FILE, &self.tr.t("copy_config")).clicked() { ctx.copy_text(self.toml.clone()); }
                        apply = theme::button(ui, icon::SAVE, &self.tr.t("web.common.save"), theme::GREEN).clicked();
                    });
                });
            if apply {
                match model::parse_toml(&self.toml, self.snapshot.selected.as_deref()) {
                    Ok(config) => { self.form = Some(Form::new(config)); self.toml_error = None; self.toml_open = false; }
                    Err(error) => self.toml_error = Some(format!("{error:#}")),
                }
            }
            if !open { self.toml_open = false; }
        }
        if let Some(id) = self.delete_id.clone() {
            Window::new(self.tr.t("web.device_management.delete_network")).collapsible(false).resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                    ui.label(self.tr.text("确定要删除此网络及其已保存的配置吗？", "Delete this network and its saved configuration?"));
                    ui.weak(&id);
                    ui.horizontal(|ui| {
                        if theme::secondary(ui, icon::CLOSE, &self.tr.t("web.common.cancel")).clicked() { self.delete_id = None; }
                        if theme::button(ui, icon::TRASH, &self.tr.text("删除", "Delete"), theme::RED).clicked() {
                            self.send(Command::Delete(id.clone()));
                            self.form = None;
                            self.editing = false;
                            self.delete_id = None;
                        }
                    });
                });
        }
        if self.uninstall_open {
            Window::new(self.tr.t("mode.uninstall_service")).collapsible(false).resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                    ui.label(self.tr.t("mode.uninstall_service_confirm"));
                    ui.horizontal(|ui| {
                        if theme::secondary(ui, icon::CLOSE, &self.tr.t("web.common.cancel")).clicked() { self.uninstall_open = false; }
                        if theme::button(ui, icon::TRASH, &self.tr.t("mode.uninstall_service"), theme::RED).clicked() {
                            self.send(Command::UninstallService);
                            self.uninstall_open = false;
                        }
                    });
                });
        }
        let readonly = self.current_readonly();
        self.portal.show(ctx, &self.tr, &self.tx, self.snapshot.info.as_ref(), readonly);
    }

    fn current_readonly(&self) -> bool {
        self.snapshot.networks.iter().find(|n| Some(&n.id) == self.snapshot.selected.as_ref()).is_some_and(|n| n.permission & 1 != 0)
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if let Some(action) = self.tray.as_ref().and_then(|tray| tray.poll()) {
            platform::apply_tray_action(ctx, &mut self.quitting, action);
        }
        if self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.receive();
        self.frames += 1;
        platform::handle_close_request(ctx, self.tray.is_some(), self.quitting);
        let modal = self.mode_open || self.config_server_open || self.about_open || self.toml_open
            || self.delete_id.is_some() || self.uninstall_open || self.portal.open;
        TopBottomPanel::bottom("settings").frame(Frame::none().fill(ctx.style().visuals.panel_fill)
            .stroke(Stroke::new(1.0_f32, ctx.style().visuals.widgets.noninteractive.bg_stroke.color))
            .rounding(6.0).inner_margin(5.0)).show(ctx, |ui| {
                ui.add_enabled_ui(!modal, |ui| self.menu(ui, ctx));
            });
        CentralPanel::default().frame(Frame::none().fill(ctx.style().visuals.panel_fill).inner_margin(9.0)).show(ctx, |ui| {
            ui.add_enabled_ui(!modal && !self.busy, |ui| self.content(ui));
        });
        if modal {
            let painter = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("modal_backdrop")));
            painter.rect_filled(ctx.screen_rect(), 0.0, Color32::from_black_alpha(80));
        }
        self.dialogs(ctx);
        if let Some((message, error, created)) = self.notice.clone() {
            if created.elapsed() < Duration::from_secs(if error { 14 } else { 4 }) {
                Area::new(Id::new("toast")).order(Order::Tooltip).anchor(Align2::RIGHT_BOTTOM, vec2(-15.0, -55.0))
                    .show(ctx, |ui| {
                        Frame::popup(ui.style()).inner_margin(12.0).show(ui, |ui| {
                            ui.set_max_width(380.0);
                            ui.horizontal(|ui| {
                                theme::icon(ui, if error { icon::CLOSE } else { icon::CHECK }, 14.0, if error { theme::RED } else { theme::GREEN });
                                ui.label(message);
                                if theme::text_button(ui, icon::CLOSE, "").clicked() { self.notice = None; }
                            });
                        });
                    });
            } else { self.notice = None; }
        }
        if let Some(path) = self.screenshot.clone() {
            if self.initialized && self.frames == 12 { ctx.send_viewport_cmd(ViewportCommand::Screenshot); }
            for event in ctx.input(|input| input.events.clone()) {
                if let egui::Event::Screenshot { image, .. } = event {
                    let pixels = image.pixels.iter().flat_map(|pixel| pixel.to_array()).collect::<Vec<_>>();
                    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
                    match image::save_buffer(&path, &pixels, image.width() as u32, image.height() as u32, image::ColorType::Rgba8) {
                        Ok(()) => self.screenshot = None,
                        Err(error) => self.error(error.to_string()),
                    }
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(200));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(tray) = &self.tray { tray.disable(); }
        let _ = self.tx.send(Command::Shutdown);
        if let (Some(runtime), Some(task)) = (self.runtime.as_ref(), self.backend_task.take()) {
            let _ = runtime.block_on(async { tokio::time::timeout(Duration::from_secs(6), task).await });
        }
        self.prefs.profile = self.profile.clone();
        self.prefs.selected = self.snapshot.selected.clone();
        if let Err(error) = self.prefs.save() { tracing::error!(%error, "Cannot save preferences"); }
    }
}
