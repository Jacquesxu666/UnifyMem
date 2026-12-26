# MCP integration

UnifyMem exposes its local Global Memory to any [Model Context Protocol](https://modelcontextprotocol.io) client — Claude Desktop, Cursor, Windsurf, Zed, custom agents — so they can search your context, read your daily brief and remember new facts. Everything stays on your Mac.

- Protocol: JSON-RPC 2.0, MCP protocol version `2024-11-05`
- Methods: `initialize`, `tools/list`, `tools/call`
- Transports: **HTTP** (served by the gateway) and **stdio** (`unifymem-mcp` binary)

## Transports

### HTTP (enabled by default)

```
POST http://127.0.0.1:11435/mcp
Content-Type: application/json
```

Available whenever UnifyMem.app (or `unifymem-gateway`) is running. It can be disabled in *Settings → MCP*. Use this for clients that support URL-based MCP servers.

### stdio

`unifymem-mcp` speaks newline-delimited JSON-RPC over stdin/stdout and opens the memory database directly, so it works even when the gateway is not running.

Install it from source:

```bash
cargo install --path crates/memory --bin unifymem-mcp
# installs to ~/.cargo/bin/unifymem-mcp
```

Environment:

| Variable | Default | Purpose |
| :--- | :--- | :--- |
| `UNIFYMEM_MEMORY_DB` | `~/Library/Application Support/unifymem/memory.db` | Path to the memory database |

## Client configuration

### Claude Desktop

`~/Library/Application Support/Claude/claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "unifymem": {
      "command": "unifymem-mcp"
    }
  }
}
```

If Claude Desktop cannot find the binary, use the absolute path (for example `"/Users/<you>/.cargo/bin/unifymem-mcp"`).

### Cursor

`~/.cursor/mcp.json` (global) or `.cursor/mcp.json` (per project):

```json
{
  "mcpServers": {
    "unifymem": {
      "url": "http://127.0.0.1:11435/mcp"
    }
  }
}
```

Or the stdio form:

```json
{
  "mcpServers": {
    "unifymem": {
      "command": "unifymem-mcp",
      "env": { "UNIFYMEM_MEMORY_DB": "/Users/<you>/Library/Application Support/unifymem/memory.db" }
    }
  }
}
```

### Other clients

Any client that supports either stdio commands or HTTP JSON-RPC endpoints works with the same values.

## Tools

| Tool | Purpose | Arguments |
| :--- | :--- | :--- |
| `memory_search` | Hybrid search (FTS5 BM25 + embeddings + recency) | `query` (required), source filters (`screen`, `chat`, `file`, `audio`, `manual`), `since_ms`, `limit` (default 10) |
| `memory_global_brief` | Concise Markdown brief: pinned facts, open loops, active projects, last 24h | `project`, `max_chars` (default 2500) |
| `memory_timeline` | Chronological activity events | `date` (`YYYY-MM-DD`), `source`, `app`, `limit` (default 25) |
| `memory_daily_digest` | Daily digest for a date (generated deterministically if missing) | `date` (defaults to today) |
| `memory_open_loops` | Unresolved tasks and follow-ups | `status` (`open` \| `done` \| `dismissed` \| `all`), `limit` |
| `memory_remember` | Store a fact, event or open loop (secrets auto-redacted) | `content` (required), `kind` (`fact` \| `event` \| `open_loop`), `category`, `tags`, `pinned`, `due_hint`, `project_hint` |

## Testing by hand

```bash
# HTTP
curl -s http://127.0.0.1:11435/mcp \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'

curl -s http://127.0.0.1:11435/mcp \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"memory_search","arguments":{"query":"invoice","limit":5}}}'

# stdio
echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' | unifymem-mcp
```

## Context injection without MCP

Clients that only speak the OpenAI API can still benefit from memory: send `X-UnifyMem-Memory: brief` (global brief) or `auto` (search-based) with a chat request to `http://127.0.0.1:11435/v1/chat/completions`. The response header `X-UnifyMem-Memory-Hits` reports how many memory items were injected. The default is `off`.

## Privacy notes

- `memory_remember` and all ingestion paths redact secrets before writing.
- The HTTP endpoint is only reachable on loopback unless you deliberately bind the gateway elsewhere. MCP clients get the same access you have — only connect agents you trust.
- From v0.7, MCP access will be scoped per family member and per device token. See [ROADMAP.md](ROADMAP.md).
