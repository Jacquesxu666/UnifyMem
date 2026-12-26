# Changelog

All notable changes to UnifyMem are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Before 1.0, minor versions may contain breaking changes.

## [Unreleased]

## [0.6.0] - 2026-12-26

Theme: **ready to ship** — first public release kit.

### Added
- Apple-style, light-first UI redesign that follows the system appearance (light / dark / system), with a translucent sidebar of six sections: Overview, Memory, Models, Playground, Devices, Settings.
- `⌘K` command palette and `⌘1`–`⌘6` section shortcuts.
- First-run onboarding and a unified Settings page (appearance, routes, gateway & API, privacy, MCP, integrations).
- Skeleton loading states, explanatory empty states and macOS-style confirmation dialogs for destructive actions.
- GitHub release kit: rewritten README with light/dark screenshots, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, issue and PR templates.
- GitHub Actions CI (`cargo test --workspace`, desktop `pnpm build`) and a tag-triggered release workflow producing an Apple Silicon DMG draft.
- Documentation: `docs/ARCHITECTURE.md`, `docs/MCP.md`, `docs/PRIVACY.md`, `docs/ROADMAP.md`.

### Changed
- Console, Models and Assets merged into a single **Models** section; Cluster renamed to **Devices**.
- Workspace version bumped to `0.6.0`.

### Removed
- Mock data shown during startup.

## [0.5.0]

Theme: **personal memory** — Global Memory & Context Hub.

### Added
- `unifymem-memory` crate: local SQLite (WAL + FTS5) + vector hybrid search with recency decay, secret redaction before write, frame deduplication, global context brief and daily digest distillation, facts, open loops and watched folders.
- MCP server over HTTP (`POST /mcp`, JSON-RPC 2.0) and stdio (`unifymem-mcp`) with tools `memory_search`, `memory_global_brief`, `memory_timeline`, `memory_daily_digest`, `memory_open_loops`, `memory_remember`.
- `/v1/unify/memory/*` gateway endpoints and per-request context injection via `X-UnifyMem-Memory: off | brief | auto`.
- Opt-in Apple Vision OCR screen perception helper (`tools/unifymem-ocr`): in-memory only, idle pause, excluded-app blocklist.
- Background embedding and distillation can be offloaded to a cluster peer, with local and extractive fallbacks.
- Global Memory tab in the desktop app.

## [0.4.0]

Theme: **multi-Mac cluster**.

### Added
- Cluster federation across Macs over Thunderbolt, LAN or Tailscale: peer configuration, cluster snapshots and best-node placement.
- Per-request node pinning via `X-UnifyMem-Node` and `peer:<id>/<model>` model prefix.
- Peer management endpoints (`/v1/unify/cluster/*`) and Cluster view in the desktop app.
- Release and signing guide (`docs/RELEASE.md`).

## [0.3.0]

Theme: **multimodal gateway**.

### Added
- Unified invocation across modalities: embeddings, rerank, speech-to-text, text-to-speech, voices, image and video generation.
- Async media jobs with server-sent events and artifact downloads.
- Route aliases (`text-default`, `fast`, `coder`, `vision`, `embed`, `rerank`, `stt`, `tts`, `image`, `video`) with fallback on error.
- Multimodal Playground (chat, speech, image, video) in the desktop app.
- OpenAI Responses and Anthropic Messages compatible endpoints.

## [0.2.0]

Theme: **model assets and workers**.

### Added
- Capability registry and service fingerprinting for local engines.
- Subprocess supervisor for managed workers (start / stop).
- Disk asset inventory scanner and Model Library.
- macOS Keychain secret storage for upstream API keys.
- Profiles (e.g. coding / media / quiet), pin policies and LRU eviction planning.
- Idle sweeper, single-flight loader, admission control and request metrics.

## [0.1.0]

Theme: **unified memory control plane**.

### Added
- Rust workspace with `unifymem-core`, `unifymem-monitor`, `unifymem-adapters` and `unifymem-gateway`.
- Real macOS unified memory telemetry (`sysctl`, `vm_stat`, `lsof`, `ps`).
- Engine adapters for Ollama, LM Studio, `llama-server`, MLX, ComfyUI and OpenAI-compatible servers.
- Streaming-safe OpenAI-compatible local gateway on `127.0.0.1:11435`.
- Tauri 2 desktop console with menu-bar tray.
- Dual license: MIT OR Apache-2.0.

[Unreleased]: https://github.com/Jacquesxu666/UnifyMem/compare/v0.6.0...HEAD
[0.6.0]: https://github.com/Jacquesxu666/UnifyMem/releases/tag/v0.6.0
