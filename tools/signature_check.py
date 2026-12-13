"""Use disposable test keys only. Never read or reuse release credentials."""
import base64
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1] / "demo"
CLI = ROOT / "node_modules/@tauri-apps/cli/tauri.js"


def clean_env():
    return {k: v for k, v in os.environ.items() if not k.upper().startswith("TAURI_SIGNING_")}


def run(*args, cwd):
    env = clean_env()
    subprocess.run(args, cwd=cwd, env=env, check=True, timeout=120,
                   stdout=subprocess.DEVNULL, stdin=subprocess.DEVNULL)


def unpack(root, source, target):
    value = (root / source).read_bytes().strip()
    (root / target).write_bytes(base64.b64decode(value, validate=True))


def main():
    with tempfile.TemporaryDirectory(prefix="sign-test-") as directory:
        root = Path(directory)
        for label in ("current", "other"):
            run("node", CLI, "signer", "generate", "--ci", "-w", label, cwd=root)
            unpack(root, label + ".pub", label + ".txt")
        (root / "fixture.bin").write_bytes(b"non-executable fixture")
        run("node", CLI, "signer", "sign", "-f", "current", "--app-version",
            "1.2.3", "fixture.bin", cwd=root)
        unpack(root, "fixture.bin.sig", "signature.txt")
        for name in ("current", "other"):
            (root / name).unlink()
        subprocess.run(["cargo", "run", "--locked", "--example", "signature_check",
                        "--", root], check=True, cwd=ROOT / "src-tauri",
                       env=clean_env(), timeout=600, stdin=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
