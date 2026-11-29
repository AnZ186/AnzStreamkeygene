//! Python `str()` / `repr()` for JSON values.
//!
//! The GUI writes `str(info.get("can_be_live", False))` into a field, and
//! `Stream.start` prints `print("Error: ", response)`. Both need Python's
//! textual form of a JSON value, not a Rust one.

use serde_json::Value;

/// `str(value)`.
pub fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => number_str(number),
        Value::String(text) => text.clone(),
        Value::Array(_) | Value::Object(_) => py_repr(value),
    }
}

/// Python truthiness for a JSON value (`bool(value)` away from containers).
pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().map(|value| value != 0.0).unwrap_or(true),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `repr(value)`; identical to [`py_str`] except strings get quotes.
pub fn py_repr(value: &Value) -> String {
    match value {
        Value::String(text) => py_repr_str(text),
        Value::Array(items) => {
            let rendered: Vec<String> = items.iter().map(py_repr).collect();
            format!("[{}]", rendered.join(", "))
        }
        Value::Object(map) => {
            let rendered: Vec<String> = map
                .iter()
                .map(|(key, item)| format!("{}: {}", py_repr_str(key), py_repr(item)))
                .collect();
            format!("{{{}}}", rendered.join(", "))
        }
        other => py_str(other),
    }
}

fn number_str(number: &serde_json::Number) -> String {
    if let Some(value) = number.as_i64() {
        return value.to_string();
    }
    if let Some(value) = number.as_u64() {
        return value.to_string();
    }
    number
        .as_f64()
        .map(py_float_repr)
        .unwrap_or_else(|| number.to_string())
}

/// `repr(float)` best effort: shortest round-trip, `.0` for integral values,
/// and Python's exponent spelling (`1e+20`, `1e-05`).
pub fn py_float_repr(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    let debug = format!("{value:?}");
    let Some((mantissa, exponent)) = debug.split_once(['e', 'E']) else {
        return debug;
    };
    let (sign, digits) = match exponent.strip_prefix('-') {
        Some(digits) => ('-', digits),
        None => ('+', exponent.trim_start_matches('+')),
    };
    format!("{mantissa}e{sign}{digits:0>2}")
}

/// `repr(str)` with Python's quote choice and escape set.
pub fn py_repr_str(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(value.len() + 2);
    out.push(quote);
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch == quote => {
                out.push('\\');
                out.push(ch);
            }
            ch if (ch as u32) < 0x20 || (ch as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push(quote);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn renders_scalars_like_python() {
        assert_eq!(py_str(&json!(null)), "None");
        assert_eq!(py_str(&json!(true)), "True");
        assert_eq!(py_str(&json!(false)), "False");
        assert_eq!(py_str(&json!(0)), "0");
        assert_eq!(py_str(&json!("hi")), "hi");
        assert_eq!(py_str(&json!(1.0)), "1.0");
    }

    #[test]
    fn renders_containers_like_python() {
        assert_eq!(py_str(&json!(["a", 1])), "['a', 1]");
        assert_eq!(
            py_str(&json!({"a": 1, "b": serde_json::Value::Null})),
            "{'a': 1, 'b': None}"
        );
    }

    #[test]
    fn renders_repr_quotes() {
        assert_eq!(py_repr_str("abc"), "'abc'");
        assert_eq!(py_repr_str("a'b"), "\"a'b\"");
        assert_eq!(py_repr_str("a\"b"), "'a\"b'");
        assert_eq!(py_repr_str("a'b\"c"), "'a\\'b\"c'");
    }

    #[test]
    fn renders_float_exponents_like_python() {
        assert_eq!(py_float_repr(1e20), "1e+20");
        assert_eq!(py_float_repr(1e-5), "1e-05");
    }
}
