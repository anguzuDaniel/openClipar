use crate::auth::SharedAuthProvider;
use crate::common::ResponsesApiRequest;
use crate::common::TextFormat;
use crate::endpoint::session::EndpointSession;
use crate::error::ApiError;
use crate::provider::Provider;
use crate::requests::Compression;
use crate::requests::headers::build_session_headers;
use crate::requests::headers::insert_header;
use crate::requests::headers::subagent_header;
use crate::sse::spawn_chat_completions_stream;
use crate::telemetry::SseTelemetry;
use codex_client::EncodedJsonBody;
use codex_client::HttpTransport;
use codex_client::RequestCompression;
use codex_client::RequestTelemetry;
use codex_protocol::models::ContentItem;
use codex_protocol::models::FunctionCallOutputPayload;
use codex_protocol::models::ImageDetail;
use codex_protocol::models::ResponseItem;
use codex_protocol::protocol::SessionSource;
use http::HeaderMap;
use http::HeaderValue;
use http::Method;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use tracing::instrument;

pub struct ChatCompletionsClient<T: HttpTransport> {
    session: EndpointSession<T>,
    sse_telemetry: Option<Arc<dyn SseTelemetry>>,
}

#[derive(Default)]
pub struct ChatCompletionsOptions {
    pub session_id: Option<String>,
    pub thread_id: Option<String>,
    pub session_source: Option<SessionSource>,
    pub extra_headers: HeaderMap,
    pub compression: Compression,
}

impl<T: HttpTransport> ChatCompletionsClient<T> {
    pub fn new(transport: T, provider: Provider, auth: SharedAuthProvider) -> Self {
        Self {
            session: EndpointSession::new(transport, provider, auth),
            sse_telemetry: None,
        }
    }

    pub fn with_telemetry(
        self,
        request: Option<Arc<dyn RequestTelemetry>>,
        sse: Option<Arc<dyn SseTelemetry>>,
    ) -> Self {
        Self {
            session: self.session.with_request_telemetry(request),
            sse_telemetry: sse,
        }
    }

    #[instrument(
        name = "chat_completions.stream_request",
        level = "info",
        skip_all,
        fields(
            transport = "chat_completions_http",
            http.method = "POST",
            api.path = "chat/completions"
        )
    )]
    pub async fn stream_request(
        &self,
        request: ChatCompletionsRequest,
        options: ChatCompletionsOptions,
    ) -> Result<crate::common::ResponseStream, ApiError> {
        let ChatCompletionsOptions {
            session_id,
            thread_id,
            session_source,
            extra_headers,
            compression,
        } = options;

        let body = EncodedJsonBody::encode(&request).map_err(|err| {
            ApiError::Stream(format!("failed to encode chat completions request: {err}"))
        })?;

        let mut headers = extra_headers;
        if let Some(ref thread_id) = thread_id {
            insert_header(&mut headers, "x-client-request-id", thread_id);
        }
        headers.extend(build_session_headers(session_id, thread_id));
        if let Some(subagent) = subagent_header(&session_source) {
            insert_header(&mut headers, "x-openai-subagent", &subagent);
        }

        let request_compression = match compression {
            Compression::None => RequestCompression::None,
            Compression::Zstd => RequestCompression::Zstd,
        };
        let stream_response = self
            .session
            .stream_encoded_json_with(Method::POST, Self::path(), headers, Some(body), |req| {
                req.headers.insert(
                    http::header::ACCEPT,
                    HeaderValue::from_static("text/event-stream"),
                );
                req.compression = request_compression;
            })
            .await?;

        Ok(spawn_chat_completions_stream(
            stream_response,
            self.session.provider().stream_idle_timeout,
            self.sse_telemetry.clone(),
        ))
    }

    fn path() -> &'static str {
        "chat/completions"
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatCompletionsRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parallel_tool_calls: Option<bool>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<Value>,
}

impl From<ResponsesApiRequest> for ChatCompletionsRequest {
    fn from(request: ResponsesApiRequest) -> Self {
        let ResponsesApiRequest {
            model,
            instructions,
            input,
            tools,
            tool_choice,
            parallel_tool_calls,
            text,
            ..
        } = request;
        let mut messages = Vec::new();
        let mut tool_values = tools.unwrap_or_default();

        if !instructions.trim().is_empty() {
            messages.push(ChatMessage::text("system", instructions));
        }

        for item in input {
            match item {
                ResponseItem::AdditionalTools { tools, .. } => {
                    tool_values.extend(tools);
                }
                ResponseItem::Message { role, content, .. } => {
                    messages.push(ChatMessage::content(chat_role(&role), content));
                }
                ResponseItem::AgentMessage {
                    author,
                    recipient,
                    content,
                    ..
                } => {
                    let text = content
                        .into_iter()
                        .filter_map(|item| {
                            match item {
                            codex_protocol::models::AgentMessageInputContent::InputText {
                                text,
                            } => Some(text),
                            codex_protocol::models::AgentMessageInputContent::EncryptedContent {
                                ..
                            } => None,
                        }
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.trim().is_empty() {
                        messages.push(ChatMessage::text(
                            "user",
                            format!("{author} to {recipient}:\n{text}"),
                        ));
                    }
                }
                ResponseItem::FunctionCall {
                    name,
                    namespace,
                    arguments,
                    call_id,
                    ..
                }
                | ResponseItem::CustomToolCall {
                    name,
                    namespace,
                    input: arguments,
                    call_id,
                    ..
                } => {
                    let tool_call = ChatToolCall {
                        id: call_id,
                        r#type: "function",
                        function: ChatToolCallFunction {
                            name: flat_tool_name(namespace.as_deref(), &name),
                            arguments,
                        },
                    };
                    // Calls from one model response must share an assistant
                    // message, followed by the individual tool results.
                    if let Some(last) = messages.last_mut()
                        && last.role == "assistant"
                        && let Some(tool_calls) = last.tool_calls.as_mut()
                    {
                        tool_calls.push(tool_call);
                    } else {
                        messages.push(ChatMessage {
                            role: "assistant".to_string(),
                            content: None,
                            tool_calls: Some(vec![tool_call]),
                            tool_call_id: None,
                        });
                    }
                }
                ResponseItem::FunctionCallOutput {
                    call_id, output, ..
                } => {
                    messages.push(ChatMessage::tool_output(call_id, output));
                }
                ResponseItem::CustomToolCallOutput {
                    call_id, output, ..
                } => {
                    messages.push(ChatMessage::tool_output(call_id, output));
                }
                ResponseItem::Reasoning { .. }
                | ResponseItem::LocalShellCall { .. }
                | ResponseItem::ToolSearchCall { .. }
                | ResponseItem::ToolSearchOutput { .. }
                | ResponseItem::WebSearchCall { .. }
                | ResponseItem::ImageGenerationCall { .. }
                | ResponseItem::Compaction { .. }
                | ResponseItem::CompactionTrigger { .. }
                | ResponseItem::ContextCompaction { .. }
                | ResponseItem::Other => {}
            }
        }

        let tools = chat_tools_from_responses_tools(tool_values);
        let tool_choice = tools.is_some().then_some(tool_choice);
        Self {
            model,
            messages,
            tools,
            tool_choice,
            parallel_tool_calls: parallel_tool_calls.then_some(true),
            stream: true,
            response_format: text.and_then(|text| text.format.map(chat_response_format)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatMessage {
    role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<ChatMessageContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<ChatToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
}

impl ChatMessage {
    fn text(role: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: Some(ChatMessageContent::Text(text.into())),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    fn content(role: impl Into<String>, content: Vec<ContentItem>) -> Self {
        let role = role.into();
        match chat_content(content) {
            ChatMessageContent::Text(text) => Self::text(role, text),
            content => Self {
                role,
                content: Some(content),
                tool_calls: None,
                tool_call_id: None,
            },
        }
    }

    fn tool_output(call_id: String, output: FunctionCallOutputPayload) -> Self {
        Self {
            role: "tool".to_string(),
            content: Some(ChatMessageContent::Text(output.to_string())),
            tool_calls: None,
            tool_call_id: Some(call_id),
        }
    }
}

fn chat_role(role: &str) -> &str {
    match role {
        "assistant" => "assistant",
        "user" => "user",
        "system" | "developer" => "system",
        _ => "user",
    }
}

fn chat_content(content: Vec<ContentItem>) -> ChatMessageContent {
    let mut parts = Vec::new();
    for item in content {
        match item {
            ContentItem::InputText { text } | ContentItem::OutputText { text } => {
                parts.push(ChatContentPart::Text { text });
            }
            ContentItem::InputImage { image_url, detail } => {
                parts.push(ChatContentPart::ImageUrl {
                    image_url: ChatImageUrl {
                        url: image_url,
                        detail: chat_image_detail(detail),
                    },
                });
            }
            ContentItem::InputAudio { audio_url } => {
                parts.push(ChatContentPart::Text {
                    text: format!("[audio: {audio_url}]"),
                });
            }
        }
    }

    if parts.is_empty() {
        return ChatMessageContent::Text(String::new());
    }

    if parts.len() == 1
        && let Some(ChatContentPart::Text { text }) = parts.first()
    {
        return ChatMessageContent::Text(text.clone());
    }

    ChatMessageContent::Parts(parts)
}

fn chat_image_detail(detail: Option<ImageDetail>) -> Option<&'static str> {
    match detail {
        Some(ImageDetail::Auto) => Some("auto"),
        Some(ImageDetail::Low) => Some("low"),
        Some(ImageDetail::High) => Some("high"),
        Some(ImageDetail::Original) | None => None,
    }
}

fn flat_tool_name(namespace: Option<&str>, name: &str) -> String {
    match namespace {
        Some(namespace) => format!("{namespace}{name}"),
        None => name.to_string(),
    }
}

fn chat_tools_from_responses_tools(tools: Vec<Value>) -> Option<Vec<Value>> {
    let tools = tools
        .into_iter()
        .filter_map(chat_tool_from_responses_tool)
        .collect::<Vec<_>>();
    (!tools.is_empty()).then_some(tools)
}

fn chat_tool_from_responses_tool(tool: Value) -> Option<Value> {
    if tool.get("type").and_then(Value::as_str) != Some("function") {
        return None;
    }

    let name = tool.get("name").and_then(Value::as_str)?;
    let description = tool
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let parameters = tool.get("parameters").cloned().unwrap_or_else(|| {
        json!({
            "type": "object",
            "properties": {}
        })
    });
    let mut function = serde_json::Map::new();
    function.insert("name".to_string(), Value::String(name.to_string()));
    function.insert(
        "description".to_string(),
        Value::String(description.to_string()),
    );
    function.insert("parameters".to_string(), parameters);
    if tool.get("strict").and_then(Value::as_bool) == Some(true) {
        function.insert("strict".to_string(), Value::Bool(true));
    }

    Some(json!({
        "type": "function",
        "function": Value::Object(function),
    }))
}

fn chat_response_format(format: TextFormat) -> Value {
    json!({
        "type": "json_schema",
        "json_schema": {
            "name": format.name,
            "strict": format.strict,
            "schema": format.schema,
        }
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
enum ChatMessageContent {
    Text(String),
    Parts(Vec<ChatContentPart>),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type")]
enum ChatContentPart {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "image_url")]
    ImageUrl { image_url: ChatImageUrl },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ChatImageUrl {
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ChatToolCall {
    id: String,
    r#type: &'static str,
    function: ChatToolCallFunction,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ChatToolCallFunction {
    name: String,
    arguments: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::TextControls;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    #[test]
    fn converts_responses_request_with_parallel_tool_calls_and_follow_up() {
        let request = ResponsesApiRequest {
            model: "gpt-5.5".to_string(),
            instructions: "You are Codex.".to_string(),
            input: vec![
                ResponseItem::Message {
                    id: None,
                    role: "user".to_string(),
                    content: vec![ContentItem::InputText {
                        text: "run date".to_string(),
                    }],
                    phase: None,
                    internal_chat_message_metadata_passthrough: None,
                },
                ResponseItem::FunctionCall {
                    id: None,
                    name: "exec_command".to_string(),
                    namespace: None,
                    arguments: "{\"cmd\":\"date\"}".to_string(),
                    call_id: "call_1".to_string(),
                    internal_chat_message_metadata_passthrough: None,
                },
                ResponseItem::CustomToolCall {
                    id: None,
                    status: None,
                    name: "exec_command".to_string(),
                    namespace: None,
                    input: "{\"cmd\":\"pwd\"}".to_string(),
                    call_id: "call_2".to_string(),
                    internal_chat_message_metadata_passthrough: None,
                },
                ResponseItem::FunctionCallOutput {
                    id: None,
                    call_id: "call_1".to_string(),
                    output: FunctionCallOutputPayload::from_text("Mon".to_string()),
                    internal_chat_message_metadata_passthrough: None,
                },
                ResponseItem::CustomToolCallOutput {
                    id: None,
                    name: None,
                    call_id: "call_2".to_string(),
                    output: FunctionCallOutputPayload::from_text("/workspace".to_string()),
                    internal_chat_message_metadata_passthrough: None,
                },
                ResponseItem::FunctionCall {
                    id: None,
                    name: "exec_command".to_string(),
                    namespace: None,
                    arguments: "{\"cmd\":\"ls\"}".to_string(),
                    call_id: "call_3".to_string(),
                    internal_chat_message_metadata_passthrough: None,
                },
                ResponseItem::FunctionCallOutput {
                    id: None,
                    call_id: "call_3".to_string(),
                    output: FunctionCallOutputPayload::from_text("README.md".to_string()),
                    internal_chat_message_metadata_passthrough: None,
                },
            ],
            tools: Some(vec![json!({
                "type": "function",
                "name": "exec_command",
                "description": "Run a command",
                "strict": false,
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            })]),
            tool_choice: "auto".to_string(),
            parallel_tool_calls: true,
            reasoning: None,
            store: false,
            stream: true,
            stream_options: None,
            include: Vec::new(),
            service_tier: None,
            prompt_cache_key: None,
            text: Some(TextControls {
                verbosity: None,
                format: Some(TextFormat {
                    r#type: crate::common::TextFormatType::JsonSchema,
                    strict: true,
                    schema: json!({
                        "type": "object",
                        "properties": {}
                    }),
                    name: "result".to_string(),
                }),
            }),
            client_metadata: None,
        };

        let chat_request = ChatCompletionsRequest::from(request);

        assert_eq!(
            serde_json::to_value(chat_request).expect("serialize request"),
            json!({
                "model": "gpt-5.5",
                "messages": [
                    {"role": "system", "content": "You are Codex."},
                    {"role": "user", "content": "run date"},
                    {
                        "role": "assistant",
                        "tool_calls": [{
                            "id": "call_1",
                            "type": "function",
                            "function": {
                                "name": "exec_command",
                                "arguments": "{\"cmd\":\"date\"}"
                            }
                        }, {
                            "id": "call_2",
                            "type": "function",
                            "function": {
                                "name": "exec_command",
                                "arguments": "{\"cmd\":\"pwd\"}"
                            }
                        }]
                    },
                    {"role": "tool", "content": "Mon", "tool_call_id": "call_1"},
                    {"role": "tool", "content": "/workspace", "tool_call_id": "call_2"},
                    {
                        "role": "assistant",
                        "tool_calls": [{
                            "id": "call_3",
                            "type": "function",
                            "function": {
                                "name": "exec_command",
                                "arguments": "{\"cmd\":\"ls\"}"
                            }
                        }]
                    },
                    {"role": "tool", "content": "README.md", "tool_call_id": "call_3"}
                ],
                "tools": [{
                    "type": "function",
                    "function": {
                        "name": "exec_command",
                        "description": "Run a command",
                        "parameters": {
                            "type": "object",
                            "properties": {}
                        }
                    }
                }],
                "tool_choice": "auto",
                "parallel_tool_calls": true,
                "stream": true,
                "response_format": {
                    "type": "json_schema",
                    "json_schema": {
                        "name": "result",
                        "strict": true,
                        "schema": {
                            "type": "object",
                            "properties": {}
                        }
                    }
                }
            })
        );
    }
}
