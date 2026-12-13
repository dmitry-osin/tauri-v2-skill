"""Check bundled examples offline without executing any code from Markdown."""
import argparse
import json
import re
import sys
import tomllib
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FENCE = re.compile(r"^```(\w+)\n(.*?)^```$", re.M | re.S)
TARGETS = {"windows", "linux", "macOS", "android", "iOS"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique_pairs(items):
    result = {}
    for key, value in items:
        require(key not in result, f"duplicate key {key}")
        result[key] = value
    return result


def invalid_number(value):
    raise ValueError(f"invalid JSON number {value}")


def parse_json(raw):
    return json.loads(raw, object_pairs_hook=unique_pairs, parse_constant=invalid_number)


def check_links(path, source):
    titles = re.findall(r"^## (.+)$", source, re.M)
    anchors = {re.sub("[^a-z0-9 -]", "", t.lower()).replace(" ", "-") for t in titles}
    for ref in re.findall(r"\]\(([^)]+)\)", source):
        if ref.startswith("https://"):
            continue
        if ref.startswith("#"):
            require(ref[1:] in anchors, f"missing anchor {ref}")
            continue
        target = (path.parent / ref).resolve()
        require(target.is_relative_to(ROOT) and target.is_file(), f"bad link {ref}")


# Position and source determine the fixture type, even if a required key disappears.
INDEX = {
    "project-setup": {"toml": ["cargo"], "rust": ["entry"]},
    "capabilities-reference": {
        "rust": ["manifest", "library"], "typescript": ["greeting"],
        "toml": ["permission"], "json": ["editor", "config"],
    },
    "advanced-runtime-reference": {
        "rust": ["settings", "tray"], "json": ["binary", "formatter-version", "links"],
    },
    "files-and-network": {
        "rust": ["picker", "transport"], "json": ["assets", "http", "catalog"],
    },
    "ipc-patterns": {
        "rust": ["calculate", "counter", "progress", "target", "bytes"],
        "typescript": ["calc_js", "progress_js", "listener"],
    },
    "plugin-reference": {"json": ["preferences-reader"], "typescript": ["preferences"]},
    "updater-distribution-reference": {
        "rust": ["check_update"], "json": ["updater", "static", "dynamic"],
    },
}
CAPS = {
    "editor": ["allow-editor-greeting", "allow-version"],
    "catalog": [("http:default", {"url": "https://api.example.com/catalog/*"})],
    "preferences-reader": [("fs:allow-read-text-file", {"path": "$APPCONFIG/preferences.json"})],
    "formatter-version": [("shell:allow-execute", {
        "name": "binaries/formatter", "sidecar": True, "args": ["--version"],
    })],
}
FRAGMENTS = {"assets", "http", "links", "updater", "binary"}
CSP = ("default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; "
       "img-src 'self'; object-src 'none'; base-uri 'none'; frame-src 'none'")
IMAGE_CSP = CSP.replace("img-src 'self';", "img-src 'self' asset: http://asset.localhost; media-src 'none';")


def exact(actual, expected, label):
    require(json.dumps(actual, sort_keys=True) == json.dumps(expected, sort_keys=True),
            f"unexpected {label}")


def check_capability(key, data):
    require(data["identifier"] == key, "capability ID mismatch")
    require(data["webviews"] == ["main"], "unexpected target")
    require(data.get("local", True) is True, "expected local access")
    allowed = {"identifier", "permissions", "webviews", "platforms", "local", "description", "$schema"}
    require(data.keys() <= allowed, "unexpected access or field")
    if key in {"editor", "formatter-version"}:
        require(set(data["platforms"]) == {"windows", "linux", "macOS"}, "desktop only")
    require(set(data.get("platforms", [])) <= TARGETS, "unknown platform")
    expected = [g if isinstance(g, str) else {"identifier": g[0], "allow": [g[1]]}
                for g in CAPS[key]]
    exact(data["permissions"], expected, "permissions or scope")


def check_config(data):
    require(data["identifier"] == "com.example.editorsample", "application identifier")
    require(data["version"] == "0.1.0", "version")
    app = data["app"]
    exact(app["security"], {"capabilities": ["editor"], "csp": CSP}, "ACL or CSP")
    window, = app["windows"]
    require(window["label"] == "main", "editor window")
    require(window.get("url", "index.html") == "index.html", "unknown entry page")
    exact(data["build"], {
        "devUrl": "http://localhost:5173",
        "frontendDist": "../dist",
        "beforeDevCommand": "npm run dev",
        "beforeBuildCommand": "npm run build",
    }, "guide build hooks or port")
    for field in ("width", "height"):
        require(type(window[field]) is int and window[field] > 0, field)
    require("identifier" not in data["bundle"], "move identifier to root")
    require(data["build"]["frontendDist"] == "../dist", "frontend output")


def check_fragment(key, data):
    expected = {
        "assets": {
            "plugins": {"fs": {"scopeDroppedPaths": False}},
            "app": {"security": {
                "assetProtocol": {"enable": True, "scope": ["$APPDATA/media/**/*"]},
                "csp": IMAGE_CSP,
            }},
        },
        "http": {"plugins": {"http": {"scopeRedirects": True}}},
        "binary": {"bundle": {"externalBin": ["binaries/formatter"]}},
        "links": {"plugins": {"deep-link": {
            "desktop": {"schemes": ["sampleeditor"]},
            "mobile": [{"scheme": ["sampleeditor"], "appLink": False}],
        }}},
        "updater": {
            "bundle": {"active": True, "targets": "all", "createUpdaterArtifacts": True},
            "plugins": {"updater": {
                "pubkey": "REPLACE_WITH_PUBLIC_KEY_CONTENTS",
                "endpoints": ["https://updates.example.com/stable/latest.json"],
                "requireSignedVersion": True, "allowDowngrades": False,
            }},
        },
    }
    exact(data, expected[key], key)


def check_feed(key, data):
    version = data["version"]
    require(re.fullmatch(r"\d+\.\d+\.\d+", version), "feed version")
    targets = {"darwin-aarch64": "Editor.app.tar.gz", "windows-x86_64": "Editor-setup.exe"}
    entries = data["platforms"] if key == "static" else {"linux": data}
    names = targets if key == "static" else {"linux": "Editor.AppImage"}
    require(entries.keys() == names.keys(), "feed targets")
    for target, name in names.items():
        entry = entries[target]
        require(entry["url"] == f"https://updates.example.com/{version}/{name}", "artifact URL")
        platform = {"darwin-aarch64": "MAC", "windows-x86_64": "WINDOWS", "linux": "LINUX"}
        require(entry["signature"] == f"REPLACE_WITH_{platform[target]}_SIGNATURE_CONTENTS",
                "wrong platform signature placeholder")


def validate_json(key, data, schema):
    if key in CAPS:
        check_capability(key, data)
        if schema:
            schema.evolve(schema=schema.schema["definitions"]["Capability"]).validate(data)
    elif key in FRAGMENTS:
        check_fragment(key, data)
        if schema:
            schema.validate({"identifier": "com.example.fixture", **data})
    elif key == "config":
        check_config(data)
        if schema:
            schema.validate(data)
    else:
        require(key in {"static", "dynamic"}, "unclassified JSON")
        check_feed(key, data)


def check_toml(key, data):
    if key == "permission":
        require(set(data) == {"permission"}, "scope must be nested")
        rule, = data["permission"]
        require(rule["identifier"] == "allow-editor-greeting", "permission mismatch")
        exact(rule["commands"], {"allow": ["greet"]}, "command list")
        exact(rule["scope"], {"allow": [{"locale": "en"}]}, "scope")
    else:
        require(data["build-dependencies"]["tauri-build"]["version"] == "2.8.0",
                "tauri-build baseline")
        require(data["lib"]["name"] == "editor_sample_lib", "library mismatch")
        require(data["dependencies"]["tauri"]["version"] == "2.13.0", "tauri baseline")


def check_contracts(blocks):
    tokens = {
        "entry": ["editor_sample_lib::run()"],
        "manifest": ['.commands(&["greet", "version"])', ".app_manifest(manifest)"],
        "library": ["fn greet(", "fn version(", "generate_handler![greet, version]",
                    "scope.denies()", "scope.allows()", 'denied || !allowed || locale != "en"'],
        "greeting": ["locale: 'en'", "invoke<string>('greet'", "invoke<string>('version')"],
        "picker": ["const LIMIT: u64 = 2 * 1024 * 1024;", "state.inner().reserve()?", 'if webview.label() != "main" {', 'return Err("caller_denied")'],
        "transport": [".https_only(true)", ".redirect(reqwest::redirect::Policy::none())"],
        "calculate": ["fn calculate(", ".checked_div("],
        "calc_js": ["invoke<number>('calculate'", "leftValue: 10", "rightValue: 5"],
        "progress": ["fn demo_progress(on_event:", "for percent in [25, 50, 75]", "Progress::Complete"],
        "progress_js": ["invoke<void>('demo_progress', { onEvent: events })", "if (done) return",
                        "Math.min(99,", "done = true"],
        "target": ['EventTarget::webview_window("main")', '"document-changed"'],
        "listener": ["listen('document-changed'"],
        "preferences": ["readTextFile('preferences.json'", "BaseDirectory.AppConfig"],
        "check_update": ["fn check_for_updates(", ".check()", ".timeout(Duration::from_secs(12))",
                         "update.timeout = Some(Duration::from_secs(120))",
                         ".redirect(reqwest::redirect::Policy::none())", "unapproved_artifact"],
    }
    for key, patterns in tokens.items():
        for token in patterns:
            require(token in blocks[key], f"{key} missing {token}")
    for key in ["tray", "settings"]:
        require(re.search(r"\.unminimize\(\).*\.show\(\).*\.set_focus\(\)", blocks[key], re.S),
                f"{key} activation order")
    require(blocks["progress_js"].count("render(100)") == 1, "completion")
    require(blocks["static"]["version"] == blocks["dynamic"]["version"], "feed versions")
    require(blocks["cargo"]["package"]["version"] == blocks["config"]["version"], "app versions")


def check_file(path, schema, blocks):
    source = path.read_text(encoding="utf-8")
    check_links(path, source)
    matches = FENCE.findall(source)
    require(len(re.findall(r"^```", source, re.M)) == 2 * len(matches), "malformed code fence")
    by_language = INDEX.get(path.stem, {})
    counts = Counter(language for language, _ in matches)
    for language in ("json", "toml", "rust", "typescript"):
        keys = by_language.get(language, [])
        snippets = [raw for lang, raw in matches if lang == language]
        require(len(snippets) == len(keys), f"unexpected {language} count")
        for key, raw in zip(keys, snippets, strict=True):
            blocks[key] = decode(language, key, raw, schema)
    return counts


def decode(language, key, raw, schema):
    if language == "json":
        data = parse_json(raw)
        validate_json(key, data, schema)
        return data
    if language == "toml":
        data = tomllib.loads(raw)
        check_toml(key, data)
        return data
    return raw.strip()


def companion_path(doc, language, key, index):
    special = {
        "entry": "src-tauri/src/main.rs", "library": "src-tauri/src/lib.rs",
        "manifest": "src-tauri/build.rs", "greeting": "src/greeting.ts",
    }
    if key in special:
        return special[key]
    if language == "typescript":
        return f"src/samples/{doc}-{index}.ts"
    return f"src-tauri/tests/examples/{doc.replace('-', '_')}_{index}.rs"


def check_frontend(root, config, port, built):
    package = parse_json((root / "package.json").read_text(encoding="utf-8"))
    scripts = package["scripts"]
    build = config["build"]
    require(build["devUrl"] == f"http://localhost:{port}", "wrong dev URL")
    require(scripts.get("dev") == f"vite --host localhost --port {port} --strictPort", "Vite port")
    require(scripts.get("build") == "npm run typecheck && vite build", "build script")
    require(scripts.get("typecheck") == "tsc --noEmit", "type checking missing")
    for hook, script in [("beforeDevCommand", "dev"), ("beforeBuildCommand", "build")]:
        require(build[hook] == f"npm run {script}" and script in scripts, hook)
    require(package["version"] == config["version"], "frontend version")
    require(build["frontendDist"] == "../dist", "frontend output")
    for window in config["app"]["windows"]:
        require(window.get("create", True) is True, "example window must be created")
        require(window.get("url", "index.html") == "index.html", "missing entry page")
    require((root / "index.html").is_file(), "missing source HTML")
    if built:
        require((root / "dist/index.html").is_file(), "missing built HTML")


def check_workbench(root, schema, built):
    samples = ROOT / "examples/desktop"
    native = root / "src-tauri"
    targets = {name: native / "src" / name for name in ("main.rs", "session.rs", "lifecycle.rs")}
    targets.update({name: root / "src" / name for name in ("App.tsx", "bridge.ts", "main.tsx")})
    targets["build.rs"] = native / "build.rs"
    targets["workbench.json"] = native / "capabilities/workbench.json"
    for name, path in targets.items():
        require(path.read_text(encoding="utf-8") == (samples / name).read_text(encoding="utf-8"),
                f"workbench drift in {name}")
    config = parse_json((native / "tauri.conf.json").read_text(encoding="utf-8"))
    if schema:
        schema.validate(config)
    require(config["identifier"] == "com.example.tauriworkbench", "workbench identity")
    exact(config["app"]["security"], {"capabilities": ["workbench"], "csp": CSP}, "workbench policy")
    window, = config["app"]["windows"]
    require(window["label"] == "main" and window["dragDropEnabled"] is False, "workbench window")
    check_frontend(root, config, 5183, built)
    if built and schema:
        generated = load_schema(native / "gen/schemas/desktop-schema.json")
        generated.validate(parse_json(targets["workbench.json"].read_text(encoding="utf-8")))


DESK_COMMANDS = ("desk_view", "open_note", "commit_note", "pick_save", "save_note",
                 "next_action", "close_note", "export_copy", "set_wrap")


def desk_arguments(main, model):
    # Compare complete argument lists in source order, including forwarded payloads.
    code = re.sub(r"\s+", "", main + model)
    payloads = re.findall(r"(?:invoke|this\.send|this\.mutate)(?:<[^>]+>)?\(([^()]*)\)", code)
    exact(payloads, [
        "'desk_view'", "'next_action',{ack:received}", "'desk_view',{fence:tx.before}",
        "'pick_save',retire?{...payload,retire}:payload", "'desk_view',{probe:[retire,operation]}",
        "'desk_view',{probe:[picker,operation]}",
        "kind,{stamp,text,operation}",
        "kind,{...args,operation}", "'commit_note',{}",
        "'export_copy',{text,operation}", "'desk_view'",
        "name,args", "'desk_view',{fence}", "'set_wrap',{value,expected}", "'desk_view'",
        "name,{...args,pending:b.pending?b.text:null}", "name,args",
    ], "desk IPC arguments")
    require("if(reply!==null&&reply!==undefined)throw'timeout'" in code, "unit response")
    require("payload).then(unit).catch" in code, "picker acknowledgement")
    for args in ("'export_copy',{text,operation}", "name,args", "'set_wrap',{value,expected}"):
        require(f"unit(awaitbounded(this.send({args}),this.#delay))" in code, "unit response " + args)
    require("constpayload:Record<string,unknown>={stamp,operation,picker}" in code, "picker arguments")
    for obj in ("payload", "args"):
        require(f"if(this.#delivery){obj}.menu=this.#delivery" in code, "desk delivery token")
    require("execute(p.action,before,p.delivery)" in code, "menu delivery")
    exact(re.findall(r"this\.#pick\(([^()]+)\)", code), ["tx.before,operation", "null,operation"],
          "picker purposes")
    require("command('close',stamp,pending)" in code and "if(preserve)args.preserve=true" in code,
            "desk close arguments")
    routes = re.findall(r"return\[([^\]]+)\]", code)
    exact(routes, ["'open_note',{stamp,kind:action}", "'save_note',{stamp,asNew:action==='saveAs'}",
                   "'close_note',{stamp,pending}"], "desk routed arguments")


def registration(samples, names, message):
    manifest = (samples / "build.rs").read_text(encoding="utf-8")
    commands = "".join(f'        "{name}",\n' for name in names)
    expected = (
        "fn main() {\n"
        "    let manifest = tauri_build::AppManifest::new().commands(&[\n"
        + commands +
        "    ]);\n"
        "    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))\n"
        f'        .expect("{message}");\n'
        "}"
    )
    exact(manifest.strip(), expected, f"{samples.name} manifest and attachment")
    source = (samples / "main.rs").read_text(encoding="utf-8")
    handlers = re.findall(r"\.invoke_handler\(tauri::generate_handler!\[([^\]]+)\]\)", source)
    require(len(handlers) == 1, f"{samples.name} handler")
    exact([s.strip() for s in handlers[0].split(",") if s.strip()], list(names),
          f"{samples.name} registrations")
    compact = " ".join(source.split())
    require("fn main() { let app = register(tauri::Builder::default())" in compact, f"{samples.name} builder")
    return compact


def desk_registration(samples):
    compact = registration(samples, DESK_COMMANDS, "desk manifest")
    op = "operation: [u32; 4]"
    parameters = {
        "desk_view": "fence: Option<Stamp>, probe: Option<(u32, [u32; 4])>",
        "open_note": f"menu: Option<u32>, stamp: Stamp, kind: String, {op}",
        "commit_note": f"stamp: Stamp, text: String, {op}",
        "pick_save": f"menu: Option<u32>, stamp: Option<Stamp>, {op}, picker: u32, retire: Option<u32>",
        "save_note": f"menu: Option<u32>, stamp: Stamp, as_new: bool, pending: Option<String>, {op}",
        "next_action": "ack: Option<u32>",
        "close_note": "stamp: Stamp, pending: bool, preserve: Option<bool>",
        "export_copy": f"text: String, {op}",
        "set_wrap": "value: bool, expected: u32",
    }
    exact(tuple(parameters), DESK_COMMANDS, "desk signature inventory")
    results = {
        "desk_view": "View", "open_note": "View", "commit_note": "(Stamp, bool)",
        "pick_save": "()", "save_note": "View", "next_action": "Pulse",
        "close_note": "()", "export_copy": "()", "set_wrap": "()",
    }
    exact(tuple(results), DESK_COMMANDS, "desk result inventory")
    for name, args in parameters.items():
        signature = (f"#[tauri::command] async fn {name}<R: Runtime>( "
                     f"app: AppHandle<R>, webview: Webview<R>, {args}, ) -> ResultCode<{results[name]}> {{")
        require(compact.count(signature) == 1, f"desk signature {name}")


def desk_response(samples):
    # Check the shipped DTOs, including attributes that can rename wire keys.
    native = " ".join((samples / "editor.rs").read_text(encoding="utf-8").split())
    client = " ".join((samples / "model.ts").read_text(encoding="utf-8").split())
    stamp = ("#[derive(Debug, Copy, Clone, Default, PartialEq, Serialize, Deserialize)] "
             "#[serde(deny_unknown_fields)] pub struct Stamp { pub id: u32, pub revision: u32, }")
    require(native.count(stamp) == 1, "desk Rust stamp")
    require(client.count("export interface Stamp { id: number, revision: number }") == 1, "desk TS stamp")
    require(client.count("this.send<[Stamp,boolean]>(kind, {stamp, text, operation})") == 1,
            "desk commit result")
    rust = ("#[derive(Serialize)] pub struct View { pub stamp: Stamp, pub name: String, "
            "pub text: String, pub dirty: bool, pub recovered: bool, pub wrap: bool, pub wrap_revision: u32, "
            "pub external: bool, pub native: bool, pub recovery_pending: bool, pub degraded: bool, "
            "pub frame_invalid: bool, pub format_conflict: bool, pub needs_picker: bool, "
            "pub retired: Option<Stamp>, pub volatile: bool, pub picker: u32, pub chosen: bool, "
            "pub operation: Option<[u32; 4]>, }")
    typescript = ("export interface View { stamp: Stamp text: string dirty: boolean name: string "
                  "wrap: boolean wrap_revision: number external: boolean recovered: boolean recovery_pending: boolean "
                  "native: boolean volatile: boolean picker: number chosen: boolean degraded: boolean "
                  "frame_invalid: boolean format_conflict: boolean needs_picker: boolean "
                  "retired: Stamp | null operation: number[] | null }")
    pulse = ("#[derive(serde::Serialize)] struct Pulse { wrap: bool, wrap_revision: u32, "
             "external: bool, native: bool, action: Option<&'static str>, delivery: Option<u32>, "
             "shortcut: bool, available: bool, }")
    shape = ("export interface Pulse { wrap: boolean wrap_revision: number action: string | null "
             "delivery: number | null shortcut: boolean available: boolean external: boolean native: boolean }")
    host = " ".join((samples / "main.rs").read_text(encoding="utf-8").split())
    require(host.count(pulse) == 1, "desk Rust pulse")
    require(client.count(shape) == 1, "desk TypeScript pulse")
    require(native.count(rust) == 1, "desk Rust view")
    require(client.count(typescript) == 1, "desk TypeScript view")


def desk_client(samples):
    # This is a contract for the shipped TypeScript layout, not a general TS parser.
    main = (samples / "main.ts").read_text(encoding="utf-8")
    model = (samples / "model.ts").read_text(encoding="utf-8")
    desk_arguments(main, model)
    routes = re.findall(r"return\s*\[\s*'([^']+)'\s*,", model)
    exact(routes, ["open_note", "save_note", "close_note"], "desk action routes")
    calls = re.findall(
        r"\b(invoke|this\.send|this\.mutate)(?:<[^>\n]+>)?\s*\(\s*([^,\n)]+)",
        main + "\n" + model,
    )
    direct = []
    forwarded = []
    for method, argument in calls:
        key = argument.strip()
        if re.fullmatch(r"'[a-z_]+'", key):
            direct.append(key[1:-1])
        else:
            forwarded.append((method, key))
    exact(forwarded, [("this.send", "kind")] * 2 + [("this.send", "name")]
          + [("this.mutate", "name")] * 2, "desk indirect IPC")
    expected = ["desk_view", "next_action", "desk_view", "pick_save", "desk_view", "desk_view",
                "commit_note", "export_copy", "desk_view", "desk_view",
                "set_wrap", "desk_view"]
    exact(direct, expected, "desk direct IPC")
    require(set(direct + routes) == set(DESK_COMMANDS), "desk client commands")


def desk_policy(schema):
    samples = ROOT / "examples/desk"
    acl = parse_json((samples / "desk.json").read_text(encoding="utf-8"))
    exact(acl, {
        "$schema": "../gen/schemas/desktop-schema.json", "identifier": "desk",
        "platforms": ["windows", "linux", "macOS"], "local": True, "webviews": ["main"],
        "permissions": ["allow-" + k.replace("_", "-") for k in DESK_COMMANDS],
    }, "desk ACL")
    desk_registration(samples)
    desk_response(samples)
    desk_client(samples)
    config = parse_json((samples / "tauri.conf.json").read_text(encoding="utf-8"))
    if schema:
        schema.validate(config)
    require(config["identifier"] == "com.example.desknote140", "desk identity")
    exact(config["build"], {
        "devUrl": "http://localhost:5193",
        "frontendDist": "../dist",
        "beforeDevCommand": "npm run dev",
        "beforeBuildCommand": "npm run build",
    }, "desk trusted frontend and hooks")
    exact(config["app"]["security"], {"capabilities": ["desk"], "csp": CSP}, "desk policy")
    window, = config["app"]["windows"]
    require(window["label"] == "main" and window["dragDropEnabled"] is False, "desk window")
    require(window.get("create", True) is True, "desk main window must be created")
    require(window.get("url", "index.html") == "index.html", "desk entry page")
    exact(config["bundle"]["fileAssociations"], [{
        "ext": ["md", "markdown"], "name": "Markdown", "role": "Editor",
        "mimeType": "text/markdown",
    }], "desk associations")
    overlay = parse_json((samples / "windows-offline.json").read_text(encoding="utf-8"))
    exact(overlay, {"bundle": {
        "targets": ["nsis"],
        "windows": {"allowDowngrades": False, "webviewInstallMode": {"type": "offlineInstaller"},
                    "nsis": {"installMode": "currentUser"}},
    }}, "offline installer")
    if schema:
        schema.validate({**config, "bundle": {**config["bundle"], **overlay["bundle"]}})
    return config, acl


def check_desktop(root, schema, built, config, acl):
    samples = ROOT / "examples/desk"
    native = root / "src-tauri"
    targets = [native / name for name in (
        "build.rs", "Cargo.toml", "tauri.conf.json", "capabilities/desk.json",
        "src/main.rs", "src/desktop.rs", "src/editor.rs", "src/files.rs",
        "src/store.rs", "src/watch.rs")]
    targets.extend(root / "src" / name for name in ("main.ts", "model.ts"))
    targets.append(native / "examples/profile.rs")
    for path in targets:
        expected = (samples / path.name).read_text(encoding="utf-8")
        require(path.read_text(encoding="utf-8") == expected, f"desktop drift in {path.name}")
    check_frontend(root, config, 5193, built)
    if built and schema:
        load_schema(native / "gen/schemas/desktop-schema.json").validate(acl)


def metrics_policy():
    samples = ROOT / "examples/metrics"
    acl = parse_json((samples / "metrics.json").read_text(encoding="utf-8"))
    exact(acl, {
        "$schema": "../gen/schemas/desktop-schema.json", "identifier": "metrics",
        "platforms": ["windows", "linux", "macOS"], "local": True, "webviews": ["main"],
        "permissions": [{"identifier": "metrics:allow-measure",
                         "allow": [{"unit": "bytes"}, {"unit": "scalars"}],
                         "deny": [{"unit": "scalars"}]}],
    }, "metrics command ACL")
    package = tomllib.loads((samples / "Cargo.toml").read_text(encoding="utf-8"))["package"]
    require(package["name"] == package["links"] == "tauri-plugin-metrics", "plugin identity")
    guest = (samples / "guest.ts").read_text(encoding="utf-8")
    require("invoke<unknown>('plugin:metrics|measure', { text, unit })" in guest, "guest DTO")
    build = (samples / "build.rs").read_text(encoding="utf-8")
    require('Builder::new(&["measure"])' in build, "plugin command generation")
    require("global_scope_schema" in build, "scope schema")
    host = (samples / "host.rs").read_text(encoding="utf-8")
    require("builder.plugin(tauri_plugin_metrics::init())" in host and
            "register(tauri::Builder::default())" in host, "metrics registration")
    return acl


def check_inspector(root, schema, built, acl):
    samples = ROOT / "examples/metrics"
    native = root / "src-tauri"
    registration = (native / "src/lib.rs").read_text(encoding="utf-8")
    require(registration == (samples / "host.rs").read_text(encoding="utf-8"), "inspector host")
    require("builder.plugin(tauri_plugin_metrics::init())" in registration and
            "register(tauri::Builder::default())" in registration, "plugin registration")
    require("inspector_sample::builder()" in (native / "src/main.rs").read_text(encoding="utf-8"),
            "inspector entry")
    files = [native / name for name in (
        "plugin/Cargo.toml", "plugin/build.rs", "plugin/src/lib.rs", "plugin/src/rule.rs",
        "capabilities/metrics.json", "tests/grants.rs", "tests/mobile_queue.rs",
        "examples/native_smoke.rs")]
    for path in [*files, root / "src/guest.ts"]:
        expected = (samples / path.name).read_text(encoding="utf-8")
        require(path.read_text(encoding="utf-8") == expected, f"inspector drift in {path.name}")
    config = parse_json((native / "tauri.conf.json").read_text(encoding="utf-8"))
    require(config["identifier"] == "com.example.inspectorsample", "inspector identity")
    exact(config["app"]["security"], {"capabilities": ["metrics"], "csp": CSP}, "inspector policy")
    windows = config["app"]["windows"]
    exact([w["label"] for w in windows], ["main", "preview"], "inspector windows")
    require(all(w.get("dragDropEnabled") is False for w in windows), "inspector native drop")
    check_frontend(root, config, 5203, built)
    if schema:
        schema.validate(config)
    if built and schema:
        load_schema(native / "gen/schemas/desktop-schema.json").validate(acl)


def check_source_policy():
    root = ROOT / "examples/desktop"
    names = ("session_view", "edit_note", "run_job", "cancel_job")
    source = registration(root, names, "invalid workbench manifest")
    # Match the complete command signatures in this fixed Rust example.
    prefix = "webview: Webview<R>, state: State<'_, Shared>, "
    parameters = {
        "session_view": "retire_edit: Option<u32>, retire_run: Option<u32>, ",
        "edit_note": "index: usize, ticket: u32, ",
        "run_job": "on_progress: String, ticket: u32, ",
        "cancel_job": "id: u32, ",
    }
    for name, argument in parameters.items():
        modifier = "async " if name == "run_job" else ""
        signature = f"#[tauri::command] {modifier}fn {name}<R: tauri::Runtime>( {prefix}{argument})"
        require(source.count(signature) == 1, f"workbench signature {name}")
    bridge = (root / "bridge.ts").read_text(encoding="utf-8")
    calls = re.findall(r"\binvoke(?:<[^>]+>)?\(([^()]*)\)", bridge)
    exact(["".join(call.split()) for call in calls],
          ["'session_view',{retireEdit,retireRun}", "'edit_note',{index,ticket}",
           "'run_job',request", "'cancel_job',{id}"], "workbench calls and arguments")
    compact = "".join(bridge.split())
    require("constrequest={ticket,getonProgress(){returnprogressChannel();},};" in compact,
            "workbench lazy channel payload")
    require("stream??=newChannel<Tick>" in compact and "routes.delete(id)" in compact,
            "workbench session stream")
    require("builder.manage(Progress::default())" in "".join(source.split()) and
            "id.channel_on(webview.clone())" in source, "workbench native stream")
    require("if(snapshotsOnly)return'snapshot'" in compact and
            "if(reason==='receiver_closed')retireStream()" in compact and
            "current.activeJob!==id" in compact and "progress.stop()" in compact,
            "workbench snapshot fallback")
    require("if(stream)retireStream()" in compact and 'Err("receiver_closed") => Ok(None)' in source
            and "progress.for_job(" in source, "workbench uncertain stream")
    require("current.activeJob!==null||current.lastRun<ticket" in compact
            and "if(overdue&&!checking)idle()" in compact and "monitor.waiting()" in compact,
            "workbench confirmed idle")
    app = "".join((root / "App.tsx").read_text(encoding="utf-8").split())
    require("if(previous)detachedRun={ticket:serial.current,delay:2400}" in app
            and "awaitsnapshot(undefined,ticket,delay)" in app and "if(attempt.current!==token)return" in app,
            "workbench detached ticket")
    require("if(reason==='timeout')previous.delay=Math.min(previous.delay*2,38400)" in app,
            "workbench detached run timeout")
    require("if(pending.current)detachedEdit={...pending.current,delay:delay.current}" in app
            and "pending.current=detachedEdit;" in app and "detachedEdit=null;" in app
            and "awaitsnapshot(request?.ticket,undefined,delay.current)" in app,
            "workbench detached edit")
    require("if(reply!==null&&reply!==undefined)throwError('invalid_cancel')" in compact,
            "workbench cancel acknowledgement")
    require('on_progress == "snapshot"' in source and ".disconnect(&on_progress)" in source,
            "workbench sender recovery")
    acl = parse_json((root / "workbench.json").read_text(encoding="utf-8"))
    exact(acl, {
        "$schema": "../gen/schemas/desktop-schema.json", "identifier": "workbench",
        "platforms": ["windows", "linux", "macOS"], "local": True, "webviews": ["main"],
        "permissions": ["allow-" + k.replace("_", "-") for k in names],
    }, "workbench ACL")


def check_demo(root, blocks, schema, acl_schema, built):
    for doc, groups in INDEX.items():
        for language in ("rust", "typescript"):
            for index, key in enumerate(groups.get(language, [])):
                path = root / companion_path(doc, language, key, index)
                code = path.read_text(encoding="utf-8").strip()
                if key == "library":
                    code = code.removesuffix("#[cfg(test)]\nmod acl_tests;").rstrip()
                require(code == blocks[key], f"example drift in {path.name}")
    native = root / "src-tauri"
    acl = parse_json((native / "capabilities/editor.json").read_text(encoding="utf-8"))
    rules = tomllib.loads((native / "permissions/greeting.toml").read_text(encoding="utf-8"))
    if acl_schema is not None:
        acl_schema.validate(acl)
    exact(acl, blocks["editor"], "demo ACL")
    exact(rules, blocks["permission"], "demo permission")
    config = parse_json((native / "tauri.conf.json").read_text(encoding="utf-8"))
    if schema is not None:
        schema.validate(config)
    require(config["identifier"] == blocks["config"]["identifier"], "demo identity")
    exact(config["build"], blocks["config"]["build"], "demo build")
    check_frontend(root, config, 5173, built)
    exact(config["app"]["security"], blocks["config"]["app"]["security"], "demo policy")
    windows = config["app"]["windows"]
    require([w["label"] for w in windows] == ["main", "preview"], "demo windows")
    require(all(w["dragDropEnabled"] is False for w in windows), "native Drop in demo")
    cargo = tomllib.loads((native / "Cargo.toml").read_text(encoding="utf-8"))
    cargo.pop("dev-dependencies", None)
    exact(cargo, blocks["cargo"], "demo Cargo manifest")
    require(config["version"] == cargo["package"]["version"], "demo version")


def load_schema(path):
    if path is None:
        return None
    from jsonschema import Draft7Validator
    data = parse_json(path.read_text(encoding="utf-8"))
    refs = re.findall(r'"\$ref":\s*"([^"]+)"', json.dumps(data))
    require(all(ref.startswith("#/") for ref in refs), "expected a self-contained schema")
    Draft7Validator.check_schema(data)
    print("Schema", data.get("$id", "local"))
    return Draft7Validator(data)


def validate(schema=None, demo=None, acl_schema=None, workbench=None, built=False, desktop=None, inspector=None):
    totals = Counter()
    blocks = {}
    paths = sorted(ROOT.glob("*.md")) + sorted((ROOT / "references").glob("*.md"))
    require(INDEX.keys() <= {p.stem for p in paths}, "missing reference")
    for path in paths:
        try:
            totals.update(check_file(path, schema, blocks))
        except Exception as error:
            raise ValueError(f"{path.name} — {error}") from error
    check_contracts(blocks)
    check_source_policy()
    metrics = metrics_policy()
    if inspector is not None:
        check_inspector(inspector, schema, built, metrics)
    config, acl = desk_policy(schema)
    if desktop is not None:
        check_desktop(desktop, schema, built, config, acl)
    if workbench is not None:
        check_workbench(workbench, schema, built)
    if demo is not None:
        check_demo(demo, blocks, schema, acl_schema, built)
    return len(paths), dict(sorted(totals.items()))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--schema", type=Path, help="Local Tauri v2 config schema")
    parser.add_argument("--demo", type=Path, help="Companion demo directory")
    parser.add_argument("--acl-schema", type=Path, help="Generated desktop schema for the demo")
    parser.add_argument("--workbench", type=Path, help="React and Rust workbench directory")
    parser.add_argument("--desktop", type=Path, help="Desk Notes desktop directory")
    parser.add_argument("--inspector", type=Path, help="Local plugin companion directory")
    parser.add_argument("--built", action="store_true", help="Require compiled entry pages")
    args = parser.parse_args()
    if args.built and not (args.demo or args.workbench or args.desktop or args.inspector):
        parser.error("--built needs a companion app")
    if args.acl_schema and not args.demo:
        parser.error("--acl-schema requires --demo")
    count, totals = validate(load_schema(args.schema), args.demo, load_schema(args.acl_schema),
                             args.workbench, args.built, args.desktop, args.inspector)
    print("Checked", count, "documents", totals)
    print("No snippet was executed. Rust and TypeScript require separate checks.")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        sys.exit(str(error))
