use eframe::egui::{self, *};

pub const GREEN: Color32 = Color32::from_rgb(16, 185, 129);
pub const PURPLE: Color32 = Color32::from_rgb(168, 85, 247);
pub const RED: Color32 = Color32::from_rgb(239, 68, 68);
pub const BLUE: Color32 = Color32::from_rgb(59, 130, 246);
pub const MUTED: Color32 = Color32::from_rgb(100, 116, 139);

pub mod icon {
    pub const NETWORK: &str = "\u{e96e}";
    pub const PLUS: &str = "\u{e90d}";
    pub const LANGUAGE: &str = "\u{e9f7}";
    pub const SYNC: &str = "\u{e9e6}";
    pub const CLOCK: &str = "\u{e940}";
    pub const GLOBE: &str = "\u{e94f}";
    pub const FILE: &str = "\u{e958}";
    pub const ABOUT: &str = "\u{e9d8}";
    pub const POWER: &str = "\u{e95c}";
    pub const MORE: &str = "\u{e950}";
    pub const EDIT: &str = "\u{e9f6}";
    pub const UPLOAD: &str = "\u{e934}";
    pub const DOWNLOAD: &str = "\u{e956}";
    pub const SAVE: &str = "\u{e95b}";
    pub const CHART: &str = "\u{e98b}";
    pub const SERVER: &str = "\u{e9e4}";
    pub const REPLAY: &str = "\u{e94d}";
    pub const HELP: &str = "\u{e959}";
    pub const EYE: &str = "\u{e966}";
    pub const SHIELD: &str = "\u{e9b9}";
    pub const TRASH: &str = "\u{e93d}";
    pub const CLOSE: &str = "\u{e90b}";
    pub const PENCIL: &str = "\u{e942}";
    pub const FOLDER: &str = "\u{e964}";
    pub const DOWN: &str = "\u{e902}";
    pub const UP: &str = "\u{e903}";
    pub const CHECK: &str = "\u{e909}";
    pub const ARROW: &str = "\u{e91b}";
}

pub fn setup(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for path in [
        "C:/Windows/Fonts/arial.ttf",
        "/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("sans".into(), FontData::from_owned(bytes));
            fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "sans".into());
            break;
        }
    }
    for path in [
        "C:/Windows/Fonts/msyh.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/System/Library/Fonts/PingFang.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("cjk".into(), FontData::from_owned(bytes));
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.entry(family).or_default().push("cjk".into());
            }
            break;
        }
    }
    fonts.font_data.insert("primeicons".into(), FontData::from_static(include_bytes!("../assets/primeicons.ttf")));
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["primeicons".into()]);
    ctx.set_fonts(fonts);
    ctx.style_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(10.5)),
            (TextStyle::Body, FontId::proportional(12.0)),
            (TextStyle::Button, FontId::proportional(12.0)),
            (TextStyle::Heading, FontId::proportional(15.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ].into();
        style.spacing.item_spacing = vec2(6.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 7.0);
        style.spacing.interact_size = vec2(30.0, 30.0);
        style.spacing.combo_width = 120.0;
        style.spacing.icon_width = 16.0;
        style.spacing.icon_spacing = 6.0;
        style.spacing.scroll.bar_width = 4.0;
        style.animation_time = 0.12;
    });
    apply_palette(ctx);
}

pub fn apply_palette(ctx: &egui::Context) {
    let dark = ctx.style().visuals.dark_mode;
    let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };
    let border = if dark { Color32::from_rgb(63, 63, 70) } else { Color32::from_rgb(203, 213, 225) };
    let text = if dark { Color32::from_rgb(228, 228, 231) } else { Color32::from_rgb(51, 65, 85) };
    let surface = if dark { Color32::from_rgb(24, 24, 27) } else { Color32::WHITE };
    visuals.panel_fill = surface;
    visuals.window_fill = surface;
    visuals.extreme_bg_color = surface;
    visuals.faint_bg_color = if dark { Color32::from_rgb(39, 39, 42) } else { Color32::from_rgb(248, 250, 252) };
    visuals.override_text_color = Some(text);
    visuals.selection.bg_fill = GREEN.gamma_multiply(0.2);
    visuals.selection.stroke = Stroke::new(1.0_f32, GREEN);
    visuals.hyperlink_color = GREEN;
    visuals.window_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.0_f32, border);
    for widget in [
        &mut visuals.widgets.noninteractive, &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered, &mut visuals.widgets.active, &mut visuals.widgets.open,
    ] {
        widget.rounding = Rounding::same(6.0);
        widget.fg_stroke = Stroke::new(1.0_f32, text);
        widget.bg_stroke = Stroke::new(1.0_f32, border);
        widget.bg_fill = surface;
        widget.weak_bg_fill = surface;
        widget.expansion = 0.0;
    }
    visuals.widgets.hovered.bg_stroke.color = GREEN;
    visuals.widgets.hovered.weak_bg_fill = GREEN.gamma_multiply(0.06);
    visuals.widgets.active.bg_stroke.color = GREEN;
    ctx.set_visuals(visuals);
}

pub fn border(ui: &Ui) -> Color32 {
    ui.visuals().widgets.noninteractive.bg_stroke.color
}

pub fn icon(ui: &mut Ui, glyph: &str, size: f32, color: Color32) -> Response {
    ui.label(RichText::new(glyph).font(FontId::new(size, FontFamily::Name("icons".into()))).color(color))
}

pub fn job(glyph: &str, text: &str, color: Color32) -> text::LayoutJob {
    let mut job = text::LayoutJob::default();
    if !glyph.is_empty() {
        job.append(glyph, 0.0, TextFormat {
            font_id: FontId::new(12.0, FontFamily::Name("icons".into())),
            color, ..Default::default()
        });
    }
    if !text.is_empty() {
        job.append(text, if glyph.is_empty() { 0.0 } else { 6.0 }, TextFormat {
            font_id: FontId::proportional(12.0), color, ..Default::default()
        });
    }
    job
}

pub fn button(ui: &mut Ui, glyph: &str, text: &str, color: Color32) -> Response {
    ui.add(Button::new(job(glyph, text, Color32::WHITE))
        .fill(color).stroke(Stroke::NONE).min_size(vec2(30.0, 30.0)))
}

pub fn secondary(ui: &mut Ui, glyph: &str, text: &str) -> Response {
    let fill = if ui.visuals().dark_mode { Color32::from_rgb(39, 39, 42) } else { Color32::from_rgb(241, 245, 249) };
    ui.add(Button::new(job(glyph, text, ui.visuals().text_color()))
        .fill(fill).stroke(Stroke::NONE).min_size(vec2(30.0, 30.0)))
}

pub fn text_button(ui: &mut Ui, glyph: &str, text: &str) -> Response {
    ui.add(Button::new(job(glyph, text, ui.visuals().text_color()))
        .fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(vec2(28.0, 28.0)))
}

pub fn input(ui: &mut Ui, value: &mut String) -> Response {
    ui.add_sized([ui.available_width(), 30.0], TextEdit::singleline(value)
        .margin(vec2(9.0, 7.0)).clip_text(true))
}

pub fn divider(ui: &mut Ui) {
    ui.add_space(7.0);
    ui.separator();
    ui.add_space(7.0);
}

pub fn panel<R>(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = Frame::none().fill(ui.visuals().panel_fill)
        .stroke(Stroke::new(1.0_f32, border(ui)))
        .rounding(6.0).inner_margin(13.0);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).strong());
        ui.add_space(6.0);
        content(ui)
    }).inner
}

pub fn collapsible<R>(ui: &mut Ui, id: &str, title: &str, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    Frame::none().fill(ui.visuals().panel_fill)
        .stroke(Stroke::new(1.0_f32, border(ui))).rounding(6.0).inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let state = collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.make_persistent_id(id), false);
            state.show_header(ui, |ui| {
                ui.label(RichText::new(title).strong());
                ui.allocate_space(vec2((ui.available_width() - 1.0).max(0.0), 16.0));
            }).body(|ui| {
                ui.add_space(5.0);
                content(ui)
            }).2.map(|inner| inner.inner)
        }).inner
}

pub fn tag(ui: &mut Ui, text: &str, running: bool) {
    let color = if running { GREEN } else { BLUE };
    Frame::none().fill(color.gamma_multiply(0.12)).rounding(4.0).inner_margin(vec2(5.0, 3.0))
        .show(ui, |ui| { ui.label(RichText::new(text).color(color).size(10.5).strong()); });
}
