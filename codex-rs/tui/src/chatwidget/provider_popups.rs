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
use codex_model_provider_info::ProviderModelEntry;
use codex_model_provider_info::WireApi;
use codex_model_provider_info::third_party::custom_openai_compatible_provider;
use codex_model_provider_info::third_party::third_party_provider_preset;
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

        // Signing in to OpenAI (ChatGPT or API key) lives here too so `/model`
        // can delegate to this single surface for all provider management.
        items.push(SelectionItem {
            name: "Sign in to OpenAI…".to_string(),
            description: Some("Use ChatGPT or an OpenAI API key".to_string()),
            actions: vec![Box::new(|tx| {
                tx.send(AppEvent::ShowAuth);
            })],
            dismiss_on_select: true,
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
            // Switching routes through the model step so the provider's own
            // model is (re)confirmed on activation. The model id is a global
            // config key and is NOT tied to a provider, so a bare activation
            // would silently carry over the previous provider's model id --
            // which the new provider then rejects.
            let id_for_action = id.clone();
            let provider_for_action = provider.clone();
            items.push(SelectionItem {
                name: "Switch to this provider".to_string(),
                description: Some("Use this provider and pick a model for it".to_string()),
                actions: vec![Box::new(move |tx| {
                    tx.send(AppEvent::SetProviderModel {
                        id: id_for_action.clone(),
                        provider: Box::new(provider_for_action.clone()),
                    });
                })],
                dismiss_on_select: true,
                ..Default::default()
            });
        }

        // The OpenAI provider (talking to the real OpenAI endpoint) owns the
        // gpt-5.x model catalog, so surface it here so the catalog stays
        // reachable now that `/model` lands on the provider list first.
        if id == OPENAI_PROVIDER_ID && provider.base_url.is_none() {
            items.push(SelectionItem {
                name: "Select model…".to_string(),
                description: Some("Choose a model and reasoning effort".to_string()),
                actions: vec![Box::new(|tx| {
                    tx.send(AppEvent::OpenModelCatalog);
                })],
                dismiss_on_select: true,
                ..Default::default()
            });
        } else {
            // Every other provider carries its own list of model ids that the
            // user can add, edit, and remove.
            let id_for_action = id.clone();
            let model_count = self.provider_model_entries(&id).len();
            let description = match model_count {
                0 => "Add the model ids this provider serves".to_string(),
                1 => "1 model configured".to_string(),
                n => format!("{n} models configured"),
            };
            items.push(SelectionItem {
                name: "Manage models".to_string(),
                description: Some(description),
                actions: vec![Box::new(move |tx| {
                    tx.send(AppEvent::OpenProviderModels {
                        id: id_for_action.clone(),
                    });
                })],
                dismiss_on_select: false,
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

    /// Open the per-provider model manager: list every model id saved for this
    /// provider (marking the active one) with add / edit / remove actions.
    ///
    /// Selecting a model opens a per-model action menu (use / edit / remove).
    /// "Add model id…" appends a new entry. This is reached from the provider
    /// actions popup's "Manage models" entry.
    pub(crate) fn open_provider_models_popup(&mut self, id: String) {
        let Some(provider) = self.config.model_providers.get(&id).cloned() else {
            self.add_error_message(format!("Provider `{id}` is no longer available."));
            return;
        };

        let entries = self.provider_model_entries(&id);
        let active_model = self
            .config
            .provider_models
            .get(&id)
            .map(String::as_str)
            .unwrap_or_default()
            .to_string();

        let mut items: Vec<SelectionItem> = Vec::new();
        for entry in &entries {
            let model = entry.model.clone();
            let is_active = model == active_model;
            let has_key = entry.api_key.is_some();
            let description = if has_key {
                "Uses a model-specific API key".to_string()
            } else {
                "Uses the provider's API key".to_string()
            };
            let id_for_action = id.clone();
            let model_for_action = model.clone();
            items.push(SelectionItem {
                name: model.clone(),
                description: Some(description),
                is_current: is_active,
                actions: vec![Box::new(move |tx| {
                    tx.send(AppEvent::OpenProviderModelActions {
                        id: id_for_action.clone(),
                        model: model_for_action.clone(),
                    });
                })],
                dismiss_on_select: false,
                ..Default::default()
            });
        }

        let id_for_add = id.clone();
        items.push(SelectionItem {
            name: "Add model id…".to_string(),
            description: Some("Add another model this provider serves".to_string()),
            actions: vec![Box::new(move |tx| {
                tx.send(AppEvent::AddProviderModel {
                    id: id_for_add.clone(),
                });
            })],
            dismiss_on_select: true,
            ..Default::default()
        });

        let id_for_manage = id.clone();
        items.push(SelectionItem {
            name: "Manage provider…".to_string(),
            description: Some("Edit base URL, API key, or switch providers".to_string()),
            actions: vec![Box::new(move |tx| {
                tx.send(AppEvent::OpenProviderActions {
                    id: id_for_manage.clone(),
                });
            })],
            dismiss_on_select: false,
            ..Default::default()
        });

        let mut header = ColumnRenderable::new();
        header.push(Line::from(
            format!("Models for {}", provider_label(&id, &provider)).bold(),
        ));
        header.push(Line::from(
            "Select a model to use, edit, or remove it -- or add a new one.".dim(),
        ));
        if !active_model.is_empty() {
            header.push(Line::from(format!("Active model: {active_model}").cyan()));
        }
        self.bottom_pane.show_selection_view(SelectionViewParams {
            footer_hint: Some(standard_popup_hint_line()),
            items,
            header: Box::new(header),
            ..Default::default()
        });
    }

    /// Open the per-model action menu (use / edit / remove) for one model id.
    pub(crate) fn open_provider_model_actions_popup(&mut self, id: String, model: String) {
        let Some(provider) = self.config.model_providers.get(&id).cloned() else {
            self.add_error_message(format!("Provider `{id}` is no longer available."));
            return;
        };
        let entries = self.provider_model_entries(&id);
        let entry = entries.iter().find(|entry| entry.model == model).cloned();
        let active_model = self
            .config
            .provider_models
            .get(&id)
            .map(String::as_str)
            .unwrap_or_default()
            .to_string();
        let is_active = model == active_model;

        let mut items: Vec<SelectionItem> = Vec::new();

        if !is_active {
            let id_for_action = id.clone();
            let provider_for_action = provider.clone();
            let entry_for_action = entry.clone();
            let model_for_action = model.clone();
            items.push(SelectionItem {
                name: "Use this model".to_string(),
                description: Some("Make this the active model for the provider".to_string()),
                actions: vec![Box::new(move |tx| {
                    // Apply this model's own key (if any) to the provider so the
                    // fresh session authenticates correctly, then persist +
                    // activate through the shared path.
                    let mut updated = provider_for_action.clone();
                    if let Some(api_key) =
                        entry_for_action.as_ref().and_then(|e| e.api_key.as_deref())
                    {
                        apply_inline_api_key(&mut updated, api_key);
                    }
                    tx.send(AppEvent::PersistProviderSelection {
                        id: id_for_action.clone(),
                        provider: Box::new(updated),
                        set_active: true,
                        model: Some(model_for_action.clone()),
                    });
                })],
                dismiss_on_select: true,
                ..Default::default()
            });
        }

        let id_for_action = id.clone();
        let model_for_action = model.clone();
        items.push(SelectionItem {
            name: "Edit model id".to_string(),
            description: Some("Rename this model id (keeps its API key)".to_string()),
            actions: vec![Box::new(move |tx| {
                tx.send(AppEvent::EditProviderModel {
                    id: id_for_action.clone(),
                    model: model_for_action.clone(),
                });
            })],
            dismiss_on_select: true,
            ..Default::default()
        });

        let id_for_action = id.clone();
        let model_for_action = model.clone();
        items.push(SelectionItem {
            name: "Remove model id".to_string(),
            description: Some("Delete this model from the provider's catalog".to_string()),
            actions: vec![Box::new(move |tx| {
                tx.send(AppEvent::RemoveProviderModel {
                    id: id_for_action.clone(),
                    model: model_for_action.clone(),
                });
            })],
            dismiss_on_select: true,
            ..Default::default()
        });

        let mut header = ColumnRenderable::new();
        header.push(Line::from(model.clone().bold()));
        header.push(Line::from(
            format!("Model of {}", provider_label(&id, &provider)).dim(),
        ));
        if is_active {
            header.push(Line::from("Currently active".cyan()));
        }
        self.bottom_pane.show_selection_view(SelectionViewParams {
            footer_hint: Some(standard_popup_hint_line()),
            items,
            header: Box::new(header),
            ..Default::default()
        });
    }

    /// Prompt to rename a model id in a provider's catalog, preserving its
    /// model-specific API key. When the renamed model was the active one, the
    /// remembered active model is updated to the new id too.
    pub(crate) fn edit_provider_model_prompt(&mut self, id: String, model: String) {
        if !self.config.model_providers.contains_key(&id) {
            self.add_error_message(format!("Provider `{id}` is no longer available."));
            return;
        }
        let entries = self.provider_model_entries(&id);
        let active_model = self
            .config
            .provider_models
            .get(&id)
            .cloned()
            .unwrap_or_default();
        let tx = self.app_event_tx.clone();
        let id_for_cb = id.clone();
        let old_model = model.clone();
        let view = CustomPromptView::new(
            format!("Rename model {model}"),
            "Type the new model id and press Enter".to_string(),
            model.clone(),
            /*context_label*/ None,
            Box::new(move |new_model: String| {
                let trimmed = new_model.trim();
                if let Err(message) = validate_provider_model_id(trimmed) {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_error_event(message),
                    )));
                    return;
                }
                if trimmed == old_model {
                    // No change; just return to the model list.
                    tx.send(AppEvent::OpenProviderModels {
                        id: id_for_cb.clone(),
                    });
                    return;
                }
                if entries.iter().any(|entry| entry.model == trimmed) {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_error_event(format!(
                            "`{trimmed}` already exists for this provider."
                        )),
                    )));
                    return;
                }
                let mut updated: Vec<ProviderModelEntry> = entries.clone();
                for entry in &mut updated {
                    if entry.model == old_model {
                        entry.model = trimmed.to_string();
                    }
                }
                let remembered_model = (active_model == old_model).then(|| trimmed.to_string());
                tx.send(AppEvent::PersistProviderModelCatalogOnly {
                    id: id_for_cb.clone(),
                    entries: updated,
                    remembered_model,
                });
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }

    /// Remove a model id from a provider's catalog. When the removed model was
    /// the active one, the remembered active model is cleared so a stale id is
    /// not carried forward.
    pub(crate) fn remove_provider_model(&mut self, id: String, model: String) {
        if !self.config.model_providers.contains_key(&id) {
            self.add_error_message(format!("Provider `{id}` is no longer available."));
            return;
        }
        let mut entries = self.provider_model_entries(&id);
        entries.retain(|entry| entry.model != model);
        let active_model = self
            .config
            .provider_models
            .get(&id)
            .map(String::as_str)
            .unwrap_or_default()
            .to_string();
        // Clearing the remembered active model when it is the one removed keeps
        // the provider from carrying a deleted model id into the next turn.
        let remembered_model = if active_model == model {
            None
        } else {
            Some(active_model)
        };
        self.app_event_tx
            .send(AppEvent::PersistProviderModelCatalogOnly {
                id,
                entries,
                remembered_model,
            });
    }

    /// The saved model catalog for a provider, seeded from preset suggestions
    /// (and the remembered active model) only when the provider has no catalog
    /// yet.
    ///
    /// Seeding is display-only: it does not write to disk. Once the provider
    /// has its own persisted catalog (after the first add/edit/remove), that
    /// catalog is authoritative and preset models are no longer merged in --
    /// otherwise a removed preset model would immediately reappear.
    fn provider_model_entries(&self, id: &str) -> Vec<ProviderModelEntry> {
        // A persisted catalog is authoritative: return it as-is so edits and
        // removals stick.
        if let Some(entries) = self.config.provider_model_catalog.get(id)
            && !entries.is_empty()
        {
            return entries.clone();
        }

        let mut entries: Vec<ProviderModelEntry> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

        // Include the remembered active model so it always appears, even if it
        // was set before the catalog existed.
        if let Some(active) = self.config.provider_models.get(id)
            && !active.trim().is_empty()
            && seen.insert(active.clone())
        {
            entries.push(ProviderModelEntry {
                model: active.clone(),
                api_key: None,
            });
        }

        // Fall back to the preset's suggested models for a known provider.
        if let Some(preset) = third_party_provider_preset(id) {
            for model in preset.suggested_models {
                if seen.insert((*model).to_string()) {
                    entries.push(ProviderModelEntry {
                        model: (*model).to_string(),
                        api_key: None,
                    });
                }
            }
        }

        entries
    }

    /// Begin adding a model id to a provider's catalog: prompt for the model
    /// id, then (chained) for an optional model-specific API key, then persist
    /// the catalog entry and activate the model.
    pub(crate) fn add_provider_model_prompt(&mut self, id: String) {
        if self.config.model_providers.get(&id).is_none() {
            self.add_error_message(format!("Provider `{id}` is no longer available."));
            return;
        }
        let tx = self.app_event_tx.clone();
        let suggested = super::provider_models::default_model_for_provider(&id);
        let initial = suggested.clone().unwrap_or_default();
        let placeholder = match suggested {
            Some(model) => format!("e.g. {model}"),
            None => "Type the model id this provider serves".to_string(),
        };
        let id_for_cb = id.clone();
        let view = CustomPromptView::new(
            format!("Add model id for {id}"),
            placeholder,
            initial,
            /*context_label*/ None,
            Box::new(move |model: String| {
                let trimmed = model.trim();
                if let Err(message) = validate_provider_model_id(trimmed) {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_error_event(message),
                    )));
                    return;
                }
                tx.send(AppEvent::AddProviderModelKey {
                    id: id_for_cb.clone(),
                    model: trimmed.to_string(),
                });
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }

    /// Second step of adding a model: capture an optional model-specific API
    /// key, then save the catalog entry and activate the model.
    ///
    /// A blank key means the model reuses the provider's shared key, so simple
    /// providers stay simple. A non-blank key is stored on the catalog entry
    /// and applied to the provider when this model is (re)activated.
    ///
    /// Security note: a model-specific key is written to `config.toml` in
    /// plaintext, the same as the provider's shared key.
    pub(crate) fn add_provider_model_key_prompt(&mut self, id: String, model: String) {
        let Some(provider) = self.config.model_providers.get(&id).cloned() else {
            self.add_error_message(format!("Provider `{id}` is no longer available."));
            return;
        };
        // Preserve existing catalog entries; replace the entry for this model.
        let existing_entries = self.provider_model_entries(&id);

        let tx = self.app_event_tx.clone();
        let view = CustomPromptView::new(
            format!("API key for {model}"),
            "Paste a model-specific key, or leave blank to use the provider's key".to_string(),
            /*initial_text*/ String::new(),
            /*context_label*/ None,
            Box::new(move |api_key: String| {
                let trimmed = api_key.trim();
                let entry_key = (!trimmed.is_empty()).then(|| trimmed.to_string());
                let mut entries = existing_entries.clone();
                entries.retain(|entry| entry.model != model);
                entries.push(ProviderModelEntry {
                    model: model.clone(),
                    api_key: entry_key.clone(),
                });

                // Apply the model's own key (when set) to the provider so the
                // fresh session authenticates correctly.
                let mut updated = provider.clone();
                if let Some(api_key) = entry_key.as_deref() {
                    apply_inline_api_key(&mut updated, api_key);
                }
                tx.send(AppEvent::PersistProviderModelCatalog {
                    id: id.clone(),
                    provider: Box::new(updated),
                    entries: entries.clone(),
                    model: model.clone(),
                });
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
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
                    model: None,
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
                // If this provider already carries a stored key, skip the key
                // step and go straight to the model step so switching or
                // reconfiguring doesn't force re-entering the key every time.
                if updated.experimental_bearer_token.is_some() {
                    tx.send(AppEvent::SetProviderModel {
                        id: id.clone(),
                        provider: Box::new(updated),
                    });
                } else {
                    tx.send(AppEvent::SetProviderApiKey {
                        id: id.clone(),
                        provider: Box::new(updated),
                    });
                }
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }

    /// Second shared step: capture the API key, then chain into the model step.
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
                tx.send(AppEvent::SetProviderModel {
                    id: id.clone(),
                    provider: Box::new(updated),
                });
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }

    /// Third shared step: capture the model id to use with this provider, then
    /// persist and activate. The prompt is pre-filled with the provider
    /// preset's first suggested model (when known) so a single Enter accepts a
    /// sensible default; fully custom gateways start blank.
    ///
    /// Keeping the model id inline here means every provider carries its own
    /// model, established as part of adding it -- no separate picker path.
    ///
    /// If this provider already has a remembered model (from a previous
    /// selection), skip the prompt entirely and reuse it. This is what makes
    /// switching back to an already-configured provider a single click rather
    /// than re-typing the model id every time.
    pub(crate) fn set_provider_model_prompt(&mut self, id: String, provider: ModelProviderInfo) {
        let tx = self.app_event_tx.clone();
        if let Some(remembered) = self
            .config
            .provider_models
            .get(&id)
            .map(|model| model.trim().to_string())
            .filter(|model| !model.is_empty())
            // Ignore a corrupt remembered value (e.g. a legacy config where a
            // key or URL was stored as the model). Falling through re-prompts
            // for a real model id instead of reusing the bad value.
            .filter(|model| validate_provider_model_id(model).is_ok())
        {
            tx.send(AppEvent::PersistProviderSelection {
                id,
                provider: Box::new(provider),
                set_active: true,
                model: Some(remembered),
            });
            return;
        }
        let suggested = super::provider_models::default_model_for_provider(&id);
        let initial = suggested.clone().unwrap_or_default();
        let placeholder = match suggested {
            Some(model) => format!("e.g. {model}"),
            None => "Type the model id this provider serves".to_string(),
        };
        let view = CustomPromptView::new(
            format!("Model id for {id}"),
            placeholder,
            initial,
            /*context_label*/ None,
            Box::new(move |model: String| {
                let trimmed = model.trim();
                if let Err(message) = validate_provider_model_id(trimmed) {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_error_event(message),
                    )));
                    return;
                }
                tx.send(AppEvent::PersistProviderSelection {
                    id: id.clone(),
                    provider: Box::new(provider.clone()),
                    set_active: true,
                    model: Some(trimmed.to_string()),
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

/// Validate a user-entered model id for a provider.
///
/// The model prompt is a free-text field, so it is easy to paste the wrong
/// thing here -- most commonly the API key or the base URL. If that value is
/// accepted it becomes the provider's model, gets remembered, and is then shown
/// in the session header (e.g. `model: sk-...`), which is both confusing and a
/// secret leak. Reject the obvious mistakes so a real model id is required.
pub(super) fn validate_provider_model_id(model: &str) -> Result<(), String> {
    if model.is_empty() {
        return Err("Model id cannot be empty.".to_string());
    }
    if model.contains(char::is_whitespace) {
        return Err("Model id cannot contain spaces.".to_string());
    }
    if model.contains("://") {
        return Err(
            "That looks like a URL, not a model id. Enter the model name this provider serves (for example, `gpt-4o`)."
                .to_string(),
        );
    }
    // API keys are long opaque secrets and commonly use these prefixes. A real
    // model id is short and human-readable, so this heuristic rules out a
    // pasted key without rejecting legitimate model names.
    let looks_like_secret =
        model.len() > 40 && (model.starts_with("sk-") || model.starts_with("sk_"));
    if looks_like_secret {
        return Err(
            "That looks like an API key, not a model id. The key is stored separately; enter the model name this provider serves (for example, `gpt-4o`)."
                .to_string(),
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "provider_popups_tests.rs"]
mod tests;
