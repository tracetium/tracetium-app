//! Brand slice 2 (BRAND.md §2 / §3, colours = `assets/brand/tokens.json`): the owner's UI theme.
//!
//! Dark (Workspace v2, default) and light chrome, ONE accent (signal cyan) for selection / focus / primary, status
//! colours, IBM Plex Sans / Mono in the sizes of §3. Canvases are not touched here (they stay dark in both themes).
//! Installed once per egui context by [`install`]; View › Theme switches with [`set`].

use egui::{Color32, FontFamily, FontId, Stroke, TextStyle};

/// The chrome palette of one theme (BRAND.md §2 tokens).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// chrome: menu bar, title area, status bar
    pub bg0: Color32,
    /// panels
    pub bg1: Color32,
    /// raised: inputs, cards, buttons
    pub bg2: Color32,
    /// hover
    pub bg3: Color32,
    /// divider
    pub ln: Color32,
    /// border
    pub ln2: Color32,
    pub tx: Color32,
    pub tx2: Color32,
    pub tx3: Color32,
    /// accent: selection, focus ring, primary button, active tab marker
    pub ac: Color32,
    /// text on the accent
    pub ac_tx: Color32,
    pub err: Color32,
    pub wrn: Color32,
    pub inf: Color32,
    pub ok: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Workspace v2 dark (default).
pub const DARK: Palette = Palette {
    bg0: hex(0x1d1f22),
    bg1: hex(0x232529),
    bg2: hex(0x2a2c31),
    bg3: hex(0x34373c),
    ln: hex(0x33363b),
    ln2: hex(0x44474e),
    tx: hex(0xeceef0),
    tx2: hex(0xb4b8be),
    tx3: hex(0x8f939b),
    ac: hex(0x3cc7ce),
    ac_tx: hex(0x0a1416),
    err: hex(0xf66d67),
    wrn: hex(0xf3b94c),
    inf: hex(0x73b1e6),
    ok: hex(0x65c98c),
};

/// Light chrome (tokens.json `light`; the divider has no own light token – the border is used).
pub const LIGHT: Palette = Palette {
    bg0: hex(0xe8e9eb),
    bg1: hex(0xf3f3f4),
    bg2: hex(0xfbfbfb),
    bg3: hex(0xe4e5e8),
    ln: hex(0xc6c8cc),
    ln2: hex(0xc6c8cc),
    tx: hex(0x16181b),
    tx2: hex(0x474b52),
    tx3: hex(0x686c74),
    ac: hex(0x00798c),
    ac_tx: hex(0xffffff),
    err: hex(0xc92f33),
    wrn: hex(0xb86b00),
    inf: hex(0x1f6cb0),
    ok: hex(0x14874e),
};

impl Palette {
    /// accent soft = accent at 15 % alpha (selection fill)
    pub fn ac_soft(&self) -> Color32 {
        Color32::from_rgba_unmultiplied(self.ac.r(), self.ac.g(), self.ac.b(), 38)
    }

    /// Higher-contrast text token (`tx` vs `ac_tx`) on `fill`.
    pub fn readable_fg(&self, fill: Color32) -> Color32 {
        if contrast_ratio(self.tx, fill) >= contrast_ratio(self.ac_tx, fill) {
            self.tx
        } else {
            self.ac_tx
        }
    }
}

/// WCAG 2.x relative luminance contrast ratio between two sRGB colours.
pub fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    fn lum(c: Color32) -> f64 {
        let f = |v: u8| {
            let x = v as f64 / 255.0;
            if x <= 0.03928 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The palette of the context's current theme.
pub fn palette(ctx: &egui::Context) -> Palette {
    match ctx.theme() {
        egui::Theme::Dark => DARK,
        egui::Theme::Light => LIGHT,
    }
}

/// Font family of the semibold texts (dialog / panel titles, section labels).
pub fn semibold() -> FontFamily {
    FontFamily::Name("plex-semibold".into())
}

/// IBM Plex (SIL OFL 1.1, `assets/fonts/OFL.txt`) in front of egui's own fonts (those stay as fallback for symbols).
pub fn fonts() -> egui::FontDefinitions {
    let mut f = egui::FontDefinitions::default();
    for (name, bytes) in [
        (
            "plex-sans",
            &include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf")[..],
        ),
        (
            "plex-sans-semibold",
            &include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf")[..],
        ),
        (
            "plex-mono",
            &include_bytes!("../../../assets/fonts/IBMPlexMono-Regular.ttf")[..],
        ),
    ] {
        f.font_data.insert(
            name.into(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
    }
    let fallback_prop = f
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let fallback_mono = f
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let with = |first: &str, rest: &[String]| {
        std::iter::once(first.to_string())
            .chain(rest.iter().cloned())
            .collect::<Vec<_>>()
    };
    f.families
        .insert(FontFamily::Proportional, with("plex-sans", &fallback_prop));
    f.families
        .insert(FontFamily::Monospace, with("plex-mono", &fallback_mono));
    f.families.insert(
        semibold(),
        with("plex-sans-semibold", &with("plex-sans", &fallback_prop)),
    );
    f
}

/// egui visuals for one palette.
pub fn visuals(p: &Palette, dark: bool) -> egui::Visuals {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.bg1;
    v.window_fill = p.bg1;
    v.window_stroke = Stroke::new(1.0, p.ln2);
    v.faint_bg_color = p.bg2;
    v.extreme_bg_color = p.bg2;
    v.code_bg_color = p.bg2;
    v.text_edit_bg_color = Some(p.bg2);
    v.hyperlink_color = p.ac;
    v.warn_fg_color = p.wrn;
    v.error_fg_color = p.err;
    v.selection.bg_fill = p.ac_soft();
    v.selection.stroke = Stroke::new(1.0, p.ac);
    v.text_cursor.stroke = Stroke::new(2.0, p.ac);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.bg1;
    w.noninteractive.weak_bg_fill = p.bg1;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.ln);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.tx);
    w.inactive.bg_fill = p.bg2;
    w.inactive.weak_bg_fill = p.bg2;
    w.inactive.bg_stroke = Stroke::new(1.0, p.ln2);
    w.inactive.fg_stroke = Stroke::new(1.0, p.tx);
    w.hovered.bg_fill = p.bg3;
    w.hovered.weak_bg_fill = p.bg3;
    w.hovered.bg_stroke = Stroke::new(1.0, p.ln2);
    w.hovered.fg_stroke = Stroke::new(1.0, p.tx);
    // pressed / focused: the accent ring
    w.active.bg_fill = p.bg3;
    w.active.weak_bg_fill = p.bg3;
    w.active.bg_stroke = Stroke::new(2.0, p.ac);
    w.active.fg_stroke = Stroke::new(1.0, p.tx);
    w.open.bg_fill = p.bg2;
    w.open.weak_bg_fill = p.bg3;
    w.open.bg_stroke = Stroke::new(1.0, p.ln2);
    w.open.fg_stroke = Stroke::new(1.0, p.tx);
    v
}

/// Text sizes of BRAND.md §3 (logical px): UI body 12, panel titles 13 semibold, section labels 10.5, mono 11.5.
pub fn text_styles(style: &mut egui::Style) {
    use TextStyle::*;
    style.text_styles = [
        (Small, FontId::new(10.5, FontFamily::Proportional)),
        (Body, FontId::new(12.0, FontFamily::Proportional)),
        (Button, FontId::new(12.0, FontFamily::Proportional)),
        (Heading, FontId::new(13.0, semibold())),
        (Monospace, FontId::new(11.5, FontFamily::Monospace)),
    ]
    .into();
}

const INSTALLED: &str = "tr_theme_installed";

const STYLED: &str = "tr_theme_text_styles";

/// Install fonts, sizes and both themes once per context (dark is the default). Call every frame: new fonts are
/// bound only from the NEXT frame on, so the text styles that name the semibold family follow one frame later
/// (a style naming an unbound family panics in the text layout).
pub fn install(ctx: &egui::Context) {
    let id = egui::Id::new(INSTALLED);
    if !ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        ctx.data_mut(|d| d.insert_temp(id, true));
        ctx.set_fonts(fonts());
        ctx.set_visuals_of(egui::Theme::Dark, visuals(&DARK, true));
        ctx.set_visuals_of(egui::Theme::Light, visuals(&LIGHT, false));
        if !ctx.data(|d| d.get_temp::<bool>(egui::Id::new(CHOSEN)).unwrap_or(false)) {
            ctx.set_theme(egui::ThemePreference::Dark);
        }
        return;
    }
    // sheet text in the document's own font (QUEUE Q-055): faces the painter asked for last frame
    tr_render::sheet_fonts::install_pending(ctx);
    let styled = egui::Id::new(STYLED);
    if ctx.data(|d| d.get_temp::<bool>(styled)).unwrap_or(false) {
        return;
    }
    if ctx.fonts(|f| f.definitions().families.contains_key(&semibold())) {
        ctx.data_mut(|d| d.insert_temp(styled, true));
        ctx.all_styles_mut(text_styles);
    }
}

const CHOSEN: &str = "tr_theme_chosen";

/// View › Theme: switch the chrome (canvases stay dark).
pub fn set(ctx: &egui::Context, theme: egui::Theme) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(CHOSEN), true));
    ctx.set_theme(theme);
}

/// Frame of the chrome bars (menu bar, status bar) in bg0.
pub fn chrome_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::side_top_panel(&ctx.global_style()).fill(palette(ctx).bg0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Preserve byte offsets and newlines while hiding comments and literal contents
    // from the item-boundary parser. This is deliberately independent of colour matching.
    fn rust_structure(text: &str) -> Vec<u8> {
        let b = text.as_bytes();
        let mut out = b.to_vec();
        let mut i = 0;
        while i < b.len() {
            let start = i;
            if b[i..].starts_with(b"//") {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            } else if b[i..].starts_with(b"/*") {
                i += 2;
                let mut depth = 1;
                while i < b.len() && depth > 0 {
                    if b[i..].starts_with(b"/*") {
                        depth += 1;
                        i += 2;
                    } else if b[i..].starts_with(b"*/") {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            } else if b[i] == b'r' && {
                let mut j = i + 1;
                while b.get(j) == Some(&b'#') {
                    j += 1;
                }
                b.get(j) == Some(&b'"')
            } {
                i += 1;
                let hashes = b[i..].iter().take_while(|&&c| c == b'#').count();
                i += hashes + 1;
                while i < b.len() {
                    if b[i] == b'"'
                        && b.get(i + 1..i + 1 + hashes)
                            .is_some_and(|s| s.iter().all(|&c| c == b'#'))
                    {
                        i += hashes + 1;
                        break;
                    }
                    i += 1;
                }
            } else if b[i] == b'"' {
                i += 1;
                while i < b.len() {
                    match b[i] {
                        b'\\' => i = (i + 2).min(b.len()),
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
            } else if b[i] == b'\'' {
                // A char is one scalar or one escape followed by a quote;
                // lifetime tokens such as 'a must remain visible.
                let tail = &text[i + 1..];
                let end = if tail.starts_with('\\') {
                    tail.get(2..).and_then(|s| s.find('\'')).map(|n| i + 3 + n)
                } else {
                    tail.chars().next().map(|c| i + 1 + c.len_utf8())
                };
                if let Some(end) = end.filter(|&j| b.get(j) == Some(&b'\'')) {
                    i = end + 1;
                }
            }
            if i == start {
                i += 1;
            } else {
                for c in &mut out[start..i] {
                    if *c != b'\n' && *c != b'\r' {
                        *c = b' ';
                    }
                }
            }
        }
        out
    }

    fn production_source(text: &str) -> String {
        let code = rust_structure(text);
        let mut out = text.as_bytes().to_vec();
        let mut i = 0;
        while i < code.len() {
            if !code[i..].starts_with(b"#[") {
                i += 1;
                continue;
            }
            let start = i;
            let mut test_only = false;
            // Read the entire attribute stack, including attributes after cfg(test).
            while code[i..].starts_with(b"#[") {
                let attr_start = i;
                i += 2;
                let mut depth = 1;
                while i < code.len() && depth > 0 {
                    match code[i] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                let attr: Vec<_> = code[attr_start..i]
                    .iter()
                    .copied()
                    .filter(|c| !c.is_ascii_whitespace())
                    .collect();
                test_only |= attr == b"#[cfg(test)]";
                while i < code.len() && code[i].is_ascii_whitespace() {
                    i += 1;
                }
            }
            if !test_only {
                continue;
            }
            let item_start = i;
            let mut groups = Vec::new();
            let mut semicolon_item = false;
            let mut saw_body = false;
            while i < code.len() {
                let c = code[i];
                if c == b'{' && groups.is_empty() && !saw_body {
                    let header = String::from_utf8_lossy(&code[item_start..i]);
                    let words: Vec<_> = header
                        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .collect();
                    semicolon_item = words
                        .iter()
                        .any(|w| matches!(*w, "const" | "static" | "use" | "type"))
                        && !words.contains(&"fn");
                    saw_body = true;
                }
                i += 1;
                match c {
                    b'(' | b'[' | b'{' => groups.push(c),
                    b')' | b']' | b'}' => {
                        groups.pop();
                        if c == b'}' && groups.is_empty() {
                            // Constants and imports can contain brace expressions/groups
                            // followed by more tokens; they end only at the semicolon.
                            if !semicolon_item {
                                break;
                            }
                        }
                    }
                    b';' if groups.is_empty() => break,
                    _ => {}
                }
            }
            for c in &mut out[start..i] {
                if *c != b'\n' && *c != b'\r' {
                    *c = b' ';
                }
            }
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn colour_guard_excludes_only_complete_test_items() {
        for item in [
            "#[cfg(test)] fn helper() { if true { let _ = Color32::RED; } }",
            "#[cfg(test)] mod tests { const C: u32 = 1; fn nested() { let _ = Color32::RED; } }",
            "#[cfg(test)] use colours::{RED, BLUE};",
            "#[cfg(test)] const C: u32 = { 0xff0000 } + 0x112233;",
            "#[allow(dead_code)] #[cfg ( test )] #[rustfmt::skip] fn helper() {}",
            "#[cfg(test)] const fn helper() -> char { '}' }",
            "#[cfg(test)] fn chars() { let _ = ('\\\'', '\\\\', '\\u{7d}', 'é'); }",
        ] {
            let source = format!("fn before() {{}}\n{item}\nfn after() {{ Color32::RED; }}");
            let prod = production_source(&source);
            assert!(prod.contains("fn before() {}"), "{item}");
            assert!(prod.contains("fn after() { Color32::RED; }"), "{item}");
            assert_eq!(prod.matches("Color32::RED").count(), 1, "{item}");
            assert!(!prod.contains("0x112233"), "{item}");
            assert_eq!(prod.lines().count(), source.lines().count());
        }
        for source in [
            "// #[cfg(test)]\nfn after() { Color32::RED; }",
            "/* nested /* #[cfg(test)] */ comment */ fn after() { Color32::RED; }",
            "const S: &str = \"#[cfg(test)] }\"; fn after() { Color32::RED; }",
            "const S: &str = r###\"#[cfg(test)] }\"###; fn after() { Color32::RED; }",
            "#[cfg(not(test))] fn after() { Color32::RED; }",
            "#[cfg(test)] fn helper<'a>() { let _ = r#\"}\"#; } fn after() { Color32::RED; }",
        ] {
            assert!(production_source(source).contains("fn after() { Color32::RED; }"));
        }
    }

    /// Every palette value = tokens.json (the owner's design export), so a token edit there shows up here.
    #[test]
    fn palettes_match_tokens_json() {
        let tokens = include_str!("../../../assets/brand/tokens.json");
        let get = |section: &str, key: &str| -> Color32 {
            let s = &tokens[tokens.find(&format!("\"{section}\"")).unwrap()..];
            let s = &s[s.find(&format!("\"{key}\"")).unwrap() + key.len() + 2..];
            let s = &s[s.find('#').unwrap() + 1..];
            let v = u32::from_str_radix(&s[..6], 16).unwrap();
            hex(v)
        };
        let d = DARK;
        for (k, c) in [
            ("bg0", d.bg0),
            ("bg1", d.bg1),
            ("bg2", d.bg2),
            ("bg3", d.bg3),
            ("ln", d.ln),
            ("ln2", d.ln2),
            ("tx", d.tx),
            ("tx2", d.tx2),
            ("tx3", d.tx3),
        ] {
            assert_eq!(get("workspace_v2_dark", k), c, "dark {k}");
        }
        for (k, c) in [
            ("ac", d.ac),
            ("err", d.err),
            ("wrn", d.wrn),
            ("inf", d.inf),
            ("ok", d.ok),
        ] {
            assert_eq!(get("accent_and_status", k), c, "dark {k}");
        }
        let l = LIGHT;
        for (k, c) in [
            ("bg0", l.bg0),
            ("bg1", l.bg1),
            ("bg2", l.bg2),
            ("bg3", l.bg3),
            ("ln2", l.ln2),
            ("tx", l.tx),
            ("tx2", l.tx2),
            ("tx3", l.tx3),
            ("ac", l.ac),
            ("err", l.err),
            ("wrn", l.wrn),
            ("inf", l.inf),
            ("ok", l.ok),
        ] {
            assert_eq!(get("light", k), c, "light {k}");
        }
        assert_eq!(hex(0x0a1416), d.ac_tx);
    }

    /// WCAG contrast of the text levels on the panel fill: small text ≥ 4.5 : 1 in both themes (BRAND.md §3).
    #[test]
    fn text_contrast_at_least_4_5() {
        for p in [DARK, LIGHT] {
            for bg in [p.bg0, p.bg1, p.bg2] {
                assert!(contrast_ratio(p.tx, bg) >= 4.5);
                assert!(contrast_ratio(p.tx2, bg) >= 4.5);
            }
            assert!(contrast_ratio(p.ac_tx, p.ac) >= 4.5, "text on accent");
            for fill in [p.ok, p.bg2, p.err, p.ac] {
                let fg = p.readable_fg(fill);
                assert!(
                    contrast_ratio(fg, fill) >= 4.5,
                    "readable_fg contrast < 4.5 on {fill:?}"
                );
            }
        }
    }

    #[test]
    fn theme_switch_updates_status_and_chrome_palette_in_dark_and_light() {
        let ctx = egui::Context::default();
        install(&ctx);
        for (theme, expected) in [(egui::Theme::Dark, DARK), (egui::Theme::Light, LIGHT)] {
            set(&ctx, theme);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = palette(ui.ctx());
                assert_eq!(p, expected);
                egui::CentralPanel::default()
                    .frame(chrome_frame(ui.ctx()))
                    .show(ui, |ui| {
                        assert_eq!(ui.visuals().panel_fill, expected.bg1);
                        assert_eq!(ui.visuals().warn_fg_color, expected.wrn);
                        assert_eq!(ui.visuals().error_fg_color, expected.err);
                        ui.colored_label(p.ok, "✔");
                        ui.colored_label(p.wrn, "warning");
                        ui.colored_label(p.err, "error");
                        ui.colored_label(p.inf, "info");
                    });
            });
            out.textures_delta.clear();
        }
    }

    /// Scoped guard for Q-177 §5 / Q-200: every raw colour literal or constructor in `tr-ui/src` and `tr-render/src`
    /// (outside `#[cfg(test)]` modules and pure token/renderer whole-file exemptions) must belong to the documented
    /// `(file, fn_name, category, exact_count)` exception table (`token-def`, `design-layer`, `user-color`,
    /// `canvas-overlay`).
    #[test]
    fn chrome_and_status_colours_use_semantic_tokens() {
        const WHOLE_FILE_EXEMPT: &[(&str, usize)] = &[
            ("tr-ui/src/theme.rs", 32),
            ("tr-render/src/palette.rs", 39),
            ("tr-render/src/board.rs", 19),
            ("tr-render/src/sheet.rs", 17),
            ("tr-render/src/viewcfg.rs", 2),
            ("tr-render/src/pick.rs", 1),
            ("tr-render/src/board_pick.rs", 1),
        ];
        const COLOR_GUARD_EXCEPTIONS: &[(&str, &str, &str, usize)] = &[
            // token-def (1 entry, 9 hits)
            ("tr-ui/src/lib.rs", "paint_brand_mark", "token-def", 9),
            // design-layer (1 entry, 1 hit)
            ("tr-ui/src/lib.rs", "library_document", "design-layer", 1),
            // user-color (10 entries, 10 hits)
            ("tr-ui/src/connections.rs", "refeda_color", "user-color", 1),
            ("tr-ui/src/editnet.rs", "edit_net_window", "user-color", 1),
            ("tr-ui/src/grids.rs", "color_of", "user-color", 1),
            ("tr-ui/src/grids.rs", "shade", "user-color", 1),
            ("tr-ui/src/grids.rs", "paint_grids_with", "user-color", 1),
            ("tr-ui/src/lib.rs", "view_configuration", "user-color", 1),
            ("tr-ui/src/project.rs", "line_look", "user-color", 1),
            ("tr-ui/src/view3d.rs", "part_order", "user-color", 1),
            ("tr-ui/src/viewcfg.rs", "system_default", "user-color", 1),
            ("tr-ui/src/viewcfg.rs", "sections", "user-color", 1),
            // canvas-overlay (19 entries, 61 hits)
            ("tr-ui/src/assembly_3d.rs", "draw", "canvas-overlay", 1),
            ("tr-ui/src/board_origin.rs", "paint", "canvas-overlay", 1),
            ("tr-ui/src/connections.rs", "paint", "canvas-overlay", 1),
            ("tr-ui/src/dfm.rs", "paint", "canvas-overlay", 1),
            ("tr-ui/src/dim_edit.rs", "paint", "canvas-overlay", 3),
            ("tr-ui/src/golden3d.rs", "<module>", "canvas-overlay", 1),
            ("tr-ui/src/grids.rs", "paint_guides", "canvas-overlay", 2),
            ("tr-ui/src/lib.rs", "document", "canvas-overlay", 10),
            ("tr-ui/src/lib.rs", "board_3d", "canvas-overlay", 1),
            ("tr-ui/src/lib.rs", "board_document", "canvas-overlay", 22),
            ("tr-ui/src/measure.rs", "<module>", "canvas-overlay", 2),
            (
                "tr-ui/src/messages.rs",
                "focus_overlay",
                "canvas-overlay",
                1,
            ),
            (
                "tr-ui/src/pour_edit.rs",
                "paint_handles",
                "canvas-overlay",
                5,
            ),
            ("tr-ui/src/pour_manager.rs", "preview", "canvas-overlay", 2),
            (
                "tr-ui/src/route/mod.rs",
                "clearance_boundaries",
                "canvas-overlay",
                1,
            ),
            ("tr-ui/src/route/mod.rs", "lock_glyph", "canvas-overlay", 2),
            ("tr-ui/src/toast.rs", "show", "canvas-overlay", 1),
            ("tr-ui/src/violations.rs", "paint", "canvas-overlay", 2),
            ("tr-ui/src/zoom.rs", "run", "canvas-overlay", 2),
        ];

        fn is_word(b: u8) -> bool {
            b.is_ascii_alphanumeric() || b == b'_'
        }

        // Exact matcher for Q-177 §5 regex:
        // (?:Color32|Rgba)::(?:from_rgb\w*|from_gray|from_white_alpha|from_black_alpha)\s*\(|(?:Color32|Rgba)::[A-Z][A-Z_]+|\b0x[0-9a-fA-F]{6}(?:[0-9a-fA-F]{2})?\b
        fn count_line_hits(line: &str) -> usize {
            let b = line.as_bytes();
            let mut i = 0;
            let mut hits = 0;
            while i < b.len() {
                let prefix_len = if b[i..].starts_with(b"Color32::") {
                    Some(9)
                } else if b[i..].starts_with(b"Rgba::") {
                    Some(6)
                } else {
                    None
                };
                if let Some(plen) = prefix_len {
                    let j = i + plen;
                    let rest = &b[j..];
                    let ctor_end = if rest.starts_with(b"from_rgb") {
                        let mut k = 8;
                        while k < rest.len() && is_word(rest[k]) {
                            k += 1;
                        }
                        Some(k)
                    } else if rest.starts_with(b"from_gray")
                        && !rest.get(9).copied().is_some_and(is_word)
                    {
                        Some(9)
                    } else if (rest.starts_with(b"from_white_alpha")
                        || rest.starts_with(b"from_black_alpha"))
                        && !rest.get(16).copied().is_some_and(is_word)
                    {
                        Some(16)
                    } else {
                        None
                    };
                    if let Some(mut k) = ctor_end {
                        while k < rest.len() && rest[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        if rest.get(k) == Some(&b'(') {
                            hits += 1;
                            i = j + k + 1;
                            continue;
                        }
                    }
                    if rest.first().is_some_and(|c| c.is_ascii_uppercase()) {
                        let mut k = 1;
                        while k < rest.len() && (rest[k].is_ascii_uppercase() || rest[k] == b'_') {
                            k += 1;
                        }
                        if k >= 2 {
                            hits += 1;
                            i = j + k;
                            continue;
                        }
                    }
                }
                if b[i..].starts_with(b"0x") && (i == 0 || !is_word(b[i - 1])) {
                    let j = i + 2;
                    let mut k = j;
                    while k < b.len() && b[k].is_ascii_hexdigit() {
                        k += 1;
                    }
                    let hex_len = k - j;
                    if (hex_len == 6 || hex_len == 8) && !b.get(k).copied().is_some_and(is_word) {
                        hits += 1;
                        i = k;
                        continue;
                    }
                }
                i += 1;
            }
            hits
        }

        fn parse_fn_decl(trimmed: &str) -> Option<String> {
            let b = trimmed.as_bytes();
            let mut i = 0;
            while i + 3 <= b.len() {
                if &b[i..i + 2] == b"fn"
                    && (i == 0 || b[i - 1].is_ascii_whitespace())
                    && b[i + 2].is_ascii_whitespace()
                {
                    let mut j = i + 3;
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    let start = j;
                    while j < b.len() && is_word(b[j]) {
                        j += 1;
                    }
                    if j > start {
                        let mut k = j;
                        while k < b.len() && b[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        if matches!(b.get(k), Some(b'(' | b'<')) {
                            return Some(trimmed[start..j].to_string());
                        }
                    }
                }
                i += 1;
            }
            None
        }

        fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
            entries.sort();
            for p in entries {
                if p.is_dir() {
                    collect_rs_files(&p, out);
                } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
                    out.push(p);
                }
            }
        }

        let crates_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let mut files = Vec::new();
        for krate in ["tr-ui", "tr-render"] {
            collect_rs_files(&crates_dir.join(krate).join("src"), &mut files);
        }

        let mut whole_file_counts: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut fn_counts: std::collections::BTreeMap<(String, String), usize> =
            std::collections::BTreeMap::new();

        for path in files {
            let rel = path
                .strip_prefix(crates_dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let text = std::fs::read_to_string(&path).unwrap();
            let prod = production_source(&text);

            if WHOLE_FILE_EXEMPT.iter().any(|(f, _)| *f == rel) {
                let total: usize = prod
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .map(count_line_hits)
                    .sum();
                whole_file_counts.insert(rel, total);
                continue;
            }

            let mut brace_depth: usize = 0;
            let mut fn_stack: Vec<(String, usize, bool)> = Vec::new();
            for line in prod.lines() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") {
                    continue;
                }
                if let Some(name) = parse_fn_decl(trimmed) {
                    fn_stack.push((name, brace_depth, false));
                }
                let hits = count_line_hits(line);
                if hits > 0 {
                    let fn_name = fn_stack
                        .last()
                        .map(|(n, _, _)| n.as_str())
                        .unwrap_or("<module>")
                        .to_string();
                    *fn_counts.entry((rel.clone(), fn_name)).or_insert(0) += hits;
                }
                for ch in line.bytes() {
                    if ch == b'{' {
                        brace_depth += 1;
                        for entry in &mut fn_stack {
                            if !entry.2 && brace_depth > entry.1 {
                                entry.2 = true;
                            }
                        }
                    } else if ch == b'}' {
                        brace_depth = brace_depth.saturating_sub(1);
                        while fn_stack
                            .last()
                            .is_some_and(|(_, open_d, opened)| *opened && brace_depth <= *open_d)
                        {
                            fn_stack.pop();
                        }
                    }
                }
            }
        }

        for (file, expected) in WHOLE_FILE_EXEMPT {
            let actual = whole_file_counts.remove(*file).unwrap_or(0);
            assert_eq!(
                actual, *expected,
                "whole-file colour count mismatch in {file}: actual {actual}, expected {expected}"
            );
        }
        assert!(
            whole_file_counts.is_empty(),
            "unexpected whole-file entries: {whole_file_counts:?}"
        );

        let valid_categories = ["token-def", "design-layer", "user-color", "canvas-overlay"];
        for (file, func, cat, expected) in COLOR_GUARD_EXCEPTIONS {
            assert!(
                valid_categories.contains(cat),
                "invalid exception category {cat} for {file}::{func}"
            );
            let actual = fn_counts
                .remove(&(file.to_string(), func.to_string()))
                .unwrap_or(0);
            assert_eq!(
                actual, *expected,
                "colour exception count mismatch in {file}::{func} ({cat}): actual {actual}, expected {expected}"
            );
        }
        assert!(
            fn_counts.is_empty(),
            "untokenized or undocumented colour hits outside COLOR_GUARD_EXCEPTIONS: {fn_counts:?}"
        );
    }

    #[test]
    fn plex_is_first_and_egui_fonts_stay_as_fallback() {
        let f = fonts();
        assert_eq!(f.families[&FontFamily::Proportional][0], "plex-sans");
        assert_eq!(f.families[&FontFamily::Monospace][0], "plex-mono");
        assert_eq!(f.families[&semibold()][0], "plex-sans-semibold");
        assert!(f.families[&FontFamily::Proportional].len() > 1);
    }
}
