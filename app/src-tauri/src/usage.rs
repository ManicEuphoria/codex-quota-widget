use serde::{Deserialize, Serialize};
use std::{env, fs, path::PathBuf, time::Duration};
use tauri::Url;

#[derive(Deserialize, Serialize)]
pub struct Usage {
    group: String,
    used_percent: f64,
    window_minutes: i64,
    reset_at: String,
    updated_at: String,
}

fn endpoint(base_url: &str) -> Option<String> {
    let url = Url::parse(base_url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    Some(format!(
        "{}/v1/ny/codex-usage",   // 放在 /v1 下：Cloudflare Access 只对 /v1 放行
        url.origin().ascii_serialization()
    ))
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn credentials() -> Option<(String, String)> {
    let home = env::var_os("NYQ_CODEX_HOME")
        .or_else(|| env::var_os("CODEX_HOME"))
        .map(PathBuf::from)
        .or_else(|| {
            // 同一台机器还装了别家 Codex 配置时，宁翊号池的配置放在 ~/.codex-ningyi；
            // 从桌面启动的应用拿不到 shell 里的 CODEX_HOME，所以这里按目录约定找
            let dir = env::home_dir()?;
            let ningyi = dir.join(".codex-ningyi");
            Some(if ningyi.is_dir() { ningyi } else { dir.join(".codex") })
        })?;

    let config = fs::read_to_string(home.join("config.toml"))
        .ok()
        .and_then(|text| toml::from_str::<toml::Value>(&text).ok());
    let provider = config.as_ref().and_then(|config| {
        let id = config.get("model_provider")?.as_str()?;
        config.get("model_providers")?.get(id)
    });
    let url = env::var("NYQ_URL")
        .ok()
        .or_else(|| endpoint(provider?.get("base_url")?.as_str()?))?;

    // 和 Codex 一致：provider 配了 env_key 就用该环境变量，此时 auth.json 里可能只是占位 key（如 sk-test）
    let key = provider
        .and_then(|provider| non_empty(&env::var(provider.get("env_key")?.as_str()?).ok()?))
        .or_else(|| {
            let bytes = fs::read(home.join("auth.json")).ok()?;
            let auth = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
            non_empty(auth.get("OPENAI_API_KEY")?.as_str()?)
        })?;
    Some((url, key))
}

fn request(url: &str, key: &str) -> Result<Usage, String> {
    let response = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout(Duration::from_secs(8))
        .redirects(0)
        .build()
        .get(url)
        .set("Authorization", &format!("Bearer {key}"))
        .call();
    match response {
        Ok(response) if response.status() == 200 => {
            serde_json::from_reader(response.into_reader()).map_err(|_| "network".into())
        }
        Err(ureq::Error::Status(404, _)) => Err("not_found".into()),
        _ => Err("network".into()),
    }
}

#[tauri::command]
pub async fn fetch_usage() -> Result<Usage, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let (url, key) = credentials().ok_or("no_key")?;
        request(&url, &key)
    })
    .await
    .map_err(|_| "network")?
}

#[test]
fn endpoint_uses_only_provider_origin() {
    assert_eq!(
        endpoint("https://example.org:8443/v1/?a=1#b").as_deref(),
        Some("https://example.org:8443/v1/ny/codex-usage")
    );
    assert!(endpoint("invalid").is_none());
}

#[test]
fn env_key_wins_over_placeholder_in_auth_json() {
    // 复现：auth.json 填占位 key 让桌面版不弹登录，真 key 在 provider 的 env_key 里
    let home = env::temp_dir().join(format!("nyq-test-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join("config.toml"),
        "model_provider = \"ningyi\"\n[model_providers.ningyi]\nbase_url = \"https://ai.boozer.asia/v1\"\nenv_key = \"NYQ_TEST_KEY\"\n",
    )
    .unwrap();
    fs::write(home.join("auth.json"), r#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-test"}"#).unwrap();
    env::set_var("NYQ_CODEX_HOME", &home);
    env::set_var("NYQ_TEST_KEY", "sk-real");
    assert_eq!(credentials().map(|(_, key)| key).as_deref(), Some("sk-real"));
    env::remove_var("NYQ_TEST_KEY");
    assert_eq!(credentials().map(|(_, key)| key).as_deref(), Some("sk-test"));
    env::remove_var("NYQ_CODEX_HOME");
    fs::remove_dir_all(&home).unwrap();
}
