//! Bookmarks, read back from the bytes of the file through its cross-reference table and the links between the
//! outline objects, the way a viewer walks them.

use std::collections::BTreeMap;
use tr_out::pdf::{write_pdf, write_pdf_bookmarks, Page, PdfImage};
use tr_out::pdf_outline::Bookmark;

fn pages(n: usize) -> Vec<Page> {
    (0..n)
        .map(|i| Page {
            w_mm: 210.0,
            h_mm: 297.0,
            content: format!("% page {i}\n"),
        })
        .collect()
}

fn mark(title: &str, page: usize, open: bool, children: Vec<Bookmark>) -> Bookmark {
    Bookmark {
        open,
        children,
        ..Bookmark::page(title, page)
    }
}

/// The objects of a file by number, found through the cross-reference table.
struct File(BTreeMap<usize, String>);

impl File {
    fn read(pdf: &[u8]) -> File {
        let text: String = pdf
            .iter()
            .map(|&b| if b.is_ascii() { b as char } else { '?' })
            .collect();
        let at: usize = text
            .rsplit("startxref\n")
            .next()
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let mut rows = text[at..].lines();
        assert_eq!(rows.next(), Some("xref"));
        let count: usize = rows.next().unwrap()[2..].parse().unwrap();
        let rows: Vec<&str> = rows.skip(1).take(count - 1).collect();
        assert!(text.contains(&format!("/Size {count} ")));
        let objects = rows.iter().enumerate().map(|(i, row)| {
            let from: usize = row[..10].parse().unwrap();
            let body = text[from..].strip_prefix(&format!("{} 0 obj\n", i + 1));
            let body = body.unwrap_or_else(|| panic!("object {} is not at {from}", i + 1));
            (i + 1, body[..body.find("\nendobj").unwrap()].to_string())
        });
        File(objects.collect())
    }

    /// The number after `/key ` in object `obj` (of a reference: the object number).
    fn number(&self, obj: usize, key: &str) -> Option<i64> {
        let body = &self.0[&obj];
        let rest = &body[body.find(&format!("/{key} "))? + key.len() + 2..];
        let end = rest.find([' ', ']']).unwrap_or(rest.len());
        Some(rest[..end].parse().unwrap())
    }

    fn link(&self, obj: usize, key: &str) -> Option<usize> {
        self.number(obj, key).map(|n| n as usize)
    }

    /// Bookmark `obj` and everything below it, one line each: level, title, page and place, /Count.
    fn walk(&self, parent: usize, level: usize, out: &mut Vec<String>) {
        let (first, last) = (self.link(parent, "First"), self.link(parent, "Last"));
        let (mut next, mut prev) = (first, None);
        while let Some(obj) = next {
            assert_eq!(self.link(obj, "Parent"), Some(parent));
            assert_eq!(self.link(obj, "Prev"), prev);
            let body = &self.0[&obj];
            let title = &body[body.find("/Title ").unwrap() + 7..body.find(" /Parent").unwrap()];
            let dest = body.find("/Dest [").map_or("-".to_string(), |i| {
                let dest = &body[i + 7..i + body[i..].find(']').unwrap()];
                let (page, how) = dest.split_once(" 0 R ").unwrap();
                let page: usize = page.parse().unwrap();
                assert!(self.0[&page].starts_with("<< /Type /Page "));
                format!("{}{how}", (page - 5) / 2)
            });
            let count = self.number(obj, "Count").unwrap_or(0);
            out.push(format!("{level} {title} {dest} {count}"));
            self.walk(obj, level + 1, out);
            prev = Some(obj);
            next = self.link(obj, "Next");
        }
        assert_eq!(last, prev);
    }

    fn outline(&self) -> (i64, Vec<String>) {
        let root = self.link(1, "Outlines").unwrap();
        assert!(self.0[&1].contains("/PageMode /UseOutlines"));
        let mut out = Vec::new();
        self.walk(root, 0, &mut out);
        (self.number(root, "Count").unwrap(), out)
    }
}

#[test]
fn the_tree_is_read_back_with_its_order_counts_and_targets() {
    let tree = [
        mark(
            "TOP.SchDoc",
            0,
            true,
            vec![
                mark(
                    "A (1)",
                    1,
                    false,
                    vec![Bookmark::page("x\\y", 1), Bookmark::page("z", 2)],
                ),
                Bookmark {
                    at: Some((25.4, 254.0)),
                    ..Bookmark::page("R1", 2)
                },
            ],
        ),
        mark(
            "Měď Ω\nš",
            9,
            false,
            vec![mark("in", 2, true, vec![Bookmark::page("deep", 0)])],
        ),
        Bookmark::page("𝄞", 2),
    ];
    let image = PdfImage::from_rgba(1, 1, &[1, 2, 3, 255]).unwrap();
    let pdf = write_pdf_bookmarks(&pages(3), "t", &[], &[image], &tree);
    let (shown, lines) = File::read(&pdf).outline();
    // three at the top and the two of the open TOP.SchDoc
    assert_eq!(shown, 5);
    let hex = |s: &str| -> String {
        let units = s.encode_utf16().map(|u| format!("{u:04X}"));
        format!("<FEFF{}>", units.collect::<String>())
    };
    assert_eq!(
        lines,
        [
            "0 (TOP.SchDoc) 0/Fit 2".to_string(),
            "1 (A \\(1\\)) 1/Fit -2".into(),
            "2 (x\\\\y) 1/Fit 0".into(),
            "2 (z) 2/Fit 0".into(),
            "1 (R1) 2/XYZ 72 720 null 0".into(),
            // page 9 is not there: no target; the line break is a space
            format!("0 {} - -2", hex("Měď Ω š")),
            "1 (in) 2/Fit 1".into(),
            "2 (deep) 0/Fit 0".into(),
            format!("0 {} 2/Fit 0", hex("𝄞")),
        ]
    );
}

#[test]
fn without_bookmarks_the_file_is_the_same() {
    let pdf = write_pdf(&pages(2), "t");
    assert_eq!(write_pdf_bookmarks(&pages(2), "t", &[], &[], &[]), pdf);
    let text = String::from_utf8_lossy(&pdf);
    assert!(!text.contains("/Outlines") && !text.contains("/PageMode"));
    // and the bookmarks change nothing before them but the catalog
    let marked = write_pdf_bookmarks(&pages(2), "t", &[], &[], &[Bookmark::page("a", 0)]);
    let (plain, marked) = (File::read(&pdf).0, File::read(&marked).0);
    assert_eq!(plain[&1], "<< /Type /Catalog /Pages 2 0 R >>");
    assert_eq!(marked.len(), plain.len() + 2);
    for (n, body) in plain.iter().filter(|(n, _)| **n != 1) {
        assert_eq!(&marked[n], body);
    }
}

#[test]
fn a_board_has_a_bookmark_for_every_page() {
    let board = tr_out::synth::synth_board(3, 4, 300);
    let pdf = tr_out::pdf::documentation_pdf(&board);
    let (shown, lines) = File::read(&pdf).outline();
    let titles: Vec<&str> = lines
        .iter()
        .map(|l| &l[l.find('(').unwrap() + 1..l.find(')').unwrap()])
        .collect();
    assert_eq!(titles.len(), tr_out::pdf::layer_pages(&board).len() + 2);
    assert_eq!(shown as usize, titles.len());
    for (i, l) in lines.iter().enumerate() {
        assert!(l.ends_with(&format!(" {i}/Fit 0")), "{l}");
    }
    assert_eq!(
        titles[0],
        board.stackup().layer_name(tr_model::Layer::Copper(0))
    );
    let tail = [
        "Board Outline",
        "Drill Drawing",
        "Drill Guide",
        "Assembly Top",
        "Assembly Bottom",
    ];
    assert_eq!(titles[titles.len() - 5..], tail);

    // the variant's file goes on with the fabrication page and the bill of materials
    let pdf = tr_out::pdf::documentation_pdf_variant(&board, &Default::default());
    let file = File::read(&pdf);
    let lines = file.outline().1;
    assert_eq!(lines.len(), titles.len() + 2);
    let target = |title: &str| {
        let line = lines.iter().find(|l| l.contains(title)).unwrap();
        let page = line.split(") ").nth(1).unwrap().split('/').next().unwrap();
        file.0[&(6 + 2 * page.parse::<usize>().unwrap())].to_lowercase()
    };
    assert!(target("(Fabrication)").contains("fabrication"));
    assert!(target("(Bill of Materials)").contains("bill of materials"));
}

#[test]
fn many_and_deep_bookmarks_are_all_there() {
    let wide: Vec<Bookmark> = (0..200)
        .map(|i| {
            let below = (0..99).map(|k| Bookmark::page(format!("C{i}.{k}"), 0));
            mark(&format!("S{i}"), 0, i % 2 == 0, below.collect())
        })
        .collect();
    let pdf = write_pdf_bookmarks(&pages(1), "t", &[], &[], &wide);
    let (shown, lines) = File::read(&pdf).outline();
    assert_eq!((shown, lines.len()), (200 + 100 * 99, 20_000));

    let mut deep = Bookmark::page("end", 0);
    for _ in 0..500 {
        deep = mark("down", 0, true, vec![deep]);
    }
    let pdf = write_pdf_bookmarks(&pages(1), "t", &[], &[], &[deep]);
    assert_eq!(File::read(&pdf).outline().0, 501);
}

#[test]
fn out_of_range_extreme_page_indices_emit_targetless_headings() {
    let pdf = write_pdf_bookmarks(
        &pages(1),
        "t",
        &[],
        &[],
        &[
            Bookmark::page("max", usize::MAX),
            Bookmark::page("half", usize::MAX / 2),
            Bookmark::page("valid", 0),
        ],
    );
    assert_eq!(
        File::read(&pdf).outline(),
        (
            3,
            vec![
                "0 (max) - 0".into(),
                "0 (half) - 0".into(),
                "0 (valid) 0/Fit 0".into(),
            ],
        )
    );
}
