//! Workspace and history persistence under the user's config directory.
//!
//! The GUI and the MCP server are usually separate processes sharing these files. Writes are
//! atomic (write a temporary file, then rename), and the GUI reloads when the modification time
//! changes, so an edit made by an AI agent appears without restarting the app.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::cookies::CookieJar;
use crate::model::{HistoryEntry, ResponseSummary, Workspace};

pub const HISTORY_LIMIT: usize = 300;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid JSON in {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

/// The directory holding `workspace.json` and `history.json`.
pub fn default_home() -> PathBuf {
    if let Some(home) = std::env::var_os("CPMAN_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home);
    }
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    };
    base.unwrap_or_else(|| PathBuf::from(".cpman")).join("cpman")
}

pub struct Store {
    pub home: PathBuf,
    pub workspace: Workspace,
    pub history: Vec<HistoryEntry>,
    pub cookies: CookieJar,
    workspace_mtime: Option<SystemTime>,
    history_mtime: Option<SystemTime>,
    cookies_mtime: Option<SystemTime>,
}

impl Store {
    /// Opens the store at `home`, or at the default location, creating an empty workspace.
    pub fn open(home: Option<PathBuf>) -> Result<Self, StoreError> {
        let home = home.unwrap_or_else(default_home);
        let workspace_path = home.join("workspace.json");
        let workspace = if workspace_path.exists() {
            read_json(&workspace_path)?
        } else {
            Workspace::default()
        };
        let history_path = home.join("history.json");
        let history: Vec<HistoryEntry> = if history_path.exists() {
            read_json(&history_path).unwrap_or_default()
        } else {
            Vec::new()
        };
        let cookies_path = home.join("cookies.json");
        let cookies: CookieJar = if cookies_path.exists() {
            read_json(&cookies_path).unwrap_or_default()
        } else {
            CookieJar::default()
        };
        let mtime = modified(&workspace_path);
        let history_mtime = modified(&history_path);
        let cookies_mtime = modified(&cookies_path);
        let store = Self {
            home,
            workspace,
            history,
            cookies,
            workspace_mtime: mtime,
            history_mtime,
            cookies_mtime,
        };
        if !workspace_path.exists() {
            store.save_workspace()?;
        }
        Ok(store)
    }

    pub fn workspace_path(&self) -> PathBuf {
        self.home.join("workspace.json")
    }

    pub fn history_path(&self) -> PathBuf {
        self.home.join("history.json")
    }

    pub fn cookies_path(&self) -> PathBuf {
        self.home.join("cookies.json")
    }

    pub fn save(&self) -> Result<(), StoreError> {
        self.save_workspace()?;
        self.save_history()?;
        self.save_cookies()
    }

    pub fn save_cookies(&self) -> Result<(), StoreError> {
        write_json(&self.cookies_path(), &self.cookies)
    }

    pub fn save_workspace(&self) -> Result<(), StoreError> {
        write_json(&self.workspace_path(), &self.workspace)
    }

    pub fn save_history(&self) -> Result<(), StoreError> {
        write_json(&self.history_path(), &self.history)
    }

    /// Re-reads the workspace if another process wrote it. Returns whether it changed.
    pub fn reload_if_changed(&mut self) -> Result<bool, StoreError> {
        let path = self.workspace_path();
        let mtime = modified(&path);
        if mtime.is_none() || mtime == self.workspace_mtime {
            return Ok(false);
        }
        let workspace: Workspace = read_json(&path)?;
        self.workspace = workspace;
        self.workspace_mtime = mtime;
        Ok(true)
    }

    /// Adds a history entry, newest first, trimmed to the limit.
    pub fn record_history(&mut self, mut entry: HistoryEntry) {
        entry.id = if entry.id.is_empty() {
            crate::model::new_id()
        } else {
            entry.id
        };
        self.history.insert(0, entry);
        self.history.truncate(HISTORY_LIMIT);
        let _ = self.save_history();
        self.history_mtime = modified(&self.history_path());
    }

    pub fn clear_history(&mut self) -> Result<(), StoreError> {
        self.history.clear();
        self.save_history()
    }

    /// Reloads the history when another process appended to it.
    pub fn reload_history(&mut self) -> Result<(), StoreError> {
        if self.history_path().exists() {
            self.history = read_json(&self.history_path()).unwrap_or_default();
        }
        Ok(())
    }

    /// Reloads the cookie jar when another process wrote it.
    pub fn reload_cookies_if_changed(&mut self) -> Result<bool, StoreError> {
        let path = self.cookies_path();
        let mtime = modified(&path);
        if mtime.is_none() || mtime == self.cookies_mtime {
            return Ok(false);
        }
        self.cookies = read_json(&path).unwrap_or_default();
        self.cookies_mtime = mtime;
        Ok(true)
    }

    pub fn reload_cookies(&mut self) -> Result<(), StoreError> {
        if self.cookies_path().exists() {
            self.cookies = read_json(&self.cookies_path()).unwrap_or_default();
            self.cookies_mtime = modified(&self.cookies_path());
        }
        Ok(())
    }

    /// Reloads the history only if its modification time changed.
    pub fn reload_history_if_changed(&mut self) -> Result<bool, StoreError> {
        let mtime = modified(&self.history_path());
        if mtime.is_none() || mtime == self.history_mtime {
            return Ok(false);
        }
        self.reload_history()?;
        self.history_mtime = mtime;
        Ok(true)
    }
}

/// Builds the history entry for a completed exchange, truncating the body to keep the file small.
pub fn history_entry(
    request: &crate::model::Request,
    final_url: &str,
    response: &crate::http::ResponseData,
    at_ms: u64,
) -> HistoryEntry {
    let body_text = truncate_text(response, 256 * 1024);
    HistoryEntry {
        id: crate::model::new_id(),
        at_ms,
        method: request.method.clone(),
        url: final_url.to_string(),
        request_name: request.name.clone(),
        status: response.status,
        elapsed_ms: response.elapsed_ms,
        size: response.size,
        request: request.clone(),
        response: ResponseSummary {
            status: response.status,
            reason: response.reason.clone(),
            headers: response.headers.clone(),
            content_type: response.content_type.clone(),
            body_text,
            size: response.size,
            elapsed_ms: response.elapsed_ms,
            received_at_ms: response.received_at_ms,
            final_url: final_url.to_string(),
        },
    }
}

fn truncate_text(response: &crate::http::ResponseData, limit: usize) -> Option<String> {
    let text = response.text()?;
    if text.len() <= limit {
        return Some(text);
    }
    let mut cut = limit;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    Some(format!("{}\n… (truncated)", &text[..cut]))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, StoreError> {
    let data = fs::read(path).map_err(|source| StoreError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_slice(&data).map_err(|source| StoreError::Json {
        path: path.to_path_buf(),
        source,
    })
}

fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| StoreError::Write {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let data = serde_json::to_vec_pretty(value).map_err(|source| StoreError::Json {
        path: path.to_path_buf(),
        source: source.into(),
    })?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, &data).map_err(|source| StoreError::Write {
        path: tmp.clone(),
        source,
    })?;
    fs::rename(&tmp, path).map_err(|source| StoreError::Write {
        path: path.to_path_buf(),
        source,
    })
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_workspace() {
        let dir = std::env::temp_dir().join(format!("cpman-test-{}", crate::model::new_id()));
        let mut store = Store::open(Some(dir.clone())).unwrap();
        store.workspace.collections[0].name = "Renamed".into();
        store.save_workspace().unwrap();
        let reopened = Store::open(Some(dir.clone())).unwrap();
        assert_eq!(reopened.workspace.collections[0].name, "Renamed");
        let _ = fs::remove_dir_all(dir);
    }
}
