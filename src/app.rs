use crate::{
    desktop::{self, Region},
    monitor::{Alert, Settings, Snapshot, Update, Watch},
};
use pulse_ui::{self as kit, Latest, Shell, eframe, egui::*, native};
use signal::{detector::Rule, ocr};
use std::{collections::VecDeque, sync::Arc, thread, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Picture,
    Text,
    Contains,
    Price,
    Color,
    Complete,
}

impl Mode {
    const ALL: [Self; 6] = [
        Self::Picture,
        Self::Text,
        Self::Contains,
        Self::Price,
        Self::Color,
        Self::Complete,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Picture => "Image changes",
            Self::Text => "Text changes",
            Self::Contains => "Text appears",
            Self::Price => "Number falls below",
            Self::Color => "Color or button appears",
            Self::Complete => "Progress completes",
        }
    }
}

struct Options {
    mode: Mode,
    needle: String,
    limit: f64,
    change: f32,
    color: [u8; 3],
    coverage: f32,
    tolerance: u8,
    language: String,
    interval: u64,
    confirmations: u8,
    cooldown: u64,
    minimize: bool,
    sound: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::Picture,
            needle: String::new(),
            limit: 500.,
            change: 3.,
            color: [40, 180, 95],
            coverage: 20.,
            tolerance: 32,
            language: String::new(),
            interval: 2,
            confirmations: 2,
            cooldown: 15,
            minimize: true,
            sound: true,
        }
    }
}

impl Options {
    fn rule(&self) -> Rule {
        match self.mode {
            Mode::Picture => Rule::Picture {
                changed_percent: self.change,
            },
            Mode::Text => Rule::Text,
            Mode::Contains => Rule::Contains(self.needle.clone()),
            Mode::Price => Rule::Below(self.limit),
            Mode::Color => Rule::Color {
                rgb: self.color,
                tolerance: self.tolerance,
                percent: self.coverage,
            },
            Mode::Complete => Rule::Complete,
        }
    }
}

type Selection = Arc<Latest<anyhow::Result<Option<Region>>>>;

pub struct Signal {
    shell: Shell,
    hwnd: isize,
    page: usize,
    options: Options,
    languages: Vec<String>,
    languages_rx: Arc<Latest<anyhow::Result<Vec<String>>>>,
    ocr_problem: String,
    picker: Option<Selection>,
    region: Option<Region>,
    consent: bool,
    watch: Option<Watch>,
    hotkey: Option<native::Hotkey>,
    paused: bool,
    covered: bool,
    preview: Option<(Snapshot, TextureHandle)>,
    history: VecDeque<Alert>,
    problem: String,
    forget: bool,
}

impl Signal {
    pub fn new(cc: &eframe::CreationContext<'_>, shell: Shell) -> Self {
        let languages_rx = Latest::new(&cc.egui_ctx);
        let result = languages_rx.clone();
        let check = thread::Builder::new()
            .name("OCR languages".into())
            .spawn(move || result.post(ocr::languages()));
        Self {
            shell,
            hwnd: native::window(cc),
            page: 0,
            options: Options::default(),
            languages: Vec::new(),
            languages_rx,
            ocr_problem: check.err().map(|e| e.to_string()).unwrap_or_default(),
            picker: None,
            region: None,
            consent: false,
            watch: None,
            hotkey: None,
            paused: false,
            covered: false,
            preview: None,
            history: VecDeque::new(),
            problem: String::new(),
            forget: false,
        }
    }

    fn pick(&mut self, ctx: &Context) {
        if self.watch.is_some() || self.picker.is_some() {
            return;
        }
        self.problem.clear();
        let output = Latest::new(ctx);
        let result = output.clone();
        let hwnd = self.hwnd;
        match thread::Builder::new()
            .name("Select region".into())
            .spawn(move || {
                let selected = desktop::pick(hwnd);
                native::activate(hwnd);
                result.post(selected);
            }) {
            Ok(_) => self.picker = Some(output),
            Err(e) => self.problem = format!("Cannot open picker: {e}"),
        }
    }

    fn ready(&self) -> bool {
        self.picker.is_none()
            && self.watch.is_none()
            && self.consent
            && self.region.is_some()
            && (self.options.mode != Mode::Contains || !self.options.needle.trim().is_empty())
            && (!self.options.rule().uses_ocr() || self.ocr_problem.is_empty())
    }

    fn start(&mut self, ctx: &Context, once: bool) {
        let Some(region) = self.region.filter(|_| self.ready()) else {
            return;
        };
        self.problem.clear();
        self.preview = None;
        self.paused = false;
        self.covered = false;
        let o = &self.options;
        let settings = Settings {
            region,
            rule: o.rule(),
            language: o.language.clone(),
            interval: o.interval,
            confirmations: o.confirmations,
            cooldown: o.cooldown,
            sound: o.sound,
            minimize: o.minimize,
        };
        match Watch::start(ctx, self.hwnd, settings, once, self.history.clone()) {
            Err(e) => self.problem = format!("Unable to start: {e:#}"),
            Ok(watch) => {
                self.watch = Some(watch);
                if !once {
                    match native::Hotkey::register(
                        ctx,
                        self.hwnd,
                        native::MOD_CONTROL | native::MOD_ALT,
                        b'P' as u32,
                    ) {
                        Ok(hotkey) => self.hotkey = Some(hotkey),
                        Err(e) => {
                            self.problem = format!(
                                "Ctrl+Alt+P unavailable ({e}). Reopen Signal on the taskbar to pause."
                            )
                        }
                    }
                }
            }
        }
    }

    fn pause(&mut self) {
        if let Some(watch) = &self.watch {
            watch.stop();
            self.paused = !watch.once;
            self.hotkey = None;
            self.covered = false;
        }
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(result) = self.languages_rx.take() {
            match result {
                Ok(tags) => self.languages = tags,
                Err(e) => self.ocr_problem = format!("{e:#}"),
            }
        }
        if let Some(result) = self.picker.as_ref().and_then(|p| p.take()) {
            self.picker = None;
            match result {
                Ok(Some(region)) => {
                    self.region = Some(region);
                    self.preview = None;
                    self.consent = false;
                    self.paused = false;
                }
                Ok(None) => self.shell.notice("Selection cancelled"),
                Err(e) => self.problem = format!("{e:#}"),
            }
        }
        if self.hotkey.as_ref().and_then(|h| h.take()).is_some() {
            self.pause();
        }
        let Some(watch) = &mut self.watch else { return };
        ctx.request_repaint_after(Duration::from_millis(300));
        let finished = watch.finished();
        if self.consent
            && let Some(history) = watch.alerts.take()
        {
            if let Some(new) = history.front() {
                self.shell.notice(new.summary.clone());
            }
            self.history = history;
        }
        if !watch.stopping()
            && let Some(update) = watch.updates.take()
        {
            match update {
                Update::Covered => self.covered = true,
                Update::Sample(snapshot) => {
                    self.covered = false;
                    let texture = ctx.load_texture(
                        "selected region",
                        snapshot.image.clone(),
                        TextureOptions::NEAREST,
                    );
                    self.preview = Some((snapshot, texture));
                }
            }
        }
        if let Some(result) = finished {
            if let Err(e) = result {
                self.problem = format!("Stopped: {e:#}");
                self.consent = false;
                self.preview = None;
            }
            self.watch = None;
            self.hotkey = None;
            self.covered = false;
        }
    }

    fn heading(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let title = ["Screen watch", "Alert history", "Privacy & controls"][self.page];
        kit::header(ui, title, |ui| {
            if let Some(watch) = &self.watch {
                let label = if watch.stopping() {
                    "Stopping…"
                } else if watch.once {
                    "Cancel"
                } else {
                    "Pause watch"
                };
                if kit::primary(ui, t, label).clicked() {
                    self.pause();
                }
                kit::badge(ui, t, if self.covered { "Obstructed" } else { "Active" });
            } else if self.page == 0 {
                let label = if self.paused {
                    "Resume watch"
                } else {
                    "Start watch"
                };
                if ui
                    .add_enabled_ui(self.ready(), |ui| kit::primary(ui, t, label))
                    .inner
                    .clicked()
                {
                    self.start(ui.ctx(), false);
                }
                if ui
                    .add_enabled(self.ready(), Button::new("Preview once"))
                    .clicked()
                {
                    self.start(ui.ctx(), true);
                }
                kit::badge(ui, t, if self.paused { "Paused" } else { "Off" });
            } else if ui.button("Back to watch").clicked() {
                self.page = 0;
            }
        });
        if !self.problem.is_empty() {
            ui.colored_label(t.danger, &self.problem);
        }
        if self.covered {
            ui.colored_label(
                t.warning,
                "Capture suspended: move Signal away from the region or minimize it.",
            );
        }
        if self.hotkey.is_some() {
            ui.label(kit::small(
                t,
                "Ctrl+Alt+P pauses capture anywhere. Reopen Signal from the taskbar to resume.",
            ));
        }
    }

    fn selection(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        ui.scope(|ui| {
            ui.horizontal(|ui| {
                ui.label(kit::section("1   Screen region"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if self.region.is_some() {
                        "Change"
                    } else {
                        "Pick region"
                    };
                    if kit::primary(ui, t, label)
                        .on_hover_text("Drag a rectangle on a display  (Ctrl+R)")
                        .clicked()
                    {
                        self.pick(ui.ctx());
                    }
                });
            });
            if let Some(region) = self.region {
                ui.monospace(region.label());
            } else {
                ui.label(kit::small(t, "Drag around the item on one display. Esc cancels. Picking alone reads no pixels."));
            }
            if ui
                .add_enabled(
                    self.region.is_some(),
                    Checkbox::new(
                        &mut self.consent,
                        "Allow local capture of this region for this session",
                    ),
                )
                .changed()
                && !self.consent
            {
                self.preview = None;
            }
            ui.label(kit::small(t, "Only Preview and Start read pixels. Anything covering the region will be visible. No uploads or saved screenshots."));
        });
    }

    fn rules(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let o = &mut self.options;
        ui.scope(|ui| {
            ui.horizontal(|ui| ui.label(kit::section("2   Alert when")));
            ComboBox::from_id_salt("mode")
                .width(ui.available_width())
                .selected_text(o.mode.label())
                .show_ui(ui, |ui| {
                    for mode in Mode::ALL {
                        ui.selectable_value(&mut o.mode, mode, mode.label());
                    }
                });
            let help = match o.mode {
                Mode::Picture => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Changed area");
                        ui.add(
                            DragValue::new(&mut o.change)
                                .speed(0.2)
                                .range(0.1..=100.)
                                .suffix("%"),
                        );
                    });
                    "Compares with the starting image, then the last alert. Ignore clocks and animated areas."
                }
                Mode::Text => {
                    "Matches repeated changes to readable text, ignoring case, whitespace and blank readings."
                }
                Mode::Contains => {
                    ui.add(
                        TextEdit::singleline(&mut o.needle)
                            .hint_text("e.g. Add to cart")
                            .desired_width(f32::INFINITY),
                    );
                    "Alerts when this phrase is visible. Matching ignores capitalization."
                }
                Mode::Price => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Strictly below");
                        ui.add(
                            DragValue::new(&mut o.limit)
                                .fixed_decimals(2)
                                .speed(0.5)
                                .range(-1e12..=1e12),
                        );
                    });
                    "Select just the price or number, e.g. $499.95. Multiple numbers are ignored."
                }
                Mode::Color => {
                    ui.horizontal_wrapped(|ui| {
                        ui.color_edit_button_srgb(&mut o.color);
                        ui.monospace(format!(
                            "#{:02X}{:02X}{:02X}",
                            o.color[0], o.color[1], o.color[2]
                        ));
                        ui.label("Tolerance");
                        ui.add(DragValue::new(&mut o.tolerance).range(0..=150));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Minimum area");
                        ui.add(
                            DragValue::new(&mut o.coverage)
                                .speed(0.5)
                                .range(0.1..=100.)
                                .suffix("%"),
                        );
                    });
                    "Pick the enabled button color or click a preview pixel. For a progress bar, select its track and use 98% fill."
                }
                Mode::Complete => {
                    "Select a percentage reaching 100%, or a standalone Done, Complete, Completed or Finished label."
                }
            };
            ui.label(kit::small(t, help));
            if o.rule().uses_ocr() {
                ComboBox::from_id_salt("ocr")
                    .selected_text(if o.language.is_empty() {
                        "Windows default"
                    } else {
                        &o.language
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut o.language, String::new(), "Windows default");
                        for tag in &self.languages {
                            ui.selectable_value(&mut o.language, tag.clone(), tag);
                        }
                    });
                if !self.ocr_problem.is_empty() {
                    ui.colored_label(t.danger, &self.ocr_problem);
                }
            }
        });
    }

    fn pacing(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        let o = &mut self.options;
        ui.scope(|ui| {
            ui.horizontal(|ui| ui.label(kit::section("3   Timing & alerts")));
            ui.horizontal_wrapped(|ui| {
                ui.label("Every");
                ui.add(DragValue::new(&mut o.interval).range(1..=300).suffix(" s"));
                ui.label("Confirm");
                ui.add(
                    DragValue::new(&mut o.confirmations)
                        .range(1..=10)
                        .suffix(" ×"),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Cooldown");
                ui.add(DragValue::new(&mut o.cooldown).range(0..=3600).suffix(" s"));
            });
            ui.label(kit::small(
                t,
                "Require consecutive matches. A condition must clear before it can fire again.",
            ));
            ui.checkbox(&mut o.minimize, "Minimize on start");
            ui.checkbox(&mut o.sound, "Play Windows alert sound");
        });
    }

    fn live(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        ui.scope(|ui| {
            ui.horizontal(|ui| ui.label(kit::section("Latest reading")));
            let Some((sample, texture)) = &self.preview else {
                ui.vertical_centered(|ui| {
                    ui.add_space(15.);
                    if self.watch.is_some() {
                        ui.spinner();
                        ui.label("Waiting for the first reading");
                    } else {
                        ui.label(RichText::new("\u{e7c8}").font(kit::symbol(30.)).color(t.accent));
                        ui.label(kit::small(t, "Preview once to check the crop or choose a color. Signal minimizes briefly."));
                    }
                    ui.add_space(15.);
                });
                return;
            };
            let size = texture.size_vec2();
            let scaled = size * (ui.available_width() / size.x).min(155. / size.y).min(3.);
            let can_pick = self.options.mode == Mode::Color && self.watch.is_none();
            let response = ui.add(
                Image::from_texture(texture)
                    .fit_to_exact_size(scaled)
                    .sense(Sense::click()),
            );
            if can_pick
                && response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                let at = (pos - response.rect.min) / response.rect.size();
                let x = ((at.x * size.x) as usize).min(sample.image.width() - 1);
                let y = ((at.y * size.y) as usize).min(sample.image.height() - 1);
                let pixel = sample.image[(x, y)];
                self.options.color = [pixel.r(), pixel.g(), pixel.b()];
                self.shell.notice("Target color updated");
            }
            if can_pick {
                response.on_hover_cursor(CursorIcon::Crosshair);
            }
            ui.label(
                RichText::new(&sample.value)
                    .color(t.accent)
                    .font(kit::bold(17.)),
            );
            ui.label(kit::small(
                t,
                format!(
                    "{}   •   #{}   {}",
                    sample.clock, sample.count, sample.language
                ),
            ));
            ui.label(&sample.status);
            if !sample.text.is_empty() {
                ui.add(Label::new(&sample.text).wrap().selectable(true))
                    .context_menu(|ui| {
                        if ui.button("Copy recognized text").clicked() {
                            ui.ctx().copy_text(sample.text.clone());
                            ui.close();
                        }
                    });
            }
        });
    }

    fn history(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        if self.history.is_empty() {
            kit::empty(
                ui,
                t,
                "\u{e7f4}",
                "No alerts this session",
                "Alerts stay here until you forget the watch or close Signal.",
            );
            return;
        }
        ui.label(kit::small(
            t,
            "Most recent first • up to 50 alerts kept in memory",
        ));
        for item in &self.history {
            let detail = format!("{}   •   {}", item.clock, item.detail);
            kit::item(ui, t, &item.summary, &detail, false).context_menu(|ui| {
                if ui.button("Copy alert").clicked() {
                    ui.ctx().copy_text(format!("{}  {detail}", item.summary));
                    ui.close();
                }
            });
            if !item.notified {
                ui.colored_label(t.warning, "Windows could not display this notification. Check taskbar and notification settings.");
            }
        }
    }

    fn privacy(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        kit::panel(ui, t, |ui| {
            ui.label(kit::section("Your desktop stays on this device"));
            ui.label("Signal watches a fixed rectangle, not a particular window. Keep the target visible; moving it does not move your selection. Protected content may appear black.");
            ui.label("Only an explicitly approved preview or watch reads pixels. OCR uses installed Windows languages. Pausing keeps the last reading in memory; resuming takes a new baseline.");
            ui.label("Windows notifications contain the rule description only, never recognized text or screenshots. Windows may keep that notification or suppress it during Do not disturb.");
            ui.label("No cloud service, recording, automatic startup or background service. Closing Signal stops the watch. Only appearance settings and the app lock use local storage.");
            if ui
                .add_enabled(
                    self.region.is_some() || !self.history.is_empty(),
                    Button::new("Forget watch & readings…"),
                )
                .clicked()
            {
                self.pause();
                self.forget = true;
            }
        });
        kit::panel(ui, t, |ui| {
            ui.label(kit::section("Keyboard"));
            for (keys, action) in [
                ("Ctrl+R", "Pick a region while off"),
                ("Esc", "Cancel selection"),
                ("Ctrl+Enter", "Start an approved watch"),
                ("Ctrl+Alt+P", "Pause from any app while watching"),
                ("Ctrl+B", "Toggle the sidebar"),
            ] {
                kit::property(ui, t, keys, action);
            }
        });
    }
}

impl eframe::App for Signal {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        self.shell.nav(
            ctx,
            &mut self.page,
            &[
                ("\u{e7c8}", "Watch"),
                ("\u{e7f4}", "Alerts"),
                ("\u{e72e}", "Privacy"),
            ],
            "Ctrl+R   Pick region",
        );
        let t = self.shell.t;
        if !self.forget && self.page == 0 && self.watch.is_none() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::R)) {
                self.pick(ctx);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter)) {
                self.start(ctx, false);
            }
        }
        kit::body(t).show(ctx, |ui| {
            self.heading(ui);
            ScrollArea::vertical()
                .id_salt(("page", self.page))
                .show(ui, |ui| match self.page {
                    0 => {
                        let editable = self.watch.is_none() && self.picker.is_none();
                        kit::card_row(ui, t, 2, |columns| {
                            columns[0].add_enabled_ui(editable, |ui| self.selection(ui));
                            self.live(columns[1]);
                        });
                        kit::card_row(ui, t, 2, |columns| {
                            columns[0].add_enabled_ui(editable, |ui| self.rules(ui));
                            columns[1].add_enabled_ui(editable, |ui| self.pacing(ui));
                        });
                        if let Some(alert) = self.history.front()
                            && kit::item(
                                ui,
                                t,
                                &alert.summary,
                                &format!("{}   •   View alert history", alert.clock),
                                false,
                            )
                            .clicked()
                        {
                            self.page = 1;
                        }
                    }
                    1 => self.history(ui),
                    _ => self.privacy(ui),
                });
        });
        if self.forget
            && kit::dialog(ctx, t, "Forget this watch?", |ui| {
                ui.label("Remove the selection, consent, rule, preview and alert history from this session. This cannot be undone.");
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        return true;
                    }
                    if ui
                        .button(RichText::new("Forget watch").color(t.danger))
                        .clicked()
                    {
                        self.options = Options::default();
                        self.region = None;
                        self.consent = false;
                        self.preview = None;
                        self.history.clear();
                        self.problem.clear();
                        self.paused = false;
                        self.page = 0;
                        return true;
                    }
                    false
                })
                .inner
            })
        {
            self.forget = false;
        }
        self.shell.finish(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_rows_remeasure_in_one_pass_and_leave_unused_cells_empty() {
        let ctx = Context::default();
        let t = kit::Palette::new(false, "Signal");
        for (width, tall) in [(856., 0), (712., 1), (856., 1)] {
            let mut visits = 0;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 720.))),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    kit::card_row(ui, t, 2, |cells| {
                        for (i, cell) in cells.iter_mut().enumerate() {
                            visits += 1;
                            cell.add_enabled_ui(i == 1, |ui| {
                                ui.label("Watch");
                                if i == tall {
                                    ui.add(
                                        Label::new("A longer reading that wraps. ".repeat(16))
                                            .wrap(),
                                    );
                                }
                            });
                        }
                    });
                    kit::card_row(ui, t, 2, |cells| {
                        cells[0].label("Alert when");
                        cells[1].label("Timing");
                        cells[1].label("Cooldown");
                    });
                    kit::card_row(ui, t, 2, |cells| {
                        cells[0].label("Last item");
                    });
                });
            });
            let cards: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Rect(r) if r.fill == t.panel && r.stroke.color == t.line => Some(r.rect),
                    _ => None,
                })
                .collect();
            assert_eq!(visits, 2);
            assert_eq!(cards.len(), 5);
            for row in cards.as_chunks::<2>().0 {
                assert_eq!(row[0].y_range(), row[1].y_range());
                assert!(row[0].right() < row[1].left());
            }
            assert!(cards[0].height() > cards[2].height());
            assert!(cards[0].bottom() < cards[2].top());
            assert!(cards[2].bottom() < cards[4].top());
            assert_eq!(cards[0].x_range(), cards[4].x_range());
        }
    }
}
