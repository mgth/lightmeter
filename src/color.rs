//! Colorimétrie : fonctions colorimétriques CIE 1931 2° (table exacte au pas
//! de 1 nm), spectre → XYZ, CCT de McCamy, couleurs d'affichage et spectres
//! synthétiques pour la simulation.

use std::sync::OnceLock;

use crate::cie1931::{FROM_NM, TO_NM, X_BAR, Y_BAR, Z_BAR};

/// x̄, ȳ, z̄ de l'observateur CIE 1931 2° à la longueur d'onde `l` (nm),
/// interpolés linéairement ; nuls hors de 360–830 nm.
pub fn cmf(l: f64) -> [f64; 3] {
    if !(FROM_NM..=TO_NM).contains(&l) {
        return [0.0; 3];
    }
    let f = l - FROM_NM;
    let i = (f.floor() as usize).min(X_BAR.len() - 2);
    let t = f - i as f64;
    let lerp = |a: &[f64; 471]| a[i] * (1.0 - t) + a[i + 1] * t;
    [lerp(&X_BAR), lerp(&Y_BAR), lerp(&Z_BAR)]
}

/// Intègre un spectre échantillonné régulièrement de `from` à `to` (nm) contre
/// les fonctions colorimétriques. Unités : celles du spectre × nm.
pub fn spectrum_xyz(from: f64, to: f64, values: &[f64]) -> [f64; 3] {
    let n = values.len();
    if n < 2 {
        return [0.0; 3];
    }
    let step = (to - from) / (n - 1) as f64;
    let mut acc = [0.0; 3];
    for (i, v) in values.iter().enumerate() {
        let c = cmf(from + i as f64 * step);
        // trapèzes : demi-poids aux extrémités
        let w = if i == 0 || i == n - 1 { 0.5 } else { 1.0 } * step;
        for k in 0..3 {
            acc[k] += v * c[k] * w;
        }
    }
    acc
}

pub fn xy(xyz: [f64; 3]) -> Option<[f64; 2]> {
    let s = xyz[0] + xyz[1] + xyz[2];
    (s > 0.0).then(|| [xyz[0] / s, xyz[1] / s])
}

/// Température de couleur proximale, approximation de McCamy (1992).
/// Valable environ de 2 000 à 12 500 K, près du lieu de Planck.
pub fn cct_mccamy(xy: [f64; 2]) -> f64 {
    let n = (xy[0] - 0.3320) / (0.1858 - xy[1]);
    449.0 * n.powi(3) + 3525.0 * n.powi(2) + 6823.3 * n + 5520.33
}

fn xyz_to_linear_srgb(xyz: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = xyz;
    [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ]
}

fn gamma(c: f64) -> f64 {
    if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn to_u8(rgb: [f64; 3]) -> [u8; 3] {
    rgb.map(|c| (gamma(c.clamp(0.0, 1.0)) * 255.0).round() as u8)
}

/// Couleur sRGB affichable d'un stimulus XYZ, ramenée dans le gamut
/// (désaturation vers le blanc) et normalisée à sa composante maximale.
/// Sert à la pastille de couleur des lumières, proches du blanc.
pub fn display_rgb(xyz: [f64; 3]) -> [u8; 3] {
    let mut rgb = xyz_to_linear_srgb(xyz);
    let min = rgb.iter().cloned().fold(f64::INFINITY, f64::min);
    if min < 0.0 {
        for c in &mut rgb {
            *c -= min;
        }
    }
    let max = rgb.iter().cloned().fold(0.0, f64::max);
    if max <= 0.0 {
        return [0, 0, 0];
    }
    to_u8(rgb.map(|c| c / max))
}

// --- couleurs spectrales -----------------------------------------------------
//
// Une raie monochromatique est hors du gamut sRGB. L'appli de 2016 la
// projetait vers le blanc D65 jusqu'au bord du gamut : la longueur d'onde
// dominante est conservée, mais pas la teinte perçue (jusqu'à 27° d'écart
// en OKLab vers 480 nm, rouges tirant au cramoisi). Ici on garde la teinte
// OKLab de la vraie raie, on prend la couleur sRGB la plus saturée de cette
// teinte, et sa clarté suit la luminance réelle (ȳ × puissance).

/// OKLab (L, a, b) depuis du sRGB linéaire, valeurs hors gamut comprises.
fn oklab(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb;
    let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
    let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
    let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

/// sRGB linéaire depuis OKLab.
fn oklab_to_linear(lab: [f64; 3]) -> [f64; 3] {
    let [ll, a, b] = lab;
    let l = (ll + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (ll - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (ll - 0.089_484_177_5 * a - 1.291_485_548_0 * b).powi(3);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
    ]
}

fn in_gamut(rgb: [f64; 3]) -> bool {
    rgb.iter().all(|c| (-1e-9..=1.0 + 1e-9).contains(c))
}

/// Chroma maximale dans le gamut sRGB à clarté `l` et teinte (cos h, sin h).
fn max_chroma(l: f64, h: [f64; 2]) -> f64 {
    let (mut lo, mut hi) = (0.0, 0.5);
    for _ in 0..28 {
        let c = 0.5 * (lo + hi);
        if in_gamut(oklab_to_linear([l, c * h[0], c * h[1]])) { lo = c } else { hi = c }
    }
    lo
}

/// Par nanomètre entier : teinte OKLab de la raie (cos h, sin h) et clarté du
/// « cusp », le point le plus saturé du gamut sRGB à cette teinte.
fn hue_table() -> &'static [([f64; 2], f64)] {
    static TABLE: OnceLock<Vec<([f64; 2], f64)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (FROM_NM as usize..=TO_NM as usize)
            .map(|nm| {
                let lab = oklab(xyz_to_linear_srgb(cmf(nm as f64)));
                let n = lab[1].hypot(lab[2]).max(1e-12);
                let h = [lab[1] / n, lab[2] / n];
                // la chroma maximale est unimodale en L : recherche ternaire
                let (mut a, mut b) = (0.0, 1.0);
                for _ in 0..50 {
                    let (m1, m2) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
                    if max_chroma(m1, h) < max_chroma(m2, h) { a = m1 } else { b = m2 }
                }
                (h, 0.5 * (a + b))
            })
            .collect()
    })
}

/// Teinte OKLab (degrés) de la raie monochromatique `l`.
#[cfg(test)]
pub fn spectral_hue(l: f64) -> f64 {
    let lab = oklab(xyz_to_linear_srgb(cmf(l)));
    lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0)
}

/// Teinte OKLab (degrés) d'une couleur sRGB 8 bits.
#[cfg(test)]
pub fn rgb_hue(c: [u8; 3]) -> f64 {
    let lin = c.map(|v| {
        let v = v as f64 / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let lab = oklab(lin);
    lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0)
}

/// Couleur d'affichage de la longueur d'onde `l` : teinte perçue de la raie,
/// saturation maximale en sRGB, et clarté donnée par `luminance`, la
/// luminance relative (0–1) de cette longueur d'onde dans la lumière montrée
/// (ȳ(λ) × puissance, ramenée au maximum du spectre).
pub fn spectral_color(l: f64, luminance: f64) -> [u8; 3] {
    let table = hue_table();
    let i = (l.round().clamp(FROM_NM, TO_NM) - FROM_NM) as usize;
    let (h, l_cusp) = table[i];
    // clarté perçue ~ racine cubique de la luminance, plafonnée au cusp pour
    // garder la couleur la plus saturée au lieu de tirer vers le blanc
    let lightness = luminance.max(0.0).cbrt().min(l_cusp);
    let c = max_chroma(lightness, h);
    to_u8(oklab_to_linear([lightness, c * h[0], c * h[1]]))
}

/// Couleur d'un spectre d'énergie égale : la bande de référence sous l'axe.
pub fn equal_energy_color(l: f64) -> [u8; 3] {
    spectral_color(l, cmf(l)[1])
}

/// Luminance spectrale relative d'un corps noir (loi de Planck), λ en nm.
pub fn planck(l_nm: f64, t: f64) -> f64 {
    let l = l_nm * 1e-9;
    let c2 = 1.438_776_9e-2;
    1.0 / (l.powi(5) * ((c2 / (l * t)).exp() - 1.0))
}

// --- générateur pseudo-aléatoire minimal (simulation) -----------------------

pub struct Rng(u64);

impl Rng {
    pub fn seeded() -> Self {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Rng(t | 1)
    }
    pub fn next_f64(&mut self) -> f64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next_f64()
    }
}

/// Source lumineuse simulée : nom, spectre en mW/(m²·nm) sur la grille donnée,
/// mis à l'échelle pour donner `lux` éclairement.
pub fn simulated_source(rng: &mut Rng, from: f64, to: f64, steps: usize) -> (String, Vec<f64>) {
    let step = (to - from) / (steps - 1) as f64;
    let wl: Vec<f64> = (0..steps).map(|i| from + i as f64 * step).collect();
    let gauss = |l: f64, mu: f64, s: f64| (-0.5 * ((l - mu) / s).powi(2)).exp();
    let kind = (rng.next_f64() * 4.0) as u32;
    let (name, raw): (String, Vec<f64>) = match kind {
        0 => {
            let t = rng.range(2600.0, 3300.0);
            (format!("Halogène {t:.0} K"), wl.iter().map(|&l| planck(l, t)).collect())
        }
        1 => {
            let t = rng.range(4800.0, 6800.0);
            (format!("Lumière du jour ~{t:.0} K"), wl.iter().map(|&l| planck(l, t)).collect())
        }
        2 => {
            let blue = rng.range(0.25, 0.9);
            let peak = rng.range(555.0, 605.0);
            (
                "LED blanche".into(),
                wl.iter()
                    .map(|&l| blue * gauss(l, 450.0, 10.0) + gauss(l, peak, 55.0))
                    .collect(),
            )
        }
        _ => (
            "Tube fluorescent".into(),
            wl.iter()
                .map(|&l| {
                    0.08 * gauss(l, 560.0, 90.0)
                        + 0.25 * gauss(l, 405.0, 3.0)
                        + 0.7 * gauss(l, 436.0, 3.0)
                        + 1.0 * gauss(l, 546.0, 3.5)
                        + 0.35 * gauss(l, 578.0, 4.0)
                        + 0.9 * gauss(l, 611.0, 4.0)
                })
                .collect(),
        ),
    };
    let lux = rng.range(60.0, 900.0);
    let y = spectrum_xyz(from, to, &raw)[1];
    // mW/(m²·nm), l'unité de spotread en mode ambiant
    let k = if y > 0.0 { 1000.0 * lux / (683.0 * y) } else { 0.0 };
    let noise: Vec<f64> = raw
        .iter()
        .map(|v| (v * k * (1.0 + rng.range(-0.01, 0.01))).max(0.0))
        .collect();
    (name, noise)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mccamy_on_d65() {
        let t = cct_mccamy([0.3127, 0.3290]);
        assert!((t - 6504.0).abs() < 30.0, "{t}");
    }

    #[test]
    fn table_matches_published_cie_values() {
        assert_eq!(cmf(555.0)[1], 1.0);
        assert!((cmf(600.0)[0] - 1.0622).abs() < 1e-4);
        assert!((cmf(450.0)[2] - 1.77211).abs() < 1e-5);
        assert_eq!(cmf(300.0), [0.0; 3]);
    }

    /// La couleur affichée garde la teinte perçue de la raie (OKLab), là où
    /// la projection vers le blanc de l'original s'écartait jusqu'à 27°.
    #[test]
    fn spectral_colors_keep_perceived_hue() {
        for nm in (400..=700).step_by(5) {
            let l = nm as f64;
            let c = spectral_color(l, 0.5);
            let d = (rgb_hue(c) - spectral_hue(l) + 540.0) % 360.0 - 180.0;
            assert!(d.abs() < 2.0, "{nm} nm : {c:?}, écart de teinte {d:.1}°");
        }
    }

    /// Bords du visible : violet à gauche, rouge à droite (l'approximation de
    /// Wyman donnait du bleu ciel à 380 nm et du vert à 730 nm).
    #[test]
    fn spectrum_ends_are_violet_and_red() {
        let [r, g, b] = spectral_color(380.0, 0.5);
        assert!(b > g && r > g, "380 nm : {:?}", [r, g, b]);
        for nm in [680.0, 700.0, 730.0] {
            let [r, g, b] = spectral_color(nm, 0.5);
            assert!(r > 2 * g.max(b), "{nm} nm : {:?}", [r, g, b]);
        }
    }

    /// Clarté physique : à énergie égale, 555 nm est plus clair que 450 et 700.
    #[test]
    fn equal_energy_brightness_follows_luminous_efficiency() {
        let sum = |c: [u8; 3]| c.iter().map(|&v| v as u32).sum::<u32>();
        let mid = sum(equal_energy_color(555.0));
        assert!(mid > sum(equal_energy_color(450.0)));
        assert!(mid > sum(equal_energy_color(700.0)));
    }

    #[test]
    fn blackbody_cct_roundtrip() {
        for t in [2856.0, 4000.0, 6500.0] {
            let v: Vec<f64> = (0..=350).map(|i| planck(380.0 + i as f64, t)).collect();
            let c = cct_mccamy(xy(spectrum_xyz(380.0, 730.0, &v)).unwrap());
            assert!((c - t).abs() / t < 0.03, "{t} -> {c}");
        }
    }
}
