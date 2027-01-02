//! Microsoft Store only. Reading loopback permission never requests elevation.
#[cfg(windows)]
pub use windows::{enabled, set_enabled};

#[cfg(not(windows))]
pub fn enabled() -> anyhow::Result<bool> {
    anyhow::bail!("商店回环诊断仅适用于 Windows")
}

#[cfg(not(windows))]
pub fn set_enabled(_: bool) -> anyhow::Result<()> {
    anyhow::bail!("商店回环设置仅适用于 Windows")
}

#[cfg(windows)]
mod windows {
    use crate::platform::system_directory;
    use anyhow::{Result, bail, ensure};
    use std::{io, mem, os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0},
        NetworkManagement::WindowsFirewall::NetworkIsolationGetAppContainerConfig,
        Security::{EqualSid, FreeSid, Isolation::DeriveAppContainerSidFromAppContainerName},
        System::{
            Memory::{GetProcessHeap, HeapFree},
            Threading::{GetExitCodeProcess, WaitForSingleObject},
        },
        UI::{
            Shell::{
                SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
                ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    };

    const STORE: &str = "Microsoft.WindowsStore_8wekyb3d8bbwe";

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }

    pub fn enabled() -> Result<bool> {
        let mut store = ptr::null_mut();
        let mut count = 0;
        let mut entries = ptr::null_mut();
        // SAFETY: These calls return owned buffers. The derived SID requires FreeSid.
        // NetworkIsolationGetAppContainerConfig allocates each entry's SID and the
        // array separately on the process heap. Do not stop freeing after a match.
        unsafe {
            let hr = DeriveAppContainerSidFromAppContainerName(wide(STORE).as_ptr(), &mut store);
            ensure!(hr == 0 && !store.is_null(), "无法识别商店 SID（{hr:#x}）");
            let code = NetworkIsolationGetAppContainerConfig(&mut count, &mut entries);
            let mut found = false;
            if code == 0 && !entries.is_null() {
                let heap = GetProcessHeap();
                for i in 0..count {
                    let sid = (*entries.add(i as usize)).Sid;
                    found |= EqualSid(sid, store) != 0;
                    HeapFree(heap, 0, sid);
                }
                HeapFree(heap, 0, entries.cast());
            }
            FreeSid(store);
            ensure!(code == 0, "无法读取回环豁免列表（Windows 错误 {code}）");
            ensure!(count == 0 || !entries.is_null(), "回环豁免列表无效");
            Ok(found)
        }
    }

    fn arguments(enable: bool) -> String {
        let action = if enable { "-a" } else { "-d" };
        format!("LoopbackExempt {action} -n={STORE}")
    }

    pub fn set_enabled(enable: bool) -> Result<()> {
        if enabled()? == enable {
            return Ok(());
        }
        // Elevate only the system utility. Neither PATH nor a shell interprets the arguments.
        let mut directory: Vec<u16> = system_directory()?.as_os_str().encode_wide().collect();
        let mut file = directory.clone();
        file.extend(wide(r"\CheckNetIsolation.exe"));
        directory.push(0);
        let args = wide(&arguments(enable));
        // SAFETY: Unused fields are nullable. All strings outlive ShellExecuteExW.
        // SEE_MASK_NOCLOSEPROCESS transfers ownership of hProcess to us.
        unsafe {
            let mut info = SHELLEXECUTEINFOW {
                cbSize: mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                lpVerb: windows_sys::w!("runas"),
                lpFile: file.as_ptr(),
                lpDirectory: directory.as_ptr(),
                lpParameters: args.as_ptr(),
                nShow: SW_HIDE,
                ..mem::zeroed()
            };
            if ShellExecuteExW(&mut info) == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                    bail!("已取消管理员授权，未修改商店回环豁免");
                }
                bail!("无法运行 CheckNetIsolation（{error}）");
            }
            let process = info.hProcess;
            ensure!(!process.is_null(), "无法获取商店回环设置进程，请重新检查");
            let mut code = 0;
            let finished = WaitForSingleObject(process, 30_000) == WAIT_OBJECT_0
                && GetExitCodeProcess(process, &mut code) != 0;
            CloseHandle(process);
            ensure!(finished, "未能确认回环操作结果，请稍后重新检查");
            ensure!(code == 0, "CheckNetIsolation 执行失败（退出码 {code}）");
        }
        ensure!(enabled()? == enable, "商店回环豁免未生效，请检查系统策略");
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn changes_only_the_store_package() {
            assert_eq!(
                arguments(true),
                "LoopbackExempt -a -n=Microsoft.WindowsStore_8wekyb3d8bbwe"
            );
            assert_eq!(
                arguments(false),
                "LoopbackExempt -d -n=Microsoft.WindowsStore_8wekyb3d8bbwe"
            );
        }

        #[test]
        #[ignore = "requires live Windows network isolation services"]
        fn read_only_status_matches_windows_utility() -> Result<()> {
            use std::process::Command;
            let dir = system_directory()?;
            let output = Command::new(dir.join("CheckNetIsolation.exe"))
                .args(["LoopbackExempt", "-s"])
                .output()?;
            assert!(output.status.success());
            let sid = "S-1-15-2-1609473798-1231923017-684268153-4268514328-882773646-2760585773-1760938157";
            let list = String::from_utf8_lossy(&output.stdout).replace('\0', "");
            assert_eq!(enabled()?, list.contains(sid));
            Ok(())
        }
    }
}
