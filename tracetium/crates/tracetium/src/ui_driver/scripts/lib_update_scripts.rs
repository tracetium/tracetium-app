//! ui-script of Tools › Update From Libraries… (QUEUE Q-492).
use super::*;

pub(super) fn script(name: &str, arg: &str) -> Option<Vec<(String, Step)>> {
    (name == "libupdate").then(|| lib_update(arg))
}

/// Child.SchDoc in front, Tools › Update From Libraries…: R1 of the sample was drawn by hand and differs from RES of
/// Sample.SchLib in its body, its pins and its description. The two pins would come off their wires: said, not ticked.
/// Update takes the body and the description, the pins stay in the list; ticked, they are taken too and nothing is
/// left; opened again there is still no difference. File › Save All (the install tests read R1 from the saved sheet);
/// screenshots libupdate.png (the list) and libupdate2.png (after both updates).
fn lib_update(arg: &str) -> Vec<(String, Step)> {
    let k = |path: &str, s: Step| (c(path), s);
    let shot = |name: &str| {
        let sample = std::path::Path::new(arg).parent();
        let out = sample.and_then(|d| d.parent());
        let file = out.unwrap_or(std::path::Path::new(".")).join(name);
        Step::SaveShot(file.to_string_lossy().to_string())
    };
    let child = c("Child.SchDoc");
    let graphics = "R1 Graphics: 1 object changed";
    let pins = "R1 Pins: 2 pins changed";
    let none = "No differences: 1 part compared.";
    vec![
        k("File", Step::Click(c("File"))),
        k(
            "File › Open Project by Path…",
            Step::Click(c("Open Project by Path…")),
        ),
        k("Open Project › path field", Step::ClickTextInput),
        k("Open Project › type the path", Step::Type(arg.to_string())),
        k("Open Project › Open", Step::Click(c("Open"))),
        k(
            "Projects panel shows Demo.PrjPcb",
            Step::WaitLabel(c("Demo.PrjPcb"), 1),
        ),
        k(
            "Projects › double-click Child.SchDoc",
            Step::DoubleClick(child.clone(), false),
        ),
        k("Child.SchDoc tab open", Step::WaitTab(child)),
        k("settle (view fitted)", Step::Frames(10)),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Update From Libraries…",
            Step::Click(c("Update From Libraries…")),
        ),
        k("the body differs", Step::WaitLabel(c(graphics), 1)),
        k("the pins differ", Step::WaitLabel(c(pins), 1)),
        k(
            "pin 1 would come off its wire",
            Step::WaitLabel(c("⚠ Pin 1 comes off what it is connected to"), 1),
        ),
        k(
            "the pins are not ticked",
            Step::WaitLabel(c("2 of 3 ticked"), 1),
        ),
        k("screenshot libupdate.png", shot("libupdate.png")),
        k("Update", Step::Click(c("Update"))),
        k("the body is taken", Step::WaitGone(c(graphics))),
        k("the pins are still listed", Step::WaitLabel(c(pins), 1)),
        k("tick the pins", Step::Click(c(pins))),
        k("they are ticked", Step::WaitLabel(c("1 of 1 ticked"), 1)),
        k("Update", Step::Click(c("Update"))),
        k("nothing is left", Step::WaitLabel(c(none), 1)),
        k("screenshot libupdate2.png", shot("libupdate2.png")),
        k("Close", Step::Click(c("Close"))),
        k("the window is closed", Step::WaitGone(c(none))),
        k("Tools", Step::Click(c("Tools"))),
        k(
            "Tools › Update From Libraries… again",
            Step::Click(c("Update From Libraries…")),
        ),
        k("still no difference", Step::WaitLabel(c(none), 1)),
        k("Close", Step::Click(c("Close"))),
        k("File", Step::Click(c("File"))),
        k("File › Save All", Step::Click(c("Save All"))),
        k("settle (saved)", Step::Frames(10)),
    ]
}
