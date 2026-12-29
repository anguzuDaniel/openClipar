use super::*;
use crate::common::ResponsesApiRequest;
use codex_protocol::models::FunctionCallOutputPayload;
use pretty_assertions::assert_eq;
use serde_json::json;

fn user_message(text: &str) -> ResponseItem {
    ResponseItem::Message {
        id: None,
        role: "user".to_string(),
        content: vec![ContentItem::InputText {
            text: text.to_string(),
        }],
        phase: None,
        internal_chat_message_metadata_passthrough: None,
    }
}

fn base_request(input: Vec<ResponseItem>, tools: Option<Vec<Value>>) -> ResponsesApiRequest {
    ResponsesApiRequest {
        model: "claude-sonnet-4-5".to_string(),
        instructions: "You are Codex.".to_string(),
        input,
        tools,
        tool_choice: "auto".to_string(),
        parallel_tool_calls: true,
        reasoning: None,
        store: false,
        stream: true,
        stream_options: None,
        include: Vec::new(),
        service_tier: None,
        prompt_cache_key: None,
        text: None,
        client_metadata: None,
    }
}

#[test]
fn lifts_instructions_into_system_and_sets_defaults() {
    let request = AnthropicMessagesRequest::from(base_request(vec![user_message("hi")], None));

    assert_eq!(request.system.as_deref(), Some("You are Codex."));
    assert_eq!(request.model, "claude-sonnet-4-5");
    assert_eq!(request.max_tokens, DEFAULT_MAX_TOKENS);
    assert!(request.stream);
    assert_eq!(request.tools, None);
    assert_eq!(request.tool_choice, None);
    assert_eq!(
        serde_json::to_value(&request.messages).expect("serialize messages"),
        json!([
            { "role": "user", "content": [{ "type": "text", "text": "hi" }] }
        ])
    );
}

#[test]
fn maps_tool_call_and_result_to_content_blocks() {
    let input = vec![
        user_message("run date"),
        ResponseItem::FunctionCall {
            id: None,
            name: "exec_command".to_string(),
            namespace: None,
            arguments: "{\"cmd\":\"date\"}".to_string(),
            call_id: "call_1".to_string(),
            internal_chat_message_metadata_passthrough: None,
        },
        ResponseItem::FunctionCallOutput {
            id: None,
            call_id: "call_1".to_string(),
            output: FunctionCallOutputPayload::from_text("Mon".to_string()),
            internal_chat_message_metadata_passthrough: None,
        },
    ];

    let request = AnthropicMessagesRequest::from(base_request(input, None));

    assert_eq!(
        serde_json::to_value(&request.messages).expect("serialize messages"),
        json!([
            { "role": "user", "content": [{ "type": "text", "text": "run date" }] },
            {
                "role": "assistant",
                "content": [{
                    "type": "tool_use",
                    "id": "call_1",
                    "name": "exec_command",
                    "input": { "cmd": "date" }
                }]
            },
            {
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": "call_1",
                    "content": "Mon"
                }]
            }
        ])
    );
}

#[test]
fn converts_tools_to_anthropic_schema_and_tool_choice() {
    let tools = vec![json!({
        "type": "function",
        "name": "exec_command",
        "description": "Run a command",
        "parameters": {
            "type": "object",
            "properties": { "cmd": { "type": "string" } }
        }
    })];

    let request =
        AnthropicMessagesRequest::from(base_request(vec![user_message("hi")], Some(tools)));

    assert_eq!(
        request.tools,
        Some(vec![json!({
            "name": "exec_command",
            "description": "Run a command",
            "input_schema": {
                "type": "object",
                "properties": { "cmd": { "type": "string" } }
            }
        })])
    );
    assert_eq!(request.tool_choice, Some(json!({ "type": "auto" })));
}

#[test]
fn preserves_additional_tools_and_readable_agent_messages() {
    let input = vec![
        ResponseItem::AdditionalTools {
            id: None,
            role: "developer".to_string(),
            tools: vec![json!({ "type": "function", "name": "read_file" })],
        },
        ResponseItem::AgentMessage {
            id: None,
            author: "reviewer".to_string(),
            recipient: "main".to_string(),
            content: vec![
                AgentMessageInputContent::InputText {
                    text: "Review complete.".to_string(),
                },
                AgentMessageInputContent::EncryptedContent {
                    encrypted_content: "opaque-payload".to_string(),
                },
                AgentMessageInputContent::InputText {
                    text: "Check the tests.".to_string(),
                },
            ],
            internal_chat_message_metadata_passthrough: None,
        },
        ResponseItem::AgentMessage {
            id: None,
            author: "reviewer".to_string(),
            recipient: "main".to_string(),
            content: vec![AgentMessageInputContent::EncryptedContent {
                encrypted_content: "opaque-payload".to_string(),
            }],
            internal_chat_message_metadata_passthrough: None,
        },
    ];
    let request = AnthropicMessagesRequest::from(base_request(
        input,
        Some(vec![json!({ "type": "function", "name": "exec_command" })]),
    ));

    assert_eq!(
        serde_json::to_value(request).unwrap(),
        json!({
            "model": "claude-sonnet-4-5",
            "max_tokens": DEFAULT_MAX_TOKENS,
            "system": "You are Codex.",
            "messages": [{
                "role": "user",
                "content": [{
                    "type": "text",
                    "text": "reviewer to main:\nReview complete.\nCheck the tests."
                }]
            }],
            "tools": [
                {
                    "name": "exec_command",
                    "description": "",
                    "input_schema": { "type": "object", "properties": {} }
                },
                {
                    "name": "read_file",
                    "description": "",
                    "input_schema": { "type": "object", "properties": {} }
                }
            ],
            "tool_choice": { "type": "auto" },
            "stream": true
        })
    );
}

#[test]
fn required_tool_choice_maps_to_any() {
    let tools = vec![json!({
        "type": "function",
        "name": "exec_command",
        "description": "Run a command",
        "parameters": { "type": "object", "properties": {} }
    })];
    let mut req = base_request(vec![user_message("hi")], Some(tools));
    req.tool_choice = "required".to_string();

    let request = AnthropicMessagesRequest::from(req);

    assert_eq!(request.tool_choice, Some(json!({ "type": "any" })));
}
