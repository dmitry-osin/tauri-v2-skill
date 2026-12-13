import unittest
import os
from pathlib import Path
from unittest.mock import patch
import signature_check
from tempfile import TemporaryDirectory
from package_check import budget, check_entry, check_frontend

HEADER = "[Desktop Entry]\nType=Application\n"
VALID = HEADER + "Exec=desk-notes %F\nTerminal=false\nMimeType=text/markdown\n"



class PackageTests(unittest.TestCase):
    def test_frontend_tree(self):
        with TemporaryDirectory() as root:
            dist = Path(root)
            with self.assertRaisesRegex(ValueError, "missing entry page"):
                check_frontend(dist)
            (dist / "index.html").write_bytes(b"x" * 16384)
            self.assertEqual(check_frontend(dist), 16384)
            (dist / "assets").mkdir()
            (dist / "assets" / "extra").write_bytes(b"x")
            with self.assertRaisesRegex(ValueError, "check size of frontend"):
                check_frontend(dist)

    def test_delivery(self):
        check_entry(HEADER + "Exec=desk-notes %F\nTerminal=false\nMimeType=text/markdown;")

    def test_no_document_argument(self):
        with self.assertRaises(ValueError):
            check_entry(HEADER + "Exec=desk-notes\nTerminal=false\nMimeType=text/markdown")

    def test_wrong_mime(self):
        with self.assertRaises(ValueError):
            check_entry(HEADER + "Exec=desk-notes %F\nTerminal=false\nMimeType=text/html")

    def test_duplicate_or_misplaced_fields(self):
        for text in [VALID + "Exec=other", VALID.replace("Desktop Entry", "Other"),
                     VALID.replace("Application", "Link"), VALID.replace("Exec=", "exec="),
                     VALID.replace("Exec=", "[Other]\nExec=")]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                check_entry(text)

    def test_every_child_uses_filtered_environment(self):
        keys = {"TAURI_SIGNING_PRIVATE_KEY": "test", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": "test"}
        calls = []

        def observe(args, **kw):
            calls.append(args[0])
            self.assertTrue(keys.keys().isdisjoint(kw["env"]))
            self.assertGreater(kw["timeout"], 0)
            if "generate" in args:
                (Path(kw["cwd"]) / args[-1]).touch()

        with patch.dict(os.environ, keys, clear=True), patch.object(signature_check, "unpack"), \
                patch("subprocess.run", observe):
            signature_check.main()
        self.assertEqual(calls, ["node", "node", "node", "cargo"])

    def test_frontend_budget(self):
        with self.assertRaises(ValueError):
            budget({"frontend": 16385, "deb": 100, "executable": 50})

    def test_empty_binary(self):
        with self.assertRaises(ValueError):
            budget({"frontend": 1000, "deb": 100, "executable": 0})


if __name__ == "__main__":
    unittest.main()
