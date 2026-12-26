# Security Policy

UnifyMem stores personal context and controls local AI runtimes, so we take security reports seriously.

## Supported versions

UnifyMem is pre-1.0. Security fixes are made on the latest minor release only.

| Version | Supported |
| :--- | :---: |
| 0.6.x | ✅ |
| < 0.6 | ❌ |

## Reporting a vulnerability

**Please do not open a public issue, discussion or pull request for security problems.**

Report privately through GitHub's [**Report a vulnerability**](https://github.com/Jacquesxu666/UnifyMem/security/advisories/new) (Security → Advisories). Include:

- affected version and macOS version
- a description of the issue and its impact
- steps to reproduce or a proof of concept
- any suggested fix

We aim to acknowledge reports within **3 business days**, provide an assessment within **10 business days**, and coordinate a fix and disclosure date with you. We are happy to credit reporters in the release notes.

## Threat model

UnifyMem is **local-first**: it is designed to run on a Mac you control, serving clients on the same machine or on networks you trust.

In scope:

- The gateway being reachable from beyond its intended binding (default `127.0.0.1:11435`), or authentication bypass when gateway auth is enabled
- Cross-origin or DNS-rebinding attacks from a web page against the local gateway or MCP endpoint
- Secrets reaching the memory database, logs or MCP responses despite redaction
- Screen capture recording excluded apps (password managers, private browsing) or writing images to disk
- Leakage of Keychain-stored upstream credentials
- Path traversal in artifact, asset or watched-folder handling
- Command injection via worker / supervisor configuration
- Cluster peers being able to act beyond the configured trust relationship

Out of scope:

- Attacks that require an already-compromised macOS user account or root access
- Exposing the gateway to the public internet against documentation
- Vulnerabilities in third-party engines (Ollama, LM Studio, etc.) — please report those upstream
- Model output content (prompt injection results in harmful text, hallucinations) unless it leads to a concrete security impact in UnifyMem itself

## Built-in protections

- **Loopback by default.** The primary gateway binds to `127.0.0.1`. Peers should be reached only over a Thunderbolt bridge, LAN or Tailscale — never `0.0.0.0` on an untrusted network.
- **Redact before store.** API keys (`sk-…`, `ghp_…`, `xoxb-…`, `AIza…` and similar), bearer tokens, JWTs, PEM private keys, `.env`-style secrets and card-like numbers are replaced with `[REDACTED:<type>]` before writing to SQLite.
- **Keychain.** Upstream API keys are stored in the macOS Keychain, never in plain-text TOML.
- **Opt-in capture.** Screen OCR and gateway chat capture are off by default; OCR runs in memory only, pauses when idle and respects an excluded-app list.
- **Strict CSP** in the desktop webview, limited to the local gateway.

## Hardening tips for users

- Keep the gateway on loopback unless you need LAN access; if you do, enable gateway auth and prefer Tailscale.
- Review *Settings → Privacy* and the excluded-app list before enabling screen memory.
- Use *Memory → Purge* to remove data you no longer want kept.
