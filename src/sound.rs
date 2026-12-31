//! Son en direct : une entrée audio (micro, entrée ligne, sortie de la table de mixage) ou le son
//! que joue le PC lui-même, analysés en temps réel pour jouer sans timeline préparée.
//!
//! - [`Analyzer`] (sans périphérique, testable) : niveau global et bandes (graves, médiums,
//!   aigus) normalisés, détection des coups de grosse caisse (« kick »), tempo et phase du temps.
//! - [`Sound`] : capture sur l'entrée choisie (cpal, via rodio) dans un thread dédié, qui nourrit
//!   l'analyseur. Le moteur lit un instantané à chaque image (`Engine::publish_levels`) :
//!   - il peut caler le tempo des effets sur la musique (« suivre le tempo ») ;
//!   - il transforme les bandes, le kick et le temps en messages d'un contrôleur virtuel
//!     « Son (entrée audio) », affectables aux mêmes actions que le MIDI (onglet MIDI).
//!
//! Écouter une sortie du PC : sous Windows, WASAPI le permet directement (« loopback », ouvert par
//! cpal quand on demande un flux d'entrée sur un périphérique de sortie). Sous Linux, l'entrée
//! « moniteur » du serveur de son (PulseAudio ou PipeWire) est lue par `parec`, car ALSA ne la
//! propose pas. macOS n'offre rien d'équivalent : il faut un périphérique virtuel (BlackHole…),
//! qui apparaît alors parmi les entrées.
//!
//! Le tempo vient de l'autocorrélation de l'enveloppe des attaques (trois bandes) sur les 8 dernières
//! secondes : chaque tempo est noté par la ressemblance à 1, 2, 3 et 4 temps d'écart, avec une moyenne
//! glissante de quelques secondes et une préférence pour les tempos moyens et pour celui déjà trouvé.
//! La phase vient d'un peigne aligné sur les attaques. Rien n'est donné tant que la confiance est faible.

use crate::ai::audio::Biquad;
use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Nom du contrôleur virtuel dans les mappings MIDI.
pub const DEVICE: &str = "Son (entrée audio)";
// Sources du contrôleur virtuel (canal 1) : CC 1 niveau, CC 2 graves, CC 3 médiums, CC 4 aigus
// (valeurs continues 0..127) ; note 36 kick, note 37 temps (appui bref à chaque événement).
// Liste reprise par l'interface (MidiView.svelte, SOUND_SOURCES).

/// Durée d'une trame d'analyse (≈ 86 par seconde).
const HOP_S: f64 = 0.0116;
/// Historique des attaques pour le tempo.
const HISTORY_S: f64 = 8.0;
/// Intervalle entre deux estimations du tempo.
const TEMPO_EVERY_S: f64 = 0.5;
/// Correction du compteur de temps des effets pour suivre la musique : `err` = écart entre le temps
/// entendu et celui des effets (−0,5..0,5 temps), `dt` = durée écoulée (s).
///
/// Rattrapage doux (environ une seconde), qui ne change jamais la vitesse de plus de 5 % : un effet ne
/// doit pas sembler accélérer ou ralentir quand le temps entendu bouge.
pub fn follow_shift(err: f64, dt: f64, bpm: f64) -> f64 {
    let max = 0.05 * dt * bpm / 60.0;
    (err * 1.5 * dt).clamp(-max, max)
}

/// Confiance à partir de laquelle un tempo est donné, à l'écran comme aux effets.
pub const FOLLOW_MIN: f32 = 0.35;
/// Ressemblance moyenne (0..1) → confiance.
const CONF: f64 = 2.5;
const BPM_MIN: f64 = 60.0;
const BPM_MAX: f64 = 200.0;
/// Pas de la grille des tempos essayés, et leur nombre.
const BPM_STEP: f64 = 0.5;
const GRID: usize = ((BPM_MAX - BPM_MIN) / BPM_STEP) as usize + 1;
/// Part de chaque nouvelle estimation dans la moyenne glissante (une toutes les 0,5 s).
const BLEND: f64 = 0.12;

/// Réglages (propres au PC : data/sound.json).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SoundConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Entrée ou sortie audio (None : celle par défaut du système).
    #[serde(default)]
    pub device: Option<String>,
    /// Écouter une sortie du PC (ce qu'il joue) au lieu d'une entrée.
    #[serde(default)]
    pub output: bool,
    /// Caler le tempo des effets sur le tempo détecté (hors timeline avec tempo).
    #[serde(default)]
    pub follow: bool,
    /// Sensibilité des bandes (1 = normale).
    #[serde(default = "one")]
    pub gain: f32,
}

fn one() -> f32 {
    1.0
}

impl Default for SoundConfig {
    fn default() -> Self {
        Self { enabled: false, device: None, output: false, follow: false, gain: 1.0 }
    }
}

/// Résultat de l'analyse à un instant.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Snapshot {
    /// Niveau global, graves, médiums, aigus (0..1).
    pub levels: [f32; 4],
    /// Tempo détecté (None tant que la confiance est trop faible).
    pub bpm: Option<f32>,
    /// Confiance dans le tempo (0..1).
    pub confidence: f32,
    /// Position dans le temps courant (0 = sur le temps).
    #[serde(skip)]
    pub phase: f64,
    /// Compteurs d'événements (le moteur compare avec les valeurs déjà vues).
    #[serde(skip)]
    pub kicks: u64,
    #[serde(skip)]
    pub beats: u64,
}

/// Analyse en temps réel d'un flux mono.
pub struct Analyzer {
    sr: u32,
    hop: usize,
    /// Énergies (somme des carrés) et nombre d'échantillons de la trame en cours.
    acc: [f64; 4],
    count: usize,
    lp_bass: Biquad,
    hp_mid: Biquad,
    lp_mid: Biquad,
    hp_high: Biquad,
    /// Maximum glissant de chaque bande (normalisation), décroît lentement.
    peak: [f64; 4],
    /// Niveaux lissés affichés.
    smooth: [f64; 4],
    prev_log: f64,
    /// Énergies des trois bandes à la trame précédente (log, relatives à leur maximum).
    prev_bands: [f64; 3],
    /// Enveloppe des attaques (trames).
    odf: VecDeque<f64>,
    /// Attaques des graves seules (kick).
    kick_odf: VecDeque<f64>,
    frame: u64,
    last_kick: u64,
    next_tempo: u64,
    /// Score moyen de chaque tempo de la grille, et poids accumulé (0 au départ, tend vers 1).
    scores: Vec<f64>,
    weight: f64,
    bpm: Option<f64>,
    confidence: f64,
    /// Trame du dernier temps (fractionnaire) et période en trames.
    beat_at: f64,
    /// Estimations de suite où un autre calage était nettement meilleur.
    away: u32,
    period: f64,
    next_beat: f64,
    kicks: u64,
    beats: u64,
    pub gain: f32,
}

impl Analyzer {
    pub fn new(sr: u32) -> Self {
        let hop = ((sr as f64 * HOP_S) as usize).max(64);
        Self {
            sr,
            hop,
            acc: [0.0; 4],
            count: 0,
            lp_bass: Biquad::new(sr, 150.0, false),
            hp_mid: Biquad::new(sr, 150.0, true),
            lp_mid: Biquad::new(sr, 2500.0, false),
            hp_high: Biquad::new(sr, 3000.0, true),
            peak: [1e-4; 4],
            smooth: [0.0; 4],
            prev_log: 0.0,
            prev_bands: [0.0; 3],
            odf: VecDeque::new(),
            kick_odf: VecDeque::new(),
            frame: 0,
            last_kick: 0,
            next_tempo: 0,
            scores: vec![0.0; GRID],
            weight: 0.0,
            bpm: None,
            confidence: 0.0,
            beat_at: 0.0,
            away: 0,
            period: 0.0,
            next_beat: f64::MAX,
            kicks: 0,
            beats: 0,
            gain: 1.0,
        }
    }

    fn fps(&self) -> f64 {
        self.sr as f64 / self.hop as f64
    }

    /// Ajoute des échantillons mono (−1..1). Une trame se termine tous les `hop` échantillons,
    /// à cheval sur plusieurs appels si besoin.
    pub fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            let v = s as f64;
            let b = self.lp_bass.run(v);
            let m = self.lp_mid.run(self.hp_mid.run(v));
            let h = self.hp_high.run(v);
            self.acc[0] += v * v;
            self.acc[1] += b * b;
            self.acc[2] += m * m;
            self.acc[3] += h * h;
            self.count += 1;
            if self.count >= self.hop {
                let k = self.count as f64;
                let rms = self.acc.map(|x| (x / k).sqrt());
                self.acc = [0.0; 4];
                self.count = 0;
                self.frame_done(rms);
            }
        }
    }

    fn frame_done(&mut self, rms: [f64; 4]) {
        self.frame += 1;
        let fps = self.fps();
        // Normalisation : maximum glissant qui décroît de moitié en ~8 s, plancher anti-bruit.
        let decay = 0.5f64.powf(1.0 / (8.0 * fps));
        for i in 0..4 {
            self.peak[i] = (self.peak[i] * decay).max(rms[i]).max(1e-4);
            let lvl = (rms[i] / self.peak[i] * self.gain as f64).min(1.0);
            let lvl = if self.peak[i] < 2e-3 { 0.0 } else { lvl };
            // Attaque rapide, retombée douce.
            let k = if lvl > self.smooth[i] { 0.6 } else { 0.12 };
            self.smooth[i] += (lvl - self.smooth[i]) * k;
        }
        // Attaques : hausse du log de l'énergie (graves surtout, plus le global).
        let lb = (1.0 + 1000.0 * rms[1]).ln();
        let kick = (lb - self.prev_log).max(0.0);
        self.prev_log = lb;
        // Pour le tempo : attaques des trois bandes, chacune relative à son maximum récent (une
        // caisse claire ou un charleston comptent autant qu'une grosse caisse).
        let mut o = 0.0;
        for i in 0..3 {
            let l = (1.0 + 30.0 * rms[i + 1] / self.peak[i + 1].max(1e-3)).ln();
            o += (l - self.prev_bands[i]).max(0.0);
            self.prev_bands[i] = l;
        }
        let max_len = (HISTORY_S * fps) as usize;
        for (buf, v) in [(&mut self.odf, o), (&mut self.kick_odf, kick)] {
            buf.push_back(v);
            if buf.len() > max_len {
                buf.pop_front();
            }
        }
        self.detect_kick(kick, fps);
        if self.frame >= self.next_tempo {
            self.next_tempo = self.frame + (TEMPO_EVERY_S * fps) as u64;
            self.estimate_tempo(fps);
        }
        // Temps prédits par la grille (phase recalée à chaque estimation).
        if self.bpm.is_some() && self.frame as f64 >= self.next_beat {
            self.beats += 1;
            self.next_beat += self.period;
        }
    }

    /// Kick : attaque des graves nettement au-dessus de la moyenne de la dernière seconde.
    fn detect_kick(&mut self, v: f64, fps: f64) {
        let n = (fps as usize).min(self.kick_odf.len());
        if n < 10 {
            return;
        }
        let recent = self.kick_odf.iter().rev().take(n);
        let (sum, sq) = recent.fold((0.0, 0.0), |(s, q), x| (s + x, q + x * x));
        let mean = sum / n as f64;
        let sd = (sq / n as f64 - mean * mean).max(0.0).sqrt();
        let refractory = (0.15 * fps) as u64;
        if v > mean + 2.0 * sd && v > 0.15 && self.frame - self.last_kick > refractory {
            self.last_kick = self.frame;
            self.kicks += 1;
        }
    }

    fn estimate_tempo(&mut self, fps: f64) {
        let n = self.odf.len();
        if n < (3.0 * fps) as usize {
            return;
        }
        // Silence (ou bruit de fond) : pas de tempo.
        if self.peak[0] < 2e-3 {
            self.confidence = 0.0;
            self.weight = 0.0;
            self.beat_at = 0.0;
            self.scores.fill(0.0);
            return;
        }
        // Enveloppe centrée, légèrement lissée (tolère un jeu humain ou un pas de trame).
        let x: Vec<f64> = self.odf.iter().copied().collect();
        let mean = x.iter().sum::<f64>() / n as f64;
        let d: Vec<f64> = (0..n).map(|i| 0.5 * x[i] + 0.25 * (x[i.saturating_sub(1)] + x[(i + 1).min(n - 1)]) - mean).collect();
        let e0 = d.iter().map(|v| v * v).sum::<f64>() / n as f64;
        if e0 < 1e-9 {
            self.confidence = 0.0;
            return;
        }
        // Autocorrélation non biaisée, jusqu'à 4 temps au tempo le plus lent (ou la moitié de l'historique).
        let max = ((240.0 * fps / BPM_MIN) as usize + 2).min(n / 2);
        let acf: Vec<f64> = (0..=max).map(|lag| (lag..n).map(|i| d[i] * d[i - lag]).sum::<f64>() / (n - lag) as f64 / e0).collect();
        let at = |lag: f64| {
            let k = lag as usize;
            (k < max).then(|| acf[k] + (acf[k + 1] - acf[k]) * (lag - k as f64))
        };
        // Un tempo est bon si la musique se ressemble à 1, 2, 3 et 4 temps d'écart. La moyenne
        // glissante sur plusieurs secondes gomme les passages ambigus ; tempos moyens favorisés.
        self.weight += (1.0 - self.weight) * BLEND;
        for (g, score) in self.scores.iter_mut().enumerate() {
            let p = 60.0 * fps / (BPM_MIN + g as f64 * BPM_STEP);
            let (mut sum, mut w) = (0.0, 0.0);
            for (k, wk) in [(1.0, 1.0), (2.0, 1.0), (3.0, 0.5), (4.0, 1.0)] {
                if let Some(v) = at(k * p) {
                    sum += v * wk;
                    w += wk;
                }
            }
            *score += (sum / w.max(1e-9) - *score) * BLEND;
        }
        let bpm_at = |g: f64| BPM_MIN + g * BPM_STEP;
        let prior = |g: usize| (-0.5 * ((bpm_at(g as f64) / 115.0).log2() / 0.6).powi(2)).exp();
        let val = |g: usize| self.scores[g].max(0.0) * prior(g);
        let top = |r: std::ops::Range<usize>| r.max_by(|a, b| val(*a).total_cmp(&val(*b))).unwrap_or(0);
        let mut best = top(0..GRID);
        // Tempo déjà trouvé et toujours presque aussi bon : on le garde (pas de va-et-vient).
        if let Some(b) = self.bpm.filter(|_| self.confidence >= FOLLOW_MIN as f64) {
            let g = ((b - BPM_MIN) / BPM_STEP).round().max(0.0) as usize;
            let near = top(g.saturating_sub(6)..(g + 7).min(GRID));
            if val(near) >= 0.8 * val(best) {
                best = near;
            }
        }
        // Moyenne ramenée à son poids : juste dès les premières secondes.
        self.confidence = (self.scores[best] / self.weight * CONF).clamp(0.0, 1.0) * (self.weight / 0.3).min(1.0);
        if self.confidence < FOLLOW_MIN as f64 {
            return;
        }
        // Interpolation parabolique autour du pic.
        let (a, b, c) = (self.scores[best.saturating_sub(1)], self.scores[best], self.scores[(best + 1).min(GRID - 1)]);
        let den = a - 2.0 * b + c;
        let off = if den.abs() > 1e-12 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let bpm = bpm_at(best as f64 + off);
        self.bpm = Some((bpm * 10.0).round() / 10.0);
        self.period = 60.0 * fps / bpm;
        self.align_phase();
    }

    /// Phase : décalage qui aligne au mieux une grille de période `period` sur les attaques
    /// récentes (dernières 8 périodes).
    ///
    /// Une fois calé, le temps avance tout seul et n'est que légèrement corrigé ; il ne change de
    /// place (contretemps, nouveau morceau) que si un autre calage est nettement meilleur 2 s de suite.
    fn align_phase(&mut self) {
        let n = self.odf.len();
        let p = self.period;
        if p < 2.0 || n < (p * 4.0) as usize {
            return;
        }
        let now = self.frame as f64;
        // Force des attaques (la grosse caisse compte plus) sur les 16 derniers temps, `ph` trames avant.
        let hit = |i: usize| self.odf[i] + 2.0 * self.kick_odf[i];
        let score = |ph: f64| -> f64 {
            (0..16)
                .map_while(|k| {
                    let pos = (n - 1) as f64 - ph - k as f64 * p;
                    (pos >= 0.0).then(|| {
                        let j = pos as usize;
                        hit(j) + (hit((j + 1).min(n - 1)) - hit(j)) * (pos - j as f64)
                    })
                })
                .sum()
        };
        let top = |from: f64, to: f64| {
            let mut best = (from, f64::MIN);
            let mut ph = from;
            while ph < to {
                let sc = score(ph.max(0.0));
                if sc > best.1 {
                    best = (ph, sc);
                }
                ph += 0.5;
            }
            best
        };
        let best = top(0.0, p);
        let mut beat = now - best.0;
        if self.beat_at > 0.0 {
            // Position attendue du dernier temps, et meilleur calage tout près d'elle.
            let ph = (now - self.beat_at).rem_euclid(p);
            let near = top(ph - 0.12 * p, ph + 0.12 * p);
            self.away = if near.1 >= 0.75 * best.1 { 0 } else { self.away + 1 };
            if self.away < 4 {
                let err = if self.away == 0 { ph - near.0 } else { 0.0 };
                beat = now - ph + 0.25 * err;
            }
        }
        if self.away >= 4 {
            self.away = 0;
        }
        self.beat_at = beat;
        // Prochain temps à annoncer, sans recompter celui qui vient de l'être.
        let mut next = beat;
        while next <= now {
            next += p;
        }
        if self.next_beat != f64::MAX && next - (self.next_beat - p) < 0.5 * p {
            next += p;
        }
        self.next_beat = next;
    }

    pub fn snapshot(&self) -> Snapshot {
        let phase = if self.period > 0.0 { ((self.frame as f64 - self.beat_at) / self.period).rem_euclid(1.0) } else { 0.0 };
        Snapshot {
            levels: self.smooth.map(|v| ((v * 100.0).round() / 100.0) as f32),
            // Tempo affiché seulement s'il est encore fiable (sinon la dernière valeur resterait).
            bpm: self.bpm.filter(|_| self.confidence >= FOLLOW_MIN as f64).map(|b| b as f32),
            confidence: ((self.confidence * 100.0).round() / 100.0) as f32,
            phase,
            kicks: self.kicks,
            beats: self.beats,
        }
    }
}

// ——— Capture ———

/// État partagé entre le thread de capture et le moteur.
#[derive(Default)]
struct Shared {
    analyzer: Option<Analyzer>,
    device: Option<String>,
    error: Option<String>,
    /// Derniers échantillons reçus.
    fed_at: Option<Instant>,
    /// Flux interrompu (périphérique débranché…) : à rouvrir.
    broken: bool,
    /// Numéro de l'écoute `parec` en cours : la fin d'une ancienne ne doit pas couper la nouvelle.
    listen: u64,
}

impl Shared {
    fn feed(&mut self, mono: &[f32]) {
        self.fed_at = Some(Instant::now());
        if let Some(a) = self.analyzer.as_mut() {
            a.push(mono);
        }
    }

    /// Une sortie que rien n'utilise n'envoie plus d'échantillons : on les remplace par du silence,
    /// sinon les niveaux resteraient figés sur les derniers reçus.
    fn fill_silence(&mut self) {
        let (Some(a), Some(at)) = (&self.analyzer, self.fed_at) else { return };
        let gap = at.elapsed();
        if gap >= Duration::from_millis(150) {
            let n = (gap.as_secs_f64().min(1.0) * a.sr as f64) as usize;
            self.feed(&vec![0.0; n]);
        }
    }
}

/// Flux ouvert : carte son (cpal) ou programme `parec` (Linux, sortie du PC), fermé à l'abandon.
enum Capture {
    Card(#[allow(dead_code)] rodio::cpal::Stream),
    Monitor(Child),
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Capture::Monitor(c) = self {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Entrée audio analysée en continu (thread dédié ; le flux cpal n'est pas `Send`).
pub struct Sound {
    shared: Arc<Mutex<Shared>>,
    tx: mpsc::Sender<Option<SoundConfig>>,
}

/// État de la capture pour l'interface.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Status {
    /// Entrée ouverte (nom), ou None.
    pub device: Option<String>,
    pub error: Option<String>,
    #[serde(flatten)]
    pub snap: Snapshot,
}

impl Sound {
    pub fn new() -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (tx, rx) = mpsc::channel::<Option<SoundConfig>>();
        let sh = shared.clone();
        let _ = std::thread::Builder::new().name("audio-in".into()).spawn(move || capture_loop(rx, sh));
        Self { shared, tx }
    }

    /// Applique les réglages (ouvre, change ou ferme l'entrée).
    pub fn configure(&self, cfg: &SoundConfig) {
        let _ = self.tx.send(cfg.enabled.then(|| cfg.clone()));
        if let Some(a) = self.shared.lock().unwrap().analyzer.as_mut() {
            a.gain = cfg.gain;
        }
    }

    pub fn status(&self) -> Status {
        let s = self.shared.lock().unwrap();
        Status { device: s.device.clone(), error: s.error.clone(), snap: s.analyzer.as_ref().map(|a| a.snapshot()).unwrap_or_default() }
    }

    /// Entrées audio du système, et sorties que l'on peut écouter. Appelé seulement à la demande (panneau « Son en direct »
    /// ouvert, réglage modifié), jamais à chaque connexion d'interface, et une liste à la fois :
    /// sous Windows sans carte son, des listes simultanées faisaient planter le processus.
    pub fn devices() -> (Vec<String>, Vec<String>) {
        static SCAN: Mutex<()> = Mutex::new(());
        let _one = SCAN.lock().unwrap_or_else(|e| e.into_inner());
        let host = rodio::cpal::default_host();
        let inputs = host.input_devices().map(|ds| ds.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
        let outputs = if cfg!(windows) {
            host.output_devices().map(|ds| ds.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
        } else if cfg!(target_os = "linux") {
            let list = Command::new("pactl").args(["list", "short", "sources"]).stderr(Stdio::null()).output();
            list.map(|o| monitors(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
        } else {
            vec![]
        };
        (inputs, outputs)
    }
}

/// Sorties écoutables d'après `pactl list short sources` (n°, nom, module… séparés par des
/// tabulations) : les sources « <sortie>.monitor ».
fn monitors(list: &str) -> Vec<String> {
    list.lines().filter_map(|l| l.split('\t').nth(1)?.strip_suffix(".monitor").map(String::from)).collect()
}

/// Sortie par défaut du système (nom), pour suivre un changement (casque branché…).
/// Sous Linux, le serveur de son s'en charge.
fn default_output() -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    rodio::cpal::default_host().default_output_device()?.name().ok()
}

fn capture_loop(rx: mpsc::Receiver<Option<SoundConfig>>, shared: Arc<Mutex<Shared>>) {
    const CHECK: Duration = Duration::from_secs(3);
    let source = |c: &Option<SoundConfig>| c.as_ref().map(|c| (c.output, c.device.clone()));
    let mut stream: Option<Capture> = None;
    let mut current: Option<SoundConfig> = None;
    let mut checked = Instant::now();
    loop {
        // Attend un changement de réglage ; réessaie l'ouverture toutes les 3 s en cas d'échec.
        let listening = stream.is_some() && current.as_ref().is_some_and(|c| c.output);
        match rx.recv_timeout(if listening { Duration::from_millis(100) } else { CHECK }) {
            Ok(cfg) => {
                let same = source(&cfg) == source(&current);
                current = cfg;
                if same && stream.is_some() {
                    continue;
                }
                stream = None;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if listening {
                    shared.lock().unwrap().fill_silence();
                    if checked.elapsed() < CHECK {
                        continue;
                    }
                }
                checked = Instant::now();
                // Flux coupé, ou autre sortie par défaut : rouvrir.
                let moved = listening
                    && current.as_ref().is_some_and(|c| c.device.is_none())
                    && default_output().is_some_and(|n| shared.lock().unwrap().device.as_ref() != Some(&n));
                if moved || shared.lock().unwrap().broken {
                    stream = None;
                }
                if stream.is_some() || current.is_none() {
                    continue;
                }
            }
        }
        checked = Instant::now();
        shared.lock().unwrap().broken = false;
        let Some(cfg) = current.clone() else {
            let mut s = shared.lock().unwrap();
            s.device = None;
            s.error = None;
            s.analyzer = None;
            continue;
        };
        let opened = if cfg.output && cfg!(target_os = "linux") { open_monitor(&cfg, shared.clone()) } else { open(&cfg, shared.clone()) };
        let mut s = shared.lock().unwrap();
        match opened {
            Ok((st, name)) => {
                tracing::info!("son en direct : {} « {name} »", if cfg.output { "sortie" } else { "entrée" });
                s.device = Some(name);
                s.error = None;
                s.fed_at = Some(Instant::now());
                stream = Some(st);
            }
            Err(e) => {
                if s.error.as_deref() != Some(e.as_str()) {
                    tracing::warn!("son en direct : {e}");
                }
                s.device = None;
                s.analyzer = None; // niveaux remis à zéro
                s.error = Some(e);
            }
        }
    }
}

/// Linux : écoute une sortie par l'entrée « moniteur » du serveur de son, lue par `parec`
/// (paquet pulseaudio-utils, valable aussi avec PipeWire).
fn open_monitor(cfg: &SoundConfig, shared: Arc<Mutex<Shared>>) -> Result<(Capture, String), String> {
    const RATE: u32 = 44100;
    let source = cfg.device.as_ref().map_or("@DEFAULT_MONITOR@".to_string(), |d| format!("{d}.monitor"));
    let mut child = Command::new("parec")
        .args(["-d", &source, "--format=float32le", "--channels=1", "--latency-msec=20"])
        .arg(format!("--rate={RATE}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "programme « parec » absent : installer le paquet pulseaudio-utils pour écouter une sortie du PC".to_string())?;
    let mut out = child.stdout.take().ok_or("lecture de parec impossible")?;
    // Une source inconnue arrête parec aussitôt.
    std::thread::sleep(Duration::from_millis(300));
    if matches!(child.try_wait(), Ok(Some(_))) {
        return Err(format!("sortie audio « {} » introuvable", cfg.device.as_deref().unwrap_or("par défaut")));
    }
    let mut a = Analyzer::new(RATE);
    a.gain = cfg.gain;
    let id = {
        let mut s = shared.lock().unwrap();
        s.analyzer = Some(a);
        s.listen += 1;
        s.listen
    };
    let read = move || {
        let mut buf = [0u8; 2048]; // 512 échantillons, 12 ms
        while out.read_exact(&mut buf).is_ok() {
            let mono: Vec<f32> = buf.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            shared.lock().unwrap().feed(&mono);
        }
        let mut s = shared.lock().unwrap();
        if s.listen == id {
            s.broken = true;
        }
    };
    std::thread::Builder::new().name("audio-monitor".into()).spawn(read).map_err(|e| e.to_string())?;
    Ok((Capture::Monitor(child), cfg.device.clone().unwrap_or_else(|| "sortie par défaut".into())))
}

/// Ouvre l'entrée (ou, sous Windows, la sortie à écouter) et branche l'analyse sur son flux.
fn open(cfg: &SoundConfig, shared: Arc<Mutex<Shared>>) -> Result<(Capture, String), String> {
    if cfg.output && !cfg!(windows) {
        return Err("ce système ne permet pas d'écouter une sortie : installer un périphérique audio virtuel (BlackHole sur Mac) et le choisir comme entrée".into());
    }
    let host = rodio::cpal::default_host();
    let side = if cfg.output { "sortie" } else { "entrée" };
    let dev = match (&cfg.device, cfg.output) {
        (Some(name), output) => {
            let list = if output { host.output_devices() } else { host.input_devices() };
            let found = list.map_err(|e| e.to_string())?.find(|d| d.name().is_ok_and(|n| &n == name));
            found.ok_or_else(|| format!("{side} audio « {name} » introuvable"))?
        }
        (None, true) => host.default_output_device().ok_or("aucune sortie audio sur ce PC")?,
        (None, false) => host.default_input_device().ok_or("aucune entrée audio (micro, entrée ligne) sur ce PC")?,
    };
    let name = dev.name().unwrap_or_else(|_| format!("{side} audio"));
    let conf = if cfg.output { dev.default_output_config() } else { dev.default_input_config() };
    let conf = conf.map_err(|e| format!("« {name} » : {e}"))?;
    let channels = conf.channels() as usize;
    let sr = conf.sample_rate().0;
    {
        let mut s = shared.lock().unwrap();
        let mut a = Analyzer::new(sr);
        a.gain = cfg.gain;
        s.analyzer = Some(a);
    }
    let err_shared = shared.clone();
    let on_err = move |e: rodio::cpal::StreamError| {
        let mut s = err_shared.lock().unwrap();
        s.error = Some(format!("flux audio : {e}"));
        s.broken = true;
    };
    // Mélange des canaux en mono, puis analyse (verrou bref, dans le fil audio).
    fn feed<T: Copy>(data: &[T], ch: usize, to_f: impl Fn(T) -> f32, shared: &Arc<Mutex<Shared>>) {
        let mono: Vec<f32> = data.chunks(ch.max(1)).map(|f| f.iter().map(|x| to_f(*x)).sum::<f32>() / ch.max(1) as f32).collect();
        shared.lock().unwrap().feed(&mono);
    }
    use rodio::cpal::SampleFormat;
    let sc = conf.config();
    let stream = match conf.sample_format() {
        SampleFormat::F32 => {
            let sh = shared.clone();
            dev.build_input_stream(&sc, move |d: &[f32], _: &_| feed(d, channels, |x| x, &sh), on_err, None)
        }
        SampleFormat::I16 => {
            let sh = shared.clone();
            dev.build_input_stream(&sc, move |d: &[i16], _: &_| feed(d, channels, |x| x as f32 / 32768.0, &sh), on_err, None)
        }
        SampleFormat::U16 => {
            let sh = shared.clone();
            dev.build_input_stream(&sc, move |d: &[u16], _: &_| feed(d, channels, |x| (x as f32 - 32768.0) / 32768.0, &sh), on_err, None)
        }
        f => return Err(format!("format audio non géré : {f:?}")),
    }
    .map_err(|e| format!("« {name} » : {e}"))?;
    stream.play().map_err(|e| format!("« {name} » : {e}"))?;
    Ok((Capture::Card(stream), name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Musique synthétique : kick (sinus grave amorti) sur chaque temps, charleston sur les
    /// contretemps, à `bpm`, premier temps à `first` s.
    fn track(bpm: f64, first: f64, secs: f64, sr: u32) -> Vec<f32> {
        let n = (secs * sr as f64) as usize;
        let beat = 60.0 / bpm;
        (0..n)
            .map(|i| {
                let t = i as f64 / sr as f64;
                let mut v = 0.0;
                if t >= first {
                    let tb = (t - first) % beat;
                    v += (2.0 * std::f64::consts::PI * 60.0 * tb).sin() * (-tb * 25.0).exp() * 0.8;
                    let th = (t - first + beat / 2.0) % beat;
                    v += ((i * 7919 % 1000) as f64 / 500.0 - 1.0) * (-th * 120.0).exp() * 0.15;
                }
                v as f32
            })
            .collect()
    }

    #[test]
    fn live_tempo_kick_and_phase() {
        let sr = 44100;
        let mut a = Analyzer::new(sr);
        let audio = track(128.0, 0.25, 12.0, sr);
        // Par blocs, comme un flux de carte son.
        for chunk in audio.chunks(441) {
            a.push(chunk);
        }
        let s = a.snapshot();
        let bpm = s.bpm.expect("tempo détecté");
        assert!((bpm - 128.0).abs() < 1.0, "tempo {bpm}");
        assert!(s.confidence > 0.4, "confiance {}", s.confidence);
        // Un kick par temps, à peu près (12 s à 128 BPM ≈ 25 temps).
        assert!((20..=27).contains(&s.kicks), "kicks {}", s.kicks);
        assert!(s.beats >= 10, "temps prédits {}", s.beats);
        // Phase : fin du signal à 12 s ; temps à 0,25 + k × 0,46875 → dernier temps à 11,9375 s,
        // soit (12 − 11,9375) / 0,46875 ≈ 0,13 de temps écoulé (à une trame près).
        let expect = ((12.0f64 - 0.25) / (60.0 / 128.0)).fract();
        let d = (s.phase - expect).abs();
        assert!(d.min(1.0 - d) < 0.12, "phase {} attendue {expect}", s.phase);
        // Graves forts, aigus présents.
        assert!(s.levels[1] > 0.2 && s.levels[0] > 0.1, "niveaux {:?}", s.levels);
    }

    /// Rejoue `audio` comme le moteur (30 trames/s) avec un compteur de temps qui suit la musique.
    /// Rend, une fois calé depuis 4 s : part du temps où la vitesse s'écarte de plus de 5 % du tempo
    /// (sur un quart de seconde), pire écart (%), et part du temps à moins de 0,15 temps de la
    /// grille `(bpm, premier temps)`.
    fn follow_stability(audio: &[f32], sr: u32, bpm: f64, offset: f64) -> (f64, f64, f64) {
        let mut a = Analyzer::new(sr);
        let (dt, mut beat, mut speed, mut locked) = (1.0 / 30.0, 0.0f64, 120.0f64, 0);
        let mut hist: VecDeque<(f64, f64)> = VecDeque::new();
        let (mut n, mut off, mut worst, mut near) = (0u32, 0u32, 0.0f64, 0u32);
        for (i, c) in audio.chunks(sr as usize / 30).enumerate() {
            a.push(c);
            beat += speed / 60.0 * dt;
            let mut adv = speed / 60.0 * dt;
            let snap = a.snapshot();
            if let Some(b) = snap.bpm {
                speed = b as f64;
                let err = (snap.phase - beat.rem_euclid(1.0) + 0.5).rem_euclid(1.0) - 0.5;
                let s = follow_shift(err, dt, speed);
                beat += s;
                adv += s;
                locked += 1;
            }
            hist.push_back((adv, speed / 60.0 * dt));
            if hist.len() > 8 {
                hist.pop_front();
            }
            if locked > 120 && (speed / bpm - 1.0).abs() < 0.03 {
                n += 1;
                let (x, y) = hist.iter().fold((0.0, 0.0), |(x, y), h| (x + h.0, y + h.1));
                let d = (x / y - 1.0).abs();
                off += (d > 0.05) as u32;
                worst = worst.max(d);
                let t = (i + 1) as f64 * dt;
                let e = ((t - offset) * bpm / 60.0 - beat + 0.5).rem_euclid(1.0) - 0.5;
                near += (e.abs() < 0.15) as u32;
            }
        }
        let pc = |x: u32| 100.0 * x as f64 / n.max(1) as f64;
        (pc(off), worst * 100.0, pc(near))
    }

    /// Un effet calé sur la musique garde une vitesse régulière, même avec un contretemps marqué par
    /// moments (charleston aussi fort que la grosse caisse).
    #[test]
    fn follow_keeps_steady_speed() {
        let sr = 44100;
        let mut audio = track(140.0, 0.25, 40.0, sr);
        let beat = 60.0 / 140.0;
        for k in (0..90).filter(|k| k / 8 % 2 == 1) {
            let s0 = ((0.25 + (k as f64 + 0.5) * beat) * sr as f64) as usize;
            for j in 0..2000.min(audio.len().saturating_sub(s0)) {
                let x = j as f64 / sr as f64;
                audio[s0 + j] += (0.8 * (2.0 * std::f64::consts::PI * 5000.0 * x).sin() * (-x * 80.0).exp()) as f32;
            }
        }
        let (off, worst, near) = follow_stability(&audio, sr, 140.0, 0.25);
        assert!(off == 0.0 && worst < 5.5, "vitesse instable {off}% du temps, pire écart {worst}%");
        assert!(near > 95.0, "sur le temps {near}%");
    }

    /// Aide au réglage : stabilité des effets calés sur de vraies musiques (tempo, premier temps connus).
    #[test]
    #[ignore]
    fn calage_vrais_morceaux() {
        let known = [("Tiger", 108.66, 0.697), ("Rock You", 81.547, 0.816), ("We Are Free", 130.0, 0.055), ("FRIENDS", 95.94, 1.168)];
        let Ok(dir) = std::fs::read_dir("data/audio") else { return };
        let files: Vec<_> = dir.flatten().map(|f| f.path()).collect();
        std::thread::scope(|sc| {
            for (name, bpm, offset) in known {
                let Some(path) = files.iter().find(|p| p.to_string_lossy().contains(name)) else { continue };
                sc.spawn(move || {
                    let (s, sr) = crate::ai::audio::decode(path).unwrap();
                    let (off, worst, near) = follow_stability(&s, sr, bpm, offset);
                    eprintln!("calage {name:12} : vitesse instable {off:.0}% du temps, pire écart {worst:.0}%, sur le temps {near:.0}%");
                });
            }
        });
    }

    /// Aide au réglage : suit le tempo des musiques connues de `data/audio`, comme en direct
    /// (`cargo test tempo_vrais_morceaux -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn tempo_vrais_morceaux() {
        let known = [("Tiger", 108.66), ("Rock You", 81.55), ("We Are Free", 130.0), ("FRIENDS", 95.94), ("Price Tag", 87.5)];
        let Ok(dir) = std::fs::read_dir("data/audio") else { return };
        let files: Vec<_> = dir.flatten().map(|f| f.path()).collect();
        std::thread::scope(|sc| {
            for (name, bpm) in known {
                let Some(path) = files.iter().find(|p| p.to_string_lossy().contains(name)) else { continue };
                sc.spawn(move || {
                    let (s, sr) = crate::ai::audio::decode(path).unwrap();
                    let mut a = Analyzer::new(sr);
                    let (mut n, mut given, mut good, mut octave, mut jumps, mut last, mut first) = (0, 0, 0, 0, 0, 0.0f64, None);
                    let mut seen = std::collections::BTreeMap::<i32, u32>::new();
                    for c in s.chunks(sr as usize / 2) {
                        a.push(c);
                        n += 1;
                        let snap = a.snapshot();
                        let Some(b) = snap.bpm.filter(|_| snap.confidence >= FOLLOW_MIN).map(|b| b as f64) else { continue };
                        given += 1;
                        *seen.entry(b.round() as i32).or_default() += 1;
                        let near = |t: f64| (b / t - 1.0).abs() < 0.03;
                        if near(bpm) {
                            good += 1;
                            first.get_or_insert(n as f64 / 2.0);
                        } else if near(bpm * 2.0) || near(bpm / 2.0) {
                            octave += 1;
                        }
                        jumps += (last > 0.0 && (b / last - 1.0).abs() > 0.04) as u32;
                        last = b;
                    }
                    let mut top: Vec<_> = seen.into_iter().collect();
                    top.sort_by_key(|x| std::cmp::Reverse(x.1));
                    top.truncate(5);
                    let pc = |x: i32| 100 * x / n;
                    eprintln!("{name:12} {bpm:6} : donné {}% juste {}% octave {}% sauts {jumps} 1er juste {first:?} s  {top:?}", pc(given), pc(good), pc(octave));
                });
            }
        });
    }

    /// Sortie du PC : liste des moniteurs, et silence quand plus rien ne joue.
    #[test]
    fn output_monitor() {
        let list = "0\talsa_output.pci-0000_00_1f.3.analog-stereo.monitor\tPipeWire\ts32le 2ch 48000Hz\tIDLE\n1\talsa_input.usb-micro\tPipeWire\ts16le\tIDLE\n";
        assert_eq!(monitors(list), ["alsa_output.pci-0000_00_1f.3.analog-stereo"]);
        let sr = 44100;
        let mut s = Shared { analyzer: Some(Analyzer::new(sr)), ..Default::default() };
        s.feed(&track(120.0, 0.0, 3.0, sr));
        let level = |s: &Shared| s.analyzer.as_ref().unwrap().snapshot().levels[0];
        s.fill_silence(); // échantillons tout frais : rien à combler
        assert!(level(&s) > 0.0);
        for _ in 0..3 {
            s.fed_at = Instant::now().checked_sub(Duration::from_secs(1));
            s.fill_silence();
        }
        assert_eq!(level(&s), 0.0);
    }

    #[test]
    fn silence_and_slow_tempo() {
        let sr = 48000;
        let mut a = Analyzer::new(sr);
        a.push(&vec![0.0; sr as usize * 5]);
        let s = a.snapshot();
        assert_eq!((s.bpm, s.kicks, s.levels), (None, 0, [0.0; 4]));
        // Tempo lent (rock, ballade).
        let mut a = Analyzer::new(sr);
        for c in track(82.0, 0.5, 14.0, sr).chunks(480) {
            a.push(c);
        }
        let bpm = a.snapshot().bpm.expect("tempo lent détecté");
        assert!((bpm - 82.0).abs() < 1.0, "tempo {bpm}");
    }
}
