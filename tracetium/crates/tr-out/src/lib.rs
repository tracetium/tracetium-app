//! `tr-out` – manufacturing and documentation outputs from the tr-model board (LOUT lane).
//!
//! Library code does no file-system I/O: every writer returns bytes; callers decide where they go.
//! Units: tr-model coordinates (10 pm) are rounded once to nm ([`geom::nm`]), the resolution of every format here.

pub mod assembly;
pub mod barcode;
pub mod component_layer;
pub mod cutin;
pub mod drillmap;
pub mod excellon;
pub mod expansion;
pub mod fab_package;
pub mod fmt;
pub mod font;
pub mod footprint;
pub mod gbrjob;
pub mod geom;
pub mod gerber;
pub mod gerber_drill;
pub mod image;
pub mod ipc2581;
pub mod netlist;
pub mod odbpp;
mod odbpp_rout;
pub mod pads;
pub mod pdf;
pub mod plane;
pub mod pnp_report;
pub mod regions;
pub mod silk_clip;
pub mod synth;
pub mod ttfont;
pub mod unused;
#[cfg(feature = "xlsx")]
pub mod workbook;

use gerber::GerberOptions;
use image::OutLayer;
use tr_model::{Board, Side};

/// One generated output file.
#[derive(Debug, Clone)]
pub struct OutFile {
    pub name: String,
    pub bytes: Vec<u8>,
    /// Model objects this file could not represent (description, count) – never silently dropped.
    pub skipped: Vec<(&'static str, usize)>,
}

/// Every layer that gets a Gerber file, with its file name.
pub fn gerber_layers(board: &Board) -> Vec<(OutLayer, String)> {
    let mut v: Vec<(OutLayer, String)> = (0..board.copper_count())
        .map(|i| (OutLayer::Copper(i), format!("copper_l{}.gbr", i + 1)))
        .collect();
    for (s, n) in [(Side::Top, "top"), (Side::Bottom, "bot")] {
        v.push((OutLayer::Mask(s), format!("mask_{n}.gbr")));
        v.push((OutLayer::Paste(s), format!("paste_{n}.gbr")));
        v.push((OutLayer::Silk(s), format!("silk_{n}.gbr")));
    }
    v.push((OutLayer::Profile, "profile.gbr".into()));
    v.push((OutLayer::DrillMap, "drillmap.gbr".into()));
    v.push((OutLayer::DrillGuide, "drillguide.gbr".into()));
    v
}

/// File name of a mechanical layer's Gerber file.
fn mechanical_file_name(n: u16) -> String {
    format!("mech_{n}.gbr")
}

/// The mechanical layer whose file is called `name` ([`mechanical_file_name`]).
fn mechanical_file_layer(name: &str) -> Option<u16> {
    name.strip_prefix("mech_")?
        .strip_suffix(".gbr")?
        .parse()
        .ok()
}

/// Gerber X2 files of the given mechanical layers (`mech_<n>.gbr`, FileFunction `Other,<layer name>`) – not part of
/// [`fabrication_set`]; the OutJob Gerber X2 output adds the layers its layer selection plots.
pub fn mechanical_layer_files(board: &Board, layers: &[u16], opts: &GerberOptions) -> Vec<OutFile> {
    layers
        .iter()
        .map(|&n| {
            let mut img = image::layer_image(board, OutLayer::Mechanical(n));
            OutFile {
                name: mechanical_file_name(n),
                bytes: gerber::write_gerber(&mut img, board, opts),
                skipped: img.skipped.into_iter().collect(),
            }
        })
        .collect()
}

/// Full Gerber X2 + Excellon set (PTH, NPTH, one file per blind/buried span), generated in parallel
/// (scoped threads, no pool dependency).
pub fn fabrication_set(board: &Board, opts: &GerberOptions) -> Vec<OutFile> {
    fabrication_set_with(board, opts, &FabOptions::default())
}

/// Options of [`fabrication_set_with`] beyond the Gerber header ones. `Default` = [`fabrication_set`]'s output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FabOptions {
    /// Clip the legend (silk) at the solder-mask openings of the same side ([`silk_clip`]); `None` = silk as drawn.
    pub silk_clip: Option<silk_clip::ClipOptions>,
}

/// Count the coordinates of a Gerber or Excellon file of this crate from `origin` (nm) instead of the absolute origin;
/// other files stay. A coordinate the move takes out of the coordinate format joins the file's report.
pub fn count_from_origin(file: &mut OutFile, origin: (i64, i64)) {
    let shift = match file.name.rsplit_once('.') {
        Some((_, "gbr")) => gerber::relative_to_origin,
        Some((_, "drl")) => excellon::relative_to_origin,
        _ => return,
    };
    fmt::take_clamped(); // count this file's clamped coordinates only
    file.bytes = shift(&file.bytes, origin);
    let clamped = fmt::take_clamped();
    if clamped > 0 {
        file.skipped.push((fmt::CLAMPED_WHAT, clamped));
    }
}

/// One layer image as the fabrication set writes it (silk clipped when `fab.silk_clip` asks for it).
pub fn fab_layer_image(board: &Board, layer: OutLayer, fab: &FabOptions) -> gerber::LayerImage {
    fab_layer_image_fitted(board, layer, fab, &Default::default())
}

/// [`fab_layer_image`] without the paste of the components in `omit` (not fitted, [`assembly::Variant::not_fitted_ids`]).
fn fab_layer_image_fitted(
    board: &Board,
    layer: OutLayer,
    fab: &FabOptions,
    omit: &std::collections::HashSet<tr_model::ComponentId>,
) -> gerber::LayerImage {
    let mut img = image::layer_image_fitted(board, layer, omit);
    if let (OutLayer::Silk(s), Some(c)) = (layer, fab.silk_clip) {
        let mask = image::layer_image(board, OutLayer::Mask(s));
        let rep = silk_clip::clip_silk_to_mask(&mut img, &mask, c);
        for (k, n) in rep.notes() {
            *img.skipped.entry(k).or_default() += n;
        }
    }
    img
}

/// Layer images built once and shared by several writers ([`output_package_with`] clips each silk side once for
/// the Gerber set, IPC-2581 and ODB++ – run 24). Crate-internal; a layer not in the cache is built as usual.
pub(crate) type ImageCache = std::collections::HashMap<OutLayer, gerber::LayerImage>;

/// [`fab_layer_image`] for the components not in `omit`, taken from `cache` when it holds the layer (the cache
/// holds silk only, which every variant shares).
pub(crate) fn fab_layer_image_cached(
    board: &Board,
    layer: OutLayer,
    fab: &FabOptions,
    omit: &std::collections::HashSet<tr_model::ComponentId>,
    cache: Option<&ImageCache>,
) -> gerber::LayerImage {
    match cache.and_then(|c| c.get(&layer)) {
        Some(img) => img.clone(),
        None => fab_layer_image_fitted(board, layer, fab, omit),
    }
}

/// The clipped silk images of both sides (built in parallel), or an empty cache without a silk clip.
fn silk_cache(board: &Board, fab: &FabOptions) -> ImageCache {
    if fab.silk_clip.is_none() {
        return ImageCache::new();
    }
    let sides = [tr_model::Side::Top, tr_model::Side::Bottom];
    std::thread::scope(|s| {
        let hs: Vec<_> = sides
            .iter()
            .map(|&side| {
                s.spawn(move || {
                    let l = OutLayer::Silk(side);
                    (l, fab_layer_image(board, l, fab))
                })
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("silk clip thread panicked"))
            .collect()
    })
}

/// [`fabrication_set`] with [`FabOptions`].
pub fn fabrication_set_with(board: &Board, opts: &GerberOptions, fab: &FabOptions) -> Vec<OutFile> {
    fabrication_set_cached(board, &assembly::Variant::default(), opts, fab, None)
}

/// [`fabrication_set_with`] for an assembly variant: the paste files leave out the parts the variant does not fit;
/// copper, mask, silk and drills are the same for every variant.
pub fn fabrication_set_variant(
    board: &Board,
    variant: &assembly::Variant,
    opts: &GerberOptions,
    fab: &FabOptions,
) -> Vec<OutFile> {
    fabrication_set_cached(board, variant, opts, fab, None)
}

fn fabrication_set_cached(
    board: &Board,
    variant: &assembly::Variant,
    opts: &GerberOptions,
    fab: &FabOptions,
    cache: Option<&ImageCache>,
) -> Vec<OutFile> {
    let layers = gerber_layers(board);
    let omit = variant.not_fitted_ids(board);
    let omit = &omit;
    let mut files: Vec<OutFile> = std::thread::scope(|s| {
        let mut hs = Vec::new();
        for (layer, name) in &layers {
            hs.push(s.spawn(move || {
                let mut img = fab_layer_image_cached(board, *layer, fab, omit, cache);
                image::flash_mask_paste_fills(&mut img, board, *layer);
                image::flash_npth_pads(&mut img, board, *layer);
                image::split_pour_holes(&mut img, board, *layer);
                OutFile {
                    name: name.clone(),
                    bytes: gerber::write_gerber(&mut img, board, opts),
                    skipped: img.skipped.into_iter().collect(),
                }
            }));
        }
        let drills = s.spawn(move || {
            excellon::drill_sets(board)
                .into_iter()
                .map(|set| excellon::excellon_file(&set, board.copper_count(), opts))
                .collect::<Vec<_>>()
        });
        let mut v: Vec<OutFile> = hs
            .into_iter()
            .map(|h| h.join().expect("writer thread panicked"))
            .collect();
        v.extend(drills.join().expect("drill thread panicked"));
        v
    });
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

/// Everything for a board house and assembler in one call: Gerber X2 + drill set + Gerber job file, IPC-D-356A, CSV pin list, Protel netlist,
/// pick-and-place, Gerber X2 component layers (top / bottom), BOM (CSV, and XLSX with the `xlsx` feature), documentation PDF, IPC-2581C, ODB++ (`.tgz` with the `tgz` feature), plus `outputs_report.txt`
/// listing every file and every construct that could not be represented.
pub fn output_package(
    board: &Board,
    variant: &assembly::Variant,
    opts: &GerberOptions,
) -> Vec<OutFile> {
    output_package_with(board, variant, opts, &FabOptions::default())
}

/// [`output_package`] with [`FabOptions`]: the silk clip applies to the Gerber set, IPC-2581 and ODB++ alike (the
/// documentation PDF keeps the silk as drawn), and so does the variant: their paste layers leave out the parts it does
/// not fit.
pub fn output_package_with(
    board: &Board,
    variant: &assembly::Variant,
    opts: &GerberOptions,
    fab: &FabOptions,
) -> Vec<OutFile> {
    let cache = silk_cache(board, fab);
    let cache = Some(&cache);
    let mut files = fabrication_set_cached(board, variant, opts, fab, cache);
    files.push(gbrjob::gerber_job(board, &files, opts));
    let ipc = netlist::ipc356(board);
    let plain = |name: &str, bytes: Vec<u8>| OutFile {
        name: name.into(),
        bytes,
        skipped: Vec::new(),
    };
    files.push(OutFile {
        name: "netlist.ipc".into(),
        bytes: ipc.bytes,
        skipped: ipc.clamped.into_iter().collect(),
    });
    files.push(plain("netlist.csv", netlist::netlist_csv(board)));
    files.push(plain("netlist.net", netlist::protel_netlist(board)));
    files.push(plain(
        "pick_place.csv",
        assembly::pick_and_place_csv(board, variant, &assembly::PnpOptions::beside_gerber()),
    ));
    files.push(plain("bom.csv", assembly::bom_csv(board, variant)));
    // a component layer is its attributes: without them its flashes would say nothing
    let component_sides: &[Side] = if opts.attributes {
        &[Side::Top, Side::Bottom]
    } else {
        &[]
    };
    for &side in component_sides {
        fmt::take_clamped();
        let bytes = component_layer::component_layer(board, variant, side, opts);
        let clamped = fmt::take_clamped();
        files.push(OutFile {
            name: component_layer::component_layer_name(side).into(),
            bytes,
            skipped: if clamped > 0 {
                vec![(fmt::CLAMPED_WHAT, clamped)]
            } else {
                Vec::new()
            },
        });
    }
    #[cfg_attr(not(feature = "xlsx"), allow(unused_mut))]
    let mut errors: Vec<String> = Vec::new();
    #[cfg(feature = "xlsx")]
    match assembly::bom_xlsx(board, variant) {
        Ok(b) => files.push(plain("bom.xlsx", b)),
        Err(e) => errors.push(format!("bom.xlsx not written: {e}")),
    }
    files.push(plain(
        "documentation.pdf",
        pdf::documentation_pdf_variant(board, variant),
    ));
    files.push(ipc2581::ipc2581_file_cached(
        board,
        variant,
        &ipc2581::Ipc2581Options {
            silk_clip: fab.silk_clip,
            ..Default::default()
        },
        cache,
    ));
    #[cfg(feature = "tgz")]
    files.push(odbpp::odbpp_tgz_cached(
        board,
        &odbpp::OdbOptions {
            silk_clip: fab.silk_clip,
            variant: variant.clone(),
            ..Default::default()
        },
        cache,
    ));
    let mut rep = String::from("tr-out output report\n");
    rep.push_str(&format!("board: {}\n", board.name()));
    for f in &files {
        rep.push_str(&format!("{:<22} {:>10} bytes\n", f.name, f.bytes.len()));
        for (what, n) in &f.skipped {
            rep.push_str(&format!("    not represented: {what} x{n}\n"));
        }
    }
    if !opts.attributes {
        rep.push_str("Gerber component layers not written: they need the X2 attributes, which are switched off\n");
    }
    for e in &errors {
        rep.push_str(&format!("ERROR {e}\n"));
    }
    files.push(plain("outputs_report.txt", rep.into_bytes()));
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}
