use crate::model::UpdateInfo;
use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const GITHUB_RELEASES_API: &str = "https://api.github.com/repos/QAQSly/FlowProxy/releases/latest";

fn build_client(
    proxy_port: u16,
    use_proxy: bool,
    timeout_secs: u64,
) -> Result<reqwest::blocking::Client> {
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

    let asset = json["assets"].as_array().and_then(|items| {
        items
            .iter()
            .find(|a| a["name"] == "FlowProxy-windows-x64.exe")
    });
    let download_url = asset
        .and_then(|a| a["browser_download_url"].as_str())
        .filter(|url| url.starts_with("https://github.com/QAQSly/FlowProxy/releases/download/"))
        .map(str::to_owned);
    let digest = asset.and_then(|a| a["digest"].as_str()).map(str::to_owned);

    Ok(Some(UpdateInfo {
        latest_version: tag,
        download_url,
        digest,
        html_url,
        release_notes,
    }))
}

fn verify_release(data: &[u8], expected: &str) -> Result<()> {
    use ring::digest::{SHA256, digest};
    let hash = digest(&SHA256, data);
    let hex: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    anyhow::ensure!(
        data.starts_with(b"MZ") && expected.eq_ignore_ascii_case(&format!("sha256:{hex}")),
        "安装包 SHA-256 校验失败，已取消更新"
    );
    Ok(())
}

/// 保留旧 EXE；校验通过后才让主进程退出。同目录原子换名，安装或启动失败时恢复。
pub fn download_and_schedule_replace(
    download_url: &str,
    expected: &str,
    proxy_port: u16,
    use_proxy: bool,
) -> Result<()> {
    use std::io::Write;
    let client = build_client(proxy_port, use_proxy, 180)?;
    let bytes = client
        .get(download_url)
        .send()?
        .error_for_status()?
        .bytes()?;
    verify_release(&bytes, expected)?;

    let exe = std::env::current_exe()?;
    let mut staged = tempfile::Builder::new()
        .suffix(".exe")
        .tempfile_in(exe.parent().context("安装目录不可用")?)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    let staged = staged.into_temp_path();
    let previous = exe.with_extension("previous.exe");
    std::fs::rename(&exe, &previous).context("无法备份当前程序，请关闭其他实例后重试")?;
    let result = (|| -> Result<()> {
        staged.persist_noclobber(&exe).context("无法安装新版")?;
        std::process::Command::new(&exe)
            .arg("--updated")
            .spawn()
            .context("新版无法启动")?;
        Ok(())
    })();
    if let Err(err) = result {
        std::fs::rename(&previous, &exe).context("自动恢复失败，请手动启动同目录 .previous.exe")?;
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_modified_or_unverified_executable() {
        let data = b"MZexample";
        let good = "sha256:21f932e17c7404319b93d460a4d92c792d30472b409565af82792e041101b630";
        assert!(verify_release(data, good).is_ok());
        assert!(verify_release(b"MZother", good).is_err());
        assert!(verify_release(data, "").is_err());
    }

    #[test]
    fn test_semver_compare() {
        assert!(is_newer_version("v0.3.1", "0.3.0"));
        assert!(is_newer_version("v1.0.0", "0.3.0"));
        assert!(!is_newer_version("v0.3.0", "0.3.0"));
        assert!(!is_newer_version("v0.2.9", "0.3.0"));
    }
}
