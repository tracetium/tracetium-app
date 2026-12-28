//! PcbDoc writer: the records of added components – a copy of a component of the file or one placed from a library
//! footprint: the component record itself, its parts and their entries in the side streams, unique ids.
//! A child module of `pcbwrite` (G23 split); it uses the writer's record helpers.

use super::*;

/// RefEDA's number of a component type (see `ComponentKind::from_code`).
fn kind_code(k: tr_model::ComponentKind) -> u8 {
    use tr_model::ComponentKind as K;
    match k {
        K::Standard => 0,
        K::Mechanical => 1,
        K::Graphical => 2,
        K::NetTie => 3,
        K::NetTieNoBom => 4,
        K::StandardNoBom => 5,
        K::Jumper => 6,
    }
}

/// The keys of a `Components6` record that say what the model says about added component `comp` (both a copy of a
/// file record and a new record get them): footprint, height, lock, component type, the schematic source and the
/// show designator / comment switches. `SOURCEDESCRIPTION` exists only while the component has a description (the
/// reader makes the `Description` parameter from the key's presence).
fn component_model_keys(t: &mut Vec<u8>, comp: &tr_model::Component, uid: &str, e: &Board) {
    let src = comp
        .parameters
        .get("SourceDesignator")
        .cloned()
        .unwrap_or_else(|| comp.designator.clone());
    let link = comp.source.clone().unwrap_or_default();
    let shown = |role: tr_model::TextRole| {
        !e.texts()
            .iter()
            .any(|x| x.component == Some(comp.id) && x.role == role && x.hidden)
    };
    let tf = |b: bool| if b { "TRUE" } else { "FALSE" };
    set_or_add_key(t, "PATTERN", &comp.footprint);
    set_or_add_key(t, "HEIGHT", &mil_text(comp.height));
    set_or_add_key(t, "LOCKED", tf(comp.locked));
    set_or_add_key(t, "NAMEON", tf(shown(tr_model::TextRole::Designator)));
    set_or_add_key(t, "COMMENTON", tf(shown(tr_model::TextRole::Comment)));
    set_or_add_key(t, "SOURCEDESIGNATOR", &src);
    set_or_add_key(t, "SOURCEUNIQUEID", &link.unique_id);
    set_or_add_key(t, "SOURCEHIERARCHICALPATH", &link.hierarchical_path);
    set_or_add_key(t, "SOURCEFOOTPRINTLIBRARY", &comp.library);
    set_or_add_key(t, "SOURCECOMPONENTLIBRARY", &link.component_library);
    set_or_add_key(
        t,
        "SOURCELIBREFERENCE",
        comp.parameters
            .get("LibReference")
            .map_or("", |s| s.as_str()),
    );
    match comp.parameters.get("Description") {
        Some(d) => set_or_add_key(t, "SOURCEDESCRIPTION", d),
        None => remove_key_any_case(t, "SOURCEDESCRIPTION"),
    }
    let code = kind_code(comp.kind);
    set_or_add_key(
        t,
        "COMPONENTKIND",
        &(if code <= 4 { code } else { 0 }).to_string(),
    );
    set_or_add_key(t, "COMPONENTKINDVERSION2", &code.to_string());
    remove_key_any_case(t, "COMPONENTKINDVERSION3");
    set_or_add_key(t, "UNIQUEID", uid);
}

/// Drop `|KEY=value` from a `|K=V|…` record text, whatever the case of the key.
fn remove_key_any_case(text: &mut Vec<u8>, key: &str) {
    let pat = format!("|{key}=");
    let Some(at) = text
        .windows(pat.len())
        .position(|w| w.eq_ignore_ascii_case(pat.as_bytes()))
    else {
        return;
    };
    let end = text[at + 1..]
        .iter()
        .position(|b| *b == b'|' || *b == 0)
        .map_or(text.len(), |p| at + 1 + p);
    text.drain(at..end);
}

/// `Components6` record of a component placed from a library footprint (no record of the file to copy): the key
/// names of the reference files' component records with the model's values; no vault / item link, not in a union.
/// What the reference tool makes of a record written this way is UNVERIFIED (no oracle lane).
pub(super) fn new_component_record(c: &CloneSet, e: &Board) -> crate::Result<Vec<u8>> {
    let comp = e
        .component(c.id)
        .ok_or_else(|| err("added component missing"))?;
    for v in [&comp.designator, &comp.footprint, &comp.library] {
        if v.contains('|') || v.contains('\0') {
            return Err(err("a component's names may not contain '|'"));
        }
    }
    let layer = match comp.side {
        tr_model::Side::Top => "TOP",
        tr_model::Side::Bottom => "BOTTOM",
    };
    let mut t: Vec<u8> = format!(
        "|SELECTION=FALSE|LAYER={layer}|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|PRIMITIVELOCK=TRUE|X={}|Y={}|PATTERN=|NAMEON=TRUE|COMMENTON=FALSE|GROUPNUM=0|COUNT=0|ROTATION={}|HEIGHT=0mil|NAMEAUTOPOSITION=0|COMMENTAUTOPOSITION=0|SOURCEDESIGNATOR=|SOURCEUNIQUEID=|SOURCEHIERARCHICALPATH=|SOURCEFOOTPRINTLIBRARY=|SOURCECOMPONENTLIBRARY=|SOURCELIBREFERENCE=|FOOTPRINTDESCRIPTION=|CHANNELOFFSET=0|JUMPERSVISIBLE=TRUE|COMPONENTKIND=0|COMPONENTKINDVERSION2=0|UNIQUEID=",
        mil_text(comp.position.x),
        mil_text(comp.position.y),
        rot_text(comp.rotation),
    )
    .chars()
    .map(|ch| u8::try_from(ch as u32).unwrap_or(b'?'))
    .collect();
    t.push(0);
    component_model_keys(&mut t, comp, &c.uid, e);
    let mut r = (t.len() as u32).to_le_bytes().to_vec();
    r.extend_from_slice(&t);
    Ok(r)
}

/// 8 capital letters (RefEDA `UNIQUEID` form) not in `taken`.
pub(crate) fn fresh_uid(salt: u64, taken: &mut std::collections::HashSet<String>) -> String {
    let mut k = 0u64;
    loop {
        let g = fresh_guid(salt.wrapping_mul(31).wrapping_add(k));
        let s: String = g[..8].iter().map(|b| (b'A' + b % 26) as char).collect();
        if taken.insert(s.clone()) {
            return s;
        }
        k += 1;
    }
}

/// Every `UNIQUEID=` value of the text streams (components, pad unique ids, parameter groups).
pub(super) fn file_uids(streams: &[(String, Vec<u8>)]) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for (n, d) in streams {
        let key = n.trim_start_matches('/');
        if !matches!(
            key,
            "Components6/Data" | "UniqueIDPrimitiveInformation/Data" | "PrimitiveParameters/Data"
        ) {
            continue;
        }
        let t = String::from_utf8_lossy(d);
        for kv in t.split('|') {
            if let Some(v) = kv
                .strip_prefix("UNIQUEID=")
                .or_else(|| kv.strip_prefix("PRIMITIVEID="))
            {
                out.insert(v.trim_end_matches('\0').to_string());
            }
        }
    }
    out
}

/// What the records of the component copies need of the file beyond their own streams (QUEUE Q-096 phase 5):
/// * the streams of 3D bodies and vias when the file has none (41 of 549 corpus boards have no
///   `ComponentBodies6` / `ShapeBasedComponentBodies6` / `Models` storage, 27 no `Vias6`): made empty here –
///   `Data` without a record and `Header` = `u32 0`, the form of an empty stream of the other boards;
/// * the embedded models the bodies of the placed library footprints name: a model the file does not hold with
///   that id AND default rotation / dz gets ONE new `Models/Data` record (the library's record as it is – the same
///   keys in libraries and boards, 257 / 17448 records) and its data as stream `Models/<record index>`; the
///   `Models/Header` count follows. Returns whether a model was added.
pub(super) fn clone_streams(
    streams: &mut Vec<(String, Vec<u8>)>,
    clones: &[CloneSet],
    donors: &Donors,
    orig: &Board,
) -> crate::Result<bool> {
    let has = |streams: &[(String, Vec<u8>)], key: &str| {
        streams
            .iter()
            .any(|(n, _)| n.trim_start_matches('/') == key)
    };
    let ensure = |streams: &mut Vec<(String, Vec<u8>)>, storage: &str| {
        for (leaf, data) in [
            ("Data", Vec::new()),
            ("Header", 0u32.to_le_bytes().to_vec()),
        ] {
            let key = format!("{storage}/{leaf}");
            if !has(streams, &key) {
                streams.push((format!("/{key}"), data));
            }
        }
    };
    let uses = |rec: Rec| clones.iter().any(|c| c.parts.iter().any(|q| q.0 == rec));
    // every kind a placed footprint brings (Q-148: a file without an arc or a fill section took the arcs / fills
    // of a library footprint nowhere and the self-check refused the save)
    for (rec, storages) in [
        (Rec::Pads, &["Pads6"][..]),
        (Rec::Tracks, &["Tracks6"]),
        (Rec::Arcs, &["Arcs6"]),
        (Rec::Fills, &["Fills6"]),
        (Rec::Regions, &["Regions6", "ShapeBasedRegions6"]),
        (Rec::Texts, &["Texts6"]),
        (Rec::Vias, &["Vias6"]),
        (
            Rec::Bodies,
            &["ComponentBodies6", "ShapeBasedComponentBodies6"],
        ),
    ] {
        if uses(rec) {
            for s in storages {
                ensure(streams, s);
            }
        }
    }
    let used: Vec<usize> = clones
        .iter()
        .filter_map(|c| match c.tpl {
            Tpl::Donor(di) => Some(di),
            Tpl::File(_) => None,
        })
        .collect();
    let new: Vec<&DonorModel> = donors
        .models
        .iter()
        .filter(|m| m.of.iter().any(|di| used.contains(di)))
        .filter(|m| {
            !orig
                .embedded_models()
                .iter()
                .any(|x| same_model(x, &m.model))
        })
        .collect();
    if new.is_empty() {
        return Ok(false);
    }
    ensure(streams, "Models");
    let pos = |streams: &[(String, Vec<u8>)], key: &str| {
        streams
            .iter()
            .position(|(n, _)| n.trim_start_matches('/') == key)
            .ok_or_else(|| err(format!("stream {key} missing")))
    };
    let di = pos(streams, "Models/Data")?;
    let mut n = frames(&streams[di].1, Framing::Text).len();
    for m in new {
        let key = format!("Models/{n}");
        if has(streams, &key) {
            return Err(err(format!(
                "the board file has a model stream {key} without its record – the 3D model of a placed footprint is not saved"
            )));
        }
        streams[di]
            .1
            .extend_from_slice(&(m.record.len() as u32).to_le_bytes());
        streams[di].1.extend_from_slice(&m.record);
        streams.push((format!("/{key}"), m.data.clone()));
        n += 1;
    }
    let hi = pos(streams, "Models/Header")?;
    if streams[hi].1.len() < 4 {
        streams[hi].1.resize(4, 0);
    }
    streams[hi].1[0..4].copy_from_slice(&(n as u32).to_le_bytes());
    Ok(true)
}

/// Where the record of a template part is: object id → (stream, record index).
type RecOf<'a> = Box<dyn Fn(u64) -> Option<(Rec, usize)> + 'a>;

pub(super) fn clone_sets(
    orig: &Board,
    edited: &Board,
    map: &crate::pcbdoc::SourceMap,
    st: &Structure,
    streams: &[(String, Vec<u8>)],
    donors: &Donors,
) -> crate::Result<Vec<CloneSet>> {
    let mut out = Vec::new();
    if st.add_comps.is_empty() {
        return Ok(out);
    }
    let n_oc = orig.components().len();
    let mut taken = file_uids(streams);
    for (k, a) in st.add_comps.iter().enumerate() {
        // the template's parts and where each one's record is
        let (tp, rec_of): (tr_model::ComponentParts, RecOf) = match a.tpl {
            Tpl::File(ti) => {
                let tid = orig
                    .components()
                    .iter()
                    .nth(ti)
                    .ok_or_else(|| err("template component missing"))?
                    .id;
                (
                    orig.component_parts(tid),
                    Box::new(|id| map.recs.get(&id).copied()),
                )
            }
            Tpl::Donor(di) => {
                let d = &donors.list[di];
                (
                    d.parts.clone(),
                    Box::new(move |id| d.recs.get(&id).map(|(r, ix)| (*r, DONOR_BASE + ix))),
                )
            }
        };
        let (tp, cp, own) = match &a.own_texts {
            None => (tp, edited.component_parts(a.id), Vec::new()),
            Some(own) => (
                split_own_texts(&tp).0,
                split_own_texts(&edited.component_parts(a.id)).0,
                own.clone(),
            ),
        };
        let mut parts = Vec::new();
        let mut tpl_texts = HashMap::new();
        macro_rules! pair {
            ($f:ident) => {
                for (x, y) in tp.$f.iter().zip(&cp.$f) {
                    let (rec, ix) = rec_of(tr_model::ObjectId::from(x.id).0).ok_or_else(|| {
                        err("a part of the copied component has no source record")
                    })?;
                    parts.push((rec, ix, tr_model::ObjectId::from(y.id)));
                }
            };
        }
        pair!(pads);
        pair!(tracks);
        pair!(arcs);
        pair!(fills);
        pair!(regions);
        pair!(texts);
        pair!(bodies);
        pair!(vias);
        for (x, y) in tp.texts.iter().zip(&cp.texts) {
            tpl_texts.insert(y.id.0, x.text.clone());
        }
        // a new text record is a stroke text (`new_text_record`)
        for tid in &own {
            let t = edited
                .texts()
                .get(*tid)
                .ok_or_else(|| err("a string of the added component is missing"))?;
            if t.font != tr_model::Font::Stroke || t.inverted.is_some() || t.barcode.is_some() {
                return Err(err(format!(
                    "the string {:?} of an added component is not a plain stroke text – not saved yet",
                    t.text
                )));
            }
        }
        let own_texts = own;
        out.push(CloneSet {
            id: a.id,
            index: n_oc + k,
            tpl: a.tpl,
            placed: a.own_texts.is_some(),
            xf: a.xf,
            parts,
            tpl_texts,
            own_texts,
            uid: fresh_uid(a.id.0, &mut taken),
        });
    }
    Ok(out)
}

/// Net of a copied part (pads, tracks, arcs, fills, regions); `None` for kinds without a net.
pub(super) fn part_net(
    e: &Board,
    rec: Rec,
    id: tr_model::ObjectId,
) -> Option<Option<tr_model::NetId>> {
    match rec {
        Rec::Pads => e.pad(tr_model::PadId(id.0)).map(|x| x.net),
        Rec::Tracks => e.track(tr_model::TrackId(id.0)).map(|x| x.net),
        Rec::Arcs => e.arcs().get(tr_model::ArcId(id.0)).map(|x| x.net),
        Rec::Fills => e.fills().get(tr_model::FillId(id.0)).map(|x| x.net),
        Rec::Regions => e.regions().get(tr_model::RegionId(id.0)).map(|x| x.net),
        Rec::Vias => e.vias().get(tr_model::ViaId(id.0)).map(|x| x.net),
        _ => None,
    }
}

/// `Components6` record of a copy: the template's record moved, with the new `UNIQUEID`, the schematic link cut
/// (`SOURCEUNIQUEID` empty – the copy is not the schematic part of its template), `SOURCEDESIGNATOR` = the copy's
/// designator (or its kept `SourceDesignator`), not in a union.
pub(super) fn clone_component_record(
    tpl: &[u8],
    c: &CloneSet,
    e: &Board,
) -> crate::Result<Vec<u8>> {
    let mut r = tpl.to_vec();
    let lf = |id: u8| -> crate::Result<u8> { Ok(id) };
    patch_record(Rec::Components, false, &mut r, &c.xf, &lf)?;
    let comp = e
        .component(c.id)
        .ok_or_else(|| err("copied component missing"))?;
    let src = comp
        .parameters
        .get("SourceDesignator")
        .cloned()
        .unwrap_or_else(|| comp.designator.clone());
    let mut t = r[4..].to_vec();
    set_or_add_key(&mut t, "UNIQUEID", &c.uid);
    set_or_add_key(&mut t, "SOURCEDESIGNATOR", &src);
    let text = String::from_utf8_lossy(&t).to_string();
    if text.contains("|SOURCEUNIQUEID=") {
        set_or_add_key(&mut t, "SOURCEUNIQUEID", "");
    }
    if text.contains("|UNIONINDEX=") {
        set_or_add_key(&mut t, "UNIONINDEX", "0");
    }
    if c.placed {
        // placed from this footprint for another schematic part: its own library, description and link, and no
        // item / vault link of the template
        component_model_keys(&mut t, comp, &c.uid, e);
        for k in ["ITEMGUID", "ITEMREVISIONGUID", "VAULTGUID"] {
            if text.contains(&format!("|{k}=")) {
                set_or_add_key(&mut t, k, "");
            }
        }
    }
    r.truncate(4);
    r.extend_from_slice(&t);
    refresh_len(&mut r, Framing::Text);
    Ok(r)
}

/// Side records of added free pads (QUEUE Q-071, Place › Pad on a board): one `UniqueIDPrimitiveInformation` entry per
/// pad (`|PRIMITIVEINDEX=<pad>|PRIMITIVEOBJECTID=Pad|UNIQUEID=<8 new letters>` – the form of the file's first pad
/// entry; every pad of the corpus boards has one, free pads too), only where the file keeps pad entries. The
/// `PrimitiveGuids` entries are added by `renumber_side_streams`; no `PadViaCacheLibraryLinksSection` entry (a new
/// free pad has no pad library link – that the reference tool accepts this is UNVERIFIED).
pub(super) fn added_pad_side_records(
    streams: &mut [(String, Vec<u8>)],
    added: &[tr_model::PadId],
    e: &Board,
) -> crate::Result<()> {
    let Some(si) = streams
        .iter()
        .position(|(n, _)| n.trim_start_matches('/') == "UniqueIDPrimitiveInformation/Data")
    else {
        return Ok(());
    };
    let data = streams[si].1.clone();
    let Some((a, b)) = frames(&data, Framing::Text)
        .into_iter()
        .find(|(a, b)| String::from_utf8_lossy(&data[a + 4..*b]).contains("PRIMITIVEOBJECTID=Pad"))
    else {
        return Ok(());
    };
    let pad_pos: HashMap<u64, usize> = e
        .pads()
        .iter()
        .enumerate()
        .map(|(k, p)| (p.id.0, k))
        .collect();
    let mut taken = file_uids(streams);
    let mut add = Vec::new();
    for id in added {
        let ix = *pad_pos
            .get(&id.0)
            .ok_or_else(|| err("added pad missing from the edited board"))?;
        let uid = fresh_uid(id.0 ^ 0x5041_4400, &mut taken);
        let mut t = data[a + 4..b].to_vec();
        set_key(&mut t, "PRIMITIVEINDEX", |_| ix.to_string())?;
        set_key(&mut t, "UNIQUEID", |_| uid.clone())?;
        let mut r = data[a..a + 4].to_vec();
        r.extend_from_slice(&t);
        refresh_len(&mut r, Framing::Text);
        add.extend_from_slice(&r);
    }
    streams[si].1.extend_from_slice(&add);
    Ok(())
}

/// Side records of component copies (UX baseline gap 7b): the template's `PrimitiveParameters` groups (new
/// `Component#<index>` / `PRIMITIVEID`), one `UniqueIDPrimitiveInformation` pad entry (new `UNIQUEID`) and one
/// `PadViaCacheLibraryLinksSection` entry (the template pad's library link) per copied pad – each only where the file
/// keeps such entries for the template.
pub(super) fn clone_side_records(
    streams: &mut [(String, Vec<u8>)],
    clones: &[CloneSet],
    orig: &Board,
    e: &Board,
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<()> {
    let _ = (orig, map);
    let pad_pos: HashMap<u64, usize> = e
        .pads()
        .iter()
        .enumerate()
        .map(|(k, p)| (p.id.0, k))
        .collect();
    let mut taken = file_uids(streams);
    for c in clones {
        taken.insert(c.uid.clone());
    }
    let find = |streams: &mut [(String, Vec<u8>)], key: &str| -> Option<usize> {
        streams
            .iter()
            .position(|(n, _)| n.trim_start_matches('/') == key)
    };
    // PrimitiveParameters: groups = head record (PRIMITIVEID, ID=Component#n, COUNT=k) + k records; header = groups
    if let Some(si) = find(streams, "PrimitiveParameters/Data") {
        let data = streams[si].1.clone();
        let fr = frames(&data, Framing::Text);
        let mut add = Vec::new();
        let mut groups = 0u32;
        for c in clones {
            // a library footprint has no parameter group in this file
            let Tpl::File(ti) = c.tpl else {
                continue;
            };
            let want = format!("|ID=Component#{ti}|");
            let mut i = 0;
            while i < fr.len() {
                let (a, b) = fr[i];
                let text = String::from_utf8_lossy(&data[a + 4..b]).to_string();
                if !text.contains("PRIMITIVEID=") {
                    i += 1;
                    continue;
                }
                let n: usize = text
                    .split('|')
                    .find_map(|kv| kv.strip_prefix("COUNT="))
                    .and_then(|v| v.trim_end_matches('\0').trim().parse().ok())
                    .unwrap_or(0);
                if text.contains(&want) {
                    let mut t = data[a + 4..b].to_vec();
                    set_key(&mut t, "PRIMITIVEID", |_| c.uid.clone())?;
                    set_key(&mut t, "ID", |_| format!("Component#{}", c.index))?;
                    let mut r = data[a..a + 4].to_vec();
                    r.extend_from_slice(&t);
                    refresh_len(&mut r, Framing::Text);
                    add.extend_from_slice(&r);
                    for (a2, b2) in fr.iter().skip(i + 1).take(n) {
                        add.extend_from_slice(&data[*a2..*b2]);
                    }
                    groups += 1;
                }
                i += 1 + n;
            }
        }
        if groups > 0 {
            streams[si].1.extend_from_slice(&add);
            if let Some(hi) = find(streams, "PrimitiveParameters/Header") {
                let h = &mut streams[hi].1;
                if h.len() >= 4 {
                    let n = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) + groups;
                    h[0..4].copy_from_slice(&n.to_le_bytes());
                }
            }
        }
    }
    // pad unique ids: `|PRIMITIVEINDEX=<pad>|PRIMITIVEOBJECTID=Pad|UNIQUEID=<8 letters>` (header counted by
    // `renumber_side_streams`)
    if let Some(si) = find(streams, "UniqueIDPrimitiveInformation/Data") {
        let data = streams[si].1.clone();
        let fr = frames(&data, Framing::Text);
        let mut by_pad: HashMap<usize, (usize, usize)> = HashMap::new();
        for (a, b) in &fr {
            let text = String::from_utf8_lossy(&data[a + 4..*b]).to_string();
            if !text.contains("PRIMITIVEOBJECTID=Pad") {
                continue;
            }
            if let Some(ix) = text
                .split('|')
                .find_map(|kv| kv.strip_prefix("PRIMITIVEINDEX="))
                .and_then(|v| v.trim_end_matches('\0').parse::<usize>().ok())
            {
                by_pad.insert(ix, (*a, *b));
            }
        }
        let mut add = Vec::new();
        for c in clones {
            for &(rec, ix, pid) in &c.parts {
                if rec != Rec::Pads {
                    continue;
                }
                let Some(&(a, b)) = by_pad.get(&ix) else {
                    continue;
                };
                let new_ix = pad_pos[&pid.0];
                let uid = fresh_uid(pid.0, &mut taken);
                let mut t = data[a + 4..b].to_vec();
                set_key(&mut t, "PRIMITIVEINDEX", |_| new_ix.to_string())?;
                set_key(&mut t, "UNIQUEID", |_| uid.clone())?;
                let mut r = data[a..a + 4].to_vec();
                r.extend_from_slice(&t);
                refresh_len(&mut r, Framing::Text);
                add.extend_from_slice(&r);
            }
        }
        streams[si].1.extend_from_slice(&add);
    }
    // pad / via library links: 10-byte entries `u8 0 | u32 index | u8 kind (2 pad, 3 via) | u32 cache entry`; a new
    // pad's entry goes after the last pad entry
    if let Some(si) = find(streams, "PadViaCacheLibraryLinksSection/Data") {
        let data = streams[si].1.clone();
        if data.len().is_multiple_of(10) {
            let ents: Vec<&[u8]> = data.chunks(10).collect();
            let idx = |e: &[u8]| u32::from_le_bytes([e[1], e[2], e[3], e[4]]) as usize;
            let mut new = Vec::new();
            for c in clones {
                for &(rec, ix, pid) in &c.parts {
                    if rec != Rec::Pads {
                        continue;
                    }
                    if let Some(t) = ents.iter().find(|e| e[5] == 2 && idx(e) == ix) {
                        let mut x = t.to_vec();
                        x[1..5].copy_from_slice(&(pad_pos[&pid.0] as u32).to_le_bytes());
                        new.push(x);
                    }
                }
            }
            if !new.is_empty() {
                let at = ents.iter().rposition(|e| e[5] == 2).map_or(0, |p| p + 1);
                let mut out: Vec<u8> = Vec::with_capacity(data.len() + new.len() * 10);
                for e in &ents[..at] {
                    out.extend_from_slice(e);
                }
                for x in &new {
                    out.extend_from_slice(x);
                }
                for e in &ents[at..] {
                    out.extend_from_slice(e);
                }
                let n = (out.len() / 10) as u32;
                streams[si].1 = out;
                if let Some(hi) = find(streams, "PadViaCacheLibraryLinksSection/Header") {
                    let h = &mut streams[hi].1;
                    if h.len() >= 4 {
                        h[0..4].copy_from_slice(&n.to_le_bytes());
                    }
                }
            }
        }
    }
    Ok(())
}
