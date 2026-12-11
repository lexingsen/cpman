//! CPMan's core: an API client that can be driven by a window, a command line or an AI agent.
//!
//! The same [`model::Workspace`] is read and written by every surface. Requests are resolved
//! against environments and collections by [`prepare`], sent by [`http::send`], and the result is
//! captured as a [`http::ResponseData`] that the interface, the CLI and MCP tools all render.

pub mod auth_extra;
pub mod codegen;
pub mod cookies;
pub mod curl;
pub mod http;
pub mod model;
pub mod openapi;
pub mod postman;
pub mod prepare;
pub mod runner;
pub mod store;
pub mod tests;
pub mod time;
pub mod variables;
pub mod ws;

pub use http::{ResponseData, SendError};
pub use model::{Collection, Environment, Request, Workspace};
pub use prepare::Prepared;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Prepares and sends a request in one step.
pub fn execute(
    workspace: &Workspace,
    request: &Request,
    environment: Option<&Environment>,
    collection: Option<&Collection>,
) -> Result<(Prepared, ResponseData), SendError> {
    let prepared = prepare::prepare(workspace, request, environment, collection);
    let response = http::send(&prepared.request)?;
    Ok((prepared, response))
}
