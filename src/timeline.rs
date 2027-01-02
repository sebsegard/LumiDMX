//! Shows timecodés : une timeline par morceau (musique MP3 facultative), avec des clips posés
//! dans le temps sur des pistes. Un clip joue une scène, un chaser ou un bouton rapide entre
//! `start` et `start + len`, avec fondus d'entrée et de sortie.
//!
//! Principe : la timeline est une fonction pure du temps. À chaque image, le moteur lit la date
//! courante (horloge de `audio::Player`), demande les clips actifs à cette date ([`Timeline::active`])
//! avec leur niveau (enveloppe [`Clip::level_at`]), et les fusionne comme des playbacks
//! (`playback::merge`). Rien n'est mémorisé entre deux images : on peut sauter n'importe où
//! (rembobiner, avancer) et obtenir exactement le même rendu — d'où le calcul déterministe des pas
//! de chaser ([`chaser_at`]) au lieu de l'avance pas à pas des playbacks live.
//!
//! La [`Setlist`] enchaîne plusieurs timelines (morceaux) ; sa lecture est pilotée par le moteur.

use crate::show::{Chaser, ChaserMode, QuickKind};
use serde::{Deserialize, Serialize};

/// Nombre de pistes d'une timeline.
pub const MAX_LANES: u8 = 16;
/// Durée maximale d'un show ou d'un clip : 6 heures.
const MAX_LEN: f64 = 6.0 * 3600.0;

/// Ce que joue un clip (JSON : `{"kind": "scene", "id": 3}`, `{"kind": "quick", "id": "strobe"}`).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum ClipTarget {
    Scene(u32),
    Chaser(u32),
    /// Bouton rapide (Strobe, Magic, Blinder) actif pendant le clip.
    Quick(QuickKind),
}

/// Clip : un bloc posé sur une piste, qui joue sa cible pendant `[start, start + len[`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    /// Identifiant unique dans sa timeline (0 = nouveau clip, voir [`Timeline::save_clip`]).
    pub id: u32,
    /// Piste (0 = en haut). Sur une même date, la piste de plus petit numéro (la plus haute à
    /// l'écran) gagne pour les canaux LTP (couleurs, positions) ; les intensités se cumulent en HTP.
    pub lane: u8,
    /// Début et durée, en secondes.
    pub start: f64,
    pub len: f64,
    pub target: ClipTarget,
    /// Durée du fondu d'entrée (s), comptée dans `len`.
    #[serde(default)]
    pub fade_in: f64,
    /// Durée du fondu de sortie (s), comptée dans `len` (fade_in + fade_out ≤ len).
    #[serde(default)]
    pub fade_out: f64,
    /// Niveau du clip (0..1).
    #[serde(default = "one")]
    pub level: f32,
}

fn one() -> f32 {
    1.0
}

impl Clip {
    /// Date de fin (exclue).
    pub fn end(&self) -> f64 {
        self.start + self.len
    }

    /// Niveau à l'instant `t` (enveloppe des fondus) ; 0 hors du clip.
    /// Enveloppe trapézoïdale : rampe 0→1 sur `fade_in`, plateau, rampe 1→0 sur `fade_out` ;
    /// le minimum des deux rampes gère aussi les fondus qui se rejoignent. Le tout × `level`.
    pub fn level_at(&self, t: f64) -> f32 {
        if t < self.start || t >= self.end() {
            return 0.0;
        }
        let mut k = 1.0f64;
        if self.fade_in > 0.0 {
            k = k.min((t - self.start) / self.fade_in);
        }
        if self.fade_out > 0.0 {
            k = k.min((self.end() - t) / self.fade_out);
        }
        (k.clamp(0.0, 1.0) as f32) * self.level
    }

    /// Bornes : valeurs finies, durée ≥ 50 ms, fondus contenus dans le clip, piste existante.
    fn sanitize(&mut self) {
        let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
        self.start = fin(self.start, 0.0).clamp(0.0, MAX_LEN);
        self.len = fin(self.len, 1.0).clamp(0.05, MAX_LEN);
        self.fade_in = fin(self.fade_in, 0.0).clamp(0.0, self.len);
        self.fade_out = fin(self.fade_out, 0.0).clamp(0.0, self.len - self.fade_in);
        self.level = if self.level.is_finite() { self.level.clamp(0.0, 1.0) } else { 1.0 };
        self.lane = self.lane.min(MAX_LANES - 1);
    }
}

/// Show timecodé d'un morceau (sauvegardé dans `Show::timelines`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub id: u32,
    pub name: String,
    /// Fichier audio dans `data/audio/` (None : show sans musique).
    #[serde(default)]
    pub audio: Option<String>,
    /// Durée du show (secondes) : celle de la musique, ou réglée à la main.
    pub duration: f64,
    /// Tempo du morceau : cale les effets et la grille d'aimantation (None : tempo libre).
    #[serde(default)]
    pub bpm: Option<f32>,
    /// Date du premier temps (secondes).
    #[serde(default)]
    pub offset: f64,
    /// Clips, dans un ordre quelconque (la priorité se calcule dans [`Timeline::active`]).
    #[serde(default)]
    pub clips: Vec<Clip>,
    /// Dernier id de clip attribué.
    #[serde(default)]
    pub next_clip: u32,
}

/// Modifications d'une timeline (champs absents : inchangés ; `bpm` / `audio` à null : retirés).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelinePatch {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub audio: Option<Option<String>>,
    pub duration: Option<f64>,
    #[serde(default, deserialize_with = "double_option")]
    pub bpm: Option<Option<f32>>,
    pub offset: Option<f64>,
}

/// Distingue « champ absent » (None) de « champ à null » (Some(None)).
fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

impl Timeline {
    /// Timeline vide de 3 minutes, sans musique ni tempo.
    pub fn new(id: u32, name: String) -> Self {
        Self { id, name, audio: None, duration: 180.0, bpm: None, offset: 0.0, clips: vec![], next_clip: 0 }
    }

    /// Applique une modification partielle des propriétés (pas des clips), valeurs bornées.
    pub fn apply(&mut self, p: TimelinePatch) -> Result<(), String> {
        if let Some(n) = p.name {
            let n = n.trim();
            if n.is_empty() {
                return Err("nom de timeline vide".into());
            }
            self.name = n.to_string();
        }
        if let Some(a) = p.audio {
            self.audio = a.filter(|a| !a.trim().is_empty());
        }
        if let Some(d) = p.duration.filter(|d| d.is_finite()) {
            self.duration = d.clamp(1.0, MAX_LEN);
        }
        if let Some(b) = p.bpm {
            self.bpm = b.filter(|b| b.is_finite()).map(|b| b.clamp(20.0, 300.0));
        }
        if let Some(o) = p.offset.filter(|o| o.is_finite()) {
            self.offset = o.clamp(0.0, MAX_LEN);
        }
        Ok(())
    }

    /// Ajoute (id 0) ou remplace un clip ; renvoie son id.
    pub fn save_clip(&mut self, mut c: Clip) -> u32 {
        c.sanitize();
        if c.id != 0 {
            if let Some(x) = self.clips.iter_mut().find(|x| x.id == c.id) {
                *x = c;
                return x.id;
            }
        }
        // Id inconnu ou 0 : nouveau clip ; le compteur reste au-dessus des ids existants.
        self.next_clip = self.next_clip.max(self.clips.iter().map(|c| c.id).max().unwrap_or(0)) + 1;
        c.id = self.next_clip;
        let id = c.id;
        self.clips.push(c);
        id
    }

    /// Battement (temps) à l'instant `t`, si le tempo est réglé.
    /// Pendant la lecture, le moteur cale le compteur de temps des effets dessus : les effets
    /// restent synchronisés à la musique, même après un saut dans la timeline.
    pub fn beat_at(&self, t: f64) -> Option<f64> {
        self.bpm.map(|b| (t - self.offset) * b as f64 / 60.0)
    }

    /// Clips actifs à `t` avec leur niveau, du plus prioritaire au moins prioritaire en dernier :
    /// tri par piste décroissante puis début (la piste 0 et le clip le plus récent s'appliquent en
    /// dernier, donc gagnent pour les canaux LTP).
    pub fn active(&self, t: f64) -> Vec<(&Clip, f32)> {
        let mut v: Vec<(&Clip, f32)> = self.clips.iter().map(|c| (c, c.level_at(t))).filter(|(_, l)| *l > 0.0).collect();
        v.sort_by(|a, b| b.0.lane.cmp(&a.0.lane).then(a.0.start.total_cmp(&b.0.start)));
        v
    }

    /// Retire les clips qui visent une scène / un chaser supprimé.
    pub fn retain_targets(&mut self, scene_ok: impl Fn(u32) -> bool, chaser_ok: impl Fn(u32) -> bool) {
        self.clips.retain(|c| match c.target {
            ClipTarget::Scene(id) => scene_ok(id),
            ClipTarget::Chaser(id) => chaser_ok(id),
            ClipTarget::Quick(_) => true,
        });
    }
}

/// Enchaînement de timelines (setlist) : morceaux joués à la suite.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Setlist {
    /// Timelines, dans l'ordre de passage (une même timeline peut revenir).
    #[serde(default)]
    pub items: Vec<u32>,
    /// Pause entre deux morceaux (secondes) en enchaînement automatique.
    #[serde(default = "default_gap")]
    pub gap: f64,
    /// Enchaînement automatique ; sinon, le morceau suivant est prêt et attend ▶ (ou un GO MIDI).
    #[serde(default = "yes")]
    pub auto: bool,
}

fn default_gap() -> f64 {
    2.0
}
fn yes() -> bool {
    true
}

impl Default for Setlist {
    fn default() -> Self {
        Self { items: vec![], gap: default_gap(), auto: true }
    }
}

impl Setlist {
    /// Retire les timelines disparues ; 200 morceaux au plus, pause bornée à 10 minutes.
    pub fn sanitize(mut self, exists: impl Fn(u32) -> bool) -> Self {
        self.items.retain(|id| exists(*id));
        self.items.truncate(200);
        self.gap = if self.gap.is_finite() { self.gap.clamp(0.0, 600.0) } else { default_gap() };
        self
    }
}

/// Pas d'un chaser joué par un clip, `e` secondes après le début du clip :
/// (pas courant, pas précédent, avancement du fondu enchaîné 0..1). Déterministe : la même date
/// donne toujours le même pas (on peut rembobiner).
/// `bpm` : tempo de la timeline, pour un chaser calé sur les temps.
/// `seed` (l'id du clip) varie le tirage Random d'un clip à l'autre.
pub fn chaser_at(ch: &Chaser, e: f64, seed: u32, bpm: f32) -> Option<(usize, Option<usize>, f32)> {
    let n = ch.steps.len();
    if n == 0 {
        return None;
    }
    // k = nombre de pas écoulés depuis le début du clip ; le pas affiché s'en déduit selon le mode.
    // Calé sur le tempo : les pas comptent leurs temps depuis le début du clip.
    let (period, fade) = match ch.beats {
        Some(b) => {
            let p = b as f64 * 60.0 / (bpm as f64).max(1.0);
            (p, p * ch.beat_fade as f64)
        }
        None => (((ch.fade_ms + ch.hold_ms).max(50) as f64) / 1000.0, ch.fade_ms as f64 / 1000.0),
    };
    let k = (e.max(0.0) / period).floor() as u64;
    let step = |k: u64| -> usize {
        match ch.mode {
            ChaserMode::Loop => (k % n as u64) as usize,
            ChaserMode::Once => (k as usize).min(n - 1),
            ChaserMode::PingPong => {
                if n < 2 {
                    return 0;
                }
                // Aller-retour de période 2(n − 1) : 0, 1, …, n−1, n−2, …, 1, puis recommence.
                let p = 2 * (n as u64 - 1);
                let r = k % p;
                (if r < n as u64 { r } else { p - r }) as usize
            }
            ChaserMode::Random => {
                if n < 2 {
                    return 0;
                }
                ((crate::fx::hash(seed as usize, k as i64) * n as f32) as usize).min(n - 1)
            }
        }
    };
    let cur = step(k);
    // Pas précédent (source du fondu enchaîné), sauf s'il est identique au courant (Once en fin,
    // tirage Random répété) : pas de fondu.
    let prev = if k > 0 { Some(step(k - 1)).filter(|p| *p != cur) } else { None };
    let t = if fade <= 0.0 { 1.0 } else { ((e - k as f64 * period) / fade).clamp(0.0, 1.0) as f32 };
    Some((cur, prev, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(start: f64, len: f64, fi: f64, fo: f64) -> Clip {
        Clip { id: 0, lane: 0, start, len, target: ClipTarget::Scene(1), fade_in: fi, fade_out: fo, level: 1.0 }
    }

    #[test]
    fn envelope() {
        let c = clip(10.0, 4.0, 1.0, 2.0);
        assert_eq!(c.level_at(9.99), 0.0);
        assert!((c.level_at(10.5) - 0.5).abs() < 1e-6);
        assert_eq!(c.level_at(11.5), 1.0);
        assert!((c.level_at(13.0) - 0.5).abs() < 1e-6);
        assert_eq!(c.level_at(14.0), 0.0);
        let mut c = clip(0.0, 1.0, 5.0, 5.0);
        c.sanitize();
        assert!(c.fade_in + c.fade_out <= c.len + 1e-9);
    }

    #[test]
    fn chaser_steps_by_time() {
        let ch = Chaser { id: 1, name: "c".into(), steps: vec![1, 2, 3], hold_ms: 900, fade_ms: 100, mode: ChaserMode::Loop, folder: String::new(), beats: None, beat_fade: 0.0 };
        assert_eq!(chaser_at(&ch, 0.0, 1, 120.0), Some((0, None, 0.0)));
        let (s, p, t) = chaser_at(&ch, 1.05, 1, 120.0).unwrap();
        assert_eq!((s, p), (1, Some(0)));
        assert!((t - 0.5).abs() < 1e-4);
        assert_eq!(chaser_at(&ch, 3.5, 1, 120.0).unwrap().0, 0); // boucle
        let pp = Chaser { mode: ChaserMode::PingPong, ..ch.clone() };
        let seq: Vec<usize> = (0..6).map(|k| chaser_at(&pp, k as f64 + 0.5, 1, 120.0).unwrap().0).collect();
        assert_eq!(seq, vec![0, 1, 2, 1, 0, 1]);
        let once = Chaser { mode: ChaserMode::Once, ..ch.clone() };
        assert_eq!(chaser_at(&once, 10.0, 1, 120.0).unwrap().0, 2);
        // Calé sur le tempo : un demi-temps par pas à 120 BPM = 250 ms, fondu sur la moitié du pas.
        let sync = Chaser { beats: Some(0.5), beat_fade: 0.5, ..ch };
        let seq: Vec<usize> = (0..4).map(|k| chaser_at(&sync, k as f64 * 0.25 + 0.2, 1, 120.0).unwrap().0).collect();
        assert_eq!(seq, vec![0, 1, 2, 0]);
        assert!((chaser_at(&sync, 0.3125, 1, 120.0).unwrap().2 - 0.5).abs() < 1e-4);
        assert_eq!(chaser_at(&sync, 0.6, 1, 60.0).unwrap().0, 1);
    }

    #[test]
    fn priority_and_patch() {
        let mut tl = Timeline::new(1, "Morceau".into());
        let a = tl.save_clip(Clip { lane: 1, ..clip(0.0, 10.0, 0.0, 0.0) });
        let b = tl.save_clip(Clip { lane: 0, ..clip(2.0, 4.0, 0.0, 0.0) });
        assert_ne!(a, b);
        let act: Vec<u32> = tl.active(3.0).iter().map(|(c, _)| c.id).collect();
        assert_eq!(act, vec![a, b]); // piste 0 en dernier : prioritaire
        tl.apply(serde_json::from_str(r#"{"bpm":128,"offset":0.5}"#).unwrap()).unwrap();
        assert_eq!(tl.beat_at(0.5 + 60.0 / 128.0), Some(1.0));
        tl.apply(serde_json::from_str(r#"{"bpm":null}"#).unwrap()).unwrap();
        assert_eq!(tl.bpm, None);
        tl.apply(serde_json::from_str(r#"{"name":"Intro"}"#).unwrap()).unwrap();
        assert_eq!((tl.name.as_str(), tl.offset), ("Intro", 0.5));
    }
}
