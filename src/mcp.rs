use crate::config::{generate_runtime_config, load_settings, save_settings};
use crate::mihomo::MihomoManager;
use crate::model::{
    AppExclusionRule, AppRuleKind, DomainExclusionRule, DomainRuleKind, ProxyMode, SiteStatus,
    format_bytes,
};
use crate::platform::set_system_proxy;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use uuid::Uuid;

const PROTOCOL_VERSION: &str = "2024-11-05";

/// 运行标准 MCP (Model Context Protocol) JSON-RPC 2.0 over stdio 服务器
pub fn run_stdio_server() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {}", e) }
                });
                let _ = writeln!(out, "{}", err);
                let _ = out.flush();
                continue;
            }
        };

        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        // JSON-RPC notifications (no id) expect no response
        let Some(req_id) = id else {
            continue;
        };

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "flowproxy",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {}
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "tools": tool_definitions()
                }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match execute_tool(name, &args) {
                    Ok(text) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }
                    }),
                    Err(err_msg) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{ "type": "text", "text": err_msg }],
                            "isError": true
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {}", method)
                }
            }),
        };

        let _ = writeln!(out, "{}", response);
        let _ = out.flush();
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_status",
            "description": "获取 FlowProxy 当前运行状态：内核是否运行、版本、代理模式、端口、系统代理状态、活跃连接数及已启用的排除规则数。",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_proxies",
            "description": "列出代理组和节点列表（含当前选中节点与延迟）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "可选，只查看指定代理组名称（如 Proxy）" },
                    "keyword": { "type": "string", "description": "可选，按关键词筛选节点名（如 美国、香港）" }
                }
            }
        },
        {
            "name": "select_proxy",
            "description": "将指定代理组切换到目标节点（同时同步 GLOBAL 组）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "代理组名称（如 Proxy）" },
                    "node": { "type": "string", "description": "目标节点名称" }
                },
                "required": ["group", "node"]
            }
        },
        {
            "name": "select_fastest_node",
            "description": "并发测速并自动切换到延迟最低的节点，可按关键词筛选地区（如 美国、日本）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "可选，默认使用第一个 Selector 代理组" },
                    "keyword": { "type": "string", "description": "可选，仅从包含该关键词的节点中挑最快的（如 美国）" }
                }
            }
        },
        {
            "name": "set_proxy_mode",
            "description": "切换出站代理模式：rule（规则）、global（全局）、direct（直连）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["rule", "global", "direct"] }
                },
                "required": ["mode"]
            }
        },
        {
            "name": "set_system_proxy",
            "description": "开启或关闭 Windows 系统代理，并立即广播 WinINet 通知浏览器生效。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "enabled": { "type": "boolean", "description": "true 开启系统代理，false 关闭" }
                },
                "required": ["enabled"]
            }
        },
        {
            "name": "add_app_exclusion",
            "description": "添加应用程序排除规则（直连绕过代理）并自动热重载内核。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "进程名（如 Steam.exe）、精确路径或目录路径" },
                    "kind": {
                        "type": "string",
                        "enum": ["process_name", "process_path", "directory"],
                        "description": "规则类型，默认 process_name"
                    }
                },
                "required": ["pattern"]
            }
        },
        {
            "name": "add_domain_exclusion",
            "description": "添加域名排除规则（直连绕过代理）并自动热重载内核。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "域名或关键词（如 baidu.com、internal.corp）" },
                    "kind": {
                        "type": "string",
                        "enum": ["domain_suffix", "domain", "domain_keyword"],
                        "description": "匹配方式，默认 domain_suffix"
                    }
                },
                "required": ["pattern"]
            }
        },
        {
            "name": "diagnose_network",
            "description": "检查控制端口、混合端口、Git、系统代理、DNS、GeoIP 和运行配置，不更改代理设置。",
            "inputSchema": {"type":"object","properties":{}}
        },
        {
            "name": "check_network",
            "description": "并发检测常用网站（Google、GitHub、YouTube、ChatGPT、Cloudflare、Bilibili、Baidu）连通性与延迟，并可选查询当前出口 IP。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "check_ip": { "type": "boolean", "description": "是否同时查询当前出口 IP 与地区，默认 true" }
                }
            }
        },
        {
            "name": "list_connections",
            "description": "查看当前活跃网络请求、来源进程、命中规则与出站链路。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "keyword": { "type": "string", "description": "可选，按域名/进程名/规则过滤" },
                    "limit": { "type": "integer", "description": "最多返回条数，默认 30" }
                }
            }
        }
    ])
}

fn execute_tool(name: &str, args: &Value) -> Result<String, String> {
    match name {
        "diagnose_network" => {
            let (findings, _) = crate::diagnostics::inspect(&load_settings());
            serde_json::to_string_pretty(&findings).map_err(|err| err.to_string())
        }
        "get_status" => {
            let settings = load_settings();
            let snap = MihomoManager::fetch_snapshot(settings.controller_port);
            let conns = MihomoManager::fetch_connections(settings.controller_port).ok();
            let out = json!({
                "core_running": snap.core_running,
                "core_version": snap.core_version,
                "proxy_mode": settings.proxy_mode.as_mihomo_str(),
                "system_proxy": settings.system_proxy,
                "tun_enabled": settings.tun_enabled,
                "mixed_port": settings.mixed_port,
                "controller_port": settings.controller_port,
                "active_connections": conns.as_ref().map(|c| c.connections.len()).unwrap_or(0),
                "download_total": conns.as_ref().map(|c| format_bytes(c.download_total)).unwrap_or_else(|| "0 B".into()),
                "upload_total": conns.as_ref().map(|c| format_bytes(c.upload_total)).unwrap_or_else(|| "0 B".into()),
                "enabled_app_exclusions": settings.app_exclusions.iter().filter(|r| r.enabled).count(),
                "enabled_domain_exclusions": settings.domain_exclusions.iter().filter(|r| r.enabled).count(),
                "groups": snap.groups.iter().map(|g| json!({
                    "name": g.name,
                    "type": g.group_type,
                    "now": g.now,
                    "count": g.all.len()
                })).collect::<Vec<_>>()
            });
            Ok(serde_json::to_string_pretty(&out).unwrap_or_default())
        }
        "list_proxies" => {
            let settings = load_settings();
            let snap = MihomoManager::fetch_snapshot(settings.controller_port);
            if !snap.core_running {
                return Err("mihomo 内核未运行，请先启动 FlowProxy 服务".to_string());
            }
            let group_filter = args.get("group").and_then(|v| v.as_str()).unwrap_or("");
            let kw = args
                .get("keyword")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();

            let groups: Vec<Value> = snap
                .groups
                .iter()
                .filter(|g| group_filter.is_empty() || g.name.eq_ignore_ascii_case(group_filter))
                .map(|g| {
                    let nodes: Vec<Value> = g
                        .all
                        .iter()
                        .filter(|n| kw.is_empty() || n.to_lowercase().contains(&kw))
                        .map(|n| {
                            let info = snap.nodes.get(n);
                            json!({
                                "name": n,
                                "type": info.map(|i| i.node_type.as_str()).unwrap_or("Proxy"),
                                "delay_ms": info.and_then(|i| i.delay_ms)
                            })
                        })
                        .collect();
                    json!({
                        "group": g.name,
                        "type": g.group_type,
                        "now": g.now,
                        "nodes": nodes
                    })
                })
                .collect();
            Ok(serde_json::to_string_pretty(&groups).unwrap_or_default())
        }
        "select_proxy" => {
            let group = args
                .get("group")
                .and_then(|v| v.as_str())
                .ok_or("缺少参数 group")?;
            let node = args
                .get("node")
                .and_then(|v| v.as_str())
                .ok_or("缺少参数 node")?;
            let settings = load_settings();
            MihomoManager::select_proxy(settings.controller_port, group, node)
                .map_err(|e| e.to_string())?;
            let _ = MihomoManager::select_proxy(settings.controller_port, "GLOBAL", node);
            Ok(format!("已将代理组 [{}] 切换为节点 [{}]", group, node))
        }
        "select_fastest_node" => {
            let settings = load_settings();
            let snap = MihomoManager::fetch_snapshot(settings.controller_port);
            if !snap.core_running {
                return Err("mihomo 内核未运行".to_string());
            }
            let group_req = args.get("group").and_then(|v| v.as_str()).unwrap_or("");
            let kw = args
                .get("keyword")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();

            let group = if !group_req.is_empty() {
                snap.groups
                    .iter()
                    .find(|g| g.name.eq_ignore_ascii_case(group_req))
            } else {
                snap.groups.first()
            }
            .ok_or("未找到可用代理组")?;

            let targets: Vec<String> = group
                .all
                .iter()
                .filter(|n| {
                    !n.eq_ignore_ascii_case("DIRECT")
                        && !n.eq_ignore_ascii_case("REJECT")
                        && !snap.groups.iter().any(|g| &g.name == *n)
                        && (kw.is_empty() || n.to_lowercase().contains(&kw))
                })
                .cloned()
                .collect();

            if targets.is_empty() {
                return Err("没有匹配条件的候选节点".to_string());
            }

            let port = settings.controller_port;
            let mut best: Option<(String, u32)> = None;
            for chunk in targets.chunks(8) {
                let mut handles = Vec::new();
                for name in chunk {
                    let n = name.clone();
                    handles.push(std::thread::spawn(move || {
                        (n.clone(), MihomoManager::test_node_delay(port, &n).ok())
                    }));
                }
                for h in handles {
                    if let Ok((n, Some(ms))) = h.join() {
                        if ms > 0 {
                            match &best {
                                Some((_, cur)) if ms >= *cur => {}
                                _ => best = Some((n, ms)),
                            }
                        }
                    }
                }
            }

            let (best_name, best_ms) = best.ok_or("所有候选节点均测速超时")?;
            MihomoManager::select_proxy(port, &group.name, &best_name)
                .map_err(|e| e.to_string())?;
            let _ = MihomoManager::select_proxy(port, "GLOBAL", &best_name);
            Ok(format!(
                "已从 {} 个候选节点中选出并切换至最快节点：[{}] ({} ms)",
                targets.len(),
                best_name,
                best_ms
            ))
        }
        "set_proxy_mode" => {
            let mode_str = args
                .get("mode")
                .and_then(|v| v.as_str())
                .ok_or("缺少参数 mode")?;
            let mode = match mode_str {
                "rule" => ProxyMode::Rule,
                "global" => ProxyMode::Global,
                "direct" => ProxyMode::Direct,
                _ => return Err("mode 必须是 rule / global / direct".to_string()),
            };
            let mut settings = load_settings();
            settings.proxy_mode = mode;
            save_settings(&settings).map_err(|e| e.to_string())?;
            let snap = MihomoManager::fetch_snapshot(settings.controller_port);
            if snap.core_running {
                MihomoManager::set_mode(settings.controller_port, mode)
                    .map_err(|e| e.to_string())?;
                if mode == ProxyMode::Global {
                    if let Some(first) = snap.groups.first() {
                        let target = if !first.now.is_empty() {
                            &first.now
                        } else {
                            &first.name
                        };
                        let _ =
                            MihomoManager::select_proxy(settings.controller_port, "GLOBAL", target);
                    }
                }
            }
            Ok(format!("已切换至 {}", mode.label()))
        }
        "set_system_proxy" => {
            let enabled = args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .ok_or("缺少布尔参数 enabled")?;
            let mut settings = load_settings();
            set_system_proxy(enabled, settings.mixed_port, &settings.bypass_domains)
                .map_err(|e| e.to_string())?;
            settings.system_proxy = enabled;
            save_settings(&settings).map_err(|e| e.to_string())?;
            Ok(if enabled {
                format!("系统代理已开启 (127.0.0.1:{})", settings.mixed_port)
            } else {
                "系统代理已关闭".to_string()
            })
        }
        "add_app_exclusion" => {
            let pattern = args
                .get("pattern")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("缺少参数 pattern")?;
            let kind = match args.get("kind").and_then(|v| v.as_str()).unwrap_or("process_name") {
                "process_path" => AppRuleKind::ProcessPath,
                "directory" => AppRuleKind::Directory,
                _ => AppRuleKind::ProcessName,
            };
            let target = args
                .get("target")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let mut settings = load_settings();
            if let Some(existing) = settings
                .app_exclusions
                .iter_mut()
                .find(|r| r.pattern.eq_ignore_ascii_case(pattern) && r.kind == kind)
            {
                existing.target = target.clone();
                existing.enabled = true;
                save_settings(&settings).map_err(|e| e.to_string())?;
                reload_if_running(&settings)?;
            } else {
                settings.app_exclusions.insert(
                    0,
                    AppExclusionRule {
                        id: Uuid::new_v4().to_string(),
                        name: pattern.to_string(),
                        pattern: pattern.to_string(),
                        kind,
                        enabled: true,
                        note: "通过 MCP 添加".to_string(),
                        target: target.clone(),
                    },
                );
                save_settings(&settings).map_err(|e| e.to_string())?;
                reload_if_running(&settings)?;
            }
            let tgt_desc = if target.is_empty() { "DIRECT" } else { target.as_str() };
            Ok(format!("已将应用 [{}] ({}) 路由至 [{}] 并生效", pattern, kind.label(), tgt_desc))
        }
        "add_domain_exclusion" => {
            let pattern = args
                .get("pattern")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("缺少参数 pattern")?
                .to_lowercase();
            let kind = match args.get("kind").and_then(|v| v.as_str()).unwrap_or("domain_suffix") {
                "domain" => DomainRuleKind::Domain,
                "domain_keyword" => DomainRuleKind::DomainKeyword,
                _ => DomainRuleKind::DomainSuffix,
            };
            let target = args
                .get("target")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let mut settings = load_settings();
            if let Some(existing) = settings
                .domain_exclusions
                .iter_mut()
                .find(|r| r.pattern.eq_ignore_ascii_case(&pattern) && r.kind == kind)
            {
                existing.target = target.clone();
                existing.enabled = true;
                save_settings(&settings).map_err(|e| e.to_string())?;
                reload_if_running(&settings)?;
            } else {
                settings.domain_exclusions.insert(
                    0,
                    DomainExclusionRule {
                        id: Uuid::new_v4().to_string(),
                        pattern: pattern.clone(),
                        kind,
                        enabled: true,
                        note: "通过 MCP 添加".to_string(),
                        target: target.clone(),
                    },
                );
                save_settings(&settings).map_err(|e| e.to_string())?;
                reload_if_running(&settings)?;
            }
            let tgt_desc = if target.is_empty() { "DIRECT" } else { target.as_str() };
            Ok(format!("已将域名 [{}] ({}) 路由至 [{}] 并生效", pattern, kind.label(), tgt_desc))
        }
        "check_network" => {
            let settings = load_settings();
            let snap = MihomoManager::fetch_snapshot(settings.controller_port);
            let check_ip = args.get("check_ip").and_then(|v| v.as_bool()).unwrap_or(true);
            let sites = MihomoManager::check_sites_connectivity(
                settings.mixed_port,
                snap.core_running,
                SiteStatus::default_sites(),
            );
            let ip_info = if check_ip {
                MihomoManager::fetch_exit_ip(settings.mixed_port, snap.core_running).ok()
            } else {
                None
            };
            let out = json!({
                "via_proxy": snap.core_running,
                "exit_ip": ip_info.map(|i| json!({ "ip": i.ip, "location": i.location, "isp": i.isp })),
                "sites": sites.iter().map(|s| json!({
                    "name": s.name,
                    "ok": s.ok.unwrap_or(false),
                    "reason": s.reason,
                    "latency_ms": s.latency_ms
                })).collect::<Vec<_>>()
            });
            Ok(serde_json::to_string_pretty(&out).unwrap_or_default())
        }
        "list_connections" => {
            let settings = load_settings();
            let conns = MihomoManager::fetch_connections(settings.controller_port)
                .map_err(|e| e.to_string())?;
            let kw = args
                .get("keyword")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(30) as usize;
            let items: Vec<Value> = conns
                .connections
                .iter()
                .filter(|c| {
                    kw.is_empty()
                        || c.host.to_lowercase().contains(&kw)
                        || c.process.to_lowercase().contains(&kw)
                        || c.rule.to_lowercase().contains(&kw)
                })
                .take(limit)
                .map(|c| {
                    json!({
                        "host": c.host,
                        "network": c.network,
                        "process": c.process,
                        "rule": if c.rule_payload.is_empty() { c.rule.clone() } else { format!("{}({})", c.rule, c.rule_payload) },
                        "chains": c.chains,
                        "download": format_bytes(c.download),
                        "upload": format_bytes(c.upload)
                    })
                })
                .collect();
            Ok(serde_json::to_string_pretty(&json!({
                "total_active": conns.connections.len(),
                "showing": items.len(),
                "connections": items
            }))
            .unwrap_or_default())
        }
        _ => Err(format!("未知工具: {}", name)),
    }
}

fn reload_if_running(settings: &crate::model::AppSettings) -> Result<(), String> {
    let snap = MihomoManager::fetch_snapshot(settings.controller_port);
    if snap.core_running {
        let mgr = MihomoManager::new();
        mgr.reload_config(settings).map_err(|e| e.to_string())?;
    } else {
        generate_runtime_config(settings).map_err(|e| e.to_string())?;
    }
    Ok(())
}
