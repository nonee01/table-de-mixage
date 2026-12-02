//! Le tracé : entrée en gris, sortie à l'encre, en temps (200 ms) ou en fréquence (0 à 24 kHz),
//! avec |H(f)| théorique de l'égaliseur et du filtre de la voie en tirets, comme dans simulation.py.

use eframe::egui::Ui;
use egui_plot::{HLine, Legend, Line, LineStyle, Plot};
use moteur::egaliseur::{passe_bande, passe_bas, passe_haut, COUPURE_BASSE, COUPURE_HAUTE, M};
use moteur::filtre::{coefficient, module_rii, T0_MAX};
use moteur::niveau::db_vers_lin;
use moteur::voie::ReglagesVoie;
use moteur::FE;
use realfft::RealFftPlanner;
use ringbuf::traits::Consumer;
use ringbuf::HeapCons;

use crate::style;
use crate::ui::Vue;

/// Longueur de la TF du spectre.
pub const TF: usize = 4096;
const GARDE: usize = 9_600; // 200 ms

/// Spectre en dB par rapport à un sinus pleine échelle, fenêtre de Hann, cases de 0 à FE/2.
pub fn spectre_db(x: &[f32]) -> Vec<f32> {
    let mut t: Vec<f32> = (0..TF)
        .map(|i| {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / TF as f32).cos();
            x.get(i).copied().unwrap_or(0.0) * w
        })
        .collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(TF);
    let mut s = fft.make_output_vec();
    let _ = fft.process(&mut t, &mut s);
    // un sinus d'amplitude 1 donne |X| = somme(w) / 2 = TF / 4 dans sa case
    let reference = TF as f32 / 4.0;
    s.iter().map(|c| 20.0 * (c.norm() / reference).max(1e-7).log10()).collect()
}

/// Vrai si |H(f)| ne change pas entre ces deux réglages (le volume et les blocs non linéaires n'y sont pas).
pub fn meme_reponse(a: &ReglagesVoie, b: &ReglagesVoie) -> bool {
    (a.graves_db, a.mediums_db, a.aigus_db, a.filtre, a.reglages_filtre) == (b.graves_db, b.mediums_db, b.aigus_db, b.filtre, b.reglages_filtre)
}

/// |H(f)| en dB de l'égaliseur et du filtre d'une voie, de 0 à FE/2. None si les deux sont à plat.
pub fn reponse_db(v: &ReglagesVoie) -> Option<Vec<[f64; 2]>> {
    const N: usize = 16_384; // ≥ 2 T0_MAX + 1
    let gains = [v.graves_db, v.mediums_db, v.aigus_db];
    let egaliseur = gains.iter().any(|g| *g != 0.0);
    if !egaliseur && !v.filtre {
        return None;
    }
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N);
    let module = |h: &[f32]| -> Vec<f32> {
        let mut t = fft.make_input_vec();
        t[..h.len()].copy_from_slice(h);
        let mut s = fft.make_output_vec();
        let _ = fft.process(&mut t, &mut s);
        s.iter().map(|c| c.norm()).collect()
    };
    let mut m = vec![1.0f32; N / 2 + 1];
    if egaliseur {
        let g = gains.map(db_vers_lin);
        let (b, md, a) = (passe_bas(COUPURE_BASSE, M), passe_bande(COUPURE_BASSE, COUPURE_HAUTE, M), passe_haut(COUPURE_HAUTE, M));
        let h: Vec<f32> = (0..M).map(|k| g[0] * b[k] + g[1] * md[k] + g[2] * a[k]).collect();
        m.iter_mut().zip(module(&h)).for_each(|(x, y)| *x *= y);
    }
    if v.filtre && v.reglages_filtre.rii {
        m.iter_mut().enumerate().for_each(|(k, x)| *x *= module_rii(&v.reglages_filtre, k as f32 * FE / N as f32));
    } else if v.filtre {
        let r = &v.reglages_filtre;
        let h: Vec<f32> = (0..2 * r.t0.min(T0_MAX) as usize + 1).map(|k| coefficient(r, k)).collect();
        m.iter_mut().zip(module(&h)).for_each(|(x, y)| *x *= y);
    }
    Some(m.iter().enumerate().step_by(4).map(|(k, a)| [k as f64 * FE as f64 / N as f64, 20.0 * (a.max(1e-7) as f64).log10()]).collect())
}

pub struct Trace {
    entree: Vec<f32>,
    sortie: Vec<f32>,
}

fn garder(v: &mut Vec<f32>, c: &mut HeapCons<f32>) {
    v.extend(c.pop_iter());
    if v.len() > GARDE {
        v.drain(..v.len() - GARDE);
    }
}

fn points_temps(x: &[f32]) -> Vec<[f64; 2]> {
    let debut = GARDE.saturating_sub(x.len());
    x.iter().enumerate().map(|(i, v)| [((debut + i) as f32 / FE * 1000.0) as f64, *v as f64]).collect()
}

fn points_spectre(x: &[f32]) -> Vec<[f64; 2]> {
    let fin = &x[x.len().saturating_sub(TF)..];
    spectre_db(fin).iter().enumerate().map(|(k, db)| [(k as f32 * FE / TF as f32) as f64, *db as f64]).collect()
}

impl Trace {
    pub fn new() -> Self {
        Trace { entree: Vec::with_capacity(2 * GARDE), sortie: Vec::with_capacity(2 * GARDE) }
    }

    pub fn alimenter(&mut self, e: &mut HeapCons<f32>, s: &mut HeapCons<f32>) {
        garder(&mut self.entree, e);
        garder(&mut self.sortie, s);
    }

    /// `seuil_limiteur_db` et `seuil_cri_db` valent None quand le bloc est arrêté : pas de trait.
    /// `reponse` : |H(f)| théorique de la voie, tracé en tirets dans la vue Spectre.
    pub fn afficher(&mut self, ui: &mut Ui, vue: Vue, seuil_limiteur_db: Option<f32>, seuil_cri_db: Option<f32>, reponse: Option<&[[f64; 2]]>) {
        let plot = Plot::new(("trace", vue as u8))
            .legend(Legend::default())
            .grid_color(style::GRILLE)
            .allow_drag(false)
            .allow_zoom(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_double_click_reset(false);
        let (plot, entree, sortie) = match vue {
            Vue::Signal => (
                plot.default_x_bounds(0.0, 200.0).default_y_bounds(-1.05, 1.05).x_axis_label("t en ms"),
                points_temps(&self.entree),
                points_temps(&self.sortie),
            ),
            Vue::Spectre => (
                plot.default_x_bounds(0.0, FE as f64 / 2.0).default_y_bounds(-100.0, 14.0).x_axis_label("f en Hz").y_axis_label("niveau en dB"),
                points_spectre(&self.entree),
                points_spectre(&self.sortie),
            ),
        };
        plot.show(ui, |p| {
            p.line(Line::new("entrée", entree).color(style::ENTREE));
            p.line(Line::new("sortie", sortie).color(style::SORTIE));
            if let (Vue::Spectre, Some(h)) = (vue, reponse) {
                p.line(Line::new("|H(f)| théorique", h.to_vec()).color(style::GRIS_FONCE).style(LineStyle::dashed_dense()).width(1.5));
            }
            if vue == Vue::Signal {
                for (nom, seuil) in [("S", seuil_limiteur_db), ("T", seuil_cri_db)] {
                    if let Some(db) = seuil {
                        let a = 10f64.powf(db as f64 / 20.0);
                        for y in [a, -a] {
                            p.hline(HLine::new(nom, y).color(style::TEXTE_GRIS).style(LineStyle::dashed_loose()));
                        }
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sinus_pleine_echelle_a_zero_db() {
        // sur une case (85 · FE/TF = 996 Hz) : entre deux cases, la fenêtre de Hann perd jusqu'à 1,4 dB
        let f0 = 85.0 * moteur::FE / TF as f32;
        let x: Vec<f32> = (0..TF).map(|i| (std::f32::consts::TAU * f0 * i as f32 / moteur::FE).sin()).collect();
        let s = spectre_db(&x);
        let (k, max) = s.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        assert!(max.abs() < 0.5, "max {max} dB");
        let f = k as f32 * moteur::FE / TF as f32;
        assert!((f - f0).abs() < 1.0, "pic à {f} Hz");
    }

    #[test]
    fn reponse_du_coupe_bande() {
        let mut v = ReglagesVoie { filtre: true, ..Default::default() };
        v.reglages_filtre.type_filtre = moteur::filtre::TypeFiltre::CoupeBande;
        let h = reponse_db(&v).unwrap();
        let a = |f: f64| h.iter().min_by(|p, q| (p[0] - f).abs().total_cmp(&(q[0] - f).abs())).unwrap()[1];
        assert!(a(1000.0) < -40.0 && a(8000.0).abs() < 0.5, "{} {}", a(1000.0), a(8000.0));
        assert!(reponse_db(&ReglagesVoie::default()).is_none());
    }

    #[test]
    fn silence_tres_bas() {
        let s = spectre_db(&[0.0; TF]);
        assert!(s.iter().all(|v| !v.is_nan() && *v <= -120.0));
    }
}
