//! System fonts: Segoe UI and Segoe UI Semibold from `%WINDIR%\Fonts`, nothing downloaded or
//! embedded. Numbers use a font whose ten digits have equal advance widths (egui cannot switch on
//! OpenType `tnum`): Segoe UI when its digits measure equal, else Consolas. A missing file falls
//! back to egui's built-in fonts.
//!
//! Families registered: `Proportional` (Segoe UI first), `Name("semibold")`, `Name("numbers")`;
//! `Monospace` points at the numbers fonts so `RichText::monospace()` gets tabular digits too.

use crate::ui::theme::{FAMILY_NUMBERS, FAMILY_SEMIBOLD};
use egui::{FontData, FontDefinitions, FontFamily, FontId};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Which font the numbers family resolved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberFont {
    SegoeUi,
    Consolas,
    /// egui's built-in monospace font (no Windows font file was usable).
    Builtin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontReport {
    pub segoe_ui: bool,
    pub semibold: bool,
    pub numbers: NumberFont,
}

/// Loads the system fonts into `ctx` (takes effect from the next frame).
pub fn install(ctx: &egui::Context) -> FontReport {
    let (defs, report) = definitions(&system_fonts_dir());
    ctx.set_fonts(defs);
    report
}

fn system_fonts_dir() -> PathBuf {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(windir).join("Fonts")
}

fn load(defs: &mut FontDefinitions, dir: &Path, file: &str, key: &str) -> bool {
    match std::fs::read(dir.join(file)) {
        Ok(bytes) => {
            defs.font_data.insert(key.into(), Arc::new(FontData::from_owned(bytes)));
            true
        }
        Err(_) => false,
    }
}

/// Builds the font definitions from the font files in `dir`.
pub fn definitions(dir: &Path) -> (FontDefinitions, FontReport) {
    let mut defs = FontDefinitions::default();
    let builtin_proportional = defs.families[&FontFamily::Proportional].clone();
    let builtin_monospace = defs.families[&FontFamily::Monospace].clone();
    let with_fallback = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(builtin_proportional.iter().cloned());
        v
    };

    let segoe_ui = load(&mut defs, dir, "segoeui.ttf", "segoeui");
    if segoe_ui {
        defs.families.insert(FontFamily::Proportional, with_fallback("segoeui"));
    }
    let semibold = load(&mut defs, dir, "seguisb.ttf", "seguisb");
    let semibold_family = if semibold {
        with_fallback("seguisb")
    } else {
        defs.families[&FontFamily::Proportional].clone()
    };
    defs.families.insert(FontFamily::Name(FAMILY_SEMIBOLD.into()), semibold_family);

    let mut numbers = NumberFont::Builtin;
    let mut numbers_family = builtin_monospace.clone();
    if segoe_ui && digits_are_tabular(&digit_widths(&defs, with_fallback("segoeui"))) {
        numbers = NumberFont::SegoeUi;
        numbers_family = with_fallback("segoeui");
    } else if load(&mut defs, dir, "consola.ttf", "consolas") {
        numbers = NumberFont::Consolas;
        numbers_family = with_fallback("consolas");
    }
    defs.families.insert(FontFamily::Name(FAMILY_NUMBERS.into()), numbers_family.clone());
    defs.families.insert(FontFamily::Monospace, numbers_family);

    (defs, FontReport { segoe_ui, semibold, numbers })
}

/// Advance widths of '0'..='9' at 13 px in a family made of `fonts` (measured with a throwaway
/// egui context, since egui only lays out fonts inside a frame).
pub fn digit_widths(defs: &FontDefinitions, fonts: Vec<String>) -> [f32; 10] {
    let probe = FontFamily::Name("digit-probe".into());
    let mut defs = defs.clone();
    defs.families.insert(probe.clone(), fonts);
    let ctx = egui::Context::default();
    ctx.set_fonts(defs);
    let _ = ctx.run(egui::RawInput::default(), |_| {});
    let font_id = FontId::new(13.0, probe);
    ctx.fonts(|f| std::array::from_fn(|d| f.glyph_width(&font_id, char::from(b'0' + d as u8))))
}

/// True when all ten digits advance by the same width.
pub fn digits_are_tabular(widths: &[f32; 10]) -> bool {
    let lo = widths.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = widths.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    lo > 0.0 && hi - lo < 0.01
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uneven_digits_are_not_tabular() {
        let mut w = [7.0; 10];
        assert!(digits_are_tabular(&w));
        w[1] = 5.5; // a proportional "1"
        assert!(!digits_are_tabular(&w));
        assert!(!digits_are_tabular(&[0.0; 10]));
    }

    #[test]
    fn the_chosen_number_font_has_equal_digit_widths() {
        let (defs, report) = definitions(&system_fonts_dir());
        let numbers = defs.families[&FontFamily::Name(FAMILY_NUMBERS.into())].clone();
        let widths = digit_widths(&defs, numbers);
        eprintln!("number font: {report:?} {widths:?}");
        assert!(digits_are_tabular(&widths), "{report:?}: {widths:?}");
        assert_eq!(defs.families[&FontFamily::Monospace], defs.families[&FontFamily::Name(FAMILY_NUMBERS.into())]);
    }

    #[test]
    fn missing_font_files_fall_back_to_builtin_fonts() {
        let (defs, report) = definitions(Path::new("Z:/no/such/fonts/dir"));
        assert_eq!(report, FontReport { segoe_ui: false, semibold: false, numbers: NumberFont::Builtin });
        let widths = digit_widths(&defs, defs.families[&FontFamily::Name(FAMILY_NUMBERS.into())].clone());
        assert!(digits_are_tabular(&widths));
        assert!(defs.families.contains_key(&FontFamily::Name(FAMILY_SEMIBOLD.into())));
    }
}
