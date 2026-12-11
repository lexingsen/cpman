//! Code snippets generated from a prepared request.
//!
//! Every generator is a pure function of [`PreparedRequest`]; the prepared URL, headers and body
//! are exactly what would be sent, so secrets are included. The interface warns before copying.

use std::path::Path;

use crate::http::{MultipartField, Payload, PreparedRequest};

#[derive(Debug, Clone, PartialEq)]
pub struct Snippet {
    pub language: &'static str,
    pub label: &'static str,
    pub code: String,
}

/// The generators, in menu order.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("curl", "cURL"),
    ("python", "Python · requests"),
    ("javascript", "JavaScript · fetch"),
    ("node", "Node.js · axios"),
    ("go", "Go · net/http"),
    ("java", "Java · OkHttp"),
    ("csharp", "C# · HttpClient"),
    ("php", "PHP · cURL"),
    ("ruby", "Ruby · net/http"),
    ("rust", "Rust · reqwest"),
];

/// One language's snippet, or `None` for an unknown language.
pub fn snippet(request: &PreparedRequest, language: &str) -> Option<String> {
    Some(match language {
        "curl" => crate::curl::to_curl(request),
        "python" => python(request),
        "javascript" => javascript(request),
        "node" => node(request),
        "go" => go(request),
        "java" => java(request),
        "csharp" => csharp(request),
        "php" => php(request),
        "ruby" => ruby(request),
        "rust" => rust(request),
        _ => return None,
    })
}

/// Every language's snippet.
pub fn snippets(request: &PreparedRequest) -> Vec<Snippet> {
    LANGUAGES
        .iter()
        .filter_map(|(language, label)| {
            snippet(request, language).map(|code| Snippet {
                language,
                label,
                code,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Small shared helpers
// ---------------------------------------------------------------------------

fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn basename(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path_string(path))
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn is_content_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "content-type"
            | "content-length"
            | "content-encoding"
            | "content-language"
            | "content-location"
            | "content-md5"
            | "content-range"
            | "content-disposition"
            | "expires"
            | "last-modified"
    )
}

fn is_content_type(name: &str) -> bool {
    name.eq_ignore_ascii_case("content-type")
}

fn timeout_secs(request: &PreparedRequest) -> u64 {
    request.timeout.as_secs().max(1)
}

/// A JSON string literal, which is also a valid Python and JavaScript string literal.
fn json_lit(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| {
        format!(
            "\"{}\"",
            value.replace('\\', "\\\\").replace('"', "\\\"")
        )
    })
}

fn js_raw_expr(body: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(value) => format!(
            "JSON.stringify({})",
            serde_json::to_string(&value).unwrap_or_default()
        ),
        Err(_) => json_lit(body),
    }
}

fn js_search_params(pairs: &[(String, String)]) -> String {
    let entries = pairs
        .iter()
        .map(|(key, value)| format!("[{}, {}]", json_lit(key), json_lit(value)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("new URLSearchParams([{}])", entries)
}

fn go_str(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn grouped(pairs: &[(String, String)]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (key, value) in pairs {
        if let Some(group) = groups.iter_mut().find(|(name, _)| name == key) {
            group.1.push(value.clone());
        } else {
            groups.push((key.clone(), vec![value.clone()]));
        }
    }
    groups
}

fn go_form_literal(pairs: &[(String, String)]) -> String {
    let entries = grouped(pairs)
        .into_iter()
        .map(|(key, values)| {
            let values = values
                .iter()
                .map(|value| go_str(value))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{}: {{{}}}", go_str(&key), values)
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("url.Values{{{}}}", entries)
}

fn java_str(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn csharp_str(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn php_str(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn ruby_str(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Prevent string interpolation.
            '#' => out.push_str("\\#"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn rust_str(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn multipart_fields(payload: &Payload) -> &[MultipartField] {
    match payload {
        Payload::Multipart(fields) => fields,
        _ => &[],
    }
}

/// Whether the payload's `Content-Type` is generated together with the body (a boundary), and so
/// must not be copied verbatim from the prepared headers.
fn body_owns_content_type(payload: &Payload) -> bool {
    matches!(payload, Payload::FormUrlEncoded(_) | Payload::Multipart(_))
}

// ---------------------------------------------------------------------------
// Python · requests
// ---------------------------------------------------------------------------

fn python(request: &PreparedRequest) -> String {
    let mut out = String::from("import requests\n\n");
    out.push_str(&format!("url = {}\n", json_lit(&request.url)));

    out.push_str("headers = {\n");
    for (key, value) in &request.headers {
        if matches!(request.payload, Payload::Multipart(_)) && is_content_type(key) {
            continue;
        }
        out.push_str(&format!("    {}: {},\n", json_lit(key), json_lit(value)));
    }
    out.push_str("}\n");

    match &request.payload {
        Payload::None => {}
        Payload::Raw { bytes, .. } => {
            out.push_str(&format!(
                "\ndata = {}\n",
                json_lit(&text_of(bytes))
            ));
        }
        Payload::FormUrlEncoded(pairs) => {
            out.push_str("\ndata = [\n");
            for (key, value) in pairs {
                out.push_str(&format!("    ({}, {}),\n", json_lit(key), json_lit(value)));
            }
            out.push_str("]\n");
        }
        Payload::Multipart(fields) => {
            out.push_str("\nfiles = {\n");
            for field in fields {
                if let Some(path) = &field.file {
                    let name = basename(path);
                    let path = json_lit(&path_string(path));
                    match &field.content_type {
                        Some(content_type) => out.push_str(&format!(
                            "    {}: ({}, open({}, \"rb\"), {}),\n",
                            json_lit(&field.name),
                            json_lit(&name),
                            path,
                            json_lit(content_type),
                        )),
                        None => out.push_str(&format!(
                            "    {}: ({}, open({}, \"rb\")),\n",
                            json_lit(&field.name),
                            json_lit(&name),
                            path,
                        )),
                    }
                } else if let Some(value) = &field.value {
                    out.push_str(&format!(
                        "    {}: (None, {}),\n",
                        json_lit(&field.name),
                        json_lit(value),
                    ));
                }
            }
            out.push_str("}\n");
        }
        Payload::File { path, .. } => {
            out.push_str(&format!(
                "\ndata = open({}, \"rb\")\n",
                json_lit(&path_string(path))
            ));
        }
    }

    let mut args = vec![
        json_lit(&request.method),
        "url".to_string(),
        "headers=headers".to_string(),
    ];
    match &request.payload {
        Payload::Multipart(_) => args.push("files=files".to_string()),
        Payload::None => {}
        _ => args.push("data=data".to_string()),
    }
    args.push(format!("timeout={}", timeout_secs(request)));

    out.push_str(&format!(
        "\nresponse = requests.request({})\n\nprint(response.text)\n",
        args.join(", ")
    ));
    out
}

// ---------------------------------------------------------------------------
// JavaScript · fetch
// ---------------------------------------------------------------------------

fn javascript(request: &PreparedRequest) -> String {
    let multipart = matches!(request.payload, Payload::Multipart(_));
    let mut out = String::new();

    if matches!(request.payload, Payload::Multipart(_) | Payload::File { .. }) {
        out.push_str("const fs = require('fs');\n");
    }
    if multipart {
        out.push_str("// Node.js 18+ provides fetch, FormData and Blob.\n");
    }
    if !out.is_empty() {
        out.push('\n');
    }

    out.push_str(&format!("const url = {};\n\n", json_lit(&request.url)));

    if multipart {
        out.push_str("const form = new FormData();\n");
        for field in multipart_fields(&request.payload) {
            if let Some(path) = &field.file {
                let name = basename(path);
                let content_type = field
                    .content_type
                    .as_deref()
                    .unwrap_or("application/octet-stream");
                out.push_str(&format!(
                    "form.append({}, new Blob([fs.readFileSync({})], {{ type: {} }}), {});\n",
                    json_lit(&field.name),
                    json_lit(&path_string(path)),
                    json_lit(content_type),
                    json_lit(&name),
                ));
            } else if let Some(value) = &field.value {
                out.push_str(&format!(
                    "form.append({}, {});\n",
                    json_lit(&field.name),
                    json_lit(value),
                ));
            }
        }
        out.push('\n');
    }

    out.push_str("const options = {\n");
    out.push_str(&format!("  method: {},\n", json_lit(&request.method)));

    out.push_str("  headers: {\n");
    for (key, value) in &request.headers {
        if multipart && is_content_type(key) {
            continue;
        }
        out.push_str(&format!("    {}: {},\n", json_lit(key), json_lit(value)));
    }
    out.push_str("  },\n");

    match &request.payload {
        Payload::None => {}
        Payload::Raw { bytes, .. } => {
            out.push_str(&format!("  body: {},\n", js_raw_expr(&text_of(bytes))));
        }
        Payload::FormUrlEncoded(pairs) => {
            out.push_str(&format!("  body: {},\n", js_search_params(pairs)));
        }
        Payload::Multipart(_) => out.push_str("  body: form,\n"),
        Payload::File { path, .. } => {
            out.push_str(&format!(
                "  // The raw file contents are the request body.\n  body: fs.readFileSync({}),\n",
                json_lit(&path_string(path))
            ));
        }
    }

    out.push_str("};\n\n");
    out.push_str("(async () => {\n");
    out.push_str("  const response = await fetch(url, options);\n");
    out.push_str("  const text = await response.text();\n");
    out.push_str("  console.log(text);\n");
    out.push_str("})();\n");
    out
}

// ---------------------------------------------------------------------------
// Node.js · axios
// ---------------------------------------------------------------------------

fn node(request: &PreparedRequest) -> String {
    let multipart = matches!(request.payload, Payload::Multipart(_));
    let mut out = String::from("const axios = require('axios');\n");

    if multipart {
        out.push_str("// npm install axios form-data\n");
        out.push_str("const FormData = require('form-data');\n");
        out.push_str("const fs = require('fs');\n");
    } else if matches!(request.payload, Payload::File { .. }) {
        out.push_str("// npm install axios\n");
        out.push_str("const fs = require('fs');\n");
    } else {
        out.push_str("// npm install axios\n");
    }
    out.push('\n');

    if multipart {
        out.push_str("const form = new FormData();\n");
        for field in multipart_fields(&request.payload) {
            if let Some(path) = &field.file {
                let name = basename(path);
                let mut options = vec![format!("filename: {}", json_lit(&name))];
                if let Some(content_type) = &field.content_type {
                    options.push(format!("contentType: {}", json_lit(content_type)));
                }
                out.push_str(&format!(
                    "form.append({}, fs.createReadStream({}), {{ {} }});\n",
                    json_lit(&field.name),
                    json_lit(&path_string(path)),
                    options.join(", "),
                ));
            } else if let Some(value) = &field.value {
                out.push_str(&format!(
                    "form.append({}, {});\n",
                    json_lit(&field.name),
                    json_lit(value),
                ));
            }
        }
        out.push('\n');
    }

    out.push_str("const options = {\n");
    out.push_str(&format!("  method: {},\n", json_lit(&request.method)));
    out.push_str(&format!("  url: {},\n", json_lit(&request.url)));
    out.push_str(&format!("  timeout: {},\n", timeout_secs(request) * 1000));
    out.push_str("  headers: {\n");
    if multipart {
        out.push_str("    ...form.getHeaders(),\n");
    }
    for (key, value) in &request.headers {
        if multipart && is_content_type(key) {
            continue;
        }
        out.push_str(&format!("    {}: {},\n", json_lit(key), json_lit(value)));
    }
    out.push_str("  },\n");

    match &request.payload {
        Payload::None => {}
        Payload::Raw { bytes, .. } => {
            out.push_str(&format!("  data: {},\n", json_lit(&text_of(bytes))));
        }
        Payload::FormUrlEncoded(pairs) => {
            out.push_str(&format!("  data: {},\n", js_search_params(pairs)));
        }
        Payload::Multipart(_) => out.push_str("  data: form,\n"),
        Payload::File { path, .. } => {
            out.push_str(&format!(
                "  data: fs.createReadStream({}),\n",
                json_lit(&path_string(path))
            ));
        }
    }
    out.push_str("};\n\n");
    out.push_str("axios.request(options)\n");
    out.push_str("  .then((response) => console.log(response.data))\n");
    out.push_str("  .catch((error) => console.error(error));\n");
    out
}

// ---------------------------------------------------------------------------
// Go · net/http
// ---------------------------------------------------------------------------

fn go(request: &PreparedRequest) -> String {
    let payload = &request.payload;
    let multipart = matches!(payload, Payload::Multipart(_));
    let fields = multipart_fields(payload);
    let has_file = fields.iter().any(|field| field.file.is_some());
    let has_typed_file = fields
        .iter()
        .any(|field| field.file.is_some() && field.content_type.is_some());

    let uses_strings = matches!(payload, Payload::Raw { .. } | Payload::FormUrlEncoded(_));
    let uses_url = matches!(payload, Payload::FormUrlEncoded(_));
    let uses_bytes = multipart;
    let uses_os = multipart && has_file || matches!(payload, Payload::File { .. });

    let mut imports = vec!["fmt", "io", "net/http", "time"];
    if uses_bytes {
        imports.push("bytes");
    }
    if multipart {
        imports.push("mime/multipart");
    }
    if has_typed_file {
        imports.push("net/textproto");
    }
    if uses_url {
        imports.push("net/url");
    }
    if uses_os {
        imports.push("os");
    }
    if uses_strings {
        imports.push("strings");
    }
    imports.sort();

    let mut out = String::from("package main\n\nimport (\n");
    for import in imports {
        out.push_str(&format!("\t\"{import}\"\n"));
    }
    out.push_str(")\n\nfunc main() {\n");
    out.push_str(&format!(
        "\tclient := &http.Client{{Timeout: {} * time.Second}}\n",
        timeout_secs(request)
    ));
    if !request.follow_redirects {
        out.push_str("\tclient.CheckRedirect = func(req *http.Request, via []*http.Request) error {\n");
        out.push_str("\t\treturn http.ErrUseLastResponse\n");
        out.push_str("\t}\n");
    }
    out.push('\n');

    // Body.
    let mut body_var = "body";
    match payload {
        Payload::None => {
            out.push_str("\tvar body io.Reader\n");
        }
        Payload::Raw { bytes, .. } => {
            out.push_str("\tvar body io.Reader\n");
            out.push_str(&format!(
                "\tbody = strings.NewReader({})\n",
                go_str(&text_of(bytes))
            ));
        }
        Payload::FormUrlEncoded(pairs) => {
            out.push_str("\tvar body io.Reader\n");
            out.push_str(&format!(
                "\tbody = strings.NewReader({}.Encode())\n",
                go_form_literal(pairs)
            ));
        }
        Payload::File { path, .. } => {
            out.push_str(&format!(
                "\tfile, err := os.Open({})\n",
                go_str(&path_string(path))
            ));
            out.push_str("\tif err != nil {\n\t\tpanic(err)\n\t}\n");
            out.push_str("\tdefer file.Close()\n");
            out.push_str("\tvar body io.Reader = file\n");
        }
        Payload::Multipart(fields) => {
            out.push_str("\tvar buf bytes.Buffer\n");
            out.push_str("\twriter := multipart.NewWriter(&buf)\n");
            let mut file_index = 0;
            for field in fields {
                if let Some(path) = &field.file {
                    let name = basename(path);
                    let file_var = format!("file{file_index}");
                    let part_var = format!("part{file_index}");
                    out.push_str(&format!(
                        "\t{file_var}, err := os.Open({})\n",
                        go_str(&path_string(path))
                    ));
                    out.push_str("\tif err != nil {\n\t\tpanic(err)\n\t}\n");
                    out.push_str(&format!("\tdefer {file_var}.Close()\n"));

                    if let Some(content_type) = &field.content_type {
                        let disposition = format!(
                            "form-data; name=\"{}\"; filename=\"{}\"",
                            field.name.replace('\\', "\\\\").replace('"', "\\\""),
                            name.replace('\\', "\\\\").replace('"', "\\\""),
                        );
                        out.push_str(&format!(
                            "\theader{file_index} := make(textproto.MIMEHeader)\n"
                        ));
                        out.push_str(&format!(
                            "\theader{file_index}.Set(\"Content-Disposition\", {})\n",
                            go_str(&disposition)
                        ));
                        out.push_str(&format!(
                            "\theader{file_index}.Set(\"Content-Type\", {})\n",
                            go_str(content_type)
                        ));
                        out.push_str(&format!(
                            "\t{part_var}, err := writer.CreatePart(header{file_index})\n"
                        ));
                    } else {
                        out.push_str(&format!(
                            "\t{part_var}, err := writer.CreateFormFile({}, {})\n",
                            go_str(&field.name),
                            go_str(&name)
                        ));
                    }
                    out.push_str("\tif err != nil {\n\t\tpanic(err)\n\t}\n");
                    out.push_str(&format!(
                        "\tif _, err := io.Copy({part_var}, {file_var}); err != nil {{\n\t\tpanic(err)\n\t}}\n"
                    ));
                    file_index += 1;
                } else if let Some(value) = &field.value {
                    out.push_str(&format!(
                        "\tif err := writer.WriteField({}, {}); err != nil {{\n\t\tpanic(err)\n\t}}\n",
                        go_str(&field.name),
                        go_str(value)
                    ));
                }
            }
            out.push_str("\tif err := writer.Close(); err != nil {\n\t\tpanic(err)\n\t}\n");
            out.push_str("\tbody = &buf\n");
            body_var = "body";
        }
    }
    out.push('\n');

    out.push_str(&format!(
        "\treq, err := http.NewRequest({}, {}, {})\n",
        go_str(&request.method),
        go_str(&request.url),
        body_var
    ));
    out.push_str("\tif err != nil {\n\t\tpanic(err)\n\t}\n");

    for (key, value) in &request.headers {
        if multipart && is_content_type(key) {
            continue;
        }
        out.push_str(&format!(
            "\treq.Header.Set({}, {})\n",
            go_str(key),
            go_str(value)
        ));
    }
    if multipart {
        out.push_str("\treq.Header.Set(\"Content-Type\", writer.FormDataContentType())\n");
    }
    out.push('\n');

    out.push_str("\tresp, err := client.Do(req)\n");
    out.push_str("\tif err != nil {\n\t\tpanic(err)\n\t}\n");
    out.push_str("\tdefer resp.Body.Close()\n\n");
    out.push_str("\trespBody, err := io.ReadAll(resp.Body)\n");
    out.push_str("\tif err != nil {\n\t\tpanic(err)\n\t}\n");
    out.push_str("\tfmt.Println(string(respBody))\n");
    out.push_str("}\n");
    out
}

// ---------------------------------------------------------------------------
// Java · OkHttp
// ---------------------------------------------------------------------------

fn java(request: &PreparedRequest) -> String {
    let mut out = String::from(
        "import java.io.File;\n\
         import java.io.IOException;\n\
         import okhttp3.FormBody;\n\
         import okhttp3.MediaType;\n\
         import okhttp3.MultipartBody;\n\
         import okhttp3.OkHttpClient;\n\
         import okhttp3.Request;\n\
         import okhttp3.RequestBody;\n\
         import okhttp3.Response;\n\n",
    );
    out.push_str("public class Main {\n");
    out.push_str("    public static void main(String[] args) throws IOException {\n");
    out.push_str("        OkHttpClient client = new OkHttpClient();\n\n");

    let mut has_body = true;
    match &request.payload {
        Payload::None => {
            has_body = false;
        }
        Payload::Raw { bytes, .. } => {
            let media_type = find_header(&request.headers, "content-type")
                .unwrap_or("application/octet-stream");
            out.push_str(&format!(
                "        MediaType mediaType = MediaType.parse({});\n",
                java_str(media_type)
            ));
            out.push_str(&format!(
                "        RequestBody body = RequestBody.create({}, mediaType);\n\n",
                java_str(&text_of(bytes))
            ));
        }
        Payload::FormUrlEncoded(pairs) => {
            out.push_str("        RequestBody body = new FormBody.Builder()\n");
            for (key, value) in pairs {
                out.push_str(&format!(
                    "                .add({}, {})\n",
                    java_str(key),
                    java_str(value)
                ));
            }
            out.push_str("                .build();\n\n");
        }
        Payload::Multipart(fields) => {
            out.push_str("        RequestBody body = new MultipartBody.Builder()\n");
            out.push_str("                .setType(MultipartBody.FORM)\n");
            for field in fields {
                if let Some(path) = &field.file {
                    let name = basename(path);
                    let content_type = field
                        .content_type
                        .as_deref()
                        .unwrap_or("application/octet-stream");
                    out.push_str(&format!(
                        "                .addFormDataPart({}, {},\n\
                         \x20                       RequestBody.create(new File({}), MediaType.parse({})))\n",
                        java_str(&field.name),
                        java_str(&name),
                        java_str(&path_string(path)),
                        java_str(content_type),
                    ));
                } else if let Some(value) = &field.value {
                    out.push_str(&format!(
                        "                .addFormDataPart({}, {})\n",
                        java_str(&field.name),
                        java_str(value)
                    ));
                }
            }
            out.push_str("                .build();\n\n");
        }
        Payload::File { path, .. } => {
            let media_type = find_header(&request.headers, "content-type")
                .unwrap_or("application/octet-stream");
            out.push_str(&format!(
                "        MediaType mediaType = MediaType.parse({});\n",
                java_str(media_type)
            ));
            out.push_str(&format!(
                "        RequestBody body = RequestBody.create(new File({}), mediaType);\n\n",
                java_str(&path_string(path))
            ));
        }
    }

    out.push_str("        Request request = new Request.Builder()\n");
    out.push_str(&format!(
        "                .url({})\n",
        java_str(&request.url)
    ));
    if has_body {
        out.push_str(&format!(
            "                .method({}, body)\n",
            java_str(&request.method)
        ));
    } else {
        out.push_str(&format!(
            "                .method({}, null)\n",
            java_str(&request.method)
        ));
    }
    for (key, value) in &request.headers {
        // The body above already carries the generated (or declared) Content-Type.
        if has_body && is_content_type(key) {
            continue;
        }
        out.push_str(&format!(
            "                .addHeader({}, {})\n",
            java_str(key),
            java_str(value)
        ));
    }
    out.push_str("                .build();\n\n");

    out.push_str("        try (Response response = client.newCall(request).execute()) {\n");
    out.push_str("            System.out.println(response.body().string());\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

// ---------------------------------------------------------------------------
// C# · HttpClient
// ---------------------------------------------------------------------------

fn csharp(request: &PreparedRequest) -> String {
    let mut out = String::from(
        "using System;\n\
         using System.Collections.Generic;\n\
         using System.IO;\n\
         using System.Net.Http;\n\
         using System.Net.Http.Headers;\n\
         using System.Text;\n\
         using System.Threading.Tasks;\n\n\
         class Program\n{\n\
         \x20   static async Task Main()\n    {\n",
    );
    out.push_str("        using var client = new HttpClient();\n");
    out.push_str(&format!(
        "        client.Timeout = TimeSpan.FromSeconds({});\n",
        timeout_secs(request)
    ));
    out.push_str(&format!(
        "        using var request = new HttpRequestMessage(new HttpMethod({}), {});\n\n",
        csharp_str(&request.method),
        csharp_str(&request.url)
    ));

    let has_content = !matches!(request.payload, Payload::None);
    let owns_content_type = body_owns_content_type(&request.payload);

    match &request.payload {
        Payload::None => {}
        Payload::Raw { bytes, .. } => {
            out.push_str(&format!(
                "        var content = new ByteArrayContent(Encoding.UTF8.GetBytes({}));\n",
                csharp_str(&text_of(bytes))
            ));
            out.push_str("        request.Content = content;\n\n");
        }
        Payload::FormUrlEncoded(pairs) => {
            out.push_str("        var content = new FormUrlEncodedContent(new[]\n        {\n");
            for (key, value) in pairs {
                out.push_str(&format!(
                    "            new KeyValuePair<string, string>({}, {}),\n",
                    csharp_str(key),
                    csharp_str(value)
                ));
            }
            out.push_str("        });\n");
            out.push_str("        request.Content = content;\n\n");
        }
        Payload::Multipart(fields) => {
            out.push_str("        var content = new MultipartFormDataContent();\n");
            let mut file_index = 0;
            for field in fields {
                if let Some(path) = &field.file {
                    let name = basename(path);
                    let var = format!("fileContent{file_index}");
                    out.push_str(&format!(
                        "        var {var} = new StreamContent(File.OpenRead({}));\n",
                        csharp_str(&path_string(path))
                    ));
                    if let Some(content_type) = &field.content_type {
                        out.push_str(&format!(
                            "        {var}.Headers.ContentType = new MediaTypeHeaderValue({});\n",
                            csharp_str(content_type)
                        ));
                    }
                    out.push_str(&format!(
                        "        content.Add({var}, {}, {});\n",
                        csharp_str(&field.name),
                        csharp_str(&name)
                    ));
                    file_index += 1;
                } else if let Some(value) = &field.value {
                    out.push_str(&format!(
                        "        content.Add(new StringContent({}), {});\n",
                        csharp_str(value),
                        csharp_str(&field.name)
                    ));
                }
            }
            out.push_str("        request.Content = content;\n\n");
        }
        Payload::File { path, .. } => {
            out.push_str(&format!(
                "        var content = new StreamContent(File.OpenRead({}));\n",
                csharp_str(&path_string(path))
            ));
            out.push_str("        request.Content = content;\n\n");
        }
    }

    for (key, value) in &request.headers {
        if has_content && owns_content_type && is_content_type(key) {
            continue;
        }
        let target = if has_content && is_content_header(key) {
            "content.Headers"
        } else {
            "request.Headers"
        };
        out.push_str(&format!(
            "        {target}.TryAddWithoutValidation({}, {});\n",
            csharp_str(key),
            csharp_str(value)
        ));
    }

    out.push_str("\n        using var response = await client.SendAsync(request);\n");
    out.push_str("        string responseBody = await response.Content.ReadAsStringAsync();\n");
    out.push_str("        Console.WriteLine(responseBody);\n");
    out.push_str("    }\n}\n");
    out
}

// ---------------------------------------------------------------------------
// PHP · cURL
// ---------------------------------------------------------------------------

fn php(request: &PreparedRequest) -> String {
    let multipart = matches!(request.payload, Payload::Multipart(_));
    let mut out = String::from("<?php\n\n$ch = curl_init();\n");
    out.push_str(&format!(
        "curl_setopt($ch, CURLOPT_URL, {});\n",
        php_str(&request.url)
    ));
    out.push_str(&format!(
        "curl_setopt($ch, CURLOPT_CUSTOMREQUEST, {});\n",
        php_str(&request.method)
    ));

    out.push_str("curl_setopt($ch, CURLOPT_HTTPHEADER, [\n");
    for (key, value) in &request.headers {
        if multipart && is_content_type(key) {
            continue;
        }
        out.push_str(&format!(
            "    {},\n",
            php_str(&format!("{key}: {value}"))
        ));
    }
    out.push_str("]);\n");

    match &request.payload {
        Payload::None => {}
        Payload::Raw { bytes, .. } => {
            out.push_str(&format!(
                "curl_setopt($ch, CURLOPT_POSTFIELDS, {});\n",
                php_str(&text_of(bytes))
            ));
        }
        Payload::FormUrlEncoded(pairs) => {
            out.push_str("curl_setopt($ch, CURLOPT_POSTFIELDS, http_build_query([\n");
            for (key, value) in pairs {
                out.push_str(&format!(
                    "    {} => {},\n",
                    php_str(key),
                    php_str(value)
                ));
            }
            out.push_str("]));\n");
        }
        Payload::Multipart(fields) => {
            out.push_str("curl_setopt($ch, CURLOPT_POSTFIELDS, [\n");
            for field in fields {
                if let Some(path) = &field.file {
                    let name = basename(path);
                    match &field.content_type {
                        Some(content_type) => out.push_str(&format!(
                            "    {} => new CURLFile({}, {}, {}),\n",
                            php_str(&field.name),
                            php_str(&path_string(path)),
                            php_str(content_type),
                            php_str(&name),
                        )),
                        None => out.push_str(&format!(
                            "    {} => new CURLFile({}, null, {}),\n",
                            php_str(&field.name),
                            php_str(&path_string(path)),
                            php_str(&name),
                        )),
                    }
                } else if let Some(value) = &field.value {
                    out.push_str(&format!(
                        "    {} => {},\n",
                        php_str(&field.name),
                        php_str(value)
                    ));
                }
            }
            out.push_str("]);\n");
        }
        Payload::File { path, .. } => {
            out.push_str(&format!(
                "curl_setopt($ch, CURLOPT_POSTFIELDS, file_get_contents({}));\n",
                php_str(&path_string(path))
            ));
        }
    }

    out.push_str("curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);\n");
    out.push_str(&format!(
        "curl_setopt($ch, CURLOPT_TIMEOUT, {});\n\n",
        timeout_secs(request)
    ));
    out.push_str("$response = curl_exec($ch);\n");
    out.push_str("curl_close($ch);\n");
    out.push_str("echo $response;\n");
    out
}

// ---------------------------------------------------------------------------
// Ruby · net/http
// ---------------------------------------------------------------------------

fn ruby(request: &PreparedRequest) -> String {
    let multipart = matches!(request.payload, Payload::Multipart(_));
    let mut out = String::from("require 'net/http'\nrequire 'uri'\n");
    if multipart {
        out.push_str("require 'net/http/post/multipart' # gem install multipart-post\n");
    }
    out.push_str("\n");

    out.push_str(&format!("uri = URI.parse({})\n", ruby_str(&request.url)));
    out.push_str("http = Net::HTTP.new(uri.host, uri.port)\n");
    out.push_str("http.use_ssl = (uri.scheme == \"https\")\n");
    out.push_str(&format!(
        "http.read_timeout = {}\n\n",
        timeout_secs(request)
    ));

    if multipart {
        let class = match request.method.to_ascii_uppercase().as_str() {
            "PUT" => "Net::HTTP::Put::Multipart",
            _ => "Net::HTTP::Post::Multipart",
        };
        out.push_str(&format!("request = {}::Multipart.new(uri,\n", class));
        for field in multipart_fields(&request.payload) {
            if let Some(path) = &field.file {
                let name = basename(path);
                let content_type = field
                    .content_type
                    .as_deref()
                    .unwrap_or("application/octet-stream");
                out.push_str(&format!(
                    "  {} => UploadIO.new({}, {}, {}),\n",
                    ruby_str(&field.name),
                    ruby_str(&path_string(path)),
                    ruby_str(content_type),
                    ruby_str(&name),
                ));
            } else if let Some(value) = &field.value {
                out.push_str(&format!(
                    "  {} => {},\n",
                    ruby_str(&field.name),
                    ruby_str(value)
                ));
            }
        }
        out.push_str(")\n\n");
    } else {
        let has_body = !matches!(request.payload, Payload::None);
        out.push_str(&format!(
            "request = Net::HTTPGenericRequest.new({}, {}, true, uri)\n\n",
            ruby_str(&request.method),
            has_body,
        ));
    }

    for (key, value) in &request.headers {
        if multipart && is_content_type(key) {
            continue;
        }
        out.push_str(&format!(
            "request[{}] = {}\n",
            ruby_str(key),
            ruby_str(value)
        ));
    }
    out.push('\n');

    match &request.payload {
        Payload::None => {}
        Payload::Raw { bytes, .. } => {
            out.push_str(&format!(
                "request.body = {}\n",
                ruby_str(&text_of(bytes))
            ));
        }
        Payload::FormUrlEncoded(pairs) => {
            let entries = pairs
                .iter()
                .map(|(key, value)| {
                    format!("[{}, {}]", ruby_str(key), ruby_str(value))
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(
                "request.body = URI.encode_www_form([{}])\n",
                entries
            ));
        }
        Payload::Multipart(_) => {}
        Payload::File { path, .. } => {
            out.push_str(&format!(
                "request.body = File.binread({})\n",
                ruby_str(&path_string(path))
            ));
        }
    }

    out.push_str("\nresponse = http.request(request)\n");
    out.push_str("puts response.body\n");
    out
}

// ---------------------------------------------------------------------------
// Rust · reqwest
// ---------------------------------------------------------------------------

fn rust(request: &PreparedRequest) -> String {
    let multipart = matches!(request.payload, Payload::Multipart(_));
    let mut out = String::from("use std::time::Duration;\n\n");
    out.push_str("fn main() -> Result<(), Box<dyn std::error::Error>> {\n");

    out.push_str("    let client = reqwest::blocking::Client::builder()\n");
    out.push_str(&format!(
        "        .timeout(Duration::from_secs({}))\n",
        timeout_secs(request)
    ));
    if request.follow_redirects {
        out.push_str("        .redirect(reqwest::redirect::Policy::limited(10))\n");
    } else {
        out.push_str("        .redirect(reqwest::redirect::Policy::none())\n");
    }
    if !request.verify_tls {
        out.push_str("        .danger_accept_invalid_certs(true)\n");
    }
    out.push_str("        .build()?;\n\n");

    match &request.payload {
        Payload::Multipart(fields) => {
            out.push_str("    let form = reqwest::blocking::multipart::Form::new()\n");
            for field in fields {
                if let Some(path) = &field.file {
                    let name = basename(path);
                    let mut chain = format!(
                        "            .part({}, reqwest::blocking::multipart::Part::bytes(std::fs::read({})?).file_name({})",
                        rust_str(&field.name),
                        rust_str(&path_string(path)),
                        rust_str(&name),
                    );
                    if let Some(content_type) = &field.content_type {
                        chain.push_str(&format!(".mime_str({})?", rust_str(content_type)));
                    }
                    chain.push_str(")\n");
                    out.push_str(&chain);
                } else if let Some(value) = &field.value {
                    out.push_str(&format!(
                        "            .text({}, {})\n",
                        rust_str(&field.name),
                        rust_str(value)
                    ));
                }
            }
            // Move the terminating semicolon onto the last chained call.
            out.pop();
            out.push_str(";\n\n");
        }
        _ => {}
    }

    out.push_str("    let response = client\n");
    out.push_str(&format!(
        "        .request(reqwest::Method::from_bytes(b\"{}\")?, {})\n",
        request.method.replace('\\', "\\\\").replace('"', "\\\""),
        rust_str(&request.url)
    ));
    for (key, value) in &request.headers {
        if multipart && is_content_type(key) {
            continue;
        }
        out.push_str(&format!(
            "        .header({}, {})\n",
            rust_str(key),
            rust_str(value)
        ));
    }

    match &request.payload {
        Payload::None => {}
        Payload::Raw { bytes, .. } => {
            out.push_str(&format!(
                "        .body({})\n",
                rust_str(&text_of(bytes))
            ));
        }
        Payload::FormUrlEncoded(pairs) => {
            let entries = pairs
                .iter()
                .map(|(key, value)| {
                    format!("({}, {})", rust_str(key), rust_str(value))
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("        .form(&[{}])\n", entries));
        }
        Payload::Multipart(_) => {
            out.push_str("        .multipart(form)\n");
        }
        Payload::File { path, .. } => {
            out.push_str(&format!(
                "        .body(std::fs::read({})?)\n",
                rust_str(&path_string(path))
            ));
        }
    }

    out.push_str("        .send()?;\n\n");
    out.push_str("    println!(\"{}\", response.text()?);\n");
    out.push_str("    Ok(())\n");
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{MultipartField, PreparedAuth};
    use std::path::PathBuf;
    use std::time::Duration;

    fn request_with(payload: Payload, headers: Vec<(String, String)>) -> PreparedRequest {
        PreparedRequest {
            method: "POST".into(),
            url: "https://api.example.test/users?page=2".into(),
            headers,
            payload,
            timeout: Duration::from_secs(30),
            follow_redirects: true,
            verify_tls: true,
            auth: PreparedAuth::None,
            proxy_url: None,
            proxy_no_proxy: None,
            client_cert: None,
            client_cert_key: None,
            ca_cert: None,
        }
    }

    fn raw_json_request() -> PreparedRequest {
        request_with(
            Payload::Raw {
                bytes: br#"{"name":"Ada","note":"say \"hi\"\n"}"#.to_vec(),
                content_type: None,
            },
            vec![
                ("Content-Type".into(), "application/json".into()),
                ("X-Api-Key".into(), "secret-key".into()),
            ],
        )
    }

    #[test]
    fn raw_post_is_rendered_in_every_language() {
        let request = raw_json_request();
        for (language, _) in LANGUAGES {
            let code = snippet(&request, language)
                .unwrap_or_else(|| panic!("no snippet for {language}"));
            assert!(code.contains("POST"), "{language}:\n{code}");
            assert!(
                code.contains("https://api.example.test/users?page=2"),
                "{language}:\n{code}"
            );
            assert!(code.contains("X-Api-Key"), "{language}:\n{code}");
            assert!(code.contains("secret-key"), "{language}:\n{code}");
            assert!(code.contains("Ada"), "{language}:\n{code}");
            assert!(code.contains("name"), "{language}:\n{code}");
        }
    }

    #[test]
    fn curl_reuses_the_exporter() {
        let request = raw_json_request();
        assert_eq!(
            snippet(&request, "curl"),
            Some(crate::curl::to_curl(&request))
        );
    }

    #[test]
    fn form_urlencoded_is_rendered() {
        let request = request_with(
            Payload::FormUrlEncoded(vec![
                ("grant_type".into(), "password".into()),
                ("scope".into(), "read write".into()),
            ]),
            vec![(
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            )],
        );

        let python = snippet(&request, "python").unwrap();
        assert!(python.contains("requests.request"), "{python}");
        assert!(python.contains("grant_type"), "{python}");
        assert!(python.contains("read write"), "{python}");

        let go = snippet(&request, "go").unwrap();
        assert!(go.contains("url.Values"), "{go}");
        assert!(go.contains(".Encode()"), "{go}");
        assert!(go.contains("grant_type"), "{go}");

        let js = snippet(&request, "javascript").unwrap();
        assert!(js.contains("URLSearchParams"), "{js}");

        let php = snippet(&request, "php").unwrap();
        assert!(php.contains("http_build_query"), "{php}");
    }

    #[test]
    fn multipart_is_rendered() {
        let request = request_with(
            Payload::Multipart(vec![
                MultipartField {
                    name: "field".into(),
                    value: Some("value".into()),
                    file: None,
                    content_type: None,
                },
                MultipartField {
                    name: "avatar".into(),
                    value: None,
                    file: Some(PathBuf::from("/tmp/avatar.png")),
                    content_type: Some("image/png".into()),
                },
            ]),
            vec![("X-Api-Key".into(), "secret-key".into())],
        );

        let python = snippet(&request, "python").unwrap();
        assert!(python.contains("files"), "{python}");
        assert!(
            python.contains("open(\"/tmp/avatar.png\", \"rb\")"),
            "{python}"
        );
        assert!(python.contains("image/png"), "{python}");
        assert!(python.contains("None"), "{python}");

        let node = snippet(&request, "node").unwrap();
        assert!(node.contains("form-data"), "{node}");
        assert!(node.contains("createReadStream"), "{node}");
        assert!(node.contains("image/png"), "{node}");

        let go = snippet(&request, "go").unwrap();
        assert!(go.contains("multipart.NewWriter"), "{go}");
        assert!(go.contains("CreatePart"), "{go}");
        assert!(go.contains("net/textproto"), "{go}");

        let java = snippet(&request, "java").unwrap();
        assert!(java.contains("MultipartBody"), "{java}");
        assert!(java.contains("image/png"), "{java}");

        let php = snippet(&request, "php").unwrap();
        assert!(php.contains("CURLFile"), "{php}");

        let rust = snippet(&request, "rust").unwrap();
        assert!(rust.contains("multipart::Form"), "{rust}");
        assert!(rust.contains("mime_str"), "{rust}");
    }

    #[test]
    fn unknown_language_has_no_snippet() {
        let request = raw_json_request();
        assert!(snippet(&request, "brainfuck").is_none());
    }

    #[test]
    fn snippets_lists_every_language_in_order() {
        let request = raw_json_request();
        let all = snippets(&request);
        assert_eq!(all.len(), LANGUAGES.len());
        for (index, (language, label)) in LANGUAGES.iter().enumerate() {
            assert_eq!(all[index].language, *language);
            assert_eq!(all[index].label, *label);
            assert!(!all[index].code.is_empty());
        }
    }
}
