//! Merge explicit nodes into a new, manually activated profile. Never overwrite any source.
use crate::config::{app_data_dir, validate_profile};
use crate::model::{AppSettings, ProfileItem};
use anyhow::{Context, Result, ensure};
use chrono::Local;
use serde_yaml::Value;
use std::collections::HashSet;
use std::io::Write;
use uuid::Uuid;

const GROUP: &str = "合并节点";

#[derive(Default)]
struct Merge {
    nodes: Vec<Value>,
    fingerprints: HashSet<Value>,
    names: HashSet<String>,
    duplicates: usize,
}

impl Merge {
    fn add_source(&mut self, yaml: &str) -> Result<()> {
        let root: Value =
            serde_yaml::from_str(yaml).map_err(|_| anyhow::anyhow!("订阅 YAML 无效"))?;
        let entries = root
            .get("proxies")
            .and_then(Value::as_sequence)
            .filter(|nodes| !nodes.is_empty())
            .context("该订阅没有可合并的内联节点，不支持仅含 proxy-providers 的订阅")?;
        for entry in entries {
            let mut node = entry.clone();
            let config = node.as_mapping_mut().context("节点格式不正确")?;
            ensure!(
                !config.contains_key("dialer-proxy"),
                "链式节点依赖原始代理组，无法单独合并"
            );
            let label = config.remove("name").context("发现未命名节点")?;
            let base = label
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .context("节点名称无效")?;
            // Compare every connection option except the display label. Two accounts
            // on one server must not be deduplicated merely because the host matches.
            if !self.fingerprints.insert(Value::Mapping(config.clone())) {
                self.duplicates += 1;
                continue;
            }
            let mut name = base.to_owned();
            let mut suffix = 1;
            while matches!(
                name.as_str(),
                GROUP | "DIRECT" | "REJECT" | "GLOBAL" | "PASS" | "COMPATIBLE"
            ) || !self.names.insert(name.clone())
            {
                suffix += 1;
                name = format!("{base} [{suffix}]");
            }
            config.insert(Value::String("name".into()), Value::String(name));
            self.nodes.push(node);
        }
        Ok(())
    }

    fn render(&self) -> Result<String> {
        let labels = self
            .nodes
            .iter()
            .map(|node| &node["name"])
            .collect::<Vec<_>>();
        // Only the new selector and its default route are shared across sources.
        let mut yaml =
            serde_yaml::from_str::<Value>("proxy-groups:\n  - type: select\nrules: []\n")?;
        yaml["proxies"] = Value::Sequence(self.nodes.clone());
        yaml["proxy-groups"][0]["name"] = Value::String(GROUP.into());
        yaml["proxy-groups"][0]["proxies"] = serde_yaml::to_value(labels)?;
        yaml["rules"] = Value::Sequence(vec![Value::String(format!("MATCH,{GROUP}"))]);
        Ok(serde_yaml::to_string(&yaml)?)
    }
}

pub(crate) fn merge_profiles(
    settings: &AppSettings,
    selected: &HashSet<String>,
) -> Result<(ProfileItem, usize)> {
    let mut merged = Merge::default();
    let mut count = 0;
    for source in settings
        .profiles
        .iter()
        .filter(|p| selected.contains(&p.id))
    {
        let yaml = std::fs::read_to_string(&source.file_path).context("无法读取源订阅")?;
        merged.add_source(&yaml)?;
        count += 1;
    }
    ensure!(count >= 2, "请至少选择两个订阅");
    let body = merged.render()?;
    validate_profile(&body, settings)?;
    let dir = app_data_dir().join("profiles");
    let id = Uuid::new_v4().to_string();
    let path = dir.join(format!("{id}.yaml"));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(body.as_bytes())?;
    tmp.persist_noclobber(&path)?;
    let now = Local::now();
    Ok((
        ProfileItem {
            id,
            name: format!("合并快照 · {}", now.format("%m-%d %H:%M")),
            url: String::new(),
            file_path: path.to_string_lossy().into_owned(),
            updated_at: now.format("%Y-%m-%d %H:%M:%S").to_string(),
            node_count: merged.nodes.len(),
            used_bytes: None,
            total_bytes: None,
            expire_timestamp: None,
            auto_update_hours: 0,
            updated_timestamp: now.timestamp(),
        },
        merged.duplicates,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_by_full_config_and_disambiguates_names() {
        let mut merged = Merge::default();
        merged.add_source("proxies: [{name: A, type: http, server: a, port: 80, password: x}]\nrules: [MATCH,DIRECT]").unwrap();
        merged.add_source("proxies: [{port: 80, type: http, name: B, server: a, password: x}, {name: A, type: http, server: a, port: 80, password: y}]").unwrap();
        let out = serde_yaml::from_str::<Value>(&merged.render().unwrap()).unwrap();
        assert_eq!(merged.duplicates, 1);
        assert_eq!(out["proxies"].as_sequence().unwrap().len(), 2);
        assert_eq!(out["proxy-groups"][0]["proxies"][0], "A");
        assert_eq!(out["proxy-groups"][0]["proxies"][1], "A [2]");
        assert_eq!(out["rules"].as_sequence().unwrap().len(), 1);
    }

    #[test]
    fn rejects_unresolvable_sources() {
        let mut merge = Merge::default();
        assert!(merge.add_source("proxy-providers: {}").is_err());
        assert!(
            merge
                .add_source("proxies: [{name: A, dialer-proxy: B}]")
                .is_err()
        );
    }
}
