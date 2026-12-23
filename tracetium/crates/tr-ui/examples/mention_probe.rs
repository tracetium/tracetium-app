//! Diagnostic (tester issue #3, local corpus check): opens a project and lists every object mention in the sheets'
//! texts with the name Tracetium shows for it (wire → net name, component → designator) or UNRESOLVED. Prints only the
//! mention's object kind and the resolved name, never the surrounding text.
//! Usage: `cargo run -p tr-ui --example mention_probe -- <project.PrjPcb>`
use tr_model::sch::DocKind;

fn main() {
    let prj = std::path::PathBuf::from(std::env::args().nth(1).expect("project path"));
    let mut p = tr_ui::project::OpenProject::open(&prj).expect("open project");
    let m = p.mention_names();
    let docs: Vec<String> = p
        .project
        .documents
        .iter()
        .filter(|d| d.kind == DocKind::Schematic)
        .map(|d| d.path.clone())
        .collect();
    let (mut n, mut ok) = (0, 0);
    for d in &docs {
        let Some(Ok(ed)) = p.sheets.get(d) else {
            continue;
        };
        for o in &ed.sheet.objects {
            let mut rest = o.text.as_str();
            while let Some(i) = rest.find("@{\"Id\":\"") {
                let after = &rest[i + 8..];
                let id = after.split('"').next().unwrap_or("");
                let kind = after
                    .split("\"ObjectType\":")
                    .nth(1)
                    .and_then(|t| t.chars().next())
                    .unwrap_or('?');
                let obj = id.rsplit('\\').next().unwrap_or(id);
                n += 1;
                match m.get(obj) {
                    Some(name) => {
                        ok += 1;
                        println!("{d}: {:?} ObjectType {kind} -> {name}", o.kind);
                    }
                    None => println!("{d}: {:?} ObjectType {kind} -> UNRESOLVED", o.kind),
                }
                rest = &after[id.len()..];
            }
        }
    }
    println!("mentions: {ok}/{n} resolved");
}
