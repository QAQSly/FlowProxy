use crate::model::{AppSettings, ExclusionMode, ProfileItem};
use anyhow::{Context, Result, anyhow};
use chrono::Local;
use serde_yaml::{Mapping, Value};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use uuid::Uuid;

/// 获取 FlowProxy 本地数据目录 (%APPDATA%/FlowProxy)
pub fn app_data_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("FlowProxy");
    let _ = fs::create_dir_all(&dir);
    let _ = fs::create_dir_all(dir.join("profiles"));
    let _ = fs::create_dir_all(dir.join("core"));
    dir
}

pub fn settings_path() -> PathBuf {
    app_data_dir().join("settings.json")
}

pub fn runtime_config_path() -> PathBuf {
    app_data_dir().join("runtime_config.yaml")
}

pub fn load_settings() -> AppSettings {
    let path = settings_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
            return parsed;
        }
    }
    AppSettings::default()
}

pub fn save_settings(settings: &AppSettings) -> Result<()> {
    let path = settings_path();
    let json = serde_json::to_string_pretty(settings)?;
    atomic_write(&path, json.as_bytes())?;
    Ok(())
}

pub const DEFAULT_USER_AGENT: &str = "clash-verge/v2.0.0 mihomo/1.19";

fn build_sub_client(user_agent: &str, verify_tls: bool) -> Result<reqwest::blocking::Client> {
    let ua = if user_agent.trim().is_empty() {
        DEFAULT_USER_AGENT
    } else {
        user_agent.trim()
    };
    Ok(reqwest::blocking::Client::builder()
        .user_agent(ua)
        .danger_accept_invalid_certs(!verify_tls)
        .timeout(std::time::Duration::from_secs(20))
        .build()?)
}

/// 解析机场订阅响应头 `subscription-userinfo: upload=123; download=456; total=789; expire=1735689600`
fn parse_subscription_userinfo(header_val: Option<&str>) -> (Option<u64>, Option<u64>, Option<i64>) {
    let Some(raw) = header_val else {
        return (None, None, None);
    };
    let mut upload: u64 = 0;
    let mut download: u64 = 0;
    let mut has_usage = false;
    let mut total: Option<u64> = None;
    let mut expire: Option<i64> = None;

    for part in raw.split(';') {
        let mut kv = part.trim().splitn(2, '=');
        let k = kv.next().unwrap_or("").trim().to_lowercase();
        let v = kv.next().unwrap_or("").trim();
        match k.as_str() {
            "upload" => {
                if let Ok(n) = v.parse::<u64>() {
                    upload = n;
                    has_usage = true;
                }
            }
            "download" => {
                if let Ok(n) = v.parse::<u64>() {
                    download = n;
                    has_usage = true;
                }
            }
            "total" => {
                if let Ok(n) = v.parse::<u64>() {
                    total = Some(n);
                }
            }
            "expire" => {
                if let Ok(n) = v.parse::<i64>() {
                    if n > 0 {
                        expire = Some(n);
                    }
                }
            }
            _ => {}
        }
    }

    (
        has_usage.then_some(upload.saturating_add(download)),
        total,
        expire,
    )
}

/// 从订阅链接拉取 Clash / mihomo YAML 配置并保存到本地 profiles 目录
pub fn download_subscription(
    name: &str,
    url: &str,
    settings: &AppSettings,
) -> Result<ProfileItem> {
    let url = url.trim();
    if url.is_empty() {
        return Err(anyhow!("订阅链接不能为空"));
    }

    let client = build_sub_client(&settings.user_agent, settings.verify_tls)?;

    let resp = client
        .get(url)
        .send()
        .map_err(|e| e.without_url()).context("拉取订阅失败")?;

    if !resp.status().is_success() {
        return Err(anyhow!("订阅服务器返回状态码: {}", resp.status()));
    }

    let userinfo_hdr = resp
        .headers()
        .get("subscription-userinfo")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let (used_bytes, total_bytes, expire_timestamp) =
        parse_subscription_userinfo(userinfo_hdr.as_deref());

    let body = resp.text()?;
    let yaml: Value = serde_yaml::from_str(&body)
        .with_context(|| "订阅内容不是有效的 Clash YAML 格式（请确认机场提供的是 Clash 订阅链接）")?;

    let node_count = yaml
        .get("proxies")
        .and_then(|v| v.as_sequence())
        .map(|s| s.len())
        .unwrap_or(0);

    let id = Uuid::new_v4().to_string();
    let profile_path = app_data_dir().join("profiles").join(format!("{}.yaml", id));
    validate_profile(&body, settings)?;
    atomic_write(&profile_path, body.as_bytes())?;

    let now = Local::now();
    let display_name = if name.trim().is_empty() {
        format!("订阅 {}", now.format("%m-%d %H:%M"))
    } else {
        name.trim().to_string()
    };

    Ok(ProfileItem {
        id,
        name: display_name,
        url: url.to_string(),
        file_path: profile_path.to_string_lossy().to_string(),
        updated_at: now.format("%Y-%m-%d %H:%M:%S").to_string(),
        node_count,
        used_bytes,
        total_bytes,
        expire_timestamp,
        updated_timestamp: now.timestamp(),
        auto_update_hours: 24,
    })
}

/// 更新已有订阅
pub fn refresh_subscription(
    profile: &ProfileItem,
    settings: &AppSettings,
) -> Result<ProfileItem> {
    let client = build_sub_client(&settings.user_agent, settings.verify_tls)?;

    let resp = client.get(&profile.url).send().map_err(|e| e.without_url())?;
    if !resp.status().is_success() {
        return Err(anyhow!("更新失败，状态码: {}", resp.status()));
    }
    let userinfo_hdr = resp
        .headers()
        .get("subscription-userinfo")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let (used_bytes, total_bytes, expire_timestamp) =
        parse_subscription_userinfo(userinfo_hdr.as_deref());

    let body = resp.text()?;
    let yaml: Value = serde_yaml::from_str(&body)
        .with_context(|| "更新后的内容不是有效的 Clash YAML")?;

    let node_count = yaml
        .get("proxies")
        .and_then(|v| v.as_sequence())
        .map(|s| s.len())
        .unwrap_or(0);

    commit_profile(Path::new(&profile.file_path), &body, |s| validate_profile(s, settings))?;

    let now = Local::now();
    let mut updated = profile.clone();
    updated.updated_at = now.format("%Y-%m-%d %H:%M:%S").to_string();
    updated.updated_timestamp = now.timestamp();
    updated.node_count = node_count;
    if used_bytes.is_some() {
        updated.used_bytes = used_bytes;
    }
    if total_bytes.is_some() {
        updated.total_bytes = total_bytes;
    }
    if expire_timestamp.is_some() {
        updated.expire_timestamp = expire_timestamp;
    }
    Ok(updated)
}

/// 将当前激活的订阅 YAML 与 FlowProxy 的核心设置（端口、模式、TUN、应用排除规则）合并，
/// 输出可供 mihomo 直接加载的 runtime_config.yaml。
fn active_yaml(settings: &AppSettings) -> Result<Value> {
    let base_yaml = if let Some(active_id) = &settings.active_profile_id {
        if let Some(profile) = settings.profiles.iter().find(|p| &p.id == active_id) {
            let content = fs::read_to_string(&profile.file_path)
                .with_context(|| format!("无法读取订阅文件: {}", profile.file_path))?;
            serde_yaml::from_str::<Value>(&content).context("订阅无效，请恢复上一版")?
        } else {
            default_minimal_yaml()
        }
    } else {
        default_minimal_yaml()
    };

    Ok(base_yaml)
}

fn render_runtime(settings: &AppSettings, base_yaml: Value) -> Result<String> {
    let mut root = match base_yaml {
        Value::Mapping(map) => map,
        _ => return Err(anyhow!("订阅必须包含 YAML 配置对象")),
    };

    // 1. 清理原订阅可能自带的旧端口与 secret，避免与 FlClash 抢 7890/7891 或导致控制 API 401
    for key in ["port", "socks-port", "redir-port", "tproxy-port"] {
        root.remove(&Value::String(key.into()));
    }
    root.insert(Value::String("secret".into()), Value::String(String::new()));

    // 2. 注入基础运行参数
    root.insert(
        Value::String("mixed-port".into()),
        Value::Number((settings.mixed_port as u64).into()),
    );
    root.insert(
        Value::String("allow-lan".into()),
        Value::Bool(settings.allow_lan),
    );
    root.insert(Value::String("ipv6".into()), Value::Bool(settings.ipv6));
    root.insert(
        Value::String("mode".into()),
        Value::String(settings.proxy_mode.as_mihomo_str().into()),
    );
    let log_lvl = if settings.log_level.trim().is_empty() {
        "info"
    } else {
        settings.log_level.trim()
    };
    root.insert(
        Value::String("log-level".into()),
        Value::String(log_lvl.into()),
    );
    root.insert(
        Value::String("external-controller".into()),
        Value::String(format!("127.0.0.1:{}", settings.controller_port)),
    );
    // 关键：必须开启 strict，mihomo 才能在系统代理和 TUN 模式下精确识别进程名与路径
    root.insert(
        Value::String("find-process-mode".into()),
        Value::String("strict".into()),
    );

    // 2. 注入 TUN 配置
    let mut tun_map = Mapping::new();
    tun_map.insert(Value::String("enable".into()), Value::Bool(settings.tun_enabled));
    tun_map.insert(Value::String("stack".into()), Value::String("mixed".into()));
    tun_map.insert(Value::String("auto-route".into()), Value::Bool(true));
    tun_map.insert(Value::String("auto-detect-interface".into()), Value::Bool(true));
    tun_map.insert(
        Value::String("dns-hijack".into()),
        Value::Sequence(vec![
            Value::String("any:53".into()),
            Value::String("tcp://any:53".into()),
        ]),
    );
    root.insert(Value::String("tun".into()), Value::Mapping(tun_map));

    // 如果开启 TUN 但原订阅缺少 dns 配置，补一份基础 fake-ip DNS 保证 TUN 正常工作
    if settings.tun_enabled && !root.contains_key(&Value::String("dns".into())) {
        let mut dns = Mapping::new();
        dns.insert(Value::String("enable".into()), Value::Bool(true));
        dns.insert(Value::String("enhanced-mode".into()), Value::String("fake-ip".into()));
        dns.insert(
            Value::String("nameserver".into()),
            Value::Sequence(vec![
                Value::String("223.5.5.5".into()),
                Value::String("119.29.29.29".into()),
            ]),
        );
        root.insert(Value::String("dns".into()), Value::Mapping(dns));
    }

    // 3. 注入自定义智能择优组（url-test），并自动挂载到主 Selector 组最前面
    let all_proxy_names: Vec<String> = root
        .get(&Value::String("proxies".into()))
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|p| p.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let mut injected_group_names: Vec<String> = Vec::new();
    if !all_proxy_names.is_empty() && !settings.smart_groups.is_empty() {
        let mut new_groups: Vec<Value> = Vec::new();
        for sg in settings.smart_groups.iter().filter(|g| g.enabled) {
            let matched: Vec<Value> = all_proxy_names
                .iter()
                .filter(|name| sg.matches_node(name))
                .map(|n| Value::String(n.clone()))
                .collect();
            if matched.is_empty() {
                continue;
            }
            let mut gm = Mapping::new();
            gm.insert(Value::String("name".into()), Value::String(sg.name.clone()));
            gm.insert(Value::String("type".into()), Value::String("url-test".into()));
            gm.insert(
                Value::String("url".into()),
                Value::String("http://www.gstatic.com/generate_204".into()),
            );
            gm.insert(
                Value::String("interval".into()),
                Value::Number((sg.interval_secs.max(30) as u64).into()),
            );
            gm.insert(
                Value::String("tolerance".into()),
                Value::Number((sg.tolerance_ms as u64).into()),
            );
            gm.insert(Value::String("proxies".into()), Value::Sequence(matched));
            injected_group_names.push(sg.name.clone());
            new_groups.push(Value::Mapping(gm));
        }

        if !new_groups.is_empty() {
            let groups_key = Value::String("proxy-groups".into());
            let mut existing_groups = root
                .get(&groups_key)
                .and_then(|v| v.as_sequence())
                .cloned()
                .unwrap_or_default();

            // 移除同名旧组避免冲突
            existing_groups.retain(|g| {
                g.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| !injected_group_names.iter().any(|x| x == n))
                    .unwrap_or(true)
            });

            // 把自定义智能择优组插入到主 select 组的 proxies 列表最前面，方便一键选中
            for g in existing_groups.iter_mut() {
                let is_select = g
                    .get("type")
                    .and_then(|t| t.as_str())
                    .map(|t| t.eq_ignore_ascii_case("select"))
                    .unwrap_or(false);
                if is_select {
                    if let Some(map) = g.as_mapping_mut() {
                        let pkey = Value::String("proxies".into());
                        let mut plist = map
                            .get(&pkey)
                            .and_then(|v| v.as_sequence())
                            .cloned()
                            .unwrap_or_default();
                        plist.retain(|p| {
                            p.as_str()
                                .map(|s| !injected_group_names.iter().any(|x| x == s))
                                .unwrap_or(true)
                        });
                        let mut merged: Vec<Value> = injected_group_names
                            .iter()
                            .map(|n| Value::String(n.clone()))
                            .collect();
                        merged.extend(plist);
                        map.insert(pkey, Value::Sequence(merged));
                    }
                    break;
                }
            }

            existing_groups.extend(new_groups);
            root.insert(groups_key, Value::Sequence(existing_groups));
        }
    }

    // 4. 注入可视化应用排除与域名排除规则到 rules 最顶部
    let existing_rules = root
        .get(&Value::String("rules".into()))
        .and_then(|v| v.as_sequence())
        .cloned()
        .unwrap_or_default();

    let mut merged_rules: Vec<Value> = Vec::new();
    match settings.exclusion_mode {
        ExclusionMode::Blacklist => {
            // 黑名单：勾选的应用与域名默认 DIRECT；若指定了自定义出口（如“美国最快”/“全局最快”），则精确分流到该组
            for rule in settings.app_exclusions.iter().filter(|r| r.enabled) {
                let tgt = rule.resolved_target("DIRECT");
                merged_rules.push(Value::String(rule.to_mihomo_rule(tgt)));
            }
            for rule in settings.domain_exclusions.iter().filter(|r| r.enabled) {
                let tgt = rule.resolved_target("DIRECT");
                merged_rules.push(Value::String(rule.to_mihomo_rule(tgt)));
            }
            merged_rules.extend(existing_rules);
        }
        ExclusionMode::Whitelist => {
            // 白名单：找到第一个非 DIRECT/REJECT 的代理组，默认走该组（或规则自定义出口），其余全部 DIRECT
            let default_group = find_primary_proxy_group(&root).unwrap_or_else(|| "PROXY".to_string());
            for rule in settings.app_exclusions.iter().filter(|r| r.enabled) {
                let tgt = rule.resolved_target(&default_group);
                merged_rules.push(Value::String(rule.to_mihomo_rule(tgt)));
            }
            for rule in settings.domain_exclusions.iter().filter(|r| r.enabled) {
                let tgt = rule.resolved_target(&default_group);
                merged_rules.push(Value::String(rule.to_mihomo_rule(tgt)));
            }
            merged_rules.push(Value::String("MATCH,DIRECT".into()));
        }
    }

    root.insert(Value::String("rules".into()), Value::Sequence(merged_rules));

    Ok(serde_yaml::to_string(&Value::Mapping(root))?)
}

pub fn generate_runtime_config(settings: &AppSettings) -> Result<PathBuf> {
    let rendered = render_runtime(settings, active_yaml(settings)?)?;
    let out_path = runtime_config_path();
    atomic_write(&out_path, rendered.as_bytes())?;
    Ok(out_path)
}

fn find_primary_proxy_group(root: &Mapping) -> Option<String> {
    let groups = root.get(&Value::String("proxy-groups".into()))?.as_sequence()?;
    for g in groups {
        if let Some(name) = g.get("name").and_then(|v| v.as_str()) {
            return Some(name.to_string());
        }
    }
    None
}

fn default_minimal_yaml() -> Value {
    let raw = r#"
proxies: []
proxy-groups:
  - name: PROXY
    type: select
    proxies:
      - DIRECT
rules:
  - MATCH,DIRECT
"#;
    serde_yaml::from_str(raw).unwrap_or(Value::Mapping(Mapping::new()))
}


fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut stage = tempfile::NamedTempFile::new_in(path.parent().context("文件路径无效")?)?;
    stage.write_all(bytes)?;
    stage.as_file().sync_all()?;
    stage.persist(path)?;
    Ok(())
}

fn commit_profile(path: &Path, body: &str, validate: impl FnOnce(&str) -> Result<()>) -> Result<()> {
    validate(body)?;
    let current = fs::read(path)?;
    if current != body.as_bytes() {
        atomic_write(&path.with_extension("previous.yaml"), &current)?;
        atomic_write(path, body.as_bytes())?;
    }
    Ok(())
}

pub fn restore_profile(profile: &ProfileItem, settings: &AppSettings) -> Result<ProfileItem> {
    let path = Path::new(&profile.file_path);
    let previous = fs::read_to_string(path.with_extension("previous.yaml")).context("没有可恢复的订阅副本")?;
    commit_profile(path, &previous, |s| validate_profile(s, settings))?;
    let mut restored = profile.clone();
    restored.node_count = serde_yaml::from_str::<Value>(&previous)?.get("proxies")
        .and_then(Value::as_sequence).map_or(0, Vec::len);
    restored.auto_update_hours = 0;
    restored.updated_at = format!("{}（已恢复，自动更新已暂停）", Local::now().format("%Y-%m-%d %H:%M"));
    Ok(restored)
}

pub fn validate_profile(body: &str, settings: &AppSettings) -> Result<()> {
    let yaml: Value = serde_yaml::from_str(body).context("订阅 YAML 格式无效")?;
    anyhow::ensure!(yaml.get("proxies").and_then(Value::as_sequence).is_some_and(|s| !s.is_empty())
        || yaml.get("proxy-providers").and_then(Value::as_mapping).is_some_and(|m| !m.is_empty()),
        "订阅没有节点或节点提供者");
    validate_rendered(settings, render_runtime(settings, yaml)?)
}

pub fn validate_settings(settings: &AppSettings) -> Result<()> {
    validate_rendered(settings, render_runtime(settings, active_yaml(settings)?)?)
}

fn validate_rendered(settings: &AppSettings, rendered: String) -> Result<()> {
    use crate::mihomo::MihomoManager;
    use std::process::{Command, Stdio};
    let bin = MihomoManager::resolve_binary(settings).context("请先安装 Mihomo 内核，以便验证配置")?;
    let dir = app_data_dir();
    MihomoManager::prepare_geoip(&dir)?;
    let mut stage = tempfile::Builder::new().suffix(".yaml").tempfile_in(&dir)?;
    stage.write_all(rendered.as_bytes())?;
    let path = stage.into_temp_path();
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.arg("-t").arg("-d").arg(&dir).arg("-f").arg(&path)
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn().context("无法运行 Mihomo 配置检查")?;
    let start = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            anyhow::ensure!(status.success(), "内核拒绝配置，请检查分流目标和订阅规则");
            return Ok(());
        }
        if start.elapsed().as_secs() >= 30 {
            let _ = child.kill();
            let _ = child.wait();
            return Err(anyhow!("检查超时，请检查规则资源是否可用"));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    #[test]
    fn invalid_update_keeps_both_generations() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("test.yaml");
        fs::write(&file, "first")?;
        commit_profile(&file, "second", |_| Ok(()))?;
        assert!(commit_profile(&file, "bad", |_| Err(anyhow!("invalid"))).is_err());
        assert_eq!(fs::read_to_string(&file)?, "second");
        assert_eq!(fs::read_to_string(file.with_extension("previous.yaml"))?, "first");
        Ok(())
    }

    #[test]
    fn overlay_keeps_custom_route_ahead_of_subscription() -> Result<()> {
        let mut settings = AppSettings::default();
        settings.app_exclusions.clear();
        let domain = &mut settings.domain_exclusions[0];
        domain.pattern = "example.org".into();
        domain.target = "REJECT".into();
        let rendered: Value = serde_yaml::from_str(&render_runtime(&settings, default_minimal_yaml())?)?;
        assert_eq!(rendered["rules"][0].as_str(), Some("DOMAIN-SUFFIX,example.org,REJECT"));
        assert_eq!(rendered["rules"][1].as_str(), Some("MATCH,DIRECT"));
        Ok(())
    }

    #[test]
    fn rejects_empty_subscription_and_html() {
        for input in ["<html>login</html>", "proxies: []", "error: expired"] {
            assert!(validate_profile(input, &AppSettings::default()).is_err());
        }
    }
}
