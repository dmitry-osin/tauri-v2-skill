# Review dependencies and release evidence

## Identify what actually ships

1. Review the lockfile diff, registry config, path and Git sources, build scripts, npm lifecycle hooks, macros, native libraries and CLI downloads. Establish the trust boundary before building unfamiliar code. Preserve lockfiles. Run `cargo metadata --locked --format-version 1` and `cargo tree --locked -d`. Record the actual target and features, then inspect `cargo tree --locked -e features --target <triple>` and `cargo tree --locked --target <triple> -i <crate>@<version>` with matching feature arguments. Check build, dev and runtime edges separately. Target-specific packages may require additional downloads.
2. For npm use `npm ci --ignore-scripts` for these pinned samples. If a reviewed package needs installation hooks, enable only the required operations in an isolated build. Inspect `npm ls --all` and `npm explain <package>`. Compare the full dependency graph with runtime assets. Build-only code can change a distributed app. Do not dismiss a finding solely because it is labelled dev.
3. Run formatter, strict TypeScript, unit and [native tests](native-e2e.md). In these workspaces run `cargo clippy --workspace --locked --all-targets -- -D warnings` with the pinned toolchain. Check supported feature combinations individually. A universal all-features build can mix mutually exclusive backends. Linting is independent of advisory scanning.
4. Check [RustSec](https://rustsec.org/) with `cargo audit --file Cargo.lock --json` and the configured npm registry with [npm audit](https://docs.npmjs.com/cli/v11/commands/npm-audit/) using `npm audit --json`. Use an approved registry for private metadata. Review which package information leaves the runner. Save the raw reports privately. An unavailable service, stale database, unsupported registry or malformed report means the scan is incomplete. Keep the failing exit code when saving output.
5. Check Tauri, plugin, WebView2, WebKitGTK and WKWebView advisories, installer tooling, OS libraries, bundled sidecars and native SDKs. Inventory code downloaded by bundlers separately. Lockfile scans cannot establish WebView patch level or actual runtime reachability.

## Triage and fix

| Observation | Evidence and action |
|---|---|
| Affected version | Map advisory ID, exact dependency path, target, feature and affected operation. Upgrade the narrowest compatible owner, compare grants, rebuild and rescan. |
| Informational or unmaintained | Distinguish loss of maintenance from a confirmed vulnerability. Record the parent, replacement or upstream plan, owner and review date. Revisit before a release. |
| No patch | Remove the affected feature or isolate the operation where practical. Describe residual exposure. Give any accepted exception an owner, expiry and retest. Never add blanket ignores. |
| Lockfile includes an inactive path | Prove absence using the resolved graph and artifact for each supported target. Keep the finding visible for other builds. |

Avoid automatic breaking upgrades such as forced npm audit fixes. Exercise migrations and repeat permission denials, installer checks and profiling after dependency changes.

## Reproducibility and CI

Use pinned actions by reviewed commit, minimal permissions, checkout without persisted credentials and clean ephemeral workers. Do not expose release secrets to pull requests. Run scans in a separate job. Keep confidential package metadata out of public reports. The full sample checks public lockfiles, archives reports even on failure, and keeps Linux size and timing results separately. It does not sign or publish production software.

Record the source revision, target triple, build profile, toolchain versions, enabled features, WebView version, lockfile digests, scanner database revision or snapshot hash, UTC time and artifact hashes. Keep only the intended reports. Exclude signing keys, environment dumps, paths to user data and raw crash reports. Verify reproducibility on an independent host with the same inputs. Packaging timestamps and signatures can change bytes. Investigate differences before claiming a reproducible binary.
