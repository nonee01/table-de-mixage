//! Bloc Numérisation (chap. 3) : ce que deviendrait la voie passée dans un CAN plus lent et moins fin.
//! Filtre anti-repliement (diapo 20), échantillonneur-bloqueur à f_e (diapo 22), quantificateur sur
//! n bits par arrondi ou troncature (diapos 22 à 30), puis restitution par un passe-bas à f_e/2 (diapo 16).
//! Les deux passe-bas sont le RIF du TP.

use crate::filtre::{Filtre, ReglagesFiltre, TypeFiltre};
use crate::niveau::lin_vers_db;
use crate::FE;

/// f_e = FE / diviseur : 48, 24, 16, 12, 8, 6, 4, 3 et 2 kHz.
pub const DIVISEURS: [u32; 9] = [1, 2, 3, 4, 6, 8, 12, 16, 24];
/// t_0 des deux passe-bas, en T_e : M = 201, comme le préréglage voix.
const T0: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReglagesNumerisation {
    pub diviseur: u32,
    pub anti_repliement: bool,
    pub bits: u32,
    pub troncature: bool,
}

impl Default for ReglagesNumerisation {
    fn default() -> Self {
        ReglagesNumerisation { diviseur: 6, anti_repliement: true, bits: 8, troncature: false }
    }
}

impl ReglagesNumerisation {
    pub fn fe(&self) -> f32 {
        FE / self.diviseur.max(1) as f32
    }

    /// Retard des deux passe-bas (échantillons à FE) : t_0 chacun.
    pub fn retard(&self) -> usize {
        T0 as usize * (1 + self.anti_repliement as usize)
    }
}

/// Pas de quantification q = 2 V_m / (2ⁿ − 1) avec V_m = 1, la pleine échelle (diapo 22).
pub fn pas(bits: u32) -> f32 {
    2.0 / ((1u64 << bits.clamp(1, 24)) - 1) as f32
}

/// Le niveau le plus proche (arrondi) ou celui du dessous (troncature), parmi les 2ⁿ niveaux de −V_m à +V_m.
pub fn quantifier(x: f32, bits: u32, troncature: bool) -> f32 {
    let q = pas(bits);
    let u = (x.clamp(-1.0, 1.0) + 1.0) / q;
    let k = if troncature { u.floor() } else { u.round() };
    k.min(((1u64 << bits.clamp(1, 24)) - 1) as f32) * q - 1.0
}

/// RSB théorique d'un sinus pleine échelle sur n bits : 6 n + 1,76 dB (diapo 27).
pub fn rsb_theorique(bits: u32) -> f32 {
    6.0 * bits as f32 + 1.76
}

fn passe_bas(fc: f32) -> ReglagesFiltre {
    ReglagesFiltre { type_filtre: TypeFiltre::PasseBas, f_c: fc, t0: T0, hamming: true, rii: false, ..Default::default() }
}

pub struct Numerisation {
    anti: Filtre,
    restitution: Filtre,
    anti_avant: bool,
    tenu: f32,
    compteur: u32,
    /// Puissances moyennes de V* et de l'erreur ε = Vq − V* (diapo 30).
    p_signal: f32,
    p_erreur: f32,
    /// Les mêmes, sommées depuis le début : le RSB d'un fichier entier.
    somme_signal: f64,
    somme_erreur: f64,
}

impl Numerisation {
    pub fn new() -> Self {
        Numerisation { anti: Filtre::new(), restitution: Filtre::new(), anti_avant: false, tenu: 0.0, compteur: 0, p_signal: 0.0, p_erreur: 0.0, somme_signal: 0.0, somme_erreur: 0.0 }
    }

    pub fn traiter(&mut self, r: &ReglagesNumerisation, x: &mut [f32]) {
        let fc = r.fe() / 2.0;
        if r.anti_repliement {
            if !self.anti_avant {
                self.anti.vider();
            }
            self.anti.regler(&passe_bas(fc));
            self.anti.traiter(x);
        }
        self.anti_avant = r.anti_repliement;
        let (mut ps, mut pe) = (0.0, 0.0);
        for v in x.iter_mut() {
            if self.compteur == 0 {
                self.tenu = *v;
            }
            self.compteur = (self.compteur + 1) % r.diviseur.max(1);
            let vq = quantifier(self.tenu, r.bits, r.troncature);
            ps += self.tenu * self.tenu;
            pe += (vq - self.tenu) * (vq - self.tenu);
            *v = vq;
        }
        self.somme_signal += ps as f64;
        self.somme_erreur += pe as f64;
        let n = x.len() as f32;
        self.p_signal += 0.05 * (ps / n - self.p_signal);
        self.p_erreur += 0.05 * (pe / n - self.p_erreur);
        self.restitution.regler(&passe_bas(fc));
        self.restitution.traiter(x);
    }

    /// RSB mesuré en dB, None dans le silence.
    pub fn rsb_db(&self) -> Option<f32> {
        (self.p_signal > 1e-8).then(|| lin_vers_db((self.p_signal / self.p_erreur.max(1e-20)).sqrt()))
    }

    /// RSB depuis le premier échantillon, en dB ; None si tout était silence.
    pub fn rsb_total_db(&self) -> Option<f32> {
        (self.somme_signal > 1e-6).then(|| 10.0 * (self.somme_signal / self.somme_erreur.max(1e-20)).log10() as f32)
    }

    pub fn retard(&self) -> usize {
        T0 as usize * (1 + self.anti_avant as usize)
    }
}

impl Default for Numerisation {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::essais::{amplitude_a, par_blocs, sinus};

    fn numeriser(r: ReglagesNumerisation, x: &[f32]) -> (Vec<f32>, Option<f32>) {
        let mut n = Numerisation::new();
        let y = par_blocs(x, |b| n.traiter(&r, b));
        (y, n.rsb_db())
    }

    #[test]
    fn pas_de_l_exemple_du_cours() {
        // diapo 22 : ±5 V sur 8 bits donne q = 39 mV
        assert!((5.0 * pas(8) - 0.039).abs() < 0.001);
        assert_eq!(quantifier(1.0, 3, false), 1.0);
        assert_eq!(quantifier(-1.0, 3, true), -1.0);
        let q = pas(3);
        // l'erreur reste sous q/2 par arrondi, entre −q et 0 par troncature (diapo 30)
        for k in 0..1000 {
            let x = -1.0 + 2.0 * k as f32 / 1000.0;
            assert!((quantifier(x, 3, false) - x).abs() <= q / 2.0 + 1e-6);
            let e = quantifier(x, 3, true) - x;
            assert!(e <= 1e-6 && e > -q - 1e-6, "{x} : {e}");
        }
    }

    #[test]
    fn rsb_mesure_suit_six_n_plus_1_76() {
        let x = sinus(997.0, 1.0, 48_000);
        for bits in [4, 8, 12] {
            let r = ReglagesNumerisation { diviseur: 1, bits, ..Default::default() };
            let rsb = numeriser(r, &x).1.unwrap();
            assert!((rsb - rsb_theorique(bits)).abs() < 1.5, "{bits} bits : {rsb} dB, théorie {}", rsb_theorique(bits));
            let mut n = Numerisation::new();
            par_blocs(&x, |b| n.traiter(&r, b));
            assert!((n.rsb_total_db().unwrap() - rsb).abs() < 0.5);
            assert_eq!(n.retard(), r.retard());
        }
    }

    #[test]
    fn repliement_sans_le_filtre_et_pas_avec() {
        // 5 kHz échantillonné à 8 kHz se replie à 8 − 5 = 3 kHz
        let x = sinus(5000.0, 0.5, 48_000);
        let r = ReglagesNumerisation { diviseur: 6, bits: 16, anti_repliement: false, troncature: false };
        let (sans, _) = numeriser(r, &x);
        let (avec, _) = numeriser(ReglagesNumerisation { anti_repliement: true, ..r }, &x);
        let db = |y: &[f32]| lin_vers_db(amplitude_a(y, 3000.0) / 0.5);
        assert!(db(&sans) > -6.0, "sans filtre : {} dB", db(&sans));
        assert!(db(&avec) < -40.0, "avec filtre : {} dB", db(&avec));
        // une fréquence sous f_e/2 passe
        let x = sinus(1000.0, 0.5, 48_000);
        assert!(lin_vers_db(amplitude_a(&numeriser(r, &x).0, 1000.0) / 0.5) > -1.0);
    }
}
