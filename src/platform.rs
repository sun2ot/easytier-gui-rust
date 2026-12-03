use std::path::Path;

use anyhow::{Context, Result};
pub use crate::tray::{Tray, apply_action as apply_tray_action, handle_close_request};

pub fn is_elevated() -> Result<bool> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };
        let mut token = std::ptr::null_mut();
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(std::io::Error::last_os_error()).context("Cannot inspect administrator privileges");
            }
            let mut elevation: TOKEN_ELEVATION = std::mem::zeroed();
            let mut returned = 0;
            let result = GetTokenInformation(
                token, TokenElevation, &mut elevation as *mut _ as *mut _,
                std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut returned,
            );
            let error = if result == 0 { Some(std::io::Error::last_os_error()) } else { None };
            CloseHandle(token);
            if let Some(error) = error { return Err(error).context("Cannot inspect administrator privileges"); }
            Ok(elevation.TokenIsElevated != 0)
        }
    }
    #[cfg(not(windows))]
    { Ok(true) }
}

pub fn ensure_tun_privileges(config: &easytier::common::config::NetworkConfig) -> Result<()> {
    #[cfg(windows)]
    anyhow::ensure!(
        config.no_tun == Some(true) || is_elevated()?,
        "需要管理员权限才能创建 TUN 虚拟网卡并配置 IP。请完全退出程序后，以管理员身份重新运行。/ Administrator privileges are required for the TUN adapter."
    );
    #[cfg(not(windows))]
    let _ = config;
    Ok(())
}

#[cfg(windows)]
pub fn relaunch_elevated(args: &[String]) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{
        Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    };
    let executable = std::env::current_exe()?;
    let executable = executable.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    let parameters = args.iter().map(|arg| quote_windows_arg(arg)).collect::<Vec<_>>().join(" ");
    let parameters = parameters.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    let verb = "runas\0".encode_utf16().collect::<Vec<_>>();
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = executable.as_ptr();
    info.lpParameters = parameters.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(std::io::Error::last_os_error()).context(
            "未获得管理员权限，无法创建 VPN 虚拟网卡。/ Administrator authorization was not granted"
        );
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn quote_windows_arg(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for character in value.chars() {
        match character {
            '\\' => slashes += 1,
            '"' => {
                result.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                result.push('"');
                slashes = 0;
            }
            _ => {
                result.extend(std::iter::repeat_n('\\', slashes));
                slashes = 0;
                result.push(character);
            }
        }
    }
    result.extend(std::iter::repeat_n('\\', slashes * 2));
    result.push('"');
    result
}

pub fn open_path(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(windows)]
    let program = "explorer.exe";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program).arg(path).spawn().context("Cannot open directory")?;
    Ok(())
}

#[cfg(windows)]
pub struct SingleInstance(windows_sys::Win32::Foundation::HANDLE);
#[cfg(not(windows))]
pub struct SingleInstance;

impl SingleInstance {
    pub fn acquire() -> Result<Option<Self>> {
        #[cfg(windows)]
        {
            use std::hash::{Hash, Hasher};
            use windows_sys::Win32::{
                Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
                System::Threading::CreateMutexW,
                UI::WindowsAndMessaging::{FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow},
            };
            let mut hash = std::hash::DefaultHasher::new();
            crate::storage::data_dir().hash(&mut hash);
            let name: Vec<u16> = format!("Local\\EasyTierNative-{:016x}\0", hash.finish()).encode_utf16().collect();
            let title: Vec<u16> = crate::WINDOW_TITLE.encode_utf16().chain(Some(0)).collect();
            // The mutex has process lifetime; it separates explicitly isolated data directories.
            unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
                anyhow::ensure!(!handle.is_null(), "Cannot create application mutex");
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    CloseHandle(handle);
                    let window = FindWindowW(std::ptr::null(), title.as_ptr());
                    if !window.is_null() {
                        ShowWindow(window, SW_RESTORE);
                        SetForegroundWindow(window);
                    }
                    return Ok(None);
                }
                Ok(Some(Self(handle)))
            }
        }
        #[cfg(not(windows))]
        { Ok(Some(Self)) }
    }
}

#[cfg(windows)]
impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevated_relaunch_preserves_spaces_quotes_and_trailing_slashes() {
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(quote_windows_arg("D:\\VPN Test\\"), "\"D:\\VPN Test\\\\\"");
        assert_eq!(quote_windows_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote_windows_arg("--data-dir"), "\"--data-dir\"");
    }

    #[cfg(windows)]
    #[test]
    fn tun_guard_rejects_unelevated_windows_but_allows_explicit_no_tun() {
        let mut config = crate::model::new_network();
        if !is_elevated().unwrap() {
            assert!(ensure_tun_privileges(&config).is_err());
        }
        config.no_tun = Some(true);
        ensure_tun_privileges(&config).unwrap();
    }
}
