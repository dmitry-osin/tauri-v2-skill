use serde_json::{json, Value};
use tauri::{
    ipc::{CallbackFn, InvokeBody},
    test::{get_ipc_response, mock_builder, MockRuntime, INVOKE_KEY},
    webview::InvokeRequest,
    WebviewWindow, WebviewWindowBuilder,
};

fn origin() -> &'static str {
    if tauri::is_dev() {
        return "http://localhost:5203/";
    }
    if cfg!(windows) {
        "http://tauri.localhost/"
    } else {
        "tauri://localhost/"
    }
}
fn call(w: &WebviewWindow<MockRuntime>, url: &str, unit: &str, text: &str) -> Result<usize, Value> {
    let request = InvokeRequest {
        cmd: "plugin:metrics|measure".into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: url.parse().unwrap(),
        body: InvokeBody::Json(json!({"text":text,"unit":unit})),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    get_ipc_response(w, request).map(|r| r.deserialize().unwrap())
}
fn check(label: &str, url: &str, unit: &str, text: &str) -> Result<usize, Value> {
    let app = inspector_sample::register(mock_builder())
        .build(tauri::generate_context!())
        .unwrap();
    let w = WebviewWindowBuilder::new(&app, label, Default::default())
        .build()
        .unwrap();
    call(&w, url, unit, text)
}
#[test]
fn bytes_allowed() {
    assert_eq!(check("main", origin(), "bytes", "é"), Ok(2));
}
#[test]
fn explicit_deny_wins() {
    assert_eq!(
        check("main", origin(), "scalars", "a"),
        Err(json!("unit_denied"))
    );
}
#[test]
fn missing_rule_denied() {
    assert_eq!(
        check("main", origin(), "unknown", "a"),
        Err(json!("unit_denied"))
    );
}
#[test]
fn size_checked_in_rust() {
    assert_eq!(
        check("main", origin(), "bytes", &"a".repeat(65537)),
        Err(json!("too_large"))
    );
}
#[test]
fn preview_has_no_grant() {
    assert!(check("preview", origin(), "bytes", "a")
        .unwrap_err()
        .to_string()
        .contains("not allowed"));
}
#[test]
fn another_origin_denied() {
    let other = if tauri::is_dev() {
        "https://example.invalid/"
    } else {
        "http://localhost:5203/"
    };
    assert!(check("main", other, "bytes", "a")
        .unwrap_err()
        .to_string()
        .contains("not allowed"));
}
