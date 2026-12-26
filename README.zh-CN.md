<div align="center">

<img src="assets/brand/unifymem-icon-1024.png" alt="UnifyMem icon" width="128" height="128">

# UnifyMem

**运行在家里那台 Mac 上的私有 AI 大脑（家庭上下文中枢）。**

一台 Mac 统一调度本地模型、记住全局上下文，并为家里的每台设备提供私有 AI —— 数据始终不出家门。

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#开源协议)
[![Platform: macOS 14+ Apple Silicon](https://img.shields.io/badge/platform-macOS%2014%2B%20%C2%B7%20Apple%20Silicon-black?logo=apple)](#安装)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)](https://www.rust-lang.org/)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri)](https://tauri.app/)
[![CI](https://github.com/Jacquesxu666/UnifyMem/actions/workflows/ci.yml/badge.svg)](.github/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Jacquesxu666/UnifyMem?color=007AFF)](https://github.com/Jacquesxu666/UnifyMem/releases)

[English](README.md) · [简体中文](README.zh-CN.md) · [安装](#安装) · [快速开始](#快速开始) · [MCP 配置](#mcp-配置) · [架构](#系统架构) · [路线图](#路线图)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/overview-light.png">
  <img alt="UnifyMem 总览：统一内存压力、集群摘要、常驻模型与今日摘要" src="docs/screenshots/overview-light.png" width="900">
</picture>

</div>

---

## 为什么做 UnifyMem

- **自带算力，数据不出家门。** 模型推理与记忆存储都运行在你的 Apple Silicon Mac 上，无需云端账号、没有按 token 计费，也不会把隐私数据上传到外部网络。
- **一个地址纳管全部引擎。** 把 Ollama、oMLX、LM Studio、`llama-server`、MLX、ComfyUI、`whisper-server` 及任意 OpenAI 兼容服务收拢到同一个本地网关背后，并按统一内存水位智能加载与回收。
- **跨工具延续的全局记忆。** 将屏幕、对话、文件和语音沉淀为本地优先的记忆中枢，通过 MCP 实时提供给 Claude Desktop、Cursor 等 Agent 与 IDE；v0.7 起还将支持家庭多成员与私密/共享空间。

## 与其他方案对比

| 能力 | UnifyMem | 单独使用 Ollama / LM Studio | 云端 AI 助手 |
| :--- | :---: | :---: | :---: |
| 统一内存预算、模型锁定与 LRU 自动回收 | ✅ | 部分 / 需手动 | 不适用 |
| 单一网关纳管 Ollama、oMLX、LM Studio、MLX、ComfyUI 与音视频 | ✅ | 单一引擎 | 仅云端 |
| 多 Mac 算力池化（雷电 / 局域网 / Tailscale） | ✅ | — | — |
| 本地全局记忆中枢（SQLite FTS5 + 向量）+ MCP 服务 | ✅ | — | 存于云端 |
| 数据留在本地网络、零遥测 | ✅ | ✅ | — |

## 核心特性

| | |
| :--- | :--- |
| 🎛 **统一模型控制平面**<br>跨引擎发现、加载、卸载与锁定模型。实时统一内存遥测、内存预算、LRU 淘汰、单飞加载与准入控制，让 Mac 始终保持流畅。 | 🧠 **全局记忆 + MCP**<br>SQLite FTS5 + 向量混合检索、每日摘要、全局上下文简报、长期事实与待办事项。通过 MCP（HTTP 与 stdio）暴露，并支持按请求注入上下文。 |
| 🖥 **多 Mac 集群**<br>通过雷电、局域网或 Tailscale 接入第二台 Mac。自动选择最优节点，也可在请求中指定节点。 | 🎨 **多模态网关**<br>对话、补全、Responses、Anthropic Messages、向量化、重排、语音识别、语音合成、图像与视频生成 —— 统一入口与稳定别名。 |
| 🔒 **隐私优先**<br>默认仅绑定 `127.0.0.1`。写入前自动脱敏密钥，上游 Key 存于 macOS 钥匙串，屏幕采集默认关闭且不落盘截图。 | 🍎 **原生 macOS 体验**<br>基于 Tauri 2 的浅色优先 Apple 风格界面，支持系统深浅色切换、菜单栏托盘、侧边栏导航、`⌘K` 命令面板与 `⌘1`–`⌘6` 快捷键。 |

## 界面预览

| 全局记忆 | 模型与引擎 |
| :---: | :---: |
| <img src="docs/screenshots/memory-light.png" alt="记忆页面：时间线、问答、事实与待办" width="440"> | <img src="docs/screenshots/models-light.png" alt="模型页面：引擎、模型库、磁盘资产与受管进程" width="440"> |
| **多模态演练场** | **集群设备** |
| <img src="docs/screenshots/playground-light.png" alt="演练场：对话、语音、图片与视频" width="440"> | <img src="docs/screenshots/devices-light.png" alt="设备页面：多 Mac 集群" width="440"> |

## 安装

**系统要求：** macOS 14 Sonoma 或更高版本，Apple Silicon（M1 及以上）。建议至少安装一个本地模型引擎（例如 [Ollama](https://ollama.com) 或 [LM Studio](https://lmstudio.ai)）。

1. 前往 [**Releases**](https://github.com/Jacquesxu666/UnifyMem/releases) 下载最新的 `UnifyMem_<version>_aarch64.dmg`。
2. 打开 DMG，将 **UnifyMem.app** 拖入 **Applications（应用程序）**。
3. 启动 UnifyMem，本地网关默认监听 `http://127.0.0.1:11435`。

> [!NOTE]
> 1.0 之前的构建版本可能**未经过 Apple 签名 / 公证**。如果 macOS 提示“已损坏”或“无法打开”，可右键应用 → **打开**，或在终端执行一次清除隔离属性命令：
>
> ```bash
> xattr -dr com.apple.quarantine /Applications/UnifyMem.app
> ```
>
> 请仅对从本仓库 Releases 页面下载的 DMG 执行上述操作。

## 从源码构建

前置依赖：Rust（stable）、Node.js 20+、[pnpm](https://pnpm.io) 10+、Xcode Command Line Tools。

```bash
git clone https://github.com/Jacquesxu666/UnifyMem.git
cd UnifyMem

# 核心 crate 检查与测试（全部使用 mock 上游，不触碰真实模型或钥匙串）
cargo test --workspace

# 桌面端打包（.app + .dmg）
cd apps/desktop
pnpm install
pnpm tauri build

# 可选：用于屏幕记忆的 Apple Vision OCR 辅助工具
../../tools/unifymem-ocr/build.sh
```

打包产物位于 `apps/desktop/src-tauri/target/release/bundle/`。签名与公证步骤见 [docs/RELEASE.md](docs/RELEASE.md)。

## 快速开始

将任意 OpenAI 兼容客户端指向本地网关即可：

```text
Base URL: http://127.0.0.1:11435/v1
API key:  任意非空字符串（除非开启了网关鉴权）
```

```bash
curl http://127.0.0.1:11435/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{
        "model": "fast",
        "messages": [{"role": "user", "content": "用一句话总结我今天的工作。"}],
        "stream": true
      }'
```

```python
from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:11435/v1", api_key="unifymem")
print(client.chat.completions.create(model="coder", messages=[{"role": "user", "content": "你好"}]).choices[0].message.content)
```

**路由别名**让客户端可以使用固定名称调用，同时随时在后台切换底层模型（可在 *Settings → Routes* 编辑）：

| 别名 | 能力 | 别名 | 能力 |
| :--- | :--- | :--- | :--- |
| `text-default`, `fast`, `coder` | 对话 | `stt` | 语音转文字 |
| `vision` | 视觉对话 | `tts` | 文字转语音 |
| `embed` | 向量化 | `image` | 图像生成 |
| `rerank` | 重排 | `video` | 视频生成 |

常用请求头：

- `X-UnifyMem-Memory: off | brief | auto` — 按需将相关记忆注入提示词（默认 `off`），响应头返回 `X-UnifyMem-Memory-Hits`。
- `X-UnifyMem-Node: local | <peer-id>` — 将请求固定到指定集群节点（或使用模型前缀 `peer:<peer-id>/<model>`）。

你也可以直接调用 `GET /v1/models` 返回的任何具体模型 ID。

## MCP 配置

UnifyMem 的全局记忆可通过 HTTP（`http://127.0.0.1:11435/mcp`，JSON-RPC 2.0，默认开启）或 stdio 二进制 `unifymem-mcp` 接入任意 MCP 客户端。

安装 stdio 二进制：`cargo install --path crates/memory --bin unifymem-mcp`（读取 `UNIFYMEM_MEMORY_DB`，默认使用应用数据目录下的 `memory.db`）。

**Claude Desktop** — `~/Library/Application Support/Claude/claude_desktop_config.json`：

```json
{
  "mcpServers": {
    "unifymem": {
      "command": "unifymem-mcp"
    }
  }
}
```

**Cursor** — `~/.cursor/mcp.json`：

```json
{
  "mcpServers": {
    "unifymem": {
      "url": "http://127.0.0.1:11435/mcp"
    }
  }
}
```

提供工具：`memory_search`、`memory_global_brief`、`memory_timeline`、`memory_daily_digest`、`memory_open_loops`、`memory_remember`。详情见 [docs/MCP.md](docs/MCP.md)。

## 系统架构

```mermaid
flowchart LR
    Clients["应用 / Agent / IDE<br/>(OpenAI API / MCP)"] --> Gateway
    Desktop["UnifyMem.app<br/>(Tauri 2 + React)"] --> Gateway
    subgraph Hub["UnifyMem 本地中枢（你的 Mac）"]
        Gateway["unifymem-gateway<br/>axum, :11435"]
        Memory["unifymem-memory<br/>SQLite FTS5 + 向量"]
        Adapters["unifymem-adapters<br/>引擎 / 进程 / OCR"]
        Monitor["unifymem-monitor<br/>统一内存遥测"]
        Core["unifymem-core<br/>配置 / 路由 / 预算"]
        Gateway --> Memory
        Gateway --> Adapters
        Gateway --> Monitor
        Gateway --> Core
    end
    Adapters --> Engines["Ollama · oMLX · LM Studio<br/>llama-server · MLX · ComfyUI · whisper"]
    Gateway <--> Peer["第二台 Mac 节点<br/>(雷电 / 局域网 / Tailscale)"]
```

更多架构细节见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。如需将第二台 Mac 部署为雷电/局域网/Tailscale 副节点，可使用 `scripts/deploy-peer.sh --host <ssh-host> --bind-ip <private-ip>`。

## 隐私承诺

- **默认仅本机监听。** 网关默认绑定 `127.0.0.1:11435`；副节点仅通过你配置的私有链路（雷电桥接、局域网或 Tailscale）通信，绝不暴露至公网。
- **零遥测。** 不上报任何使用数据，也没有云端同步。
- **入库前脱敏。** API Key、Bearer Token、JWT、PEM 私钥、`.env` 密钥与类银行卡号在写入记忆库前会被替换为 `[REDACTED:<type>]`。
- **采集默认关闭。** 屏幕 OCR 与网关对话采集**默认关闭**。OCR 仅在内存中运行、不落盘截图、空闲自动暂停，并跳过密码管理器与无痕浏览窗口。
- **密钥存钥匙串。** 上游 API Key 存储在 macOS Keychain 中，不以明文写入配置文件。
- **数据完全归你所有。** 所有记忆保存在 `~/Library/Application Support/unifymem/` 下的单个 SQLite 文件中，随时可查看、导出或清除。

详情见 [docs/PRIVACY.md](docs/PRIVACY.md) 与 [SECURITY.md](SECURITY.md)。

## 路线图

UnifyMem 正在从“个人算力与记忆中枢”演进为“**家庭上下文中枢（Home Context Hub）**”。

| 版本 | 主题 | 重点 |
| :--- | :--- | :--- |
| ✅ v0.1–v0.4 | 算力中枢 | 多引擎统一纳管、统一内存预算、多 Mac 集群、多模态网关 |
| ✅ v0.5 | 个人记忆 | 屏幕 / 对话 / 文件 / 语音记忆、全局简报、MCP 服务 |
| ✅ **v0.6** | 开源可发布 | Apple 风格 UI 重构、首次引导、统一设置、发布工程与文档 |
| v0.7 | 家庭成员 | 成员与角色、私密 / 共享 / 儿童空间、成员级加密、审计日志 |
| v0.8 | 家庭数据源 | 日历与提醒、家庭文档、相册理解、Home Assistant 联动 |
| v0.9 | 全屋接入 | iPhone / iPad 伴侣应用、Siri 快捷指令、家庭 Web 端、IM 机器人桥接 |
| v1.0 | 主动家庭大脑 | 晨间简报、家庭待办、审批制自动化、插件 SDK、签名自动更新 |

完整规划见 [docs/ROADMAP.md](docs/ROADMAP.md)。

## 参与贡献

欢迎提交 Issue、文档改进、新引擎适配器或 UI 打磨。请先阅读 [CONTRIBUTING.md](CONTRIBUTING.md) 和 [行为准则](CODE_OF_CONDUCT.md)。安全漏洞请勿公开提交，请参阅 [SECURITY.md](SECURITY.md)。

## 开源协议

本项目采用以下双协议之一授权，你可任选其一：

- Apache License, Version 2.0（[LICENSE-APACHE](LICENSE-APACHE)）
- MIT License（[LICENSE-MIT](LICENSE-MIT)）

除非另有明确说明，你向本项目提交的任何贡献均按 Apache-2.0 定义并在上述双协议下授权，不附带额外条款。
