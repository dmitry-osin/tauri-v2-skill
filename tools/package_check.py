"""Inspect a locally built Desk Notes DEB and apply example size budgets."""
import argparse
import configparser
import hashlib
import json
from pathlib import Path
import subprocess
import tarfile
import io


def require(value, message):
    if not value:
        raise ValueError(message)


def check_entry(entry):
    parser = configparser.ConfigParser(interpolation=None, strict=True, delimiters=("=",),
                                       default_section="__unused__", comment_prefixes=("#",))
    parser.optionxform = str
    try:
        parser.read_string(entry)
    except configparser.Error as exc:
        raise ValueError("invalid desktop entry") from exc
    require(not parser.defaults() and parser.sections()[:1] == ["Desktop Entry"], "wrong section")
    data = parser["Desktop Entry"]
    require(data.get("Type") == "Application", "wrong type")
    require(data.get("Exec") == "desk-notes %F", "wrong file delivery")
    require(data.get("Terminal") == "false", "unexpected terminal")
    require(data.get("MimeType") in ("text/markdown", "text/markdown;"), "wrong MIME type")


LIMITS = {"frontend": 16384, "executable": 32 * 1024**2, "deb": 12 * 1024**2}


def check_frontend(dist):
    require((dist / "index.html").is_file(), "missing entry page")
    size = sum(f.stat().st_size for f in dist.rglob("*") if f.is_file())
    require(0 < size <= LIMITS["frontend"], "check size of frontend")
    return size


def budget(sizes):
    for key, limit in LIMITS.items():
        require(0 < sizes[key] <= limit, f"check size of {key}")


def inspect(deb, dist):
    config = json.loads((dist.parent / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    for name, value in [("Package", "desk-notes"), ("Version", config["version"])]:
        actual = subprocess.check_output(["dpkg-deb", "-f", deb, name], text=True)
        require(actual.strip() == value, f"wrong {name}")
    files = subprocess.check_output(["dpkg-deb", "--fsys-tarfile", deb])
    with tarfile.open(fileobj=io.BytesIO(files)) as archive:
        binary = archive.getmember("usr/bin/desk-notes")
        require(binary.isfile() and binary.mode & 0o111, "missing executable")
        entry = archive.extractfile("usr/share/applications/Desk Notes.desktop")
        check_entry(entry.read().decode("utf-8"))
    sizes = {"frontend": check_frontend(dist),
             "executable": binary.size, "deb": deb.stat().st_size}
    budget(sizes)
    return {"bytes": sizes, "sha256": hashlib.sha256(deb.read_bytes()).hexdigest()}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("deb", type=Path, nargs="?")
    parser.add_argument("--frontend-only", action="store_true")
    parser.add_argument("--dist", type=Path, default=Path("desktop/dist"))
    args = parser.parse_args()
    if args.frontend_only == bool(args.deb):
        parser.error("specify either a DEB or --frontend-only")
    result = {"frontend": check_frontend(args.dist)} if args.frontend_only else inspect(args.deb, args.dist)
    print(json.dumps(result, sort_keys=True))
