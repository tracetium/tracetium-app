//! QUEUE Q-014 (P-env-0149): the close commands – close one document, all documents of the same kind, all documents,
//! Close Project Documents, Close Project, Window › Close All – each asking Save / Don't Save / Cancel for every
//! modified document first (RUNBOOK §4g). Menu wording follows the reference documentation summary; the exact
//! RefEDA captions of the tab menu are UNVERIFIED.

/// Kind of a document for "Close All <kind> Documents" (by file extension, like the editor kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocGroup {
    Schematic,
    Pcb,
    SchLib,
    PcbLib,
    Other,
}

impl DocGroup {
    pub fn of(doc: &str) -> DocGroup {
        let name = doc.rsplit(['\\', '/']).next().unwrap_or(doc);
        // library component tabs carry "<lib>|<component>" keys – the library file decides
        let file = name.split('|').next().unwrap_or(name).to_ascii_lowercase();
        let ext = file.rsplit('.').next().unwrap_or("");
        match ext {
            "schdoc" => DocGroup::Schematic,
            "pcbdoc" => DocGroup::Pcb,
            "schlib" => DocGroup::SchLib,
            "pcblib" => DocGroup::PcbLib,
            _ => DocGroup::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DocGroup::Schematic => "Schematic",
            DocGroup::Pcb => "PCB",
            DocGroup::SchLib => "Schematic Library",
            DocGroup::PcbLib => "PCB Library",
            DocGroup::Other => "Other",
        }
    }

    /// Caption of the tab menu entry.
    pub fn close_all_caption(self) -> String {
        format!("Close All {} Documents", self.label())
    }
}

/// What a close command closes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseScope {
    /// One document (tab right-click › Close <name>, File › Close / Ctrl+F4).
    Doc(String),
    /// Every open document of the same kind as this one (tab right-click).
    SameKind(String),
    /// Every open document (tab right-click › Close All Documents, Window › Close Documents).
    AllDocuments,
    /// Project › Close Project Documents / project right-click: the project's open documents, the project stays.
    ProjectDocuments,
    /// Project › Close Project / project right-click: the documents, then the project.
    Project,
    /// Window › Close All: everything (documents and the project).
    All,
}

/// What happens once every modified document is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseThen {
    Nothing,
    /// File › Exit / the window's close button.
    Exit,
    /// Close the project (Close Project, Window › Close All).
    CloseProject,
    /// Open this project input (another project replaces the open one – Open / Recent / Create Project).
    Open(String),
}

impl CloseScope {
    /// The documents to close out of the open document tabs, and what follows.
    pub fn plan(&self, open: &[String]) -> (Vec<String>, CloseThen) {
        match self {
            CloseScope::Doc(d) => (vec![d.clone()], CloseThen::Nothing),
            CloseScope::SameKind(d) => {
                let g = DocGroup::of(d);
                (
                    open.iter()
                        .filter(|o| DocGroup::of(o) == g)
                        .cloned()
                        .collect(),
                    CloseThen::Nothing,
                )
            }
            CloseScope::AllDocuments | CloseScope::ProjectDocuments => {
                (open.to_vec(), CloseThen::Nothing)
            }
            CloseScope::Project | CloseScope::All => (open.to_vec(), CloseThen::CloseProject),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_extension() {
        assert_eq!(DocGroup::of("Top.SchDoc"), DocGroup::Schematic);
        assert_eq!(DocGroup::of("sub\\Child.SCHDOC"), DocGroup::Schematic);
        assert_eq!(DocGroup::of("Demo.PcbDoc"), DocGroup::Pcb);
        assert_eq!(DocGroup::of("Sample.SchLib|R"), DocGroup::SchLib);
        assert_eq!(DocGroup::of("Sample.PcbLib"), DocGroup::PcbLib);
        assert_eq!(DocGroup::of("Demo.OutJob"), DocGroup::Other);
        assert_eq!(
            DocGroup::Schematic.close_all_caption(),
            "Close All Schematic Documents"
        );
    }

    #[test]
    fn plans() {
        let open: Vec<String> = ["Top.SchDoc", "Demo.PcbDoc", "Child.SchDoc"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (d, t) = CloseScope::SameKind("Child.SchDoc".into()).plan(&open);
        assert_eq!(d, vec!["Top.SchDoc", "Child.SchDoc"]);
        assert_eq!(t, CloseThen::Nothing);
        let (d, t) = CloseScope::Project.plan(&open);
        assert_eq!(d.len(), 3);
        assert_eq!(t, CloseThen::CloseProject);
        let (d, t) = CloseScope::Doc("Demo.PcbDoc".into()).plan(&open);
        assert_eq!(
            (d, t),
            (vec!["Demo.PcbDoc".to_string()], CloseThen::Nothing)
        );
    }
}
