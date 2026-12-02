//! La fenêtre : menus, une boîte par voie, la boîte Sortie, la ligne d'état.

use eframe::egui::{self, RichText, Ui};
use egui_plot::{Line, LineStyle, MarkerShape, Plot, Points};
use std::ops::RangeInclusive;
use moteur::egaliseur::{COUPURE_BASSE, COUPURE_HAUTE};
use moteur::filtre::{coefficients_rii, racines, ReglagesFiltre, TypeFiltre, PREREGLAGES, T0_MAX};
use moteur::numerisation::{pas, quantifier, rsb_theorique, DIVISEURS};
use moteur::generateur::TypeBruit;
use moteur::table::{ReglagesTable, NB_VOIES};
use moteur::voie::ReglagesVoie;
use moteur::FE;

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use crate::audio::{self, Audio, ChoixAudio, LiensUi, Retour, SourceMicro};
use crate::enregistrement::Enregistrement;
use crate::trace::Trace;
use crate::visite::{Visite, Zone};
use crate::style::{self, boite_groupe, curseur, curseur_db, lire_db, nombre, onglet, texte_db, vumetre, DB_MAX, DB_MIN};

const NOMS: [&str; NB_VOIES] = ["Micro 1", "Micro 2", "Musique", "Voix", "Bruit"];
/// Largeur d'une colonne : les six se partagent la fenêtre entre ces bornes.
const LARGEUR_MIN: f32 = 150.0;
const LARGEUR_MAX: f32 = 260.0;
/// Le tracé garde au moins cette hauteur ; les curseurs de volume rapetissent avant lui.
const HAUTEUR_TRACE_MIN: f32 = 200.0;
/// Deux rangées de commandes : la place de la source en haut de chaque colonne.
const HAUTEUR_SOURCE: f32 = 58.0;


#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Vue {
    Signal,
    Spectre,
}

pub struct EtatUi {
    pub choix: ChoixAudio,
    pub audio: Option<(Audio, LiensUi)>,
    pub erreur: Option<String>,
    pub reglages: ReglagesTable,
    pub vue: Vue,
    pub retour: Retour,
    /// Niveaux affichés (5 voies, puis gauche et droite), qui retombent doucement.
    affiches: [f32; NB_VOIES + 2],
    /// Dernier instant où chaque micro a donné autre chose que des zéros.
    dernier_signal: [f64; 2],
    entrees: Vec<String>,
    sorties: Vec<String>,
    /// La voie dont la fenêtre Réglages est ouverte.
    fenetre_reglages: Option<usize>,
    fenetre_aide: bool,
    /// Onglet Filtres au lieu des boîtes des voies.
    page_filtres: bool,
    visite: Visite,
    trace: Trace,
    musique: Option<PathBuf>,
    boucle: bool,
    texte_voix: String,
    adresse_telephone: String,
    enregistrement: Option<Enregistrement>,
    logo: Option<egui::TextureHandle>,
    /// |H(f)| théorique de la voie choisie, recalculé quand ses réglages changent.
    reponse: Option<(ReglagesVoie, Option<Vec<[f64; 2]>>)>,
    /// Hauteur des curseurs de volume, prise sur la hauteur de la fenêtre.
    hauteur_curseur: f32,
}

impl EtatUi {
    pub fn new(reglages: ReglagesTable) -> Self {
        let mut e = EtatUi {
            choix: ChoixAudio::default(),
            audio: None,
            erreur: None,
            reglages,
            vue: Vue::Signal,
            retour: Retour::default(),
            affiches: [0.0; NB_VOIES + 2],
            dernier_signal: [0.0; 2],
            entrees: audio::lister_entrees(),
            sorties: audio::lister_sorties(),
            fenetre_reglages: None,
            fenetre_aide: false,
            page_filtres: false,
            visite: Visite::au_lancement(),
            trace: Trace::new(),
            musique: None,
            boucle: false,
            texte_voix: "Bonjour monsieur".into(),
            adresse_telephone: String::new(),
            enregistrement: None,
            logo: None,
            reponse: None,
            hauteur_curseur: 140.0,
        };
        e.redemarrer();
        e
    }

    /// Ouvre un fichier de musique et le lance.
    pub fn jouer(&mut self, chemin: PathBuf) {
        if let Some((_, l)) = &self.audio {
            l.musique.ouvrir(chemin.clone());
            l.musique.lecture(true);
        }
        self.musique = Some(chemin);
    }

    fn arreter_enregistrement(&mut self) {
        let Some(r) = self.enregistrement.take() else { return };
        let (cons, res) = r.arreter();
        if let Some((_, l)) = &mut self.audio {
            l.enregistrer.store(false, Ordering::Relaxed);
            l.enregistrement = Some(cons);
        }
        if let Err(x) = res {
            self.erreur = Some(x);
        }
    }

    fn demarrer_enregistrement(&mut self) {
        let voie = NOMS[self.reglages.voie_sondee];
        let Some((_, l)) = &mut self.audio else { return };
        let Some(chemin) = rfd::FileDialog::new().set_file_name(format!("{voie}.wav")).add_filter("WAV", &["wav"]).save_file() else {
            return;
        };
        let Some(cons) = l.enregistrement.take() else { return };
        match Enregistrement::demarrer(&chemin, cons) {
            Ok(r) => {
                l.enregistrer.store(true, Ordering::Relaxed);
                self.enregistrement = Some(r);
            }
            Err((cons, x)) => {
                l.enregistrement = Some(cons);
                self.erreur = Some(x);
            }
        }
    }

    /// Rouvre les flux avec `choix` (changement de périphérique).
    pub fn redemarrer(&mut self) {
        let jouait = self.audio.as_ref().is_some_and(|(_, l)| l.musique.en_lecture());
        self.arreter_enregistrement();
        self.audio = None; // l'ancien flux s'arrête avant d'ouvrir le nouveau
        match Audio::demarrer(&self.choix) {
            Ok(a) => {
                // le lecteur est neuf : on lui redonne le morceau en cours
                if let Some(c) = &self.musique {
                    a.1.musique.ouvrir(c.clone());
                }
                a.1.musique.boucle(self.boucle);
                a.1.musique.lecture(jouait);
                self.audio = Some(a);
                self.erreur = None;
            }
            Err(e) => self.erreur = Some(e),
        }
    }
}

pub fn dessiner(ui: &mut Ui, e: &mut EtatUi) {
    let maintenant = ui.input(|i| i.time);
    if let Some((_, liens)) = &mut e.audio {
        // les switchs du téléphone et les cases du PC restent d'accord
        for (k, l) in liens.telephones_wifi.iter_mut().enumerate() {
            if let Some(l) = l {
                l.synchroniser(&mut e.reglages.voies[k]);
            }
        }
        liens.reglages.write(e.reglages);
        e.retour = *liens.retour.read();
        e.trace.alimenter(&mut liens.sonde_entree, &mut liens.sonde_sortie);
    }
    let niveaux: Vec<f32> = e.retour.cretes.iter().chain(&e.retour.master).copied().collect();
    for (a, n) in e.affiches.iter_mut().zip(niveaux) {
        *a = n.max(*a * 0.85);
    }
    for k in 0..2 {
        if e.retour.cretes[k] > 0.0 {
            e.dernier_signal[k] = maintenant;
        }
    }

    let mut redemarrer = false;
    egui::Panel::top("menus").show(ui, |ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            menus(ui, e);
            ui.separator();
            ui.add_space(6.0);
            if onglet(ui, !e.page_filtres, "Table") {
                e.page_filtres = false;
            }
            ui.add_space(10.0);
            if onglet(ui, e.page_filtres, "Filtres") {
                e.page_filtres = true;
            }
            ui.add_space(6.0);
            ui.separator();
            // enregistre la voie choisie (titre cliqué) avant et après ses blocs : deux WAV
            match &e.enregistrement {
                Some(r) => {
                    let texte = RichText::new(format!("● Arrêter l'enregistrement, {} s", r.secondes())).color(style::ROUGE);
                    let b = ui.button(texte);
                    e.visite.noter(Zone::Enregistrer, b.rect);
                    if b.clicked() {
                        e.arreter_enregistrement();
                    }
                }
                None => {
                    let b = ui.add_enabled(e.audio.is_some(), egui::Button::new("● Enregistrer")).on_hover_text("La voie choisie, avant et après ses blocs");
                    e.visite.noter(Zone::Enregistrer, b.rect);
                    if b.clicked() {
                        e.demarrer_enregistrement();
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("48 000 Hz · bloc 256 · latence {:.0} ms", e.retour.latence_ms))
                        .color(style::TEXTE_GRIS),
                );
            });
        });
    });

    pied(ui, e);

    egui::Frame::central_panel(ui.style()).show(ui, |ui| {
        if let Some(err) = &e.erreur {
            ui.colored_label(style::ROUGE, err);
        }
        if e.page_filtres {
            page_filtres(ui, e);
        } else {
            let espace = 16.0;
            let largeur = ((ui.available_width() - 5.0 * espace) / 6.0).clamp(LARGEUR_MIN, LARGEUR_MAX);
            let debut = ui.cursor().top();
            let hauteur_libre = ui.available_height();
            let mut colonnes = Vec::new();
            let rangee = ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = espace;
                for i in 0..NB_VOIES {
                    let choisie = e.reglages.voie_sondee == i;
                    let r = boite_groupe(ui, NOMS[i], choisie, largeur, |ui| {
                        redemarrer |= boite_voie(ui, e, i, maintenant);
                    });
                    if r.clicked() {
                        e.reglages.voie_sondee = i;
                    }
                    if let Some(z) = [Some(Zone::Voie), None, Some(Zone::Musique), Some(Zone::Voix), Some(Zone::Bruit)][i] {
                        e.visite.noter(z, r.rect);
                    }
                    colonnes.push(r.rect);
                }
                let sortie = boite_groupe(ui, "Sortie", false, largeur, |ui| {
                    redemarrer |= boite_sortie(ui, e);
                });
                e.visite.noter(Zone::Sortie, sortie.rect);
            });
            // la rangée sans ses curseurs : ce qui reste après elle et le tracé revient aux curseurs à l'image suivante
            let sans_curseurs = rangee.response.rect.bottom() - debut - e.hauteur_curseur;
            e.hauteur_curseur = (hauteur_libre - sans_curseurs - HAUTEUR_TRACE_MIN - 16.0).clamp(60.0, 140.0);
            // un trait fin entre deux colonnes, sur toute la hauteur de la rangée
            let haut = rangee.response.rect.y_range();
            for c in &colonnes {
                ui.painter().vline(c.right() + espace / 2.0, haut, egui::Stroke::new(1.0, style::GRIS_CLAIR));
            }
        }
        ui.add_space(8.0);
        let v = &e.reglages.voies[e.reglages.voie_sondee];
        let s = v.limiteur.then_some(v.seuil_limiteur_db);
        let t = v.coupe_cri.then_some(v.seuil_cri_db);
        let choisie = e.reglages.voies[e.reglages.voie_sondee];
        let a_jour = e.reponse.as_ref().is_some_and(|(r, _)| crate::trace::meme_reponse(r, &choisie));
        if !a_jour {
            e.reponse = Some((choisie, crate::trace::reponse_db(&choisie)));
        }
        let h = e.reponse.as_ref().and_then(|(_, h)| h.as_deref());
        let trace = ui.scope(|ui| e.trace.afficher(ui, e.vue, s, t, h)).response.rect;
        e.visite.noter(Zone::Trace, trace);
    });

    fenetres(ui, e);
    e.visite.afficher(ui.ctx());
    if redemarrer {
        e.redemarrer();
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

fn menus(ui: &mut Ui, e: &mut EtatUi) {
    ui.menu_button("Fichier", |ui| {
        if ui.button("Ouvrir une musique…").clicked() {
            ouvrir_musique(e);
            ui.close();
        }
        if ui.button("Quitter").clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    });
    ui.menu_button("Audio", |ui| {
        if ui.button("Réglages des blocs").clicked() {
            e.fenetre_reglages = Some(e.reglages.voie_sondee);
            ui.close();
        }
        if ui.button("Rechercher les périphériques").clicked() {
            e.entrees = audio::lister_entrees();
            e.sorties = audio::lister_sorties();
            ui.close();
        }
    });
    ui.menu_button("Affichage", |ui| {
        ui.radio_value(&mut e.vue, Vue::Signal, "Signal");
        ui.radio_value(&mut e.vue, Vue::Spectre, "Spectre");
    });
    ui.menu_button("Aide", |ui| {
        if ui.button("Visite guidée").clicked() {
            e.visite.etape = Some(0);
            ui.close();
        }
        if ui.button("Les blocs en formules").clicked() {
            e.fenetre_aide = true;
            ui.close();
        }
        ui.label("Table de mixage, TP de traitement du signal");
    });
}

fn ouvrir_musique(e: &mut EtatUi) {
    if let Some(chemin) = rfd::FileDialog::new().add_filter("Musique", &["mp3", "wav", "flac", "mp4", "m4a"]).pick_file() {
        e.jouer(chemin);
    }
}

/// Joue l'enregistrement intégré : voix Piper puis cri (CC0, UncleSigmund sur Freesound, via Wikimedia Commons).
fn test_cri(e: &mut EtatUi) {
    // le lecteur lit des fichiers : la copie intégrée va dans le dossier de l'utilisateur, pas dans
    // le /tmp partagé où un lien posé d'avance ferait écrire ailleurs
    let ecrire = || -> std::io::Result<std::path::PathBuf> {
        let d = crate::visite::dossier().ok_or(std::io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(&d)?;
        let chemin = d.join("Test cri.flac");
        std::fs::write(&chemin, include_bytes!("../assets/test-cri.flac"))?;
        Ok(chemin)
    };
    match ecrire() {
        Ok(chemin) => e.jouer(chemin),
        Err(err) => e.erreur = Some(format!("Test cri, {err}")),
    }
}

fn texte_source(s: &SourceMicro) -> String {
    match s {
        SourceMicro::Aucun => "Aucun".into(),
        SourceMicro::ParDefaut => "Micro par défaut".into(),
        SourceMicro::Peripherique(n) => n.clone(),
        SourceMicro::Telephone => "Téléphone USB".into(),
        SourceMicro::TelephoneWifi(_) => "Téléphone Wi-Fi".into(),
    }
}

/// Le contenu d'une boîte de voie. Vrai si le périphérique a changé.
fn boite_voie(ui: &mut Ui, e: &mut EtatUi, i: usize, maintenant: f64) -> bool {
    let mut change = false;
    let debut = ui.cursor().top();
    match i {
        0 | 1 => {
            let source = if i == 0 { &mut e.choix.micro1 } else { &mut e.choix.micro2 };
            let avant = source.clone();
            let combo = egui::ComboBox::from_id_salt(("source", i))
                .width(ui.available_width())
                .selected_text(texte_source(source))
                .show_ui(ui, |ui| {
                    ui.selectable_value(source, SourceMicro::Aucun, "Aucun");
                    ui.selectable_value(source, SourceMicro::ParDefaut, "Micro par défaut");
                    for n in &e.entrees {
                        ui.selectable_value(source, SourceMicro::Peripherique(n.clone()), n);
                    }
                    ui.selectable_value(source, SourceMicro::TelephoneWifi(e.adresse_telephone.clone()), "Téléphone Wi-Fi");
                    if crate::telephone::trouver_adb().is_some() && crate::telephone::trouver_serveur().is_some() {
                        ui.selectable_value(source, SourceMicro::Telephone, "Téléphone USB");
                    }
                });
            if i == 0 {
                e.visite.noter(Zone::Source, combo.response.rect);
            }
            if matches!(source, SourceMicro::TelephoneWifi(_)) {
                // on ne se reconnecte qu'à Entrée, pas à chaque touche
                let champ = ui.add(egui::TextEdit::singleline(&mut e.adresse_telephone).hint_text("adresse code").desired_width(ui.available_width()));
                if champ.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    *source = SourceMicro::TelephoneWifi(e.adresse_telephone.clone());
                }
            }
            change = *source != avant;
        }
        4 => {
            let t = &mut e.reglages.type_bruit;
            egui::ComboBox::from_id_salt("bruit")
                .width(ui.available_width())
                .selected_text(t.nom())
                .show_ui(ui, |ui| {
                    for b in TypeBruit::TOUS {
                        ui.selectable_value(t, b, b.nom());
                    }
                });
        }
        2 => {
            let nom = e.musique.as_ref().and_then(|c| c.file_name()).map(|n| n.to_string_lossy().into_owned());
            ui.horizontal(|ui| {
                if ui.button("Ouvrir…").clicked() {
                    ouvrir_musique(e);
                }
                if ui.button("Test cri").on_hover_text("Quelqu'un parle puis crie : allumez Coupe-cri pour l'entendre coupé").clicked() {
                    test_cri(e);
                }
                ui.add(egui::Label::new(nom.unwrap_or_else(|| "aucun fichier".into())).truncate());
            });
            if let Some((_, l)) = &e.audio {
                ui.horizontal(|ui| {
                    let joue = l.musique.en_lecture();
                    if ui.add_enabled(e.musique.is_some(), egui::Button::new(if joue { "Pause" } else { "Lecture" })).clicked() {
                        l.musique.lecture(!joue);
                    }
                    if ui.checkbox(&mut e.boucle, "Boucle").changed() {
                        l.musique.boucle(e.boucle);
                    }
                });
            }
        }
        _ => {
            ui.horizontal(|ui| {
                let champ = ui.add(egui::TextEdit::singleline(&mut e.texte_voix).desired_width(ui.available_width() - 44.0));
                let entree = champ.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button("Dire").clicked() || entree) && !e.texte_voix.trim().is_empty() {
                    if let Some((_, l)) = &e.audio {
                        l.voix.dire(e.texte_voix.clone());
                    }
                }
            });
        }
    }

    aligner_source(ui, debut);
    let v = &mut e.reglages.voies[i];
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        curseur_db(ui, &mut v.volume_db, e.hauteur_curseur);
        vumetre(ui, e.affiches[i], e.hauteur_curseur);
    });
    ui.horizontal(|ui| {
        ui.label("Volume");
        volume(ui, &mut v.volume_db);
    });
    ui.add_space(4.0);
    let (bas, haut) = (COUPURE_BASSE, COUPURE_HAUTE);
    for (nom, bande, g) in [
        ("Graves", format!("Égaliseur RIF du TP : passe-bas sous {bas} Hz"), &mut v.graves_db),
        ("Médiums", format!("Égaliseur RIF du TP : passe-bande de {bas} à {haut} Hz"), &mut v.mediums_db),
        ("Aigus", format!("Égaliseur RIF du TP : passe-haut au-dessus de {haut} Hz"), &mut v.aigus_db),
    ] {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(54.0, 16.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(nom).on_hover_text(bande);
            });
            ui.spacing_mut().slider_width = (ui.available_width() - 50.0).max(40.0);
            curseur(ui, g, -12.0..=12.0, false, Some(1.0));
            let signe = if *g > 0.0 { "+" } else { "" };
            ui.label(format!("{signe}{} dB", nombre(*g, 0)));
        });
    }
    ui.add_space(6.0);
    let mut ouvrir_reglages = false;
    let mut ouvrir_filtres = false;
    let rsb = e.retour.rsb[i];
    let blocs = ui
        .scope(|ui| {
            // dans l'ordre où le son les traverse
            let n = &v.reglages_numerisation;
            let mut detail = format!("{} · {} bits", hz(n.fe()), n.bits);
            if let Some(r) = rsb {
                detail += &format!(" · RSB {} dB", nombre(r, 0));
            }
            ouvrir_reglages |= case(ui, &mut v.numerisation, "Numérisation", detail, "Chap. 3 : échantillonnage à f_e et quantification sur n bits. Cliquez pour régler.").clicked();
            case_seuil(ui, &mut v.anti_bruit, "Anti-bruit", &mut v.porte_db, -80.0..=-20.0, "Porte : sous ce niveau l'Anti-bruit baisse le son de 30 dB");
            case_seuil(ui, &mut v.coupe_cri, "Coupe-cri", &mut v.seuil_cri_db, -40.0..=0.0, "Seuil : au-dessus, le son est coupé");
            case_seuil(ui, &mut v.limiteur, "Limiteur", &mut v.seuil_limiteur_db, -40.0..=0.0, "Seuil : le son ne le dépasse jamais");
            ouvrir_filtres |= case(ui, &mut v.filtre, "Filtre", resume_filtre(&v.reglages_filtre), "Cliquez pour le régler dans l'onglet Filtres").clicked();
            ui.horizontal(|ui| {
                ouvrir_reglages |= ui.small_button("Réglages…").on_hover_text("Tous les réglages de la voie, dans l'ordre de la chaîne").clicked();
                ui.add_space(6.0);
                ui.checkbox(&mut v.muet, "Muet");
            });
        })
        .response
        .rect;
    if ouvrir_reglages {
        e.fenetre_reglages = Some(i);
    }
    e.page_filtres |= ouvrir_filtres;
    if i == 0 {
        e.visite.noter(Zone::Blocs, blocs);
    }

    let micro_ouvert = |s: &SourceMicro| !matches!(s, SourceMicro::Aucun);
    let erreur_source = match (&e.audio, i) {
        (Some((_, l)), 2) => l.musique.erreur(),
        (Some((_, l)), 3) => l.voix.erreur(),
        (Some((_, l)), 0 | 1) => l.erreurs_micro[i].clone(),
        _ => None,
    };
    let etat = if let Some(err) = erreur_source {
        Some((err, style::ROUGE))
    } else if i < 2 && e.retour.perdu[i] {
        let tel = matches!(if i == 0 { &e.choix.micro1 } else { &e.choix.micro2 }, SourceMicro::Telephone | SourceMicro::TelephoneWifi(_));
        Some((if tel { "Téléphone perdu" } else { "Périphérique perdu" }.into(), style::ROUGE))
    } else if i < 2
        && micro_ouvert(if i == 0 { &e.choix.micro1 } else { &e.choix.micro2 })
        && maintenant - e.dernier_signal[i] > 2.0
    {
        Some(("Aucun signal, micro coupé ?".into(), style::ROUGE))
    } else if e.retour.coupe[i] {
        Some(("Cri coupé".into(), style::ROUGE))
    } else {
        None
    };
    ui.label(match etat {
        Some((t, c)) => RichText::new(t).color(c),
        None => RichText::new(" "),
    });
    change
}

fn boite_sortie(ui: &mut Ui, e: &mut EtatUi) -> bool {
    let avant = e.choix.sortie.clone();
    let debut = ui.cursor().top();
    egui::ComboBox::from_id_salt("sortie")
        .width(ui.available_width())
        .selected_text(e.choix.sortie.clone().unwrap_or_else(|| "Sortie par défaut".into()))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut e.choix.sortie, None, "Sortie par défaut");
            for n in &e.sorties {
                ui.selectable_value(&mut e.choix.sortie, Some(n.clone()), n);
            }
        });
    aligner_source(ui, debut);
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        curseur_db(ui, &mut e.reglages.master_db, e.hauteur_curseur);
        vumetre(ui, e.affiches[NB_VOIES], e.hauteur_curseur);
        vumetre(ui, e.affiches[NB_VOIES + 1], e.hauteur_curseur);
    });
    ui.horizontal(|ui| {
        ui.label("Volume");
        volume(ui, &mut e.reglages.master_db);
    });
    case(ui, &mut e.reglages.master_limiteur, "Limiteur", "plafond −1 dBFS".into(), "");
    if e.retour.sortie_perdue {
        ui.colored_label(style::ROUGE, "Sortie perdue");
    }
    ui.add_space(10.0);
    ui.label(RichText::new("Chaîne d'une voie").small().strong().color(style::TEXTE_GRIS));
    for (bloc, source) in [
        ("Numérisation", "chap. 3"),
        ("↓ Anti-bruit", ""),
        ("↓ Coupe-cri", ""),
        ("↓ Limiteur", ""),
        ("↓ Égaliseur RIF", "chap. 2"),
        ("↓ Filtre RIF ou RII", "chap. 2 et 5"),
        ("↓ Volume, puis la somme", ""),
    ] {
        ui.horizontal(|ui| {
            ui.label(RichText::new(bloc).small().color(style::TEXTE_GRIS));
            ui.label(RichText::new(source).small().color(style::GRIS));
        });
    }
    e.choix.sortie != avant
}

fn fenetres(ui: &mut Ui, e: &mut EtatUi) {
    let ctx = ui.ctx().clone();
    if let Some(mut i) = e.fenetre_reglages {
        let mut ouverte = true;
        let mut ouvrir_filtres = false;
        let rsb = e.retour.rsb;
        egui::Window::new("Réglages des blocs").open(&mut ouverte).resizable(false).show(&ctx, |ui| {
            ui.horizontal(|ui| {
                for (k, nom) in NOMS.iter().enumerate() {
                    ui.selectable_value(&mut i, k, *nom);
                }
            });
            gris(ui, "Les blocs dans l'ordre où le son les traverse, de haut en bas.");
            ui.separator();
            let v = &mut e.reglages.voies[i];

            titre_bloc(ui, Some(&mut v.numerisation), "Numérisation", "chap. 3, échantillonnage et quantification");
            ui.horizontal_top(|ui| {
                let n = &mut v.reglages_numerisation;
                egui::Grid::new("numerisation").num_columns(3).spacing([10.0, 5.0]).show(ui, |ui| {
                    ui.label("Anti-repliement");
                    ui.checkbox(&mut n.anti_repliement, "");
                    gris(ui, &format!("passe-bas RIF à f_e/2 = {} avant d'échantillonner (diapo 20)", hz(n.fe() / 2.0)));
                    ui.end_row();
                    ui.label("f_e");
                    egui::ComboBox::from_id_salt("fe").selected_text(hz(n.fe())).show_ui(ui, |ui| {
                        for d in DIVISEURS {
                            ui.selectable_value(&mut n.diviseur, d, hz(FE / d as f32));
                        }
                    });
                    gris(ui, &format!("échantillonneur-bloqueur, Shannon : f_e ≥ 2 f_max, donc rien au-dessus de {}", hz(n.fe() / 2.0)));
                    ui.end_row();
                    ui.label("n bits");
                    ui.add(egui::Slider::new(&mut n.bits, 1..=16));
                    gris(ui, &format!("2^n = {} niveaux, q = 2 V_m / (2^n − 1) = {} V_m (diapo 22)", 1u32 << n.bits, nombre_court(pas(n.bits) as f64)));
                    ui.end_row();
                    ui.label("Quantification");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut n.troncature, false, "arrondi");
                        ui.radio_value(&mut n.troncature, true, "troncature");
                    });
                    gris(ui, if n.troncature { "ε = Vq − V* entre −q et 0 (diapos 29 et 30)" } else { "ε = Vq − V* entre −q/2 et q/2 (diapos 28 et 30)" });
                    ui.end_row();
                    ui.label("Restitution");
                    ui.label("");
                    gris(ui, &format!("passe-bas à f_e/2 = {} : il enlève les copies du spectre (diapo 16)", hz(n.fe() / 2.0)));
                    ui.end_row();
                    ui.label("RSB");
                    ui.label(RichText::new(match rsb[i] {
                        Some(r) => format!("{} dB mesuré", nombre(r, 1)),
                        None => "pas de son".into(),
                    }).strong());
                    gris(ui, &format!("6 n + 1,76 = {} dB pour un sinus pleine échelle (diapo 27) : voie Bruit, « Sinus 1 kHz »", nombre(rsb_theorique(n.bits), 1)));
                    ui.end_row();
                });
                escalier(ui, i, n.bits, n.troncature);
            });

            titre_bloc(ui, Some(&mut v.anti_bruit), "Anti-bruit", "soustraction spectrale du bruit appris, puis une porte");
            ui.horizontal(|ui| {
                ui.label("Porte");
                champ_db(ui, &mut v.porte_db, -80.0..=-20.0).on_hover_text("Sous ce niveau l'Anti-bruit baisse le son de 30 dB");
                if ui.button("Apprendre le bruit").on_hover_text("1 s de la pièce sans parler").clicked() {
                    v.apprendre = v.apprendre.wrapping_add(1);
                    v.anti_bruit = true;
                }
                gris(ui, "1 s de la pièce sans parler");
            });

            titre_bloc(ui, Some(&mut v.coupe_cri), "Coupe-cri", "coupe le son plus fort que le seuil");
            ui.horizontal(|ui| {
                ui.label("Seuil");
                champ_db(ui, &mut v.seuil_cri_db, -40.0..=0.0);
                ui.label("Réaction");
                ui.add(egui::DragValue::new(&mut v.reaction_cri_ms).range(1.0..=15.0).speed(0.1).max_decimals(1).suffix(" ms"))
                    .on_hover_text("Temps au-dessus du seuil avant de couper, plus long un clic ne coupe pas");
            });

            titre_bloc(ui, Some(&mut v.limiteur), "Limiteur", "y = g x, g = min(1, S / |x|)");
            ui.horizontal(|ui| {
                ui.label("Seuil S");
                champ_db(ui, &mut v.seuil_limiteur_db, -40.0..=0.0);
                ui.label("Relâche");
                ui.add(egui::DragValue::new(&mut v.relache_ms).range(10.0..=2000.0).speed(2.0).max_decimals(0).suffix(" ms"))
                    .on_hover_text("Temps pour remonter après un pic");
            });

            titre_bloc(ui, None, "Égaliseur", "chap. 2, RIF du TP");
            gris(ui, &format!("Graves sous {COUPURE_BASSE} Hz, médiums entre, aigus au-dessus de {COUPURE_HAUTE} Hz : les trois curseurs de la voie"));

            titre_bloc(ui, Some(&mut v.filtre), "Filtre", if v.reglages_filtre.rii { "chap. 5, RII" } else { "chap. 2, RIF du TP" });
            ui.horizontal(|ui| {
                ui.label(resume_filtre(&v.reglages_filtre));
                ouvrir_filtres = ui.button("Onglet Filtres").clicked();
            });
        });
        e.fenetre_reglages = ouverte.then_some(i);
        e.page_filtres |= ouvrir_filtres;
    }
    egui::Window::new("Les blocs").open(&mut e.fenetre_aide).resizable(false).show(&ctx, |ui| {
        ui.label("Numérisation   passe-bas f_e/2, x(k T_e) tenu pendant T_e, Vq à q = 2 V_m / (2^n − 1) près, passe-bas f_e/2");
        ui.label("Anti-bruit   |Y(f)| = max(|X(f)| − 2 N(f), 0,05 |X(f)|), puis une porte sous P, −50 dBFS par défaut");
        ui.label("Coupe-cri   le son est coupé quand sa valeur efficace dépasse le seuil T pendant le temps de réaction");
        ui.label("Limiteur   y = g x, g = min(1, S / |x|)");
        ui.label("Égaliseur   h = gG h_passe-bas + gM h_passe-bande + gA h_passe-haut");
        ui.label("Filtre   RIF du TP à M = 2 t_0 + 1 coefficients, ou RII y[n] = b0 x[n] + b1 x[n−1] + b2 x[n−2] − a1 y[n−1] − a2 y[n−2]");
    });
}

/// Onglet Filtres : le filtre RIF de chaque voie, avec les valeurs de simulation.py. Le nom choisit la voie du tracé.
fn page_filtres(ui: &mut Ui, e: &mut EtatUi) {
    egui::Grid::new("filtres").num_columns(11).spacing([12.0, 6.0]).show(ui, |ui| {
        for t in ["", "Filtre", "Type", "Réalisation", "f_c", "f_bas", "f_haut", "t_0 en T_e", "M = 2 t_0 + 1", "Hamming", ""] {
            ui.label(t);
        }
        ui.end_row();
        for i in 0..NB_VOIES {
            if ui.selectable_label(e.reglages.voie_sondee == i, NOMS[i]).on_hover_text("Voir cette voie dans le tracé").clicked() {
                e.reglages.voie_sondee = i;
            }
            let v = &mut e.reglages.voies[i];
            ui.checkbox(&mut v.filtre, "");
            let r = &mut v.reglages_filtre;
            egui::ComboBox::from_id_salt(("type de filtre", i)).selected_text(r.type_filtre.nom()).show_ui(ui, |ui| {
                for t in TypeFiltre::TOUS {
                    ui.selectable_value(&mut r.type_filtre, t, t.nom());
                }
            });
            egui::ComboBox::from_id_salt(("rif ou rii", i))
                .selected_text(if r.rii { "RII ordre 2" } else { "RIF" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut r.rii, false, "RIF");
                    ui.selectable_value(&mut r.rii, true, "RII ordre 2");
                })
                .response
                .on_hover_text("RIF du TP (chap. 2), ou RII de Butterworth passé en z par la transformation bilinéaire (chap. 5)");
            let bande = matches!(r.type_filtre, TypeFiltre::PasseBande | TypeFiltre::CoupeBande);
            for (f, utile) in [(&mut r.f_c, !bande), (&mut r.f_bas, bande), (&mut r.f_haut, bande)] {
                ui.add_enabled(utile, egui::DragValue::new(f).range(1.0..=100_000.0).speed(10.0).max_decimals(0).suffix(" Hz"));
            }
            ui.add_enabled(!r.rii, egui::DragValue::new(&mut r.t0).range(0..=T0_MAX));
            if r.rii {
                ui.label("5 coefficients, pas de t_0");
            } else {
                ui.label(format!("{}, soit {} ms", 2 * r.t0 + 1, nombre(r.t0 as f32 / FE * 1000.0, 1)));
            }
            ui.add_enabled(!r.rii, egui::Checkbox::without_text(&mut r.hamming));
            ui.horizontal(|ui| {
                ui.menu_button("Préréglages", |ui| {
                    for (nom, p) in PREREGLAGES {
                        if ui.button(nom).clicked() {
                            *r = p;
                            v.filtre = true;
                            ui.close();
                        }
                    }
                });
                let hors = [(!bande, r.f_c), (bande, r.f_bas), (bande, r.f_haut)].iter().any(|&(u, f)| u && f > FE / 2.0);
                if hors {
                    ui.colored_label(style::ROUGE, "ramenée à 24 kHz")
                        .on_hover_text("Shannon, échantillonné à 48 kHz le son ne contient rien au-dessus de 24 kHz");
                }
                if bande && r.f_bas >= r.f_haut {
                    ui.colored_label(style::ROUGE, "bande vide, f_bas ≥ f_haut");
                }
            });
            ui.end_row();
        }
    });
    let r = e.reglages.voies[e.reglages.voie_sondee].reglages_filtre;
    ui.add_space(6.0);
    if r.rii {
        details_rii(ui, &r);
    } else {
        let t = r.type_filtre;
        ui.label(
            RichText::new(format!("{}      {}      pris aux instants k T_e pour k de 0 à 2 t_0, fenêtre de Hamming au choix", t.nom(), t.formule()))
                .color(style::TEXTE_GRIS),
        );
    }
}

/// Le RII de la voie choisie : H(z), son équation aux différences, ses pôles et ses zéros dans le plan z.
fn details_rii(ui: &mut Ui, r: &ReglagesFiltre) {
    let (b, a) = coefficients_rii(r);
    let (zeros, poles) = (racines(b), racines(a));
    let module = poles.iter().map(|(x, y)| x.hypot(*y)).fold(0.0, f64::max);
    let c = nombre_court;
    let signe = |x: f64| if x < 0.0 { format!("− {}", c(-x)) } else { format!("+ {}", c(x)) };
    let ligne = |ui: &mut Ui, t: String| ui.label(RichText::new(t).color(style::TEXTE_GRIS));
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ligne(ui, format!("{} RII de Butterworth d'ordre 2 : prototype H(p), puis p = (2/T_e)(1 − z⁻¹)/(1 + z⁻¹), la transformation bilinéaire (chap. 5).", r.type_filtre.nom()));
            ligne(ui, format!("H(z) = ({} {} z⁻¹ {} z⁻²) / (1 {} z⁻¹ {} z⁻²)", c(b[0]), signe(b[1]), signe(b[2]), signe(a[1]), signe(a[2])));
            ligne(ui, format!("y[n] = {} x[n] {} x[n−1] {} x[n−2] {} y[n−1] {} y[n−2]", c(b[0]), signe(b[1]), signe(b[2]), signe(-a[1]), signe(-a[2])));
            let stable = if module < 1.0 { "< 1 : stable, les pôles sont dans le cercle unité (diapo 26)" } else { "≥ 1 : instable" };
            ligne(ui, format!("Pôles {}, |p| = {} {stable}.", texte_racines(poles), c(module)));
            ligne(ui, format!("Zéros {}.", texte_racines(zeros)));
            ligne(ui, "5 coefficients et pas de retard t_0.".into());
            ligne(ui, "y[n] réutilise y[n−1] et y[n−2] : le RII est à mémoire infinie (diapo 22).".into());
        });
        plan_z(ui, zeros, poles);
    });
}

fn texte_racines(r: [(f64, f64); 2]) -> String {
    let [(x1, y1), (x2, _)] = r;
    if y1 != 0.0 {
        format!("{} ± {} j", nombre_court(x1), nombre_court(y1.abs()))
    } else if (x1 - x2).abs() < 1e-9 {
        format!("{} (double)", nombre_court(x1))
    } else {
        format!("{} et {}", nombre_court(x1), nombre_court(x2))
    }
}

/// Le plan z : cercle unité, pôles en croix, zéros en ronds.
fn plan_z(ui: &mut Ui, zeros: [(f64, f64); 2], poles: [(f64, f64); 2]) {
    let cercle: Vec<[f64; 2]> = (0..=200).map(|k| (k as f64 / 200.0 * std::f64::consts::TAU).sin_cos()).map(|(s, c)| [c, s]).collect();
    let pts = |r: [(f64, f64); 2]| r.iter().map(|&(x, y)| [x, y]).collect::<Vec<_>>();
    Plot::new("plan z")
        .width(210.0)
        .height(210.0)
        .data_aspect(1.0)
        .default_x_bounds(-1.3, 1.3)
        .default_y_bounds(-1.3, 1.3)
        .x_axis_label("Re z")
        .y_axis_label("Im z")
        .grid_color(style::GRILLE)
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .show(ui, |p| {
            p.line(Line::new("cercle unité", cercle).color(style::GRIS));
            p.points(Points::new("zéros", pts(zeros)).shape(MarkerShape::Circle).filled(false).radius(5.0).color(style::ENCRE));
            p.points(Points::new("pôles", pts(poles)).shape(MarkerShape::Cross).radius(6.0).color(style::ROUGE));
        });
}

/// La case de volume, à la française.
fn volume(ui: &mut Ui, db: &mut f32) -> egui::Response {
    ui.add(egui::DragValue::new(db).range(DB_MIN..=DB_MAX).speed(0.2).custom_formatter(|x, _| texte_db(x as f32)).custom_parser(lire_db))
}

/// Une case à cocher suivie de sa valeur principale en gris ; rend le texte gris, cliquable.
fn case(ui: &mut Ui, oui: &mut bool, nom: &str, detail: String, aide: &str) -> egui::Response {
    ui.horizontal(|ui| {
        ui.checkbox(oui, nom);
        // une ligne par bloc : coupé au bord de la colonne, le texte entier au survol
        let survol = if aide.is_empty() { detail.clone() } else { format!("{detail}\n{aide}") };
        ui.add(egui::Label::new(RichText::new(&detail).small().color(if *oui { style::GRIS_FONCE } else { style::GRIS })).truncate().sense(egui::Sense::click()))
            .on_hover_text(survol)
    })
    .inner
}

/// Une case à cocher suivie de son seuil, réglable sur place, calé à droite de la colonne.
fn case_seuil(ui: &mut Ui, oui: &mut bool, nom: &str, db: &mut f32, plage: RangeInclusive<f32>, aide: &str) {
    ui.horizontal(|ui| {
        ui.checkbox(oui, nom).on_hover_text(aide);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            champ_db(ui, db, plage).on_hover_text(aide);
        });
    });
}

/// Une case de niveau en dB, à la française, sans décimale.
fn champ_db(ui: &mut Ui, db: &mut f32, plage: RangeInclusive<f32>) -> egui::Response {
    ui.add(egui::DragValue::new(db).range(plage).speed(0.2).custom_formatter(|x, _| format!("{} dB", nombre(x as f32, 0))).custom_parser(lire_db))
}

/// Le titre d'un bloc dans la fenêtre Réglages : sa case, son nom, d'où il vient.
fn titre_bloc(ui: &mut Ui, oui: Option<&mut bool>, nom: &str, source: &str) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        match oui {
            Some(o) => ui.checkbox(o, RichText::new(nom).strong()),
            None => ui.label(RichText::new(nom).strong()),
        };
        gris(ui, source);
    });
}

fn gris(ui: &mut Ui, texte: &str) {
    ui.label(RichText::new(texte).small().color(style::TEXTE_GRIS));
}

/// La caractéristique d'entrée-sortie du quantificateur, en marches d'escalier (diapos 23, 28 et 29).
fn escalier(ui: &mut Ui, voie: usize, bits: u32, troncature: bool) {
    let marches: Vec<[f64; 2]> = (0..=1200)
        .map(|k| {
            let x = -1.0 + 2.0 * k as f32 / 1200.0;
            [x as f64, quantifier(x, bits, troncature) as f64]
        })
        .collect();
    Plot::new(("escalier", voie))
        .width(190.0)
        .height(190.0)
        .data_aspect(1.0)
        .default_x_bounds(-1.05, 1.05)
        .default_y_bounds(-1.05, 1.05)
        .x_axis_label("V*")
        .y_axis_label("Vq")
        .grid_color(style::GRILLE)
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .show(ui, |p| {
            p.line(Line::new("Vq = V*", vec![[-1.0, -1.0], [1.0, 1.0]]).color(style::GRIS).style(LineStyle::dashed_dense()));
            p.line(Line::new(format!("{bits} bits"), marches).color(style::ENCRE));
        });
}

fn hz(f: f32) -> String {
    if f >= 1000.0 { format!("{} kHz", nombre(f / 1000.0, if f % 1000.0 == 0.0 { 0 } else { 1 })) } else { format!("{f:.0} Hz") }
}

/// Un nombre à 4 chiffres significatifs, à la française.
fn nombre_court(x: f64) -> String {
    let t = if x != 0.0 && x.abs() < 1e-3 { format!("{x:.3e}") } else { format!("{x:.4}") };
    t.replace('.', ",").replace('-', "−")
}

/// Le filtre en quelques mots : son type et ses fréquences.
fn resume_filtre(r: &ReglagesFiltre) -> String {
    let rx = if r.rii { "RII" } else { "RIF" };
    match r.type_filtre {
        TypeFiltre::PasseBas | TypeFiltre::PasseHaut => format!("{rx} {} {}", r.type_filtre.nom(), hz(r.f_c)),
        TypeFiltre::PasseBande | TypeFiltre::CoupeBande => format!("{rx} {} {} à {}", r.type_filtre.nom(), hz(r.f_bas), hz(r.f_haut)),
    }
}

/// Le pied de page de la planche : titre en capitales et sous-titre à gauche, droits, drapeau et logo à droite.
fn pied(ui: &mut Ui, e: &mut EtatUi) {
    let logo = e.logo.get_or_insert_with(|| {
        let i = eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo-ensam.png")).expect("logo ENSAM");
        let image = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
        ui.ctx().load_texture("logo-ensam", image, egui::TextureOptions::LINEAR)
    });
    egui::Panel::bottom("pied").frame(egui::Frame::new().fill(style::PAPIER).inner_margin(egui::Margin::symmetric(10, 8))).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(style::capitales("Table de mixage / Traitement du signal", 13.0, style::ENCRE));
                ui.label(RichText::new("Cinq voies, les blocs du cours et les filtres numériques du TP").color(style::GRIS_FONCE));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let h = 30.0;
                let taille = logo.size_vec2() * (h / logo.size_vec2().y);
                ui.add(egui::Image::new(egui::load::SizedTexture::new(logo.id(), taille)));
                ui.add_space(8.0);
                style::drapeau_maroc(ui, 18.0);
                ui.add_space(8.0);
                ui.label(RichText::new(style::COPYRIGHT).small().color(style::GRIS));
            });
        });
    });
}

/// La source prend toujours deux rangées, pour que les curseurs de toutes les colonnes soient à la même hauteur.
fn aligner_source(ui: &mut Ui, debut: f32) {
    ui.add_space((HAUTEUR_SOURCE - (ui.cursor().top() - debut)).max(0.0));
}
