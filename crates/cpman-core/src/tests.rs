//! Response assertions, one expression per line.
//!
//! The syntax is intentionally small and line-oriented so it is easy to write, read and run in
//! the CLI, the window and MCP. Each line is a test; an optional `[name]` prefix names it.
//!
//! ```text
//! status == 200
//! [fast] responseTime < 500
//! header "Content-Type" contains "json"
//! body contains "ok"
//! json $.data.id exists
//! [has token] json $.token exists
//! set token = json $.token
//! set requestId = header "X-Request-Id"
//! ```
//!
//! Operators: `==`, `!=`, `<`, `<=`, `>`, `>=`, `contains`, `startswith`, `endswith`, `exists`,
//! `missing`. Combine with `&&` / `||`; `#` starts a comment. `set NAME = SOURCE` captures a value
//! from `json $.path`, `header "Name"` or `body` for later requests in a collection run.

use crate::http::ResponseData;

#[derive(Debug, Clone, PartialEq)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TestReport {
    pub results: Vec<TestResult>,
    /// `set` captures, in script order.
    pub captured: Vec<(String, String)>,
}

impl TestReport {
    pub fn passed(&self) -> usize {
        self.results.iter().filter(|result| result.passed).count()
    }

    pub fn failed(&self) -> usize {
        self.results.len() - self.passed()
    }

    pub fn is_empty(&self) -> bool {
        self.results.is_empty()
    }

    /// True when every test passed, including the trivial case of no tests.
    pub fn ok(&self) -> bool {
        self.failed() == 0
    }
}

/// Whether a script contains at least one assertion (comments and blank lines do not count).
pub fn has_tests(script: &str) -> bool {
    script.lines().any(|line| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with('#')
    })
}

/// Evaluates every line of `script` against `response`.
///
/// A malformed line becomes a failed test with its parse error; evaluation never panics.
pub fn evaluate(script: &str, response: &ResponseData) -> TestReport {
    let mut report = TestReport::default();
    for raw_line in script.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, rest) = match split_name(line) {
            Ok(parts) => parts,
            Err(error) => {
                report.results.push(TestResult {
                    name: line.to_string(),
                    passed: false,
                    error: Some(error),
                });
                continue;
            }
        };
        let rest = rest.trim();
        if rest.is_empty() {
            report.results.push(TestResult {
                name,
                passed: false,
                error: Some("empty expression".into()),
            });
            continue;
        }
        if is_set_line(rest) {
            match evaluate_set(rest, response) {
                Ok(Some(capture)) => report.captured.push(capture),
                // A capture whose source cannot be resolved is skipped: `set` is not a test.
                Ok(None) => {}
                Err(error) => report.results.push(TestResult {
                    name,
                    passed: false,
                    error: Some(error),
                }),
            }
            continue;
        }
        match parse_assertion(rest) {
            Ok(expression) => {
                let passed = eval_expression(&expression, response);
                report.results.push(TestResult {
                    name,
                    passed,
                    error: None,
                });
            }
            Err(error) => report.results.push(TestResult {
                name,
                passed: false,
                error: Some(error),
            }),
        }
    }
    report
}

/// Splits an optional `[name]` prefix from the rest of the line.
fn split_name(line: &str) -> Result<(String, String), String> {
    if let Some(stripped) = line.strip_prefix('[') {
        if let Some(end) = stripped.find(']') {
            let name = stripped[..end].trim();
            if name.is_empty() {
                return Err("test name between `[` and `]` is empty".into());
            }
            Ok((name.to_string(), stripped[end + 1..].to_string()))
        } else {
            Err("unterminated test name: missing `]`".into())
        }
    } else {
        Ok((line.to_string(), line.to_string()))
    }
}

fn is_set_line(line: &str) -> bool {
    match line.strip_prefix("set") {
        Some(rest) => {
            rest.is_empty()
                || rest
                    .chars()
                    .next()
                    .map(char::is_whitespace)
                    .unwrap_or(false)
        }
        None => false,
    }
}

/// A `set NAME = SOURCE` capture.
enum Source {
    Json(Vec<Segment>),
    Header(String),
    Body,
}

fn evaluate_set(
    line: &str,
    response: &ResponseData,
) -> Result<Option<(String, String)>, String> {
    let after_set = line.strip_prefix("set").unwrap_or(line).trim_start();
    if after_set.is_empty() {
        return Err("set expects `NAME = SOURCE`".into());
    }
    let name_end = after_set
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(after_set.len());
    let name = &after_set[..name_end];
    if name.is_empty() {
        return Err("set expects a variable name".into());
    }
    let after_name = after_set[name_end..].trim_start();
    if !after_name.starts_with('=') {
        return Err(format!("set `{name}` expects `=` before the source"));
    }
    if after_name.starts_with("==") {
        return Err("set expects a single `=`".into());
    }
    let source_text = after_name[1..].trim();
    if source_text.is_empty() {
        return Err(format!(
            "set `{name}` expects a source: `json $.path`, `header \"Name\"` or `body`"
        ));
    }
    let source = parse_source(source_text)?;
    Ok(resolve_source(&source, response).map(|value| (name.to_string(), value)))
}

fn parse_source(text: &str) -> Result<Source, String> {
    let tokens = lex(text)?;
    match tokens.as_slice() {
        [Token::Ident(word)] if word.eq_ignore_ascii_case("body") => Ok(Source::Body),
        [Token::Ident(word), Token::Str(name)] if word.eq_ignore_ascii_case("header") => {
            Ok(Source::Header(name.clone()))
        }
        [Token::Ident(word), Token::Ident(path)]
            if word.eq_ignore_ascii_case("json") || word.eq_ignore_ascii_case("jsonpath") =>
        {
            Ok(Source::Json(parse_json_path(path)?))
        }
        _ => Err(format!("unsupported set source `{text}`")),
    }
}

fn resolve_source(source: &Source, response: &ResponseData) -> Option<String> {
    match source {
        Source::Body => Some(
            response
                .text()
                .unwrap_or_else(|| String::from_utf8_lossy(&response.body).into_owned()),
        ),
        Source::Header(name) => response.header(name).map(str::to_string),
        Source::Json(path) => json_at(response, path).map(|value| value.text()),
    }
}

#[derive(Debug, Clone)]
enum Token {
    Ident(String),
    Str(String),
    Op(Op),
    And,
    Or,
    LParen,
    RParen,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

fn describe_token(token: &Token) -> String {
    match token {
        Token::Ident(word) => format!("`{word}`"),
        Token::Str(_) => "a string".into(),
        Token::Op(op) => format!("`{}`", op_text(*op)),
        Token::And => "`&&`".into(),
        Token::Or => "`||`".into(),
        Token::LParen => "`(`".into(),
        Token::RParen => "`)`".into(),
    }
}

fn op_text(op: Op) -> &'static str {
    match op {
        Op::Eq => "==",
        Op::Ne => "!=",
        Op::Lt => "<",
        Op::Le => "<=",
        Op::Gt => ">",
        Op::Ge => ">=",
    }
}

fn lex(input: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            '"' | '\'' => {
                let (text, next) = read_quoted(&chars, i)?;
                tokens.push(Token::Str(text));
                i = next;
            }
            '&' => {
                if chars.get(i + 1) == Some(&'&') {
                    tokens.push(Token::And);
                    i += 2;
                } else {
                    return Err("expected `&&` (use `&&` or `and`)".into());
                }
            }
            '|' => {
                if chars.get(i + 1) == Some(&'|') {
                    tokens.push(Token::Or);
                    i += 2;
                } else {
                    return Err("expected `||` (use `||` or `or`)".into());
                }
            }
            '=' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::Op(Op::Eq));
                    i += 2;
                } else {
                    return Err("expected `==`".into());
                }
            }
            '!' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::Op(Op::Ne));
                    i += 2;
                } else {
                    return Err("expected `!=`".into());
                }
            }
            '<' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::Op(Op::Le));
                    i += 2;
                } else {
                    tokens.push(Token::Op(Op::Lt));
                    i += 1;
                }
            }
            '>' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::Op(Op::Ge));
                    i += 2;
                } else {
                    tokens.push(Token::Op(Op::Gt));
                    i += 1;
                }
            }
            _ => {
                let (text, next) = read_bare(&chars, i)?;
                tokens.push(Token::Ident(text));
                i = next;
            }
        }
    }
    Ok(tokens)
}

/// Reads a quoted string; `start` points at the opening quote.
fn read_quoted(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let quote = match chars.get(start) {
        Some(&quote) if quote == '"' || quote == '\'' => quote,
        _ => return Err("expected a quoted string".into()),
    };
    let mut i = start + 1;
    let mut out = String::new();
    while i < chars.len() {
        let c = chars[i];
        if c == quote {
            return Ok((out, i + 1));
        }
        if c == '\\' {
            let escaped = match chars.get(i + 1) {
                Some(&escaped) => escaped,
                None => return Err("unterminated escape sequence".into()),
            };
            out.push(match escaped {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '\\' => '\\',
                '"' => '"',
                '\'' => '\'',
                other => other,
            });
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
    Err("unterminated string literal".into())
}

/// Reads a bare word. Bracket groups (`[0]`, `["a b"]`) are kept whole so json paths survive.
fn read_bare(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let mut i = start;
    let mut out = String::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || matches!(c, '(' | ')' | '&' | '|' | '=' | '!' | '<' | '>') {
            break;
        }
        if c == '[' {
            let mut j = i + 1;
            let mut closed = false;
            while j < chars.len() {
                let d = chars[j];
                if d == '"' || d == '\'' {
                    let (_, next) = read_quoted(chars, j)?;
                    j = next;
                    continue;
                }
                if d == ']' {
                    j += 1;
                    closed = true;
                    break;
                }
                j += 1;
            }
            if !closed {
                return Err("unterminated `[` in a json path".into());
            }
            out.extend(chars[i..j].iter().copied());
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
    }
    if out.is_empty() {
        return Err("unexpected character".into());
    }
    Ok((out, i))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Contains,
    StartsWith,
    EndsWith,
    Exists,
    Missing,
}

impl From<Op> for CmpOp {
    fn from(op: Op) -> Self {
        match op {
            Op::Eq => CmpOp::Eq,
            Op::Ne => CmpOp::Ne,
            Op::Lt => CmpOp::Lt,
            Op::Le => CmpOp::Le,
            Op::Gt => CmpOp::Gt,
            Op::Ge => CmpOp::Ge,
        }
    }
}

#[derive(Debug, Clone)]
enum Segment {
    Key(String),
    Index(usize),
}

#[derive(Debug, Clone)]
enum Subject {
    Status,
    Elapsed,
    Header(String),
    Body,
    Json(Vec<Segment>),
}

#[derive(Debug, Clone)]
enum Expr {
    Compare {
        subject: Subject,
        op: CmpOp,
        value: Option<Value>,
    },
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone)]
enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

impl Value {
    fn number(&self) -> Option<f64> {
        match self {
            Value::Int(value) => Some(*value as f64),
            Value::Float(value) => Some(*value),
            Value::Str(text) => text.parse::<f64>().ok(),
            Value::Bool(_) | Value::Null => None,
        }
    }

    fn text(&self) -> String {
        match self {
            Value::Null => "null".into(),
            Value::Bool(value) => value.to_string(),
            Value::Int(value) => value.to_string(),
            Value::Float(value) => value.to_string(),
            Value::Str(text) => text.clone(),
        }
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Result<Token, String> {
        match self.tokens.get(self.pos).cloned() {
            Some(token) => {
                self.pos += 1;
                Ok(token)
            }
            None => Err("unexpected end of expression".into()),
        }
    }

    fn parse(mut self) -> Result<Expr, String> {
        if self.tokens.is_empty() {
            return Err("empty expression".into());
        }
        let expression = self.parse_or()?;
        if let Some(token) = self.peek() {
            return Err(format!(
                "unexpected {} after the expression",
                describe_token(token)
            ));
        }
        Ok(expression)
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_and()?;
        loop {
            let is_or = matches!(self.peek(), Some(Token::Or))
                || matches!(self.peek(), Some(Token::Ident(word)) if word.eq_ignore_ascii_case("or"));
            if !is_or {
                break;
            }
            self.pos += 1;
            let right = self.parse_and()?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_atom()?;
        loop {
            let is_and = matches!(self.peek(), Some(Token::And))
                || matches!(self.peek(), Some(Token::Ident(word)) if word.eq_ignore_ascii_case("and"));
            if !is_and {
                break;
            }
            self.pos += 1;
            let right = self.parse_atom()?;
            left = Expr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_atom(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Token::LParen) => {
                self.pos += 1;
                let expression = self.parse_or()?;
                match self.next()? {
                    Token::RParen => Ok(expression),
                    other => Err(format!(
                        "expected `)` but found {}",
                        describe_token(&other)
                    )),
                }
            }
            Some(_) => self.parse_comparison(),
            None => Err("unexpected end of expression".into()),
        }
    }

    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let token = self.next()?;
        let word = match token {
            Token::Ident(word) => word,
            other => {
                return Err(format!(
                    "expected an assertion but found {}",
                    describe_token(&other)
                ));
            }
        };
        match word.to_ascii_lowercase().as_str() {
            "status" | "code" => {
                let op = self.parse_comparison_op(false)?;
                let value = self.parse_value()?;
                Ok(Expr::Compare {
                    subject: Subject::Status,
                    op,
                    value: Some(value),
                })
            }
            "responsetime" | "time" => {
                let op = self.parse_comparison_op(false)?;
                let value = self.parse_value()?;
                Ok(Expr::Compare {
                    subject: Subject::Elapsed,
                    op,
                    value: Some(value),
                })
            }
            "header" => self.parse_header_comparison(),
            "body" => {
                let op = self.parse_comparison_op(true)?;
                let value = self.parse_value()?;
                Ok(Expr::Compare {
                    subject: Subject::Body,
                    op,
                    value: Some(value),
                })
            }
            "json" | "jsonpath" => self.parse_json_comparison(),
            _ => Err(format!("unknown assertion `{word}`")),
        }
    }

    fn parse_comparison_op(&mut self, allow_string: bool) -> Result<CmpOp, String> {
        let token = self.next()?;
        match token {
            Token::Op(op) => Ok(CmpOp::from(op)),
            Token::Ident(word) if allow_string => {
                match word.to_ascii_lowercase().as_str() {
                    "contains" => Ok(CmpOp::Contains),
                    "startswith" => Ok(CmpOp::StartsWith),
                    "endswith" => Ok(CmpOp::EndsWith),
                    _ => Err(format!("expected a comparison operator but found `{word}`")),
                }
            }
            other => Err(format!(
                "expected a comparison operator but found {}",
                describe_token(&other)
            )),
        }
    }

    fn parse_value(&mut self) -> Result<Value, String> {
        let token = self.next()?;
        match token {
            Token::Str(text) => Ok(Value::Str(text)),
            Token::Ident(raw) => match raw.to_ascii_lowercase().as_str() {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                "null" => Ok(Value::Null),
                _ => {
                    if let Ok(int) = raw.parse::<i64>() {
                        Ok(Value::Int(int))
                    } else if let Ok(float) = raw.parse::<f64>() {
                        if float.is_finite() {
                            Ok(Value::Float(float))
                        } else {
                            Ok(Value::Str(raw))
                        }
                    } else {
                        Ok(Value::Str(raw))
                    }
                }
            },
            other => Err(format!(
                "expected a value but found {}",
                describe_token(&other)
            )),
        }
    }

    fn parse_header_comparison(&mut self) -> Result<Expr, String> {
        let name = match self.next()? {
            Token::Str(name) => name,
            other => {
                return Err(format!(
                    "header expects a quoted name but found {}",
                    describe_token(&other)
                ));
            }
        };
        match self.peek().cloned() {
            Some(Token::Ident(word)) if word.eq_ignore_ascii_case("exists") => {
                self.pos += 1;
                Ok(Expr::Compare {
                    subject: Subject::Header(name),
                    op: CmpOp::Exists,
                    value: None,
                })
            }
            Some(Token::Ident(word)) if word.eq_ignore_ascii_case("missing") => {
                self.pos += 1;
                Ok(Expr::Compare {
                    subject: Subject::Header(name),
                    op: CmpOp::Missing,
                    value: None,
                })
            }
            Some(Token::Op(_)) | Some(Token::Ident(_)) => {
                let op = self.parse_comparison_op(true)?;
                let value = self.parse_value()?;
                Ok(Expr::Compare {
                    subject: Subject::Header(name),
                    op,
                    value: Some(value),
                })
            }
            Some(other) => Err(format!(
                "expected `exists`, `missing` or an operator but found {}",
                describe_token(&other)
            )),
            None => Err("expected `exists`, `missing` or an operator after the header name".into()),
        }
    }

    fn parse_json_comparison(&mut self) -> Result<Expr, String> {
        let raw = match self.next()? {
            Token::Ident(path) => path,
            other => {
                return Err(format!(
                    "json expects a path like `$.a.b` but found {}",
                    describe_token(&other)
                ));
            }
        };
        let path = parse_json_path(&raw)?;
        match self.peek().cloned() {
            Some(Token::Ident(word)) if word.eq_ignore_ascii_case("exists") => {
                self.pos += 1;
                Ok(Expr::Compare {
                    subject: Subject::Json(path),
                    op: CmpOp::Exists,
                    value: None,
                })
            }
            Some(Token::Ident(word)) if word.eq_ignore_ascii_case("missing") => {
                self.pos += 1;
                Ok(Expr::Compare {
                    subject: Subject::Json(path),
                    op: CmpOp::Missing,
                    value: None,
                })
            }
            Some(Token::Op(_)) | Some(Token::Ident(_)) => {
                let op = self.parse_comparison_op(true)?;
                let value = self.parse_value()?;
                Ok(Expr::Compare {
                    subject: Subject::Json(path),
                    op,
                    value: Some(value),
                })
            }
            Some(other) => Err(format!(
                "expected `exists`, `missing` or an operator but found {}",
                describe_token(&other)
            )),
            None => Err("json path needs `exists`, `missing` or a comparison".into()),
        }
    }
}

fn parse_assertion(text: &str) -> Result<Expr, String> {
    Parser::new(lex(text)?).parse()
}

/// Parses a `$.a.b[0]["quoted key"]` path into navigation segments.
fn parse_json_path(raw: &str) -> Result<Vec<Segment>, String> {
    let chars: Vec<char> = raw.chars().collect();
    if chars.first() != Some(&'$') {
        return Err(format!("json path `{raw}` must start with `$`"));
    }
    let mut segments = Vec::new();
    let mut i = 1;
    while i < chars.len() {
        match chars[i] {
            '.' => {
                i += 1;
                if i >= chars.len() {
                    return Err("json path ends with `.`".into());
                }
                if chars[i] == '"' || chars[i] == '\'' {
                    let (key, next) = read_quoted(&chars, i)?;
                    i = next;
                    segments.push(Segment::Key(key));
                } else {
                    let start = i;
                    while i < chars.len() && chars[i] != '.' && chars[i] != '[' {
                        i += 1;
                    }
                    if start == i {
                        return Err("empty key in json path".into());
                    }
                    let key: String = chars[start..i].iter().collect();
                    segments.push(Segment::Key(key));
                }
            }
            '[' => {
                i += 1;
                if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                    let (key, next) = read_quoted(&chars, i)?;
                    i = next;
                    if chars.get(i) != Some(&']') {
                        return Err("expected `]` after a quoted key in json path".into());
                    }
                    i += 1;
                    segments.push(Segment::Key(key));
                } else {
                    let start = i;
                    while i < chars.len() && chars[i] != ']' {
                        i += 1;
                    }
                    if i >= chars.len() || start == i {
                        return Err("expected an array index in json path".into());
                    }
                    let text: String = chars[start..i].iter().collect();
                    let index = text.trim().parse::<usize>().map_err(|_| {
                        format!("invalid array index `{text}` in json path")
                    })?;
                    i += 1;
                    segments.push(Segment::Index(index));
                }
            }
            other => return Err(format!("unexpected `{other}` in json path")),
        }
    }
    Ok(segments)
}

fn eval_expression(expression: &Expr, response: &ResponseData) -> bool {
    match expression {
        Expr::And(left, right) => {
            eval_expression(left, response) && eval_expression(right, response)
        }
        Expr::Or(left, right) => {
            eval_expression(left, response) || eval_expression(right, response)
        }
        Expr::Compare { subject, op, value } => {
            eval_comparison(subject, *op, value.as_ref(), response)
        }
    }
}

fn eval_comparison(
    subject: &Subject,
    op: CmpOp,
    value: Option<&Value>,
    response: &ResponseData,
) -> bool {
    match subject {
        Subject::Status => compare_values(&Value::Int(response.status as i64), op, value),
        Subject::Elapsed => compare_values(&Value::Int(response.elapsed_ms as i64), op, value),
        Subject::Header(name) => match response.header(name) {
            Some(header) => compare_values(&Value::Str(header.to_string()), op, value),
            None => op == CmpOp::Missing,
        },
        Subject::Body => {
            let text = response.text().unwrap_or_default();
            compare_values(&Value::Str(text), op, value)
        }
        Subject::Json(path) => match json_at(response, path) {
            None => op == CmpOp::Missing,
            Some(found) => match op {
                CmpOp::Exists => !matches!(found, Value::Null),
                CmpOp::Missing => matches!(found, Value::Null),
                _ => compare_values(&found, op, value),
            },
        },
    }
}

fn compare_values(left: &Value, op: CmpOp, right: Option<&Value>) -> bool {
    let Some(right) = right else {
        return match op {
            CmpOp::Exists => !matches!(left, Value::Null),
            CmpOp::Missing => matches!(left, Value::Null),
            _ => false,
        };
    };
    match op {
        CmpOp::Exists => !matches!(left, Value::Null),
        CmpOp::Missing => matches!(left, Value::Null),
        CmpOp::Contains => left.text().contains(right.text().as_str()),
        CmpOp::StartsWith => left.text().starts_with(right.text().as_str()),
        CmpOp::EndsWith => left.text().ends_with(right.text().as_str()),
        CmpOp::Eq | CmpOp::Ne | CmpOp::Lt | CmpOp::Le | CmpOp::Gt | CmpOp::Ge => {
            compare_ordered(left, right, op)
        }
    }
}

fn compare_ordered(left: &Value, right: &Value, op: CmpOp) -> bool {
    // Booleans only participate in equality.
    if let (Value::Bool(a), Value::Bool(b)) = (left, right) {
        return match op {
            CmpOp::Eq => a == b,
            CmpOp::Ne => a != b,
            _ => false,
        };
    }
    if matches!(left, Value::Null) || matches!(right, Value::Null) {
        let both_null = matches!(left, Value::Null) && matches!(right, Value::Null);
        return match op {
            CmpOp::Eq => both_null,
            CmpOp::Ne => !both_null,
            _ => false,
        };
    }

    let numeric = match (left.number(), right.number()) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    };
    if op == CmpOp::Eq || op == CmpOp::Ne {
        let equal = match numeric {
            Some((a, b)) => a == b,
            None => left.text() == right.text(),
        };
        return if op == CmpOp::Eq { equal } else { !equal };
    }
    match numeric {
        Some((a, b)) => match op {
            CmpOp::Lt => a < b,
            CmpOp::Le => a <= b,
            CmpOp::Gt => a > b,
            CmpOp::Ge => a >= b,
            _ => false,
        },
        None => {
            let a = left.text();
            let b = right.text();
            match op {
                CmpOp::Lt => a < b,
                CmpOp::Le => a <= b,
                CmpOp::Gt => a > b,
                CmpOp::Ge => a >= b,
                _ => false,
            }
        }
    }
}

fn json_at(response: &ResponseData, path: &[Segment]) -> Option<Value> {
    let text = response.text()?;
    let root: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mut current = &root;
    for segment in path {
        current = match segment {
            Segment::Key(key) => current.get(key)?,
            Segment::Index(index) => current.get(*index)?,
        };
    }
    Some(from_json(current))
}

fn from_json(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(flag) => Value::Bool(*flag),
        serde_json::Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                Value::Int(int)
            } else if let Some(uint) = number.as_u64() {
                Value::Float(uint as f64)
            } else {
                Value::Float(number.as_f64().unwrap_or(0.0))
            }
        }
        serde_json::Value::String(text) => Value::Str(text.clone()),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            Value::Str(value.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resp(status: u16, headers: &[(&str, &str)], body: &str, elapsed_ms: u64) -> ResponseData {
        ResponseData {
            status,
            reason: "OK".into(),
            http_version: "HTTP/1.1".into(),
            headers: headers
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            body: body.as_bytes().to_vec(),
            content_type: Some("application/json".into()),
            elapsed_ms,
            size: body.len() as u64,
            final_url: "http://example.test/".into(),
            received_at_ms: 0,
            set_cookies: Vec::new(),
        }
    }

    fn sample() -> ResponseData {
        resp(
            200,
            &[
                ("Content-Type", "application/json; charset=utf-8"),
                ("X-Request-Id", "abc123"),
            ],
            r#"{"ok":true,"data":{"items":[{"id":7}],"count":3,"ratio":1.5,"name":"ada","token":"tok-1"}}"#,
            42,
        )
    }

    #[test]
    fn status_and_numeric_subjects() {
        let response = sample();
        let report = evaluate(
            "status == 200\ncode == 200\nresponseTime < 100\ntime <= 42",
            &response,
        );
        assert_eq!(report.results.len(), 4);
        assert!(report.results.iter().all(|result| result.passed), "{report:?}");
        assert_eq!(report.passed(), 4);
        assert_eq!(report.failed(), 0);

        let report = evaluate("status == 404", &response);
        assert_eq!(report.results.len(), 1);
        assert!(!report.results[0].passed);
        assert_eq!(report.failed(), 1);
    }

    #[test]
    fn header_assertions() {
        let response = sample();
        let script = [
            r#"header "Content-Type" contains "json""#,
            r#"header "content-type" startswith "application""#,
            r#"header "X-Request-Id" endswith "123""#,
            r#"header "x-request-id" exists"#,
            r#"header "X-Request-Id" == "abc123""#,
            r#"header "X-Absent" missing"#,
            r#"header "X-Absent" exists"#,
            r#"header "X-Request-Id" contains "zzz""#,
        ]
        .join("\n");
        let report = evaluate(&script, &response);
        let flags: Vec<bool> = report.results.iter().map(|result| result.passed).collect();
        assert_eq!(
            flags,
            vec![true, true, true, true, true, true, false, false],
            "{report:?}"
        );
        assert_eq!(report.passed(), 6);
        assert_eq!(report.failed(), 2);
    }

    #[test]
    fn body_assertions() {
        let response = sample();
        let report = evaluate(
            "body contains \"ada\"\nbody startswith \"{\"\nbody endswith \"}\"",
            &response,
        );
        assert_eq!(report.results.len(), 3);
        assert!(report.results.iter().all(|result| result.passed), "{report:?}");

        let report = evaluate("body contains \"missing-text\"", &response);
        assert!(!report.results[0].passed);
    }

    #[test]
    fn json_paths_and_values() {
        let response = sample();
        let script = [
            r#"json $.data.items[0].id == 7"#,
            r#"jsonpath $.data.count > 2"#,
            r#"json $.data.ratio == 1.5"#,
            r#"json $.data.name == "ada""#,
            r#"json $.ok == true"#,
            r#"json $.data.count exists"#,
            r#"json $.data.name missing"#,
            r#"json $.data.nope exists"#,
            r#"json $.data.items[0].id != 8"#,
        ]
        .join("\n");
        let report = evaluate(&script, &response);
        let flags: Vec<bool> = report.results.iter().map(|result| result.passed).collect();
        assert_eq!(
            flags,
            vec![true, true, true, true, true, true, false, false, true],
            "{report:?}"
        );

        let response = resp(200, &[], r#"{"null_value":null,"odd key":5}"#, 1);
        let report = evaluate(
            "json $.null_value exists\njson $[\"odd key\"] == 5\njson $.null_value missing",
            &response,
        );
        let flags: Vec<bool> = report.results.iter().map(|result| result.passed).collect();
        assert_eq!(flags, vec![false, true, true], "{report:?}");
    }

    #[test]
    fn set_captures_json_and_header() {
        let response = sample();
        let script = [
            "set token = json $.data.token",
            r#"set requestId = header "x-request-id""#,
            r#"set contentType = header "Content-Type""#,
            "set whole = body",
        ]
        .join("\n");
        let report = evaluate(&script, &response);
        assert!(report.results.is_empty(), "{report:?}");
        assert_eq!(
            report.captured,
            vec![
                ("token".to_string(), "tok-1".to_string()),
                ("requestId".to_string(), "abc123".to_string()),
                (
                    "contentType".to_string(),
                    "application/json; charset=utf-8".to_string(),
                ),
                ("whole".to_string(), response.text().unwrap()),
            ]
        );

        // A capture with no resolvable source stays out of the results as well.
        let report = evaluate("set nope = json $.data.absent", &response);
        assert!(report.results.is_empty(), "{report:?}");
        assert!(report.captured.is_empty(), "{report:?}");
    }

    #[test]
    fn boolean_combinations_and_parentheses() {
        let response = sample();
        let script = [
            r#"status == 200 && body contains "ada""#,
            "status == 500 || status == 200",
            r#"(status == 500 || status == 200) && header "X-Request-Id" exists"#,
            "status == 200 and responseTime < 100",
            r#"status == 500 or body contains "ada""#,
            r#"status == 200 || status == 500 && header "X-Absent" exists"#,
            "status == 500 || status == 404",
            r#"(status == 200 && status == 500) || body contains "ada""#,
            "status == 200 || status == 404 && status == 500",
        ]
        .join("\n");
        let report = evaluate(&script, &response);
        let flags: Vec<bool> = report.results.iter().map(|result| result.passed).collect();
        assert_eq!(
            flags,
            vec![true, true, true, true, true, true, false, true, true],
            "{report:?}"
        );
    }

    #[test]
    fn named_tests_and_default_names() {
        let response = sample();
        let script = [
            "[ok status] status == 200",
            "[bad status] status == 404",
            r#"header "X-Absent" exists"#,
        ]
        .join("\n");
        let report = evaluate(&script, &response);
        assert_eq!(report.results.len(), 3);
        assert_eq!(report.results[0].name, "ok status");
        assert!(report.results[0].passed);
        assert_eq!(report.results[1].name, "bad status");
        assert!(!report.results[1].passed);
        assert_eq!(report.results[2].name, r#"header "X-Absent" exists"#);
    }

    #[test]
    fn syntax_errors_become_failed_results() {
        let response = sample();
        let script = [
            "status ==",
            "body contains",
            "json $.data",
            "nonsense word",
            "[unterminated status == 200",
            "header Name exists",
            "json $.[0] exists",
            "status == 200 &&",
        ]
        .join("\n");
        let report = evaluate(&script, &response);
        assert_eq!(report.results.len(), 8, "{report:?}");
        assert_eq!(report.passed(), 0);
        for result in &report.results {
            assert!(!result.passed);
            assert!(result.error.is_some(), "{result:?}");
        }
        assert_eq!(report.results[0].name, "status ==");
        assert_eq!(report.results[4].name, "[unterminated status == 200");
    }

    #[test]
    fn comments_and_blank_lines_are_skipped() {
        let response = sample();
        let report = evaluate("# a comment\n\n   \nstatus == 200", &response);
        assert_eq!(report.results.len(), 1);
        assert!(report.results[0].passed);
        assert!(has_tests("# a comment\n\nstatus == 200"));
        assert!(!has_tests("# a comment\n   \n"));
    }
}
