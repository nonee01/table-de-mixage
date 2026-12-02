//! mixage : le chemin des arguments manquants ou faux (usage propre, code 2, aucune panique),
//! puis un vrai filtrage et un vrai spectre sur un WAV fabriqué.

use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn mixage(args: &[&str]) -> Output {
    // aucun essai ne doit ouvrir la vraie table : MIXAGE_TABLE pointe vers un programme absent par défaut
    Command::new(env!("CARGO_BIN_EXE_mixage")).args(args).env("MIXAGE_TABLE", "/nulle/part/table").output().expect("mixage lancé")
}

fn propre(o: &Output) {
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!err.contains("panicked") && !err.contains("RUST_BACKTRACE"), "panique : {err}");
}

fn dossier(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tdm-mixage-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 1 s à 48 kHz : 1 kHz et 5 kHz, amplitude 0,3 chacun.
fn deux_sinus(chemin: &Path) {
    let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(chemin, spec).unwrap();
    for n in 0..48_000 {
        let t = n as f32 / 48_000.0;
        let v = 0.3 * (2.0 * PI * 1000.0 * t).sin() + 0.3 * (2.0 * PI * 5000.0 * t).sin();
        w.write_sample((v * i16::MAX as f32) as i16).unwrap();
    }
    w.finalize().unwrap();
}

/// Amplitude à f (Goertzel) sur la voie gauche, au milieu du fichier.
fn amplitude(chemin: &Path, f: f32) -> f32 {
    let mut r = hound::WavReader::open(chemin).unwrap();
    let canaux = r.spec().channels as usize;
    let x: Vec<f32> = r.samples::<i16>().step_by(canaux).map(|s| s.unwrap() as f32 / i16::MAX as f32).collect();
    let x = &x[x.len() / 4..3 * x.len() / 4];
    let c = 2.0 * (2.0 * PI * f / 48_000.0).cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &v in x {
        let s0 = v + c * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    2.0 * (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() / x.len() as f32
}

#[test]
fn arguments_manquants() {
    for cmd in [vec!["son", "filtre"], vec!["son", "filtre", "a.wav"], vec!["son", "spectre"], vec!["son", "voie", "a.wav"], vec!["son", "generer"], vec!["son"], vec!["projet"]] {
        let o = mixage(&cmd);
        propre(&o);
        assert_eq!(o.status.code(), Some(2), "mixage {}", cmd.join(" "));
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains("Usage") || err.contains("required"), "mixage {} : {err}", cmd.join(" "));
    }
}

#[test]
fn valeurs_refusees() {
    for cmd in [
        vec!["son", "filtre", "a.wav", "b.wav", "--type", "passe-tout"],
        vec!["son", "filtre", "a.wav", "b.wav", "--t0", "5000"],
        vec!["son", "filtre", "a.wav", "b.wav", "--f-c", "-5"],
        vec!["son", "filtre", "a.wav", "b.wav", "--f-c", "abc"],
        vec!["son", "filtre", "a.wav", "b.wav", "--prereglage", "radio"],
        vec!["son", "filtre", "a.wav", "b.wav", "--type", "coupe-bande", "--f-bas", "3000", "--f-haut", "800"],
        vec!["son", "spectre", "a.wav", "--pics", "0"],
        vec!["son", "voie", "a.wav", "b.wav", "--fe", "7000"],
        vec!["son", "voie", "a.wav", "b.wav", "--bits", "0"],
        vec!["son", "voie", "a.wav", "b.wav", "--bits", "17"],
        vec!["son", "voie", "a.wav", "b.wav", "--porte", "-10"],
        vec!["son", "voie", "a.wav", "b.wav", "--graves", "20"],
        vec!["son", "voie", "a.wav", "b.wav", "--rii", "--type", "coupe-bande", "--f-bas", "3000", "--f-haut", "800"],
        vec!["son", "generer", "a.wav", "--type", "rose"],
        vec!["son", "generer", "a.wav", "--duree", "0"],
        vec!["projet", "deployer"],
    ] {
        let o = mixage(&cmd);
        propre(&o);
        assert_eq!(o.status.code(), Some(2), "mixage {}", cmd.join(" "));
    }
}

#[test]
fn fichier_absent_une_ligne_code_1() {
    let o = mixage(&["son", "spectre", "/nulle/part/absent.wav"]);
    propre(&o);
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.starts_with("mixage : erreur :") && err.lines().count() == 1, "{err}");
}

#[test]
fn coupe_bande_enleve_1_khz_garde_5_khz() {
    let d = dossier("filtre");
    let (entree, sortie) = (d.join("deux-sinus.wav"), d.join("sortie.wav"));
    deux_sinus(&entree);
    let o = mixage(&[
        "son", "filtre", entree.to_str().unwrap(), sortie.to_str().unwrap(),
        "--type", "coupe-bande", "--f-bas", "800", "--f-haut", "1250", "--t0", "400",
    ]);
    propre(&o);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let db = |a: f32, b: f32| 20.0 * (a / b).log10();
    let g1 = db(amplitude(&sortie, 1000.0), amplitude(&entree, 1000.0));
    let g5 = db(amplitude(&sortie, 5000.0), amplitude(&entree, 5000.0));
    assert!(g1 < -30.0, "1 kHz : {g1} dB");
    assert!(g5.abs() < 0.5, "5 kHz : {g5} dB");
    assert!(String::from_utf8_lossy(&o.stdout).contains("bande passante à -3 dB"));
}

#[test]
fn spectre_trouve_les_deux_sinus() {
    let d = dossier("spectre");
    let entree = d.join("deux-sinus.wav");
    deux_sinus(&entree);
    let o = mixage(&["son", "spectre", entree.to_str().unwrap(), "--pics", "2"]);
    propre(&o);
    assert_eq!(o.status.code(), Some(0));
    let pics: Vec<(f32, f32)> = String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace().map(|m| m.parse::<f32>());
            Some((it.next()?.ok()?, it.next()?.ok()?))
        })
        .collect();
    assert_eq!(pics.len(), 2, "{pics:?}");
    for f in [1000.0, 5000.0] {
        let (_, niveau) = pics.iter().find(|(p, _)| (p - f).abs() < 3.0).unwrap_or_else(|| panic!("pas de pic à {f} Hz : {pics:?}"));
        // amplitude 0,3 : 20 log10(0,3) = -10,5 dBFS
        assert!((niveau + 10.5).abs() < 1.0, "{f} Hz : {niveau} dBFS");
    }
}

#[test]
fn aide_par_help_et_par_option() {
    for cmd in [vec!["help", "son", "filtre"], vec!["son", "filtre", "--help"]] {
        let o = mixage(&cmd);
        assert_eq!(o.status.code(), Some(0));
        let out = String::from_utf8_lossy(&o.stdout);
        assert!(out.contains("--f-bas") && out.contains("coupe-bande"), "{out}");
    }
}

#[test]
fn mixage_seul_ouvre_la_table() {
    // un faux programme à la place de la table : il écrit un témoin, la vraie fenêtre ne s'ouvre pas
    let d = dossier("lancer");
    let temoin = d.join("lancee");
    let faux = if cfg!(windows) { d.join("table.bat") } else { d.join("table.sh") };
    if cfg!(windows) {
        std::fs::write(&faux, format!("@echo off\r\ntype nul > \"{}\"\r\n", temoin.display())).unwrap();
    } else {
        std::fs::write(&faux, format!("#!/bin/sh\ntouch '{}'\n", temoin.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&faux, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    for args in [vec![], vec!["lancer"]] {
        let _ = std::fs::remove_file(&temoin);
        let o = Command::new(env!("CARGO_BIN_EXE_mixage")).args(&args).env("MIXAGE_TABLE", &faux).output().unwrap();
        propre(&o);
        assert_eq!(o.status.code(), Some(0), "mixage {}", args.join(" "));
        // la table est lancée sans être attendue : on lui laisse un instant
        let debut = std::time::Instant::now();
        while !temoin.exists() && debut.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(temoin.exists(), "mixage {} n'a pas lancé la table", args.join(" "));
    }
}

#[test]
fn table_introuvable_une_ligne_code_1() {
    let o = mixage(&["lancer"]);
    propre(&o);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("MIXAGE_TABLE"));
}

/// Crête de la voie gauche.
fn crete(chemin: &Path) -> f32 {
    let mut r = hound::WavReader::open(chemin).unwrap();
    let canaux = r.spec().channels as usize;
    r.samples::<i16>().step_by(canaux).map(|s| (s.unwrap() as f32 / i16::MAX as f32).abs()).fold(0.0, f32::max)
}

#[test]
fn voie_numerisation_replie_5_khz_sans_anti_repliement() {
    // 5 kHz échantillonné à 8 kHz revient à 8 − 5 = 3 kHz, sauf si le passe-bas à 4 kHz l'enlève avant
    let d = dossier("numerisation");
    let (entree, sans, avec) = (d.join("deux-sinus.wav"), d.join("sans.wav"), d.join("avec.wav"));
    deux_sinus(&entree);
    let e = entree.to_str().unwrap();
    let o = mixage(&["son", "voie", e, sans.to_str().unwrap(), "--fe", "8000", "--bits", "16", "--sans-anti-repliement"]);
    propre(&o);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(String::from_utf8_lossy(&o.stdout).contains("RSB mesuré"));
    let o = mixage(&["son", "voie", e, avec.to_str().unwrap(), "--fe", "8000", "--bits", "16"]);
    assert_eq!(o.status.code(), Some(0));
    assert!(amplitude(&sans, 3000.0) > 0.1, "sans filtre : {}", amplitude(&sans, 3000.0));
    assert!(amplitude(&avec, 3000.0) < 0.003, "avec filtre : {}", amplitude(&avec, 3000.0));
    let g1 = 20.0 * (amplitude(&avec, 1000.0) / amplitude(&entree, 1000.0)).log10();
    assert!(g1.abs() < 1.0, "1 kHz : {g1} dB");
}

#[test]
fn voie_limiteur_plafonne_et_filtre_rii() {
    let d = dossier("voie");
    let (entree, sortie, rii) = (d.join("deux-sinus.wav"), d.join("limite.wav"), d.join("rii.wav"));
    deux_sinus(&entree);
    let o = mixage(&["son", "voie", entree.to_str().unwrap(), sortie.to_str().unwrap(), "--seuil-limiteur", "-12"]);
    propre(&o);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(crete(&sortie) <= 0.2512 + 1e-3, "crête {}", crete(&sortie));
    // coupe-bande RII d'ordre 2 centré sur √(800 × 1250) = 1000 Hz
    let o = mixage(&["son", "voie", entree.to_str().unwrap(), rii.to_str().unwrap(), "--rii", "--type", "coupe-bande", "--f-bas", "800", "--f-haut", "1250"]);
    propre(&o);
    assert_eq!(o.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&o.stdout).contains("RII"));
    let db = |f: f32| 20.0 * (amplitude(&rii, f) / amplitude(&entree, f)).log10();
    assert!(db(1000.0) < -30.0, "1 kHz : {} dB", db(1000.0));
    assert!(db(5000.0).abs() < 0.5, "5 kHz : {} dB", db(5000.0));
}

#[test]
fn generer_sinus_pleine_echelle_et_balayage() {
    let d = dossier("generer");
    let (sinus, balayage) = (d.join("sinus.wav"), d.join("balayage.wav"));
    for (f, t) in [(&sinus, "sinus"), (&balayage, "balayage")] {
        let o = mixage(&["son", "generer", f.to_str().unwrap(), "--type", t, "--duree", "1"]);
        propre(&o);
        assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    }
    assert!(crete(&sinus) > 0.99 && (amplitude(&sinus, 1000.0) - 1.0).abs() < 0.01);
    assert!((crete(&balayage) - 0.5).abs() < 0.01);
}
