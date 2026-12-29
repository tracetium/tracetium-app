//! The STEP model of a library footprint: attached, replaced, placed anew or removed in a `.PcbLib` file.
//!
//! The library holds a model once however many footprints use it (`Library/Models/<n>`, listed in
//! `Library/Models/Data`); the footprint names it by its id in a 3D body record. Everything else in the library stays
//! byte for byte.
use crate::pcblib::{lib_streams, read_pcblib_bytes, record_spans, shape_id, u32_at, LibFootprint};
use crate::records::parse_props;
use std::path::Path;
use tr_model::units::Coord;

/// Largest STEP file taken into a library.
pub const MAX_STEP_BYTES: usize = 64 * 1024 * 1024;

/// The farthest a model may reach from the origin of the footprint, per axis, in mm (OUR choice).
pub const MAX_REACH_MM: i64 = 5000;
const MAX_REACH: Coord = MAX_REACH_MM * tr_model::units::UNITS_PER_MM;

const LIST: &str = "/Library/Models/Data";
const COUNT: &str = "/Library/Models/Header";
const BODY: u8 = 12;
/// What the reference tool repeats of every footprint when it saves a library: a length, then one line
/// `Name=…|Pad Count=…|Height=…|Description=…` per footprint, the height in mil without the unit.
const SUMMARY: &str = "/Library/ComponentParamsTOC/Data";

/// Where the model stands on the footprint: turned about X, then Y, then Z (degrees), then moved.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ModelPlace {
    /// X, Y and Z of the model's origin; Z from the top face of the board.
    pub offset: [Coord; 3],
    /// Turns about X, Y and Z in degrees.
    pub rotation: [f64; 3],
}

/// A STEP model for a footprint.
#[derive(Debug, Clone, Copy)]
pub struct StepModel<'a> {
    /// The STEP file as it is on the disk.
    pub step: &'a [u8],
    /// Its file name, shown to the user of the library.
    pub file_name: &'a str,
    /// Where the model stands on the footprint.
    pub place: ModelPlace,
    /// Outline of the placed model seen from above: x0, y0, x1, y1.
    pub outline: (Coord, Coord, Coord, Coord),
    /// The highest point of the placed model above the board (0: nothing is above it).
    pub height: Coord,
}

fn err(m: impl Into<String>) -> crate::Error {
    crate::Error::Format(m.into())
}

/// One entry of the model list: its record text and packed data.
struct Entry {
    id: String,
    record: Vec<u8>,
    data: Vec<u8>,
}

/// The model list of the library; its streams are taken out of `streams`. A damaged list is an error, because writing
/// it anew would lose what is behind the damage.
fn take_models(streams: &mut Vec<(String, Vec<u8>)>) -> crate::Result<Vec<Entry>> {
    let mut take = |name: &str| {
        let at = streams.iter().position(|(n, _)| n == name)?;
        Some(streams.remove(at).1)
    };
    let list = take(LIST).unwrap_or_default();
    take(COUNT);
    let mut out = Vec::new();
    let mut i = 0;
    while i < list.len() {
        let record = u32_at(&list, i)
            .and_then(|n| list.get(i + 4..i.checked_add(4)?.checked_add(n)?))
            .ok_or_else(|| err(format!("{LIST}: record {} is damaged", out.len())))?;
        let k = out.len();
        let data = take(&format!("/Library/Models/{k}"))
            .ok_or_else(|| err(format!("/Library/Models/{k} is missing")))?;
        out.push(Entry {
            id: parse_props(record).get("ID").unwrap_or("").to_string(),
            record: record.to_vec(),
            data,
        });
        i += 4 + record.len();
    }
    Ok(out)
}

/// The id of the model a 3D body record names.
fn model_of(record: &[u8]) -> Option<String> {
    let n = u32_at(record, 5 + 18)?;
    let p = parse_props(record.get(5 + 22..5 + 22 + n)?);
    p.get("MODELID").map(str::to_string)
}

/// The ids of the models the 3D bodies of a footprint `Data` stream name.
fn models_of(data: &[u8]) -> crate::Result<Vec<String>> {
    let (_, spans) = record_spans(data)?;
    Ok(spans
        .into_iter()
        .filter(|(_, _, kind)| *kind == BODY)
        .filter_map(|(s, e, _)| model_of(&data[s..e]))
        .collect())
}

/// A file name as the records hold it: printable ASCII without the separator of the keys.
fn plain_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            ' '..='~' if c != '|' => c,
            _ => '_',
        })
        .collect()
}

/// What a `Parameters` text says about the height of its footprint.
pub(crate) enum StatedHeight {
    /// No key, an empty one or a zero.
    None,
    /// A length other than zero.
    Length(Coord),
    /// A text the reader does not know (`20MIL`, `0.05in`).
    Unknown(String),
}

/// The height in the forms the text holds it in: `HEIGHT` in any case, its `%UTF8%` copy and its character codes. A
/// form that is not known counts before the others: the height is there, and nothing here may write over it.
pub(crate) fn stated_height(text: &[u8]) -> StatedHeight {
    let height = |p: &tr_model::sch::Props| p.get("HEIGHT").map(length_text);
    let stored: Vec<_> = height_fields(text)
        .into_iter()
        .map(|(form, at)| {
            let value = String::from_utf8_lossy(&text[at]).into_owned();
            match form {
                Form::Text => length_text(&value),
                Form::Codes => crate::unicode_keys::decode(&value)
                    .map_or(StatedHeight::Unknown(value), |t| length_text(&t)),
            }
        })
        .collect();
    let mut length = None;
    for form in stored {
        match form {
            StatedHeight::Unknown(t) => return StatedHeight::Unknown(t),
            StatedHeight::Length(c) => length = length.or(Some(c)),
            StatedHeight::None => {}
        }
    }
    match (height(&crate::unicode_keys::props(text)), length) {
        (Some(StatedHeight::Unknown(t)), _) => StatedHeight::Unknown(t),
        (Some(StatedHeight::Length(c)), _) | (_, Some(c)) => StatedHeight::Length(c),
        _ => StatedHeight::None,
    }
}

fn length_text(text: &str) -> StatedHeight {
    let t = text.trim();
    let number = |t: &str| t.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    let bare = t.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '"' || c == ' ');
    if t.is_empty() || number(bare) == Some(0.0) {
        return StatedHeight::None;
    }
    let known = ["mil", "mm"].iter().find_map(|u| t.strip_suffix(u));
    match number(known.unwrap_or(t)) {
        Some(_) => StatedHeight::Length(crate::pcbdoc::length(t)),
        None => StatedHeight::Unknown(text.to_string()),
    }
}

/// How a key holds its value.
#[derive(Clone, Copy)]
enum Form {
    Text,
    /// Decimal UTF-16 codes with commas (`UNICODE__` keys).
    Codes,
}

/// Where the values of the height stand in a `Parameters` text.
fn height_fields(text: &[u8]) -> Vec<(Form, std::ops::Range<usize>)> {
    let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
    let mut out = Vec::new();
    let mut at = 0;
    for field in text[..end].split(|b| *b == b'|') {
        if let Some(eq) = field.iter().position(|b| *b == b'=') {
            let form = match &field[..eq] {
                k if k.eq_ignore_ascii_case(b"HEIGHT") => Some(Form::Text),
                k if k.eq_ignore_ascii_case(b"%UTF8%HEIGHT") => Some(Form::Text),
                k if k.eq_ignore_ascii_case(b"UNICODE__HEIGHT") => Some(Form::Codes),
                _ => None,
            };
            out.extend(form.map(|f| (f, at + eq + 1..at + field.len())));
        }
        at += field.len() + 1;
    }
    out
}

/// The height the footprint `fp` gets with the model: the one the model reaches, when the library says none yet or says
/// what the replaced STEP model reached. A height from elsewhere (the footprint wizard, a data sheet) stays, also when
/// it cannot be read or when the model goes away. OUR choice: the reference tool leaves the height alone (measured).
fn new_height(fp: &LibFootprint, params: &[u8], model: Option<&StepModel>) -> Option<Coord> {
    let m = model.filter(|m| m.height > 0)?;
    let of_model = |b: &tr_model::pcb::ComponentBody| {
        matches!(b.model, tr_model::BodyModel::Step { .. }) && same_length(b.overall, fp.height)
    };
    let ours = match stated_height(params.get(4..).unwrap_or(&[])) {
        StatedHeight::None => true,
        StatedHeight::Length(_) => fp.board.bodies().iter().any(of_model),
        StatedHeight::Unknown(_) => false,
    };
    (ours && !same_length(fp.height, m.height)).then_some(m.height)
}

/// Equal on the length grid of the file.
fn same_length(a: Coord, b: Coord) -> bool {
    a.abs_diff(b) <= 254
}

/// The `Parameters` stream with another `HEIGHT` in every form it is there in, every other byte as it was.
fn with_height(stream: &[u8], height: Coord) -> crate::Result<Vec<u8>> {
    let mut text = u32_at(stream, 0)
        .and_then(|n| stream.get(4..4usize.checked_add(n)?))
        .ok_or_else(|| err("the parameters of the footprint are damaged"))?
        .to_vec();
    let rest = &stream[4 + text.len()..];
    let value = crate::pcbwrite::mil_text(height);
    let fields = height_fields(&text);
    for (form, at) in fields.iter().rev() {
        let new = match form {
            Form::Text => value.clone(),
            Form::Codes => crate::unicode_keys::encode(&value),
        };
        text.splice(at.clone(), new.into_bytes());
    }
    if !fields.iter().any(|(form, _)| matches!(form, Form::Text)) {
        crate::pcbwrite::set_or_add_key(&mut text, "HEIGHT", &value);
    }
    let len = u32::try_from(text.len())
        .map_err(|_| err("the parameters of the footprint are too long"))?;
    let mut out = len.to_le_bytes().to_vec();
    out.extend(text);
    out.extend_from_slice(rest);
    Ok(out)
}

/// The [`SUMMARY`] stream with another height in the line of the footprint `name`, every other byte as it was.
///
/// `None` when it does not hold exactly one such line: the stream stays, because the reference tool takes the height
/// from `Parameters` and writes the summary anew when it saves (measured).
fn summary_with_height(stream: &[u8], name: &str, height: Coord) -> Option<Vec<u8>> {
    let end = 4usize.checked_add(u32_at(stream, 0)?)?;
    let text = stream.get(4..end)?;
    let first = format!("Name={name}");
    let mut value = None;
    let mut at = 4;
    for line in text.split_inclusive(|b| *b == b'\n') {
        let mut field_at = at;
        // without the line end, which would go with the value of the last field
        let row_end = line.iter().rposition(|b| !matches!(b, b'\r' | b'\n' | 0));
        let row = &line[..row_end.map_or(0, |i| i + 1)];
        let mut fields = row.split(|b| *b == b'|').map(|f| {
            let start = field_at;
            field_at += f.len() + 1;
            (start, f)
        });
        if fields.next().is_some_and(|(_, f)| f == first.as_bytes()) {
            // the description is the last field and may hold anything
            let (start, f) = fields
                .take_while(|(_, f)| !f.starts_with(b"Description="))
                .find(|(_, f)| f.starts_with(b"Height="))?;
            if value
                .replace(start + b"Height=".len()..start + f.len())
                .is_some()
            {
                return None;
            }
        }
        at += line.len();
    }
    let mut out = stream.to_vec();
    let mil = crate::pcbwrite::mil_text(height);
    out.splice(value?, mil.trim_end_matches("mil").bytes());
    let len = u32::try_from((end - 4 + out.len()).checked_sub(stream.len())?).ok()?;
    out[..4].copy_from_slice(&len.to_le_bytes());
    Some(out)
}

/// The library bytes `template` with `model` as the only 3D body of the footprint `name` (`None`: without a 3D body).
///
/// A footprint without a height gets the one of the model ([`new_height`]).
/// The bodies the footprint had go away, and with them their models unless another footprint uses them. The result is
/// read back before it is returned: the footprint has the model where it should be, nothing else in it changed.
pub fn footprint_model_bytes(
    template: &[u8],
    name: &str,
    model: Option<&StepModel>,
) -> crate::Result<Vec<u8>> {
    let before = read_pcblib_bytes(template)?;
    let fp = before
        .iter()
        .find(|f| f.name == name)
        .ok_or_else(|| err(format!("no footprint {name}")))?;
    if let Some(m) = model {
        check(m)?;
    }
    let mut streams = lib_streams(template)?;
    let mut models = take_models(&mut streams)?;
    let key = format!("{}/Data", fp.storage);
    let at = streams
        .iter()
        .position(|(n, _)| *n == key)
        .ok_or_else(|| err(format!("{key} not in the library")))?;
    let data = std::mem::take(&mut streams[at].1);
    let old = models_of(&data)?;
    let (head, spans) = record_spans(&data)?;
    let mut new = data[..head].to_vec();
    let mut count = 0u32;
    for (s, e, _) in spans.into_iter().filter(|(_, _, kind)| *kind != BODY) {
        new.extend_from_slice(&data[s..e]);
        count += 1;
    }
    let id = model.map(|m| {
        let (id, _) = shape_id(m.step);
        let checksum = crate::model_checksum::model_checksum(m.step);
        let file = plain_name(m.file_name);
        new.extend(crate::pcblib::new_step_body(
            m.outline,
            Some((m.place.offset, m.place.rotation)),
            m.height,
            &id,
            checksum,
            &file,
        ));
        count += 1;
        // an entry with another checksum was written wrong: the file is the same, its id says so
        let checked = |e: &Entry| {
            parse_props(&e.record).get("CHECKSUM") == Some(checksum.to_string().as_str())
        };
        models.retain(|e| e.id != id || checked(e));
        if !models.iter().any(|e| e.id == id) {
            let record = format!(
                "|MODELSOURCE=Undefined|ID={id}|ROTX=0.000|ROTY=0.000|ROTZ=0.000|DZ=0|CHECKSUM={checksum}|NAME={file}\0"
            );
            models.push(Entry {
                id: id.clone(),
                record: record.into_bytes(),
                data: miniz_oxide::deflate::compress_to_vec_zlib(m.step, 6),
            });
        }
        id
    });
    streams[at].1 = new;
    let header = format!("{}/Header", fp.storage);
    if let Some(h) = streams
        .iter_mut()
        .find(|(n, _)| *n == header)
        .and_then(|(_, d)| d.get_mut(..4))
    {
        h.copy_from_slice(&count.to_le_bytes());
    }
    // a footprint without the stream says no height; the model does not make one
    let params = format!("{}/Parameters", fp.storage);
    let params = streams.iter().position(|(n, _)| *n == params);
    let height = params.and_then(|at| new_height(fp, &streams[at].1, model));
    if let (Some(at), Some(h)) = (params, height) {
        streams[at].1 = with_height(&streams[at].1, h)?;
        if let Some((_, d)) = streams.iter_mut().find(|(n, _)| n == SUMMARY) {
            if let Some(new) = summary_with_height(d, name, h) {
                *d = new;
            }
        }
    }
    let mut used = Vec::new();
    for f in &before {
        let key = format!("{}/Data", f.storage);
        if let Some((_, d)) = streams.iter().find(|(n, _)| *n == key) {
            used.extend(models_of(d)?);
        }
    }
    models.retain(|m| used.contains(&m.id) || !old.contains(&m.id));
    if !models.is_empty() {
        let mut list = Vec::new();
        for (k, m) in models.iter_mut().enumerate() {
            list.extend((m.record.len() as u32).to_le_bytes());
            list.extend_from_slice(&m.record);
            streams.push((format!("/Library/Models/{k}"), std::mem::take(&mut m.data)));
        }
        streams.push((LIST.into(), list));
        streams.push((COUNT.into(), (models.len() as u32).to_le_bytes().to_vec()));
        for (name, empty) in [
            ("/Library/ModelsNoEmbed/Data", vec![]),
            ("/Library/ModelsNoEmbed/Header", vec![0; 4]),
        ] {
            if !streams.iter().any(|(n, _)| n == name) {
                streams.push((name.into(), empty));
            }
        }
    }
    let out = crate::records::compound_like_bytes(Some(template), &streams)?;
    let after = read_pcblib_bytes(&out)?;
    match read_back(
        &before,
        &after,
        fp,
        id.as_deref(),
        model,
        height.unwrap_or(fp.height),
    ) {
        None => Ok(out),
        Some(what) => Err(err(format!(
            "the library did not read back as written ({what}) – not changed"
        ))),
    }
}

fn check(m: &StepModel) -> crate::Result<()> {
    if m.step.len() > MAX_STEP_BYTES {
        return Err(err(format!(
            "the STEP file is larger than {} MB",
            MAX_STEP_BYTES / (1024 * 1024)
        )));
    }
    let start = &m.step[..m.step.len().min(1024)];
    if !start.windows(12).any(|w| w == b"ISO-10303-21") {
        return Err(err("this is not a STEP file"));
    }
    let (x0, y0, x1, y1) = m.outline;
    if x0 >= x1 || y0 >= y1 {
        return Err(err("the outline of the model is empty"));
    }
    let [x, y, z] = m.place.offset;
    let near = |v: &Coord| (-MAX_REACH..=MAX_REACH).contains(v);
    if ![x0, y0, x1, y1, x, y, z].iter().all(near) {
        return Err(err(format!(
            "the model reaches more than {MAX_REACH_MM} mm from the origin"
        )));
    }
    if !(0..=MAX_REACH).contains(&m.height) {
        return Err(err("the height of the model is out of range"));
    }
    if m.place.rotation.iter().any(|r| !r.is_finite()) {
        return Err(err("a turn of the model is not a number"));
    }
    Ok(())
}

/// What is not as it should be in the library read back.
fn read_back(
    before: &[LibFootprint],
    after: &[LibFootprint],
    fp: &LibFootprint,
    id: Option<&str>,
    model: Option<&StepModel>,
    height: Coord,
) -> Option<String> {
    if before.len() != after.len() {
        return Some("the number of footprints".into());
    }
    for (a, b) in before.iter().zip(after) {
        let mut a_board = tr_model::BoardBuilder::from_board(a.board.clone());
        let mut b_board = tr_model::BoardBuilder::from_board(b.board.clone());
        if a.storage == fp.storage {
            for (board, from) in [(&mut a_board, a), (&mut b_board, b)] {
                for body in from.board.bodies().iter() {
                    board.remove(body.id);
                }
            }
        }
        let (a_board, b_board) = (a_board.build(), b_board.build());
        if crate::pcbwrite::board_difference_by_value(&a_board, &b_board).is_some() {
            return Some(format!("footprint {}", a.name));
        }
        let expected = if a.storage == fp.storage {
            height
        } else {
            a.height
        };
        let same = (&a.name, &a.description) == (&b.name, &b.description);
        if !same || !same_length(b.height, expected) {
            return Some(format!("parameters of footprint {}", a.name));
        }
    }
    let Some(now) = after.iter().find(|f| f.storage == fp.storage) else {
        return Some("the footprint is gone".into());
    };
    let bodies: Vec<_> = now.board.bodies().iter().collect();
    let (Some(id), Some(m)) = (id, model) else {
        return (!bodies.is_empty()).then(|| "its 3D body".into());
    };
    let placed = |b: &tr_model::pcb::ComponentBody| {
        let near = |a: Coord, b: Coord| (a - b).abs() <= 254;
        let [x, y, z] = m.place.offset;
        near(b.position.x, x)
            && near(b.position.y, y)
            && near(b.dz, z)
            && near(b.overall, m.height)
            && b.rotation
                .iter()
                .zip(m.place.rotation)
                .all(|(a, b)| (a - b).abs() <= 0.000_6)
            && matches!(&b.model, tr_model::BodyModel::Step { model_id } if model_id == id)
    };
    if bodies.len() != 1 || !placed(bodies[0]) {
        return Some("the place of the 3D model".into());
    }
    let raw = crate::pcblib::footprint_model_raw(&now.placed("").records, id)
        .and_then(|z| miniz_oxide::inflate::decompress_to_vec_zlib(&z).ok());
    (raw.as_deref() != Some(m.step)).then(|| "the data of the 3D model".into())
}

/// [`footprint_model_bytes`] of the library file `path`, written at once (temporary file and rename).
pub fn write_footprint_model(
    path: &Path,
    name: &str,
    model: Option<&StepModel>,
) -> crate::Result<()> {
    let out = footprint_model_bytes(&std::fs::read(path)?, name, model)?;
    let tmp = crate::temp::Temp::beside(path, "PcbLib")?;
    std::fs::write(tmp.path(), &out)?;
    tmp.replace(path)?;
    Ok(())
}
