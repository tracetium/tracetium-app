//! A board whose texts an earlier version wrote without their place (bytes 232..240 and 244..252 of the text records
//! zero): the next save repairs them and the "Saved" line in Messages says so.
use std::io::{Read, Write};
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

/// Leave the texts of the board file as the earlier version did; returns how many there are.
fn without_places(path: &std::path::Path) -> usize {
    let mut file = cfb::open_rw(path).unwrap();
    let mut d = Vec::new();
    let mut stream = file.open_stream("/Texts6/Data").unwrap();
    stream.read_to_end(&mut d).unwrap();
    drop(stream);
    let int = |d: &[u8], o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
    let (mut at, mut n) = (0, 0);
    while at < d.len() {
        let g = at + 5;
        d[g + 232..g + 240].fill(0);
        d[g + 244..g + 252].fill(0);
        let string = g + int(&d, at + 1);
        at = string + 4 + int(&d, string);
        n += 1;
    }
    let mut stream = file.create_stream("/Texts6/Data").unwrap();
    stream.write_all(&d).unwrap();
    drop(stream);
    file.flush().unwrap();
    n
}

#[test]
fn saving_repairs_the_texts_of_an_earlier_version_and_says_so_once() {
    let dir = std::env::temp_dir().join(format!("tr-ui-text-repair-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let n = without_places(&dir.join(DOC));
    assert!(n > 1);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut saved = || {
        let p = app.project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        let r1 = ed.board.component_by_designator("R1").unwrap().id;
        ed.edit_with("Move", |b| b.translate(r1, Point::new(mil(10.0), 0)));
        app.save_all();
        app.messages.last().unwrap().clone()
    };
    let said = saved();
    assert!(said.starts_with("Saved "), "{said}");
    let repaired = format!("{n} texts written by an earlier version of Tracetium");
    assert!(said.contains(&repaired), "{said}");
    let said = saved();
    assert!(
        said.starts_with("Saved ") && !said.contains("earlier version"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
