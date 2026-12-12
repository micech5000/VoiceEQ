use crate::audio::{self, Command, Devices, Event, Session};
use crate::dsp::Controls;
use crate::library;
use crate::mp3::Playback;
use eframe::egui::{self, *};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

const BG: Color32 = Color32::from_rgb(17, 18, 21);
const PANEL: Color32 = Color32::from_rgb(27, 29, 34);
const TILE: Color32 = Color32::from_rgb(39, 42, 49);
const LINE: Color32 = Color32::from_rgb(56, 59, 66);
const WHITE: Color32 = Color32::from_rgb(243, 244, 246);
const MUTED: Color32 = Color32::from_rgb(164, 170, 182);
const ORANGE: Color32 = Color32::from_rgb(255, 115, 55);
const DARK_ORANGE: Color32 = Color32::from_rgb(65, 40, 31);
const GREEN: Color32 = Color32::from_rgb(107, 218, 172);

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    mic: String,
    controls: Controls,
    files: Vec<PathBuf>,
}

pub struct VoiceApp {
    library: PathBuf,
    settings: Settings,
    devices: Devices,
    session: Option<Session>,
    live: bool,
    playing: Option<PathBuf>,
    play_id: u64,
    peak: f32,
    error: Option<String>,
}

impl VoiceApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        fonts(&cc.egui_ctx);
        cc.egui_ctx.set_theme(Theme::Dark);
        let mut visuals = Visuals::dark();
        visuals.selection.bg_fill = DARK_ORANGE;
        visuals.override_text_color = Some(WHITE);
        visuals.widgets.inactive.weak_bg_fill = TILE;
        visuals.window_fill = PANEL;
        cc.egui_ctx.set_visuals_of(Theme::Dark, visuals);
        let settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, "settings"))
            .unwrap_or_default();
        let library = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| eframe::storage_dir("VoiceEQ"))
            .unwrap_or_default()
            .join("VoiceEQ")
            .join("Sounds");
        let mut app = Self {
            library,
            settings,
            devices: Devices::default(),
            session: None,
            live: false,
            playing: None,
            play_id: 0,
            peak: 0.0,
            error: None,
        };
        app.refresh();
        if let Err(err) = library::restore(&app.library, &mut app.settings.files) {
            app.error = Some(format!("Библиотека MP3: {err}"));
        }
        app
    }

    fn refresh(&mut self) {
        self.error = None;
        match audio::devices() {
            Ok(devices) => {
                self.devices = devices;
                if self.settings.mic.is_empty() {
                    let mics = &self.devices.mics;
                    if let Some((id, _)) = mics
                        .iter()
                        .find(|(id, _)| Some(id) == self.devices.default_mic.as_ref())
                        .or_else(|| mics.first())
                    {
                        self.settings.mic.clone_from(id);
                    }
                }
            }
            Err(err) => self.error = Some(format!("Ошибка устройств: {err}")),
        }
    }

    fn send(&self, command: Command) {
        if let Some(session) = &self.session {
            let _ = session.commands.send(command);
        }
    }

    fn stop(&mut self) {
        self.session = None;
        self.live = false;
        self.playing = None;
        self.peak = 0.0;
    }

    fn events(&mut self, ctx: &Context) {
        let Some(session) = &self.session else { return };
        ctx.request_repaint_after(Duration::from_millis(32));
        self.peak = (self.peak * 0.90).max(session.take_peak());
        loop {
            match session.events.try_recv() {
                Ok(Event::Ready) => self.live = true,
                Ok(Event::Finished(id, error)) if id == self.play_id => {
                    self.playing = None;
                    self.error = error;
                }
                Ok(Event::Finished(..)) => {}
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                other => {
                    self.error = Some(match other {
                        Ok(Event::Failed(message)) => message,
                        _ => "Прервано соединение с аудиоустройством".into(),
                    });
                    self.stop();
                    break;
                }
            }
        }
    }

    fn import(&mut self, files: Vec<PathBuf>) {
        for path in files {
            match library::import(&self.library, &path) {
                Ok(copy) => {
                    if !self.settings.files.contains(&copy) {
                        self.settings.files.push(copy);
                    }
                }
                Err(error) => self.error = Some(format!("{} — {error}", path.display())),
            }
        }
    }

    fn choose_files(&mut self) {
        if let Some(files) = rfd::FileDialog::new()
            .add_filter("MP3", &["mp3"])
            .pick_files()
        {
            self.import(files);
        }
    }

    fn header(&mut self, ui: &mut Ui, width: f32) {
        let p = ui.painter().clone();
        for (i, h) in [10., 21., 34., 17., 25., 11.].into_iter().enumerate() {
            let x = 30. + i as f32 * 6.;
            p.rect_filled(rect(x, 41. - h / 2., 4., h), 2., ORANGE);
        }
        label(&p, pos2(77., 40.), "VoiceEQ", 28., WHITE, true);
        let status = if self.live {
            "Передача идёт"
        } else if self.session.is_some() {
            "Подключение…"
        } else {
            "Остановлено"
        };
        p.circle_filled(
            pos2(width - 325., 41.),
            4.,
            if self.live { GREEN } else { MUTED },
        );
        label(&p, pos2(width - 312., 41.), status, 15., MUTED, false);
        let running = self.session.is_some();
        let mic = self
            .devices
            .mics
            .iter()
            .find(|(id, _)| id == &self.settings.mic);
        let can_start = mic.is_some() && self.devices.cable.is_some();
        let start = button(
            ui,
            rect(width - 182., 20., 154., 42.),
            "power",
            if running {
                "Остановить"
            } else {
                "Запустить"
            },
            if running {
                TILE
            } else if can_start {
                ORANGE
            } else {
                LINE
            },
        );
        if start.clicked() {
            if running {
                self.stop();
            } else if let Some(cable) = self.devices.cable.clone().filter(|_| can_start) {
                self.error = None;
                self.session = Some(audio::start(
                    self.settings.mic.clone(),
                    cable,
                    self.settings.controls,
                ));
                ui.ctx().request_repaint();
            } else {
                self.refresh();
            }
        }
        p.hline(0.0..=width, 81., Stroke::new(1.0f32, LINE));
        label(&p, pos2(28., 122.), "Микрофон", 15., MUTED, false);
        let mic_name = self
            .devices
            .mics
            .iter()
            .find(|(id, _)| id == &self.settings.mic)
            .map(|(_, name)| name.as_str())
            .unwrap_or("Выберите микрофон");
        let bounds = rect(121., 103., width - 526., 38.);
        ui.scope_builder(UiBuilder::new().max_rect(bounds), |ui| {
            ui.spacing_mut().interact_size.y = 36.;
            ui.add_enabled_ui(!running, |ui| {
                ComboBox::from_id_salt("mics")
                    .width(bounds.width())
                    .truncate()
                    .selected_text(RichText::new(mic_name).size(15.))
                    .show_ui(ui, |ui| {
                        for (id, name) in &self.devices.mics {
                            ui.selectable_value(&mut self.settings.mic, id.clone(), name);
                        }
                    });
            });
        });
        if !running
            && button(
                ui,
                rect(width - 395., 103., 100., 36.),
                "refresh",
                "Обновить",
                TILE,
            )
            .clicked()
        {
            self.refresh();
        }
        label(&p, pos2(width - 265., 122.), "Выход", 15., MUTED, false);
        if self.devices.cable.is_some() {
            label(
                &p,
                pos2(width - 199., 122.),
                "CABLE Input",
                16.,
                WHITE,
                true,
            );
        } else {
            ui.put(
                rect(width - 205., 102., 180., 38.),
                Hyperlink::from_label_and_url("Установить VB-CABLE", "https://vb-audio.com/Cable/"),
            );
        }
    }

    fn voice(&mut self, ui: &mut Ui, panel: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(panel, 15., PANEL);
        let x = panel.left() + 22.;
        let w = panel.width() - 44.;
        let y = panel.top();
        label(&p, pos2(x, y + 36.), "Голос", 21., WHITE, true);
        let controls = &mut self.settings.controls;
        let old = *controls;
        let strip = rect(x, y + 65., w, 44.);
        p.rect_filled(strip, 10., BG);
        for (i, name) in ["Обычный", "Пердящий"].into_iter().enumerate() {
            let selected = controls.effect == (i == 1);
            let area = rect(
                x + 4. + i as f32 * (w - 8.) / 2.,
                y + 69.,
                (w - 8.) / 2.,
                36.,
            );
            if button(ui, area, name, name, if selected { ORANGE } else { BG }).clicked() {
                controls.effect = i == 1;
            }
        }
        let center = pos2(
            panel.center().x,
            (strip.bottom() + panel.bottom() - 84.) / 2. + 5.,
        );
        dial(ui, center, &mut controls.drive, controls.effect);
        slider(
            ui,
            rect(x, panel.bottom() - 77., w, 50.),
            "Усиление голоса",
            &mut controls.voice,
        );
        if old != *controls {
            self.send(Command::Update(self.settings.controls));
        }
    }

    fn sounds(&mut self, ui: &mut Ui, panel: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(panel, 15., PANEL);
        let x = panel.left() + 22.;
        let w = panel.width() - 44.;
        let y = panel.top();
        label(&p, pos2(x, y + 36.), "Звуки", 21., WHITE, true);
        if button(
            ui,
            rect(x + w - 102., y + 17., 102., 38.),
            "add",
            "+  MP3",
            TILE,
        )
        .clicked()
        {
            self.choose_files();
        }
        let list = Rect::from_min_max(pos2(x, y + 70.), pos2(x + w, panel.bottom() - 135.));
        if self.settings.files.is_empty() {
            let drop = ui
                .interact(list, ui.id().with("drop"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            p.rect(
                list,
                10.,
                if drop.hovered() { TILE } else { PANEL },
                Stroke::new(1.0f32, LINE),
                StrokeKind::Inside,
            );
            let c = list.center();
            p.circle_filled(c - vec2(0., 25.), 22., DARK_ORANGE);
            p.text(
                c - vec2(0., 26.),
                Align2::CENTER_CENTER,
                "+",
                bold(26.),
                ORANGE,
            );
            p.text(
                c + vec2(0., 18.),
                Align2::CENTER_CENTER,
                "Добавить звуки",
                bold(17.),
                WHITE,
            );
            p.text(
                c + vec2(0., 43.),
                Align2::CENTER_CENTER,
                "Перетащите MP3 сюда или нажмите",
                FontId::proportional(14.),
                MUTED,
            );
            if drop.clicked() {
                self.choose_files();
            }
        } else {
            let mut play = None;
            let mut remove = None;
            let mut child = ui.new_child(UiBuilder::new().max_rect(list));
            child.set_clip_rect(list);
            ScrollArea::vertical()
                .id_salt("pads")
                .auto_shrink([false, false])
                .show(&mut child, |ui| {
                    let width = (ui.available_width() - 12.) / 2.;
                    ui.spacing_mut().item_spacing.y = 10.;
                    for row in self.settings.files.chunks(2) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.;
                            for path in row {
                                let (area, response) =
                                    ui.allocate_exact_size(vec2(width, 60.), Sense::click());
                                let active = self.playing.as_ref() == Some(path);
                                let p = ui.painter();
                                let fill = if active {
                                    DARK_ORANGE
                                } else if response.hovered() {
                                    LINE
                                } else {
                                    TILE
                                };
                                p.rect_filled(area, 10., fill);
                                if active {
                                    p.rect_stroke(
                                        area,
                                        10.,
                                        Stroke::new(1.0f32, ORANGE),
                                        StrokeKind::Inside,
                                    );
                                }
                                let c = area.left_center() + vec2(23., 0.);
                                p.add(Shape::convex_polygon(
                                    vec![c + vec2(-4., -7.), c + vec2(7., 0.), c + vec2(-4., 7.)],
                                    if active { ORANGE } else { WHITE },
                                    Stroke::NONE,
                                ));
                                let text = p.with_clip_rect(
                                    p.clip_rect().intersect(area.shrink2(vec2(40., 0.))),
                                );
                                label(&text, c + vec2(17., 0.), &filename(path), 15., WHITE, true);
                                if response.clicked() {
                                    play = Some(path.clone());
                                }
                                response
                                    .clone()
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "{}\nПКМ — убрать с панели",
                                        path.display()
                                    ));
                                response.context_menu(|ui| {
                                    if ui.button("Убрать с панели").clicked() {
                                        remove = Some(path.clone());
                                        ui.close();
                                    }
                                });
                            }
                        });
                    }
                });
            if let Some(path) = play {
                if self.live {
                    self.play_id += 1;
                    self.error = None;
                    self.send(Command::Sound(Some(Playback::start(
                        self.play_id,
                        path.clone(),
                    ))));
                    self.playing = Some(path);
                } else {
                    self.error = Some("Сначала запустите передачу в микрофон".into());
                }
            }
            if let Some(path) = remove {
                if self.playing.as_ref() == Some(&path) {
                    self.stop_sound();
                }
                match library::hide(&self.library, &path) {
                    Ok(()) => self.settings.files.retain(|p| p != &path),
                    Err(error) => self.error = Some(format!("Ошибка библиотеки: {error}")),
                }
            }
        }
        let baseline = panel.bottom() - 109.;
        if let Some(path) = &self.playing {
            let clipped = p.with_clip_rect(rect(x, baseline - 17., w - 100., 34.));
            label(
                &clipped,
                pos2(x, baseline),
                &format!("Играет   {}", filename(path)),
                15.,
                ORANGE,
                true,
            );
            if button(
                ui,
                rect(x + w - 84., baseline - 17., 84., 34.),
                "stop",
                "Стоп",
                TILE,
            )
            .clicked()
            {
                self.stop_sound();
            }
        }
        let old = self.settings.controls.sound;
        slider(
            ui,
            rect(x, panel.bottom() - 77., w, 50.),
            "Усиление MP3",
            &mut self.settings.controls.sound,
        );
        if old != self.settings.controls.sound {
            self.send(Command::Update(self.settings.controls));
        }
    }

    fn stop_sound(&mut self) {
        self.play_id += 1;
        self.send(Command::Sound(None));
        self.playing = None;
    }
}

impl eframe::App for VoiceApp {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.events(ctx);
        let files = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        self.import(files);
        CentralPanel::default()
            .frame(Frame::NONE.fill(BG))
            .show(ctx, |ui| {
                let width = ui.max_rect().width();
                let height = ui.max_rect().height();
                self.header(ui, width);
                let left = (width * 0.39).clamp(345., 460.);
                self.voice(ui, rect(28., 163., left, height - 245.));
                self.sounds(
                    ui,
                    rect(left + 44., 163., width - left - 72., height - 245.),
                );
                meter(ui.painter(), width, height - 41., self.peak);
                if self.error.is_none() && self.session.is_none() {
                    let message = if self.devices.cable.is_none() {
                        Some("Установите VB-CABLE и перезагрузите ПК")
                    } else if self.devices.mics.is_empty() {
                        Some("Подключите микрофон и нажмите «Обновить»")
                    } else if !self
                        .devices
                        .mics
                        .iter()
                        .any(|(id, _)| id == &self.settings.mic)
                    {
                        Some("Выберите доступный микрофон")
                    } else {
                        None
                    };
                    if let Some(text) = message {
                        label(ui.painter(), pos2(192., 41.), text, 14., ORANGE, false);
                    }
                }
            });
        if let Some(error) = &self.error {
            let mut dismiss = false;
            egui::Window::new("VoiceEQ")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .default_width(360.)
                .show(ctx, |ui| {
                    ui.add_space(8.);
                    ui.label(error);
                    ui.add_space(10.);
                    dismiss = ui.button("Понятно").clicked();
                });
            if dismiss {
                self.error = None;
            }
        }
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "settings", &self.settings);
    }
    fn auto_save_interval(&self) -> Duration {
        Duration::from_secs(5)
    }
}

fn filename(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn fonts(ctx: &Context) {
    let mut defs = FontDefinitions::default();
    let mut regular = defs.families[&FontFamily::Proportional].clone();
    let mut bold = regular.clone();
    let folder = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()))
        .join("Fonts");
    for (name, family) in [("segoeui.ttf", &mut regular), ("seguisb.ttf", &mut bold)] {
        if let Ok(bytes) = std::fs::read(folder.join(name)) {
            defs.font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            family.insert(0, name.into());
        }
    }
    defs.families.insert(FontFamily::Proportional, regular);
    defs.families
        .insert(FontFamily::Name("strong".into()), bold);
    ctx.set_fonts(defs);
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn label(p: &Painter, at: Pos2, text: &str, size: f32, color: Color32, strong: bool) {
    let font = if strong {
        bold(size)
    } else {
        FontId::proportional(size)
    };
    p.text(at, Align2::LEFT_CENTER, text, font, color);
}

fn button(ui: &mut Ui, area: Rect, id: &str, text: &str, fill: Color32) -> Response {
    let response = ui
        .interact(area, ui.id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let background = if response.hovered() {
        fill.gamma_multiply(1.19)
    } else {
        fill
    };
    ui.painter().rect_filled(area, 8., background);
    let ink = if fill == ORANGE { BG } else { WHITE };
    ui.painter()
        .text(area.center(), Align2::CENTER_CENTER, text, bold(15.), ink);
    response
}

fn slider(ui: &mut Ui, area: Rect, name: &str, value: &mut f32) {
    let hit = Rect::from_center_size(
        area.left_bottom() + vec2(area.width() / 2., -8.),
        vec2(area.width(), 28.),
    );
    let response = ui
        .interact(hit, ui.id().with(name), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    let x_range = hit.shrink(7.).x_range();
    if let Some(pos) = response.interact_pointer_pos() {
        let t = remap_clamp(pos.x, x_range, 0.0..=1.0);
        let db = if t <= 0.8 {
            t * 75.0 - 36.0
        } else {
            24.0 + (t - 0.8) * 580.0
        };
        *value = if t < 0.01 {
            0.0
        } else {
            10.0_f32.powf(db.round() / 20.0)
        };
    }
    if response.double_clicked() {
        *value = 1.0;
    }
    let response = response.on_hover_text(
        "Двойной щелчок — 0 дБ. Край слева — выкл. Сильное усиление добавляет шум и искажения.",
    );
    let db = 20.0 * value.max(1e-7).log10();
    let t = if db <= 24.0 {
        (db + 36.0) / 75.0
    } else {
        0.8 + (db - 24.0) / 580.0
    };
    let readout = if *value == 0.0 {
        "Выкл.".to_owned()
    } else {
        format!("{db:+.0} дБ")
    };
    let p = ui.painter();
    let unity = lerp(x_range, 0.48);
    p.vline(
        unity,
        hit.center().y - 7.0..=hit.center().y + 7.0,
        Stroke::new(1.0f32, MUTED),
    );

    label(p, area.left_top() + vec2(0., 10.), name, 15., WHITE, false);
    p.text(
        area.right_top() + vec2(0., 10.),
        Align2::RIGHT_CENTER,
        readout,
        bold(15.),
        MUTED,
    );
    let thumb = pos2(lerp(x_range, t.clamp(0.0, 1.0)), hit.center().y);
    p.rect_filled(rect(area.left(), thumb.y - 2.5, area.width(), 5.), 3., LINE);
    p.rect_filled(
        rect(area.left(), thumb.y - 2.5, thumb.x - area.left(), 5.),
        3.,
        ORANGE,
    );
    p.circle_filled(thumb, if response.hovered() { 9. } else { 7. }, WHITE);
}

fn dial(ui: &mut Ui, center: Pos2, drive: &mut f32, enabled: bool) {
    let angle = |t: f32| std::f32::consts::PI * (0.75 + 1.5 * t);
    let dir = |t: f32| Vec2::angled(angle(t));
    if enabled {
        let response = ui
            .interact(
                Rect::from_center_size(center, vec2(168., 148.)),
                ui.id().with("drive"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeVertical)
            .on_hover_text("Тяните вверх или вниз. Можно нажать на шкалу.");
        if response.dragged() {
            *drive = (*drive - response.drag_delta().y / 155.).clamp(0., 1.);
        } else if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let v = pos - center;
            if v.length() > 41. {
                let t = (v.angle() - angle(0.)).rem_euclid(std::f32::consts::TAU)
                    / (angle(1.) - angle(0.));
                *drive = if t > 7. / 6. { 0. } else { t.min(1.) };
            }
        }
    }
    let p = ui.painter();
    let accent = if enabled { ORANGE } else { LINE };
    for i in 0..=40 {
        let t = i as f32 / 40.;
        let direction = dir(t);
        p.line_segment(
            [
                center + direction * 74.,
                center + direction * if i % 5 == 0 { 82. } else { 78. },
            ],
            Stroke::new(1.5f32, if t <= *drive { accent } else { LINE }),
        );
    }
    for (end, color) in [(1., LINE), (*drive, accent)] {
        if end > 0. {
            let arc = (0..=96)
                .map(|i| center + dir(end * i as f32 / 96.) * 64.)
                .collect();
            p.add(Shape::line(arc, Stroke::new(6.0f32, color)));
        }
    }
    p.circle_filled(center, 54., BG);
    p.circle_filled(
        center + dir(*drive) * 64.,
        5.,
        if enabled { WHITE } else { MUTED },
    );
    p.text(
        center - vec2(0., 7.),
        Align2::CENTER_CENTER,
        format!("{:.0}%", *drive * 100.),
        bold(30.),
        if enabled { WHITE } else { MUTED },
    );
    p.text(
        center + vec2(0., 18.),
        Align2::CENTER_CENTER,
        "Перегруз",
        FontId::proportional(14.),
        MUTED,
    );
}

fn meter(p: &Painter, width: f32, y: f32, peak: f32) {
    label(p, pos2(28., y), "Уровень выхода", 15., MUTED, false);
    let db = 20. * peak.max(0.00001).log10();
    let step = (width - 518.) / 48.;
    for i in 0..48 {
        let color = if db < (i - 48) as f32 {
            TILE
        } else if i > 42 {
            ORANGE
        } else {
            GREEN
        };
        p.rect_filled(
            rect(164. + step * i as f32, y - 7., step - 2., 14.),
            2.,
            color,
        );
    }
    let text = if db < -60. {
        "— dB".into()
    } else {
        format!("{db:.1} dB")
    };
    p.text(
        pos2(width - 273., y),
        Align2::RIGHT_CENTER,
        text,
        FontId::monospace(14.),
        WHITE,
    );
    p.text(
        pos2(width - 28., y),
        Align2::RIGHT_CENTER,
        "В Discord — CABLE Output",
        bold(15.),
        MUTED,
    );
}

pub fn icon() -> IconData {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0i32..64 {
        for x in 0i32..64 {
            let bar = [8, 20, 13, 23, 9]
                .iter()
                .enumerate()
                .any(|(i, h)| (x - 12 - 10 * i as i32).abs() <= 2 && (y - 32).abs() < *h);
            rgba.extend(if bar { ORANGE } else { BG }.to_array());
        }
    }
    IconData {
        width: 64,
        height: 64,
        rgba,
    }
}
