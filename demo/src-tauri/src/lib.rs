use tauri::ipc::CommandScope;

#[derive(Debug, serde::Deserialize)]
struct GreetingRule {
    locale: String,
}

fn validate_name(name: &str) -> Result<&str, &'static str> {
    let value = name.trim();
    if value.is_empty() || value.len() > 80 || value.chars().any(char::is_control) {
        return Err("invalid_name");
    }
    Ok(value)
}

#[tauri::command]
fn greet(
    scope: CommandScope<GreetingRule>,
    name: String,
    locale: String,
) -> Result<String, &'static str> {
    let denied = scope.denies().iter().any(|rule| rule.locale == locale);
    let allowed = scope.allows().iter().any(|rule| rule.locale == locale);
    if denied || !allowed || locale != "en" {
        return Err("locale_denied");
    }
    Ok(format!("Hello, {}!", validate_name(&name)?))
}

#[tauri::command]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn builder() -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default().invoke_handler(tauri::generate_handler![greet, version])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    builder()
        .run(tauri::generate_context!())
        .expect("Tauri startup failed");
}

#[cfg(test)]
mod tests {
    use super::validate_name;

    #[test]
    fn trims_and_bounds_names() {
        assert_eq!(validate_name(" Ada "), Ok("Ada"));
        assert!(validate_name("   ").is_err());
        assert!(validate_name("A\nB").is_err());
        assert!(validate_name(&"a".repeat(81)).is_err());
    }
}
#[cfg(test)]
mod acl_tests;
