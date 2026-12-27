use crate::*;

pub(crate) const BG: Color32 = Color32::from_rgb(15, 17, 21);
pub(crate) const PANEL: Color32 = Color32::from_rgb(21, 24, 30);
pub(crate) const CARD: Color32 = Color32::from_rgb(28, 32, 40);
pub(crate) const LINE: Color32 = Color32::from_rgb(44, 50, 62);
pub(crate) const TEXT: Color32 = Color32::from_rgb(228, 232, 240);
pub(crate) const DIM: Color32 = Color32::from_rgb(138, 146, 162);
pub(crate) const ACCENT: Color32 = Color32::from_rgb(64, 186, 255);
pub(crate) const GOOD: Color32 = Color32::from_rgb(52, 199, 148);
pub(crate) const WARN: Color32 = Color32::from_rgb(240, 180, 70);
/// The Donate button: the same orange as the other GWorkshop apps.
pub(crate) const DONATE: Color32 = Color32::from_rgb(0xff, 0x9a, 0x2e);
pub(crate) const BAD: Color32 = Color32::from_rgb(240, 98, 98);

/// Name of the heavier font family, used for headings.
pub(crate) const BOLD: &str = "bold";

/// (regular, bold) system interface font files; the first pair that can be
/// read wins. One variable font may serve both weights.
pub(crate) fn system_ui_font() -> Option<(Vec<u8>, Vec<u8>)> {
    let pairs: &[(&str, &str)] = &[
        ("/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/SFNS.ttf"),
        ("C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\seguisb.ttf"),
        ("C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\segoeuib.ttf"),
        ("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/google-noto/NotoSans-Regular.ttf", "/usr/share/fonts/google-noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/cantarell/Cantarell-VF.otf", "/usr/share/fonts/cantarell/Cantarell-VF.otf"),
        ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
        ("/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf"),
    ];
    pairs.iter().find_map(|(r, b)| Some((std::fs::read(r).ok()?, std::fs::read(b).ok()?)))
}

/// A system font with Japanese, Chinese or Korean glyphs, for those languages.
pub(crate) fn system_cjk_font(lang: &str) -> Option<Vec<u8>> {
    let ja: &[&str] = &[
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "C:\\Windows\\Fonts\\meiryo.ttc",
        "C:\\Windows\\Fonts\\YuGothM.ttc",
        "C:\\Windows\\Fonts\\msgothic.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];
    let zh: &[&str] = &[
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];
    let ko: &[&str] = &[
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        "C:\\Windows\\Fonts\\malgun.ttf",
        "C:\\Windows\\Fonts\\gulim.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
    ];
    let list = match lang {
        "ja" => ja,
        "zh" => zh,
        "ko" => ko,
        _ => return None,
    };
    list.iter().chain(if lang == "ja" { zh } else { ja }).find_map(|p| std::fs::read(p).ok())
}

/// A font at a given weight. Fonts without a weight axis ignore it. Optical
/// size 17 is what the system itself uses for SF Pro at interface sizes.
pub(crate) fn weighted(bytes: Vec<u8>, weight: f32) -> egui::FontData {
    let mut data = egui::FontData::from_owned(bytes);
    data.tweak = egui::epaint::text::FontTweak {
        coords: egui::epaint::text::VariationCoords::new([(b"wght", weight), (b"opsz", 17.0)]),
        ..Default::default()
    };
    data
}

pub(crate) fn style(ctx: &egui::Context) {
    // Text is set in the system's own interface font, as the other GWorkshop
    // apps do (SF Pro on macOS, Segoe UI on Windows, the desktop font on
    // Linux). If none can be read, the built-in font is used.
    let mut fonts = egui::FontDefinitions::default();
    if let Some((regular, bold)) = system_ui_font() {
        fonts.font_data.insert("ui".into(), std::sync::Arc::new(weighted(regular, 400.0)));
        fonts.font_data.insert("ui-bold".into(), std::sync::Arc::new(weighted(bold, 600.0)));
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            family.insert(0, "ui".into());
        }
        let mut bold_family = vec!["ui-bold".to_string()];
        bold_family.extend(fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
        fonts.families.insert(egui::FontFamily::Name(BOLD.into()), bold_family);
    } else {
        let fallback = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        fonts.families.insert(egui::FontFamily::Name(BOLD.into()), fallback);
    }
    // Japanese, Chinese and Korean need a font of their own; the system has one.
    if let Some(cjk) = system_cjk_font(i18n::current()) {
        fonts.font_data.insert("cjk".into(), std::sync::Arc::new(egui::FontData::from_owned(cjk)));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Name(BOLD.into())] {
            if let Some(list) = fonts.families.get_mut(&family) {
                list.push("cjk".into());
            }
        }
    }
    // Icons come from the Phosphor icon font, after the text fonts.
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // The bold family needs the icons as well, straight after its text font
    // (never before it: the icon font also answers for ordinary letters).
    if fonts.font_data.contains_key("phosphor") {
        if let Some(bold_family) = fonts.families.get_mut(&egui::FontFamily::Name(BOLD.into())) {
            bold_family.retain(|f| f != "phosphor");
            let at = bold_family.len().min(1);
            bold_family.insert(at, "phosphor".into());
        }
    }
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = Color32::from_rgb(11, 13, 16);
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, LINE);
    // Tick boxes and round choices are drawn with this one: unticked, they must still be seen on a card.
    v.widgets.inactive.bg_fill = Color32::from_rgb(74, 84, 104);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(38, 43, 54);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(50, 57, 71);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(58, 66, 82);
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        // A scroll bar that has its own lane beside the content, so it never
        // lies on top of the cards or the buttons at the right edge.
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.bar_inner_margin = 10.0;
        s.spacing.scroll.bar_outer_margin = 0.0;
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        // Between a tick box and its words.
        s.spacing.icon_spacing = 8.0;
        // What explains a tick box starts where its words do.
        s.spacing.indent = s.spacing.icon_width + 8.0;
        for (style, size) in [
            (egui::TextStyle::Body, 13.5),
            (egui::TextStyle::Button, 13.5),
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Monospace, 13.0),
        ] {
            s.text_styles.insert(style, egui::FontId::proportional(size));
        }
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::new(22.0, egui::FontFamily::Name(BOLD.into())));
    });
}
