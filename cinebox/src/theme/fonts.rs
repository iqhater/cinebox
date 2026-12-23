//! Onest, with the Plex and Noto scripts it lacks as fallbacks. OFL see `assets/fonts/license.txt`.

use std::fmt;
use std::sync::Arc;

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily, VariationCoords};
use egui::{Context, FontData, FontFamily, FontId};

macro_rules! onest_file {
    () => {
        "Onest-VariableFont_wght.ttf"
    };
}

macro_rules! script_file {
    ($script:literal, $weight:literal) => {
        concat!("IBMPlexSans", $script, "-", $weight, ".otf")
    };
}

macro_rules! noto_file {
    ($script:literal) => {
        concat!("NotoSans", $script, ".ttf")
    };
}

const ONEST: &str = onest_file!();

/// Weights on Onest's `wght` axis.
const REGULAR: f32 = 400.0;
const MEDIUM: f32 = 500.0;
const BOLD: f32 = 700.0;

const FAMILY_REGULAR: &str = "onest_regular";
const FAMILY_MEDIUM: &str = "onest_medium";
const FAMILY_BOLD: &str = "onest_bold";

/// A fallback font for a script Onest lacks.
struct Script {
    name: &'static str,

    file: &'static str,

    /// Weight on a variable font's `wght` axis; `None` for static files.
    weight: Option<f32>,

    /// Fraction of the font size that moves the glyphs down onto Onest's
    /// baseline: egui centres a fallback's line box instead.
    baseline: f32,
}

type OpenFile = dyn Fn(&str) -> Option<&'static [u8]> + Send + Sync;

/// The files of `cinebox/assets/fonts` by file name; Android reads them from the APK assets.
#[derive(Clone)]
pub struct FontFiles(Arc<OpenFile>);

impl FontFiles {
    #[must_use]
    pub fn new(open: impl Fn(&str) -> Option<&'static [u8]> + Send + Sync + 'static) -> Self {
        Self(Arc::new(open))
    }

    #[cfg(not(target_os = "android"))]
    #[must_use]
    pub fn embedded() -> Self {
        Self::new(embedded::open)
    }

    fn open(&self, file: &str) -> Option<FontData> {
        let Some(bytes) = (self.0)(file) else {
            tracing::error!(file, "font file is missing");
            return None;
        };

        Some(FontData::from_static(bytes))
    }
}

impl fmt::Debug for FontFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("FontFiles").finish_non_exhaustive()
    }
}

/// In fallback order: a Han character comes from the first font that has it,
/// so Japanese kanji take the Simplified Chinese forms.
macro_rules! scripts {
    ($plex:ident, $noto:ident, $weight:literal, $wght:expr) => {
        [
            $plex!("Arabic", $weight, -0.0025),
            $plex!("Hebrew", $weight, -0.0425),
            $plex!("Devanagari", $weight, 0.0275),
            $plex!("Thai", $weight, 0.0415),
            $noto!("Tamil", $weight, $wght, 0.0825),
            $noto!("Telugu", $weight, $wght, 0.1395),
            $noto!("Malayalam", $weight, $wght, 0.092),
            $noto!("Kannada", $weight, $wght, 0.198),
            $noto!("Bengali", $weight, $wght, 0.078),
            $noto!("Gurmukhi", $weight, $wght, 0.0885),
            $noto!("Gujarati", $weight, $wght, 0.0885),
            $noto!("Oriya", $weight, $wght, -0.0555),
            $plex!("SC", $weight, 0.4525),
            $plex!("TC", $weight, 0.4525),
            $plex!("JP", $weight, 0.4525),
            $plex!("KR", $weight, -0.0025),
        ]
    };
}

macro_rules! plex_script {
    ($script:literal, $weight:literal, $baseline:expr) => {
        Script {
            name: concat!("ibm_plex_", $script, "_", $weight),
            file: script_file!($script, $weight),
            weight: None,
            baseline: $baseline,
        }
    };
}

macro_rules! noto_script {
    ($script:literal, $weight:literal, $wght:expr, $baseline:expr) => {
        Script {
            name: concat!("noto_sans_", $script, "_", $weight),
            file: noto_file!($script),
            weight: Some($wght),
            baseline: $baseline,
        }
    };
}

const SCRIPTS_REGULAR: [Script; 16] = scripts!(plex_script, noto_script, "Regular", REGULAR);
const SCRIPTS_MEDIUM: [Script; 16] = scripts!(plex_script, noto_script, "Medium", MEDIUM);
const SCRIPTS_BOLD: [Script; 16] = scripts!(plex_script, noto_script, "Bold", BOLD);

/// Register Onest ahead of the default proportional stack (emoji / icons stay fallbacks).
/// The other scripts go after the icons, so a CJK font cannot take an icon's code point.
pub(crate) fn install(ctx: &Context, files: &FontFiles) {
    if let Some(regular) = onest(files, REGULAR) {
        let ui = InsertFontFamily { family: FontFamily::Proportional, priority: FontPriority::Highest };
        ctx.add_font(FontInsert::new(FAMILY_REGULAR, regular, vec![ui]));
    }

    install_named(ctx, files, FAMILY_MEDIUM, MEDIUM);
    install_named(ctx, files, FAMILY_BOLD, BOLD);
    egui_material_icons::initialize(ctx);

    install_fallbacks(ctx, files, &FontFamily::Proportional, &SCRIPTS_REGULAR);
    install_fallbacks(ctx, files, &FontFamily::Name(FAMILY_MEDIUM.into()), &SCRIPTS_MEDIUM);
    install_fallbacks(ctx, files, &FontFamily::Name(FAMILY_BOLD.into()), &SCRIPTS_BOLD);
}

/// Display / headings (Bold).
#[must_use]
pub(crate) fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_BOLD.into()))
}

/// Emphasized values and names (Medium).
#[must_use]
pub(crate) fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_MEDIUM.into()))
}

/// Primary actions (Bold).
#[must_use]
pub(crate) fn emphasis(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_BOLD.into()))
}

fn install_named(ctx: &Context, files: &FontFiles, name: &'static str, weight: f32) {
    let Some(data) = onest(files, weight) else { return };

    let family = InsertFontFamily { family: FontFamily::Name(name.into()), priority: FontPriority::Highest };
    ctx.add_font(FontInsert::new(name, data, vec![family]));
}

fn onest(files: &FontFiles, weight: f32) -> Option<FontData> {
    let mut data = files.open(ONEST)?;
    data.tweak.coords = VariationCoords::new([(b"wght", weight)]);

    Some(data)
}

fn install_fallbacks(ctx: &Context, files: &FontFiles, family: &FontFamily, scripts: &[Script]) {
    for script in scripts {
        let Some(data) = script_data(files, script) else { continue };

        let fallback = InsertFontFamily { family: family.clone(), priority: FontPriority::Lowest };
        ctx.add_font(FontInsert::new(script.name, data, vec![fallback]));
    }
}

fn script_data(files: &FontFiles, script: &Script) -> Option<FontData> {
    let mut data = files.open(script.file)?;
    if let Some(weight) = script.weight {
        data.tweak.coords = VariationCoords::new([(b"wght", weight)]);
    }
    data.tweak.y_offset_factor = script.baseline;

    Some(data)
}

#[cfg(not(target_os = "android"))]
mod embedded {
    macro_rules! embed {
        ($($file:tt)+) => {
            ($($file)+, include_bytes!(concat!("../../assets/fonts/", $($file)+)) as &[u8])
        };
    }

    macro_rules! embed_plex {
        ($script:literal, $weight:literal, $baseline:expr) => {
            embed!(script_file!($script, $weight))
        };
    }

    macro_rules! embed_noto {
        ($script:literal, $weight:literal, $wght:expr, $baseline:expr) => {
            embed!(noto_file!($script))
        };
    }

    type File = (&'static str, &'static [u8]);

    const ONEST_FILE: File = embed!(onest_file!());

    #[rustfmt::skip]
    const SCRIPTS: [[File; 16]; 3] = [
        scripts!(embed_plex, embed_noto, "Regular", REGULAR),
        scripts!(embed_plex, embed_noto, "Medium", MEDIUM),
        scripts!(embed_plex, embed_noto, "Bold", BOLD),
    ];

    pub(super) fn open(file: &str) -> Option<&'static [u8]> {
        let mut all = std::iter::once(&ONEST_FILE).chain(SCRIPTS.as_flattened());
        all.find(|(name, _)| *name == file).map(|(_, bytes)| *bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_weight_draws_titles_in_other_scripts() {
        let ctx = Context::default();
        install(&ctx, &FontFiles::embedded());

        // Fonts are added on the next pass.
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();

        let east_asian = ["仙逆剧场版：弑仙之战", "進擊的巨人", "すずめの戸締まり", "기생충"];
        let other_scripts = ["مرحبا", "שלום", "नमस्ते", "สวัสดี"];
        let indian =
            ["ஓம்நமசிவாய", "ఓంనమఃశివాయ", "ഓംനമശിവായ", "ಓಂನಮಃಶಿವಾಯ", "ওঁনমঃশিবায়", "ਓਮਨਮਃਸ਼ਿਵਾਯ", "ૐનમઃશિવાય", "ଓଁନମଃଶିବାୟ"];
        let fonts = [FontId::proportional(14.0), title(14.0), emphasis(14.0)];

        for font in &fonts {
            for text in east_asian.into_iter().chain(other_scripts).chain(indian) {
                let drawn = ctx.fonts_mut(|f| f.has_glyphs(font, text));
                assert!(drawn, "{font:?} has no glyphs for {text}");
            }
        }
    }

    #[test]
    fn onest_covers_the_ui_languages() {
        let ctx = Context::default();
        let mut fonts = egui::FontDefinitions::empty();
        fonts.font_data.insert("onest".into(), onest(&FontFiles::embedded(), REGULAR).unwrap().into());
        fonts.families.insert(FontFamily::Proportional, vec!["onest".to_owned()]);
        ctx.set_fonts(fonts);

        // Fonts are added on the next pass.
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();

        let font = FontId::proportional(14.0);
        let layout =
            |text: &str| ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE));

        // Characters Onest lacks render as the replacement glyph; compare against one.
        let missing_uv = layout("\u{10FFFF}").rows[0].row.glyphs[0].uv_rect;

        let texts = ["Cinebox", "Смотреть позже", "Дивитися пізніше: ґанок, єдність, їжак"];
        for text in texts {
            for glyph in &layout(text).rows[0].row.glyphs {
                assert_ne!(glyph.uv_rect, missing_uv, "Onest has no glyph for {:?} in {text}", glyph.chr);
            }
        }
    }

    #[test]
    fn text_weights_grow_from_regular_to_bold() {
        let ctx = Context::default();
        install(&ctx, &FontFiles::embedded());

        // Fonts are added on the next pass.
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();

        let width = |font: FontId| {
            ctx.fonts_mut(|f| f.layout_no_wrap("Cinebox".to_owned(), font, egui::Color32::WHITE)).rect.width()
        };
        let regular = width(FontId::proportional(20.0));
        let medium = width(medium(20.0));
        let bold = width(title(20.0));
        let emphasis = width(emphasis(20.0));

        assert!(regular < medium && medium < bold, "widths are {regular}, {medium}, {bold}");
        assert!(bold <= emphasis, "emphasis width {emphasis} is under bold {bold}");
    }

    /// One font per context: in the shared stack a character that several
    /// fonts have would only test the first of them.
    #[test]
    fn every_script_shares_the_latin_baseline() {
        const SIZE: f32 = 1000.0;
        let files = FontFiles::embedded();
        let weights = [(REGULAR, &SCRIPTS_REGULAR), (MEDIUM, &SCRIPTS_MEDIUM), (BOLD, &SCRIPTS_BOLD)];

        let samples = ['م', 'ש', 'न', 'ส', 'த', 'త', 'മ', 'ಕ', 'ব', 'ਸ', 'ગ', 'ଗ', '仙', '擊', 'す', '기'];
        for (weight, scripts) in weights {
            for (script, sample) in scripts.iter().zip(samples) {
                let ctx = Context::default();
                let family = FontFamily::Proportional;
                let mut fonts = egui::FontDefinitions::empty();

                fonts.font_data.insert("onest".into(), onest(&files, weight).unwrap().into());

                fonts.font_data.insert(script.name.into(), script_data(&files, script).unwrap().into());

                let stack = vec!["onest".to_owned(), script.name.to_owned()];
                fonts.families.insert(family.clone(), stack);
                ctx.set_fonts(fonts);

                let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
                output.textures_delta.clear();

                let font = FontId::new(SIZE, family);
                let text = format!("A{sample}");

                let galley = ctx.fonts_mut(|f| f.layout_no_wrap(text, font, egui::Color32::WHITE));
                let glyphs = &galley.rows[0].row.glyphs;
                let shown = glyphs[1].pos.y + script.baseline * SIZE;
                let off = (shown - glyphs[0].pos.y) / SIZE;

                assert!(off.abs() < 0.002, "{} is {off:.4} em off the baseline", script.name);
            }
        }
    }
}
