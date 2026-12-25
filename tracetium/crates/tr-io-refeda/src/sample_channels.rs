//! The sample project `Channels/Channels.PrjPcb`: a board with three channels of one sheet, only the first arranged.

use crate::pcbdoc::read_pcbdoc_bytes;
use std::path::{Path, PathBuf};
use tr_model::{mil, BoardBuilder, ComponentId, Layer, NetId, Point};

/// The parts of a channel: the end of the link to the schematic, and the first digit of the designator.
const PARTS: [(&str, u8); 3] = [("PARTAAAA", 1), ("PARTBBBB", 2), ("PARTCCCC", 3)];

/// Writes the project into `dir`/Channels. The parts R11, R12, R13 of channel 1 stand in an arrangement of their own
/// with two tracks and a via; those of channels 2 (R21 …) and 3 (R31 …) stand in a row, R31 turned by 90 degrees.
/// The channels have component classes, but no rooms. Pin 1 of the first part has the net INn, its pin 2 and pin 1 of
/// the second one MIDn, all other pins GND.
pub fn write_channels_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("Channels");
    std::fs::create_dir_all(dir)?;
    let doc = dir.join("Channels.PcbDoc");
    crate::sample::write_sample_pcbdoc(&doc)?;
    change(&doc, channels)?;
    // a new component is written without a link to the schematic, so the links come with a second save
    change(&doc, |b| {
        links(b);
        Some(())
    })?;
    let prj = dir.join("Channels.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Channels.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

/// Reads the board, changes it and saves it.
fn change(doc: &Path, f: impl Fn(&mut BoardBuilder) -> Option<()>) -> std::io::Result<()> {
    let failed = |e: crate::Error| std::io::Error::other(e.to_string());
    let bytes = std::fs::read(doc)?;
    let (board, _) = read_pcbdoc_bytes("Channels", &bytes).map_err(failed)?;
    let mut b = BoardBuilder::from_board(board);
    f(&mut b).ok_or_else(|| std::io::Error::other("the sample board has no R1"))?;
    crate::pcbwrite::write_pcbdoc(&b.build(), &bytes, doc).map_err(failed)?;
    Ok(())
}

fn links(b: &mut BoardBuilder) {
    for ch in 1..=3u8 {
        for (link, part) in PARTS {
            let name = format!("R{ch}{part}");
            let mut all = b.board().components().iter();
            let Some(id) = all.find(|c| c.designator == name).map(|c| c.id) else {
                continue;
            };
            if let Some(c) = b.component_mut(id) {
                c.source.get_or_insert_default().unique_id = format!("\\SHEETCH{ch}\\{link}");
            }
        }
    }
}

fn channels(b: &mut BoardBuilder) -> Option<()> {
    let r1 = b.board().components().iter().next()?.clone();
    let parts = b.board().component_parts(r1.id);
    let gnd = b.net("GND");
    for ch in 1..=3u8 {
        let (input, mid) = (b.net(&format!("IN{ch}")), b.net(&format!("MID{ch}")));
        let mut names = Vec::new();
        for (_, part) in PARTS {
            let nets: [NetId; 2] = match part {
                1 => [input, mid],
                2 => [mid, gnd],
                _ => [gnd, gnd],
            };
            let mut comp = r1.clone();
            comp.designator = format!("R{ch}{part}");
            let mut own = parts.clone();
            for (pad, net) in own.pads.iter_mut().zip(nets) {
                pad.net = Some(net);
            }
            for t in &mut own.texts {
                if t.role == tr_model::TextRole::Designator {
                    t.text = comp.designator.clone();
                }
            }
            names.push(comp.designator.clone());
            let id = b.add_component_copy(&comp, &own);
            place(b, id, ch, part, r1.position);
        }
        b.add_component_class(&format!("CH{ch}"), names, false);
    }
    let (mid, via) = (b.net("MID1"), Point::mil(420.0, 945.0));
    let top = Layer::Copper(0);
    let (pin, low) = (Point::mil(480.0, 1000.0), Point::mil(480.0, 900.0));
    let bend = Point::mil(480.0, 945.0);
    b.add_track(top, pin, low, mil(10.0), Some(mid));
    b.add_track(top, bend, via, mil(10.0), Some(mid));
    b.add_via(via, mil(24.0), mil(12.0), Some(mid));
    Some(())
}

fn place(b: &mut BoardBuilder, id: ComponentId, ch: u8, part: u8, from: Point) {
    let at = match (ch, part) {
        (1, 1) => Point::mil(450.0, 1000.0),
        (1, 2) => Point::mil(510.0, 900.0),
        (1, _) => Point::mil(630.0, 950.0),
        (2, _) => Point::mil(800.0, 1140.0 - 100.0 * f64::from(part)),
        (_, 1) => Point::mil(1300.0, 800.0),
        (_, _) => Point::mil(1000.0 + 200.0 * f64::from(part - 1), 700.0),
    };
    b.translate(id, at - from);
    if (ch, part) == (3, 1) {
        b.rotate_component(id, at, 90.0);
    }
}
