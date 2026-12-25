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
use std::path::{Path, PathBuf};
use tr_mcad::snapshot::{export_models_dir, McadSnapshot, McadWarningKind};
use tr_mcad::source::ProjectSource;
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
        Some(dir) => Some(export_models_dir(&snapshot, &steps, dir)?),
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
    let mut snapshot = ProjectSource::open(&path)
        .and_then(|s| s.skipping_unreadable_boards().load_snapshot())
        .map_err(|e| failed(e.to_string()))?;
    // an assembly may name boards anywhere
    let boards = snapshot.boards.iter().map(|b| &b.source_path);
    let left_out = snapshot
        .warnings
        .iter()
        .filter(|w| w.kind == McadWarningKind::UnreadableBoard)
        .filter_map(|w| w.path.as_ref());
    let mut files = boards.chain(left_out).map(Path::new);
    if let Some(p) = files.find(|p| !allowed(p)) {
        return Err(not_allowed(p, &folders));
    }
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
    let mut d = bounded(&snapshot, offset, MAX_ANSWER)
        .map_err(|e| failed(e).hint("ask for one board, or use tracetium --mcad-snapshot"))?;
    d["unsaved"] = json!(app.dirty_documents().iter().take(100).collect::<Vec<_>>());
    ok(summary, d)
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

/// The snapshot as JSON of at most `max` bytes, with the parts of every board from `offset` on. What does not fit is
/// named in `left_out`; the outline and the parts matter most, so the lists of holes go first.
fn bounded(s: &McadSnapshot, offset: usize, max: usize) -> Result<Value, String> {
    // room for left_out and the unsaved documents
    let max = max.saturating_sub(max / 16);
    let mut v = serde_json::to_value(s).map_err(|e| e.to_string())?;
    let mut left_out: Vec<String> = Vec::new();
    let mut parts: Vec<std::vec::IntoIter<Value>> = Vec::new();
    for b in v["boards"].as_array_mut().into_iter().flatten() {
        let list = match b["parts"].take() {
            Value::Array(l) => l,
            _ => Vec::new(),
        };
        b["parts_total"] = json!(list.len());
        b["parts"] = json!([]);
        parts.push(
            list.into_iter()
                .skip(offset)
                .collect::<Vec<_>>()
                .into_iter(),
        );
    }
    // everything but the parts takes at most half of the answer
    for keys in [
        &["board_spec", "holes"][..],
        &["warnings"],
        &["board_spec", "slots"],
        &["board_spec", "cutouts"],
        &["board_spec", "outline"],
    ] {
        if size(&v) <= max / 2 {
            break;
        }
        for (b, entry) in v["boards"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .zip(&s.boards)
        {
            let slot = keys.iter().fold(b, |v, k| &mut v[*k]);
            let what = keys.last().unwrap_or(&"");
            let n = match slot.as_array() {
                Some(l) if l.is_empty() => continue,
                Some(l) => format!("{} ", l.len()),
                None => String::new(),
            };
            *slot = json!([]);
            left_out.push(format!("{}: {n}{what}", entry.board_id));
        }
    }
    let mut room = max.saturating_sub(size(&v));
    if size(&v) > max {
        return Err("the boards do not fit into one answer".into());
    }
    let boards = v["boards"].as_array_mut().into_iter().flatten();
    for ((b, rest), entry) in boards.zip(parts).zip(&s.boards) {
        let mut taken = Vec::new();
        for p in rest {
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
            left_out.push(format!(
                "{}: parts {end} to {} (board = {:?}, offset = {end})",
                entry.board_id,
                entry.parts.len() - 1,
                entry.board_id
            ));
        }
        b["parts"] = Value::Array(taken);
    }
    left_out.truncate(50);
    v["left_out"] = json!(left_out);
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

    #[test]
    fn a_large_board_is_cut_and_can_be_read_in_parts() {
        let dir = std::env::temp_dir().join(format!("tr-mcp-mcad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let mut s = ProjectSource::open(&prj).unwrap().load_snapshot().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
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
            let v = bounded(&s, seen.len(), MAX_ANSWER).unwrap();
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
