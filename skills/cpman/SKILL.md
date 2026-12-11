---
name: cpman
description: Call HTTP APIs and manage a CPMan workspace (collections, requests, environments, history, cookies) from the CLI or the cpman MCP server. Use when testing or debugging endpoints, saving API calls into collections, importing Postman collections, OpenAPI/Swagger documents or cURL commands, running collection tests, generating client code, fetching OAuth 2.0 tokens, or when the user mentions API requests, HTTP calls, Postman, OpenAPI, cURL, or WebSocket.
---

# CPMan

CPMan is a native Postman-like API client. Its workspace is plain JSON under the user's config
directory, shared by the desktop window, the `cpman` CLI, and the `cpman mcp` server. A request
saved by an agent appears in the window; an environment activated in the window applies to the
agent's next send.

- Data directory: `%APPDATA%\cpman` (Windows), `~/Library/Application Support/cpman` (macOS),
  `~/.config/cpman` (Linux). Override with `--home DIR` or `CPMAN_HOME`.
- Binary: `cpman`. Running it with no arguments opens the window.

## Preferred surface: MCP

Register the server once:

```bash
claude mcp add cpman -- cpman mcp
```

Other clients use the same command. The server speaks JSON-RPC over stdio (newline-delimited).

Useful tools:

| Tool | Purpose |
|---|---|
| `get_workspace_info` | version, data directory, counts, active environment |
| `list_collections` / `get_collection` | discover ids and the folder tree |
| `create_collection` / `update_collection` | manage collections |
| `list_requests` / `get_request` | find saved requests and their ids |
| `create_request` / `update_request` | save endpoints, headers, bodies, auth |
| `send_request` | send by `request` id or ad-hoc `method` + `url` |
| `list_environments` / `get_environment` | variables, including secrets |
| `set_environment_variable` / `activate_environment` | configure `{{variables}}` |
| `list_history` / `get_history_entry` | recent exchanges with captured responses |
| `import_postman` / `export_collection` | Postman v2.1 interop |
| `curl_parse` / `request_to_curl` | cURL interop |
| `import_openapi` | OpenAPI 3.x / Swagger 2.0 (JSON or YAML) |
| `run_collection` | run a collection/folder, optionally with iterations and data rows; returns per-request test results and `set` captures |
| `generate_code` | cURL, Python, JavaScript, Node, Go, Java, C#, PHP, Ruby, Rust |
| `list_cookies` / `delete_cookie` / `clear_cookies` | inspect and prune the shared cookie jar |
| `oauth2_token` / `oauth2_authorize_url` / `oauth2_exchange` | OAuth 2.0 grants and PKCE authorization-code flow |
| `websocket_send` | connect, send one text frame, collect replies |

`send_request` arguments beyond `request` override the saved request for this call only:
`method`, `url`, `headers`, `params`, `body`, `auth`, `environment`, `collection`, `record`.
Headers and params accept `{"Name": "value"}`, `["Name: value"]`, or
`[{"key": "...", "value": "...", "enabled": false}]`. Bodies accept
`{"kind": "json", "text": "{...}"}`, `{"kind": "graphql", "graphql_query": "...", "graphql_variables": "{}"}`,
`{"kind": "form", "form": [...]}`,
`{"kind": "multipart", "form": [{"key": "file", "value": "C:\\a.png", "kind": "file"}]}`,
`{"kind": "binary", "file_path": "..."}`, or a raw string.

## CLI fallback

The CLI is the same API without an MCP handshake, and is easier to script.

```bash
# Ad-hoc request; prints status, timing and a pretty JSON body.
cpman send -X GET https://api.example.com/health

# Save and reuse
cpman collections create "Payments"
cpman requests create -c Payments -n "Create charge" -X POST \
  -u https://api.example.com/charges \
  -H 'Content-Type: application/json' -H 'Idempotency-Key: {{$guid}}' \
  -d '{"amount": 1200, "currency": "usd"}'
cpman requests list
cpman send <REQUEST_ID> --env Staging

# Inspect the wire format
cpman curl from <REQUEST_ID>
cpman curl parse "curl -X POST https://x.test -d '{\"a\":1}'"

# Import / export
cpman import ./postman-collection.json
cpman export collection Payments -o payments.postman.json

# Environments
cpman env create Staging -v baseUrl=https://staging.example.com -v token=s3cret
cpman env set Staging token=s3cret --secret
cpman env use Staging

# Tests and collection runs (rows.csv / rows.json drives one iteration per row)
cpman run Payments --env Staging --data rows.csv --fail
cpman run Payments --folder <FOLDER_ID> -n 3 --delay-ms 200 --json

# OpenAPI, code generation, cookies, OAuth 2.0, WebSocket
cpman openapi ./openapi.yaml --name "Payments API"
cpman codegen <REQUEST_ID> --language python
cpman cookies list
cpman oauth2 url <REQUEST_ID> --env Staging
cpman oauth2 token <REQUEST_ID> --env Staging
cpman ws 'wss://echo.example.test' -d 'ping' --timeout 3
```

Add `--json` globally for machine-readable output. `send --raw` prints only the body,
`send -o FILE` writes the body to a file, `send --fail` exits 1 on 4xx/5xx, and
`send --no-history` skips the history entry.

A request's `tests` field is a line-oriented assertion script (not JavaScript):

```text
[status ok] status == 200
[fast] responseTime < 500
header "Content-Type" contains "json"
json $.data.users[0].id exists
set token = json $.token
```

Sources: `status`, `responseTime`, `body`, `header "Name"`, `json $.path`.
Operators: `== != < <= > >= contains startswith endswith exists missing`; combine with
`&&`/`and`, `||`/`or`, parentheses. `set NAME = SOURCE` captures values for later requests
in a `run_collection` run.

## Workflows

1. **Explore an API**: `send_request` ad-hoc, read status/body, then
   `create_collection` + `create_request` to keep what worked.
2. **Debug a failing endpoint**: `list_history`, then `get_history_entry` for the captured
   request and response; `request_to_curl` to hand the exact call to a human.
3. **Import a Postman workspace**: pass the exported JSON to `import_postman`, then
   `list_requests` to find ids. Imported query strings are split into the `params` tab.
4. **Use variables**: environment > collection > global precedence. Built-ins:
   `{{$guid}}`, `{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$randomInt}}`.
   Unknown placeholders survive and are reported as `unresolved_variables`.
5. **Secrets**: variables marked `secret` are still returned by `get_environment`; never print
   them unless the user asked. Prefer setting them via the CLI with `--secret`.
6. **Verify an imported API**: `import_openapi` (or `import_postman`), set `baseUrl` in an
   environment, add `tests` to requests, then `run_collection`. Use `--fail` when the result
   should gate a script. `generate_code` turns a saved request into a snippet for the user.

## Notes

- Requests are edited as a tree: `collection_id` + optional `folder_id` on create.
- The URL field is the address without its query; `params` carries the query string.
- Auth types: `none`, `inherit`, `basic`, `bearer`, `apikey` (header or query),
  `oauth2` (authorization_code / client_credentials / password / refresh_token),
  `digest`, `jwt` (HS256/384/512), `awssigv4`. `inherit` walks folder → collection.
- Cookies are accepted automatically and shared through `cookies.json`; list or clear them with
  `list_cookies` / `clear_cookies` when a stale session causes trouble.
- Proxy and client-certificate settings live in the shared workspace settings (`update_settings`);
  they apply to CLI, MCP and the window alike. `update_settings` also accepts
  `language: "system" | "english" | "chinese"` for the desktop window's interface language.
- Code generation and cURL export include resolved variables and secrets; check before sharing.
- A response body over 200 KB is truncated in tool output; the history entry keeps up to 256 KB.
- Do not open the desktop window from an agent unless asked; the CLI and MCP work without it.
