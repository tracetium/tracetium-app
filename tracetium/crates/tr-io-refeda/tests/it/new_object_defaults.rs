//! New sheet objects carry the reference tool's factory defaults (read-only oracle probe A20261109T0822,
//! (oracle lane evidence, local only).
use tr_io_refeda::schdoc::new;
use tr_model::units::{mil, Point};

fn p(x: i64, y: i64) -> Point {
    Point::new(mil(x as f64), mil(y as f64))
}

#[test]
fn text_frame_factory_defaults() {
    let o = new::text_frame(p(100, 100), p(600, 600), new::DEFAULT_TEXT_FRAME_TEXT);
    let g = |k| o.props.get(k);
    assert_eq!(g("WordWrap"), Some("T"));
    assert_eq!(g("ClipToRect"), Some("T"));
    assert_eq!(g("ShowBorder"), None);
    assert_eq!(g("IsSolid"), Some("T"));
    // colours 0 = keys omitted, as in every RefEDA file (Q-276, Q-213 G3)
    assert_eq!(g("Color"), None);
    assert_eq!(g("AreaColor"), Some("16777215"));
    assert_eq!(g("TextColor"), None);
    assert_eq!(g("FontID"), Some("1"));
    assert_eq!(g("LineWidth"), None, "LineWidth 0 = key omitted");
    assert_eq!(g("TextMargin_Frac"), Some("5"));
    // factory default = left (A20261109T0822 Alignment=1; enum absent / 0 = centre, 1 = left, 2 = right – A20261109T1123)
    assert_eq!(g("Alignment"), Some("1"));
    assert_eq!(o.text, "Type @ to refer to a designator");
}

#[test]
fn drawing_tool_factory_defaults() {
    let r = new::rect(p(0, 0), p(10, 10));
    assert_eq!(
        (
            r.props.get("Color"),
            r.props.get("AreaColor"),
            r.props.get("IsSolid"),
            r.props.get("LineWidth")
        ),
        (Some("128"), Some("11599871"), Some("T"), None)
    );
    let y = new::polygon(&[p(0, 0), p(10, 0), p(5, 10)]);
    assert_eq!(
        (
            y.props.get("Color"),
            y.props.get("AreaColor"),
            y.props.get("IsSolid"),
            y.props.get("LineWidth")
        ),
        (Some("16711680"), Some("12632256"), Some("T"), Some("3"))
    );
    let e = new::ellipse(p(0, 0), mil(100.0), mil(50.0));
    assert_eq!(
        (
            e.props.get("Color"),
            e.props.get("AreaColor"),
            e.props.get("IsSolid"),
            e.props.get("LineWidth")
        ),
        (Some("16711680"), Some("12632256"), Some("T"), None)
    );
    let l = new::polyline(&[p(0, 0), p(10, 0)]);
    assert_eq!(
        (l.props.get("Color"), l.props.get("LineWidth")),
        (None, Some("1"))
    );
    let a = new::arc(p(0, 0), mil(100.0), 0.0, 90.0);
    assert_eq!(
        (a.props.get("Color"), a.props.get("LineWidth")),
        (Some("16711680"), Some("1"))
    );
}

/// Q-276 (Q-213 G3): zero values RefEDA files never store – port IOType 0, parameter set Orientation 0 – are left out.
#[test]
fn zero_keys_left_out_like_refeda_files() {
    let port = new::port(p(100, 100), "P1");
    assert_eq!(port.props.get("IOType"), None);
    assert_eq!(port.props.get("Alignment"), Some("1"));
    let set = new::parameter_set(p(100, 100), "Directive", &[("ClassName", "PWR")]);
    assert_eq!(set[0].props.get("Orientation"), None);
    assert_eq!(set[0].props.get("Name"), Some("Directive"));
}
