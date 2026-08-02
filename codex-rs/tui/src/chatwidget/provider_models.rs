//! Per-provider model helpers.
//!
//! Model selection for third-party providers is handled as part of
//! switching/adding a provider (see `provider_popups.rs`): each provider
//! carries its own model, remembered in the `provider_models` config table.
//! `/model` itself routes third-party providers to the provider manager rather
//! than showing a separate model picker.

use codex_model_provider_info::third_party::third_party_provider_preset;

/// The default model to suggest when a provider becomes active and has no
/// remembered model yet.
///
/// Returns the provider preset's first suggested model. Fully custom providers
/// (no preset) have no known model list, so this returns `None` and the caller
/// must prompt the user for a model id instead.
pub(crate) fn default_model_for_provider(provider_id: &str) -> Option<String> {
    third_party_provider_preset(provider_id)
        .and_then(|preset| preset.suggested_models.first())
        .map(|model| (*model).to_string())
}

#[cfg(test)]
#[path = "provider_models_tests.rs"]
mod tests;
