//! Bloc Filtre : enlève ou isole des fréquences d'une voie, en RIF ou en RII.
//! RIF : coefficients comme coefficients_du_filtre de simulation.py, sinus cardinal retardé de t_0,
//! M = 2 t_0 + 1 coefficients, fenêtre de Hamming au choix. Convolution par FFT, comme l'égaliseur.
//! RII : Butterworth d'ordre 2 passé en z par la transformation bilinéaire (chap. 5, diapos 27 à 29),
//! calculé par son équation aux différences.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::egaliseur::coef_passe_bas;
use crate::{BLOC, FE};

/// Retard t_0 maximal (en T_e) : M ≤ 4001, comme les cases de simulation.py.
pub const T0_MAX: u32 = 2000;
const TF: usize = 8192; // ≥ BLOC + 2 T0_MAX

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeFiltre {
    PasseBas,
    PasseHaut,
    PasseBande,
    CoupeBande,
}

impl TypeFiltre {
    pub const TOUS: [TypeFiltre; 4] = [Self::PasseBas, Self::PasseHaut, Self::PasseBande, Self::CoupeBande];

    pub fn nom(self) -> &'static str {
        match self {
            Self::PasseBas => "passe-bas",
            Self::PasseHaut => "passe-haut",
            Self::PasseBande => "passe-bande",
            Self::CoupeBande => "coupe-bande",
        }
    }

    /// h(t) idéal, comme dans le cours et simulation.py.
    pub fn formule(self) -> &'static str {
        match self {
            Self::PasseBas => "h(t) = 2 f_c sinc(2 f_c (t − t_0))",
            Self::PasseHaut => "h(t) = δ(t − t_0) − 2 f_c sinc(2 f_c (t − t_0))",
            Self::PasseBande => "h(t) = 2 f_haut sinc(2 f_haut (t − t_0)) − 2 f_bas sinc(2 f_bas (t − t_0))",
            Self::CoupeBande => "h(t) = δ(t − t_0) − h_passe-bande(t)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReglagesFiltre {
    pub type_filtre: TypeFiltre,
    pub f_c: f32,
    pub f_bas: f32,
    pub f_haut: f32,
    /// Retard t_0 en nombre de T_e.
    pub t0: u32,
    pub hamming: bool,
    /// RII d'ordre 2 au lieu du RIF ; t_0 et Hamming ne servent alors pas.
    pub rii: bool,
}

/// FILTRE_VOIX de simulation.py : la bande du téléphone.
impl Default for ReglagesFiltre {
    fn default() -> Self {
        ReglagesFiltre { type_filtre: TypeFiltre::PasseBande, f_c: 1000.0, f_bas: 300.0, f_haut: 3400.0, t0: 100, hamming: true, rii: false }
    }
}

/// Les valeurs de simulation.py. Le TP avait f_e = 300 kHz : ici ce qui dépasse FE/2 = 24 kHz y est ramené.
pub const PREREGLAGES: [(&str, ReglagesFiltre); 5] = [
    (
        "Voix, passe-bande de 300 à 3400 Hz, M = 201",
        ReglagesFiltre { type_filtre: TypeFiltre::PasseBande, f_c: 1000.0, f_bas: 300.0, f_haut: 3400.0, t0: 100, hamming: true, rii: false },
    ),
    (
        "TP du 24/11, passe-bande de 15 à 30 kHz, t_0 = 60 T_e",
        ReglagesFiltre { type_filtre: TypeFiltre::PasseBande, f_c: 45_000.0, f_bas: 15_000.0, f_haut: 30_000.0, t0: 60, hamming: true, rii: false },
    ),
    (
        "TP, passe-bas à 45 kHz, t_0 = 10 T_e",
        ReglagesFiltre { type_filtre: TypeFiltre::PasseBas, f_c: 45_000.0, f_bas: 15_000.0, f_haut: 30_000.0, t0: 10, hamming: true, rii: false },
    ),
    (
        "RII, passe-bande de 300 à 3400 Hz, 5 coefficients (à comparer au RIF voix)",
        ReglagesFiltre { type_filtre: TypeFiltre::PasseBande, f_c: 1000.0, f_bas: 300.0, f_haut: 3400.0, t0: 100, hamming: true, rii: true },
    ),
    (
        "RII, coupe-bande centré sur 50 Hz (40 à 62,5 Hz), contre le ronflement",
        ReglagesFiltre { type_filtre: TypeFiltre::CoupeBande, f_c: 1000.0, f_bas: 40.0, f_haut: 62.5, t0: 100, hamming: true, rii: true },
    ),
];

/// b et a du RII, a[0] = 1 : H(z) = (b0 + b1 z⁻¹ + b2 z⁻²) / (1 + a1 z⁻¹ + a2 z⁻²).
/// Prototype de Butterworth H(p), fréquences pré-déformées Ω = (2/T_e) tan(π f T_e) comme butter de Matlab
/// (diapo 28), puis p = (2/T_e)(1 − z⁻¹)/(1 + z⁻¹). Passe-bande et coupe-bande : prototype d'ordre 1, H(z) d'ordre 2.
pub fn coefficients_rii(r: &ReglagesFiltre) -> ([f64; 3], [f64; 3]) {
    // 2/T_e se simplifie entre p et Ω : on calcule avec 2/T_e = 1
    let w = |f: f32| (std::f64::consts::PI * (f as f64).clamp(1.0, 0.49 * FE as f64) / FE as f64).tan();
    let (wc, w1) = (w(r.f_c), w(r.f_bas));
    let w2 = w(r.f_haut.max(r.f_bas + 1.0)); // bande vide : on garde une bande de 1 Hz, le filtre reste stable
    let (bw, w0c) = (w2 - w1, w1 * w2);
    let s2 = std::f64::consts::SQRT_2;
    // H(p) = (B0 + B1 p + B2 p²) / (A0 + A1 p + A2 p²)
    let (bb, aa) = match r.type_filtre {
        TypeFiltre::PasseBas => ([wc * wc, 0.0, 0.0], [wc * wc, s2 * wc, 1.0]),
        TypeFiltre::PasseHaut => ([0.0, 0.0, 1.0], [wc * wc, s2 * wc, 1.0]),
        TypeFiltre::PasseBande => ([0.0, bw, 0.0], [w0c, bw, 1.0]),
        TypeFiltre::CoupeBande => ([w0c, 0.0, 1.0], [w0c, bw, 1.0]),
    };
    let z = |c: [f64; 3]| [c[0] + c[1] + c[2], 2.0 * c[0] - 2.0 * c[2], c[0] - c[1] + c[2]];
    let (b, a) = (z(bb), z(aa));
    (b.map(|v| v / a[0]), a.map(|v| v / a[0]))
}

/// Les deux racines (partie réelle, partie imaginaire) de c0 z² + c1 z + c2 : zéros avec b, pôles avec a.
pub fn racines(c: [f64; 3]) -> [(f64, f64); 2] {
    let (a, b, d) = (c[0], c[1], c[1] * c[1] - 4.0 * c[0] * c[2]);
    if d >= 0.0 {
        [((-b + d.sqrt()) / (2.0 * a), 0.0), ((-b - d.sqrt()) / (2.0 * a), 0.0)]
    } else {
        [(-b / (2.0 * a), (-d).sqrt() / (2.0 * a)), (-b / (2.0 * a), -(-d).sqrt() / (2.0 * a))]
    }
}

/// |H(f)| du RII, H(z) pris en z = e^{j2πf T_e}.
pub fn module_rii(r: &ReglagesFiltre, f: f32) -> f32 {
    let (b, a) = coefficients_rii(r);
    let t = 2.0 * std::f64::consts::PI * f as f64 / FE as f64;
    let eval = |c: [f64; 3]| {
        let (re, im) = (c[0] + c[1] * t.cos() + c[2] * (2.0 * t).cos(), -c[1] * t.sin() - c[2] * (2.0 * t).sin());
        re.hypot(im)
    };
    (eval(b) / eval(a)) as f32
}

/// Coefficient k de T_e·h_k. Une fréquence au-dessus de FE/2 est ramenée à FE/2 (Shannon).
pub fn coefficient(r: &ReglagesFiltre, k: usize) -> f32 {
    let t0 = r.t0.min(T0_MAX) as usize;
    let pb = |f: f32| coef_passe_bas(f.clamp(0.0, FE / 2.0), 2 * t0 + 1, k, r.hamming);
    let delta = if k == t0 { 1.0 } else { 0.0 };
    match r.type_filtre {
        TypeFiltre::PasseBas => pb(r.f_c),
        TypeFiltre::PasseHaut => delta - pb(r.f_c),
        TypeFiltre::PasseBande => pb(r.f_haut) - pb(r.f_bas),
        TypeFiltre::CoupeBande => delta - (pb(r.f_haut) - pb(r.f_bas)),
    }
}

pub struct Filtre {
    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
    noyau: Vec<Complex<f32>>,
    spectre: Vec<Complex<f32>>,
    tampon: Vec<f32>,
    cumul: Vec<f32>,
    brouillon_av: Vec<Complex<f32>>,
    brouillon_ar: Vec<Complex<f32>>,
    reglages: Option<ReglagesFiltre>,
    /// RII : b, a, puis x[n−1], x[n−2], y[n−1], y[n−2].
    rii: ([f64; 3], [f64; 3]),
    memoire: [f64; 4],
}

impl Filtre {
    pub fn new() -> Self {
        let mut planif = RealFftPlanner::<f32>::new();
        let fft = planif.plan_fft_forward(TF);
        let ifft = planif.plan_fft_inverse(TF);
        Filtre {
            noyau: fft.make_output_vec(),
            spectre: fft.make_output_vec(),
            brouillon_av: fft.make_scratch_vec(),
            brouillon_ar: ifft.make_scratch_vec(),
            tampon: vec![0.0; TF],
            cumul: vec![0.0; TF],
            fft,
            ifft,
            reglages: None,
            rii: ([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            memoire: [0.0; 4],
        }
    }

    /// Recalcule le noyau quand les réglages changent, sans allouer.
    pub fn regler(&mut self, r: &ReglagesFiltre) {
        if self.reglages == Some(*r) {
            return;
        }
        if r.rii {
            self.rii = coefficients_rii(r);
            self.reglages = Some(*r);
            return;
        }
        let m = 2 * r.t0.min(T0_MAX) as usize + 1;
        for (k, t) in self.tampon.iter_mut().enumerate() {
            *t = if k < m { coefficient(r, k) } else { 0.0 };
        }
        let _ = self.fft.process_with_scratch(&mut self.tampon, &mut self.noyau, &mut self.brouillon_av);
        self.reglages = Some(*r);
    }

    /// Oublie la fin du bloc précédent (le bloc vient d'être allumé).
    pub fn vider(&mut self) {
        self.cumul.iter_mut().for_each(|v| *v = 0.0);
        self.memoire = [0.0; 4];
    }

    /// t_0 pour le RIF ; le RII n'a pas de retard entier, on compte 0.
    pub fn retard(&self) -> usize {
        self.reglages.map_or(0, |r| if r.rii { 0 } else { r.t0.min(T0_MAX) as usize })
    }

    pub fn traiter(&mut self, x: &mut [f32]) {
        debug_assert_eq!(x.len(), BLOC);
        if self.reglages.is_some_and(|r| r.rii) {
            // y[n] = b0 x[n] + b1 x[n−1] + b2 x[n−2] − a1 y[n−1] − a2 y[n−2]
            let ([b0, b1, b2], [_, a1, a2]) = self.rii;
            let [x1, x2, y1, y2] = &mut self.memoire;
            for v in x.iter_mut() {
                let x0 = *v as f64;
                let y0 = b0 * x0 + b1 * *x1 + b2 * *x2 - a1 * *y1 - a2 * *y2;
                (*x2, *x1, *y2, *y1) = (*x1, x0, *y1, y0);
                *v = y0 as f32;
            }
            return;
        }
        self.tampon[..BLOC].copy_from_slice(x);
        self.tampon[BLOC..].iter_mut().for_each(|v| *v = 0.0);
        let _ = self.fft.process_with_scratch(&mut self.tampon, &mut self.spectre, &mut self.brouillon_av);
        for (s, n) in self.spectre.iter_mut().zip(&self.noyau) {
            *s *= n;
        }
        let _ = self.ifft.process_with_scratch(&mut self.spectre, &mut self.tampon, &mut self.brouillon_ar);
        let echelle = 1.0 / TF as f32;
        for (c, t) in self.cumul.iter_mut().zip(&self.tampon) {
            *c += t * echelle;
        }
        x.copy_from_slice(&self.cumul[..BLOC]);
        self.cumul.copy_within(BLOC.., 0);
        let n = self.cumul.len();
        self.cumul[n - BLOC..].iter_mut().for_each(|v| *v = 0.0);
    }
}

impl Default for Filtre {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::essais::{gain_db_a, par_blocs, sinus};

    fn gain(r: ReglagesFiltre, f: f32) -> f32 {
        let mut filtre = Filtre::new();
        filtre.regler(&r);
        let x = sinus(f, 0.1, 48_000);
        let y = par_blocs(&x, |b| filtre.traiter(b));
        gain_db_a(&x, &y, f)
    }

    #[test]
    fn coupe_bande_enleve_une_frequence() {
        let r = ReglagesFiltre { type_filtre: TypeFiltre::CoupeBande, f_bas: 800.0, f_haut: 1250.0, t0: 400, ..Default::default() };
        assert!(gain(r, 1000.0) < -40.0, "1 kHz : {} dB", gain(r, 1000.0));
        assert!(gain(r, 5000.0).abs() < 0.5);
        assert!(gain(r, 200.0).abs() < 0.5);
    }

    #[test]
    fn passe_bande_voix_garde_la_parole() {
        let r = ReglagesFiltre::default();
        assert!(gain(r, 1000.0).abs() < 0.5);
        assert!(gain(r, 8000.0) < -40.0);
        assert!(gain(r, 50.0) < -20.0, "50 Hz : {} dB", gain(r, 50.0));
    }

    #[test]
    fn passe_bas_et_passe_haut() {
        let pb = ReglagesFiltre { type_filtre: TypeFiltre::PasseBas, f_c: 2000.0, ..Default::default() };
        let ph = ReglagesFiltre { type_filtre: TypeFiltre::PasseHaut, ..pb };
        assert!(gain(pb, 500.0).abs() < 0.5 && gain(pb, 6000.0) < -40.0);
        assert!(gain(ph, 6000.0).abs() < 0.5 && gain(ph, 500.0) < -40.0);
    }

    #[test]
    fn frequence_au_dessus_de_fe_sur_2_ramenee() {
        // simulation.py : f_c = 45 kHz ; ici FE/2 = 24 kHz, le passe-bas laisse tout passer
        let r = ReglagesFiltre { type_filtre: TypeFiltre::PasseBas, f_c: 45_000.0, t0: 10, ..Default::default() };
        assert!((0..21).all(|k| coefficient(&r, k).is_finite()));
        assert!(gain(r, 1000.0).abs() < 0.5);
    }

    #[test]
    fn rii_coupe_bande_50_hz_et_passe_bas() {
        let notch = PREREGLAGES[4].1;
        assert!(notch.rii);
        assert!(gain(notch, 50.0) < -30.0, "50 Hz : {} dB", gain(notch, 50.0));
        assert!(gain(notch, 1000.0).abs() < 0.1);
        let pb = ReglagesFiltre { type_filtre: TypeFiltre::PasseBas, f_c: 2000.0, rii: true, ..Default::default() };
        // Butterworth : -3 dB pile à f_c grâce à la pré-déformation
        assert!((gain(pb, 2000.0) + 3.01).abs() < 0.1, "f_c : {} dB", gain(pb, 2000.0));
        assert!(gain(pb, 200.0).abs() < 0.1 && gain(pb, 20_000.0) < -30.0);
        assert!((module_rii(&pb, 2000.0) - 0.5f32.sqrt()).abs() < 1e-3);
        let mut f = Filtre::new();
        f.regler(&pb);
        assert_eq!(f.retard(), 0);
    }

    #[test]
    fn rii_toujours_stable() {
        for t in TypeFiltre::TOUS {
            for (f_c, f_bas, f_haut) in [(20.0, 20.0, 30.0), (1000.0, 300.0, 3400.0), (23_000.0, 5000.0, 45_000.0), (1000.0, 3000.0, 300.0)] {
                let r = ReglagesFiltre { type_filtre: t, f_c, f_bas, f_haut, rii: true, ..Default::default() };
                let (_, a) = coefficients_rii(&r);
                for (re, im) in racines(a) {
                    assert!(re.hypot(im) < 1.0, "{t:?} {f_c} {f_bas} {f_haut} : |p| = {}", re.hypot(im));
                }
            }
        }
    }

    #[test]
    fn retard_t0_et_filtre_le_plus_long() {
        let mut f = Filtre::new();
        f.regler(&ReglagesFiltre { t0: 5000, ..Default::default() });
        assert_eq!(f.retard(), T0_MAX as usize);
        let x = sinus(1000.0, 0.1, 48_000);
        assert!(par_blocs(&x, |b| f.traiter(b)).iter().all(|v| v.is_finite()));
    }
}
