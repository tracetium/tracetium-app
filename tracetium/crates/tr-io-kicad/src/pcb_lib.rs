//! Footprints from a library: one `.kicad_mod` file (a `footprint` list) of a `*.pretty` folder becomes the list
//! a board holds for a placed footprint, and – read by the board reader inside the board's own header – the model
//! of that footprint (QUEUE Q-120 part 5).
//!
//! What the other program's own boards show beside their libraries (OBSERVED in its shipped projects): the name
//! becomes `nickname:Name`; `version`, `generator` and `generator_version` are gone; an id and `(at x y)` stand
//! behind `layer`; everything else is the library's list as it is. Nothing here re-shapes a list for another
//! release: a library written by a NEWER release than the board is refused, and so is an older library whose
//! form the board's release does not read (an arc given by an angle on a board of release 9.0 or newer).

use crate::pcb_read::{read_pcb_bytes, BoardFile};
use crate::sexpr::{Doc, Kind, Node, Text};
use tr_model::{Board, ComponentId};

/// The release band of a board / footprint format version (R-kicad §2a): 6, 7, 8, 9 or 10. A development snapshot
/// counts as the release before it.
pub fn band(version: u32) -> u8 {
    match version {
        0..=20_221_017 => 6,
        20_221_018..=20_240_107 => 7,
        20_240_108..=20_241_228 => 8,
        20_241_229..=20_260_205 => 9,
        _ => 10,
    }
}

/// `<folder>/<name>.kicad_mod` of a footprint library folder.
pub fn file_of(folder: &std::path::Path, name: &str) -> std::path::PathBuf {
    folder.join(format!("{name}.kicad_mod"))
}

fn reindent(n: &mut Node, unit: &str, line_end: &str) {
    fn fix(t: &mut Text, unit: &str, line_end: &str) {
        let s = t.get("");
        if !s.contains('\n') {
            return;
        }
        let body = s.replace("\r\n", "\n");
        let (lines, last) = body.rsplit_once('\n').unwrap_or(("", &body));
        *t = Text::own(format!(
            "{}{line_end}{unit}{last}",
            lines.replace('\n', line_end)
        ));
    }
    if let Kind::List { items, close_lead } = &mut n.kind {
        fix(close_lead, unit, line_end);
        for c in items {
            fix(&mut c.lead, unit, line_end);
            reindent(c, unit, line_end);
        }
    }
}

/// Does `n` hold an arc given by its centre, one end and an angle – how the files before release 6.0 spell an arc
/// (OBSERVED: library files of format 20210126; every file from 20220427 on gives start, middle and end).
fn angle_arc(n: &Node, src: &str) -> bool {
    n.items().iter().skip(1).filter(|c| c.is_list()).any(|c| {
        ((c.is(src, "fp_arc") || c.is(src, "gr_arc"))
            && c.items().iter().any(|a| a.is(src, "angle")))
            || angle_arc(c, src)
    })
}

/// The key the lists of `n` carry their ids under (`uuid` / `tstamp`) and whether the id is a quoted string.
fn id_form(n: &Node) -> Option<(&'static str, bool)> {
    for c in n.items().iter().skip(1).filter(|c| c.is_list()) {
        for key in ["uuid", "tstamp"] {
            if c.is("", key) {
                let quoted = matches!(c.args().first().map(|a| &a.kind), Some(Kind::Str(_)));
                return Some((key, quoted));
            }
        }
        if let Some(f) = id_form(c) {
            return Some(f);
        }
    }
    None
}

/// The text of a library footprint file → the list a board of format `version` holds for it: at the origin, on
/// the top side, not turned, reference and value as the library spells them, no nets, no link. The node owns its
/// text. `Err` = the sentence why this file cannot be placed on this board.
pub fn board_list(
    version: u32,
    line_end: &str,
    lib_text: &str,
    nickname: &str,
) -> Result<Node, String> {
    let doc = Doc::parse(lib_text.to_string())
        .map_err(|e| format!("the footprint file does not parse ({e})"))?;
    let src = doc.src();
    let root = doc.root().ok_or("the footprint file is empty")?;
    match root.head(src) {
        Some("footprint") => {}
        Some("module") => {
            return Err(
                "the footprint file was written by KiCad 5 or older – save the library in KiCad 6 or newer first"
                    .into(),
            )
        }
        _ => return Err("the file is not a footprint".into()),
    }
    crate::range::check(root, src).map_err(|e| format!("the footprint file is damaged ({e})"))?;
    let lib_version = root
        .prop(src, "version")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if band(lib_version) > band(version) {
        return Err(format!(
            "the footprint library was written by a newer KiCad (format {lib_version}) than this board (format {version}) – save the board in that KiCad first"
        ));
    }
    // MEASURED (black box, the same footprint in the same board): releases 7.0 and 8.0 load a board with an arc
    // given by an angle, releases 9.0 and 10.0 load NO board that holds one – whatever its format line says.
    if band(version) >= 9 && angle_arc(root, src) {
        return Err(
            "the footprint file gives an arc by its angle (a form of before release 6.0) and a board of release 9.0 or newer cannot hold one – save the library in a current release first"
                .into(),
        );
    }
    let mut node = root.clone();
    node.detach(src);
    let name = node.arg("", 0).unwrap_or_default().into_owned();
    let full = if nickname.is_empty() {
        name
    } else {
        format!("{nickname}:{name}")
    };
    if !node.set_arg(0, &full) {
        return Err("the footprint has no name".into());
    }
    let form = id_form(&node);
    let Some(items) = node.items_mut() else {
        return Err("the file is not a footprint".into());
    };
    let mut k = 0;
    items.retain(|c| {
        k += 1;
        k == 1
            || !["version", "generator", "generator_version"]
                .iter()
                .any(|h| c.is("", h))
    });
    let Some(layer) = items.iter().position(|c| c.is("", "layer")) else {
        return Err("the footprint names no layer".into());
    };
    // the id and the place behind `layer`, each where the next list of the library stands (a line of its own)
    let lead = items
        .get(layer + 1)
        .map(|c| c.lead.get("").to_string())
        .unwrap_or_else(|| "\n".into());
    let new_dialect = version >= 20_231_120;
    let (key, quoted) = form.unwrap_or(if new_dialect {
        ("uuid", true)
    } else {
        ("tstamp", false)
    });
    let id = crate::sch_write::new_uuid();
    let id_arg = if quoted {
        Node::string(&id)
    } else {
        Node::atom(id).with_lead(" ")
    };
    let id_list = Node::list(vec![Node::atom(key).with_lead(""), id_arg]).with_lead(lead.clone());
    let at = Node::list(vec![
        Node::atom("at").with_lead(""),
        Node::atom("0").with_lead(" "),
        Node::atom("0").with_lead(" "),
    ])
    .with_lead(lead);
    items.insert(layer + 1, at);
    items.insert(layer + 1, id_list);
    reindent(&mut node, if new_dialect { "\t" } else { "  " }, line_end);
    Ok(node)
}

/// A board of `file`'s own kind (format line, layers, setup, net table) that holds only `lists` – what the board
/// reader makes of them is what a save and a reopen of the real board would show.
pub fn alone(file: &BoardFile, lists: Vec<Node>) -> Result<BoardFile, String> {
    // written straight from the board's nodes: only the header lists are copied (a copy of the whole document per
    // footprint made a change order of a thousand footprints on a large board take many minutes)
    let doc = &file.doc;
    let src = doc.src();
    let le = doc.line_end();
    let Some(root) = doc.root() else {
        return Err("the board file has no root list".into());
    };
    let Kind::List { items, close_lead } = &root.kind else {
        return Err("the board file has no root list".into());
    };
    let mut out = String::new();
    let mut seen = false;
    for n in &doc.nodes {
        if seen || !n.is_list() {
            n.write_into(src, &mut out);
            continue;
        }
        seen = true;
        out.push_str(n.lead.get(src));
        out.push('(');
        for c in items.iter().filter(|c| {
            !c.is_list()
                || matches!(
                    c.head(src),
                    Some(
                        "version"
                            | "generator"
                            | "generator_version"
                            | "general"
                            | "paper"
                            | "page"
                            | "layers"
                            | "setup"
                            | "net"
                    )
                )
        }) {
            c.write_into(src, &mut out);
        }
        for l in &lists {
            let mut l = l.clone();
            l.lead = Text::own(format!("{le}  "));
            l.write_into(src, &mut out);
        }
        out.push_str(close_lead.get(src));
        out.push(')');
    }
    out.push_str(doc.tail.get(src));
    read_pcb_bytes("library", out.into_bytes()).map_err(|e| e.to_string())
}

/// The model of library footprint `lib_text` as board `file` would hold it: a board with that one component at the
/// origin, top side, not turned.
pub fn footprint(
    file: &BoardFile,
    lib_text: &str,
    nickname: &str,
) -> Result<(Board, ComponentId), String> {
    let node = board_list(file.version, file.doc.line_end(), lib_text, nickname)?;
    let one = alone(file, vec![node])?;
    let id = one
        .board
        .components()
        .iter()
        .next()
        .map(|c| c.id)
        .ok_or("the footprint file holds no footprint")?;
    Ok((one.board, id))
}

/// [`footprint`] with the reference and value texts saying `reference` and `value` already – the board reader
/// places a text by the string it reads, so the model is the one a save and a reopen show. `Err` also when the
/// library's list has no such text.
pub fn footprint_with_texts(
    file: &BoardFile,
    lib_text: &str,
    nickname: &str,
    reference: &str,
    value: &str,
) -> Result<(Board, ComponentId), String> {
    let mut node = board_list(file.version, file.doc.line_end(), lib_text, nickname)?;
    for (new, old_kind, prop) in [
        (reference, "reference", "Reference"),
        (value, "value", "Value"),
    ] {
        // the node owns its text: no source text to look names up in
        if !crate::pcb_write::set_footprint_text(&mut node, "", old_kind, prop, new) {
            return Err(format!("its library file has no {old_kind} text"));
        }
    }
    let one = alone(file, vec![node])?;
    let id = one
        .board
        .components()
        .iter()
        .next()
        .map(|c| c.id)
        .ok_or("the footprint file holds no footprint")?;
    Ok((one.board, id))
}
