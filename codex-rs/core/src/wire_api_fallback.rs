//! Recognizes explicit endpoint migration codes and known gateway migration
//! messages, rather than guessing from status alone. Only rejected, non-streaming requests
//! qualify, so fallback cannot replay a partially generated response.

use codex_api::ApiError;
use codex_api::TransportError;
use http::StatusCode;
use serde_json::Value;

pub(crate) fn chat_completions_disabled(error: &ApiError) -> bool {
    let (status, body) = match error {
        ApiError::Transport(TransportError::Http {
            status,
            body: Some(body),
            ..
        }) => (*status, body.as_str()),
        ApiError::Api { status, message } => (*status, message.as_str()),
        _ => return false,
    };
    matches!(
        status,
        StatusCode::BAD_REQUEST
            | StatusCode::NOT_FOUND
            | StatusCode::GONE
            | StatusCode::UNPROCESSABLE_ENTITY
            | StatusCode::SERVICE_UNAVAILABLE
    ) && serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|body| {
            body.get("error").map(|error| {
                if error.get("code").and_then(Value::as_str) == Some("chat_completions_disabled") {
                    return true;
                }
                if error.get("type").and_then(Value::as_str) != Some("new_api_error") {
                    return false;
                }
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .is_some_and(|message| {
                        (message.contains("does not support /v1/chat/completions")
                            && message.contains("please use /v1/responses"))
                            || (message.contains("不支持 /v1/chat/completions")
                                && message.contains("请改用 /v1/responses"))
                    })
            })
        })
        .unwrap_or(false)
}

#[cfg(test)]
#[path = "wire_api_fallback_tests.rs"]
mod tests;
