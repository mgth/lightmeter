//! Une mesure (ou une différence, ou un fichier chargé) et son format de
//! sauvegarde.

use serde::{Deserialize, Serialize};

use crate::color;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reading {
    pub name: String,
    /// Date locale de la mesure, ISO 8601.
    pub taken: String,
    /// « spotread », « simulation », « différence »…
    pub source: String,
    /// Grille régulière de `wl_from` à `wl_to` inclus.
    pub wl_from: f64,
    pub wl_to: f64,
    pub values: Vec<f64>,
    pub xyz: Option<[f64; 3]>,
    pub lux: Option<f64>,
    pub cct: Option<f64>,
    pub cri: Option<f64>,
    pub r9: Option<f64>,
    pub tlci: Option<f64>,
    #[serde(default)]
    pub extra: Extra,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub color: [u8; 3],
}

/// Indices secondaires affichés par spotread en mode ambiant.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Extra {
    pub duv: Option<f64>,
    pub ev: Option<f64>,
    pub planck_cct: Option<f64>,
    pub daylight_cct: Option<f64>,
    /// R1 à R14.
    #[serde(default)]
    pub ri: Vec<f64>,
    /// IES TM-30-15.
    pub rf: Option<f64>,
    pub rg: Option<f64>,
}

fn yes() -> bool {
    true
}

impl Reading {
    pub fn new(name: String, source: &str, wl_from: f64, wl_to: f64, values: Vec<f64>, color: [u8; 3]) -> Self {
        Reading {
            name,
            taken: chrono::Local::now().to_rfc3339(),
            source: source.into(),
            wl_from,
            wl_to,
            values,
            xyz: None,
            lux: None,
            cct: None,
            cri: None,
            r9: None,
            tlci: None,
            extra: Extra::default(),
            visible: true,
            color,
        }
    }

    pub fn step(&self) -> f64 {
        if self.values.len() < 2 { 0.0 } else { (self.wl_to - self.wl_from) / (self.values.len() - 1) as f64 }
    }

    pub fn wavelength(&self, i: usize) -> f64 {
        self.wl_from + i as f64 * self.step()
    }

    pub fn has_spectrum(&self) -> bool {
        self.values.len() >= 2
    }

    /// Valeur interpolée linéairement à `wl`, `None` hors de la plage.
    pub fn at(&self, wl: f64) -> Option<f64> {
        if !self.has_spectrum() || wl < self.wl_from || wl > self.wl_to {
            return None;
        }
        let f = (wl - self.wl_from) / self.step();
        let i = (f.floor() as usize).min(self.values.len() - 2);
        let t = f - i as f64;
        Some(self.values[i] * (1.0 - t) + self.values[i + 1] * t)
    }

    /// XYZ mesuré, sinon intégré depuis le spectre.
    pub fn effective_xyz(&self) -> Option<[f64; 3]> {
        self.xyz.or_else(|| {
            self.has_spectrum()
                .then(|| color::spectrum_xyz(self.wl_from, self.wl_to, &self.values))
                .filter(|v| v[1] > 0.0)
        })
    }

    pub fn chromaticity(&self) -> Option<[f64; 2]> {
        self.effective_xyz().and_then(color::xy)
    }

    /// CCT mesurée, sinon estimée (McCamy) depuis la chromaticité.
    pub fn effective_cct(&self) -> Option<f64> {
        self.cct.or_else(|| self.chromaticity().map(color::cct_mccamy))
    }

    /// Couleur apparente de la lumière mesurée.
    pub fn light_rgb(&self) -> Option<[u8; 3]> {
        self.effective_xyz().filter(|v| v[1] > 0.0).map(color::display_rgb)
    }
}

#[derive(Serialize, Deserialize)]
pub struct File {
    pub format: String,
    pub version: u32,
    pub readings: Vec<Reading>,
}

pub const FORMAT: &str = "lightmeter";
pub const VERSION: u32 = 1;

pub fn save(path: &std::path::Path, readings: &[Reading]) -> Result<(), String> {
    let f = File { format: FORMAT.into(), version: VERSION, readings: readings.to_vec() };
    let json = serde_json::to_string_pretty(&f).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

pub fn load(path: &std::path::Path) -> Result<Vec<Reading>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let f: File = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if f.format != FORMAT {
        return Err(format!("format inconnu : {}", f.format));
    }
    if f.version > VERSION {
        return Err(format!("version {} plus récente que celle de l'appli ({VERSION})", f.version));
    }
    Ok(f.readings)
}

/// CSV : une colonne par mesure, sur la grille de la première mesure qui a
/// un spectre ; les autres sont interpolées.
pub fn export_csv(path: &std::path::Path, readings: &[Reading]) -> Result<(), String> {
    let with: Vec<&Reading> = readings.iter().filter(|r| r.has_spectrum()).collect();
    let Some(base) = with.first() else { return Err("aucun spectre à exporter".into()) };
    let mut s = String::from("nm");
    for r in &with {
        s.push(',');
        s.push_str(&format!("\"{}\"", r.name.replace('"', "\"\"")));
    }
    s.push('\n');
    for i in 0..base.values.len() {
        let wl = base.wavelength(i);
        s.push_str(&format!("{wl:.2}"));
        for r in &with {
            s.push(',');
            if let Some(v) = r.at(wl) {
                s.push_str(&format!("{v}"));
            }
        }
        s.push('\n');
    }
    std::fs::write(path, s).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(from: f64, to: f64, v: Vec<f64>) -> Reading {
        Reading::new("t".into(), "test", from, to, v, [0; 3])
    }

    #[test]
    fn interpolation() {
        let a = r(400.0, 700.0, vec![0.0, 3.0, 6.0, 9.0]);
        assert_eq!(a.at(400.0), Some(0.0));
        assert_eq!(a.at(450.0), Some(1.5));
        assert_eq!(a.at(700.0), Some(9.0));
        assert_eq!(a.at(390.0), None);
    }
}
