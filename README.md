# CPMan

一个用 **Rust + [CPUI](https://github.com/DEEIX-AI/cpui)** 写的 Postman 风格 API 客户端。CPUI 是 CPU 渲染的即时模式 GUI，窗口里没有 WebView，也不是 Electron。

同一个工作区同时开放给三种使用方式：

- **桌面窗口**：集合树、请求编辑器、测试与 Runner、环境变量、历史、Cookie、WebSocket 控制台、响应查看。
- **CLI**：脚本化地创建/修改请求、发送、导入导出、跑集合、生成代码、cURL 互转、OAuth 2.0、WebSocket。
- **MCP stdio 服务器**：AI Agent 可以直接调用的 41 个工具。

三者读写同一份 `workspace.json` / `history.json` / `cookies.json`，GUI 会自动感知 CLI/MCP 的修改。

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Rust 1.89+](https://img.shields.io/badge/rust-1.89%2B-orange.svg)

![CPMan 窗口](docs/screenshot-v2.png)

## 目录

- [功能](#功能)
- [测试脚本 DSL](#测试脚本-dsl)
- [快速开始](#快速开始)
- [下载与安装](#下载与安装)
- [构建](#构建)
- [打包](#打包)
- [数据存储](#数据存储)
- [CLI](#cli)
- [MCP（给 AI 用）](#mcp给-ai-用)
- [Claude Skill](#claude-skill)
- [变量与密钥](#变量与密钥)
- [架构](#架构)
- [测试](#测试)
- [已知边界](#已知边界)
- [开源协议](#开源协议)

## 快速开始

```bash
# 需要 Rust 1.89+；产物在 target/release/cpman（Windows 为 cpman.exe）
cargo build --release

# 桌面窗口
./target/release/cpman

# CLI 与 MCP 默认和窗口共用同一个数据目录
./target/release/cpman info
./target/release/cpman mcp
```

第一次运行会在数据目录创建 `workspace.json`。想让 CLI/MCP 使用独立工作区，加上 `--home ./demo` 或设置 `CPMAN_HOME=./demo`。MCP 注册、Claude Skill 和 Codex 配置见 [MCP（给 AI 用）](#mcp给-ai-用) 与 [Claude Skill](#claude-skill)。

## 下载与安装

推送 tag 后，GitHub Releases 会按平台提供独立压缩包，每个包附 `.sha256` 校验文件：

| 平台 | 文件 | 内容 |
| --- | --- | --- |
| Windows x86_64（安装版） | `cpman-<版本>-windows-x86_64-setup.exe` | 安装向导、开始菜单 / 桌面快捷方式、可选加入 PATH |
| Windows x86_64（便携版） | `cpman-<版本>-windows-x86_64.zip` | `cpman.exe`、图标、README、LICENSE、SKILL.md |
| macOS Apple Silicon | `cpman-<版本>-macos-arm64.zip` | `CPMan.app`（arm64） |
| macOS Intel | `cpman-<版本>-macos-x86_64.zip` | `CPMan.app`（x86_64） |
| Linux x86_64 | `cpman-<版本>-linux-x86_64.tar.gz` | `cpman`、`.desktop`、hicolor 图标、`install.sh` |
| Linux arm64 | `cpman-<版本>-linux-aarch64.tar.gz` | 同上（aarch64） |

- **Windows**：推荐运行 `...-setup.exe` 按向导安装；勾选 **Add CPMan to PATH** 后，终端、Claude Code 和 Codex 里可以直接使用 `cpman`。也可以使用便携版，解压后直接运行 `cpman.exe`，不需要安装。两种方式共用 CLI 与 MCP 的同一个 exe；双击打开窗口只显示 GUI，不会再留下终端窗口，从终端执行 `cpman info` 等命令时输出照常。exe 与安装包都未做代码签名，SmartScreen 可能提示，选择「更多信息 → 仍要运行」即可。
- **macOS**：解压后把 `CPMan.app` 拖进「应用程序」。安装包**未签名、未公证**，首次启动请右键 →「打开」；如果仍被拦截，执行 `xattr -dr com.apple.quarantine /Applications/CPMan.app`。
- **Linux**：解压后进入目录执行 `./install.sh`，默认安装到 `~/.local/bin` 与 `~/.local/share`；也可以用 `PREFIX=/usr/local ./install.sh` 安装到系统目录。

macOS 的 `.app` 必须由 macOS 构建。CI 中的 macOS 任务在 Apple Silicon 与 Intel 两种 GitHub 托管 runner 上分别原生编译，因此在 Windows 上无法产出可用的 macOS 包。

## 功能

- 集合 / 文件夹（可嵌套）/ 请求树，工具栏新建、重命名、复制、删除、导出。
- 请求编辑器：方法、URL、**Params**、**Headers**、**Body**、**Auth**、**Tests**、**Details**。
- Body：None / JSON / Text / XML / **GraphQL**（query + variables）/ form-urlencoded / multipart / binary。
- Auth：None / Inherit / Basic / Bearer / API Key / **OAuth 2.0** / **Digest** / **JWT（HS256/384/512）** / **AWS Signature v4**；文件夹和集合可以继承。
- OAuth 2.0 支持 authorization code、client credentials、password、refresh token 四种 grant；authorization code 带 PKCE（S256），可在窗口里打开浏览器并粘贴回调 code，或用 CLI/MCP 换 token。取到的 token 会保存回请求。
- **测试脚本**：每个请求带一段行式断言脚本，响应回来后自动求值；结果在响应面板的 **Tests** 页显示，`set` 捕获的值供 Runner 中后续请求使用。
- **Collection Runner**：按树顺序运行集合或文件夹，支持环境、迭代次数、请求间隔、CSV/JSON 数据驱动、变量捕获、逐条结果与失败明细。
- 响应面板：状态码、耗时、大小、Content-Type、响应头表格、JSON 美化、复制 body、Tests 结果、cURL。
- 环境变量与集合变量，`{{variable}}` 递归解析；内置变量 `$guid`、`$randomUUID`、`$timestamp`、`$isoTimestamp`、`$randomInt`。
- **Cookie jar**：自动接收 `Set-Cookie`、按域名/路径/secure 规则回传，写入 `cookies.json`；窗口和 CLI 可查看、删除、清空。
- 设置：**界面语言（跟随系统 / English / 简体中文，切换即时生效）**、超时、跟随重定向、TLS 校验、**HTTP 代理 / no_proxy**、**客户端证书（mTLS）**、**额外 CA 根证书**、Cookie 开关。
- 历史记录（最多 300 条，含请求与响应摘要，可回放）；Cookie 与历史都跨 CLI / GUI / MCP 共享。
- **OpenAPI 3.x / Swagger 2.0 导入**（JSON 或 YAML）：按 tag 建文件夹、生成 `baseUrl` 集合变量、路径/查询/头参数、JSON/form/multipart body、security → Auth，并报告 warnings。
- **多语言代码生成**：cURL、Python requests、JavaScript fetch、Node axios、Go net/http、Java OkHttp、C# HttpClient、PHP cURL、Ruby Net::HTTP、Rust reqwest。
- **WebSocket 控制台**：连接 `ws://` / `wss://`，自定义握手 Header，发送文本帧、查看收发日志；CLI 与 MCP 也可一次性发送。
- Postman Collection / Environment v2.1 导入导出，cURL 导入 / 导出。
- 深色 / 浅色 / 跟随系统。
- **界面多语言**：English / 简体中文 / 跟随系统；语言保存在工作区设置里，GUI 与 CLI/MCP 共享，切换后立即重绘所有窗口文案（窗口标题也会跟随）。
- **AI 集成页**：「帮助 → AI 集成」（或顶栏 AI 按钮）列出 MCP 服务器、Claude Code / Codex CLI 注册命令、Skill 安装方式和代理可用的能力范围；配置按当前数据目录生成，可一键复制。
- 快捷键：`Ctrl+Enter` 发送、`Ctrl+S` 保存、`Ctrl+N` 新建请求、`Ctrl+,` 设置。

## 测试脚本 DSL

每个请求的 **Tests** 页是一行一条断言，`#` 开头是注释，`[name]` 可给断言命名：

```text
[status ok] status == 200
[fast] responseTime < 500
[content type] header "Content-Type" contains "json"
[has user] json $.data.users[0].id exists
[combined] status == 200 && body contains "ok"
set token = json $.token
set requestId = header "X-Request-Id"
```

- 读取源：`status`、`responseTime`、`body`、`header "Name"`、`json $.path`。
- 操作符：`==`、`!=`、`<`、`<=`、`>`、`>=`、`contains`、`startswith`、`endswith`、`exists`、`missing`。
- 组合：`&&` / `and`、`||` / `or`、括号。
- `set NAME = SOURCE` 捕获值；Runner 中后续请求可以通过 `{{NAME}}` 使用。
- 语法错误不会 panic，会变成一条失败的测试并显示原因。

## 构建

要求 Rust **1.89+**（edition 2024）。工作区包含两个 crate：

- `crates/cpman-core`：数据模型、变量解析、HTTP、Cookies、测试、Runner、认证、cURL、Postman/OpenAPI 互转、代码生成、WebSocket、存储。
- `crates/cpman`：窗口、CLI、MCP、Skill。

Debian / Ubuntu 构建 GUI 需要 `pkg-config` 和 OpenSSL 开发包：

```bash
sudo apt-get install pkg-config libssl-dev
```

```bash
cargo build --release
# 产物：target/release/cpman（Windows 为 cpman.exe）
```

开发时：

```bash
cargo run -p cpman -- ui      # 打开窗口
cargo test -p cpman-core      # 核心单元测试
```

> 如果 PATH 里的 `cargo` 来自其他工具链的 shim（例如 ServBay），可以让它使用自己的 rustc：
> `$env:RUSTC='<toolchain>\bin\rustc.exe'`，再调用该 `cargo`。rustup 用户直接执行上面的命令即可。

## 打包

仓库自带打包脚本和 GitHub Actions 工作流：

```powershell
# Windows 便携 zip + 安装程序 → dist/
.\scripts\package.ps1 -Installer
```

```bash
# macOS 的 .app / Linux 的 tar.gz → dist/（在对应系统上原生运行）
./scripts/package.sh
```

脚本会读取 `Cargo.toml` 里的 workspace 版本，构建 release，复制 README / LICENSE / SKILL.md，并生成 `.sha256`。Windows 用 `-SkipBuild`、macOS/Linux 用 `SKIP_BUILD=1` 可复用已有二进制。

Windows 安装程序由 Inno Setup 6 生成（`packaging/windows/cpman.iss`）。本地打包前先安装 Inno Setup 6；脚本会自动查找 `%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe`、Program Files，或读取 `INNO_SETUP_ISCC`。只生成安装程序而不重打 zip 时运行 `.\scripts\installer.ps1`。

CI 配置在 `.github/workflows/release.yml`：

- 推送 `v*` tag（例如 `git tag v0.1.1 && git push origin v0.1.1`）会构建全部平台并发布 GitHub Release；`workflow_dispatch` 只构建，产物在 Actions 的 Artifacts 里。
- 矩阵：Windows x86_64、macOS arm64、macOS x86_64、Linux x86_64、Linux aarch64。Windows 任务会安装 Inno Setup，同时产出便携 zip 和 `setup.exe`，两者都附 `.sha256`。
- macOS 包未签名、未公证；正式对外分发需要 Apple Developer 证书，并在工作流里补 `codesign` / `notarytool` 步骤。

图标资源：`assets/icon.svg` 是 1024×1024 矢量母版；`assets/icons/png/` 提供 16–1024 的 PNG，`cpman.ico` / `cpman.icns` 供 Windows 和 macOS 使用，`assets/icons/hicolor/` 是 Linux 图标主题目录。Windows 构建时 `build.rs` 会把 ico 嵌入 exe；运行时的窗口图标使用 256px PNG，macOS 则读取 app bundle 里的 icns。

## 数据存储

CPMan 不用数据库：工作区就是三个 UTF-8 JSON 文件，桌面窗口、CLI 和 MCP 服务器读写同一份数据。

### 位置

优先级：`--home <DIR>` > `CPMAN_HOME` > 平台默认目录。

| 平台 | 默认目录 |
| --- | --- |
| Windows | `%APPDATA%\cpman` |
| macOS | `~/Library/Application Support/cpman` |
| Linux | `$XDG_CONFIG_HOME/cpman` 或 `~/.config/cpman` |

```bash
cpman --home ./demo info
CPMAN_HOME=./demo cpman ui
```

`--home` 和 `CPMAN_HOME` 对 GUI、CLI、MCP 都生效。注册 MCP 时如果带了 `--home`，窗口也要指向同一个目录，才能看到同一份工作区。第一次运行会自动创建 `workspace.json`。

### 文件

| 文件 | 内容 | 写入时机 |
| --- | --- | --- |
| `workspace.json` | 集合、文件夹、请求（URL / Header / Body / Auth / Tests）、环境变量、界面与网络设置 | 保存请求、修改集合/环境/设置、导入、激活环境等操作后 |
| `history.json` | 最近 300 次请求，含请求快照与响应摘要（状态、Header、body 文本） | 每次发送后（`--no-history` 可跳过） |
| `cookies.json` | 持久化 Cookie jar（域名、路径、过期时间等） | 发送请求更新 Cookie 后，以及删除/清空 Cookie 时 |

历史里的响应 body 最多保存 256 KB，超出部分截断并标记 `… (truncated)`；完整响应只保留在当前响应面板中。

### 写入与同步

- 三个文件各自独立保存，使用带缩进的 JSON，方便直接查看和手工备份。
- 写入是原子的：先写 `<文件>.json.tmp`，再 rename 覆盖目标文件，避免写到一半留下半个 JSON。极端情况下可能残留 `.tmp` 文件，可以安全删除。
- 没有显式 `fsync`：正常退出或进程崩溃不会写出半个 JSON，但突然断电时最后一次修改可能尚未落盘。
- GUI、CLI、MCP 各自打开自己的 `Store`，修改后立即写盘，没有常驻数据库进程。
- GUI 轮询文件的修改时间（mtime）：CLI/MCP 写入后，窗口会自动重新加载 workspace / history / cookies，不需要重启。
- 没有跨进程文件锁，冲突策略是 **last writer wins**：两个进程同时修改同一个文件时，后保存的会覆盖先保存的。不要在 CLI/MCP 批量修改的同时在窗口里编辑同一份工作区；先完成一边，再操作另一边。

### 安全与备份

- **数据不加密**。环境里标记为 `secret` 的变量只影响窗口显示和默认导出行为，磁盘上仍是明文；OAuth token、JWT/AWS 密钥、客户端证书路径等也都保存在 `workspace.json` 中。
- 请用操作系统账户权限保护数据目录，必要时启用磁盘加密；不要把数据目录提交到 Git 或放进共享网盘。
- 文件权限由系统 umask / ACL 决定，CPMan 不会额外收紧；在 Unix 上如需要可对三个 JSON 执行 `chmod 600`。
- 备份：关闭 CPMan 后复制整个数据目录；恢复时用备份文件替换。
- 迁移：把目录复制到新位置，然后用 `--home <新目录>` 或 `CPMAN_HOME` 启动。
- 删除 `workspace.json` 会得到空工作区；删除 `history.json` / `cookies.json` 只会清空历史和 Cookie。

## CLI

```bash
cpman                          # 无子命令时打开窗口（同 cpman ui）
cpman info                     # 数据目录、计数、活动环境
cpman info --json

cpman collections list
cpman collections create "Payments"
cpman requests list --json
cpman requests show <request-id>

# 新建请求（URL 里的 ?a=1 会自动拆成 params）
cpman requests create -c "Payments" -n "Create charge" -X POST \
  -u '{{baseUrl}}/charges' \
  -H 'Content-Type: application/json' \
  -d '{"amount": 100, "currency": "usd"}'

# 发送已保存的请求
cpman requests send <id> --env Local --pretty

# 发送临时请求（不落库）
cpman send -X GET 'https://httpbin.org/get' --json
cpman send -X POST 'http://127.0.0.1:8765/echo' \
  -H 'Content-Type: application/json' \
  -d '{"hello":"world"}'

# GraphQL body（也可以用 --body-json 指向 JSON 文件）
cpman send -X POST 'http://127.0.0.1:8765/graphql' \
  --body-json ./graphql-body.json

cpman env list
cpman env create Staging
cpman env set Staging 'baseUrl=https://staging.example.com'
cpman env set Staging 'token=secret-value' --secret
cpman env use Staging

cpman history list --limit 20
cpman history show <entry-id>
cpman history clear

cpman curl parse "curl -X POST https://api.example.com -H 'Content-Type: application/json' -d '{\"a\":1}'"
cpman curl for <request-id>

cpman import collection.json
cpman openapi ./openapi.yaml --name "Fixture API"
cpman export collection <id> -o collection.postman.json
```

### 新增命令

```bash
# 跑集合或文件夹；--data 支持 CSV 或 JSON 行，--fail 在有测试失败时退出 1
cpman run "Payments"
cpman run "Payments" --folder <folder-id> -e Staging -n 5 --delay-ms 200 --data rows.csv --fail

# 生成代码；不给 --language 时打印所有语言
cpman codegen <request-id> --language python
cpman codegen <request-id>

# Cookie jar
cpman cookies list
cpman cookies delete session --domain 127.0.0.1
cpman cookies clear

# OAuth 2.0
cpman oauth2 url <request-id> -e Staging          # 生成授权 URL + PKCE verifier
cpman oauth2 token <request-id> -e Staging        # client credentials / password / refresh token
cpman oauth2 exchange <request-id> --code <code> --verifier <verifier>

# WebSocket：发送一条消息并打印收到的帧
cpman ws 'ws://127.0.0.1:8792/' -H 'X-Token: abc' -d 'hello' --timeout 3
```

`send` / `requests send` 支持 `--fail`（非 2xx 返回非零退出码）、`--raw`、`-o <file>`、`--no-history`、`--no-pretty`。

### PowerShell 引号提醒

PowerShell 会吞掉双引号参数里的内层双引号。传 JSON 时用单引号包住整个参数并转义内部引号：

```powershell
cpman send -X POST http://127.0.0.1:8765/echo `
  -H 'Content-Type: application/json' `
  -d '{\"hello\":\"world\"}'
```

在 nu / bash / cmd 中按各自规则引用即可。GUI 里编辑 JSON 不受影响。

## MCP（给 AI 用）

启动 stdio MCP 服务器：

```bash
cpman mcp
```

Claude Code 注册：

```bash
claude mcp add cpman -- cpman mcp
```

或写入 MCP 配置：

```json
{
  "mcpServers": {
    "cpman": {
      "command": "cpman",
      "args": ["mcp"]
    }
  }
}
```

不传 `--home` 时与 GUI/CLI 共用默认数据目录；也可写成
`"args": ["mcp", "--home", "G:/code/postman/demo"]`。

Codex CLI 在 `~/.codex/config.toml` 中配置：

```toml
[mcp_servers.cpman]
command = "cpman"
args = ["mcp"]
```

如果 GUI 使用了自定义数据目录，给 `args` 加上 `"--home", "<目录>"`，保证代理和窗口读写同一份工作区。窗口里的「帮助 → AI 集成」会按当前目录生成这些片段，支持一键复制。

### 工具（41）

| 领域 | 工具 |
| --- | --- |
| 工作区 | `get_workspace_info` |
| 集合 | `list_collections` `get_collection` `create_collection` `update_collection` `delete_collection` `create_folder` |
| 请求 | `list_requests` `get_request` `create_request` `update_request` `delete_request` `duplicate_request` |
| 发送 | `send_request`（支持环境、变量、auth，默认记录历史与 Cookie） |
| 环境 | `list_environments` `get_environment` `create_environment` `delete_environment` `set_environment_variable` `delete_environment_variable` `activate_environment` |
| 历史 | `list_history` `get_history_entry` `clear_history` |
| 互转 | `import_postman` `export_collection` `export_environment` `curl_parse` `request_to_curl` `import_openapi` `generate_code` |
| 测试 / 运行 | `run_collection`（迭代、数据、延迟、逐条 tests 结果） |
| OAuth 2.0 | `oauth2_token` `oauth2_authorize_url` `oauth2_exchange` |
| Cookies | `list_cookies` `delete_cookie` `clear_cookies` |
| WebSocket | `websocket_send` |
| 设置 | `get_settings` `update_settings`（含代理、证书、Cookie 开关与界面语言 `language: system/english/chinese`） |

资源（resources）：`cpman://workspace`、`cpman://environments`、`cpman://history`。

## Claude Skill

内置一份 `skills/cpman/SKILL.md`，让 Claude 知道何时以及如何调用 CLI/MCP：

```bash
cpman skill print          # 查看
cpman skill path           # 安装位置
cpman skill install        # 写入 ~/.claude/skills/cpman/SKILL.md
```

## 变量与密钥

解析顺序：**环境变量 → 集合变量 → 全局变量**，支持嵌套（最多 8 层）和内置变量。

- 环境里可把变量标记为 secret：GUI 中以密码框显示，导出时默认不输出。
- Auth 支持 `Inherit`，从最近的文件夹到集合逐级查找。
- OAuth 2.0 的 client secret、access/refresh token 存在请求里；JWT/AWS 密钥同理。
- cURL 导出和代码生成会带上已解析的 URL、Header、Body 与认证信息；分享前请检查是否包含密钥。

示例：

```json
GET {{baseUrl}}/users?page=2
Header: Authorization: Bearer {{token}}
```

## 架构

```
crates/
  cpman-core/
    src/model.rs       集合/请求/环境/设置的数据结构与树操作
    src/variables.rs   {{var}} 解析与 auth 继承
    src/prepare.rs     把请求解析成可发送的 URL/headers/body/auth
    src/http.rs        reqwest blocking 发送、代理、证书、Digest 重试、Cookie jar
    src/cookies.rs     RFC 6265 风格 Cookie 解析、匹配与持久化
    src/tests.rs       行式断言 DSL 求值
    src/runner.rs      集合/文件夹 Runner、迭代、数据与变量捕获
    src/auth_extra.rs  JWT、Digest、AWS SigV4、OAuth 2.0 token 请求与 PKCE
    src/codegen.rs     10 种语言的代码生成
    src/openapi.rs     OpenAPI 3 / Swagger 2 导入
    src/ws.rs          WebSocket 连接（tungstenite）
    src/curl.rs        cURL 解析 / 生成
    src/postman.rs     Postman v2.1 导入 / 导出
    src/store.rs       原子持久化与 mtime 热加载
  cpman/
    src/api.rs         GUI/CLI/MCP 共享的操作层
    src/cli.rs         clap 命令与人类可读输出
    src/mcp.rs         JSON-RPC 2.0 over stdio
    src/gui/           CPUI 窗口（mod/widgets/sidebar/request/response/dialogs/tools/i18n）
    src/skill.rs       内置 SKILL.md 的安装
skills/cpman/SKILL.md  Claude skill
```

发送请求时 GUI 会在后台线程执行 `prepare` + `http::send_with_jar`，结果通过 channel 回到 UI 线程并用 `Waker` 唤醒重绘；因此窗口不会卡住。Runner、OAuth 2.0、WebSocket 也都在后台线程运行。设置里的超时、代理、证书、Cookie 开关对 GUI / CLI / MCP 一致生效。

## 测试

```bash
cargo test -p cpman-core
```

当前 **67** 个单元测试，覆盖变量解析、URL 规范化、auth（Basic/Bearer/API Key/Digest/JWT/AWS SigV4）、OAuth 2.0 token 流程、cURL 往返、Postman 导入导出、OpenAPI 3/Swagger 2 导入、代码生成、断言 DSL、Runner（迭代、数据、捕获）、Cookie 规则、WebSocket（本地 echo 服务）、HTTP（本地 TcpListener）、存储读写等。

## 已知边界

- 测试脚本是 CPMan 自己的行式 DSL，不是 Postman 的 JavaScript `pm.*`；没有 pre-request script。
- OAuth 2.0 只实现 RFC 6749 的四种 grant 与 PKCE；authorization code 需要手动粘贴回调里的 `code`，没有内置 loopback 回调服务器。
- 未实现 OAuth 1.0、NTLM、Hawk、AWS SigV4a；JWT 只支持 HMAC（HS256/384/512）。
- WebSocket 是当前连接的文本帧控制台，不把 WS 连接保存成集合里的请求，也不发送二进制帧。
- GraphQL 编辑器发送 query + variables，不做 schema 内省或字段补全。
- multipart 的文件字段填写本机路径，不提供系统文件选择器。
- 代理为单个 HTTP 代理；没有 SOCKS（reqwest 未启用该 feature）。
- Cookie jar 只支持查看/删除/清空，不能在 GUI 里手工新增或编辑 Cookie 值。
- 界面语言目前只有 English 与简体中文；CLI / MCP 的工具名、参数名和输出仍为英文（保持脚本与 AI 调用的稳定性）。`language` 设置影响桌面窗口；`system` 会跟随操作系统 UI 语言。
- 历史响应 body 超过 256 KB 会截断保存，完整响应仍在当次响应面板中。

## 开源协议

CPMan 以 **MIT License** 发布，完整文本见 [LICENSE](LICENSE)。

Copyright (c) 2026 CPMan contributors.

- 可以自由使用、修改、分发和商用，保留版权声明与许可证文本即可。
- 第三方 crate 各自遵循其许可证，分发二进制时请一并遵守；[CPUI](https://github.com/DEEIX-AI/cpui) 的许可证见其仓库。
- CPMan 是独立项目，与 Postman, Inc. 没有关联，也未获得其背书。
