# Capabilities, permissions and command scopes

[Distinguish the three decisions](#distinguish-the-three-decisions) · [Worked desktop example](#worked-desktop-example) · [Access review](#access-review) · [Authority](#authority)

Read in order for a new app. For an existing app start with the access review at the end. Use [the project setup](project-setup.md) for the Vite shell and Rust dependencies.

## Distinguish the three decisions

1. Decide whether this origin in this specific WebView may reach an IPC operation. Keep remote sites out of privileged WebViews. Local pages can also run untrusted content.
2. Decide which application, core and plugin commands it may invoke. By default app commands registered with `invoke_handler` are broadly available to app windows and WebViews. Configure the app manifest to fence these commands. Most plugin operations require a grant for JS. Calling Rust APIs directly is a separate path.
3. Enforce what data each action may access. Use plugin scopes for plugin IPC. For a custom Rust command deserialize and **enforce** the scope and check per-object ownership in Rust. Direct filesystem, network, process and plugin calls from Rust remain the app's responsibility.

## Worked desktop example

Start from an existing Tauri 2 Vite project with a single local WebviewWindow labelled `main`. Keep the existing crate name and icons. Use the complete files below together. The example grants a scoped greeting and a generated version permission. A separate local WebView called `preview` should receive neither. Do not copy the other independent examples into this setup unless needed.

**src-tauri/build.rs**

```rust
fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&["greet", "version"]);
    let attributes = tauri_build::Attributes::new().app_manifest(manifest);
    tauri_build::try_build(attributes).expect("Tauri build configuration failed");
}
```

**src-tauri/permissions/greeting.toml**

```toml
[[permission]]
identifier = "allow-editor-greeting"
description = "Allow the editor to use one greeting locale"
commands.allow = ["greet"]

[[permission.scope.allow]]
locale = "en"
```

**src-tauri/capabilities/editor.json**

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "editor",
  "description": "Local editor commands only",
  "local": true,
  "platforms": ["windows", "macOS", "linux"],
  "webviews": ["main"],
  "permissions": ["allow-editor-greeting", "allow-version"]
}
```

**src-tauri/tauri.conf.json** for this example. Merge carefully into an existing config. Preserve the real identifier, product identity, required build hooks and necessary platform settings.

```json
{
  "$schema": "https://schema.tauri.app/config/2",
  "productName": "Editor Sample",
  "version": "0.1.0",
  "identifier": "com.example.editorsample",
  "build": {
    "devUrl": "http://localhost:5173",
    "frontendDist": "../dist",
    "beforeDevCommand": "npm run dev",
    "beforeBuildCommand": "npm run build"
  },
  "app": {
    "windows": [{ "label": "main", "title": "Editor Sample", "width": 900, "height": 640 }],
    "security": {
      "capabilities": ["editor"],
      "csp": "default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self'; object-src 'none'; base-uri 'none'; frame-src 'none'"
    }
  },
  "bundle": { "active": true, "targets": "all" }
}
```

**src-tauri/src/lib.rs**

```rust
use tauri::ipc::CommandScope;

#[derive(Debug, serde::Deserialize)]
struct GreetingRule {
    locale: String,
}

fn validate_name(name: &str) -> Result<&str, &'static str> {
    let value = name.trim();
    if value.is_empty() || value.len() > 80 || value.chars().any(char::is_control) {
        return Err("invalid_name");
    }
    Ok(value)
}

#[tauri::command]
fn greet(
    scope: CommandScope<GreetingRule>,
    name: String,
    locale: String,
) -> Result<String, &'static str> {
    let denied = scope.denies().iter().any(|rule| rule.locale == locale);
    let allowed = scope.allows().iter().any(|rule| rule.locale == locale);
    if denied || !allowed || locale != "en" {
        return Err("locale_denied");
    }
    Ok(format!("Hello, {}!", validate_name(&name)?))
}

#[tauri::command]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn builder() -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default().invoke_handler(tauri::generate_handler![greet, version])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    builder()
        .run(tauri::generate_context!())
        .expect("Tauri startup failed");
}

#[cfg(test)]
mod tests {
    use super::validate_name;

    #[test]
    fn trims_and_bounds_names() {
        assert_eq!(validate_name(" Ada "), Ok("Ada"));
        assert!(validate_name("   ").is_err());
        assert!(validate_name("A\nB").is_err());
        assert!(validate_name(&"a".repeat(81)).is_err());
    }
}
```

**src/greeting.ts** in the bundled frontend. Call `showGreeting(element)` from the entry point.

```typescript
import { invoke } from '@tauri-apps/api/core';

export async function showGreeting(element: HTMLElement): Promise<void> {
  try {
    const greeting = await invoke<string>('greet', { name: 'Ada', locale: 'en' });
    const version = await invoke<string>('version');
    element.textContent = greeting + ' · ' + version;
  } catch {
    element.textContent = 'Greeting unavailable';
  }
}
```

Check the generated permissions in `src-tauri/gen/schemas` after the build. Keep the generated grant for `version`. Leave the generic grant for `greet` unused. Pass an unsupported locale and expect rejection. Try both commands from a separate preview context and require rejection. Exercise real IPC independently of the unit test.

Test the effective origin in both development and embedded builds. Review custom schemes, cross-frame restrictions and storage profiles in [architecture and isolation](architecture-and-isolation.md). A WebView label alone provides no storage separation.

## Access review

- Inventory all active files under `capabilities/`, inline entries, platform overrides, runtime-added capabilities, application permissions under `permissions/` and generated grants. A nonempty explicit selection in `app.security.capabilities` selects entries. Without that selection, files in the capability directory are enabled by default. Never use an empty array as proof of isolation.
- Add permissions to the selected capability. Use plain identifiers for app permissions and plugin prefixes for plugin permissions. Use a named permission set for repeated grants. Confirm generated names against the installed version.
- Treat grants from overlapping capabilities as cumulative. Apply applicable denies first. A matching `windows` entry covers **every** WebView in that window, even if `webviews` is also set. To isolate siblings use only precise `webviews` labels. Guard dynamic creation, navigation and label reuse.
- Keep remote access absent unless explicitly needed. For a reviewed exception use a dedicated WebView, exact HTTPS origin and narrow operations. Set `local: false` for remote-only entries. Check subframes, redirects and platform differences. A URL pattern cannot establish the integrity of rendered content.
- Scope plugin paths or URLs per operation. Examples of base paths include `$APPDATA`, `$DOCUMENT` and `$DOWNLOAD`. Prefer a dedicated subdirectory. Avoid recursive home, resource or drive-wide grants. Check [file access](files-and-network.md) for runtime scope expansion.
- Inspect `core:default` before using it. It includes event and window defaults. Event defaults include emit, emit-to, listen and unlisten. Grant only the operations the UI actually uses. For privileged workflows avoid accepting a frontend event as authorization.
- For mobile targets generate and inspect the mobile schema. Desktop examples with a platform filter deliberately omit mobile access. The accepted spellings are `macOS`, `windows`, `linux`, `iOS` and `android`.

## Authority

[Capabilities](https://v2.tauri.app/security/capabilities/) · [Target matching](https://v2.tauri.app/reference/acl/capability/) · [Permissions](https://v2.tauri.app/security/permissions/) · [Scopes](https://v2.tauri.app/security/scope/) · [Core grants](https://v2.tauri.app/reference/acl/core-permissions/) · [AppManifest](https://docs.rs/tauri-build/2.8.0/tauri_build/struct.AppManifest.html) · [CommandScope](https://docs.rs/tauri/2.13.0/tauri/ipc/struct.CommandScope.html)
