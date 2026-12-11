//! The command line: scriptable forms of everything the window can do.

use std::io::Read;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use clap::{Args, Parser, Subcommand};
use cpman_core::http::human_size;
use cpman_core::model::{Auth, Body, BodyKind, KeyValue, ValueKind};
use serde_json::Value;

use crate::api::{Api, NewRequest, RequestPatch, SendRequest, sent_value};

#[derive(Parser)]
#[command(
    name = "cpman",
    version,
    about = "A Postman-like API client: native window, CLI, and MCP server",
    after_help = "Run `cpman` with no command to open the window.\nRun `cpman mcp` to serve MCP over stdio.\nRun `cpman skill install` to install the AI skill."
)]
pub struct Cli {
    /// The data directory (defaults to the platform config directory).
    #[arg(long, global = true, value_name = "DIR", env = "CPMAN_HOME")]
    pub home: Option<PathBuf>,
    /// Print machine-readable JSON.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Open the desktop window (the default).
    Ui,
    /// Send a saved or ad-hoc request.
    Send(SendArgs),
    /// Manage collections.
    #[command(alias = "collection")]
    Collections {
        #[command(subcommand)]
        action: CollectionCmd,
    },
    /// Manage requests.
    #[command(alias = "request")]
    Requests {
        #[command(subcommand)]
        action: RequestCmd,
    },
    /// Manage environments and their variables.
    #[command(alias = "environment")]
    Env {
        #[command(subcommand)]
        action: EnvCmd,
    },
    /// Inspect or clear the request history.
    #[command(alias = "hist")]
    History {
        #[command(subcommand)]
        action: HistoryCmd,
    },
    /// Import a Postman collection or environment.
    Import(ImportArgs),
    /// Import an OpenAPI 3.x or Swagger 2.0 document.
    Openapi(ImportArgs),
    /// Run a collection or folder and evaluate each request's tests.
    Run(RunArgs),
    /// Generate code for a saved request in many languages.
    Codegen {
        request: String,
        /// Leave empty to print every language.
        #[arg(long, value_name = "LANGUAGE")]
        language: Option<String>,
    },
    /// Inspect or clear stored cookies.
    Cookies {
        #[command(subcommand)]
        action: CookieCmd,
    },
    /// OAuth 2.0 helpers.
    Oauth2 {
        #[command(subcommand)]
        action: OAuth2Cmd,
    },
    /// Send a WebSocket message and print the replies.
    Ws(WsArgs),
    /// Export a collection or environment as Postman JSON.
    Export(ExportArgs),
    /// Convert between cURL and requests.
    Curl {
        #[command(subcommand)]
        action: CurlCmd,
    },
    /// Run the MCP server over stdio.
    Mcp,
    /// Show the Claude skill, or install it.
    Skill {
        #[command(subcommand)]
        action: SkillCmd,
    },
    /// Show the data directory and counts.
    Info,
}

#[derive(Args)]
pub struct SendArgs {
    /// A saved request id. Without one, pass --url (and optionally --method).
    pub request: Option<String>,
    #[arg(short = 'X', long, value_name = "METHOD")]
    pub method: Option<String>,
    #[arg(short = 'u', long, value_name = "URL")]
    pub url: Option<String>,
    /// Header, as `Name: value`. Repeatable.
    #[arg(short = 'H', long = "header", value_name = "NAME: VALUE")]
    pub headers: Vec<String>,
    /// Inline request body.
    #[arg(short = 'd', long = "data", value_name = "BODY")]
    pub data: Option<String>,
    /// Body read from a file.
    #[arg(long = "data-file", value_name = "FILE")]
    pub data_file: Option<PathBuf>,
    /// Body as a JSON description: `{kind, text, form, file_path}` or Postman's shape.
    #[arg(long = "body-json", value_name = "FILE|JSON|-")]
    pub body_json: Option<String>,
    /// Multipart field, as `name=value` or `name=@file`.
    #[arg(short = 'F', long = "form", value_name = "NAME=VALUE")]
    pub form: Vec<String>,
    /// Bearer token.
    #[arg(long, value_name = "TOKEN")]
    pub bearer: Option<String>,
    /// Basic auth, as `user:password`.
    #[arg(long, value_name = "USER:PASS")]
    pub basic: Option<String>,
    /// API key, as `NAME=VALUE`.
    #[arg(long = "api-key", value_name = "NAME=VALUE")]
    pub api_key: Option<String>,
    /// Send the API key as a query parameter instead of a header.
    #[arg(long = "api-key-in", value_name = "header|query", default_value = "header")]
    pub api_key_in: String,
    /// Environment id or name (defaults to the active environment).
    #[arg(short = 'e', long, value_name = "ENV")]
    pub env: Option<String>,
    /// Collection id or name, for its variables and auth.
    #[arg(short = 'c', long, value_name = "COLLECTION")]
    pub collection: Option<String>,
    /// Timeout in seconds.
    #[arg(long, value_name = "SECONDS")]
    pub timeout: Option<u64>,
    /// Exit with status 1 for HTTP 4xx and 5xx responses.
    #[arg(long)]
    pub fail: bool,
    /// Print only the response body.
    #[arg(long)]
    pub raw: bool,
    /// Write the response body to a file.
    #[arg(short = 'o', long, value_name = "FILE")]
    pub output: Option<PathBuf>,
    /// Do not add the exchange to the history.
    #[arg(long = "no-history")]
    pub no_history: bool,
    /// Do not pretty-print JSON responses.
    #[arg(long = "no-pretty")]
    pub no_pretty: bool,
}

#[derive(Subcommand)]
pub enum CollectionCmd {
    List,
    Show { collection: String },
    Create {
        name: String,
        #[arg(long)]
        description: Option<String>,
    },
    Update {
        collection: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        description: Option<String>,
    },
    Delete { collection: String },
    Export {
        collection: String,
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum RequestCmd {
    List {
        #[arg(short = 'c', long)]
        collection: Option<String>,
    },
    Show { request: String },
    Create(Box<NewRequestArgs>),
    Update(Box<UpdateRequestArgs>),
    Delete { request: String },
    Duplicate { request: String },
    Send(SendArgs),
    Curl { request: String },
}

#[derive(Args)]
pub struct NewRequestArgs {
    #[arg(short = 'c', long, value_name = "COLLECTION")]
    pub collection: Option<String>,
    #[arg(long, value_name = "FOLDER_ID")]
    pub folder: Option<String>,
    #[arg(short = 'n', long, value_name = "NAME")]
    pub name: String,
    #[arg(short = 'X', long, default_value = "GET")]
    pub method: String,
    #[arg(short = 'u', long)]
    pub url: String,
    #[arg(short = 'H', long = "header", value_name = "NAME: VALUE")]
    pub headers: Vec<String>,
    #[arg(short = 'd', long)]
    pub data: Option<String>,
    #[arg(short = 'F', long = "form", value_name = "NAME=VALUE")]
    pub form: Vec<String>,
    #[arg(long)]
    pub bearer: Option<String>,
    #[arg(long)]
    pub basic: Option<String>,
    #[arg(long)]
    pub description: Option<String>,
}

#[derive(Args)]
pub struct UpdateRequestArgs {
    pub request: String,
    #[arg(short = 'n', long)]
    pub name: Option<String>,
    #[arg(short = 'X', long)]
    pub method: Option<String>,
    #[arg(short = 'u', long)]
    pub url: Option<String>,
    #[arg(short = 'H', long = "header", value_name = "NAME: VALUE")]
    pub headers: Vec<String>,
    #[arg(short = 'd', long)]
    pub data: Option<String>,
    #[arg(long)]
    pub bearer: Option<String>,
    #[arg(long)]
    pub basic: Option<String>,
    #[arg(long)]
    pub description: Option<String>,
}

#[derive(Subcommand)]
pub enum EnvCmd {
    List,
    Show { environment: String },
    Create {
        name: String,
        /// Variable, as `key=value`. Repeatable.
        #[arg(short = 'v', long = "var", value_name = "KEY=VALUE")]
        variables: Vec<String>,
    },
    Delete { environment: String },
    Set {
        environment: String,
        /// `key=value`.
        assignment: String,
        #[arg(long)]
        secret: bool,
    },
    Unset { environment: String, key: String },
    Use {
        /// The environment to activate; omit or pass `none` to deactivate.
        environment: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum HistoryCmd {
    List {
        #[arg(short = 'l', long, default_value_t = 20)]
        limit: usize,
    },
    Show { entry: String },
    Clear,
}

#[derive(Args)]
pub struct ImportArgs {
    /// File to import, or `-` for stdin.
    pub file: String,
    /// Rename an imported collection.
    #[arg(long)]
    pub name: Option<String>,
}

#[derive(Args)]
pub struct ExportArgs {
    #[command(subcommand)]
    pub action: ExportCmd,
}

#[derive(Subcommand)]
pub enum ExportCmd {
    Collection {
        collection: String,
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
    },
    Env {
        environment: String,
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
    },
}

#[derive(Args)]
pub struct RunArgs {
    /// Collection id or name. Combine with --folder to run one folder.
    pub collection: String,
    /// Folder id inside the collection.
    #[arg(long, value_name = "FOLDER_ID")]
    pub folder: Option<String>,
    #[arg(short = 'e', long, value_name = "ENV")]
    pub env: Option<String>,
    /// 0 means one iteration, or one per data row.
    #[arg(short = 'n', long, default_value_t = 0)]
    pub iterations: u32,
    #[arg(long, default_value_t = 0, value_name = "MILLISECONDS")]
    pub delay_ms: u64,
    /// CSV or JSON data file with one row per iteration.
    #[arg(long, value_name = "FILE")]
    pub data: Option<PathBuf>,
    /// Exit with status 1 when a test fails or a request errors.
    #[arg(long)]
    pub fail: bool,
    #[arg(long = "no-history")]
    pub no_history: bool,
}

#[derive(Subcommand)]
pub enum CookieCmd {
    List,
    Delete {
        name: String,
        #[arg(long)]
        domain: Option<String>,
    },
    Clear,
}

#[derive(Subcommand)]
pub enum OAuth2Cmd {
    /// Fetch a token for client-credentials, password or refresh-token grants.
    Token {
        request: String,
        #[arg(short = 'e', long)]
        env: Option<String>,
    },
    /// Print the authorization URL for an authorization-code grant.
    Url {
        request: String,
        #[arg(short = 'e', long)]
        env: Option<String>,
    },
    /// Exchange an authorization code for a token.
    Exchange {
        request: String,
        #[arg(long)]
        code: String,
        #[arg(long)]
        verifier: Option<String>,
        #[arg(short = 'e', long)]
        env: Option<String>,
    },
}

#[derive(Args)]
pub struct WsArgs {
    /// ws:// or wss:// URL.
    pub url: String,
    #[arg(short = 'H', long = "header", value_name = "NAME: VALUE")]
    pub headers: Vec<String>,
    /// Message to send; leave empty to only listen.
    #[arg(short = 'd', long = "data", default_value = "")]
    pub message: String,
    /// Seconds to wait for replies.
    #[arg(long, default_value_t = 5)]
    pub timeout: u64,
}

#[derive(Subcommand)]
pub enum CurlCmd {
    /// Parse a cURL command into request JSON.
    Parse {
        /// The command; quote it as one argument.
        command: Vec<String>,
    },
    /// Print a saved request as a cURL command.
    From { request: String },
}

#[derive(Subcommand)]
pub enum SkillCmd {
    /// Print the bundled SKILL.md.
    Print,
    /// Write it to the user's Claude skills directory.
    Install {
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
    /// Print where the skill would be installed.
    Path,
}

pub fn run(cli: Cli) -> Result<i32> {
    let api = Api::new(cli.home.clone());
    let json = cli.json;
    match cli.command {
        None | Some(Command::Ui) => {
            crate::gui::run(cli.home.clone())?;
            Ok(0)
        }
        Some(Command::Mcp) => {
            crate::mcp::serve(api)?;
            Ok(0)
        }
        Some(Command::Send(args)) => send(&api, args, json),
        Some(Command::Collections { action }) => collections(&api, action, json),
        Some(Command::Requests { action }) => requests(&api, action, json),
        Some(Command::Env { action }) => environments(&api, action, json),
        Some(Command::History { action }) => history(&api, action, json),
        Some(Command::Import(args)) => import(&api, args, json),
        Some(Command::Openapi(args)) => openapi(&api, args, json),
        Some(Command::Run(args)) => run_collection(&api, args, json),
        Some(Command::Codegen { request, language }) => codegen(&api, &request, language, json),
        Some(Command::Cookies { action }) => cookies(&api, action, json),
        Some(Command::Oauth2 { action }) => oauth2(&api, action, json),
        Some(Command::Ws(args)) => websocket(&api, args, json),
        Some(Command::Export(args)) => export(&api, args, json),
        Some(Command::Curl { action }) => curl_command(&api, action, json),
        Some(Command::Skill { action }) => skill(action),
        Some(Command::Info) => {
            let info = api.info()?;
            if json {
                print_json(&info);
            } else {
                println!("cpman {}", info["version"].as_str().unwrap_or(""));
                println!("data:       {}", info["home"].as_str().unwrap_or(""));
                println!("collections: {}", info["collections"]);
                println!("requests:    {}", info["requests"]);
                println!("environments:{}", info["environments"]);
                println!(
                    "active env:  {}",
                    info["active_environment"].as_str().unwrap_or("(none)")
                );
                println!("history:     {}", info["history"]);
            }
            Ok(0)
        }
    }
}

fn send(api: &Api, args: SendArgs, json: bool) -> Result<i32> {
    let headers = headers_from(&args.headers)?;
    let body = body_from_args(&args)?;
    let auth = auth_from_flags(
        args.bearer.as_deref(),
        args.basic.as_deref(),
        args.api_key.as_deref(),
        &args.api_key_in,
    )?;
    let options = SendRequest {
        request_id: args.request.clone(),
        method: args.method.clone(),
        url: args.url.clone(),
        headers,
        body,
        auth,
        environment: args.env.clone(),
        collection: args.collection.clone(),
        description: None,
        name: None,
        params: None,
        timeout: args.timeout,
        record: !args.no_history,
    };
    let sent = api.send(options)?;
    let value = sent_value(&sent, 200_000);

    if args.fail && sent.response.status >= 400 {
        print_send(&sent, args.raw, args.no_pretty, args.output.as_deref())?;
        return Ok(1);
    }
    if json && args.output.is_none() {
        print_json(&value);
    } else if let Some(path) = &args.output {
        let text = sent.response.display(!args.no_pretty);
        std::fs::write(path, text).with_context(|| format!("cannot write `{}`", path.display()))?;
        eprintln!(
            "{} · {} · {} → {}",
            sent.response.status_text(),
            format_duration(sent.response.elapsed_ms),
            human_size(sent.response.size),
            path.display()
        );
    } else {
        print_send(&sent, args.raw, args.no_pretty, None)?;
    }
    Ok(0)
}

fn print_send(
    sent: &crate::api::Sent,
    raw: bool,
    no_pretty: bool,
    output: Option<&std::path::Path>,
) -> Result<()> {
    let response = &sent.response;
    if raw {
        println!("{}", response.display(!no_pretty));
        return Ok(());
    }
    if output.is_none() {
        println!(
            "{} {} · {} · {}",
            response.http_version,
            response.status_text(),
            format_duration(response.elapsed_ms),
            human_size(response.size)
        );
    }
    if !sent.prepared.unresolved.is_empty() {
        eprintln!(
            "warning: unresolved variables: {}",
            sent.prepared.unresolved.join(", ")
        );
    }
    println!();
    print!("{}", response.display(!no_pretty));
    if !response.display(false).ends_with('\n') {
        println!();
    }
    Ok(())
}

fn collections(api: &Api, action: CollectionCmd, json: bool) -> Result<i32> {
    let value = match action {
        CollectionCmd::List => api.list_collections()?,
        CollectionCmd::Show { collection } => api.get_collection(&collection)?,
        CollectionCmd::Create { name, description } => {
            api.create_collection(&name, description.as_deref())?
        }
        CollectionCmd::Update {
            collection,
            name,
            description,
        } => {
            let patch = serde_json::json!({
                "name": name,
                "description": description,
            });
            api.update_collection(&collection, &patch)?
        }
        CollectionCmd::Delete { collection } => api.delete_collection(&collection)?,
        CollectionCmd::Export { collection, output } => {
            let value = api.export_collection(&collection)?;
            return write_value(value, output.as_deref(), json);
        }
    };
    print_value(&value, json, "collections");
    Ok(0)
}

fn requests(api: &Api, action: RequestCmd, json: bool) -> Result<i32> {
    match action {
        RequestCmd::List { collection } => {
            let value = api.list_requests(collection.as_deref())?;
            print_value(&value, json, "requests");
        }
        RequestCmd::Show { request } => {
            let value = api.get_request(&request)?;
            if json {
                print_json(&value);
            } else {
                print_request(&value);
            }
        }
        RequestCmd::Create(args) => {
            let new = NewRequest {
                collection: args.collection,
                folder_id: args.folder,
                name: Some(args.name),
                method: Some(args.method),
                url: Some(args.url),
                headers: headers_from(&args.headers)?,
                params: None,
                body: {
                    let inline = args.data.clone();
                    let form = args.form.clone();
                    body_from_parts(inline, None, None, form)?
                },
                auth: auth_from_flags(args.bearer.as_deref(), args.basic.as_deref(), None, "header")?,
                description: args.description,
            };
            let value = api.create_request(new)?;
            print_value(&value, json, "");
        }
        RequestCmd::Update(args) => {
            let patch = RequestPatch {
                name: args.name,
                method: args.method,
                url: args.url,
                headers: headers_from(&args.headers)?,
                params: None,
                body: body_from_parts(args.data, None, None, Vec::new())?,
                auth: auth_from_flags(args.bearer.as_deref(), args.basic.as_deref(), None, "header")?,
                description: args.description,
            };
            let value = api.update_request(&args.request, patch)?;
            print_value(&value, json, "");
        }
        RequestCmd::Delete { request } => {
            let value = api.delete_request(&request)?;
            print_value(&value, json, "");
        }
        RequestCmd::Duplicate { request } => {
            let value = api.duplicate_request(&request)?;
            print_value(&value, json, "");
        }
        RequestCmd::Send(args) => return send(api, args, json),
        RequestCmd::Curl { request } => {
            println!("{}", api.curl_for_request(&request)?);
        }
    }
    Ok(0)
}

fn environments(api: &Api, action: EnvCmd, json: bool) -> Result<i32> {
    match action {
        EnvCmd::List => print_value(&api.list_environments()?, json, "environments"),
        EnvCmd::Show { environment } => {
            let value = api.get_environment(&environment)?;
            if json {
                print_json(&value);
            } else {
                println!(
                    "{} ({})",
                    value["name"].as_str().unwrap_or(""),
                    value["id"].as_str().unwrap_or("")
                );
                for variable in value["variables"].as_array().cloned().unwrap_or_default() {
                    println!(
                        "  {} = {}",
                        variable["key"].as_str().unwrap_or(""),
                        if variable["secret"].as_bool().unwrap_or(false) {
                            "••••••".to_string()
                        } else {
                            variable["value"].as_str().unwrap_or("").to_string()
                        }
                    );
                }
            }
        }
        EnvCmd::Create { name, variables } => {
            let mut parsed = Vec::new();
            for assignment in variables {
                let (key, value) = split_assignment(&assignment)?;
                parsed.push(KeyValue::new(key, value));
            }
            print_value(&api.create_environment(&name, parsed)?, json, "");
        }
        EnvCmd::Delete { environment } => {
            print_value(&api.delete_environment(&environment)?, json, "");
        }
        EnvCmd::Set {
            environment,
            assignment,
            secret,
        } => {
            let (key, value) = split_assignment(&assignment)?;
            print_value(&api.set_variable(&environment, key, &value, secret)?, json, "");
        }
        EnvCmd::Unset { environment, key } => {
            print_value(&api.delete_variable(&environment, &key)?, json, "");
        }
        EnvCmd::Use { environment } => {
            let spec = environment.as_deref().filter(|spec| !spec.eq_ignore_ascii_case("none"));
            let value = api.activate_environment(spec)?;
            print_value(&value, json, "");
        }
    }
    Ok(0)
}

fn history(api: &Api, action: HistoryCmd, json: bool) -> Result<i32> {
    match action {
        HistoryCmd::List { limit } => {
            let value = api.history(limit)?;
            if json {
                print_json(&value);
            } else {
                for entry in value["entries"].as_array().cloned().unwrap_or_default() {
                    println!(
                        "{}  {:<7} {}  {}  {}",
                        entry["id"].as_str().unwrap_or(""),
                        entry["method"].as_str().unwrap_or(""),
                        entry["status"],
                        entry["url"].as_str().unwrap_or(""),
                        entry["ago"].as_str().unwrap_or(""),
                    );
                }
            }
        }
        HistoryCmd::Show { entry } => edit_json(api.history_entry(&entry)?, json)?,
        HistoryCmd::Clear => {
            print_value(&api.clear_history()?, json, "");
        }
    }
    Ok(0)
}

fn import(api: &Api, args: ImportArgs, json: bool) -> Result<i32> {
    let value = if args.file == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("cannot read stdin")?;
        api.import_text(&text, args.name.as_deref())?
    } else {
        api.import_file(&args.file, args.name.as_deref())?
    };
    if json {
        print_json(&value);
    } else {
        for collection in value["collections"].as_array().cloned().unwrap_or_default() {
            println!(
                "imported collection {} ({})",
                collection["name"].as_str().unwrap_or(""),
                collection["id"].as_str().unwrap_or("")
            );
        }
        for environment in value["environments"].as_array().cloned().unwrap_or_default() {
            println!(
                "imported environment {} ({})",
                environment["name"].as_str().unwrap_or(""),
                environment["id"].as_str().unwrap_or("")
            );
        }
    }
    Ok(0)
}

fn openapi(api: &Api, args: ImportArgs, json: bool) -> Result<i32> {
    let text = if args.file == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("cannot read stdin")?;
        text
    } else {
        std::fs::read_to_string(&args.file)
            .with_context(|| format!("cannot read `{}`", args.file))?
    };
    let value = api.import_openapi(&text, args.name.as_deref())?;
    if json {
        print_json(&value);
    } else {
        println!(
            "imported collection \"{}\" ({}) with {} requests",
            value["name"].as_str().unwrap_or(""),
            value["collection_id"].as_str().unwrap_or(""),
            value["requests"]
        );
        for warning in value["warnings"].as_array().cloned().unwrap_or_default() {
            eprintln!("warning: {}", warning.as_str().unwrap_or(""));
        }
    }
    Ok(0)
}

fn run_collection(api: &Api, args: RunArgs, json: bool) -> Result<i32> {
    let data = match &args.data {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .with_context(|| format!("cannot read `{}`", path.display()))?,
        ),
        None => None,
    };
    let value = api.run_collection(
        &args.collection,
        args.folder.as_deref(),
        args.env.as_deref(),
        args.iterations,
        args.delay_ms,
        data.as_deref(),
        !args.no_history,
    )?;
    let failed = value["failed"].as_u64().unwrap_or(0);
    let errored = value["errored"].as_u64().unwrap_or(0);
    if json {
        print_json(&value);
    } else {
        println!(
            "{} · {} iterations · {} passed · {} failed · {} errored",
            value["collection"].as_str().unwrap_or(""),
            value["iterations"],
            value["passed"],
            failed,
            errored
        );
        for run in value["runs"].as_array().cloned().unwrap_or_default() {
            let status = run["status"]
                .as_u64()
                .map(|status| status.to_string())
                .unwrap_or_else(|| "ERR".to_string());
            println!(
                "  {:<7} {:>4}  {:>6} ms  {}",
                run["method"].as_str().unwrap_or(""),
                status,
                run["elapsed_ms"],
                run["path"].as_str().unwrap_or("")
            );
            if let Some(error) = run["error"].as_str() {
                println!("    error: {error}");
            }
            for test in run["tests"]["results"].as_array().cloned().unwrap_or_default() {
                if !test["passed"].as_bool().unwrap_or(false) {
                    println!(
                        "    FAILED {} {}",
                        test["name"].as_str().unwrap_or(""),
                        test["error"].as_str().unwrap_or("")
                    );
                }
            }
        }
        if let Some(captured) = value["captured"].as_object()
            && !captured.is_empty()
        {
            println!("captured:");
            for (key, value) in captured {
                println!("  {key} = {}", value.as_str().unwrap_or(""));
            }
        }
    }
    if args.fail && (failed > 0 || errored > 0) {
        return Ok(1);
    }
    Ok(0)
}

fn codegen(api: &Api, request: &str, language: Option<String>, json: bool) -> Result<i32> {
    match language {
        Some(language) => {
            let code = api.code(request, &language)?;
            if json {
                print_json(&serde_json::json!({ "language": language, "code": code }));
            } else {
                println!("{code}");
            }
        }
        None => {
            let value = api.code_snippets(request)?;
            if json {
                print_json(&value);
            } else {
                for snippet in value["snippets"].as_array().cloned().unwrap_or_default() {
                    println!(
                        "----- {} ({}) -----",
                        snippet["label"].as_str().unwrap_or(""),
                        snippet["language"].as_str().unwrap_or("")
                    );
                    println!("{}\n", snippet["code"].as_str().unwrap_or(""));
                }
            }
        }
    }
    Ok(0)
}

fn cookies(api: &Api, action: CookieCmd, json: bool) -> Result<i32> {
    match action {
        CookieCmd::List => {
            let value = api.list_cookies()?;
            if json {
                print_json(&value);
            } else if value["count"].as_u64().unwrap_or(0) == 0 {
                println!("no cookies");
            } else {
                for cookie in value["cookies"].as_array().cloned().unwrap_or_default() {
                    println!(
                        "{}  {}{}{}  {}{}",
                        cookie["domain"].as_str().unwrap_or(""),
                        cookie["path"].as_str().unwrap_or("/"),
                        " ",
                        cookie["name"].as_str().unwrap_or(""),
                        "=",
                        cookie["value"].as_str().unwrap_or("")
                    );
                }
            }
        }
        CookieCmd::Delete { name, domain } => {
            let value = api.delete_cookie(&name, domain.as_deref())?;
            if json {
                print_json(&value);
            } else {
                println!("removed {}", value["removed"]);
            }
        }
        CookieCmd::Clear => {
            let value = api.clear_cookies()?;
            if json {
                print_json(&value);
            } else {
                println!("removed {} cookies", value["removed"]);
            }
        }
    }
    Ok(0)
}

fn oauth2(api: &Api, action: OAuth2Cmd, json: bool) -> Result<i32> {
    let value = match action {
        OAuth2Cmd::Token { request, env } => api.oauth2_token(&request, env.as_deref())?,
        OAuth2Cmd::Url { request, env } => {
            let value = api.oauth2_authorize_url(&request, env.as_deref())?;
            if json {
                print_json(&value);
            } else {
                println!("{}", value["url"].as_str().unwrap_or(""));
                eprintln!("state:    {}", value["state"].as_str().unwrap_or(""));
                eprintln!("verifier: {}", value["verifier"].as_str().unwrap_or(""));
            }
            return Ok(0);
        }
        OAuth2Cmd::Exchange {
            request,
            code,
            verifier,
            env,
        } => api.oauth2_exchange(&request, env.as_deref(), &code, verifier.as_deref())?,
    };
    if json {
        print_json(&value);
    } else {
        println!("access_token: {}", value["access_token"].as_str().unwrap_or(""));
        if let Some(refresh) = value["refresh_token"].as_str() {
            println!("refresh_token: {refresh}");
        }
        if value["expires_in"].as_u64().is_some() {
            println!("expires_in:   {}", value["expires_in"]);
        }
        println!("(stored on the request)");
    }
    Ok(0)
}

fn websocket(api: &Api, args: WsArgs, json: bool) -> Result<i32> {
    let mut headers = Vec::new();
    for value in &args.headers {
        let (key, val) = value
            .split_once(':')
            .ok_or_else(|| anyhow!("header `{value}` is not `Name: value`"))?;
        headers.push(KeyValue::new(key.trim(), val.trim()));
    }
    let value = api.websocket_send(&args.url, headers, &args.message, args.timeout)?;
    if json {
        print_json(&value);
    } else if value["count"].as_u64().unwrap_or(0) == 0 {
        println!("no messages received");
    } else {
        for message in value["messages"].as_array().cloned().unwrap_or_default() {
            println!(
                "[{}] {}",
                message["kind"].as_str().unwrap_or(""),
                message["text"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("<{} bytes>", message["bytes"]))
            );
        }
    }
    Ok(0)
}

fn export(api: &Api, args: ExportArgs, json: bool) -> Result<i32> {
    match args.action {
        ExportCmd::Collection { collection, output } => {
            write_value(api.export_collection(&collection)?, output.as_deref(), json)
        }
        ExportCmd::Env {
            environment,
            output,
        } => write_value(api.export_environment(&environment)?, output.as_deref(), json),
    }
}

fn curl_command(api: &Api, action: CurlCmd, json: bool) -> Result<i32> {
    match action {
        CurlCmd::Parse { command } => {
            let command = command.join(" ");
            let value = api.curl_parse(&command)?;
            if json {
                print_json(&value);
            } else {
                println!("{}", serde_json::to_string_pretty(&value)?);
            }
        }
        CurlCmd::From { request } => println!("{}", api.curl_for_request(&request)?),
    }
    Ok(0)
}

fn skill(action: SkillCmd) -> Result<i32> {
    let text = crate::skill::SKILL_MD;
    let path = crate::skill::install_path();
    match action {
        SkillCmd::Print => print!("{text}"),
        SkillCmd::Install { dir } => {
            let path = dir.map(|dir| dir.join("cpman").join("SKILL.md")).unwrap_or(path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("cannot create `{}`", parent.display()))?;
            }
            std::fs::write(&path, text)
                .with_context(|| format!("cannot write `{}`", path.display()))?;
            println!("installed skill at {}", path.display());
        }
        SkillCmd::Path => println!("{}", path.display()),
    }
    Ok(0)
}

// ----- argument helpers ------------------------------------------------

fn headers_from(values: &[String]) -> Result<Option<Vec<KeyValue>>> {
    if values.is_empty() {
        return Ok(None);
    }
    let mut headers = Vec::new();
    for value in values {
        let (key, val) = value
            .split_once(':')
            .ok_or_else(|| anyhow!("header `{value}` is not `Name: value`"))?;
        headers.push(KeyValue::new(key.trim(), val.trim()));
    }
    Ok(Some(headers))
}

fn body_from_args(args: &SendArgs) -> Result<Option<Body>> {
    body_from_parts(
        args.data.clone(),
        args.data_file.clone(),
        args.body_json.clone(),
        args.form.clone(),
    )
}

fn body_from_parts(
    data: Option<String>,
    data_file: Option<PathBuf>,
    body_json: Option<String>,
    form: Vec<String>,
) -> Result<Option<Body>> {
    if !form.is_empty() {
        let mut body = Body {
            kind: BodyKind::Multipart,
            ..Body::default()
        };
        for field in form {
            let (key, value) = split_assignment(&field)?;
            let mut entry = KeyValue::new(key, value.trim_start_matches('@'));
            if value.starts_with('@') {
                entry.kind = ValueKind::File;
            }
            body.form.push(entry);
        }
        return Ok(Some(body));
    }
    if let Some(spec) = body_json {
        let text = if spec == "-" {
            let mut buffer = String::new();
            std::io::stdin().read_to_string(&mut buffer)?;
            buffer
        } else if std::path::Path::new(&spec).exists() {
            std::fs::read_to_string(&spec)?
        } else {
            spec
        };
        let value: Value = serde_json::from_str(&text)
            .context("--body-json expects JSON or a path to a JSON file")?;
        return parse_body_value(&value);
    }
    if let Some(path) = data_file {
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read `{}`", path.display()))?;
        return Ok(Some(inline_body(text)));
    }
    if let Some(text) = data {
        return Ok(Some(inline_body(text)));
    }
    Ok(None)
}

fn parse_body_value(value: &Value) -> Result<Option<Body>> {
    crate::api::parse_body(Some(value))
}

fn inline_body(text: String) -> Body {
    let kind = if serde_json::from_str::<Value>(&text)
        .map(|value| value.is_object() || value.is_array())
        .unwrap_or(false)
    {
        BodyKind::Json
    } else {
        BodyKind::Text
    };
    Body {
        kind,
        text,
        ..Body::default()
    }
}

fn auth_from_flags(
    bearer: Option<&str>,
    basic: Option<&str>,
    api_key: Option<&str>,
    api_key_in: &str,
) -> Result<Option<Auth>> {
    if let Some(token) = bearer {
        return Ok(Some(Auth::Bearer {
            token: token.to_string(),
        }));
    }
    if let Some(credentials) = basic {
        let (username, password) = credentials
            .split_once(':')
            .ok_or_else(|| anyhow!("--basic expects `user:password`"))?;
        return Ok(Some(Auth::Basic {
            username: username.to_string(),
            password: password.to_string(),
        }));
    }
    if let Some(pair) = api_key {
        let (key, value) = split_assignment(pair)?;
        return Ok(Some(Auth::Apikey {
            key: key.to_string(),
            value: value.to_string(),
            location: if api_key_in.eq_ignore_ascii_case("query") {
                cpman_core::model::ApiKeyLocation::Query
            } else {
                cpman_core::model::ApiKeyLocation::Header
            },
        }));
    }
    Ok(None)
}

fn split_assignment(text: &str) -> Result<(&str, String)> {
    let (key, value) = text
        .split_once('=')
        .ok_or_else(|| anyhow!("expected `key=value`, got `{text}`"))?;
    Ok((key.trim(), value.to_string()))
}

fn format_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.2} s", ms as f64 / 1000.0)
    }
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_default());
}

fn print_value(value: &Value, json: bool, key: &str) {
    if json {
        print_json(value);
        return;
    }
    if !key.is_empty()
        && let Some(entries) = value[key].as_array()
    {
        for entry in entries {
            let id = entry["id"].as_str().unwrap_or("");
            let name = entry["name"].as_str().unwrap_or("");
            let method = entry["method"].as_str().unwrap_or("");
            println!("{id}  {method:<7} {name}  {}", entry["path"].as_str().or_else(|| entry["url"].as_str()).unwrap_or(""));
        }
        return;
    }
    print_json(value);
}

fn print_request(value: &Value) {
    println!(
        "{} {}",
        value["method"].as_str().unwrap_or(""),
        value["url"].as_str().unwrap_or("")
    );
    if let Some(path) = value["path"].as_str() {
        println!("{path}");
    }
    for header in value["headers"].as_array().cloned().unwrap_or_default() {
        println!(
            "  {}: {}{}",
            header["key"].as_str().unwrap_or(""),
            header["value"].as_str().unwrap_or(""),
            if header["enabled"].as_bool().unwrap_or(true) || header["enabled"].is_null() {
                ""
            } else {
                " (disabled)"
            }
        );
    }
    if let Some(body) = value.get("body")
        && body["text"].as_str().is_some_and(|text| !text.is_empty())
    {
        println!("\n{}", body["text"].as_str().unwrap_or(""));
    }
}

fn write_value(value: Value, output: Option<&std::path::Path>, _json: bool) -> Result<i32> {
    let text = serde_json::to_string_pretty(&value)?;
    match output {
        Some(path) => {
            std::fs::write(path, text + "\n")
                .with_context(|| format!("cannot write `{}`", path.display()))?;
            eprintln!("wrote {}", path.display());
        }
        None => println!("{text}"),
    }
    Ok(0)
}

fn edit_json(value: Value, json: bool) -> Result<()> {
    if json {
        print_json(&value);
    } else {
        print_json(&value);
    }
    Ok(())
}
