//! Special strings whose value is not stored anywhere (`=CurrentDate`, `=DocumentFullPathAndName`, …; QUEUE Q-383). The
//! painter reads neither the clock nor the disk: whoever paints a sheet hands the values in with [`with_system_texts`].
use std::cell::RefCell;
use std::rc::Rc;

/// One of these special strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemText {
    CurrentDate,
    CurrentTime,
    ModifiedDate,
    DocumentFullPathAndName,
    ProjectName,
    ApplicationBuildNumber,
    VariantName,
}

impl SystemText {
    pub const ALL: [SystemText; 7] = [
        SystemText::CurrentDate,
        SystemText::CurrentTime,
        SystemText::ModifiedDate,
        SystemText::DocumentFullPathAndName,
        SystemText::ProjectName,
        SystemText::ApplicationBuildNumber,
        SystemText::VariantName,
    ];

    /// The name as a sheet writes it behind the `=`.
    pub fn name(self) -> &'static str {
        match self {
            SystemText::CurrentDate => "CurrentDate",
            SystemText::CurrentTime => "CurrentTime",
            SystemText::ModifiedDate => "ModifiedDate",
            SystemText::DocumentFullPathAndName => "DocumentFullPathAndName",
            SystemText::ProjectName => "ProjectName",
            SystemText::ApplicationBuildNumber => "Application_BuildNumber",
            SystemText::VariantName => "VariantName",
        }
    }
}

/// The values for one sheet, asked only for the names its texts use; `None` = no value (the text shows what it would
/// without this module).
pub type SystemValues = Rc<dyn Fn(SystemText) -> Option<String>>;

thread_local! {
    /// The values of the sheet painted on this thread ([`with_system_texts`]).
    static VALUES: RefCell<Option<SystemValues>> = const { RefCell::new(None) };
}

/// Run `f`, which paints (or reads the shown texts of) one sheet, with the sheet's own `values`. `None`: no values, as
/// for a library symbol.
pub fn with_system_texts<R>(values: Option<SystemValues>, f: impl FnOnce() -> R) -> R {
    let old = VALUES.with(|v| v.replace(values));
    let _back = crate::palette::AtEnd(|| {
        VALUES.with(|v| v.replace(old.clone()));
    });
    f()
}

/// The value of `text` for the sheet painted on this thread.
pub(super) fn value(text: SystemText) -> Option<String> {
    // (a headless inventory never depends on the open project)
    if super::HEADLESS.with(|h| h.get()) {
        return None;
    }
    let values = VALUES.with(|v| v.borrow().clone())?;
    values(text)
}

/// [`value`] by the name behind the `=` (case-insensitive like every other name).
pub(super) fn by_name(name: &str) -> Option<String> {
    let text = SystemText::ALL
        .into_iter()
        .find(|t| t.name().eq_ignore_ascii_case(name))?;
    value(text)
}

#[cfg(test)]
mod tests {
    use super::super::{special_string, special_string_source, title_block_file, Special};
    use super::*;
    use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
    use tr_model::units::mil;

    /// A sheet with the document parameters `(name, text)`.
    fn sheet(params: &[(&str, &str)]) -> Sheet {
        let mut objects = vec![SchObject::new(SchId(0), SchKind::Sheet)];
        for (name, text) in params {
            let mut o = SchObject::new(SchId(objects.len() as u32), SchKind::Parameter);
            (o.name, o.text) = (name.to_string(), text.to_string());
            objects.push(o);
        }
        Sheet {
            file_name: "Power.SchDoc".into(),
            width: mil(11000.0),
            height: mil(8500.0),
            fonts: Vec::new(),
            snap_grid: mil(100.0),
            visible_grid: mil(100.0),
            area_color: 0,
            border: true,
            objects,
            header: Default::default(),
            raw_header: None,
            additional: Vec::new(),
        }
    }

    fn values(path: &'static str) -> Option<SystemValues> {
        Some(Rc::new(move |t| match t {
            SystemText::CurrentDate => Some("22.11.2026".into()),
            SystemText::CurrentTime => Some("3:49:01".into()),
            SystemText::DocumentFullPathAndName => Some(path.into()),
            _ => None,
        }))
    }

    #[test]
    fn a_system_value_wins_over_every_document_parameter_of_its_name() {
        let s = sheet(&[
            ("CurrentDate", "*"),
            ("CurrentTime", "at noon"),
            ("SheetNumber", "*"),
            ("ProjectName", "*"),
        ]);
        assert_eq!(special_string(&s, "=CurrentDate"), "*");
        with_system_texts(values("C:\\a\\Power.SchDoc"), || {
            let (shown, state, from_project) = special_string_source(&s, "=CurrentDate");
            assert_eq!((&*shown, state), ("22.11.2026", Special::Resolved));
            assert!(!from_project);
            assert_eq!(special_string(&s, "=currentdate"), "22.11.2026");
            assert_eq!(special_string(&s, "=CurrentTime"), "3:49:01");
            assert_eq!(
                special_string(&s, "=CurrentDate+' '+SheetNumber"),
                "22.11.2026 *"
            );
            // no value given: as without this module
            assert_eq!(special_string(&s, "=ProjectName"), "*");
            assert_eq!(special_string(&s, "=ModifiedDate"), "=ModifiedDate");
        });
        assert_eq!(special_string(&s, "=CurrentDate"), "*");
        assert_eq!(special_string(&s, "=CurrentTime"), "at noon");
    }

    #[test]
    fn two_sheets_of_one_name_show_their_own_path() {
        let s = sheet(&[]);
        let shown = |path| {
            with_system_texts(values(path), || {
                let full = special_string(&s, "=DocumentFullPathAndName").into_owned();
                (full, title_block_file(&s))
            })
        };
        let of = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            shown("C:\\P\\Q\\a\\Power.SchDoc"),
            of("C:\\P\\Q\\a\\Power.SchDoc", "C:\\P\\..\\Power.SchDoc")
        );
        assert_eq!(
            shown("D:\\R\\S\\b\\Power.SchDoc"),
            of("D:\\R\\S\\b\\Power.SchDoc", "D:\\R\\..\\Power.SchDoc")
        );
    }
}
