//! R14 phase 3 (Q-302): `create_symbol` – a new part of a schematic library of the project: one body rectangle, its
//! pins (number, name, type, side), the designator prefix and the footprint link, written at once by
//! [`tr_ui::project::OpenProject::create_lib_symbol`] (SCH Library › Add writes at once too). Without `library` the
//! part goes into the project's first SchLib, else into a new `<project>.SchLib` that joins the project. The library
//! the placement tools use is reloaded, so `list_library_parts` and `place_part` see the part at once.

use crate::session::{failed, ok, ToolError, ToolResult};
use serde_json::{json, Value};
use tr_model::units::to_mil;
use tr_ui::project::{pin_type, PinSide, SymbolError, SymbolPin, SymbolSpec, PIN_TYPES};
use tr_ui::TracetiumApp;

fn invalid(text: impl Into<String>) -> ToolError {
    ToolError::new("invalid", text)
}

/// A pin number or name given as a string (kept as typed) or a whole number: 1, 1.0 and 1e0 all give "1", so a
/// numeric pin number matches the pad of the same number; a fraction (or a number past 2^53) is refused.
fn text_or_number(what: &str, v: &Value) -> Result<String, ToolError> {
    let Value::Number(n) = v else {
        return Ok(v.as_str().unwrap_or_default().to_string());
    };
    if let Some(i) = n.as_i64() {
        return Ok(i.to_string());
    }
    if let Some(u) = n.as_u64() {
        return Ok(u.to_string());
    }
    match n.as_f64() {
        Some(f) if f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_992.0 => {
            Ok(format!("{}", f as i64))
        }
        _ => Err(invalid(format!("{what}: {n} is not a whole number"))
            .hint("give a whole number or a string such as \"A1\"")),
    }
}

fn pins_arg(args: &Value) -> Result<Vec<SymbolPin>, ToolError> {
    let Some(list) = args["pins"].as_array() else {
        return Err(invalid("pins: a list of pins is needed"));
    };
    let mut pins = Vec::with_capacity(list.len());
    for (i, p) in list.iter().enumerate() {
        let number = text_or_number(&format!("pin {} number", i + 1), &p["number"])?;
        let kind = p["type"].as_str().unwrap_or("passive");
        let electrical = pin_type(kind).ok_or_else(|| {
            let names: Vec<&str> = PIN_TYPES.iter().map(|(n, _)| *n).collect();
            invalid(format!("pin {number}: unknown type {kind:?}"))
                .hint(format!("types: {}", names.join(", ")))
        })?;
        let side_text = p["side"].as_str().unwrap_or("left");
        let side = PinSide::parse(side_text).ok_or_else(|| {
            invalid(format!("pin {number}: unknown side {side_text:?}"))
                .hint("left, right, top or bottom")
        })?;
        let position = match p.get("position") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_i64().ok_or_else(|| {
                invalid(format!(
                    "pin {} ({number}): position must be a whole number of mil",
                    i + 1
                ))
            })?),
        };
        pins.push(SymbolPin {
            number,
            name: text_or_number(&format!("pin {} name", i + 1), &p["name"])?,
            electrical,
            side,
            position,
        });
    }
    Ok(pins)
}

/// The tool `create_symbol`.
fn symbol_error(e: SymbolError) -> ToolError {
    match e {
        SymbolError::Invalid(t) => invalid(t),
        SymbolError::OutsideProject(t) => ToolError::new("outside_project", t)
            .hint("name a library inside the project folder, or omit library"),
        SymbolError::Failed(t) => failed(t),
    }
}

/// Place › Part reads the library `library` (a project document) from now on; a warning when it cannot reload it.
fn reload_place_library(app: &mut TracetiumApp, library: &str, warnings: &mut Vec<String>) {
    let Some(p) = app.project.as_ref() else {
        return;
    };
    let path = p.resolve(library);
    let before = app.messages.len();
    app.library_path = path.display().to_string();
    app.load_library();
    if app.messages.len() > before {
        warnings.push(format!(
            "the part was written, but Place › Part could not reload the library: {}",
            app.messages.last().cloned().unwrap_or_default()
        ));
    }
}

/// `import_library_items` for a `.kicad_sym` file (Q-301 step 7): the symbols named in `symbols` (default all, at
/// most 50) → new parts in a schematic library of the project ([`tr_ui::project::OpenProject::import_symbols`]);
/// Place › Part reads that library afterwards, as after `create_symbol`.
pub fn import_symbols(app: &mut TracetiumApp, src: &std::path::Path, args: &Value) -> ToolResult {
    let bad = || invalid("symbols: a list of symbol names of the file");
    let wanted: Vec<String> = match &args["symbols"] {
        Value::Null => Vec::new(),
        Value::Array(a) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(bad))
            .collect::<Result<_, _>>()?,
        _ => return Err(bad()),
    };
    if args["name"].as_str().is_some_and(|n| !n.trim().is_empty()) {
        return Err(invalid(
            "name renames a .kicad_mod footprint – for a .kicad_sym file name the symbols to import in symbols",
        ));
    }
    let Some(p) = app.project.as_mut() else {
        return Err(
            ToolError::new("no_project", "No project is open in the window")
                .hint("open one with the tool open_project"),
        );
    };
    let r = p
        .import_symbols(src, args["library"].as_str(), &wanted)
        .map_err(symbol_error)?;
    let mut warnings = r.warnings.clone();
    reload_place_library(app, &r.library, &mut warnings);
    app.messages.push(r.message.clone());
    let mut text = r.message.clone();
    for w in r.skipped.iter().chain(&warnings) {
        text.push_str(&format!(" – {w}"));
    }
    let parts: Vec<Value> = r
        .parts
        .iter()
        .map(|m| {
            json!({"name": m.name, "designator": m.designator, "pins": m.pins, "graphics": m.graphics,
                "footprint": m.footprint})
        })
        .collect();
    ok(
        text,
        json!({"library": r.library, "created_library": r.created, "parts": parts, "skipped": r.skipped,
            "warnings": warnings}),
    )
}

pub fn create_symbol(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let s = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    let spec = SymbolSpec {
        name: s("name"),
        prefix: s("prefix"),
        comment: s("comment"),
        description: s("description"),
        pins: pins_arg(args)?,
        footprint: args["footprint"].as_str().map(str::to_string),
    };
    let Some(p) = app.project.as_mut() else {
        return Err(
            ToolError::new("no_project", "No project is open in the window")
                .hint("open one with the tool open_project, or create one with create_project"),
        );
    };
    let library = args["library"].as_str();
    let made = p.create_lib_symbol(library, &spec).map_err(symbol_error)?;
    let path = p.resolve(&made.library);
    let tab_open = app
        .open_tabs()
        .contains(&tr_ui::Tab::Document(made.library.clone()));
    // the placement tools read this library from now on (Place › Part's own library field)
    let mut warnings = made.warnings.clone();
    let before = app.messages.len();
    app.library_path = path.display().to_string();
    app.load_library();
    if app.messages.len() > before {
        warnings.push(format!(
            "the part was written, but Place › Part could not reload the library: {}",
            app.messages.last().cloned().unwrap_or_default()
        ));
    }
    app.messages.push(format!(
        "Created part {} in {} (saved)",
        made.part, made.library
    ));
    let mut text = format!(
        "Created part {} ({}, {} pins) in {}",
        made.part,
        made.designator,
        made.pins.len(),
        made.library
    );
    if made.created {
        text.push_str(" – a new library, created and added to the project");
    }
    if let Some(f) = &made.footprint {
        text.push_str(&format!(" – footprint {f}"));
    }
    for w in &warnings {
        text.push_str(&format!(" – {w}"));
    }
    let undo = if tab_open {
        "written into the library file at once – undo does not take it back; the open library tab shows the part"
    } else {
        "written into the library file at once – undo does not take it back; the library is not open as a document"
    };
    let pins: Vec<Value> = made
        .pins
        .iter()
        .map(|(n, name, at)| {
            json!({"number": n, "name": name,
                "point": [to_mil(at.x).round(), to_mil(at.y).round()]})
        })
        .collect();
    ok(
        text,
        json!({"library": made.library, "created_library": made.created, "part": made.part,
            "designator": made.designator, "pins": pins, "footprint": made.footprint,
            "warnings": warnings, "undo": undo}),
    )
}
