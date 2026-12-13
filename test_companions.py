"""Additional regressions for the full archive, run after all builds."""
import runpy
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent
VALIDATE = runpy.run_path(str(ROOT / "tauri-v2/scripts/check_examples.py"))["validate"]
READ = Path.read_text
DEMO = ROOT / "demo"
WORKBENCH = ROOT / "workbench"
CONF = DEMO / "src-tauri/tauri.conf.json"
DESK = ROOT / "desktop"
INSPECTOR = ROOT / "inspector"
NATIVE = INSPECTOR / "src-tauri"
CASES = [
    ("workbench_create", WORKBENCH / "src-tauri/tauri.conf.json",
     '"label": "main"', '"label": "main", "create": false'),
    ("inspector_main", NATIVE / "tauri.conf.json", '"label": "main"', '"label": "main", "create": false'),
    ("inspector_preview", NATIVE / "tauri.conf.json", '"label": "preview"', '"label": "preview", "create": false'),
    ("plugin_registration", NATIVE / "src/lib.rs", ".plugin(tauri_plugin_metrics::init())", ""),
    ("plugin_builder", NATIVE / "src/lib.rs", "register(tauri::Builder::default())", "tauri::Builder::default()"),
    ("plugin_entry", NATIVE / "src/main.rs", "inspector_sample::builder()", "tauri::Builder::default()"),
    ("plugin_acl", NATIVE / "capabilities/metrics.json", "allow-measure", "default"),
    ("plugin_guest", INSPECTOR / "src/guest.ts", "metrics|measure", "metrics|wrong"),
    ("plugin_impl", NATIVE / "plugin/src/lib.rs", "unit_denied", "success"),
    ("inspector_port", INSPECTOR / "package.json", "--port 5203", "--port 5200"),
    ("mobile", NATIVE / "tests/mobile_queue.rs", "queue_full", "success"),
    ("profile", DESK / "src-tauri/examples/profile.rs", "101", "10"),
    ("desk_acl", DESK / "src-tauri/capabilities/desk.json", "allow-desk-view", "core:default"),
    ("desk_files", DESK / "src-tauri/src/files.rs", "persist_noclobber", "persist"),
    ("desk_assoc", DESK / "src-tauri/tauri.conf.json", '"markdown"', '"html"'),
    ("desk_ui", DESK / "src/model.ts", "asNew:", "replace:"),
    ("desk_port", DESK / "package.json", "--port 5193", "--port 5200"),
    ("entry", CONF, '"url": "index.html"', '"url": "absent.html"'),
    ("identity", CONF, "com.example.editorsample", "com.example.changed"),
    ("drop", CONF, '"dragDropEnabled": false', '"dragDropEnabled": true'),
    ("port", DEMO / "package.json", "--port 5173", "--port 5175"),
    ("hook", DEMO / "package.json", '"build":', '"missing":'),
    ("workbench", WORKBENCH / "src/App.tsx", "previous?.dispose()", "void previous"),
    ("workbench_id", WORKBENCH / "src-tauri/tauri.conf.json",
     "com.example.tauriworkbench", "com.example.changed"),
]


def check():
    VALIDATE(demo=DEMO, workbench=WORKBENCH, built=True, desktop=DESK, inspector=INSPECTOR)


class TestCompanions(unittest.TestCase):
    def test_baseline(self):
        check()

    def paired_change(self, sample, other, old, new):
        paths = {ROOT / "tauri-v2/examples/desktop" / sample, WORKBENCH / other}
        for path in paths:
            self.assertIn(old, READ(path, encoding="utf-8"))

        def substitute(path, *args, **kwargs):
            source = READ(path, *args, **kwargs)
            return source.replace(old, new, 1) if path in paths else source

        with patch.object(Path, "read_text", substitute), self.assertRaises(ValueError):
            check()

    def test_response_name_in_both_copies(self):
        paths = {ROOT / "tauri-v2/examples/desk/editor.rs", DESK / "src-tauri/src/editor.rs"}

        def rename(path, *args, **kwargs):
            source = READ(path, *args, **kwargs)
            if path not in paths:
                return source
            return source.replace("pub volatile: bool,", '#[serde(rename="sessionOnly")] pub volatile: bool,')

        with patch.object(Path, "read_text", rename), self.assertRaises(ValueError):
            check()

    def test_commit_parameter_in_both_copies(self):
        paths = {ROOT / "tauri-v2/examples/desk/main.rs", DESK / "src-tauri/src/main.rs"}

        def rename(path, *args, **kwargs):
            source = READ(path, *args, **kwargs)
            if path not in paths:
                return source
            return source.replace("text: String,", "body: String,", 1).replace(
                "e.commit(stamp, text)", "e.commit(stamp, body)", 1)

        with patch.object(Path, "read_text", rename), self.assertRaises(ValueError):
            check()

    def test_detached_workbench_manifest_in_both_copies(self):
        self.paired_change("build.rs", "src-tauri/build.rs", ".app_manifest(manifest)", "")

    def test_cancel_parameter_in_both_copies(self):
        self.paired_change("main.rs", "src-tauri/src/main.rs", "    id: u32,", "    job_id: u32,")

    def test_wrong_workbench_progress_key_in_both_copies(self):
        self.paired_change("bridge.ts", "src/bridge.ts", "get onProgress()", "get on_progress()")


def make_trial(target, old, new):
    def trial(self):
        original = READ(target, encoding="utf-8")
        self.assertIn(old, original)

        def substitute(path, *args, **kwargs):
            if path == target:
                return original.replace(old, new, 1)
            return READ(path, *args, **kwargs)

        with patch.object(Path, "read_text", substitute), self.assertRaises(ValueError):
            check()
    return trial


for name, path, before, after in CASES:
    setattr(TestCompanions, "test_" + name, make_trial(path, before, after))

if __name__ == "__main__":
    unittest.main()
