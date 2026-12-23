//! The small part of JSON Schema the tool table uses, checked before a tool runs: `type` (object, string, number,
//! integer, boolean, array), `properties`, `required`, `additionalProperties: false`, `enum`, `minimum`, `maximum`,
//! `exclusiveMinimum`, `items`, `minItems`, `maxItems`, `minLength`, `maxLength`, `maxProperties`. An error names the field the way a person would say it.

use serde_json::Value;

/// Check `v` against `schema`; `Err` = one sentence naming the offending field (`path` = where `v` sits).
pub fn check(schema: &Value, v: &Value, path: &str) -> Result<(), String> {
    let name = if path.is_empty() { "arguments" } else { path };
    if let Some(t) = schema.get("type").and_then(Value::as_str) {
        let ok = match t {
            "object" => v.is_object(),
            "string" => v.is_string(),
            "number" => v.is_number(),
            "integer" => v.as_i64().is_some() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
            "boolean" => v.is_boolean(),
            "array" => v.is_array(),
            _ => true,
        };
        if !ok {
            return Err(format!("{name} must be {} {t}", article(t)));
        }
    }
    if let Some(e) = schema.get("enum").and_then(Value::as_array) {
        if !e.contains(v) {
            let list: Vec<String> = e.iter().map(|x| x.to_string()).collect();
            return Err(format!("{name} must be one of {}", list.join(", ")));
        }
    }
    if let Some(n) = v.as_f64() {
        if let Some(min) = schema.get("minimum").and_then(Value::as_f64) {
            if n < min {
                return Err(format!("{name} must be at least {min}"));
            }
        }
        if let Some(min) = schema.get("exclusiveMinimum").and_then(Value::as_f64) {
            if n <= min {
                return Err(format!("{name} must be above {min}"));
            }
        }
        if let Some(max) = schema.get("maximum").and_then(Value::as_f64) {
            if n > max {
                return Err(format!("{name} must be at most {max}"));
            }
        }
        if !n.is_finite() {
            return Err(format!("{name} must be a finite number"));
        }
    }
    if let Some(s) = v.as_str() {
        if let Some(min) = schema.get("minLength").and_then(Value::as_u64) {
            if (s.chars().count() as u64) < min {
                return Err(format!("{name} must not be empty"));
            }
        }
        if let Some(max) = schema.get("maxLength").and_then(Value::as_u64) {
            if s.chars().count() as u64 > max {
                return Err(format!("{name} is longer than {max} characters"));
            }
        }
    }
    if let Some(a) = v.as_array() {
        if let Some(min) = schema.get("minItems").and_then(Value::as_u64) {
            if (a.len() as u64) < min {
                return Err(format!("{name} needs at least {min} items"));
            }
        }
        if let Some(max) = schema.get("maxItems").and_then(Value::as_u64) {
            if a.len() as u64 > max {
                return Err(format!("{name} takes at most {max} items"));
            }
        }
        if let Some(items) = schema.get("items") {
            for (i, x) in a.iter().enumerate() {
                check(items, x, &format!("{name}[{i}]"))?;
            }
        }
    }
    if let Some(o) = v.as_object() {
        if let Some(max) = schema.get("maxProperties").and_then(Value::as_u64) {
            if o.len() as u64 > max {
                return Err(format!("{name} takes at most {max} entries"));
            }
        }
        let props = schema.get("properties").and_then(Value::as_object);
        if let Some(req) = schema.get("required").and_then(Value::as_array) {
            for r in req.iter().filter_map(Value::as_str) {
                if !o.contains_key(r) {
                    return Err(format!("{} is missing", join(path, r)));
                }
            }
        }
        for (k, x) in o {
            match props.and_then(|p| p.get(k)) {
                Some(s) => check(s, x, &join(path, k))?,
                None => {
                    if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
                        return Err(format!("{} is not a known field", join(path, k)));
                    }
                }
            }
        }
    }
    Ok(())
}

fn join(path: &str, k: &str) -> String {
    if path.is_empty() {
        k.to_string()
    } else {
        format!("{path}.{k}")
    }
}

fn article(t: &str) -> &'static str {
    if t.starts_with(['a', 'i', 'o']) {
        "an"
    } else {
        "a"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_the_field() {
        let s = json!({"type": "object", "additionalProperties": false, "required": ["document"],
            "properties": {"document": {"type": "string"}, "limit": {"type": "integer", "minimum": 1, "maximum": 1000},
                "part": {"type": "string", "enum": ["summary", "nets"]},
                "at": {"type": "object", "required": ["x", "y"], "additionalProperties": false,
                    "properties": {"x": {"type": "number"}, "y": {"type": "number"}}},
                "points": {"type": "array", "minItems": 2, "items": {"type": "number"}}}});
        assert_eq!(check(&s, &json!({"document": "a"}), ""), Ok(()));
        assert_eq!(
            check(&s, &json!({}), "").unwrap_err(),
            "document is missing"
        );
        assert_eq!(
            check(&s, &json!([]), "").unwrap_err(),
            "arguments must be an object"
        );
        assert_eq!(
            check(&s, &json!({"document": 3}), "").unwrap_err(),
            "document must be a string"
        );
        assert_eq!(
            check(&s, &json!({"document": "a", "x": 1}), "").unwrap_err(),
            "x is not a known field"
        );
        assert_eq!(
            check(&s, &json!({"document": "a", "limit": 0}), "").unwrap_err(),
            "limit must be at least 1"
        );
        assert_eq!(
            check(&s, &json!({"document": "a", "limit": 1.5}), "").unwrap_err(),
            "limit must be an integer"
        );
        assert_eq!(
            check(&s, &json!({"document": "a", "part": "x"}), "").unwrap_err(),
            "part must be one of \"summary\", \"nets\""
        );
        assert_eq!(
            check(&s, &json!({"document": "a", "at": {"x": 1}}), "").unwrap_err(),
            "at.y is missing"
        );
        assert_eq!(
            check(&s, &json!({"document": "a", "points": [1, "b"]}), "").unwrap_err(),
            "points[1] must be a number"
        );
        assert_eq!(
            check(&s, &json!({"document": "a", "points": [1]}), "").unwrap_err(),
            "points needs at least 2 items"
        );
    }
}
