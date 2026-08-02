//! Ready-made definitions for popular third-party, OpenAI-compatible model
//! providers (Anthropic Claude, Google Gemini, Qwen, and others).
//!
//! These presets exist so users can add a provider such as Claude or Gemini
//! to their `config.toml` without hand-writing a `[model_providers.<id>]`
//! block. Most presets target an OpenAI-compatible Chat Completions endpoint
//! (`WireApi::Chat`); the Anthropic preset speaks the native Anthropic Messages
//! API (`WireApi::Anthropic`). Every preset reads its API key from an
//! environment variable, so no provider secret is ever written to disk.
//!
//! Presets intentionally do NOT define models. Codex model selection is driven
//! by the models manager/catalog; a provider only supplies the transport
//! (base URL, wire protocol, auth env var, headers). This keeps provider
//! management from overriding or clobbering the model catalog.

use crate::ModelProviderInfo;
use crate::WireApi;

/// Identifier used for a user-defined, fully-custom OpenAI-compatible provider.
pub const CUSTOM_OPENAI_COMPATIBLE_PROVIDER_ID: &str = "custom-openai-compatible";

/// A named, ready-to-use third-party provider definition.
///
/// `id` is the key used under `[model_providers.<id>]` in `config.toml`.
/// `suggested_models` are shown to the user as convenient starting points; they
/// are never written into the model catalog and never override built-in models.
#[derive(Debug, Clone, PartialEq)]
pub struct ThirdPartyProviderPreset {
    /// Stable config key (also used with `--model-provider`).
    pub id: &'static str,
    /// Friendly, user-facing label.
    pub label: &'static str,
    /// Provider transport definition to persist under `[model_providers.<id>]`.
    pub provider: ModelProviderInfo,
    /// Model identifiers that are known to work with this provider. These are
    /// suggestions for the user's `-m/--model` flag or `/model`; they are not
    /// added to the model catalog.
    pub suggested_models: &'static [&'static str],
}

/// Anthropic Claude via its OpenAI-compatible endpoint.
pub const ANTHROPIC_PROVIDER_ID: &str = "anthropic";
/// Google Gemini via its OpenAI-compatible endpoint.
pub const GEMINI_PROVIDER_ID: &str = "gemini";
/// Alibaba Qwen (DashScope) via its OpenAI-compatible endpoint.
pub const QWEN_PROVIDER_ID: &str = "qwen";
/// OpenRouter aggregation gateway.
pub const OPENROUTER_PROVIDER_ID: &str = "openrouter";
/// DeepSeek via its OpenAI-compatible endpoint.
pub const DEEPSEEK_PROVIDER_ID: &str = "deepseek";
/// Mistral via its OpenAI-compatible endpoint.
pub const MISTRAL_PROVIDER_ID: &str = "mistral";
/// xAI Grok via its OpenAI-compatible endpoint.
pub const XAI_PROVIDER_ID: &str = "xai";

fn chat_provider(
    name: &str,
    base_url: &str,
    env_key: &str,
    env_key_instructions: &str,
) -> ModelProviderInfo {
    ModelProviderInfo {
        name: name.to_string(),
        base_url: Some(base_url.to_string()),
        env_key: Some(env_key.to_string()),
        env_key_instructions: Some(env_key_instructions.to_string()),
        experimental_bearer_token: None,
        auth: None,
        aws: None,
        wire_api: WireApi::Chat,
        query_params: None,
        http_headers: None,
        env_http_headers: None,
        request_max_retries: None,
        stream_max_retries: None,
        stream_idle_timeout_ms: None,
        websocket_connect_timeout_ms: None,
        requires_openai_auth: false,
        supports_websockets: false,
    }
}

/// Anthropic Messages API (native) provider using `x-api-key` auth.
///
/// Unlike the OpenAI-compatible presets, this speaks [`WireApi::Anthropic`]
/// (`POST /v1/messages`) and authenticates with the `x-api-key` header rather
/// than a `Bearer` token, mapping the API key from the given environment
/// variable via `env_http_headers`. The `anthropic-version` header is added by
/// the endpoint itself.
fn anthropic_native_provider(
    name: &str,
    base_url: &str,
    env_key: &str,
    env_key_instructions: &str,
) -> ModelProviderInfo {
    let mut env_http_headers = std::collections::HashMap::new();
    env_http_headers.insert("x-api-key".to_string(), env_key.to_string());
    ModelProviderInfo {
        name: name.to_string(),
        base_url: Some(base_url.to_string()),
        // Auth flows through the `x-api-key` header, not a Bearer token, so
        // `env_key` stays unset to avoid attaching `Authorization: Bearer`.
        env_key: None,
        env_key_instructions: Some(env_key_instructions.to_string()),
        experimental_bearer_token: None,
        auth: None,
        aws: None,
        wire_api: WireApi::Anthropic,
        query_params: None,
        http_headers: None,
        env_http_headers: Some(env_http_headers),
        request_max_retries: None,
        stream_max_retries: None,
        stream_idle_timeout_ms: None,
        websocket_connect_timeout_ms: None,
        requires_openai_auth: false,
        supports_websockets: false,
    }
}

/// Return every built-in third-party provider preset.
pub fn third_party_provider_presets() -> Vec<ThirdPartyProviderPreset> {
    vec![
        ThirdPartyProviderPreset {
            id: ANTHROPIC_PROVIDER_ID,
            label: "Anthropic (Claude)",
            provider: anthropic_native_provider(
                "Anthropic",
                "https://api.anthropic.com",
                "ANTHROPIC_API_KEY",
                "Create a key at https://console.anthropic.com/settings/keys and export it as ANTHROPIC_API_KEY.",
            ),
            suggested_models: &[
                "claude-opus-4-1",
                "claude-sonnet-4-5",
                "claude-3-5-haiku-latest",
            ],
        },
        ThirdPartyProviderPreset {
            id: GEMINI_PROVIDER_ID,
            label: "Google Gemini",
            provider: chat_provider(
                "Gemini",
                "https://generativelanguage.googleapis.com/v1beta/openai",
                "GEMINI_API_KEY",
                "Create a key at https://aistudio.google.com/app/apikey and export it as GEMINI_API_KEY.",
            ),
            suggested_models: &["gemini-2.5-pro", "gemini-2.5-flash"],
        },
        ThirdPartyProviderPreset {
            id: QWEN_PROVIDER_ID,
            label: "Qwen (DashScope)",
            provider: chat_provider(
                "Qwen",
                "https://dashscope.aliyuncs.com/compatible-mode/v1",
                "DASHSCOPE_API_KEY",
                "Create a key in the Alibaba Cloud DashScope console and export it as DASHSCOPE_API_KEY.",
            ),
            suggested_models: &["qwen-max", "qwen-plus", "qwen3-coder-plus"],
        },
        ThirdPartyProviderPreset {
            id: OPENROUTER_PROVIDER_ID,
            label: "OpenRouter",
            provider: chat_provider(
                "OpenRouter",
                "https://openrouter.ai/api/v1",
                "OPENROUTER_API_KEY",
                "Create a key at https://openrouter.ai/keys and export it as OPENROUTER_API_KEY.",
            ),
            suggested_models: &[
                "anthropic/claude-sonnet-4.5",
                "google/gemini-2.5-pro",
                "deepseek/deepseek-chat",
            ],
        },
        ThirdPartyProviderPreset {
            id: DEEPSEEK_PROVIDER_ID,
            label: "DeepSeek",
            provider: chat_provider(
                "DeepSeek",
                "https://api.deepseek.com/v1",
                "DEEPSEEK_API_KEY",
                "Create a key at https://platform.deepseek.com/api_keys and export it as DEEPSEEK_API_KEY.",
            ),
            suggested_models: &["deepseek-chat", "deepseek-reasoner"],
        },
        ThirdPartyProviderPreset {
            id: MISTRAL_PROVIDER_ID,
            label: "Mistral",
            provider: chat_provider(
                "Mistral",
                "https://api.mistral.ai/v1",
                "MISTRAL_API_KEY",
                "Create a key at https://console.mistral.ai/api-keys and export it as MISTRAL_API_KEY.",
            ),
            suggested_models: &["mistral-large-latest", "codestral-latest"],
        },
        ThirdPartyProviderPreset {
            id: XAI_PROVIDER_ID,
            label: "xAI (Grok)",
            provider: chat_provider(
                "xAI",
                "https://api.x.ai/v1",
                "XAI_API_KEY",
                "Create a key at https://console.x.ai and export it as XAI_API_KEY.",
            ),
            suggested_models: &["grok-4", "grok-3", "grok-code-fast-1"],
        },
    ]
}

/// Look up a built-in third-party preset by its config id.
pub fn third_party_provider_preset(id: &str) -> Option<ThirdPartyProviderPreset> {
    third_party_provider_presets()
        .into_iter()
        .find(|preset| preset.id == id)
}

/// Build a fully-custom OpenAI-compatible provider from user-supplied values.
///
/// This is the escape hatch for any provider not covered by a preset. When
/// `env_key` is `None`, the provider is treated as keyless (useful for local
/// gateways that do not require authentication).
pub fn custom_openai_compatible_provider(
    name: &str,
    base_url: &str,
    env_key: Option<&str>,
    wire_api: WireApi,
) -> ModelProviderInfo {
    ModelProviderInfo {
        name: name.to_string(),
        base_url: Some(base_url.to_string()),
        env_key: env_key.map(str::to_string),
        env_key_instructions: None,
        experimental_bearer_token: None,
        auth: None,
        aws: None,
        wire_api,
        query_params: None,
        http_headers: None,
        env_http_headers: None,
        request_max_retries: None,
        stream_max_retries: None,
        stream_idle_timeout_ms: None,
        websocket_connect_timeout_ms: None,
        requires_openai_auth: false,
        supports_websockets: false,
    }
}

#[cfg(test)]
#[path = "third_party_tests.rs"]
mod tests;
