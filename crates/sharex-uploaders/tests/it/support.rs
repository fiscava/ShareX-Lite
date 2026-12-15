//! Helpers the integration test modules share.

use serde_json::Value;

/// The first place `b` differs from `a`, as a JSON pointer and what changed there.
fn first_difference(path: &str, a: &Value, b: &Value) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    None => return Some(format!("{path}/{k} was dropped")),
                    Some(w) => {
                        if let Some(d) = first_difference(&format!("{path}/{k}"), v, w) {
                            return Some(d);
                        }
                    }
                }
            }
            y.keys().find(|k| !x.contains_key(*k)).map(|k| format!("{path}/{k} was added"))
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!("{path} has {} items, was {}", y.len(), x.len()));
            }
            x.iter().zip(y).enumerate().find_map(|(i, (v, w))| first_difference(&format!("{path}/{i}"), v, w))
        }
        _ => (a != b).then(|| format!("{path}: {a} became {b}")),
    }
}

/// Panics with the first difference when `written` is not `original`.
pub fn assert_same(name: &str, original: &Value, written: &Value) {
    if let Some(d) = first_difference("", original, written) {
        panic!("{name} does not round trip: {d}");
    }
}
