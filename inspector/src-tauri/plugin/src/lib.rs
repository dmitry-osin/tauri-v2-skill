use tauri::{
    ipc::CommandScope,
    plugin::{Builder, TauriPlugin},
    Runtime,
};

include!("rule.rs");

#[tauri::command]
fn measure(scope: CommandScope<Rule>, unit: String, text: String) -> Result<usize, &'static str> {
    if scope.denies().iter().any(|r| r.unit == unit)
        || !scope.allows().iter().any(|r| r.unit == unit)
    {
        return Err("unit_denied");
    }
    count(&unit, &text)
}

fn count(unit: &str, text: &str) -> Result<usize, &'static str> {
    if text.len() > 65536 {
        return Err("too_large");
    }
    match unit {
        "bytes" => Ok(text.len()),
        "scalars" => Ok(text.chars().count()),
        _ => Err("unknown_unit"),
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("metrics")
        .invoke_handler(tauri::generate_handler![measure])
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn units_are_distinct() {
        assert_eq!(count("bytes", "é"), Ok(2));
        assert_eq!(count("scalars", "é"), Ok(1));
        assert_eq!(count("code", "a"), Err("unknown_unit"));
    }
    #[test]
    fn byte_limit_is_inclusive() {
        assert_eq!(count("bytes", &"a".repeat(65536)), Ok(65536));
        assert_eq!(count("bytes", &"a".repeat(65537)), Err("too_large"));
    }
}
