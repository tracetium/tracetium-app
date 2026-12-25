//! A picture of a sheet that cannot be shown: the text drawn in its frame instead of the picture.
//!
//! Measured in the reference tool (one run each, in its PDF): only the text and no outline, black, Times New Roman 10
//! whatever the fonts of the sheet are, from the upper left corner, wrapped at the frame's width even inside a word;
//! lines that do not fit into the height are left out whole; the frame keeps its size.
use std::cell::RefCell;
use std::rc::Rc;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::to_mil;

/// Why a picture is not shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureFault {
    /// It is not in the sheet file and there is no file of its name.
    Missing,
    /// The format is not supported; the file name's extension with its dot.
    Unsupported(String),
}

impl PictureFault {
    /// The text in the frame of the picture `file_name`.
    pub fn text(&self, file_name: &str) -> String {
        match self {
            Self::Missing => format!("Cannot open file {file_name}. File does not exist."),
            Self::Unsupported(ext) => format!("Unsupported image format {ext}"),
        }
    }
}

/// The pictures of one sheet that cannot be shown, by their `FileName`.
pub type PictureFaults = Rc<[(String, PictureFault)]>;

thread_local! {
    /// The faults of [`with_picture_faults`] on this thread.
    static FAULTS: RefCell<Option<PictureFaults>> = const { RefCell::new(None) };
}

/// Run `f`, which paints a sheet, with the pictures of that sheet that cannot be shown.
pub fn with_picture_faults<R>(faults: PictureFaults, f: impl FnOnce() -> R) -> R {
    let old = FAULTS.with(|m| m.replace(Some(faults)));
    let _back = crate::palette::AtEnd(|| {
        FAULTS.with(|m| m.replace(old.clone()));
    });
    f()
}

/// For a picture `o` of `sheet` that cannot be shown: a text frame in its place, and the text.
pub(crate) fn fault_frame(sheet: &Sheet, o: &SchObject) -> Option<(SchObject, String)> {
    if o.kind != SchKind::Image {
        return None;
    }
    let name = o.props.get("FileName").unwrap_or("");
    let text = FAULTS.with(|m| {
        let faults = m.borrow();
        let mut of_name = faults
            .iter()
            .flat_map(|f| f.iter())
            .filter(|(n, _)| n.eq_ignore_ascii_case(name));
        of_name.next().map(|(_, fault)| fault.text(name))
    })?;
    // no FontID: Times New Roman 10; no TextColor: black
    let mut frame = SchObject::new(SchId(o.id.0), SchKind::TextFrame);
    frame.font_id = 0;
    frame.location = o.location;
    frame.corner = o.corner;
    frame.props.set("Alignment", "1");
    frame.props.set("WordWrap", "T");
    frame.props.set("TextMargin_Frac", "5");
    let layout = crate::sheet::frame_layout(sheet, &frame, &text)?;
    let height =
        to_mil(o.corner?.y).max(to_mil(o.location.y)) - to_mil(o.corner?.y.min(o.location.y));
    // a 200 mil high frame shows two lines (measured)
    let fit = (height / (crate::textlayout::LINE_PITCH_EM * layout.em)).floor() as usize;
    let lines = layout.lines.into_iter().take(fit).map(|l| l.text);
    Some((frame, lines.collect::<Vec<_>>().join("\n")))
}
