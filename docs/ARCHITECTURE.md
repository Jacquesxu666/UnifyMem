# Architecture

UnifyMem is a Rust workspace of five crates plus a Tauri 2 desktop app. A single process — the **gateway** — owns model routing, memory and cluster federation and is shared by the desktop UI, local apps, agents and (optionally) other Macs.

## Overview

```mermaid
flowchart TB
    subgraph Clients["Clients"]
        UI["UnifyMem.app<br/>Tauri 2 + React"]
        Apps["OpenAI-compatible apps"]
        Agents["MCP clients<br/>Claude, Cursor, agents"]
    end
    subgraph Gateway["unifymem-gateway (127.0.0.1:11435)"]
        OAI["/v1/* OpenAI and Anthropic routes"]
        Unify["/v1/unify/* control plane"]
        MCP["/mcp JSON-RPC"]
        Orch["Orchestrator<br/>aliases, single-flight, admission"]
        Jobs["Async media jobs + SSE"]
        Cluster["Cluster federation"]
        Sweeper["Idle sweeper"]
    end
    Core["unifymem-core<br/>config, routing, budgets, eviction"]
    Monitor["unifymem-monitor<br/>unified memory telemetry"]
    Adapters["unifymem-adapters<br/>engines, supervisor, assets, OCR"]
    Memory["unifymem-memory<br/>SQLite FTS5 + vectors, MCP"]
    Engines["Ollama, oMLX, LM Studio, llama-server,<br/>MLX, ComfyUI, whisper-server, workers"]
    Peer["Peer Mac gateway<br/>Thunderbolt / LAN / Tailscale"]

    UI --> Gateway
    Apps --> OAI
    Agents --> MCP
    OAI --> Orch
    Orch --> Adapters --> Engines
    Orch --> Core
    Orch --> Monitor
    Orch --> Memory
    MCP --> Memory
    Unify --> Core
    Cluster <--> Peer
    Jobs --> Adapters
```

## Crates

| Crate | Responsibility |
| :--- | :--- |
| `unifymem-core` | Pure types and policy: TOML config (`~/Library/Application Support/unifymem/config.toml`), `Capability`, `EngineKind`, `ModelRecord`, `RouteAlias`, `MemoryBudget`, `PinPolicy`, LRU eviction planner, `Profile` presets, `PeerNodeConfig` and best-node selection, `SecretStore` abstraction. No I/O-heavy dependencies. |
| `unifymem-monitor` | Reads unified memory pressure, wired/compressed memory and per-process footprints via `sysctl`, `vm_stat`, `lsof`, `ps`. Safe stubs on non-macOS so the workspace builds and tests anywhere. |
| `unifymem-adapters` | `EngineAdapter` trait (list / load / unload / invoke) with adapters per engine, service fingerprinting on known ports, `ProcessSupervisor` for managed workers, `AssetInventory` disk scanner, and the wrapper around the Swift Apple Vision OCR helper. |
| `unifymem-memory` | Memory store on SQLite (WAL + FTS5) with an embedding table for hybrid search, redaction, frame deduplication, distillation into daily digests and the global brief, facts and open loops, watched folders, and the MCP handler shared by HTTP and the `unifymem-mcp` stdio binary. |
| `unifymem-gateway` | `axum` server and binary. OpenAI-compatible routes (`/v1/chat/completions`, `/v1/completions`, `/v1/responses`, `/v1/messages`, `/v1/embeddings`, `/v1/rerank`, `/v1/audio/*`, `/v1/images/generations`, `/v1/videos`, `/v1/models`), the `/v1/unify/*` control plane, `/mcp`, cluster federation, jobs, metrics and the background memory worker. |

The desktop app (`apps/desktop`) is a React + Tailwind frontend in a Tauri 2 shell (`apps/desktop/src-tauri`) that embeds and supervises the gateway and provides the menu-bar tray. It talks to the gateway exclusively over `http://127.0.0.1:11435`, enforced by its Content Security Policy.

`tools/unifymem-ocr` is a small Swift binary using Apple Vision for in-memory text recognition of the frontmost window, used only when screen memory is enabled.

## Request lifecycle (chat)

1. A client sends `POST /v1/chat/completions` with `model: "coder"`.
2. The orchestrator resolves the alias to candidate models and, if a cluster is configured, picks a node (local or peer) based on free unified memory, residency and explicit `X-UnifyMem-Node` pins.
3. Admission control checks the memory budget; if needed the eviction planner unloads least-recently-used, unpinned models.
4. The single-flight loader ensures concurrent requests trigger only one model load.
5. If `X-UnifyMem-Memory` is `brief` or `auto`, relevant memory is prepended as system context.
6. The request is proxied to the engine; streaming responses are passed through chunk by chunk.
7. Metrics are recorded; if chat capture is enabled, the redacted exchange is queued for the memory worker.

## Memory pipeline

```mermaid
flowchart LR
    Screen["Screen OCR<br/>(opt-in)"] --> Redact
    Chat["Gateway chats<br/>(opt-in)"] --> Redact
    Files["Watched folders"] --> Redact
    Manual["memory_remember / API"] --> Redact
    Redact["Redactor"] --> Dedup["Dedup"] --> DB[("SQLite<br/>FTS5 + vectors")]
    DB --> Worker["Background worker<br/>embed + distill"]
    Worker --> DB
    DB --> Search["Hybrid search"]
    DB --> Brief["Global brief / daily digest"]
```

Embedding and distillation run in the background, preferring a cluster peer when configured, then local models, then deterministic extractive summaries — so memory keeps working with no model loaded.

## Multi-Mac cluster

Each Mac runs its own gateway. The primary keeps a list of peers (`[[peers]]` in config: `id`, `name`, `base_url`, `role`, `transport`, `enabled`, optional Keychain `api_key_ref`). Peers are typically reached over a Thunderbolt bridge (lowest latency), the LAN, or Tailscale. Requests can be placed automatically or pinned with `X-UnifyMem-Node: <peer-id>` / `peer:<peer-id>/<model>`. Peer gateways should bind only to the private interface they are reached on.

## Target architecture (v0.7 – v1.0)

The Home Context Hub adds a **family layer** (members, roles, private / shared / kids spaces, device tokens, audit) between access and memory, per-member encrypted memory partitions, new **context sources** (calendar, household documents, photos, smart home) and new **access surfaces** (iOS companion, Siri, home web client, chat-bot bridge). See [ROADMAP.md](ROADMAP.md).
