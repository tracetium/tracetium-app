//! Pads and vias of a file refer to templates stored in the file. The reference tool opens a board that refers to a
//! missing template empty, so no save may lead to one: not one with new pads and vias (Paste, Paste Array, a piece of
//! another board, stitching), not one with copied components, and not one after deleting several objects at once.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mm, Board, BoardBuilder, ComponentId, Point, TextRole};

const LINKS: &str = "/PadViaCacheLibraryLinksSection/Data";
/// One thousandth of an inch; the positions of the file lie on its grid.
const MIL: tr_model::Coord = 2_540_000;
const CACHE: &str = "/PadViaLibraryCache/Data";

struct Dir(std::path::PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("tr_tpl_links_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    /// The sample board, every pad and via linked to a template; the last template belongs to the vias.
    fn sample(&self) -> Vec<u8> {
        let p = self.0.join("Sample.PcbDoc");
        tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
        with_templates(&std::fs::read(&p).unwrap(), 3)
    }
    fn save(&self, edited: &Board, file: &[u8]) -> Result<Vec<u8>, String> {
        let p = self.0.join("Saved.PcbDoc");
        let _ = std::fs::remove_file(&p);
        match write_pcbdoc(edited, file, &p) {
            Ok(_) => Ok(std::fs::read(&p).unwrap()),
            Err(e) => {
                assert!(!p.exists(), "a refused save leaves no file");
                Err(e.to_string())
            }
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn streams(file: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let names: Vec<_> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_path_buf())
        .collect();
    let mut all = BTreeMap::new();
    for n in names {
        let mut d = Vec::new();
        c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
        all.insert(n.to_string_lossy().replace('\\', "/"), d);
    }
    all
}

/// `file` with `count` pad templates and one via template, and a link per pad and via.
fn with_templates(file: &[u8], count: u32) -> Vec<u8> {
    let (board, _) = read_pcbdoc_bytes("t", file).unwrap();
    let mut cache = Vec::new();
    let text = b"|PADVIALIBRARY.LIBRARYNAME=<Local>\0";
    cache.extend((text.len() as u32).to_le_bytes());
    cache.extend(text);
    for n in 0..=count {
        let text = format!("|TEMPLATE={n}\0");
        cache.push(if n < count { 2 } else { 3 });
        cache.extend((text.len() as u32).to_le_bytes());
        cache.extend(text.as_bytes());
    }
    let mut links = Vec::new();
    let pads = (0..board.pads().len() as u32).map(|n| (n, 2u8, n % count));
    let vias = (0..board.vias().len() as u32).map(|n| (n, 3u8, count));
    for (n, kind, template) in pads.chain(vias) {
        links.push(0);
        links.extend(n.to_le_bytes());
        links.push(kind);
        links.extend(template.to_le_bytes());
    }
    let mut all: Vec<_> = streams(file).into_iter().collect();
    let n = (links.len() / 10) as u32;
    all.push((LINKS.replace("Data", "Header"), n.to_le_bytes().to_vec()));
    all.push((LINKS.into(), links));
    all.push((
        CACHE.replace("Data", "Header"),
        (count + 1).to_le_bytes().to_vec(),
    ));
    all.push((CACHE.into(), cache));
    tr_io_refeda::records::compound_like_bytes(Some(file), &all).unwrap()
}

/// `(kind, index, template)` of every link.
fn links(file: &[u8]) -> Vec<(u8, u32, u32)> {
    let s = streams(file);
    let d = &s[LINKS];
    let word = |e: &[u8], at: usize| u32::from_le_bytes(e[at..at + 4].try_into().unwrap());
    assert_eq!(
        word(&s[&LINKS.replace("Data", "Header")], 0) as usize,
        d.len() / 10
    );
    d.chunks_exact(10)
        .map(|e| (e[5], word(e, 1), word(e, 6)))
        .collect()
}

/// The templates of `file` are those of `before`, and every link names one of them.
fn check(file: &[u8], before: &[u8], what: &str) {
    assert_eq!(streams(file)[CACHE], streams(before)[CACHE], "{what}");
    for (kind, _, template) in links(file) {
        let fits = if kind == 2 {
            template < 3
        } else {
            template == 3
        };
        assert!(fits, "{what}: kind {kind} refers to template {template}");
    }
}

/// What Paste makes of the component `c`: a copy with every part, renamed and moved by `d`.
fn copy(b: &mut BoardBuilder, c: ComponentId, name: &str, d: Point) {
    let comp = b.board().component(c).unwrap().clone();
    let mut parts = b.board().component_parts(c);
    for t in &mut parts.texts {
        if t.role == TextRole::Designator && t.text == comp.designator {
            t.text = name.to_string();
        }
    }
    let mut new = comp;
    new.designator = name.to_string();
    let id = b.add_component_copy(&new, &parts);
    b.translate(id, d);
}

#[test]
fn new_pads_and_vias_get_no_link() {
    let dir = Dir::new("new");
    let file = dir.sample();
    let (board, _) = read_pcbdoc_bytes("t", &file).unwrap();
    let like = board
        .pads()
        .iter()
        .find(|p| p.component.is_none())
        .expect("the sample has a free pad")
        .clone();
    let net = board.nets().iter().next().map(|n| n.id);
    let mut b = BoardBuilder::from_board(board);
    for n in 0..4 {
        let at = Point::new(MIL * (1600 + 40 * n), MIL * 120);
        b.add_pad_like(&like, at, &format!("N{n}"));
        b.add_via(Point::new(at.x, MIL * 200), MIL * 24, MIL * 12, net);
    }
    let saved = dir.save(&b.build(), &file).unwrap();
    check(&saved, &file, "new pads and vias");
    assert_eq!(links(&saved), links(&file));
}

#[test]
fn a_copied_component_takes_templates_of_the_same_file() {
    let dir = Dir::new("copy");
    let file = dir.sample();
    let (board, _) = read_pcbdoc_bytes("t", &file).unwrap();
    let all: Vec<_> = board.components().iter().map(|c| c.id).collect();
    let pads: usize = all
        .iter()
        .map(|&c| board.component_parts(c).pads.len())
        .sum();
    let mut b = BoardBuilder::from_board(board);
    for (n, &c) in all.iter().enumerate() {
        copy(&mut b, c, &format!("ZZ{n}"), Point::new(mm(2.54), mm(2.54)));
    }
    let saved = dir.save(&b.build(), &file).unwrap();
    check(&saved, &file, "copied components");
    assert_eq!(links(&saved).len(), links(&file).len() + pads);
}

#[test]
fn deleting_several_objects_at_once_leaves_no_loose_link() {
    let dir = Dir::new("delete");
    let file = dir.sample();
    let (board, _) = read_pcbdoc_bytes("t", &file).unwrap();
    let all: Vec<_> = board.components().iter().map(|c| c.id).collect();
    let gone = &all[..all.len().min(2)];
    let gone_pads: BTreeSet<_> = gone
        .iter()
        .flat_map(|&c| board.component_parts(c).pads)
        .map(|p| p.id)
        .collect();
    let vias: Vec<_> = board.vias().iter().map(|v| v.id).collect();
    let mut b = BoardBuilder::from_board(board);
    for &c in gone {
        b.remove(c);
    }
    for v in vias {
        b.remove(v);
    }
    let saved = dir.save(&b.build(), &file).unwrap();
    check(&saved, &file, "components and vias deleted together");
    let pads = |f: &[u8]| links(f).iter().filter(|l| l.0 == 2).count();
    assert_eq!(pads(&saved), pads(&file) - gone_pads.len());
}
