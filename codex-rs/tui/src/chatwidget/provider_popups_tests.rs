use super::apply_inline_api_key;
use super::is_built_in_provider;
use super::validate_custom_provider_id;
use super::validate_provider_model_id;
use codex_model_provider_info::ModelProviderInfo;
use codex_model_provider_info::WireApi;
use codex_model_provider_info::third_party::custom_openai_compatible_provider;
use codex_model_provider_info::third_party::third_party_provider_preset;
use pretty_assertions::assert_eq;
use std::collections::HashMap;

fn providers_with(ids: &[&str]) -> HashMap<String, ModelProviderInfo> {
    ids.iter()
        .map(|id| {
            (
                (*id).to_string(),
                custom_openai_compatible_provider(id, "", None, WireApi::Chat),
            )
        })
        .collect()
}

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
    let existing = providers_with(&["anthropic"]);
    assert_eq!(validate_custom_provider_id("my-gateway", &existing), Ok(()));
}

#[test]
fn validate_custom_provider_id_rejects_empty() {
    assert_eq!(
        validate_custom_provider_id("", &HashMap::new()),
        Err("Provider id cannot be empty.".to_string())
    );
}

#[test]
fn validate_custom_provider_id_rejects_whitespace() {
    assert_eq!(
        validate_custom_provider_id("my gateway", &HashMap::new()),
        Err("Provider id cannot contain spaces.".to_string())
    );
}

#[test]
fn validate_custom_provider_id_rejects_built_in() {
    let err = validate_custom_provider_id("openai", &HashMap::new()).unwrap_err();
    assert!(err.contains("built-in"), "unexpected message: {err}");
    assert!(
        err.contains("openai-custom"),
        "should suggest an alt id: {err}"
    );
}

#[test]
fn validate_custom_provider_id_allows_existing_custom_id_for_reconfigure() {
    // Re-entering an already-configured custom id is allowed so the user can
    // edit its base URL / key in place instead of being blocked.
    let existing = providers_with(&["k40"]);
    assert_eq!(validate_custom_provider_id("k40", &existing), Ok(()));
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
fn validate_provider_model_id_accepts_real_model() {
    assert_eq!(validate_provider_model_id("gpt-4o"), Ok(()));
    assert_eq!(validate_provider_model_id("claude-sonnet-4-5"), Ok(()));
}

#[test]
fn validate_provider_model_id_rejects_empty() {
    assert_eq!(
        validate_provider_model_id(""),
        Err("Model id cannot be empty.".to_string())
    );
}

#[test]
fn validate_provider_model_id_rejects_url() {
    let err = validate_provider_model_id("https://agentrouter.org/v1/").unwrap_err();
    assert!(err.contains("URL"), "unexpected message: {err}");
}

#[test]
fn validate_provider_model_id_rejects_pasted_api_key() {
    let err = validate_provider_model_id("sk-NzQEaGxFODq80FED0JKBx7ycd2voAOFyLfRz1kvmslGEW3Oe")
        .unwrap_err();
    assert!(err.contains("API key"), "unexpected message: {err}");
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
