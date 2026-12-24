//! Dimension kinds 2 to 10 of `Dimensions6`: from a record to the lines, arcs and texts that RefEDA draws for it.
//!
//! The geometry is computed by `tr-dim`; here the keys of the record are read and the objects it is attached to are
//! looked up. Kind 1 (linear) is generated in [`crate::pcbdoc`], where the editor changes it too. Kind 8 (standard)
//! has its lines and its text as ordinary tracks and texts in the file, so nothing is generated for it.
//!
//! A record holds no radius for the kinds that measure an arc: it comes from the arc `REFERENCE0PRIM` names, as the
//! centre does for kind 9 (its `REFERENCE0POINT` is a point of the circle).

use crate::pcbdoc::length;
use std::collections::HashMap;
use tr_dim::{
    ArrowPosition, Baseline, BaselineLine, Center, Datum, DatumItem, Drawing, Finding, Leader,
    LeaderShape, LinearDiameter, Radial, RadialDiameter, Reference, StoredText, Style, TextBox,
    TextPosition, Unit, ValueFormat, MAX_COORD,
};
use tr_model::sch::Props;
use tr_model::{
    ArcId, Board, Coord, DimArc, DimLine, DimText, Dimension, Font, Layer, ObjKind, ObjectId, Point,
};

/// The step of the directions of a radius or a diameter when the record names none, in degrees (measured).
const DEFAULT_ANGLE_STEP: f64 = 45.0;
/// A stored step of 0 turns every direction to 0 degrees (measured): the same as a step above any angle.
const LEVEL_STEP: f64 = 720.0;

/// Kind number of a standard dimension.
pub(crate) const STANDARD: u8 = 8;

/// Width of a TrueType character in text heights (Consolas, the font of the measured dimensions).
const TRUE_TYPE_CHAR: f64 = 0.4935;
/// Height of the box of a TrueType text in text heights (Consolas).
const TRUE_TYPE_BOX: f64 = 0.559_857;
/// Height of a digit of the stroke font in text heights.
const STROKE_DIGIT: f64 = 0.99968;
/// The box of a stroke text that ends with a degree sign: height, and the width the sign adds, in digits.
const DEGREE_BOX: (f64, f64) = (7.0 / 6.0, 1.0 / 6.0);

/// The dimension of a record of kind 2 to 7, 9 or 10, with what is missing in its picture. `named`: the objects
/// of its references as far as they are known. The error says why nothing can be drawn.
pub(crate) fn dimension_of_record(
    p: &Props,
    kind: u8,
    layer: Layer,
    board: &Board,
    named: &[Option<ObjectId>],
) -> Result<(Dimension, Vec<&'static str>), String> {
    let mut rec = Record::new(p, board);
    rec.measured = crate::pcbdoc_follow::measured_objects(p, board, named);
    // everything is computed from this point, so a record moved as a whole gives exactly the moved picture
    let anchor = rec.point("REFERENCE0POINT")?;
    let rec = Record { anchor, ..rec };
    let style = rec.style(kind);
    let words = rec.words("TEXTFORMAT");
    let measure = |w: &str| rec.text_box(w);
    let measured = &rec.measured;
    let arc = (measured.first().copied().flatten())
        .filter(|id| board.kind_of(*id) == Some(ObjKind::Arc))
        .and_then(|id| board.arcs().get(ArcId(id.0)))
        .filter(|a| (0..=MAX_COORD).contains(&a.radius) && in_range(a.center));
    // without its arc RefEDA shows a radius or a diameter as 0 in the point of the reference
    let radius = arc.map_or(0, |a| a.radius);
    let radial = || -> Result<Radial, String> {
        Ok(Radial {
            center: rec.point("REFERENCE0POINT")?,
            radius,
            knee: rec.point("REFERENCE1POINT")?,
            text_at: rec.point("TEXT")?,
            angle_step: rec.angle_step(),
            stored_text: rec.stored_text(1),
            style: style.clone(),
        })
    };
    let drawn = match kind {
        2 => {
            let points = [
                rec.reference(0, 0.0)?,
                rec.reference(1, 0.0)?,
                rec.reference(2, 0.0)?,
                rec.reference(3, 0.0)?,
            ];
            tr_dim::Angular {
                references: points,
                radius: rec.length("RADIUS"),
                sector: rec.word("SECTOR").parse().unwrap_or(0),
                stored_text: rec.stored_text(1),
                style,
            }
            .draw(&measure)
        }
        3 => radial()?.draw(&measure),
        4 => Leader {
            points: rec
                .numbers()
                .map_while(|k| rec.point(&format!("REFERENCE{k}POINT")).ok())
                .collect(),
            attached: rec.attached(0),
            words,
            stored_text: rec.stored_text(1),
            shape: match rec.word("SHAPE") {
                "ROUND" => Some(LeaderShape::Circle),
                "RECTANGLE" => Some(LeaderShape::Square),
                _ => None,
            },
            shape_size: rec.length("HEIGHT"),
            dot: (rec.word("DOT") == "TRUE").then(|| rec.length("DOTSIZE")),
            style,
        }
        .draw(&measure),
        5 => Datum {
            items: rec
                .references()
                .into_iter()
                .enumerate()
                .map(|(k, reference)| DatumItem {
                    reference,
                    stored_text: rec.stored_text(k + 1),
                })
                .collect(),
            row: rec.point("TEXT")?,
            angle: rec.number("ANGLE"),
            style,
        }
        .draw(&measure),
        6 => {
            let references = rec.references();
            let lines = (1..references.len())
                .map(|k| {
                    Ok(BaselineLine {
                        at: rec.pair(
                            &format!("TEXTLOCATIONSX{}", k - 1),
                            &format!("TEXTLOCATIONSY{}", k - 1),
                        )?,
                        stored_text: rec.stored_text(k),
                    })
                })
                .collect::<Result<_, String>>()?;
            Baseline {
                references,
                lines,
                angle: rec.number("ANGLE"),
                style,
            }
            .draw(&measure)
        }
        7 => Center {
            center: rec.point("REFERENCE0POINT")?,
            size: rec.length("HEIGHT"),
            angle: rec.number("ANGLE"),
            line_width: rec.length("LINEWIDTH"),
        }
        .draw(),
        9 => {
            let center = match arc {
                Some(a) => rec.relative(a.center),
                None => rec.point("REFERENCE0POINT")?,
            };
            LinearDiameter {
                center,
                radius,
                // the pick gap stays without the arc too
                edge: Some(arc.map_or(0, |a| a.width / 2)),
                at: rec.point("TEXT")?,
                angle: rec.number("ANGLE"),
                stored_text: rec.stored_text(1),
                style,
            }
            .draw(&measure)
        }
        10 => RadialDiameter(radial()?).draw(&measure),
        _ => return Err("unknown dimension kind".into()),
    }
    .map_err(|e| e.to_string())?;
    let mut missing: Vec<_> = drawn.findings.iter().filter_map(|f| missing(*f)).collect();
    if matches!(kind, 3 | 9 | 10) && arc.is_none() && rec.word("REFERENCE0OBJECTSTRING") == "Arc" {
        missing.push("the arc it measures is not in the file, it shows 0");
    }
    if kind == 4 && !matches!(rec.word("SHAPE"), "" | "NONE" | "ROUND" | "RECTANGLE") {
        missing.push("the shape around the text is unknown and not drawn");
    }
    let mut dimension = rec.dimension(layer, kind, &drawn);
    dimension.measured = rec.measured;
    Ok((dimension, missing))
}

/// What the picture lacks for a finding; `None` when everything is drawn and only the exact place is unsure.
fn missing(f: Finding) -> Option<&'static str> {
    Some(match f {
        Finding::ManualTextMissing => "the record has no place for its text, the text is left out",
        Finding::DatumPointOnRow => {
            "a measured point lies on the text row, its line and text are left out"
        }
        _ => return None,
    })
}

fn in_range(p: Point) -> bool {
    let ok = |c: Coord| (-MAX_COORD..=MAX_COORD).contains(&c);
    ok(p.x) && ok(p.y)
}

/// The keys of a record, positions given from `anchor`.
struct Record<'a> {
    /// Upper-case key → value; the first of a repeated key counts.
    keys: HashMap<String, &'a str>,
    board: &'a Board,
    /// The object of every reference.
    measured: Vec<Option<ObjectId>>,
    anchor: Point,
}

impl<'a> Record<'a> {
    fn new(p: &'a Props, board: &'a Board) -> Self {
        let mut keys = HashMap::with_capacity(p.0.len());
        for (k, v) in &p.0 {
            keys.entry(k.to_ascii_uppercase()).or_insert(v.as_str());
        }
        Self {
            keys,
            board,
            measured: Vec::new(),
            anchor: Point::ORIGIN,
        }
    }

    fn word(&self, key: &str) -> &'a str {
        self.keys.get(key).map_or("", |v| v.trim())
    }

    fn length(&self, key: &str) -> Coord {
        length(self.word(key))
    }

    fn number(&self, key: &str) -> f64 {
        self.word(key).parse().unwrap_or(0.0)
    }

    fn angle_step(&self) -> f64 {
        match self.keys.contains_key("ANGLESTEP") {
            false => DEFAULT_ANGLE_STEP,
            true => Some(self.number("ANGLESTEP"))
                .filter(|s| *s != 0.0)
                .unwrap_or(LEVEL_STEP),
        }
    }

    /// The position in the keys `x` and `y`, from the anchor.
    fn pair(&self, x: &str, y: &str) -> Result<Point, String> {
        if !(self.keys.contains_key(x) && self.keys.contains_key(y)) {
            return Err(format!("the record has no {x} or {y}"));
        }
        let p = Point::new(self.length(x), self.length(y));
        if !in_range(p) {
            return Err(format!("{x} or {y} is out of range"));
        }
        Ok(self.relative(p))
    }

    /// The position in the keys `<name>X` and `<name>Y`, from the anchor.
    fn point(&self, name: &str) -> Result<Point, String> {
        self.pair(&format!("{name}X"), &format!("{name}Y"))
    }

    fn relative(&self, p: Point) -> Point {
        Point::new(p.x - self.anchor.x, p.y - self.anchor.y)
    }

    /// Reference `k` belongs to an object.
    fn attached(&self, k: usize) -> bool {
        !matches!(
            self.word(&format!("REFERENCE{k}OBJECTSTRING")),
            "" | "NoObject"
        )
    }

    /// Reference `k`; `normal` is the direction of its extension line in degrees.
    fn reference(&self, k: usize, normal: f64) -> Result<Reference, String> {
        let point = self.point(&format!("REFERENCE{k}POINT"))?;
        let object = self.measured.get(k).copied().flatten();
        let edge = object.and_then(|id| crate::pcbdoc::reference_edge(id, normal, self.board));
        Ok(Reference {
            point,
            edge: edge.map(|e| (e as Coord).clamp(0, MAX_COORD)),
        })
    }

    /// The numbers of the references; without a count every one that has a point.
    fn numbers(&self) -> std::ops::Range<usize> {
        0..self.word("REFERENCES_COUNT").parse().unwrap_or(usize::MAX)
    }

    /// Every reference in order, their extension lines square to `ANGLE`.
    fn references(&self) -> Vec<Reference> {
        let normal = self.number("ANGLE") + 90.0;
        self.numbers()
            .map_while(|k| self.reference(k, normal).ok())
            .collect()
    }

    /// Text place `n` of the record, counted from 1.
    fn stored_text(&self, n: usize) -> Option<StoredText> {
        let angle = self.number(&format!("TEXT{n}ANGLE"));
        Some(StoredText {
            corner: self.point(&format!("TEXT{n}")).ok()?,
            angle: if angle.is_finite() { angle } else { 0.0 },
        })
    }

    /// The words of a text key. RefEDA repeats them as character codes, which keep what the code page of the file
    /// cannot hold: `<key>UNIV`, or `UNICODE__<key>`.
    fn words(&self, key: &str) -> String {
        let codes = |k: String| {
            let list = self.word(&k);
            list.split(',')
                .map(|c| c.trim().parse().ok().and_then(char::from_u32))
                .collect::<Option<String>>()
        };
        codes(format!("{key}UNIV"))
            .or_else(|| codes(format!("UNICODE__{key}")))
            .unwrap_or_else(|| self.keys.get(key).copied().unwrap_or("").to_string())
    }

    fn true_type(&self) -> bool {
        self.word("USETTFONTS").eq_ignore_ascii_case("TRUE")
    }

    fn style(&self, kind: u8) -> Style {
        let mut format = ValueFormat {
            prefix: self.words("TEXTPREFIX"),
            suffix: self.words("TEXTSUFFIX"),
            unit: match self.word("TEXTDIMENSIONUNIT") {
                "Mils" => Unit::Mils,
                "Inches" => Unit::Inches,
                "Centimeters" => Unit::Centimeters,
                "Meters" => Unit::Meters,
                _ => Unit::Millimeters,
            },
            precision: self.word("TEXTPRECISION").parse().unwrap_or(2),
        };
        // RefEDA adds this prefix to a radius whose record names none
        let named = ["TEXTPREFIX", "TEXTPREFIXUNIV", "UNICODE__TEXTPREFIX"];
        if kind == 3 && !named.iter().any(|k| self.keys.contains_key(*k)) {
            format.prefix = "R ".into();
        }
        // the sign of a diameter cannot be left out: RefEDA puts it back for an empty prefix too
        if matches!(kind, 9 | 10) && format.prefix.is_empty() {
            format.prefix = "ø ".into();
        }
        // an angle is written by a pattern with whole degrees, whatever TEXTPRECISION says
        if kind == 2 {
            if let Some((before, after)) = self.words("TEXTFORMAT").split_once("%d") {
                format.prefix.push_str(before);
                format.suffix.insert_str(0, after);
                format.precision = 0;
            }
        }
        Style {
            text_position: TextPosition::from_word(self.word("TEXTPOSITION")).unwrap_or_default(),
            text_height: self.length("TEXTHEIGHT"),
            text_gap: self.length("TEXTGAP"),
            text_stroke: if self.true_type() {
                0
            } else {
                self.length("TEXTLINEWIDTH")
            },
            arrow_position: if self.word("ARROWPOSITION") == "Outside" {
                ArrowPosition::Outside
            } else {
                ArrowPosition::Inside
            },
            arrow_size: self.length("ARROWSIZE"),
            arrow_length: self.length("ARROWLENGTH"),
            arrow_line_width: self.length("ARROWLINEWIDTH"),
            extension_offset: self.length("EXTENSIONOFFSET"),
            extension_line_width: self.length("EXTENSIONLINEWIDTH"),
            extension_pick_gap: self.length("EXTENSIONPICKGAP"),
            format,
        }
    }

    /// The measured box of a stroke text; `None` for a font or a character that was not measured.
    fn known_box(&self, words: &str) -> Option<TextBox> {
        if self.true_type() {
            return None;
        }
        let height = self.length("TEXTHEIGHT");
        // the diameter sign is as wide and high as a digit, and never the last character
        let digits = words.replace('ø', "0");
        let Some(number) = digits.strip_suffix('°') else {
            return tr_dim::stroke_box(&digits, height).filter(|_| !words.ends_with('ø'));
        };
        // a digit before the sign takes its full step: measure it as if another digit followed
        let step = tr_dim::stroke_box("0", height)?.width;
        let all = tr_dim::stroke_box(&format!("{number}0"), height)?;
        let (h, w) = DEGREE_BOX;
        Some(TextBox {
            width: all.width - step + (step as f64 * w).round() as Coord,
            height: (all.height as f64 * h).round() as Coord,
        })
    }

    fn text_box(&self, words: &str) -> TextBox {
        self.known_box(words).unwrap_or_else(|| {
            let (w, h) = if self.true_type() {
                (TRUE_TYPE_CHAR, TRUE_TYPE_BOX)
            } else {
                (STROKE_DIGIT, STROKE_DIGIT)
            };
            let height = self.length("TEXTHEIGHT") as f64;
            TextBox {
                width: (w * words.chars().count() as f64 * height).round() as Coord,
                height: (h * height).round() as Coord,
            }
        })
    }

    /// The place of text `n`. For words without a measured box the record's own place is better than one computed from
    /// an estimated width: RefEDA stores what it drew. A TrueType text keeps only its place along the text, across it
    /// the stored value is for another box height.
    fn text_place(&self, t: &tr_dim::Text, n: usize) -> StoredText {
        let computed = StoredText {
            corner: t.corner,
            angle: t.angle,
        };
        let Some(stored) = self.stored_text(n).filter(|_| {
            self.known_box(&t.words).is_none()
                && TextPosition::from_word(self.word("TEXTPOSITION")) != Some(TextPosition::Manual)
        }) else {
            return computed;
        };
        if !self.true_type() {
            return stored;
        }
        let (s, c) = t.angle.to_radians().sin_cos();
        let (dx, dy) = (
            (stored.corner.x - t.corner.x) as f64,
            (stored.corner.y - t.corner.y) as f64,
        );
        let along = dx * c + dy * s;
        StoredText {
            corner: Point::new(
                t.corner.x + (along * c).round() as Coord,
                t.corner.y + (along * s).round() as Coord,
            ),
            angle: t.angle,
        }
    }

    /// The drawing as an object of the board, back at its place.
    fn dimension(&self, layer: Layer, kind: u8, d: &Drawing) -> Dimension {
        let font = if self.true_type() {
            Font::TrueType {
                name: self.words("FONTNAME"),
                bold: self.word("BOLD").eq_ignore_ascii_case("TRUE"),
                italic: self.word("ITALIC").eq_ignore_ascii_case("TRUE"),
            }
        } else {
            Font::Stroke
        };
        // a left-out text would shift the numbers: then the computed places stay
        let all = !d.findings.iter().any(|f| {
            matches!(
                f,
                Finding::DatumPointOnRow | Finding::ManualTextMissing | Finding::ManualText
            )
        });
        let mut texts = d.texts.iter().enumerate().map(|(k, t)| {
            // no record has this number
            let place = self.text_place(t, if all { k + 1 } else { usize::MAX });
            DimText {
                text: t.words.clone(),
                position: place.corner,
                height: t.height,
                stroke_width: self.length("TEXTLINEWIDTH"),
                rotation: place.angle,
                font: font.clone(),
            }
        });
        let mut out = Dimension {
            measured: Vec::new(),
            layer,
            kind,
            text: texts.next(),
            more_texts: texts.collect(),
            lines: d
                .strokes()
                .map(|l| DimLine {
                    start: l.start,
                    end: l.end,
                    width: l.width,
                })
                .collect(),
            arcs: d
                .arcs
                .iter()
                .map(|a| DimArc {
                    center: a.center,
                    radius: a.radius,
                    start_angle: a.start,
                    sweep: a.sweep,
                    width: a.width,
                })
                .collect(),
        };
        out.shift(self.anchor);
        out
    }
}
