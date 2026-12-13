# Mobile lifecycle, document handoff and release

Start with [target setup](project-setup.md), [Tauri mobile plugins](https://v2.tauri.app/develop/plugins/develop-mobile/) and [mobile file associations](https://v2.tauri.app/learn/mobile-file-associations/). Check platform support per plugin, including minimum OS and Rust versions. The four full-package companions target desktop. The portable [delivery tests](../examples/metrics/mobile_queue.rs) run on a host without a phone and do not compile Kotlin or Swift.

## Integrate a host

- Keep shared core logic outside window creation. Use the generated mobile entry point on the library's `run` function, retain the library crate types required by the scaffold and gate desktop-only dependencies, plugins, features, capabilities and imports together. Inspect merged Android and iOS config and the generated native projects. Keep the bundle ID and application ID stable.
- Initialize Android and iOS projects only when needed. Use the project's CLI, e.g. `npm run tauri android dev` or `npm run tauri ios dev`. Use a trusted network for device HMR, verify the host and firewall and remove debug network exceptions before packaging. Use an emulator or simulator for rapid feedback and a physical device for provider grants, permissions, memory and signing.
- A Tauri permission, a platform declaration and current user consent are independent. On Android check manifest permissions, intents and runtime decisions. On iOS check usage descriptions, entitlements and the provisioning profile. Request the narrowest access at the moment of use. Denial or revocation should leave a working document picker or cancellation path.

## Deliver once to a live owner

1. Configure `bundle.fileAssociations` with tested MIME types and platform type identifiers. Inspect generated intent filters and document declarations. On supported targets capture `RunEvent::Opened` early. When integrating an Android native plugin, consider `onNewIntent` and avoid independently importing the same request twice. Validate the incoming scheme, type, count, byte limit and user intent. Never forward a raw URL list globally.
2. Assign a unique native request ID and retain the actual grant in core. Queue it until the authenticated editor attaches. Use a bounded queue and a wake signal without document contents. Register the wake listener before draining the initial state, and serialize drains. Consume only after successful import or explicit rejection. A lost wake should be recoverable by another drain.
3. Bind each in-flight ticket to its editor instance and generation. Revoke on owner change or OS permission loss. Call detach before replacing an owner. The surrounding native controller is responsible for caller authentication and grant checks. After detach reject late results and recheck grants before reissue. The test model coalesces pending duplicates, accepts eight pending IDs, and signals overflow. It assumes IDs never repeat within a process. For redelivery after completion keep an expiring acknowledged-ID set when the provider exposes stable event identities.
4. On pause save a bounded private checkpoint without depending on a later shutdown hook. Stop or suspend expensive work and drop unused native resources. On resume recheck permission, content identity, endpoint reachability and outstanding operations. After process death rehydrate validated application state. Reacquire access if the previous permission expired. Never infer a live grant from a recorded URI.

| Platform | Read and write contract |
|---|---|
| Android | A `content://` URI is a provider reference. Use the platform resolver or a plugin supporting the URI. Respect flags and stream limits even if reported size is absent. Request persistable access only when offered and needed. Release it on removal. Test revoked grants and cloud providers. A stream may lack seeking or atomic replacement. |
| iOS | Distinguish an imported sandbox copy from open-in-place access. Where security-scoped access is required, pair successful acquisition with release on all completion and cancellation paths. Coordinate shared document writes with the provider. Check file protection while locked and handle stale bookmarks. |

Do not reuse the desktop temporary-sibling policy for arbitrary providers. Offer export to a new document when a safe replacement contract is missing. See [Android documents](https://developer.android.com/training/data-storage/shared/documents-files) and [Apple security-scoped access](https://developer.apple.com/documentation/foundation/url/startaccessingsecurityscopedresource%28%29).

## Tauri 2.13 activity and plugin context

On Android a foreground service can keep the process alive after the last activity disappears. For [ActivityRequested](https://v2.tauri.app/blog/tauri-2.13/) bind a new window to the supplied `activity_id` using `WebviewWindowBuilder::activity_id`. Assign a distinct trusted label, match explicit permissions and avoid duplicating global state. This lifecycle event is separate from document delivery.

For UI operations use `PluginHandle::run_mobile_plugin_with_webview` or its `_async` variant with the actual invoking WebView. In Kotlin resolve `presentingActivity(invoke)` and in Swift use `invoke.presentingViewController()`. Reject missing context, handle `ORIGIN_UNAVAILABLE` and never redirect an old camera, document or authentication result to a new owner. Register native handlers using the generated package/class names and match DTO fields and error codes in both directions. Run UI work on the appropriate platform thread.

On Android, serialize contextual `startActivityForResult` and `startIntentSenderForResult` requests per activity and kind. When a request of the same kind is already active, handle `RESULT_PENDING` by preserving the first request and deferring the next. If the origin disappears before completion, discard the stale result and offer a deliberate retry from the current owner.

## Device and distribution checklist

- Android: exercise back navigation, rotation, multi-window, denied permission, offline provider, process kill, relaunch via share/open and the service-only path. Check native libraries and ABI packaging for required 16 KB page support. Confirm the application ID, increasing version code, SDK levels and [upload signing](https://v2.tauri.app/distribute/sign/android/). Build the [AAB](https://v2.tauri.app/distribute/google-play/) for an internal track. Verify the installed split APKs and distinguish the upload key from the Play app signing key.
- iOS: test app switch, keyboard, safe areas, orientation, background eviction, locked device, Files provider and denied access. Match the team, bundle ID, capabilities, distribution certificate and [profile](https://v2.tauri.app/distribute/sign/ios/). Archive on macOS, validate the build number and package, exercise TestFlight and upgrade an existing profile before [submission](https://v2.tauri.app/distribute/app-store/).
- Record OS, device, WebView version, artifact digest and outcome for each run. Keep signing identities out of the repo. Use platform distribution channels for mobile releases.
