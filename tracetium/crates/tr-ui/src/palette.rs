//! Brand slice 4 (BRAND.md §6): command palette – the field in the title row "<project> — search commands, parts, nets"
//! (Ctrl+Shift+P). Typing filters menu commands (with their RefEDA shortcut), schematic parts (designators of every
//! project sheet) and board nets; Up / Down pick, Enter or a click runs: a command does what its menu item does, a part
//! jumps there like Edit › Jump Component, a net selects its copper on the board and zooms onto it.

/// A menu command reachable from the palette (label = menu path, keys = the shortcut the menu shows).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCmd {
    OpenProject,
    OpenByPath,
    Save,
    SmartPdf,
    Validate,
    JumpComponent,
    FindText,
    ReplaceText,
    ParameterManager,
    UpdateFromLibraries,
    ManageVariants,
    Align,
    MoveBy,
    FlipSelection,
    SaveSnippet,
    InsertSnippet,
    FitDocument,
    Home,
    ThemeDark,
    ThemeLight,
    DesignRules,
    UpdatePcb,
    UpdateSchematics,
    ShowDifferences,
    CompareVersions,
    ComponentLinks,
    DesignRuleCheck,
    RepourAll,
    AddStitchingVias,
    CopyRoomLayout,
    CloseDocument,
    About,
}

impl PaletteCmd {
    pub const ALL: [PaletteCmd; 31] = [
        PaletteCmd::OpenProject,
        PaletteCmd::OpenByPath,
        PaletteCmd::Save,
        PaletteCmd::SmartPdf,
        PaletteCmd::Validate,
        PaletteCmd::JumpComponent,
        PaletteCmd::FindText,
        PaletteCmd::ReplaceText,
        PaletteCmd::ParameterManager,
        PaletteCmd::UpdateFromLibraries,
        PaletteCmd::ManageVariants,
        PaletteCmd::Align,
        PaletteCmd::MoveBy,
        PaletteCmd::FlipSelection,
        PaletteCmd::SaveSnippet,
        PaletteCmd::InsertSnippet,
        PaletteCmd::FitDocument,
        PaletteCmd::Home,
        PaletteCmd::ThemeDark,
        PaletteCmd::ThemeLight,
        PaletteCmd::DesignRules,
        PaletteCmd::UpdatePcb,
        PaletteCmd::UpdateSchematics,
        PaletteCmd::ShowDifferences,
        PaletteCmd::CompareVersions,
        PaletteCmd::ComponentLinks,
        PaletteCmd::DesignRuleCheck,
        PaletteCmd::RepourAll,
        PaletteCmd::AddStitchingVias,
        PaletteCmd::CopyRoomLayout,
        PaletteCmd::CloseDocument,
        PaletteCmd::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PaletteCmd::OpenProject => "File › Open Project…",
            PaletteCmd::OpenByPath => "File › Open Project by Path…",
            PaletteCmd::Save => "File › Save",
            PaletteCmd::SmartPdf => "File › Smart PDF…",
            PaletteCmd::Validate => "Project › Validate PCB Project",
            PaletteCmd::JumpComponent => "Edit › Jump Component…",
            PaletteCmd::FindText => "Edit › Find Text…",
            PaletteCmd::ReplaceText => "Edit › Replace Text…",
            PaletteCmd::ParameterManager => "Tools › Parameter Manager…",
            PaletteCmd::UpdateFromLibraries => "Tools › Update From Libraries…",
            PaletteCmd::ManageVariants => "Project › Variants › Manage Variants…",
            PaletteCmd::Align => "Edit › Align › Align…",
            PaletteCmd::MoveBy => "Edit › Move › Move Selection by X, Y…",
            PaletteCmd::FlipSelection => "Edit › Move › Flip Selection",
            PaletteCmd::SaveSnippet => "Edit › Snippet › Save Selection as Snippet…",
            PaletteCmd::InsertSnippet => "Edit › Snippet › Insert Snippet…",
            PaletteCmd::FitDocument => "View › Fit Document",
            PaletteCmd::Home => "View › Home",
            PaletteCmd::ThemeDark => "View › Theme › Dark",
            PaletteCmd::ThemeLight => "View › Theme › Light",
            PaletteCmd::DesignRules => "Design › Rules…",
            PaletteCmd::UpdatePcb => "Design › Update PCB Document",
            PaletteCmd::UpdateSchematics => "Design › Update Schematics",
            PaletteCmd::ShowDifferences => "Project › Show Differences…",
            PaletteCmd::CompareVersions => "Project › Compare Versions…",
            PaletteCmd::ComponentLinks => "Project › Component Links…",
            PaletteCmd::DesignRuleCheck => "Tools › Design Rule Check…",
            PaletteCmd::RepourAll => "Tools › Polygon Pours › Repour All",
            PaletteCmd::AddStitchingVias => "Tools › Via Stitching › Add Stitching Vias…",
            PaletteCmd::CopyRoomLayout => "Design › Copy Room Layout…",
            PaletteCmd::CloseDocument => "Window › Close Document",
            PaletteCmd::About => "Help › About Tracetium…",
        }
    }

    pub fn keys(self) -> &'static str {
        match self {
            PaletteCmd::OpenProject => "Ctrl+O",
            PaletteCmd::Save => "Ctrl+S",
            PaletteCmd::Validate => "C, C",
            PaletteCmd::JumpComponent => "J, C",
            PaletteCmd::FindText => "Ctrl+F",
            PaletteCmd::ReplaceText => "Ctrl+H",
            PaletteCmd::FitDocument => "V, D",
            PaletteCmd::DesignRules => "D, R",
            PaletteCmd::UpdatePcb => "D, U",
            PaletteCmd::DesignRuleCheck => "T, D",
            PaletteCmd::RepourAll => "T, G, A",
            PaletteCmd::CloseDocument => "Ctrl+F4",
            PaletteCmd::About => "F1",
            _ => "",
        }
    }
}

/// One palette row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteItem {
    Command(PaletteCmd),
    /// Schematic part: designator + the sheet it is on.
    Part(String, String),
    /// Board net: name + the board document.
    Net(String, String),
}

impl PaletteItem {
    /// Text the query is matched against and the row shows.
    pub fn text(&self) -> String {
        match self {
            PaletteItem::Command(c) => c.label().to_string(),
            PaletteItem::Part(d, sheet) => format!("Part {d} – {}", file_name(sheet)),
            PaletteItem::Net(n, board) => format!("Net {n} – {}", file_name(board)),
        }
    }

    /// Shortcut / kind shown right-aligned in monospace.
    pub fn hint(&self) -> &'static str {
        match self {
            PaletteItem::Command(c) => c.keys(),
            PaletteItem::Part(..) => "part",
            PaletteItem::Net(..) => "net",
        }
    }
}

fn file_name(p: &str) -> &str {
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

/// Every word of the query (case-insensitive) occurs in the row text; an empty query matches everything.
pub fn matches(query: &str, text: &str) -> bool {
    let t = text.to_lowercase();
    query
        .split_whitespace()
        .all(|w| t.contains(&w.to_lowercase()))
}

/// Rows for a query: commands first, then parts, then nets; a part / net whose name equals the query (any case) comes
/// first in its group. At most `max` rows.
pub fn filter(items: &[PaletteItem], query: &str, max: usize) -> Vec<PaletteItem> {
    let q = query.trim();
    let exact = |i: &PaletteItem| match i {
        PaletteItem::Part(d, _) | PaletteItem::Net(d, _) => d.eq_ignore_ascii_case(q),
        PaletteItem::Command(_) => false,
    };
    let group = |i: &PaletteItem| match i {
        PaletteItem::Command(_) => 0,
        PaletteItem::Part(..) => 1,
        PaletteItem::Net(..) => 2,
    };
    let mut v: Vec<&PaletteItem> = items.iter().filter(|i| matches(q, &i.text())).collect();
    v.sort_by_key(|i| (group(i), !exact(i)));
    v.into_iter().take(max).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_match_in_any_order_and_case() {
        assert!(matches("repour all", "Tools › Polygon Pours › Repour All"));
        assert!(matches("ALL rep", "Tools › Polygon Pours › Repour All"));
        assert!(!matches("repour sel", "Tools › Polygon Pours › Repour All"));
        assert!(matches("", "anything"));
    }

    #[test]
    fn exact_part_comes_first_and_groups_keep_their_order() {
        let items = vec![
            PaletteItem::Part("R10".into(), "A.SchDoc".into()),
            PaletteItem::Net("R1_N".into(), "B.PcbDoc".into()),
            PaletteItem::Part("R1".into(), "A.SchDoc".into()),
        ];
        let r = filter(&items, "r1", 10);
        assert_eq!(r[0], PaletteItem::Part("R1".into(), "A.SchDoc".into()));
        assert_eq!(r[1], PaletteItem::Part("R10".into(), "A.SchDoc".into()));
        assert!(matches!(r[2], PaletteItem::Net(..)));
    }
}
