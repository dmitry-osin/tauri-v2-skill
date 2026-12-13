# Desktop updater and distribution

[Configure a release](#configure-a-release) · [Separate check, consent and installation](#separate-check-consent-and-installation) · [Artifacts and endpoints](#artifacts-and-endpoints) · [Key handling and delivery](#key-handling-and-delivery)

Use the updater only on supported desktop targets. Keep mobile distribution in the relevant store or managed release channel. Treat updater signatures, OS code signing and notarization as separate checks.

## Configure a release

1. Add `updater` with the project CLI. Inspect registration and capability changes. For Rust-managed updates register `tauri_plugin_updater::Builder::new().build()` under `#[cfg(desktop)]` and remove unnecessary JS updater and process grants. Put desktop dependencies under the corresponding Cargo target condition.
2. Keep the application `identifier` at the config root. Merge the following fragment with the application's bundle and plugins. Replace the reserved URL and placeholder public key before building. Use key contents, never a path for `pubkey`.
3. Require HTTPS, normal certificate verification, an approved release origin, bounded downloads and explicit channel/target selection. Avoid accepting endpoints, installer flags, comparators or public keys from WebViews. Check the actual plugin's redirect behavior and control the release host.

```json
{
  "bundle": {
    "active": true,
    "targets": "all",
    "createUpdaterArtifacts": true
  },
  "plugins": {
    "updater": {
      "pubkey": "REPLACE_WITH_PUBLIC_KEY_CONTENTS",
      "endpoints": ["https://updates.example.com/stable/latest.json"],
      "requireSignedVersion": true,
      "allowDowngrades": false
    }
  }
}
```

Use this policy with compatible CLI and updater versions, for example CLI 2.13.0 and updater 2.14.1. From CLI 2.12.0, `tauri build` records the version in the signature's trusted comment. When signing manually with a compatible CLI set `--app-version` to the actual release version. Verify all active update paths before enabling strict checking on legacy channels. Republish compatible signatures where needed. Check any custom Rust comparator separately. Signed version binding and downgrade prevention solve different problems. A signature on the file does not authenticate arbitrary release notes.

## Separate check, consent and installation

The following example uses reqwest 0.13 alongside updater 2.14.1. It disables redirects on the configured client, checks the artifact host and sets two independent timeouts. Replace the sample host in both configuration and Rust. In updater 2.14.1 [the constructed Update](https://docs.rs/crate/tauri-plugin-updater/2.14.1/source/src/updater.rs) starts with `timeout: None` even when the update check had a timeout. Set `Update.timeout` before a standard download. A custom stream needs its own deadline. The 12 and 120 second values are examples. Apply an overall deadline as well when multiple endpoints are tried.

This command returns availability without downloading or installing. Register it and grant only the initiating editor access. Apply a rate limit and timeout for repeated checks.

```rust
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
```

For an installation workflow extend the example to retain the selected `Update` in Rust. Never deserialize an update proposed by JS. Design a separate apply operation using these transitions.

| State | Backend action | On failure or cancellation |
|---|---|---|
| Available | Keep one pending candidate with target, version, expiry and owner. Present sanitized metadata. | A newer check invalidates previous consent. |
| Confirmed | Verify user intent through the approved UI or native dialog. Consume the matching pending token once. Prevent concurrent installation. | Return to idle without touching documents. |
| Downloading | Use the selected bounded or standard download policy below and verify the signature. Send bounded progress. Avoid holding a mutex across await. | Release the job and leave the current build running. |
| Ready | Acquire an edit barrier across windows. Flush or recover every dirty document and wait for confirmation. Recheck revision and candidate before installation. | Unlock and abort on failed save, new edits, timeout or refusal. |
| Installing | Install the verified bytes using the matching update object. Windows can exit immediately. Finish all essential writes first. | If still running after failure restore editability and offer retry. |
| Restarted | Verify version and startup health, restore the session and perform recoverable data migrations. | Preserve recovery files and provide a signed repair path. |

Choose the download policy before implementation. In updater 2.14.1 [Update::download](https://docs.rs/crate/tauri-plugin-updater/2.14.1/source/src/updater.rs) buffers the payload before verification. Neither its progress callback nor a timeout enforces a byte ceiling. Avoid assuming that the release host's size policy constrains an untrusted response.

- If buffering is acceptable for the approved release channel, separate `Update::download` and `Update::install`. Document the residual memory risk. Limit concurrency and apply a timeout.
- For a mandatory client-side bound use a reviewed Rust streaming transport. Keep the candidate in Rust, validate the artifact URL and TLS, reject redirects or validate each hop, and preserve the release channel policy. Reject an excessive declared size early. For each decoded chunk reject if its size exceeds the remaining budget **before** appending. Enforce even when Content-Length is absent or misleading. Limit transfer time, cancellation and decompression independently. Bound the manifest separately if the threat model requires it.
- On updater 2.14.1 call `update.verify(&bytes)` on the complete bounded buffer. Preserve signature, signed-version and downgrade checks. Only after successful verification, confirmation and the edit barrier call `update.install(&bytes)` on the same candidate and immutable bytes. Never hand off unverified data to the OS. Abort and discard on any failure. [Version-specific verify and install](https://v2.tauri.app/release/updater/v2.14.0/)

Test exactly at the limit, one byte over, absent length, truncated body, changed signature, cancellation, concurrent edits and a failed save. Verify zero installer calls after any rejection.

 `download_and_install` belongs only behind the full save and consent policy. Do not promise cancellation once the OS installer starts. The removed v1 updater dialog will not handle this.

Use the [shutdown coordinator](lifecycle-and-jobs.md) before installer handoff. Test slow headers and stalled bodies independently on an isolated test server. Assert no installation after either deadline or a rejected host. The guide compiles a check operation. It ships no live update endpoint or installer.

## Artifacts and endpoints

With `createUpdaterArtifacts` set to true, pair each artifact with the signature generated for its exact bytes. For migration from v1, one option is to keep a bridge release on the legacy feed with `bundle.createUpdaterArtifacts` set to `"v1Compatible"`. Sign it with the key trusted by the installed client. Use the generated Windows `.nsis.zip` or `.msi.zip`, Linux `.AppImage.tar.gz` or macOS `.app.tar.gz`. Point the bridge app at a separately verified v2 feed for future releases. Keep the existing app identity, data and installer family. Exercise both upgrade steps on actual installations. The old client controls the first shutdown. If it cannot protect unsaved work, require a manual migration after saving and closing all documents. Retire the bridge only after legacy clients have a viable migration path.

| Platform | Updater artifact | Other distribution tasks |
|---|---|---|
| macOS | `.app.tar.gz` | Sign the app, notarize when required and test the delivered .app or .dmg. Check each architecture or the universal build. |
| Windows | NSIS `-setup.exe` or WiX `.msi` | Verify Authenticode independently. Configure `bundle.windows.certificateThumbprint` or a reviewed `signCommand` and timestamping. |
| Linux | `.AppImage` | Test execution and update permissions. Distribute .deb or .rpm through their package channels where applicable. |

Example static feed for two targets, with placeholder signatures. Include every supported target. Publish immutable artifacts first, verify hashes and availability, then atomically publish metadata.

```json
{
  "version": "1.1.0",
  "notes": "Stability improvements",
  "pub_date": "2026-12-12T00:00:00Z",
  "platforms": {
    "darwin-aarch64": {
      "url": "https://updates.example.com/1.1.0/Editor.app.tar.gz",
      "signature": "REPLACE_WITH_MAC_SIGNATURE_CONTENTS"
    },
    "windows-x86_64": {
      "url": "https://updates.example.com/1.1.0/Editor-setup.exe",
      "signature": "REPLACE_WITH_WINDOWS_SIGNATURE_CONTENTS"
    }
  }
}
```

For a dynamic endpoint use `{{target}}`, `{{arch}}` and `{{current_version}}` as needed. Return HTTP 204 for no update or HTTP 200 with a per-target object like the following. Return signature contents in the feed. A public .sig URL is unnecessary for this format.

```json
{
  "version": "1.1.0",
  "url": "https://updates.example.com/1.1.0/Editor.AppImage",
  "signature": "REPLACE_WITH_LINUX_SIGNATURE_CONTENTS"
}
```

## Key handling and delivery

Generate an updater key once per trust domain with `cargo tauri signer generate -w ~/.tauri/editor.key` on a trusted host using the Cargo CLI, or the equivalent local npm CLI. Choose a new private destination outside the repository. Never overwrite an active key. Protect the backup and document a rotation or recovery strategy before first release.

Inject `TAURI_SIGNING_PRIVATE_KEY` and, for encrypted keys, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` through protected CI secrets only for trusted release jobs. Keep secrets out of frontend env variables, command lines, logs, PR jobs and build artifacts. For macOS use the configured identity or `APPLE_SIGNING_IDENTITY` and the documented certificate and notarization credentials. Restrict signing to reviewed inputs.

Test no update, valid upgrade, missing platform, malformed metadata, mismatched version, wrong key, corrupted artifact, interrupted transfer, failed save and two simultaneous apply requests. Use disposable profiles and test keys.

[Updater](https://v2.tauri.app/plugin/updater/) · [CLI changes](https://v2.tauri.app/release/@tauri-apps/cli/) · [Updater changes](https://v2.tauri.app/release/updater/v2.12.0/) · [Signed version](https://docs.rs/crate/tauri-plugin-updater/2.14.1/source/src/config.rs) · [Windows](https://v2.tauri.app/distribute/sign/windows/) · [macOS](https://v2.tauri.app/distribute/sign/macos/) · [Distribution](https://v2.tauri.app/distribute/)

For installers, platform verification and key rotation see [production packaging](production-packaging.md).
