# 开发、构建和发布验证

[返回首页](../README.md) · [使用指南](guide.md) · [持续集成](../.github/workflows/ci.yml)

## Windows x64

准备稳定版 Rust（MSVC 工具链）、Visual Studio C++ 构建工具和 Windows SDK。以下命令在仓库根目录运行。

```powershell
cargo test --locked
cargo check --locked
cargo run --locked
```

默认构建不包含内核。要让开发版验证订阅和运行代理，可将 Windows x64 的 `mihomo.exe` 放入根目录下的 `core`，也可在软件设置中指定本机内核路径。开发版和发布版默认共用 `%APPDATA%\FlowProxy`。在独立 Windows 测试账号或虚拟机里验证升级、端口设置和故障恢复，以免影响日常配置。

### 构建单文件版

按 [Windows 发布流程](../.github/workflows/release.yml) 准备两个输入文件，确认架构和校验值与上游资源匹配。

| 本地路径 | 上游资源 |
| --- | --- |
| `core/mihomo.exe` | [Mihomo Releases](https://github.com/MetaCubeX/mihomo/releases/latest) 中 Windows AMD64 压缩包内的可执行文件 |
| `core/Country.mmdb` | [MetaCubeX 数据库](https://github.com/MetaCubeX/meta-rules-dat/releases/tag/latest) 中的 `geoip.metadb`，下载后按左列重命名 |

```powershell
cargo check --locked --features embed-core,embed-geoip
cargo build --release --locked --features embed-core,embed-geoip
Get-FileHash .\target\release\flowproxy.exe -Algorithm SHA256
```

`build.rs` 在编译时压缩输入。生成的 `target\release\flowproxy.exe` 可单独分发。发布工作流会重命名为 `FlowProxy-windows-x64.exe`。CI 和发布工作流使用相同的真实内核与数据库准备脚本，并只将 EXE 复制到独立目录，验证资源解压、MCP 版本及离线 GeoIP 加载。

## Android ARM64

使用 JDK 17、Gradle 8.11.1 和 Android SDK Platform 35。项目未随仓库提供 Gradle Wrapper。将 SDK 目录配置给构建环境，并按 [Android 发布流程](../.github/workflows/android-release.yml) 中的下载步骤准备文件。

| 仓库内的相对路径 | 来源 |
| --- | --- |
| `android/app/src/main/jniLibs/arm64-v8a/libmihomo.so` | [Mihomo Releases](https://github.com/MetaCubeX/mihomo/releases/latest) 的 Android arm64-v8 内核，解开 gzip 后改名并保留执行权限 |
| `android/app/libs/hev-socks5-tunnel.aar` | [hev-socks5-tunnel](https://github.com/heiher/hev-socks5-tunnel/releases/latest) 的 AAR |
| `android/app/src/main/assets/country.mmdb` | [MetaCubeX 数据库](https://github.com/MetaCubeX/meta-rules-dat/releases/tag/latest) 的 `country.mmdb` |

```sh
cd android
gradle :app:testDebugUnitTest :app:assembleDebug --no-daemon
```

调试包位于 `app/build/outputs/apk/debug/app-debug.apk`。在 Android 10（API 29）及以上的 ARM64 测试设备上安装。调试包与正式包签名不同，请分开测试。

### 正式签名

本地签名构建使用 `ANDROID_KEYSTORE_PATH` 指向私有 keystore，另提供 `ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS` 和 `ANDROID_KEY_PASSWORD`，然后运行 `gradle :app:assembleRelease --no-daemon`。正式发布应沿用可覆盖上版 APK 的签名。请勿分发用调试密钥签名的 APK。

GitHub Actions 从仓库密钥 `ANDROID_KEYSTORE_BASE64` 还原临时 keystore，并读取上述两项密码和别名。不要提交密钥、签名文件、真实订阅、运行目录或用户日志。

## 手动验证清单

以下为测试步骤和预期结果。每次验证记录提交、平台、内核版本和结果，未执行的步骤请标记为未测。使用受控测试订阅、临时 WebDAV 目录和可重置的系统环境。

### 首次连接与恢复

- [ ] **Windows 首次打开**　在干净账号运行真实单文件版。使用只依赖 `GEOIP` 的测试配置，允许访问本地订阅，阻止外部数据库下载。确认内核成功载入规则，`Country.mmdb` 非空。放入另一份可用数据库后重启，确认没有覆盖。
- [ ] **升级**　用旧版保存自定义端口、订阅和排除项。升级后确认设置保留。新账号默认使用 `7890` 和 `9097`，两个端口不可相同。
- [ ] **代理生效**　Windows 开启系统代理，Android 授予 VPN 权限。访问测试网站，核对实际出口和请求记录。分别停止服务并确认网络恢复。
- [ ] **故障定位**　测试占用混合端口、错误控制端口和 Git 旧代理地址。查看诊断建议，核对诊断过程没有擅自修改第三方工具的配置。
- [ ] **订阅回退**　让同一测试链接依次返回有效 A、有效 B 和无效 HTML。更新失败后应继续使用 B，恢复上一版应重新得到 A，并暂停该订阅自动更新。两端分别测试。

### 分流与数据

- [ ] **规则匹配**　测试精确域名、后缀、关键词和停用规则。Windows 再测进程、精确路径和目录。建立新连接，核对实际命中和链路方向。
- [ ] **场景**　保存两套模式及规则，来回切换并恢复切换前的设置。检查订阅和端口没有改变。Android 应用排除变更后重启 VPN。
- [ ] **择优**　向候选中加入超时节点，确认其不入选。全部失败时应显示失败。Windows 重启后仍能看到同一订阅的测速记录，切换同名节点的另一份订阅时两份记录互不混用。
- [ ] **合并**　两份订阅包含别名不同的同一配置、同名不同配置。确认重复节点去重，同名节点编号，原订阅和当前激活项不变。
- [ ] **流量**　在测试账号产生下载，核对上传、下载及日期窗口，重启内核确认计数器重置没有产生异常大值。Windows 还要检查暂停、恢复、清空确认和月预算提醒。

### 迁移与发布

- [ ] **同步**　用旧版 JSON 和 v2 JSON 分别导入。核对 v2 中精确匹配、指定目标、备注和停用状态。Android 缺失目标时应提示，规则模式下该匹配请求不会静默变成直连。
- [ ] **二维码**　在可信局域网拉取一次，关闭同步后旧链接应失效。确认手机未收到 Windows 进程路径，重新导入相同订阅不增加重复项。
- [ ] **WebDAV**　向新文件上传备份，下载预览后先取消，确认本机设置未变。再执行确认导入。测试错误口令、损坏文件及服务器拒绝覆盖旧文件时的提示。
- [ ] **安装包**　核对发行文件与同名 `.sha256`。使用测试环境验证校验失败时保留现有程序。Android 另测签名不一致的更新被拒绝。

## 发布流程

PR 和 `main` 的 CI 作业分别检查 Windows 与 Android。发布前核对 `Cargo.toml`、`Cargo.lock` 中的应用版本与 Android `versionName` 一致，并递增 `versionCode`。确认要发布的提交后，推送对应的 `v` 前缀版本标签，例如 `v1.0.0`。

标签触发两个平台并行构建。发布作业等待两端成功，检查 SHA-256 并为两个安装包生成 GitHub 构建来源证明，随后一起发布。核对作业状态、标签所指提交和 [Releases](https://github.com/QAQSly/FlowProxy/releases) 的四个文件。

- `FlowProxy-windows-x64.exe` 和 `FlowProxy-windows-x64.exe.sha256`
- `FlowProxy-android-arm64.apk` 和 `FlowProxy-android-arm64.apk.sha256`

要在本机复核下载文件，可在包含上述四个文件的目录执行以下 PowerShell 命令。

```powershell
foreach ($name in 'FlowProxy-windows-x64.exe', 'FlowProxy-android-arm64.apk') {
    $expected = ((Get-Content -LiteralPath "$name.sha256" -Raw).Trim() -split '\s+')[0]
    $actual = (Get-FileHash -LiteralPath $name -Algorithm SHA256).Hash
    if ($expected -ne $actual) { throw "$name 校验失败" }
    Write-Output "$name 校验通过"
}
```

安装并登录 GitHub CLI 后，也可以验证 GitHub Actions 出具的[构建来源证明](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations)。Windows 自动更新会核对 GitHub 发布资产提供的 SHA-256，保留上一版 EXE。构建来源证明可单独验证，与 Windows Authenticode 签名是不同机制。

~~~powershell
gh attestation verify FlowProxy-windows-x64.exe -R QAQSly/FlowProxy
gh attestation verify FlowProxy-android-arm64.apk -R QAQSly/FlowProxy
~~~
