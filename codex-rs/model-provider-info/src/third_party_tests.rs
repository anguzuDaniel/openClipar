use super::*;
use crate::WireApi;
use pretty_assertions::assert_eq;
use std::collections::HashSet;

#[test]
fn presets_have_unique_ids() {
    let presets = third_party_provider_presets();
    let mut ids = HashSet::new();
    for preset in &presets {
        assert!(ids.insert(preset.id), "duplicate preset id: {}", preset.id);
    }
    assert_eq!(ids.len(), presets.len());
}

#[test]
fn every_preset_targets_a_supported_transport() {
    for preset in third_party_provider_presets() {
        // Presets speak either the OpenAI-compatible Chat API or the native
        // Anthropic Messages API. The Responses API is reserved for OpenAI.
        assert!(
            matches!(preset.provider.wire_api, WireApi::Chat | WireApi::Anthropic),
            "preset {} should speak Chat or Anthropic, got {:?}",
            preset.id,
            preset.provider.wire_api
        );
        assert!(
            preset.provider.base_url.is_some(),
            "preset {} must define a base_url",
            preset.id
        );
        // Every preset must read its API key from an env var, either directly
        // (`env_key` -> Bearer) or mapped to a header (`env_http_headers`, used
        // by the Anthropic `x-api-key` scheme).
        assert!(
            preset.provider.env_key.is_some() || preset.provider.env_http_headers.is_some(),
            "preset {} must read its API key from an env var",
            preset.id
        );
        // Presets must never require OpenAI auth, otherwise Codex would try to
        // route them through the ChatGPT login flow.
        assert!(!preset.provider.requires_openai_auth);
        // No inline secrets should ever be baked into a preset.
        assert!(preset.provider.experimental_bearer_token.is_none());
        assert!(preset.provider.auth.is_none());
    }
}

#[test]
fn presets_never_collide_with_reserved_openai_id() {
    // The built-in `openai` provider id must not be shadowed by a preset.
    for preset in third_party_provider_presets() {
        assert_ne!(preset.id, crate::OPENAI_PROVIDER_ID);
        assert_ne!(preset.id, crate::AMAZON_BEDROCK_PROVIDER_ID);
        assert_ne!(preset.id, crate::OLLAMA_OSS_PROVIDER_ID);
        assert_ne!(preset.id, crate::LMSTUDIO_OSS_PROVIDER_ID);
    }
}

#[test]
fn lookup_by_id_returns_matching_preset() {
    let preset =
        third_party_provider_preset(ANTHROPIC_PROVIDER_ID).expect("anthropic preset should exist");
    assert_eq!(preset.id, ANTHROPIC_PROVIDER_ID);
    assert_eq!(preset.provider.name, "Anthropic");
    assert_eq!(preset.provider.wire_api, WireApi::Anthropic);
    assert_eq!(
        preset.provider.base_url.as_deref(),
        Some("https://api.anthropic.com")
    );
    // Anthropic auth maps the env var to the `x-api-key` header rather than a
    // Bearer token, so `env_key` is unset and the mapping lives in
    // `env_http_headers`.
    assert_eq!(preset.provider.env_key, None);
    assert_eq!(
        preset
            .provider
            .env_http_headers
            .as_ref()
            .and_then(|headers| headers.get("x-api-key"))
            .map(String::as_str),
        Some("ANTHROPIC_API_KEY")
    );
}

#[test]
fn lookup_unknown_id_returns_none() {
    assert!(third_party_provider_preset("does-not-exist").is_none());
}

#[test]
fn gemini_preset_uses_openai_compat_path() {
    let preset =
        third_party_provider_preset(GEMINI_PROVIDER_ID).expect("gemini preset should exist");
    assert_eq!(
        preset.provider.base_url.as_deref(),
        Some("https://generativelanguage.googleapis.com/v1beta/openai")
    );
    assert_eq!(preset.provider.env_key.as_deref(), Some("GEMINI_API_KEY"));
}

#[test]
fn custom_provider_can_be_keyless() {
    let provider = custom_openai_compatible_provider(
        "Local Gateway",
        "http://localhost:8080/v1",
        None,
        WireApi::Chat,
    );
    assert_eq!(provider.name, "Local Gateway");
    assert_eq!(
        provider.base_url.as_deref(),
        Some("http://localhost:8080/v1")
    );
    assert_eq!(provider.env_key, None);
    assert_eq!(provider.wire_api, WireApi::Chat);
    assert!(!provider.requires_openai_auth);
}

#[test]
fn custom_provider_records_env_key_and_wire_api() {
    let provider = custom_openai_compatible_provider(
        "My Provider",
        "https://api.example.com/v1",
        Some("MY_PROVIDER_KEY"),
        WireApi::Responses,
    );
    assert_eq!(provider.env_key.as_deref(), Some("MY_PROVIDER_KEY"));
    assert_eq!(provider.wire_api, WireApi::Responses);
}

#[test]
fn presets_pass_provider_validation() {
    for preset in third_party_provider_presets() {
        preset
            .provider
            .validate()
            .unwrap_or_else(|err| panic!("preset {} failed validation: {err}", preset.id));
    }
}

#[test]
fn presets_carry_suggested_models_without_touching_catalog() {
    // Suggested models are advisory only; assert they exist and are non-empty
    // so the UI can present starting points, but they are never persisted as
    // catalog entries.
    for preset in third_party_provider_presets() {
        assert!(
            !preset.suggested_models.is_empty(),
            "preset {} should suggest at least one model",
            preset.id
        );
    }
}
