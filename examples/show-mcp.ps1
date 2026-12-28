# Prints client settings for this package. No client settings are changed.
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath (Join-Path (Split-Path $PSScriptRoot) 'agent-render.exe')).Path
$quoted = "'" + $exe.Replace("'", "''") + "'"
$encoded = ConvertTo-Json -InputObject $exe -Compress
"Codex CLI (PowerShell)"
"codex mcp add agent-render -- $quoted mcp"
""
"Codex config.toml (alternative)"
"[mcp_servers.agent-render]"
"command = $encoded"
'args = ["mcp"]'
'tool_timeout_sec = 300'
""
"Claude Code (PowerShell, local to this project)"
"claude mcp add --transport stdio --scope local agent-render -- $quoted mcp"
""
"Claude Desktop (merge this entry with existing servers)"
@{ mcpServers = @{ 'agent-render' = @{ command = $exe; args = @('mcp') } } } | ConvertTo-Json -Depth 6
