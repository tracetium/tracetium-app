//! The tool table: what a chat client sees in `tools/list`. Only tools that work are listed – a tool of a later
//! phase appears here in the commit that implements it.
//!
//! Conventions told to the assistant in the descriptions: `document` = the path as the project lists it or just the
//! file name (any case); sheet coordinates in mil (x right, y up, origin bottom-left); board coordinates in mm; ids
//! are the model's own and stay valid while the document is open.

use serde_json::{json, Value};

/// One tool.
#[derive(Debug, Clone)]
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub input: Value,
    pub output: Value,
    /// The tool changes nothing (no document, no file, no Messages).
    pub read_only: bool,
    /// The tool changes a document's model (one undo step) – refused while the app waits for the user.
    pub edits: bool,
}

pub(crate) fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

pub(crate) fn out(props: Value) -> Value {
    json!({"type": "object", "properties": props})
}

pub(crate) fn paging() -> (Value, Value) {
    (
        json!({"type": "integer", "minimum": 0, "description": "Index of the first item (default 0)"}),
        json!({"type": "integer", "minimum": 1, "maximum": 1000, "description": "Most items returned (default 200)"}),
    )
}

fn point(description: &str) -> Value {
    json!({"type": "object", "description": description, "required": ["x", "y"], "additionalProperties": false,
        "properties": {"x": {"type": "number", "minimum": -1000000, "maximum": 1000000},
            "y": {"type": "number", "minimum": -1000000, "maximum": 1000000}}})
}

/// One entry of `devices` of `power_set_setup`.
fn power_device() -> Value {
    let mut props = serde_json::Map::new();
    for (key, v) in [
        (
            "id",
            json!({"type": "string", "description": "A device of power_get_setup"}),
        ),
        (
            "designator",
            json!({"type": "string", "minLength": 1, "maxLength": 200}),
        ),
        (
            "kind",
            json!({"type": "string", "enum": ["source", "regulator", "load", "series"]}),
        ),
        ("remove", json!({"type": "boolean"})),
        (
            "voltage_v",
            json!({"type": ["number", "null"], "description": "Source, regulator output"}),
        ),
        (
            "drop_v",
            json!({"type": ["number", "null"], "description": "Series: fixed drop from a to b"}),
        ),
    ] {
        props.insert(key.into(), v);
    }
    for (key, what) in [
        ("output_resistance_ohm", "Source, regulator; 0 = ideal"),
        (
            "max_current_a",
            "Source, regulator: the most it can deliver",
        ),
        ("bias_current_a", "Linear regulator: its own consumption"),
        ("current_a", "The whole load"),
        ("resistance_ohm", "Series part"),
    ] {
        let value = json!({"type": ["number", "null"], "minimum": 0, "description": what});
        props.insert(key.into(), value);
    }
    props.insert(
        "efficiency_percent".into(),
        json!({"type": ["number", "null"], "exclusiveMinimum": 0, "maximum": 100,
            "description": "Switching regulator"}),
    );
    props.insert(
        "pin_currents".into(),
        json!({"type": "array", "maxItems": 1000, "description": "Load: current per supply pin instead of current_a",
            "items": obj(json!({"pin": {"type": "string", "minLength": 1},
                "current_a": {"type": ["number", "null"], "minimum": 0}}), &["pin", "current_a"])}),
    );
    let pins = json!({"type": "array", "minItems": 1, "maxItems": 5000, "items": {"type": "string", "minLength": 1}});
    for key in [
        "pos", "neg", "in_pos", "in_neg", "out_pos", "out_neg", "a", "b",
    ] {
        let net = json!({"type": "string", "minLength": 1, "maxLength": 1000});
        props.insert(key.into(), obj(json!({"net": net, "pins": pins}), &["net"]));
    }
    obj(Value::Object(props), &[])
}

/// The answer of the setup tools of the power analysis: the setup and what `more` adds.
fn power_output(more: Value) -> Value {
    let objects = json!({"type": "array", "items": {"type": "object"}});
    let texts = json!({"type": "array", "items": {"type": "string"}});
    let mut props = json!({"board": {"type": "string"}, "setup_document": {"type": "string"},
        "unsaved": {"type": "boolean"}, "on_disk": {"type": "boolean"}, "rails": objects, "devices": objects,
        "ignored": texts, "limits": {"type": "object"}, "copper": {"type": "object"}, "detail": {"type": "string"},
        "missing": texts, "notes": texts, "complete": {"type": "boolean"}, "impedance": objects});
    if let (Some(all), Value::Object(more)) = (props.as_object_mut(), more) {
        all.extend(more);
    }
    out(props)
}

const DOC: &str = "Document path as the project lists it, or its file name";
const BOARD_LAYER: &str = "Layer name as the board shows it: a copper layer, an overlay, paste or solder mask layer, the keep-out layer or a mechanical layer – the error of a wrong name lists them";

/// Every tool, in the order `tools/list` returns them.
pub fn all() -> Vec<ToolDef> {
    let (offset, limit) = paging();
    let documents = json!({"type": "array", "items": {"type": "object"}});
    // footprint_wizard: one {min, max} entry per dimension key of the wizard window
    let dim_keys: serde_json::Map<String, Value> = ["L", "W", "T", "H", "D", "E", "b", "E1", "A1"]
        .iter()
        .map(|k| {
            (
                k.to_string(),
                json!({"type": "object", "additionalProperties": false,
                "properties": {"min": {"type": "number", "minimum": 0, "maximum": 1000},
                    "max": {"type": "number", "minimum": 0, "maximum": 1000}}}),
            )
        })
        .collect();
    let mut tools = vec![
        ToolDef {
            name: "get_status",
            title: "Application status",
            description: "What is open in the Tracetium window: the project, its documents (kind, loaded, modified, \
                saved at least once), the active document, the undo / redo step of every loaded document, and what the \
                application is waiting for the user to answer (tools that change documents are refused while it waits). \
                Call it first.",
            input: obj(json!({}), &[]),
            output: out(json!({"version": {"type": "string"}, "project": {"type": ["object", "null"]},
                "documents": documents, "active_document": {"type": ["string", "null"]},
                "waiting_for_user": {"type": ["string", "null"]}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "open_project",
            title: "Open a project",
            description: "Open a board project in the window, exactly like File › Open Project by Path: give the \
                project file (.PrjPcb, or a KiCad project .kicad_pro), its folder, or one of its documents. Replaces the \
                open project; refused while documents have unsaved changes (save them first or ask the user). The \
                answer's project.format says prjpcb or kicad. A KiCad project is read and saved in its own files \
                (.kicad_sch / .kicad_pcb, same format version); not every edit can be written to them yet – a tool \
                whose change the file cannot hold answers with cannot_save and its reason (undo takes it back). A \
                project linked to a Workspace of the reference tool (its file names a managed project) opens with \
                warning: saving into a Workspace working copy can conflict with its synchronisation – suggest a copy.",
            input: obj(json!({"path": {"type": "string", "maxLength": 4096, "description": "Project file, its folder or a document"}}), &["path"]),
            output: out(json!({"project": {"type": "object"}, "documents": documents,
                "warning": {"type": "string", "description": "Only for a project linked to a Workspace"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "open_document",
            title: "Show a document",
            description: "Open a document of the project as a tab in the window and bring it to the front (like a \
                double-click in the Projects panel), so the user sees what you work on.",
            input: obj(json!({"document": {"type": "string", "description": DOC}}), &["document"]),
            output: out(json!({"document": {"type": "string"}, "kind": {"type": "string"}})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "get_sheet",
            title: "Read a schematic sheet",
            description: "The objects of a schematic sheet as they are in the editor (unsaved edits included): sheet \
                size and snap grid, then the top-level objects with id, kind, position (mil), text / name, vertices; a \
                part (kind Component) lists its designator, comment, library reference, parameters (name → value, \
                visible, id; set_parameter changes them) and pins with the connection point of each pin. Filter by kind (Component, Wire, NetLabel, PowerPort, Port, Junction, Bus, \
                SheetSymbol, ParameterSet, …) and page with offset / limit. An Off Sheet Connector has the kind PowerPort \
                with off_sheet_connector true and its style. A directive (kind ParameterSet) lists its \
                parameters (ClassName = net class, DifferentialPair, DifferentialPairClassName). A compile mask (kind \
                CompileMask) has at, corner and collapsed; an object an active mask hides from the compiler carries \
                masked true. Drawings (kinds Polyline, Polygon, Rectangle, Ellipse, Arc – the draw_* tools) list \
                line_width, filled and their radius / angles.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "kinds": {"type": "array", "maxItems": 40, "items": {"type": "string"}, "description": "Only these kinds (default: all)"},
                "offset": offset, "limit": limit}), &["document"]),
            output: out(json!({"document": {"type": "string"}, "sheet": {"type": "object"}, "total": {"type": "integer"},
                "objects": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "get_board",
            title: "Read a board",
            description: "A board document as it is in the editor. part = summary (default): bounding box, copper \
                layers, object counts; components: designator, footprint, comment, position (mm), rotation, side, pads \
                with their nets, and parameters – the component's own parameter list in the board file, which \
                update_pcb brings from the part's parameters (absent when the file keeps no list for it); nets: name with pad / track / via counts, the net classes the net is in and its \
                differential pair; tracks, arcs, fills, vias, pads, polygons, texts: the objects with id, layer, net and geometry \
                in mm (a polygon pour also lists its copper, auto_naming, locked and `settings` – the fields \
                set_polygon_pour changes); regions: solid regions with their kind (copper, polygon_pour_cutout, board_cutout); dimensions: \
                dimension objects with index, kind, layer, the value text shown (e.g. 20.00mm), where that text \
                stands and the box of their lines – associative marks one that follows a pad or track; classes: \
                net classes, component classes and differential pair classes (kind net / component / \
                differential_pair) with their members by name – auto marks a class the board keeps itself, such \
                as All Components, whose member list is not stored, members_without_net are the names a net class lists \
                although the board has no such net; differential_pairs: name, positive and negative \
                net, the pair classes it is in. Classes and pairs come to the board with update_pcb (from the \
                schematic's directives, buses and sheets); these two parts only read them. connections: the \
                connection lines the window draws – every pair of points of a net that copper does not join yet \
                (net, from, to, length_mm; hidden marks a line of a net whose lines are switched off) with \
                to_route = how many are left; 0 = everything is routed. A net also lists connections_hidden, \
                remove_loops false and connection_color where set_net changed them; part polygons also \
                returns pour_order: per copper layer its pours, the one poured first (it wins every overlap) \
                first. Lists page with offset / limit.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "part": {"type": "string", "enum": ["summary", "components", "nets", "tracks", "vias", "pads", "polygons", "regions", "arcs", "fills", "texts", "dimensions", "classes", "differential_pairs", "connections"]},
                "offset": offset, "limit": limit}), &["document"]),
            output: out(json!({"document": {"type": "string"}, "part": {"type": "string"}, "total": {"type": "integer"},
                "items": {"type": "array", "items": {"type": "object"}}, "summary": {"type": "object"},
                "to_route": {"type": "integer"}, "hidden": {"type": "integer"},
                "hidden_nets": {"type": "array", "items": {"type": "string"}},
                "pour_order": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "list_parts",
            title: "Parts of the schematics",
            description: "Every part placed on the project's schematic sheets (the list the Annotate window shows): \
                designator, sub-part, comment, library reference, sheet document and the component's id on that sheet; \
                classes = the component classes the design gives the part (its sheet, ClassName parameters), when any; \
                masked true = an active compile mask hides the part from the compiler (place_compile_mask).",
            input: obj(json!({"offset": offset, "limit": limit}), &[]),
            output: out(json!({"total": {"type": "integer"}, "parts": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "list_nets",
            title: "Nets",
            description: "source = schematic (default): the nets of the compiled project – the same compilation \
                Project › Validate runs – each with its name, whether the name comes from a label / port / power port, \
                its pins (designator-pin), the net classes the design puts it in and its differential pair (from \
                directives, buses and the project's class options); class_warnings lists what the schematic defines \
                but update_pcb cannot transfer. source = board: the nets of a board document with pad, track and via \
                counts (document required when the project has several boards).",
            input: obj(json!({"source": {"type": "string", "enum": ["schematic", "board"]},
                "document": {"type": "string", "description": DOC}, "offset": offset, "limit": limit}), &[]),
            output: out(json!({"source": {"type": "string"}, "total": {"type": "integer"},
                "nets": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "export_design",
            title: "Design facts for a review",
            description: "Everything a design review needs in one answer – the data `tracetium --export-design` writes                 as design.json: project, documents, variants, parts with parameters, footprint and the variants that                 do not fit them (DNP), every pin with its electrical type and net, nets with identifiers, classes and                 differential pairs, every schematic sheet with size, title-block facts, texts as stored and as shown                 and No-ERC markers. not_exported_yet lists what the answer does not cover (the sheet pictures:                 get_image).",
            input: obj(json!({}), &[]),
            output: out(json!({"format": {"type": "string"}, "parts": {"type": "array", "items": {"type": "object"}},
                "nets": {"type": "array", "items": {"type": "object"}},
                "sheets": {"type": "array", "items": {"type": "object"}},
                "not_exported_yet": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "get_mcad_snapshot",
            title: "Boards for a mechanical design program",
            description: "The boards of a project or a multi-board assembly as a mechanical design program needs them, \
                in mm: outline, cutouts, holes, thickness, the place of each board in the assembly (transform_4x4) and \
                every part with its side, position, height and 3D models (name, checksum, transform, box). Read from \
                the files on disk, so unsaved changes are not in it (unsaved lists them). Long answers are cut to \
                256 KiB: left_out says what is missing; board and offset ask for the rest. The geometry itself: \
                `tracetium --mcad-snapshot <project> --models-dir <folder>` writes STEP files.",
            input: obj(json!({"project": {"type": "string", "description": "A project, board or assembly file in the \
                    folder of the open project or in the projects folder (default: the open project)"},
                "board": {"type": "string", "description": "Only the board with this board_id"},
                "offset": {"type": "integer", "minimum": 0, "description": "Index of the first part of each board \
                    (default 0)"}}), &[]),
            output: out(json!({"name": {"type": "string"}, "content_sha256": {"type": "string"},
                "boards": {"type": "array", "items": {"type": "object"}},
                "warnings": {"type": "array", "items": {"type": "object"}},
                "unsaved": {"type": "array", "items": {"type": "string"}},
                "left_out": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "get_rules",
            title: "Design rules of a board",
            description: "The design rules of a board document as the Rules editor lists them: name, kind, enabled, \
                priority (1 = highest), scopes and the main value in mm. `fields` = the values of the rule's Constraints \
                form – field (the name set_rule takes), label, type (length_mm, boolean, integer, number, choice, \
                read_only) and value.",
            input: obj(json!({"document": {"type": "string", "description": DOC}}), &["document"]),
            output: out(json!({"document": {"type": "string"}, "total": {"type": "integer"},
                "rules": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "get_messages",
            title: "Messages panel",
            description: "The lines of the Messages panel (results of the last Validate / Design Rule Check and of \
                file commands): severity, text, and for a finding the document and the ids of the objects it is about.",
            input: obj(json!({"offset": offset, "limit": limit}), &[]),
            output: out(json!({"total": {"type": "integer"}, "messages": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "assembly_summary",
            title: "Read a multi-board assembly",
            description: "A multi-board assembly (.TrMbd: several boards joined connector to connector) as its tab                 shows it: boards (designator such as MB1, board project, board document, status – ok or why the board                 was not read; the placement in the space of the assembly: origin_mm = X / Y / Z of the board's origin,                 rotation = the 3 × 3 matrix row by row with p_assembly = rotation · p_board + origin, rotation_deg =                 the same as angles about X, then Y, then Z, side_up = top or bottom), connectors (name such as MB1:J1, pins, status – ok, changed on the board, not on the                 board any more, board not read) and connections (kind direct or harness, the two connectors, the                 pin map as pairs [pin of a, pin of b]). assembly = the path or file name of an assembly open in                 the window (unsaved edits included, boards as the tab read them last), or the path of a .TrMbd                 file – then it is read from the disk with its boards and nothing opens; omitted = the assembly                 open in the window. Changes nothing. The board projects are only ever read.",
            input: obj(json!({"assembly": {"type": "string", "maxLength": 4096,
                "description": "Path or file name of an open assembly, or the path of a .TrMbd file (default: the open one)"}}), &[]),
            output: out(json!({"assembly": {"type": "string"}, "name": {"type": "string"}, "open": {"type": "boolean"},
                "modified": {"type": "boolean"}, "harness_libraries": {"type": "array", "items": {"type": "string"}},
                "boards": {"type": "array", "items": {"type": "object"}},
                "connectors": {"type": "array", "items": {"type": "object"}},
                "connections": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "assembly_check",
            title: "Check a multi-board assembly",
            description: "What Assembly › Check Assembly finds in a multi-board assembly (.TrMbd), without touching                 the Messages panel or the tab: findings with kind (missing_board, unresolved_connector,                 duplicate_reference, connector_in_several_connections, pin_count_differs, mapped_pin_missing,                 pin_in_several_pairs, net_names_differ, power_nets_joined), severity (error, warning, info), the                 sentence the window shows and target = the row it is about (board, connector, connection, pair                 of a pin map, system net); and system_nets = the board nets joined through the pin maps of the                 direct connections, members such as MB1:GND, named after the first member. net_names_differ is                 information only (boards may name one net differently); power_nets_joined means one system net                 holds two different named nets of one board (a likely short across the connector). assembly as                 for assembly_summary. Findings page with offset / limit.",
            input: obj(json!({"assembly": {"type": "string", "maxLength": 4096,
                "description": "Path or file name of an open assembly, or the path of a .TrMbd file (default: the open one)"},
                "offset": offset, "limit": limit}), &[]),
            output: out(json!({"assembly": {"type": "string"}, "open": {"type": "boolean"}, "summary": {"type": "string"},
                "errors": {"type": "integer"}, "warnings": {"type": "integer"}, "infos": {"type": "integer"},
                "total": {"type": "integer"}, "findings": {"type": "array", "items": {"type": "object"}},
                "system_nets": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "harness_library_summary",
            title: "Read a harness library",
            description: "What a harness library (.TrHlib: connector families, cable-side housings, crimp contacts \
                and the board connector MPN → family table) holds: id, name, the number of rows per table, the \
                families (name, maker, pitch_mm, rows, keying variants) and the incomplete rows (a required value \
                missing – the lookups skip them). in_use / position say whether and where the file is in the list of \
                libraries in use (the open assembly's own list first, then Tools › Preferences › Harness \
                Libraries). Only a library in use or a .TrHlib inside the open project's folder is read; any other \
                path is refused with not_allowed. Changes nothing.",
            input: obj(json!({"path": {"type": "string", "minLength": 1, "maxLength": 4096,
                "description": "Path of the .TrHlib file (relative = inside the open project's folder)"}}), &["path"]),
            output: out(json!({"path": {"type": "string"}, "in_use": {"type": "boolean"},
                "position": {"type": ["integer", "null"]}, "id": {"type": "string"}, "name": {"type": "string"},
                "counts": {"type": "object"}, "families": {"type": "array", "items": {"type": "object"}},
                "incomplete": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "connector_family",
            title: "Family of a board connector",
            description: "The connector family of a board component as Properties › HARNESS shows it: the MPN \
                (from the first non-empty parameter of Preferences › Harness Libraries, default MPN, Manufacturer \
                Part Number, Part Number – mpn_parameter names it), the maker, and the row of a library's board MPN \
                table it was found in (family name and id, library, role, positions, rows, keying). known false = \
                unknown family, reason says why (no MPN, MPN in no table, no library readable); never a guess from \
                the name. warnings: the footprint's pad count differs from the table. libraries = the libraries in \
                use in lookup order (the first one wins), not_read = listed files that could not be read. The \
                board is the open project's (document when it has several). Changes nothing.",
            input: obj(json!({"project": {"type": "string", "maxLength": 4096,
                    "description": "The open project's file, file name or name (default: the open project)"},
                "designator": {"type": "string", "minLength": 1, "maxLength": 200, "description": "Component designator, e.g. J1"},
                "document": {"type": "string", "description": "Board document when the project has several"}}), &["designator"]),
            output: out(json!({"document": {"type": "string"}, "designator": {"type": "string"},
                "mpn": {"type": "string"}, "mpn_parameter": {"type": "string"}, "maker": {"type": "string"},
                "known": {"type": "boolean"}, "family": {"type": ["object", "null"]}, "reason": {"type": "string"},
                "warnings": {"type": "array", "items": {"type": "string"}}, "notes": {"type": "array", "items": {"type": "string"}},
                "libraries": {"type": "array", "items": {"type": "string"}},
                "not_read": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "mating_parts",
            title: "Housings that mate with a board connector",
            description: "Every housing of the libraries in use judged against a board component's connector \
                (its family as connector_family finds it): compat verified (one names the other in its mates), \
                suggestion (same family, roles that mate, same positions, rows and keying) or incompatible with \
                mismatch = the first failing condition (family, role, positions, rows, keying) and the reason in \
                words. offered = verified + suggestion, the ones Properties lists; they come first, then the \
                incompatible ones. An unknown family gives no housings and the lookup's reason. Page with offset / \
                limit. Changes nothing.",
            input: obj(json!({"project": {"type": "string", "maxLength": 4096,
                    "description": "The open project's file, file name or name (default: the open project)"},
                "designator": {"type": "string", "minLength": 1, "maxLength": 200, "description": "Component designator, e.g. J1"},
                "document": {"type": "string", "description": "Board document when the project has several"},
                "offset": offset, "limit": limit}), &["designator"]),
            output: out(json!({"document": {"type": "string"}, "designator": {"type": "string"},
                "lookup": {"type": "object"}, "offered": {"type": "integer"}, "total": {"type": "integer"},
                "mates": {"type": "array", "items": {"type": "object"}},
                "libraries": {"type": "array", "items": {"type": "string"}},
                "not_read": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "contact_options",
            title: "Crimp contacts of a housing for a wire",
            description: "The crimp contacts of a housing (by MPN, first library in use that holds it) whose wire \
                range and insulation range take the given wire, both bounds included: fits (sorted: the mate's \
                plating first, then the highest current rating; a contact of another plating than mate_plating \
                carries a mixed-plating warning) and rejected with the reason per contact. Both wire values are \
                required – no cross-section is assumed or recommended. Changes nothing.",
            input: obj(json!({"housing_mpn": {"type": "string", "minLength": 1, "maxLength": 200},
                "wire_um2": {"type": "integer", "minimum": 1, "maximum": 1000000000,
                    "description": "Wire cross-section in µm² (0.5 mm² = 500000)"},
                "insulation": {"type": "number", "exclusiveMinimum": 0, "maximum": 100,
                    "description": "Insulation diameter of the wire in mm"},
                "mate_plating": {"type": "string", "enum": ["Sn", "Au", "Ag", "other"],
                    "description": "Plating of the mating contacts, for the mixed-plating warning"}}),
                &["housing_mpn", "wire_um2", "insulation"]),
            output: out(json!({"housing": {"type": "object"}, "wire": {"type": "object"},
                "fits": {"type": "array", "items": {"type": "object"}},
                "rejected": {"type": "array", "items": {"type": "object"}}, "reason": {"type": "string"},
                "libraries": {"type": "array", "items": {"type": "string"}},
                "not_read": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "power_get_setup",
            title: "Setup of the power analysis",
            description: "The setup of the power analysis of a board (the one the Power Analysis panel of Tools › Power \
                Analysis… edits): rails (net, role supply / ground / not_power; a supply also has its nominal \
                voltage_v and the current its loads draw – total_a, or at_least_a with the devices whose current is \
                unknown), devices (source, regulator, load, series part; id, pins per net, values – null = not \
                given, never 0), ignored components, limits (state estimate = filled in by the program with a reason \
                and not confirmed by the user, set, off), copper (temperature_assumed = nobody gave it) and detail. \
                missing = what is still needed or does not fit the design before anything can be computed, complete \
                = there is no such point, notes = worth a look. impedance = the supplies with an impedance input \
                (power_get_impedance shows it). proposals = nets that look like power nets and are not in the setup, \
                with the reasons; name_only = nothing but the name speaks for it: ask the user before you take it \
                in. A board without a setup answers with empty rails and the proposals. Nothing is computed or \
                changed.",
            input: obj(json!({"document": {"type": "string", "description": "Board document when the project has several"},
                "offset": offset, "limit": limit}), &[]),
            output: power_output(json!({"proposals": {"type": "array", "items": {"type": "object"}},
                "proposals_total": {"type": "integer"}, "warnings": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "power_set_setup",
            title: "Change the setup of the power analysis",
            description: "Changes the setup of the power analysis of a board; only what is named changes, everything in one \
                undo step (Power Analysis Setup). An unknown net, component or pin is refused by its name and \
                nothing changes. rails: role undecided takes a net out of the setup (its devices must go in the same \
                call). devices: without id a new device (designator and kind needed), with id a change of that one, \
                with id and remove it goes. Terminals: source and load pos + neg, regulator in_pos, in_neg, out_pos, \
                out_neg, series a + b; a terminal without pins takes every pin of the component on that net, and its \
                net must be a rail of the setup or of this call. A part that feeds or loads several rails is one \
                device per rail. Values are plain numbers in the unit of their name; null = not given. Never invent \
                a current, voltage or resistance: leave it out and tell the user what is missing. A series part \
                needs drop_v 0 unless it has a fixed drop (a diode). limits: a number, \"confirm\" (the user agrees \
                with the estimate), \"estimate\" or \"off\". A supply that leaves or changes its role loses its \
                impedance input: impedance_dropped names it. The setup is a file of its own beside the project; no \
                design file changes. save, undo and redo take setup_document as their document. Returns the setup as \
                power_get_setup, without proposals.",
            input: obj(json!({"document": {"type": "string", "description": "Board document when the project has several"},
                "rails": {"type": "array", "maxItems": 1000, "items": obj(json!({
                    "net": {"type": "string", "minLength": 1, "maxLength": 1000},
                    "role": {"type": "string", "enum": ["supply", "ground", "not_power", "undecided"]}}), &["net", "role"])},
                "devices": {"type": "array", "maxItems": 1000, "items": power_device()},
                "ignore": {"type": "array", "maxItems": 1000, "items": {"type": "string", "minLength": 1},
                    "description": "Designators left out on purpose; their devices go"},
                "unignore": {"type": "array", "maxItems": 1000, "items": {"type": "string", "minLength": 1}},
                "limits": obj(json!({
                    "max_drop_percent": {"type": ["number", "string"], "description": "Voltage drop in % of the rail"},
                    "max_current_density_a_per_mm2": {"type": ["number", "string"]},
                    "max_hole_current_a": {"type": ["number", "string"], "description": "Current of one via or plated hole"}}), &[]),
                "copper": obj(json!({
                    "temperature_c": {"type": ["number", "null"], "minimum": -100, "maximum": 300},
                    "plating_um": {"type": ["number", "null"], "exclusiveMinimum": 0, "maximum": 1000,
                        "description": "Copper on the hole walls, µm"}}), &[]),
                "detail": {"type": "string", "enum": ["coarse", "normal", "fine"]}}), &[]),
            output: power_output(json!({"changed": {"type": "boolean"}, "undo": {"type": ["string", "null"]},
                "impedance_dropped": {"type": "array", "items": {"type": "string"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "validate",
            title: "Validate the project (ERC)",
            description: "Run Project › Validate PCB Project: compile every schematic as it is in the editor and run \
                the electrical rules check. Replaces the Messages panel; returns the counts and the first messages. \
                Checks never run by themselves – call this after your edits.",
            input: obj(json!({}), &[]),
            output: out(json!({"summary": {"type": "string"}, "errors": {"type": "integer"}, "warnings": {"type": "integer"},
                "total": {"type": "integer"}, "messages": {"type": "array", "items": {"type": "object"}}})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "create_project",
            title: "Create a project",
            description: "File › New › Project…: create an empty board project <name>.PrjPcb in the folder \
                location (in a new sub-folder <name> unless create_folder is false) and open it. Only inside the \
                application's projects folder (<Documents>/Tracetium/Projects – the default when location is \
                omitted, created when missing) or a folder the user allowed when starting the server \
                (--mcp-root <folder>); anything else is refused with not_allowed. Other locations must exist. An \
                existing file is never overwritten. Refused while documents have unsaved changes. Next: \
                add_document, then save each new document with a file name.",
            input: obj(json!({"location": {"type": "string", "maxLength": 4096, "description": "Folder the project goes into: the projects folder (default) or a folder inside it or inside an --mcp-root folder"},
                "name": {"type": "string", "maxLength": 120, "description": "Project name (letters, digits, space, - _ .)"},
                "create_folder": {"type": "boolean", "description": "Create the sub-folder <name> (default true)"}}), &["name"]),
            output: out(json!({"project": {"type": "object"}, "documents": documents})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "add_document",
            title: "Add a new document",
            description: "Projects › Add New to Project: add a blank schematic sheet or board to the open project and \
                show it. The document exists only in memory until it is saved – call save with document and file_name. \
                In a KiCad project the new sheet gets a sheet symbol on the root sheet and the new board the project's \
                name; both have a fixed file name (save without file_name), and a project that already has its board \
                gets no second one.",
            input: obj(json!({"kind": {"type": "string", "enum": ["schematic", "pcb"]}}), &["kind"]),
            output: out(json!({"document": {"type": "string"}, "kind": {"type": "string"}, "saved_once": {"type": "boolean"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "add_existing_document",
            title: "Add an existing document",
            description: "Projects › Add Existing to Project…: a document file that already exists (.SchDoc, \
                .PcbDoc, .SchLib, .PcbLib, .IntLib, .OutJob) joins the open project – for example a footprint \
                library, so that update_pcb finds its footprints. path = the file; a relative path starts in the \
                project folder. The file itself is not changed or copied: the project file gets one more line, at \
                once – there is no undo step and no save is needed. A sheet, board or output job must lie inside the \
                project folder; a library may lie anywhere (libraries are only read). A file already in the \
                project and a project file are refused. Refused in a KiCad project.",
            input: obj(json!({"path": {"type": "string", "minLength": 1, "maxLength": 1024}}), &["path"]),
            output: out(json!({"document": {"type": "string"}, "kind": {"type": "string"},
                "documents": {"type": "array", "items": {"type": "object"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "list_library_parts",
            title: "Parts of a schematic library",
            description: "The components of a schematic library (.SchLib / .IntLib) as the Place › Part window lists \
                them: name, description, number of pins and sub-parts. Without library: the project's first schematic \
                library (or the one loaded last). A relative name is looked up in the project folder. In a KiCad project: \
                the two columns of that window – `libraries` (Symbols of this sheet, then the symbol libraries of \
                the project's sym-lib-table that are found and switched on) and the symbols of `library` (default: \
                the symbols the sheet `document` already holds; default document: the first sheet), each with its \
                lib_id as `name` – the name place_part takes. Read only.",
            input: obj(json!({"library": {"type": "string", "maxLength": 1024, "description": "Library file (.SchLib / .IntLib), relative = in the project folder; in a KiCad project a library name of the answer's `libraries`"},
                "document": {"type": "string", "description": "KiCad projects only: the sheet whose own symbols are listed"},
                "offset": offset, "limit": limit}), &[]),
            output: out(json!({"library": {"type": "string"}, "total": {"type": "integer"},
                "libraries": {"type": "array", "items": {"type": "string"}}, "document": {"type": "string"},
                "parts": {"type": "array", "items": {"type": "object"}}})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "list_footprints",
            title: "Footprints of the project's footprint libraries",
            description: "The footprints in the project's footprint libraries (.PcbLib / .IntLib documents of the \
                project): name, description, number of pads and the library document. These are the names \
                update_pcb finds when it places or exchanges a part's footprint, and the names set_footprint \
                recognises. library = one of those documents (path or file name); without it all of them. Read only.",
            input: obj(json!({"library": {"type": "string", "maxLength": 1024, "description": "A footprint library document of the project"},
                "offset": offset, "limit": limit}), &[]),
            output: out(json!({"libraries": {"type": "array", "items": {"type": "string"}}, "total": {"type": "integer"},
                "footprints": {"type": "array", "items": {"type": "object"}},
                "unreadable": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "footprint_wizard",
            title: "New footprint from the IPC footprint wizard",
            description: "Tools › IPC Compliant Footprint Wizard… › Finish: an IPC-7351B land pattern (pads, \
                silkscreen, assembly and courtyard lines, 3D bodies) computed by the wizard window's own maths from \
                the package dimensions, written into a footprint library of the project. family = chip, melf, soic \
                (also SOP / TSSOP), sot23 (the 3-pin package), qfn or qfp; anything not given keeps the window's \
                example values of that family (0603 chip, MiniMELF, SOIC-8, SOT-23-3, QFN-16 3 × 3, TQFP-48 7 × 7). \
                dimensions in mm as min / max per key of the window: chip L W T H, melf L D T, soic / sot23 E L b D E1 \
                H A1, qfn D L b H A1, qfp E L b D H A1 (the error of a wrong key lists the family's keys). name empty = \
                the IPC-7351B name. library = a .PcbLib document of the project (path or file name); without it the \
                project's first .PcbLib; a project without one gets a new <project>.PcbLib in the project folder, \
                added to the project (created_library). Only a library inside the project folder is written; a name \
                the library already has is refused, nothing is overwritten. The library file is written at once – \
                no save is needed and there is no undo step. Errors of the values are the window's sentences.",
            input: obj(json!({
                "family": {"type": "string", "enum": ["chip", "melf", "soic", "sot23", "qfn", "qfp"]},
                "kind": {"type": "string", "enum": ["resistor", "capacitor", "inductor", "diode", "led", "fuse"],
                    "description": "Chip: any; MELF: resistor or diode; default resistor"},
                "density": {"type": "string", "enum": ["L", "N", "M"], "description": "Least, Nominal (default), Most material"},
                "dimensions": {"type": "object", "additionalProperties": false, "description": "mm; a missing min or max keeps the window's value",
                    "properties": (dim_keys)},
                "pins": {"type": "integer", "minimum": 1, "maximum": 1000, "description": "soic, sot23, qfn, qfp"},
                "pitch": {"type": "number", "exclusiveMinimum": 0, "maximum": 100, "description": "Pin pitch e in mm"},
                "exposed_pad": {"type": ["object", "null"], "description": "qfn: exposed pad {x, y} in mm; null = none",
                    "required": ["x", "y"], "additionalProperties": false, "properties": {"x": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000},
                        "y": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000}}},
                "name": {"type": "string", "maxLength": 31, "description": "Footprint name; empty = the IPC-7351B name"},
                "library": {"type": "string", "maxLength": 1024, "description": "A .PcbLib document of the project"}}),
                &["family"]),
            output: out(json!({"name": {"type": "string"}, "library": {"type": "string"},
                "created_library": {"type": "boolean"}, "pads": {"type": "integer"}, "bodies": {"type": "integer"},
                "family": {"type": "string"}, "density": {"type": "string"}, "dimensions": {"type": "object"},
                "warnings": {"type": "array", "items": {"type": "string"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "import_library_items",
            title: "Import a footprint or symbol file into a project library",
            description: "The footprint of a .kicad_mod file → a new footprint in a footprint library of the project                 (written at once, read back before the file is replaced). path = the .kicad_mod file (anywhere,                 read only; a relative path is taken from the project folder; files over 16 MB and newer format                 versions are refused with the reason). library = a .PcbLib document of the project (path or file                 name); without it the project's first .PcbLib; a project without one gets a new <project>.PcbLib in                 the project folder, added to the project (created_library). name empty = the footprint name of the                 file. Kept: pads (position, shape, size, hole, layers), lines / arcs / rectangles on top copper, top                 overlay, Mechanical 13 (fab) and Mechanical 15 (courtyard). Everything else (back-side and other                 layers, texts, filled polygons, 3D models, pads the library cannot hold) is listed in losses, never                 dropped silently. Only a library inside the project folder is written; a name the library already                 has is refused, nothing is overwritten; a footprint of the library modified in the window is                 refused (save it first). No undo step. A .kicad_sym symbol library file → new parts in a schematic \
                library of the project instead: symbols = the names to import (default all, at most 50); library = a \
                .SchLib document of the project (as create_symbol; none → the first, else a new <project>.SchLib). \
                Per symbol unit 1 / body style 1: pins (number, name, type, position, length) with their ends on the \
                10-mil grid (a moved pin is named), body rectangles, polylines, polygons, circles and arcs, the \
                designator prefix from Reference, Value as the comment, the description, the footprint \
                model when a project PcbLib holds the Footprint name. Other units, the alternate style, texts and \
                pin shapes are warnings; a part name the library has is skipped (skipped), never overwritten.",
            input: obj(json!({"path": {"type": "string", "minLength": 1, "maxLength": 4096, "description": "The .kicad_mod file"},
                "library": {"type": "string", "maxLength": 1024, "description": "A .PcbLib document of the project"},
                "name": {"type": "string", "maxLength": 31, "description": "Footprint name; empty = the file's footprint name"},
                "symbols": {"type": "array", "maxItems": 50, "items": {"type": "string", "maxLength": 255},
                    "description": "Symbols of a .kicad_sym file to import; default all"}}),
                &["path"]),
            output: out(json!({"name": {"type": "string"}, "library": {"type": "string"},
                "created_library": {"type": "boolean"}, "pads": {"type": "integer"}, "lines": {"type": "integer"},
                "parts": {"type": "array", "items": {"type": "object"}},
                "skipped": {"type": "array", "items": {"type": "string"}},
                "warnings": {"type": "array", "items": {"type": "string"}},
                "losses": {"type": "array", "items": {"type": "string"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_footprint_model",
            title: "Attach a STEP model to a library footprint",
            description: "PCB Library › 3D Model… › Save to Library: the STEP file path becomes the 3D model of the \
                footprint in a footprint library of the project; the 3D bodies the footprint had are replaced. path = \
                a .step or .stp file (anywhere, read only; a relative path is taken from the project folder; at most \
                64 MB). rotation = turns about X, then Y, then Z in degrees, offset = the move after them in mm; Z 0 \
                is the top face of the board. remove = true takes the 3D bodies of the footprint away instead. \
                library = a .PcbLib document of the project (path or file name), default the first. Written at once \
                and read back before the file is replaced, no undo step. Parts already on a board keep the footprint \
                they were placed with until update_footprints.",
            input: obj(json!({"footprint": {"type": "string", "maxLength": 255},
                "library": {"type": "string", "maxLength": 1024, "description": "A .PcbLib document of the project"},
                "path": {"type": "string", "maxLength": 4096, "description": "The STEP file"},
                "offset": obj(json!({"x": {"type": "number"}, "y": {"type": "number"}, "z": {"type": "number"}}), &[]),
                "rotation": obj(json!({"x": {"type": "number"}, "y": {"type": "number"}, "z": {"type": "number"}}), &[]),
                "remove": {"type": "boolean"}}), &["footprint"]),
            output: out(json!({"library": {"type": "string"}, "footprint": {"type": "string"},
                "size_mm": {"type": ["array", "null"], "items": {"type": "number"},
                    "description": "Size of the model as it stands: X, Y, Z"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "update_footprints",
            title: "Take changed library footprints onto the board",
            description: "Tools › Update Footprints From Libraries…: lists the parts of a board whose footprint is not \
                the one of the project's footprint library any more (differences: pads, pad masks, vias, drawing, 3D model) and \
                gives them the library footprint as ONE undo step. A part keeps its place, side, turn, designator and \
                nets; masks and clearances set on single pads of the board are lost. dry_run true = only the list. \
                footprints = only these footprint names (default every listed one). A footprint without a pad that \
                has a net on the board is blocked and stays. missing = footprints no library of the project has. \
                Not for KiCad boards.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "dry_run": {"type": "boolean", "description": "Only list the parts (default false)"},
                "footprints": {"type": "array", "maxItems": 1000, "items": {"type": "string", "maxLength": 255}}}), &[]),
            output: out(json!({"document": {"type": "string"}, "updated": {"type": "integer"},
                "same": {"type": "integer", "description": "Parts as in the library"},
                "changed": {"type": "array", "items": {"type": "object"}},
                "missing": {"type": "array", "items": {"type": "object"}},
                "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_footprint",
            title: "Change the footprint of a part",
            description: "Properties › Footprint of a part on a schematic sheet: the name of the footprint the part \
                goes to the board with (its current PCB model). id = the part (get_sheet shows each part's \
                footprint). A part without a PCB model is refused – the window shows no field for it either. The \
                answer lists the project's footprint libraries that hold the name (in_libraries; empty = \
                update_pcb will not find it there). The board changes only with update_pcb, which then proposes \
                Change Footprint for the part. One undo step (Change Footprint).",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "id": {"type": "integer", "minimum": 0},
                "footprint": {"type": "string", "maxLength": 255}}), &["document", "id", "footprint"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "designator": {"type": "string"},
                "before": {"type": "string"}, "footprint": {"type": "string"},
                "in_libraries": {"type": "array", "items": {"type": "string"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "create_symbol",
            title: "Create a library part",
            description: "A new part in a schematic library of the project (.SchLib, written at once like SCH \
                Library › Add): one body rectangle, its pins on the 100-mil grid (300 mil long, pointing away from \
                the body), the designator prefix (default U → U?) and the footprint link. pins: number (unique), \
                name (may repeat), type (input, io, bidirectional, output, open_collector, passive, hiz, \
                open_emitter, power; default passive), side (left, right, top, bottom; default left) and optional \
                position = mil from the body's top edge (left / right) or left edge (top / bottom), a multiple of \
                100 – else the next free slot. footprint: linked when a footprint library of the project holds it \
                (list_footprints), else the answer warns and the part has no footprint. library: a project SchLib \
                or a new .SchLib name inside the project folder; without it the project's first SchLib, else a new \
                <project>.SchLib that joins the project. An existing file that is no project document is never \
                overwritten. comment = the part's Comment, stored as typed; a part without one shows its name when placed. \
                Returns the pin points relative to the part's reference point; list_library_parts and place_part see the part at once. Undo does not \
                take it back.",
            input: obj(json!({"name": {"type": "string", "maxLength": 31, "description": "Part name (no / \\ : ! |)"},
                "prefix": {"type": "string", "maxLength": 9, "description": "Designator prefix, 1-8 letters (default U)"},
                "comment": {"type": "string", "maxLength": 255},
                "description": {"type": "string", "maxLength": 255},
                "pins": {"type": "array", "minItems": 1, "maxItems": 500, "items": {"type": "object",
                    "required": ["number"], "additionalProperties": false, "properties": {
                    "number": {"type": ["string", "integer"]},
                    "name": {"type": ["string", "integer"]},
                    "type": {"type": "string", "enum": ["input", "io", "bidirectional", "output", "open_collector",
                        "passive", "hiz", "open_emitter", "power"]},
                    "side": {"type": "string", "enum": ["left", "right", "top", "bottom"]},
                    "position": {"type": "integer", "minimum": 100, "maximum": 20000}}}},
                "footprint": {"type": "string", "maxLength": 255, "description": "Footprint name of a project footprint library"},
                "library": {"type": "string", "maxLength": 1024, "description": "A project .SchLib, or a new .SchLib inside the project folder"}}),
                &["name", "pins"]),
            output: out(json!({"library": {"type": "string"}, "created_library": {"type": "boolean"},
                "part": {"type": "string"}, "designator": {"type": "string"},
                "pins": {"type": "array", "items": {"type": "object"}}, "footprint": {"type": ["string", "null"]},
                "warnings": {"type": "array", "items": {"type": "string"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_part",
            title: "Place a part",
            description: "Place › Part: put the library component name on a schematic sheet with its reference point \
                at `at` (mil; use multiples of the sheet's snap grid so pins meet wires). rotation 0 / 90 / 180 / 270 \
                counter-clockwise, mirror = mirrored left-right; designator and comment replace the library's (e.g. \
                R? → R1). One undo step. Returns the new component's id and the connection point of every pin – draw \
                wires to exactly those points. In a KiCad project: name = the symbol's lib_id as \
                list_library_parts lists it (Device:R), or the bare symbol name with library; a symbol the sheet \
                does not hold yet is embedded into the sheet file by save, once.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "name": {"type": "string", "maxLength": 255, "description": "Component name in the library"},
                "at": point("Reference point of the part, mil"),
                "rotation": {"type": "integer", "enum": [0, 90, 180, 270]},
                "mirror": {"type": "boolean"},
                "designator": {"type": "string", "maxLength": 255},
                "comment": {"type": "string", "maxLength": 255},
                "library": {"type": "string", "maxLength": 1024, "description": "Library file (default: as list_library_parts)"}}),
                &["document", "name", "at"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_wire",
            title: "Place a wire",
            description: "Place › Wire: one wire through the given vertices (mil), at least two, consecutive vertices \
                different. A wire connects where its END or a vertex meets a pin's connection point, another wire's \
                end, a net label or a power port; crossing wires do not connect. A wire that goes on from the end \
                of another one becomes part of it: id and object are then the joined wire. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "points": {"type": "array", "minItems": 2, "maxItems": 500, "items": point("Vertex, mil")}}),
                &["document", "points"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_bus",
            title: "Place a bus",
            description: "Place › Bus: one bus line through the given vertices (mil), at least two, consecutive \
                vertices different – drawn like a wire, with the bus tool's width. A bus carries no signal by \
                itself: the wires that leave it (through bus entries, place_bus_entry) are connected by their net \
                labels (D0, D1 …), and a net label such as D[0..7] placed ON the bus names it. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "points": {"type": "array", "minItems": 2, "maxItems": 500, "items": point("Vertex, mil")}}),
                &["document", "points"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_bus_entry",
            title: "Place a bus entry",
            description: "Place › Bus Entry: the short 45° line that joins a wire to a bus. It runs from `at` (mil) \
                100 mil sideways and 100 mil up or down: orientation 0 = to the upper right (default), 90 = upper \
                left, 180 = lower left, 270 = lower right. Put one end on the bus and end the wire on the other. \
                Both ends must lie on the sheet. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("First end, mil"),
                "orientation": {"type": "integer", "enum": [0, 90, 180, 270]}}), &["document", "at"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_text",
            title: "Place a text string",
            description: "Place › Text String: one line of free text with its lower-left corner at `at` (mil) – a \
                note for the reader, it connects nothing (a net name is place_net_label). At most 255 characters, \
                no |; line breaks are dropped (several lines: place_text_frame). set_text changes it later. One \
                undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Lower-left corner, mil"),
                "text": {"type": "string", "maxLength": 255}}), &["document", "at", "text"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_text_frame",
            title: "Place a text frame",
            description: "Place › Text Frame: a rectangle (opposite corners from / to, mil) holding a text of \
                several lines, wrapped and clipped to the frame – notes, a revision table, design remarks. It \
                connects nothing. No | in the text. Its Properties can be given at once, as in set_text_frame: \
                border, border_color, border_width, filled, fill_color, text_color (#RRGGBB), alignment, \
                word_wrap, clip_to_area. Unlike the canvas tool the frame is NOT filled unless filled is true, so \
                that it hides nothing under it; a border_color or border_width turns the border on. set_text \
                changes the text later, set_text_frame the Properties. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "from": point("One corner, mil"),
                "to": point("The opposite corner, mil"),
                "text": {"type": "string", "maxLength": 32000},
                "border": {"type": "boolean"},
                "border_color": {"type": "string", "pattern": "^#?[0-9A-Fa-f]{6}$"},
                "border_width": {"type": "string", "enum": ["smallest", "small", "medium", "large"]},
                "filled": {"type": "boolean"},
                "fill_color": {"type": "string", "pattern": "^#?[0-9A-Fa-f]{6}$"},
                "text_color": {"type": "string", "pattern": "^#?[0-9A-Fa-f]{6}$"},
                "alignment": {"type": "string", "enum": ["left", "center", "right"]},
                "word_wrap": {"type": "boolean"},
                "clip_to_area": {"type": "boolean"}}), &["document", "from", "to", "text"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "fill_title_block",
            title: "Fill the title block",
            description: "Fills the empty fields of a sheet's Standard title block: places the free texts =Title, \
                =DocumentNumber, =Revision, =SheetNumber, =SheetTotal and =DrawnBy into it, as a sheet template holds \
                them. Each shows the sheet parameter of that name, or the project parameter when the sheet has no \
                value; `unset` lists those without a value (number_sheets sets SheetNumber, SheetTotal and \
                DocumentNumber, set_project_options the project parameters). A field that already shows its \
                parameter (status present) or holds another text (occupied) is left alone, so calling it again \
                changes nothing. Only for the Standard block (not ANSI) of a sheet. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}}), &["document"]),
            output: out(json!({"document": {"type": "string"}, "placed": {"type": "integer"},
                "fields": {"type": "array", "items": {"type": "object"}},
                "unset": {"type": "array", "items": {"type": "string"}}, "undo": {"type": ["string", "null"]},
                "modified": {"type": "array", "items": {"type": "string"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "draw_line",
            title: "Draw a line on a sheet",
            description: "Place › Drawing Tools › Line: a drawn line through the given vertices (mil), at least two, \
                any angle – a picture for the reader (a border, an arrow, a divider). It is NOT a wire: it connects \
                nothing and the compiler ignores it (a connection is place_wire). line_width: smallest, small, \
                medium or large (default: the Line tool's own, small unless the user changed it). start_shape and \
                end_shape put an arrow, a tail, a circle or a square on the first and the last vertex, shape_size \
                (default smallest) is the size of both; they also grow with line_width. get_sheet lists \
                it as kind Polyline. One undo step (Place Line).",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "points": {"type": "array", "minItems": 2, "maxItems": 500, "items": point("Vertex, mil")},
                "line_width": {"type": "string", "enum": ["smallest", "small", "medium", "large"]},
                "start_shape": {"type": "string", "enum": ["none", "arrow", "solid_arrow", "tail", "solid_tail", "circle", "square"]},
                "end_shape": {"type": "string", "enum": ["none", "arrow", "solid_arrow", "tail", "solid_tail", "circle", "square"]},
                "shape_size": {"type": "string", "enum": ["smallest", "small", "medium", "large"]}}), &["document", "points"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "draw_polygon",
            title: "Draw a polygon on a sheet",
            description: "Place › Drawing Tools › Polygon: a closed drawn shape through the given vertices (mil), at \
                least three that are not on one line; the last vertex joins the first by itself. A picture only – \
                it connects nothing. filled (default: the tool's own, filled unless the user changed it) and \
                line_width (default large) are the tool's Properties. One undo step (Place Polygon).",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "points": {"type": "array", "minItems": 3, "maxItems": 500, "items": point("Vertex, mil")},
                "line_width": {"type": "string", "enum": ["smallest", "small", "medium", "large"]}, "filled": {"type": "boolean"}}), &["document", "points"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "draw_rectangle",
            title: "Draw a rectangle on a sheet",
            description: "Place › Drawing Tools › Rectangle: a drawn rectangle between the opposite corners from / \
                to (mil) – a box around a group of parts, a table cell. A picture only – it connects nothing and \
                is not a sheet symbol (place_sheet_symbol) or a text frame (place_text_frame). filled (default: \
                the tool's own, filled unless the user changed it – a filled rectangle is drawn UNDER the parts \
                placed on it) and line_width (default smallest) are the tool's Properties. One undo step \
                (Place Rectangle).",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "from": point("One corner, mil"),
                "to": point("The opposite corner, mil"), "line_width": {"type": "string", "enum": ["smallest", "small", "medium", "large"]}, "filled": {"type": "boolean"}}), &["document", "from", "to"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "draw_ellipse",
            title: "Draw an ellipse on a sheet",
            description: "Place › Drawing Tools › Ellipse: a drawn ellipse around center (mil) with the radius \
                radius_x along X and radius_y along Y (mil, both > 0; equal = a circle). The whole ellipse must \
                lie on the sheet. A picture only – it connects nothing. filled (default: the tool's own, filled \
                unless the user changed it) and line_width (default smallest) are the tool's Properties. One \
                undo step (Place Ellipse).",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "center": point("Centre, mil"),
                "radius_x": {"type": "number", "exclusiveMinimum": 0}, "radius_y": {"type": "number", "exclusiveMinimum": 0},
                "line_width": {"type": "string", "enum": ["smallest", "small", "medium", "large"]}, "filled": {"type": "boolean"}}), &["document", "center", "radius_x", "radius_y"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "draw_arc",
            title: "Draw an arc on a sheet",
            description: "Place › Drawing Tools › Arc: a drawn arc of the circle around center (mil) with the given \
                radius (mil, > 0), running counter-clockwise from start_angle to end_angle (degrees, 0 = to the \
                right, 90 = up; stored to 0.001°; equal angles = the full circle). The whole circle of the arc \
                must lie on the sheet. A picture only – it connects nothing. line_width default: the tool's own \
                (small). One undo step (Place Arc).",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "center": point("Centre, mil"),
                "radius": {"type": "number", "exclusiveMinimum": 0},
                "start_angle": {"type": "number"}, "end_angle": {"type": "number"},
                "line_width": {"type": "string", "enum": ["smallest", "small", "medium", "large"]}}), &["document", "center", "radius", "start_angle", "end_angle"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_sheet_symbol",
            title: "Place a sheet symbol",
            description: "Place › Sheet Symbol: a rectangle (opposite corners from / to, mil) that stands for a \
                child sheet of the project. name = its designator shown above the symbol; file_name = the bare \
                file name of the child sheet (default <name>.SchDoc) shown below it – a document of the project \
                with that file name becomes the child (add_document + save with that file_name makes one). The \
                symbol is placed without sheet entries; while no sheet symbol of the project has entries, the \
                automatic net scope joins nets across the sheets by name (net labels, ports and power ports of \
                the same name are one net) – list_nets shows the result. One undo step (Place Sheet Symbol).",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "from": point("One corner, mil"),
                "to": point("The opposite corner, mil"),
                "name": {"type": "string", "maxLength": 255},
                "file_name": {"type": "string", "maxLength": 255}}), &["document", "from", "to", "name"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}, "file_name": {"type": "string"}, "child_in_project": {"type": "boolean"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_net_label",
            title: "Place a net label",
            description: "Place › Net Label: a net label with the given name at `at` (mil) – put it ON a wire (on a \
                vertex or along a segment) to name that net. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Label position, mil"),
                "name": {"type": "string", "maxLength": 255}}), &["document", "at", "name"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_power_port",
            title: "Place a power port",
            description: "Place › Power Port: a power port for the net `name` (VCC, GND, +3V3 …) with its connection \
                point at `at` (mil) – put it on a wire end or a pin. style: Bar (default), Arrow, Circle, Wave, Power \
                Ground, Signal Ground, Earth and the GOST styles; orientation 0 / 90 / 180 / 270 = the direction the \
                symbol points to (0 right, 90 up, 180 left, 270 down). One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Connection point, mil"),
                "name": {"type": "string", "maxLength": 255},
                "style": {"type": "string", "maxLength": 40},
                "orientation": {"type": "integer", "enum": [0, 90, 180, 270]}}), &["document", "at", "name"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_off_sheet_connector",
            title: "Place an Off Sheet Connector",
            description: "Place › Off Sheet Connector: joins the net `name` to other sheets, with its connection point \
                at `at` (mil) – put it on a wire end or a pin. It joins only Off Sheet Connectors and ports of the \
                same name (letter case ignored), never a net label or a power port. Across sheets it joins in the \
                automatic (project without sheet entries), flat and global net scope; in a hierarchical project only \
                between the files that ONE sheet symbol names. style: Left (default) = its chevrons point back to \
                the connection point, Right = away from it; orientation 0 / 90 / 180 / 270 = the direction the symbol extends to from its connection \
                point (0 right, 90 up, 180 left, 270 down). One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Connection point, mil"),
                "name": {"type": "string", "maxLength": 255},
                "style": {"type": "string", "enum": ["Left", "Right"]},
                "orientation": {"type": "integer", "enum": [0, 90, 180, 270]}}), &["document", "at", "name"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_port",
            title: "Place a port",
            description: "Place › Port: a port named `name` with its connection point at `at` (mil) – put it on a \
                wire end. Ports with the same name connect sheets of the project. `io_type` sets the I/O type \
                (ERC and the arrow shape use it; default unspecified); `width` (mil) fixes the length, else the port \
                auto-sizes to its name. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Connection point, mil"),
                "name": {"type": "string", "maxLength": 255},
                "io_type": {"type": "string", "enum": ["unspecified", "output", "input", "bidirectional"]},
                "width": {"type": "number", "minimum": 100, "maximum": 10000, "description": "Port length, mil"}}),
                &["document", "at", "name"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_junction",
            title: "Place a junction",
            description: "Place › Junction: a manual junction at `at` (mil). Use it where two wires CROSS and must \
                connect – wires that end on each other connect by themselves. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Junction point, mil")}),
                &["document", "at"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_no_erc",
            title: "Place a No ERC directive",
            description: "Place › Directives › Generic No ERC: a No ERC mark at `at` (mil) – put it on the connection \
                point of a pin that is left unconnected on purpose, so Validate does not report it. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Pin connection point, mil")}),
                &["document", "at"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_directive",
            title: "Place a parameter set or differential pair directive",
            description: "Place › Directives › Parameter Set (kind parameter_set) or Differential Pair (kind \
                differential_pair): a directive at `at` (mil) – put it on a wire, on the connection point of a pin \
                or on a bus. net_class puts the net (every net of the bus) into that net class. A differential \
                pair needs TWO directives of kind differential_pair, one on each of two nets named alike with the \
                suffixes _P and _N (D_P / D_N → pair D); pair_class puts the pair into that differential pair \
                class. The classes and pairs reach the board with update_pcb; list_nets shows them per net \
                before that, and class_warnings there names a directive that touches nothing or half a pair. \
                The answer names the net (or bus) the directive stands on – net null and bus null: it touches \
                nothing. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("A point of a wire, a pin connection point or a point of a bus, mil"),
                "kind": {"type": "string", "enum": ["parameter_set", "differential_pair"]},
                "net_class": {"type": "string", "maxLength": 255, "description": "Net Class Name"},
                "pair_class": {"type": "string", "maxLength": 255, "description": "Diff. Pair Class Name (kind differential_pair only)"},
                "orientation": {"type": "integer", "enum": [0, 90, 180, 270]}}), &["document", "at", "kind"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}, "parameters": {"type": "object"}, "net": {"type": ["string", "null"]},
                "bus": {"type": ["object", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_compile_mask",
            title: "Place a compile mask",
            description: "Place › Directives › Compile Mask: a rectangle (opposite corners from / to, mil) that \
                hides what lies WHOLLY inside it from the compiler – a part with every pin end, a wire or bus with \
                every vertex, a net label / port / power port / junction / directive with its point. Hidden \
                objects are in no net, are not checked by validate and do not reach the board with update_pcb; \
                partly covered objects stay in the design. Use it to park a part of the circuit without deleting \
                it. The answer lists what this mask newly hides and everything hidden on the sheet; get_sheet \
                marks hidden objects with masked true. set_compile_mask collapses (disables) a mask. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "from": point("One corner, mil"),
                "to": point("The opposite corner, mil")}), &["document", "from", "to"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}, "newly_hidden": {"type": "array", "items": {"type": "integer"}},
                "hidden": {"type": "array", "items": {"type": "object"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_compile_mask",
            title: "Collapse or expand a compile mask",
            description: "Properties › Collapsed of a compile mask (id = the mask's id, kind CompileMask in \
                get_sheet): collapsed true disables the mask without deleting it – what it hid is back in the \
                design; collapsed false makes it active again. The answer lists what changed and everything \
                still hidden on the sheet. One undo step; a mask already in that state changes nothing.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "id": {"type": "integer", "minimum": 0, "description": "The compile mask"},
                "collapsed": {"type": "boolean"}}), &["document", "id", "collapsed"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "collapsed": {"type": "boolean"},
                "before": {"type": "boolean"}, "changed": {"type": "boolean"},
                "newly_hidden": {"type": "array", "items": {"type": "integer"}},
                "no_longer_hidden": {"type": "array", "items": {"type": "integer"}},
                "hidden": {"type": "array", "items": {"type": "object"}}, "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "move_objects",
            title: "Move objects",
            description: "Move objects of a sheet (dx, dy in mil) or of a board (dx, dy in mm) by an offset, like \
                dragging the selection: x right, y up. A part moves with its pins and texts; wires do not follow – \
                move or redraw them too. Locked board objects are refused. A pad of a component moves only with the \
                component; without it the pad is listed in not_moved. A moved polygon pour is poured again, and \
                so are the pours around its old and new place (`repoured`; with automatic repour switched off the \
                moved pours wait in `modified_pours` for repour). One undo step (\"Move\").",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "ids": {"type": "array", "minItems": 1, "maxItems": 1000, "items": {"type": "integer", "minimum": 0}},
                "dx": {"type": "number", "minimum": -1000000, "maximum": 1000000},
                "dy": {"type": "number", "minimum": -1000000, "maximum": 1000000}}), &["document", "ids", "dx", "dy"]),
            output: out(json!({"document": {"type": "string"}, "moved": {"type": "array", "items": {"type": "integer"}},
                "not_moved": {"type": "array", "items": {"type": "integer"}},
                "units": {"type": "string"}, "undo": {"type": "string"},
                "repoured": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "delete_objects",
            title: "Delete objects",
            description: "Delete objects of a document, like selecting them and pressing Delete – ONE undo step, the \
                user (or the tool undo) brings them back. Sheet: top-level objects (a part goes with its pins and \
                texts). Board: free tracks, arcs, vias, free pads, fills, strings, copper regions, polygon pours and components with their pads \
                and drawing; other objects stay and are returned in not_deleted. Never deletes a file.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "ids": {"type": "array", "minItems": 1, "maxItems": 1000, "items": {"type": "integer", "minimum": 0}}}),
                &["document", "ids"]),
            output: out(json!({"document": {"type": "string"}, "deleted": {"type": "array", "items": {"type": "integer"}},
                "not_deleted": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_text",
            title: "Change a text",
            description: "Change the text of a schematic object, like editing it in place (F2): the name of a net \
                label, power port or port, a text string or text frame. For a part give the part's id: without field \
                its designator changes, with field its parameter of that name (e.g. Comment). One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "id": {"type": "integer", "minimum": 0},
                "text": {"type": "string", "maxLength": 32000},
                "field": {"type": "string", "maxLength": 255, "description": "Only for a part: designator (default) or a parameter name such as Comment"}}),
                &["document", "id", "text"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "kind": {"type": "string"},
                "before": {"type": "string"}, "text": {"type": "string"}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_text_frame",
            title: "Change the look of text frames",
            description: "Properties of one or more text frames (ids of kind TextFrame): border (the Border box), \
                border_color, border_width (smallest, small, medium, large), filled (the Fill box), fill_color, \
                text_color, alignment (left, center, right), word_wrap, clip_to_area. Colours are #RRGGBB. Only the \
                properties given change; a border_color or border_width without border also turns the border on \
                (a new frame has none). get_sheet lists these properties of a frame. One undo step (Change Text \
                Frame) for all frames.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "ids": {"type": "array", "minItems": 1, "maxItems": 1000, "items": {"type": "integer", "minimum": 0}},
                "border": {"type": "boolean"},
                "border_color": {"type": "string", "pattern": "^#?[0-9A-Fa-f]{6}$"},
                "border_width": {"type": "string", "enum": ["smallest", "small", "medium", "large"]},
                "filled": {"type": "boolean"},
                "fill_color": {"type": "string", "pattern": "^#?[0-9A-Fa-f]{6}$"},
                "text_color": {"type": "string", "pattern": "^#?[0-9A-Fa-f]{6}$"},
                "alignment": {"type": "string", "enum": ["left", "center", "right"]},
                "word_wrap": {"type": "boolean"},
                "clip_to_area": {"type": "boolean"}}), &["document", "ids"]),
            output: out(json!({"document": {"type": "string"}, "ids": {"type": "array", "items": {"type": "integer"}},
                "objects": {"type": "array", "items": {"type": "object"}},
                "before": {"type": "array", "items": {"type": "object"}}, "changed": {"type": "boolean"},
                "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_parameter",
            title: "Add, change or remove a parameter of a part",
            description: "Properties › Parameters of a schematic part (id = the part's id): a parameter that the \
                part does not have yet is added (value, default empty; hidden unless visible is true); one it has \
                gets the new value and / or the Visible box; remove true takes it away. Names are compared without \
                case. A parameter ClassName puts the part into the component class of that name (several classes: \
                names separated by commas) – the class reaches the board with update_pcb, and the answer lists the \
                component classes the design now gives the part. get_sheet lists a part's parameters. A \
                parameter whose value is locked refuses a new one (only the user can unlock it, in Properties) but can be \
                removed. The designator is changed with set_text. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "id": {"type": "integer", "minimum": 0, "description": "The part (kind Component)"},
                "name": {"type": "string", "minLength": 1, "maxLength": 255},
                "value": {"type": "string", "maxLength": 1000},
                "visible": {"type": "boolean", "description": "Show the value on the sheet"},
                "remove": {"type": "boolean", "description": "Remove the parameter (no value / visible with it)"}}),
                &["document", "id", "name"]),
            output: out(json!({"document": {"type": "string"}, "part": {"type": "integer"},
                "designator": {"type": "string"}, "action": {"type": "string", "enum": ["added", "changed", "removed"]},
                "id": {"type": "integer"}, "name": {"type": "string"}, "value": {"type": ["string", "null"]},
                "visible": {"type": ["boolean", "null"]}, "before": {"type": ["object", "null"]},
                "parameters": {"type": "object"}, "component_classes": {"type": "array", "items": {"type": "string"}},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "select",
            title: "Show objects to the user",
            description: "Select objects in the window and zoom onto them (the rest is dimmed), exactly like a \
                double-click on a Messages line – so the user sees what you are talking about. Changes the selection \
                and the zoom, nothing in the document.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "ids": {"type": "array", "minItems": 1, "maxItems": 1000, "items": {"type": "integer", "minimum": 0}}}),
                &["document", "ids"]),
            output: out(json!({"document": {"type": "string"}, "selected": {"type": "array", "items": {"type": "integer"}}})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "filter",
            title: "Find objects with a filter expression",
            description: "The Filter panel › Apply Filter on a sheet or a board: `expression` in the query language \
                of the panel finds the objects, e.g. (ObjectKind = 'Pad') And (Net = 'GND'), ObjectKind = 'Track' \
                And Width < '0.2mm', InNet('VCC') And OnLayer('Top Layer'), Designator Like 'R*' – keywords are the \
                attributes Find Similar Objects shows (ObjectKind, Net, Layer, Width, Designator, Comment, \
                Footprint, Text, …; tool list_filter_keywords lists them and the PCB / system functions), joined \
                with And / Or / Not and brackets; lengths are written with their unit in quotes. select (default \
                true) makes the matches the selection – clear_existing false adds them to it; zoom (default true) \
                fits them into the view; filtering mask greys every other object and keeps it from being selected, \
                dim only shades the others, normal (default) shows everything and ends an earlier mask. The answer \
                gives matched, the ids (page with offset / limit), the count per object kind and the panel's own \
                Messages line; an unknown keyword matches nothing and is named in `warning` with the closest known \
                one; a syntax error is refused with its column. The user sees the expression in the Filter panel \
                and its history. clear true alone = Clear Filter (Shift+C): ends the masked / dimmed result. \
                Changes the selection and the view, nothing in the document.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "expression": {"type": "string", "minLength": 1, "maxLength": 4000},
                "select": {"type": "boolean"}, "zoom": {"type": "boolean"}, "clear_existing": {"type": "boolean"},
                "filtering": {"type": "string", "enum": ["normal", "mask", "dim"]},
                "clear": {"type": "boolean"},
                "offset": offset.clone(), "limit": limit.clone()}), &["document"]),
            output: out(json!({"document": {"type": "string"}, "matched": {"type": "integer"},
                "ids": {"type": "array", "items": {"type": "integer"}}, "kinds": {"type": "object"},
                "selected": {"type": "integer"}, "filtering": {"type": "string"}, "message": {"type": "string"},
                "warning": {"type": ["string", "null"]}, "cleared": {"type": "boolean"}})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "list_filter_keywords",
            title: "Keywords of the filter language",
            description: "The lists of the Query Helper window for the tool filter: category attributes (default; \
                the object attributes, e.g. ObjectKind, Net, Layer, Width), pcb_functions (the PCB keywords of the \
                query language, e.g. InNet, OnLayer, IsVia) or system_functions (Abs, Max, Length, …). mask \
                narrows the list (a part of the name, or with * and ? wildcards). `syntax` lists the operators.",
            input: obj(json!({"category": {"type": "string", "enum": ["attributes", "pcb_functions", "system_functions"]},
                "mask": {"type": "string", "maxLength": 100}}), &[]),
            output: out(json!({"category": {"type": "string"}, "keywords": {"type": "array", "items": {"type": "string"}},
                "total": {"type": "integer"}, "syntax": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "place_via",
            title: "Place a via",
            description: "Place › Via on a board: a through via at `at` (mm). net = a net name; without it the via \
                takes the net of the copper at that point. diameter / hole in mm; without them the routing via style \
                rule of the net decides. One undo step. document may be omitted when the project has one board.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Via centre, mm"),
                "net": {"type": "string", "maxLength": 255},
                "diameter": {"type": "number", "exclusiveMinimum": 0, "maximum": 100},
                "hole": {"type": "number", "exclusiveMinimum": 0, "maximum": 100}}), &["at"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_track",
            title: "Place a track",
            description: "Place › Track on a board: straight track segments through the corners `points` (mm) on the \
                copper layer `layer` (its name in the layer stack, e.g. Top Layer). The segments are placed exactly \
                as given – nothing is pushed aside and no rule is checked; run run_drc afterwards. net = a net name; \
                without it the track takes the net of the copper at the first corner. width in mm; without it the \
                width rule of the net decides. One undo step for the whole track.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "layer": {"type": "string", "maxLength": 255},
                "points": {"type": "array", "minItems": 2, "maxItems": 500, "items": point("Corner, mm")},
                "net": {"type": "string", "maxLength": 255},
                "width": {"type": "number", "exclusiveMinimum": 0, "maximum": 100}}), &["layer", "points"]),
            output: out(json!({"document": {"type": "string"}, "ids": {"type": "array", "items": {"type": "integer"}},
                "layer": {"type": "string"}, "width": {"type": ["number", "null"]}, "net": {"type": ["string", "null"]},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_string",
            title: "Place a text string on a board",
            description: "Place › String on a board: one line of stroke text with its lower-left corner at `at` (mm) \
                on `layer` – a board name, a revision, a polarity mark on Top Overlay, a note on a mechanical \
                layer. height and stroke_width in mm (without them the tool's own: 60 mil and 10 mil, or what the \
                user last set); rotation in degrees counter-clockwise; mirrored true for a string that is read \
                from the bottom side (Bottom Overlay, Bottom Layer). Text on a copper layer is copper: the \
                clearance check sees it. get_board part texts lists the strings. One undo step (Place String).",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "layer": {"type": "string", "maxLength": 255, "description": BOARD_LAYER},
                "at": point("Lower-left corner, mm"),
                "text": {"type": "string", "minLength": 1, "maxLength": 255},
                "height": {"type": "number", "exclusiveMinimum": 0, "maximum": 100},
                "stroke_width": {"type": "number", "exclusiveMinimum": 0, "maximum": 20},
                "rotation": {"type": "number", "minimum": -360, "maximum": 360},
                "mirrored": {"type": "boolean"}}), &["layer", "at", "text"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_arc",
            title: "Place an arc on a board",
            description: "Place › Arc (Center) on a board: an arc line about `center` (mm) with `radius` (mm), drawn \
                counter-clockwise from start_angle to end_angle (degrees, 0 = to the right, 90 = up; 0 to 360 is \
                a full circle) on `layer`, line width `width` in mm (without it the tool's own: 10 mil or what \
                the user last set). The arc has no net – it is a drawing line (a circle on an overlay or a \
                mechanical layer, a rounded corner of an outline); on a copper layer it is copper without a net \
                and the clearance check sees it. get_board part arcs lists the arcs. One undo step (Place Arc).",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "layer": {"type": "string", "maxLength": 255, "description": BOARD_LAYER},
                "center": point("Centre, mm"),
                "radius": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000},
                "start_angle": {"type": "number", "minimum": 0, "maximum": 360},
                "end_angle": {"type": "number", "minimum": 0, "maximum": 360},
                "width": {"type": "number", "exclusiveMinimum": 0, "maximum": 100}}),
                &["layer", "center", "radius", "start_angle", "end_angle"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_fill",
            title: "Place a fill on a board",
            description: "Place › Fill on a board: a solid rectangle between the opposite corners from / to (mm) on \
                `layer`. On a copper layer it is copper without a net (give copper a net with a polygon pour or \
                place_region instead); on Keep-Out Layer it keeps the router and pours out; on a solder mask \
                layer it opens the mask. get_board part fills lists the fills. One undo step (Place Fill).",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "layer": {"type": "string", "maxLength": 255, "description": BOARD_LAYER},
                "from": point("One corner, mm"), "to": point("The opposite corner, mm")}), &["layer", "from", "to"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_region",
            title: "Place a solid region on a board",
            description: "Place › Solid Region on a board: solid copper (or a solid shape on another layer) with the \
                closed outline through the corners `points` (mm, in order, each once; straight edges). Unlike a \
                polygon pour it is placed exactly as drawn: it avoids nothing and never changes – use it for a \
                heat spreader or a shape under a part, and run run_drc afterwards. On a copper layer: net = a net \
                name; without it the region takes the net of the copper at the first corner (none there = no \
                net). get_board part regions lists it with kind copper. One undo step (Place Solid Region).",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "layer": {"type": "string", "maxLength": 255, "description": BOARD_LAYER},
                "points": {"type": "array", "minItems": 3, "maxItems": 500, "items": point("Corner, mm")},
                "net": {"type": "string", "maxLength": 255}}), &["layer", "points"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_pad",
            title: "Place a free pad",
            description: "Place › Pad on a board: a free round through-hole pad (e.g. a mounting hole) at `at` (mm). \
                name = its designator (default: the next free number); size / hole in mm (default 1.524 / 0.762); \
                net = a net name, default the net of the copper at that point. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": DOC}, "at": point("Pad centre, mm"),
                "name": {"type": "string", "maxLength": 255},
                "size": {"type": "number", "exclusiveMinimum": 0, "maximum": 100},
                "hole": {"type": "number", "exclusiveMinimum": 0, "maximum": 100},
                "net": {"type": "string", "maxLength": 255}}), &["at"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_dimension",
            title: "Place a linear dimension",
            description: "Place › Dimension › Linear on a board: the tool's three clicks – the two reference \
                points from and to (mm; e.g. two corners of the board shape or two pad centres from get_board) \
                and line_at, a point the dimension line runs through (beside the measured objects). direction \
                horizontal (default) measures the distance along x, vertical along y. layer is a layer name as \
                the editor shows it – normally a mechanical layer such as Mechanical 1; an inner copper layer is \
                refused. The answer carries the value text the dimension shows (millimetres, two decimals) – \
                compare it with the length you expect; get_board part dimensions lists every dimension. The \
                dimension stands on free points: it does not follow objects moved later. One undo step.",
            input: obj(json!({"document": {"type": "string", "description": "The board (may be omitted when the project has one)"},
                "layer": {"type": "string", "maxLength": 255},
                "from": point("First reference point, mm"), "to": point("Second reference point, mm"),
                "line_at": point("A point of the dimension line, mm"),
                "direction": {"type": "string", "enum": ["horizontal", "vertical"]}}),
                &["layer", "from", "to", "line_at"]),
            output: out(json!({"document": {"type": "string"}, "index": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "move_component",
            title: "Move, rotate or flip a component",
            description: "A component of a board by its designator: to = new position of its reference point (mm), \
                rotate_by = turn counter-clockwise by that many degrees about that point (negative = clockwise; \
                any angle, 90 = one press of Space), flip = to the other board side. The same commands as the component's Properties; each given change is one undo step \
                (Move, Rotate, Flip Component). Tracks do not follow. A locked component is refused.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "designator": {"type": "string", "maxLength": 255},
                "to": point("New position of the reference point, mm"),
                "rotate_by": {"type": "number", "minimum": -360, "maximum": 360},
                "flip": {"type": "boolean", "description": "To the other board side: mirrored about the middle of its outline, with `to` about its reference point"}}), &["designator"]),
            output: out(json!({"document": {"type": "string"}, "designator": {"type": "string"}, "id": {"type": "integer"},
                "rotation": {"type": "number"}, "side": {"type": "string"},
                "undo": {"type": "array", "items": {"type": "string"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "route_track",
            title: "Route a track with the interactive router",
            description: "Place › Interactive Routing on a board, driven by two points: the route starts at `from` \
                (mm; on a pad it starts at the pad's centre and takes its net) and the router leads the track to `to` \
                on the copper layer `layer`, around other copper and inside the clearance and width rules. mode: \
                walkaround (default) goes around obstacles, push shoves other tracks aside, hug_and_push goes \
                around and shoves only where going around cannot reach `to`, ignore places the track without \
                regard to obstacles. corners: 45 (default), 90 or arc. width in mm (default: the width rule of \
                the net). via_at_end = true ends the piece with a via to the next copper layer (the * key) – \
                continue_at then names the point and layer to route on from. When the router cannot reach `to`, \
                nothing is placed and the error says how far it gets. One undo step per call. Route long \
                connections in several calls through points in between. Polygon pours are not obstacles for the \
                router (the window's router routes through them as well): a track of another net laid through a \
                pour shorts it until the pour is poured again – look at get_board polygons first and run run_drc.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "layer": {"type": "string", "maxLength": 255},
                "from": point("Start, mm"), "to": point("End, mm"),
                "mode": {"type": "string", "enum": ["walkaround", "push", "hug_and_push", "ignore"]},
                "corners": {"type": "string", "enum": ["45", "90", "arc"]},
                "width": {"type": "number", "exclusiveMinimum": 0, "maximum": 100},
                "via_at_end": {"type": "boolean"}}), &["layer", "from", "to"]),
            output: out(json!({"document": {"type": "string"}, "layer": {"type": "string"},
                "net": {"type": ["string", "null"]}, "length": {"type": "number"},
                "tracks": {"type": "array", "items": {"type": "integer"}},
                "vias": {"type": "array", "items": {"type": "integer"}},
                "continue_at": {"type": ["object", "null"]}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_rule",
            title: "Change a design rule",
            description: "Design › Rules…: change one existing rule of a board by its name and apply it, as the \
                Rules editor does (one undo step, Edit Design Rules). enabled = switch the rule on / off; scope1 / \
                scope2 = the scope as a query text (All, InNet('GND'), InNetClass('Power'), OnLayer('Top Layer'), …); \
                values = {field: value} with the field names get_rules lists for that rule (lengths in mm, e.g. \
                {\"CLEARANCE\": 0.2} for a Clearance rule or {\"MINLIMIT\": 0.15, \"PREFEREDWIDTH\": 0.25} for a Width \
                rule). A change that would make the rule invalid (minimum above maximum, a scope that does not \
                parse) is refused and nothing is written. priority = the rule's place among the rules of its type (1 = highest, wins where \
                scopes overlap; the others move); new_name renames it. No check runs by itself – call run_drc \
                afterwards. add_rule creates a rule, delete_rule removes one.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "name": {"type": "string", "minLength": 1, "maxLength": 255},
                "enabled": {"type": "boolean"},
                "scope1": {"type": "string", "minLength": 1, "maxLength": 2000},
                "scope2": {"type": "string", "minLength": 1, "maxLength": 2000},
                "values": {"type": "object", "maxProperties": 60},
                "priority": {"type": "integer", "minimum": 1, "maximum": 10000},
                "new_name": {"type": "string", "minLength": 1, "maxLength": 255}}), &["name"]),
            output: out(json!({"document": {"type": "string"}, "rule": {"type": ["object", "null"]},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "add_rule",
            title: "Create a design rule",
            description: "Design › Rules… › New Rule: a new rule of `type` (the name the Rules editor shows – Width, \
                Clearance, Routing Via Style, Hole Size …). It starts as a copy of the type's lowest-priority rule \
                (on a board without one: the factory template measured in RefEDA) with both scopes All \
                and priority 1; then name, enabled, scope1 / scope2, values and priority are set like set_rule \
                sets them – e.g. type Width, name Width_Power, scope1 InNetClass('Power'), values \
                {\"MINLIMIT\": 0.4, \"PREFEREDWIDTH\": 0.5, \"MAXLIMIT\": 1}. Without name the editor's own free name \
                (Width_1 …). A type the board has no rule of and no template for is refused with the list of \
                types that work; a rule that would be invalid or a name already taken is refused and nothing is \
                written. One undo step (Edit Design Rules). No check runs by itself – call run_drc afterwards.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "type": {"type": "string", "minLength": 1, "maxLength": 80},
                "name": {"type": "string", "minLength": 1, "maxLength": 255},
                "enabled": {"type": "boolean"},
                "scope1": {"type": "string", "minLength": 1, "maxLength": 2000},
                "scope2": {"type": "string", "minLength": 1, "maxLength": 2000},
                "values": {"type": "object", "maxProperties": 60},
                "priority": {"type": "integer", "minimum": 1, "maximum": 10000}}), &["type"]),
            output: out(json!({"document": {"type": "string"}, "rule": {"type": ["object", "null"]},
                "rules_of_type": {"type": "integer"}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "delete_rule",
            title: "Delete a design rule",
            description: "Design › Rules… › Delete Rule: remove one rule of a board by its name and apply it. The \
                other rules of its type keep their order (priorities 1 … n). The answer lists the rules of the \
                type that are left – when none is left, nothing limits what that rule limited and run_drc no \
                longer checks it. One undo step (Edit Design Rules); undo brings the rule back.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "name": {"type": "string", "minLength": 1, "maxLength": 255}}), &["name"]),
            output: out(json!({"document": {"type": "string"}, "deleted": {"type": "string"}, "type": {"type": "string"},
                "rules_of_type": {"type": "array", "items": {"type": "object"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_grid",
            title: "Set the snap grid of a board",
            description: "The G menu / Set Global Snap Grid… of a board: the step of the Global Board Snap Grid. \
                step = both axes, step_x / step_y = one axis; numbers in `unit` (mm by default, or mil), which is \
                also the unit the window then shows the grid in. Above 0, at most 1000 mil. One undo step (Set Snap \
                Grid), saved with the board. Tool coordinates are NOT snapped – the grid is what the user's pointer \
                snaps to. get_board (summary) reports the grid.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "step": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000},
                "step_x": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000},
                "step_y": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000},
                "unit": {"type": "string", "enum": ["mm", "mil"]}}), &[]),
            output: out(json!({"document": {"type": "string"}, "snap_grid": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_board_shape",
            title: "Redefine the board shape",
            description: "Design › Board Shape › Redefine Board Shape: the closed outline through the corners \
                `points` (mm, in order around the board, each once; the last is joined to the first by a straight \
                edge) replaces the board shape. An outline that crosses itself or has no area is refused. Nothing \
                on the board is moved or deleted: `outside` lists the ids of objects that now lie outside the \
                shape. Polygon pours near the edge are poured again in the same step (or listed in modified_pours \
                when the user switched automatic repour off). One undo step (Redefine Board Shape). A board with \
                several board regions (rigid-flex) is refused. get_board (summary) reports the outline.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "points": {"type": "array", "minItems": 3, "maxItems": 500, "items": point("Corner, mm")}}), &["points"]),
            output: out(json!({"document": {"type": "string"}, "outline": {"type": "object"},
                "outside": {"type": "array", "items": {"type": "integer"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_polygon_pour",
            title: "Place a polygon pour",
            description: "Place › Polygon Pour on a board: a solid copper pour whose outline goes through the corners \
                `points` (mm, in order, each once; straight edges) on the copper layer `layer` (its name in the layer \
                stack). net = a net name (e.g. GND); without it the pour takes the net of the copper under the first \
                corner, or no net. The pour is filled at once around the other nets' copper by the board's clearance, \
                polygon connect and board edge rules; the answer says how many copper regions and mm² it got – 0 \
                regions means everything inside was cut away, or the pour reaches no pad or via of its net (a new \
                pour removes dead copper). An outline that crosses itself is refused. One undo \
                step (Place Polygon Pour). Copper placed later is not avoided until the pour is poured again (tool \
                repour). Cutouts: tool place_cutout. Net, layer, hatched fill and the other pour settings: tool set_polygon_pour.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "layer": {"type": "string", "maxLength": 255},
                "points": {"type": "array", "minItems": 3, "maxItems": 500, "items": point("Corner, mm")},
                "net": {"type": "string", "maxLength": 255}}), &["layer", "points"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "place_cutout",
            title: "Place a polygon pour cutout or a board cutout",
            description: "kind = polygon_pour: Place › Polygon Pour Cutout – a closed area on the copper layer `layer` \
                in which the polygon pours of that layer leave no copper (tracks and pads there stay). kind = board: \
                Design › Board Shape › Define Board Cutout – a hole through the whole board (a slot, a window); the \
                pours of every layer leave no copper there; leave `layer` out. The outline goes \
                through the corners `points` (mm, in order, each once; straight edges); one that crosses itself is \
                refused. One undo step (Place Polygon Pour Cutout / Define Board Cutout); the pours the cutout \
                reaches are poured again inside that same step and listed in `repoured` with their new copper \
                area. The cutout is a region: get_board part regions lists it, move_objects moves it, \
                delete_objects deletes it – the pours follow each time. Arc edges, reshaping by handles and the \
                region's Kind stay in the window.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "kind": {"type": "string", "enum": ["polygon_pour", "board"]},
                "layer": {"type": "string", "maxLength": 255},
                "points": {"type": "array", "minItems": 3, "maxItems": 500, "items": point("Corner, mm")}}), &["kind", "points"]),
            output: out(json!({"document": {"type": "string"}, "id": {"type": "integer"}, "object": {"type": "object"},
                "repoured": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "repour",
            title: "Repour polygon pours",
            description: "Tools › Polygon Pours › Repour: which = all (default; Repour All), modified (the pours \
                edited since their last pour), violating (the pours named in a violation of the last rule check – \
                run run_drc first), or ids = polygon ids (Repour Selected: the tool selects those pours in the \
                window first). Call it after tracks, vias or parts were placed or moved inside a pour. One undo \
                step; the answer lists the pours with their copper regions and area. The result line also goes to \
                the Messages panel.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "which": {"type": "string", "enum": ["all", "selected", "modified", "violating"]},
                "ids": {"type": "array", "minItems": 1, "maxItems": 500, "items": {"type": "integer", "minimum": 0}}}), &[]),
            output: out(json!({"document": {"type": "string"}, "command": {"type": "string"}, "message": {"type": "string"},
                "polygons": {"type": "array", "items": {"type": "object"}}, "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_pour_order",
            title: "Change the pour order of polygon pours",
            description: "Edit › Move › Bring To Front / Send To Back (Of) on polygon pours: the pour order of a \
                copper layer decides which pour gets the copper where two overlap – the pour poured first wins, \
                the later one pours around it. to = front: the pours in ids become the first of their layers; \
                back: the last; front_of / back_of: the ONE pour in ids goes directly before / after the pour \
                `target` of the same layer. The other pours keep their order among themselves. The pours whose \
                place changed are poured again (unless automatic repour is off). The answer lists the new order \
                of each layer touched, first poured first; get_board polygons returns it as pour_order. One undo \
                step; nothing changes when the order already is so.",
            input: obj(json!({"document": {"type": "string", "description": "Board document (default: the project's only board)"},
                "ids": {"type": "array", "minItems": 1, "maxItems": 200, "items": {"type": "integer", "minimum": 0}},
                "to": {"type": "string", "enum": ["front", "back", "front_of", "back_of"]},
                "target": {"type": "integer", "minimum": 0}}), &["ids", "to"]),
            output: out(json!({"document": {"type": "string"}, "changed": {"type": "boolean"},
                "order": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}},
                "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_net",
            title: "Change a net's connection line switches",
            description: "Right-click › Net Actions › Edit Net… on a board net: hide_connections (its connection \
                lines are not drawn – useful for GND before its pour exists), remove_loops (Interactive Routing \
                removes the old route when a new one closes a loop with it; on by default) and color – the \
                colour of its connection lines as #RRGGBB, or \"default\" for the system colour. Only the \
                fields named change. Hiding lines hides nothing of the design: get_board connections still \
                lists them (marked hidden) and run_drc still reports the net as unrouted. One undo step \
                (Edit Net); saved with the board.",
            input: obj(json!({"document": {"type": "string", "description": "Board document (default: the project's only board)"},
                "net": {"type": "string", "maxLength": 255},
                "hide_connections": {"type": "boolean"}, "remove_loops": {"type": "boolean"},
                "color": {"type": "string", "maxLength": 16, "description": "#RRGGBB or default"}}), &["net"]),
            output: out(json!({"document": {"type": "string"}, "net": {"type": "object"}, "changed": {"type": "boolean"},
                "to_route": {"type": "integer"}, "hidden": {"type": "integer"},
                "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "set_connections",
            title: "Show or hide connection lines",
            description: "View › Connections › Show All / Hide All (no nets, no components), or Show / Hide for \
                the nets named in nets, or for every net with a pad on the components named in components \
                (Net Actions / Component Actions › Show Nets / Hide Nets). Give nets or components, not both. \
                It sets the nets' Hide Connections switch – what is drawn, nothing else: the lines stay in \
                get_board connections (marked hidden). The answer has to_route (all connections left), hidden \
                (how many of them are not drawn) and hidden_nets. One undo step (Show Connections / Hide \
                Connections); nothing changes when the lines already are so.",
            input: obj(json!({"document": {"type": "string", "description": "Board document (default: the project's only board)"},
                "show": {"type": "boolean"},
                "nets": {"type": "array", "maxItems": 1000, "items": {"type": "string", "maxLength": 255}},
                "components": {"type": "array", "maxItems": 1000, "items": {"type": "string", "maxLength": 255}}}), &["show"]),
            output: out(json!({"document": {"type": "string"}, "show": {"type": "boolean"}, "changed": {"type": "integer"},
                "to_route": {"type": "integer"}, "hidden": {"type": "integer"},
                "hidden_nets": {"type": "array", "items": {"type": "string"}},
                "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "measure_distance",
            title: "Measure a distance on a board",
            description: "Reports › Measure Distance (Ctrl+M) between the points from and to (mm): the direct \
                distance and its X and Y parts, each in mm and mil – the three lines of the result window – \
                written to Messages and drawn on the board (direct line yellow, X / Y legs light blue) so the \
                user sees what was measured; get_image shows it. The points are taken as given (the window's \
                tool snaps its clicks to objects – read a pad or track position with get_board first). The \
                overlay is not part of the document: it is never saved and there is no undo step; clear: true \
                removes every measurement overlay of the board (Shift+C), alone or before a new measurement.",
            input: obj(json!({"document": {"type": "string", "description": "Board document (default: the project's only board)"},
                "from": point("Start point, mm"), "to": point("End point, mm"),
                "clear": {"type": "boolean"}}), &[]),
            output: out(json!({"document": {"type": "string"}, "cleared": {"type": "integer"},
                "from": {"type": "array"}, "to": {"type": "array"}, "distance": {"type": "object"},
                "x_distance": {"type": "object"}, "y_distance": {"type": "object"},
                "lines": {"type": "array", "items": {"type": "string"}}, "drawn": {"type": "boolean"},
                "overlays": {"type": "integer"}})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "set_polygon_pour",
            title: "Set the properties of polygon pours",
            description: "The Properties form of the selected polygon pours `ids` (get_board part polygons; the tool \
                selects them in the window first). Give any of: net (a net name, \"\" = No Net), layer (a copper \
                layer by its name), auto_naming (on: the name follows net and layer), name (ONE pour, Auto Naming \
                off – or switched off in the same call), fill_mode solid | hatched | outline_only, track_width (mm; \
                lattice tracks of a hatched pour / the band of an outline-only pour), grid_size (mm, hatched; kept \
                above the track width), hatch_mode 90 | 45 | horizontal | vertical (hatched), pour_over \
                all_same_net_objects | same_net_polygons_only | none, remove_dead_copper, \
                remove_islands_less_than (mm², 0 keeps every island), necks_obey_rules (the neck width is the Min \
                Width of the Width rule of the pour's net), remove_necks_less_than (mm, 0 = off; refused while \
                Obey Rules is on), arc_approximation (mm), locked, ignore_online_drc, shelved (true takes the \
                copper away and keeps outline and settings, false pours it again). Every given field is ONE undo \
                step with the form's label, applied in the order above; a value every pour already holds makes no \
                step and is listed in `unchanged`. All fields are checked before the first one is written – a \
                refused call changes nothing. A field that changes copper pours the pours again inside its step \
                (with automatic repour switched off they wait in modified_pours for repour). The answer lists \
                the pours as get_board does (copper regions, area, settings) and `steps` [{field, undo}]. The \
                board file cannot hold every state yet: an outline-only pour with arc edges makes File › Save (tool save) \
                refuse the board with the reason – set the value back or \
                undo before saving (hatched / outline-only pours are saved as their tracks, Q-121). Pour order (Bring to Front / Send to Back) and outline corners stay in the window.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "ids": {"type": "array", "minItems": 1, "maxItems": 500, "items": {"type": "integer", "minimum": 0},
                    "description": "Polygon pour ids (get_board part polygons)"},
                "net": {"type": "string", "maxLength": 255},
                "layer": {"type": "string", "minLength": 1, "maxLength": 255},
                "auto_naming": {"type": "boolean"},
                "name": {"type": "string", "minLength": 1, "maxLength": 255},
                "fill_mode": {"type": "string", "enum": ["solid", "hatched", "outline_only"]},
                "track_width": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000},
                "grid_size": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000},
                "hatch_mode": {"type": "string", "enum": ["90", "45", "horizontal", "vertical"]},
                "pour_over": {"type": "string", "enum": ["all_same_net_objects", "same_net_polygons_only", "none"]},
                "remove_dead_copper": {"type": "boolean"},
                "remove_islands_less_than": {"type": "number", "minimum": 0, "maximum": 1000000},
                "necks_obey_rules": {"type": "boolean"},
                "remove_necks_less_than": {"type": "number", "minimum": 0, "maximum": 1000},
                "arc_approximation": {"type": "number", "exclusiveMinimum": 0, "maximum": 1000},
                "locked": {"type": "boolean"},
                "ignore_online_drc": {"type": "boolean"},
                "shelved": {"type": "boolean"}}), &["ids"]),
            output: out(json!({"document": {"type": "string"}, "polygons": {"type": "array", "items": {"type": "object"}},
                "steps": {"type": "array", "items": {"type": "object"}},
                "unchanged": {"type": "array", "items": {"type": "string"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}},
                "undo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "convert_selection",
            title: "Make a pour, region, cutout or the board shape from tracks and arcs",
            description: "Tools › Convert › Create … from Selected Primitives and Design › Board Shape › Define Board \
                Shape from Selected Objects: the centre lines of the tracks and arcs `ids` (joined where their ends \
                meet within 1 µm) become the outline of kind = polygon_pour (a pour without a net and with Fill Mode \
                None – set its net and fill with set_polygon_pour; a pour with this fill mode cannot be saved \
                yet), region (solid copper), cutout (polygon pour cutout), board_cutout (a hole through the board) \
                or board_shape (the ONE closed outline replaces the board shape). Several closed outlines make \
                several objects. polygon_pour, region and cutout are made on the copper layer `layer`; leave it \
                out for board_cutout and board_shape. The source tracks stay (and are selected in the window) – \
                delete them with delete_objects when they were only a drawing aid. An outline that does not close \
                is refused with the place of the open end; outer_edges true then builds the object from the outer \
                boundary of the copper instead (straight edges only). One undo step named after the command; the \
                pours a new cutout reaches are poured again in it (`repoured`).",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "kind": {"type": "string", "enum": ["polygon_pour", "region", "cutout", "board_cutout", "board_shape"]},
                "ids": {"type": "array", "minItems": 1, "maxItems": 5000, "items": {"type": "integer", "minimum": 0},
                    "description": "Track and arc ids (place_track, get_board part tracks)"},
                "layer": {"type": "string", "maxLength": 255},
                "outer_edges": {"type": "boolean", "description": "Use the outer boundary of the selected copper instead of the centre lines (default false)"}}), &["kind", "ids"]),
            output: out(json!({"document": {"type": "string"}, "kind": {"type": "string"}, "message": {"type": "string"},
                "polygons": {"type": "array", "items": {"type": "object"}},
                "regions": {"type": "array", "items": {"type": "object"}},
                "removed": {"type": "array", "items": {"type": "integer"}},
                "outline": {"type": "object"}, "outside": {"type": "array", "items": {"type": "integer"}},
                "repoured": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "slice_polygon_pour",
            title: "Slice a polygon pour",
            description: "Place › Slice Polygon Pour: the line through `points` (mm; it must start and end outside \
                the pour) cuts every polygon pour of the copper layer `layer` it crosses into pieces `width` mm \
                apart (default: the window's slice width, 0.254 mm at first). The largest piece keeps the pour (id, \
                name), the others become new pours with the same net and settings; all are poured again in the \
                same step. dry_run true = only the question the window would ask (which pours, how many pieces); \
                nothing changes. A line that cuts no pour apart is refused. One undo step (Slice Polygon Pour). \
                The answer lists the pieces in `polygons`.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "layer": {"type": "string", "maxLength": 255},
                "points": {"type": "array", "minItems": 2, "maxItems": 500, "items": point("Point of the cutting line, mm")},
                "width": {"type": "number", "exclusiveMinimum": 0, "maximum": 100, "description": "Gap between the pieces, mm"},
                "dry_run": {"type": "boolean", "description": "Only say what would be cut (default false)"}}), &["layer", "points"]),
            output: out(json!({"document": {"type": "string"}, "dry_run": {"type": "boolean"}, "question": {"type": "string"},
                "pours": {"type": "array", "items": {"type": "object"}}, "width": {"type": "number"},
                "message": {"type": "string"}, "polygons": {"type": "array", "items": {"type": "object"}},
                "removed": {"type": "array", "items": {"type": "integer"}},
                "regions": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "combine_polygons",
            title: "Combine polygon pours",
            description: "Polygon Actions › Combine Selected Polygons: among the pours `ids`, every group on one \
                layer whose outlines overlap or share a piece of an edge becomes ONE pour – the first named of the \
                group keeps its id, name, net and settings and gets the joined outline, the others are removed \
                (`removed`); a hole of the result becomes a polygon pour cutout region (`regions`). Refused when \
                no two of them overlap. One undo step with the repour. The tool selects the pours in the window.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "ids": {"type": "array", "minItems": 2, "maxItems": 500, "items": {"type": "integer", "minimum": 0},
                    "description": "Polygon pour ids (get_board part polygons); the first of a group is kept"}}), &["ids"]),
            output: out(json!({"document": {"type": "string"}, "message": {"type": "string"},
                "polygons": {"type": "array", "items": {"type": "object"}},
                "removed": {"type": "array", "items": {"type": "integer"}},
                "regions": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "subtract_polygon",
            title: "Subtract one polygon pour from another",
            description: "Polygon Actions › Subtract Polygons From Selected: the outline of the pour `subtract` is \
                taken out of the pour `from` (same layer, overlapping). `subtract` itself is not changed. One piece \
                left = the new outline of `from`; more pieces = new pours; a `subtract` lying fully inside becomes \
                a polygon pour cutout region. Refused when they are on different layers, do not overlap, or \
                nothing of `from` would be left. One undo step (Subtract Polygon) with the repour.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "from": {"type": "integer", "minimum": 0, "description": "Id of the pour that is cut"},
                "subtract": {"type": "integer", "minimum": 0, "description": "Id of the pour whose outline is taken out"}}), &["from", "subtract"]),
            output: out(json!({"document": {"type": "string"}, "message": {"type": "string"},
                "polygons": {"type": "array", "items": {"type": "object"}},
                "removed": {"type": "array", "items": {"type": "integer"}},
                "regions": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "explode_polygons",
            title: "Explode polygon pours to free regions",
            description: "Polygon Actions › Explode Selected Polygons To Free Primitives: the poured copper of every \
                pour in `ids` becomes free solid regions with the pour's net and layer (`regions`), and the pour \
                itself is removed (`removed`) – the copper no longer follows the rules when the board changes. \
                Refused when none of the pours has copper (shelved, never poured). One undo step. The new regions \
                are selected in the window.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "ids": {"type": "array", "minItems": 1, "maxItems": 500, "items": {"type": "integer", "minimum": 0},
                    "description": "Polygon pour ids (get_board part polygons)"}}), &["ids"]),
            output: out(json!({"document": {"type": "string"}, "message": {"type": "string"},
                "polygons": {"type": "array", "items": {"type": "object"}},
                "removed": {"type": "array", "items": {"type": "integer"}},
                "regions": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "move_board_shape",
            title: "Move the board shape",
            description: "Design › Board Shape › Move Board Shape: the board outline together with its board cutouts \
                is put down with the lower-left corner of the outline's bounding box at `to` (mm), after being \
                turned counter-clockwise by `rotate` (0, 90, 180, 270) and then mirrored (`mirror` x = left ↔ \
                right, y = top ↔ bottom) – the Space, X and Y keys of the floating shape. Nothing else moves: \
                components, tracks and pours stay where they are, `outside` lists the ids of objects now outside \
                the shape. The poured pours are poured again in the same step. A shape that would be where it is \
                is refused, and so is a board with several board regions (rigid-flex). One undo step (Move Board \
                Shape).",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "to": point("Where the lower-left corner of the outline's bounding box goes, mm"),
                "rotate": {"type": "integer", "enum": [0, 90, 180, 270]},
                "mirror": {"type": "string", "enum": ["none", "x", "y"]}}), &["to"]),
            output: out(json!({"document": {"type": "string"}, "message": {"type": "string"}, "outline": {"type": "object"},
                "board_cutouts": {"type": "integer"}, "outside": {"type": "array", "items": {"type": "integer"}},
                "turn": {"type": "string"}, "polygons": {"type": "array", "items": {"type": "object"}},
                "modified_pours": {"type": "array", "items": {"type": "integer"}}, "undo": {"type": "string"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "update_pcb",
            title: "Transfer the schematic to the board",
            description: "Design › Update PCB Document: compares the project's schematics (as they are in the \
                editor) with a board and lists the changes that bring the board in line – components to add (the \
                footprint named by each part, read from the project's footprint libraries or the library file the \
                part names), designators, comments, nets and the pins on them. The parts must be annotated first. \
                dry_run true = only the list with the result of Validate Changes for every row; nothing changes. \
                Without dry_run the changes that are enabled are validated and executed as ONE undo step (Update PCB \
                Document); when a check fails nothing is executed and the failing rows are named. To leave rows \
                out (or to switch on removals the list proposes disabled), pass `disable` / `enable` with row \
                numbers of a dry run together with its `list` value; a list that changed since is refused. New \
                components are placed in rows to the right of the board outline and come back in `placed` – \
                move them with move_component (`placed` holds only parts this call added). A part deleted on the \
                sheet gives Remove rows (its pins, a net left without pins, the component): they are executed \
                and saved into the board file like the rest; when the schematic holds far fewer parts than the \
                board the list proposes them disabled and says so in mass_removal – enable them only when \
                that is meant. A changed footprint is exchanged the same way. On a board file with a part the \
                removal cannot handle such a row fails its check and its message names the reason. document may \
                be omitted when the project has one board. The window does not stay open.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "dry_run": {"type": "boolean", "description": "Only list and validate the changes (default false)"},
                "list": {"type": "string", "maxLength": 64, "description": "The `list` value of the dry run the row numbers come from"},
                "enable": {"type": "array", "maxItems": 5000, "items": {"type": "integer", "minimum": 1}},
                "disable": {"type": "array", "maxItems": 5000, "items": {"type": "integer", "minimum": 1}},
                "offset": offset.clone(), "limit": limit.clone()}), &[]),
            output: out(json!({"document": {"type": "string"}, "dry_run": {"type": "boolean"},
                "differences": {"type": "integer"}, "message": {"type": "string"}, "list": {"type": ["string", "null"]},
                "total": {"type": "integer"}, "changes": {"type": "array", "items": {"type": "object"}},
                "groups": {"type": "array", "items": {"type": "object"}}, "executed": {"type": "boolean"},
                "done": {"type": "integer"}, "placed": {"type": "array", "items": {"type": "object"}},
                "undo": {"type": ["string", "null"]}, "modified": {"type": "array", "items": {"type": "string"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "annotate",
            title: "Annotate the schematics",
            description: "Tools › Annotation: mode quiet = Annotate Schematics Quietly (number the parts whose \
                designator still ends in ?), reset = Reset Schematic Designators (all back to ?), reset_duplicates = \
                reset only designators used twice, force = Force Annotate All (reset, then number everything) – \
                these use the stored configuration. mode update = the Annotate window (Annotate Schematics…): the \
                other arguments set its configuration – order of processing, location (of the designator text or \
                of the part), packages (Complete Existing Packages), replace_sub_parts, and per sheet: include, \
                scope, order of the sheet, start_index (Designator Index Control; 0 = off), suffix – then `first` \
                presses Reset All or Reset Duplicates, Update Changes List makes the proposal, and it is accepted \
                and executed. dry_run true = only the proposal (`proposed`: designator → proposed), nothing is \
                written. Arguments left out keep the stored configuration (get it from a dry run: \
                `configuration`). Without dry_run the configuration is stored like the window stores it when it \
                closes (for later quiet runs, and in the project file). One undo step per changed sheet. Returns \
                every designator that changed. Matching Options and locks stay in the window.",
            input: obj(json!({"mode": {"type": "string", "enum": ["quiet", "reset", "reset_duplicates", "force", "update"]},
                "order": {"type": "string", "enum": ["up_then_across", "down_then_across", "across_then_up", "across_then_down"],
                    "description": "Order of Processing on a sheet"},
                "location": {"type": "string", "enum": ["designator", "part"], "description": "Which place of a part decides its turn"},
                "packages": {"type": "string", "enum": ["none", "per_sheet", "whole_project"], "description": "Complete Existing Packages"},
                "replace_sub_parts": {"type": "boolean"},
                "sheets": {"type": "array", "maxItems": 1000, "items": {"type": "object", "required": ["document"], "additionalProperties": false,
                    "properties": {"document": {"type": "string", "description": DOC}, "include": {"type": "boolean"},
                        "scope": {"type": "string", "enum": ["all", "ignore_selected", "only_selected"]},
                        "order": {"type": "integer", "minimum": 1, "maximum": 100000},
                        "start_index": {"type": "integer", "minimum": 0, "maximum": 1000000000},
                        "suffix": {"type": "string", "maxLength": 32}}}},
                "first": {"type": "string", "enum": ["none", "reset_all", "reset_duplicates"]},
                "dry_run": {"type": "boolean", "description": "Only return the proposal (default false)"},
                "offset": offset.clone(), "limit": limit.clone()}), &["mode"]),
            output: out(json!({"changed": {"type": "integer"}, "designators": {"type": "array", "items": {"type": "object"}},
                "modified": {"type": "array", "items": {"type": "string"}}, "dry_run": {"type": "boolean"},
                "pending": {"type": "integer"}, "total": {"type": "integer"},
                "proposed": {"type": "array", "items": {"type": "object"}}, "info": {"type": "string"},
                "configuration": {"type": "object"}, "failed": {"type": "array", "items": {"type": "object"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "get_project_options",
            title: "Read the project options",
            description: "Project › Project Options… as the window shows it: class_generation – which classes the \
                schematics give the board with update_pcb: net_classes_for_buses (one net class per named bus), \
                net_classes_for_components (one net class <Designator>_Nets per component with the nets on its \
                pins), separate_net_classes_for_bus_sections (with the buses: also one per label of a part of the bus), \
                net_classes_for_named_signal_harnesses (one per harness with a net label, design of one sheet only), \
                user_defined_component_classes (ClassName parameter of a part, see set_parameter), \
                user_defined_net_classes (Parameter Set directives, see place_directive) and per sheet \
                component_classes (one component class with the sheet's parts); differential_pair_suffixes – the \
                project's own net name endings that make a pair, beside the built-in _P / _N; kept_only – stored \
                options this version shows but does not act on (rooms and other class kinds); \
                connection_matrix – the 17 pin / port / sheet entry types and each row's report level per column \
                (No Report, Warning, Error, Fatal Error) that compile_project uses for Nets with possible \
                connection problems, rows null when the project has no matrix (that check does not run); \
                error_reporting – each violation type compile_project checks with its group and report mode (No \
                Report switches it off; for Nets with possible connection problems the matrix gives each finding's \
                level); parameters – the project parameters (name, value) that =Name on sheets and .Name on \
                boards show; multi_channel – the designator format of the components of a sheet placed by several \
                sheet symbols (with a preview, the presets this version fills, the room options it keeps only); \
                net_identifier_scope – which names connect the sheets: automatic, flat (ports), hierarchical \
                (sheet entry to port), global (net labels and ports) or strict_hierarchical (power ports stay on their \
                sheet, too), null when stored_hierarchy_mode names no scope (compiled as hierarchical); \
                ports_name_nets, sheet_entries_name_nets, power_port_names_take_priority, \
                higher_level_names_take_priority, append_sheet_numbers_to_local_nets – what names a net. \
                allow_single_pin_nets – every pin has a net on the board, also an unconnected one (off: a pin \
                alone on its net only with a net label, power port, Off Sheet Connector or a port that no \
                sheet entry joins). \
                Not for KiCad projects.",
            input: obj(json!({}), &[]),
            output: out(json!({"project": {"type": "string"}, "class_generation": {"type": "object"},
                "kept_only": {"type": "object"}, "differential_pair_suffixes": {"type": "array", "items": {"type": "object"}},
                "built_in_differential_pair_suffixes": {"type": "object"}, "connection_matrix": {"type": "object"},
                "error_reporting": {"type": "array", "items": {"type": "object"}},
                "parameters": {"type": "array", "items": {"type": "object"}},
                "net_identifier_scope": {"type": ["string", "null"]}, "stored_hierarchy_mode": {"type": "string"},
                "ports_name_nets": {"type": "boolean"}, "sheet_entries_name_nets": {"type": "boolean"},
                "power_port_names_take_priority": {"type": "boolean"},
                "higher_level_names_take_priority": {"type": "boolean"},
                "append_sheet_numbers_to_local_nets": {"type": "boolean"},
                "allow_single_pin_nets": {"type": "boolean"},
                "multi_channel": {"type": "object"}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "set_project_options",
            title: "Change the project options",
            description: "Project › Project Options…: tick or untick the Class Generation boxes \
                (net_classes_for_buses, net_classes_for_components, separate_net_classes_for_bus_sections, \
                net_classes_for_named_signal_harnesses, user_defined_component_classes, \
                user_defined_net_classes, sheets with component_classes per document) and add or remove \
                differential pair suffix pairs (a suffix starts with _ and holds no blank; _P / _N are built in), \
                set the Connection Matrix (connection_matrix_all = All Off / Warning / Error / Fatal as a level \
                first, then connection_matrix_cells; a cell sets its mirrored cell too; a project without a \
                matrix gets a full one with every other cell No Report), set Error Reporting report modes \
                (error_reporting_all first, then error_reporting per violation type), remove_parameters by name \
                and set_parameters (a new name is added, a known one gets the value; case ignored), \
                channel_designator_format (keywords $Component, $RoomName, $ChannelAlpha, $ChannelIndex), \
                net_identifier_scope (flat: only ports connect the sheets by name; hierarchical: sheet entry to \
                port; strict_hierarchical: and power ports stay on their sheet; global: net labels and ports; automatic: hierarchical with sheet entries, else flat with \
                ports, else global – this changes the nets), \
                ports_name_nets (a net without a net label or power port is named after its port; off: after a pin, \
                like NetR1_1), sheet_entries_name_nets (a wire between sheet entries that reaches no pin, in flat and \
                global scope), power_port_names_take_priority (a net with a power port and a net label is named after the \
                power port; off: after the net label), \
                higher_level_names_take_priority (of several names of one kind the one of the highest sheet; off: the \
                first in the alphabet), append_sheet_numbers_to_local_nets (a net named by a net label gets \
                its sheet number, LOC_2) – these five change names, not connections, \
                allow_single_pin_nets (every pin has a net on the board, also an unconnected one; off: a pin alone \
                on its net only with a net label, power port, Off Sheet Connector or a port that no sheet entry \
                joins) – then OK. set_to_installation_defaults presses Set To Installation Defaults on the named tabs \
                first (the values a new project starts with); the boxes named in the same call then win. Only what you name changes. \
                OK writes the changed options into the PROJECT FILE at once – this is not an undo step and \
                needs no save; the answer's before holds the old values to set them back. The schematics then \
                compile with the new options (list_nets, list_parts, update_pcb). Not for KiCad projects.",
            input: obj(json!({"net_classes_for_buses": {"type": "boolean"},
                "net_classes_for_components": {"type": "boolean"},
                "separate_net_classes_for_bus_sections": {"type": "boolean"},
                "net_classes_for_named_signal_harnesses": {"type": "boolean"},
                "set_to_installation_defaults": {"type": "array", "maxItems": 4, "items": {"type": "string",
                    "enum": ["class_generation", "comparator", "eco_generation", "options", "error_reporting", "multi_channel"]}},
                "user_defined_component_classes": {"type": "boolean"},
                "user_defined_net_classes": {"type": "boolean"},
                "channel_designator_format": {"type": "string", "minLength": 1, "maxLength": 255},
                "net_identifier_scope": {"type": "string", "enum": ["automatic", "flat", "hierarchical", "global", "strict_hierarchical"]},
                "ports_name_nets": {"type": "boolean"},
                "sheet_entries_name_nets": {"type": "boolean"},
                "power_port_names_take_priority": {"type": "boolean"},
                "higher_level_names_take_priority": {"type": "boolean"},
                "append_sheet_numbers_to_local_nets": {"type": "boolean"},
                "allow_single_pin_nets": {"type": "boolean"},
                "remove_parameters": {"type": "array", "maxItems": 1000, "items": {"type": "string"}},
                "set_parameters": {"type": "array", "maxItems": 1000, "items": {"type": "object",
                    "required": ["name", "value"], "additionalProperties": false,
                    "properties": {"name": {"type": "string", "minLength": 1, "maxLength": 255},
                    "value": {"type": "string", "maxLength": 255}}}},
                "error_reporting_all": {"type": "string", "enum": ["No Report", "Warning", "Error", "Fatal Error"]},
                "error_reporting": {"type": "array", "maxItems": 100, "items": {"type": "object",
                    "required": ["type", "level"], "additionalProperties": false,
                    "properties": {"type": {"type": "string", "description": "a type of error_reporting (get_project_options)"},
                    "level": {"type": "string", "enum": ["No Report", "Warning", "Error", "Fatal Error"]}}}},
                "connection_matrix_all": {"type": "string", "enum": ["No Report", "Warning", "Error", "Fatal Error"]},
                "connection_matrix_cells": {"type": "array", "maxItems": 289, "items": {"type": "object",
                    "required": ["row", "column", "level"], "additionalProperties": false,
                    "properties": {"row": {"type": "string", "description": "a type of connection_matrix.types (get_project_options)"},
                    "column": {"type": "string", "description": "a type of connection_matrix.types"},
                    "level": {"type": "string", "enum": ["No Report", "Warning", "Error", "Fatal Error"]}}}},
                "sheets": {"type": "array", "maxItems": 1000, "items": {"type": "object", "required": ["document", "component_classes"],
                    "additionalProperties": false, "properties": {"document": {"type": "string", "description": DOC},
                    "component_classes": {"type": "boolean"}}}},
                "add_suffixes": {"type": "array", "maxItems": 20, "items": {"type": "object", "required": ["positive", "negative"],
                    "additionalProperties": false, "properties": {"positive": {"type": "string", "maxLength": 40},
                    "negative": {"type": "string", "maxLength": 40}}}},
                "remove_suffixes": {"type": "array", "maxItems": 20, "items": {"type": "object", "required": ["positive", "negative"],
                    "additionalProperties": false, "properties": {"positive": {"type": "string", "maxLength": 40},
                    "negative": {"type": "string", "maxLength": 40}}}}}), &[]),
            output: out(json!({"project": {"type": "string"}, "class_generation": {"type": "object"},
                "kept_only": {"type": "object"}, "differential_pair_suffixes": {"type": "array", "items": {"type": "object"}},
                "built_in_differential_pair_suffixes": {"type": "object"}, "connection_matrix": {"type": "object"},
                "error_reporting": {"type": "array", "items": {"type": "object"}},
                "parameters": {"type": "array", "items": {"type": "object"}},
                "net_identifier_scope": {"type": ["string", "null"]}, "stored_hierarchy_mode": {"type": "string"},
                "ports_name_nets": {"type": "boolean"}, "sheet_entries_name_nets": {"type": "boolean"},
                "power_port_names_take_priority": {"type": "boolean"},
                "higher_level_names_take_priority": {"type": "boolean"},
                "append_sheet_numbers_to_local_nets": {"type": "boolean"},
                "allow_single_pin_nets": {"type": "boolean"},
                "multi_channel": {"type": "object"},
                "changed": {"type": "array", "items": {"type": "string"}},
                "before": {"type": "object"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "number_sheets",
            title: "Number the schematic sheets",
            description: "Tools › Annotation › Number Schematic Sheets (the Sheet Numbering For Project window): the \
                sheet parameters SheetNumber, DocumentNumber and SheetTotal that title blocks show. sheet_numbers / \
                document_numbers = depth_first or breadth_first: the window's Auto buttons, numbering 1, 2, … along \
                the sheet hierarchy. update_sheet_count = true writes the number of sheets into SheetTotal of every \
                sheet. set = single cells as text. Called without any of these it changes nothing and returns the \
                rows as they are. A parameter whose value is locked keeps it: the numbering passes it by and the \
                message names it, set refuses it. One undo step (Number Schematic Sheets) per changed sheet. When the project \
                option Automatic Sheet Numbering is on (automatic: true), the window numbers in project order and \
                ignores what was asked – the option is switched in the window.",
            input: obj(json!({"sheet_numbers": {"type": "string", "enum": ["depth_first", "breadth_first"]},
                "document_numbers": {"type": "string", "enum": ["depth_first", "breadth_first"]},
                "update_sheet_count": {"type": "boolean"},
                "set": {"type": "array", "minItems": 1, "maxItems": 500, "items": {"type": "object",
                    "required": ["document"], "additionalProperties": false,
                    "properties": {"document": {"type": "string", "description": DOC},
                        "sheet_number": {"type": "string", "maxLength": 255},
                        "document_number": {"type": "string", "maxLength": 255},
                        "sheet_total": {"type": "string", "maxLength": 255}}}}}), &[]),
            output: out(json!({"sheets": {"type": "array", "items": {"type": "object"}}, "changed": {"type": "integer"},
                "automatic": {"type": "boolean"}, "message": {"type": "string"}, "undo": {"type": ["string", "null"]},
                "modified": {"type": "array", "items": {"type": "string"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "run_drc",
            title: "Design rule check",
            description: "Tools › Design Rule Check › Run Design Rule Check (batch) on a board with the board's own \
                checker options (get_drc_options shows which rule types are ticked for the batch check). Replaces \
                the Messages panel, draws the violation markers and writes the report file into the project's \
                outputs folder. Returns the count per rule type, what was NOT evaluated, and the first 100 \
                violations with the objects and position of each; listed_total = how many the check listed – \
                get_violations reads them all without running again. document may be omitted when the project has \
                one board.",
            input: obj(json!({"document": {"type": "string", "description": DOC}}), &[]),
            output: out(json!({"document": {"type": "string"}, "violations": {"type": "integer"},
                "listed_total": {"type": "integer"},
                "by_rule_type": {"type": "array", "items": {"type": "object"}},
                "not_evaluated": {"type": "array", "items": {"type": "string"}},
                "listed": {"type": "array", "items": {"type": "object"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "get_violations",
            title: "Violations of the last design rule check",
            description: "The result the last finished design rule check of a board left behind – the rows its \
                violation markers and Messages lines show – without running anything. rule_type = only that type \
                (a name as by_rule_type gives it, e.g. Clearance or Silk To Silk Clearance); offset / limit page \
                through the list. violations = all found, listed_total = how many the check listed (the board's \
                own limit, set_drc_options stop_after), matched = rows of the asked type. Each row: message, rule, \
                rule_type, kind, severity, layer, nets, at (mm), objects (ids for select), actual_mm / required_mm. \
                Edits made after that run are NOT in it – call run_drc again after changing the board. No result \
                yet → not_found.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "rule_type": {"type": "string", "minLength": 1},
                "offset": {"type": "integer", "minimum": 0},
                "limit": {"type": "integer", "minimum": 1, "maximum": 1000}}), &[]),
            output: out(json!({"document": {"type": "string"}, "violations": {"type": "integer"},
                "listed_total": {"type": "integer"}, "matched": {"type": "integer"},
                "offset": {"type": "integer"},
                "listed": {"type": "array", "items": {"type": "object"}},
                "by_rule_type": {"type": "array", "items": {"type": "object"}},
                "not_evaluated": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "list_dfm_profiles",
            title: "Maker profiles of the DFM check",
            description: "The maker profiles dfm_check can run with: the bundled ones (JLCPCB, PCBWay, NextPCB and \
                AISLER – each as standard 2-layer and 4-layer, the standard process only) and the user's own JSON files of the dfm-profiles \
                folder in the configuration folder. Each profile: id, name (the maker), title, the copper layer \
                counts it is for, capability_page (the maker's public page listing what its process can build – \
                where to check the values; null when the file names none), verified (the date its values were checked against the maker's public page, null = \
                never – then unverified is true and the values are starting points only), and limits: one row \
                per check with minimum / recommended, or checked false when the profile has no limit for it. \
                not_used = profile files that could not be read, each with its reason. Nothing runs.",
            input: obj(json!({}), &[]),
            output: out(json!({"profiles": {"type": "array", "items": {"type": "object"}},
                "not_used": {"type": "array", "items": {"type": "string"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "dfm_check",
            title: "DFM check",
            description: "Tools › DFM Check… › Run DFM Check: checks a board against what a PCB maker's process \
                can build – track width, copper clearance, annular ring, drill size, hole aspect ratio, hole to \
                hole, copper to board edge, copper slivers, acid traps, copper islands, solder mask bridge and \
                opening, silkscreen over pads, silkscreen line width and text height. Offline: nothing is \
                uploaded. profile = an id of list_dfm_profiles. This is NOT the design rule check: run_drc checks \
                the board's own rules, this checks the maker's limits (the board's rules of those kinds are not \
                used). severity Error = beyond the profile's minimum (the maker cannot build it); Warning = \
                between minimum and recommended, or a yield risk (acid trap, copper island). checks = one row \
                per check with its limit and counts; checked false = the profile has no limit, the check did \
                NOT run. notes say how far to trust the result (unverified limits, a layer count the profile is \
                not for). findings: check, message, severity, layer, nets, at (mm), objects (ids for select), \
                actual_mm / required_mm. Replaces the Messages panel and draws the DFM markers on the board; the \
                board is not changed. Edits made after the run are not in it. document may be omitted when the \
                project has one board. files_folder = check the FABRICATION FILES of that folder instead (Gerber, \
                drill and Gerber job files, e.g. what generate_outputs kind gerber wrote – what the maker \
                receives): they are read back and checked the same way, findings have no objects (the files' \
                objects are not the board's), files says what each file was read as, checks not_in_files true = \
                the files cannot carry it (silkscreen text height). copper = the share of the board area each \
                copper layer covers (copper balance).",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "profile": {"type": "string", "minLength": 1,
                    "description": "Profile id as list_dfm_profiles gives it, e.g. jlcpcb-2l"},
                "files_folder": {"type": "string", "minLength": 1,
                    "description": "Folder of Gerber / drill / job files to check instead of the board"}}), &["profile"]),
            output: out(json!({"document": {"type": "string"}, "profile": {"type": "object"},
                "errors": {"type": "integer"}, "warnings": {"type": "integer"},
                "checks": {"type": "array", "items": {"type": "object"}},
                "notes": {"type": "array", "items": {"type": "string"}},
                "findings": {"type": "array", "items": {"type": "object"}},
                "copper": {"type": "array", "items": {"type": "object"}},
                "files": {"type": ["object", "null"]}})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "get_drc_options",
            title: "Design Rule Checker options of a board",
            description: "What the two pages of Tools › Design Rule Check… show for a board: report_options (name, \
                label, on; acts = false means this version keeps the option in the file but does not act on it), \
                stop_after (how many violations a run lists; counting is never limited) and rule_types – every rule \
                type with batch / online (ticked for the batch check run_drc runs / for the check that follows \
                edits in the window; null = unknown), used_on (the board has an enabled rule of the type) and, \
                where a tick cannot be changed, batch_locked / online_locked with the reason the window shows. \
                in_file false = the board file has no options record: defaults, nothing can be changed.",
            input: obj(json!({"document": {"type": "string", "description": DOC}}), &[]),
            output: out(json!({"document": {"type": "string"}, "in_file": {"type": "boolean"},
                "stop_after": {"type": "integer"},
                "report_options": {"type": "array", "items": {"type": "object"}},
                "rule_types": {"type": "array", "items": {"type": "object"}}})),
            read_only: true,
            edits: false,
        },
        ToolDef {
            name: "set_drc_options",
            title: "Change the Design Rule Checker options of a board",
            description: "The Design Rule Checker window and its OK button: batch_on / batch_off / online_on / \
                online_off = rule types (names as get_drc_options lists them) to tick or untick for the batch \
                check and for the online check; stop_after = how many violations a run lists; the report options \
                by name (create_report_file, create_violations, report_starved_thermals, …). A tick the window \
                does not let the user change (batch_locked / online_locked) is refused and nothing is changed. \
                The options belong to the board: ONE undo step (Design Rule Checker Options), saved with the \
                board. No check runs by itself – call run_drc afterwards. Returns the options as get_drc_options.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "batch_on": {"type": "array", "items": {"type": "string", "minLength": 1}},
                "batch_off": {"type": "array", "items": {"type": "string", "minLength": 1}},
                "online_on": {"type": "array", "items": {"type": "string", "minLength": 1}},
                "online_off": {"type": "array", "items": {"type": "string", "minLength": 1}},
                "stop_after": {"type": "integer", "minimum": 0, "maximum": 100000},
                "create_report_file": {"type": "boolean"},
                "create_violations": {"type": "boolean"},
                "sub_net_details": {"type": "boolean"},
                "verify_shorting_copper": {"type": "boolean"},
                "report_drilled_smt_pads": {"type": "boolean"},
                "report_zero_hole_multilayer_pads": {"type": "boolean"},
                "internal_plane_warnings": {"type": "boolean"},
                "report_broken_planes": {"type": "boolean"},
                "report_dead_copper": {"type": "boolean"},
                "report_starved_thermals": {"type": "boolean"}}), &[]),
            output: out(json!({"document": {"type": "string"}, "in_file": {"type": "boolean"},
                "stop_after": {"type": "integer"},
                "report_options": {"type": "array", "items": {"type": "object"}},
                "rule_types": {"type": "array", "items": {"type": "object"}},
                "undo": {"type": "string"}, "modified": {"type": "array", "items": {"type": "string"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "generate_outputs",
            title: "Generate manufacturing outputs",
            description: "The output commands of the File and Reports menus for a board: gerber (Gerber X2 + NC \
                drill), pick_place, bom, odb, ipc2581, test_point, drill_drawing, board_pdf, dxf, step; netlist = the \
                project netlist from the schematics; smart_pdf = File › Smart PDF: every sheet and board of the \
                project in one PDF (document is not used). Files go to `Project Outputs for <project>/<kind>/` inside the \
                project folder (existing output files of the same name are replaced – that is what the menu command \
                does); writing files cannot be undone. Returns the written files.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "kind": {"type": "string", "enum": ["gerber", "pick_place", "bom", "odb", "ipc2581", "test_point",
                    "drill_drawing", "board_pdf", "dxf", "step", "netlist", "smart_pdf"]}}), &["kind"]),
            output: out(json!({"kind": {"type": "string"}, "files": {"type": "array", "items": {"type": "object"}}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "get_image",
            title: "Picture of a sheet or board",
            description: "A PNG of a schematic sheet or board exactly as the Tracetium window draws it: the document's \
                tab comes to the front, the view is fitted to the whole document (or to region, in the document's \
                units: mil on a sheet, mm on a board) and the canvas is cut out of the window's frame. Use it to \
                check your own work. Changes the user's zoom, nothing else. width_px is the picture's width \
                (default 1200): a sheet the window shows narrower is drawn again off-screen at that width (same area, \
                same painter, no selection marks); a board picture is never larger than the window shows it.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "width_px": {"type": "integer", "minimum": 400, "maximum": 2000},
                "region": {"type": "object", "required": ["x1", "y1", "x2", "y2"], "additionalProperties": false,
                    "properties": {"x1": {"type": "number"}, "y1": {"type": "number"}, "x2": {"type": "number"}, "y2": {"type": "number"}}}}),
                &["document"]),
            output: out(json!({"document": {"type": "string"}, "width_px": {"type": "integer"}, "height_px": {"type": "integer"},
                "shown": {"type": "object"}, "units": {"type": "string"}, "px_per_unit": {"type": "number"}})),
            read_only: false,
            edits: false,
        },
        ToolDef {
            name: "save",
            title: "Save documents",
            description: "File › Save for one document, or File › Save All when no document is given. A document \
                that was never saved (added new) needs file_name – a plain name, it is written into the project \
                folder; in a KiCad project its name is fixed: leave file_name out, and a new sheet is saved together \
                with its root sheet. Writing files cannot be undone; nothing outside the project folder is ever \
                written. Saving a \
                .PcbDoc board to which objects were added or from which objects were deleted reads the board anew: \
                the ids of its objects change (read them again with get_board), its selection is cleared and its \
                undo history starts again. In a KiCad \
                project a document holding an edit its file format cannot take yet is refused with the reason and \
                its file stays as it is (get_status lists cannot_save per document). The first save of a project \
                linked to a Workspace answers warning (the same sentence the window shows); it still saves. The setup_document \
                of power_get_setup is saved here too.",
            input: obj(json!({"document": {"type": "string", "description": DOC},
                "file_name": {"type": "string", "maxLength": 200, "description": "First save of a new document: its file name (no folder)"}}), &[]),
            output: out(json!({"saved": {"type": "array", "items": {"type": "string"}},
                "still_modified": {"type": "array", "items": {"type": "string"}},
                "warning": {"type": "string", "description": "First save of a project linked to a Workspace"}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "undo",
            title: "Undo",
            description: "Edit › Undo on a document: takes back its last change (yours or the user's). Returns the \
                label of the step undone and what the next undo would take back. The setup of the power analysis has \
                steps of its own: give its setup_document.",
            input: obj(json!({"document": {"type": "string", "description": DOC}}), &["document"]),
            output: out(json!({"document": {"type": "string"}, "undone": {"type": "string"},
                "next_undo": {"type": ["string", "null"]}, "next_redo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
        ToolDef {
            name: "redo",
            title: "Redo",
            description: "Edit › Redo on a document (or a setup_document): repeats the change the last undo took back.",
            input: obj(json!({"document": {"type": "string", "description": DOC}}), &["document"]),
            output: out(json!({"document": {"type": "string"}, "redone": {"type": "string"},
                "next_undo": {"type": ["string", "null"]}, "next_redo": {"type": ["string", "null"]}})),
            read_only: false,
            edits: true,
        },
    ];
    tools.extend(crate::power::impedance_tools());
    tools
}

/// The `tools/list` entry of a tool.
pub fn listing(t: &ToolDef) -> Value {
    json!({
        "name": t.name,
        "title": t.title,
        "description": t.description,
        "inputSchema": t.input,
        "outputSchema": t.output,
        "annotations": {
            "title": t.title,
            "readOnlyHint": t.read_only,
            "destructiveHint": false,
            "openWorldHint": false,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_closed_object_schema_and_a_unique_name() {
        let tools = all();
        let mut names: Vec<&str> = tools.iter().map(|t| t.name).collect();
        names.sort_unstable();
        let n = names.len();
        names.dedup();
        assert_eq!(names.len(), n, "duplicate tool name");
        for t in &tools {
            assert_eq!(t.input["type"], "object", "{}", t.name);
            assert_eq!(t.input["additionalProperties"], false, "{}", t.name);
            assert!(t.input["properties"].is_object(), "{}", t.name);
            assert_eq!(t.output["type"], "object", "{}", t.name);
            assert!(t.description.len() > 40, "{}", t.name);
            assert!(!(t.read_only && t.edits), "{}", t.name);
            let l = listing(t);
            assert_eq!(l["annotations"]["destructiveHint"], false);
            // every required field is a declared property
            for r in t.input["required"].as_array().unwrap() {
                assert!(
                    t.input["properties"].get(r.as_str().unwrap()).is_some(),
                    "{}",
                    t.name
                );
            }
        }
    }
}
