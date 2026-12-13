async fn fetch_catalog() -> Result<Vec<u8>, &'static str> {
    const LIMIT: usize = 256 * 1024;
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| "client_failed")?;
    let mut response = client
        .get("https://api.example.com/catalog/releases")
        .send()
        .await
        .map_err(|_| "request_failed")?;
    if !response.status().is_success() {
        return Err("unexpected_status");
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "stream_failed")? {
        if chunk.len() > LIMIT - body.len() {
            return Err("response_too_large");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
