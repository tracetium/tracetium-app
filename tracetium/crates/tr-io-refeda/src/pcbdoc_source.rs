//! The streams of a board file as the reader takes them. A stream that cannot be read and a record that says it is longer
//! than what is left of its stream are noted here, whoever reads the stream (Q-459).

use std::io::{Cursor, Read};

/// How the records of a stream are framed; every length is a `u32`.
#[derive(Clone, Copy)]
struct Framing {
    /// Bytes in front of the first length.
    head: usize,
    /// Blocks of `length | bytes`.
    blocks: usize,
    /// The length that stands for no bytes at all (an empty string of `WideStrings6`).
    empty: Option<u32>,
    /// Only the first record is read. (The board record of a footprint is a library's, with the list of footprints
    /// behind it.)
    first_only: bool,
}

/// `None`: a stream that is no list of records, or that the reader checks itself (`BoardRegions`).
fn framing(name: &str) -> Option<Framing> {
    let of = |head, blocks| Framing {
        head,
        blocks,
        empty: None,
        first_only: false,
    };
    Some(match name.strip_suffix("/Data")? {
        "/Board6" | "/Design Rule Checker Options6" => Framing {
            first_only: true,
            ..of(0, 1)
        },
        "/Nets6"
        | "/Classes6"
        | "/DifferentialPairs6"
        | "/Components6"
        | "/PrimitiveParameters"
        | "/Polygons6"
        | "/Models"
        | "/SmartUnions" => of(0, 1),
        "/Rules6" | "/Dimensions6" => of(2, 1),
        "/Tracks6"
        | "/Arcs6"
        | "/Vias6"
        | "/Fills6"
        | "/Regions6"
        | "/ShapeBasedRegions6"
        | "/ComponentBodies6" => of(1, 1),
        "/Texts6" => of(1, 2),
        "/Pads6" => of(1, 6),
        "/WideStrings6" => Framing {
            empty: Some(2),
            ..of(4, 1)
        },
        _ => return None,
    })
}

/// Number, from 1, of the record that runs past the end of `data`: the last one that is read. Zeros behind the last
/// record are no record.
fn cut_record(data: &[u8], framing: Framing) -> Option<usize> {
    // found once: a long run of zeros is as many empty records
    let end = data.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    let zeros = data.len() - end;
    let mut rest = data;
    let mut number = 0;
    while rest.len() > zeros {
        number += 1;
        let Some(mut at) = rest.get(framing.head..) else {
            return Some(number);
        };
        for _ in 0..framing.blocks {
            let Some((len, body)) = at.split_first_chunk::<4>() else {
                return Some(number);
            };
            let len = u32::from_le_bytes(*len);
            let len = if framing.empty == Some(len) { 0 } else { len };
            let Some(next) = usize::try_from(len).ok().and_then(|n| body.get(n..)) else {
                return Some(number);
            };
            at = next;
        }
        if framing.first_only {
            break;
        }
        rest = at;
    }
    None
}

/// A board file and what its streams lost.
pub(super) struct Source<'a> {
    file: cfb::CompoundFile<Cursor<&'a [u8]>>,
    /// One message for every stream with a fault.
    pub notes: Vec<String>,
}

impl<'a> Source<'a> {
    pub fn open(bytes: &'a [u8]) -> std::io::Result<Self> {
        Ok(Source {
            file: cfb::CompoundFile::open(Cursor::new(bytes))?,
            notes: Vec::new(),
        })
    }

    pub fn exists(&self, name: impl AsRef<std::path::Path>) -> bool {
        self.file.exists(name)
    }
}

/// The bytes of a stream; `None` when the file has none of that name or it cannot be read, which is noted.
pub(super) fn stream(source: &mut Source<'_>, name: &str) -> Option<Vec<u8>> {
    if !source.file.is_stream(name) {
        return None;
    }
    let mut data = Vec::new();
    let read = source.file.open_stream(name);
    let read = read.and_then(|mut s| s.read_to_end(&mut data));
    let section = name.trim_matches('/').trim_end_matches("/Data");
    if read.is_err() {
        source.notes.push(format!("{section}: cannot be read"));
        return None;
    }
    if let Some(number) = framing(name).and_then(|f| cut_record(&data, f)) {
        source.notes.push(format!(
            "{section}: record {number} is longer than the rest of the data, objects may be wrong or missing"
        ));
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_that_does_not_end_in_its_stream_is_found() {
        let cut = |name: &str, data: &[u8]| cut_record(data, framing(name).unwrap());
        let text = [&[2, 0, 0, 0][..], b"|A", &[1, 0, 0, 0], b"|"].concat();
        let name = "/Nets6/Data";
        assert_eq!(cut(name, &[]), None);
        assert_eq!(cut(name, &text), None);
        assert_eq!(cut(name, &[&text[..], &[0; 3]].concat()), None, "zeros");
        assert_eq!(cut(name, &text[..10]), Some(2), "no byte of the text");
        assert_eq!(cut(name, &text[..7]), Some(2), "a part of the length");
        assert_eq!(cut(name, &[0xFF; 4]), Some(1), "the largest length");
        // a pad has six blocks, a text two
        let pad = [&[2][..], &[1, 0, 0, 0, 7].repeat(6)].concat();
        assert_eq!(cut("/Pads6/Data", &pad), None);
        assert_eq!(cut("/Pads6/Data", &pad[..26]), Some(1));
        assert_eq!(cut("/Texts6/Data", &pad[..11]), None);
        assert_eq!(cut("/Texts6/Data", &pad[..6]), Some(1));
        // only the first record of the board is read
        assert_eq!(cut("/Board6/Data", &text[..7]), None);
        assert_eq!(cut("/Board6/Data", &text[..5]), Some(1));
        // an empty string has the length 2 and no bytes
        let wide = [0, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0, 65, 0, 0, 0];
        assert_eq!(cut("/WideStrings6/Data", &wide), None);
        assert_eq!(cut("/WideStrings6/Data", &wide[..18]), Some(2));
    }
    /// A wiped part of a stream reads as empty records: the time grows with its length, not with the square of it.
    fn check_a_megabyte_of_zeros() -> std::time::Duration {
        let mut data = vec![0; 1 << 20];
        let start = std::time::Instant::now();
        for name in ["/Nets6/Data", "/Pads6/Data"] {
            assert_eq!(cut_record(&data, framing(name).unwrap()), None);
        }
        data.extend([3, 0, 0, 0, b'|']);
        let found = cut_record(&data, framing("/Nets6/Data").unwrap());
        assert_eq!(found, Some((1 << 18) + 1));
        start.elapsed()
    }

    #[test]
    fn a_megabyte_of_zeros_is_checked_at_once() {
        check_a_megabyte_of_zeros();
    }

    #[test]
    fn timing_a_megabyte_of_zeros_is_checked_at_once() {
        let took = check_a_megabyte_of_zeros();
        assert!(took.as_secs() < 10, "{took:?}");
    }
}
