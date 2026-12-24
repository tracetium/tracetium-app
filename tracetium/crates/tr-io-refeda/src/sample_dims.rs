//! Sample project `DimensionKinds/DimensionKinds.PrjPcb`: one dimension of every kind that a file holds as a record
//! only (all but linear and standard), with the arcs, tracks and pads they measure. The keys are the ones of the
//! reference tool, the values are made up; the board was not opened there.

use crate::sample::{
    bin_rec, legacy_layer_table_2layer, mil4, pcbdoc_file_headers, prim_head, sample_pad, text_rec,
};
use std::io::Write;
use std::path::{Path, PathBuf};

const NONE: u16 = 0xffff;
const TOP: u8 = 1;
/// Object words and numbers of `REFERENCEnOBJECTSTRING` / `REFERENCEnOBJECTID`.
const ARC: (&str, i32) = ("Arc", 1);
const PAD: (&str, i32) = ("Pad", 2);
const TRACK: (&str, i32) = ("Track", 4);

/// A reference: the object (word, number, record index, anchor), then the point in mils.
type Ref = (Option<((&'static str, i32), i32, i32)>, f64, f64);

fn on(object: (&'static str, i32), index: i32, anchor: i32, x: f64, y: f64) -> Ref {
    (Some((object, index, anchor)), x, y)
}

fn free(x: f64, y: f64) -> Ref {
    (None, x, y)
}

/// A record of one dimension on the top overlay: 50 mil stroke text, 8 mil lines, arrows of 45 mil.
struct Kind {
    kind: u8,
    refs: Vec<Ref>,
    /// `TEXTX`, `TEXTY`.
    text: (f64, f64),
    position: &'static str,
    /// Keys that only this kind has, and keys with another value than the common one.
    own: Vec<(&'static str, String)>,
}

impl Kind {
    fn record(&self, index: usize) -> Vec<u8> {
        let mut keys: Vec<(String, String)> = Vec::new();
        let mut put = |k: &str, v: String| match keys.iter_mut().find(|(o, _)| o == k) {
            Some(e) => e.1 = v,
            None => keys.push((k.to_string(), v)),
        };
        let mils = |v: f64| format!("{v}mil");
        put("SELECTION", "FALSE".into());
        put("LAYER", "TOPOVERLAY".into());
        put("LOCKED", "FALSE".into());
        put("DIMENSIONLAYER", "TOPOVERLAY".into());
        put("DIMENSIONLOCKED", "FALSE".into());
        put("OBJECTID", "13".into());
        put("DIMENSIONKIND", self.kind.to_string());
        put("DRCERROR", "FALSE".into());
        put("VINDEXFORSAVE", index.to_string());
        put("TEXTX", mils(self.text.0));
        put("TEXTY", mils(self.text.1));
        for (k, v) in [
            ("HEIGHT", 8.0),
            ("LINEWIDTH", 8.0),
            ("TEXTHEIGHT", 50.0),
            ("TEXTWIDTH", 5.0),
            ("TEXTLINEWIDTH", 5.0),
            ("TEXTGAP", 12.0),
            ("ARROWSIZE", 45.0),
            ("ARROWLINEWIDTH", 7.0),
            ("ARROWLENGTH", 90.0),
            ("EXTENSIONOFFSET", 15.0),
            ("EXTENSIONLINEWIDTH", 6.0),
            ("EXTENSIONPICKGAP", 11.0),
        ] {
            put(k, mils(v));
        }
        put("FONT", "DEFAULT".into());
        put("STYLE", "None".into());
        put("TEXTPOSITION", self.position.into());
        put("TEXTFORMAT", "10".into());
        put("TEXTDIMENSIONUNIT", "Mils".into());
        put("TEXTPRECISION", "1".into());
        put("TEXTPREFIX", String::new());
        put("TEXTPREFIXUNIV", String::new());
        put("ARROWPOSITION", "Inside".into());
        put("REFERENCES_COUNT", self.refs.len().to_string());
        for (k, (object, x, y)) in self.refs.iter().enumerate() {
            let ((word, id), index, anchor) = object.unwrap_or((("NoObject", -1), -1, -1));
            put(&format!("REFERENCE{k}PRIM"), index.to_string());
            put(&format!("REFERENCE{k}OBJECTID"), id.to_string());
            put(&format!("REFERENCE{k}OBJECTSTRING"), word.into());
            put(&format!("REFERENCE{k}POINTX"), mils(*x));
            put(&format!("REFERENCE{k}POINTY"), mils(*y));
            put(&format!("REFERENCE{k}ANCHOR"), anchor.to_string());
        }
        put("USETTFONTS", "FALSE".into());
        put("BOLD", "FALSE".into());
        put("ITALIC", "FALSE".into());
        put("FONTNAME", "Arial".into());
        for (k, v) in &self.own {
            put(k, v.clone());
        }
        let text: String = keys.iter().map(|(k, v)| format!("|{k}={v}")).collect();
        let mut out = u16::from(self.kind).to_le_bytes().to_vec();
        out.extend(text_rec(&text));
        out
    }
}

/// The eight records, in the order of their kind numbers.
fn kinds() -> Vec<Kind> {
    let angle = |a: f64| ("ANGLE", a.to_string());
    let codes = |k| (k, "248,32".to_string());
    let kind = |kind, refs, text, position, own| Kind {
        kind,
        refs,
        text,
        position,
        own,
    };
    vec![
        // 90 degrees between track 0 (to the right) and track 1 (upwards), both from (400, 400)
        kind(
            2,
            vec![
                on(TRACK, 0, 2, 900.0, 400.0),
                on(TRACK, 0, 1, 400.0, 400.0),
                on(TRACK, 1, 2, 400.0, 900.0),
                on(TRACK, 1, 1, 400.0, 400.0),
            ],
            (0.0, 0.0),
            "Auto",
            vec![
                ("RADIUS", "350mil".into()),
                ("SECTOR", "3".into()),
                ("TEXTFORMAT", "%d?".into()),
                ("UNICODE__TEXTFORMAT", "37,100,176".into()),
            ],
        ),
        // radius of arc 0; the knee is 300 to the right and 300 up
        kind(
            3,
            vec![on(ARC, 0, 2, 1500.0, 500.0), free(1800.0, 800.0)],
            (1900.0, 800.0),
            "UniDirectional",
            vec![
                ("ANGLESTEP", "45".into()),
                ("ARROWPOSITION", "Outside".into()),
            ],
        ),
        kind(
            4,
            vec![
                on(PAD, 0, 1, 300.0, 1400.0),
                free(300.0, 1700.0),
                free(400.0, 1700.0),
            ],
            (0.0, 0.0),
            "Auto",
            vec![
                ("TEXTFORMAT", "Fiducial".into()),
                ("TEXT1X", "412mil".into()),
                ("TEXT1Y", "1670.0081mil".into()),
                ("TEXT1ANGLE", "0".into()),
                ("SHAPE", "NONE".into()),
                ("DOT", "FALSE".into()),
            ],
        ),
        kind(5, pads(), (0.0, 1200.0), "UniDirectional", vec![angle(0.0)]),
        kind(
            6,
            pads(),
            (0.0, 0.0),
            "Auto",
            vec![
                angle(0.0),
                ("TEXTLOCATIONS_COUNT", "2".into()),
                ("TEXTLOCATIONSX0", "500mil".into()),
                ("TEXTLOCATIONSY0", "1600mil".into()),
                ("TEXTLOCATIONSX1", "500mil".into()),
                ("TEXTLOCATIONSY1", "1800mil".into()),
            ],
        ),
        kind(
            7,
            vec![on(ARC, 1, 3, 2600.0, 500.0)],
            (0.0, 0.0),
            "Auto",
            vec![("HEIGHT", "120mil".into()), angle(0.0)],
        ),
        // diameter of arc 1; the first reference is the top of the circle, not its centre
        kind(
            9,
            vec![on(ARC, 1, 3, 2600.0, 800.0), free(2600.0, 800.0)],
            (2600.0, 1000.0),
            "Auto",
            vec![angle(0.0), codes("TEXTPREFIXUNIV")],
        ),
        kind(
            10,
            vec![on(ARC, 2, 2, 2600.0, 1600.0), free(2900.0, 1900.0)],
            (3000.0, 1900.0),
            "UniDirectional",
            vec![("ANGLESTEP", "45".into()), codes("TEXTPREFIXUNIV")],
        ),
    ]
}

/// Pads 0 to 2: the measured points of the datum and of the baseline dimension.
fn pads() -> Vec<Ref> {
    vec![
        on(PAD, 0, 1, 300.0, 1400.0),
        on(PAD, 1, 1, 900.0, 1400.0),
        on(PAD, 2, 1, 1600.0, 1400.0),
    ]
}

/// Writes the project and returns the path of its project file.
pub fn write_dimension_kinds_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("DimensionKinds");
    std::fs::create_dir_all(dir)?;
    write_dimension_kinds_pcbdoc(&dir.join("DimensionKinds.PcbDoc"))?;
    let prj = dir.join("DimensionKinds.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=DimensionKinds.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

/// The board of [`write_dimension_kinds_project`]: 3400 by 2300 mil.
pub fn write_dimension_kinds_pcbdoc(path: &Path) -> std::io::Result<()> {
    let line = |v: [f64; 5]| {
        let mut b = prim_head(TOP, NONE, NONE);
        v.iter().for_each(|q| b.extend(mil4(*q)));
        b.extend([0u8; 16]);
        bin_rec(4, &b)
    };
    let tracks = [
        line([400.0, 400.0, 900.0, 400.0, 10.0]),
        line([400.0, 400.0, 400.0, 900.0, 10.0]),
    ];
    let circle = |x: f64, y: f64, r: f64| {
        let mut b = prim_head(TOP, NONE, NONE);
        [x, y, r].iter().for_each(|q| b.extend(mil4(*q)));
        b.extend(0f64.to_le_bytes());
        b.extend(360f64.to_le_bytes());
        b.extend(mil4(10.0));
        b.extend([0u8; 16]);
        bin_rec(1, &b)
    };
    let arcs = [
        circle(1500.0, 500.0, 200.0),
        circle(2600.0, 500.0, 300.0),
        circle(2600.0, 1600.0, 250.0),
    ];
    let pad = |name, x| sample_pad(name, TOP, x, 1400.0, 40.0, 40.0, 0.0, NONE, NONE);
    let pads = [pad("P1", 300.0), pad("P2", 900.0), pad("P3", 1600.0)];
    let dims: Vec<Vec<u8>> = kinds()
        .iter()
        .enumerate()
        .map(|(i, k)| k.record(i))
        .collect();
    let board = format!("|SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|KIND=Protel_Advanced_PCB|VERSION=5.01{}|ORIGINX=0mil|ORIGINY=0mil|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=3400mil|VY1=0mil|KIND2=0|VX2=3400mil|VY2=2300mil|KIND3=0|VX3=0mil|VY3=2300mil|KIND4=0|VX4=0mil|VY4=0mil", legacy_layer_table_2layer());
    let mut c = cfb::create(path)?;
    for (name, data) in pcbdoc_file_headers() {
        c.create_stream(name)?.write_all(&data)?;
    }
    for (storage, records) in [
        ("/Board6", &[text_rec(&board)][..]),
        ("/Tracks6", &tracks),
        ("/Arcs6", &arcs),
        ("/Pads6", &pads),
        ("/Dimensions6", &dims),
        ("/Texts6", &[]),
    ] {
        c.create_storage(storage)?;
        c.create_stream(format!("{storage}/Header"))?
            .write_all(&(records.len() as u32).to_le_bytes())?;
        c.create_stream(format!("{storage}/Data"))?
            .write_all(&records.concat())?;
    }
    c.flush()
}
