//! Lire un fichier son (wav, mp3, flac, m4a, vidéo mp4) en stéréo à 48 kHz. Partagé par la table et `mixage`.

use std::ffi::OsStr;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as ErreurSym;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::anneau::catmull_rom;

/// Ramène un signal mono de `fe` Hz à 48 kHz.
pub fn reechantillonner(x: &[f32], fe: u32) -> Vec<f32> {
    if fe == moteur::FE as u32 || x.is_empty() {
        return x.to_vec();
    }
    let pas = fe as f64 / moteur::FE as f64;
    let n = (x.len() as f64 / pas) as usize;
    let dernier = x.len() as isize - 1;
    let y = |j: isize| x[j.clamp(0, dernier) as usize];
    (0..n)
        .map(|k| {
            let t = k as f64 * pas;
            let i = t as isize;
            catmull_rom(&[y(i - 1), y(i), y(i + 1), y(i + 2)], (t - i as f64) as f32)
        })
        .collect()
}

/// Décode tout le fichier en stéréo 48 kHz (le mono est recopié sur les deux côtés).
pub fn decoder_fichier(chemin: &Path) -> Result<(Vec<f32>, Vec<f32>), String> {
    let illisible = |e: &dyn std::fmt::Display| format!("Fichier illisible: {e}");
    let fichier = std::fs::File::open(chemin).map_err(|e| illisible(&e))?;
    let mss = MediaSourceStream::new(Box::new(fichier), Default::default());
    let mut indice = Hint::new();
    if let Some(ext) = chemin.extension().and_then(OsStr::to_str) {
        indice.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&indice, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| illisible(&e))?;
    let piste = format.default_track(TrackType::Audio).ok_or("Fichier illisible: pas de piste audio")?;
    let params = piste.codec_params.as_ref().and_then(|p| p.audio()).ok_or("Fichier illisible: format inconnu")?;
    let mut decodeur = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| illisible(&e))?;
    let id = piste.id;

    let (mut g, mut d) = (Vec::new(), Vec::new());
    let mut fe = 0;
    let mut entrelace: Vec<f32> = Vec::new();
    loop {
        let paquet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(e) => return Err(illisible(&e)),
        };
        if paquet.track_id != id {
            continue;
        }
        match decodeur.decode(&paquet) {
            Ok(tampon) => {
                fe = tampon.spec().rate();
                let canaux = tampon.spec().channels().count().max(1);
                entrelace.resize(tampon.samples_interleaved(), 0.0);
                tampon.copy_to_slice_interleaved(&mut entrelace);
                for trame in entrelace.chunks_exact(canaux) {
                    g.push(trame[0]);
                    d.push(trame[canaux.min(2) - 1]);
                }
            }
            Err(ErreurSym::DecodeError(_)) => {} // un paquet abîmé : on saute
            Err(e) => return Err(illisible(&e)),
        }
    }
    if g.is_empty() {
        return Err("Fichier illisible: aucun son".into());
    }
    Ok((reechantillonner(&g, fe), reechantillonner(&d, fe)))
}
