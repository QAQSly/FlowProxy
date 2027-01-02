use crate::model::RunningProcess;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::PathBuf;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// 枚举当前系统中正在运行的用户态进程（按进程名去重并排序）
pub fn list_running_processes() -> Vec<RunningProcess> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );

    let mut unique: BTreeMap<String, RunningProcess> = BTreeMap::new();
    for (pid, proc_) in sys.processes() {
        let name = proc_.name().to_string_lossy().to_string();
        if name.is_empty() {
            continue;
        }
        let lower = name.to_lowercase();
        // 过滤掉明显的 Windows 底层系统进程，让列表更清爽
        if matches!(
            lower.as_str(),
            "system"
                | "registry"
                | "smss.exe"
                | "csrss.exe"
                | "wininit.exe"
                | "services.exe"
                | "lsass.exe"
                | "svchost.exe"
                | "fontdrvhost.exe"
                | "dwm.exe"
                | "conhost.exe"
                | "memory compression"
                | "idle"
        ) {
            continue;
        }

        let path = proc_
            .exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        unique.entry(lower).or_insert_with(|| RunningProcess {
            name,
            path,
            pid: pid.as_u32(),
        });
    }

    unique.into_values().collect()
}

/// 打开原生文件选择器，选择 .exe 程序
pub fn pick_executable_file() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("选择要排除的应用程序 (.exe)")
        .add_filter("可执行程序", &["exe"])
        .pick_file()
}

/// 打开原生文件夹选择器，排除整个目录下的所有应用
pub fn pick_directory() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("选择要排除的应用目录（如游戏目录）")
        .pick_folder()
}

/// 打开原生文件选择器，选择 mihomo 内核可执行文件
pub fn pick_mihomo_binary() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("选择 mihomo 内核文件 (mihomo.exe)")
        .add_filter("mihomo 内核", &["exe"])
        .pick_file()
}

#[cfg(windows)]
pub fn system_directory() -> anyhow::Result<std::path::PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut dir = vec![0; 32768];
    // SAFETY: size is the number of UTF-16 code units in the writable buffer.
    let len = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    anyhow::ensure!(len > 0 && len < dir.len(), "无法定位 Windows 系统目录");
    Ok(OsString::from_wide(&dir[..len]).into())
}

/// 检测当前进程是否拥有管理员权限（TUN 模式需要）
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    Command::new("net")
        .arg("session")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// 通知 Windows WinINet（Chrome / Edge / 系统应用）系统代理设置已变更，立即生效
#[cfg(windows)]
fn notify_wininet_proxy_changed() {
    #[link(name = "wininet")]
    unsafe extern "system" {
        fn InternetSetOptionW(
            h_internet: *mut std::ffi::c_void,
            dw_option: u32,
            lp_buffer: *mut std::ffi::c_void,
            dw_buffer_length: u32,
        ) -> i32;
    }
    const INTERNET_OPTION_REFRESH: u32 = 37;
    const INTERNET_OPTION_SETTINGS_CHANGED: u32 = 39;
    unsafe {
        InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null_mut(),
            0,
        );
        InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_REFRESH,
            std::ptr::null_mut(),
            0,
        );
    }
}

/// 开启或关闭 Windows 系统代理
#[cfg(windows)]
pub fn set_system_proxy(enable: bool, port: u16, bypass: &str) -> Result<()> {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
    )?;

    if enable {
        let server = format!("127.0.0.1:{}", port);
        key.set_value("ProxyEnable", &1u32)?;
        key.set_value("ProxyServer", &server)?;
        key.set_value("ProxyOverride", &bypass)?;
    } else {
        key.set_value("ProxyEnable", &0u32)?;
    }

    notify_wininet_proxy_changed();
    Ok(())
}

#[cfg(not(windows))]
pub fn set_system_proxy(_enable: bool, _port: u16, _bypass: &str) -> Result<()> {
    Ok(())
}

/// 开启或关闭 Windows 开机自启动
#[cfg(windows)]
pub fn set_auto_start(enable: bool) -> Result<()> {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")?;
    if enable {
        let exe = std::env::current_exe()?;
        let val = format!("\"{}\"", exe.to_string_lossy());
        key.set_value("FlowProxy", &val)?;
    } else {
        let _ = key.delete_value("FlowProxy");
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_auto_start(_enable: bool) -> Result<()> {
    Ok(())
}
