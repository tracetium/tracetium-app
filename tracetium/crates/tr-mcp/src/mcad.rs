//! QUEUE Q-237: the boards of a project or a multi-board assembly for a mechanical design program –
//! `tracetium --mcad-snapshot <project> [--out <file.json>] [--models-dir <folder>]` and the MCP tool
//! `get_mcad_snapshot`.
//!
//! Both read the files on the disk through [`tr_mcad`], not the documents open in the window: a live link follows what
//! is saved. The tool is no command of a menu, so it does not go through a [`TracetiumApp`] method; it only looks up
//! which project is open and which folders it may read.

use crate::safety::inside_folder;
use crate::session::{failed, no_project, ok, project_roots, ToolError, ToolResult};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tr_mcad::kicad_models::KicadFolders;
use tr_mcad::snapshot::{export_models_dir, McadSnapshot};
use tr_mcad::source::{McadError, ProjectSource};
use tr_ui::TracetiumApp;

/// Largest answer of `get_mcad_snapshot`, bytes of JSON.
pub const MAX_ANSWER: usize = 256 * 1024;

const USAGE: &str =
    "usage: tracetium --mcad-snapshot <project> [--out <file.json>] [--models-dir <folder>]";

/// What `--mcad-snapshot` is asked for.
#[derive(Debug, Clone, PartialEq)]
struct Request {
    project: PathBuf,
    out: Option<PathBuf>,
    models_dir: Option<PathBuf>,
}

impl Request {
    fn parse(args: &[String]) -> Result<Request, String> {
        let (mut project, mut out, mut models_dir) = (None, None, None);
        let mut args = args.iter();
        while let Some(a) = args.next() {
            let (slot, value) = match a.as_str() {
                "--out" => (&mut out, args.next()),
                "--models-dir" => (&mut models_dir, args.next()),
                a if a.starts_with("--") => return Err(format!("unknown option {a}\n{USAGE}")),
                _ => (&mut project, Some(a)),
            };
            let value = value
                .map(|v| v.trim_matches('"'))
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| format!("{a}: a path is missing\n{USAGE}"))?;
            if slot.replace(PathBuf::from(value)).is_some() {
                return Err(format!("{a}: given twice\n{USAGE}"));
            }
        }
        Ok(Request {
            project: project.ok_or(USAGE)?,
            out,
            models_dir,
        })
    }
}

/// Runs `--mcad-snapshot` with the arguments after it. Returns the text for stdout: the JSON, or with `--out` one line
/// about what was written.
pub fn command_line(args: &[String]) -> Result<String, String> {
    let r = Request::parse(args)?;
    let project = std::path::absolute(&r.project).unwrap_or_else(|_| r.project.clone());
    let (mut snapshot, watched, steps) = ProjectSource::open(&project)
        .and_then(|s| s.skipping_unreadable_boards().load_with_models())
        .map_err(|e| e.to_string())?;
    if let Some(out) = &r.out {
        let real = |p: &Path| p.canonicalize().ok();
        if real(out).is_some_and(|o| watched.iter().any(|w| real(w).as_ref() == Some(&o))) {
            return Err(format!(
                "--out {}: this is a file of the design, which is only read",
                out.display()
            ));
        }
    }
    let written = match &r.models_dir {
        Some(dir) => {
            // the files get names of their own there, which a model of the design may have too
            let real = dir.canonicalize().ok();
            let of_design = |w: &&PathBuf| {
                w.is_file()
                    && real.is_some()
                    && w.parent().and_then(|p| p.canonicalize().ok()) == real
            };
            if let Some(w) = watched.iter().find(of_design) {
                return Err(format!(
                    "--models-dir {}: this folder has files of the design ({}); choose one for the STEP files alone",
                    dir.display(),
                    w.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
            let written = export_models_dir(&snapshot, &steps, dir)?;
            let out = r.out.as_ref().and_then(|o| o.canonicalize().ok());
            let is_out = |p: &&PathBuf| out.is_some() && p.canonicalize().ok() == out;
            if let Some(p) = written.files.values().find(is_out) {
                return Err(format!(
                    "--out {}: this is a STEP file of --models-dir",
                    p.display()
                ));
            }
            Some(written)
        }
        None => None,
    };
    if let Some(w) = &written {
        // with the board they are about, as the other warnings of a board
        for warning in &w.warnings {
            let board = snapshot
                .boards
                .iter_mut()
                .find(|b| Some(&b.board_id) == warning.board_id.as_ref());
            match board {
                Some(b) => b.warnings.push(warning.clone()),
                None => snapshot.warnings.push(warning.clone()),
            }
        }
    }
    let mut v = serde_json::to_value(&snapshot).map_err(|e| e.to_string())?;
    // the files a change of which gives another snapshot, also those a model may still arrive as
    v["watched_files"] = watched.iter().map(|p| json!(p.to_string_lossy())).collect();
    let mut files = 0;
    if let Some(written) = written {
        files = written.files.len();
        // the names a reader finds in that folder: `board:<board_id>` and `<model_id>`
        v["files"] = written
            .files
            .into_iter()
            .filter_map(|(id, p)| Some((id, json!(p.file_name()?.to_string_lossy()))))
            .collect::<serde_json::Map<_, _>>()
            .into();
    }
    let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    let Some(out) = &r.out else {
        return Ok(text);
    };
    write_whole(out, &(text + "\n"))?;
    Ok(format!(
        "mcad-snapshot: {}, {}",
        summary(&snapshot),
        count(files, "STEP file")
    ))
}

/// Writes `text` so that a program watching `path` never reads half of it: the STEP files are there first, then the
/// whole file appears under its name at once.
fn write_whole(path: &Path, text: &str) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut part = path.as_os_str().to_owned();
    part.push(format!(".{}.part", std::process::id()));
    let part = PathBuf::from(part);
    std::fs::write(&part, text).map_err(err)?;
    std::fs::rename(&part, path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        err(e)
    })
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// `Demo – 1 board, 2 parts, 0 warnings`
fn summary(s: &McadSnapshot) -> String {
    let parts = s.boards.iter().map(|b| b.parts.len()).sum();
    let warnings = s.boards.iter().map(|b| b.warnings.len()).sum::<usize>() + s.warnings.len();
    format!(
        "{} – {}, {}, {}",
        s.name,
        count(s.boards.len(), "board"),
        count(parts, "part"),
        count(warnings, "warning")
    )
}

pub(crate) fn get_mcad_snapshot(app: &mut TracetiumApp, args: &Value) -> ToolResult {
    let text_arg = |key: &str| {
        let v = args.get(key).and_then(Value::as_str).map(str::trim);
        v.filter(|s| !s.is_empty())
    };
    let open = app
        .project
        .as_ref()
        .map(|p| (p.dir.clone(), p.file.clone()));
    let mut folders = project_roots(app);
    folders.extend(open.iter().map(|(dir, _)| dir.clone()));
    let allowed = |p: &Path| folders.iter().any(|f| inside_folder(f, p).is_ok());
    let path = match (text_arg("project"), &open) {
        (Some(given), _) => {
            let given = PathBuf::from(given);
            let given = match &open {
                Some((dir, _)) => dir.join(given),
                None => given,
            };
            // the path that is checked is the path that is opened, whatever the working folder is
            let given = std::path::absolute(&given).unwrap_or(given);
            if !allowed(&given) {
                return Err(not_allowed(&given, &folders));
            }
            given
        }
        (None, Some((_, file))) => file.clone(),
        (None, None) => return Err(no_project()),
    };
    // a project may name boards and libraries anywhere: nothing outside is opened. The 3D models KiCad boards share are
    // in the folders set in KiCad.
    let env = |n: &str| std::env::var(n).ok();
    let mut readable = folders.clone();
    readable.extend(KicadFolders::of_this_computer().model_folders(&env));
    let mut snapshot = ProjectSource::open(&path)
        .and_then(|s| {
            s.skipping_unreadable_boards()
                .reading_only(gate(folders.clone(), readable))
                .load_snapshot()
        })
        .map_err(|e| match e {
            McadError::NotAllowed(p) => not_allowed(&p, &folders),
            e => failed(e.to_string()),
        })?;
    let summary = summary(&snapshot);
    if let Some(id) = text_arg("board") {
        let known: Vec<String> = snapshot.boards.iter().map(|b| b.board_id.clone()).collect();
        snapshot.boards.retain(|b| b.board_id == id);
        if snapshot.boards.is_empty() {
            return Err(ToolError::new("not_found", format!("No board {id:?}"))
                .hint(format!("boards: {}", known.join(", "))));
        }
    }
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let d = bounded(&snapshot, app.dirty_documents(), offset, MAX_ANSWER)
        .map_err(|e| failed(e).hint("ask for one board, or use tracetium --mcad-snapshot"))?;
    ok(summary, d)
}

/// May a file be read? A 3D model also from the folders in `for_models`. The boards of a project name the same few
/// files again and again, so an answer is kept.
fn gate(folders: Vec<PathBuf>, for_models: Vec<PathBuf>) -> impl Fn(&Path) -> bool + Send + Sync {
    let known = Mutex::new(BTreeMap::<PathBuf, bool>::new());
    move |p| {
        let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(answer) = known.get(p) {
            return *answer;
        }
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
        let model = ext.is_some_and(|e| ["step", "stp", "wrl"].contains(&e.as_str()));
        let from = if model { &for_models } else { &folders };
        let answer = from.iter().any(|f| inside_folder(f, p).is_ok());
        known.insert(p.to_path_buf(), answer);
        answer
    }
}

fn not_allowed(given: &Path, folders: &[PathBuf]) -> ToolError {
    let named: Vec<String> = folders.iter().map(|f| f.display().to_string()).collect();
    ToolError::new(
        "not_allowed",
        format!(
            "{} is outside the folders this tool reads: {}",
            given.display(),
            if named.is_empty() {
                "none (no project is open)".to_string()
            } else {
                named.join(", ")
            }
        ),
    )
    .hint("open the project with the tool open_project")
}

fn size(v: &Value) -> usize {
    v.to_string().len()
}

/// The lines of `all` that fit into `max` bytes of JSON, and how many more there are.
fn first_lines(all: Vec<String>, max: usize) -> Vec<String> {
    // the last line says how many are not listed
    let mut room = max.saturating_sub(40);
    let n = all.len();
    let mut v = Vec::new();
    for line in all {
        let need = size(&json!(line)) + 1;
        if need <= room {
            room -= need;
            v.push(line);
        }
    }
    if v.len() < n {
        v.push(format!("and {} more", n - v.len()));
    }
    v
}

/// Empties the list `v` and says what was in it, or `None` when nothing was.
fn take_list(v: &mut Value, what: &str) -> Option<String> {
    let n = v.as_array().map_or(0, Vec::len);
    (n > 0).then(|| {
        *v = json!([]);
        format!("{n} {what}")
    })
}

/// The snapshot and the `unsaved` documents as JSON of at most `max` bytes, with the parts of every board from `offset`
/// on. What does not fit is named in `left_out`; the outline and the parts matter most, so the lists of holes go first.
fn bounded(
    s: &McadSnapshot,
    unsaved: Vec<String>,
    offset: usize,
    max: usize,
) -> Result<Value, String> {
    let too_long = || Err("the boards do not fit into one answer".to_string());
    let line_room = max / 32;
    let mut v = serde_json::to_value(s).map_err(|e| e.to_string())?;
    v["unsaved"] = json!(first_lines(unsaved, line_room));
    v["left_out"] = json!([]);
    let room_for_all = max.saturating_sub(line_room);
    let mut left_out: Vec<String> = Vec::new();
    let mut parts: Vec<std::iter::Skip<std::vec::IntoIter<Value>>> = Vec::new();
    for b in v["boards"].as_array_mut().into_iter().flatten() {
        let list = match b["parts"].take() {
            Value::Array(l) => l,
            _ => Vec::new(),
        };
        b["parts_total"] = json!(list.len());
        b["parts"] = json!([]);
        parts.push(list.into_iter().skip(offset));
    }
    // everything but the parts takes at most half of the answer
    for (keys, what) in [
        (&["board_spec", "holes"][..], "holes"),
        (&["warnings"], "warnings"),
        (&["board_spec", "slots"], "slots"),
        (&["board_spec", "cutouts"], "cutouts"),
        (&["board_spec", "outline", "segments"], "outline segments"),
    ] {
        if size(&v) <= max / 2 {
            break;
        }
        let boards = v["boards"].as_array_mut().into_iter().flatten();
        for (b, entry) in boards.zip(&s.boards) {
            let list = keys.iter().fold(b, |v, k| &mut v[*k]);
            left_out.extend(take_list(list, what).map(|t| format!("{}: {t}", entry.board_id)));
        }
    }
    if size(&v) > max / 2 {
        left_out.extend(take_list(&mut v["warnings"], "warnings"));
    }
    let Some(mut room) = room_for_all.checked_sub(size(&v)) else {
        return too_long();
    };
    let one_board = s.boards.len() == 1;
    // where to go on comes first in left_out
    let mut next: Vec<String> = Vec::new();
    let boards = v["boards"].as_array_mut().into_iter().flatten();
    for ((b, rest), entry) in boards.zip(parts).zip(&s.boards) {
        let mut taken = Vec::new();
        for mut p in rest {
            if size(&p) > max / 8 {
                // one part must not stop the reading in parts
                let models = take_list(&mut p["models"], "3D models");
                let part = p["designator"].as_str().unwrap_or("?");
                left_out.extend(models.map(|t| format!("{} {part}: {t}", entry.board_id)));
            }
            let n = size(&p) + 1;
            if n > room {
                room = 0;
                break;
            }
            room -= n;
            taken.push(p);
        }
        let end = offset.saturating_add(taken.len());
        if end < entry.parts.len() {
            if one_board && taken.is_empty() {
                // the same question would get the same answer
                return too_long();
            }
            next.push(format!(
                "{}: parts {end} to {} (board = {:?}, offset = {end})",
                entry.board_id,
                entry.parts.len() - 1,
                entry.board_id
            ));
        }
        b["parts"] = Value::Array(taken);
    }
    next.append(&mut left_out);
    v["left_out"] = json!(first_lines(next, line_room));
    if size(&v) > max {
        return too_long();
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_arguments_in_any_order() {
        let want = Request {
            project: "a.kicad_pro".into(),
            out: Some("b.json".into()),
            models_dir: Some("m".into()),
        };
        for a in [
            ["a.kicad_pro", "--out", "b.json", "--models-dir", "m"],
            ["--models-dir", "m", "--out", "b.json", "\"a.kicad_pro\""],
        ] {
            assert_eq!(Request::parse(&args(&a)), Ok(want.clone()));
        }
        for bad in [
            &[][..],
            &["a", "--out"],
            &["a", "--out", "--models-dir", "m"],
            &["a", "b"],
            &["a", "--wat"],
        ] {
            assert!(Request::parse(&args(bad)).unwrap_err().contains("usage: "));
        }
    }

    fn sample(tag: &str) -> McadSnapshot {
        let dir = std::env::temp_dir().join(format!("tr-mcp-mcad-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let s = ProjectSource::open(&prj).unwrap().load_snapshot().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        s
    }

    /// A long outline is cut inside its object, and long paths do not make the answer longer than it may be.
    #[test]
    fn the_answer_keeps_its_form_and_its_size() {
        let mut s = sample("form");
        let mut segments = s.boards[0].board_spec.outline.segments.clone();
        while segments.len() < 8000 {
            segments.extend_from_within(..);
        }
        s.boards[0].board_spec.outline.segments = segments;
        s.boards[0].warnings.clear();
        let long = "x".repeat(4000);
        s.boards[0].board_id = long.clone();
        let unsaved = (0..100).map(|i| format!("{long}{i}")).collect();
        let v = bounded(&s, unsaved, 0, MAX_ANSWER).unwrap();
        assert!(size(&v) <= MAX_ANSWER, "{}", size(&v));
        let outline = &v["boards"][0]["board_spec"]["outline"];
        assert_eq!(outline, &json!({"segments": []}));
        let left = v["left_out"].to_string();
        assert!(left.contains(" outline segments"), "{left}");
        let last = v["unsaved"].as_array().unwrap().last().unwrap();
        assert!(last.as_str().unwrap().ends_with(" more"), "{last}");
        // the answer has the form of the snapshot
        serde_json::from_value::<McadSnapshot>(v).unwrap();

        // no answer rather than one that is too long
        s.boards = vec![s.boards[0].clone(); 100];
        assert!(bounded(&s, Vec::new(), 0, MAX_ANSWER).is_err());
    }

    #[test]
    fn a_part_that_does_not_fit_does_not_stop_the_reading() {
        let mut s = sample("part");
        let b = &mut s.boards[0];
        let model = tr_mcad::snapshot::McadModelRef {
            model_id: "step:0123456789abcdef".into(),
            source_path: "body.step".into(),
            sha256: "0".repeat(64),
            transform_4x4: tr_mcad::snapshot::IDENTITY_4X4,
            bbox_mm: [0.0; 6],
            kind: tr_mcad::snapshot::McadModelKind::EmbeddedStep,
        };
        let models = vec![model; 5000];
        let mut part = b.parts[0].clone();
        b.parts.clear();
        for i in 0..3 {
            part.designator = format!("U{i}");
            part.models = models.clone();
            b.parts.push(part.clone());
        }
        let v = bounded(&s, Vec::new(), 0, MAX_ANSWER).unwrap();
        assert_eq!(v["boards"][0]["parts"].as_array().unwrap().len(), 3);
        let left = v["left_out"].to_string();
        assert!(left.contains("U1: 5000 3D models"), "{left}");

        // a name nothing can be taken from: an error, not the same offset again
        s.boards[0].parts[1].designator = "U".repeat(MAX_ANSWER);
        let v = bounded(&s, Vec::new(), 0, MAX_ANSWER).unwrap();
        assert!(v["left_out"].to_string().contains("offset = 1"));
        assert!(bounded(&s, Vec::new(), 1, MAX_ANSWER).is_err());
    }

    #[test]
    fn a_large_board_is_cut_and_can_be_read_in_parts() {
        let mut s = sample("large");
        let b = &mut s.boards[0];
        let part = b.parts[0].clone();
        b.parts = (0..3000)
            .map(|i| {
                let mut p = part.clone();
                p.designator = format!("R{i}");
                p
            })
            .collect();
        let hole = tr_mcad::snapshot::McadHole {
            x_mm: 1.234567,
            y_mm: 7.654321,
            diameter_mm: 0.3,
        };
        b.board_spec.holes = vec![hole; 5000];

        let (mut seen, mut answers) = (Vec::new(), 0);
        while seen.len() < 3000 {
            let v = bounded(&s, Vec::new(), seen.len(), MAX_ANSWER).unwrap();
            assert!(size(&v) <= MAX_ANSWER, "{}", size(&v));
            assert_eq!(v["boards"][0]["parts_total"], 3000);
            let got = v["boards"][0]["parts"].as_array().unwrap();
            assert!(!got.is_empty());
            seen.extend(
                got.iter()
                    .map(|p| p["designator"].as_str().unwrap().to_string()),
            );
            let left = v["left_out"].to_string();
            assert!(left.contains("5000 holes"), "{left}");
            assert_eq!(left.contains("offset = "), seen.len() < 3000, "{left}");
            answers += 1;
        }
        assert!(answers > 1);
        assert_eq!(seen, (0..3000).map(|i| format!("R{i}")).collect::<Vec<_>>());
    }
}
