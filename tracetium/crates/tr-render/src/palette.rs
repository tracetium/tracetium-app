//! Brand slice 2b (BRAND.md §2, `assets/brand/tokens.json`): canvas colours.
//! Owner 2026-11-07 (Nightly 5c88e54 made the schematic dark): the app chrome uses the brand theme, the DOCUMENT is
//! drawn in its own colours – the schematic sheet, border and every object take the colours stored in the SchDoc
//! (View › Theme › Document Colours, on by default; off = the brand role palette on a dark sheet). Only the area
//! around the paper uses the brand canvas grey. The board takes its layer colours from the file when the file has
//! them (the corpus boards store none) and the brand palette otherwise; outputs always use the reference defaults.

use egui::Color32;
use std::sync::atomic::{AtomicBool, Ordering};

static DOCUMENT: AtomicBool = AtomicBool::new(true);

thread_local! {
    static FORCE_DOCUMENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True when the schematic canvas uses the brand role palette (View › Theme › Document Colours off; default: the
/// document's own colours).
pub fn brand() -> bool {
    !DOCUMENT.load(Ordering::Relaxed) && !FORCE_DOCUMENT.with(|f| f.get())
}

/// True when the board canvas uses the brand layer palette: on screen always (board files carry no layer colours
/// today – the brand palette is the fallback), never in outputs (reference defaults).
pub fn board_brand() -> bool {
    !in_output()
}

/// True while an output (Smart PDF) is drawn on this thread – screen-only content (image textures) is left out.
pub fn in_output() -> bool {
    FORCE_DOCUMENT.with(|f| f.get())
}

/// Run `f` with the file's own colours on this thread (outputs such as Smart PDF never take the screen palette).
pub fn with_document_colours<R>(f: impl FnOnce() -> R) -> R {
    let old = FORCE_DOCUMENT.with(|c| c.replace(true));
    let _back = AtEnd(|| FORCE_DOCUMENT.with(|c| c.set(old)));
    f()
}

/// Runs its closure when it goes out of scope, also after a panic: what a thread sets for one picture must not stay
/// when a caught panic ends it.
pub(crate) struct AtEnd<F: FnMut()>(pub F);

impl<F: FnMut()> Drop for AtEnd<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// View › Theme › Document Colours: `false` = brand palette, `true` = the file's own colours (default).
pub fn set_document_colours(on: bool) {
    DOCUMENT.store(on, Ordering::Relaxed);
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

// schematic canvas (tokens.json `schematic`)
pub const SCH_BG: Color32 = hex(0x202226);
pub const SCH_SHEET: Color32 = hex(0x1b1c1f);
pub const SCH_GRID: Color32 = hex(0x33363c);
pub const SCH_FRAME: Color32 = hex(0x5a5e66);
pub const SCH_BODY: Color32 = hex(0xc8ccd2);
pub const SCH_FILL: Color32 = hex(0x222429);
pub const SCH_PIN: Color32 = hex(0x9ea3ab);
pub const SCH_TXT: Color32 = hex(0xd7dade);
pub const SCH_WIRE: Color32 = hex(0x73ce95);
pub const SCH_NET: Color32 = hex(0xc7aff5);
pub const SCH_PWR: Color32 = hex(0xf69370);
/// accent (selection / focus) – same as the chrome accent
pub const ACCENT: Color32 = hex(0x3cc7ce);

// board canvas (tokens.json `pcb_layers`; background = the identity page's darkest tile)
pub const PCB_BG: Color32 = hex(0x111214);
/// Behind the 3D views: a mid grey, so black parts and cables stand out from it as well as white ones.
pub const VIEW3D_BG: Color32 = hex(0x3a3e45);
pub const PCB_TOP: Color32 = hex(0xf05653);
pub const PCB_IN1: Color32 = hex(0x53be70);
pub const PCB_IN2: Color32 = hex(0xa682e1);
pub const PCB_BOTTOM: Color32 = hex(0x4697e4);
pub const PCB_TOP_OVERLAY: Color32 = hex(0xf1eabc);
pub const PCB_BOTTOM_OVERLAY: Color32 = hex(0xf0ad7f);
pub const PCB_SOLDER: Color32 = hex(0x9e6199);
pub const PCB_MECH: Color32 = MECH_REPEAT[0];
/// Mechanical 16 and 32 on screen. Their measured colour is black, which nobody sees on the dark canvas.
pub const PCB_MECH_BLACK: Color32 = hex(0x5a5e66);
pub const PCB_KEEPOUT: Color32 = hex(0xbbc855);
pub const PCB_MULTI: Color32 = hex(0xe1b75c);
pub const PCB_PASTE: Color32 = hex(0x8f949c);
pub const PCB_OUTLINE: Color32 = hex(0xeceef0);
/// Connection lines (what is left to route) – a light neutral that reads on every layer colour.
pub const PCB_CONNECTION: Color32 = hex(0xb9bec6);
/// The marker of the relative origin of a board.
pub const PCB_ORIGIN_MARKER: Color32 = hex(0xffffff);
/// Laid thinly over the copper of the net under the pointer (Q-495, [`crate::board_hover::paint_tint`]).
pub const PCB_HOVER_NET: Color32 = hex(0xffffff);

/// Measured default colours of the mechanical layers 1 to 4 (Q-279); the following layers repeat them in fours.
pub const MECH_REPEAT: [Color32; 4] = [hex(0xff00ff), hex(0x800080), hex(0x008000), hex(0x808000)];

/// Default colour of mechanical layer `n` (1-based): the measured repeat of four, `black` for 16 and 32. Measured up to
/// layer 32; above it the repeat simply goes on.
pub fn mechanical(n: u16, black: Color32) -> Color32 {
    match n {
        16 | 32 => black,
        n => MECH_REPEAT[usize::from(n.saturating_sub(1) % 4)],
    }
}

// two versions of a document (Project > Compare Versions): each kind has a colour for a dark and for a light ground; a
// sign and a line style tell them apart as well.
/// An object only the old version has, on a dark ground.
pub const DIFF_REMOVED: Color32 = hex(0xff7a5c);
/// An object only the new version has, on a dark ground.
pub const DIFF_ADDED: Color32 = hex(0x4fe0a0);
/// An object that differs, on a dark ground.
pub const DIFF_CHANGED: Color32 = hex(0xffd04a);
/// An object only the old version has, on paper.
pub const DIFF_REMOVED_PAPER: Color32 = hex(0xc0301c);
/// An object only the new version has, on paper.
pub const DIFF_ADDED_PAPER: Color32 = hex(0x0b7545);
/// An object that differs, on paper.
pub const DIFF_CHANGED_PAPER: Color32 = hex(0x8a5200);

// power map (Tools > Power Analysis, docs/pdn-ui.md M4): one ordered scale from dark to light. The order is carried by
// lightness, so it also reads with a colour vision deficiency and in greyscale.
/// The colours at the five labelled steps of the power map's scale, low value first; between them they are blended.
pub const PDN_SCALE: [Color32; 5] = [
    hex(0x3d2c8d),
    hex(0x8a3a9c),
    hex(0xd2557a),
    hex(0xf5935a),
    hex(0xfde58a),
];
/// Hatch on light map colours, casing of arrows and marks, ground of the scale and of the via labels.
pub const PDN_INK_DARK: Color32 = hex(0x111214);
/// Hatch on dark map colours, core of arrows and marks, text of the scale and of the via labels.
pub const PDN_INK_LIGHT: Color32 = hex(0xf4f5f7);
/// Laid over a power map whose result no longer fits the board.
pub const PDN_VEIL: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 140);

#[cfg(test)]
mod tests {
    use super::*;

    /// Linear sRGB of a colour.
    fn linear(c: Color32) -> [f64; 3] {
        [c.r(), c.g(), c.b()].map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    }

    /// CIE L* of a linear sRGB colour.
    fn lightness(c: [f64; 3]) -> f64 {
        let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        116.0 * y.cbrt() - 16.0
    }

    #[test]
    fn power_scale_gets_lighter_from_step_to_step_for_every_kind_of_colour_vision() {
        // full dichromacy, Machado, Oliveira, Fernandes 2009 (IEEE TVCG 15-6), severity 1.0
        let kinds: [(&str, [[f64; 3]; 3]); 4] = [
            (
                "normal",
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            ),
            (
                "protan",
                [
                    [0.152286, 1.052583, -0.204868],
                    [0.114503, 0.786281, 0.099216],
                    [-0.003882, -0.048116, 1.051998],
                ],
            ),
            (
                "deutan",
                [
                    [0.367322, 0.860646, -0.227968],
                    [0.280085, 0.672501, 0.047413],
                    [-0.011820, 0.042940, 0.968881],
                ],
            ),
            (
                "tritan",
                [
                    [1.255528, -0.076749, -0.178779],
                    [-0.078411, 0.930809, 0.147602],
                    [0.004733, 0.691367, 0.303900],
                ],
            ),
        ];
        for (name, m) in kinds {
            let l = PDN_SCALE.map(|c| {
                let c = linear(c);
                lightness(m.map(|r| (r[0] * c[0] + r[1] * c[1] + r[2] * c[2]).clamp(0.0, 1.0)))
            });
            for w in l.windows(2) {
                assert!(w[1] - w[0] > 8.0, "{name}: {l:?}");
            }
        }
    }

    #[test]
    fn outputs_force_the_document_colours() {
        assert!(!brand(), "documents in their own colours by default");
        assert!(!with_document_colours(brand));
        assert!(board_brand());
        assert!(!with_document_colours(board_brand));
    }

    #[test]
    fn palette_matches_tokens_json() {
        let tokens = include_str!("../../../assets/brand/tokens.json");
        let get = |key: &str| -> Color32 {
            let s = &tokens[tokens.find(&format!("\"{key}\"")).unwrap() + key.len() + 2..];
            let s = &s[s.find('#').unwrap() + 1..];
            hex(u32::from_str_radix(&s[..6], 16).unwrap())
        };
        for (k, c) in [
            ("sch-bg", SCH_BG),
            ("sch-sheet", SCH_SHEET),
            ("sch-grid", SCH_GRID),
            ("sch-frame", SCH_FRAME),
            ("sch-body", SCH_BODY),
            ("sch-fill", SCH_FILL),
            ("sch-pin", SCH_PIN),
            ("sch-txt", SCH_TXT),
            ("sch-wire", SCH_WIRE),
            ("sch-net", SCH_NET),
            ("sch-pwr", SCH_PWR),
            ("Top", PCB_TOP),
            ("In1 (GND)", PCB_IN1),
            ("In2 (PWR)", PCB_IN2),
            ("Bottom", PCB_BOTTOM),
            ("Top Overlay", PCB_TOP_OVERLAY),
            ("Bottom Overlay", PCB_BOTTOM_OVERLAY),
            ("Top Solder", PCB_SOLDER),
            ("Mechanical 1", PCB_MECH),
            ("Mechanical 2", MECH_REPEAT[1]),
            ("Mechanical 3", MECH_REPEAT[2]),
            ("Mechanical 4", MECH_REPEAT[3]),
            ("Mechanical 16", PCB_MECH_BLACK),
            ("Keep-Out", PCB_KEEPOUT),
            ("Multi-Layer", PCB_MULTI),
            ("Top Paste", PCB_PASTE),
        ] {
            assert_eq!(get(k), c, "{k}");
        }
    }
}
