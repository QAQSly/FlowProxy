//! Manage Git HTTPS transport only. Never expose custom URLs or Git stderr in the UI.
use anyhow::{Result, anyhow, ensure};
use std::{path::Path, process::Command, sync::Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    GitHub,
    Global,
}

impl Scope {
    fn key(self) -> &'static str {
        match self {
            Self::GitHub => "http.https://github.com.proxy",
            // Git uses http.proxy for both HTTP and HTTPS repositories.
            Self::Global => "http.proxy",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Unset,
    Local(u16),
    Custom,
    Unavailable,
}

pub fn read(scope: Scope) -> State {
    Git(None).inspect(scope).0
}

pub fn change(scope: Scope, expected: State, target: Option<u16>) -> Result<()> {
    Git(None).change(scope, expected, target)
}

fn local_port(value: &str) -> Option<u16> {
    let address = value.strip_prefix("http://")?;
    let (host, port) = address
        .strip_suffix('/')
        .unwrap_or(address)
        .split_once(':')?;
    if !matches!(host, "127.0.0.1" | "localhost") || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    port.parse().ok().filter(|&p| p != 0)
}

// Tests pin GIT_CONFIG_GLOBAL on each child without affecting other threads.
struct Git<'a>(Option<&'a Path>);

impl Git<'_> {
    fn config(&self) -> Command {
        let mut cmd = Command::new("git");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if let Some(path) = self.0 {
            cmd.env("GIT_CONFIG_GLOBAL", path);
        }
        cmd.args(["config", "--global"]);
        cmd
    }

    fn values(&self, scope: Scope, includes: &str) -> Option<Vec<u8>> {
        let out = self
            .config()
            .args([includes, "--null", "--get-all", scope.key()])
            .output()
            .ok()?;
        match out.status.code() {
            Some(1) if out.stdout.is_empty() => Some(Vec::new()),
            Some(0) => Some(out.stdout),
            _ => None,
        }
    }

    fn inspect(&self, scope: Scope) -> (State, Option<String>) {
        let Some(values) = self.values(scope, "--includes") else {
            return (State::Unavailable, None);
        };
        if values.is_empty() {
            return (State::Unset, None);
        }
        // A single trailing NUL is required. Multiple values, an explicit empty
        // value (bypass), and entries inherited from includes must be preserved.
        let Some(value) = values
            .strip_suffix(&[0])
            .and_then(|v| std::str::from_utf8(v).ok())
        else {
            return (State::Custom, None);
        };
        let Some(port) = local_port(value) else {
            return (State::Custom, None);
        };
        match self.values(scope, "--no-includes") {
            None => (State::Unavailable, None),
            Some(direct) if direct == values => (State::Local(port), Some(value.to_owned())),
            _ => (State::Custom, None),
        }
    }

    fn change(&self, scope: Scope, expected: State, target: Option<u16>) -> Result<()> {
        static WRITER: Mutex<()> = Mutex::new(());
        let _guard = WRITER.lock().map_err(|_| anyhow!("Git 设置暂不可用"))?;
        ensure!(
            matches!(expected, State::Unset | State::Local(_)),
            "请手动检查 Git 代理配置"
        );
        ensure!(target != Some(0), "无效的混合端口");
        let (current, old_value) = self.inspect(scope);
        ensure!(current == expected, "Git 设置已变化，请刷新后重试");
        let desired = target.map_or(State::Unset, State::Local);
        if current == desired {
            return Ok(());
        }

        // Never replace an unrelated value if another Git process changes it.
        // Use the original spelling, including localhost and a trailing slash.
        let mut cmd = self.config();
        match (old_value, target) {
            (Some(old), None) => cmd.args(["--fixed-value", "--unset", scope.key(), &old]),
            (Some(old), Some(port)) => cmd.args([
                "--fixed-value",
                scope.key(),
                &format!("http://127.0.0.1:{port}"),
                &old,
            ]),
            (None, Some(port)) => {
                cmd.args(["--add", scope.key(), &format!("http://127.0.0.1:{port}")])
            }
            (None, None) => return Ok(()),
        };
        ensure!(
            cmd.output().is_ok_and(|out| out.status.success()),
            "Git 写入失败，请检查全局配置和 Git 版本"
        );
        ensure!(
            self.inspect(scope).0 == desired,
            "Git 设置存在冲突，请重新检查"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn github_override_only_applies_to_github_https() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("全局 配置");
        let git = Git(Some(&path));
        let resolve = |url: &str| {
            let result = git
                .config()
                .args(["--get-urlmatch", "http.proxy", url])
                .output()
                .unwrap();
            assert!(result.status.success());
            String::from_utf8(result.stdout)
                .unwrap()
                .trim_end()
                .to_owned()
        };
        git.change(Scope::Global, State::Unset, Some(7993)).unwrap();
        git.change(Scope::GitHub, State::Unset, Some(7890)).unwrap();
        assert_eq!(
            resolve("https://github.com/org/repo.git"),
            "http://127.0.0.1:7890"
        );
        assert_eq!(
            resolve("https://github.com.example.org/repo"),
            "http://127.0.0.1:7993"
        );
        git.change(Scope::GitHub, State::Local(7890), None).unwrap();
        assert_eq!(
            resolve("https://github.com/org/repo.git"),
            "http://127.0.0.1:7993"
        );
    }

    #[test]
    fn checks_expected_state_and_preserves_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gitconfig");
        let git = Git(Some(&path));
        fs::write(
            &path,
            "[http]\nproxy = http://localhost:7993/\n[https]\nproxy = keep\n",
        )
        .unwrap();
        assert!(git.change(Scope::Global, State::Unset, Some(7890)).is_err());
        assert!(git.change(Scope::Global, State::Local(7890), None).is_err());
        assert!(
            git.change(Scope::Global, State::Local(7993), Some(0))
                .is_err()
        );
        git.change(Scope::Global, State::Local(7993), Some(7890))
            .unwrap();
        git.change(Scope::Global, State::Local(7890), None).unwrap();
        assert!(fs::read_to_string(path).unwrap().contains("proxy = keep"));
    }

    #[test]
    fn custom_multiple_and_included_values_are_protected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gitconfig");
        let git = Git(Some(&path));
        fs::write(
            dir.path().join("extra"),
            "[http]\nproxy = http://localhost:7993\n",
        )
        .unwrap();
        for text in [
            "[http]\nproxy = http://user:secret@127.0.0.1:7993\n",
            "[http]\nproxy = socks5://localhost:7993\n",
            "[http]\nproxy = http://example.org:7993\n",
            "[http]\nproxy = http://127.0.0.1:7993\nproxy = http://localhost:7993\n",
            "[http]\nproxy =\n",
            "[include]\npath = extra\n",
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(git.inspect(Scope::Global), (State::Custom, None));
            for expected in [
                State::Unset,
                State::Local(7993),
                State::Custom,
                State::Unavailable,
            ] {
                assert!(git.change(Scope::Global, expected, Some(7890)).is_err());
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
    }
}
