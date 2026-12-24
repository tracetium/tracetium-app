//! Which components are capacitors, and what their texts say about them.

use std::fmt;

use tr_model::Component;

use crate::value::{quantity, Unit};

/// Why a component is taken as a capacitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    /// The caller stated values for it.
    Stated,
    /// A text of the component is a capacitance. Prefix and unit together ("100nF") are enough on their own, a value
    /// without the unit ("100n") only together with the designator.
    Value { text: String },
    /// The description starts with the word "capacitor" or "cap"; counts only together with the designator.
    Description { text: String },
    /// The designator is a "C" with a number. Never enough on its own.
    Designator,
}

impl fmt::Display for Evidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stated => write!(f, "values are stated for it"),
            Self::Value { text } => write!(f, "\"{text}\" is a capacitance"),
            Self::Description { text } => write!(f, "it is described as \"{text}\""),
            Self::Designator => write!(f, "its designator starts with C"),
        }
    }
}

/// The result of [`recognise`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Recognised {
    Capacitor(Vec<Evidence>),
    /// Only the designator says so.
    Maybe,
    No,
}

/// Decides whether `c` is a capacitor. `stated`: the caller gave values for it.
pub(crate) fn recognise(c: &Component, stated: bool) -> Recognised {
    let mut evidence = Vec::new();
    if stated {
        evidence.push(Evidence::Stated);
    }
    let mut enough = stated;
    if let Some((text, r)) = readings(c, &CAPACITANCE, Unit::Farad).into_iter().next() {
        enough |= r.explicit;
        evidence.push(Evidence::Value { text });
    }
    if let Some(text) = description(c) {
        evidence.push(Evidence::Description { text });
    }
    if designator_is_c(&c.designator) {
        enough |= !evidence.is_empty();
        evidence.push(Evidence::Designator);
        if !enough {
            return Recognised::Maybe;
        }
    }
    if enough {
        Recognised::Capacitor(evidence)
    } else {
        Recognised::No
    }
}

fn designator_is_c(designator: &str) -> bool {
    designator
        .strip_prefix(['C', 'c'])
        .is_some_and(|rest| rest.starts_with(|d: char| d.is_ascii_digit()))
}

fn description(c: &Component) -> Option<String> {
    let from_source = c.source.as_ref().map(|s| s.description.as_str());
    from_source
        .into_iter()
        .chain(parameters(c, "Description"))
        .find(|text| {
            words(text)
                .next()
                .is_some_and(|w| w == "CAP" || w == "CAPACITOR")
        })
        .map(str::to_string)
}

/// Upper case words of a text.
fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_uppercase)
}

/// Every value of a parameter, from both parameter lists of the component.
fn parameters<'c>(c: &'c Component, name: &'c str) -> impl Iterator<Item = &'c str> + 'c {
    c.parameters
        .iter()
        .chain(
            c.user_parameters
                .iter()
                .flatten()
                .map(|(name, text)| (name, text)),
        )
        .filter(move |(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, text)| text.as_str())
}

/// Texts that may hold a capacitance; `None` = the comment.
pub(crate) const CAPACITANCE: [Option<&str>; 3] = [None, Some("Value"), Some("Capacitance")];

/// The texts of `c` under `names`, in this order; a comment that names a parameter (`=Value`) is that parameter.
fn texts<'c>(c: &'c Component, names: &[Option<&'c str>]) -> Vec<&'c str> {
    names
        .iter()
        .flat_map(|name| -> Vec<&'c str> {
            match (name, c.comment.strip_prefix('=')) {
                (Some(name), _) => parameters(c, name).collect(),
                (None, Some(name)) => parameters(c, name.trim()).collect(),
                (None, None) => vec![c.comment.as_str()],
            }
        })
        .filter(|t| !t.trim().is_empty())
        .collect()
}

/// The different quantities in the texts of `c` under `names`.
pub(crate) fn readings(
    c: &Component,
    names: &[Option<&str>],
    unit: Unit,
) -> Vec<(String, crate::value::Reading)> {
    let mut out: Vec<(String, crate::value::Reading)> = Vec::new();
    for text in texts(c, names) {
        let Some(r) = quantity(text, unit) else {
            continue;
        };
        let same = |o: &crate::value::Reading| {
            (o.value - r.value).abs() <= 1e-6 * o.value.abs().max(r.value.abs())
        };
        match out.iter_mut().find(|(_, o)| same(o)) {
            // the same value once with and once without its unit
            Some((shown, known)) if r.explicit && !known.explicit => {
                known.explicit = true;
                *shown = text.to_string();
            }
            Some(_) => {}
            None => out.push((text.to_string(), r)),
        }
    }
    out
}

/// The text shown where a capacitance was expected.
pub(crate) fn value_text(c: &Component) -> String {
    texts(c, &CAPACITANCE)
        .first()
        .copied()
        .unwrap_or_default()
        .to_string()
}

/// The comment or the value says that the part is not placed: `100nF DNP`.
pub(crate) fn not_fitted(c: &Component) -> bool {
    std::iter::once(c.comment.as_str())
        .chain(parameters(c, "Comment"))
        .chain(parameters(c, "Value"))
        .flat_map(words)
        .any(|w| matches!(w.as_str(), "DNP" | "DNF" | "DNI" | "NOPOP"))
}
