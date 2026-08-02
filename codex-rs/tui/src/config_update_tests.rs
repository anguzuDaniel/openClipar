use super::*;
use color_eyre::eyre::WrapErr;
use pretty_assertions::assert_eq;
use std::path::Path;

#[test]
fn app_scoped_key_path_quotes_dotted_app_ids() {
    assert_eq!(
        app_scoped_key_path("plugin.linear", "enabled"),
        "apps.\"plugin.linear\".enabled"
    );
}

#[test]
fn trusted_project_edit_targets_project_trust_level() {
    assert_eq!(
        trusted_project_edit(Path::new("/workspace/team.project")),
        ConfigEdit {
            key_path: "projects.\"/workspace/team.project\".trust_level".to_string(),
            value: serde_json::json!("trusted"),
            merge_strategy: MergeStrategy::Replace,
        }
    );
}

#[test]
fn format_config_error_preserves_server_validation_message() {
    let err = Err::<(), _>(color_eyre::eyre::eyre!(
        "config/batchWrite failed: Invalid configuration: features.fast_mode=true violates \
         managed requirements; allowed set [fast_mode=false]"
    ))
    .wrap_err("config/batchWrite failed in TUI")
    .unwrap_err();

    assert_eq!(
        format_config_error(&err),
        "config/batchWrite failed in TUI: config/batchWrite failed: Invalid configuration: \
         features.fast_mode=true violates managed requirements; allowed set [fast_mode=false]"
    );
}

fn sample_provider() -> codex_model_provider_info::ModelProviderInfo {
    codex_model_provider_info::third_party::third_party_provider_preset("anthropic")
        .expect("anthropic preset should exist")
        .provider
}

#[test]
fn provider_key_path_quotes_id() {
    assert_eq!(
        provider_key_path("anthropic"),
        "model_providers.\"anthropic\""
    );
}

#[test]
fn provider_key_path_escapes_quotes_and_backslashes() {
    assert_eq!(
        provider_key_path("weird\"id\\x"),
        "model_providers.\"weird\\\"id\\\\x\""
    );
}

#[test]
fn provider_to_json_object_strips_null_fields() {
    let json = provider_to_json_object(&sample_provider());
    let object = json
        .as_object()
        .expect("provider should serialize to object");
    // Present fields are retained.
    assert_eq!(
        object.get("name").and_then(|v| v.as_str()),
        Some("Anthropic")
    );
    assert_eq!(
        object.get("base_url").and_then(|v| v.as_str()),
        Some("https://api.anthropic.com/v1")
    );
    assert_eq!(
        object.get("env_key").and_then(|v| v.as_str()),
        Some("ANTHROPIC_API_KEY")
    );
    assert_eq!(
        object.get("wire_api").and_then(|v| v.as_str()),
        Some("chat")
    );
    // Unset Option fields must be omitted (TOML has no null).
    assert!(!object.contains_key("auth"));
    assert!(!object.contains_key("aws"));
    assert!(!object.contains_key("query_params"));
    assert!(!object.contains_key("experimental_bearer_token"));
    for (_, v) in object {
        assert!(!v.is_null(), "no field should serialize to null");
    }
}

#[test]
fn build_provider_upsert_edits_writes_block_and_active_selector() {
    let edits =
        build_provider_upsert_edits("anthropic", &sample_provider(), /*set_active*/ true);
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].key_path, "model_providers.\"anthropic\"");
    assert_eq!(edits[0].merge_strategy, MergeStrategy::Replace);
    assert!(edits[0].value.is_object());
    assert_eq!(
        edits[1],
        ConfigEdit {
            key_path: "model_provider".to_string(),
            value: serde_json::json!("anthropic"),
            merge_strategy: MergeStrategy::Replace,
        }
    );
}

#[test]
fn build_provider_upsert_edits_without_active_only_writes_block() {
    let edits =
        build_provider_upsert_edits("anthropic", &sample_provider(), /*set_active*/ false);
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].key_path, "model_providers.\"anthropic\"");
}

#[test]
fn build_provider_remove_edits_clears_block_and_active_selector() {
    let edits = build_provider_remove_edits("anthropic", /*was_active*/ true);
    assert_eq!(
        edits,
        vec![
            clear_config_value("model_providers.\"anthropic\""),
            clear_config_value("provider_models.\"anthropic\""),
            clear_config_value("model_provider"),
            clear_config_value("model"),
        ]
    );
}

#[test]
fn build_provider_remove_edits_keeps_selector_when_not_active() {
    let edits = build_provider_remove_edits("anthropic", /*was_active*/ false);
    assert_eq!(
        edits,
        vec![
            clear_config_value("model_providers.\"anthropic\""),
            clear_config_value("provider_models.\"anthropic\""),
        ]
    );
}

#[test]
fn build_provider_model_memory_edit_targets_provider_models_table() {
    assert_eq!(
        build_provider_model_memory_edit("anthropic", "claude-sonnet-4-5"),
        replace_config_value(
            "provider_models.\"anthropic\"",
            serde_json::json!("claude-sonnet-4-5")
        )
    );
}

#[test]
fn provider_model_key_path_quotes_id() {
    assert_eq!(
        provider_model_key_path("my-gateway"),
        "provider_models.\"my-gateway\"".to_string()
    );
}
