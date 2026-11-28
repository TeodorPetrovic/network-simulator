use super::*;
use crate::api::copilot_llm::to_openai_messages;

#[test]
fn canonical_messages_convert_to_openai_tool_format() {
    let messages = vec![
        json!({"role":"user","content":[{"type":"text","text":"list"}]}),
        json!({"role":"assistant","content":[{"type":"text","text":"ok"},{"type":"tool_use","id":"c1","name":"project_list","input":{}}]}),
        json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"c1","content":"[]","is_error":false}]}),
    ];
    let out = to_openai_messages("sys", &messages);
    assert_eq!(out[0]["role"], "system");
    assert_eq!(out[2]["tool_calls"][0]["function"]["name"], "project_list");
    assert_eq!(out[3]["role"], "tool");
    assert_eq!(out[3]["tool_call_id"], "c1");
}

#[test]
fn base_url_must_be_http() {
    assert!(validate_base_url("ftp://x").is_err());
    assert!(validate_base_url("http://localhost:11434/v1").is_ok());
    assert!(validate_base_url("").is_ok());
}

#[test]
fn step_limit_must_be_a_small_positive_number() {
    assert_eq!(max_steps_field(&json!({})).unwrap(), None);
    assert_eq!(max_steps_field(&json!({"max_steps": 3})).unwrap(), Some(3));
    for value in [json!(0), json!(101), json!("5"), json!(2.5)] {
        assert!(max_steps_field(&json!({"max_steps": value})).is_err());
    }
}

#[tokio::test]
async fn an_exhausted_step_budget_ends_with_a_summary() {
    use axum::routing::post;
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    // An OpenAI-compatible model that keeps calling tools until told to stop.
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let model = axum::Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            counter.fetch_add(1, Ordering::SeqCst);
            let told_to_stop = body["messages"][0]["content"].as_str().unwrap_or_default().contains("used all tool steps");
            let message = if told_to_stop {
                json!({"content": "closing summary"})
            } else {
                json!({"content": null, "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "project_list", "arguments": "{}"}}]})
            };
            async move { Json(json!({"choices": [{"message": message}]})) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, model).await.unwrap() });

    let directory = tempfile::TempDir::new().unwrap();
    let store = crate::storage::Store::connect(directory.path().join("t.sqlite").to_str().unwrap()).await.unwrap();
    let app = router(AppState::new(store));
    let send = |uri: String, body: Value| {
        let app = app.clone();
        async move {
            let request = axum::http::Request::builder().method("POST").uri(uri).header("content-type", "application/json")
                .body(axum::body::Body::from(body.to_string())).unwrap();
            let response = app.oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            (status, String::from_utf8_lossy(&bytes).into_owned())
        }
    };
    let (status, project) = send("/v3/projects".into(), json!({"name": "copilot"})).await;
    assert_eq!(status, StatusCode::CREATED, "{project}");
    let project: Value = serde_json::from_str(&project).unwrap();
    let (status, config) = send("/v3/copilot/llm-configs".into(), json!({"provider": "openai", "model": "m", "base_url": format!("http://{address}/v1"), "max_steps": 2})).await;
    assert_eq!(status, StatusCode::CREATED, "{config}");
    let (status, stream) = send(format!("/v3/copilot/projects/{}/chat/stream", project["project_id"].as_str().unwrap()), json!({"message": "list projects"})).await;
    assert_eq!(status, StatusCode::OK, "{stream}");
    assert!(stream.contains("closing summary"), "{stream}");
    assert!(stream.contains("event: done"), "{stream}");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}
