//! Writer v7 (Q-043 spec §2.3) – the `Polygons6` records of edited polygon pours, patched key by key; Q-121: the
//! third Pour Over state and shelve / restore in the form measured in RefEDA (N-051); Q-121 part 2: hatched and
//! outline-only pours – HATCHSTYLE / TRACKWIDTH / GRIDSIZE and their copper as tracks carrying the polygon index
//! (hatch tracks head flags 0x000C, border tracks 0x000E; N-051, measured). Part of `pcbwrite`.
use super::*;
use tr_model::Board;

/// `POUROVERSTYLE` of a Pour Over state (N-051, measured in RefEDA: the values 0 / 1 / 2, POUROVER=TRUE only with 1;
/// corpus pairs POUROVER=TRUE ↔ 1, FALSE ↔ 2); the labels are measured too (Q-440): 0 = Don't Pour Over Same Net
/// Objects, 1 = All Same Net Objects, 2 = Same Net Polygons Only.
pub(super) fn pour_over_style(v: tr_model::PourOver) -> u8 {
    match v {
        tr_model::PourOver::Nothing => 0,
        tr_model::PourOver::AllSameNetObjects => 1,
        tr_model::PourOver::SameNetPolygonsOnly => 2,
    }
}

/// `edited` with the copper of `pours` as its new records hold it: outer rings clockwise, holes counter-clockwise
/// (`region_rings` turns the others). `None` when every ring runs that way.
pub(super) fn fills_as_written<'a>(
    edited: &Board,
    pours: impl Iterator<Item = &'a tr_model::PolygonId>,
) -> Option<Board> {
    let mut turned = None;
    for &id in pours {
        let Some(fill) = edited.polygon(id).and_then(|p| p.fill.as_ref()) else {
            continue;
        };
        let written: Vec<_> = (fill.iter())
            .map(|s| tr_model::Shape {
                outer: s.outer.cw(),
                holes: s.holes.iter().map(|h| h.ccw()).collect(),
            })
            .collect();
        if written != *fill {
            let board = turned.get_or_insert_with(|| BoardBuilder::from_board(edited.clone()));
            if let Some(p) = board.polygon_mut(id) {
                p.fill = Some(written);
            }
        }
    }
    turned.map(BoardBuilder::build)
}

/// Q-440: `RESTORENET` of the shelved pours is the NAME of their net (measured: `SHELVED=TRUE|RESTORELAYER=TOP|
/// RESTORENET=N1`, the index in `NET` stays). `data`: the finished `Polygons6` records, those of the file first (deleted
/// ones dropped), then `added`. Written where the pour is new, was shelved, changed its net or its net was renamed;
/// every other record keeps its bytes. What the reference tool restores after a rename is UNVERIFIED. Returns the
/// number of changed records.
pub(super) fn write_restore_nets(
    data: &mut Vec<u8>,
    added: &[tr_model::PolygonId],
    orig: &Board,
    edited: &Board,
) -> crate::Result<usize> {
    let net_name = |b: &Board, p: &tr_model::Polygon| {
        p.net
            .and_then(|n| b.nets().get(n))
            .map(|n| n.name.clone())
            .unwrap_or_default()
    };
    let kept = orig.polygons().iter().map(|p| p.id);
    let ids: Vec<_> = kept
        .filter(|id| edited.polygon(*id).is_some())
        .chain(added.iter().copied())
        .collect();
    let mut want = std::collections::BTreeMap::new();
    for (ix, id) in ids.iter().enumerate() {
        let Some(p) = edited.polygon(*id).filter(|p| p.shelved) else {
            continue;
        };
        let name = net_name(edited, p);
        let unchanged = orig
            .polygon(*id)
            .is_some_and(|o| o.shelved && o.net == p.net && net_name(orig, o) == name);
        if !unchanged {
            want.insert(ix, name);
        }
    }
    if want.is_empty() {
        return Ok(0);
    }
    let fr = frames(data, Framing::Text);
    if fr.len() != ids.len() {
        return Err(err("the polygon records do not match the board's polygons"));
    }
    let mut out = Vec::with_capacity(data.len());
    for (ix, (a, b)) in fr.iter().enumerate() {
        let rec = &data[*a..*b];
        let Some(name) = want.get(&ix) else {
            out.extend_from_slice(rec);
            continue;
        };
        let mut body = rec.get(4..).unwrap_or_default().to_vec();
        set_restore_net(&mut body, name)?;
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
    }
    *data = out;
    Ok(want.len())
}

/// `RESTORENET=` in the single-byte text of the record; a name that text cannot hold is refused.
fn set_restore_net(body: &mut Vec<u8>, name: &str) -> crate::Result<()> {
    let bytes: Option<Vec<u8>> = name
        .chars()
        .map(|c| match c {
            '|' | '\0' | '\r' | '\n' => None,
            c => crate::records::cp1252_encode(c),
        })
        .collect();
    let bytes = bytes.ok_or_else(|| {
        err(format!(
            "the net name {name} of a shelved polygon pour cannot be stored in the board file"
        ))
    })?;
    remove_key(body, "%UTF8%RESTORENET"); // a copy of the old name would win on reading
    set_or_add_key(body, "RESTORENET", "");
    let pat = b"|RESTORENET=";
    if let Some(at) = body.windows(pat.len()).position(|w| w == pat) {
        let at = at + pat.len();
        body.splice(at..at, bytes);
    }
    Ok(())
}

/// Writer v7 (Q-043 spec §2.3): the `Polygons6` records of edited pours, patched in place – only the keys whose
/// model value differs from the file's are touched (vertex series, LAYER, NET, NAME, POURINDEX, POUROVER +
/// POUROVERSTYLE, REMOVEDEAD, REMOVEISLANDSBYAREA + AREATHRESHOLD, REMOVENECKS + NECKWIDTHTHRESHOLD,
/// ARCRESOLUTION, LOCKED, IGNOREVIOLATIONS, AUTONAME); every other key keeps its bytes and its place. `mods`: file polygon index → polygon.
pub(super) fn patch_polygon_records(
    data: &mut Vec<u8>,
    mods: &std::collections::BTreeMap<u16, tr_model::PolygonId>,
    orig: &Board,
    edited: &Board,
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<()> {
    let tf = |b: bool| if b { "TRUE" } else { "FALSE" };
    let fr = frames(data, Framing::Text);
    let mut out = Vec::with_capacity(data.len());
    for (ix, (a, b)) in fr.iter().enumerate() {
        let rec = &data[*a..*b];
        let Some(pid) = u16::try_from(ix).ok().and_then(|i| mods.get(&i)) else {
            out.extend_from_slice(rec);
            continue;
        };
        let (o, p) = (
            orig.polygon(*pid).expect("polygon of the file"),
            edited.polygon(*pid).expect("edited polygon"),
        );
        let mut body = rec[4..].to_vec();
        if o.outline != p.outline {
            body = with_outline_series(&body, &outline_series(&p.outline)?)?;
        }
        if o.layer != p.layer {
            let layer = crate::pcbdoc::layer_id(p.layer, &map.copper)
                .ok_or_else(|| err(format!("layer {:?} cannot be written", p.layer)))?;
            let lname = v7_layer_name(layer)
                .ok_or_else(|| err(format!("layer {:?} has no V7 name", p.layer)))?;
            set_key(&mut body, "LAYER", |_| lname.clone())?;
        }
        if o.net != p.net {
            match p.net {
                Some(_) => {
                    let n = net_index(p.net, map)?;
                    set_or_add_key(&mut body, "NET", &n.to_string());
                }
                None => remove_key(&mut body, "NET"),
            }
        }
        if o.name != p.name {
            remove_key(&mut body, "%UTF8%NAME"); // a copy of the old name would win on reading
            set_or_add_key(&mut body, "NAME", &crate::polygon_name::encode(&p.name)?);
        }
        let (so, sp) = (&o.settings, &p.settings);
        if so.priority != sp.priority {
            set_or_add_key(&mut body, "POURINDEX", &sp.priority.to_string());
        }
        if so.pour_over() != sp.pour_over() {
            set_or_add_key(&mut body, "POUROVER", tf(sp.pour_over_same_net));
            let style = pour_over_style(sp.pour_over()).to_string();
            if sp.pour_over() == tr_model::PourOver::Nothing {
                // the third state lives only in POUROVERSTYLE (N-051)
                set_or_add_key(&mut body, "POUROVERSTYLE", &style);
            } else {
                // kept in step when the record has the key (a record without it reads by POUROVER alone)
                let _ = set_key(&mut body, "POUROVERSTYLE", |_| style.clone());
            }
        }
        if o.shelved != p.shelved || (p.shelved && o.layer != p.layer) {
            // N-051 (measured): shelved = SHELVED=TRUE + RESTORELAYER = the layer, LAYER unchanged (RESTORENET:
            // `write_restore_nets`); not shelved = SHELVED=FALSE + RESTORELAYER=UNKNOWN + RESTORENET empty
            set_or_add_key(&mut body, "SHELVED", tf(p.shelved));
            let restore = if p.shelved {
                let layer = crate::pcbdoc::layer_id(p.layer, &map.copper)
                    .ok_or_else(|| err(format!("layer {:?} cannot be written", p.layer)))?;
                v7_layer_name(layer)
                    .ok_or_else(|| err(format!("layer {:?} has no V7 name", p.layer)))?
            } else {
                "UNKNOWN".to_string()
            };
            set_or_add_key(&mut body, "RESTORELAYER", &restore);
            if !p.shelved {
                remove_key(&mut body, "%UTF8%RESTORENET");
                let _ = set_key(&mut body, "RESTORENET", |_| String::new());
            }
        }
        if so.remove_dead_copper != sp.remove_dead_copper {
            set_or_add_key(&mut body, "REMOVEDEAD", tf(sp.remove_dead_copper));
        }
        if so.min_island_area != sp.min_island_area {
            set_or_add_key(
                &mut body,
                "REMOVEISLANDSBYAREA",
                tf(sp.min_island_area > 0.0),
            );
            if sp.min_island_area > 0.0 {
                let v = sp.min_island_area / (254.0 * 254.0);
                let t = format!("{v:.6}");
                if t.parse::<f64>().unwrap_or(0.0) * 254.0 * 254.0 != sp.min_island_area {
                    return Err(err("this island area threshold cannot be stored exactly"));
                }
                set_or_add_key(&mut body, "AREATHRESHOLD", &t);
            }
        }
        if so.min_neck != sp.min_neck {
            set_or_add_key(&mut body, "REMOVENECKS", tf(sp.min_neck > 0));
            if sp.min_neck > 0 {
                set_or_add_key(&mut body, "NECKWIDTHTHRESHOLD", &mil_text(sp.min_neck));
            }
        }
        if sp.neck_from_rule && sp.min_neck <= 0 {
            return Err(err(
                "Remove Necks with Obey Rules needs a neck width above 0 to be saved",
            ));
        }
        if so.neck_from_rule != sp.neck_from_rule {
            // "Obey Rules" of Remove Necks: the corpus has the key as TRUE or not at all (Q-099 spec §2)
            if sp.neck_from_rule {
                set_or_add_key(&mut body, "NECKWIDTHFROMRULE", "TRUE");
            } else {
                remove_key(&mut body, "NECKWIDTHFROMRULE");
            }
        }
        if so.arc_tolerance != sp.arc_tolerance {
            set_or_add_key(&mut body, "ARCRESOLUTION", &mil_text(sp.arc_tolerance));
        }
        if so.outline_width != sp.outline_width {
            // the track width of the pour's lattice / outline band (kept by a solid pour for its other fill modes)
            set_or_add_key(&mut body, "TRACKWIDTH", &mil_text(sp.outline_width));
        }
        if so.fill != sp.fill {
            // Q-121 (N-051, measured): the fill mode; a lattice also has its track width and grid
            let (style, tw, grid) = hatch_keys(sp);
            set_or_add_key(&mut body, "HATCHSTYLE", style);
            set_or_add_key(&mut body, "TRACKWIDTH", &mil_text(tw));
            if let Some(g) = grid {
                set_or_add_key(&mut body, "GRIDSIZE", &mil_text(g));
            }
        }
        if o.flags.locked != p.flags.locked {
            set_or_add_key(&mut body, "LOCKED", tf(p.flags.locked));
        }
        if o.ignore_violations != p.ignore_violations {
            set_or_add_key(&mut body, "IGNOREVIOLATIONS", tf(p.ignore_violations));
        }
        if o.auto_name != p.auto_name {
            // the corpus has the key only where it is TRUE (spec §11a): switched off = the key leaves
            if p.auto_name {
                set_or_add_key(&mut body, "AUTONAME", "TRUE");
            } else {
                remove_key(&mut body, "AUTONAME");
            }
        }
        let mut r = vec![0u8; 4];
        r.extend_from_slice(&body);
        refresh_len(&mut r, Framing::Text);
        out.extend_from_slice(&r);
    }
    *data = out;
    Ok(())
}

/// `HATCHSTYLE`, `TRACKWIDTH` and `GRIDSIZE` (a lattice only) of a pour's fill mode – the words measured in RefEDA
/// (N-051: 90Degree, 45Degree, Vertical, Horizontal, None = outline only, Solid). The reader takes TRACKWIDTH as the
/// lattice's track width and as the outline width alike.
pub(super) fn hatch_keys(s: &tr_model::PourSettings) -> (&'static str, Coord, Option<Coord>) {
    use tr_model::{HatchLines, PourFill};
    match s.fill {
        PourFill::Solid => ("Solid", s.outline_width, None),
        PourFill::None => ("None", s.outline_width, None),
        PourFill::Hatched {
            track_width,
            grid,
            hatch_45,
            lines,
        } => {
            let style = match lines {
                HatchLines::Horizontal => "Horizontal",
                HatchLines::Vertical => "Vertical",
                HatchLines::Both if hatch_45 => "45Degree",
                HatchLines::Both => "90Degree",
            };
            (style, track_width, Some(grid))
        }
    }
}

/// Q-121: a hatched / outline-only pour keeps its copper in the file as tracks carrying its polygon index (N-051) –
/// the board handed to the writer holds that copper as such tracks ([`tr_model::Track::pour`]) and no poured areas.
pub(super) fn hatch_fill_as_tracks(p: &tr_model::Polygon) -> crate::Result<()> {
    let poured = p.fill.as_ref().is_some_and(|f| !f.is_empty());
    match p.settings.fill {
        tr_model::PourFill::Solid => Ok(()),
        _ if poured => Err(err(
            "a hatched / outline-only pour is saved with its copper as tracks – this board holds it as areas",
        )),
        tr_model::PourFill::Hatched { track_width, .. } if track_width != p.settings.outline_width => {
            // one TRACKWIDTH holds both (the reader gives both the same value)
            Err(err(
                "a hatched pour is saved with one track width – its outline width differs",
            ))
        }
        _ => Ok(()),
    }
}

/// Q-121: an added track that is copper of a pour (`polygon_fill` + `pour`) is written with the polygon index when
/// its pour is a hatched / outline-only copper pour of the board on the track's layer and net; `Ok(false)` for a
/// fill track without a pour (refused by the caller).
pub(super) fn pour_track_ok(t: &tr_model::Track, e: &Board) -> crate::Result<bool> {
    let Some(pid) = t.pour else { return Ok(false) };
    let Some(p) = e.polygon(pid) else {
        return Err(err(
            "a hatch track names a polygon pour the board does not have",
        ));
    };
    if matches!(p.settings.fill, tr_model::PourFill::Solid) {
        return Err(err(
            "a solid pour keeps its copper as regions, not as tracks",
        ));
    }
    if p.layer != t.layer || p.net != t.net {
        return Err(err(
            "a hatch track must have the layer and the net of its pour",
        ));
    }
    Ok(true)
}

/// Q-121: a deleted fill track may leave when it is copper of a pour of the original board `orig`: the pour is saved
/// with new copper (or none) in its place, or it is deleted together with its tracks (part 3).
pub(super) fn pour_track_leaves(t: &tr_model::Track, orig: &Board) -> bool {
    t.pour.is_some_and(|p| orig.polygon(p).is_some())
}

/// Q-121: the head of a new `Tracks6` record (`type u8 | u32 len | layer u8 | flags u16 | net u16 | polygon u16 |
/// …`): the polygon index = the record index of the track's pour in `Polygons6` (N-051: NOT POURINDEX; added pours
/// are appended in board order), 0xffff for a free track; head flag 0x0002 for a pour's border track.
pub(super) fn pour_track_head(
    r: &mut [u8],
    t: &tr_model::Track,
    edited: &Board,
    polygons_deleted: bool,
) -> crate::Result<()> {
    if r.len() < 12 {
        return Err(err("track record too short"));
    }
    let ix = match t.pour {
        None => 0xffff,
        Some(_) if polygons_deleted => {
            return Err(err(
                "a deleted polygon pour renumbers the pours – save the deletion first, then the new hatch",
            ))
        }
        Some(pid) => edited
            .polygons()
            .iter()
            .position(|q| q.id == pid)
            .and_then(|k| u16::try_from(k).ok())
            .filter(|k| *k != 0xffff)
            .ok_or_else(|| err("the pour of a hatch track has no polygon number"))?,
    };
    r[10..12].copy_from_slice(&ix.to_le_bytes());
    let mut f = u16::from_le_bytes([r[6], r[7]]) & !crate::pcbdoc::POUR_OUTLINE_FLAG;
    if t.pour.is_some() && t.flags.pour_outline {
        f |= crate::pcbdoc::POUR_OUTLINE_FLAG;
    }
    r[6..8].copy_from_slice(&f.to_le_bytes());
    Ok(())
}
