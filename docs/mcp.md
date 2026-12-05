# MCP server (`simpylink mcp`)

`simpylink mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io/) server
over stdio (#231). An MCP client (an AI assistant or an IDE) starts it as a child
process and talks JSON-RPC 2.0, one message per line. Only protocol messages are
written to stdout.

## Client configuration

```json
{
  "mcpServers": {
    "simpylink": { "command": "simpylink", "args": ["mcp"] }
  }
}
```

Use the full path of the `simpylink` executable if it is not on `PATH`. Set
`SIMPYLINK_PYTHON` in the server's environment if Python 3.10+ is not found
automatically.

## Protocol versions

| Revision | How the client starts |
|---|---|
| `2026-07-28` | No handshake; each request carries `_meta["io.modelcontextprotocol/protocolVersion"]`. `server/discover` lists the supported revisions. |
| `2025-11-25`, `2025-06-18`, `2025-03-26` | `initialize` handshake; the server answers with the client's revision. |

A request whose `_meta` names another revision gets error `-32022` with
`data.supported` and `data.requested`. `ping` is answered for older clients.

## Tools

All paths are absolute. Models are simpylink `.json` files or Simulink `.slx` files
(read with the same importer as the GUI). No tool overwrites an existing file.

| Tool | Arguments | Result |
|---|---|---|
| `list_blocks` | – | Block types with library, description, port counts and parameters (name, label, default). |
| `validate_model` | `model_path` | `ok`, diagnostics (severity, code, message, block SID), block and state counts, logged channel names. |
| `generate_python` | `model_path`, optional `output_path` | The generated script (`source`), or the path it was written to. |
| `simulate` | `model_path`, optional `max_points` (2–10000, default 200), `timeout_s` (default 300), `python` | Sample count, down-sampled `time`, and per channel `min`, `max`, `final` (from all samples) and down-sampled `values`. Non-finite values are `null`. |
| `import_slx` | `slx_path`, `output_path` | Writes the model JSON; returns the import report lines. |
| `export_slx` | `model_path` (`.json`), `output_path` | Writes a new SLX package. |

A tool that fails returns `isError: true` with the reason as text (for example the
compile errors of a model). Successful results carry the same data as text and as
`structuredContent`.

## Not included

- Editing models through MCP (adding blocks or lines). Edit the JSON file or use the GUI.
- Resources, prompts, subscriptions and the Streamable HTTP transport.
- Simulation runs in a temporary directory that is removed afterwards; use
  `simpylink run` to keep `results.csv`.
