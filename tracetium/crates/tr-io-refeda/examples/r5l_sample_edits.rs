//! R5 oracle input (night RefEDA open): the synthetic sample libraries written by the CURRENT generator and edited by
//! the CURRENT writers with the same edits as the R20261031T0608 R5L set (expected_R5L.tsv):
//! - Sample_edited.PcbLib: R0603 pad 1 moved 1 mm +X and renamed A1; pad 99 added 2 mm above its old place;
//!   footprint ENGINE_NEW_FP added (empty).
//! - Sample_edited.SchLib: RES first pin moved 200 mil up; new pin 99 at (0,-300 mil) and a new line
//!   (-300,-500)-(300,-500) mil; component ENGINE_NEW added (empty).
//!
//! Also writes the unedited Sample.PcbLib / Sample.SchLib next to them (control).
//!
//! `cargo run -p tr-io-refeda --example r5l_sample_edits -- <out dir>`
use tr_io_refeda::schlib::LibEdit;
use tr_model::units::{mil, mm, Point};

/// PcbDoc / PcbLib resolution = 0.0001 mil = 254 internal units (the file cannot hold 1 mm exactly).
fn grid(v: i64) -> i64 {
    ((v as f64 / 254.0).round() as i64) * 254
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::path::PathBuf::from(std::env::args().nth(1).ok_or("usage: <out dir>")?);
    std::fs::create_dir_all(&out)?;

    // ---- PcbLib
    let base = out.join("Sample.PcbLib");
    tr_io_refeda::sample::write_sample_pcblib(&base)?;
    let lib = std::fs::read(&base)?;
    let fps = tr_io_refeda::pcblib::read_pcblib_bytes(&lib)?;
    let f = fps.iter().find(|f| f.name == "R0603").ok_or("no R0603")?;
    let first = {
        let mut v: Vec<_> = f.board.pads().iter().collect();
        v.sort_by_key(|p| tr_model::ObjectId::from(p.id).0);
        let p1 = v.iter().find(|p| p.name == "1").copied().unwrap_or(v[0]);
        p1.clone()
    };
    let mut b = tr_model::BoardBuilder::from_board(f.board.clone());
    b.add_pad_like(
        &first,
        Point::new(first.position.x, first.position.y + grid(mm(2.0))),
        "99",
    );
    b.translate(first.id, Point::new(grid(mm(1.0)), 0));
    if let Some(p) = b.pad_mut(first.id) {
        p.name = "A1".into();
    }
    let edited = b.build();
    let tmp = out.join("Sample_edited_step1.PcbLib");
    tr_io_refeda::pcblib::write_pcblib_footprint(&lib, f, &edited, &tmp)?;
    let step1 = std::fs::read(&tmp)?;
    let pcb_out = out.join("Sample_edited.PcbLib");
    tr_io_refeda::pcblib::add_pcblib_footprint(&step1, "ENGINE_NEW_FP", &pcb_out)?;
    let _ = std::fs::remove_file(&tmp);
    let back = tr_io_refeda::pcblib::read_pcblib(&pcb_out)?;
    for g in &back {
        let mut pads: Vec<String> = g
            .board
            .pads()
            .iter()
            .map(|p| {
                format!(
                    "{}@({:.3},{:.3})mm",
                    p.name,
                    p.position.x as f64 / mm(1.0) as f64,
                    p.position.y as f64 / mm(1.0) as f64
                )
            })
            .collect();
        pads.sort();
        println!("PcbLib {} pads {}", g.name, pads.join(" "));
    }

    // ---- SchLib
    let sbase = out.join("Sample.SchLib");
    tr_io_refeda::sample::write_sample_schlib(&sbase)?;
    let slib = std::fs::read(&sbase)?;
    let comps = tr_io_refeda::schlib::read_schlib_bytes(&slib)?;
    let c = comps.iter().find(|c| c.name == "RES").ok_or("no RES")?;
    let mut ed: Vec<LibEdit> = c
        .objects
        .iter()
        .enumerate()
        .map(|(k, o)| LibEdit {
            props: o.props.clone(),
            record: Some(k),
            untouched: true,
        })
        .collect();
    let k = c
        .objects
        .iter()
        .position(|o| o.kind == tr_model::sch::SchKind::Pin)
        .ok_or("RES without pins")?;
    ed[k].untouched = false;
    let y = ed[k].props.get_i64("Location.Y").unwrap_or(0) + 20;
    ed[k].props.set("Location.Y", y.to_string());
    let mut np =
        tr_io_refeda::schdoc::new::pin(Point::new(0, mil(-300.0)), "N", "99", mil(300.0), 0);
    tr_io_refeda::schdoc::sync_props(&mut np);
    ed.push(LibEdit {
        props: np.props.clone(),
        record: None,
        untouched: false,
    });
    let mut nl = tr_io_refeda::schdoc::new::lib_line(
        Point::new(mil(-300.0), mil(-500.0)),
        Point::new(mil(300.0), mil(-500.0)),
    );
    tr_io_refeda::schdoc::sync_props(&mut nl);
    ed.push(LibEdit {
        props: nl.props.clone(),
        record: None,
        untouched: false,
    });
    let stmp = out.join("Sample_edited_step1.SchLib");
    tr_io_refeda::schlib::write_schlib_component(
        &slib,
        c,
        &tr_io_refeda::schlib::pins_not_last(&ed),
        &stmp,
    )?;
    let s1 = std::fs::read(&stmp)?;
    let sch_out = out.join("Sample_edited.SchLib");
    tr_io_refeda::schlib::add_schlib_component(&s1, "ENGINE_NEW", &sch_out)?;
    let _ = std::fs::remove_file(&stmp);
    for g in tr_io_refeda::schlib::read_schlib(&sch_out)? {
        println!("SchLib {} objects {}", g.name, g.objects.len());
    }
    Ok(())
}
