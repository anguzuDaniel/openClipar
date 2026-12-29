//! Recognizes explicit endpoint migration errors without guessing from status
//! codes or localized error messages. Only rejected, non-streaming requests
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
            body.get("error")
                .and_then(|error| error.get("code"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .is_some_and(|code| code == "chat_completions_disabled")
}

#[cfg(test)]
#[path = "wire_api_fallback_tests.rs"]
mod tests;
