//! What a changed pad or via mask does to the file, byte for byte: only the changed setting is written, everything
//! else – the other mask, dormant values and tenting bits, every other record and stream – stays as it was. (That
//! the settings come back at all: `pad_via_masks_round_trip.rs`.)
use std::collections::BTreeMap;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcblib::{read_pcblib_bytes, write_pcblib_footprint};
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::units::mil;
use tr_model::{Board, BoardBuilder, Expansion, PadId, Point, ViaId};

/// "No opening" as the file stores it.
const CLOSED: i32 = -999_989_999;
const TOP: u8 = 0x20;
const BOTTOM: u8 = 0x40;
// pads of the sample board in file order: 0 / 1 belong to R1 (top side), 2 is the free through-hole pad, 3 a free SMD
// pad on the top side
const R1_1: usize = 0;
pub(crate) const HOLE_PAD: usize = 2;
pub(crate) const SMD_PAD: usize = 3;

pub(crate) struct Tmp(pub(crate) std::path::PathBuf);
impl Tmp {
    pub(crate) fn new(tag: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("tr_mask_rec_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
    pub(crate) fn sample(&self) -> Vec<u8> {
        let f = self.0.join("sample.PcbDoc");
        tr_io_refeda::sample::write_sample_pcbdoc(&f).unwrap();
        std::fs::read(f).unwrap()
    }
    /// Save `b` over a copy of `file` and give the written bytes, or the error – then the copy must be untouched.
    pub(crate) fn save(&self, b: &Board, file: &[u8]) -> Result<Vec<u8>, String> {
        let f = self.0.join("out.PcbDoc");
        std::fs::write(&f, file).unwrap();
        let r = write_pcbdoc(b, file, &f).map_err(|e| e.to_string());
        let now = std::fs::read(&f).unwrap();
        if r.is_err() {
            assert!(now == file, "a refused save changed the file");
        }
        r.map(|_| now)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn read(file: &[u8]) -> Board {
    read_pcbdoc_bytes("t", file).unwrap().0
}

pub(crate) fn streams(file: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let names: Vec<_> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut v = Vec::new();
            std::io::Read::read_to_end(&mut c.open_stream(&n).unwrap(), &mut v).unwrap();
            (n, v)
        })
        .collect()
}

/// `file` with one stream changed by `f`.
pub(crate) fn with_stream(file: &[u8], name: &str, f: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut data = streams(file).remove(name).unwrap();
    f(&mut data);
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file.to_vec())).unwrap();
    std::io::Write::write_all(&mut c.create_stream(name).unwrap(), &data).unwrap();
    c.flush().unwrap();
    c.into_inner().into_inner()
}

pub(crate) const PADS: &str = "/Pads6/Data";
pub(crate) const VIAS: &str = "/Vias6/Data";

/// Start of the geometry block of pad record `k`.
pub(crate) fn pad_at(d: &[u8], k: usize) -> usize {
    let len = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as usize;
    let mut i = 0;
    for rec in 0.. {
        i += 1;
        for block in 0..6 {
            if rec == k && block == 4 {
                return i + 4;
            }
            i += 4 + len(i);
        }
    }
    unreachable!()
}

/// The mask fields of a record: tenting bits, and (mode, value) of the solder mask and – pads – of the paste mask.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    tent: u8,
    solder: (u8, i32),
    paste: (u8, i32),
}

pub(crate) fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}

fn pad_fields(file: &[u8], k: usize) -> Fields {
    let d = streams(file).remove(PADS).unwrap();
    let g = &d[pad_at(&d, k)..];
    Fields {
        tent: g[1] & (TOP | BOTTOM),
        solder: (g[102], i32_at(g, 90)),
        paste: (g[101], i32_at(g, 86)),
    }
}

fn with_pad_fields(file: &[u8], k: usize, f: Fields) -> Vec<u8> {
    with_stream(file, PADS, |d| {
        let g = pad_at(d, k);
        d[g + 1] = (d[g + 1] & !(TOP | BOTTOM)) | f.tent;
        d[g + 102] = f.solder.0;
        d[g + 90..g + 94].copy_from_slice(&f.solder.1.to_le_bytes());
        d[g + 101] = f.paste.0;
        d[g + 86..g + 90].copy_from_slice(&f.paste.1.to_le_bytes());
    })
}

/// (tenting bits, mode, value) of the sample board's via.
fn via_fields(file: &[u8]) -> (u8, u8, i32) {
    let d = streams(file).remove(VIAS).unwrap();
    (d[6] & (TOP | BOTTOM), d[5 + 66], i32_at(&d, 5 + 54))
}

fn with_via_fields(file: &[u8], (tent, mode, value): (u8, u8, i32)) -> Vec<u8> {
    with_stream(file, VIAS, |d| {
        d[6] = (d[6] & !(TOP | BOTTOM)) | tent;
        d[5 + 66] = mode;
        d[5 + 54..5 + 58].copy_from_slice(&value.to_le_bytes());
    })
}

pub(crate) fn pad_id(b: &Board, k: usize) -> PadId {
    b.pads().iter().nth(k).unwrap().id
}
pub(crate) fn via_id(b: &Board) -> ViaId {
    b.vias().iter().next().unwrap().id
}

fn edit(file: &[u8], f: impl FnOnce(&mut BoardBuilder)) -> Board {
    let mut b = BoardBuilder::from_board(read(file));
    f(&mut b);
    b.build()
}
pub(crate) fn edit_pad(file: &[u8], k: usize, f: impl FnOnce(&mut tr_model::Pad)) -> Board {
    edit(file, |b| {
        let id = pad_id(b.board(), k);
        f(b.pad_mut(id).unwrap());
    })
}
pub(crate) fn edit_via(file: &[u8], f: impl FnOnce(&mut tr_model::Via)) -> Board {
    edit(file, |b| {
        let id = via_id(b.board());
        f(b.via_mut(id).unwrap());
    })
}

/// Positions at which stream `name` differs, relative to `base`; no other stream differs and no length changed.
fn changed(a: &[u8], b: &[u8], name: &str, base: usize) -> Vec<usize> {
    let (a, b) = (streams(a), streams(b));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (n, d) in &a {
        assert!(n == name || d == &b[n], "{n} changed");
    }
    assert_eq!(a[name].len(), b[name].len(), "{name}: length");
    (0..a[name].len())
        .filter(|i| a[name][*i] != b[name][*i])
        .map(|i| i - base)
        .collect()
}

const DORMANT: Fields = Fields {
    tent: TOP | BOTTOM,
    solder: (1, 12_345),
    paste: (0, -777),
};

#[test]
fn unchanged_masks_keep_their_bytes_whatever_they_hold() {
    let t = Tmp::new("noop");
    let mut file = t.sample();
    for k in [R1_1, HOLE_PAD] {
        file = with_pad_fields(&file, k, DORMANT);
    }
    // one tented side of a through-hole pad, which the model does not show
    let one_side = Fields {
        tent: TOP,
        solder: (2, 40_000),
        paste: (2, CLOSED),
    };
    file = with_pad_fields(&file, SMD_PAD + 1, one_side);
    file = with_via_fields(&file, (TOP | BOTTOM, 0, 4_321));
    let all = |f: &[u8]| {
        let p = [R1_1, HOLE_PAD, SMD_PAD + 1].map(|k| pad_fields(f, k));
        (p, via_fields(f))
    };
    let before = all(&file);

    // saved twice without a change
    let once = t.save(&read(&file), &file).unwrap();
    let twice = t.save(&read(&once), &once).unwrap();
    assert!(changed(&file, &once, PADS, 0).is_empty());
    assert!(changed(&file, &twice, VIAS, 0).is_empty());

    // changed otherwise: part moved and turned, net, lock and size
    let b = edit(&file, |b| {
        let r1 = b.board().components().iter().next().unwrap().clone();
        b.rotate_component(r1.id, r1.position, 90.0);
        b.translate(r1.id, Point::new(mil(100.0), 0));
        let (hole, via) = (pad_id(b.board(), HOLE_PAD), via_id(b.board()));
        b.pad_mut(hole).unwrap().net = None;
        b.pad_mut(hole).unwrap().flags.locked = true;
        let v = b.via_mut(via).unwrap();
        v.diameter = mil(30.0);
        v.flags.locked = true;
    });
    assert_eq!(all(&t.save(&b, &file).unwrap()), before);
}

#[test]
fn changing_one_mask_of_a_pad_writes_only_that_mask() {
    let t = Tmp::new("one");
    let file = with_pad_fields(&t.sample(), SMD_PAD, DORMANT);
    let at = pad_at(&streams(&file)[PADS], SMD_PAD);

    let b = edit_pad(&file, SMD_PAD, |p| {
        p.paste_mask = Expansion::Manual(mil(-3.0))
    });
    let out = t.save(&b, &file).unwrap();
    let want = Fields {
        paste: (2, -30_000),
        ..DORMANT
    };
    assert_eq!(pad_fields(&out, SMD_PAD), want);
    let diff = changed(&file, &out, PADS, at);
    assert!(
        diff.iter().all(|o| (86..90).contains(o) || *o == 101),
        "{diff:?}"
    );

    let b = edit_pad(&file, SMD_PAD, |p| {
        p.solder_mask = Expansion::Manual(mil(4.0))
    });
    let out = t.save(&b, &file).unwrap();
    // the set bits had no meaning before and would close the pad now
    let want = Fields {
        tent: 0,
        solder: (2, 40_000),
        ..DORMANT
    };
    assert_eq!(pad_fields(&out, SMD_PAD), want);
    let diff = changed(&file, &out, PADS, at);
    assert!(
        diff.iter()
            .all(|o| *o == 1 || (90..94).contains(o) || *o == 102),
        "{diff:?}"
    );
}

#[test]
fn a_via_that_followed_the_rules_gets_both_tenting_bits_from_the_model() {
    let t = Tmp::new("via");
    let sample = t.sample();
    for (dormant, mode) in [(0, 1), (TOP | BOTTOM, 1), (TOP, 0)] {
        let file = with_via_fields(&sample, (dormant, mode, 4_321));
        for (top, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
            let bits = (u8::from(top) * TOP) | (u8::from(bottom) * BOTTOM);
            for (mask, value) in [
                (Expansion::Manual(mil(3.0)), 30_000),
                (Expansion::None, CLOSED),
            ] {
                let b = edit_via(&file, |v| {
                    v.solder_mask = mask;
                    (v.tented_top, v.tented_bottom) = (top, bottom);
                });
                let out = t.save(&b, &file).unwrap();
                assert_eq!(via_fields(&out), (bits, 2, value));
                let diff = changed(&file, &out, VIAS, 5);
                assert!(
                    diff.iter().all(|o| [1, 66].contains(o)
                        || (54..58).contains(o)
                        || (242..246).contains(o)),
                    "{diff:?}"
                );
                let back = read(&out);
                let v = back.vias().iter().next().unwrap();
                assert_eq!(
                    (v.solder_mask, v.tented_top, v.tented_bottom),
                    (mask, top, bottom)
                );
            }
        }
    }
}

#[test]
fn tenting_of_a_manual_via_changes_only_its_bits() {
    let t = Tmp::new("viatent");
    let file = with_via_fields(&t.sample(), (TOP, 2, 30_000));
    let b = edit_via(&file, |v| (v.tented_top, v.tented_bottom) = (false, true));
    let out = t.save(&b, &file).unwrap();
    assert_eq!(via_fields(&out), (BOTTOM, 2, 30_000));
    assert_eq!(changed(&file, &out, VIAS, 5), [1]);
}

#[test]
fn a_pad_given_back_to_the_rules_stores_their_values() {
    let t = Tmp::new("back");
    let sample = t.sample();
    for k in [R1_1, HOLE_PAD, SMD_PAD] {
        for value in [40_000, CLOSED] {
            let start = Fields {
                tent: 0,
                solder: (2, value),
                paste: (2, value),
            };
            let file = with_pad_fields(&sample, k, start);
            let b = edit_pad(&file, k, |p| p.solder_mask = Expansion::FromRules);
            let out = t.save(&b, &file).unwrap();
            assert_eq!(
                pad_fields(&out, k),
                Fields {
                    solder: (1, 40_000),
                    ..start
                }
            );
            let b = edit_pad(&out, k, |p| p.paste_mask = Expansion::FromRules);
            let out = t.save(&b, &out).unwrap();
            let p = read(&out).pads().iter().nth(k).unwrap().clone();
            assert_eq!(
                (p.solder_mask, p.paste_mask),
                (Expansion::FromRules, Expansion::FromRules)
            );
        }
    }
}

/// The bytes the reference tool writes (measured, 4 mil solder-mask rule): mode 1, the rule's value on both sides,
/// no separate bottom value, no tenting bit – as a via that never had a mask of its own.
#[test]
fn a_via_given_back_to_the_rules_stores_their_values() {
    let t = Tmp::new("viaback");
    let sample = t.sample();
    for start in [(TOP | BOTTOM, 2, 30_000), (TOP, 2, CLOSED)] {
        let file = with_stream(&with_via_fields(&sample, start), VIAS, |d| {
            d[5 + 241] = 1;
            d[5 + 242..5 + 246].copy_from_slice(&50_000i32.to_le_bytes());
        });
        let b = edit_via(&file, |v| {
            v.solder_mask = Expansion::FromRules;
            (v.tented_top, v.tented_bottom) = (false, false);
        });
        let out = t.save(&b, &file).unwrap();
        assert_eq!(via_fields(&out), (0, 1, 40_000));
        let d = streams(&out).remove(VIAS).unwrap();
        assert_eq!((d[5 + 241], i32_at(&d, 5 + 242)), (0, 40_000));
    }
}

/// A value of its own for the bottom side (flag byte and i32) is replaced with the mask, and only then.
#[test]
fn a_new_mask_counts_for_both_sides() {
    let t = Tmp::new("sides");
    // the via and a through-hole pad: 3 mil on top, 5 mil on the bottom; the pad record as long as the tool's own
    let mut at = 0;
    let split = |d: &mut [u8], at: usize| {
        d[at] = 1;
        d[at + 1..at + 5].copy_from_slice(&50_000i32.to_le_bytes());
    };
    let manual = Fields {
        tent: 0,
        solder: (2, 30_000),
        paste: (0, 0),
    };
    let file = with_via_fields(
        &with_pad_fields(&t.sample(), HOLE_PAD, manual),
        (0, 2, 30_000),
    );
    let file = with_stream(&file, VIAS, |d| split(d, 5 + 241));
    let file = with_stream(&file, PADS, |d| {
        let g = pad_at(d, HOLE_PAD);
        d.splice(g + 103..g + 103, [0; 99]);
        d[g - 4..g].copy_from_slice(&202u32.to_le_bytes());
        split(d, g + 120);
        at = g + 120;
    });
    let sides = |f: &[u8]| {
        let s = streams(f);
        let of = |d: &[u8], at: usize| (d[at], i32_at(d, at + 1));
        (of(&s[PADS], at), of(&s[VIAS], 5 + 241))
    };
    let b = edit(&file, |b| {
        let (pad, via) = (pad_id(b.board(), HOLE_PAD), via_id(b.board()));
        b.pad_mut(pad).unwrap().paste_mask = Expansion::None;
        b.via_mut(via).unwrap().tented_top = true;
    });
    assert_eq!(
        sides(&t.save(&b, &file).unwrap()),
        ((1, 50_000), (1, 50_000))
    );
    let b = edit(&file, |b| {
        let (pad, via) = (pad_id(b.board(), HOLE_PAD), via_id(b.board()));
        b.pad_mut(pad).unwrap().solder_mask = Expansion::Manual(mil(2.0));
        b.via_mut(via).unwrap().solder_mask = Expansion::Manual(mil(-1.0));
    });
    assert_eq!(
        sides(&t.save(&b, &file).unwrap()),
        ((0, 20_000), (0, -10_000))
    );
}

#[test]
fn a_mask_the_file_cannot_hold_is_refused_and_the_file_stays() {
    let t = Tmp::new("refuse");
    let sample = t.sample();
    // a pad closed without the manual mode
    let closed = Fields {
        solder: (0, CLOSED),
        ..DORMANT
    };
    let file = with_pad_fields(&sample, SMD_PAD, closed);
    let b = edit_pad(&file, SMD_PAD, |p| p.solder_mask = Expansion::FromRules);
    assert!(t.save(&b, &file).unwrap_err().contains("back to the rules"));
    // between two file units, "no opening" as a number, outside the range
    for v in [
        mil(1.0) + 1,
        i64::from(CLOSED) * 254,
        mil(300_000.0),
        i64::MAX,
        i64::MIN,
    ] {
        let m = Expansion::Manual(v);
        for b in [
            edit_pad(&sample, SMD_PAD, |p| p.solder_mask = m),
            edit_pad(&sample, SMD_PAD, |p| p.paste_mask = m),
            edit_via(&sample, |x| x.solder_mask = m),
        ] {
            assert!(
                t.save(&b, &sample).unwrap_err().contains("mask expansion"),
                "{v}"
            );
        }
    }
    // records too short for the settings
    let file = with_stream(&sample, VIAS, |d| {
        d.truncate(5 + 66);
        d[1..5].copy_from_slice(&66u32.to_le_bytes());
    });
    let b = edit_via(&file, |v| v.solder_mask = Expansion::None);
    assert!(t.save(&b, &file).unwrap_err().contains("no place"));
    let file = with_stream(&sample, PADS, |d| {
        let g = pad_at(d, SMD_PAD);
        let n = i32_at(d, g - 4) as usize;
        d.drain(g + 102..g + n);
        d[g - 4..g].copy_from_slice(&102u32.to_le_bytes());
    });
    let b = edit_pad(&file, SMD_PAD, |p| p.paste_mask = Expansion::None);
    assert!(t.save(&b, &file).unwrap_err().contains("no place"));
}

#[test]
fn opening_a_tented_pad_clears_the_side_it_has() {
    let t = Tmp::new("open");
    let sample = t.sample();
    let manual = |tent| Fields {
        tent,
        solder: (2, 40_000),
        paste: (0, 0),
    };
    let both = TOP | BOTTOM;
    for (k, tent, left) in [
        (HOLE_PAD, both, 0),
        (SMD_PAD, both, BOTTOM),
        (SMD_PAD, TOP, 0),
    ] {
        let file = with_pad_fields(&sample, k, manual(tent));
        assert_eq!(
            read(&file).pads().iter().nth(k).unwrap().solder_mask,
            Expansion::None
        );
        let b = edit_pad(&file, k, |p| p.solder_mask = Expansion::Manual(mil(4.0)));
        assert_eq!(pad_fields(&t.save(&b, &file).unwrap(), k), manual(left));
    }
    // a through-hole pad tented on one side: the model shows an open pad, so a new value leaves that side tented
    for tent in [TOP, BOTTOM] {
        let file = with_pad_fields(&sample, HOLE_PAD, manual(tent));
        let b = edit_pad(&file, HOLE_PAD, |p| {
            p.solder_mask = Expansion::Manual(mil(5.0))
        });
        let want = Fields {
            solder: (2, 50_000),
            ..manual(tent)
        };
        assert_eq!(pad_fields(&t.save(&b, &file).unwrap(), HOLE_PAD), want);
    }
}

#[test]
fn masks_change_together_with_a_flip_and_other_edits() {
    let t = Tmp::new("flip");
    // R1's first pad is tented by its bit, its second pad follows the rules
    let tented = Fields {
        tent: TOP,
        solder: (2, 40_000),
        paste: (0, 0),
    };
    let file = with_pad_fields(&t.sample(), R1_1, tented);
    let flip = |b: &mut BoardBuilder| {
        let r1 = b.board().components().iter().next().unwrap().clone();
        assert!(b.flip_component(r1.id, r1.position.x));
        b.translate(r1.id, Point::new(0, mil(50.0)));
    };
    // the flip alone takes the tented side with it – and back
    let out = t.save(&edit(&file, flip), &file).unwrap();
    assert_eq!(
        pad_fields(&out, R1_1),
        Fields {
            tent: BOTTOM,
            ..tented
        }
    );
    let again = t.save(&edit(&out, flip), &out).unwrap();
    assert_eq!(pad_fields(&again, R1_1), tented);

    let b = edit(&file, |b| {
        flip(b);
        let (p1, p2) = (pad_id(b.board(), R1_1), pad_id(b.board(), R1_1 + 1));
        b.pad_mut(p1).unwrap().solder_mask = Expansion::Manual(mil(2.0));
        b.pad_mut(p2).unwrap().solder_mask = Expansion::None;
        b.pad_mut(p2).unwrap().paste_mask = Expansion::Manual(mil(-1.0));
        let (hole, via) = (pad_id(b.board(), HOLE_PAD), via_id(b.board()));
        let p = b.pad_mut(hole).unwrap();
        (p.net, p.solder_mask, p.paste_mask) = (None, Expansion::None, Expansion::None);
        p.flags.locked = true;
        let v = b.via_mut(via).unwrap();
        v.position.x += mil(20.0);
        (v.net, v.diameter, v.hole) = (None, mil(30.0), mil(15.0));
        v.flags.locked = true;
        (v.solder_mask, v.tented_top) = (Expansion::Manual(mil(1.0)), true);
    });
    let out = t.save(&b, &file).unwrap();
    assert_eq!(
        pad_fields(&out, R1_1),
        Fields {
            tent: 0,
            solder: (2, 20_000),
            ..tented
        }
    );
    let back = read(&out);
    assert!(back.pads().iter().eq(b.pads().iter()));
    assert!(back.vias().iter().eq(b.vias().iter()));
}

#[test]
fn a_mask_closed_by_the_rule_is_not_a_setting_of_the_pad() {
    let t = Tmp::new("rule");
    let sample = t.sample();
    // a new rule that tents both sides of everything
    let tent_rule = |b: &mut BoardBuilder| {
        let raw = "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
            SCOPE2EXPRESSION=All|NAME=Tent|ENABLED=TRUE|PRIORITY=1|EXPANSION=4mil|ISTENTINGTOP=TRUE";
        let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
        let kv = kv.map(|(k, v)| (k.to_string(), v.to_string())).collect();
        b.add_rule_record(Some(13), kv);
        b.refresh_rule_tenting();
    };
    let manual = Fields {
        tent: 0,
        solder: (2, 40_000),
        paste: (0, 0),
    };
    let file = with_pad_fields(&sample, SMD_PAD, manual);
    // the rule changes and one pad is given back to it in the same save
    let b = edit(&file, |b| {
        let id = pad_id(b.board(), SMD_PAD);
        b.pad_mut(id).unwrap().solder_mask = Expansion::FromRules;
        tent_rule(b);
    });
    let out = t.save(&b, &file).unwrap();
    assert_eq!(
        pad_fields(&out, SMD_PAD),
        Fields {
            solder: (1, 40_000),
            ..manual
        }
    );
    assert_eq!(pad_fields(&out, HOLE_PAD), pad_fields(&file, HOLE_PAD));
    assert_eq!(via_fields(&out), via_fields(&file));
    assert!(read(&out)
        .pads()
        .iter()
        .all(|p| p.solder_mask == Expansion::None));
    // an opening of its own next to the closing rule
    let b = edit_pad(&out, HOLE_PAD, |p| p.solder_mask = Expansion::Manual(0));
    let out = t.save(&b, &out).unwrap();
    let open: Vec<_> = read(&out).pads().iter().map(|p| p.solder_mask).collect();
    assert_eq!(open.iter().filter(|m| **m != Expansion::None).count(), 1);
    assert_eq!(open[HOLE_PAD], Expansion::Manual(0));

    // the same pad in one session: manual, saved, then closed – that is the pad's own setting, not the rule's
    let hole = pad_id(&b, HOLE_PAD);
    let mut session = BoardBuilder::from_board(b);
    session.pad_mut(hole).unwrap().solder_mask = Expansion::None;
    let out = t.save(&session.build(), &out).unwrap();
    assert_eq!(pad_fields(&out, HOLE_PAD).solder, (2, CLOSED));
    // it stays closed when the rule no longer tents
    let b = edit(&out, |b| {
        let rule = b.board().rules().iter().find(|r| r.name == "Tent");
        let id = rule.unwrap().id;
        assert!(b.set_rule_param(id, "ISTENTINGTOP", "FALSE"));
        b.refresh_rule_tenting();
    });
    let masks: Vec<_> = b.pads().iter().map(|p| p.solder_mask).collect();
    assert_eq!(masks[HOLE_PAD], Expansion::None);
    assert_eq!(masks[SMD_PAD], Expansion::FromRules);
    let back = read(&t.save(&b, &out).unwrap());
    assert!(back.pads().iter().map(|p| p.solder_mask).eq(masks));
}

#[test]
fn via_masks_of_a_library_footprint_are_saved() {
    let t = Tmp::new("lib");
    let f = t.0.join("body.PcbLib");
    tr_io_refeda::sample::write_sample_body_pcblib(&f).unwrap();
    let lib = std::fs::read(&f).unwrap();
    let fps = read_pcblib_bytes(&lib).unwrap();
    let fp = fps.iter().find(|x| !x.board.vias().is_empty()).unwrap();
    for (mask, top, bottom) in [
        // the via's record has both tenting bits set, without a meaning so far
        (Expansion::Manual(mil(2.0)), false, false),
        (Expansion::None, false, true),
    ] {
        let mut b = BoardBuilder::from_board(fp.board.clone());
        let (via, pad) = (via_id(b.board()), pad_id(b.board(), 0));
        let v = b.via_mut(via).unwrap();
        (v.solder_mask, v.tented_top, v.tented_bottom) = (mask, top, bottom);
        b.pad_mut(pad).unwrap().paste_mask = Expansion::None;
        let edited = b.build();
        let out = t.0.join("out.PcbLib");
        write_pcblib_footprint(&lib, fp, &edited, &out).unwrap();
        let back = read_pcblib_bytes(&std::fs::read(&out).unwrap()).unwrap();
        let got = &back.iter().find(|x| x.name == fp.name).unwrap().board;
        assert!(got.vias().iter().eq(edited.vias().iter()));
        assert!(got.pads().iter().eq(edited.pads().iter()));
        // the other footprints of the library as they were
        for o in fps.iter().filter(|x| x.name != fp.name) {
            let s = |d: &[u8]| streams(d).remove(&format!("{}/Data", o.storage));
            assert_eq!(s(&std::fs::read(&out).unwrap()), s(&lib), "{}", o.name);
        }
    }
}
