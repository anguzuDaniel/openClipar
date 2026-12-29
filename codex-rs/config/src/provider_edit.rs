//! Persistence for user-managed model providers.
//!
//! This module lets Codex add, edit, remove, and select model providers in the
//! user's `config.toml` under `[model_providers.<id>]` and the top-level
//! `model_provider` selector. It is the write-side counterpart to the provider
//! catalog defined in `codex-model-provider-info`.
//!
//! Invariants enforced here:
//!   * Built-in provider ids (`openai`, `amazon-bedrock`, `ollama`, `lmstudio`)
//!     are reserved and cannot be created or removed through this API, so the
//!     shipped defaults are never clobbered.
//!   * Only provider transport is written (base URL, wire API, auth env var,
//!     headers). Model definitions are never touched, so the model catalog is
//!     left intact.
//!   * Authentication settings round-trip with the provider definition. Inline
//!     bearer tokens are persisted in plaintext; prefer environment references
//!     or command-backed authentication to keep secrets out of config.toml.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use codex_model_provider_info::AMAZON_BEDROCK_PROVIDER_ID;
use codex_model_provider_info::ModelProviderInfo;
use codex_utils_path::resolve_symlink_write_paths;
use codex_utils_path::write_atomically;
use tokio::task;
use toml_edit::DocumentMut;
use toml_edit::Item as TomlItem;
use toml_edit::Table as TomlTable;
use toml_edit::value;

use crate::CONFIG_TOML_FILE;
use crate::config_toml::validate_reserved_model_provider_ids;

const MODEL_PROVIDERS_KEY: &str = "model_providers";
const MODEL_PROVIDER_KEY: &str = "model_provider";

/// Errors that can occur while editing model providers on disk.
#[derive(Debug, thiserror::Error)]
pub enum ProviderEditError {
    /// The provider id collides with a reserved built-in provider.
    #[error(
        "`{0}` is a reserved built-in provider id and cannot be added, edited, or removed. \
Choose a different id (for example, `{0}-custom`)."
    )]
    ReservedId(String),
    /// The provider id was empty or otherwise invalid.
    #[error("provider id must not be empty")]
    EmptyId,
    /// The provider definition failed validation.
    #[error("invalid provider `{id}`: {message}")]
    InvalidProvider { id: String, message: String },
    /// The requested provider does not exist in config.
    #[error("no user-defined provider with id `{0}`")]
    NotFound(String),
    /// An I/O error occurred while reading or writing config.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A discrete mutation to the `[model_providers]` table (or the active selector).
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEdit {
    /// Insert or replace a provider definition under `[model_providers.<id>]`.
    Upsert {
        id: String,
        provider: Box<ModelProviderInfo>,
    },
    /// Remove a provider definition (and any orphaned selector pointing at it).
    Remove { id: String },
    /// Set the top-level `model_provider = "<id>"` selector.
    SetActive { id: String },
}

fn ensure_editable_id(id: &str) -> Result<(), ProviderEditError> {
    if id.trim().is_empty() {
        return Err(ProviderEditError::EmptyId);
    }
    // `amazon-bedrock` is special-cased by the shared reserved-id guard because
    // it permits limited in-place customization (base_url/auth/headers/aws).
    // This API writes a full provider block, which is incompatible with those
    // restricted merge rules, so we reject it explicitly and keep this API
    // scoped to user-defined third-party providers.
    if id == AMAZON_BEDROCK_PROVIDER_ID {
        return Err(ProviderEditError::ReservedId(id.to_string()));
    }
    // Reuse the shared reserved-id guard for the remaining built-ins. It reports
    // a conflict when the map contains a reserved id, so we probe with a
    // single-entry map.
    let mut probe = HashMap::new();
    probe.insert(id.to_string(), ModelProviderInfo::default());
    if validate_reserved_model_provider_ids(&probe).is_err() {
        return Err(ProviderEditError::ReservedId(id.to_string()));
    }
    Ok(())
}

/// Add or replace a user-defined provider, then persist it.
pub async fn upsert_provider(
    codex_home: &Path,
    id: String,
    provider: ModelProviderInfo,
) -> Result<(), ProviderEditError> {
    apply_provider_edits(
        codex_home,
        vec![ProviderEdit::Upsert {
            id,
            provider: Box::new(provider),
        }],
    )
    .await
}

/// Remove a user-defined provider, then persist the change.
pub async fn remove_provider(codex_home: &Path, id: String) -> Result<(), ProviderEditError> {
    apply_provider_edits(codex_home, vec![ProviderEdit::Remove { id }]).await
}

/// Set the active provider selector (`model_provider = "<id>"`).
pub async fn set_active_provider(codex_home: &Path, id: String) -> Result<(), ProviderEditError> {
    apply_provider_edits(codex_home, vec![ProviderEdit::SetActive { id }]).await
}

/// Load user-defined providers currently present in `config.toml`.
///
/// Only the `[model_providers]` table is read; built-in providers are not
/// included because they are compiled into the binary.
pub async fn load_user_providers(
    codex_home: &Path,
) -> std::io::Result<HashMap<String, ModelProviderInfo>> {
    let config_path = codex_home.join(CONFIG_TOML_FILE);
    let raw = match tokio::fs::read_to_string(&config_path).await {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(err) => return Err(err),
    };
    let parsed = toml::from_str::<toml::Value>(&raw)
        .map_err(|err| std::io::Error::new(ErrorKind::InvalidData, err))?;
    let Some(providers_value) = parsed.get(MODEL_PROVIDERS_KEY) else {
        return Ok(HashMap::new());
    };
    providers_value
        .clone()
        .try_into()
        .map_err(|err| std::io::Error::new(ErrorKind::InvalidData, err))
}

/// Apply a batch of provider edits atomically.
pub async fn apply_provider_edits(
    codex_home: &Path,
    edits: Vec<ProviderEdit>,
) -> Result<(), ProviderEditError> {
    let codex_home = codex_home.to_path_buf();
    task::spawn_blocking(move || apply_provider_edits_blocking(&codex_home, edits))
        .await
        .map_err(|err| {
            ProviderEditError::Io(std::io::Error::other(format!(
                "config persistence task panicked: {err}"
            )))
        })?
}

fn apply_provider_edits_blocking(
    codex_home: &Path,
    edits: Vec<ProviderEdit>,
) -> Result<(), ProviderEditError> {
    if edits.is_empty() {
        return Ok(());
    }

    // Validate everything before touching disk so a bad edit cannot leave the
    // file half-written.
    for edit in &edits {
        match edit {
            ProviderEdit::Upsert { id, provider } => {
                ensure_editable_id(id)?;
                provider
                    .validate()
                    .map_err(|message| ProviderEditError::InvalidProvider {
                        id: id.clone(),
                        message,
                    })?;
                if provider.name.trim().is_empty() {
                    return Err(ProviderEditError::InvalidProvider {
                        id: id.clone(),
                        message: "provider name must not be empty".to_string(),
                    });
                }
            }
            ProviderEdit::Remove { id } => ensure_editable_id(id)?,
            ProviderEdit::SetActive { id } => {
                if id.trim().is_empty() {
                    return Err(ProviderEditError::EmptyId);
                }
            }
        }
    }

    let config_path = codex_home.join(CONFIG_TOML_FILE);
    let write_paths = resolve_symlink_write_paths(&config_path)?;
    let mut doc = read_or_create_document(write_paths.read_path.as_deref())?;

    for edit in edits {
        match edit {
            ProviderEdit::Upsert { id, provider } => upsert_in_doc(&mut doc, &id, &provider)?,
            ProviderEdit::Remove { id } => {
                if !remove_in_doc(&mut doc, &id) {
                    return Err(ProviderEditError::NotFound(id));
                }
            }
            ProviderEdit::SetActive { id } => set_active_in_doc(&mut doc, &id),
        }
    }

    write_atomically(&write_paths.write_path, &doc.to_string())?;
    Ok(())
}

fn read_or_create_document(config_path: Option<&Path>) -> std::io::Result<DocumentMut> {
    let Some(config_path) = config_path else {
        return Ok(DocumentMut::new());
    };
    match fs::read_to_string(config_path) {
        Ok(raw) => raw
            .parse::<DocumentMut>()
            .map_err(|err| std::io::Error::new(ErrorKind::InvalidData, err)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(err) => Err(err),
    }
}

fn set_active_in_doc(doc: &mut DocumentMut, id: &str) {
    let root = doc.as_table_mut();
    let mut replacement = value(id.to_string());
    if let Some(existing) = root.get(MODEL_PROVIDER_KEY) {
        preserve_decor(existing, &mut replacement);
    }
    root[MODEL_PROVIDER_KEY] = replacement;
}

fn remove_in_doc(doc: &mut DocumentMut, id: &str) -> bool {
    let root = doc.as_table_mut();
    let Some(providers_item) = root.get_mut(MODEL_PROVIDERS_KEY) else {
        return false;
    };
    let Some(providers) = ensure_table_for_read(providers_item) else {
        return false;
    };
    let removed = providers.remove(id).is_some();
    if removed {
        // Clear an empty table so config.toml doesn't accrue a dangling header.
        if providers.is_empty() {
            root.remove(MODEL_PROVIDERS_KEY);
        }
        // If the active selector pointed at the removed provider, drop it so we
        // don't leave a dangling reference.
        if root
            .get(MODEL_PROVIDER_KEY)
            .and_then(TomlItem::as_str)
            .is_some_and(|active| active == id)
        {
            root.remove(MODEL_PROVIDER_KEY);
        }
    }
    removed
}

fn upsert_in_doc(
    doc: &mut DocumentMut,
    id: &str,
    provider: &ModelProviderInfo,
) -> Result<(), ProviderEditError> {
    // Use the provider's canonical serializer so new fields cannot silently
    // disappear when a definition is saved through this API.
    let raw = toml::to_string(provider)
        .map_err(|err| std::io::Error::new(ErrorKind::InvalidInput, err))?;
    let serialized = raw
        .parse::<DocumentMut>()
        .map_err(|err| std::io::Error::new(ErrorKind::InvalidData, err))?;
    let mut entry = serialized.as_table().clone();
    entry.set_implicit(false);
    let providers = ensure_model_providers_table(doc).ok_or_else(|| {
        std::io::Error::new(ErrorKind::InvalidData, "model_providers must be a table")
    })?;
    providers.insert(id, TomlItem::Table(entry));
    Ok(())
}

fn ensure_model_providers_table(doc: &mut DocumentMut) -> Option<&mut TomlTable> {
    let root = doc.as_table_mut();
    if !root.contains_key(MODEL_PROVIDERS_KEY) {
        root.insert(MODEL_PROVIDERS_KEY, TomlItem::Table(new_implicit_table()));
    }
    root.get_mut(MODEL_PROVIDERS_KEY)
        .and_then(ensure_table_for_write)
}

fn ensure_table_for_write(item: &mut TomlItem) -> Option<&mut TomlTable> {
    match item {
        TomlItem::Table(table) => Some(table),
        TomlItem::Value(value) => {
            let table = table_from_inline(value.as_inline_table()?);
            *item = TomlItem::Table(table);
            item.as_table_mut()
        }
        TomlItem::None => {
            *item = TomlItem::Table(new_implicit_table());
            item.as_table_mut()
        }
        _ => None,
    }
}

fn ensure_table_for_read(item: &mut TomlItem) -> Option<&mut TomlTable> {
    match item {
        TomlItem::Table(_) => {}
        TomlItem::Value(value) => {
            let inline = value.as_inline_table()?.clone();
            *item = TomlItem::Table(table_from_inline(&inline));
        }
        _ => return None,
    }
    item.as_table_mut()
}

fn table_from_inline(inline: &toml_edit::InlineTable) -> TomlTable {
    let mut table = new_implicit_table();
    for (key, value) in inline.iter() {
        let mut value = value.clone();
        value.decor_mut().set_suffix("");
        table.insert(key, TomlItem::Value(value));
    }
    table
}

fn new_implicit_table() -> TomlTable {
    let mut table = TomlTable::new();
    table.set_implicit(true);
    table
}

fn preserve_decor(existing: &TomlItem, replacement: &mut TomlItem) {
    if let (TomlItem::Value(existing_value), TomlItem::Value(replacement_value)) =
        (existing, replacement)
    {
        replacement_value
            .decor_mut()
            .clone_from(existing_value.decor());
    }
}

#[cfg(test)]
#[path = "provider_edit_tests.rs"]
mod tests;
