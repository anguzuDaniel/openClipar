use anyhow::Result;
use codex_model_provider_info::WireApi;
use core_test_support::responses;
use core_test_support::test_codex::test_codex;
use pretty_assertions::assert_eq;
use serde_json::json;
use wiremock::Mock;
use wiremock::MockServer;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_chat_endpoint_falls_back_and_remembers_responses_across_turns() -> Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "code": "chat_completions_disabled",
                "message": "本站已停用 /v1/chat/completions 接口，请改用 /v1/responses"
            }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let first = responses::mount_sse_once(
        &server,
        responses::sse(vec![
            responses::ev_response_created("resp-1"),
            responses::ev_assistant_message("msg-1", "Hello!"),
            responses::ev_completed("resp-1"),
        ]),
    )
    .await;
    let test = test_codex()
        .with_config(|config| {
            config.model_provider_id = "gateway".to_string();
            config.model_provider.name = "Gateway".to_string();
            config.model_provider.wire_api = WireApi::Chat;
            config.model_provider.supports_websockets = false;
            config.model_provider.requires_openai_auth = false;
            config.model_provider.experimental_bearer_token =
                Some("test-gateway-token".to_string());
        })
        .build_with_auto_env(&server)
        .await?;

    test.submit_turn("hello").await?;
    let request = first.single_request();
    assert_eq!(
        request.header("authorization"),
        Some("Bearer test-gateway-token".to_string())
    );
    assert!(request.body_json().get("input").is_some());
    assert!(request.body_json().get("messages").is_none());
    let chat = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|request| request.url.path() == "/v1/chat/completions")
        .expect("initial chat request");
    let chat_body: serde_json::Value = serde_json::from_slice(&chat.body)?;
    assert_eq!(request.body_json()["model"], chat_body["model"]);

    let second = responses::mount_sse_once(
        &server,
        responses::sse(vec![
            responses::ev_response_created("resp-2"),
            responses::ev_completed("resp-2"),
        ]),
    )
    .await;
    test.submit_turn("hello again").await?;
    assert_eq!(
        second.single_request().body_json()["model"],
        chat_body["model"]
    );
    server.verify().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_api_model_migration_falls_back_and_remembers_responses_across_turns() -> Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "type": "new_api_error",
                "message": "模型 gpt-6.3-astra 不支持 /v1/chat/completions 接口，请改用 /v1/responses（OpenAI Responses API）。Model gpt-6.3-astra does not support /v1/chat/completions, please use /v1/responses instead. (request id: test-request)"
            }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let first = responses::mount_sse_once(
        &server,
        responses::sse(vec![
            responses::ev_response_created("resp-1"),
            responses::ev_assistant_message("msg-1", "Hello!"),
            responses::ev_completed("resp-1"),
        ]),
    )
    .await;
    let test = test_codex()
        .with_config(|config| {
            config.model_provider_id = "gateway".to_string();
            config.model_provider.name = "Gateway".to_string();
            config.model_provider.wire_api = WireApi::Chat;
            config.model_provider.supports_websockets = false;
            config.model_provider.requires_openai_auth = false;
            config.model_provider.experimental_bearer_token =
                Some("test-gateway-token".to_string());
        })
        .build_with_auto_env(&server)
        .await?;

    test.submit_turn("hello").await?;
    let request = first.single_request();
    assert_eq!(
        request.header("authorization"),
        Some("Bearer test-gateway-token".to_string())
    );
    assert!(request.body_json().get("input").is_some());
    assert!(request.body_json().get("messages").is_none());
    let chat = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|request| request.url.path() == "/v1/chat/completions")
        .expect("initial chat request");
    let chat_body: serde_json::Value = serde_json::from_slice(&chat.body)?;
    assert_eq!(request.body_json()["model"], chat_body["model"]);

    let second = responses::mount_sse_once(
        &server,
        responses::sse(vec![
            responses::ev_response_created("resp-2"),
            responses::ev_completed("resp-2"),
        ]),
    )
    .await;
    test.submit_turn("hello again").await?;
    assert_eq!(
        second.single_request().body_json()["model"],
        chat_body["model"]
    );
    server.verify().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unrelated_chat_errors_do_not_switch_endpoints() -> Result<()> {
    for (status, code) in [(400, "invalid_model"), (503, "no_available_channel")] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                "error": { "code": code, "message": "Model unavailable" }
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/responses"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        let test = test_codex()
            .with_config(|config| {
                config.model_provider_id = "gateway".to_string();
                config.model_provider.wire_api = WireApi::Chat;
                config.model_provider.supports_websockets = false;
                config.model_provider.requires_openai_auth = false;
                config.model_provider.request_max_retries = Some(0);
                config.model_provider.stream_max_retries = Some(0);
            })
            .build_with_auto_env(&server)
            .await?;
        test.submit_turn("hello").await?;
        server.verify().await;
    }
    Ok(())
}
