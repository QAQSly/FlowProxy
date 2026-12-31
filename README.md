# FlowProxy

简洁美观的跨平台代理客户端（支持 Windows 与 Android）。

## 功能特性

- **仪表盘**：实时流量与速率、出口 IP 与地区检测、常用网站服务状态一键探测
- **节点与智能择优**：支持分组切换、节点搜索、按延迟排序、一键选最快节点，以及自定义智能择优组（按地区自动保持最低延迟）
- **请求概览**：宏观总览（代理/直连分布、按应用聚合流量）与单条抓包明细，支持一键排除应用或域名
- **应用与域名排除**：桌面端支持按进程 / `.exe` / 目录与域名排除；Android 端支持带图标的手机应用列表系统级排除
- **跨端同步与备份**：支持同 Wi-Fi 局域网扫码一键同步订阅与排除规则，支持 JSON 配置文件导入与导出
- **AI / MCP 集成**：Windows 端内置标准 MCP 服务（`--mcp`），支持在 AI 客户端中直接控制代理、切换最快节点、管理排除规则与检测网络
- **常规与外观**：浅色 / 深色模式与动态配色、开机自启、每条订阅独立自动更新间隔、自定义端口、用户代理、TLS 证书校验、版本检测与自动更新

## 下载与使用

前往 [Releases](https://github.com/QAQSly/FlowProxy/releases) 下载对应平台安装包：

- **Windows**：下载 `FlowProxy-windows-x64.exe` 直接双击运行（开启 TUN 模式请以管理员身份运行）。
- **Android**：下载 `FlowProxy-android-arm64.apk` 直接安装运行。

### AI / MCP 接入示例（Windows）

在支持 MCP 的 AI 客户端配置中加入（也可直接在软件「设置 → AI / MCP 集成」一键复制）：

```json
{
  "mcpServers": {
    "flowproxy": {
      "command": "你的路径/FlowProxy-windows-x64.exe",
      "args": ["--mcp"]
    }
  }
}
```
