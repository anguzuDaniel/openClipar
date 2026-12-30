use super::*;
use pretty_assertions::assert_eq;
use serde_json::json;

#[test]
fn recognizes_explicit_endpoint_migration_in_http_and_api_errors() {
    for status in [
        StatusCode::BAD_REQUEST,
        StatusCode::NOT_FOUND,
        StatusCode::GONE,
        StatusCode::UNPROCESSABLE_ENTITY,
        StatusCode::SERVICE_UNAVAILABLE,
    ] {
        let body = json!({
            "error": {
                "code": "chat_completions_disabled",
                "message": "请改用 /v1/responses"
            }
        })
        .to_string();
        for error in [
            ApiError::Transport(TransportError::Http {
                status,
                url: None,
                headers: None,
                body: Some(body.clone()),
            }),
            ApiError::Api {
                status,
                message: body.clone(),
            },
        ] {
            assert_eq!(chat_completions_disabled(&error), true);
        }
    }
}

#[test]
fn recognizes_new_api_model_endpoint_migration_messages() {
    for message in [
        "Model gpt-6.3-astra does not support /v1/chat/completions, please use /v1/responses instead.",
        "模型 gpt-6.3-astra 不支持 /v1/chat/completions 接口，请改用 /v1/responses（OpenAI Responses API）。",
    ] {
        let body = json!({"error": {"type": "new_api_error", "message": message}}).to_string();
        for error in [
            ApiError::Transport(TransportError::Http {
                status: StatusCode::BAD_REQUEST,
                url: None,
                headers: None,
                body: Some(body.clone()),
            }),
            ApiError::Api {
                status: StatusCode::BAD_REQUEST,
                message: body,
            },
        ] {
            assert_eq!(chat_completions_disabled(&error), true);
        }
    }
}

#[test]
fn does_not_guess_from_status_message_or_stream_errors() {
    for (status, body) in [
        (
            StatusCode::BAD_REQUEST,
            r#"{"error":{"code":"invalid_model"}}"#,
        ),
        (
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":{"message":"no available channel"}}"#,
        ),
        (
            StatusCode::BAD_REQUEST,
            r#"{"error":{"type":"new_api_error","message":"Model unavailable; please use /v1/responses"}}"#,
        ),
        (
            StatusCode::BAD_REQUEST,
            r#"{"error":{"type":"new_api_error","message":"Model does not support /v1/chat/completions"}}"#,
        ),
        (
            StatusCode::BAD_REQUEST,
            r#"{"error":{"type":"invalid_request_error","message":"Model does not support /v1/chat/completions, please use /v1/responses"}}"#,
        ),
        (
            StatusCode::NOT_FOUND,
            "chat_completions_disabled; use /v1/responses",
        ),
        (
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"chat_completions_disabled"}}"#,
        ),
        (
            StatusCode::FORBIDDEN,
            r#"{"error":{"code":"chat_completions_disabled"}}"#,
        ),
        (
            StatusCode::TOO_MANY_REQUESTS,
            r#"{"error":{"code":"chat_completions_disabled"}}"#,
        ),
    ] {
        assert_eq!(
            chat_completions_disabled(&ApiError::Api {
                status,
                message: body.to_string()
            }),
            false
        );
    }
    assert_eq!(
        chat_completions_disabled(&ApiError::Stream(
            r#"{"error":{"code":"chat_completions_disabled"}}"#.to_string()
        )),
        false
    );
}
