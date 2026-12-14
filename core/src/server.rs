//! The routes over http, as react-doc's development server answers them under its asset endpoint
//! (`/__doc-asset`): `{ code, data, message }`, the http status following the code, the bytes of a
//! version served as they are by `GET /item/data`. A transport: every request is one call of the
//! registry (`api::call`).

use crate::api;
use base64::Engine;
use serde_json::{json, Map, Value};

fn status_of(code: i32) -> u16 {
    match code {
        0 => 200,
        -2 | -5 | -6 => 409,
        -3 => 404,
        -4 => 403,
        -9 => 500,
        _ => 400,
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok().and_then(|one| u8::from_str_radix(one, 16).ok());
                match hex {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        out.push(b'%');
                        index += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            other => {
                out.push(other);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn query_read(query: &str, args: &mut Map<String, Value>) {
    for pair in query.split('&').filter(|one| !one.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        args.insert(percent_decode(key), json!(percent_decode(value)));
    }
}

fn json_response(status: u16, payload: &Value) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    let body = serde_json::to_vec(payload).unwrap_or_default();
    tiny_http::Response::from_data(body)
        .with_status_code(status)
        .with_header(tiny_http::Header::from_bytes("Content-Type", "application/json; charset=utf-8").unwrap())
        .with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap())
}

/// One request answered: `(status, content type, body)`. `base`: what every call is given (the doc
/// page, its type files).
pub fn request_handle(method: &str, url: &str, body: &[u8], endpoint: &str, base: &Value) -> Option<(u16, String, Vec<u8>)> {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    if path != endpoint && !path.starts_with(&format!("{endpoint}/")) {
        return None;
    }
    let route = path[endpoint.len()..].trim_matches('/').to_string();
    let json_of = |status: u16, payload: Value| Some((status, "application/json; charset=utf-8".to_string(), serde_json::to_vec(&payload).unwrap_or_default()));
    let failure = |code: i32, message: String| json_of(status_of(code), json!({ "code": code, "data": null, "message": message }));
    let mut args = base.as_object().cloned().unwrap_or_default();
    if method == "POST" && !body.is_empty() {
        match serde_json::from_slice::<Value>(body) {
            Ok(Value::Object(map)) => {
                for (key, value) in map {
                    // what names the doc page is the server's to say, never a request's
                    if key != "page" && key != "pageAlias" && key != "typeFileList" && key != "isGitIgnoreChecked" {
                        args.insert(key, value);
                    }
                }
            }
            Ok(_) => {}
            Err(_) => return failure(-1, "request body is not valid JSON".to_string()),
        }
    }
    if method == "GET" {
        let mut said = Map::new();
        query_read(query, &mut said);
        for (key, value) in said {
            if key != "page" && key != "pageAlias" && key != "typeFileList" && key != "isGitIgnoreChecked" {
                args.insert(key, value);
            }
        }
    }
    let Some(found) = api::api_list().iter().find(|one| one.route == route && one.method == method) else {
        let layer = if route.starts_with("object-frontend/") { "frontend object" } else { "asset api" };
        return failure(-1, format!("unknown {layer} route: {method} /{route}"));
    };
    let answer = api::call(found.route, &Value::Object(args));
    if !answer.is_ok() {
        return failure(answer.code, answer.message.unwrap_or_default());
    }
    let data = answer.data.unwrap_or(Value::Null);
    if route == "item/data" {
        let bytes = base64::engine::general_purpose::STANDARD.decode(data["dataBase64"].as_str().unwrap_or("")).unwrap_or_default();
        return Some((200, data["contentType"].as_str().unwrap_or("application/octet-stream").to_string(), bytes));
    }
    json_of(200, json!({ "code": 0, "data": data, "message": "" }))
}

/// The server run until the process ends. Requests are answered one at a time: the writes of one
/// doc page are a sequence.
pub fn serve(host: &str, port: u16, endpoint: &str, base: Value) -> Result<(), String> {
    let server = tiny_http::Server::http((host, port)).map_err(|error| format!("cannot listen on {host}:{port}: {error}"))?;
    println!("react-doc-core serving {} at http://{host}:{port}{endpoint}", base["page"].as_str().unwrap_or(""));
    for mut request in server.incoming_requests() {
        let method = request.method().as_str().to_string();
        let url = request.url().to_string();
        let mut body = Vec::new();
        let _ = request.as_reader().read_to_end(&mut body);
        let response = match request_handle(&method, &url, &body, endpoint, &base) {
            Some((status, content_type, bytes)) if content_type.starts_with("application/json") => {
                json_response(status, &serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))
            }
            Some((status, content_type, bytes)) => tiny_http::Response::from_data(bytes)
                .with_status_code(status)
                .with_header(tiny_http::Header::from_bytes("Content-Type", content_type.as_bytes()).unwrap())
                .with_header(tiny_http::Header::from_bytes("Cache-Control", "no-store").unwrap()),
            None => json_response(404, &json!({ "code": -3, "data": null, "message": format!("no route {url}: the core serves {endpoint}") })),
        };
        let _ = request.respond(response);
    }
    Ok(())
}
