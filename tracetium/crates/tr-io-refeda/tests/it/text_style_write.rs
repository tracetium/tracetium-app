//! Height, stroke width and font of a text that is in the file already: the designator or comment of a component, a
//! free string, and the designator of a copy added in the same session. The records are read here byte by byte, without
//! the reader or the writer of the crate.
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::{snap_component_to_file_grid, write_pcbdoc};
use tr_io_refeda::sample::write_sample_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, Font, Layer, Point, Side, Text, TextId, TextRole};

const HEIGHT: usize = 21;
const STROKE_WIDTH: usize = 36;

thread_local! {
    /// What the last save said about texts it aligned anew.
    static ALIGNED_ANEW: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn sample(test: &str) -> (std::path::PathBuf, Vec<u8>) {
    let dir = std::env::temp_dir().join(format!("tr-text-style-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("T.PcbDoc");
    write_sample_pcbdoc(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    (path, bytes)
}

/// `template` saved with `edit`: the bytes, or why it was refused.
fn save(
    path: &std::path::Path,
    template: &[u8],
    edit: impl FnOnce(&mut BoardBuilder),
) -> Result<Vec<u8>, String> {
    let (board, _) = read_pcbdoc_bytes("T", template).unwrap();
    let mut b = BoardBuilder::from_board(board);
    edit(&mut b);
    let edited = b.build();
    let stats = write_pcbdoc(&edited, template, path).map_err(|e| e.to_string())?;
    let anew = |n: &&String| n.contains("aligned left bottom now");
    ALIGNED_ANEW.set(stats.notes.iter().filter(anew).cloned().collect());
    let bytes = std::fs::read(path).unwrap();
    let (read, _) = read_pcbdoc_bytes("T", &bytes).unwrap();
    let texts = |b: &Board| -> Vec<(String, Point, i64, i64, Font)> {
        let row = |t: &Text| {
            let size = (t.height, t.stroke_width);
            (t.text.clone(), t.position, size.0, size.1, t.font.clone())
        };
        b.texts().iter().map(row).collect()
    };
    assert_eq!(texts(&read), texts(&edited));
    Ok(bytes)
}

fn stream(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut file.open_stream(name).unwrap(), &mut out).unwrap();
    out
}

fn i32_at(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// (geometry block, string) of every text record of the file.
fn records(bytes: &[u8]) -> Vec<(Vec<u8>, String)> {
    let data = stream(bytes, "/Texts6/Data");
    let (mut at, mut out) = (0, Vec::new());
    while at < data.len() {
        assert_eq!(data[at], 5);
        let n = i32_at(&data, at + 1) as usize;
        let geometry = data[at + 5..at + 5 + n].to_vec();
        at += 5 + n;
        let m = i32_at(&data, at) as usize;
        let text = String::from_utf8_lossy(&data[at + 5..at + 4 + m]).into_owned();
        at += 4 + m;
        out.push((geometry, text));
    }
    out
}

fn record(bytes: &[u8], text: &str) -> Vec<u8> {
    let found: Vec<_> = (records(bytes).into_iter())
        .filter(|(_, t)| t == text)
        .collect();
    assert_eq!(found.len(), 1, "{text}");
    found[0].0.clone()
}

/// (TrueType, bold, italic, name) of a geometry block.
fn font_of(g: &[u8]) -> (u8, u8, u8, String) {
    let units: Vec<u16> = (46..110)
        .step_by(2)
        .map(|k| u16::from_le_bytes([g[k], g[k + 1]]))
        .collect();
    let end = units.iter().position(|u| *u == 0).unwrap();
    assert!(units[end..].iter().all(|u| *u == 0), "NUL padded");
    (
        g[43],
        g[44],
        g[45],
        String::from_utf16(&units[..end]).unwrap(),
    )
}

/// The bytes at which two geometry blocks differ.
fn changed(a: &[u8], b: &[u8]) -> Vec<usize> {
    assert_eq!(a.len(), b.len());
    (0..a.len()).filter(|k| a[*k] != b[*k]).collect()
}

fn own(b: &Board, name: &str, role: TextRole) -> TextId {
    let c = b.component_by_designator(name).unwrap().id;
    let is = |t: &&Text| t.component == Some(c) && t.role == role;
    b.texts().iter().find(is).unwrap().id
}

fn arial() -> Font {
    Font::TrueType {
        name: "Arial Černý".into(),
        bold: true,
        italic: false,
    }
}

#[test]
fn the_size_of_a_designator_is_saved_and_nothing_else_changes() {
    let (path, template) = sample("size");
    let bytes = save(&path, &template, |b| {
        let id = own(b.board(), "R1", TextRole::Designator);
        let t = b.text_mut(id).unwrap();
        (t.height, t.stroke_width) = (mil(45.0), mil(6.0));
    })
    .unwrap();
    let (old, new) = (record(&template, "R1"), record(&bytes, "R1"));
    assert_eq!(i32_at(&new, HEIGHT), 450_000);
    assert_eq!(i32_at(&new, STROKE_WIDTH), 60_000);
    for k in changed(&old, &new) {
        assert!((21..25).contains(&k) || (36..40).contains(&k), "byte {k}");
    }
    let others = |b: &[u8]| -> Vec<_> { records(b).into_iter().filter(|r| r.1 != "R1").collect() };
    assert_eq!(others(&template), others(&bytes));
    // the component still places the string: only its size is new
    for name in ["/Components6/Data", "/Pads6/Data", "/Tracks6/Data"] {
        assert_eq!(stream(&template, name), stream(&bytes, name), "{name}");
    }
}

#[test]
fn a_comment_becomes_true_type_and_stroke_again() {
    let (path, template) = sample("font");
    let set = |font: Font| {
        move |b: &mut BoardBuilder| {
            let id = own(b.board(), "R1", TextRole::Comment);
            b.text_mut(id).unwrap().font = font;
        }
    };
    let text = {
        let (board, _) = read_pcbdoc_bytes("T", &template).unwrap();
        let id = own(&board, "R1", TextRole::Comment);
        board.texts().get(id).unwrap().text.clone()
    };
    let bytes = save(&path, &template, set(arial())).unwrap();
    let g = record(&bytes, &text);
    assert_eq!(font_of(&g), (1, 1, 0, "Arial Černý".into()));
    for k in changed(&record(&template, &text), &g) {
        assert!((43..110).contains(&k), "byte {k}");
    }
    let back = save(&path, &bytes, set(Font::Stroke)).unwrap();
    assert_eq!(record(&back, &text)[43], 0);
}

#[test]
fn a_new_size_is_saved_together_with_a_turn_and_a_flip_of_the_component() {
    let (path, template) = sample("turned");
    let bytes = save(&path, &template, |b| {
        let r1 = b.board().component_by_designator("R1").unwrap().clone();
        b.flip_component(r1.id, r1.position.x);
        b.rotate_component(r1.id, r1.position, 90.0);
        snap_component_to_file_grid(b, r1.id);
        let id = own(b.board(), "R1", TextRole::Designator);
        let t = b.text_mut(id).unwrap();
        t.position = t.position + Point::new(mil(10.0), 0);
        (t.height, t.font) = (mil(35.0), arial());
    })
    .unwrap();
    let g = record(&bytes, "R1");
    assert_eq!(i32_at(&g, HEIGHT), 350_000);
    assert_eq!(font_of(&g).0, 1);
}

/// A copy of R1 named R9, 300 mil beside it.
fn add_copy(b: &mut BoardBuilder) {
    let of = b.board().component_by_designator("R1").unwrap().clone();
    let mut copy = of.clone();
    copy.designator = "R9".into();
    let mut parts = b.board().component_parts(of.id);
    for t in &mut parts.texts {
        if t.role == TextRole::Designator {
            t.text = "R9".into();
        }
    }
    let id = b.add_component_copy(&copy, &parts);
    b.translate(id, Point::new(mil(300.0), 0));
}

#[test]
fn a_copy_added_in_the_session_has_its_own_style() {
    let (path, template) = sample("copy");
    let bytes = save(&path, &template, |b| {
        add_copy(b);
        let id = own(b.board(), "R9", TextRole::Designator);
        let t = b.text_mut(id).unwrap();
        (t.height, t.stroke_width, t.font) = (mil(25.0), mil(3.0), arial());
    })
    .unwrap();
    let g = record(&bytes, "R9");
    assert_eq!(
        (i32_at(&g, HEIGHT), i32_at(&g, STROKE_WIDTH)),
        (250_000, 30_000)
    );
    assert_eq!(font_of(&g).3, "Arial Černý");
    assert_eq!(record(&template, "R1"), record(&bytes, "R1"));
}

/// The sample with a free string "FREE".
fn with_free_string(path: &std::path::Path, template: &[u8]) -> Vec<u8> {
    save(path, template, |b| {
        let at = Point::new(mil(400.0), mil(300.0));
        b.add_text(Layer::Overlay(Side::Top), at, mil(60.0), "FREE");
    })
    .unwrap()
}

#[test]
fn a_free_string_of_the_file_gets_another_font_and_height() {
    let (path, template) = sample("free");
    let template = with_free_string(&path, &template);
    let bytes = save(&path, &template, |b| {
        let free = |t: &&Text| t.text == "FREE";
        let id = b.board().texts().iter().find(free).unwrap().id;
        let t = b.text_mut(id).unwrap();
        (t.height, t.font) = (mil(80.0), arial());
        t.position = t.position + Point::new(mil(5.0), 0);
    })
    .unwrap();
    let g = record(&bytes, "FREE");
    assert_eq!(i32_at(&g, HEIGHT), 800_000);
    assert_eq!(i32_at(&g, 13), 4_050_000);
    assert_eq!(font_of(&g), (1, 1, 0, "Arial Černý".into()));
}

/// The file `bytes` with `edit` applied to the geometry block of text `text`.
fn patched(path: &std::path::Path, bytes: &[u8], text: &str, edit: impl Fn(&mut [u8])) -> Vec<u8> {
    let mut data = stream(bytes, "/Texts6/Data");
    let mut at = 0;
    for (g, t) in records(bytes) {
        if t == text {
            edit(&mut data[at + 5..at + 5 + g.len()]);
        }
        at += 5 + g.len();
        at += 4 + i32_at(&data, at) as usize;
    }
    std::fs::write(path, bytes).unwrap();
    let mut file = cfb::open_rw(path).unwrap();
    let mut s = file.create_stream("/Texts6/Data").unwrap();
    std::io::Write::write_all(&mut s, &data).unwrap();
    drop(s);
    file.flush().unwrap();
    drop(file);
    std::fs::read(path).unwrap()
}

#[test]
fn a_centred_designator_with_a_new_height_stands_at_its_position() {
    let (path, template) = sample("centred");
    let template = patched(&path, &template, "R1", |g| {
        (g[132], g[240]) = (5, 1);
        let x = i32_at(g, 13) + 300_000;
        g[244..248].copy_from_slice(&x.to_le_bytes());
    });
    let old = record(&template, "R1");
    let bytes = save(&path, &template, |b| {
        let id = own(b.board(), "R1", TextRole::Designator);
        b.text_mut(id).unwrap().height = mil(45.0);
    })
    .unwrap();
    let g = record(&bytes, "R1");
    assert_eq!((g[132], g[240]), (3, 0), "left bottom");
    assert_eq!(g[13..21], old[13..21], "the same place");
    assert_eq!(g[244..252], old[13..21]);
    let said = ALIGNED_ANEW.take();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("1 text "), "{said:?}");
}

#[test]
fn a_centred_designator_with_a_new_font_and_its_copy_are_reported() {
    let (path, template) = sample("centred-font");
    let template = patched(&path, &template, "R1", |g| {
        (g[132], g[240]) = (5, 1);
        g.copy_within(13..21, 244);
    });
    let bytes = save(&path, &template, |b| {
        let id = own(b.board(), "R1", TextRole::Designator);
        add_copy(b);
        b.text_mut(id).unwrap().font = arial();
        let copy = own(b.board(), "R9", TextRole::Designator);
        b.text_mut(copy).unwrap().height = mil(45.0);
    })
    .unwrap();
    for name in ["R1", "R9"] {
        let g = record(&bytes, name);
        assert_eq!((g[132], g[240]), (3, 0), "{name}");
        assert_eq!(g[244..252], g[13..21], "{name}");
    }
    let said = ALIGNED_ANEW.take();
    assert!(
        said.len() == 1 && said[0].starts_with("2 texts "),
        "{said:?}"
    );
    // a string aligned left bottom already is no news
    save(&path, &bytes, |b| {
        let id = own(b.board(), "R1", TextRole::Designator);
        b.text_mut(id).unwrap().height = mil(50.0);
    })
    .unwrap();
    assert!(ALIGNED_ANEW.take().is_empty());
}

#[test]
fn a_font_name_the_record_cannot_hold_is_refused_and_the_file_stays() {
    let (path, template) = sample("long");
    for name in ["", "a\0b", "abcdefghijklmnopqrstuvwxyz123456"] {
        let refused = save(&path, &template, |b| {
            let id = own(b.board(), "R1", TextRole::Designator);
            b.text_mut(id).unwrap().font = Font::TrueType {
                name: name.into(),
                bold: false,
                italic: false,
            };
        });
        let why = refused.unwrap_err();
        assert!(why.contains("font name"), "{why}");
        assert_eq!(std::fs::read(&path).unwrap(), template);
    }
}
