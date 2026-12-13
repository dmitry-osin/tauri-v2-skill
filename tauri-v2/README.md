# tauri-v2 1.5.20

Start with [SKILL.md](SKILL.md). Use [the reference index](references/README.md) to choose individual topics. The complete access-control example combines a Vite shell, Rust commands, an application manifest, permissions and a TypeScript caller. Other snippets illustrate independent features. Check the dependencies and target platform before combining them.

Keep the folder intact when using the skill in a local project. No installation hook is required. The optional offline checker is described in [testing and versions](references/testing-and-versions.md).

Original package 1.0.1 · MIT as declared by the supplied package. Revision 1.5.20 by Dmitry Osin. Documentation reviewed 2026-12-12.

## Changes in 1.5.20

- Use test contexts to avoid embedding Info.plist twice in macOS test builds.
- Wait for Tauri’s Ready event and both page loads before checking IPC in the native tests.

## Changes in 1.5.19

- Reconcile an edit still in flight across React remounts on the same page. Keep new edits disabled until the read covers the old ticket. Report a missed change without repeating it automatically.
- Increase the next manual read deadline for a timed-out detached job. Keep the deadline with that ticket and discard stale responses after cancellation or unmount.
- Derive the mutation inventory from the test registry. Check registration, label uniqueness and any count published in the testing guide.

## Changes in 1.5.18

- Switch Workbench to snapshots after an unconfirmed outcome with an open stream. Handle an already disconnected key without binding it again.
- Pause progress reads on confirmed idle. Recover after a failed status check without reporting a successful result.
- Reconcile an outstanding launch ticket before starting work on a remounted React page. Keep the two sides of the example together.

## Changes in 1.5.17

- Fall back to read-only job progress snapshots after a channel send error or confirmed silence. Update both halves of Workbench together.
- Treat malformed unit acknowledgements as unconfirmed. Verify picker, close and wrap state before advancing. Restore cancellation controls on a bad reply.
- Check automatic creation of the Workbench and Inspector windows in the full package.

## Changes in 1.5.16

- Accept a fresh menu action after a cancelled dialog while the prior delivery awaits acknowledgement. Coalesce clicks during the dialog.
- Preserve the export verification prompt when a reply violates the unit return contract.
- Resume live progress and enable manual cancellation after an inconclusive cancellation check.
- Reuse one progress channel per Workbench page. Update the Rust sender and TypeScript receiver together.

## Changes in 1.5.15

- Detect parent directory replacement, report polling mode and retry native monitoring with backoff.
- Keep an uncertain export visible across background operations. Preserve a late save refusal only after matching the retired revision.
- Require automatic creation of the single main window in Desk Notes. Check the watch status in both IPC types.

## Changes in 1.5.14

- Keep one new explicit Save behind a delivered Save until the earlier acknowledgement arrives. Check the current document and text again before writing.
- Match file observations to revisions and require a complete draft receipt. Keep an unrelated destination intact on a late export.
- Check the Desk Notes development origin, packaged asset directory and both build hooks in the standalone package.

## Changes in 1.5.13

- Let Desk Notes keep dispatching drafts during slow menu reads. Give menu, operation receipts and Workbench snapshots independent adaptive deadlines.
- Pair the new client and host. Allow a new manual selection to retire exactly one uncertain picker number. Keep the pending Quit ID and clear intervening actions on repeated Quit.
- Validate the nine command return types, the nested Stamp on both sides and the typed checkpoint result in the compact examples.

## Changes in 1.5.12

- Extend adaptive read deadlines to startup, close and picker recovery. Retire queued native document commands after a switch.
- Preserve the known BOM across saves. Interpret ambiguous prefixes only when reading a file without format metadata.
- Exercise the real encoder in the profiler. Check LF and CRLF builds, the frontend budget and the bundled UI before packaging.

## Changes in 1.5.11

- Retry slow document snapshots with adaptive deadlines. Keep a single active document decision and check its receipt. Reject stale queued Open and New actions.
- Allow only one outstanding wrap button request. Keep typing available. Apply a flag and its revision together and ignore stale or invalid updates.
- Escape literal leading U+FEFF in editable external files. Account for the extra three bytes in the file limit. Follow the [file and recovery conventions](references/document-workflow.md) when reusing the example.

## Changes in 1.5.10

- Upgrade the Desk Notes host and UI together. Keep a separate profile copy before migrating to SQLite schema 4. Older builds cannot open this schema.
- Track the BOM separately from draft contents. Use byte inference only for legacy rows. Show uncertain storage explicitly.
- Probe lost Open, incoming and dirty New replies under the native guard. A delayed user decision has no deadline. Validate numbered menu deliveries before dispatch.
- Compare the wrap revision before applying a preference. Keep input available during preference writes. Drop invalid progress before updating the Workbench high-water mark.

## Changes in 1.5.9

- Continue pending checkpoints after a confirmed Save As or a retired New. Keep conflicts separate when another document actually opened.
- Pair the new Desk Notes UI and core. Reconcile a lost picker reply under the native guard. Never time out the user's decision.
- Check recovery writes for side effects on other rows. Validate the Desk Notes response fields on both sides of IPC.
- Accept sequential Workbench tickets and verify both counters before advancing either. Bind progress and cancellation to the original launch.

## Changes in 1.5.8

- Resume pending draft work after manual reconciliation and a cancelled dialog. Distinguish an exported file from a session-only draft.
- Reject extra row changes during preference and placement writes. Test draft contents and line endings after reopening.
- Pair the new Workbench client and Rust host. Reconcile lost edit and job replies by request number without repeating the action. The persisted session format is unchanged.
- Verify all nine Desk Notes command signatures and exercise argument decoding with the registered handlers.

## Changes in 1.5.7

- Publish a confirmed switch before processing a new close request. Preserve a matching exported draft across late receipts.
- Carry remaining retries across verified close fences. Attribute each busy response to the text actually sent.
- Track pending wrap confirmation independently of file failures.
- Check command-specific Rust parameters and exercise active cancellation and denied callers in MockRuntime. Offer manual cancellation retry on timeout.

## Changes in 1.5.6

- Bind independent export to the visible action. Track receipt reads per operation and refresh wrap state after lost replies.
- Probe a lost close result through the same native worker guard and revision fence. Keep editing frozen while the decision is unresolved.
- Validate preference and geometry keys. Verify writes by column name inside transactions.
- Check Workbench manifests, handlers, permissions and payloads, with allowed and denied calls in both protocol modes.

## Changes in 1.5.5

- Reconcile missing clean New replies without replaying the switch or timing out discard prompts.
- Preserve independent export through queue delays. Ask for a new decision on ambiguous menu delivery.
- Count busy retries separately for each snapshot. Clear old file errors when the next file save is confirmed.
- Validate the manifest attachment and IPC payloads. Test the Desk Notes registration with allowed and denied calls in both protocol modes.
- Document close priority, cancellation and pending menu commands.

## Changes in 1.5.4

- Distinguish draft receipts from file saves. Apply the same checks to menu and button actions. Keep later edits in the draft and preserve file errors after a successful checkpoint.
- Coalesce pending timers. Limit automatic busy retries for each snapshot and allow explicit recovery.
- Validate nullable integer line-ending metadata. Verify inserts and cleanup inside SQLite transactions, including ignored or rewritten rows.
- Check the Desk Notes entry page, command routes and IPC calls in the standalone package. Run regression cases as part of the existing test suites.

## Changes in 1.5.3

- Check the exact recovery key and row count before migration. Preserve original bytes in read-only exports and surface line-ending conflicts.
- Separate save destination selection from bounded writes. Scope the single-use picker result to a native revision, purpose and operation.
- Retry rejected busy checkpoints on idle polls and acknowledge queued UI actions by ID. Test late polls, repeated delivery, cancellation and lost write receipts.

## Changes in 1.5.2

- Bound background IPC waits. Keep uncertain edits visible, retire stale revisions and preserve recovery data when closing after export.
- Validate migration inputs and the target schema before commit. Compare verified backups, distinguish invalid geometry from a missing row and expose a read-only recovery workflow.

## Changes in 1.5.1

- Protect private Unix recovery files, preserve line endings and BOM metadata under schema 4 and offer session-only storage. Reconcile lost replies, keep orphan edits exportable, separate save and close from checkpoints and support confirmed native exit.
- Handle cancellation delivery failures and late progress messages. Check host registration, desktop handlers and Linux desktop entries. Filter test key variables for both Node and Cargo. Use the versioned monitor reference.
- Use synthetic documents. Verify ACL inheritance on Windows and native dialogs on each target before deployment. Review [recovery behavior](references/local-storage.md) before opening an old profile.

## Changes in 1.5.0

- Add [profiling](references/performance.md), [native E2E](references/native-e2e.md), [desktop packaging and signing](references/production-packaging.md), [supply-chain checks](references/supply-chain.md), [custom plugins](references/plugin-development.md) and [mobile lifecycle](references/mobile-runtime.md).
- Add the Inspector companion with a scoped plugin and a permission-free preview. Its tests cover the development and embedded origins. Add a portable mobile delivery model for host-side tests.
- The full archive provides a codec benchmark, DEB checks, an isolated signature rehearsal, Clippy, npm and RustSec checks and native test jobs. The compact examples are for reference and source comparison.

## Changes in 1.4.0

- Add [file associations, conflict-aware saves and recovery](references/document-workflow.md), [window placement, menus and shortcuts](references/window-integration.md) and [SQLite and diagnostics](references/local-storage.md).
- Add a third desktop companion, Desk Notes, in the full package. The compact folder includes its key Rust and TypeScript sources in `examples/desk`. Compare both sets with `--desktop`.
- Retain the ACL demo and React workbench. Each application has an independent identity, manifest and capability.

## Changes in 1.3.0

- Separate development, embedded and native IPC checks. Validate source and built entry pages, artifact markers and both example projects.
- Document WebView profiles, navigation and protocol trust, overlay semantics, origin changes and update deadlines.
- Add a [React adapter](references/react-and-typescript.md) and [desktop lifecycle](references/lifecycle-and-jobs.md) with two revisions, bounded work, cancellation, error recovery and coordinated exit.
- Keep the compact source examples under `examples/desktop`. The full package provides runnable `demo` and `workbench` directories. The two apps have different identifiers and grants.

## Changes in 1.2.0

- R01–R02 and R07 cover HTTP redirects, separate fs and asset effects of Drop, and Linux media playback.
- R03–R05 cover sidecar execution options, global event subscribers, and bounded, verified update downloads.
- R06 checks complete configurations separately from fragments and adds 32 negative tests.
- R08–R09 restore minimized windows and report completion once.

The standalone folder includes the guides, icons and offline checks. The optional full distribution adds four separate desktop examples, pinned dependency locks, source comparisons and CI. Install only the `tauri-v2` folder as a skill.
