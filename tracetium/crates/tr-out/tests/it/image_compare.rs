//! The document checks (`ipc2581_check.py`, `odbpp_check.py`) compare areas where a document and the Gerber file put
//! the same image into different objects (`image_compare.py`). Here the Gerber file of a passed check is damaged a little,
//! one place at a time: the check must notice each one, or an equal area would prove nothing.

use std::path::Path;
use std::process::Command;

/// Run a check script of `tests/` on `dir`: its output, `Err` when it found a difference.
pub fn run_check(script: &str, dir: &Path) -> Result<String, String> {
    let out = Command::new("python3")
        .arg("-I")
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join(script),
        )
        .arg(dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        Err(format!("{stdout}\n{stderr}"))
    }
}

/// `text` with the X of the `n`-th drawing step (`D01`) after `mark` moved by 50 µm.
fn moved(text: &str, mark: &str, n: usize) -> String {
    let from = text.find(mark).unwrap_or_else(|| panic!("no {mark}"));
    let (at, line) = text[from..]
        .match_indices('\n')
        .map(|(i, _)| (from + i + 1, text[from + i + 1..].lines().next().unwrap()))
        .filter(|(_, l)| l.starts_with('X') && l.contains('Y') && l.ends_with("D01*"))
        .nth(n)
        .unwrap();
    let y = line.find('Y').unwrap();
    let x: i64 = line[1..y].parse().unwrap();
    format!("{}X{}{}", &text[..at], x + 50_000, &text[at + y..])
}

/// Damage the Gerber set in `dir`, which passed `script`, and expect the check to name the damaged file.
pub fn every_damage_is_noticed(script: &str, dir: &Path) {
    let filled = |t: &str| {
        assert!(t.contains("%LPC*%"));
        t.replacen("%LPC*%", "%LPD*%", 1)
    };
    type Damage<'a> = &'a dyn Fn(&str) -> String;
    let damages: [(&str, &str, Damage); 5] = [
        ("holes of a pour filled", "copper_l3.gbr", &filled),
        ("corner of a pour", "copper_l3.gbr", &|t| {
            moved(t, "G36*", 1)
        }),
        ("corner of a pour hole", "copper_l3.gbr", &|t| {
            moved(t, "%LPC*%", 1)
        }),
        ("last cut-out of a plane", "copper_l2.gbr", &|t| {
            moved(t, &t[t.rfind("G36*").unwrap()..], 1)
        }),
        ("stroke of a silk text", "silk_top.gbr", &|t| {
            let last_text = t.rfind("D02*").unwrap();
            moved(t, &t[last_text..], 0)
        }),
    ];
    for (what, name, damage) in damages {
        let path = dir.join(name);
        let good = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, damage(&good)).unwrap();
        let said = run_check(script, dir).expect_err(what);
        assert!(said.contains(&format!("vs {name}")), "{what}: {said}");
        std::fs::write(&path, good).unwrap();
    }
    run_check(script, dir).expect("the undamaged set passes again");
}
