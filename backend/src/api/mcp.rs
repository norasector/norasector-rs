//! Stateless Streamable HTTP for read-only health checks. No browser clients or SSE.
mod health;
#[cfg(test)]
mod tests;

use super::{App, HeaderMap, IntoResponse, Json, Request, Response, Router, State, StatusCode};
use axum::{
    body::to_bytes,
    http::{Method, header},
    routing::any,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tokio::time::timeout;

const MODERN: &str = "2026-07-28";
const VERSIONS: [&str; 4] = [MODERN, "2025-11-25", "2025-06-18", "2025-03-26"];
const HEALTH: &str = "get_system_health";
const ALERTS: &str = "list_health_alerts";

struct Server {
    token: String,
    monitor: health::Monitor,
}

pub(super) fn mount(router: Router, app: &App, token: Option<String>) -> anyhow::Result<Router> {
    let Some(token) = token else {
        return Ok(router);
    };
    anyhow::ensure!(
        token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()),
        "MCP_HEALTH_TOKEN must contain 64 hexadecimal characters"
    );
    let server = Arc::new(Server {
        token,
        monitor: health::Monitor {
            db: app.db.clone(),
            bus: app.bus.clone(),
            recent: Default::default(),
        },
    });
    Ok(router.route("/mcp", any(endpoint).with_state(server)))
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    let mut auth = headers.get_all(header::AUTHORIZATION).iter();
    let Some((scheme, token)) = auth
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split_once(' '))
    else {
        return false;
    };
    auth.next().is_none()
        && scheme.eq_ignore_ascii_case("bearer")
        && bool::from(token.as_bytes().ct_eq(expected.as_bytes()))
}

async fn endpoint(State(server): State<Arc<Server>>, req: Request) -> Response {
    let mut response = receive(&server.token, server.monitor.report(), req).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    response
}

// Keep the probes lazy. Only a valid tools/call may poll them.
async fn receive(token: &str, report: impl Future<Output = Value>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let headers = &parts.headers;
    if headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !authorized(headers, token) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    }
    if parts.method != Method::POST {
        return (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response();
    }
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|mime| mime.split(';').next())
        .is_none_or(|mime| !mime.trim().eq_ignore_ascii_case("application/json"))
    {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let bytes = match timeout(Duration::from_secs(5), to_bytes(body, 32 * 1024)).await {
        Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
        Ok(Err(_)) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        Ok(Ok(bytes)) => bytes,
    };
    let Ok(msg) = serde_json::from_slice::<Value>(&bytes) else {
        return error(StatusCode::BAD_REQUEST, &Value::Null, -32700, "Parse error");
    };
    rpc(headers, &msg, report).await
}

fn error(status: StatusCode, id: &Value, code: i32, message: &str) -> Response {
    (
        status,
        Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})),
    )
        .into_response()
}

fn tools() -> Value {
    let hints = json!({"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false});
    json!({"tools":[
        {"name":HEALTH,"description":"Check database and Redis latency, reporting tuners and aggregate listener count. Include the reported scope and time.",
         "annotations":hints,"inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":ALERTS,"description":"List current health alerts, critical first. Filtering does not change the overall status.",
         "annotations":hints,"inputSchema":{"type":"object","properties":{"min_severity":{"type":"string","enum":["warning","critical"],"default":"warning"}},"additionalProperties":false}}
    ]})
}

#[derive(Debug, PartialEq)]
enum Tool {
    Health,
    Alerts { critical_only: bool },
}

fn tool(params: &Value) -> Option<Tool> {
    let args = match params.get("arguments") {
        Some(v) => v.as_object()?,
        None => &serde_json::Map::new(),
    };
    match params.get("name")?.as_str()? {
        HEALTH if args.is_empty() => Some(Tool::Health),
        ALERTS if args.keys().all(|k| k == "min_severity") => {
            let critical_only = match args.get("min_severity") {
                None => false,
                Some(v) if v == "warning" => false,
                Some(v) if v == "critical" => true,
                _ => return None,
            };
            Some(Tool::Alerts { critical_only })
        }
        _ => None,
    }
}

fn result(tool: Tool, mut report: Value) -> Value {
    if let Tool::Alerts { critical_only } = tool {
        report.as_object_mut().unwrap().remove("services");
        report["min_severity"] = json!(if critical_only { "critical" } else { "warning" });
        if critical_only {
            report["alerts"]
                .as_array_mut()
                .unwrap()
                .retain(|a| a["severity"] == "critical");
        }
    }
    json!({"content":[{"type":"text","text":report.to_string()}],"structuredContent":report,"isError":false})
}

fn unique_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()
}

async fn rpc(headers: &HeaderMap, msg: &Value, report: impl Future<Output = Value>) -> Response {
    let bad = StatusCode::BAD_REQUEST;
    let invalid = || error(bad, &Value::Null, -32600, "Invalid request");
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        return invalid();
    };
    if msg["jsonrpc"] != "2.0"
        || msg.get("params").is_some_and(|v| !v.is_object())
        || msg
            .get("id")
            .is_some_and(|v| !v.is_string() && !v.is_i64() && !v.is_u64())
    {
        return invalid();
    }
    let id = &msg["id"];
    let params = &msg["params"];
    let version = unique_header(headers, "mcp-protocol-version");
    let meta = &params["_meta"];
    let declared = meta.get("io.modelcontextprotocol/protocolVersion");
    let modern = declared.is_some() || version == Some(MODERN);
    if (headers.contains_key("mcp-protocol-version") && version.is_none())
        || (modern && (version.is_none() || declared.and_then(Value::as_str) != version))
        || ((modern || headers.contains_key("mcp-method"))
            && unique_header(headers, "mcp-method") != Some(method))
        || ((modern && method == "tools/call" || headers.contains_key("mcp-name"))
            && (params["name"].as_str().is_none()
                || unique_header(headers, "mcp-name") != params["name"].as_str()))
    {
        return error(bad, id, -32020, "Header mismatch");
    }
    if let Some(v) = version
        && (!VERSIONS.contains(&v) || (modern && v != MODERN))
    {
        return (bad,Json(json!({"jsonrpc":"2.0","id":id,"error":{
            "code":-32022,"message":"Unsupported protocol version","data":{"supported":VERSIONS,"requested":v}
        }}))).into_response();
    }
    if id.is_null() {
        return if method.starts_with("notifications/") {
            StatusCode::ACCEPTED.into_response()
        } else {
            invalid()
        };
    }
    let invalid_params = || error(StatusCode::OK, id, -32602, "Invalid parameters");
    let info = json!({"name":"norasector-health","version":env!("CARGO_PKG_VERSION")});
    let caps = json!({"tools":{}});
    let mut data = match method {
        "initialize" if !modern => {
            let Some(preferred) = params["protocolVersion"].as_str() else {
                return invalid_params();
            };
            let v = if VERSIONS[1..].contains(&preferred) {
                preferred
            } else {
                VERSIONS[1]
            };
            json!({"protocolVersion":v,"serverInfo":info,"capabilities":caps,"instructions":health::SCOPE})
        }
        "server/discover" if modern => {
            json!({"supportedVersions":VERSIONS,"capabilities":caps,"instructions":health::SCOPE})
        }
        "ping" => json!({}),
        "tools/list" => tools(),
        "tools/call" => {
            let Some(choice) = tool(params) else {
                return invalid_params();
            };
            result(choice, report.await)
        }
        _ => {
            return error(
                if modern {
                    StatusCode::NOT_FOUND
                } else {
                    StatusCode::OK
                },
                id,
                -32601,
                "Method not found",
            );
        }
    };
    if modern {
        data["resultType"] = json!("complete");
        data["_meta"] = json!({"io.modelcontextprotocol/serverInfo":info});
    }
    Json(json!({"jsonrpc":"2.0","id":id,"result":data})).into_response()
}
