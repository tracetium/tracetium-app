//! The sample project `PadLists/PadLists.PrjPcb`: the sample board with the lists by which a file names its pads by
//! their record number – GUIDs, unique ids and the drill table. The project has no library links: a link names a
//! template, and the reference tool opens a board that names a missing template empty.

use std::path::{Path, PathBuf};

/// The kinds of `PrimitiveGuids`: a pad and a via.
const PAD_KIND: u32 = 0x0E02;
const VIA_KIND: u32 = 0x0F03;

/// Writes the project into `dir`/PadLists.
pub fn write_pad_lists_project(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = &dir.join("PadLists");
    std::fs::create_dir_all(dir)?;
    let doc = dir.join("PadLists.PcbDoc");
    crate::sample::write_sample_pcbdoc(&doc)?;
    let bytes = with_lists(&std::fs::read(&doc)?, false)?;
    std::fs::write(&doc, bytes)?;
    let prj = dir.join("PadLists.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=PadLists.PcbDoc\r\n[Configuration1]\r\nName=\r\n",
    )?;
    Ok(prj)
}

/// The bytes of the sample board `file` with the lists and with library links. The templates that the links name are
/// not in the file, so this is a board for tests of our own reader and writer only.
pub fn with_pad_lists(file: &[u8]) -> std::io::Result<Vec<u8>> {
    with_lists(file, true)
}

fn with_lists(file: &[u8], library_links: bool) -> std::io::Result<Vec<u8>> {
    let failed = |e: crate::Error| std::io::Error::other(e.to_string());
    let mut streams = crate::pcbwrite_remove::read_streams(file).map_err(failed)?;
    let (board, _) = crate::pcbdoc::read_pcbdoc_bytes("PadLists", file).map_err(failed)?;
    let (pads, vias) = (board.pads().len() as u32, board.vias().len() as u32);
    let (mut guids, mut ids, mut links) = (Vec::new(), Vec::new(), Vec::new());
    let mut drills = Vec::new();
    for (kind, link, count) in [(PAD_KIND, 2u8, pads), (VIA_KIND, 3, vias)] {
        for n in 0..count {
            guids.extend(kind.to_le_bytes());
            guids.extend(n.to_le_bytes());
            guids.extend([(link << 4) + n as u8 + 1; 16]);
            links.push(1);
            links.extend(n.to_le_bytes());
            links.push(link);
            links.extend((100 * u32::from(link) + n).to_le_bytes());
        }
    }
    for n in 0..pads {
        let letter = char::from(b'A' + n as u8);
        let id = letter.to_string().repeat(8);
        let text = format!("|PRIMITIVEINDEX={n}|PRIMITIVEOBJECTID=Pad|UNIQUEID={id}\0");
        ids.extend((text.len() as u32).to_le_bytes());
        ids.extend(text.as_bytes());
    }
    // the drill table: one tool for the holes of pad 2 and of all vias
    for v in [0u32, 1, 2] {
        drills.extend(v.to_le_bytes());
    }
    drills.extend(b"T1");
    for v in [1u32, 2, vias].into_iter().chain(0..vias) {
        drills.extend(v.to_le_bytes());
    }
    let lists = [
        ("PrimitiveGuids", pads + vias, guids),
        ("UniqueIDPrimitiveInformation", pads, ids),
        ("PadViaCacheLibraryLinksSection", pads + vias, links),
        ("DrillManager", 1, drills),
    ];
    for (name, count, data) in lists {
        if name == "PadViaCacheLibraryLinksSection" && !library_links {
            continue;
        }
        streams.push((format!("/{name}/Header"), count.to_le_bytes().to_vec()));
        streams.push((format!("/{name}/Data"), data));
    }
    crate::records::compound_like_bytes(Some(file), &streams).map_err(failed)
}
