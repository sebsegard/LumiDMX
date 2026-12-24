//! Analyse d'une musique pour caler un show : tempo, premier temps, énergie par mesure, sections
//! et accents. C'est ce dont une IA a besoin pour découper un morceau (elle ne sait pas écouter un
//! MP3 seule).
//!
//! Étapes :
//! 1. [`decode`] : décodage (symphonia via rodio) et mixage en mono ;
//! 2. [`Features::compute`] : enveloppes d'énergie (RMS par trame de ~23 ms) sur trois bandes,
//!    globale, graves (< 150 Hz : grosse caisse, basse) et aigus (> 3 kHz : caisse claire, mains,
//!    cymbales), puis courbe d'attaques (hausses d'énergie) ;
//! 3. [`analyze`] :
//!    - tempo par « peigne » : pour chaque tempo candidat, on cherche la phase dont les temps
//!      tombent sur le plus d'attaques ; grossier (0,25 BPM) puis fin (0,01 BPM) ;
//!    - premier temps de mesure : parmi les 4 phases possibles, celle où commencent les
//!      changements d'énergie (les sections démarrent sur un premier temps) et le premier coup
//!      franc du morceau ;
//!    - énergie par mesure, sections (ruptures d'énergie, au moins 4 mesures), accents (attaques
//!      qui ressortent nettement de leur voisinage : coups de riff, claps, impacts).
//!
//! Tout est déterministe et sans dépendance au matériel : la même musique donne la même analyse.

use serde::Serialize;
use std::path::Path;

/// Durée d'une trame d'analyse (secondes).
const FRAME: f64 = 0.02322;

/// Décode un fichier audio (mp3, wav, flac) en échantillons mono (−1..1) et fréquence.
pub fn decode(path: &Path) -> Result<(Vec<f32>, u32), String> {
    use rodio::Source;
    let f = std::fs::File::open(path).map_err(|e| format!("{} : {e}", path.display()))?;
    let dec = rodio::Decoder::new(std::io::BufReader::new(f)).map_err(|e| format!("décodage impossible : {e}"))?;
    let ch = dec.channels().max(1) as usize;
    let sr = dec.sample_rate();
    let mut mono = Vec::new();
    let (mut acc, mut n) = (0f32, 0usize);
    for s in dec {
        acc += s as f32 / 32768.0;
        n += 1;
        if n == ch {
            mono.push(acc / ch as f32);
            acc = 0.0;
            n = 0;
        }
    }
    if mono.is_empty() {
        return Err("fichier audio vide".into());
    }
    Ok((mono, sr))
}

/// Filtre biquad (formules RBJ), passe-bas ou passe-haut, Q = 0,707.
/// Aussi utilisé par l'analyse du son en direct (`crate::sound`).
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    pub(crate) fn new(sr: u32, freq: f64, high: bool) -> Self {
        let w = 2.0 * std::f64::consts::PI * freq / sr as f64;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let b = if high { [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0] } else { [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0] };
        Self { b: [b[0] / a0, b[1] / a0, b[2] / a0], a: [-2.0 * c / a0, (1.0 - alpha) / a0], x: [0.0; 2], y: [0.0; 2] }
    }
    pub(crate) fn run(&mut self, v: f64) -> f64 {
        let y = self.b[0] * v + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [v, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Enveloppes d'une musique (calculées une fois, réutilisées par chaque analyse).
pub struct Features {
    /// Trames par seconde.
    pub fr: f64,
    pub duration: f64,
    /// Énergie (RMS) globale, graves, aigus, normalisées (maximum = 1).
    pub full: Vec<f32>,
    pub low: Vec<f32>,
    pub high: Vec<f32>,
    /// Attaques : hausses d'énergie pondérées (graves + ½ global + ½ aigus).
    pub onset: Vec<f32>,
}

/// Normalisation robuste : divise par le 99ᵉ centile (et non le maximum), pour qu'un seul coup
/// exceptionnel n'écrase pas tout le reste du morceau. Les valeurs peuvent dépasser 1.
fn normalize(v: &mut [f32]) {
    let mut s: Vec<f32> = v.iter().cloned().filter(|x| *x > 0.0).collect();
    if s.is_empty() {
        return;
    }
    s.sort_by(|a, b| a.total_cmp(b));
    let m = s[((s.len() - 1) as f64 * 0.99) as usize];
    if m > 0.0 {
        v.iter_mut().for_each(|x| *x /= m);
    }
}

impl Features {
    pub fn compute(samples: &[f32], sr: u32) -> Self {
        let hop = ((sr as f64) * FRAME).round().max(1.0) as usize;
        let n = samples.len() / hop;
        let (mut lp, mut hp) = (Biquad::new(sr, 150.0, false), Biquad::new(sr, 3000.0, true));
        let (mut full, mut low, mut high) = (vec![0f32; n], vec![0f32; n], vec![0f32; n]);
        for i in 0..n {
            let (mut sf, mut sl, mut sh) = (0f64, 0f64, 0f64);
            for &s in &samples[i * hop..(i + 1) * hop] {
                let s = s as f64;
                let (l, h) = (lp.run(s), hp.run(s));
                sf += s * s;
                sl += l * l;
                sh += h * h;
            }
            full[i] = (sf / hop as f64).sqrt() as f32;
            low[i] = (sl / hop as f64).sqrt() as f32;
            high[i] = (sh / hop as f64).sqrt() as f32;
        }
        normalize(&mut full);
        normalize(&mut low);
        normalize(&mut high);
        let mut onset = vec![0f32; n];
        for i in 1..n {
            onset[i] = (low[i] - low[i - 1]).max(0.0) + 0.5 * (full[i] - full[i - 1]).max(0.0) + 0.5 * (high[i] - high[i - 1]).max(0.0);
        }
        normalize(&mut onset);
        Self { fr: sr as f64 / hop as f64, duration: samples.len() as f64 / sr as f64, full, low, high, onset }
    }
}

/// Énergie d'une mesure (0 à 9).
#[derive(Serialize, Clone, Debug)]
pub struct Bar {
    pub bar: u32,
    /// Début (secondes).
    pub t: f64,
    /// Énergie globale, graves, aigus (0 à 9, relatives au morceau).
    pub e: u8,
    pub lo: u8,
    pub hi: u8,
}

/// Section proposée (ruptures d'énergie).
#[derive(Serialize, Clone, Debug)]
pub struct Section {
    pub from_bar: u32,
    /// Mesure de fin, exclue (la section suivante commence là).
    pub to_bar: u32,
    pub start: f64,
    pub end: f64,
    /// Énergie moyenne (0 à 9).
    pub level: u8,
    /// Type deviné : silence, intro, calme, moyen, fort, fin. À confirmer à l'écoute.
    pub kind: &'static str,
}

/// Attaque qui ressort de son voisinage (coup de riff, clap, impact).
#[derive(Serialize, Clone, Debug)]
pub struct Accent {
    pub t: f64,
    /// Position musicale « mesure.temps » (temps 1 à 4, décimales pour les contretemps).
    pub pos: String,
    /// Force (0 à 9).
    pub strength: u8,
    /// Bande dominante : grave, aigu ou large.
    pub band: &'static str,
}

#[derive(Serialize, Clone, Debug)]
pub struct Candidate {
    pub bpm: f64,
    /// Score relatif (1 = meilleur).
    pub score: f64,
}

/// Résultat de l'analyse (sérialisé tel quel pour l'IA).
#[derive(Serialize, Clone, Debug)]
pub struct Analysis {
    pub duration: f64,
    /// Début et fin de la musique (hors silences).
    pub music_start: f64,
    pub music_end: f64,
    pub bpm: f64,
    /// Autres tempos plausibles (moitié, double…), pour confirmer à l'oreille.
    pub bpm_candidates: Vec<Candidate>,
    /// Part des attaques fortes qui tombent sur la grille (croches) : proche de 1 = tempo fixe
    /// (musique électronique, clic) ; plus bas = tempo humain qui varie, ou rythme libre.
    pub tempo_stability: f64,
    /// Date du premier temps de la première mesure (= réglage « 1er temps » de la timeline).
    pub first_beat: f64,
    /// Confiance dans le choix du premier temps (1 = aucun doute, proche de 0 = à vérifier).
    pub downbeat_confidence: f64,
    pub beat: f64,
    pub bar_duration: f64,
    pub bars: Vec<Bar>,
    pub sections: Vec<Section>,
    pub accents: Vec<Accent>,
    pub note: String,
}

/// Options d'analyse.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub bpm_min: f64,
    pub bpm_max: f64,
    /// Accents détaillés sur cette plage (secondes) : seuil plus bas, plus d'accents.
    pub detail: Option<(f64, f64)>,
}

impl Default for Options {
    fn default() -> Self {
        Self { bpm_min: 60.0, bpm_max: 200.0, detail: None }
    }
}

/// Score du peigne : (moyenne des attaques sur les temps, phase en trames).
fn comb(on: &[f32], fr: f64, bpm: f64, a: usize, b: usize) -> (f64, f64) {
    let p = fr * 60.0 / bpm;
    let mut best = (0.0, 0.0);
    let mut ph = 0.0;
    while ph < p {
        let (mut s, mut k) = (0.0f64, 0usize);
        let mut t = a as f64 + ph;
        while t < b as f64 {
            s += on[t.round() as usize] as f64;
            k += 1;
            t += p;
        }
        if k > 0 && s / k as f64 > best.0 {
            best = (s / k as f64, ph);
        }
        ph += 0.25;
    }
    best
}

fn level9(v: f64, max: f64) -> u8 {
    if max <= 0.0 {
        0
    } else {
        ((v / max) * 9.0).round().clamp(0.0, 9.0) as u8
    }
}

fn mean(v: &[f32]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().map(|&x| x as f64).sum::<f64>() / v.len() as f64
    }
}

/// Analyse complète.
pub fn analyze(f: &Features, opt: Options) -> Result<Analysis, String> {
    let n = f.full.len();
    let fr = f.fr;
    if n < (fr * 4.0) as usize {
        return Err("morceau trop court pour une analyse (moins de 4 secondes)".into());
    }
    // Musique utile : au-dessus de 5 % de l'énergie maximale.
    let start = f.full.iter().position(|&v| v > 0.05).unwrap_or(0);
    let end = f.full.iter().rposition(|&v| v > 0.05).unwrap_or(n - 1).max(start + 1);
    // Attaques lissées (maximum sur ±1 trame) : tolère l'arrondi des temps sur la grille.
    let on: Vec<f32> = (0..n).map(|i| f.onset[i.saturating_sub(1)..(i + 2).min(n)].iter().cloned().fold(0f32, f32::max)).collect();
    let (a, b) = (start + 2, end.saturating_sub(2).max(start + 3));

    // Tempo : balayage grossier, maxima locaux, pondération perceptive (autour de 120 BPM) pour
    // départager moitié / double, puis affinage sans pondération.
    let (lo, hi) = (opt.bpm_min.clamp(30.0, 300.0), opt.bpm_max.clamp(30.0, 300.0).max(opt.bpm_min + 1.0));
    let mut coarse = Vec::new();
    let mut bpm = lo;
    while bpm <= hi {
        coarse.push((bpm, comb(&on, fr, bpm, a, b).0));
        bpm += 0.25;
    }
    // Large (écart-type 1,4 octave) : départage la moitié et le double d'un tempo sans écraser les
    // tempos lents réels (81 BPM de « We Will Rock You » face à son multiple 3/2).
    let weight = |bpm: f64| (-0.5 * ((bpm / 120.0).log2() / 1.4).powi(2)).exp();
    let mut peaks: Vec<(f64, f64)> = (0..coarse.len())
        .filter(|&i| (i == 0 || coarse[i].1 >= coarse[i - 1].1) && (i + 1 == coarse.len() || coarse[i].1 >= coarse[i + 1].1))
        .map(|i| coarse[i])
        .collect();
    peaks.sort_by(|x, y| (y.1 * weight(y.0)).total_cmp(&(x.1 * weight(x.0))));
    let refine = |c: f64| {
        let mut best = (c, 0.0, 0.0);
        let mut bpm = (c - 0.3).max(lo);
        while bpm <= (c + 0.3).min(hi) {
            let (s, ph) = comb(&on, fr, bpm, a, b);
            if s > best.1 {
                best = (bpm, s, ph);
            }
            bpm += 0.01;
        }
        best
    };
    let Some(&(c0, _)) = peaks.first() else { return Err("tempo introuvable".into()) };
    let (bpm, _, phase) = refine(c0);
    let top = peaks.first().map(|p| p.1 * weight(p.0)).unwrap_or(1.0).max(1e-9);
    let mut candidates: Vec<Candidate> = Vec::new();
    for &(c, s) in &peaks {
        if candidates.len() >= 4 {
            break;
        }
        if candidates.iter().any(|k| (k.bpm - c).abs() < 3.0) || (c - bpm).abs() < 3.0 {
            continue;
        }
        candidates.push(Candidate { bpm: (c * 100.0).round() / 100.0, score: ((s * weight(c) / top) * 100.0).round() / 100.0 });
    }

    let p = fr * 60.0 / bpm; // trames par temps
    let beat = 60.0 / bpm;
    // Temps de la grille (en trames) depuis le début du fichier : la phase du peigne est comptée
    // depuis la trame `a` ; on recule d'un nombre entier de temps jusqu'au premier temps ≥ 0.
    let g = a as f64 + phase;
    let first = g - (g / p).floor() * p;
    let beats: Vec<f64> = (0..).map(|k| first + k as f64 * p).take_while(|&t| t < n as f64 - 1.0).collect();

    // Stabilité : part des attaques fortes (pics) sur la grille des croches (±60 ms).
    let tol = 0.06 * fr;
    let strong: Vec<usize> = (2..n - 2)
        .filter(|&i| f.onset[i] > 0.3 && f.onset[i] >= f.onset[i - 1] && f.onset[i] >= f.onset[i + 1])
        .collect();
    let on_grid = strong
        .iter()
        .filter(|&&i| {
            let x = (i as f64 - first) / (p / 2.0);
            (x - x.round()).abs() * (p / 2.0) <= tol
        })
        .count();
    let tempo_stability = if strong.is_empty() { 0.0 } else { (on_grid as f64 / strong.len() as f64 * 100.0).round() / 100.0 };

    // Premier temps de mesure : nouveauté d'énergie (moyenne des 8 temps suivants contre les 8
    // précédents) cumulée par phase modulo 4, plus un bonus pour le premier coup franc.
    let mut energy: Vec<f64> = beats
        .iter()
        .map(|&t| {
            let (i, j) = (t as usize, ((t + p) as usize).min(n));
            mean(&f.full[i..j.max(i + 1).min(n)])
        })
        .collect();
    // Écrêtage au 90ᵉ centile : un coup isolé très fort ne doit pas passer pour un changement de section.
    if !energy.is_empty() {
        let mut s = energy.clone();
        s.sort_by(|a, b| a.total_cmp(b));
        let cap = s[((s.len() - 1) as f64 * 0.9) as usize];
        energy.iter_mut().for_each(|e| *e = e.min(cap));
    }
    let mut score = [0f64; 4];
    for k in 8..energy.len().saturating_sub(8) {
        let before: f64 = energy[k - 8..k].iter().sum::<f64>() / 8.0;
        let after: f64 = energy[k..k + 8].iter().sum::<f64>() / 8.0;
        score[k % 4] += (after - before).abs();
    }
    let total: f64 = score.iter().sum::<f64>().max(1e-9);
    if let Some(i) = (start..n).find(|&i| f.onset[i] > 0.3) {
        let k = ((i as f64 - first) / p).round().max(0.0) as usize;
        score[k % 4] += 0.25 * total;
    }
    let mut order = [0usize, 1, 2, 3];
    order.sort_by(|&x, &y| score[y].total_cmp(&score[x]));
    let ph4 = order[0];
    let downbeat_confidence = (((score[ph4] - score[order[1]]) / score[ph4].max(1e-9)) * 100.0).round() / 100.0;
    let first_beat_fr = first + ph4 as f64 * p;
    let first_beat = first_beat_fr / fr;
    let bar_fr = 4.0 * p;

    // Énergie par mesure.
    let mut raw_bars = Vec::new();
    let mut k = 0u32;
    loop {
        let s = first_beat_fr + k as f64 * bar_fr;
        if s >= n as f64 - 1.0 {
            break;
        }
        let (i, j) = (s as usize, ((s + bar_fr) as usize).min(n).max(s as usize + 1));
        raw_bars.push((k + 1, s / fr, mean(&f.full[i..j]), mean(&f.low[i..j]), mean(&f.high[i..j])));
        k += 1;
    }
    let mx = |sel: fn(&(u32, f64, f64, f64, f64)) -> f64| raw_bars.iter().map(sel).fold(0.0, f64::max);
    let (mf, ml, mh) = (mx(|b| b.2), mx(|b| b.3), mx(|b| b.4));
    let bars: Vec<Bar> = raw_bars
        .iter()
        .map(|b| Bar { bar: b.0, t: (b.1 * 1000.0).round() / 1000.0, e: level9(b.2, mf), lo: level9(b.3, ml), hi: level9(b.4, mh) })
        .collect();

    let sections = sections(&raw_bars, mf, ml, mh, f.duration);
    let accents = accents(f, first_beat_fr, p, opt.detail);

    let r3 = |x: f64| (x * 1000.0).round() / 1000.0;
    Ok(Analysis {
        duration: r3(f.duration),
        music_start: r3(start as f64 / fr),
        music_end: r3(end as f64 / fr),
        bpm: (bpm * 100.0).round() / 100.0,
        bpm_candidates: candidates,
        tempo_stability,
        first_beat: r3(first_beat),
        downbeat_confidence,
        beat: r3(beat),
        bar_duration: r3(4.0 * beat),
        bars,
        sections,
        accents,
        note: "Mesures de 4 temps, numérotées comme la règle de la timeline (mesure 1 au « 1er temps »). \
               Énergies de 0 à 9, relatives au morceau. Les types de section sont devinés d'après \
               l'énergie : à confirmer avec la structure connue du morceau."
            .into(),
    })
}

/// Découpe en sections : ruptures d'énergie entre les 2 mesures avant et les 2 après, au moins
/// 4 mesures par section.
fn sections(bars: &[(u32, f64, f64, f64, f64)], mf: f64, ml: f64, mh: f64, duration: f64) -> Vec<Section> {
    let nb = bars.len();
    if nb == 0 {
        return vec![];
    }
    let feat: Vec<[f64; 3]> = bars.iter().map(|b| [b.2 / mf.max(1e-9), b.3 / ml.max(1e-9), b.4 / mh.max(1e-9)]).collect();
    let avg = |i: usize, j: usize| -> [f64; 3] {
        let k = (j - i).max(1) as f64;
        let mut m = [0.0; 3];
        for f in &feat[i..j] {
            for d in 0..3 {
                m[d] += f[d] / k;
            }
        }
        m
    };
    let mut nov: Vec<(usize, f64)> = (2..nb.saturating_sub(1))
        .map(|b| {
            let (x, y) = (avg(b - 2, b), avg(b, (b + 2).min(nb)));
            (b, ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)).sqrt())
        })
        .collect();
    let vals: Vec<f64> = nov.iter().map(|x| x.1).collect();
    let m = vals.iter().sum::<f64>() / vals.len().max(1) as f64;
    let sd = (vals.iter().map(|v| (v - m).powi(2)).sum::<f64>() / vals.len().max(1) as f64).sqrt();
    let th = (m + 0.5 * sd).max(0.08);
    nov.sort_by(|x, y| y.1.total_cmp(&x.1));
    let mut cuts: Vec<usize> = Vec::new();
    for (b, v) in nov {
        if v < th {
            break;
        }
        if b >= 4 && nb - b >= 4 && cuts.iter().all(|&c| c.abs_diff(b) >= 4) {
            cuts.push(b);
        }
    }
    cuts.sort();
    let mut bounds = vec![0];
    bounds.extend(cuts);
    bounds.push(nb);
    let levels: Vec<f64> = bounds.windows(2).map(|w| avg(w[0], w[1])[0]).collect();
    let mut sorted = levels.clone();
    sorted.sort_by(|x, y| x.total_cmp(y));
    let q = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    let (q35, q50, q75) = (q(0.35), q(0.5), q(0.75));
    let last = levels.len() - 1;
    bounds
        .windows(2)
        .enumerate()
        .map(|(i, w)| {
            let l = levels[i];
            let kind = if l < 0.12 {
                "silence"
            } else if i == 0 && l < q50 {
                "intro"
            } else if i == last && l < q50 {
                "fin"
            } else if l >= q75 {
                "fort"
            } else if l <= q35 {
                "calme"
            } else {
                "moyen"
            };
            let end = if w[1] < nb { bars[w[1]].1 } else { duration };
            Section {
                from_bar: bars[w[0]].0,
                to_bar: if w[1] < nb { bars[w[1]].0 } else { bars[nb - 1].0 + 1 },
                start: (bars[w[0]].1 * 1000.0).round() / 1000.0,
                end: (end * 1000.0).round() / 1000.0,
                level: level9(l, 1.0),
                kind,
            }
        })
        .collect()
}

/// Accents : pics d'attaque nettement au-dessus de la moyenne des 2 secondes autour.
fn accents(f: &Features, first_beat_fr: f64, p: f64, detail: Option<(f64, f64)>) -> Vec<Accent> {
    let n = f.onset.len();
    let w = (2.0 * f.fr) as usize;
    // Moyenne glissante par sommes cumulées.
    let mut cum = vec![0f64; n + 1];
    for i in 0..n {
        cum[i + 1] = cum[i] + f.onset[i] as f64;
    }
    let (ratio, min, cap) = if detail.is_some() { (2.0, 0.08, 400) } else { (3.0, 0.15, 150) };
    let mut out: Vec<(usize, f32)> = Vec::new();
    for i in 3..n.saturating_sub(3) {
        let v = f.onset[i];
        if v < min || (i - 3..=i + 3).any(|j| f.onset[j] > v) {
            continue;
        }
        if let Some((a, b)) = detail {
            let t = i as f64 / f.fr;
            if t < a || t > b {
                continue;
            }
        }
        let (a, b) = (i.saturating_sub(w), (i + w).min(n));
        let local = (cum[b] - cum[a]) / (b - a) as f64;
        if v as f64 >= ratio * local.max(1e-6) {
            out.push((i, v));
        }
    }
    if out.len() > cap {
        out.sort_by(|x, y| y.1.total_cmp(&x.1));
        out.truncate(cap);
        out.sort_by_key(|x| x.0);
    }
    out.into_iter()
        .map(|(i, v)| {
            let dl = (f.low[i] - f.low[i.saturating_sub(2)]).max(0.0);
            let dh = (f.high[i] - f.high[i.saturating_sub(2)]).max(0.0);
            let band = if dl > 2.0 * dh { "grave" } else if dh > 2.0 * dl { "aigu" } else { "large" };
            // Position musicale : mesure et temps (au quart de temps près).
            let beats = (i as f64 - first_beat_fr) / p;
            let pos = if beats < -0.125 {
                "avant 1.1".to_string()
            } else {
                let q = (beats * 4.0).round() / 4.0;
                let bar = (q / 4.0).floor() as i64 + 1;
                let b = q - (bar - 1) as f64 * 4.0 + 1.0;
                if (b - b.round()).abs() < 1e-9 { format!("{bar}.{}", b as i64) } else { format!("{bar}.{b}") }
            };
            Accent { t: ((i as f64 / f.fr) * 1000.0).round() / 1000.0, pos, strength: level9(v as f64, 1.0), band }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Morceau synthétique : grosse caisse à chaque temps (plus forte sur le premier temps des
    /// mesures), section plus forte à partir de la mesure 9, premier temps à 0,5 s.
    fn synth(bpm: f64, first: f64, bars: usize) -> (Vec<f32>, u32) {
        let sr = 22050u32;
        let beat = 60.0 / bpm;
        let len = ((first + bars as f64 * 4.0 * beat + 1.0) * sr as f64) as usize;
        let mut v = vec![0f32; len];
        for k in 0..bars * 4 {
            let t0 = first + k as f64 * beat;
            let loud = if k / 4 >= 8 { 1.0 } else { 0.45 };
            let amp = if k % 4 == 0 { 0.9 } else { 0.55 } * loud;
            let s0 = (t0 * sr as f64) as usize;
            for j in 0..(0.12 * sr as f64) as usize {
                let t = j as f64 / sr as f64;
                if s0 + j < len {
                    v[s0 + j] += (amp * (2.0 * std::f64::consts::PI * 60.0 * t).sin() * (-t * 30.0).exp()) as f32;
                }
            }
            // Charleston sur les contretemps (aigus).
            let s1 = ((t0 + beat / 2.0) * sr as f64) as usize;
            for j in 0..(0.03 * sr as f64) as usize {
                if s1 + j < len {
                    let noise = (((s1 + j) as u64).wrapping_mul(2654435761) % 1000) as f32 / 500.0 - 1.0;
                    v[s1 + j] += 0.15 * loud as f32 * noise * (-(j as f32) / (0.005 * sr as f32)).exp();
                }
            }
        }
        (v, sr)
    }

    #[test]
    fn tempo_downbeat_sections() {
        let (s, sr) = synth(120.0, 0.5, 16);
        let f = Features::compute(&s, sr);
        let a = analyze(&f, Options::default()).unwrap();
        assert!((a.bpm - 120.0).abs() < 0.3, "bpm {}", a.bpm);
        assert!((a.first_beat - 0.5).abs() < 0.05, "premier temps {}", a.first_beat);
        assert!(a.tempo_stability > 0.8, "stabilité {}", a.tempo_stability);
        // Rupture d'énergie à la mesure 9.
        assert!(a.sections.iter().any(|s| s.from_bar == 9), "{:?}", a.sections);
        let last = a.sections.iter().find(|s| s.from_bar == 9).unwrap();
        assert!(last.level > a.sections[0].level);
        assert_eq!(a.bars[0].bar, 1);
    }

    /// Aide au réglage : analyse les musiques de `data/audio` et affiche le résultat
    /// (`cargo test --release vrais_morceaux -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn vrais_morceaux() {
        let Ok(dir) = std::fs::read_dir("data/audio") else { return };
        for f in dir.flatten() {
            let (s, sr) = decode(&f.path()).unwrap();
            let feats = Features::compute(&s, sr);
            let a = analyze(&feats, Options::default()).unwrap();
            eprintln!(
                "{} : bpm {} {:?} stab {} 1er temps {} conf {} | sections {:?} | {} accents, 12 premiers {:?}",
                f.file_name().to_string_lossy(),
                a.bpm,
                a.bpm_candidates.iter().map(|c| c.bpm).collect::<Vec<_>>(),
                a.tempo_stability,
                a.first_beat,
                a.downbeat_confidence,
                a.sections.iter().map(|s| format!("{}-{} {} {}", s.from_bar, s.to_bar, s.kind, s.level)).collect::<Vec<_>>(),
                a.accents.len(),
                a.accents.iter().take(12).map(|x| format!("{}@{} {}", x.pos, x.t, x.band)).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn accent_positions() {
        // Une seule grosse frappe isolée au temps 3 de la mesure 5, sur un fond régulier faible.
        let (mut s, sr) = synth(100.0, 1.0, 12);
        let beat = 0.6;
        let t = 1.0 + (4.0 * 4.0 + 2.0) * beat;
        let s0 = (t * sr as f64) as usize;
        for j in 0..(0.1 * sr as f64) as usize {
            let x = j as f64 / sr as f64;
            s[s0 + j] += (3.0 * (2.0 * std::f64::consts::PI * 80.0 * x).sin() * (-x * 20.0).exp()) as f32;
        }
        let f = Features::compute(&s, sr);
        let a = analyze(&f, Options::default()).unwrap();
        assert!((a.bpm - 100.0).abs() < 0.3, "bpm {}", a.bpm);
        assert!((a.first_beat - 1.0).abs() < 0.05, "premier temps {}", a.first_beat);
        let hit = a.accents.iter().find(|x| (x.t - t).abs() < 0.05).expect("frappe isolée non détectée");
        assert_eq!(hit.strength, a.accents.iter().map(|x| x.strength).max().unwrap());
        assert_eq!(hit.pos, "5.3");
        assert_eq!(hit.band, "grave");
    }
}
