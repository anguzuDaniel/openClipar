use super::*;
use codex_model_provider_info::WireApi;
use codex_model_provider_info::third_party::third_party_provider_preset;
use pretty_assertions::assert_eq;
use std::fs;
use tempfile::TempDir;

fn read_config(codex_home: &Path) -> toml::Value {
    toml::from_str(&fs::read_to_string(codex_home.join(CONFIG_TOML_FILE)).unwrap()).unwrap()
}

fn sample_provider() -> ModelProviderInfo {
    ModelProviderInfo {
        name: "Anthropic".to_string(),
        base_url: Some("https://api.anthropic.com/v1".to_string()),
        env_key: Some("ANTHROPIC_API_KEY".to_string()),
        env_key_instructions: None,
        experimental_bearer_token: None,
        auth: None,
        aws: None,
        wire_api: WireApi::Chat,
        query_params: None,
        http_headers: None,
        env_http_headers: None,
        request_max_retries: None,
        stream_max_retries: None,
        stream_idle_timeout_ms: None,
        websocket_connect_timeout_ms: None,
        requires_openai_auth: false,
        supports_websockets: false,
    }
}

#[tokio::test]
async fn upsert_writes_provider_entry() {
    let codex_home = TempDir::new().unwrap();

    upsert_provider(
        codex_home.path(),
        "anthropic".to_string(),
        sample_provider(),
    )
    .await
    .unwrap();

    let config = read_config(codex_home.path());
    let expected: toml::Value = toml::from_str(
        r#"
[model_providers.anthropic]
name = "Anthropic"
base_url = "https://api.anthropic.com/v1"
env_key = "ANTHROPIC_API_KEY"
wire_api = "chat"
requires_openai_auth = false
supports_websockets = false
        "#,
    )
    .unwrap();
    assert_eq!(config, expected);
}

#[tokio::test]
async fn upsert_from_preset_round_trips_through_loader() {
    let codex_home = TempDir::new().unwrap();
    let preset = third_party_provider_preset("gemini").unwrap();

    upsert_provider(
        codex_home.path(),
        preset.id.to_string(),
        preset.provider.clone(),
    )
    .await
    .unwrap();

    let loaded = load_user_providers(codex_home.path()).await.unwrap();
    assert_eq!(loaded.len(), 1);
    let stored = loaded.get("gemini").expect("gemini should be present");
    assert_eq!(stored.name, "Gemini");
    assert_eq!(
        stored.base_url.as_deref(),
        Some("https://generativelanguage.googleapis.com/v1beta/openai")
    );
    assert_eq!(stored.env_key.as_deref(), Some("GEMINI_API_KEY"));
    assert_eq!(stored.wire_api, WireApi::Chat);
}

#[tokio::test]
async fn upsert_round_trips_authentication_settings() {
    let codex_home = TempDir::new().unwrap();
    let mut expected = HashMap::new();
    for (id, source) in [
        (
            "inline",
            r#"
name = "Inline credentials"
wire_api = "chat"
experimental_bearer_token = "test-token-not-a-real-secret"
request_max_retries = 7
stream_idle_timeout_ms = 12000
query_params = {}
[http_headers]
x-custom = "value"
[env_http_headers]
x-api-key = "TEST_PROVIDER_KEY"
"#,
        ),
        (
            "command",
            r#"
name = "Command credentials"
[auth]
command = "test-token-command"
args = ["--scope", "test"]
timeout_ms = 1234
refresh_interval_ms = 4321
"#,
        ),
        (
            "aws",
            r#"
name = "AWS credentials"
[aws]
profile = "test-profile"
region = "us-east-1"
"#,
        ),
    ] {
        let provider: ModelProviderInfo = toml::from_str(source).unwrap();
        upsert_provider(codex_home.path(), id.to_string(), provider.clone())
            .await
            .unwrap();
        expected.insert(id.to_string(), provider);
    }

    assert_eq!(
        load_user_providers(codex_home.path()).await.unwrap(),
        expected
    );
}

#[tokio::test]
async fn upsert_rejects_non_table_providers_without_changing_config() {
    let codex_home = TempDir::new().unwrap();
    let config_path = codex_home.path().join(CONFIG_TOML_FILE);
    let original = "model_providers = []\n";
    fs::write(&config_path, original).unwrap();

    let err = upsert_provider(codex_home.path(), "custom".to_string(), sample_provider())
        .await
        .unwrap_err();

    assert!(matches!(err, ProviderEditError::Io(err) if err.kind() == ErrorKind::InvalidData));
    assert_eq!(fs::read_to_string(config_path).unwrap(), original);
}

#[tokio::test]
async fn upsert_replaces_existing_provider() {
    let codex_home = TempDir::new().unwrap();
    upsert_provider(codex_home.path(), "custom".to_string(), sample_provider())
        .await
        .unwrap();

    let mut updated = sample_provider();
    updated.base_url = Some("https://proxy.internal/v1".to_string());
    updated.name = "Anthropic Proxy".to_string();
    upsert_provider(codex_home.path(), "custom".to_string(), updated)
        .await
        .unwrap();

    let loaded = load_user_providers(codex_home.path()).await.unwrap();
    assert_eq!(loaded.len(), 1);
    let stored = loaded.get("custom").unwrap();
    assert_eq!(stored.name, "Anthropic Proxy");
    assert_eq!(
        stored.base_url.as_deref(),
        Some("https://proxy.internal/v1")
    );
}

#[tokio::test]
async fn upsert_preserves_unrelated_config() {
    let codex_home = TempDir::new().unwrap();
    fs::write(
        codex_home.path().join(CONFIG_TOML_FILE),
        r#"model = "gpt-5"

[tui]
theme = "dark"
"#,
    )
    .unwrap();

    upsert_provider(
        codex_home.path(),
        "anthropic".to_string(),
        sample_provider(),
    )
    .await
    .unwrap();

    let config = read_config(codex_home.path());
    assert_eq!(config.get("model").and_then(|v| v.as_str()), Some("gpt-5"));
    assert_eq!(
        config
            .get("tui")
            .and_then(|t| t.get("theme"))
            .and_then(|v| v.as_str()),
        Some("dark")
    );
    assert!(config.get("model_providers").is_some());
}

#[tokio::test]
async fn set_active_writes_selector() {
    let codex_home = TempDir::new().unwrap();
    set_active_provider(codex_home.path(), "anthropic".to_string())
        .await
        .unwrap();

    let config = read_config(codex_home.path());
    assert_eq!(
        config.get("model_provider").and_then(|v| v.as_str()),
        Some("anthropic")
    );
}

#[tokio::test]
async fn remove_deletes_provider_and_orphaned_selector() {
    let codex_home = TempDir::new().unwrap();
    upsert_provider(
        codex_home.path(),
        "anthropic".to_string(),
        sample_provider(),
    )
    .await
    .unwrap();
    set_active_provider(codex_home.path(), "anthropic".to_string())
        .await
        .unwrap();

    remove_provider(codex_home.path(), "anthropic".to_string())
        .await
        .unwrap();

    // Removing the last provider clears the empty table and the dangling
    // selector, leaving an empty config.
    let raw = fs::read_to_string(codex_home.path().join(CONFIG_TOML_FILE)).unwrap();
    assert_eq!(raw.trim(), "");
}

#[tokio::test]
async fn remove_keeps_selector_pointing_at_other_provider() {
    let codex_home = TempDir::new().unwrap();
    upsert_provider(
        codex_home.path(),
        "anthropic".to_string(),
        sample_provider(),
    )
    .await
    .unwrap();
    let mut gemini = sample_provider();
    gemini.name = "Gemini".to_string();
    gemini.base_url = Some("https://generativelanguage.googleapis.com/v1beta/openai".to_string());
    gemini.env_key = Some("GEMINI_API_KEY".to_string());
    upsert_provider(codex_home.path(), "gemini".to_string(), gemini)
        .await
        .unwrap();
    set_active_provider(codex_home.path(), "gemini".to_string())
        .await
        .unwrap();

    remove_provider(codex_home.path(), "anthropic".to_string())
        .await
        .unwrap();

    let config = read_config(codex_home.path());
    assert_eq!(
        config.get("model_provider").and_then(|v| v.as_str()),
        Some("gemini")
    );
    let loaded = load_user_providers(codex_home.path()).await.unwrap();
    assert_eq!(loaded.len(), 1);
    assert!(loaded.contains_key("gemini"));
}

#[tokio::test]
async fn remove_missing_provider_reports_not_found() {
    let codex_home = TempDir::new().unwrap();
    let err = remove_provider(codex_home.path(), "ghost".to_string())
        .await
        .unwrap_err();
    assert!(matches!(err, ProviderEditError::NotFound(id) if id == "ghost"));
}

#[tokio::test]
async fn upsert_rejects_reserved_ids() {
    let codex_home = TempDir::new().unwrap();
    for reserved in ["openai", "ollama", "lmstudio"] {
        let err = upsert_provider(codex_home.path(), reserved.to_string(), sample_provider())
            .await
            .unwrap_err();
        assert!(
            matches!(err, ProviderEditError::ReservedId(ref id) if id == reserved),
            "expected ReservedId for {reserved}, got {err:?}"
        );
    }
    // Nothing should have been written.
    assert!(!codex_home.path().join(CONFIG_TOML_FILE).exists());
}

#[tokio::test]
async fn remove_rejects_reserved_ids() {
    let codex_home = TempDir::new().unwrap();
    let err = remove_provider(codex_home.path(), "openai".to_string())
        .await
        .unwrap_err();
    assert!(matches!(err, ProviderEditError::ReservedId(id) if id == "openai"));
}

#[tokio::test]
async fn upsert_rejects_empty_id() {
    let codex_home = TempDir::new().unwrap();
    let err = upsert_provider(codex_home.path(), "   ".to_string(), sample_provider())
        .await
        .unwrap_err();
    assert!(matches!(err, ProviderEditError::EmptyId));
}

#[tokio::test]
async fn upsert_rejects_empty_provider_name() {
    let codex_home = TempDir::new().unwrap();
    let mut provider = sample_provider();
    provider.name = "  ".to_string();
    let err = upsert_provider(codex_home.path(), "custom".to_string(), provider)
        .await
        .unwrap_err();
    assert!(matches!(err, ProviderEditError::InvalidProvider { .. }));
}

#[tokio::test]
async fn does_not_touch_reserved_bedrock_customization() {
    // Bedrock is the one built-in that permits limited customization; our guard
    // must still refuse to create/remove it via this API since it is reserved.
    let codex_home = TempDir::new().unwrap();
    let err = upsert_provider(
        codex_home.path(),
        "amazon-bedrock".to_string(),
        sample_provider(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ProviderEditError::ReservedId(id) if id == "amazon-bedrock"));
}

#[tokio::test]
async fn upsert_serializes_headers_and_query_params() {
    let codex_home = TempDir::new().unwrap();
    let mut provider = sample_provider();
    provider.query_params = Some(HashMap::from([(
        "api-version".to_string(),
        "2024-01-01".to_string(),
    )]));
    provider.http_headers = Some(HashMap::from([(
        "X-Custom".to_string(),
        "value".to_string(),
    )]));

    upsert_provider(codex_home.path(), "custom".to_string(), provider)
        .await
        .unwrap();

    let loaded = load_user_providers(codex_home.path()).await.unwrap();
    let stored = loaded.get("custom").unwrap();
    assert_eq!(
        stored.query_params.as_ref().unwrap().get("api-version"),
        Some(&"2024-01-01".to_string())
    );
    assert_eq!(
        stored.http_headers.as_ref().unwrap().get("X-Custom"),
        Some(&"value".to_string())
    );
}

#[tokio::test]
#[cfg(unix)]
async fn upsert_follows_config_symlink() {
    use std::os::unix::fs::symlink;

    let codex_home = TempDir::new().unwrap();
    let target_path = codex_home.path().join("target_config.toml");
    symlink(&target_path, codex_home.path().join(CONFIG_TOML_FILE)).unwrap();

    upsert_provider(
        codex_home.path(),
        "anthropic".to_string(),
        sample_provider(),
    )
    .await
    .unwrap();

    let config: toml::Value = toml::from_str(&fs::read_to_string(target_path).unwrap()).unwrap();
    assert!(config.get("model_providers").is_some());
}
