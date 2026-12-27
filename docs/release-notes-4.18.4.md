# Orgtree 4.18.4

## OpenCode MCP servers

- **Orgtree now finds MCP servers stored in OpenCode's current settings format (`mcp.servers`).** OpenCode 2.x writes
  MCP servers under `mcp.servers` in `opencode.json` and `opencode.jsonc`. Orgtree used to read only OpenCode's older
  flat `mcp` layout, so servers in the current format were skipped and couldn't be granted to agents under **Agent
  settings > Tools > MCP servers** or organization hire defaults.
- **Both formats now work, including in the same file.** Older flat entries directly under `mcp` are still read. If the
  same server name appears in both places in one file, the entry in `mcp.servers` wins — matching OpenCode itself —
  including when it is disabled there.
- **Other harnesses are unchanged.**
