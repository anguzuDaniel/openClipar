use super::default_model_for_provider;
use codex_model_provider_info::third_party::QWEN_PROVIDER_ID;
use codex_model_provider_info::third_party::third_party_provider_preset;
use pretty_assertions::assert_eq;

#[test]
fn default_model_for_provider_returns_first_suggested() {
    // Qwen's first suggested model is the default when switching to it.
    assert_eq!(
        default_model_for_provider(QWEN_PROVIDER_ID),
        Some("qwen-max".to_string())
    );
}

#[test]
fn default_model_for_provider_none_for_custom_provider() {
    // A fully custom provider has no preset, so there is no default model.
    assert_eq!(default_model_for_provider("my-gateway"), None);
}

#[test]
fn qwen_preset_exposes_suggested_models() {
    let preset =
        third_party_provider_preset(QWEN_PROVIDER_ID).expect("qwen preset should be defined");
    assert_eq!(
        preset.suggested_models,
        &["qwen-max", "qwen-plus", "qwen3-coder-plus"]
    );
}
