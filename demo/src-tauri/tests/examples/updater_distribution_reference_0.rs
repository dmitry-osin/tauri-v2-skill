#[cfg(desktop)]
async fn candidate(
    app: &tauri::AppHandle,
) -> Result<Option<tauri_plugin_updater::Update>, &'static str> {
    use std::time::Duration;
    use tauri_plugin_updater::UpdaterExt;
    let updater = app
        .updater_builder()
        .timeout(Duration::from_secs(12))
        .configure_client(|client| {
            client
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
        })
        .build()
        .map_err(|_| "updater_unavailable")?;
    let mut next = updater.check().await.map_err(|_| "check_failed")?;
    if let Some(update) = next.as_mut() {
        let url = &update.download_url;
        if url.scheme() != "https"
            || url.host_str() != Some("updates.example.com")
            || url.port_or_known_default() != Some(443)
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err("unapproved_artifact");
        }
        update.timeout = Some(Duration::from_secs(120));
    }
    Ok(next)
}

#[cfg(desktop)]
#[tauri::command]
async fn check_for_updates(app: tauri::AppHandle) -> Result<Option<String>, &'static str> {
    Ok(candidate(&app).await?.map(|update| update.version))
}
