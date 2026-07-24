use super::provider_display_label;
use codex_model_provider_info::third_party::QWEN_PROVIDER_ID;
use codex_model_provider_info::third_party::third_party_provider_preset;
use pretty_assertions::assert_eq;

#[test]
fn provider_display_label_prefers_name() {
    assert_eq!(provider_display_label("qwen", "Qwen"), "Qwen".to_string());
}

#[test]
fn provider_display_label_falls_back_to_id_when_name_blank() {
    assert_eq!(
        provider_display_label("my-gateway", "   "),
        "my-gateway".to_string()
    );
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
