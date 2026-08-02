//! App-server-backed config update helpers for the TUI.
//!
//! This module centralizes the small typed update helpers the TUI uses
//! when a config mutation must be owned by the app server rather than written
//! to the local `config.toml` directly.

use codex_app_server_client::AppServerRequestHandle;
use codex_app_server_protocol::ClientRequest;
use codex_app_server_protocol::ConfigBatchWriteParams;
use codex_app_server_protocol::ConfigEdit;
use codex_app_server_protocol::ConfigReadParams;
use codex_app_server_protocol::ConfigReadResponse;
use codex_app_server_protocol::ConfigWriteResponse;
use codex_app_server_protocol::MergeStrategy;
use codex_app_server_protocol::RequestId;
use codex_app_server_protocol::SkillsConfigWriteParams;
use codex_app_server_protocol::SkillsConfigWriteResponse;
use codex_config::loader::project_trust_key;
use codex_features::FEATURES;
use codex_protocol::config_types::SERVICE_TIER_DEFAULT_REQUEST_VALUE;
use codex_protocol::config_types::TrustLevel;
use codex_utils_absolute_path::AbsolutePathBuf;
use color_eyre::eyre::Result;
use color_eyre::eyre::WrapErr;
use serde_json::Value as JsonValue;
use std::fmt::Display;
use std::path::Path;
use uuid::Uuid;

pub(crate) fn replace_config_value(key_path: impl Into<String>, value: JsonValue) -> ConfigEdit {
    ConfigEdit {
        key_path: key_path.into(),
        value,
        merge_strategy: MergeStrategy::Replace,
    }
}

pub(crate) fn clear_config_value(key_path: impl Into<String>) -> ConfigEdit {
    replace_config_value(key_path, JsonValue::Null)
}

pub(crate) fn app_scoped_key_path(app_id: &str, key_path: &str) -> String {
    let app_id = serde_json::Value::String(app_id.to_string()).to_string();
    format!("apps.{app_id}.{key_path}")
}

pub(crate) fn format_config_error(err: &impl Display) -> String {
    format!("{err:#}")
}

fn trusted_project_edit(project_path: &Path) -> ConfigEdit {
    let project_key = project_trust_key(project_path)
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    replace_config_value(
        format!("projects.\"{project_key}\".trust_level"),
        serde_json::json!(TrustLevel::Trusted.to_string()),
    )
}

pub(crate) fn build_model_selection_edits(
    model: &str,
    effort: Option<impl ToString>,
) -> Vec<ConfigEdit> {
    let effort_edit = effort.map_or_else(
        || clear_config_value("model_reasoning_effort"),
        |effort| {
            replace_config_value(
                "model_reasoning_effort",
                serde_json::json!(effort.to_string()),
            )
        },
    );
    vec![
        replace_config_value("model", serde_json::json!(model)),
        effort_edit,
    ]
}

pub(crate) fn build_service_tier_selection_edits(service_tier: Option<&str>) -> Vec<ConfigEdit> {
    let service_tier_edit = service_tier.map_or_else(
        || clear_config_value("service_tier"),
        |service_tier| {
            let config_value = if service_tier == SERVICE_TIER_DEFAULT_REQUEST_VALUE {
                SERVICE_TIER_DEFAULT_REQUEST_VALUE
            } else {
                match codex_protocol::config_types::ServiceTier::from_request_value(service_tier) {
                    Some(codex_protocol::config_types::ServiceTier::Fast) => "fast",
                    Some(codex_protocol::config_types::ServiceTier::Flex) => "flex",
                    None => service_tier,
                }
            };
            replace_config_value("service_tier", serde_json::json!(config_value))
        },
    );
    vec![service_tier_edit]
}

#[cfg(target_os = "windows")]
pub(crate) fn build_windows_sandbox_mode_edits(elevated_enabled: bool) -> Vec<ConfigEdit> {
    let feature_key_path = |feature: &str| format!("features.{feature}");
    vec![
        replace_config_value(
            "windows.sandbox",
            serde_json::json!(if elevated_enabled {
                "elevated"
            } else {
                "unelevated"
            }),
        ),
        clear_config_value(feature_key_path("experimental_windows_sandbox")),
        clear_config_value(feature_key_path("elevated_windows_sandbox")),
        clear_config_value(feature_key_path("enable_experimental_windows_sandbox")),
    ]
}

pub(crate) fn build_feature_enabled_edit(feature_key: &str, enabled: bool) -> ConfigEdit {
    let key_path = format!("features.{feature_key}");
    let is_default_false_feature = FEATURES
        .iter()
        .find(|spec| spec.key == feature_key)
        .is_some_and(|spec| !spec.default_enabled);
    if enabled || !is_default_false_feature {
        replace_config_value(key_path, serde_json::json!(enabled))
    } else {
        clear_config_value(key_path)
    }
}

pub(crate) fn build_memory_settings_edits(
    use_memories: bool,
    generate_memories: bool,
) -> Vec<ConfigEdit> {
    vec![
        replace_config_value("memories.use_memories", serde_json::json!(use_memories)),
        replace_config_value(
            "memories.generate_memories",
            serde_json::json!(generate_memories),
        ),
    ]
}

pub(crate) fn build_oss_provider_edit(provider: &str) -> ConfigEdit {
    replace_config_value("oss_provider", serde_json::json!(provider))
}

/// Build the dotted, quoted key path for a provider block:
/// `model_providers."<id>"`.
///
/// The id is quoted (and internal quotes/backslashes escaped) so ids that
/// contain dots or other punctuation still address a single table.
pub(crate) fn provider_key_path(id: &str) -> String {
    let escaped = id.replace('\\', "\\\\").replace('"', "\\\"");
    format!("model_providers.\"{escaped}\"")
}

/// Serialize a provider into a JSON object with all `null` fields removed.
///
/// The app-server config writer converts JSON to TOML and TOML has no null, so
/// unset `Option` fields must be omitted rather than serialized as `null`.
pub(crate) fn provider_to_json_object(
    provider: &codex_model_provider_info::ModelProviderInfo,
) -> JsonValue {
    let mut value = serde_json::to_value(provider).unwrap_or(JsonValue::Null);
    strip_nulls(&mut value);
    value
}

fn strip_nulls(value: &mut JsonValue) {
    if let JsonValue::Object(map) = value {
        map.retain(|_, v| !v.is_null());
        for v in map.values_mut() {
            strip_nulls(v);
        }
    }
}

/// Key path for a single provider's remembered model under the
/// `provider_models` table. The id is quoted (and internal quotes/backslashes
/// escaped) so ids that contain dots address a single key.
pub(crate) fn provider_model_key_path(id: &str) -> String {
    let escaped = id.replace('\\', "\\\\").replace('"', "\\\"");
    format!("provider_models.\"{escaped}\"")
}

/// Build an edit that remembers `model` as the model for provider `id` under
/// the `provider_models` table. Writing only this provider's key leaves every
/// other provider's remembered model untouched.
pub(crate) fn build_provider_model_memory_edit(id: &str, model: &str) -> ConfigEdit {
    replace_config_value(provider_model_key_path(id), serde_json::json!(model))
}

/// Key path for a single provider's model catalog under the
/// `provider_model_catalog` table. The id is quoted (and internal
/// quotes/backslashes escaped) so ids that contain dots address a single key.
pub(crate) fn provider_model_catalog_key_path(id: &str) -> String {
    let escaped = id.replace('\\', "\\\\").replace('"', "\\\"");
    format!("provider_model_catalog.\"{escaped}\"")
}

/// Build an edit that replaces the model catalog list for provider `id`.
///
/// The whole list is written at once (rather than appending) so the on-disk
/// state always mirrors the in-memory catalog after an add/remove. Writing only
/// this provider's key leaves every other provider's catalog untouched. Empty
/// `null` fields are stripped so the TOML writer does not emit them.
pub(crate) fn build_provider_model_catalog_edit(
    id: &str,
    entries: &[codex_model_provider_info::ProviderModelEntry],
) -> ConfigEdit {
    let mut value = serde_json::to_value(entries).unwrap_or(JsonValue::Null);
    if let JsonValue::Array(items) = &mut value {
        for item in items {
            strip_nulls(item);
        }
    }
    replace_config_value(provider_model_catalog_key_path(id), value)
}

/// Build edits that write (or replace) a provider block and, optionally, make
/// it the active provider. Persisting the whole block lets built-in provider
/// definitions and the model catalog stay untouched.
pub(crate) fn build_provider_upsert_edits(
    id: &str,
    provider: &codex_model_provider_info::ModelProviderInfo,
    set_active: bool,
) -> Vec<ConfigEdit> {
    let mut edits = vec![replace_config_value(
        provider_key_path(id),
        provider_to_json_object(provider),
    )];
    if set_active {
        edits.push(replace_config_value(
            "model_provider",
            serde_json::json!(id),
        ));
    }
    edits
}

/// Build edits that remove a provider block and, when it was the active
/// provider, clear the dangling `model_provider` selector and the `model`
/// selection.
///
/// The `model` key is not tied to a provider, so leaving it behind would carry
/// the removed provider's model id onto whatever provider becomes active next
/// (which then rejects it). Clearing it lets the fallback provider apply its
/// own default model.
pub(crate) fn build_provider_remove_edits(id: &str, was_active: bool) -> Vec<ConfigEdit> {
    let mut edits = vec![
        clear_config_value(provider_key_path(id)),
        // Forget this provider's remembered model so a later provider reusing
        // the same id starts fresh.
        clear_config_value(provider_model_key_path(id)),
        // Drop this provider's saved model catalog too.
        clear_config_value(provider_model_catalog_key_path(id)),
    ];
    if was_active {
        edits.push(clear_config_value("model_provider"));
        edits.push(clear_config_value("model"));
    }
    edits
}

pub(crate) async fn write_config_batch(
    request_handle: AppServerRequestHandle,
    edits: Vec<ConfigEdit>,
) -> Result<ConfigWriteResponse> {
    let request_id = RequestId::String(format!("tui-config-write-{}", Uuid::new_v4()));
    request_handle
        .request_typed(ClientRequest::ConfigBatchWrite {
            request_id,
            params: ConfigBatchWriteParams {
                edits,
                file_path: None,
                expected_version: None,
                reload_user_config: true,
            },
        })
        .await
        .wrap_err("config/batchWrite failed in TUI")
}

pub(crate) async fn write_trusted_project(
    request_handle: AppServerRequestHandle,
    project_path: &Path,
) -> Result<ConfigWriteResponse> {
    write_config_batch(request_handle, vec![trusted_project_edit(project_path)]).await
}

pub(crate) async fn read_effective_config(
    request_handle: AppServerRequestHandle,
    cwd: String,
) -> Result<ConfigReadResponse> {
    let request_id = RequestId::String(format!("tui-config-read-{}", Uuid::new_v4()));
    request_handle
        .request_typed(ClientRequest::ConfigRead {
            request_id,
            params: ConfigReadParams {
                include_layers: false,
                cwd: Some(cwd),
            },
        })
        .await
        .wrap_err("config/read failed in TUI")
}

pub(crate) async fn write_skill_enabled(
    request_handle: AppServerRequestHandle,
    path: AbsolutePathBuf,
    enabled: bool,
) -> Result<()> {
    let request_id = RequestId::String(format!("tui-skill-config-write-{}", Uuid::new_v4()));
    let _: SkillsConfigWriteResponse = request_handle
        .request_typed(ClientRequest::SkillsConfigWrite {
            request_id,
            params: SkillsConfigWriteParams {
                path: Some(path),
                name: None,
                enabled,
            },
        })
        .await
        .wrap_err("skills/config/write failed in TUI")?;
    Ok(())
}

#[cfg(test)]
#[path = "config_update_tests.rs"]
mod tests;
