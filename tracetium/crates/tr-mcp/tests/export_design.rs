//! QUEUE Q-225 phase 1: `tracetium --export-design` – the headless export writes the design facts of the synthetic
//! sample project (parts + parameters + not-fitted variants, every pin with its net, nets) as JSON + Markdown,
//! the same nets the MCP tool `list_nets` answers, deterministically. Phase 2: sheets with title-block facts, texts
//! (special strings and object mentions resolved as the app shows them) and No-ERC markers with their pin / wire / net.
//! Phase 3: PNG tiles of every sheet from the sheet painter (no GPU), and the MCP tool `export_design` answering the
//! same data.

use serde_json::{json, Value};
use std::path::PathBuf;
use tr_mcp::export::{design_json, design_md, export_design, MCP_NO_TILES, NOT_EXPORTED_YET};
use tr_ui::TracetiumApp;

fn sample(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-export-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

#[test]
fn export_writes_parts_pins_variants_and_nets_of_the_sample() {
    let prj = sample("files");
    let out = prj.parent().unwrap().join("export");
    let s = export_design(prj.to_str().unwrap(), &out).unwrap();
    assert_eq!(s.project, "Demo");
    assert!(s.load_errors.is_empty(), "{:?}", s.load_errors);
    let d: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("design.json")).unwrap()).unwrap();
    assert_eq!(d["format"], "tracetium-design-export");
    assert_eq!(d["format_version"], 1);
    assert_eq!(s.parts, d["parts"].as_array().unwrap().len());
    assert_eq!(s.nets, d["nets"].as_array().unwrap().len());

    // R1 on the child sheet: comment, footprint R0603 from its model, both pins passive, pin 1 on GND (power port)
    let r1 = d["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["designator"] == "R1")
        .expect("R1 exported");
    assert_eq!(r1["document"], "Child.SchDoc");
    assert_eq!(r1["footprint"], "R0603");
    assert_eq!(r1["kind"], "Standard");
    let pins = r1["pins"].as_array().unwrap();
    assert_eq!(pins.len(), 2);
    assert_eq!(pins[0]["pin"], "1");
    assert_eq!(pins[0]["electrical"], "passive");
    assert_eq!(pins[0]["net"], "GND");
    assert_eq!(pins[1]["pin"], "2");
    // the parameters as stored on the sheet, the comment among them
    assert!(r1["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "Comment"));
    // the sample's variants: "Without R1" does not fit R1, "R1 22k" changes its comment
    assert_eq!(r1["not_fitted_in"], json!(["Without R1"]));
    let vars = d["variants"].as_array().unwrap();
    assert_eq!(vars.len(), 2);
    assert_eq!(vars[0]["name"], "Without R1");
    assert_eq!(vars[0]["not_fitted"], json!(["R1"]));
    assert_eq!(vars[1]["alternate"]["R1"], "22k");
    assert_eq!(vars[1]["parameters"]["R1"]["Comment"], "22k");

    // nets: GND holds R1-1 and is named by its power port
    let gnd = d["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "GND")
        .expect("GND exported");
    assert_eq!(gnd["named"], true);
    assert!(gnd["pins"].as_array().unwrap().iter().any(|p| p == "R1-1"));
    assert!(gnd["identifiers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["kind"] == "Power Port" && i["text"] == "GND"));

    // what is not covered yet is said, not left out silently; no absolute path of the PC in the data
    assert_eq!(d["not_exported_yet"], json!(NOT_EXPORTED_YET));
    let text = std::fs::read_to_string(out.join("design.json")).unwrap();
    let folder = prj.parent().unwrap().display().to_string();
    assert!(
        !text.contains(&folder),
        "absolute project folder in the export"
    );

    // the Markdown carries the same facts
    let md = std::fs::read_to_string(out.join("design.md")).unwrap();
    assert!(md.starts_with("# Design export: Demo\n"));
    assert!(md.contains("| R1 |"), "{md}");
    assert!(md.contains("| Without R1 | R1 |"), "{md}");
    assert!(md.contains("- GND: "), "{md}");
    assert!(md.contains("Not exported yet: nothing."), "{md}");

    // only the two export files and the tile folder were written, the project folder is unchanged
    let mut names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["design.json", "design.md", "sheets"]);
}

#[test]
fn export_nets_are_the_nets_the_mcp_tool_answers() {
    let prj = sample("mcp");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let d = design_json(&mut app).unwrap();
    let tool = tr_mcp::session::call(&mut app, "list_nets", &json!({"limit": 1000}))
        .unwrap()
        .data;
    assert_eq!(d["nets"].as_array().unwrap().len(), tool["total"]);
    for (e, t) in d["nets"]
        .as_array()
        .unwrap()
        .iter()
        .zip(tool["nets"].as_array().unwrap())
    {
        assert_eq!(e["name"], t["name"]);
        assert_eq!(e["named"], t["named"]);
        assert_eq!(e["pins"], t["pins"]);
    }
    // every pin a net lists is a pin of an exported part with that net, and the other way round
    let mut from_parts: Vec<String> = Vec::new();
    for p in d["parts"].as_array().unwrap() {
        for pin in p["pins"].as_array().unwrap() {
            if let Some(n) = pin["net"].as_str() {
                from_parts.push(format!(
                    "{n}:{}-{}",
                    p["designator"].as_str().unwrap(),
                    pin["pin"].as_str().unwrap()
                ));
            }
        }
    }
    let mut from_nets: Vec<String> = Vec::new();
    for n in d["nets"].as_array().unwrap() {
        for pin in n["pins"].as_array().unwrap() {
            from_nets.push(format!(
                "{}:{}",
                n["name"].as_str().unwrap(),
                pin.as_str().unwrap()
            ));
        }
    }
    from_parts.sort();
    from_nets.sort();
    assert_eq!(from_parts, from_nets);
    assert_eq!(
        d["pins_total"].as_u64().unwrap() as usize,
        d["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["pins"].as_array().unwrap().len())
            .sum::<usize>()
    );
}

#[test]
fn export_is_deterministic_and_a_missing_project_is_an_error() {
    let prj = sample("det");
    let mut a = TracetiumApp::new();
    a.open_project(&prj).unwrap();
    let mut b = TracetiumApp::new();
    b.open_project(&prj).unwrap();
    let (da, db) = (design_json(&mut a).unwrap(), design_json(&mut b).unwrap());
    assert_eq!(da, db);
    assert_eq!(design_md(&da), design_md(&db));
    // a Markdown cell never breaks its table row
    let mut d = da.clone();
    d["parts"][0]["comment"] = json!("a|b\nc");
    assert!(design_md(&d).contains("a\\|b c"));

    let out = prj.parent().unwrap().join("never");
    let missing = prj.parent().unwrap().join("NoSuch.PrjPcb");
    assert!(export_design(missing.to_str().unwrap(), &out).is_err());
    assert!(
        !out.exists(),
        "nothing written for a project that does not open"
    );
}

fn sheet<'a>(d: &'a Value, doc: &str) -> &'a Value {
    d["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["document"] == doc)
        .unwrap_or_else(|| panic!("{doc} exported"))
}

#[test]
fn export_sheets_carry_title_block_texts_and_no_erc_markers() {
    use tr_model::sch::{SchId, SchKind, SchObject};
    use tr_model::units::{mil, Point};
    let prj = sample("sheets");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let d = design_json(&mut app).unwrap();
    let docs: Vec<&str> = d["sheets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["document"].as_str().unwrap())
        .collect();
    assert_eq!(docs, ["Top.SchDoc", "Child.SchDoc"]);

    // Top: A4 with a border; the file stores no TitleBlockOn (null, never a guessed default) and no template
    let top = sheet(&d, "Top.SchDoc");
    assert_eq!(
        top["size"],
        json!({"style": "A4", "width_mil": 11500.0, "height_mil": 7600.0})
    );
    assert_eq!(top["border"], true);
    assert_eq!(top["title_block"]["standard_block"], Value::Null);
    assert_eq!(top["title_block"]["template"], Value::Null);
    assert_eq!(
        top["title_block"]["document_parameters"],
        json!([{"name": "Title", "text": "Tracetium sample"}, {"name": "PartA", "text": "TR"},
            {"name": "PartB", "text": "7"}])
    );
    // texts as stored and as shown: =Title → the parameter, an expression → its value, an expression naming an unknown
    // parameter → the visible marker (unresolved), a note's mentions → the net name / designator, ~1 → line breaks
    let texts = top["texts"].as_array().unwrap();
    let find = |stored: &str| {
        texts
            .iter()
            .find(|t| t["text"] == stored)
            .unwrap_or_else(|| panic!("text {stored} exported: {texts:?}"))
    };
    let title = find("=Title");
    assert_eq!(title["kind"], "text");
    assert_eq!(title["shown"], "Tracetium sample");
    assert_eq!(title["at_mil"], json!([8200.0, 800.0]));
    assert_eq!(find("=PartA+'-'+PartB")["shown"], "TR-7");
    let bad = find("=PartA+'-'+NoSuchParameter");
    assert_eq!(bad["unresolved"], true);
    assert_eq!(bad["shown"], "[?] =PartA+'-'+NoSuchParameter");
    let note = texts
        .iter()
        .find(|t| t["kind"] == "note")
        .expect("note exported");
    assert!(
        note["text"].as_str().unwrap().contains(
            "keep HIGH
row 2
row 3"
        ),
        "{note}"
    );
    assert!(
        note["shown"].as_str().unwrap().starts_with(
            "SIG via R1 keep HIGH
row 2"
        ),
        "{note}"
    );
    assert!(note.get("dead_mentions").is_none(), "{note}");
    assert_eq!(top["no_erc"], json!([]));

    // Child: the free No-ERC marker of the sample sits on nothing; the directive's parameter is no document parameter
    let child = sheet(&d, "Child.SchDoc");
    assert_eq!(child["title_block"]["document_parameters"], json!([]));
    assert_eq!(
        child["no_erc"],
        json!([{"at_mil": [7000.0, 2500.0], "on": null, "net": null}])
    );
    assert_eq!(
        child["texts"],
        json!([{"kind": "note", "text": "Note", "at_mil": [6000.0, 3000.0]}])
    );

    // markers on R1 pin 2's end and on the middle of the named SIG wire of the top sheet: the pin / wire and its net
    let r1_pin2_net = d["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["designator"] == "R1")
        .unwrap()["pins"][1]["net"]
        .clone();
    let p = app.project.as_mut().unwrap();
    for (doc, x, y) in [
        ("Child.SchDoc", 3000.0, 2600.0),
        ("Top.SchDoc", 3500.0, 4500.0),
    ] {
        let Some(Ok(e)) = p.sheets.get_mut(doc) else {
            panic!("{doc} loaded");
        };
        let mut o = SchObject::new(SchId(e.sheet.objects.len() as u32), SchKind::NoErc);
        o.location = Point::new(mil(x), mil(y));
        e.sheet.objects.push(o);
    }
    let d = design_json(&mut app).unwrap();
    assert_eq!(
        sheet(&d, "Child.SchDoc")["no_erc"][1],
        json!({"at_mil": [3000.0, 2600.0], "on": "R1-2", "net": r1_pin2_net})
    );
    assert_eq!(
        sheet(&d, "Top.SchDoc")["no_erc"],
        json!([{"at_mil": [3500.0, 4500.0], "on": "wire", "net": "SIG"}])
    );

    // the Markdown carries the same facts
    let md = design_md(&d);
    assert!(md.contains("### Top.SchDoc – A4 (11500.0 × 7600.0 mil), border on, standard title block not stored"), "{md}");
    assert!(
        md.contains("Document parameters: Title = Tracetium sample; PartA = TR; PartB = 7"),
        "{md}"
    );
    assert!(
        md.contains("| text | Tracetium sample | =Title | 8200.0, 800.0 |"),
        "{md}"
    );
    assert!(md.contains("(unresolved)"), "{md}");
    assert!(
        md.contains("- No-ERC at 3000.0, 2600.0 mil on R1-2"),
        "{md}"
    );
    assert!(
        md.contains("- No-ERC at 7000.0, 2500.0 mil on nothing connected (net none)"),
        "{md}"
    );
}

/// The most frequent colour of a picture and the share of pixels of other colours.
fn paper_and_ink(img: &image::RgbImage) -> ([u8; 3], f64) {
    let mut n: std::collections::HashMap<[u8; 3], usize> = std::collections::HashMap::new();
    for p in img.pixels() {
        *n.entry(p.0).or_default() += 1;
    }
    let (paper, k) = n.iter().max_by_key(|(c, k)| (**k, **c)).unwrap();
    let total = (img.width() * img.height()) as f64;
    (*paper, 1.0 - *k as f64 / total)
}

#[test]
fn export_writes_png_tiles_of_every_sheet() {
    let prj = sample("tiles");
    let out = prj.parent().unwrap().join("export");
    let s = export_design(prj.to_str().unwrap(), &out).unwrap();
    let d: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("design.json")).unwrap()).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    // the compilation loads every sheet of the project
    design_json(&mut app).unwrap();
    let sheets = d["sheets"].as_array().unwrap();
    assert!(
        sheets.len() >= 2,
        "the sample has a parent and a child sheet"
    );
    let mut total = 0;
    for sh in sheets {
        let doc = sh["document"].as_str().unwrap();
        assert_eq!(sh["tile_dpi"], 150.0);
        let tiles = sh["tiles"]
            .as_array()
            .unwrap_or_else(|| panic!("{doc}: no tiles"));
        assert!(!tiles.is_empty(), "{doc}");
        total += tiles.len();
        // the grid covers the sheet exactly: 150 px per inch, rows and columns from the top left
        let (w_mil, h_mil) = (
            sh["size"]["width_mil"].as_f64().unwrap(),
            sh["size"]["height_mil"].as_f64().unwrap(),
        );
        let row1: Vec<&Value> = tiles.iter().filter(|t| t["row"] == 1).collect();
        let col1: Vec<&Value> = tiles.iter().filter(|t| t["col"] == 1).collect();
        let w_px: u64 = row1.iter().map(|t| t["width_px"].as_u64().unwrap()).sum();
        let h_px: u64 = col1.iter().map(|t| t["height_px"].as_u64().unwrap()).sum();
        assert_eq!(w_px, (w_mil * 0.15).ceil() as u64, "{doc}");
        assert_eq!(h_px, (h_mil * 0.15).ceil() as u64, "{doc}");
        assert_eq!(row1[0]["left_mil"], 0.0);
        assert_eq!(row1[0]["top_mil"].as_f64().unwrap(), h_mil);
        let last = tiles.last().unwrap();
        assert_eq!(last["right_mil"].as_f64().unwrap(), w_mil, "{doc}");
        assert_eq!(last["bottom_mil"], 0.0, "{doc}");
        let mut ink = 0.0f64;
        for t in tiles {
            let file = t["file"].as_str().unwrap();
            assert!(
                file.starts_with("sheets/") && file.ends_with(".png"),
                "{file}"
            );
            assert!(t["width_px"].as_u64().unwrap() <= 1024);
            let img = image::open(out.join(file)).unwrap().to_rgb8();
            assert_eq!(
                (u64::from(img.width()), u64::from(img.height())),
                (
                    t["width_px"].as_u64().unwrap(),
                    t["height_px"].as_u64().unwrap()
                ),
                "{file}"
            );
            let (paper, share) = paper_and_ink(&img);
            // the paper is the sheet's own area colour (outputs keep the file's colours)
            let sheet = &app.project.as_ref().unwrap().sheets[doc]
                .as_ref()
                .unwrap()
                .sheet;
            let want = tr_render::sheet::color(sheet.area_color);
            assert_eq!(paper, [want.r(), want.g(), want.b()], "{file}");
            ink = ink.max(share);
        }
        // something is drawn on the paper (parts, wires, border, texts)
        assert!(ink > 0.005, "{doc}: only {ink} of a tile is ink");
    }
    assert_eq!(s.tiles, total);
    let md = std::fs::read_to_string(out.join("design.md")).unwrap();
    assert!(md.contains("Tiles (150.0 dpi"), "{md}");
    assert!(md.contains("(sheets/01-"), "{md}");

    // the same project gives the same pixels
    let again = prj.parent().unwrap().join("export2");
    export_design(prj.to_str().unwrap(), &again).unwrap();
    for sh in sheets {
        for t in sh["tiles"].as_array().unwrap() {
            let f = t["file"].as_str().unwrap();
            assert!(
                std::fs::read(out.join(f)).unwrap() == std::fs::read(again.join(f)).unwrap(),
                "{f} differs between two exports"
            );
        }
    }
}

#[test]
fn the_mcp_tool_answers_the_export_data() {
    let prj = sample("tool");
    let mut app = TracetiumApp::new();
    let none = tr_mcp::session::call(&mut app, "export_design", &json!({}));
    assert!(none.is_err(), "no project open");
    app.open_project(&prj).unwrap();
    let mut want = design_json(&mut app).unwrap();
    let got = tr_mcp::session::call(&mut app, "export_design", &json!({}))
        .unwrap()
        .data;
    want["not_exported_yet"]
        .as_array_mut()
        .unwrap()
        .push(json!(MCP_NO_TILES));
    assert_eq!(got, want);
    assert!(got["sheets"][0].get("tiles").is_none());
}

/// Q-383: the texts no file stores are in the export as the window shows them, and two sheets of one name in two
/// folders have their own path.
#[test]
fn system_texts_are_exported_with_each_sheets_own_path() {
    let prj = sample("systexts");
    let dir = prj.parent().unwrap().to_path_buf();
    let record = "|RECORD=4|Location.X=100|Location.Y=500|Color=8388608|FontID=1|Text=";
    let records = [
        format!("{record}=DocumentFullPathAndName"),
        format!("{record}=ProjectName+' '+VariantName"),
    ];
    for folder in ["a", "b"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        tr_io_refeda::sample::write_schdoc_records(
            &dir.join(folder).join("Power.SchDoc"),
            &records.each_ref().map(String::as_str),
        )
        .unwrap();
    }
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=a\\Power.SchDoc\r\n\
         [Document2]\r\nDocumentPath=b\\Power.SchDoc\r\n",
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let d = design_json(&mut app).unwrap();
    for (i, folder) in ["a", "b"].into_iter().enumerate() {
        let texts = &d["sheets"][i]["texts"];
        assert_eq!(texts[0]["text"], "=DocumentFullPathAndName");
        let path = dir.join(folder).join("Power.SchDoc");
        assert_eq!(texts[0]["shown"], path.display().to_string());
        assert_eq!(texts[1]["shown"], "Demo.PrjPcb [No Variations]");
    }
}
