# Contributing to UnifyMem

Thanks for your interest in UnifyMem! This guide covers how to set up a development environment, how the repository is organised and what we expect from a pull request.

By participating you agree to follow our [Code of Conduct](CODE_OF_CONDUCT.md). Security issues must **not** be filed as public issues — see [SECURITY.md](SECURITY.md).

## Development setup

Requirements:

- macOS 14+ on Apple Silicon (core crates also compile on Linux with stubbed telemetry, but the app targets macOS)
- Rust stable (`rustup default stable`) with `rustfmt` and `clippy`
- Node.js 20+ and [pnpm](https://pnpm.io) 10+
- Xcode Command Line Tools (`xcode-select --install`) — needed for Tauri and the Swift OCR helper

```bash
git clone https://github.com/Jacquesxu666/UnifyMem.git
cd UnifyMem
cargo test --workspace            # core crates
cd apps/desktop && pnpm install    # desktop frontend
pnpm tauri dev                     # run the app with hot reload
```

A local engine such as Ollama or LM Studio is useful for manual testing but **not** required for the test suite.

## Repository layout

| Path | Package | Responsibility |
| :--- | :--- | :--- |
| `crates/core` | `unifymem-core` | Config loader, capabilities, engine kinds, model records, route aliases, memory budgets, pin policy, LRU eviction planner, profiles, cluster placement |
| `crates/monitor` | `unifymem-monitor` | macOS unified memory telemetry (`sysctl`, `vm_stat`, `lsof`, `ps`) with non-macOS stubs |
| `crates/adapters` | `unifymem-adapters` | `EngineAdapter` trait and engine adapters, service fingerprinting, process supervisor, disk asset inventory, screen perception wrapper |
| `crates/memory` | `unifymem-memory` | SQLite FTS5 + vector memory, redaction, digests, MCP server and the `unifymem-mcp` stdio binary |
| `crates/gateway` | `unifymem-gateway` | `axum` gateway (`:11435`): OpenAI-compatible routes, `/v1/unify/*`, `/mcp`, cluster federation, jobs, metrics |
| `apps/desktop` | `@unifymem/desktop` | Tauri 2 + React + Tailwind desktop app; Rust shell in `apps/desktop/src-tauri` |
| `tools/unifymem-ocr` | — | Swift Apple Vision OCR helper (`build.sh`, `--self-test`) |
| `scripts/` | — | `smoke.sh` gateway self-check and deployment helpers |
| `docs/` | — | Architecture, MCP, privacy, roadmap and release docs |

## Tests and checks

```bash
# Rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Desktop frontend (type-check + production build)
cd apps/desktop
pnpm build

# Optional
./tools/unifymem-ocr/build.sh && ./tools/unifymem-ocr/bin/unifymem-ocr --self-test
./scripts/smoke.sh                 # read-only checks against a running gateway
```

Test policy:

- Unit and integration tests use **mock upstreams only**. They must never load real models, touch the user's Keychain, read real memory databases or require network access.
- New behaviour needs a test; bug fixes should come with a regression test where practical.
- `scripts/smoke.sh --live` exercises real engines and is for manual verification only.

## Code style

- Rust: `cargo fmt` formatting, no new `clippy` warnings, `thiserror` for library errors, `tracing` for logs. Never log secrets or raw memory contents.
- TypeScript/React: strict TypeScript, functional components, Tailwind utilities. Follow the v0.6 design language — light-first, system blue `#007AFF` accent, 8px grid, 12px card radius, SF Pro type scale, 1.5px line icons, no neon or gradients.
- Keep the gateway bound to `127.0.0.1` by default; any new network surface needs a privacy review in the PR description.
- Commits: short imperative subject (`gateway: add rerank fallback`), body explaining *why*.

## Pull request checklist

- [ ] The change is focused and described clearly (what, why, how tested)
- [ ] `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets` pass
- [ ] `cargo test --workspace` passes
- [ ] `pnpm build` in `apps/desktop` passes (if the frontend changed)
- [ ] Tests added or updated
- [ ] Docs / README / `CHANGELOG.md` (`[Unreleased]`) updated where relevant
- [ ] Screenshots attached for UI changes (light **and** dark)
- [ ] No secrets, personal paths, hostnames or IP addresses committed

## License

UnifyMem is dual-licensed under MIT OR Apache-2.0. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
