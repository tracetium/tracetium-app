//! The impedance tools as `tools/list` shows them.

use serde_json::{json, Value};

use crate::tools::{obj, out, paging, ToolDef};

const DOCUMENT: &str = "Board document when the project has several";
const RAIL: &str = "Supply net of the setup";

fn number(low: &str, what: &str) -> Value {
    json!({"type": ["number", "null"], low: 0, "description": what})
}

/// The values of a capacitor and what else an entry holds.
fn capacitor(more: Value, required: &[&str]) -> Value {
    let mut props = json!({
        "capacitance_uf": number("exclusiveMinimum", "At the voltage of the rail, not the printed value"),
        "esr_ohm": number("exclusiveMinimum", "Series resistance"),
        "esl_nh": number("minimum", "Inductance of the part itself, without its connection")});
    if let (Some(all), Value::Object(more)) = (props.as_object_mut(), more) {
        all.extend(more);
    }
    obj(props, required)
}

fn output(more: Value) -> Value {
    let objects = json!({"type": "array", "items": {"type": "object"}});
    let texts = json!({"type": "array", "items": {"type": "string"}});
    let (text, number) = (
        json!({"type": ["string", "null"]}),
        json!({"type": ["number", "null"]}),
    );
    let flag = json!({"type": "boolean"});
    let maybe = json!({"type": ["object", "null"]});
    let mut props = json!({"board": {"type": "string"}, "setup_document": {"type": "string"}, "unsaved": flag,
        "on_disk": flag, "rail": {"type": "string"}, "supplies": texts, "returns": texts, "parts": texts,
        "return": text, "load": text, "load_pin": text, "regulators": objects, "eps_r": number,
        "loss_tangent": number, "target": {"type": "object"}, "f_min_hz": number, "f_max_hz": number,
        "given_capacitors": objects, "candidates": objects, "board_read": flag, "read_outdated": flag,
        "board_dielectric": {"type": "object"}, "capacitors": objects, "maybe_capacitors": objects,
        "missing": texts, "notes": texts, "free_places": texts, "offered_parts": texts, "proposal_missing": texts,
        "result": maybe, "proposal": maybe, "last_error": text, "model": {"type": "string"},
        "beta": {"type": "string"}});
    if let (Some(all), Value::Object(more)) = (props.as_object_mut(), more) {
        all.extend(more);
    }
    out(props)
}

/// What shapes the answer: the part of the resonances and single frequencies.
fn reading(mut props: Value) -> Value {
    let (offset, limit) = paging();
    props["offset"] = offset;
    props["limit"] = limit;
    props["at_hz"] = json!({"type": "array", "maxItems": 20, "items": {"type": "number", "exclusiveMinimum": 0},
        "description": "Also answer the impedance at these frequencies of the calculated range"});
    props["document"] = json!({"type": "string", "description": DOCUMENT});
    props
}

pub fn tools() -> Vec<ToolDef> {
    let rail = json!({"type": "string", "minLength": 1, "maxLength": 1000, "description": RAIL});
    let name = json!({"type": "string", "minLength": 1, "maxLength": 200});
    let or_null = |what: &str| json!({"type": ["string", "null"], "minLength": 1, "maxLength": 1000, "description": what});
    let hertz =
        json!({"type": ["integer", "null"], "minimum": 1, "maximum": 1_000_000_000_000_i64});
    let regulator = obj(
        json!({"designator": name, "remove": {"type": "boolean"},
            "output_resistance_ohm": number("exclusiveMinimum", "For small changes of the current"),
            "output_inductance_nh": number("minimum", "In series with it")}),
        &["designator"],
    );
    let on_board = capacitor(
        json!({"designators": {"type": "array", "minItems": 1, "maxItems": 5000, "items": name},
            "left_out": {"type": "boolean", "description": "Calculate without them; their places are free for a proposal"}}),
        &["designators"],
    );
    let to_choose = capacitor(
        json!({"name": name, "remove": {"type": "boolean"}}),
        &["name"],
    );
    vec![
        ToolDef {
            name: "power_get_impedance",
            title: "Impedance of a supply rail",
            description: "The Impedance part of the Power Analysis panel for one rail: the input the user has given \
                (return, load the rail is seen from, regulators, dielectric, target = supply_v x ripple / step_a, \
                frequency range, capacitor values) and the last results. capacitors = what was found on the board, \
                equal parts together, with evidence (why they are taken as capacitors) and from_user (which values \
                the user gave; the others are the board's); maybe_capacitors = only the designator says so. null = \
                not given, never 0. missing = what is needed before a calculation. result: highest impedance, \
                above_target (frequency ranges above the target; null without a target), resonances (peak = \
                parallel, dip = series), cautions of the calculation; outdated = the board or a value changed since. \
                notes, cautions, model and beta say how far to trust it: pass them on to the user. Nothing is \
                calculated or changed; capacitors is empty until power_run_impedance has read the board.",
            input: obj(reading(json!({"rail": {"type": "string", "minLength": 1, "maxLength": 1000,
                "description": "Supply net; default: the one the panel shows first"}})), &[]),
            output: output(json!({})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "power_set_impedance",
            title: "Change the impedance input of a rail",
            description: "Changes what is given for the impedance of a rail; only what is named changes, everything \
                in one undo step of the setup (Change Impedance Input). rail must be a supply and return a ground of \
                the setup (power_set_setup). load = the part the rail is seen from, load_pin = one of its supply pins \
                (null: the first that reaches the planes). capacitors: the same values for all designators of an \
                entry; they replace what the board says, null takes a value back. candidates = parts a proposal may \
                use beside those of the rail. A regulator or candidate goes with remove. target.supply_v null = the \
                voltage of the power tree. Never invent an ESR, an ESL, a loss tangent, a ripple or a current step: \
                take them from a data sheet or the user and say which. An unknown name is refused and nothing \
                changes. Returns the input as power_get_impedance.",
            input: obj(json!({"document": {"type": "string", "description": DOCUMENT}, "rail": rail,
                "return": or_null("Ground net of the setup"), "load": or_null("Designator"),
                "load_pin": or_null("Pin number"),
                "regulators": {"type": "array", "maxItems": 100, "items": regulator},
                "eps_r": {"type": ["number", "null"], "minimum": 1, "maximum": 1000,
                    "description": "Permittivity between the planes, instead of the layer stack's"},
                "loss_tangent": {"type": ["number", "null"], "minimum": 0, "maximum": 1},
                "target": obj(json!({
                    "supply_v": number("exclusiveMinimum", "Size of the voltage"),
                    "ripple_percent": {"type": ["number", "null"], "exclusiveMinimum": 0, "maximum": 100,
                        "description": "Allowed deviation in % of the voltage"},
                    "step_a": number("exclusiveMinimum", "Fast current step of the load")}), &[]),
                "f_min_hz": hertz, "f_max_hz": hertz,
                "capacitors": {"type": "array", "maxItems": 1000, "items": on_board},
                "candidates": {"type": "array", "maxItems": 100, "items": to_choose}}), &["rail"]),
            output: output(json!({"changed": {"type": "boolean"}, "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "power_run_impedance",
            title: "Calculate the impedance of a rail",
            description: "Calculate Impedance of the panel: reads the planes, vias and capacitors of the rail from \
                the board and calculates the impedance over frequency at the load. Needs a return and a load. The \
                first run also finds out which values are missing: then result is null, missing lists them all and \
                nothing is calculated or assumed. A later run with a value still missing is refused with the list. \
                The answer comes when the calculation is done; the user can cancel it in the window. Returns the same \
                as power_get_impedance. Neither the board nor the setup is changed.",
            input: obj(reading(json!({"rail": rail})), &["rail"]),
            output: output(json!({})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "power_propose_capacitors",
            title: "Propose capacitors for a rail",
            description: "Propose Capacitors of the panel: searches which parts at the free places of the board \
                (free_places: not fitted, or left out by the user) keep the rail below its target. It chooses from \
                offered_parts and candidates. Needs a target, a calculated rail, a free place and a part; \
                proposal_missing lists what is not there. proposal: add (part, place, reason), verdict, remarks. \
                target_met false = this search found no solution, no proof that there is none. It is a proposal: \
                neither the board nor the setup is changed, and package and voltage rating of the parts are not \
                checked – tell the user. Returns the same as power_get_impedance.",
            input: obj(reading(json!({"rail": rail})), &["rail"]),
            output: output(json!({})),
            read_only: false,
            edits: false,
        },
    ]
}
