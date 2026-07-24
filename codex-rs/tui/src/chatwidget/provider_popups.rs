//! Model-provider management popups for `ChatWidget`.
//!
//! These surfaces let a user switch, add, edit, and remove model providers
//! (and their base URLs) from `/model` instead of hand-editing `config.toml`.
//! They are intentionally provider-only: model selection stays owned by the
//! model catalog, so nothing here creates or overrides models.

use super::*;
use codex_model_provider_info::AMAZON_BEDROCK_PROVIDER_ID;
use codex_model_provider_info::LMSTUDIO_OSS_PROVIDER_ID;
use codex_model_provider_info::ModelProviderInfo;
use codex_model_provider_info::OLLAMA_OSS_PROVIDER_ID;
use codex_model_provider_info::OPENAI_PROVIDER_ID;
use codex_model_provider_info::WireApi;
use codex_model_provider_info::third_party::custom_openai_compatible_provider;
use codex_model_provider_info::third_party::third_party_provider_presets;

/// Ids of built-in providers that cannot be removed or overwritten. They can
/// still be selected as the active provider.
const BUILT_IN_PROVIDER_IDS: [&str; 4] = [
    OPENAI_PROVIDER_ID,
    AMAZON_BEDROCK_PROVIDER_ID,
    OLLAMA_OSS_PROVIDER_ID,
    LMSTUDIO_OSS_PROVIDER_ID,
];

fn is_built_in_provider(id: &str) -> bool {
    BUILT_IN_PROVIDER_IDS.contains(&id)
}

impl ChatWidget {
    /// Open the provider manager: switch the active provider, add one from a
    /// preset, or edit/remove a user-defined provider.
    pub(crate) fn open_provider_manager_popup(&mut self) {
        if !self.is_session_configured() {
            self.add_info_message(
                "Provider management is disabled until startup completes.".to_string(),
                /*hint*/ None,
            );
            return;
        }

        let active_id = self.config.model_provider_id.clone();
        let mut providers: Vec<(String, ModelProviderInfo)> = self
            .config
            .model_providers
            .iter()
            .map(|(id, provider)| (id.clone(), provider.clone()))
            .collect();
        providers.sort_by(|(a, _), (b, _)| a.cmp(b));

        let mut items: Vec<SelectionItem> = Vec::new();
        for (id, provider) in &providers {
            let id_for_action = id.clone();
            let is_active = id == &active_id;
            let built_in = is_built_in_provider(id);
            let label = provider_label(id, provider);
            let description = provider_description(provider, built_in);

            let actions: Vec<SelectionAction> = vec![Box::new(move |tx| {
                tx.send(AppEvent::OpenProviderActions {
                    id: id_for_action.clone(),
                });
            })];

            items.push(SelectionItem {
                name: label,
                description: Some(description),
                is_current: is_active,
                actions,
                dismiss_on_select: false,
                ..Default::default()
            });
        }

        items.push(SelectionItem {
            name: "Add provider…".to_string(),
            description: Some(
                "Add Claude, Gemini, Qwen, or another OpenAI-compatible API".to_string(),
            ),
            actions: vec![Box::new(|tx| {
                tx.send(AppEvent::OpenProviderPresetPicker);
            })],
            dismiss_on_select: false,
            ..Default::default()
        });

        let mut header = ColumnRenderable::new();
        header.push(Line::from("Model Providers".bold()));
        header.push(Line::from(
            "Switch the active provider or add a third-party API.".dim(),
        ));
        header.push(Line::from(format!("Active: {active_id}").cyan()));

        self.bottom_pane.show_selection_view(SelectionViewParams {
            footer_hint: Some(standard_popup_hint_line()),
            items,
            header: Box::new(header),
            ..Default::default()
        });
    }

    /// Open the per-provider action menu (switch / edit base URL / remove).
    pub(crate) fn open_provider_actions_popup(&mut self, id: String) {
        let Some(provider) = self.config.model_providers.get(&id).cloned() else {
            self.add_error_message(format!("Provider `{id}` is no longer available."));
            return;
        };
        let built_in = is_built_in_provider(&id);
        let is_active = self.config.model_provider_id == id;

        let mut items: Vec<SelectionItem> = Vec::new();

        if !is_active {
            let id_for_action = id.clone();
            items.push(SelectionItem {
                name: "Switch to this provider".to_string(),
                description: Some("Use this provider for new turns".to_string()),
                actions: vec![Box::new(move |tx| {
                    tx.send(AppEvent::SetActiveProvider {
                        id: id_for_action.clone(),
                    });
                })],
                dismiss_on_select: true,
                ..Default::default()
            });
        }

        // These edit actions are only offered for user-defined providers so the
        // built-in defaults stay intact.
        if !built_in {
            // Let the user set/replace the API key from the UI so they never
            // have to export an environment variable in a shell.
            let provider_for_action = provider.clone();
            let id_for_action = id.clone();
            let key_status = if provider.experimental_bearer_token.is_some() {
                "API key set (stored in config)".to_string()
            } else if let Some(env_key) = provider.env_key.as_deref() {
                format!("Not set; currently uses ${env_key}")
            } else {
                "Not set".to_string()
            };
            items.push(SelectionItem {
                name: "Set API key".to_string(),
                description: Some(key_status),
                actions: vec![Box::new(move |tx| {
                    tx.send(AppEvent::SetProviderApiKey {
                        id: id_for_action.clone(),
                        provider: Box::new(provider_for_action.clone()),
                    });
                })],
                dismiss_on_select: true,
                ..Default::default()
            });

            let id_for_action = id.clone();
            let current_base_url = provider.base_url.clone();
            items.push(SelectionItem {
                name: "Edit base URL".to_string(),
                description: current_base_url.or_else(|| Some("(not set)".to_string())),
                actions: vec![Box::new(move |tx| {
                    tx.send(AppEvent::EditProviderBaseUrl {
                        id: id_for_action.clone(),
                    });
                })],
                dismiss_on_select: true,
                ..Default::default()
            });

            let id_for_action = id.clone();
            items.push(SelectionItem {
                name: "Remove provider".to_string(),
                description: Some("Delete this provider from config".to_string()),
                actions: vec![Box::new(move |tx| {
                    tx.send(AppEvent::RemoveProvider {
                        id: id_for_action.clone(),
                    });
                })],
                dismiss_on_select: true,
                ..Default::default()
            });
        }

        if items.is_empty() {
            self.add_info_message(
                format!("`{id}` is a built-in provider and is already active."),
                /*hint*/ None,
            );
            return;
        }

        let mut header = ColumnRenderable::new();
        header.push(Line::from(provider_label(&id, &provider).bold()));
        if built_in {
            header.push(Line::from("Built-in provider".dim()));
        }
        self.bottom_pane.show_selection_view(SelectionViewParams {
            footer_hint: Some(standard_popup_hint_line()),
            items,
            header: Box::new(header),
            ..Default::default()
        });
    }

    /// Open the preset picker used to add a new third-party provider.
    pub(crate) fn open_provider_preset_picker(&mut self) {
        let mut items: Vec<SelectionItem> = Vec::new();
        for preset in third_party_provider_presets() {
            let id = preset.id.to_string();
            let provider = preset.provider.clone();
            let already_configured = self.config.model_providers.contains_key(preset.id);
            let suggested = preset.suggested_models.join(", ");
            let mut description = format!("models: {suggested}");
            if already_configured {
                description.push_str(" (already configured)");
            }
            items.push(SelectionItem {
                name: preset.label.to_string(),
                description: Some(description),
                actions: vec![Box::new(move |tx| {
                    tx.send(AppEvent::ConfigureProviderConnection {
                        id: id.clone(),
                        provider: Box::new(provider.clone()),
                    });
                })],
                dismiss_on_select: true,
                ..Default::default()
            });
        }

        // Escape hatch: a fully custom OpenAI-compatible endpoint.
        items.push(SelectionItem {
            name: "Custom OpenAI-compatible…".to_string(),
            description: Some("Enter a base URL for any OpenAI-compatible API".to_string()),
            actions: vec![Box::new(|tx| {
                tx.send(AppEvent::AddCustomProvider);
            })],
            dismiss_on_select: true,
            ..Default::default()
        });

        let mut header = ColumnRenderable::new();
        header.push(Line::from("Add a Model Provider".bold()));
        header.push(Line::from(
            "Pick a provider, then enter its base URL and API key.".dim(),
        ));
        self.bottom_pane.show_selection_view(SelectionViewParams {
            footer_hint: Some(standard_popup_hint_line()),
            items,
            header: Box::new(header),
            ..Default::default()
        });
    }

    /// Prompt for a base URL to edit an existing user-defined provider.
    pub(crate) fn edit_provider_base_url_prompt(&mut self, id: String) {
        let Some(provider) = self.config.model_providers.get(&id).cloned() else {
            self.add_error_message(format!("Provider `{id}` is no longer available."));
            return;
        };
        let tx = self.app_event_tx.clone();
        let initial = provider.base_url.clone().unwrap_or_default();
        let id_for_cb = id.clone();
        let view = CustomPromptView::new(
            format!("Base URL for {id}"),
            "Type a base URL and press Enter".to_string(),
            initial,
            /*context_label*/ None,
            Box::new(move |base_url: String| {
                let trimmed = base_url.trim();
                if trimmed.is_empty() {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_error_event("Base URL cannot be empty.".to_string()),
                    )));
                    return;
                }
                let mut updated = provider.clone();
                updated.base_url = Some(trimmed.to_string());
                tx.send(AppEvent::PersistProviderSelection {
                    id: id_for_cb.clone(),
                    provider: Box::new(updated),
                    set_active: false,
                });
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }

    /// Prompt for the id of a fully custom OpenAI-compatible provider.
    ///
    /// After the id is chosen, the shared connection flow prompts for the base
    /// URL and API key. The provider name mirrors the id and the wire protocol
    /// defaults to the OpenAI-compatible Chat API, which is what virtually
    /// every third-party gateway speaks.
    pub(crate) fn add_custom_provider_prompt(&mut self) {
        let tx = self.app_event_tx.clone();
        // Capture the full provider map so an id that already exists can be
        // re-configured (edit its base URL / key) instead of being rejected.
        let existing: HashMap<String, ModelProviderInfo> = self.config.model_providers.clone();
        let view = CustomPromptView::new(
            "New provider id".to_string(),
            "e.g. my-gateway (lowercase, no spaces)".to_string(),
            /*initial_text*/ String::new(),
            /*context_label*/ None,
            Box::new(move |raw_id: String| {
                let id = raw_id.trim().to_string();
                if let Err(message) = validate_custom_provider_id(&id, &existing) {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_error_event(message),
                    )));
                    return;
                }
                // Re-use the existing definition when the id is already
                // configured so we edit it in place (pre-filling its base URL)
                // rather than starting from a blank provider.
                let provider = existing.get(&id).cloned().unwrap_or_else(|| {
                    custom_openai_compatible_provider(
                        &id,
                        /*base_url*/ "",
                        /*env_key*/ None,
                        WireApi::Chat,
                    )
                });
                tx.send(AppEvent::ConfigureProviderConnection {
                    id,
                    provider: Box::new(provider),
                });
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }

    /// First shared step for adding/configuring a provider: confirm or edit the
    /// base URL, pre-filled with the preset (or custom) value.
    pub(crate) fn configure_provider_connection_prompt(
        &mut self,
        id: String,
        provider: ModelProviderInfo,
    ) {
        let tx = self.app_event_tx.clone();
        let initial = provider.base_url.clone().unwrap_or_default();
        let view = CustomPromptView::new(
            format!("Base URL for {id}"),
            "e.g. https://api.example.com/v1".to_string(),
            initial,
            /*context_label*/ None,
            Box::new(move |base_url: String| {
                let trimmed = base_url.trim();
                if trimmed.is_empty() {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_error_event("Base URL cannot be empty.".to_string()),
                    )));
                    return;
                }
                let mut updated = provider.clone();
                updated.base_url = Some(trimmed.to_string());
                tx.send(AppEvent::SetProviderApiKey {
                    id: id.clone(),
                    provider: Box::new(updated),
                });
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }

    /// Second shared step: capture the API key and persist the provider.
    ///
    /// The key is stored inline on the provider (as a bearer token) so it works
    /// without setting an environment variable. Submitting a blank key keeps
    /// environment-variable auth via the preset's `env_key`, if any.
    ///
    /// Security note: an inline key is written to `config.toml` in plaintext.
    /// For a preset, leaving this blank and exporting the shown env var keeps
    /// the secret out of the config file.
    pub(crate) fn set_provider_api_key_prompt(&mut self, id: String, provider: ModelProviderInfo) {
        let tx = self.app_event_tx.clone();
        let placeholder = match provider.env_key.as_deref() {
            Some(env_key) => {
                format!("Paste API key, or leave blank to use ${env_key}")
            }
            None => "Paste API key and press Enter".to_string(),
        };
        let view = CustomPromptView::new(
            format!("API key for {id}"),
            placeholder,
            /*initial_text*/ String::new(),
            /*context_label*/ None,
            Box::new(move |api_key: String| {
                let mut updated = provider.clone();
                apply_inline_api_key(&mut updated, &api_key);
                tx.send(AppEvent::PersistProviderSelection {
                    id: id.clone(),
                    provider: Box::new(updated),
                    set_active: true,
                });
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }
}

/// Apply a user-entered API key to a provider definition.
///
/// A non-empty key is stored inline as a bearer token, which takes precedence
/// over `env_key`; the env-var fields are cleared so the persisted config does
/// not carry a conflicting auth source. A blank key leaves the provider's
/// environment-variable auth untouched.
fn apply_inline_api_key(provider: &mut ModelProviderInfo, api_key: &str) {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return;
    }
    provider.experimental_bearer_token = Some(trimmed.to_string());
    provider.env_key = None;
    provider.env_key_instructions = None;
}

fn provider_label(id: &str, provider: &ModelProviderInfo) -> String {
    if provider.name.trim().is_empty() {
        id.to_string()
    } else {
        format!("{} ({id})", provider.name)
    }
}

fn provider_description(provider: &ModelProviderInfo, built_in: bool) -> String {
    let base = provider.base_url.as_deref().unwrap_or("(default base URL)");
    if built_in {
        format!("Built-in · {base}")
    } else {
        format!("{} · {base}", provider.wire_api)
    }
}

/// Validate a user-entered custom provider id.
///
/// Rejects empty ids, ids with whitespace, and built-in/reserved ids. An id
/// that matches an already-configured *user-defined* provider is allowed: the
/// caller re-configures that provider in place rather than clobbering it
/// silently or forcing the user to pick a new id just to fix a URL or key.
pub(super) fn validate_custom_provider_id(
    id: &str,
    existing: &HashMap<String, ModelProviderInfo>,
) -> Result<(), String> {
    let _ = existing;
    if id.is_empty() {
        return Err("Provider id cannot be empty.".to_string());
    }
    if id.contains(char::is_whitespace) {
        return Err("Provider id cannot contain spaces.".to_string());
    }
    if is_built_in_provider(id) {
        return Err(format!(
            "`{id}` is a built-in provider id. Choose a different id (for example, `{id}-custom`)."
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "provider_popups_tests.rs"]
mod tests;
