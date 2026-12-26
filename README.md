<div align="center">

<img src="assets/brand/unifymem-icon-1024.png" alt="UnifyMem icon" width="128" height="128">

# UnifyMem

**The private AI brain for your home.**

One Mac runs your models, remembers your context, and serves a local AI to every device in the house — your data never leaves home.

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Platform: macOS 14+ Apple Silicon](https://img.shields.io/badge/platform-macOS%2014%2B%20%C2%B7%20Apple%20Silicon-black?logo=apple)](#install)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange?logo=rust)](https://www.rust-lang.org/)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri)](https://tauri.app/)
[![CI](https://github.com/Jacquesxu666/UnifyMem/actions/workflows/ci.yml/badge.svg)](.github/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Jacquesxu666/UnifyMem?color=007AFF)](https://github.com/Jacquesxu666/UnifyMem/releases)

[English](README.md) · [简体中文](README.zh-CN.md) · [Install](#install) · [Quick start](#quick-start) · [MCP](#mcp-setup) · [Architecture](#architecture) · [Roadmap](#roadmap)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/overview-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/overview-light.png">
  <img alt="UnifyMem Overview: memory pressure, cluster summary, active models and today's brief" src="docs/screenshots/overview-light.png" width="900">
</picture>

</div>

---

## Why UnifyMem

- **Bring your own compute.** Models and memory run on the same hub on your Apple Silicon Mac. No cloud account, no per-token bill, no data leaving your network.
- **One endpoint for everything.** Ollama, oMLX, LM Studio, `llama-server`, MLX, ComfyUI, `whisper-server` and any OpenAI-compatible server sit behind a single OpenAI-compatible API, with unified-memory–aware loading and eviction.
- **Context that follows you.** A local-first memory hub (screen, chats, files, voice) is exposed to every agent and IDE through MCP, and — from v0.7 — to every member of your family, each with a private space.

## How UnifyMem compares

| Capability | UnifyMem | Standalone Ollama / LM Studio | Cloud AI Assistants |
| :--- | :---: | :---: | :---: |
| Unified memory budget, pinning & LRU eviction | ✅ | Partial / manual | N/A |
| Single gateway across Ollama, oMLX, LM Studio, MLX, ComfyUI & audio | ✅ | Single engine | Cloud only |
| Multi-Mac cluster pooling (Thunderbolt / LAN / Tailscale) | ✅ | — | — |
| Local global memory hub (SQLite FTS5 + vectors) + MCP server | ✅ | — | Cloud-stored |
| Data stays on your network, zero telemetry | ✅ | ✅ | — |

## Features

| | |
| :--- | :--- |
| 🎛 **Unified model control plane**<br>Discover, load, unload and pin models across engines. Live unified-memory telemetry, memory budgets, LRU eviction, single-flight loading and admission control keep the Mac responsive. | 🧠 **Global memory + MCP**<br>SQLite FTS5 + vector hybrid search, daily digests, a global context brief, facts and open loops. Exposed over MCP (HTTP and stdio) and optional per-request context injection. |
| 🖥 **Multi-Mac cluster**<br>Pool a second Mac over Thunderbolt, LAN or Tailscale. Route requests to the best node automatically, or pin a node per request. | 🎨 **Multimodal gateway**<br>Chat, completions, Responses, Anthropic Messages, embeddings, rerank, speech-to-text, text-to-speech, image and video generation — one base URL, stable aliases. |
| 🔒 **Privacy-first**<br>Binds to `127.0.0.1` by default. Secrets are redacted before storage, upstream keys live in the macOS Keychain, screen capture is opt-in and never writes screenshots to disk. | 🍎 **Native macOS app**<br>A light-first, system-styled Tauri 2 app with a menu-bar tray, sidebar navigation, a `⌘K` command palette and `⌘1`–`⌘6` shortcuts. |

## Screenshots

| Memory | Models |
| :---: | :---: |
| <img src="docs/screenshots/memory-light.png" alt="Memory: timeline, ask, facts and open loops" width="440"> | <img src="docs/screenshots/models-light.png" alt="Models: engines, library, disk assets and workers" width="440"> |
| **Playground** | **Devices** |
| <img src="docs/screenshots/playground-light.png" alt="Playground: chat, speech, image and video" width="440"> | <img src="docs/screenshots/devices-light.png" alt="Devices: multi-Mac cluster" width="440"> |

## Install

**Requirements:** macOS 14 Sonoma or later on Apple Silicon (M1 or newer). At least one local engine (for example [Ollama](https://ollama.com) or [LM Studio](https://lmstudio.ai)) is recommended.

1. Download the latest `UnifyMem_<version>_aarch64.dmg` from [**Releases**](https://github.com/Jacquesxu666/UnifyMem/releases).
2. Open the DMG and drag **UnifyMem.app** into **Applications**.
3. Launch UnifyMem. The gateway starts on `http://127.0.0.1:11435`.

> [!NOTE]
> Pre-1.0 builds may be **unsigned / not notarized**. If macOS says the app "is damaged" or "cannot be opened", either right-click the app → **Open**, or clear the quarantine flag once:
>
> ```bash
> xattr -dr com.apple.quarantine /Applications/UnifyMem.app
> ```
>
> Only do this for a DMG you downloaded from this repository's Releases page.

## Build from source

Prerequisites: Rust (stable), Node.js 20+, [pnpm](https://pnpm.io) 10+, Xcode Command Line Tools.

```bash
git clone https://github.com/Jacquesxu666/UnifyMem.git
cd UnifyMem

# Core crates: check and test (mock upstreams only — never touches live models or Keychain)
cargo test --workspace

# Desktop app (.app + .dmg)
cd apps/desktop
pnpm install
pnpm tauri build

# Optional: Apple Vision OCR helper for opt-in screen memory
../../tools/unifymem-ocr/build.sh
```

Bundles land in `apps/desktop/src-tauri/target/release/bundle/`. See [docs/RELEASE.md](docs/RELEASE.md) for signing and notarization.

## Quick start

Point any OpenAI-compatible client at the local gateway:

```text
Base URL: http://127.0.0.1:11435/v1
API key:  any non-empty string (unless you enable gateway auth)
```

```bash
curl http://127.0.0.1:11435/v1/chat/completions \
  -H "Content-Type: application/json" \
  -d '{
        "model": "fast",
        "messages": [{"role": "user", "content": "Summarise my day in one sentence."}],
        "stream": true
      }'
```

```python
from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:11435/v1", api_key="unifymem")
print(client.chat.completions.create(model="coder", messages=[{"role": "user", "content": "Hello"}]).choices[0].message.content)
```

**Aliases** give clients stable names while you swap models underneath (edit them in *Settings → Routes*):

| Alias | Capability | Alias | Capability |
| :--- | :--- | :--- | :--- |
| `text-default`, `fast`, `coder` | Chat | `stt` | Speech-to-text |
| `vision` | Vision chat | `tts` | Text-to-speech |
| `embed` | Embeddings | `image` | Image generation |
| `rerank` | Rerank | `video` | Video generation |

Useful request headers:

- `X-UnifyMem-Memory: off | brief | auto` — inject relevant memory into the prompt (default `off`). The response reports `X-UnifyMem-Memory-Hits`.
- `X-UnifyMem-Node: local | <peer-id>` — pin a request to a cluster node (or prefix the model: `peer:<peer-id>/<model>`).

You can also call any concrete model ID returned by `GET /v1/models`.

## MCP setup

UnifyMem's memory is available to any MCP client, either over HTTP (`http://127.0.0.1:11435/mcp`, JSON-RPC 2.0, enabled by default) or through the stdio binary `unifymem-mcp`.

Install the stdio binary with `cargo install --path crates/memory --bin unifymem-mcp` (it reads `UNIFYMEM_MEMORY_DB`, defaulting to the app's `memory.db`).

**Claude Desktop** — `~/Library/Application Support/Claude/claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "unifymem": {
      "command": "unifymem-mcp"
    }
  }
}
```

**Cursor** — `~/.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "unifymem": {
      "url": "http://127.0.0.1:11435/mcp"
    }
  }
}
```

Tools: `memory_search`, `memory_global_brief`, `memory_timeline`, `memory_daily_digest`, `memory_open_loops`, `memory_remember`. Full details in [docs/MCP.md](docs/MCP.md).

## Architecture

```mermaid
flowchart LR
    Clients["Apps, agents, IDEs<br/>(OpenAI API / MCP)"] --> Gateway
    Desktop["UnifyMem.app<br/>(Tauri 2 + React)"] --> Gateway
    subgraph Hub["UnifyMem hub (your Mac)"]
        Gateway["unifymem-gateway<br/>axum, :11435"]
        Memory["unifymem-memory<br/>SQLite FTS5 + vectors"]
        Adapters["unifymem-adapters<br/>engines, workers, OCR"]
        Monitor["unifymem-monitor<br/>unified-memory telemetry"]
        Core["unifymem-core<br/>config, routing, budgets"]
        Gateway --> Memory
        Gateway --> Adapters
        Gateway --> Monitor
        Gateway --> Core
    end
    Adapters --> Engines["Ollama · oMLX · LM Studio<br/>llama-server · MLX · ComfyUI · whisper"]
    Gateway <--> Peer["Second Mac<br/>(Thunderbolt / LAN / Tailscale)"]
```

Read more in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). To deploy a second Mac as a peer node over Thunderbolt, LAN, or Tailscale, use `scripts/deploy-peer.sh --host <ssh-host> --bind-ip <private-ip>`.

## Privacy promise

- **Local by default.** The gateway listens on `127.0.0.1:11435`. Peers are reached only over links you configure (Thunderbolt bridge, LAN or Tailscale); nothing is exposed to the public internet.
- **No telemetry.** UnifyMem does not phone home. There is no cloud sync.
- **Redact before store.** API keys, bearer tokens, JWTs, PEM keys, `.env` secrets and card-like numbers are replaced with `[REDACTED:<type>]` before anything reaches the memory database.
- **Opt-in capture.** Screen OCR and gateway chat capture are **off** by default. Screen OCR runs in memory, writes no screenshots, pauses when idle and skips password managers and private browsing windows.
- **Keychain for secrets.** Upstream API keys are stored in the macOS Keychain, never in plain-text config.
- **You own the data.** Memory lives in a single SQLite file under `~/Library/Application Support/unifymem/` that you can inspect, export or purge at any time.

See [docs/PRIVACY.md](docs/PRIVACY.md) and [SECURITY.md](SECURITY.md).

## Roadmap

UnifyMem is growing from a personal compute + memory hub into a **Home Context Hub**.

| Version | Theme | Highlights |
| :--- | :--- | :--- |
| ✅ v0.1–v0.4 | Compute hub | Multi-engine control, unified memory budgets, multi-Mac cluster, multimodal gateway |
| ✅ v0.5 | Personal memory | Screen / chat / file / voice memory, global brief, MCP |
| ✅ **v0.6** | Ready to ship | Apple-style UI redesign, onboarding, unified settings, release kit |
| v0.7 | Family members | Members, roles, private / shared / kids spaces, per-member encryption, audit log |
| v0.8 | Family sources | Calendar & reminders, household documents, photo understanding, Home Assistant |
| v0.9 | Every device | iPhone / iPad companion, Siri shortcuts, home web client, chat-bot bridge |
| v1.0 | Proactive home brain | Morning briefings, family to-dos, approval-gated automations, plugin SDK, signed auto-updates |

Details in [docs/ROADMAP.md](docs/ROADMAP.md).

## Contributing

Contributions are welcome — bug reports, docs, adapters for new engines and UI polish alike. Please read [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md). Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

---

[阅读简体中文说明 (README.zh-CN.md) →](README.zh-CN.md)
