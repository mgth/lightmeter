//! Session `spotread` (ArgyllCMS) persistante, en mode ambiant spectral.
//!
//! Reprend ce que le `ArgyllProbe` C# de LittleBigMouse a appris :
//! - Argyll 3.5+ refuse `ARGYLL_NOT_INTERACTIVE` (il affiche l'aide et quitte) :
//!   sous Unix, spotread tourne derrière un pty via `script(1)`.
//! - Un seul processus sert toutes les mesures (l'énumération USB coûte cher).
//! - Le menu est prêt quand la ligne « 'k' to do a calibration » arrive (le
//!   prompt final n'a pas de saut de ligne).
//! - Pendant une calibration, on répond par une espace, jamais par 'k' (une
//!   'k' qui tombe sur le menu relance une calibration complète), et on la
//!   répète : spotread ne reteste la position de la molette que sur une touche.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Résultat d'une mesure tel que spotread l'affiche.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Measurement {
    pub xyz: Option<[f64; 3]>,
    pub lux: Option<f64>,
    pub cct: Option<f64>,
    /// Écart au lieu de Planck (CIE 1960), sur la ligne « Ambient ».
    pub duv: Option<f64>,
    /// IL suggérée à ISO 100.
    pub ev: Option<f64>,
    pub planck_cct: Option<f64>,
    pub daylight_cct: Option<f64>,
    pub cri: Option<f64>,
    pub r9: Option<f64>,
    /// R1 à R14 (indices particuliers de rendu des couleurs).
    pub ri: Vec<f64>,
    pub tlci: Option<f64>,
    /// IES TM-30-15 : fidélité et gamut.
    pub rf: Option<f64>,
    pub rg: Option<f64>,
    /// (de nm, à nm, valeurs en mW/(m²·nm))
    pub spectrum: Option<(f64, f64, Vec<f64>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Ligne brute (journal).
    Line(String),
    /// Message à montrer à l'utilisateur.
    Message(String),
    Calibrating(bool),
    /// Menu affiché : prêt pour une mesure.
    Ready,
    Measurement(Measurement),
    Exited,
}

/// Analyse ligne à ligne de la sortie de spotread.
#[derive(Default)]
pub struct Parser {
    pending: Option<Measurement>,
    spectrum_header: Option<(f64, f64)>,
    calibrating: bool,
}

/// Premier nombre qui suit `key` dans `line`.
fn number_after(line: &str, key: &str) -> Option<f64> {
    let rest = &line[line.find(key)? + key.len()..];
    let start = rest.find(|c: char| c.is_ascii_digit() || c == '-' || c == '.')?;
    let rest = &rest[start..];
    let end = rest
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (i == 0 && c == '-') || c == 'e'))
        .map(|(i, _)| i)
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

impl Parser {
    fn pending(&mut self) -> &mut Measurement {
        self.pending.get_or_insert_with(Measurement::default)
    }

    /// Traite une ligne ; renvoie les touches à envoyer à spotread.
    pub fn feed(&mut self, raw: &str, out: &mut Vec<Event>) -> Vec<u8> {
        let line = raw.trim_end_matches(['\r', '\n']);
        let t = line.trim();
        let mut keys = Vec::new();
        if t.is_empty() {
            return keys;
        }
        out.push(Event::Line(line.to_string()));

        // ligne de valeurs qui suit l'en-tête « Spectrum from … »
        if let Some((from, to)) = self.spectrum_header {
            let vals: Vec<f64> = t.split(',').filter_map(|s| s.trim().parse().ok()).collect();
            if vals.len() >= 2 {
                self.spectrum_header = None;
                self.pending().spectrum = Some((from, to, vals));
                return keys;
            }
        }

        if let Some(p) = t.find("Spectrum from") {
            let tok: Vec<&str> = t[p + "Spectrum from".len()..].split_whitespace().collect();
            // « 380.000000 to 730.000000 nm in 36 steps »
            if let (Some(a), Some(b)) = (
                tok.first().and_then(|s| s.parse().ok()),
                tok.get(2).and_then(|s| s.parse().ok()),
            ) {
                self.spectrum_header = Some((a, b));
            }
        }

        if t.contains("Result is XYZ:") {
            let rest = &t[t.find("XYZ:").unwrap() + 4..];
            let rest = rest.split(',').next().unwrap_or("");
            let v: Vec<f64> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
            if v.len() >= 3 {
                self.pending().xyz = Some([v[0], v[1], v[2]]);
            }
        }
        // « Ambient = 824.9 Lux, CCT = 6174K (Duv 0.0064) »
        if t.starts_with("Ambient") && t.contains("Lux") {
            let (lux, cct, duv) = (number_after(t, "Ambient"), number_after(t, "CCT"), number_after(t, "Duv"));
            let m = self.pending();
            m.lux = lux.or(m.lux);
            m.cct = cct.or(m.cct);
            m.duv = duv.or(m.duv);
        }
        // « Suggested EV @ ISO100 for 824.9 Lux incident light = 8.4 »
        if t.starts_with("Suggested EV") {
            if let Some(v) = t.rsplit_once('=').and_then(|(_, v)| v.trim().parse().ok()) {
                self.pending().ev = Some(v);
            }
        }
        if t.starts_with("Closest Planckian temperature") {
            self.pending().planck_cct = number_after(t, "temperature");
        }
        if t.starts_with("Closest Daylight temperature") {
            self.pending().daylight_cct = number_after(t, "temperature");
        }
        // « R1  = 96.0  R2  = 98.1 … » : indices particuliers
        if t.starts_with("R1 ") || t.starts_with("R8 ") {
            let tok: Vec<&str> = t.split_whitespace().collect();
            for w in tok.windows(3) {
                if let (Some(n), "=", Ok(v)) = (w[0].strip_prefix('R'), w[1], w[2].parse::<f64>()) {
                    if let Ok(n) = n.parse::<usize>() {
                        let ri = &mut self.pending().ri;
                        if (1..=15).contains(&n) {
                            if ri.len() < n {
                                ri.resize(n, f64::NAN);
                            }
                            ri[n - 1] = v;
                        }
                    }
                }
            }
        }
        // « IES TM-30-15 Rf = 97.96 Rg = 98.34 CCT = 6174 Duv = 0.003073 »
        if t.contains("TM-30") {
            let (rf, rg) = (number_after(t, "Rf"), number_after(t, "Rg"));
            let m = self.pending();
            m.rf = rf;
            m.rg = rg;
        }
        if t.contains("(Ra)") {
            let ra = number_after(t, "(Ra)");
            let r9 = number_after(t, "R9");
            let m = self.pending();
            m.cri = ra.or(m.cri);
            m.r9 = r9.or(m.r9);
        }
        if t.contains("(Qa)") {
            if let Some(v) = number_after(t, "(Qa)") {
                self.pending().tlci = Some(v);
            }
        }

        if t.contains("calibration position") {
            if !self.calibrating {
                self.calibrating = true;
                out.push(Event::Calibrating(true));
                out.push(Event::Message(
                    "Placer la sonde en position de calibration".into(),
                ));
            }
            keys.push(b' ');
        }
        if t.contains("Calibration complete") || t.contains("Calibration failed") {
            self.calibrating = false;
            out.push(Event::Calibrating(false));
            out.push(Event::Message(if t.contains("failed") {
                "Calibration échouée".into()
            } else {
                "Calibration terminée".into()
            }));
        }
        if t.contains("wrong position") || t.contains("Sensor should be") {
            out.push(Event::Message(format!("Molette mal placée : {t}")));
        }
        if t.contains("Error") || t.contains("failed") && !t.contains("Calibration") {
            out.push(Event::Message(t.to_string()));
            if t.contains("Opening USB port") {
                keys.push(b'q');
            }
        }

        if t.contains("'k' to do a calibration") {
            if let Some(m) = self.pending.take() {
                if m.xyz.is_some() || m.spectrum.is_some() || m.lux.is_some() {
                    out.push(Event::Measurement(m));
                }
            }
            self.spectrum_header = None;
            out.push(Event::Ready);
        }
        keys
    }
}

/// Chemin de spotread : `LIGHTMETER_SPOTREAD`, sinon le PATH.
pub fn find_spotread() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LIGHTMETER_SPOTREAD") {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let exe = if cfg!(windows) { "spotread.exe" } else { "spotread" };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(exe))
        .find(|p| p.is_file())
}

/// Instruments listés par `spotread -?` (option -c), sans les ports série
/// natifs : sans sonde USB, spotread se rabat sur /dev/ttyS0 et y attend
/// indéfiniment un instrument série qui ne répondra jamais.
pub fn list_instruments(exe: &Path) -> Vec<(u32, String)> {
    let Ok(out) = Command::new(exe).arg("-?").stdin(Stdio::null()).output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    parse_instruments(&text)
}

fn parse_instruments(usage: &str) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let mut in_list = false;
    for line in usage.lines() {
        let t = line.trim();
        if t.starts_with("-c ") {
            in_list = true;
            continue;
        }
        if !in_list {
            continue;
        }
        let Some((n, rest)) = t.split_once(" = ") else { break };
        let Ok(n) = n.trim().parse::<u32>() else { break };
        let name = rest.trim().trim_matches('\'').to_string();
        if !name.starts_with("/dev/tty") {
            found.push((n, name));
        }
    }
    found
}

pub struct Options {
    pub high_res: bool,
    /// Numéro de port spotread (-c).
    pub port: Option<u32>,
}

impl Options {
    pub fn args(&self) -> Vec<String> {
        // -N : pas de calibration initiale si l'instrument le permet
        // -a : mode ambiant, -s : spectre.
        // Surtout pas -T : en mode ambiant, il MASQUE la CCT, l'IRC, le TLCI
        // et TM-30, affichés par défaut (doc spotread, option -T).
        let mut a: Vec<String> = Vec::new();
        if let Some(p) = self.port {
            a.extend(["-c".into(), p.to_string()]);
        }
        a.extend(["-N", "-a", "-s"].map(String::from));
        if self.high_res {
            a.push("-H".into());
        }
        a.extend(["-Q", "1931_2"].map(String::from));
        a
    }
}

type SharedStdin = Arc<Mutex<Option<ChildStdin>>>;

fn send_keys(stdin: &SharedStdin, keys: &[u8]) {
    if let Ok(mut g) = stdin.lock() {
        if let Some(s) = g.as_mut() {
            let _ = s.write_all(keys).and_then(|_| s.flush());
        }
    }
}

pub struct Session {
    child: Child,
    stdin: SharedStdin,
    stop: Arc<AtomicBool>,
    pub rx: Receiver<Event>,
}

impl Session {
    pub fn start(
        exe: &Path,
        opts: &Options,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let args = opts.args();
        let mut cmd = if cfg!(unix) {
            let quoted = format!("'{}'", exe.display().to_string().replace('\'', r"'\''"));
            let mut c = Command::new("script");
            c.arg("-qefc").arg(format!("{quoted} {}", args.join(" "))).arg("/dev/null");
            c
        } else {
            let mut c = Command::new(exe);
            c.args(&args).env("ARGYLL_NOT_INTERACTIVE", "yes");
            c
        };
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        let stdin: SharedStdin = Arc::new(Mutex::new(child.stdin.take()));
        let stop = Arc::new(AtomicBool::new(false));
        let calibrating = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(repaint);

        // sortie principale (le pty fusionne stdout et stderr de spotread)
        let stdout = child.stdout.take().expect("stdout");
        {
            let (tx, stdin, cal, rp) = (tx.clone(), stdin.clone(), calibrating.clone(), repaint.clone());
            thread::spawn(move || reader(stdout, tx, stdin, cal, rp, true));
        }
        // erreurs propres à script(1)
        let stderr = child.stderr.take().expect("stderr");
        {
            let (tx, stdin, cal, rp) = (tx.clone(), stdin.clone(), calibrating.clone(), repaint.clone());
            thread::spawn(move || reader(stderr, tx, stdin, cal, rp, false));
        }
        // relance de la vérification de molette pendant une calibration
        {
            let (stdin, stop, cal) = (stdin.clone(), stop.clone(), calibrating.clone());
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(1500));
                    if cal.load(Ordering::Relaxed) {
                        send_keys(&stdin, b" ");
                    }
                }
            });
        }
        Ok(Session { child, stdin, stop, rx })
    }

    /// Déclenche une mesure (n'importe quelle touche hors q/k/h/r/s…).
    pub fn measure(&self) {
        send_keys(&self.stdin, b"0");
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // au menu, un premier q répond « Spot read stopped at user request!
        // Hit Esc or Q to give up, any other key to retry » : il en faut deux
        send_keys(&self.stdin, b"q");
        thread::sleep(Duration::from_millis(300));
        send_keys(&self.stdin, b"q");
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn reader(
    mut src: impl Read,
    tx: Sender<Event>,
    stdin: SharedStdin,
    calibrating: Arc<AtomicBool>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    main: bool,
) {
    let mut parser = Parser::default();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let handle = |line: &[u8], parser: &mut Parser| {
        let s = String::from_utf8_lossy(line);
        let mut out = Vec::new();
        let keys = parser.feed(&s, &mut out);
        for e in &out {
            if let Event::Calibrating(c) = e {
                calibrating.store(*c, Ordering::Relaxed);
            }
        }
        if !keys.is_empty() {
            thread::sleep(Duration::from_millis(300));
            send_keys(&stdin, &keys);
        }
        let any = !out.is_empty();
        for e in out {
            let _ = tx.send(e);
        }
        if any {
            repaint();
        }
    };
    loop {
        match src.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                while let Some(p) = buf.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=p).collect();
                    handle(&line, &mut parser);
                }
            }
        }
    }
    if !buf.is_empty() {
        handle(&buf, &mut parser);
    }
    if main {
        let _ = tx.send(Event::Exited);
        repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sortie réelle : ColorMunki Photo, Argyll 3.5.0, sous script(1),
    /// `spotread -c 1 -N -a -s -H -Q 1931_2`, une mesure puis q, q.
    const TRANSCRIPT: &str = include_str!("../testdata/colormunki-photo-ambient.log");

    #[test]
    fn parses_ambient_reading() {
        let mut p = Parser::default();
        let mut out = Vec::new();
        for l in TRANSCRIPT.split('\n') {
            p.feed(l, &mut out);
        }
        let ms: Vec<&Measurement> = out
            .iter()
            .filter_map(|e| if let Event::Measurement(m) = e { Some(m) } else { None })
            .collect();
        assert_eq!(ms.len(), 1);
        let m = ms[0];
        assert_eq!(m.xyz, Some([770.652193, 824.920752, 828.907861]));
        assert_eq!(m.lux, Some(824.9));
        assert_eq!(m.cct, Some(6174.0));
        assert_eq!(m.duv, Some(0.0064));
        assert_eq!(m.ev, Some(8.4));
        assert_eq!(m.planck_cct, Some(5906.0));
        assert_eq!(m.daylight_cct, Some(6042.0));
        assert_eq!(m.cri, Some(97.2));
        assert_eq!(m.r9, Some(87.8));
        assert_eq!(m.ri.len(), 14);
        assert_eq!((m.ri[0], m.ri[8], m.ri[13]), (96.0, 87.8, 98.9));
        assert_eq!(m.tlci, Some(99.9));
        assert_eq!((m.rf, m.rg), (Some(97.96), Some(98.34)));
        let (from, to, v) = m.spectrum.as_ref().unwrap();
        assert_eq!((*from, *to, v.len()), (380.0, 730.0, 106));
        assert_eq!(v[0], 8.11914);
        // menu initial + retour au menu après la mesure
        assert_eq!(out.iter().filter(|e| **e == Event::Ready).count(), 2);
    }

    /// Avec la sonde branchée (molette en position ambiant) :
    /// `cargo test -- --ignored --nocapture live_probe`
    #[test]
    #[ignore]
    fn live_probe() {
        let exe = find_spotread().expect("spotread");
        let (port, name) = list_instruments(&exe).into_iter().next().expect("aucune sonde");
        eprintln!("instrument : {name}");
        let s = Session::start(&exe, &Options { high_res: true, port: Some(port) }, || {}).unwrap();
        let wait = |pred: &dyn Fn(&Event) -> bool| loop {
            match s.rx.recv_timeout(Duration::from_secs(60)).expect("délai dépassé") {
                Event::Line(l) => eprintln!("| {l}"),
                Event::Exited => panic!("spotread s'est arrêté"),
                e if pred(&e) => return e,
                e => eprintln!("{e:?}"),
            }
        };
        wait(&|e| *e == Event::Ready);
        s.measure();
        let Event::Measurement(m) = wait(&|e| matches!(e, Event::Measurement(_))) else { unreachable!() };
        eprintln!("lux {:?} CCT {:?} Ra {:?} spectre {:?} pts", m.lux, m.cct, m.cri, m.spectrum.as_ref().map(|s| s.2.len()));
        assert!(m.lux.is_some() && m.spectrum.is_some());
        let t = Instant::now();
        drop(s);
        eprintln!("fermeture en {:?}", t.elapsed());
        let left = Command::new("pgrep").arg("-x").arg("spotread").output().unwrap();
        assert!(left.stdout.is_empty(), "spotread encore vivant");
    }

    #[test]
    fn instruments_skip_native_serial_ports() {
        let usage = " -c listno            Set instrument port from the following list (default 1)\n\
    1 = '/dev/ttyS0'\n\
    2 = 'usb:/bus8/dev9 (X-Rite ColorMunki)'\n\
    3 = '/dev/ttyS1'\n\
 -t                   Use transmission measurement mode\n";
        assert_eq!(parse_instruments(usage), vec![(2, "usb:/bus8/dev9 (X-Rite ColorMunki)".to_string())]);
    }

    #[test]
    fn calibration_prompt_answered_with_space() {
        let mut p = Parser::default();
        let mut out = Vec::new();
        let keys = p.feed("Set instrument sensor to calibration position, and then hit any key", &mut out);
        assert_eq!(keys, b" ");
        assert!(out.contains(&Event::Calibrating(true)));
    }
}
