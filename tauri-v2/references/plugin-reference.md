# Official plugins

## Installation and review

Use the repository's existing CLI route. With the npm `tauri` script run `npm run tauri add fs`. With an installed Cargo CLI run `cargo tauri add fs`. Substitute the plugin slug in the table. Inspect Rust dependency, frontend dependency when used, registration, configuration, target attributes and changes to default capabilities. Avoid double registration.

For manual setup use `tauri-plugin-<slug>` and, for JS bindings, `@tauri-apps/plugin-<slug>`. Rust import names use underscores. Match the JS package and crate versions following the plugin's release guidance. With Rust-only usage skip unnecessary JS bindings and grants. Confirm platform support in the linked plugin page.

Each registration expression goes inside `.plugin(...)` on the builder, or through `app.handle().plugin(...)?` during setup where supported. Guard desktop-only dependencies in Cargo and code. Install only what the app needs.

| Slug and docs | Rust registration expression | JS permission guidance |
|---|---|---|
| [fs](https://v2.tauri.app/plugin/file-system/) | `tauri_plugin_fs::init()` | `fs:default` includes recursive read of app directories. Prefer a scoped command. Check Drop and picker effects on fs and asset scopes separately. See [dynamic grants](files-and-network.md). |
| [dialog](https://v2.tauri.app/plugin/dialog/) | `tauri_plugin_dialog::init()` | `dialog:allow-open`, `dialog:allow-save` and `dialog:allow-message` cover different needs. Ask and confirm aliases are deprecated. |
| [shell](https://v2.tauri.app/plugin/shell/) | `tauri_plugin_shell::init()` | `shell:default` provides scoped opening. Restrict execution and spawning separately. A fixed argv leaves JS control over cwd and env. Use Rust for a fixed launch policy. |
| [http](https://v2.tauri.app/plugin/http-client/) | `tauri_plugin_http::init()` | `http:default` enables fetch operations with no origin granted on its own. Add narrow URL scopes and configure `plugins.http.scopeRedirects: true` on http 2.7+ as shown in [network access](files-and-network.md). |
| [store](https://v2.tauri.app/plugin/store/) | `tauri_plugin_store::Builder::default().build()` | Review `store:allow-load`, `store:allow-get`, `store:allow-set` and `store:allow-save`. Control file selection and never treat this as encrypted secret storage. |
| [clipboard-manager](https://v2.tauri.app/plugin/clipboard/) | `tauri_plugin_clipboard_manager::init()` | Empty default. Grant `clipboard-manager:allow-write-text` or `clipboard-manager:allow-read-text` separately. Tie reads to user action. |
| [notification](https://v2.tauri.app/plugin/notification/) | `tauri_plugin_notification::init()` | Match `notification:allow-notify` or `notification:allow-show` to the invoked command. Review `notification:allow-is-permission-granted` and `notification:allow-request-permission` plus OS consent. |
| [global-shortcut](https://v2.tauri.app/plugin/global-shortcut/) | `tauri_plugin_global_shortcut::Builder::new().build()` | Desktop. Empty default. Consider `global-shortcut:allow-register`, `global-shortcut:allow-is-registered` and `global-shortcut:allow-unregister`. Clean up registrations. |
| [updater](https://v2.tauri.app/plugin/updater/) | `tauri_plugin_updater::Builder::new().build()` | Desktop. `updater:allow-check` is narrower than `updater:default`, which includes installation. Prefer backend policy for documents. |
| [deep-link](https://v2.tauri.app/plugin/deep-linking/) | `tauri_plugin_deep_link::init()` | `deep-link:allow-get-current` reads the incoming URL. Limit consumers and validate in Rust. |
| [opener](https://v2.tauri.app/plugin/opener/) | `tauri_plugin_opener::init()` | Use scoped `opener:allow-open-url` for web links. Review `opener:allow-open-path` separately. Restrict associated handlers. |
| [process](https://v2.tauri.app/plugin/process/) | `tauri_plugin_process::init()` | `process:allow-exit` and `process:allow-restart` can interrupt work. Use a central shutdown policy. |

## File operations

Select an operation and scope together. A JS text reader needs the text command. `fs:allow-read-file` is for binary read. Check `fs:allow-write-text-file`, `fs:allow-write-file`, `fs:allow-read-dir`, `fs:allow-exists`, `fs:allow-mkdir`, `fs:allow-rename` and `fs:allow-remove` separately. Removal may affect directories. Require both endpoints of rename or copy to satisfy policy. A dialog grant alone does not grant every operation.

```json
{
  "identifier": "preferences-reader",
  "webviews": ["main"],
  "permissions": [{
    "identifier": "fs:allow-read-text-file",
    "allow": [{ "path": "$APPCONFIG/preferences.json" }]
  }]
}
```

```typescript
import { BaseDirectory, readTextFile } from '@tauri-apps/plugin-fs';

export function readPreferences(): Promise<string> {
  return readTextFile('preferences.json', { baseDir: BaseDirectory.AppConfig });
}
```

Handle missing files and parse against a bounded schema. Check the effective union of all grants if access is wider than intended. Use [the document guide](files-and-network.md) when paths come from users.

## Additional integrations

- [Single instance](https://v2.tauri.app/plugin/single-instance/) should be the first registered plugin on supported desktops. Authenticate and validate the arguments forwarded to the primary instance.
- For secrets select an OS key store or [Stronghold](https://v2.tauri.app/plugin/stronghold/) with a deliberate unlock, key derivation and recovery policy. Keep sensitive operations in Rust and avoid returning master secrets to JS.
- For persistence scope settings to the app, version the data format, migrate with backups and test corrupt state. Treat loaded preferences as untrusted input.
- For another plugin open its [official page](https://v2.tauri.app/plugin/) and [release notes](https://v2.tauri.app/release/). Verify the actual permission identifiers against generated schemas, the supported platforms and OS entitlements. Avoid inventing plugin names by analogy.

After any CLI change, inspect the selected capabilities, test an intended operation and require a denied operation from a second context. A default grant can be empty, broad or require a scope.
- For single-instance argv and confirmed document delivery use [file associations](document-workflow.md). For global-shortcut and window-state see [window integration](window-integration.md). For SQL and logging see [local storage](local-storage.md).

For a plugin you own use [the scoped plugin example](plugin-development.md).
