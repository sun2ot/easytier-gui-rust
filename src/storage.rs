use std::{fs, io::Write, path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use easytier_core::management::application_snapshot::{
    ApplicationSnapshot, SnapshotBackend, SnapshotRepository,
};
use serde::{Deserialize, Serialize};

pub type Repository = SnapshotRepository<FileBackend>;
static DATA_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_data_dir(path: PathBuf) -> Result<()> {
    DATA_OVERRIDE.set(path).map_err(|_| anyhow::anyhow!("Data directory was already set"))
}

#[derive(Clone)]
pub struct FileBackend(pub PathBuf);

impl SnapshotBackend for FileBackend {
    fn read(&self) -> Result<Option<String>> {
        match fs::read_to_string(&self.0) {
            Ok(raw) => Ok(Some(raw)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("Cannot read {}", self.0.display())),
        }
    }

    fn write(&self, payload: &str) -> Result<()> {
        atomic_write(&self.0, payload.as_bytes())
    }
}

pub fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = atomic_write_file::AtomicWriteFile::open(path)
        .with_context(|| format!("Cannot write {}", path.display()))?;
    file.write_all(bytes)?;
    file.commit()?;
    Ok(())
}

pub fn data_dir() -> PathBuf {
    if let Some(path) = DATA_OVERRIDE.get() { return path.clone(); }
    if let Some(path) = std::env::var_os("EASYTIER_NATIVE_DATA_DIR") {
        return path.into();
    }
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(path).join("EasyTierNative");
    }
    #[cfg(target_os = "macos")]
    if let Some(path) = std::env::var_os("HOME") {
        return PathBuf::from(path).join("Library/Application Support/EasyTierNative");
    }
    if let Some(path) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(path).join("easytier-native");
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config/easytier-native")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub mode: String,
    pub enable_rpc_port_listen: bool,
    pub rpc_listen_port: u16,
    pub remote_rpc_address: String,
    pub config_dir: String,
    pub rpc_portal: String,
    pub file_log_level: String,
    pub file_log_dir: String,
    pub config_server_url: String,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            mode: "normal".into(),
            enable_rpc_port_listen: false,
            rpc_listen_port: 15999,
            remote_rpc_address: "tcp://127.0.0.1:15999".into(),
            config_dir: data_dir().join("config.d").to_string_lossy().into(),
            rpc_portal: "127.0.0.1:15999".into(),
            file_log_level: "off".into(),
            file_log_dir: data_dir().join("logs").to_string_lossy().into(),
            config_server_url: String::new(),
        }
    }
}

impl Profile {
    pub fn validate(&self) -> Result<()> {
        match self.mode.as_str() {
            "normal" => anyhow::ensure!(
                !self.enable_rpc_port_listen || self.rpc_listen_port > 0,
                "RPC port must be between 1 and 65535"
            ),
            "remote" => {
                let url = url::Url::parse(&self.remote_rpc_address)?;
                anyhow::ensure!(
                    url.scheme() == "tcp" && url.host_str().is_some() && url.port().is_some(),
                    "Remote RPC address must be tcp://host:port"
                );
            }
            "service" => {
                anyhow::ensure!(!self.config_dir.trim().is_empty(), "Config directory is empty");
                anyhow::ensure!(!self.file_log_dir.trim().is_empty(), "Log directory is empty");
                self.rpc_portal.parse::<std::net::SocketAddr>()
                    .context("Invalid service RPC address")?;
            }
            other => anyhow::bail!("Unsupported backend mode: {other}"),
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub language: String,
    pub profile: Profile,
    pub selected: Option<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: "cn".into(),
            profile: Profile::default(),
            selected: None,
        }
    }
}

impl Preferences {
    pub fn load() -> Result<Self> {
        let path = data_dir().join("preferences.json");
        match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).context("Invalid preferences.json"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("Cannot read {}", path.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        atomic_write(&data_dir().join("preferences.json"), &serde_json::to_vec_pretty(self)?)
    }
}

pub fn open_repository(profile: &Profile) -> Result<Arc<Repository>> {
    use std::hash::{Hash, Hasher};
    let scope = match profile.mode.as_str() {
        "normal" => "local".into(),
        "service" => "service".into(),
        "remote" => {
            let mut hash = std::hash::DefaultHasher::new();
            profile.remote_rpc_address.hash(&mut hash);
            format!("remote-{:016x}", hash.finish())
        }
        other => anyhow::bail!("Unsupported backend mode: {other}"),
    };
    Ok(Arc::new(Repository::open(
        FileBackend(data_dir().join(format!("networks-{scope}.json"))),
        ApplicationSnapshot {
            schema_version: 1,
            configs: vec![],
            desired_enabled: vec![],
            profile: serde_json::to_value(profile)?,
            selected_network: None,
        },
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use easytier_core::management::application_client::{ConfigRepository, PersistedConfigSource, StoredConfig};

    #[test]
    fn atomic_repository_keeps_config_and_enabled_intent_on_reopen() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("easytier-native-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("state.json");
        let snapshot = ApplicationSnapshot {
            schema_version: 1, configs: vec![], desired_enabled: vec![],
            profile: serde_json::json!({"mode": "normal"}), selected_network: None,
        };
        let id = uuid::Uuid::new_v4().to_string();
        let repo = Repository::open(FileBackend(path.clone()), snapshot.clone())?;
        let cfg = easytier::common::config::NetworkConfig {
            instance_id: Some(id.clone()), network_name: Some("round-trip".into()),
            network_secret: Some("test-secret".into()), ..Default::default()
        };
        repo.save_configs(&[StoredConfig { config: cfg, source: PersistedConfigSource::User }])?;
        repo.save_enabled(std::slice::from_ref(&id))?;
        let reopened = Repository::open(FileBackend(path.clone()), snapshot)?;
        assert_eq!(reopened.load_desired_enabled()?, [id]);
        assert_eq!(reopened.snapshot()?.configs[0].config.network_secret.as_deref(), Some("test-secret"));
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn invalid_mode_and_corrupt_storage_are_errors() {
        let profile = Profile { mode: "unknown".into(), ..Default::default() };
        assert!(profile.validate().is_err());
        let dir = std::env::temp_dir().join(format!("easytier-native-corrupt-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        fs::write(&path, b"{invalid").unwrap();
        let result = Repository::open(FileBackend(path.clone()), ApplicationSnapshot {
            schema_version: 1, configs: vec![], desired_enabled: vec![],
            profile: serde_json::json!({"mode": "normal"}), selected_network: None,
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{invalid");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
        let profile = Profile { mode: "remote".into(), remote_rpc_address: "https://example.org".into(), ..Default::default() };
        assert!(profile.validate().is_err());
    }
}
