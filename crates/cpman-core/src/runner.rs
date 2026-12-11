//! Collection runs: send requests in order, evaluate their tests, carry variables forward.
//!
//! A run may iterate with rows of data (a JSON array of objects, or a CSV file parsed by the
//! caller). Each row is overlaid on the active environment as variables for that iteration.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::model::{Collection, Environment, Folder, Item, KeyValue, Request};
use crate::store::{history_entry, Store};
use crate::tests::TestReport;

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Environment id or name. Empty uses the workspace's active environment.
    pub environment: String,
    /// 0 means "one iteration", or "one per data row" when data is supplied.
    pub iterations: u32,
    pub delay_ms: u64,
    /// One variable map per iteration.
    pub data: Vec<BTreeMap<String, String>>,
    pub record_history: bool,
}

#[derive(Debug, Clone)]
pub struct RequestRun {
    pub request_id: String,
    pub name: String,
    pub path: String,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub elapsed_ms: u64,
    pub tests: TestReport,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RunReport {
    pub runs: Vec<RequestRun>,
    /// Values captured with `set` during the run, last write wins.
    pub captured: BTreeMap<String, String>,
    pub iterations: u32,
}

impl RunReport {
    pub fn passed(&self) -> usize {
        self.runs
            .iter()
            .filter(|run| run.error.is_none() && run.tests.ok() && !run.tests.is_empty())
            .count()
    }

    pub fn failed(&self) -> usize {
        self.runs
            .iter()
            .filter(|run| run.error.is_none() && !run.tests.ok())
            .count()
    }

    pub fn errored(&self) -> usize {
        self.runs.iter().filter(|run| run.error.is_some()).count()
    }
}

/// The requests of a collection, depth-first, optionally restricted to a folder subtree.
///
/// Each entry is `(display path, request)`, with the path starting at the collection name.
pub fn requests_in(collection: &Collection, folder_id: Option<&str>) -> Vec<(String, Request)> {
    let mut out = Vec::new();
    match folder_id {
        None => collect_requests(&collection.items, &collection.name, &mut out),
        Some(id) => {
            if let Some(folder) = find_folder(&collection.items, id) {
                let prefix = format!("{} / {}", collection.name, folder.name);
                collect_requests(&folder.items, &prefix, &mut out);
            }
        }
    }
    out
}

fn collect_requests(items: &[Item], prefix: &str, out: &mut Vec<(String, Request)>) {
    for item in items {
        match item {
            Item::Folder(folder) => {
                let prefix = format!("{prefix} / {}", folder.name);
                collect_requests(&folder.items, &prefix, out);
            }
            Item::Request(request) => {
                out.push((format!("{prefix} / {}", request.name), request.clone()));
            }
        }
    }
}

fn find_folder<'a>(items: &'a [Item], folder_id: &str) -> Option<&'a Folder> {
    for item in items {
        if let Item::Folder(folder) = item {
            if folder.id == folder_id {
                return Some(folder);
            }
            if let Some(found) = find_folder(&folder.items, folder_id) {
                return Some(found);
            }
        }
    }
    None
}

/// Runs `collection` (or one of its folders) and returns a report.
///
/// The implementation prepares and sends each request with the store's cookie jar, records
/// history when asked, evaluates [`crate::tests`], and merges `set` captures into the variables
/// seen by later requests and iterations.
pub fn run(
    store: &mut Store,
    collection: &Collection,
    options: &RunOptions,
) -> Result<RunReport, String> {
    // Environment variables: an explicitly named environment, the active one, or none at all.
    let environment_variables: Vec<KeyValue> = if options.environment.is_empty() {
        store
            .workspace
            .active_environment()
            .map(|environment| environment.variables.clone())
            .unwrap_or_default()
    } else {
        let environment = store
            .workspace
            .environments
            .iter()
            .find(|environment| {
                environment.id == options.environment
                    || environment.name.eq_ignore_ascii_case(&options.environment)
            })
            .ok_or_else(|| {
                format!("no environment matches `{}`", options.environment)
            })?;
        environment.variables.clone()
    };
    let base_variables: Vec<KeyValue> = environment_variables
        .into_iter()
        .filter(|variable| variable.enabled)
        .collect();

    let mut iterations = options.iterations;
    if iterations == 0 {
        iterations = if options.data.is_empty() {
            1
        } else {
            u32::try_from(options.data.len()).unwrap_or(u32::MAX)
        };
    }
    let iterations = iterations.max(1);

    let requests = requests_in(collection, None);
    let total_sends = requests.len().saturating_mul(iterations as usize);

    let mut captured: BTreeMap<String, String> = BTreeMap::new();
    let mut runs: Vec<RequestRun> = Vec::new();
    let mut sent = 0usize;

    for iteration in 0..iterations {
        let data_row = if options.data.is_empty() {
            None
        } else {
            Some(&options.data[iteration as usize % options.data.len()])
        };

        // Environment, then the data row, then earlier captures: later scopes win.
        let mut variables = base_variables.clone();
        if let Some(row) = data_row {
            for (key, value) in row {
                overlay(&mut variables, key, value);
            }
        }
        for (key, value) in &captured {
            overlay(&mut variables, key, value);
        }
        let temp_environment = Environment {
            id: "__run".to_string(),
            name: "run".to_string(),
            variables,
        };

        for (path, request) in &requests {
            let prepared = crate::prepare::prepare(
                &store.workspace,
                request,
                Some(&temp_environment),
                Some(collection),
            );

            let mut request_run = RequestRun {
                request_id: request.id.clone(),
                name: request.name.clone(),
                path: path.clone(),
                method: request.method.clone(),
                url: prepared.request.url.clone(),
                status: None,
                elapsed_ms: 0,
                tests: TestReport::default(),
                error: None,
            };

            match crate::http::send_with_jar(&prepared.request, Some(&mut store.cookies)) {
                Ok(response) => {
                    request_run.status = Some(response.status);
                    request_run.elapsed_ms = response.elapsed_ms;
                    // The stub implementation is avoided for empty scripts; has_tests is cheap and
                    // also skips comment-only scripts, which evaluate to the same empty report.
                    let test_report = if crate::tests::has_tests(&request.tests) {
                        crate::tests::evaluate(&request.tests, &response)
                    } else {
                        TestReport::default()
                    };
                    for (key, value) in &test_report.captured {
                        captured.insert(key.clone(), value.clone());
                    }
                    request_run.tests = test_report;

                    if options.record_history {
                        let _ = store.reload_history();
                        let entry =
                            history_entry(request, &response.final_url, &response, crate::time::now_ms());
                        store.record_history(entry);
                    }
                }
                Err(error) => {
                    request_run.error = Some(error.to_string());
                }
            }

            let _ = store.save_cookies();
            runs.push(request_run);
            sent += 1;

            if options.delay_ms > 0 && sent < total_sends {
                std::thread::sleep(Duration::from_millis(options.delay_ms));
            }
        }
    }

    Ok(RunReport {
        runs,
        captured,
        iterations,
    })
}

/// Applies a variable assignment, replacing an existing key instead of shadowing it.
fn overlay(variables: &mut Vec<KeyValue>, key: &str, value: &str) {
    if let Some(existing) = variables.iter_mut().find(|variable| variable.key == key) {
        existing.value = value.to_string();
        existing.enabled = true;
    } else {
        variables.push(KeyValue::new(key, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Collection, Environment, Folder, Item, KeyValue, Request};
    use crate::store::Store;
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    /// A throwaway HTTP server that answers `expected` requests with a JSON body.
    fn serve_body(expected: usize, body: &str) -> String {
        let body = body.to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for _ in 0..expected {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buffer = [0u8; 8192];
                    let _ = stream.read(&mut buffer);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                }
            }
        });
        format!("http://{address}")
    }

    fn serve_echo(expected: usize) -> String {
        serve_body(expected, "{\"ok\":true}")
    }

    fn temp_store() -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("cpman-runner-{}", crate::model::new_id()));
        let store = Store::open(Some(dir.clone())).unwrap();
        (store, dir)
    }

    #[test]
    fn requests_in_walks_depth_first_with_paths() {
        let mut collection = Collection::new("Col");
        let mut folder = Folder::new("A");
        folder
            .items
            .push(Item::Request(Request::new("One", "GET", "https://example.test/1")));
        let mut nested = Folder::new("B");
        nested
            .items
            .push(Item::Request(Request::new("Two", "GET", "https://example.test/2")));
        folder.items.push(Item::Folder(nested));
        collection.items.push(Item::Folder(folder.clone()));
        collection.items.push(Item::Request(Request::new(
            "Root",
            "GET",
            "https://example.test/root",
        )));

        let all: Vec<String> = requests_in(&collection, None)
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        assert_eq!(
            all,
            vec!["Col / A / One", "Col / A / B / Two", "Col / Root"]
        );

        let in_folder: Vec<String> = requests_in(&collection, Some(&folder.id))
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        assert_eq!(in_folder, vec!["Col / A / One", "Col / A / B / Two"]);

        assert!(requests_in(&collection, Some("missing")).is_empty());
    }

    #[test]
    fn run_iterates_data_rows_and_sends_each_request() {
        let base = serve_echo(2);
        let (mut store, dir) = temp_store();
        store.workspace.collections.clear();
        store.workspace.environments.clear();
        store.workspace.active_environment = None;

        let mut environment = Environment::new("Run");
        environment
            .variables
            .push(KeyValue::new("baseUrl", base.clone()));
        store.workspace.environments.push(environment.clone());

        let mut collection = Collection::new("Run Collection");
        let request = Request::new("Echo", "GET", "{{baseUrl}}/echo?row={{row}}");
        let request_id = request.id.clone();
        collection.items.push(Item::Request(request));

        let data = vec![
            BTreeMap::from([("row".to_string(), "1".to_string())]),
            BTreeMap::from([("row".to_string(), "2".to_string())]),
        ];
        let options = RunOptions {
            environment: environment.id.clone(),
            iterations: 0,
            delay_ms: 0,
            data,
            record_history: false,
        };

        let report = run(&mut store, &collection, &options).unwrap();
        assert_eq!(report.iterations, 2);
        assert_eq!(report.runs.len(), 2);
        assert_eq!(report.runs[0].request_id, request_id);
        assert_eq!(report.runs[0].path, "Run Collection / Echo");
        assert!(report.runs[0].url.ends_with("row=1"), "{}", report.runs[0].url);
        assert!(report.runs[1].url.ends_with("row=2"), "{}", report.runs[1].url);
        for run in &report.runs {
            assert_eq!(run.status, Some(200), "{:?}", run.error);
            assert!(run.error.is_none());
            assert!(run.tests.is_empty());
        }
        assert!(report.captured.is_empty());
        assert_eq!(report.errored(), 0);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn run_evaluates_tests_and_carries_captures() {
        let base = serve_body(1, "{\"token\":\"abc\"}");
        let (mut store, dir) = temp_store();
        store.workspace.collections.clear();
        store.workspace.environments.clear();
        store.workspace.active_environment = None;

        let mut environment = Environment::new("Run");
        environment
            .variables
            .push(KeyValue::new("baseUrl", base.clone()));
        store.workspace.environments.push(environment.clone());

        let mut collection = Collection::new("Tests");
        let mut request = Request::new("Token", "GET", "{{baseUrl}}/token");
        request.tests = "status == 200\nset token = json $.token".to_string();
        collection.items.push(Item::Request(request));

        let options = RunOptions {
            environment: environment.id.clone(),
            iterations: 1,
            delay_ms: 0,
            data: Vec::new(),
            record_history: false,
        };
        let report = run(&mut store, &collection, &options).unwrap();
        assert_eq!(report.runs.len(), 1);
        let request_run = &report.runs[0];
        assert_eq!(request_run.status, Some(200));
        assert!(!request_run.tests.is_empty());
        assert!(request_run.tests.ok());
        assert!(request_run.tests.captured.iter().any(|(name, value)| {
            name == "token" && value == "abc"
        }));
        assert_eq!(
            report.captured.get("token").map(String::as_str),
            Some("abc")
        );
        assert_eq!(report.passed(), 1);
        assert_eq!(report.failed(), 0);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn run_rejects_an_unknown_environment() {
        let (mut store, dir) = temp_store();
        let collection = Collection::new("Empty");
        let options = RunOptions {
            environment: "does-not-exist".to_string(),
            ..RunOptions::default()
        };
        let error = run(&mut store, &collection, &options).unwrap_err();
        assert!(error.contains("does-not-exist"), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
