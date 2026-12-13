# Files, untrusted content and networking

[Pick the boundary](#pick-the-boundary) · [Desktop import example](#desktop-import-example) · [Document lifecycle](#document-lifecycle) · [Dynamic grants and assets](#dynamic-grants-and-assets) · [Markdown, HTML and links](#markdown-html-and-links) · [Network access](#network-access)

## Pick the boundary

Use the smallest interface that meets the feature. For reading a single file, keep the picker and reading together in Rust. For repeated reads and saves, return a document ID backed by Rust state. For sandboxed application data a scoped plugin command may be sufficient. Never infer authorization from a frontend path, extension, window label supplied by JS, or a successful existence check.

## Desktop import example

Add `tauri-plugin-dialog`, register `tauri_plugin_dialog::init()`, include `import_text` in the handler and app manifest and grant its generated permission only to the local editor. Confirm the ID in the generated schema. Alternatively define an explicit app permission in `src-tauri/permissions/import.toml` using `[[permission]]`, `identifier = "allow-editor-import"` and `commands.allow = ["import_text"]` on separate lines. In that case add only `allow-editor-import` to the selected editor capability. Keep `webviews: ["main"]` without a window wildcard. Register `.manage(ImportGate::default())` once. No JS dialog or filesystem grant is needed for this Rust path. Use this example for a trusted user selecting a local regular file. It bounds data and uses one open handle. It does not enforce a project root or protect a path in a directory under concurrent hostile modification.

```rust
#[cfg(desktop)]
fn read_text(file: std::fs::File) -> Result<String, &'static str> {
    use std::io::Read;
    const LIMIT: u64 = 2 * 1024 * 1024;
    let metadata = file.metadata().map_err(|_| "metadata_failed")?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err("unsupported_file");
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "read_failed")?;
    if bytes.len() as u64 > LIMIT {
        return Err("too_large");
    }
    String::from_utf8(bytes).map_err(|_| "invalid_utf8")
}

#[cfg(desktop)]
fn pick_text(app: tauri::AppHandle) -> Result<Option<String>, &'static str> {
    use tauri_plugin_dialog::DialogExt;
    let selection = app
        .dialog()
        .file()
        .add_filter("Text", &["md", "txt"])
        .blocking_pick_file();
    let Some(selection) = selection else {
        return Ok(None);
    };
    let path = selection.into_path().map_err(|_| "unsupported_location")?;
    let info = path.symlink_metadata().map_err(|_| "metadata_failed")?;
    if !info.is_file() {
        return Err("regular_file_required");
    }
    let file = std::fs::File::open(path).map_err(|_| "open_failed")?;
    read_text(file).map(Some)
}

#[cfg(desktop)]
#[derive(Default)]
struct ImportGate(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(desktop)]
struct ImportPermit(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(desktop)]
impl ImportGate {
    fn reserve(&self) -> Result<ImportPermit, &'static str> {
        use std::sync::atomic::Ordering;
        self.0.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| "picker_unavailable")?;
        Ok(ImportPermit(self.0.clone()))
    }
}

#[cfg(desktop)]
impl Drop for ImportPermit {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(desktop)]
#[tauri::command]
async fn import_text(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, ImportGate>,
) -> Result<Option<String>, &'static str> {
    if webview.label() != "main" {
        return Err("caller_denied");
    }
    let permit = state.inner().reserve()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = permit;
        pick_text(app)
    })
    .await
    .map_err(|_| "worker_failed")?
}
```

Return `null` on cancel. The gate permits one active picker across the app. The reservation is taken before scheduling and is held by the blocking worker until completion. Limit repeated requests separately. Test that preview calls fail before a dialog appears. On mobile preserve provider URIs and use supported platform APIs. Converting every URI to a desktop path loses access semantics.

## Document lifecycle

| Action | Required backend behavior | Test |
|---|---|---|
| Open | Capture user intent, actual invoking WebView and document identity. Store a handle or secure resolver, allowed modes, generation and revision under an opaque ID. | Cancel leaves state unchanged. A sibling using the same ID gets denied. |
| Read | Check live owner, generation and mode on every call. Bound actual bytes, decompressed data, image dimensions and encoding. | A file that grows during reading still hits the limit. |
| Save | Check expected revision and external changes. Write to a private, exclusively created sibling temporary file. Flush, sync as required and replace using supported platform semantics. Preserve intended permissions and recover on failure. | Read-only, full disk, external edit, locked destination and interrupted write preserve the original or recovery copy. |
| Save As | Use a fresh native selection. Use no-clobber creation as in [Desk Notes](document-workflow.md). Where overwrite is a separate supported operation, require explicit confirmation and a fresh conflict check. Publish new identity only after successful commit. | Cancellation keeps the old association and dirty flag. |
| Close | Revoke grants and cancel jobs on close, navigation or session change. Invalidate stale results before reusing labels. | Reopening a window never restores access via an old ID. |

For a root-restricted operation resolve components relative to a trusted directory handle with platform-appropriate protections against traversal, symlinks, mount changes and Windows reparse points. Verify the opened object. A string prefix or canonicalization followed by a fresh open leaves a race. Reject unsupported path classes and fail closed when the guarantee cannot be met. Avoid the working directory for user data. Use `app.path()` with `tauri::Manager` for application directories. Keep portable overrides in a dedicated subdirectory.

## Dynamic grants and assets

The JS dialog API can extend filesystem and asset scopes for selected paths. Dropped paths can expand the fs scope across WebViews, recursively for directories. With fs 2.7.0 or newer set the following for selective imports and route the drop through a reviewed native handler. Treat drop payloads as input. Do not authorize paths from synthetic frontend events. Check other scope sources including persisted scopes separately.

**Review two independent paths.** The fs switch controls the plugin only. Tauri 2.13 core window and WebView Drop handlers can also call `Scopes::allow_file` or `Scopes::allow_directory` on the shared asset scope when enabled. The directory recursion flags differ between these handlers. A private directory in the static configuration is only the starting scope. A drop in the editor can affect the preview. Neither a missing JS fs grant nor revoking access after a callback guarantees isolation.

For text-only import leave the asset protocol disabled. When native Drop is unnecessary, set `dragDropEnabled` to false for every relevant window and dynamically constructed WebView. For strict preview isolation with Drop enabled, prefer an authorized Rust operation returning validated, bounded media by document ID. Do not expose generic local paths or rely solely on a shared asset scope. Test the following independently with harmless fixtures outside the media directory.

| Action | Check from both editor and preview |
|---|---|
| Before import, after cancel and after restart | Try a plugin read and an asset image load separately. Check persisted scopes. |
| Drop a file on each window, then on a sibling WebView | Check native events, scope changes, CSP and the actual image load even when the fs read fails. |
| Drop or select a directory | Check direct children and nested files separately, including denied paths. |

Require the original to stay inaccessible to an untrusted preview. If this property cannot be established, disable the direct asset route.

**Optional configuration fragment** for a project using fs and local image assets. Enable the `protocol-asset` Cargo feature on `tauri`. Remove the asset protocol if unused. Merge the CSP into existing restrictions. Use only a private directory of validated display assets. This fragment assumes native Drop is disabled across the app. It is not a standalone isolation policy.

```json
{
  "plugins": { "fs": { "scopeDroppedPaths": false } },
  "app": {
    "security": {
      "assetProtocol": { "enable": true, "scope": ["$APPDATA/media/**/*"] },
      "csp": "default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' asset: http://asset.localhost; media-src 'none'; object-src 'none'; base-uri 'none'; frame-src 'none'"
    }
  }
}
```

Use `import { convertFileSrc } from '@tauri-apps/api/core'` for an authorized absolute path. Match the actual asset and IPC schemes of the target including HTTPS scheme overrides. URL conversion grants no access. Keep HTML, SVG with active content, credentials, backups and logs outside the media scope.

On Linux, GStreamer can play audio and video from asset URLs outside the normal asset scope. Do not extrapolate image checks to multimedia. For image-only documents remove audio, video and source elements during sanitization, keep `media-src 'none'` and test a release build. If playback is required, authorize each resource separately and test both approved and unrelated media on Linux.

[Core window Drop](https://docs.rs/crate/tauri/2.13.0/source/src/manager/window.rs) · [WebView Drop](https://docs.rs/crate/tauri/2.13.0/source/src/manager/webview.rs) · [Asset scopes](https://docs.rs/crate/tauri/2.13.0/source/src/scope/mod.rs) · [Linux and configuration](https://v2.tauri.app/reference/config/#assetprotocolconfig)

## Markdown, HTML and links

- Treat imported text, pasted HTML, front matter, syntax highlighter output, diagrams, plugin output and release notes as untrusted. Prefer plain text or disable raw HTML. Sanitize the final HTML with a maintained allowlist sanitizer after all transformations. Never pass document strings to eval or unsanitized DOM sinks.
- Restrict resource loading and navigation independently. Disable remote images by default for private documents. Resolve relative links against the approved document context. Reject disallowed schemes and external handlers. Route explicit external actions through validated URLs and the opener policy.
- Place rich preview in an isolated WebView with no privileged grants or navigation to editor routes. Avoid broad window matches. Separate DOM nodes, SPA routes and same-origin frames do not create an IPC boundary. Keep production CSP strict. Test release assets and dev HMR independently.
- Verify with benign fixtures containing raw markup, blocked protocols, external images, large media and relative links. Assert no unintended network, disk, IPC or process activity.

Follow [browser profiles, frame restrictions and navigation](architecture-and-isolation.md). Verify session separation independently of IPC.

## Network access

Choose the browser for ordinary origin-constrained fetches, scoped plugin HTTP for narrowly allowed native requests, or a typed Rust API for privileged requests. CSP and CORS target browser behavior. Rust clients require their own policy.

For JS HTTP use both this config fragment and the following capability. In HTTP 2.x the initial URL scope alone does not constrain every redirect. Enable per-hop checks in the backend with [http 2.7.0 or newer](https://v2.tauri.app/release/http/v2.7.0/). On older versions upgrade or use a reviewed Rust operation with redirects disabled. If redirects are unnecessary also set `maxRedirections: 0` on the plugin request. JS request options alone cannot enforce the boundary.

```json
{
  "plugins": { "http": { "scopeRedirects": true } }
}
```

**Independent capability example** for JS using the HTTP plugin. Replace the reserved origin with an approved endpoint. Review how query strings, redirects and credentials are handled by the installed version.

```json
{
  "identifier": "catalog",
  "webviews": ["main"],
  "permissions": [{
    "identifier": "http:default",
    "allow": [{ "url": "https://api.example.com/catalog/*" }]
  }]
}
```

Activate the catalog capability explicitly if using an explicit selection. Test a direct request, a permitted hop if needed, a forbidden redirect and a chain with a forbidden last hop using controlled fixtures. Verify the denied server received zero requests. Repeat through the actual plugin independently of the frontend wrapper.

For Rust, expose an enum of operations and construct fixed HTTPS targets on the backend. This helper demonstrates the transport, with `reqwest` configured for HTTPS and async IO. Invoke only from an authorized workflow with concurrency limits. It uses no user-controlled URL or credentials.

```rust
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
```

Reuse a configured client for repeated calls. Validate response schema before consumption. For dynamic destinations require a reviewed outbound policy covering scheme, host, port, userinfo, proxy behavior, actual resolved and connected IPs, loopback, private, link-local and metadata addresses, IPv6 and DNS changes. Reapply the same checks to every redirect or disable redirects. Keep credentials server-side and out of logs. Test blocked targets using mocks or controlled local fixtures.

[Dialog](https://v2.tauri.app/reference/javascript/dialog/) · [Dialog builder](https://docs.rs/tauri-plugin-dialog/2.9.0/tauri_plugin_dialog/struct.FileDialogBuilder.html) · [File System](https://v2.tauri.app/plugin/file-system/) · [fs 2.7](https://v2.tauri.app/release/fs/v2.7.0/) · [CSP](https://v2.tauri.app/security/csp/) · [Core JS](https://v2.tauri.app/reference/javascript/api/namespacecore/) · [HTTP](https://v2.tauri.app/plugin/http-client/) · [reqwest](https://docs.rs/reqwest/latest/reqwest/struct.ClientBuilder.html)
