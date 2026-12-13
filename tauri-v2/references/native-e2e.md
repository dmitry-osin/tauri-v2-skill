# Native desktop E2E

## Decide what the test proves

A command unit test checks business logic. A mocked JS transport checks serialization and UI decisions. Tauri MockRuntime can exercise actual command dispatch and capabilities against supplied origins. Only a native app test starts the target system WebView. An installed-package test additionally exercises packaging, permissions, OS handlers and upgrade state. Keep results separate.

## Full archive test sequence

Use a disposable graphical account with the target platform prerequisites. Check out the full archive in a clean directory, install the pinned npm dependencies and build the frontend in each companion. For Linux CI use a private virtual display and session bus, for example `xvfb-run -a dbus-run-session -- node e2e.mjs embedded` from `inspector`. A headless browser does not exercise the native bridge.

1. In `demo/src-tauri` run `cargo run --locked --example native_smoke --features tauri/custom-protocol` with Vite stopped. The ACL sample checks one allowed greeting, a version, a scope rejection and three denied preview requests, then checks fresh results after retry.
2. In `inspector` run `node e2e.mjs dev`. It owns a loopback Vite server on port 5203, requires that port to be free and closes the server in a finally block. The test binary rejects a mismatched runtime mode. Repeat with `node e2e.mjs embedded`, which uses the built frontend. Do not serve arbitrary pages on a trusted dev origin.
3. The [test-only Rust executable](../examples/metrics/native_smoke.rs) uses the same builder as the sample, checks two labeled windows, reads visible results through `eval_with_callback` and clicks retry. Only known literal labels enter its script. Each window must produce replacement DOM nodes with the exact outcomes. An IPC transport error, missing window, wrong mode or timeout fails the scenario. Keep a job-level timeout as a final bound. No test server or UI automation command is added to the shipped app.
4. These examples exercise native IPC with DOM probes. A scripted DOM click does not test physical pointer routing, accessibility, file dialogs, OS installer integration or privileged prompts. Add a separate installed run using the [release matrix](production-packaging.md).

## Driver coverage

For user-like interactions consider the [Tauri WebDriver guide](https://v2.tauri.app/develop/tests/webdriver/) and [CI guide](https://v2.tauri.app/develop/tests/webdriver/ci/). Select a provider before promising OS coverage.

- Direct `tauri-driver` on Windows uses a compatible Edge driver. Verify WebView2 runtime compatibility. On Linux use the WebKit GTK driver matching system WebKitGTK and a display. Direct desktop operation covers Windows and Linux.
- For macOS evaluate the WebdriverIO Tauri service with its embedded WebDriver plugin. Compile the plugin only into isolated test builds. Verify that enabling an ordinary production feature cannot start a server. Bind automation locally, limit network exposure, run without production credentials and remove temporary profiles.
- Use role or stable test IDs, wait for an observable condition, and pair each action with a positive outcome and a denied case. Retry only transient setup failures. Record mode, architecture, WebView version, hashes and redacted diagnostics. Report unsupported and skipped tests explicitly.

## Installed matrix

Start from an empty profile then a seeded previous version. Verify shell launch, secondary launch, Unicode path, denied preview access, concurrent edit, save conflict, crash recovery, offline startup, tray fallback, DPI switch and quit during work. Test cancel and retry, upgrade, failed verification, preservation of user files and uninstall. Use the signed package in a clean VM and record results per OS. Do not elevate the app to make tests pass.
