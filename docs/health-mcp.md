# Health MCP

The Rust API can serve two read-only tools over [Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).
They use the same PostgreSQL pool and Redis connections as the API. No
additional infrastructure, Fly monitoring account or client-side database
credentials are required.

| Tool | What it returns |
| --- | --- |
| `get_system_health` | Observation time, scope, status, PostgreSQL and Redis probe latency, count of reporting tuners, aggregate active listeners and alerts. |
| `list_health_alerts` | The same status and current alerts, critical first. For critical alerts only, set `min_severity` to `critical`. The default is `warning`. |

A probe runs `SELECT 1` or Redis `PING`. Latency at 500 ms raises a warning
and 1,500 ms raises a critical alert. A failure or a two-second timeout is
critical. Each API replica shares one result across requests for two seconds.

The tuner renews its Redis heartbeat every 2.5 seconds with a ten-second
expiry. Missing or unverifiable metrics yield a critical alert and an unknown
listener count. If neither database probe is critical, the overall status in
this case is `unknown`. A valid heartbeat with zero listeners is a normal
observation. The tool counts reporting tuners without assuming a fleet size.
It cannot establish host utilization, RF coverage, successful audio delivery,
or whether every expected tuner is online. The tools return no recordings,
transcripts, listener IDs or raw errors.

## Configure access

1. Use a secret manager to generate 32 random bytes encoded as 64 hex characters.
   Keep the exact case. The API requires a dedicated value distinct from every
   configured API key. An unset or empty `MCP_HEALTH_TOKEN` leaves the route
   disabled. A malformed or reused token prevents startup.
2. Supply the value to the API process as `MCP_HEALTH_TOKEN`. For an authorized
   Fly release, pipe the single assignment from secret storage directly to
   [Fly secrets import](https://docs.fly.io/flyctl/cmd/fly_secrets_import) with
   `--stage` and the target API app. Verify the name only. Staging a secret
   changes the remote configuration. The next release applies it.
3. Make the same value available to the Codex process as
   `NORASECTOR_MCP_TOKEN` through its protected environment. Keep it out of
   command arguments, chat, logs, browser bundles, TOML and Git. The bearer
   token permits both tools. Rotate both sides together.
4. In the [Codex MCP configuration](https://learn.chatgpt.com/docs/extend/mcp?surface=cli),
   substitute the API's HTTPS origin for the example origin.

```toml
[mcp_servers.norasector_health]
url = "https://api.example.com/mcp"
bearer_token_env_var = "NORASECTOR_MCP_TOKEN"
enabled_tools = ["get_system_health", "list_health_alerts"]
```

## Verification

Run `make test` locally. The Rust tests use synthetic observations and no
service credentials. Before switching clients, confirm the existing
`/healthz` still works, an unauthenticated `POST /mcp` returns 401 when enabled,
and an authenticated MCP client can list and call both tools. The endpoint
rejects browser origins, serves JSON on POST and returns 405 for a standalone
GET with valid credentials. Use the client over HTTPS.

To disable the integration, withdraw the MCP token from the API configuration
and restart it during an authorized change. Remove the client entry and retire
the token. No data migration or tuner restart is needed.
