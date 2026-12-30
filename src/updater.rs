use crate::model::UpdateInfo;
use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const GITHUB_RELEASES_API: &str = "https://api.github.com/repos/QAQSly/FlowProxy/releases/latest";

fn build_client(proxy_port: u16, use_proxy: bool, timeout_secs: u64) -> Result<reqwest::blocking::Client> {
    let mut builder = reqwest::blocking::Client::builder()
        .user_agent(format!("FlowProxy/{}", CURRENT_VERSION))
        .timeout(Duration::from_secs(timeout_secs));
    if use_proxy {
        if let Ok(p) = reqwest::Proxy::all(format!("http://127.0.0.1:{}", proxy_port)) {
            builder = builder.proxy(p);
        }
    }
    Ok(builder.build()?)
}

fn parse_semver(ver: &str) -> (u32, u32, u32) {
    let clean = ver.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split('.').map(|s| s.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    parse_semver(latest) > parse_semver(current)
}

/// 检查 GitHub Releases 最新版本；若有新版本返回 Some(UpdateInfo)
pub fn check_for_updates(proxy_port: u16, use_proxy: bool) -> Result<Option<UpdateInfo>> {
    let client = build_client(proxy_port, use_proxy, 10)?;
    let resp = client
        .get(GITHUB_RELEASES_API)
        .send()
        .with_context(|| "连接 GitHub Releases 失败（请检查网络或开启代理）")?;

    if !resp.status().is_success() {
        return Err(anyhow!("GitHub API 返回状态码: {}", resp.status()));
    }

    let json: Value = resp.json()?;
    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if tag.is_empty() || !is_newer_version(&tag, CURRENT_VERSION) {
        return Ok(None);
    }

    let html_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/QAQSly/FlowProxy/releases")
        .to_string();
    let release_notes = json
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .lines()
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");

    let download_url = json
        .get("assets")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().find(|a| {
                a.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| n.ends_with(".exe"))
            })
        })
        .and_then(|a| a.get("browser_download_url"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    Ok(Some(UpdateInfo {
        latest_version: tag,
        download_url,
        html_url,
        release_notes,
    }))
}

/// 下载新版 EXE 并启动后台替换脚本，调用方随后应安全停止内核并退出当前进程
pub fn download_and_schedule_replace(
    download_url: &str,
    proxy_port: u16,
    use_proxy: bool,
) -> Result<()> {
    let client = build_client(proxy_port, use_proxy, 180)?;
    let bytes = client
        .get(download_url)
        .send()
        .with_context(|| "下载更新包失败")?
        .bytes()?;

    let current_exe = std::env::current_exe()?;
    let new_exe = current_exe.with_extension("update.exe");
    std::fs::write(&new_exe, &bytes).with_context(|| "写入临时更新文件失败")?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let script_path = std::env::temp_dir().join("flowproxy_self_update.cmd");
        let pid = std::process::id();
        let script = format!(
            "@echo off\r\n\
             :wait\r\n\
             tasklist /FI \"PID eq {pid}\" 2>NUL | find /I \"{pid}\" >NUL\r\n\
             if not errorlevel 1 (\r\n\
               timeout /t 1 /nobreak >NUL\r\n\
               goto wait\r\n\
             )\r\n\
             move /y \"{new_exe}\" \"{cur_exe}\" >NUL\r\n\
             start \"\" \"{cur_exe}\"\r\n\
             del \"%~f0\"\r\n",
            pid = pid,
            new_exe = new_exe.display(),
            cur_exe = current_exe.display(),
        );
        std::fs::write(&script_path, script)?;
        std::process::Command::new("cmd")
            .args(["/C", &script_path.to_string_lossy()])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_compare() {
        assert!(is_newer_version("v0.3.1", "0.3.0"));
        assert!(is_newer_version("v1.0.0", "0.3.0"));
        assert!(!is_newer_version("v0.3.0", "0.3.0"));
        assert!(!is_newer_version("v0.2.9", "0.3.0"));
    }
}
