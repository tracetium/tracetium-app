//! The pages of a schematic print and the names on them (Q-418).
//!
//! A sheet that several sheet symbols place is one page as drawn, or one page per channel with the names of the
//! compiled design. The names come from [`crate::compile`]; nothing is named here a second time.
//!
//! Measured in the reference tool: the pages of three channels, their designators, labels and ports for every
//! setting, and that only the last channel has bookmarks. Not measured, our choice: the order of the pages (the
//! sheets as in the project, the channels of a sheet by name), the title of a sheet that is placed once, a label of a
//! bus and an Off Sheet Connector (both stay as drawn).

use crate::{bus_elements, compile_placed, natural, Netlist, Options, SheetIn};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_model::sch::{SchId, SchKind, Sheet};

/// What the pages show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PageOptions {
    /// One page per channel, with the designators of the compiled design. Off: one page per sheet, as drawn.
    pub physical: bool,
    /// Net labels and ports show the name of their net on the board. Only with `physical`.
    pub net_names: bool,
}

/// One page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetPage {
    /// Place of the sheet in the list given to [`pages`].
    pub sheet: usize,
    /// The sheet symbol that places this channel; `None` for a sheet with one page.
    pub channel: Option<String>,
    /// Title of the page in a list of pages: `CHAN.SchDoc`, with `physical` also the place: `CHAN.SchDoc(IN3)`.
    pub title: String,
    /// The page with the sheet symbol of this one.
    pub parent: Option<usize>,
    /// The page belongs in the bookmarks: every page but the channels before the last one.
    pub bookmarked: bool,
    /// The text to show for every designator, net label and port of the sheet.
    pub texts: BTreeMap<SchId, String>,
}

/// The pages of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetPages {
    pub pages: Vec<SheetPage>,
    /// What the pages do not show as the design has it, one sentence each.
    pub notes: Vec<String>,
}

/// One placement of a sheet as the compiler made it.
#[derive(Debug)]
pub(crate) struct Placed {
    sheet: usize,
    /// The sheet symbols from the top sheet down to this placement.
    names: Vec<String>,
    /// The placement with the sheet symbol.
    pub(crate) parent: Option<usize>,
    /// Designator object → designator in this placement.
    pub(crate) designators: HashMap<SchId, String>,
    /// Net label or port → the name of its net.
    pub(crate) nets: HashMap<SchId, String>,
}

impl Placed {
    pub(crate) fn new(sheet: usize, names: &[String]) -> Placed {
        Placed {
            sheet,
            names: names.to_vec(),
            parent: None,
            designators: HashMap::new(),
            nets: HashMap::new(),
        }
    }
}

/// The pages of the project `sheets` with their texts.
pub fn pages(sheets: &[SheetIn<'_>], opts: &Options, show: PageOptions) -> SheetPages {
    let mut placed: Vec<Placed> = Vec::new();
    let netlist = compile_placed(sheets, opts, Some(&mut placed));
    // the placements of every sheet, the channels by name
    let mut of_sheet: Vec<Vec<usize>> = vec![Vec::new(); sheets.len()];
    for (i, p) in placed.iter().enumerate() {
        of_sheet[p.sheet].push(i);
    }
    for list in &mut of_sheet {
        list.sort_by(|a, b| by_name(&placed[*a].names, &placed[*b].names).then(a.cmp(b)));
    }
    if show.physical {
        physical(sheets, &placed, &of_sheet, &netlist, show.net_names)
    } else {
        as_drawn(sheets, &placed, &of_sheet)
    }
}

/// Order of two placements: the names from the top sheet down, numbers as numbers.
fn by_name(a: &[String], b: &[String]) -> Ordering {
    a.iter()
        .zip(b)
        .map(|(x, y)| natural(x, y))
        .find(|o| o.is_ne())
        .unwrap_or(a.len().cmp(&b.len()))
}

fn as_drawn(sheets: &[SheetIn<'_>], placed: &[Placed], of_sheet: &[Vec<usize>]) -> SheetPages {
    let page = |(sheet, s): (usize, &SheetIn<'_>)| {
        let above = of_sheet[sheet].first().and_then(|i| placed[*i].parent);
        SheetPage {
            sheet,
            channel: None,
            title: file_name(s.doc).to_string(),
            parent: above.map(|i| placed[i].sheet),
            bookmarked: true,
            texts: drawn_texts(s.sheet),
        }
    };
    SheetPages {
        pages: sheets.iter().enumerate().map(page).collect(),
        notes: Vec::new(),
    }
}

fn physical(
    sheets: &[SheetIn<'_>],
    placed: &[Placed],
    of_sheet: &[Vec<usize>],
    netlist: &Netlist,
    net_names: bool,
) -> SheetPages {
    let mut out = SheetPages::default();
    let mut page_of: HashMap<usize, usize> = HashMap::new();
    for (sheet, (s, list)) in sheets.iter().zip(of_sheet).enumerate() {
        let file = file_name(s.doc);
        let drawn = drawn_texts(s.sheet);
        if list.is_empty() {
            // only a sheet that places itself has no place in the design
            out.notes.push(format!(
                "{file} is not below any top sheet: its page is as drawn"
            ));
            out.pages.push(SheetPage {
                sheet,
                channel: None,
                title: file.to_string(),
                parent: None,
                bookmarked: true,
                texts: drawn.clone(),
            });
        }
        let mut seen: BTreeSet<Vec<&str>> = BTreeSet::new();
        let mut twice = false;
        for i in list {
            let p = &placed[*i];
            let place = p.names.last().map_or_else(|| stem(file), String::as_str);
            let mut texts = drawn.clone();
            for (id, text) in &mut texts {
                let name = p.designators.get(id).or_else(|| {
                    let net = p.nets.get(id).filter(|_| net_names);
                    net.filter(|_| bus_elements(text).is_none())
                });
                if let Some(name) = name {
                    text.clone_from(name);
                }
            }
            let mut designators: Vec<&str> = p.designators.values().map(String::as_str).collect();
            designators.sort_unstable();
            twice |= !designators.is_empty() && !seen.insert(designators);
            page_of.insert(*i, out.pages.len());
            out.pages.push(SheetPage {
                sheet,
                channel: (list.len() > 1).then(|| place.to_string()),
                title: format!("{file}({place})"),
                parent: p.parent,
                bookmarked: list.last() == Some(i),
                texts,
            });
        }
        if twice {
            out.notes.push(format!(
                "{file}: several of its channels have the same designators, because a sheet above it is repeated"
            ));
        }
    }
    // from the placement to its page
    for page in &mut out.pages {
        page.parent = page.parent.and_then(|i| page_of.get(&i).copied());
    }
    for s in sheets {
        for name in s.sheet.of_kind(SchKind::SheetName) {
            if is_repeat(&name.text) {
                out.notes.push(format!(
                    "{}: the channels of {} are one page, they are not compiled yet",
                    file_name(s.doc),
                    name.text
                ));
            }
        }
    }
    if let Some(n) = netlist.unsupported.get(crate::SHARED_SYMBOLS) {
        out.notes.push(format!(
            "{n} sheet symbol(s) with several files: their sheets are shown as top sheets"
        ));
    }
    out
}

/// `Repeat(name,first,last)`: one sheet symbol for several channels.
fn is_repeat(name: &str) -> bool {
    let head = name.trim_start().get(..7);
    head.is_some_and(|h| h.eq_ignore_ascii_case("Repeat("))
}

/// Every designator, net label and port with its text on the sheet.
fn drawn_texts(sheet: &Sheet) -> BTreeMap<SchId, String> {
    sheet
        .live()
        .filter_map(|o| match o.kind {
            SchKind::Designator | SchKind::NetLabel => Some((o.id, o.text.clone())),
            SchKind::Port => Some((o.id, o.name.clone())),
            _ => None,
        })
        .collect()
}

fn file_name(doc: &str) -> &str {
    doc.rsplit(['\\', '/']).next().unwrap_or(doc)
}

fn stem(file: &str) -> &str {
    file.rsplit_once('.').map_or(file, |(s, _)| s)
}
