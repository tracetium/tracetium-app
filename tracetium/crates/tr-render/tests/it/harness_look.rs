//! QUEUE Q-230: the harness objects of a SchDoc (second record list, stream `Additional`) are read, drawn with the
//! measured looks (`tr_render::harness`) and kept unchanged by a save. The records below copy the keys of the
//! reference's own scratch sheet (reports/refeda-session Kind 4); synthetic file, no private data.
use egui::{Context, LayerId, Pos2, Rect, Shape};
use std::io::Read;
use tr_io_refeda::records::{write_compound_like, write_text_record};
use tr_model::sch::{Props, SchId, SchKind, Sheet};
use tr_model::units::{mil, Point, Rect as WRect};
use tr_render::sheet::{has_unsupported, inventory_headless, sheet_shapes, PaintStats};
use tr_render::view::View;

fn rec(s: &str) -> Vec<u8> {
    let mut p = Props::default();
    for kv in s.split('|').filter(|x| !x.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap();
        p.set(k, v);
    }
    write_text_record(&p)
}

const HEADER: &str =
    "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=8";
const RECORDS: [&str; 7] = [
    // 0: connector C0 at (1000, 6000) mil, 800 × 1000, side 1, primary 100 mil
    "|RECORD=215|IndexInSheet=27|OwnerPartId=-1|Location.X=100|Location.Y=600|XSize=80|YSize=100|LineWidth=1|Color=13213327|AreaColor=16511725|PrimaryConnectionPosition=10|HarnessConnectorSide=1|UniqueID=NADOBISE",
    // 1: its entry D0 (OwnerIndex 0 = omitted), 200 mil down
    "|RECORD=216|OwnerIndexAdditionalList=T|OwnerPartId=-1|DistanceFromTop=2|Color=7354880|AreaColor=8454143|TextColor=7354880|TextFontID=1|TextStyle=Full|Name=D0|UniqueID=KVCELVSM",
    // 2: its type label
    "|RECORD=217|OwnerIndexAdditionalList=T|IndexInSheet=-1|OwnerPartId=-1|Color=8388608|FontID=1|Text=*|NotAutoPosition=T|UniqueID=MQYSFBNH",
    // 3: free signal harness, LineWidth 1
    "|RECORD=218|IndexInSheet=28|OwnerPartId=-1|LineWidth=1|Color=15187117|LocationCount=2|X1=100|Y1=240|X2=300|Y2=240|UniqueID=VYUTMDHE",
    // 4: second connector, side 2
    "|RECORD=215|IndexInSheet=29|OwnerPartId=-1|Location.X=270|Location.Y=700|XSize=80|YSize=100|LineWidth=1|Color=13213327|AreaColor=16511725|PrimaryConnectionPosition=10|HarnessConnectorSide=2|UniqueID=DEUDEUNB",
    // 5: its entry (OwnerIndex 4)
    "|RECORD=216|OwnerIndex=4|OwnerIndexAdditionalList=T|OwnerPartId=-1|DistanceFromTop=4|Color=7354880|AreaColor=8454143|TextColor=7354880|TextFontID=1|TextStyle=Full|Name=C1E2|UniqueID=HQTCNYRI",
    // 6: bent harness (4 points)
    "|RECORD=218|IndexInSheet=40|OwnerPartId=-1|LineWidth=1|Color=15187117|LocationCount=4|X1=230|Y1=430|X2=400|Y2=430|X3=400|Y3=350|X4=600|Y4=350|UniqueID=DLVKGCWZ",
];

fn additional_stream(extra: &[&str]) -> Vec<u8> {
    let mut out = rec(HEADER);
    for r in RECORDS.iter().chain(extra) {
        out.extend(rec(r));
    }
    out
}

fn file_header_with_port() -> Vec<u8> {
    let blank = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
    let mut sheet = tr_io_refeda::schdoc::read_schdoc_bytes("H.SchDoc", &blank).unwrap();
    // the harness-type port PH_BUS of the measured sheet
    let mut port = tr_io_refeda::schdoc::new::port(Point::new(mil(6000.0), mil(3500.0)), "PH_BUS");
    port.props.set("HarnessType", "BUS_T");
    port.props.set("Width", "100");
    port.radius = mil(1000.0);
    port.id = SchId(sheet.objects.len() as u32);
    port.raw = None;
    sheet.objects.push(port);
    tr_io_refeda::schdoc::write_file_header(&sheet)
}

fn write_file(dir: &std::path::Path, extra: &[&str]) -> std::path::PathBuf {
    let path = dir.join("H.SchDoc");
    write_compound_like(
        &path,
        None,
        &[
            ("/FileHeader".into(), file_header_with_port()),
            ("/Additional".into(), additional_stream(extra)),
        ],
    )
    .unwrap();
    path
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tr-harness-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn painted(s: &Sheet) -> (Vec<Shape>, PaintStats) {
    let ctx = Context::default();
    let mut out = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let mut v = View::new(Rect::from_min_size(Pos2::ZERO, egui::vec2(1150.0, 760.0)));
        v.fit(
            WRect::new(Point::ORIGIN, Point::new(s.width, s.height)),
            0.0,
        );
        out = Some(sheet_shapes(&painter, &v, s));
    });
    full.textures_delta.clear();
    out.unwrap()
}

fn stream(path: &std::path::Path, name: &str) -> Vec<u8> {
    let mut c = cfb::open(path).unwrap();
    let mut s = c.open_stream(name).unwrap();
    let mut v = Vec::new();
    s.read_to_end(&mut v).unwrap();
    v
}

#[test]
fn harness_records_are_read_from_the_second_list() {
    let d = tmp("read");
    let s = tr_io_refeda::schdoc::read_schdoc(&write_file(&d, &[])).unwrap();
    let kinds: Vec<u32> = s.additional.iter().map(|o| o.kind.record()).collect();
    assert_eq!(kinds, vec![215, 216, 217, 218, 215, 216, 218]);
    // OwnerIndex omitted = 0; otherwise the index in this list
    assert_eq!(s.additional[1].owner, Some(SchId(0)));
    assert_eq!(s.additional[2].owner, Some(SchId(0)));
    assert_eq!(s.additional[5].owner, Some(SchId(4)));
    assert_eq!(s.additional[6].points.len(), 4);
    assert_eq!(
        s.additional[0].location,
        Point::new(mil(1000.0), mil(6000.0))
    );
    // the sheet's own objects are untouched by the second list
    assert!(s.objects.iter().all(|o| o.kind != SchKind::Other(215)));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn harness_objects_are_drawn_never_silently_dropped() {
    let d = tmp("draw");
    let s = tr_io_refeda::schdoc::read_schdoc(&write_file(&d, &[])).unwrap();
    let (shapes, stats) = painted(&s);
    assert_eq!(stats.harness_connectors, 2, "{stats:?}");
    assert_eq!(stats.harness_connector_entries, 2, "{stats:?}");
    assert_eq!(stats.harness_types, 1, "{stats:?}");
    assert_eq!(stats.signal_harnesses, 2, "{stats:?}");
    assert_eq!(stats.harness_ports, 1, "{stats:?}");
    assert_eq!(stats.unsupported, 0, "{stats:?}");
    // the harness outer stroke colour #CBDAFF and the connector fill #EDF2FB are on the canvas
    let colours: Vec<egui::Color32> = shapes
        .iter()
        .filter_map(|x| match x {
            Shape::Path(p) => Some(match &p.stroke.color {
                egui::epaint::ColorMode::Solid(c) if p.fill == egui::Color32::TRANSPARENT => *c,
                _ => p.fill,
            }),
            _ => None,
        })
        .collect();
    assert!(colours.contains(&egui::Color32::from_rgb(0xCB, 0xDA, 0xFF)));
    assert!(colours.contains(&egui::Color32::from_rgb(0xED, 0xF2, 0xFB)));
    assert!(colours.contains(&egui::Color32::from_rgb(0xD5, 0xE4, 0xFF)));
    // inventory: every harness record drawn, nothing a placeholder, no Messages warning
    let (inv, _) = inventory_headless(&s, None);
    for r in [215u32, 216, 217, 218] {
        let row = inv.rows.iter().find(|x| x.record == r).expect("row");
        assert!(
            row.drawn > 0 && row.placeholder == 0 && row.silent == 0,
            "{r}: {row:?}"
        );
    }
    assert!(!has_unsupported(&s));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn an_unknown_record_of_the_second_list_is_a_visible_placeholder() {
    let d = tmp("unknown");
    let s = tr_io_refeda::schdoc::read_schdoc(&write_file(
        &d,
        &["|RECORD=219|OwnerPartId=-1|Location.X=500|Location.Y=500|UniqueID=ZZZZZZZZ"],
    ))
    .unwrap();
    let (_, stats) = painted(&s);
    assert_eq!(stats.unsupported, 1, "{stats:?}");
    assert!(has_unsupported(&s));
    let (inv, _) = inventory_headless(&s, None);
    let row = inv.rows.iter().find(|x| x.record == 219).expect("row");
    assert_eq!(row.placeholder, 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_save_keeps_the_harness_records_byte_for_byte() {
    let d = tmp("save");
    let src = write_file(&d, &[]);
    let template = std::fs::read(&src).unwrap();
    let mut s = tr_io_refeda::schdoc::read_schdoc(&src).unwrap();
    // an ordinary edit of the sheet's own objects, then save over the file (the app's save path)
    if let Some(o) = s.objects.iter_mut().find(|o| o.kind == SchKind::Port) {
        o.location = o.location + Point::new(mil(100.0), 0);
        o.touch();
    }
    tr_io_refeda::schdoc::write_schdoc(&s, Some(&template), &src).unwrap();
    assert_eq!(stream(&src, "/Additional"), additional_stream(&[]));
    let again = tr_io_refeda::schdoc::read_schdoc(&src).unwrap();
    assert_eq!(again.additional.len(), 7);
    assert_eq!(
        again
            .objects
            .iter()
            .find(|o| o.kind == SchKind::Port)
            .unwrap()
            .location,
        Point::new(mil(6100.0), mil(3500.0))
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The sample's Harness/Harness.SchDoc (the installed ui-script `harnesslook` opens it) holds the same second list,
/// draws every harness kind without a placeholder, and its Smart PDF page writes the measured harness colours the
/// install tests look for.
#[test]
fn the_sample_harness_sheet_is_drawn_and_its_pdf_has_the_harness_colours() {
    let d = tmp("sample");
    let prj = tr_io_refeda::sample::write_harness_project(&d).unwrap();
    let path = prj.with_file_name("Harness.SchDoc");
    assert_eq!(
        stream(&path, "/Additional"),
        tr_io_refeda::sample::harness_additional_bytes()
    );
    assert_eq!(
        tr_io_refeda::sample::harness_additional_bytes(),
        additional_stream(&[])
    );
    let s = tr_io_refeda::schdoc::read_schdoc(&path).unwrap();
    let (_, stats) = painted(&s);
    assert_eq!(
        [
            stats.harness_connectors,
            stats.harness_connector_entries,
            stats.harness_types,
            stats.signal_harnesses,
            stats.harness_ports,
            stats.unsupported,
        ],
        [2, 2, 1, 2, 1, 0],
        "{stats:?}"
    );
    let ctx = Context::default();
    let mut page = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        page = Some(tr_render::sheet_pdf::sheet_page(&painter, &s));
    });
    full.textures_delta.clear();
    let page = page.unwrap();
    for want in [
        "0.796 0.855 1 RG",
        "0.929 0.949 0.984 rg",
        "0.835 0.894 1 rg",
    ] {
        assert!(
            page.content.lines().any(|l| l == want),
            "{want} missing in the PDF page"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}
