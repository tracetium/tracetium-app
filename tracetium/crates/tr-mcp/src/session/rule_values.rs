//! The values `set_rule` and `add_rule` write into the Rules editor's working copy.

use super::*;

/// One value of set_rule's `values` written into the working copy; Err = the sentence for the client.
pub(super) fn set_rule_value(
    w: &mut tr_ui::rules_editor::RulesEditor,
    key: u32,
    name: &str,
    v: &Value,
) -> Result<(), String> {
    use tr_model::rule_fields::FieldKind as K;
    let fields = w.form_fields(key);
    let Some(f) = fields
        .iter()
        .find(|f| f.key.eq_ignore_ascii_case(name))
        .or_else(|| fields.iter().find(|f| f.label.eq_ignore_ascii_case(name)))
    else {
        let names: Vec<&str> = fields
            .iter()
            .filter(|f| f.kind != K::Text)
            .map(|f| f.key.as_str())
            .collect();
        return Err(if names.is_empty() {
            format!("the rule has no value named {name:?} (this rule type has no editable values in this version)")
        } else {
            format!(
                "the rule has no value named {name:?}; its values: {}",
                names.join(", ")
            )
        });
    };
    let k = f.key.clone();
    match f.kind {
        K::Length => {
            let Some(n) = v
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=1000.0).contains(n))
            else {
                return Err(format!(
                    "{k} is a length: give a number of mm between 0 and 1000"
                ));
            };
            let c = file_grid(tr_model::units::mm(n));
            if k == tr_ui::rules_editor::CLEARANCE_FIELD {
                w.commit_clearance(key, c);
            } else {
                w.commit_length(key, &k, c);
            }
        }
        K::Bool => {
            let Some(on) = v.as_bool() else {
                return Err(format!("{k} is true or false"));
            };
            w.commit_bool(key, &k, on);
        }
        K::Flag => {
            let Some(on) = v.as_bool() else {
                return Err(format!("{k} is true or false"));
            };
            w.commit_flag(key, &k, on);
        }
        K::Int => {
            let Some(n) = v.as_i64().filter(|n| (0..=1_000_000).contains(n)) else {
                return Err(format!("{k} is a whole number between 0 and 1000000"));
            };
            w.set_param(key, &k, &n.to_string());
        }
        K::Float => {
            let Some(n) = v.as_f64().filter(|n| n.is_finite()) else {
                return Err(format!("{k} is a number"));
            };
            w.commit_float(key, &k, n);
        }
        K::Choice(list) => {
            let Some(t) = v.as_str() else {
                return Err(format!("{k} is one of: {}", list.join(", ")));
            };
            let Some(pick) = list
                .iter()
                .copied()
                .find(|c| c.eq_ignore_ascii_case(t.trim()))
            else {
                return Err(format!("{k} is one of: {}", list.join(", ")));
            };
            w.set_param(key, &k, pick);
        }
        K::Text => {
            return Err(format!("{k} is shown but not editable in this version"));
        }
    }
    Ok(())
}
