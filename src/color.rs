//! Colorimétrie : fonctions colorimétriques CIE 1931 2° (approximation
//! analytique de Wyman, Sloan & Shirley 2013), spectre → XYZ, CCT de McCamy,
//! couleurs sRGB d'affichage et spectres synthétiques pour la simulation.

/// Gaussienne à deux demi-largeurs (σ1 à gauche du pic, σ2 à droite).
fn g(l: f64, mu: f64, s1: f64, s2: f64) -> f64 {
    let s = if l < mu { s1 } else { s2 };
    let t = (l - mu) / s;
    (-0.5 * t * t).exp()
}

/// x̄, ȳ, z̄ de l'observateur CIE 1931 2° à la longueur d'onde `l` (nm).
pub fn cmf(l: f64) -> [f64; 3] {
    let x = 1.056 * g(l, 599.8, 37.9, 31.0) + 0.362 * g(l, 442.0, 16.0, 26.7)
        - 0.065 * g(l, 501.1, 20.4, 26.2);
    let y = 0.821 * g(l, 568.8, 46.9, 40.5) + 0.286 * g(l, 530.9, 16.3, 31.1);
    let z = 1.217 * g(l, 437.0, 11.8, 36.0) + 0.681 * g(l, 459.0, 26.0, 13.8);
    [x, y, z]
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

/// Couleur sRGB affichable d'un stimulus XYZ, ramenée dans le gamut
/// (désaturation vers le blanc) et normalisée à sa composante maximale.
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
    rgb.map(|c| (gamma(c / max) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Couleur d'une raie monochromatique, atténuée vers le noir aux bords du
/// visible pour que le dégradé du graphe reste lisible.
pub fn wavelength_rgb(l: f64) -> [u8; 3] {
    let c = cmf(l);
    let rgb = display_rgb(c);
    let fade = if l < 420.0 {
        ((l - 370.0) / 50.0).clamp(0.15, 1.0)
    } else if l > 680.0 {
        ((740.0 - l) / 60.0).clamp(0.15, 1.0)
    } else {
        1.0
    };
    rgb.map(|v| (v as f64 * fade) as u8)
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
    fn blackbody_cct_roundtrip() {
        for t in [2856.0, 4000.0, 6500.0] {
            let v: Vec<f64> = (0..=350).map(|i| planck(380.0 + i as f64, t)).collect();
            let c = cct_mccamy(xy(spectrum_xyz(380.0, 730.0, &v)).unwrap());
            assert!((c - t).abs() / t < 0.03, "{t} -> {c}");
        }
    }
}
