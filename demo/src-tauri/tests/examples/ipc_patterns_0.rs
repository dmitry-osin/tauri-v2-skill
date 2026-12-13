#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Calculation {
    left_value: i32,
    right_value: i32,
    operation: Operation,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Operation {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum CalcError {
    DivisionByZero,
    Overflow,
}

#[tauri::command]
fn calculate(input: Calculation) -> Result<i32, CalcError> {
    let (a, b) = (input.left_value, input.right_value);
    match input.operation {
        Operation::Add => a.checked_add(b),
        Operation::Sub => a.checked_sub(b),
        Operation::Mul => a.checked_mul(b),
        Operation::Div if b == 0 => return Err(CalcError::DivisionByZero),
        Operation::Div => a.checked_div(b),
    }
    .ok_or(CalcError::Overflow)
}
