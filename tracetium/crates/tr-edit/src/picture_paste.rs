//! A paste of embedded images from another sheet: a sheet file finds a picture by the image's file name, so a picture
//! that comes to a sheet with another one of the same name needs a name of its own.
use std::collections::BTreeMap;
use std::sync::Arc;
use tr_model::sch::{SchKind, SchObject, Sheet};

/// The longest file name an image record holds.
const MAX_NAME: usize = 255;

/// The file name for comparing: the file knows neither upper case nor every letter outside ASCII.
fn key(name: &str) -> String {
    let c = |c: char| if c.is_ascii() { c } else { '?' };
    name.to_ascii_lowercase().chars().map(c).collect()
}

fn name(o: &SchObject) -> &str {
    o.props.get("FileName").unwrap_or("")
}

/// The images of a sheet by [`key`]: the name as written and the picture.
type Taken = BTreeMap<String, (String, Option<Arc<[u8]>>)>;

/// `logo.png` → `logo (2).png`, the first one that `taken` does not hold.
fn free_name(name: &str, taken: &Taken) -> String {
    let cut = name.rfind(['\\', '/']).map_or(0, |i| i + 1);
    let dot = name[cut..].rfind('.').filter(|i| *i > 0);
    let (stem, end) = name.split_at(dot.map_or(name.len(), |i| cut + i));
    let mut n = 2;
    loop {
        let tail = format!(" ({n}){end}");
        let room = MAX_NAME.saturating_sub(tail.chars().count());
        let new: String = stem.chars().take(room).chain(tail.chars()).collect();
        if !taken.contains_key(&key(&new)) {
            return new;
        }
        n += 1;
    }
}

/// The new file names of the images in `clip` whose name belongs to another picture on `sheet` (or earlier in the
/// clip): index in the clip → name.
pub(crate) fn new_names(sheet: &Sheet, clip: &[SchObject]) -> BTreeMap<usize, String> {
    let mut names = BTreeMap::new();
    let carries = |o: &SchObject| o.kind == SchKind::Image && o.picture.is_some();
    if !clip.iter().any(carries) {
        return names;
    }
    let images = sheet.objects.iter();
    let images = images.filter(|o| o.kind == SchKind::Image && !o.deleted);
    let mut taken: Taken = images
        .map(|o| (key(name(o)), (name(o).to_string(), o.picture.clone())))
        .collect();
    for (k, o) in clip.iter().enumerate().filter(|(_, o)| carries(o)) {
        let mut new = name(o).to_string();
        if taken.get(&key(&new)).is_some_and(|t| t.1 != o.picture) {
            // the picture may be on the sheet already, under the name an earlier paste gave it
            let there = taken.values().find(|t| t.1 == o.picture);
            new = there.map_or_else(|| free_name(&new, &taken), |t| t.0.clone());
            names.insert(k, new.clone());
        }
        taken.insert(key(&new), (new, o.picture.clone()));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SheetEditor;
    use tr_model::sch::SchId;
    use tr_model::units::Point;

    fn image(name: &str, picture: &[u8]) -> SchObject {
        let mut o = SchObject::new(SchId(0), SchKind::Image);
        o.props.set("FileName", name);
        o.picture = Some(picture.into());
        o
    }

    fn pasted(ed: &mut SheetEditor, clip: &[SchObject]) -> Vec<String> {
        let ids = ed.paste(clip, Point::ORIGIN, "Paste");
        let of = |id: SchId| name(&ed.sheet.objects[id.0 as usize]).to_string();
        ids.into_iter().map(of).collect()
    }

    #[test]
    fn a_picture_with_a_taken_name_gets_its_own() {
        let bytes = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
        let sheet = tr_io_refeda::schdoc::read_schdoc_bytes("a.SchDoc", &bytes).unwrap();
        let mut ed = SheetEditor::new(sheet);
        let first = [image("C:\\a.b\\Logo.png", b"1"), image("none", b"1")];
        assert_eq!(pasted(&mut ed, &first), ["C:\\a.b\\Logo.png", "none"]);
        // the same picture keeps its name, another one gets the next free name, twice the same one
        let other = image("c:\\A.b\\logo.png", b"2");
        let clip = [image("C:\\a.b\\Logo.png", b"1"), other.clone(), other];
        let new = "c:\\A.b\\logo (2).png";
        assert_eq!(pasted(&mut ed, &clip), ["C:\\a.b\\Logo.png", new, new]);
        assert_eq!(pasted(&mut ed, &clip[1..2]), [new]);
        assert_eq!(pasted(&mut ed, &[image("NONE", b"3")]), ["NONE (2)"]);
        // the longest name an image record holds
        let long = "x".repeat(251) + ".png";
        let clip = [image(&long, b"4"), image(&long, b"5")];
        let names = pasted(&mut ed, &clip);
        assert_eq!((names[0].len(), names[1].len()), (255, 255));
        assert!(names[1].ends_with("x (2).png"), "{}", names[1]);
    }
}
