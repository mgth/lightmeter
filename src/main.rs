//! LightMeter : la sonde ArgyllCMS utilisée en spectromètre de lumière
//! ambiante. Portage Rust/egui de l'appli WPF de 2016.

// Windows : pas de console derrière la fenêtre (gardée en debug, pour les traces).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cie1931;
mod color;
mod icons;
mod reading;
mod spotread;

use std::collections::VecDeque;
use std::path::PathBuf;

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

use reading::Reading;
use spotread::{Event, Measurement, Options, Session};

const PALETTE: [[u8; 3]; 8] = [
    [0x3b, 0x82, 0xf6],
    [0xef, 0x44, 0x44],
    [0x22, 0xc5, 0x5e],
    [0xf5, 0x9e, 0x0b],
    [0xa8, 0x55, 0xf7],
    [0x06, 0xb6, 0xd4],
    [0xec, 0x48, 0x99],
    [0x84, 0xcc, 0x16],
];

#[derive(PartialEq, Clone, Copy)]
enum Source {
    Probe,
    Simulation,
}

#[derive(PartialEq, Clone, Copy, Debug)]
enum ProbeState {
    Off,
    Starting,
    Calibrating,
    Ready,
    Measuring,
    Stopped,
}

#[derive(PartialEq, Clone, Copy)]
enum Norm {
    Absolute,
    PerLux,
    Peak,
}

impl Norm {
    fn label(self) -> &'static str {
        match self {
            Norm::Absolute => "Absolu",
            Norm::PerLux => "÷ lux",
            Norm::Peak => "Pic = 1",
        }
    }
}

struct App {
    readings: Vec<Reading>,
    selected: Option<usize>,
    source: Source,
    spotread: Option<PathBuf>,
    session: Option<Session>,
    state: ProbeState,
    queued_measure: bool,
    message: String,
    log: VecDeque<String>,
    show_log: bool,
    high_res: bool,
    norm: Norm,
    diff: (usize, usize),
    next_color: usize,
    counter: usize,
    rng: color::Rng,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let spotread = spotread::find_spotread();
        // LIGHTMETER_DEMO=n : n mesures simulées au démarrage (captures d'écran)
        let demo: usize = std::env::var("LIGHTMETER_DEMO").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let simulate = std::env::args().any(|a| a == "--simulation") || spotread.is_none() || demo > 0;
        let mut app = App {
            readings: Vec::new(),
            selected: None,
            source: if simulate { Source::Simulation } else { Source::Probe },
            spotread,
            session: None,
            state: ProbeState::Off,
            queued_measure: false,
            message: String::new(),
            log: VecDeque::new(),
            show_log: false,
            high_res: true,
            norm: Norm::Absolute,
            diff: (0, 1),
            next_color: 0,
            counter: 0,
            rng: color::Rng::seeded(),
        };
        if app.spotread.is_none() {
            app.message =
                "spotread (ArgyllCMS) introuvable (PATH, DisplayCAL, LIGHTMETER_SPOTREAD) : mode simulation".into();
        }
        for a in std::env::args().skip(1).filter(|a| !a.starts_with("--")) {
            app.open_file(PathBuf::from(a).as_path());
        }
        for _ in 0..demo {
            app.simulate();
        }
        if app.source == Source::Probe {
            app.start_session(&cc.egui_ctx);
        }
        app
    }

    // --- sonde ---------------------------------------------------------------

    fn start_session(&mut self, ctx: &egui::Context) {
        self.session = None;
        let Some(exe) = self.spotread.clone() else { return };
        let instruments = spotread::list_instruments(&exe);
        let Some((port, name)) = instruments.into_iter().next() else {
            self.state = ProbeState::Stopped;
            self.queued_measure = false;
            self.message = "Aucune sonde USB détectée par ArgyllCMS — branche-la puis « Relancer »".into();
            return;
        };
        self.log(format!("Instrument : {name} (port {port})"));
        let ctx = ctx.clone();
        let opts = Options { high_res: self.high_res, port: Some(port) };
        self.log(format!("$ {} {}", exe.display(), opts.args().join(" ")));
        match Session::start(&exe, &opts, move || ctx.request_repaint()) {
            Ok(s) => {
                self.session = Some(s);
                self.state = ProbeState::Starting;
                self.message = "Connexion à la sonde…".into();
            }
            Err(e) => {
                self.state = ProbeState::Stopped;
                self.message = format!("Impossible de lancer spotread : {e}");
            }
        }
    }

    fn stop_session(&mut self) {
        self.session = None;
        self.state = ProbeState::Off;
        self.queued_measure = false;
    }

    fn log(&mut self, line: String) {
        if self.log.len() >= 500 {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    fn pump(&mut self) {
        let Some(s) = &self.session else { return };
        let events: Vec<Event> = s.rx.try_iter().collect();
        for e in events {
            match e {
                Event::Line(l) => self.log(l),
                Event::Message(m) => self.message = m,
                Event::Calibrating(true) => self.state = ProbeState::Calibrating,
                Event::Calibrating(false) => self.state = ProbeState::Starting,
                Event::Ready => {
                    if self.state != ProbeState::Measuring || !self.queued_measure {
                        if matches!(self.state, ProbeState::Starting | ProbeState::Calibrating) {
                            self.message = "Sonde prête".into();
                        }
                        self.state = ProbeState::Ready;
                    }
                    if self.queued_measure {
                        self.queued_measure = false;
                        self.trigger_probe();
                    }
                }
                Event::Measurement(m) => {
                    self.add_measurement(m);
                    self.message = "Mesure reçue".into();
                }
                Event::Exited => {
                    self.state = ProbeState::Stopped;
                    self.queued_measure = false;
                    if !self.message.to_lowercase().contains("error") {
                        self.message = "spotread s'est arrêté (sonde absente ?) — voir le journal".into();
                    }
                }
            }
        }
    }

    fn trigger_probe(&mut self) {
        if let Some(s) = &self.session {
            s.measure();
            self.state = ProbeState::Measuring;
            self.message = "Mesure en cours…".into();
        }
    }

    fn measure(&mut self, ctx: &egui::Context) {
        match self.source {
            Source::Simulation => self.simulate(),
            Source::Probe => match self.state {
                ProbeState::Ready => self.trigger_probe(),
                ProbeState::Starting | ProbeState::Calibrating => {
                    self.queued_measure = true;
                    self.message = "Mesure dès que la sonde est prête…".into();
                }
                ProbeState::Off | ProbeState::Stopped => {
                    self.queued_measure = true;
                    self.start_session(ctx);
                }
                ProbeState::Measuring => {}
            },
        }
    }

    fn take_color(&mut self) -> [u8; 3] {
        let c = PALETTE[self.next_color % PALETTE.len()];
        self.next_color += 1;
        c
    }

    fn push(&mut self, r: Reading) {
        self.readings.push(r);
        self.selected = Some(self.readings.len() - 1);
    }

    fn add_measurement(&mut self, m: Measurement) {
        self.counter += 1;
        let now = chrono::Local::now();
        let (wl_from, wl_to, values) = m.spectrum.unwrap_or((0.0, 0.0, Vec::new()));
        let color = self.take_color();
        let name = format!("Mesure {} — {}", self.counter, now.format("%H:%M:%S"));
        self.push(Reading {
            xyz: m.xyz,
            lux: m.lux,
            cct: m.cct,
            cri: m.cri,
            r9: m.r9,
            tlci: m.tlci,
            extra: reading::Extra {
                duv: m.duv,
                ev: m.ev,
                planck_cct: m.planck_cct,
                daylight_cct: m.daylight_cct,
                ri: m.ri,
                rf: m.rf,
                rg: m.rg,
            },
            ..Reading::new(name, "spotread", wl_from, wl_to, values, color)
        });
    }

    fn simulate(&mut self) {
        let steps = if self.high_res { 106 } else { 36 };
        let (kind, values) = color::simulated_source(&mut self.rng, 380.0, 730.0, steps);
        let xyz = color::spectrum_xyz(380.0, 730.0, &values);
        // spectre en mW/(m²·nm), comme spotread
        let lux = 683.0 * xyz[1] / 1000.0;
        self.counter += 1;
        let color = self.take_color();
        let name = format!("Simul. {} — {kind}", self.counter);
        self.push(Reading {
            lux: Some(lux),
            ..Reading::new(name, "simulation", 380.0, 730.0, values, color)
        });
        self.message = "Mesure simulée".into();
    }

    // --- fichiers ------------------------------------------------------------

    fn open_file(&mut self, path: &std::path::Path) {
        match reading::load(path) {
            Ok(rs) => {
                let n = rs.len();
                for mut r in rs {
                    if r.color == [0, 0, 0] {
                        r.color = self.take_color();
                    }
                    self.push(r);
                }
                self.message = format!("{n} mesure(s) chargée(s) depuis {}", path.display());
            }
            Err(e) => self.message = format!("Lecture de {} impossible : {e}", path.display()),
        }
    }

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("LightMeter", &["lightmeter", "json"])
            .pick_file()
        {
            self.open_file(&p);
        }
    }

    fn save_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("LightMeter", &["lightmeter"])
            .set_file_name("mesures.lightmeter")
            .save_file()
        {
            self.message = match reading::save(&p, &self.readings) {
                Ok(()) => format!("Enregistré : {}", p.display()),
                Err(e) => format!("Enregistrement impossible : {e}"),
            };
        }
    }

    fn csv_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("CSV", &["csv"])
            .set_file_name("spectres.csv")
            .save_file()
        {
            self.message = match reading::export_csv(&p, &self.readings) {
                Ok(()) => format!("Exporté : {}", p.display()),
                Err(e) => format!("Export impossible : {e}"),
            };
        }
    }

    // --- affichage -----------------------------------------------------------

    fn displayed(&self, r: &Reading) -> Vec<f64> {
        match self.norm {
            Norm::Absolute => r.values.clone(),
            Norm::PerLux => {
                let lux = r.lux.filter(|l| *l > 0.0).unwrap_or(1.0);
                r.values.iter().map(|v| v / lux).collect()
            }
            Norm::Peak => {
                let m = r.values.iter().cloned().fold(0.0, |a: f64, b| a.max(b.abs()));
                let m = if m > 0.0 { m } else { 1.0 };
                r.values.iter().map(|v| v / m).collect()
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.heading("LightMeter");
            ui.separator();

            let busy = self.source == Source::Probe && self.state == ProbeState::Measuring;
            let btn = egui::Button::new((icons::icon(icons::record), egui::RichText::new("Mesurer").strong()))
                .min_size(vec2(100.0, 26.0));
            if ui.add_enabled(!busy, btn).on_hover_text("Espace").clicked() {
                self.measure(&ctx);
            }

            ui.separator();
            let before = self.source;
            ui.selectable_value(&mut self.source, Source::Probe, "Sonde");
            ui.selectable_value(&mut self.source, Source::Simulation, "Simulation");
            if self.source != before {
                match self.source {
                    Source::Probe if self.spotread.is_none() => {
                        self.source = Source::Simulation;
                        self.message = "spotread introuvable : installe ArgyllCMS".into();
                    }
                    Source::Probe => self.start_session(&ctx),
                    Source::Simulation => {
                        self.stop_session();
                        self.message = "Simulation : la sonde est libérée".into();
                    }
                }
            }

            if self.source == Source::Probe {
                let (txt, col) = match self.state {
                    ProbeState::Off => ("arrêtée", Color32::GRAY),
                    ProbeState::Starting => ("connexion…", Color32::from_rgb(0xf5, 0x9e, 0x0b)),
                    ProbeState::Calibrating => ("calibration", Color32::from_rgb(0xf5, 0x9e, 0x0b)),
                    ProbeState::Ready => ("prête", Color32::from_rgb(0x22, 0xc5, 0x5e)),
                    ProbeState::Measuring => ("mesure…", Color32::from_rgb(0x3b, 0x82, 0xf6)),
                    ProbeState::Stopped => ("déconnectée", Color32::from_rgb(0xef, 0x44, 0x44)),
                };
                // voyant dessiné : les polices egui n'ont pas de « ● »
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.5, col);
                ui.label(egui::RichText::new(txt).color(col));
                if matches!(self.state, ProbeState::Starting | ProbeState::Calibrating | ProbeState::Measuring) {
                    ui.spinner();
                }
                if matches!(self.state, ProbeState::Stopped | ProbeState::Ready | ProbeState::Off)
                    && ui.add(egui::Button::new((icons::icon(icons::refresh), "Relancer")).small())
                        .on_hover_text("Relancer spotread").clicked()
                {
                    self.start_session(&ctx);
                }
            }

            ui.separator();
            let hr = self.high_res;
            ui.checkbox(&mut self.high_res, "Haute résolution")
                .on_hover_text("spotread -H : pas de 3,3 nm au lieu de 10 nm (i1Pro, ColorMunki)");
            if hr != self.high_res && self.session.is_some() {
                self.start_session(&ctx);
            }

            ui.separator();
            egui::ComboBox::from_id_salt("norm")
                .selected_text(self.norm.label())
                .show_ui(ui, |ui| {
                    for n in [Norm::Absolute, Norm::PerLux, Norm::Peak] {
                        ui.selectable_value(&mut self.norm, n, n.label());
                    }
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Export CSV…").clicked() {
                    self.csv_dialog();
                }
                if ui.button("Enregistrer…").clicked() {
                    self.save_dialog();
                }
                if ui.button("Ouvrir…").clicked() {
                    self.open_dialog();
                }
            });
        });
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Mesures");
        if self.readings.is_empty() {
            ui.weak("Aucune mesure. « Mesurer » ou Espace.");
        }
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("list")
            .max_height(ui.available_height() * 0.45)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for i in 0..self.readings.len() {
                    ui.horizontal(|ui| {
                        let r = &mut self.readings[i];
                        ui.checkbox(&mut r.visible, "");
                        let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        let [cr, cg, cb] = r.color;
                        ui.painter().circle_filled(rect.center(), 5.0, Color32::from_rgb(cr, cg, cb));
                        let sel = self.selected == Some(i);
                        let mut text = r.name.clone();
                        if let Some(l) = r.lux {
                            text.push_str(&format!("   {l:.0} lx"));
                        }
                        let resp = ui.selectable_label(sel, text);
                        if resp.clicked() {
                            self.selected = Some(i);
                        }
                        resp.context_menu(|ui| {
                            if ui.add(egui::Button::new((icons::icon(icons::trash), "Supprimer"))).clicked() {
                                remove = Some(i);
                                ui.close();
                            }
                        });
                    });
                }
            });
        if let Some(i) = remove {
            self.remove(i);
        }

        ui.separator();
        if let Some(i) = self.selected.filter(|&i| i < self.readings.len()) {
            self.details(ui, i);
        }

        let spectral: Vec<usize> = (0..self.readings.len()).filter(|&i| self.readings[i].has_spectrum()).collect();
        if spectral.len() >= 2 {
            ui.separator();
            ui.strong("Différence");
            let name = |i: usize| self.readings.get(i).map(|r| r.name.clone()).unwrap_or_default();
            let (mut a, mut b) = self.diff;
            if !spectral.contains(&a) {
                a = spectral[0];
            }
            if !spectral.contains(&b) {
                b = spectral[1];
            }
            egui::ComboBox::from_id_salt("diff_a").width(220.0).selected_text(name(a)).show_ui(ui, |ui| {
                for &i in &spectral {
                    ui.selectable_value(&mut a, i, name(i));
                }
            });
            ui.label("moins");
            egui::ComboBox::from_id_salt("diff_b").width(220.0).selected_text(name(b)).show_ui(ui, |ui| {
                for &i in &spectral {
                    ui.selectable_value(&mut b, i, name(i));
                }
            });
            self.diff = (a, b);
            if ui.add_enabled(a != b, egui::Button::new("Créer A − B")).clicked() {
                self.make_diff(a, b);
            }
        }
    }

    fn details(&mut self, ui: &mut egui::Ui, i: usize) {
        let r = &mut self.readings[i];
        ui.horizontal(|ui| {
            ui.label("Nom");
            ui.text_edit_singleline(&mut r.name);
        });
        let r = &self.readings[i];
        ui.horizontal(|ui| {
            if let Some([cr, cg, cb]) = r.light_rgb() {
                let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                ui.painter().rect_filled(rect, 6.0, Color32::from_rgb(cr, cg, cb));
                ui.painter().rect_stroke(
                    rect,
                    6.0,
                    Stroke::new(1.0, ui.visuals().weak_text_color()),
                    egui::StrokeKind::Inside,
                );
            }
            egui::Grid::new("details").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                let row = |ui: &mut egui::Ui, k: &str, v: Option<String>| {
                    ui.weak(k);
                    ui.label(v.unwrap_or_else(|| "—".into()));
                    ui.end_row();
                };
                row(ui, "Éclairement", r.lux.map(|v| format!("{v:.1} lx")));
                let cct_note = if r.cct.is_some() { "" } else { " (estimée)" };
                row(ui, "CCT", r.effective_cct().map(|v| format!("{v:.0} K{cct_note}")));
                let e = &r.extra;
                if let Some(d) = e.duv {
                    row(ui, "Duv", Some(format!("{d:+.4}")));
                }
                if e.planck_cct.is_some() || e.daylight_cct.is_some() {
                    let f = |v: Option<f64>| v.map(|v| format!("{v:.0} K")).unwrap_or_else(|| "—".into());
                    row(ui, "Planck / jour", Some(format!("{} / {}", f(e.planck_cct), f(e.daylight_cct))));
                }
                row(ui, "IRC Ra", r.cri.map(|v| format!("{v:.1}")));
                row(ui, "R9", r.r9.map(|v| format!("{v:.1}")));
                row(ui, "TLCI", r.tlci.map(|v| format!("{v:.1}")));
                if e.rf.is_some() || e.rg.is_some() {
                    let f = |v: Option<f64>| v.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into());
                    row(ui, "TM-30 Rf / Rg", Some(format!("{} / {}", f(e.rf), f(e.rg))));
                }
                if let Some(ev) = e.ev {
                    row(ui, "IL (ISO 100)", Some(format!("{ev:.1}")));
                }
                row(ui, "x, y", r.chromaticity().map(|[x, y]| format!("{x:.4}, {y:.4}")));
                if r.has_spectrum() {
                    row(
                        ui,
                        "Spectre",
                        Some(format!("{:.0}–{:.0} nm, {} pts", r.wl_from, r.wl_to, r.values.len())),
                    );
                }
                row(ui, "Source", Some(r.source.clone()));
            });
        });
        if !r.extra.ri.is_empty() {
            ri_bars(ui, &r.extra.ri);
        }
        if ui.add(egui::Button::new((icons::icon(icons::trash), "Supprimer"))).clicked() {
            self.remove(i);
        }
    }

    fn remove(&mut self, i: usize) {
        self.readings.remove(i);
        self.selected = match self.selected {
            Some(s) if s == i => (!self.readings.is_empty()).then(|| i.min(self.readings.len() - 1)),
            Some(s) if s > i => Some(s - 1),
            s => s,
        };
    }

    fn make_diff(&mut self, a: usize, b: usize) {
        let (ra, rb) = (&self.readings[a], &self.readings[b]);
        let da = self.displayed(ra);
        let rb_disp = Reading { values: self.displayed(rb), ..rb.clone() };
        let values: Vec<f64> = (0..da.len())
            .map(|k| da[k] - rb_disp.at(ra.wavelength(k)).unwrap_or(0.0))
            .collect();
        let name = format!("{} − {} ({})", ra.name, rb.name, self.norm.label());
        let (wl_from, wl_to) = (ra.wl_from, ra.wl_to);
        let color = self.take_color();
        self.push(Reading::new(name, "différence", wl_from, wl_to, values, color));
        // une différence n'a ni lux ni couleur : on la trace telle quelle
        self.norm = Norm::Absolute;
    }

    fn plot(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let painter = ui.painter_at(rect);
        let vis = ui.visuals().clone();
        let text_col = vis.text_color();
        let weak = vis.weak_text_color();
        let grid = vis.widgets.noninteractive.bg_stroke.color;
        let font = FontId::proportional(11.0);

        let series: Vec<(usize, Vec<f64>)> = self
            .readings
            .iter()
            .enumerate()
            .filter(|(_, r)| r.visible && r.has_spectrum())
            .map(|(i, r)| (i, self.displayed(r)))
            .collect();

        if series.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Aucun spectre à afficher — cliquez « Mesurer »",
                FontId::proportional(16.0),
                weak,
            );
            return;
        }

        let plot = Rect::from_min_max(rect.min + vec2(64.0, 12.0), rect.max - vec2(16.0, 44.0));
        let mut x0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y0: f64 = 0.0;
        let mut y1: f64 = 0.0;
        for (i, v) in &series {
            let r = &self.readings[*i];
            x0 = x0.min(r.wl_from);
            x1 = x1.max(r.wl_to);
            for &y in v {
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
        if y1 - y0 <= 0.0 {
            y1 = y0 + 1.0;
        }
        let pad = (y1 - y0) * 0.05;
        y1 += pad;
        if y0 < 0.0 {
            y0 -= pad;
        }
        if x1 <= x0 {
            x1 = x0 + 1.0;
        }
        let fx = |wl: f64| plot.left() + ((wl - x0) / (x1 - x0)) as f32 * plot.width();
        let fy = |v: f64| plot.bottom() - ((v - y0) / (y1 - y0)) as f32 * plot.height();

        // grille et axes
        let mut wl = (x0 / 50.0).ceil() * 50.0;
        while wl <= x1 + 1e-9 {
            let x = fx(wl);
            painter.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0, grid));
            painter.text(pos2(x, plot.bottom() + 12.0), Align2::CENTER_TOP, format!("{wl:.0}"), font.clone(), weak);
            wl += 50.0;
        }
        let ystep = nice_step((y1 - y0) / 6.0);
        let decimals = (-ystep.log10().floor()).max(0.0) as usize;
        let mut yv = (y0 / ystep).ceil() * ystep;
        while yv <= y1 + 1e-12 {
            let y = fy(yv);
            painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0, grid));
            painter.text(
                pos2(plot.left() - 6.0, y),
                Align2::RIGHT_CENTER,
                format!("{yv:.decimals$}"),
                font.clone(),
                weak,
            );
            yv += ystep;
        }
        if y0 < 0.0 {
            let y = fy(0.0);
            painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0, weak));
        }
        painter.text(
            pos2(plot.center().x, rect.bottom() - 2.0),
            Align2::CENTER_BOTTOM,
            "longueur d'onde (nm)",
            font.clone(),
            weak,
        );

        // bande de référence sous l'axe : spectre d'énergie égale, un point par nm
        let band = Rect::from_min_max(pos2(plot.left(), plot.bottom() + 2.0), pos2(plot.right(), plot.bottom() + 8.0));
        let mut mesh = egui::Mesh::default();
        let n = ((x1 - x0).round() as usize).clamp(2, 1000);
        for k in 0..=n {
            let wl = x0 + (x1 - x0) * k as f64 / n as f64;
            let [r, g, b] = color::equal_energy_color(wl);
            let c = Color32::from_rgb(r, g, b);
            let x = fx(wl);
            mesh.colored_vertex(pos2(x, band.top()), c);
            mesh.colored_vertex(pos2(x, band.bottom()), c);
            if k > 0 {
                let i = (2 * k) as u32;
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i - 1, i, i + 1);
            }
        }
        painter.add(egui::Shape::mesh(mesh));

        // remplissage spectral de la mesure sélectionnée
        let base_v = 0.0f64.clamp(y0, y1);
        if let Some((sel, vals)) = series.iter().find(|(i, _)| Some(*i) == self.selected) {
            let r = &self.readings[*sel];
            // clarté de chaque longueur d'onde : sa part de la luminance de
            // cette lumière, ȳ(λ) × puissance, ramenée au maximum
            let lum: Vec<f64> = vals
                .iter()
                .enumerate()
                .map(|(k, v)| color::cmf(r.wavelength(k))[1] * v.abs())
                .collect();
            let lmax = lum.iter().cloned().fold(0.0, f64::max).max(f64::MIN_POSITIVE);
            let mut mesh = egui::Mesh::default();
            for (k, &v) in vals.iter().enumerate() {
                let wl = r.wavelength(k);
                let [cr, cg, cb] = color::spectral_color(wl, lum[k] / lmax);
                let c = Color32::from_rgba_unmultiplied(cr, cg, cb, 225);
                let x = fx(wl);
                mesh.colored_vertex(pos2(x, fy(v)), c);
                mesh.colored_vertex(pos2(x, fy(base_v)), c);
                if k > 0 {
                    let i = (2 * k) as u32;
                    mesh.add_triangle(i - 2, i - 1, i);
                    mesh.add_triangle(i - 1, i, i + 1);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
        }

        // courbes
        for (i, vals) in &series {
            let r = &self.readings[*i];
            let pts: Vec<Pos2> = vals.iter().enumerate().map(|(k, &v)| pos2(fx(r.wavelength(k)), fy(v))).collect();
            let [cr, cg, cb] = r.color;
            let w = if Some(*i) == self.selected { 2.5 } else { 1.5 };
            painter.add(egui::Shape::line(pts, Stroke::new(w, Color32::from_rgb(cr, cg, cb))));
        }

        // curseur
        if let Some(p) = resp.hover_pos().filter(|p| plot.contains(*p)) {
            let wl = x0 + ((p.x - plot.left()) / plot.width()) as f64 * (x1 - x0);
            painter.line_segment([pos2(p.x, plot.top()), pos2(p.x, plot.bottom())], Stroke::new(1.0, text_col.gamma_multiply(0.5)));
            let mut lines = vec![format!("{wl:.1} nm")];
            for (i, vals) in &series {
                let r = &self.readings[*i];
                let shown = Reading { values: vals.clone(), ..r.clone() };
                if let Some(v) = shown.at(wl) {
                    lines.push(format!("{}  {}", r.name, fmt_sig(v)));
                    let [cr, cg, cb] = r.color;
                    painter.circle_filled(pos2(p.x, fy(v)), 3.5, Color32::from_rgb(cr, cg, cb));
                }
            }
            let galley = painter.layout_no_wrap(lines.join("\n"), font.clone(), text_col);
            let size = galley.size() + Vec2::splat(12.0);
            let mut at = p + vec2(14.0, 14.0);
            if at.x + size.x > rect.right() {
                at.x = p.x - 14.0 - size.x;
            }
            if at.y + size.y > rect.bottom() {
                at.y = p.y - 14.0 - size.y;
            }
            let bg = Rect::from_min_size(at, size);
            painter.rect_filled(bg, 4.0, vis.extreme_bg_color.gamma_multiply(0.95));
            painter.galley(at + Vec2::splat(6.0), galley, text_col);
        }
    }
}

/// Indices particuliers R1…R14 en barres, colorées comme les échantillons
/// CIE (approximation sRGB des couleurs d'essai).
fn ri_bars(ui: &mut egui::Ui, ri: &[f64]) {
    const SAMPLES: [[u8; 3]; 15] = [
        [0xc4, 0x8f, 0x8a], [0xb8, 0x9d, 0x6c], [0xa3, 0xad, 0x5e], [0x7f, 0xb0, 0x7a],
        [0x6f, 0xae, 0xae], [0x7d, 0x9f, 0xd0], [0xa7, 0x8e, 0xc8], [0xc8, 0x8a, 0xb3],
        [0xd2, 0x2b, 0x2b], [0xf0, 0xd0, 0x30], [0x2a, 0x8a, 0x4a], [0x1e, 0x3f, 0x9c],
        [0xf2, 0xcf, 0xb6], [0x56, 0x6b, 0x2f], [0xd1, 0xa0, 0x80],
    ];
    ui.add_space(4.0);
    ui.weak("Indices particuliers R1–R14");
    let h = 70.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(320.0), h + 14.0), Sense::hover());
    let p = ui.painter_at(rect);
    let n = ri.len() as f32;
    let w = rect.width() / n;
    let weak = ui.visuals().weak_text_color();
    let base = rect.top() + h;
    let fy = |v: f64| base - (v.clamp(0.0, 100.0) as f32 / 100.0) * h;
    p.line_segment([pos2(rect.left(), fy(80.0)), pos2(rect.right(), fy(80.0))], Stroke::new(1.0, weak.gamma_multiply(0.5)));
    let mut hovered = None;
    for (k, &v) in ri.iter().enumerate() {
        let x0 = rect.left() + k as f32 * w;
        let bar = Rect::from_min_max(pos2(x0 + 1.5, fy(v)), pos2(x0 + w - 1.5, base));
        let [r, g, b] = SAMPLES[k.min(14)];
        p.rect_filled(bar, 2.0, Color32::from_rgb(r, g, b));
        p.text(pos2(x0 + w / 2.0, base + 2.0), Align2::CENTER_TOP, format!("{}", k + 1), FontId::proportional(9.0), weak);
        if resp.hover_pos().is_some_and(|h| h.x >= x0 && h.x < x0 + w) {
            hovered = Some((k, v));
        }
    }
    if let Some((k, v)) = hovered {
        resp.on_hover_text(format!("R{} = {v:.1}", k + 1));
    }
}

/// `LIGHTMETER_SCREENSHOT=fichier.png` : capture la fenêtre au 3e rendu
/// (mise en page stabilisée) puis quitte.
#[cfg(feature = "screenshot")]
fn screenshot_when_settled(ctx: &egui::Context) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    let Some(path) = std::env::var_os("LIGHTMETER_SCREENSHOT") else { return };
    let n = FRAMES.fetch_add(1, Ordering::Relaxed);
    if n < 3 {
        ctx.request_repaint();
    }
    if n == 3 {
        ctx.request_screenshot(move |img| {
            let [w, h] = img.resolution();
            let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
            if let Err(e) = image::save_buffer(&path, &rgba, w as u32, h as u32, image::ColorType::Rgba8) {
                eprintln!("capture impossible : {e}");
                std::process::exit(1);
            }
            std::process::exit(0);
        });
        ctx.request_repaint();
    }
}

fn nice_step(raw: f64) -> f64 {
    if raw <= 0.0 || !raw.is_finite() {
        return 1.0;
    }
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    let n = if f < 1.5 { 1.0 } else if f < 3.5 { 2.0 } else if f < 7.5 { 5.0 } else { 10.0 };
    n * mag
}

fn fmt_sig(v: f64) -> String {
    let a = v.abs();
    if a == 0.0 {
        "0".into()
    } else if a >= 100.0 {
        format!("{v:.1}")
    } else if a >= 1.0 {
        format!("{v:.3}")
    } else {
        format!("{v:.5}")
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.pump();
        let ctx = ui.ctx().clone();
        #[cfg(feature = "screenshot")]
        screenshot_when_settled(&ctx);
        if ctx.input(|i| i.key_pressed(egui::Key::Space)) && !ctx.egui_wants_keyboard_input() {
            self.measure(&ctx);
        }

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.toggle_value(&mut self.show_log, "Journal");
                ui.label(&self.message);
            });
            if self.show_log {
                egui::ScrollArea::vertical()
                    .id_salt("log")
                    .max_height(180.0)
                    .stick_to_bottom(true)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for l in &self.log {
                            ui.monospace(l);
                        }
                    });
            }
        });
        egui::Panel::left("side").resizable(true).default_size(340.0).show(ui, |ui| {
            self.side_panel(ui);
        });
        egui::CentralPanel::default_margins().show(ui, |ui| {
            self.plot(ui);
        });
    }
}

/// Identifiant d'application : sous Wayland, l'icône de la fenêtre vient du
/// fichier `lightmeter.desktop` de même nom (voir assets/), pas de `with_icon`.
const APP_ID: &str = "lightmeter";

/// Icône pour X11 et Windows, rendue depuis assets/lightmeter.svg :
/// `rsvg-convert -w 256 -h 256 assets/lightmeter.svg -o assets/lightmeter-256.png`
const ICON_PNG: &[u8] = include_bytes!("../assets/lightmeter-256.png");

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1200.0, 720.0])
        .with_min_inner_size([800.0, 480.0])
        .with_title("LightMeter — spectre de la lumière ambiante")
        .with_app_id(APP_ID);
    match eframe::icon_data::from_png_bytes(ICON_PNG) {
        Ok(icon) => viewport = viewport.with_icon(std::sync::Arc::new(icon)),
        Err(e) => eprintln!("icône illisible : {e}"),
    }
    let opts = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("lightmeter", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

#[cfg(test)]
mod tests {
    use egui::epaint::text::{Fonts, TextOptions};
    use egui::{FontDefinitions, FontFamily, FontId};

    /// Tout caractère non ASCII du code (hors commentaires) doit exister dans
    /// les polices egui embarquées : sinon il s'affiche en carré. egui 0.37
    /// n'embarque plus les polices d'emojis par défaut.
    #[test]
    fn ui_text_has_glyphs() {
        let mut fonts = Fonts::new(TextOptions::default(), FontDefinitions::default());
        let mut view = fonts.with_pixels_per_point(1.0);
        let font = FontId::new(14.0, FontFamily::Proportional);
        let sources = [
            ("main.rs", include_str!("main.rs")),
            ("spotread.rs", include_str!("spotread.rs")),
            ("reading.rs", include_str!("reading.rs")),
            ("color.rs", include_str!("color.rs")),
            ("icons.rs", include_str!("icons.rs")),
        ];
        let mut missing = Vec::new();
        for (file, src) in sources {
            for (n, line) in src.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                for c in code.chars().filter(|c| !c.is_ascii()) {
                    if !view.has_glyph(&font, c) {
                        missing.push(format!("{file}:{} U+{:04X} {c}", n + 1, c as u32));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "glyphes absents des polices egui :\n{}", missing.join("\n"));
    }
}
