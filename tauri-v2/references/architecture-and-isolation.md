# Architecture, trust boundaries and WebView isolation

## Map the operation

Begin with one user action and identify the authority needed at each step. The [core process](https://v2.tauri.app/concept/process-model/) owns application state, the native event loop and system integrations. A WebView renders UI with a system engine. Do not infer access isolation from process count. Keep the event loop responsive. Use a single managed service per resource, short critical sections and bounded background work. Marshal UI-only operations to the proper thread via `run_on_main_thread` when the API requires it.

Example for a document preview:

| Step | Check in Rust | Independent negative test |
|---|---|---|
| Open | A trusted editor action selects a file through a native workflow. Record an opened handle or a secure resolver, owner and generation. | Cancel leaves no new handle or persistent access. |
| Render | Produce sanitized text or an approved image representation. Bound bytes, dimensions and work. | Reject stale or unrelated IDs before reading. |
| Deliver | Authorize the real WebView and document generation. Use a response or private channel. | A different view receives neither the bytes nor a usable resource URL. |
| Navigate or close | Invalidate outstanding IDs and results. Cancel work and remove listeners. | Reusing a label cannot resume a previous owner's work. |

Read [command permissions](capabilities-reference.md) before registering a handler. The normal [Brownfield pattern](https://v2.tauri.app/concept/inter-process-communication/brownfield/) suits a trusted bundled frontend. The optional [Isolation pattern](https://v2.tauri.app/concept/inter-process-communication/isolation/) inserts an isolated application layer for inspecting IPC messages before they reach the core. Keep that layer tiny, locally built and independently reviewed. Test compatibility with frontend tooling, CSP and each IPC format. Keep Rust authorization, sanitization and browser storage policies in both designs.

## Four independent decisions

1. **Content.** Keep untrusted HTML out of the editor document. Render plain text by default. When rich content is required sanitize the final output, reject active navigation, frames, unsafe URL schemes and unexpected resources. See [files and content](files-and-network.md).
2. **Navigation.** Configure `WebviewWindowBuilder::on_navigation` for allowed top-level destinations. Decide new-window requests separately with `on_new_window` and deny by default. Route an explicitly approved external URL to a scoped opener only after validation. Apply these policies before the initial load. For centrally managed webviews consider a Tauri plugin navigation hook. Test redirects, popups, downloads, app links and reloads separately. A navigation handler is not a subresource firewall.
3. **IPC.** Check the union of grants for the real label and origin. Tauri 2.13's [local URL classification](https://docs.rs/crate/tauri/2.13.0/source/src/webview/mod.rs) includes registered application protocols under platform-specific rules. A custom scheme serving arbitrary active documents must never inherit privileged app access. Prevent such navigations in the editor and provide no privileged commands to the preview. [Remote capability guidance](https://v2.tauri.app/security/capabilities/) specifically warns that Linux and Android cannot reliably distinguish IPC from an embedded iframe and its host window. Keep untrusted frames out of privileged views on every platform.
4. **Browser storage.** Command ACLs do not separate cookies, localStorage, IndexedDB, caches or sessions. A second WebViewWindow using the same origin and profile can share browser data. Avoid storing secrets in web storage. Test with disposable markers before relying on separation.

Use a restrictive [CSP](https://v2.tauri.app/security/csp/) for every packaged page. Allow only the actual IPC and resource schemes used on the target. Avoid disabling Tauri's asset CSP modification. Keep HMR and dev server exceptions restricted to development. Avoid global JS injection, generic evaluation of document strings and creation of privileged windows from untrusted JS.

## Browser profile selection in 2.13

Use [profileIdentifier](https://v2.tauri.app/reference/config/#profileidentifier) or `WebviewWindowBuilder::profile_identifier` for separate supported profiles. The value is 16 bytes, typically a UUID encoded as a byte array. Persist distinct IDs deliberately for persistent profiles. Do not regenerate the editor's ID on every launch. The earlier `dataStoreIdentifier` is deprecated. Avoid mixing a nonpersistent session and an intended persistent profile.

| Platform | Decision |
|---|---|
| Windows | Require WebView2 Runtime 101+ for this field. Older runtimes ignore it. Test runtime support, storage markers and separate data directories when browser arguments differ. |
| macOS 14+ and iOS 17+ | Use separate named website data stores. Validate behavior on the minimum supported OS. |
| Linux, Android and unsupported runtime versions | Do not depend on this field. If isolation is mandatory, render inert data without an active untrusted document or decline the feature on that target. |

On startup, test an approved session and a separate unprivileged session. Set a synthetic marker and a disposable cookie for a controlled test origin in one. Verify availability in the intended profile and absence in the other, including after reload and restart. Test logout, profile removal and data migration with test accounts. Avoid clearing shared browsing data indiscriminately. Check command denials independently.

## Development, packaged origin and configuration

- [Platform overlays](https://v2.tauri.app/develop/configuration-files/) follow JSON Merge Patch. Object members merge, arrays replace entirely and a null patch member removes the key. An overlay with one window replaces the whole window array. Removing `app.security.capabilities` can reinstate default file discovery. Explicitly review the effective grants after any override. Never assume an empty array denies everything.
- Inspect base config, target overrides, CLI `--config` inputs, runtime-created windows, dynamic capabilities and Cargo features. Record the effective app identity, data directory, active capability IDs, window labels, initial URLs, CSP and plugin settings. Compare development and release. Generated schemas describe accepted inputs. They do not prove which window received a permission.
- For local static assets the default production app origin is `tauri://localhost` on Linux/macOS and `http://tauri.localhost` on Windows with the default scheme. Account for `useHttpsScheme`, custom origins, remote frontend distributions and Android hostname overrides. For development take the actual `devUrl`. Do not infer origin from debug assertions. A debug binary can embed the frontend.
- Changing [useHttpsScheme](https://v2.tauri.app/reference/config/#usehttpsscheme) changes browser storage location on applicable targets. Changing `identifier` can change native application directories. Test in-place upgrades with disposable old data, export through a trusted old build when needed and provide a rollback plan.
- On Linux, Tauri 2.13 includes `pacman` in `bundle.targets: "all"`. List the intended formats explicitly for a controlled release. Review the [2.13 release notes](https://v2.tauri.app/blog/tauri-2.13/) before enabling new targets.

## Window choices

Use separate WebviewWindow instances for the stable two-window example. A single native window with several child WebViews is a different test. [Window::add_child](https://docs.rs/tauri/latest/tauri/window/struct.Window.html#method.add_child) is desktop-only and requires `unstable`. Do not add that feature to a stable project solely to satisfy a generic test checklist. When the application uses child views, test exact sibling labels and the containing window grant independently.

[WebviewWindowBuilder](https://docs.rs/tauri/2.13.0/tauri/webview/struct.WebviewWindowBuilder.html) · [Test matrix](testing-and-versions.md)
