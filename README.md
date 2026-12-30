# FlowProxy

基于 **Rust + GPUI Kit (`gpui-kit 1.2`)** 打造的轻量桌面端代理客户端，遵循 **Google Material Design 3 (M3)** 设计规范，底层集成 **mihomo (Clash.Meta)** 内核，重点解决桌面端缺少**可视化应用排除**的痛点。

## 核心特性

- **Google Material Design 3 界面**：
  - 88px 侧边 Navigation Rail 药丸选中指示器、Tonal Surface 圆润卡片、M3 药丸开关与分段按钮
  - 支持 **浅色 / 深色模式** 与 **5 套动态种子色**（靛蓝、谷歌蓝、青碧、紫罗兰、玫瑰粉）实时切换
  - 基于 GPUI 原生 GPU 渲染，无 WebView 内存开销
- **可视化应用排除（核心功能）**：
  - 支持 **黑名单模式**（排除指定应用直连）与 **白名单模式**（仅指定应用走代理）
  - 支持 **扫描并搜索当前运行中的进程** 一键勾选排除
  - 支持 **选择 `.exe` 精确路径** 与 **排除整个目录**（如 Steam / 游戏目录）
  - 自动注入 `find-process-mode: strict` 及 `PROCESS-NAME` / `PROCESS-PATH` / `PROCESS-PATH-REGEX` 至配置顶部，并热重载生效
- **系统代理 + TUN 双模式**：
  - 系统代理通过 Windows 注册表自动开关，停止内核时自动恢复防止断网
  - TUN 虚拟网卡支持自动提权检测与默认 Fake-IP DNS 补全
- **订阅与节点管理**：
  - 原生兼容 Clash / FlClash 订阅链接导入、一键更新与切换
  - 节点分组卡片展示、一键并发测速与绿/黄/红延迟分级徽章

## 快速使用

1. 下载 Windows 版 [`mihomo.exe`](https://github.com/MetaCubeX/mihomo/releases)，放到以下任意位置：
   - 本程序同级目录或 `core/mihomo.exe`
   - `%APPDATA%\FlowProxy\core\mihomo.exe`
   - 或启动后在 **「设置」→「选择 mihomo.exe」** 中手动指定
2. 运行：
   ```powershell
   cargo run --release
   ```
3. 如需开启 **TUN 虚拟网卡模式**，请以 **管理员身份** 运行编译后的 `flowproxy.exe`。
