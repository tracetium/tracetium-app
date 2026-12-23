//! What placing a library part does to its Comment (Q-329, Q-446, measured): a comment that is not set (`*` or empty)
//! becomes the name of the part, a part without a Comment record gets one with its name, and Designator and Comment go
//! to their automatic positions ([`tr_edit::autotext`]).
use tr_edit::autotext::is_comment;
pub use tr_edit::autotext::settle_texts;
use tr_io_refeda::schdoc::new;
use tr_io_refeda::schlib::LibComponent;
use tr_model::sch::{SchKind, SchObject};

/// The objects of a library part as they hang on the cursor: a Comment that is not set shows the part's name.
pub fn library_clip(part: &LibComponent) -> Vec<SchObject> {
    let mut clip = part.objects.clone();
    if let Some(c) = clip.iter_mut().find(|o| is_comment(o)) {
        if matches!(c.text.trim(), "" | "*") {
            c.text = part.name.clone();
            c.touch();
        }
    } else if let Some(first) = clip.first().filter(|c| c.kind == SchKind::Component) {
        // clipboard form: the owner is the component's index
        let c = new::comment(tr_model::sch::SchId(0), first.location, &part.name);
        clip.push(c);
    }
    settle_texts(&mut clip, false);
    clip
}
