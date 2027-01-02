//! Diagnostics intentionally omit subscription URLs, usernames and raw core logs.
use crate::{config, model::AppSettings};
use anyhow::{Result, ensure};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::process::Command;
use std::time::Duration;

#[derive(Clone, serde::Serialize)]
pub struct Finding {
    pub label: &'static str,
    pub detail: String,
    pub ok: bool,
}

#[derive(Default)]
pub struct Diagnostics {
    pub checks: Vec<Finding>,
    pub running: bool,
    pub confirm: bool,
    pub changes: Vec<Change>,
    pub undo: Vec<Change>,
}

#[derive(Clone)]
pub struct Change {
    key: &'static str,
    from: String,
    to: String,
}

fn git() -> Command {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

fn git_setting(key: &str) -> Result<Option<String>> {
    let out = git()
        .args(["config", "--global", "--get-all", key])
        .output()?;
    if out.status.code() == Some(1) {
        return Ok(None);
    }
    ensure!(out.status.success(), "读取 Git 配置失败");
    let text = String::from_utf8(out.stdout)?;
    ensure!(text.lines().count() == 1, "存在多个配置值，请手动检查");
    Ok(Some(text.trim().into()))
}

fn local_port(url: &str) -> Option<u16> {
    let addr = url.strip_prefix("http://")?.trim_end_matches('/');
    let (host, port) = addr.split_once(':')?;
    matches!(host, "localhost" | "127.0.0.1").then(|| port.parse().ok())?
}

fn listening(port: u16) -> bool {
    TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(350)).is_ok()
}

fn controller_port(controller: u16) -> Option<u64> {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .and_then(|c| {
            c.get(format!("http://127.0.0.1:{controller}/configs"))
                .send()?
                .error_for_status()?
                .json::<serde_json::Value>()
        })
        .ok()
        .and_then(|v| v["mixed-port"].as_u64())
}

pub fn proxy_ready(mixed: u16, controller: u16) -> bool {
    controller_port(controller) == Some(u64::from(mixed)) && listening(mixed)
}

pub fn apply(changes: &[Change], expected: Option<(u16, u16)>) -> Result<Vec<Change>> {
    if let Some((mixed, controller)) = expected {
        ensure!(
            proxy_ready(mixed, controller)
                && changes.iter().all(|c| local_port(&c.to) == Some(mixed)
                    && local_port(&c.from).is_some_and(|old| !listening(old))),
            "端口状态已变更，请重新检查"
        );
    }
    let mut undo: Vec<Change> = vec![];
    for change in changes {
        ensure!(
            git_setting(change.key)?.as_ref() == Some(&change.from),
            "Git 设置已变化，请重新检测"
        );
    }
    for change in changes {
        let set = git()
            .args(["config", "--global", change.key, &change.to])
            .status();
        if !set.is_ok_and(|s| s.success()) {
            for prev in &undo {
                let _ = git()
                    .args(["config", "--global", prev.key, &prev.to])
                    .status();
            }
            anyhow::bail!("Git 写入失败，请检查全局配置");
        }
        undo.push(Change {
            key: change.key,
            from: change.to.clone(),
            to: change.from.clone(),
        });
    }
    Ok(undo)
}

#[cfg(windows)]
fn system_proxy() -> Option<String> {
    use winreg::{RegKey, enums::*};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    if key.get_value::<u32, _>("ProxyEnable").unwrap_or(0) == 0 {
        Some(String::new())
    } else {
        key.get_value("ProxyServer").ok()
    }
}

#[cfg(not(windows))]
fn system_proxy() -> Option<String> {
    None
}

pub fn inspect(settings: &AppSettings) -> (Vec<Finding>, Vec<Change>) {
    let mut rows = vec![];
    let mut changes = vec![];
    let mut add = |label, ok, detail| rows.push(Finding { label, detail, ok });
    let port = settings.mixed_port;
    let open = listening(port);
    let controller = settings.controller_port;
    let actual = controller_port(controller);
    let ready = actual == Some(u64::from(port)) && open;
    add(
        "控制 API",
        actual.is_some(),
        match actual {
            Some(_) => format!("127.0.0.1:{controller} · 内核响应正常"),
            None if listening(controller) => format!("{controller} 已占用或控制接口需要认证"),
            None => format!("{controller} 无响应，请先在仪表盘启动服务"),
        },
    );
    add(
        "混合代理",
        ready,
        match actual {
            Some(p) if p != u64::from(port) => format!("运行中为 {p}，已保存 {port}，请重启服务"),
            _ if ready => format!("127.0.0.1:{port} 正在监听"),
            _ if TcpListener::bind(("127.0.0.1", port)).is_err() => {
                format!("{port} 已占用，请检查其他代理程序")
            }
            _ => format!("{port} 尚未启动，端口可用"),
        },
    );
    let expected = format!("127.0.0.1:{port}");
    if let Some(server) = system_proxy() {
        let ok = if settings.system_proxy {
            server == expected && ready
        } else {
            server.is_empty()
        };
        let detail = if server.is_empty() {
            "系统代理已关闭".into()
        } else if server == expected {
            format!("指向 {expected}")
        } else {
            format!("系统代理与 {expected} 不同，请在仪表盘核对")
        };
        add("系统代理", ok, detail);
        if server == expected {
            match crate::store_access::enabled() {
                Ok(true) => add("微软商店", true, "已允许商店访问本机代理".into()),
                Ok(false) => add(
                    "微软商店",
                    true,
                    "保持默认隔离。若首页加载失败，请查看「微软商店」".into(),
                ),
                Err(_) => add(
                    "微软商店",
                    false,
                    "无法读取回环状态，请查看「微软商店」".into(),
                ),
            }
        }
    }
    match crate::dev_git::read(crate::dev_git::Scope::GitHub) {
        crate::dev_git::State::Local(p) => add(
            "GitHub HTTPS",
            p == port && ready,
            if p == port {
                format!("GitHub 专用端口 {p}，优先于全局设置")
            } else {
                format!("GitHub 专用端口 {p}，可在「开发工具」中更新至 {port}")
            },
        ),
        crate::dev_git::State::Custom => add(
            "GitHub HTTPS",
            true,
            "已有自定义配置，请单独检查".into(),
        ),
        _ => (),
    }
    for key in ["http.proxy", "https.proxy"] {
        let (ok, detail) = match git_setting(key) {
            Ok(Some(s)) => match local_port(&s) {
                Some(p) if p != port => {
                    let can_fix = ready && !listening(p);
                    if can_fix {
                        changes.push(Change {
                            key,
                            from: s,
                            to: format!("http://{expected}"),
                        });
                    }
                    (
                        false,
                        format!(
                            "Git 全局端口 {p} 与 {port} 不同{}",
                            if can_fix { "，旧端口无响应" } else { "" }
                        ),
                    )
                }
                Some(p) => (ready, format!("Git 全局端口 {p}")),
                None => (true, "使用自定义代理，未纳入自动调整".into()),
            },
            Ok(None) => (true, "未单独设置".into()),
            Err(_) => (false, "未找到 Git 或无法读取单一全局值".into()),
        };
        add(key, ok, detail);
    }
    let dns = ("github.com", 443)
        .to_socket_addrs()
        .is_ok_and(|mut a| a.next().is_some());
    add(
        "系统 DNS",
        dns,
        if dns {
            "github.com 解析成功"
        } else {
            "无法解析 github.com，请检查 DNS 设置"
        }
        .into(),
    );
    let check = config::validate_settings(settings);
    let db = config::app_data_dir().join("Country.mmdb");
    if let Ok(meta) = db.metadata() {
        add(
            "GeoIP",
            meta.len() > 0,
            format!(
                "Country.mmdb · {}，可用性由内核检查",
                crate::model::format_bytes(meta.len())
            ),
        );
    } else {
        add(
            "GeoIP",
            false,
            "尚未找到 Country.mmdb，发布版启动时会尝试补齐".into(),
        );
    }
    add(
        "当前配置",
        check.is_ok(),
        match check {
            Ok(()) => "Mihomo 配置预检通过".into(),
            Err(e) => e.to_string(),
        },
    );
    if settings.tun_enabled {
        let elevated = crate::platform::is_elevated();
        add(
            "TUN 权限",
            elevated,
            if elevated {
                "管理员权限可用"
            } else {
                "请以管理员身份重新启动客户端"
            }
            .into(),
        );
    }
    (rows, changes)
}

pub fn http_status(code: u16) -> String {
    match code {
        401 | 407 => "需认证".into(),
        403 => "访问受限".into(),
        404 => "未找到".into(),
        429 => "限流".into(),
        _ => format!("HTTP {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn git_repair_only_for_plain_local_http() {
        assert_eq!(local_port("http://localhost:7993/"), Some(7993));
        for value in [
            "http://remote:7890",
            "socks5://127.0.0.1:1080",
            "http://user@localhost:80",
            "http://127.0.0.1:80/path",
        ] {
            assert_eq!(local_port(value), None);
        }
    }
    #[test]
    fn http_errors_are_distinct() {
        assert_eq!(http_status(403), "访问受限");
        assert_eq!(http_status(429), "限流");
        assert_eq!(http_status(502), "HTTP 502");
    }
}
