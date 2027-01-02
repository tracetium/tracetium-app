//! OutJob reader (R4): the output list of a reference-tool OutJob file (INI text: `[OutputGroup1]` with
//! `OutputType<n>` / `OutputName<n>` / `OutputDocumentPath<n>` / `OutputVariantName<n>` / `OutputEnabled<n>`).
//! Output settings (R20261103T0608): `Configuration<n>_Name<m>` / `Configuration<n>_Item<m>` pairs are kept per output;
//! an item is either a plain value or a `Record=<View>|Key=Value|…` record ([`parse_record`]). Pick-and-place settings
//! (`Record=PickPlaceView`) are decoded into [`PnpSettings`]. Output media: `OutputMedium<m>` / `OutputMedium<m>_Type`
//! and the per-output assignment `OutputEnabled<n>_OutputMedium<m>` (0 = not in that medium).

/// One output of an OutJob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutJobOutput {
    /// 1-based index in the file.
    pub index: u32,
    /// Reference-tool output type, e.g. "Gerber X2", "Pick Place", "BOM_PartType", "ExportSTEP".
    pub kind: String,
    pub name: String,
    pub document: String,
    pub variant: String,
    pub enabled: bool,
    /// `Configuration<n>_Name<m>` → `Configuration<n>_Item<m>`, in `m` order.
    pub config: Vec<(String, String)>,
    /// Media this output is assigned to: (medium index `m`, order number), only non-zero entries.
    pub media: Vec<(u32, u32)>,
}

/// One output medium of an OutJob (`OutputMedium<m>=PDF`, `OutputMedium<m>_Type=Publish`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OutJobMedium {
    pub index: u32,
    /// Medium name, e.g. "Folder Structure", "PDF".
    pub name: String,
    /// Medium type, e.g. "GeneratedFiles", "Publish", "Printer", "Multimedia".
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OutJob {
    pub name: String,
    pub outputs: Vec<OutJobOutput>,
    pub media: Vec<OutJobMedium>,
    /// OutJob-wide variant (`VariantName`, "[No Variations]" = none).
    pub variant: String,
    /// `VariantScope=1`: the OutJob-wide variant applies to every output (the corpus release outputs carry it in the
    /// P&P header although each output names another variant); 0 = each output's own `OutputVariantName`.
    pub variant_scope: u32,
    /// `[PublishSettings]` per medium index: folder / file naming.
    pub publish: Vec<OutJobPublish>,
}

/// Naming of a medium's outputs (`[PublishSettings]`, keys suffixed with the medium index). Values starting with
/// `=` are expressions ([`eval_name`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OutJobPublish {
    pub medium: u32,
    /// `OutputPathMedia<m>`: folder of the medium under the project outputs folder (empty = none).
    pub path_media: String,
    /// `OutputPathOutputer<m>`: "[Output Type]" (folder per output type), "[Output Custom]" (the
    /// `OutputPathOutputerValue<m>` expression), …
    pub outputer: String,
    pub outputer_value: String,
    /// `OutputFileNameMulti<m>`: file name (without extension) of an output's files.
    pub file_name_multi: String,
    /// `UseOutputNameForMulti<m>`.
    pub use_output_name_for_multi: bool,
}

impl OutJob {
    /// The variant an output is generated for (`None` = no variations) per `VariantScope`.
    pub fn variant_of(&self, o: &OutJobOutput) -> Option<String> {
        let v = if self.variant_scope == 1 {
            &self.variant
        } else {
            &o.variant
        };
        (!v.is_empty() && v != "[No Variations]").then(|| v.clone())
    }
    /// The first medium of type "GeneratedFiles" (Folder Structure) the output is assigned to, with its naming.
    pub fn folder_publish(&self, o: &OutJobOutput) -> Option<&OutJobPublish> {
        o.media
            .iter()
            .filter(|(m, _)| {
                self.media
                    .iter()
                    .any(|x| x.index == *m && x.kind == "GeneratedFiles")
            })
            .find_map(|(m, _)| self.publish.iter().find(|p| p.medium == *m))
    }
}

/// The value an OutJob naming expression gets for `OutputType` – the reference's folder label of an output type.
/// Proven by the corpus release outputs: Pick Place, BOM (BOM_PartType), GerberX2 (Gerber X2), ExportSTEP,
/// PCBDrawing, Test Points (Test Points For Assembly); any other type = its own name (UNPROVEN).
pub fn output_type_label(kind: &str) -> &str {
    match kind {
        "BOM_PartType" => "BOM",
        "Gerber X2" => "GerberX2",
        "Test Points For Assembly" => "Test Points",
        k => k,
    }
}

/// Evaluate an OutJob naming value: a plain value is taken literally; `=a+'b'+c` concatenates quoted literals and
/// names (`lookup`, e.g. ProjectName / OutputType / OutputName / project parameters – unknown names give "").
pub fn eval_name(value: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let Some(expr) = value.strip_prefix('=') else {
        return value.to_string();
    };
    let mut out = String::new();
    let mut chars = expr.chars().peekable();
    let mut name = String::new();
    let flush = |name: &mut String, out: &mut String| {
        let n = name.trim();
        if !n.is_empty() {
            out.push_str(&lookup(n).unwrap_or_default());
        }
        name.clear();
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                flush(&mut name, &mut out);
                // quoted literal; '' inside = one quote
                loop {
                    match chars.next() {
                        Some('\'') if chars.peek() == Some(&'\'') => {
                            chars.next();
                            out.push('\'');
                        }
                        Some('\'') | None => break,
                        Some(x) => out.push(x),
                    }
                }
            }
            '+' => flush(&mut name, &mut out),
            x => name.push(x),
        }
    }
    flush(&mut name, &mut out);
    out
}

/// `Key=Value|Key=Value` record of an OutJob configuration item, in file order (keys are not unique-checked).
pub fn parse_record(item: &str) -> Vec<(String, String)> {
    item.split('|')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// The layer ids of a layer set (`…,<layer id>~1,…`) with the flag set.
fn set_layers(set: &str) -> Vec<u32> {
    set.split(',')
        .filter_map(|e| e.split_once('~'))
        .filter(|(_, f)| f.trim() == "1")
        .filter_map(|(id, _)| id.trim().parse::<u32>().ok())
        .collect()
}

/// The name of a layer id of a layer set, for messages.
fn layer_set_name(id: u32) -> String {
    match (id >> 16, id & 0xFFFF) {
        (0x0100, 1) => "Top Layer".into(),
        (0x0100, 0xFFFF) => "Bottom Layer".into(),
        (0x0100, n @ 2..) => format!("Mid-Layer {}", n - 1),
        (0x0101, n) => format!("Internal Plane {n}"),
        (0x0102, n) => format!("Mechanical {n}"),
        _ => format!("layer {id}"),
    }
}

impl OutJobOutput {
    /// The configuration record whose `Record=` value is `view` (e.g. "PickPlaceView"), parsed.
    pub fn record(&self, view: &str) -> Option<Vec<(String, String)>> {
        self.config
            .iter()
            .map(|(_, item)| parse_record(item))
            .find(|r| r.iter().any(|(k, v)| k == "Record" && v == view))
    }
    /// A plain configuration item by its name (e.g. BOM "VisibleOrder").
    pub fn item(&self, name: &str) -> Option<&str> {
        self.config
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
    /// Layers a Gerber X2 output plots (`Record=GerberX2View`, `PlotX2.Set=…,<layer id>~1,…`): the reference's layer
    /// ids with the plot flag set (`None` without such a record).
    pub fn gerber_plot_layers(&self) -> Option<Vec<u32>> {
        let r = self.record("GerberX2View")?;
        let set = r
            .iter()
            .find(|(k, _)| k == "PlotX2.Set")
            .map(|(_, v)| v.as_str())?;
        Some(set_layers(set))
    }
    /// Mechanical layer numbers among [`Self::gerber_plot_layers`] (reference layer id 0x0102_00nn = Mechanical n).
    pub fn gerber_plot_mechanical(&self) -> Vec<u16> {
        self.gerber_plot_layers()
            .unwrap_or_default()
            .into_iter()
            .filter(|id| id >> 16 == 0x0102)
            .map(|id| (id & 0xFFFF) as u16)
            .collect()
    }
    /// The layers of the layer sets `name` of this output's records (`<name>.Set=…,<layer id>~1,…`), by name.
    fn layers_in(&self, name: &str) -> Vec<String> {
        let mut ids: Vec<u32> = Vec::new();
        for (_, item) in &self.config {
            for (_, set) in parse_record(item)
                .iter()
                .filter(|(k, _)| k.strip_suffix(".Set") == Some(name))
            {
                ids.extend(set_layers(set));
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().map(layer_set_name).collect()
    }
    /// Settings of a Gerber output that change the content of its files and that this program does not apply yet, one
    /// message each: layers added to all plots (`AddToAllPlots.Set`: in copper, masks, paste and overlay, not in the
    /// outline; measured) and mirrored files (`Mirror.Set`: nothing in the file says so; measured).
    pub fn gerber_settings_not_applied(&self) -> Vec<String> {
        let mut out = Vec::new();
        let added = self.layers_in("AddToAllPlots");
        if !added.is_empty() {
            out.push(format!(
                "[Warning] {}: objects of {} belong in every plot (Add to All Plots), but this is not supported yet. They are missing in the copper, plane, solder mask, paste and overlay files.",
                self.name,
                added.join(", ")
            ));
        }
        let mirrored = self.layers_in("Mirror");
        if !mirrored.is_empty() {
            out.push(format!(
                "[Warning] {}: mirrored files are not supported yet. Written unmirrored: {}.",
                self.name,
                mirrored.join(", ")
            ));
        }
        out
    }
    /// Does this output ask for the absolute origin (`OriginPosition=Absolute` in one of its records)? Without the key,
    /// and in a new output, coordinates count from the board origin (measured with RefEDA 26.10: NC Drill, Gerber,
    /// test points). A Gerber X2 output ignores the key there.
    pub fn absolute_origin(&self) -> bool {
        self.kind != "Gerber X2"
            && self.config.iter().any(|(_, item)| {
                parse_record(item).iter().any(|(k, v)| {
                    k == "OriginPosition" && v.trim().eq_ignore_ascii_case("absolute")
                })
            })
    }
    /// Pick-and-place settings of a "Pick Place" output (`None` when the output has no PickPlaceView record).
    pub fn pnp_settings(&self) -> Option<PnpSettings> {
        self.record("PickPlaceView")
            .map(|r| PnpSettings::from_record(&r))
    }
}

/// One pick-and-place column of the reference tool's P&P setup (`Column#k=Name:…,Fixed:…,Metric:…,Visible:…,Position:…`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PnpColumn {
    pub name: String,
    /// Built-in column (true) or a component parameter (false).
    pub fixed: bool,
    /// Length column (written with the unit).
    pub metric: bool,
    pub visible: bool,
    pub position: i64,
}

/// Pick-and-place output settings (`Record=PickPlaceView`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PnpSettings {
    /// `Units=Metric` (else Imperial).
    pub metric: bool,
    pub csv: bool,
    pub text: bool,
    pub show_units: bool,
    /// Decimal separator (`Separator=.`).
    pub separator: String,
    pub include_variations: bool,
    pub include_standard_no_bom: bool,
    pub y_flip: bool,
    pub filter_active: bool,
    pub columns: Vec<PnpColumn>,
}

impl Default for PnpSettings {
    /// The reference tool's default P&P setup as stored in every corpus OutJob: metric, CSV, units shown, columns
    /// Designator, Center-X, Center-Y, Layer, Rotation.
    fn default() -> Self {
        let col = |name: &str, metric: bool, visible: bool, position: i64| PnpColumn {
            name: name.into(),
            fixed: true,
            metric,
            visible,
            position,
        };
        PnpSettings {
            metric: true,
            csv: true,
            text: false,
            show_units: true,
            separator: ".".into(),
            include_variations: false,
            include_standard_no_bom: false,
            y_flip: false,
            filter_active: false,
            columns: vec![
                col("Designator", false, true, 0),
                col("Comment", false, false, 1),
                col("Layer", false, true, 6),
                col("Footprint", false, false, 2),
                col("Footprint Description", false, false, 3),
                col("Center-X", true, true, 4),
                col("Center-Y", true, true, 5),
                col("Rotation", false, true, 7),
                col("Description", false, false, 8),
            ],
        }
    }
}

impl PnpSettings {
    pub fn from_record(r: &[(String, String)]) -> PnpSettings {
        let get = |k: &str| r.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
        let flag = |k: &str, d: bool| get(k).map(|v| v.eq_ignore_ascii_case("True")).unwrap_or(d);
        let mut columns = Vec::new();
        for (k, v) in r {
            if !k.starts_with("Column#") {
                continue;
            }
            let f: Vec<(&str, &str)> = v.split(',').filter_map(|x| x.split_once(':')).collect();
            let g = |n: &str| f.iter().find(|(a, _)| *a == n).map(|(_, b)| *b);
            let t = |n: &str| g(n).is_some_and(|b| b.eq_ignore_ascii_case("True"));
            columns.push(PnpColumn {
                name: g("Name").unwrap_or_default().to_string(),
                fixed: t("Fixed"),
                metric: t("Metric"),
                visible: t("Visible"),
                position: g("Position")
                    .and_then(|p| p.trim().parse().ok())
                    .unwrap_or(i64::MAX),
            });
        }
        let d = PnpSettings::default();
        PnpSettings {
            metric: get("Units")
                .map(|u| !u.eq_ignore_ascii_case("Imperial"))
                .unwrap_or(true),
            csv: flag("GenerateCSVFormat", true),
            text: flag("GenerateTextFormat", false),
            show_units: flag("ShowUnits", true),
            separator: get("Separator")
                .filter(|s| !s.is_empty())
                .unwrap_or(".")
                .to_string(),
            include_variations: flag("IncludeVariations", false),
            include_standard_no_bom: flag("IncludeStandardNoBOM", false),
            y_flip: flag("YFlip", false),
            filter_active: flag("FilterActive", false),
            columns: if columns.is_empty() {
                d.columns
            } else {
                columns
            },
        }
    }
    /// Visible columns in output order (`Position`, then file order).
    pub fn visible_columns(&self) -> Vec<&PnpColumn> {
        let mut v: Vec<&PnpColumn> = self.columns.iter().filter(|c| c.visible).collect();
        v.sort_by_key(|c| c.position);
        v
    }
}

/// Parse OutJob text (CR LF or LF).
pub fn parse_outjob(text: &str) -> OutJob {
    let mut job = OutJob::default();
    let mut section = String::new();
    let mut by: std::collections::BTreeMap<u32, OutJobOutput> = Default::default();
    let mut cfg: std::collections::BTreeMap<(u32, u32), (String, String)> = Default::default();
    let mut media: Vec<OutJobMedium> = Vec::new();
    for line in text.lines() {
        let l = line.trim_end_matches('\r');
        if let Some(s) = l.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = s.to_string();
            continue;
        }
        if section == "PublishSettings" {
            if let Some((k, v)) = l.split_once('=') {
                for (prefix, field) in [
                    ("OutputPathMedia", 0),
                    ("OutputPathOutputerValue", 2),
                    ("OutputPathOutputer", 1),
                    ("OutputFileNameMulti", 3),
                    ("UseOutputNameForMulti", 4),
                ] {
                    let Some(m) = k.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok()) else {
                        continue;
                    };
                    let i = match job.publish.iter().position(|p| p.medium == m) {
                        Some(i) => i,
                        None => {
                            job.publish.push(OutJobPublish {
                                medium: m,
                                ..Default::default()
                            });
                            job.publish.len() - 1
                        }
                    };
                    let p = &mut job.publish[i];
                    match field {
                        0 => p.path_media = v.to_string(),
                        1 => p.outputer = v.to_string(),
                        2 => p.outputer_value = v.to_string(),
                        3 => p.file_name_multi = v.to_string(),
                        _ => p.use_output_name_for_multi = v.trim() == "1",
                    }
                    break;
                }
            }
            continue;
        }
        if section != "OutputGroup1" {
            continue;
        }
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        if k == "Name" {
            job.name = v.to_string();
            continue;
        }
        if k == "VariantName" {
            job.variant = v.to_string();
            continue;
        }
        if k == "VariantScope" {
            job.variant_scope = v.trim().parse().unwrap_or(0);
            continue;
        }
        let blank = |n: u32| OutJobOutput {
            index: n,
            kind: String::new(),
            name: String::new(),
            document: String::new(),
            variant: String::new(),
            enabled: false,
            config: Vec::new(),
            media: Vec::new(),
        };
        // OutputMedium<m> / OutputMedium<m>_Type
        if let Some(rest) = k.strip_prefix("OutputMedium") {
            let (num, ty) = match rest.strip_suffix("_Type") {
                Some(n) => (n, true),
                None => (rest, false),
            };
            if let Ok(m) = num.parse::<u32>() {
                let i = match media.iter().position(|x: &OutJobMedium| x.index == m) {
                    Some(i) => i,
                    None => {
                        media.push(OutJobMedium {
                            index: m,
                            ..Default::default()
                        });
                        media.len() - 1
                    }
                };
                if ty {
                    media[i].kind = v.to_string();
                } else {
                    media[i].name = v.to_string();
                }
                continue;
            }
        }
        // OutputEnabled<n>_OutputMedium<m>=<order>
        if let Some((a, b)) = k
            .strip_prefix("OutputEnabled")
            .and_then(|r| r.split_once("_OutputMedium"))
        {
            if let (Ok(n), Ok(m), Ok(order)) =
                (a.parse::<u32>(), b.parse::<u32>(), v.trim().parse::<u32>())
            {
                if order > 0 {
                    by.entry(n)
                        .or_insert_with(|| blank(n))
                        .media
                        .push((m, order));
                }
            }
            continue;
        }
        // Configuration<n>_Name<m> / Configuration<n>_Item<m>
        if let Some((a, b)) = k
            .strip_prefix("Configuration")
            .and_then(|r| r.split_once('_'))
        {
            if let Ok(n) = a.parse::<u32>() {
                let (is_name, m) = if let Some(m) = b.strip_prefix("Name") {
                    (true, m.parse::<u32>().ok())
                } else if let Some(m) = b.strip_prefix("Item") {
                    (false, m.parse::<u32>().ok())
                } else {
                    (false, None)
                };
                if let Some(m) = m {
                    let e = cfg
                        .entry((n, m))
                        .or_insert_with(|| (String::new(), String::new()));
                    if is_name {
                        e.0 = v.to_string();
                    } else {
                        e.1 = v.to_string();
                    }
                }
                continue;
            }
        }
        for (prefix, field) in [
            ("OutputType", 0),
            ("OutputName", 1),
            ("OutputDocumentPath", 2),
            ("OutputVariantName", 3),
            ("OutputEnabled", 4),
        ] {
            let Some(n) = k.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let o = by.entry(n).or_insert_with(|| blank(n));
            match field {
                0 => o.kind = v.to_string(),
                1 => o.name = v.to_string(),
                2 => o.document = v.to_string(),
                3 => o.variant = v.to_string(),
                _ => o.enabled = v.trim() == "1",
            }
        }
    }
    for ((n, _), item) in cfg {
        if let Some(o) = by.get_mut(&n) {
            o.config.push(item);
        }
    }
    media.sort_by_key(|m| m.index);
    job.publish.sort_by_key(|p| p.medium);
    job.media = media;
    job.outputs = by.into_values().filter(|o| !o.kind.is_empty()).collect();
    job
}

/// Read an output job in the encoding of a project file: both name the same variants.
pub fn read_outjob(path: &std::path::Path) -> crate::Result<OutJob> {
    let b = std::fs::read(path)?;
    Ok(parse_outjob(&crate::project::project_text(b)))
}
