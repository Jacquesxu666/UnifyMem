# Privacy

UnifyMem is built to be the AI brain of a home, which means it will eventually know a lot about you and your family. This document explains what it stores, where, and how you stay in control.

## Principles

1. **Local-first.** Models, memory and control plane run on hardware you own. There is no UnifyMem cloud.
2. **Opt-in capture.** Anything that observes you (screen, chats) is off until you turn it on.
3. **Minimise and redact.** Secrets are removed before storage; screenshots are never written.
4. **You own the data.** One inspectable SQLite file, exportable and purgeable at any time.
5. **No telemetry.** UnifyMem makes no analytics, crash-reporting or update calls on its own.

## What is stored, and where

| Data | Location | Default |
| :--- | :--- | :--- |
| Configuration (engines, aliases, peers, profiles) | `~/Library/Application Support/unifymem/config.toml` | Created on first run |
| Memory (events, facts, open loops, digests, embeddings) | `~/Library/Application Support/unifymem/memory.db` | Empty until a source is enabled or you add memories |
| Upstream API keys | macOS Keychain | Only if you add one |
| Media job artifacts (images, audio, video) | Application support directory | Only when you generate media |

## Capture sources

| Source | Default | Notes |
| :--- | :--- | :--- |
| Screen OCR | **Off** | Apple Vision text recognition in memory; no image files; pauses when idle; skips an excluded-app list (password managers, Keychain Access, System Settings, private/incognito browser windows). |
| Gateway chat capture | **Off** | Stores redacted prompts/responses that pass through the gateway. |
| Watched folders | **None** | Only folders you add. |
| Manual / MCP `memory_remember` | On demand | Redacted before storage. |

## Redaction

Before any text enters the database it is scanned and the following are replaced with `[REDACTED:<type>]`:

- API keys and tokens (OpenAI-style `sk-…`, GitHub `ghp_…`, Slack `xox…`, Google `AIza…`, UnifyMem keys and similar)
- `Authorization: Bearer …` headers and JWTs
- PEM private keys
- `.env`-style `SECRET=…` / `PASSWORD=…` assignments
- Card-like numbers

Redaction is best-effort pattern matching. Keep sensitive apps on the excluded list and review memory regularly.

## Network exposure

- The gateway binds to `127.0.0.1:11435` by default — reachable only from the same Mac.
- Additional Macs in a cluster should be connected over a Thunderbolt bridge, a trusted LAN or Tailscale, with each gateway bound to that private interface. Never bind to `0.0.0.0` on untrusted networks or expose the port to the internet.
- Requests to cloud/OpenAI-compatible upstreams happen only if **you** configure such an upstream.

## Your controls

- *Settings → Privacy*: toggle capture sources, edit excluded apps, choose memory injection defaults.
- *Memory*: browse the timeline, delete individual events and facts, or purge everything.
- *Settings → MCP*: disable the HTTP MCP endpoint.
- The memory database is a regular SQLite file: back it up, inspect it with any SQLite tool, or delete it.

## Coming with family support (v0.7+)

- Per-member private spaces, a shared family space and parent-managed kids spaces
- Per-member database encryption (SQLCipher with keys in the Keychain)
- Audit log of who queried which memories, when
- Export and deletion restricted to the data owner
- Face recognition in photo understanding **off** by default; elder-care features only with the person's consent

See [ROADMAP.md](ROADMAP.md) and [SECURITY.md](../SECURITY.md).
