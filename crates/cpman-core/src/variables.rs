//! `{{variable}}` substitution with environment, collection and global scopes.

use crate::model::{Auth, KeyValue};
use crate::time::{now_ms, iso8601};
use uuid::Uuid;

/// A resolution result, keeping what could not be resolved so the interface can warn.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resolved {
    pub text: String,
    pub unresolved: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Resolver {
    /// Highest precedence first: environment, collection, globals.
    pub scopes: Vec<Vec<KeyValue>>,
}

impl Resolver {
    pub fn new(
        environment: Option<&[KeyValue]>,
        collection: Option<&[KeyValue]>,
        globals: &[KeyValue],
    ) -> Self {
        let mut scopes = Vec::new();
        if let Some(environment) = environment {
            scopes.push(environment.to_vec());
        }
        if let Some(collection) = collection {
            scopes.push(collection.to_vec());
        }
        scopes.push(globals.to_vec());
        Self { scopes }
    }

    pub fn from_scopes(scopes: Vec<Vec<KeyValue>>) -> Self {
        Self { scopes }
    }

    pub fn lookup(&self, name: &str) -> Option<&str> {
        for scope in &self.scopes {
            if let Some(variable) = scope.iter().find(|v| v.enabled && v.key == name) {
                return Some(&variable.value);
            }
        }
        None
    }

    pub fn resolve(&self, input: &str) -> Resolved {
        let mut out = Resolved::default();
        self.resolve_into(input, 0, &mut out);
        out
    }

    fn resolve_into(&self, input: &str, depth: usize, out: &mut Resolved) {
        if depth > 8 || !input.contains("{{") {
            out.text.push_str(input);
            return;
        }
        let bytes = input.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i..].starts_with(b"{{") {
                if let Some(end) = input[i + 2..].find("}}") {
                    let name = input[i + 2..i + 2 + end].trim();
                    let value = self
                        .lookup(name)
                        .map(str::to_string)
                        .or_else(|| builtin(name));
                    match value {
                        Some(value) => {
                            if value.contains("{{") {
                                self.resolve_into(&value, depth + 1, out);
                            } else {
                                out.text.push_str(&value);
                            }
                        }
                        None => {
                            if !out.unresolved.iter().any(|u| u == name) {
                                out.unresolved.push(name.to_string());
                            }
                            out.text.push_str("{{");
                            out.text.push_str(name);
                            out.text.push_str("}}");
                        }
                    }
                    i += 2 + end + 2;
                    continue;
                }
            }
            let ch = input[i..].chars().next().unwrap_or('\0');
            out.text.push(ch);
            i += ch.len_utf8();
        }
    }

    pub fn resolve_str(&self, input: &str) -> String {
        self.resolve(input).text
    }
}

fn builtin(name: &str) -> Option<String> {
    let now = now_ms();
    match name {
        "$guid" | "$randomUUID" => Some(Uuid::new_v4().to_string()),
        "$timestamp" => Some((now / 1000).to_string()),
        "$isoTimestamp" => Some(iso8601(now)),
        "$randomInt" => Some((now % 1000).to_string()),
        _ => {
            if let Some(rest) = name.strip_prefix("$randomInt:") {
                let mut parts = rest.split(',');
                let min: i64 = parts.next()?.trim().parse().ok()?;
                let max: i64 = parts.next()?.trim().parse().ok()?;
                if min > max {
                    return Some(min.to_string());
                }
                let span = (max - min + 1).max(1) as u64;
                Some((min + (now % span) as i64).to_string())
            } else {
                None
            }
        }
    }
}

/// Picks the effective auth: `Inherit` walks the chain and the first concrete entry wins.
pub fn effective_auth(request_auth: &Auth, inherited: &[Auth]) -> Auth {
    if !request_auth.is_inherit() {
        return request_auth.clone();
    }
    for auth in inherited {
        if !auth.is_inherit() {
            return auth.clone();
        }
    }
    Auth::None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_scopes_in_order() {
        let env = vec![KeyValue::new("base", "https://env"), KeyValue::new("a", "env-a")];
        let collection = vec![KeyValue::new("a", "col-a"), KeyValue::new("b", "col-b")];
        let globals = vec![KeyValue::new("c", "global-c")];
        let resolver = Resolver::new(Some(&env), Some(&collection), &globals);
        let out = resolver.resolve("{{base}}/{{a}}/{{b}}/{{c}}");
        assert_eq!(out.text, "https://env/env-a/col-b/global-c");
        assert!(out.unresolved.is_empty());
    }

    #[test]
    fn keeps_unknown_variables() {
        let resolver = Resolver::default();
        let out = resolver.resolve("x={{missing}}");
        assert_eq!(out.text, "x={{missing}}");
        assert_eq!(out.unresolved, vec!["missing"]);
    }

    #[test]
    fn expands_nested_variables() {
        let scope = vec![
            KeyValue::new("host", "{{scheme}}://example.test"),
            KeyValue::new("scheme", "https"),
        ];
        let resolver = Resolver::new(None, Some(&scope), &[]);
        assert_eq!(resolver.resolve_str("{{host}}"), "https://example.test");
    }

    #[test]
    fn resolves_builtins() {
        let resolver = Resolver::default();
        let guid = resolver.resolve_str("{{$guid}}");
        assert_eq!(guid.len(), 36);
        assert!(resolver.resolve_str("{{$timestamp}}").parse::<u64>().is_ok());
    }
}
