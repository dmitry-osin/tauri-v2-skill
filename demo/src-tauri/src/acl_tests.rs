use super::*;
use serde_json::{json, Value};
use tauri::{
    ipc::{CallbackFn, InvokeBody},
    test::{get_ipc_response, mock_builder, MockRuntime, INVOKE_KEY},
    webview::InvokeRequest,
    WebviewWindow, WebviewWindowBuilder,
};

fn local_origin() -> &'static str {
    if tauri::is_dev() {
        return "http://localhost:5173/";
    }
    if cfg!(windows) {
        "http://tauri.localhost/"
    } else {
        "tauri://localhost/"
    }
}

fn invoke(window: &WebviewWindow<MockRuntime>, cmd: &str, locale: &str) -> Result<String, Value> {
    from_origin(window, cmd, locale, local_origin())
}

fn from_origin(
    window: &WebviewWindow<MockRuntime>,
    cmd: &str,
    locale: &str,
    origin: &str,
) -> Result<String, Value> {
    let request = InvokeRequest {
        cmd: cmd.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: origin.parse().expect("test URL"),
        body: InvokeBody::Json(json!({"name":"Ada","locale":locale})),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    get_ipc_response(window, request).map(|response| response.deserialize().expect("string"))
}

#[test]
fn editor_and_preview_use_different_grants() {
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![greet, version])
        .build(tauri::generate_context!(test = true))
        .expect("application");
    let main = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("main");
    let preview = WebviewWindowBuilder::new(&app, "preview", Default::default())
        .build()
        .expect("preview");
    assert_eq!(invoke(&main, "greet", "en"), Ok("Hello, Ada!".into()));
    assert_eq!(invoke(&main, "version", "en"), Ok(version().into()));
    assert_eq!(invoke(&main, "greet", "fr"), Err(json!("locale_denied")));
    for cmd in ["greet", "version"] {
        let other = if tauri::is_dev() {
            "https://example.invalid/"
        } else {
            "http://localhost:5173/"
        };
        let denied = from_origin(&main, cmd, "en", other).expect_err("wrong origin");
        assert!(denied.to_string().contains("not allowed"), "{denied}");
        let error = invoke(&preview, cmd, "en").expect_err("preview has no app grants");
        assert!(error.to_string().contains("not allowed"), "{error}");
    }
}
