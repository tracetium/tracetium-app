//! Robustness: the Gerber, Excellon and aperture-macro readers never panic on truncated, mutated or random input
//! (reader notes and partial images are valid outcomes, a panic fails the test).

use tr_io_gerber::macros::{parse_expr, parse_macro};
use tr_io_gerber::{read_excellon, read_gerber, Notes};
use tr_model::{mm, Hole, HoleKind, Layer, PadShape, Point, Side};

/// Seeded xorshift so every failure is reproducible.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next().to_le_bytes()[0]).collect()
    }
}

fn board() -> tr_model::Board {
    let mut b = tr_model::Board::builder(2, mm(1.6));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    b.add_track(
        Layer::Copper(0),
        Point::mm(1.0, 1.0),
        Point::mm(5.0, 1.0),
        mm(0.25),
        Some(sig),
    );
    b.add_arc(
        Layer::Copper(0),
        Point::mm(5.0, 2.0),
        mm(1.0),
        270.0,
        360.0,
        mm(0.2),
        Some(sig),
    );
    b.add_via(Point::mm(6.0, 2.0), mm(0.6), mm(0.3), Some(sig));
    let c = b.add_component("J1", "X", Point::mm(2.0, 4.0), 0.0, Side::Top);
    let mut slot = Hole::round(mm(0.8), true);
    slot.kind = HoleKind::Slot {
        length: mm(2.0),
        rotation: 0.0,
    };
    b.add_th_pad(
        Some(c),
        "1",
        Point::mm(2.0, 4.0),
        PadShape::rect(mm(1.5), mm(2.6)),
        slot,
        Some(gnd),
    );
    b.add_smd_pad(
        Some(c),
        "2",
        Point::mm(4.0, 4.0),
        Layer::Copper(0),
        PadShape::round(mm(1.0)),
        Some(gnd),
    );
    b.build()
}

/// Hand-written input in the syntax of the public Gerber format specification: attributes, a macro with an
/// expression, regions, an arc in multi-quadrant mode, step and repeat, polarity and a block aperture.
const SPEC_SAMPLE: &str = "G04 sample*\n%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n\
%AMBOX*0 comment*21,1,$1,$2,0,0,$3*1,1,$1x0.5+0.1,0,0*4,1,3,0,0,1,0,1,1,0,0,0*%\n\
%ADD10C,0.25*%\n%ADD11R,1.5X2.6*%\n%ADD12BOX,1.0X0.5X45*%\n%ADD13O,1X2X0.3*%\n%ADD14P,1.2X6X0*%\n\
%ABD20*%\nD10*\nX0Y0D02*\nX1000000Y0D01*\n%AB*%\n\
%TO.N,SIG*%\nD10*\nX1000000Y1000000D02*\nG01*\nX5000000Y1000000D01*\nG75*\nG03*\nX6000000Y2000000I0J1000000D01*\n%TD*%\n\
D11*\nX2000000Y4000000D03*\nD12*\nX4000000Y4000000D03*\n%LPC*%\nG36*\nX0Y0D02*\nX1000000Y0D01*\nX1000000Y1000000D01*\nG37*\n%LPD*%\n\
%SRX2Y2I5.0J5.0*%\nD20*\nX0Y0D03*\n%SR*%\nM02*\n";

const DRILL_SAMPLE: &str =
    "M48\n;TF.FileFunction,Plated,1,2,PTH\nMETRIC,TZ\nT1C0.300\nT2C0.800\n%\nG90\nG05\n\
T1\nX6.0Y2.0\nT2\nG00X1.6Y4.0\nM15\nG01X2.4Y4.0\nM16\nX2.0Y3.0G85X2.0Y5.0\nM30\n";

fn every_file() -> Vec<(String, Vec<u8>)> {
    let bd = board();
    let opts = tr_out::gerber::GerberOptions::default();
    let mut files: Vec<_> = tr_out::fabrication_set(&bd, &opts)
        .into_iter()
        .map(|f| (f.name, f.bytes))
        .collect();
    files.push(("spec.gbr".into(), SPEC_SAMPLE.as_bytes().to_vec()));
    files.push(("spec.drl".into(), DRILL_SAMPLE.as_bytes().to_vec()));
    files
}

fn read_both(bytes: &[u8]) {
    let _ = read_gerber(bytes, mm(0.001));
    let _ = read_excellon(bytes);
}

fn read_macros(text: &str) {
    let _ = parse_expr(text);
    let blocks: Vec<&str> = text.split('*').collect();
    let mut notes = Notes::default();
    let _ = parse_macro(&blocks, &mut notes);
    let mut named = vec!["AMX"];
    named.extend(blocks.iter().copied());
    let _ = parse_macro(&named, &mut notes);
}

#[test]
fn complete_files_are_read() {
    let g = read_gerber(SPEC_SAMPLE.as_bytes(), mm(0.001));
    assert!(!g.objects.is_empty(), "{:?}", g.notes);
    let d = read_excellon(DRILL_SAMPLE.as_bytes());
    assert!(!d.hits.is_empty());
    assert!(every_file().len() > 4);
}

#[test]
fn fabrication_readers_handle_truncated_files() {
    for (name, bytes) in every_file() {
        let step = (bytes.len() / 400).max(1);
        for n in (0..bytes.len()).step_by(step).chain([bytes.len() - 1]) {
            if let Err(panic) = std::panic::catch_unwind(|| read_both(&bytes[..n])) {
                eprintln!("truncated {name} at {n} of {} bytes", bytes.len());
                std::panic::resume_unwind(panic);
            }
        }
    }
}

#[test]
fn fabrication_readers_handle_mutated_files() {
    let mut rng = Rng(0x4b1d_7e05);
    let tokens: [&[u8]; 14] = [
        b"*",
        b"%",
        b"D01*",
        b"D03*",
        b"G36*",
        b"G37*",
        b"%SRX0Y0I0J0*%",
        b"X-",
        b"I99999999999J",
        b"%ADD10C,-1*%",
        b"$9",
        b"/0",
        b"T99",
        b"%LPC*%",
    ];
    for (name, base) in every_file() {
        for round in 0..300 {
            let mut m = base.clone();
            for _ in 0..1 + rng.next() % 4 {
                let at = rng.next() as usize % m.len().max(1);
                match rng.next() % 4 {
                    0 if at < m.len() => m[at] = rng.next().to_le_bytes()[0],
                    1 => {
                        let end = (at + 1 + rng.next() as usize % 24).min(m.len());
                        m.drain(at.min(end)..end);
                    }
                    2 => {
                        let t = tokens[rng.next() as usize % tokens.len()];
                        let at = at.min(m.len());
                        m.splice(at..at, t.iter().copied());
                    }
                    _ => {
                        let end = (at + 1 + rng.next() as usize % 64).min(m.len());
                        let chunk = m[at.min(end)..end].to_vec();
                        m.splice(at.min(end)..at.min(end), chunk);
                    }
                }
            }
            if let Err(panic) = std::panic::catch_unwind(|| read_both(&m)) {
                eprintln!(
                    "mutated {name} round {round}: {:?}",
                    String::from_utf8_lossy(&m)
                );
                std::panic::resume_unwind(panic);
            }
        }
    }
}

#[test]
fn fabrication_readers_handle_seeded_random_bytes() {
    let mut rng = Rng(0x0d15_ea5e);
    for len in (0..=256).chain([511, 512, 513, 1024, 4096]) {
        let bytes = rng.bytes(len);
        read_both(&bytes);
        read_macros(&String::from_utf8_lossy(&bytes));
        // random text over the format's own alphabet reaches deeper than raw bytes
        let alphabet = b"XYIJDGMT0123456789-+.,*%ADCROPLSFxX$=/()\n";
        let text: Vec<u8> = bytes
            .iter()
            .map(|b| alphabet[*b as usize % alphabet.len()])
            .collect();
        read_both(&text);
        read_macros(&String::from_utf8_lossy(&text));
    }
}

#[test]
fn macro_reader_handles_truncated_macros_and_expressions() {
    let body = "AMBOX*0 comment*21,1,$1,$2,0,0,$3*1,1,$1x0.5+0.1,0,0*4,1,3,0,0,1,0,1,1,0,0,0*5,1,6,0,0,1,0*7,0,0,1,0.8,0.1,0*20,1,0.1,0,0,1,1,0*$4=$1x2*";
    for n in 0..=body.len() {
        read_macros(&body[..n]);
    }
    for expr in [
        "$1x0.5+0.1",
        "(1+2)x-3/0",
        "((((1",
        "1/0",
        "$0",
        "--1",
        "$99999999999",
    ] {
        for n in 0..=expr.len() {
            let _ = parse_expr(&expr[..n]);
        }
    }
}
