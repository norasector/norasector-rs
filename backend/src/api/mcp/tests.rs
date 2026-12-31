use super::*;
use axum::body::Body;
use axum::http::request::Builder;

const TOKEN: &str = "local-test-only";

fn request() -> Builder {
    Request::post("/mcp")
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json")
}

async fn no_probes() -> Value {
    panic!("unexpected monitoring query")
}

async fn decode(response: Response, expected: u16) -> Value {
    assert_eq!(response.status(), expected);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    }
}

async fn send(builder: Builder, data: Value, status: u16) -> Value {
    let req = builder.body(Body::from(data.to_string())).unwrap();
    decode(receive(TOKEN, no_probes(), req).await, status).await
}

fn message(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","method":method,"id":"id-1","params":params})
}

#[tokio::test]
async fn access_is_separate_from_api_keys_and_browsers() {
    for req in [
        Request::post("/mcp"),
        Request::post("/mcp").header("x-api-key", TOKEN),
        request().header("authorization", "Bearer duplicate"),
        Request::post("/mcp").header("authorization", "Bearer local-test-xxxx"),
    ] {
        send(req, json!({}), 401).await;
    }
    send(
        request().header("origin", "https://example.invalid"),
        json!({}),
        403,
    )
    .await;
    send(request().method("GET"), json!({}), 405).await;
    send(
        Request::post("/mcp").header("authorization", format!("Bearer {TOKEN}")),
        json!({}),
        415,
    )
    .await;
    send(request(), json!("a".repeat(32768)), 413).await;
}

#[tokio::test]
async fn initialize_and_list_tools_are_stateless() {
    let init = send(
        request(),
        message("initialize", json!({"protocolVersion":"2025-11-25"})),
        200,
    )
    .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    let n = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    assert!(send(request(), n, 202).await.is_null());
    let listing = send(request(), message("tools/list", json!({})), 200).await;
    let names = listing["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            assert_eq!(t["annotations"]["readOnlyHint"], true);
            t["name"].as_str().unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(names, [HEALTH, ALERTS]);
    assert_eq!(listing["id"], "id-1");
}

#[tokio::test]
async fn malformed_requests_do_not_run_probes() {
    for params in [
        json!({"name":"restart"}),
        json!({"name":HEALTH,"arguments":{"url":"test"}}),
        json!({"name":ALERTS,"arguments":{"min_severity":"other"}}),
        json!({"name":HEALTH,"arguments":null}),
        json!({"name":ALERTS,"arguments":[]}),
    ] {
        let response = send(request(), message("tools/call", params), 200).await;
        assert_eq!(response["error"]["code"], -32602);
    }
    let req = request().body(Body::from("{")).unwrap();
    assert_eq!(
        decode(receive(TOKEN, no_probes(), req).await, 400).await["error"]["code"],
        -32700
    );
    send(request(), json!([]), 400).await;
    let unsupported = send(
        request().header("mcp-protocol-version", "unknown"),
        message("tools/list", json!({})),
        400,
    )
    .await;
    assert_eq!(unsupported["error"]["code"], -32022);
}

#[tokio::test]
async fn per_request_metadata_must_match() {
    let modern = |method: &str| {
        request()
            .header("mcp-protocol-version", MODERN)
            .header("mcp-method", method)
    };
    let params = json!({"_meta":{"io.modelcontextprotocol/protocolVersion":MODERN}});
    let discovery = send(
        modern("server/discover"),
        message("server/discover", params.clone()),
        200,
    )
    .await;
    assert_eq!(discovery["result"]["supportedVersions"][0], MODERN);
    let mut call = message("tools/call", params);
    call["params"]["name"] = json!(HEALTH);
    for builder in [
        modern("tools/call"),
        modern("tools/call").header("mcp-name", ALERTS),
        modern("tools/list").header("mcp-name", HEALTH),
        request(),
    ] {
        assert_eq!(
            send(builder, call.clone(), 400).await["error"]["code"],
            -32020
        );
    }
    let req = modern("tools/call")
        .header("mcp-name", HEALTH)
        .body(Body::from(call.to_string()))
        .unwrap();
    let reply = decode(
        receive(TOKEN, async { json!({"status":"healthy"}) }, req).await,
        200,
    )
    .await;
    assert_eq!(reply["result"]["resultType"], "complete");
    assert_eq!(reply["result"]["structuredContent"]["status"], "healthy");
}

#[tokio::test]
async fn filtering_preserves_overall_status() {
    let call = message(
        "tools/call",
        json!({"name":ALERTS,"arguments":{"min_severity":"critical"}}),
    );
    let report = json!({"services":{"postgres":{"up":true}},"status":"warning","alerts":[{"severity":"warning"}]});
    let req = request().body(Body::from(call.to_string())).unwrap();
    let reply = decode(receive(TOKEN, async { report }, req).await, 200).await;
    let data = &reply["result"]["structuredContent"];
    assert_eq!(data["status"], "warning");
    assert_eq!(data["alerts"], json!([]));
    assert!(data.get("services").is_none());
    assert_eq!(reply["result"]["content"][0]["text"], data.to_string());
}
