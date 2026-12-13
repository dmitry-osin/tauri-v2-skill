#[derive(schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct Rule {
    unit: String,
}

fn main() {
    tauri_plugin::Builder::new(&["measure"])
        .global_scope_schema(schemars::schema_for!(Rule))
        .build();
}
