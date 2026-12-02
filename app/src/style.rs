//! L'allure d'une planche technique : papier blanc, encre, traits fins, capitales espacées,
//! TeX Gyre Heros, et le rouge pour l'alarme seulement.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Rect, Response,
    Sense, Shadow, Shape, Stroke, Ui,
};

pub const PAPIER: Color32 = Color32::WHITE;
pub const ENCRE: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
pub const GRIS_FONCE: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
pub const GRIS: Color32 = Color32::from_rgb(0x8d, 0x8d, 0x8d);
pub const GRIS_CLAIR: Color32 = Color32::from_rgb(0xc4, 0xc4, 0xc4);
pub const ROUGE: Color32 = Color32::from_rgb(0xd6, 0x27, 0x28);
const SURVOL: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf2);

/// Le tracé : quadrillage à peine visible, entrée en gris, sortie à l'encre.
pub const GRILLE: Color32 = Color32::from_rgb(0xec, 0xec, 0xec);
pub const ENTREE: Color32 = GRIS;
pub const SORTIE: Color32 = ENCRE;
pub const TEXTE_GRIS: Color32 = GRIS_FONCE;

/// Plage des curseurs de volume (dB) ; le bas est affiché −∞.
pub const DB_MIN: f32 = -60.0;
pub const DB_MAX: f32 = 6.0;

pub const COPYRIGHT: &str = "© 2026 Yassine El Aidous (none)";

pub fn appliquer(ctx: &egui::Context) {
    let mut polices = FontDefinitions::default();
    let donnees = |o: &'static [u8]| std::sync::Arc::new(FontData::from_static(o));
    polices.font_data.insert("heros".into(), donnees(include_bytes!("../assets/texgyreheros-regular.otf")));
    polices.font_data.insert("heros-gras".into(), donnees(include_bytes!("../assets/texgyreheros-bold.otf")));
    // Heros n'a pas tous les signes (₀) : DejaVu prend le relais
    polices.font_data.insert("secours".into(), donnees(include_bytes!("../assets/DejaVuSans.ttf")));
    for famille in [FontFamily::Proportional, FontFamily::Monospace] {
        let f = polices.families.entry(famille).or_default();
        f.insert(0, "secours".into());
        f.insert(0, "heros".into());
    }
    polices.families.insert(FontFamily::Name("gras".into()), vec!["heros-gras".into(), "secours".into()]);
    ctx.set_fonts(polices);

    let mut v = egui::Visuals::light();
    v.panel_fill = PAPIER;
    v.window_fill = PAPIER;
    v.faint_bg_color = PAPIER;
    v.extreme_bg_color = PAPIER;
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    v.window_stroke = Stroke::new(1.0, ENCRE);
    v.selection.bg_fill = GRILLE;
    v.selection.stroke = Stroke::new(1.0, ENCRE);
    v.slider_trailing_fill = false;
    v.hyperlink_color = ENCRE;
    v.handle_shape = egui::style::HandleShape::Circle;
    let w = &mut v.widgets;
    for (etat, fond, bord) in [
        (&mut w.noninteractive, PAPIER, GRIS_CLAIR),
        (&mut w.inactive, PAPIER, GRIS_CLAIR),
        (&mut w.hovered, SURVOL, ENCRE),
        (&mut w.active, GRILLE, ENCRE),
        (&mut w.open, GRILLE, ENCRE),
    ] {
        // tout est blanc cerclé de gris : le rail des curseurs, que egui peint avec ce fond, est redessiné par `curseur`
        etat.bg_fill = PAPIER;
        etat.weak_bg_fill = fond;
        etat.bg_stroke = Stroke::new(1.0, bord);
        etat.fg_stroke = Stroke::new(1.0, ENCRE);
        etat.corner_radius = CornerRadius::ZERO;
        etat.expansion = 0.0;
    }
    ctx.set_visuals(v);

    ctx.global_style_mut(|s| {
        for (texte, taille) in [
            (egui::TextStyle::Body, 13.0),
            (egui::TextStyle::Button, 13.0),
            (egui::TextStyle::Small, 11.0),
            (egui::TextStyle::Monospace, 13.0),
            (egui::TextStyle::Heading, 15.0),
        ] {
            s.text_styles.insert(texte, FontId::proportional(taille));
        }
        s.spacing.item_spacing = vec2(6.0, 5.0);
        s.spacing.button_padding = vec2(7.0, 2.0);
        s.spacing.slider_rail_height = 1.0;
    });
}

/// Capitales espacées, comme les titres de la planche.
pub fn capitales(texte: &str, taille: f32, couleur: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let format = egui::TextFormat {
        font_id: FontId::proportional(taille),
        color: couleur,
        extra_letter_spacing: taille * 0.12,
        ..Default::default()
    };
    job.append(&texte.to_uppercase(), 0.0, format);
    job
}

/// Un onglet en capitales, souligné quand il est ouvert. Vrai au clic.
pub fn onglet(ui: &mut Ui, ouvert: bool, texte: &str) -> bool {
    let r = ui.add(egui::Label::new(capitales(texte, 12.0, if ouvert { ENCRE } else { GRIS })).sense(Sense::click()));
    if ouvert {
        ui.painter().hline(r.rect.x_range(), r.rect.bottom() + 2.0, Stroke::new(1.5, ENCRE));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Une colonne de la table : titre en capitales espacées, souligné quand la colonne est choisie, puis son contenu.
/// Cliquer le titre la choisit. Le rect rendu couvre toute la colonne, pour la visite et les traits de séparation.
pub fn boite_groupe(ui: &mut Ui, titre: &str, choisie: bool, largeur: f32, contenu: impl FnOnce(&mut Ui)) -> Response {
    let colonne = ui.vertical(|ui| {
        ui.set_width(largeur);
        let t = ui.add(egui::Label::new(capitales(titre, 12.5, if choisie { ENCRE } else { GRIS_FONCE })).sense(Sense::click()));
        if choisie {
            ui.painter().hline(t.rect.x_range(), t.rect.bottom() + 2.0, Stroke::new(1.5, ENCRE));
        }
        ui.add_space(8.0);
        contenu(ui);
        t.on_hover_cursor(egui::CursorIcon::PointingHand)
    });
    colonne.inner.union(colonne.response)
}

/// Curseur en trait fin : rail gris d'un pixel, bouton rond blanc cerclé d'encre.
pub fn curseur(ui: &mut Ui, valeur: &mut f32, plage: std::ops::RangeInclusive<f32>, vertical: bool, pas: Option<f64>) -> Response {
    let (min, max) = (*plage.start(), *plage.end());
    let r = ui
        .scope(|ui| {
            // egui peint le rail avec ce fond : gris ici seulement, les cases à cocher restent blanches
            ui.visuals_mut().widgets.inactive.bg_fill = GRIS;
            let mut c = egui::Slider::new(valeur, plage).show_value(false);
            if vertical {
                c = c.vertical();
            }
            if let Some(p) = pas {
                c = c.step_by(p);
            }
            ui.add(c)
        })
        .inner;
    // le bouton blanc par-dessus celui de egui, au même endroit : rayon = épaisseur / 2,5
    let f = ((*valeur - min) / (max - min)).clamp(0.0, 1.0);
    let (rayon, centre) = if vertical {
        let m = r.rect.width() / 2.5;
        (m, pos2(r.rect.center().x, r.rect.bottom() - m - f * (r.rect.height() - 2.0 * m)))
    } else {
        let m = r.rect.height() / 2.5;
        (m, pos2(r.rect.left() + m + f * (r.rect.width() - 2.0 * m), r.rect.center().y))
    };
    let trait_ = if r.hovered() || r.dragged() { 1.6 } else { 1.0 };
    ui.painter().circle(centre, rayon, PAPIER, Stroke::new(trait_, ENCRE));
    r
}

fn fraction_db(db: f32) -> f32 {
    ((db - DB_MIN) / (DB_MAX - DB_MIN)).clamp(0.0, 1.0)
}

/// Curseur de volume vertical avec ses graduations en dB, de +6 à −∞.
pub fn curseur_db(ui: &mut Ui, valeur: &mut f32, hauteur: f32) -> Response {
    ui.horizontal(|ui| {
        let (graduations, _) = ui.allocate_exact_size(vec2(24.0, hauteur), Sense::hover());
        ui.spacing_mut().slider_width = hauteur;
        let r = curseur(ui, valeur, DB_MIN..=DB_MAX, true, None);
        let marge = r.rect.width() / 2.5;
        let (haut, bas) = (r.rect.top() + marge, r.rect.bottom() - marge);
        let p = ui.painter();
        p.text(pos2(graduations.right() - 2.0, graduations.top() - 9.0), Align2::RIGHT_CENTER, "dB", FontId::proportional(9.5), GRIS);
        // un curseur court perd d'abord la graduation +6, collée au 0
        let mut posees: Vec<f32> = Vec::new();
        for (v, t) in [(0.0, "0"), (-20.0, "−20"), (-40.0, "−40"), (DB_MIN, "−∞"), (6.0, "+6")] {
            let y = bas - fraction_db(v) * (bas - haut);
            if posees.iter().any(|p| (p - y).abs() < 11.0) {
                continue;
            }
            posees.push(y);
            p.text(pos2(graduations.right() - 5.0, y), Align2::RIGHT_CENTER, t, FontId::proportional(9.5), GRIS_FONCE);
            p.hline(graduations.right() - 3.0..=graduations.right(), y, Stroke::new(1.0, GRIS));
        }
        r
    })
    .inner
}

/// Barre de niveau à l'encre, rouge au-dessus de −1 dBFS, sur la même échelle que le curseur. `crete` linéaire.
pub fn vumetre(ui: &mut Ui, crete: f32, hauteur: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(5.0, hauteur), Sense::hover());
    let p = ui.painter();
    let db = 20.0 * crete.max(1e-9).log10();
    let h = fraction_db(db) * rect.height();
    let barre = Rect::from_min_max(pos2(rect.left(), rect.bottom() - h), rect.right_bottom());
    p.rect_filled(barre, 0.0, if db > -1.0 { ROUGE } else { ENCRE });
    p.rect_stroke(rect, 0.0, Stroke::new(1.0, GRIS_CLAIR), egui::StrokeKind::Outside);
}

/// Un nombre à la française : virgule décimale, vrai signe moins.
pub fn nombre(v: f32, decimales: usize) -> String {
    format!("{v:.decimales$}").replace('.', ",").replace('-', "−")
}

/// Texte d'un niveau en dB pour les cases : −∞ en bas de course.
pub fn texte_db(v: f32) -> String {
    if v <= DB_MIN { "−∞ dB".into() } else { format!("{} dB", nombre(v, 1)) }
}

/// Relit ce que `texte_db` écrit, ou ce qu'on tape avec une virgule.
pub fn lire_db(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches("dB").trim().replace(',', ".").replace('−', "-");
    if s == "-∞" { Some(DB_MIN as f64) } else { s.parse().ok() }
}

/// Le drapeau du Maroc : fond rouge, étoile verte à cinq branches tracée d'un seul trait.
pub fn drapeau_maroc(ui: &mut Ui, hauteur: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(hauteur * 1.5, hauteur), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0.0, Color32::from_rgb(0xc1, 0x27, 0x2d));
    let (c, rayon) = (r.center(), hauteur * 0.32);
    let sommets: Vec<_> = (0..=5)
        .map(|i| {
            let a = i as f32 * 4.0 * std::f32::consts::PI / 5.0;
            pos2(c.x + rayon * a.sin(), c.y - rayon * a.cos())
        })
        .collect();
    p.add(Shape::line(sommets, Stroke::new(hauteur * 0.06, Color32::from_rgb(0x00, 0x62, 0x33))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_a_la_francaise() {
        assert_eq!(texte_db(-6.0), "−6,0 dB");
        assert_eq!(texte_db(DB_MIN), "−∞ dB");
        for v in [-6.0, 0.0, 3.5] {
            assert_eq!(lire_db(&texte_db(v)), Some(v as f64));
        }
        assert_eq!(lire_db(&texte_db(DB_MIN)), Some(DB_MIN as f64));
        assert_eq!(lire_db("-2,5"), Some(-2.5));
    }
}
