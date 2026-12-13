"""Regression tests for the guide examples. Mutations never touch the files."""
import re
import runpy
import unittest
from pathlib import Path
from unittest.mock import patch

CHECKER = runpy.run_path(str(Path(__file__).with_name("check_examples.py")))
ROOT = CHECKER["ROOT"]
VALIDATE = CHECKER["validate"]
READ = Path.read_text
CASES = [
    ("O01", "desktop/App.tsx", "{ ...pending.current, delay: delay.current }", "null"),
    ("O02", "desktop/App.tsx", "pending.current = detachedEdit;", "pending.current = null;"),
    ("O03", "desktop/App.tsx", "snapshot(request?.ticket, undefined,", "snapshot(undefined, undefined,"),
    ("O04", "desktop/App.tsx", "snapshot(undefined, ticket, delay)", "snapshot(undefined, ticket)"),
    ("O05", "desktop/App.tsx", "Math.min(previous.delay * 2, 38400)", "2400"),
    ("N01", "desktop/bridge.ts", "if (stream) retireStream();", ""),
    ("N02", "desktop/main.rs", 'Err("receiver_closed") => Ok(None)', 'Err("closed") => Ok(None)'),
    ("N03", "desktop/bridge.ts", "current.activeJob !== null || current.lastRun < ticket", "false"),
    ("N04", "desktop/bridge.ts", "monitor.waiting()", "false"),
    ("N05", "desktop/App.tsx", "ticket: serial.current, delay: 2400", "ticket: 0, delay: 2400"),
    ("N06", "desktop/App.tsx", "if (attempt.current !== token) return;", ""),
    ("M01", "desktop/bridge.ts", "current.activeJob !== id", "false"),
    ("M02", "desktop/bridge.ts", "if (reason === 'receiver_closed') retireStream();", ""),
    ("M03", "desktop/bridge.ts", "progress.stop()", "void progress"),
    ("M04", "desktop/bridge.ts", "reply !== null && reply !== undefined", "false"),
    ("M05", "desktop/main.rs", '.disconnect(&on_progress)', '.release()'),
    ("M06", "model.ts", ".then(unit).catch", ".catch"),
    ("M07", "model.ts", "unit(await bounded(this.send(name, args)", "(await bounded(this.send(name, args)"),
    ("M08", "model.ts", "unit(await bounded(this.send('set_wrap'", "(await bounded(this.send('set_wrap'"),
    ("M09", "model.ts", "unit(await bounded(this.send('export_copy'", "(await bounded(this.send('export_copy'"),
    ("L01", "desktop/bridge.ts", "routes.delete(id)", "routes.has(id)"),
    ("L02", "desktop/bridge.ts", "stream ??= new Channel", "stream = new Channel"),
    ("L03", "desktop/main.rs", "id.channel_on(webview.clone())", "unreachable!()"),
    ("L04", "desktop/main.rs", ".manage(Progress::default())", ""),
    ("L05", "model.ts", "reply !== null && reply !== undefined", "false"),

    ("K01", "tauri.conf.json", '"label": "main"', '"label": "main", "create": false'),
    ("K02", "tauri.conf.json", '"label": "main"', '"label": "main", "create": 1'),
    ("K03", "main.rs", "native: bool,", "native: Option<bool>,"),
    ("K04", "model.ts", "external: boolean\n  native: boolean", "external: boolean"),

    ("J01", "tauri.conf.json", "http://localhost:5193", "https://fixture.invalid/"),
    ("J02", "tauri.conf.json", "../dist", "https://fixture.invalid/"),
    ("J03", "tauri.conf.json", "npm run dev", "npm run other"),
    ("J04", "tauri.conf.json", "npm run build", "npm run other"),
    ("I01", "editor.rs", "pub revision: u32,", '#[serde(rename = "rev")] pub revision: u32,'),
    ("I02", "editor.rs", "#[serde(deny_unknown_fields)]", '#[serde(rename_all = "UPPERCASE")]'),
    ("I03", "model.ts", "id: number, revision: number", "id: number, revision: string"),
    ("I04", "main.rs", "ResultCode<(Stamp, bool)>", "ResultCode<(bool, Stamp)>"),
    ("I05", "model.ts", "this.send<[Stamp,boolean]>", "this.send<[boolean,Stamp]>"),
    ("I06", "main.rs", "ResultCode<Pulse>", "ResultCode<Option<Pulse>>"),
    ("I07", "main.rs", "retire: Option<u32>", "retire: Option<u64>"),
    ("I08", "model.ts", "{...payload, retire}", "{...payload, retired:retire}"),
    ("I09", "model.ts", "probe:[retire, operation]", "probe:[picker, operation]"),
    ("E01", "editor.rs", "pub volatile: bool,", '#[serde(rename = "sessionOnly")] pub volatile: bool,'),
    ("E02", "editor.rs", "pub needs_picker: bool,", "pub picker_needed: bool,"),
    ("E03", "editor.rs", "pub degraded: bool,", "pub degraded: String,"),
    ("E04", "editor.rs", "pub operation: Option<[u32; 4]>,", "pub operation: Option<u32>,"),
    ("E05", "model.ts", "volatile: boolean", "sessionOnly: boolean"),
    ("E06", "model.ts", "stamp: Stamp", "mark: Stamp"),
    ("E07", "model.ts", "probe:[picker, operation]", "probe:[operation, picker]"),
    ("E08", "main.rs", "probe: Option<(u32,", "probe: Option<(u64,"),
    ("E09", "main.rs", "picker: u32,", "chooser: u32,"),
    ("E10", "desktop/bridge.ts", "{ retireEdit, retireRun }", "{ retireRun }"),
    ("E11", "desktop/main.rs", "retire_edit: Option<u32>", "retire: Option<u32>"),
    ("D27", "main.rs", "text: String,", "body: String,"),
    ("D28", "main.rs", "preserve: Option<bool>", "keep: Option<bool>"),
    ("D29", "main.rs", "ack: Option<u32>", "ack: u32"),
    ("D30", "main.rs", "fence: Option<Stamp>", "fence: Stamp"),
    ("D31", "main.rs", "stamp: Option<Stamp>", "stamp: Stamp"),
    ("D32", "main.rs", "kind: String,", "mode: String,"),
    ("D33", "main.rs", "value: bool,", "enabled: bool,"),
    ("F01", "main.rs", "delivery: Option<u32>", "sequence: Option<u32>"),
    ("F02", "model.ts", "delivery: number | null", "sequence: number | null"),
    ("F03", "model.ts", "{value, expected}", "{value, previous:expected}"),
    ("F04", "main.rs", "expected: u32", "expected: u64"),
    ("D34", "main.rs", "pending: Option<String>", "pending: String"),
    ("D35", "main.rs", "text: String,\n    operation: [u32; 4],\n) -> ResultCode<()>",
     "body: String,\n    operation: [u32; 4],\n) -> ResultCode<()>"),
    ("B09", "desktop/main.rs", "    id: u32,\n) -> Outcome<()>", "    job_id: u32,\n) -> Outcome<()>"),
    ("B10", "desktop/main.rs", "index: usize", "new_index: usize"),
    ("B11", "desktop/main.rs", "on_progress: String", "job_on_progress: String"),
    ("B12", "desktop/main.rs", "    id: u32,\n) -> Outcome<()>", "    id: u64,\n) -> Outcome<()>"),
    ("B01", "desktop/build.rs", ".app_manifest(manifest)", ""),
    ("B02", "desktop/bridge.ts", "get onProgress()", "get on_progress()"),
    ("B03", "desktop/main.rs", "        cancel_job\n", ""),
    ("B04", "desktop/main.rs", "register(tauri::Builder::default())", "tauri::Builder::default()"),
    ("B05", "desktop/workbench.json", "allow-run-job", "core:default"),
    ("B06", "desktop/bridge.ts", "'cancel_job', { id }", "'cancel_job', { jobId: id }"),
    ("B07", "desktop/main.rs", "on_progress: String", "progress: String"),
    ("B08", "desktop/build.rs", '"edit_note"', '"edit_index"'),
    ("D25", "model.ts", "args.preserve = true", "args.preserve = false"),
    ("D26", "model.ts", "'desk_view', {fence}", "'desk_view', {stamp:fence}"),
    ("W1", "windows-offline.json", "offlineInstaller", "skip"),
    ("W2", "windows-offline.json", "currentUser", "perMachine"),
    ("P0", "metrics/host.rs", ".plugin(tauri_plugin_metrics::init())", ""),
    ("P1", "metrics/metrics.json", '"deny":', '"also":'),
    ("P2", "metrics/metrics.json", '"main"', '"preview"'),
    ("P3", "metrics/guest.ts", "plugin:metrics|measure", "measure"),
    ("P4", "metrics/Cargo.toml", 'links = "tauri-plugin-metrics"', 'links = "tauri-plugin-other"'),
    ("P5", "metrics/build.rs", "global_scope_schema", "omit_schema"),
    ("D9", "tauri.conf.json", '"title": "Desk Notes"', '"title": "Desk Notes", "url": "absent.html"'),
    ("D10", "model.ts", "this.send('pick_save'", "this.send('pick_missing'"),
    ("D11", "model.ts", "this.#pick(null, operation)", "this.#pick(tx.before, operation)"),
    ("D12", "main.ts", "invoke<Pulse>('next_action'", "invoke<Pulse>('next_wrong'"),
    ("D13", "model.ts", "return ['open_note'", "return ['save_note'"),
    ("D14", "model.ts", "this.send(name, args)", "this.send(other, args)"),
    ("D15", "model.ts", "this.mutate('commit_note'", "this.mutate('save_note'"),
    ("D16", "build.rs", ".app_manifest(manifest)", ""),
    ("D17", "model.ts", "asNew: action", "as_new: action"),
    ("D18", "model.ts", "pending:b.pending", "draft:b.pending"),
    ("D19", "model.ts", "{stamp, operation, picker}", "{stamp, op:operation, picker}"),
    ("D20", "model.ts", "{fence: tx.before}", "{stamp: tx.before}"),
    ("D21", "main.ts", "{ack:received}", "{delivery:received}"),
    ("D22", "main.rs", "as_new: bool", "as_copy: bool"),
    ("D23", "main.rs", "register(tauri::Builder::default())", "tauri::Builder::default()"),
    ("D24", "model.ts", "{...args, operation}", "{...args, op:operation}"),
    ("D6", "desk.json", "allow-pick-save", "core:default"),
    ("D7", "build.rs", '"pick_save"', '"pick_path"'),
    ("D8", "main.rs", "            pick_save,\n", ""),
    ("D0", "main.rs", "            set_wrap\n", ""),
    ("D1", "desk.json", '"webviews":', '"windows":'),
    ("D2", "desk.json", 'allow-next-action', 'core:default'),
    ("D3", "tauri.conf.json", '"markdown"', '"html"'),
    ("D4", "build.rs", '"open_note"', '"open_path"'),
    ("D5", "tauri.conf.json", '"dragDropEnabled": false', '"dragDropEnabled": true'),
    ('C1', 'capabilities-reference',
     '"local": true', '"local": true, //editor'),
    ('C2', 'capabilities-reference',
     '"webviews": ["main"]', '"windows": ["main"]'),
    ('C3', 'files-and-network',
     '"scopeDroppedPaths": false', '"scopeDroppedPaths": true'),
    ('C4', 'updater-distribution-reference',
     '"requireSignedVersion": true', '"requireSignedVersion": false'),
    ('C5', 'advanced-runtime-reference',
     '"args": ["--version"]', '"args": true'),
    ('C6', 'capabilities-reference',
     '[[permission.scope.allow]]', '[[scope.allow]]'),
    ('C7', 'updater-distribution-reference',
     'Editor.app.tar.gz', 'Editor.dmg'),
    ('C8', 'capabilities-reference',
     '"width": 900', '"width": "wrong"'),
    ('T1', 'capabilities-reference',
     '  "identifier": "com.example.editorsample",', ''),
    ('T2', 'capabilities-reference',
     '"identifier": "editor"', '"identifier": "different"'),
    ('T3', 'advanced-runtime-reference',
     '"binaries/formatter"]', '"binaries/other"]'),
    ('T4', 'files-and-network',
     '$APPDATA/media/**/*', '$HOME/**/*'),
    ('T5', 'capabilities-reference',
     '"csp": "default-src \'self\'; connect-src \'self\' ipc: http://ipc.localhost; img-src \'self\'; object-src \'none\'; base-uri \'none\'; frame-src \'none\'"', '"csp": null'),
    ('T6', 'updater-distribution-reference',
     '      "pubkey": "REPLACE_WITH_PUBLIC_KEY_CONTENTS",', ''),
    ('T7', 'updater-distribution-reference',
     '  "version": "1.1.0",', ''),
    ('T8', 'updater-distribution-reference',
     '"windows-x86_64":', '"windows-unknown":'),
    ('T9', 'capabilities-reference',
     '["greet", "version"]', '["greet"]'),
    ('T10', 'ipc-patterns',
     "invoke<void>('demo_progress'", "invoke<void>('wrong_command'"),
    ('T11', 'capabilities-reference',
     'fn greet(', 'fn greetINVALID('),
    ('T12', 'files-and-network',
     '    if webview.label() != "main" {', '    if false {'),
    ('T13', 'files-and-network',
     '"scopeRedirects": true', '"scopeRedirects": false'),
    ('T14', 'files-and-network',
     "media-src 'none'; object-src", 'media-src *; object-src'),
    ('T15', 'advanced-runtime-reference',
     'window.unminimize()', 'window.hide()'),
    ('T16', 'advanced-runtime-reference',
     '.unminimize()\n        .and_then', '.hide()\n        .and_then'),
    ('T17', 'ipc-patterns',
     '[25, 50, 75]', '[25, 50, 75, 100]'),
    ('T18', 'ipc-patterns',
     'if (done) return;', ''),
    ('T19', 'ipc-patterns',
     'Math.min(99,', 'Math.min(100,'),
    ('T20', 'capabilities-reference',
     '"local": true', '"local": true, "local": true'),
    ('T21', 'capabilities-reference',
     '"width": 900', '"width": NaN'),
    ('T22', 'updater-distribution-reference',
     '"allowDowngrades": false', '"allowDowngrades": true'),
    ('T23', 'capabilities-reference',
     'generate_handler![greet, version]', 'generate_handler![version]'),
    ('T24', 'files-and-network',
     '.redirect(reqwest::redirect::Policy::none())', ''),
    ('T25', 'capabilities-reference',
     '"title": "Editor Sample"', '"title": "Editor Sample", "url": "missing.html"'),
    ('T26', 'capabilities-reference',
     '"devUrl": "http://localhost:5173"', '"devUrl": "http://localhost:5279"'),
    ('T27', 'capabilities-reference',
     '"beforeBuildCommand": "npm run build"', '"beforeBuildCommand": "npm run missingbuild"'),
    ('T28', 'capabilities-reference',
     "locale: 'en'", "locale: 'fr'"),
    ('T29', 'files-and-network',
     'const LIMIT: u64 = 2 * 1024 * 1024;', 'const LIMIT: u64 = 20 * 1024 * 1024;'),
    ('T30', 'ipc-patterns',
     'EventTarget::webview_window("main")', 'EventTarget::webview_window("settings")'),
    ('T31', 'ipc-patterns',
     'leftValue: 10', 'left_value: 10'),
    ('T32', 'project-setup',
     'tauri-build = { version = "2.8.0"', 'tauri-build = { version = "1"'),
    ('T33', 'updater-distribution-reference',
     'REPLACE_WITH_MAC_SIGNATURE_CONTENTS', 'REPLACE_WITH_WINDOWS_SIGNATURE_CONTENTS'),
    ('T34', 'updater-distribution-reference',
     'update.timeout = Some(Duration::from_secs(120))', 'update.timeout = None'),
    ('T35', 'updater-distribution-reference',
     '.timeout(Duration::from_secs(12))', ''),
    ('T36', 'files-and-network',
     'state.inner().reserve()?', 'unreachable!()'),
]


class ExampleTests(unittest.TestCase):
    def test_unique_mutation_labels(self):
        self.assertEqual(len(CASES), len({case[0] for case in CASES}))

    def test_mutation_registration(self):
        names = unittest.defaultTestLoader.getTestCaseNames(ExampleTests)
        for label, *_ in CASES:
            self.assertIn("test_" + label, names)

    def test_published_mutation_count(self):
        guide = READ(ROOT / "references/testing-and-versions.md", encoding="utf-8")
        for count in re.findall(r"(\d+) in-memory mutations", guide):
            self.assertEqual(int(count), len(CASES))

    def test_explicit_creation(self):
        target = ROOT / "examples/desk/tauri.conf.json"
        data = READ(target, encoding="utf-8").replace('"label": "main"', '"label": "main", "create": true')

        def read(path, *args, **kwargs):
            return data if path == target else READ(path, *args, **kwargs)

        with patch.object(Path, "read_text", read):
            VALIDATE()

    def test_baseline(self):
        _, totals = VALIDATE()
        self.assertEqual(totals, {"json": 12, "rust": 13, "toml": 2, "typescript": 5, "sh": 1})


def mutation(doc, old, new):
    def test(self):
        target = ROOT / "references" / (doc + ".md")
        if doc.endswith((".json", ".rs", ".ts")):
            target = ROOT / "examples/desk" / doc
        if doc.startswith(("metrics/", "desktop/")):
            target = ROOT / "examples" / doc
        original = READ(target, encoding="utf-8")
        self.assertIn(old, original)
        changed = original.replace(old, new, 1)
        self.assertNotEqual(original, changed)

        def read(path, *args, **kwargs):
            return changed if path == target else READ(path, *args, **kwargs)

        with patch.object(Path, "read_text", read), self.assertRaises(ValueError):
            VALIDATE()

    return test


for label, name, before, after in CASES:
    setattr(ExampleTests, "test_" + label, mutation(name, before, after))


if __name__ == "__main__":
    unittest.main()
