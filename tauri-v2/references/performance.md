# Profile a Tauri application

## Start with a repeatable comparison

Pick one user-visible symptom and an owner. Fix the commit, lockfiles, target, power mode, build flags, WebView version, hardware and data set. Capture a clean release with the embedded frontend. Record cold and warm starts separately and say precisely which caches were reset. Never delete a user's real profile. Compare the same package type and environment before attributing a change to code.

| Question | Measurement | Check first |
|---|---|---|
| Why is the window late? | External launch to first usable interaction, process entry to setup complete, navigation to frontend ready | Eager plugins, schema migrations, synchronous I/O, JS parsing and first layout |
| Why does editing stutter? | Input to next rendered frame, long tasks, layout time, autosave queue depth, missed frames | Reconciliation cost, syntax highlighter, repeated full-text transfers, blocking command |
| Where is memory growing? | Per-process private memory, JS heap and native allocations before and after repeated open/close cycles | Retained listeners, duplicate windows, canceled tasks, image caches and retained buffers |
| Why is IPC slow? | Round trip on one clock, serialized request and reply sizes, handler queue and compute spans on the Rust clock | Unbounded JSON, chatty calls, unnecessary copies, stalled consumers |
| Why is delivery large? | Raw and compressed frontend assets, executable and signed package sizes independently | Debug symbols, dependencies, bundled runtimes, duplicate resources, sourcemaps |

Use an operation ID and monotonic timestamps. Never subtract browser `performance.now()` from Rust `Instant`. Measure frontend spans with marks and a frame after the UI changes. Include native scheduling with a separate span. Correlate with Windows Performance Recorder and Analyzer plus WebView2 DevTools, Instruments and Safari Web Inspector on macOS, or perf and WebKit Inspector on Linux. Use a separate diagnostic build with symbols and restricted inspector access. Repeat the final comparison in release without instrumentation overhead. Exclude real content from traces.

## Exercise the worst supported case

1. Generate synthetic small, median and upper-bound inputs. Include LF and CRLF, multibyte text, dense markup and a large single line. Test oversize rejection separately. Use the same input hash and number of open, edit, save and close cycles. Check correctness before timing.
2. Run warmups then independent samples. Report sample count, median, p95, peak memory, measurement units and failures. Separate cold starts from steady-state loops. Compare on a stable runner, keep raw results and rerun outliers. Set a budget from user goals and measured baseline. An example decision is to investigate a repeatable p95 regression above 15% that also exceeds an agreed absolute threshold.
3. Move bounded blocking work to a worker, cap outstanding work and drop superseded results using revisions. Batch coarse edits or send patches with resynchronization. For binary transfers see [IPC patterns](ipc-patterns.md). Bound channel queues at the producer. Profile before choosing chunk size. Recheck cancellation and authorization after the change.
4. For [binary size](https://v2.tauri.app/concept/size/) compare Cargo feature selection, LTO, codegen units, stripping and optimization levels one variable at a time. Archive symbols privately before stripping. Treat panic strategy as a reliability decision. Recheck size, startup, throughput and recovery together.

## Run the reference measurements

From `desktop/src-tauri` in the full distribution run `cargo run --release --locked --example profile`. [The codec harness](../examples/desk/profile.rs) imports [the actual file adapter](../examples/desk/files.rs). Run `cargo test --locked --example profile -- codec_` to check normal input, a literal leading U+FEFF and the size boundary. Use `file_bytes` in both the preflight and timed path. The escape cases are preflight checks only. The timed harness confirms a multibyte CRLF round trip at 4 KiB, 64 KiB and 1 MiB, warms ten times and records 101 samples per size. The CSV contains bytes and nearest-rank p50 and p95 in nanoseconds. It excludes disk, SQLite, IPC and rendering. Keep these numbers separate from user-visible latency.

Run `python3 tools/package_check.py --frontend-only` after building the frontend. The Vite configuration normalizes HTML line endings before processing. The test compares LF and CRLF output file names and bytes. Property mangling is restricted by a name allowlist for a single application chunk. Check all uses of each name, including dependencies, before changing the list or splitting chunks. Never include serialized fields, external API names or IPC keys. Run `DESK_PRODUCTION=1 node --test workbench/desk-ui.test.mjs` from the full archive root in Bash to exercise the shipped JavaScript with mock IPC.

After a Linux release build run `python3 tools/package_check.py desktop/src-tauri/target/release/bundle/deb/*.deb` from the archive root. Adjust for `CARGO_TARGET_DIR`. This checks one trusted local package. The example limits are 16 KiB raw frontend files, 32 MiB installed executable and 12 MiB DEB. They apply only to Desk Notes. The full workflow records sizes, package SHA-256 and codec CSV. Timing is informational on shared runners.
