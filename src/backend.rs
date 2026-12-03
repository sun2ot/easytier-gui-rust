use std::{sync::{Arc, mpsc}, time::Duration};

use anyhow::{Context, Result};
use async_trait::async_trait;
use easytier::{
    common::config::{NetworkConfig, NetworkConfigExt},
    instance::factory::{NativeInstanceManager, native_instance_manager_with_runtime},
    proto::{
        api::{
            config::{ConfigPatchAction, VpnPortalClientPatch},
            instance::{
                GetVpnPortalInfoRequest, InstanceIdentifier, VpnPortalInfo, VpnPortalRpc,
                VpnPortalRpcClientFactory, instance_identifier,
            },
            manage::{NetworkInstanceRunningInfo, VpnPortalClientConfig},
        },
        rpc::standalone::{runtime_rpc_dialer, runtime_rpc_listener},
        rpc_types::controller::BaseController,
    },
    rpc_service::ApiRpcServer,
    web_client::{self, WebClient},
};
use easytier_core::{
    connectivity::protocol::raw::TunnelDialer,
    management::{
        application_client::{ApplicationClient, ConfigRepository, ManagementHost, PersistedConfigSource},
        remote_client::RemoteClientManager,
    },
    socket::SocketListener,
    tunnel::Tunnel,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use uuid::Uuid;

use crate::{health::{self, AdapterProbe, NetworkHealth}, model, platform, storage::{self, Preferences, Profile, Repository}};

type Listener = Box<dyn SocketListener<Accepted = Box<dyn Tunnel>>>;

#[derive(Clone)]
pub struct Host(pub egui_context::Context);
// Keep the backend independent of renderer implementation details.
mod egui_context {
    pub type Context = eframe::egui::Context;
}

#[async_trait]
impl ManagementHost for Host {
    fn emit<S: serde::Serialize + Clone>(&self, _event: &str, _payload: S) -> Result<()> {
        self.0.request_repaint();
        Ok(())
    }
    fn shared_tun(&self) -> bool { false }
    async fn observe_instance(&self, _instance_id: Uuid) {}
}

#[derive(Clone, Debug)]
pub struct NetworkSummary {
    pub id: String,
    pub name: String,
    pub running: bool,
    pub permission: u32,
}

#[derive(serde::Deserialize)]
struct InstanceIds {
    running_inst_ids: Vec<easytier::proto::common::Uuid>,
    disabled_inst_ids: Vec<easytier::proto::common::Uuid>,
}

#[derive(serde::Deserialize)]
struct NetworkMetas {
    metas: std::collections::BTreeMap<Uuid, easytier::proto::api::manage::NetworkMeta>,
}

#[derive(Default, Clone)]
pub struct Snapshot {
    pub connected: bool,
    pub networks: Vec<NetworkSummary>,
    pub selected: Option<String>,
    pub info: Option<NetworkInstanceRunningInfo>,
    pub config: Option<NetworkConfig>,
    pub health: NetworkHealth,
    pub web_connected: bool,
    pub service_status: String,
}

pub enum Command {
    Create,
    Select(String),
    Edit(String),
    Save(Box<NetworkConfig>, bool),
    Stop(String),
    Delete(String),
    Connect(Box<Profile>),
    Reconnect,
    Logging(String),
    Portal(String),
    PortalPatch(String, ConfigPatchAction, Option<VpnPortalClientConfig>),
    StopService,
    UninstallService,
    Shutdown,
}

pub enum Event {
    Snapshot(Box<Snapshot>),
    Edit(Box<NetworkConfig>),
    Saved { id: String, started: bool },
    Profile(Box<Profile>),
    Portal(Box<VpnPortalInfo>),
    Notice(String),
    Error(String),
}

type LatestSnapshot = Arc<std::sync::Mutex<Option<Box<Snapshot>>>>;

struct EventSender {
    control: mpsc::Sender<Event>,
    latest_snapshot: LatestSnapshot,
}

pub struct EventReceiver {
    control: mpsc::Receiver<Event>,
    latest_snapshot: LatestSnapshot,
}

fn event_channel() -> (EventSender, EventReceiver) {
    let (sender, receiver) = mpsc::channel();
    let latest_snapshot = Arc::new(std::sync::Mutex::new(None));
    (
        EventSender { control: sender, latest_snapshot: latest_snapshot.clone() },
        EventReceiver { control: receiver, latest_snapshot },
    )
}

impl EventSender {
    fn publish(&self, event: Event) {
        if let Event::Snapshot(snapshot) = event {
            // Hidden Windows windows stop redrawing. Keep only current status
            // instead of retaining one full network snapshot for every second.
            *self.latest_snapshot.lock().unwrap() = Some(snapshot);
        } else {
            // Preserve status/control ordering. An older selected-network
            // snapshot must not be delivered after a newer Save/Edit result.
            if let Some(snapshot) = self.latest_snapshot.lock().unwrap().take() {
                let _ = self.control.send(Event::Snapshot(snapshot));
            }
            let _ = self.control.send(event);
        }
    }
}

impl EventReceiver {
    pub fn try_recv(&self) -> std::result::Result<Event, mpsc::TryRecvError> {
        match self.control.try_recv() {
            Ok(event) => Ok(event),
            Err(error) => self.latest_snapshot.lock().unwrap().take()
                .map(Event::Snapshot).ok_or(error),
        }
    }
}

pub fn spawn(
    runtime: &tokio::runtime::Runtime,
    ctx: eframe::egui::Context,
    prefs: Preferences,
) -> (UnboundedSender<Command>, EventReceiver, tokio::task::JoinHandle<()>) {
    let (tx, rx) = unbounded_channel();
    let (events, receiver) = event_channel();
    let task = runtime.spawn(async move {
        let host = Host(ctx);
        let mut backend = Backend {
            host, events, prefs, client: None, instances: None, server: None,
            web: None, repository: None, snapshot: Snapshot::default(),
        };
        backend.run(rx).await;
    });
    (tx, receiver, task)
}

struct WebHooks {
    client: Arc<ApplicationClient<Host>>,
    host: Host,
}

#[async_trait]
impl web_client::WebClientHooks for WebHooks {
    async fn pre_run_network_instance(&self, cfg: &easytier::common::config::TomlConfigLoader) -> Result<(), String> {
        use easytier::common::config::ConfigLoader;
        self.client.pre_run_network_instance_hook(
            &self.host, cfg,
            PersistedConfigSource::from_runtime_source(cfg.get_network_config_source()),
        ).await
    }
    async fn post_run_network_instance(&self, id: &Uuid) -> Result<(), String> {
        self.client.post_run_network_instance_hook(&self.host, id).await.map(|_| ())
    }
    async fn post_remove_network_instances(&self, ids: &[Uuid]) -> Result<(), String> {
        self.client.post_remote_remove_network_instances_hook(&self.host, ids).await
    }
}

struct Backend {
    host: Host,
    events: EventSender,
    prefs: Preferences,
    client: Option<Arc<ApplicationClient<Host>>>,
    instances: Option<Arc<NativeInstanceManager>>,
    server: Option<ApiRpcServer<Listener>>,
    web: Option<WebClient>,
    repository: Option<Arc<Repository>>,
    snapshot: Snapshot,
}

impl Backend {
    fn emit(&self, event: Event) {
        self.events.publish(event);
        self.host.0.request_repaint();
    }

    fn client(&self) -> Result<Arc<ApplicationClient<Host>>> {
        self.client.clone().context("RPC connection is not initialized")
    }

    fn save_preferences(&mut self) -> Result<()> {
        // UI language is owned by the UI and may have changed since backend startup.
        let mut latest = Preferences::load()?;
        self.prefs.language = latest.language.clone();
        latest.profile = self.prefs.profile.clone();
        latest.selected = self.prefs.selected.clone();
        latest.save()?;
        if let Some(repository) = &self.repository {
            repository.save_preferences(serde_json::to_value(&latest.profile)?, latest.selected)?;
        }
        Ok(())
    }

    async fn disconnect(&mut self) {
        self.web = None;
        self.client = None;
        self.server = None;
        if let Some(instances) = self.instances.take() {
            if let Err(error) = instances.retain_network_instances(&[]).await {
                self.emit(Event::Error(format!("Cannot stop local instances: {error:#}")));
            }
        }
        self.snapshot.connected = false;
    }

    async fn connect(&mut self, profile: Profile) -> Result<()> {
        profile.validate()?;
        if profile.mode == "normal" && self.prefs.profile.mode == "normal"
            && self.prefs.profile.enable_rpc_port_listen == profile.enable_rpc_port_listen
            && self.prefs.profile.rpc_listen_port == profile.rpc_listen_port
            && self.client.as_ref().is_some_and(|client| client.rpc_manager.is_running())
        {
            let client = self.client()?;
            let instances = self.instances.clone().context("Local instance manager is unavailable")?;
            if profile.config_server_url != self.prefs.profile.config_server_url {
                let web = if profile.config_server_url.trim().is_empty() { None } else {
                    Some(web_client::run_web_client(
                        profile.config_server_url.trim(),
                        easytier::common::MachineIdOptions {
                            explicit_machine_id: None, state_dir: Some(storage::data_dir()),
                        },
                        None, false, instances,
                        Some(Arc::new(WebHooks { client, host: self.host.clone() })),
                    ).await?)
                };
                self.web = web;
            }
            self.prefs.profile = profile.clone();
            self.save_preferences()?;
            self.emit(Event::Profile(Box::new(profile)));
            return self.refresh().await;
        }
        // Validate storage before replacing a working connection.
        let repository = storage::open_repository(&profile)?;
        let configs = repository.load_or_import(&[])?;
        let enabled = repository.load_desired_enabled()?;
        if profile.mode == "normal" {
            for stored in &configs {
                if enabled.iter().any(|id| id == stored.config.instance_id()) {
                    platform::ensure_tun_privileges(&stored.config)?;
                }
            }
        }

        if profile.mode == "service" {
            ensure_service(&profile)?;
        }

        // A changed local RPC listener must release its port before it is rebound.
        // Desired enabled state is durable and is restored on the new connection.
        if profile.mode == "normal" && self.instances.is_some() {
            self.disconnect().await;
        }
        let (instances, server, tunnel) = if profile.mode == "normal" {
            let instances = Arc::new(native_instance_manager_with_runtime(tokio::runtime::Handle::current()));
            let ring_id = Uuid::new_v4();
            let listener: Listener = if profile.enable_rpc_port_listen {
                Box::new(runtime_rpc_listener(
                    ([0, 0, 0, 0], profile.rpc_listen_port).into()
                ))
            } else {
                instances.process_runtime().bind_ring_tunnel(ring_id)?
            };
            let server = ApiRpcServer::from_tunnel(listener, instances.clone())
                .with_rx_timeout(None).serve().await?;
            let tunnel = if profile.enable_rpc_port_listen {
                runtime_rpc_dialer(format!("tcp://127.0.0.1:{}", profile.rpc_listen_port).parse()?)
                    .connect().await?
            } else {
                instances.process_runtime().connect_ring_tunnel(ring_id)?
            };
            (Some(instances), Some(server), tunnel)
        } else {
            let address = if profile.mode == "remote" {
                profile.remote_rpc_address.clone()
            } else {
                format!("tcp://{}", profile.rpc_portal.replace("0.0.0.0", "127.0.0.1"))
            };
            let mut attempt = 0;
            let tunnel = loop {
                match tokio::time::timeout(
                    Duration::from_secs(2), runtime_rpc_dialer(address.parse()?).connect()
                ).await {
                    Ok(Ok(tunnel)) => break tunnel,
                    result => {
                        attempt += 1;
                        if attempt >= if profile.mode == "service" { 5 } else { 1 } {
                            return match result {
                                Ok(Err(error)) => Err(error).context("Failed to connect RPC"),
                                _ => anyhow::bail!("RPC connection timed out: {address}"),
                            };
                        }
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                }
            };
            (None, None, tunnel)
        };
        let client = Arc::new(ApplicationClient::<Host>::new(tunnel, Some(repository.clone()))?);
        // The same application state machine as the Tauri GUI restores saved intent.
        client.load_configs(self.host.clone(), configs, enabled).await?;
        let web = if let (Some(instances), false) =
            (instances.as_ref(), profile.config_server_url.trim().is_empty())
        {
            Some(web_client::run_web_client(
                profile.config_server_url.trim(),
                easytier::common::MachineIdOptions {
                    explicit_machine_id: None,
                    state_dir: Some(storage::data_dir()),
                },
                None, false, instances.clone(),
                Some(Arc::new(WebHooks { client: client.clone(), host: self.host.clone() })),
            ).await?)
        } else { None };

        self.disconnect().await;
        self.instances = instances;
        self.server = server;
        self.client = Some(client);
        self.web = web;
        self.repository = Some(repository);
        self.prefs.profile = profile.clone();
        self.save_preferences()?;
        self.snapshot.selected = self.prefs.selected.clone();
        self.snapshot.connected = true;
        self.emit(Event::Profile(Box::new(profile)));
        self.refresh().await
    }

    async fn refresh(&mut self) -> Result<()> {
        let client = self.client()?;
        self.snapshot.connected = client.rpc_manager.is_running();
        anyhow::ensure!(self.snapshot.connected, "RPC connection was closed");
        let list = client.handle_list_network_instance_ids(self.host.clone())
            .await.map_err(|e| anyhow::anyhow!(e.to_string()))?;
        let list: InstanceIds = serde_json::from_value(serde_json::to_value(list)?)?;
        let running = list.running_inst_ids.iter().map(|id| Uuid::from(*id)).collect::<Vec<_>>();
        let mut ids = running.clone();
        ids.extend(list.disabled_inst_ids.iter().map(|id| Uuid::from(*id)));
        ids.sort();
        ids.dedup();
        let metas = client.handle_get_network_metas(self.host.clone(), ids.clone())
            .await.map_err(|e| anyhow::anyhow!(e.to_string()))?;
        let metas: NetworkMetas = serde_json::from_value(serde_json::to_value(metas)?)?;
        self.snapshot.networks = ids.iter().map(|id| {
            let meta = metas.metas.get(id);
            NetworkSummary {
                id: id.to_string(),
                name: meta.map(|m| m.network_name.clone()).unwrap_or_default(),
                running: running.contains(id),
                permission: meta.map(|m| m.config_permission).unwrap_or_default(),
            }
        }).collect();
        if self.snapshot.selected.as_ref().is_some_and(|id| !ids.iter().any(|i| i.to_string() == *id)) {
            self.snapshot.selected = None;
            self.snapshot.info = None;
        }
        self.snapshot.info = if let Some(id) = self.snapshot.selected.as_ref()
            .and_then(|id| id.parse::<Uuid>().ok()).filter(|id| running.contains(id))
        {
            let response = client.handle_collect_network_info(self.host.clone(), Some(vec![id]))
                .await.map_err(|e| anyhow::anyhow!(e.to_string()))?;
            response.info.and_then(|map| map.map.get(&id.to_string()).cloned())
        } else { None };
        self.snapshot.config = if let Some(id) = self.snapshot.selected.as_ref().and_then(|id| id.parse::<Uuid>().ok()) {
            Some(client.handle_get_network_config(self.host.clone(), id).await
                .map_err(|error| anyhow::anyhow!(error.to_string()))?)
        } else { None };
        let is_local = self.instances.is_some();
        let permission_missing = cfg!(windows) && is_local && !platform::is_elevated()?;
        let adapter = if is_local && self.snapshot.config.as_ref().is_some_and(|config| config.no_tun != Some(true)) {
            self.snapshot.info.as_ref().map(health::probe_local_adapter).unwrap_or_default()
        } else { AdapterProbe::NotChecked };
        let health = health::evaluate(
            self.snapshot.info.as_ref(), self.snapshot.config.as_ref(),
            permission_missing, adapter,
        );
        if self.snapshot.health != health {
            match &health {
                NetworkHealth::PermissionRequired | NetworkHealth::WaitingForIpv4
                | NetworkHealth::WaitingForIpv6 | NetworkHealth::AdapterMissing(_)
                | NetworkHealth::AdapterCheckFailed(_) | NetworkHealth::RuntimeError(_) => {
                    tracing::warn!(network_id = ?self.snapshot.selected, ?health, "Virtual interface is not ready");
                }
                _ => {}
            }
        }
        self.snapshot.health = health;
        self.snapshot.web_connected = self.web.as_ref().is_some_and(WebClient::is_connected);
        self.snapshot.service_status = service_status();
        self.emit(Event::Snapshot(Box::new(self.snapshot.clone())));
        Ok(())
    }

    async fn edit(&mut self, id: String) -> Result<()> {
        let cfg = self.client()?.handle_get_network_config(self.host.clone(), id.parse()?)
            .await.map_err(|e| anyhow::anyhow!(e.to_string()))?;
        self.snapshot.selected = Some(id.clone());
        self.prefs.selected = Some(id);
        self.save_preferences()?;
        self.emit(Event::Edit(Box::new(cfg)));
        Ok(())
    }

    async fn command(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Create => {
                let cfg = model::new_network();
                let id = cfg.instance_id().to_string();
                self.client()?.save_configuration(&self.host, cfg.clone()).await?;
                self.snapshot.selected = Some(id.clone());
                self.prefs.selected = Some(id);
                self.save_preferences()?;
                self.emit(Event::Edit(Box::new(cfg)));
            }
            Command::Select(id) => {
                self.snapshot.selected = Some(id.clone());
                if !self.snapshot.networks.iter().any(|n| n.id == id && n.running) {
                    self.edit(id.clone()).await?;
                }
                self.prefs.selected = Some(id);
                self.save_preferences()?;
            }
            Command::Edit(id) => self.edit(id).await?,
            Command::Save(cfg, start) => {
                // Saving and running both validate with the upstream parser.
                cfg.gen_config()?;
                let id = cfg.instance_id().to_string();
                let client = self.client()?;
                if start {
                    if self.instances.is_some() { platform::ensure_tun_privileges(&cfg)?; }
                    let outcome = client.run_network(&self.host, *cfg, PersistedConfigSource::User)
                        .await.map_err(anyhow::Error::msg)?;
                    if let Some(warning) = outcome.persistence_warning.or(outcome.reconciliation_warning) {
                        self.emit(Event::Error(warning));
                    }
                } else {
                    client.save_configuration(&self.host, *cfg).await?;
                }
                self.snapshot.selected = Some(id.clone());
                self.prefs.selected = Some(id.clone());
                self.save_preferences()?;
                self.emit(Event::Saved { id, started: start });
            }
            Command::Stop(id) => {
                self.client()?.stop_network(&self.host, id.parse()?, false)
                    .await.map_err(anyhow::Error::msg)?;
                self.edit(id).await?;
            }
            Command::Delete(id) => {
                self.client()?.stop_network(&self.host, id.parse()?, true)
                    .await.map_err(anyhow::Error::msg)?;
                self.snapshot.selected = None;
                self.prefs.selected = None;
                self.save_preferences()?;
            }
            Command::Connect(profile) => {
                let previous = self.prefs.profile.clone();
                if let Err(error) = self.connect(*profile).await {
                    if self.client.is_none() {
                        if let Err(restore) = self.connect(previous).await {
                            self.emit(Event::Error(format!("Cannot restore previous connection: {restore:#}")));
                        }
                    }
                    return Err(error);
                }
                return Ok(());
            }
            Command::Reconnect => return self.connect(self.prefs.profile.clone()).await,
            Command::Logging(level) => self.client()?.set_logging_level(level).await?,
            Command::Portal(id) => {
                let client = self.client()?;
                let rpc = client.rpc_manager.rpc_client()
                    .scoped_client::<VpnPortalRpcClientFactory<BaseController>>(1, 1, String::new());
                let response = rpc.get_vpn_portal_info(BaseController::default(), GetVpnPortalInfoRequest {
                    instance: Some(InstanceIdentifier {
                        selector: Some(instance_identifier::Selector::Id(id.parse::<Uuid>()?.into())),
                    }),
                }).await?;
                match response.vpn_portal_info {
                    Some(info) => self.emit(Event::Portal(Box::new(info))),
                    None => anyhow::bail!("WireGuard portal is not configured or is not listening yet"),
                }
            }
            Command::PortalPatch(id, action, portal_client) => {
                self.client()?.patch_vpn_portal_clients(
                    self.host.clone(), id.parse()?,
                    vec![VpnPortalClientPatch { action: action as i32, client: portal_client }],
                ).await?;
                return self.command_portal(id).await;
            }
            Command::StopService => {
                service()?.stop()?;
                self.disconnect().await;
                self.emit(Event::Notice("Service stopped".into()));
                self.emit(Event::Snapshot(Box::new(self.snapshot.clone())));
                return Ok(());
            }
            Command::UninstallService => {
                {
                    let service = service()?;
                    if service.status()? == easytier::service_manager::ServiceStatus::Running {
                        service.stop()?;
                    }
                    service.uninstall()?;
                }
                self.connect(Profile::default()).await?;
            }
            Command::Shutdown => {}
        }
        self.refresh().await
    }

    async fn command_portal(&mut self, id: String) -> Result<()> {
        let client = self.client()?;
        let rpc = client.rpc_manager.rpc_client()
            .scoped_client::<VpnPortalRpcClientFactory<BaseController>>(1, 1, String::new());
        let response = rpc.get_vpn_portal_info(BaseController::default(), GetVpnPortalInfoRequest {
            instance: Some(InstanceIdentifier {
                selector: Some(instance_identifier::Selector::Id(id.parse::<Uuid>()?.into())),
            }),
        }).await?;
        if let Some(info) = response.vpn_portal_info {
            self.emit(Event::Portal(Box::new(info)));
        }
        Ok(())
    }

    async fn run(&mut self, mut commands: UnboundedReceiver<Command>) {
        if let Err(error) = self.connect(self.prefs.profile.clone()).await {
            self.emit(Event::Error(format!("{error:#}")));
            self.emit(Event::Snapshot(Box::new(self.snapshot.clone())));
        }
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                command = commands.recv() => {
                    match command {
                        None | Some(Command::Shutdown) => break,
                        Some(command) => {
                            if let Err(error) = self.command(command).await {
                                self.emit(Event::Error(format!("{error:#}")));
                            }
                        }
                    }
                }
                _ = tick.tick(), if self.client.is_some() => {
                    if let Err(error) = self.refresh().await {
                        if self.snapshot.connected {
                            self.snapshot.connected = false;
                            self.emit(Event::Error(format!("{error:#}")));
                            self.emit(Event::Snapshot(Box::new(self.snapshot.clone())));
                        }
                    }
                }
            }
        }
        self.disconnect().await;
    }
}

const SERVICE_NAME: &str = "easytier-gui-native";

fn service() -> Result<easytier::service_manager::Service> {
    easytier::service_manager::Service::new(SERVICE_NAME.into())
}

pub fn service_status() -> String {
    service().and_then(|s| s.status())
        .map(|status| format!("{status:?}")).unwrap_or_else(|_| "Unknown".into())
}

fn ensure_service(profile: &Profile) -> Result<()> {
    use easytier::service_manager::{ServiceInstallOptions, ServiceStatus};
    let service = service()?;
    let previous: Option<Profile> = std::fs::read(storage::data_dir().join("installed-service.json"))
        .ok().and_then(|raw| serde_json::from_slice(&raw).ok());
    let status = service.status()?;
    if status == ServiceStatus::NotInstalled || previous.as_ref() != Some(profile) {
        if status == ServiceStatus::Running { service.stop()?; }
        if status != ServiceStatus::NotInstalled { service.uninstall()?; }
        std::fs::create_dir_all(&profile.config_dir)?;
        std::fs::create_dir_all(&profile.file_log_dir)?;
        let mut args = vec![
            "--config-dir".into(), profile.config_dir.clone().into(),
            "--rpc-portal".into(), profile.rpc_portal.clone().into(),
            "--file-log-level".into(), profile.file_log_level.clone().into(),
            "--file-log-dir".into(), profile.file_log_dir.clone().into(), "--daemon".into(),
        ];
        if !profile.config_server_url.trim().is_empty() {
            args.push("--config-server".into());
            args.push(profile.config_server_url.clone().into());
        }
        service.install(&ServiceInstallOptions {
            program: std::env::current_exe()?, args,
            work_directory: storage::data_dir(), environment: None,
            disable_autostart: false,
            description: Some("EasyTier Native GUI Service".into()),
            display_name: Some("EasyTier Native GUI Service".into()),
            disable_restart_on_failure: false,
        }).context("Cannot install service; run the application as administrator")?;
        storage::atomic_write(
            &storage::data_dir().join("installed-service.json"),
            &serde_json::to_vec(profile)?,
        )?;
    }
    if service.status()? != ServiceStatus::Running { service.start()?; }
    Ok(())
}

/// A real loopback P2P integration check; creates no virtual network adapters.
pub async fn smoke_test() -> Result<()> {
    smoke_pair(false).await?;
    smoke_pair(true).await
}

async fn smoke_pair(dhcp: bool) -> Result<()> {
    use easytier::common::config::{ConfigFileControl, ConfigLoader};
    let manager = Arc::new(native_instance_manager_with_runtime(tokio::runtime::Handle::current()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    let mut a = model::new_network();
    a.network_name = Some(format!("native-smoke-{}", Uuid::new_v4()));
    a.network_secret = Some(Uuid::new_v4().to_string());
    a.no_tun = Some(true);
    a.disable_ipv6 = Some(true);
    a.disable_upnp = Some(true);
    a.bind_device = Some(false);
    a.listener_urls = vec![format!("tcp://127.0.0.1:{port}")];
    a.virtual_ipv4 = Some("10.144.144.1".into());
    a.dhcp = Some(dhcp);
    if dhcp {
        a.dhcp_ipv4_cidr = Some("10.144.144.0/24".into());
        a.virtual_ipv4 = None;
    }
    let mut b = a.clone();
    b.instance_id = Some(Uuid::new_v4().to_string());
    b.virtual_ipv4 = Some("10.144.144.2".into());
    if dhcp { b.virtual_ipv4 = None; }
    b.listener_urls = vec![];
    b.peer_urls = vec![format!("tcp://127.0.0.1:{port}")];
    let first_config = a.gen_config()?;
    let second_config = b.gen_config()?;
    for config in [&first_config, &second_config] {
        config.set_stun_servers(Some(vec![]));
        config.set_stun_servers_v6(Some(vec![]));
        config.set_tcp_stun_servers(Some(vec![]));
    }
    let first = manager.run_network_instance(first_config, ConfigFileControl::STATIC_CONFIG)?;
    let second = manager.run_network_instance(second_config, ConfigFileControl::STATIC_CONFIG)?;
    let result = tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            let first_info = manager.network_info(first).await;
            let second_info = manager.network_info(second).await;
            if let (Some(first_info), Some(second_info)) = (first_info, second_info) {
                if let Some(error) = first_info.error_msg.as_ref().or(second_info.error_msg.as_ref()).filter(|error| !error.is_empty()) {
                    anyhow::bail!("{error}");
                }
                if !first_info.peer_route_pairs.is_empty() && !second_info.peer_route_pairs.is_empty() {
                    let first_ip = first_info.my_node_info.as_ref().and_then(|node| node.virtual_ipv4);
                    let second_ip = second_info.my_node_info.as_ref().and_then(|node| node.virtual_ipv4);
                    if dhcp && (first_ip.is_none() || second_ip.is_none() || first_ip == second_ip) {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        continue;
                    }
                    println!("PASS: two native EasyTier nodes established a real loopback P2P tunnel ({})", if dhcp { "DHCP" } else { "static addresses" });
                    println!("Node A: {first}; Node B: {second}; TCP port: {port}");
                    println!("Peers A: {}; peers B: {}", first_info.peer_route_pairs.len(), second_info.peer_route_pairs.len());
                    if let (Some(first_ip), Some(second_ip)) = (first_ip, second_ip) {
                        println!("Virtual IPs: {first_ip}; {second_ip}");
                    }
                    break Ok(());
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }).await.context("Loopback P2P test timed out");
    manager.retain_network_instances(&[]).await?;
    result?
}

#[cfg(test)]
mod tests {
    use super::*;
    use easytier_core::management::application_snapshot::ApplicationSnapshot;

    #[test]
    fn hidden_window_keeps_latest_status_without_losing_control_events() {
        let (sender, receiver) = event_channel();
        for index in 0..10_000 {
            sender.publish(Event::Snapshot(Box::new(Snapshot {
                selected: Some(index.to_string()), ..Default::default()
            })));
        }
        sender.publish(Event::Error("test control event".into()));
        assert!(matches!(receiver.try_recv(), Ok(Event::Snapshot(snapshot)) if snapshot.selected.as_deref() == Some("9999")));
        assert!(matches!(receiver.try_recv(), Ok(Event::Error(error)) if error == "test control event"));
        assert!(matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }

    #[test]
    fn older_snapshot_cannot_overwrite_newer_saved_selection() {
        let (sender, receiver) = event_channel();
        sender.publish(Event::Snapshot(Box::new(Snapshot {
            selected: Some("old-network".into()), ..Default::default()
        })));
        sender.publish(Event::Saved { id: "new-network".into(), started: true });
        sender.publish(Event::Snapshot(Box::new(Snapshot {
            selected: Some("new-network".into()), ..Default::default()
        })));
        assert!(matches!(receiver.try_recv(), Ok(Event::Snapshot(snapshot)) if snapshot.selected.as_deref() == Some("old-network")));
        assert!(matches!(receiver.try_recv(), Ok(Event::Saved { id, .. }) if id == "new-network"));
        assert!(matches!(receiver.try_recv(), Ok(Event::Snapshot(snapshot)) if snapshot.selected.as_deref() == Some("new-network")));
    }

    async fn lifecycle(tcp: bool) -> Result<()> {
        let instances = Arc::new(native_instance_manager_with_runtime(tokio::runtime::Handle::current()));
        let ring = Uuid::new_v4();
        let address = if tcp {
            let probe = std::net::TcpListener::bind("127.0.0.1:0")?;
            Some(probe.local_addr()?)
        } else { None };
        let listener: Listener = if let Some(address) = address {
            Box::new(runtime_rpc_listener(address))
        } else {
            instances.process_runtime().bind_ring_tunnel(ring)?
        };
        let server = ApiRpcServer::from_tunnel(listener, instances.clone()).with_rx_timeout(None).serve().await?;
        let tunnel = if let Some(address) = address {
            runtime_rpc_dialer(format!("tcp://{address}").parse()?).connect().await?
        } else {
            instances.process_runtime().connect_ring_tunnel(ring)?
        };
        let dir = std::env::temp_dir().join(format!("easytier-native-rpc-test-{}", Uuid::new_v4()));
        let repository = Arc::new(Repository::open(storage::FileBackend(dir.join("state.json")), ApplicationSnapshot {
            schema_version: 1, configs: vec![], desired_enabled: vec![],
            profile: serde_json::json!({"mode": if tcp { "remote" } else { "normal" }}),
            selected_network: None,
        })?);
        let host = Host(eframe::egui::Context::default());
        let client = ApplicationClient::<Host>::new(tunnel, Some(repository.clone()))?;
        let mut cfg = model::new_network();
        cfg.no_tun = Some(true);
        cfg.disable_upnp = Some(true);
        cfg.disable_ipv6 = Some(true);
        cfg.listener_urls.clear();
        cfg.bind_device = Some(false);
        let id = Uuid::parse_str(cfg.instance_id())?;
        client.save_configuration(&host, cfg.clone()).await?;
        let saved = client.handle_list_network_instance_ids(host.clone()).await
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        let saved: InstanceIds = serde_json::from_value(serde_json::to_value(saved)?)?;
        assert!(saved.running_inst_ids.is_empty());
        assert_eq!(saved.disabled_inst_ids.len(), 1);
        client.run_network(&host, cfg.clone(), PersistedConfigSource::User).await.map_err(anyhow::Error::msg)?;
        let metas = client.handle_get_network_metas(host.clone(), vec![id]).await
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        let metas: NetworkMetas = serde_json::from_value(serde_json::to_value(metas)?)?;
        assert_eq!(metas.metas[&id].network_name, "easytier");
        assert_eq!(repository.load_desired_enabled()?, [id.to_string()]);
        let info = client.handle_collect_network_info(host.clone(), Some(vec![id])).await
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        assert!(info.info.as_ref().is_some_and(|map| map.map.contains_key(&id.to_string())));
        client.stop_network(&host, id, false).await.map_err(anyhow::Error::msg)?;
        assert!(repository.load_desired_enabled()?.is_empty());
        assert_eq!(repository.load_or_import(&[])?.len(), 1);
        client.stop_network(&host, id, true).await.map_err(anyhow::Error::msg)?;
        assert!(repository.load_or_import(&[])?.is_empty());
        drop(client);
        drop(server);
        instances.retain_network_instances(&[]).await?;
        std::fs::remove_file(dir.join("state.json"))?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn local_ring_rpc_preserves_start_stop_delete_and_saved_intent() -> Result<()> { lifecycle(false).await }

    #[tokio::test(flavor = "multi_thread")]
    async fn remote_tcp_rpc_preserves_start_stop_delete_and_saved_intent() -> Result<()> { lifecycle(true).await }

    #[tokio::test(flavor = "multi_thread")]
    async fn native_dhcp_assigns_distinct_addresses_across_real_peer_connection() -> Result<()> {
        smoke_pair(true).await
    }
}
