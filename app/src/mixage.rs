//! mixage : la table de mixage en ligne de commande.
//! `son` passe un fichier dans une voie de la table ou dans son filtre, fabrique ses sons de test, en donne le spectre ;
//! `projet` lance les tâches du dépôt.

#[allow(dead_code)] // seul catmull_rom (rééchantillonnage) sert ici
mod anneau;
mod fichier;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use moteur::filtre::{coefficient, coefficients_rii, module_rii, racines, Filtre, ReglagesFiltre, TypeFiltre, PREREGLAGES, T0_MAX};
use moteur::generateur::{Generateur, TypeBruit};
use moteur::niveau::{crete, lin_vers_db, rms};
use moteur::numerisation::{pas, rsb_theorique, ReglagesNumerisation, DIVISEURS};
use moteur::voie::{ReglagesVoie, Voie, VOLUME_MIN_DB};
use moteur::{BLOC, FE};
use realfft::RealFftPlanner;

#[derive(Parser)]
#[command(
    name = "mixage",
    version,
    about = "La table de mixage en ligne de commande : passer un son dans une voie ou un filtre, fabriquer les sons de test, voir un spectre, lancer et construire le projet",
    after_help = "mixage seul ouvre la table. mixage help <groupe> <commande> montre l'aide d'une commande ; man mixage après mixage installer."
)]
struct Cli {
    /// Sans commande : ouvre la table
    #[command(subcommand)]
    groupe: Option<Groupe>,
}

#[derive(Subcommand)]
enum Groupe {
    /// Ouvre la table de mixage, comme mixage seul
    Lancer,
    /// Un fichier son passé dans une voie de la table ou dans son filtre, les sons de test, un spectre
    #[command(subcommand)]
    Son(Son),
    /// Les tâches du dépôt : lancer la table, tester, construire pour Windows et le téléphone
    #[command(subcommand)]
    Projet(Projet),
    /// Installe mixage pour cet utilisateur : ~/.local/bin/mixage et les pages de man
    Installer,
}

#[derive(Subcommand)]
enum Son {
    /// Toute une voie de la table : Numérisation → Anti-bruit → Coupe-cri → Limiteur → Égaliseur → Filtre → Volume
    #[command(after_help = "Un bloc s'allume avec son nom, ou dès qu'on donne une de ses options. Les blocs vont dans l'ordre de la table.\n\nExemples :\n  mixage son voie voix.wav telephone.wav --fe 8000 --bits 8\n  mixage son voie balayage.wav replie.wav --fe 8000 --sans-anti-repliement\n  mixage son voie cri.wav sans-cri.wav --anti-bruit --apprendre --coupe-cri --seuil-cri -20\n  mixage son voie musique.mp3 radio.wav --graves -6 --rii --type passe-bande --f-bas 300 --f-haut 3400")]
    Voie(ArgsVoie),
    /// Le bloc Filtre seul : RIF du TP (simulation.py) ou RII du chap. 5, enlève une bande de fréquences ou n'écoute qu'elle
    #[command(after_help = "Exemples :\n  mixage son filtre musique.mp3 sans-voix.wav --type coupe-bande --f-bas 300 --f-haut 3400\n  mixage son filtre musique.mp3 basses.wav --type passe-bas --f-c 200 --t0 500\n  mixage son filtre voix.wav sans-50-hz.wav --prereglage rii-coupe-50-hz")]
    Filtre {
        /// Fichier d'entrée (wav, mp3, flac, m4a, mp4), ramené à 48 kHz
        entree: PathBuf,
        /// Fichier WAV de sortie : 48 kHz, 16 bits, stéréo, recalé de t_0 sur l'entrée
        sortie: PathBuf,
        #[command(flatten)]
        filtre: ArgsFiltre,
    },
    /// Un son de test de la voie Bruit dans un WAV : bruit blanc, ronflement, souffle, sinus pleine échelle, balayage
    #[command(after_help = "Exemples :\n  mixage son generer balayage.wav\n  mixage son generer sinus.wav --type sinus --duree 5")]
    Generer {
        /// Fichier WAV de sortie : 48 kHz, 16 bits, stéréo
        sortie: PathBuf,
        /// Le son
        #[arg(long = "type", value_enum, default_value = "balayage")]
        type_son: TypeSon,
        /// Durée (s, 0,1 à 600)
        #[arg(long, default_value = "10", value_parser = plage(0.1, 600.0, "s"))]
        duree: f32,
    },
    /// Spectre moyen d'un fichier (FFT de 8192 points, fenêtre de Hann) : ses pics les plus forts
    Spectre {
        /// Fichier son (wav, mp3, flac, m4a, mp4)
        fichier: PathBuf,
        /// Nombre de pics affichés
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u16).range(1..=200))]
        pics: u16,
    },
}

/// Les réglages du bloc Filtre, partagés par son filtre et son voie.
#[derive(clap::Args)]
struct ArgsFiltre {
    /// Réglages de départ, que les options ci-dessous modifient [voix par défaut]
    #[arg(long, value_enum)]
    prereglage: Option<Prereglage>,
    /// Type de filtre
    #[arg(long = "type", value_enum)]
    type_filtre: Option<Type>,
    /// Coupure du passe-bas ou du passe-haut (Hz)
    #[arg(long, value_parser = frequence)]
    f_c: Option<f32>,
    /// Bas de la bande du passe-bande ou du coupe-bande (Hz)
    #[arg(long, value_parser = frequence)]
    f_bas: Option<f32>,
    /// Haut de la bande du passe-bande ou du coupe-bande (Hz)
    #[arg(long, value_parser = frequence)]
    f_haut: Option<f32>,
    /// Retard t_0 en nombre de T_e : M = 2 t_0 + 1 coefficients (0 à 2000), RIF seulement
    #[arg(long, value_parser = clap::value_parser!(u32).range(0..=T0_MAX as i64))]
    t0: Option<u32>,
    /// Sans la fenêtre de Hamming (plus d'ondulations, transition plus raide), RIF seulement
    #[arg(long)]
    sans_hamming: bool,
    /// RII de Butterworth d'ordre 2 par la transformation bilinéaire (chap. 5) au lieu du RIF : 5 coefficients, pas de t_0
    #[arg(long)]
    rii: bool,
}

impl ArgsFiltre {
    /// Vrai si une option du filtre est donnée : dans son voie, cela allume le bloc.
    fn donne(&self) -> bool {
        self.prereglage.is_some() || self.type_filtre.is_some() || self.f_c.is_some() || self.f_bas.is_some() || self.f_haut.is_some() || self.t0.is_some() || self.sans_hamming || self.rii
    }

    fn reglages(&self) -> ReglagesFiltre {
        let mut r = PREREGLAGES[self.prereglage.unwrap_or(Prereglage::Voix) as usize].1;
        if let Some(t) = self.type_filtre {
            r.type_filtre = [TypeFiltre::PasseBas, TypeFiltre::PasseHaut, TypeFiltre::PasseBande, TypeFiltre::CoupeBande][t as usize];
        }
        r.f_c = self.f_c.unwrap_or(r.f_c);
        r.f_bas = self.f_bas.unwrap_or(r.f_bas);
        r.f_haut = self.f_haut.unwrap_or(r.f_haut);
        r.t0 = self.t0.unwrap_or(r.t0);
        r.hamming &= !self.sans_hamming;
        r.rii |= self.rii;
        let bande = matches!(r.type_filtre, TypeFiltre::PasseBande | TypeFiltre::CoupeBande);
        if bande && r.f_bas >= r.f_haut {
            Cli::command()
                .error(clap::error::ErrorKind::ValueValidation, format!("--f-bas ({} Hz) doit être sous --f-haut ({} Hz)", r.f_bas, r.f_haut))
                .exit();
        }
        r
    }
}

/// Le bloc Numérisation (chap. 3).
#[derive(clap::Args)]
struct ArgsNumerisation {
    /// Allume la Numérisation : 8 kHz, 8 bits par arrondi, avec l'anti-repliement, sauf les options ci-dessous
    #[arg(long)]
    numerisation: bool,
    /// Fréquence d'échantillonnage f_e (Hz) : 48000, 24000, 16000, 12000, 8000, 6000, 4000, 3000 ou 2000
    #[arg(long, value_parser = diviseur_fe)]
    fe: Option<u32>,
    /// Nombre de bits n du quantificateur (1 à 16) : q = 2 V_m / (2^n − 1)
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=16))]
    bits: Option<u32>,
    /// Quantification par troncature au lieu de l'arrondi
    #[arg(long)]
    troncature: bool,
    /// Sans le filtre anti-repliement avant l'échantillonneur : on entend le repliement
    #[arg(long)]
    sans_anti_repliement: bool,
}

/// Une voie entière ; chaque bloc avec ses options, sous son titre dans l'aide.
#[derive(clap::Args)]
struct ArgsVoie {
    /// Fichier d'entrée (wav, mp3, flac, m4a, mp4), ramené à 48 kHz
    entree: PathBuf,
    /// Fichier WAV de sortie : 48 kHz, 16 bits, stéréo, recalé sur l'entrée
    sortie: PathBuf,
    #[command(flatten, next_help_heading = "Numérisation, chap. 3")]
    numerisation: ArgsNumerisation,
    /// Allume l'Anti-bruit : soustraction spectrale du bruit de fond, puis une porte
    #[arg(long, help_heading = "Anti-bruit")]
    anti_bruit: bool,
    /// Porte (dBFS, −80 à −20) : sous ce niveau le son baisse de 30 dB [−50]
    #[arg(long, help_heading = "Anti-bruit", allow_negative_numbers = true, value_parser = plage(-80.0, -20.0, "dB"))]
    porte: Option<f32>,
    /// Apprend le bruit sur la première seconde du fichier, qui doit être la pièce sans parole
    #[arg(long, help_heading = "Anti-bruit")]
    apprendre: bool,
    /// Allume le Coupe-cri : un son plus fort que le seuil est coupé
    #[arg(long, help_heading = "Coupe-cri")]
    coupe_cri: bool,
    /// Seuil du Coupe-cri (dBFS, −40 à 0) [−10]
    #[arg(long, help_heading = "Coupe-cri", allow_negative_numbers = true, value_parser = plage(-40.0, 0.0, "dB"))]
    seuil_cri: Option<f32>,
    /// Temps au-dessus du seuil avant de couper (ms, 1 à 15) [5]
    #[arg(long, help_heading = "Coupe-cri", value_parser = plage(1.0, 15.0, "ms"))]
    reaction: Option<f32>,
    /// Allume le Limiteur : y = g x, g = min(1, S / |x|)
    #[arg(long, help_heading = "Limiteur")]
    limiteur: bool,
    /// Seuil S du Limiteur (dBFS, −40 à 0) [−12]
    #[arg(long, help_heading = "Limiteur", allow_negative_numbers = true, value_parser = plage(-40.0, 0.0, "dB"))]
    seuil_limiteur: Option<f32>,
    /// Temps pour remonter après un pic (ms, 10 à 2000) [150]
    #[arg(long, help_heading = "Limiteur", value_parser = plage(10.0, 2000.0, "ms"))]
    relache: Option<f32>,
    /// Graves, passe-bas sous 250 Hz (dB, −12 à +12)
    #[arg(long, help_heading = "Égaliseur RIF", allow_negative_numbers = true, value_parser = plage(-12.0, 12.0, "dB"))]
    graves: Option<f32>,
    /// Médiums, passe-bande de 250 à 4000 Hz (dB, −12 à +12)
    #[arg(long, help_heading = "Égaliseur RIF", allow_negative_numbers = true, value_parser = plage(-12.0, 12.0, "dB"))]
    mediums: Option<f32>,
    /// Aigus, passe-haut au-dessus de 4000 Hz (dB, −12 à +12)
    #[arg(long, help_heading = "Égaliseur RIF", allow_negative_numbers = true, value_parser = plage(-12.0, 12.0, "dB"))]
    aigus: Option<f32>,
    /// Allume le Filtre, préréglage voix sauf les options ci-dessous
    #[arg(long, help_heading = "Filtre")]
    filtre: bool,
    #[command(flatten, next_help_heading = "Filtre")]
    reglages_filtre: ArgsFiltre,
    /// Volume de la voie (dB, −60 à +6) [0]
    #[arg(long, help_heading = "Volume", allow_negative_numbers = true, value_parser = plage(VOLUME_MIN_DB, 6.0, "dB"))]
    volume: Option<f32>,
}

impl ArgsVoie {
    fn reglages(&self) -> ReglagesVoie {
        let mut v = ReglagesVoie::default();
        let n = &self.numerisation;
        v.numerisation = n.numerisation || n.fe.is_some() || n.bits.is_some() || n.troncature || n.sans_anti_repliement;
        let defaut = v.reglages_numerisation;
        v.reglages_numerisation = ReglagesNumerisation {
            diviseur: n.fe.unwrap_or(defaut.diviseur),
            bits: n.bits.unwrap_or(defaut.bits),
            troncature: n.troncature,
            anti_repliement: !n.sans_anti_repliement,
        };
        v.anti_bruit = self.anti_bruit || self.porte.is_some() || self.apprendre;
        v.porte_db = self.porte.unwrap_or(v.porte_db);
        // le compteur change avant le premier bloc : la voie apprend sa première seconde
        v.apprendre = self.apprendre as u32;
        v.coupe_cri = self.coupe_cri || self.seuil_cri.is_some() || self.reaction.is_some();
        v.seuil_cri_db = self.seuil_cri.unwrap_or(v.seuil_cri_db);
        v.reaction_cri_ms = self.reaction.unwrap_or(v.reaction_cri_ms);
        v.limiteur = self.limiteur || self.seuil_limiteur.is_some() || self.relache.is_some();
        v.seuil_limiteur_db = self.seuil_limiteur.unwrap_or(v.seuil_limiteur_db);
        v.relache_ms = self.relache.unwrap_or(v.relache_ms);
        v.graves_db = self.graves.unwrap_or(0.0);
        v.mediums_db = self.mediums.unwrap_or(0.0);
        v.aigus_db = self.aigus.unwrap_or(0.0);
        v.filtre = self.filtre || self.reglages_filtre.donne();
        v.reglages_filtre = self.reglages_filtre.reglages();
        v.volume_db = self.volume.unwrap_or(0.0);
        v
    }
}

/// Les sons de la voie Bruit, dans l'ordre de TypeBruit::TOUS.
#[derive(Clone, Copy, ValueEnum)]
enum TypeSon {
    /// Bruit blanc à −20 dBFS
    Blanc,
    /// 50 Hz et ses harmoniques à −20 dBFS
    Ronflement,
    /// Bruit rose à −20 dBFS
    Souffle,
    /// 1 kHz, crête 1 : le sinus pleine échelle de RSB = 6 n + 1,76 dB
    Sinus,
    /// 20 Hz à 20 kHz en 10 s, crête 0,5 : pour entendre le repliement
    Balayage,
}

#[derive(Subcommand)]
enum Projet {
    /// Construit et ouvre la table (cargo run --release -p table-de-mixage)
    Lancer,
    /// Tous les tests du moteur, de la table et de mixage (cargo test --release --workspace)
    Test,
    /// Le zip Windows (bash packaging/windows.sh)
    Windows,
    /// L'appli Android « Micro table » (telephone/construire.sh)
    Telephone,
}

#[derive(Clone, Copy, ValueEnum)]
enum Type {
    PasseBas,
    PasseHaut,
    PasseBande,
    CoupeBande,
}

/// Les préréglages de l'onglet Filtres (valeurs de simulation.py), dans le même ordre.
#[derive(Clone, Copy, ValueEnum)]
enum Prereglage {
    /// Passe-bande 300 à 3400 Hz, M = 201 (FILTRE_VOIX)
    Voix,
    /// TP 24/11 : passe-bande 15 à 30 kHz, t_0 = 60 T_e
    TpPasseBande,
    /// TP : passe-bas f_c = 45 kHz, t_0 = 10 T_e
    TpPasseBas,
    /// RII d'ordre 2, passe-bande 300 à 3400 Hz : 5 coefficients, à comparer à voix
    RiiVoix,
    /// RII d'ordre 2, coupe-bande centré sur 50 Hz (40 à 62,5 Hz), contre le ronflement
    #[value(name = "rii-coupe-50-hz")]
    RiiCoupe50Hz,
}

/// Une valeur entre `min` et `max`, virgule ou point, signe moins ordinaire ou typographique.
fn plage(min: f32, max: f32, unite: &'static str) -> impl Fn(&str) -> Result<f32, String> + Clone + Send + Sync + 'static {
    move |s: &str| {
        let v: f32 = s.replace(',', ".").replace('−', "-").parse().map_err(|_| format!("« {s} » n'est pas un nombre"))?;
        if (min..=max).contains(&v) {
            Ok(v)
        } else {
            Err(format!("{s} {unite} : il faut une valeur entre {min} et {max} {unite}"))
        }
    }
}

/// f_e en Hz, rendue comme diviseur de 48 kHz.
fn diviseur_fe(s: &str) -> Result<u32, String> {
    let liste = DIVISEURS.map(|d| (FE as u32 / d).to_string()).join(", ");
    let f: u32 = s.parse().map_err(|_| format!("« {s} » n'est pas un nombre de hertz ; f_e vaut {liste}"))?;
    DIVISEURS.into_iter().find(|&d| FE as u32 / d == f && FE as u32 % d == 0).ok_or(format!("{f} Hz : f_e vaut {liste}"))
}

fn frequence(s: &str) -> Result<f32, String> {
    let f: f32 = s.parse().map_err(|_| format!("« {s} » n'est pas un nombre de hertz"))?;
    if !f.is_finite() || f <= 0.0 || f > 100_000.0 {
        return Err(format!("{s} Hz : il faut une fréquence entre 0 et 100 000 Hz"));
    }
    Ok(f)
}

fn main() -> ExitCode {
    if std::env::var_os("RUST_BACKTRACE").is_none() {
        // une panique imprévue : une ligne, pas de pile d'appels
        std::panic::set_hook(Box::new(|info| {
            let p = info.payload();
            let m = p.downcast_ref::<&str>().map(|m| m.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
            eprintln!("mixage : erreur interne : {m} (RUST_BACKTRACE=1 pour le détail)");
        }));
    }
    let r = match Cli::parse().groupe {
        None | Some(Groupe::Lancer) => lancer_table(),
        Some(Groupe::Son(Son::Voie(a))) => voie(&a.entree, &a.sortie, &a.reglages()).map(|()| 0),
        Some(Groupe::Son(Son::Filtre { entree, sortie, filtre: f })) => filtre(&entree, &sortie, &f.reglages()).map(|()| 0),
        Some(Groupe::Son(Son::Generer { sortie, type_son, duree })) => generer(&sortie, TypeBruit::TOUS[type_son as usize], duree).map(|()| 0),
        Some(Groupe::Son(Son::Spectre { fichier, pics })) => spectre(&fichier, pics as usize).map(|()| 0),
        Some(Groupe::Projet(p)) => projet(p),
        Some(Groupe::Installer) => installer().map(|()| 0),
    };
    match r {
        Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
        Err(e) => {
            eprintln!("mixage : erreur : {e}");
            ExitCode::from(1)
        }
    }
}

fn filtre(entree: &Path, sortie: &Path, r: &ReglagesFiltre) -> Result<(), String> {
    let (g, d) = fichier::decoder_fichier(entree)?;
    let bande = matches!(r.type_filtre, TypeFiltre::PasseBande | TypeFiltre::CoupeBande);
    let utiles = if bande { [("f_bas", r.f_bas), ("f_haut", r.f_haut)].to_vec() } else { vec![("f_c", r.f_c)] };
    for (nom, f) in &utiles {
        if *f > FE / 2.0 {
            eprintln!("attention : {nom} = {f} Hz dépasse FE/2 = 24 000 Hz, ramenée à 24 000 Hz (Shannon)");
        }
    }
    let (yg, yd) = (filtrer(&g, r), filtrer(&d, r));
    ecrire_wav(sortie, &yg, &yd)?;

    println!("filtre {}", decrire_filtre(r));
    if r.rii {
        let (b, a) = coefficients_rii(r);
        let p = racines(a);
        let module = p.iter().map(|(x, y)| x.hypot(*y)).fold(0.0, f64::max);
        println!("H(z) = ({:.6} {:+.6} z^-1 {:+.6} z^-2) / (1 {:+.6} z^-1 {:+.6} z^-2)", b[0], b[1], b[2], a[1], a[2]);
        println!("y[n] = {:.6} x[n] {:+.6} x[n-1] {:+.6} x[n-2] {:+.6} y[n-1] {:+.6} y[n-2]", b[0], b[1], b[2], -a[1], -a[2]);
        let pz = |(x, y): (f64, f64)| if y == 0.0 { format!("{x:.4}") } else { format!("{x:.4} {:+.4} j", y) };
        println!("pôles {} et {}, |p| max = {module:.4} : {}", pz(p[0]), pz(p[1]), if module < 1.0 { "stable" } else { "instable" });
    }
    let bandes: Vec<String> = bande_3db(r).iter().map(|(a, b)| format!("{a:.0} à {b:.0} Hz")).collect();
    println!("bande passante à -3 dB : {}", bandes.join(", "));
    let niveau = |x: &[f32], y: &[f32]| lin_vers_db(rms(x).hypot(rms(y)) / 2f32.sqrt());
    println!("niveau efficace : entrée {:.1} dBFS, sortie {:.1} dBFS", niveau(&g, &d), niveau(&yg, &yd));
    println!("{:.1} s écrites dans {}", yg.len() as f32 / FE, sortie.display());
    Ok(())
}

/// Le filtre en une ligne : type, fréquences, réalisation.
fn decrire_filtre(r: &ReglagesFiltre) -> String {
    let bande = matches!(r.type_filtre, TypeFiltre::PasseBande | TypeFiltre::CoupeBande);
    let f = if bande { format!("f_bas = {} Hz, f_haut = {} Hz", r.f_bas, r.f_haut) } else { format!("f_c = {} Hz", r.f_c) };
    if r.rii {
        format!("{}, {f}, RII de Butterworth d'ordre 2 par la transformation bilinéaire, 5 coefficients", r.type_filtre.nom())
    } else {
        let fenetre = if r.hamming { "fenêtre de Hamming" } else { "sans fenêtre" };
        format!("{}, {f}, RIF, t_0 = {} T_e ({:.2} ms), M = {}, {fenetre}", r.type_filtre.nom(), r.t0, r.t0 as f32 / FE * 1000.0, 2 * r.t0 + 1)
    }
}

/// y = h * x par blocs comme dans la table, puis recalé de t_0 comme filtrer() dans simulation.py.
fn filtrer(x: &[f32], r: &ReglagesFiltre) -> Vec<f32> {
    let mut f = Filtre::new();
    f.regler(r);
    par_blocs(x, |b| {
        f.traiter(b);
        f.retard()
    })
}

/// x passé bloc par bloc comme dans la table, des zéros après la fin, puis recalé du retard que rend `traiter`.
fn par_blocs(x: &[f32], mut traiter: impl FnMut(&mut [f32]) -> usize) -> Vec<f32> {
    let mut y = Vec::with_capacity(x.len() + 4 * BLOC);
    let mut bloc = [0.0; BLOC];
    let mut retard = 0;
    while y.len() < x.len() + retard {
        let debut = y.len();
        for (k, b) in bloc.iter_mut().enumerate() {
            *b = x.get(debut + k).copied().unwrap_or(0.0);
        }
        retard = traiter(&mut bloc);
        y.extend_from_slice(&bloc);
    }
    y[retard..retard + x.len()].to_vec()
}

/// WAV 48 kHz, 16 bits, stéréo.
fn ecrire_wav(sortie: &Path, g: &[f32], d: &[f32]) -> Result<(), String> {
    let spec = hound::WavSpec { channels: 2, sample_rate: FE as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let ecrire = |e: hound::Error| format!("{} : {e}", sortie.display());
    let mut w = hound::WavWriter::create(sortie, spec).map_err(ecrire)?;
    for (a, b) in g.iter().zip(d) {
        for v in [a, b] {
            w.write_sample((v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).map_err(ecrire)?;
        }
    }
    w.finalize().map_err(ecrire)
}

/// Le fichier passé dans une voie de la table, chaque côté dans la sienne.
fn voie(entree: &Path, sortie: &Path, v: &ReglagesVoie) -> Result<(), String> {
    let (g, d) = fichier::decoder_fichier(entree)?;
    let passer = |x: &[f32]| {
        let mut voie = Voie::new();
        let mut sonde = [0.0; BLOC];
        let mut coupes = 0;
        let y = par_blocs(x, |b| {
            voie.traiter(v, b, &mut sonde);
            coupes += voie.coupe() as usize;
            voie.retard()
        });
        (y, coupes, voie.rsb_total_db(), voie.retard())
    };
    let ((yg, coupes, rsb, retard), (yd, _, _, _)) = (passer(&g), passer(&d));
    ecrire_wav(sortie, &yg, &yd)?;

    let n = &v.reglages_numerisation;
    let mut blocs = Vec::new();
    if v.numerisation {
        let anti = if n.anti_repliement { "avec l'anti-repliement" } else { "sans anti-repliement" };
        let q = if n.troncature { "troncature" } else { "arrondi" };
        blocs.push(format!("Numérisation (f_e = {} Hz, {} bits par {q}, {anti})", n.fe(), n.bits));
    }
    if v.anti_bruit {
        blocs.push(format!("Anti-bruit (porte {} dB{})", v.porte_db, if v.apprendre > 0 { ", bruit appris sur la 1re seconde" } else { "" }));
    }
    if v.coupe_cri {
        blocs.push(format!("Coupe-cri (seuil {} dB, réaction {} ms)", v.seuil_cri_db, v.reaction_cri_ms));
    }
    if v.limiteur {
        blocs.push(format!("Limiteur (seuil {} dB, relâche {} ms)", v.seuil_limiteur_db, v.relache_ms));
    }
    if [v.graves_db, v.mediums_db, v.aigus_db].iter().any(|g| *g != 0.0) {
        blocs.push(format!("Égaliseur (graves {:+} dB, médiums {:+} dB, aigus {:+} dB)", v.graves_db, v.mediums_db, v.aigus_db));
    }
    if v.filtre {
        blocs.push(format!("Filtre ({})", decrire_filtre(&v.reglages_filtre)));
    }
    blocs.push(format!("volume {:+} dB", v.volume_db));
    println!("voie : {}", blocs.join(" → "));
    if v.numerisation {
        println!("q = 2 V_m / (2^n − 1) = {:.6} V_m, {} niveaux", pas(n.bits), 1u32 << n.bits);
        match rsb {
            Some(r) => println!("RSB mesuré {r:.1} dB, contre 6 n + 1,76 = {:.1} dB pour un sinus pleine échelle", rsb_theorique(n.bits)),
            None => println!("RSB : le fichier est silencieux"),
        }
    }
    if v.coupe_cri {
        println!("Coupe-cri : son coupé pendant {:.2} s", (coupes * BLOC) as f32 / FE);
    }
    let niveau = |x: &[f32], y: &[f32]| lin_vers_db(rms(x).hypot(rms(y)) / 2f32.sqrt());
    println!("niveau efficace : entrée {:.1} dBFS, sortie {:.1} dBFS", niveau(&g, &d), niveau(&yg, &yd));
    println!("crête de sortie {:.1} dBFS", lin_vers_db(crete(&yg).max(crete(&yd))));
    println!("retard de la voie {:.1} ms, enlevé dans le fichier", retard as f32 / FE * 1000.0);
    println!("{:.1} s écrites dans {}", yg.len() as f32 / FE, sortie.display());
    Ok(())
}

/// Un son de test de la voie Bruit, le même à gauche et à droite.
fn generer(sortie: &Path, t: TypeBruit, duree: f32) -> Result<(), String> {
    let mut g = Generateur::new(1);
    g.set_type(t);
    let mut x = vec![0.0; (duree * FE) as usize];
    for bloc in x.chunks_mut(BLOC) {
        g.remplir(bloc);
    }
    ecrire_wav(sortie, &x, &x)?;
    println!("{}, {duree} s, crête {:.1} dBFS, efficace {:.1} dBFS, écrit dans {}", t.nom(), lin_vers_db(crete(&x)), lin_vers_db(rms(&x)), sortie.display());
    Ok(())
}

/// Les bandes où |H(f)| ≥ max|H| / √2, comme « bande passante à -3 dB » dans simulation.py.
fn bande_3db(r: &ReglagesFiltre) -> Vec<(f32, f32)> {
    const N: usize = 16_384;
    let module: Vec<f32> = if r.rii {
        (0..=N / 2).map(|k| module_rii(r, k as f32 * FE / N as f32)).collect()
    } else {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N);
        let mut h = fft.make_input_vec();
        for (k, v) in h.iter_mut().take(2 * r.t0.min(T0_MAX) as usize + 1).enumerate() {
            *v = coefficient(r, k);
        }
        let mut spectre = fft.make_output_vec();
        let _ = fft.process(&mut h, &mut spectre);
        spectre.iter().map(|c| c.norm()).collect()
    };
    let seuil = module.iter().copied().fold(0.0, f32::max) / 2f32.sqrt();
    let df = FE / N as f32;
    let mut bandes = Vec::new();
    let mut debut = None;
    for (k, &m) in module.iter().enumerate() {
        match (m >= seuil, debut) {
            (true, None) => debut = Some(k),
            (false, Some(d)) => {
                bandes.push((d as f32 * df, (k - 1) as f32 * df));
                debut = None;
            }
            _ => {}
        }
    }
    if let Some(d) = debut {
        bandes.push((d as f32 * df, (module.len() - 1) as f32 * df));
    }
    bandes
}

fn spectre(chemin: &Path, pics: usize) -> Result<(), String> {
    const N: usize = 8192;
    let (g, d) = fichier::decoder_fichier(chemin)?;
    let x: Vec<f32> = g.iter().zip(&d).map(|(a, b)| (a + b) / 2.0).collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N);
    let hann: Vec<f32> = (0..N).map(|k| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * k as f32 / (N - 1) as f32).cos()).collect();
    let mut entree = fft.make_input_vec();
    let mut sortie = fft.make_output_vec();
    let mut moyenne = vec![0.0f32; N / 2 + 1];
    // moyenne des modules sur des tranches qui se recouvrent de moitié (le son trop court est complété de zéros)
    let mut tranches = 0;
    let mut debut = 0;
    loop {
        for (k, e) in entree.iter_mut().enumerate() {
            *e = x.get(debut + k).copied().unwrap_or(0.0) * hann[k];
        }
        let _ = fft.process(&mut entree, &mut sortie);
        for (m, c) in moyenne.iter_mut().zip(&sortie) {
            *m += c.norm();
        }
        tranches += 1;
        debut += N / 2;
        if debut + N > x.len() {
            break;
        }
    }
    // un sinus pleine échelle donne 0 dBFS
    let norme = 2.0 / (hann.iter().sum::<f32>() * tranches as f32);
    let db: Vec<f32> = moyenne.iter().map(|m| lin_vers_db(m * norme)).collect();
    let df = FE / N as f32;
    let mut trouves: Vec<(f32, f32)> = (1..db.len() - 1)
        .filter(|&k| db[k] > db[k - 1] && db[k] >= db[k + 1] && db[k] > -100.0)
        .map(|k| {
            // sommet de la parabole par les trois points : la fréquence entre deux raies
            let (a, b, c) = (db[k - 1], db[k], db[k + 1]);
            let dk = 0.5 * (a - c) / (a - 2.0 * b + c);
            ((k as f32 + dk) * df, b - 0.25 * (a - c) * dk)
        })
        .collect();
    trouves.sort_by(|p, q| q.1.total_cmp(&p.1));
    println!("{} : {:.1} s à 48 kHz, {} tranches de N = {N}, Δf = {df:.2} Hz", chemin.display(), x.len() as f32 / FE, tranches);
    println!("{:>10}  {:>8}", "f (Hz)", "dBFS");
    for (f, niveau) in trouves.iter().take(pics) {
        println!("{f:>10.1}  {niveau:>8.1}");
    }
    Ok(())
}

/// Ouvre la table sans l'attendre : MIXAGE_TABLE si on le donne, sinon le programme posé à côté de mixage,
/// sinon celui de target/release du dépôt, sinon cargo la construit puis la lance.
fn lancer_table() -> Result<i32, String> {
    let nom = format!("table-de-mixage{}", std::env::consts::EXE_SUFFIX);
    let table = match std::env::var_os("MIXAGE_TABLE") {
        Some(p) => Some(PathBuf::from(p)).filter(|p| p.is_file()).ok_or_else(|| "MIXAGE_TABLE ne désigne pas un programme".to_string())?,
        None => {
            let voisin = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(&nom)));
            let depot = racine().ok().map(|r| r.join("target").join("release").join(&nom));
            match [voisin, depot].into_iter().flatten().find(|p| p.is_file()) {
                Some(p) => p,
                None => {
                    eprintln!("la table n'est pas encore construite : cargo la construit puis la lance");
                    return projet(Projet::Lancer);
                }
            }
        }
    };
    let mut c = Command::new(&table);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        // son propre groupe : fermer le terminal ne ferme pas la table
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    c.spawn().map_err(|e| format!("{} : {e}", table.display()))?;
    println!("table de mixage ouverte : {}", table.display());
    Ok(0)
}

/// Le dossier du dépôt, connu à la construction.
fn racine() -> Result<PathBuf, String> {
    let r = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    r.canonicalize().map_err(|_| format!("dépôt introuvable : {} (mixage a été construit ailleurs ?)", r.display()))
}

fn projet(p: Projet) -> Result<i32, String> {
    let (programme, args): (&str, &[&str]) = match p {
        Projet::Lancer => ("cargo", &["run", "--release", "-p", "table-de-mixage"]),
        Projet::Test => ("cargo", &["test", "--release", "--workspace"]),
        Projet::Windows => ("bash", &["packaging/windows.sh"]),
        Projet::Telephone => ("bash", &["telephone/construire.sh"]),
    };
    let statut = Command::new(programme)
        .args(args)
        .current_dir(racine()?)
        .status()
        .map_err(|e| format!("{programme} n'a pas pu être lancé : {e}"))?;
    Ok(statut.code().unwrap_or(1))
}

fn installer() -> Result<(), String> {
    let maison = PathBuf::from(std::env::var_os("HOME").ok_or("HOME n'est pas défini")?);
    let (bin, man) = (maison.join(".local/bin"), maison.join(".local/share/man/man1"));
    for d in [&bin, &man] {
        std::fs::create_dir_all(d).map_err(|e| format!("{} : {e}", d.display()))?;
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let cible = bin.join("mixage");
    // la table voyage avec mixage : `mixage` seul la trouve à côté de lui
    let table = exe.with_file_name(format!("table-de-mixage{}", std::env::consts::EXE_SUFFIX));
    for (source, dest) in [(&exe, cible.clone()), (&table, bin.join("table-de-mixage"))] {
        if !source.is_file() || *source == dest {
            continue;
        }
        let _ = std::fs::remove_file(&dest);
        std::fs::copy(source, &dest).map_err(|e| format!("{} : {e}", dest.display()))?;
        println!("commande : {}", dest.display());
    }
    // une page par commande, tirées de l'arbre clap qui fait aussi --help et mixage help
    let mut pages = 0;
    let mut ecrire = |cmd: &clap::Command, nom: String| -> Result<(), String> {
        let mut tampon = Vec::new();
        let cmd = cmd.clone().name(clap::builder::Str::from(&*nom.clone().leak()));
        clap_mangen::Man::new(cmd).render(&mut tampon).map_err(|e| e.to_string())?;
        let page = man.join(format!("{nom}.1"));
        std::fs::write(&page, tampon).map_err(|e| format!("{} : {e}", page.display()))?;
        pages += 1;
        Ok(())
    };
    let c = Cli::command();
    ecrire(&c, "mixage".into())?;
    for g in c.get_subcommands() {
        let ng = format!("mixage-{}", g.get_name());
        ecrire(g, ng.clone())?;
        for sc in g.get_subcommands() {
            ecrire(sc, format!("{ng}-{}", sc.get_name()))?;
        }
    }
    println!("pages de man : {pages} dans {}", man.display());
    println!("dépôt : {}", racine()?.display());
    Ok(())
}
