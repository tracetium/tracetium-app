//! What placing a library part does to its texts (Q-329, Q-466, measured): a comment that is not set (`*` or empty)
//! becomes the name of the part, and the designator and the Comment with automatic position leave the place they have
//! in the library for the one computed from the part's graphics and pins as they lie after turning and mirroring
//! ([`tr_edit::autotext`]). A part with no Comment record gets none here.
use tr_io_refeda::schlib::LibComponent;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::mil;

/// The objects of a library part as they hang on the cursor: a Comment that is not set shows the part's name.
pub fn library_clip(part: &LibComponent) -> Vec<SchObject> {
    let mut clip = part.objects.clone();
    if let Some(c) = comment_mut(&mut clip) {
        if matches!(c.text.trim(), "" | "*") {
            c.text = part.name.clone();
            c.touch();
        }
    }
    settle_texts(&mut clip);
    clip
}

fn comment_mut(clip: &mut [SchObject]) -> Option<&mut SchObject> {
    clip.iter_mut()
        .find(|o| o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case("Comment"))
}

/// Put the texts of the part on the cursor where their automatic position is; call it after every turn, mirror or
/// change of the shown part (measured, also without a turn; a component of several parts was measured on the sheet
/// only). A text placed by hand and a part without body graphics (not measured) stay as they are. The rows are those of
/// a 10-point font: the font table of the library is not at hand here.
pub fn settle_texts(clip: &mut [SchObject]) {
    let Some((part, rest)) = clip.split_first() else {
        return;
    };
    if part.kind != SchKind::Component {
        return;
    }
    let children: Vec<&SchObject> = rest.iter().collect();
    let places = tr_edit::autotext::places(part, &children, &|_| mil(100.0)).unwrap_or_default();
    for (k, place) in places {
        // a hidden text keeps the place it has in the library (measured without a turn)
        if let Some(o) = clip.get_mut(k + 1).filter(|o| !o.hidden) {
            tr_edit::autotext::put(o, place);
        }
    }
}
