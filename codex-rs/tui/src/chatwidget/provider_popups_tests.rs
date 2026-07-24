use super::apply_inline_api_key;
use super::is_built_in_provider;
use super::validate_custom_provider_id;
use codex_model_provider_info::third_party::third_party_provider_preset;
use pretty_assertions::assert_eq;

#[test]
fn built_in_ids_are_recognized() {
    for id in ["openai", "amazon-bedrock", "ollama", "lmstudio"] {
        assert!(is_built_in_provider(id), "{id} should be built-in");
    }
}

#[test]
fn non_built_in_ids_are_editable() {
    for id in ["anthropic", "gemini", "my-gateway"] {
        assert!(!is_built_in_provider(id), "{id} should not be built-in");
    }
}

#[test]
fn validate_custom_provider_id_accepts_fresh_id() {
    let existing = vec!["anthropic".to_string()];
    assert_eq!(validate_custom_provider_id("my-gateway", &existing), Ok(()));
}

#[test]
fn validate_custom_provider_id_rejects_empty() {
    assert_eq!(
        validate_custom_provider_id("", &[]),
        Err("Provider id cannot be empty.".to_string())
    );
}

#[test]
fn validate_custom_provider_id_rejects_whitespace() {
    assert_eq!(
        validate_custom_provider_id("my gateway", &[]),
        Err("Provider id cannot contain spaces.".to_string())
    );
}

#[test]
fn validate_custom_provider_id_rejects_built_in() {
    let err = validate_custom_provider_id("openai", &[]).unwrap_err();
    assert!(err.contains("built-in"), "unexpected message: {err}");
    assert!(
        err.contains("openai-custom"),
        "should suggest an alt id: {err}"
    );
}

#[test]
fn validate_custom_provider_id_rejects_duplicate() {
    let existing = vec!["anthropic".to_string()];
    assert_eq!(
        validate_custom_provider_id("anthropic", &existing),
        Err("Provider `anthropic` already exists.".to_string())
    );
}

#[test]
fn inline_api_key_replaces_env_var_auth() {
    let mut provider = third_party_provider_preset("anthropic")
        .expect("anthropic preset")
        .provider;
    assert_eq!(provider.env_key.as_deref(), Some("ANTHROPIC_API_KEY"));

    apply_inline_api_key(&mut provider, "  sk-test-123  ");

    assert_eq!(
        provider.experimental_bearer_token.as_deref(),
        Some("sk-test-123")
    );
    assert_eq!(provider.env_key, None);
    assert_eq!(provider.env_key_instructions, None);
}

#[test]
fn blank_api_key_keeps_env_var_auth() {
    let mut provider = third_party_provider_preset("anthropic")
        .expect("anthropic preset")
        .provider;

    apply_inline_api_key(&mut provider, "   ");

    assert_eq!(provider.experimental_bearer_token, None);
    assert_eq!(provider.env_key.as_deref(), Some("ANTHROPIC_API_KEY"));
}
