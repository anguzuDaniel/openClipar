//! Model picker for non-OpenAI providers.
//!
//! The OpenAI/Codex model catalog is fetched from the app-server and only
//! applies to the OpenAI provider. When a third-party provider (Qwen, Claude,
//! Gemini, an OpenRouter gateway, a fully custom endpoint, …) is active, this
//! module drives `/model` instead: it lists the provider's known-good models
//! and lets the user type any other model id. Selecting a model applies and
//! persists it through the same model-selection events used by the OpenAI
//! picker, so the chosen model is used for subsequent turns.

use super::*;
use codex_model_provider_info::third_party::third_party_provider_preset;

impl ChatWidget {
    /// Show the model picker for the active non-OpenAI provider.
    ///
    /// Lists the provider preset's suggested models (if any) plus an escape
    /// hatch to enter a custom model id.
    pub(crate) fn open_provider_models_popup(&mut self) {
        let provider_id = self.config.model_provider_id.clone();
        let provider_name = self.config.model_provider.name.clone();
        self.open_provider_models_popup_for(&provider_id, &provider_name);
    }

    /// Show the model picker for a specific provider.
    ///
    /// Used right after activating a newly added provider, when the widget's
    /// live config may still reflect the previous provider. Prompting for a
    /// model here prevents carrying over an incompatible default model id.
    pub(crate) fn open_provider_models_popup_for(
        &mut self,
        provider_id: &str,
        provider_name: &str,
    ) {
        let provider_label = provider_display_label(provider_id, provider_name);
        let current_model = self.current_model().to_string();

        let suggested = third_party_provider_preset(provider_id)
            .map(|preset| preset.suggested_models)
            .unwrap_or(&[]);

        let mut items: Vec<SelectionItem> = Vec::new();
        for model in suggested {
            let model = (*model).to_string();
            let is_current = model == current_model;
            let model_for_action = model.clone();
            items.push(SelectionItem {
                name: model.clone(),
                description: None,
                is_current,
                actions: vec![Box::new(move |tx| {
                    apply_provider_model(tx, model_for_action.clone());
                })],
                dismiss_on_select: true,
                ..Default::default()
            });
        }

        items.push(SelectionItem {
            name: "Enter a custom model…".to_string(),
            description: Some("Type any model id supported by this provider".to_string()),
            actions: vec![Box::new(|tx| {
                tx.send(AppEvent::EnterCustomProviderModel);
            })],
            dismiss_on_select: true,
            ..Default::default()
        });

        items.push(SelectionItem {
            name: "Manage providers…".to_string(),
            description: Some(
                "Switch, add, or remove model providers (Claude, Gemini, and more)".to_string(),
            ),
            actions: vec![Box::new(|tx| {
                tx.send(AppEvent::OpenProviderManager);
            })],
            dismiss_on_select: true,
            ..Default::default()
        });

        let mut header = ColumnRenderable::new();
        header.push(Line::from("Select Model".bold()));
        header.push(Line::from(
            format!("Models for {provider_label}. Switch providers with /auth.").dim(),
        ));
        header.push(Line::from(format!("Current: {current_model}").cyan()));

        self.bottom_pane.show_selection_view(SelectionViewParams {
            footer_hint: Some(standard_popup_hint_line()),
            items,
            header: Box::new(header),
            ..Default::default()
        });
    }

    /// Prompt for a free-form model id to use with the active provider.
    pub(crate) fn enter_custom_provider_model_prompt(&mut self) {
        let tx = self.app_event_tx.clone();
        let initial = self.current_model().to_string();
        let view = CustomPromptView::new(
            "Model id".to_string(),
            "Type a model id and press Enter".to_string(),
            initial,
            /*context_label*/ None,
            Box::new(move |model: String| {
                let trimmed = model.trim();
                if trimmed.is_empty() {
                    tx.send(AppEvent::InsertHistoryCell(Box::new(
                        history_cell::new_error_event("Model id cannot be empty.".to_string()),
                    )));
                    return;
                }
                apply_provider_model(&tx, trimmed.to_string());
            }),
        );
        self.bottom_pane.show_view(Box::new(view));
    }
}

/// Apply and persist a provider model selection.
///
/// Third-party providers do not expose reasoning-effort presets, so the effort
/// is cleared (`None`) and the provider's own default applies.
fn apply_provider_model(tx: &AppEventSender, model: String) {
    tx.send(AppEvent::UpdateModel(model.clone()));
    tx.send(AppEvent::UpdateReasoningEffort(None));
    tx.send(AppEvent::PersistModelSelection {
        model,
        effort: None,
    });
}

fn provider_display_label(id: &str, name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        id.to_string()
    } else {
        name.to_string()
    }
}

#[cfg(test)]
#[path = "provider_models_tests.rs"]
mod tests;
