# Testing, diagnosis and version checks

## Version review

Use installed versions first. Inspect Cargo.lock, the package manager lock, target-specific dependency trees and `tauri info`. Verify Rust and JS compatibility per component. A major range is not evidence that a patch is installed. Check the [release index](https://v2.tauri.app/release/), [Tauri security advisories](https://github.com/tauri-apps/tauri/security/advisories), [official plugin releases](https://github.com/tauri-apps/plugins-workspace/releases) and [RustSec](https://rustsec.org/) for the actual dependency set. Check the security of the deployed WebView runtime independently.

Snapshot for reproducing documentation checks on 2026-12-12. Recheck before adopting a newer API or release. These versions need not share one minor number.

| Components | Reference versions |
|---|---|
| tauri, tauri-cli, @tauri-apps/api, @tauri-apps/cli | 2.13.0 |
| tauri-build | 2.8.0 |
| fs, dialog, shell, http | 2.8.0, 2.9.0, 2.6.0, 2.10.0 |
| store, clipboard-manager, notification, global-shortcut | 2.5.1, 2.5.0, 2.8.1, 2.4.1 |
| updater, deep-link, opener, process | 2.14.1, 2.6.3, 2.7.3, 2.4.0 |

Desk Notes also uses single-instance 2.5.5, notify 9.0.0, same-file 1.0.6 and rusqlite 0.44.0. See the [companion manifest](../examples/desk/Cargo.toml).

Check each target's highest minimum supported Rust version. [Tauri 2.13](https://v2.tauri.app/blog/tauri-2.13/) raised the minimum to 1.92. [fs 2.8](https://v2.tauri.app/release/fs/v2.8.0/) and [dialog 2.9](https://v2.tauri.app/release/dialog/) and [http 2.10](https://v2.tauri.app/release/http/v2.10.0/) require 1.94.

Investigate affected versions before relying on remote origin isolation ([tauri 2.11.1](https://github.com/tauri-apps/tauri/security/advisories/GHSA-7gmj-67g7-phm9)), cross-WebView channel isolation ([tauri 2.11.6](https://github.com/tauri-apps/tauri/security/advisories/GHSA-w28w-mhc8-qvjv)), file scopes and open flags ([fs 2.7.0](https://v2.tauri.app/release/fs/v2.7.0/)), or strict updater signing ([CLI releases](https://v2.tauri.app/release/@tauri-apps/cli/)). These are historical fix points. Check for later advisories.

## Test in layers

1. Inspect scripts and resolved dependencies first. Use the existing frontend type checks, tests and production build. With an established Cargo lock run `cargo fmt --check`, `cargo check --locked`, `cargo test --locked` and `cargo clippy --locked --all-targets` from the native project. Use the intended target/features. Review lock changes instead of silently rewriting them.
2. Unit test policy and DTOs independently. Cover malformed input, overflow, oversized data, stale ownership, cancellation, concurrent state changes, filesystem errors and failed saves. Use a disposable temporary root. Avoid live credentials, public endpoints or real user files.
3. In frontend tests use `mockIPC` and `clearMocks` from `@tauri-apps/api/mocks`. Assert the exact command and payload. Simulate rejection, disconnection and component cleanup. A mock cannot verify ACLs, OS permissions, resource paths or signing.
4. Generate the project's schemas via a trusted build. Validate configuration against the matching CLI and each active capability against the generated target schema. Inspect the final merged configuration and features for both debug and release.
5. Exercise the installed application. Use [WebdriverIO or tauri-driver](https://v2.tauri.app/develop/tests/webdriver/) on supported targets. Keep embedded test servers and privileged testing plugins out of production. Use manual checks on unsupported configurations. Record which platform and build produced each result.

For the example package, check registration in the host and the explicit desk handler list as well as manifests and capabilities. The standalone checker validates the Desk Notes development origin, packaged asset directory, build hooks, entry URL, manifest attachment, builder registration, direct TypeScript calls, routed argument keys, the arguments and return types of all nine Desk Notes Rust commands, both Stamp declarations, the typed checkpoint response and known dynamic dispatch sites against the sample command contract. These static checks expect the shipped source layout and do not parse arbitrary TypeScript. Update the contract and its negative tests when intentionally changing the call structure. They cannot establish effective runtime policy or replace a WebView run. Use the actual Desk Notes handler with MockRuntime to decode `commit_note` and test missing, null, malformed and valid optional arguments where applicable. Keep user dialogs behind a test admission guard. Compare the Rust and TypeScript view declarations and verify the actual serialized response, including `volatile`, `needs_picker`, `degraded`, `stamp`, `operation` and picker status. Verify the `Pulse` fields, including `delivery` and `wrap_revision`, through a nonempty native queue. Test normal and slow menu polling with edits, repeated Quit around a pending Save, late busy after an unanswered picker probe, manual Workbench retries and a late response from an earlier generation. Test missing storage information after a successful checkpoint, a lost picker or switch receipt, a still-open dialog, reordered preference requests and an old selection. Test a v3 profile upgrade and compare bytes after resuming a draft beginning with U+FEFF. Exercise Save before and after the preceding delivery acknowledgement with both new and unchanged text. Race an older scan against a direct save. Check malformed checkpoint tuples, interrupted export followed by a new destination, and development or production source drift in an isolated configuration copy. On Linux validate the packaged Desktop Entry with `desktop-file-validate` and open multiple test documents from the shell.

## Minimum scenario matrix

| Area | Expected positive path | Also require |
|---|---|---|
| App ACL | Editor can greet in the allowed locale | Reject unsupported locale, separate preview and, when the product uses multiwebview, a sibling inside the editor window. |
| Documents | Native selection returns bounded text | Cancel, stale ID, external edit, directory drop, symlink change, read-only path, full disk and unauthorized sibling. |
| Render | Allowed local image loads in a release build | Check fs and asset separately after drops. Linux audio/video are a separate case. No active HTML, unwanted navigation or private files. |
| Network and shell | Approved endpoint or fixed sidecar operation succeeds | Deny unapproved hops and excess bytes. Inspect actual argv, cwd and a test variable. Require rejected calls only for a strict wrapper. Check cancellation and output caps. |
| IPC | Directed notification arrives once, progress stays ordered | Different explicit target gets nothing. Any may receive. No listen grant means subscription fails. Complete once. No stale listener, worker panic or privileged action on a synthetic event. |
| Runtime | Open, focus and close repeatedly on Windows | Restore hidden and minimized windows. No deadlock, duplicate window, lost tray exit or replay of a deep link. |
| Update | Valid signed candidate, saved state and successful restart | Check alone never installs. Reject invalid signatures, mismatched versions, downgrades and failed saves. |
| Mobile | Fresh install, resume and explicit OS permission | Denial and unavailable plugins degrade gracefully without leaking data. |

## Diagnose without widening access

| Symptom | Inspect first |
|---|---|
| Command missing or promise rejected | Exact registration and command casing, argument names, nested Serde format, error branch, current origin and caller. |
| Permission denied | Actual command ID, selected capability, window versus WebView, merged grants, denial rules, runtime scopes and OS controls. |
| State failure or hang | Exact managed type, lock held across await, blocking tasks, window creation thread and cancellation. |
| Blank development view | Vite port, hook, dev URL, CSP, HMR and devtools errors. |
| Blank packaged view | Generated static output, relative asset paths, CSP, client router, resource bundle and missing runtime. |
| Target build fails | Rust version, installed targets, toolchain, native SDKs, feature gates and plugin platform support. |
| Update unavailable | Channel, version comparison, target key, feed format, endpoint status, key and artifact pairing. |

## Maintain the guides

Run `python3 scripts/check_examples.py` and `python3 scripts/test_examples.py` from the skill folder with Python 3.11 or newer. Both work offline with the standard library. The checker reads the guides as text. It checks local links, JSON and TOML, selected Rust and TypeScript contracts and the expected inventory. A full config must supply its own application ID. Only the five designated fragments receive a synthetic ID for schema validation.

The suite tests valid examples and modifies copies of examples in memory. The `CASES` list in [test_examples.py](../scripts/test_examples.py) defines the mutations. Each entry must have a unique label and a registered test. It covers the app manifest, handler, invocation names, caller guard, capabilities, asset and HTTP policy, sidecar, updates, progress, activation, desktop ACLs, plugin scope and the Windows installer overlay. These checks are specific to the examples. They cannot establish runtime isolation or parse arbitrary Rust or TypeScript programs.

Optional checks for the full release with the sibling `demo` folder use Python `jsonschema` and local schema files. After installing the pinned npm dependencies, building all four frontends and running their desktop test suites, use the following command from the skill folder.

```sh
python3 scripts/check_examples.py --demo ../demo --workbench ../workbench --desktop ../desktop --inspector ../inspector --built --schema ../demo/node_modules/@tauri-apps/cli/config.schema.json --acl-schema ../demo/src-tauri/gen/schemas/desktop-schema.json
```

`--demo` also compares all 13 Rust and five TypeScript examples with their compiled fixtures. `--schema` accepts a self-contained [Tauri 2 config schema](https://schema.tauri.app/config/2). `--acl-schema` validates the active demo capability against its generated desktop schema. Other plugin examples need their own target schemas and native tests in a project using those plugins.

Use `--workbench` to compare eight companion files, inspect its window and build settings and validate its generated desktop capability when using `--schema` and `--built`. The latter flag requires the actual built entry pages. Run `python3 test_companions.py` at the full archive root after all four frontend builds. Use `--desktop` to compare thirteen Desk Notes source and configuration files, verify its grants and validate the generated capability with `--built` and `--schema`.

With `--workbench` and `--inspector`, verify automatic creation of main and, for Inspector, preview. The bundled hosts rely on startup creation. Allow the default or explicit true. A project that builds its own windows needs its own startup test.

The standalone checker also verifies Workbench manifest attachment, its four handler registrations, each command’s Rust signature, local grants and bridge arguments including `onProgress`, `ticket`, `retireEdit` and `retireRun`. In `workbench/src-tauri` run `cargo test --locked grants::` and `cargo test --locked --features tauri/custom-protocol grants::`. Both use the production registration with MockRuntime. Check that the local owner can stop an active job with the exact key `id`, while a preview WebView or remote origin cannot. An idle job must return `inactive` for a valid ID and reject `jobId` during argument decoding. A matching field on a progress message is insufficient to validate a command parameter. Reject a jump in either ticket counter atomically and ignore a foreign first progress message. Expect local reads and edits to succeed, an unlisted WebView and remote origin to be rejected by the ACL, and an incompatible progress key to be rejected before starting work.

In `desktop/src-tauri` run `cargo test --locked grants::` and `cargo test --locked --features tauri/custom-protocol grants::`. Both use the same `register` function and generated context as Desk Notes with Tauri MockRuntime and a temporary profile. Check local main access, rejection of preview and a foreign origin by the ACL, and `asNew` reaching the save handler without a selected file. Run a real WebView separately for platform acceptance.

Use `--inspector` to compare ten host, plugin, guest and test sources, validate the capability against the generated schema and check the two WebViews. The Windows overlay is checked with the Desk Notes config in memory.

For Workbench, lose a send failure response or deliver it late and assert the next click starts exactly one job. Fail the watchdog read by rejection and by timeout. Count plain reads after confirmed idle and verify that progress stays below 100 until a successful result. As controls, return an older counter, a foreign active worker and a delayed successful terminal reply.

Delay an edit across a React remount. Deliver it before the new read, between that read and the next click, and after the next click. Check that the two edits have distinct tickets. If the first was retired before admission, the UI must say it was not applied. Repeat the test with a different note and an unavailable read.

Remount the same React page before admission. Delay the original cancellation or status probe across the next click. Require consecutive distinct tickets and verify the replacement job completes. Cancel the reconciliation or unmount again and verify no background launch occurs. Delay the detached job read by 2.7 and 4 seconds. The second manual attempt must have enough time to start one job when the slot is idle.

When testing Workbench, simulate a permanently missing progress index separately from ordinary out-of-order delivery. After `receiver_closed`, have the test backend handle `onProgress: "snapshot"` and return `activeJob` and `progress` from the status read. Check the percentage before sending the final result. Test late delivery independently and ensure that repeated jobs do not grow the callback registry.

## Embedded IPC and native verification

When a test links the app’s startup code, use `tauri::generate_context!(test = true)` for the additional test context. On macOS, a second development context can otherwise embed the app’s Info.plist twice and cause a duplicate `_EMBED_INFO_PLIST` symbol. Keep `tauri::generate_context!()` in the app entry point.

In the ACL demo build the frontend before testing the custom protocol. Run `cargo test --locked` and `cargo test --locked --features tauri/custom-protocol --lib` in `demo/src-tauri`. The first uses the configured local Vite origin. The second uses the platform app origin and requires denial of the old dev origin. Include a separate preview in both cases. See [origin decisions](architecture-and-isolation.md). Keep the test URLs aligned with the actual application configuration. Never broaden capabilities to make a test origin work.

On a graphical desktop run `cargo run --locked --example native_smoke --features tauri/custom-protocol` with Vite stopped. This separate test executable reuses the app builder and probes two live WebViewWindows. It checks all six visible responses, clicks the retry buttons and checks fresh results. It fails on missing windows, transport failures, unexpected denials or timeout. It has no WebDriver server or extra IPC permissions. The test binary uses the example dependency graph and does not replace signed install tests.

The full archive includes a three-OS CI workflow. Record actual job results separately from static checks, mocked IPC, native builds and manual WebView checks. Recheck the scenario matrix after changing privileges, versions or platform support.

[Testing](https://v2.tauri.app/develop/tests/) · [Mocks](https://v2.tauri.app/develop/tests/mocking/) · [CLI](https://v2.tauri.app/reference/cli/)

See [dependency triage](supply-chain.md), [profiling](performance.md) and [native E2E](native-e2e.md) for operational checks.
