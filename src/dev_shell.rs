//! Session proxies stay in the child console. Never modify the user's environment.
use anyhow::Result;

const VARIABLES: [&str; 2] = ["HTTP_PROXY", "HTTPS_PROXY"];

pub fn powershell(port: u16) -> String {
    VARIABLES
        .map(|name| format!("$env:{name}='http://127.0.0.1:{port}'"))
        .join("\r\n")
}

#[cfg(windows)]
fn command(port: u16, powershell: bool) -> Result<std::process::Command> {
    use std::process::Command;
    let system = crate::platform::system_directory()?;
    let mut shell = if powershell {
        let mut command = Command::new(system.join(r"WindowsPowerShell\v1.0\powershell.exe"));
        command.args(["-NoLogo", "-NoProfile"]);
        command
    } else {
        let mut command = Command::new(system.join("cmd.exe"));
        command.arg("/D");
        command
    };
    if let Some(home) = dirs::home_dir() {
        shell.current_dir(home);
    }
    for key in VARIABLES {
        shell.env(key, format!("http://127.0.0.1:{port}"));
    }
    Ok(shell)
}

#[cfg(windows)]
pub fn launch(port: u16, powershell: bool) -> Result<()> {
    use anyhow::Context;
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    command(port, powershell)?
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .context("无法打开开发终端")?;
    Ok(())
}

#[cfg(not(windows))]
pub fn launch(_: u16, _: bool) -> Result<()> {
    anyhow::bail!("此功能仅支持 Windows")
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn child_shells_receive_the_port_without_changing_the_parent() -> anyhow::Result<()> {
        use std::os::windows::process::CommandExt;
        let original = super::VARIABLES.map(std::env::var_os);
        for (ps, args) in [
            (
                true,
                ["-Command", "Write-Output $env:HTTP_PROXY,$env:HTTPS_PROXY"].as_slice(),
            ),
            (
                false,
                ["/C", "echo", "%HTTP_PROXY%", "%HTTPS_PROXY%"].as_slice(),
            ),
        ] {
            let out = super::command(18880, ps)?
                .creation_flags(0x08000000)
                .args(args)
                .output()?;
            assert!(out.status.success());
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert_eq!(stdout.matches("http://127.0.0.1:18880").count(), 2);
        }
        assert_eq!(original, super::VARIABLES.map(std::env::var_os));
        Ok(())
    }

    #[test]
    fn snippet_uses_configured_port_only_for_current_session() {
        assert_eq!(
            super::powershell(18880),
            "$env:HTTP_PROXY='http://127.0.0.1:18880'\r\n$env:HTTPS_PROXY='http://127.0.0.1:18880'"
        );
    }
}
