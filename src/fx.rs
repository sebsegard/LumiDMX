//! Effets live (Move, Beam, Couleur) synchronisés sur un tempo global.
//!
//! Chaque effet s'applique à une liste ordonnée de fixtures. Sa phase avance de
//! `1 / beats` cycle par temps ; la fixture n°i est décalée de `spread × i / n` cycle
//! (0 = toutes ensemble, 1 = réparties sur un cycle complet → effet de vague).
//!
//! Trois catégories, qui se cumulent (un Move + un Beam + un Color sur les mêmes fixtures) :
//! - Move : décalage pan/tilt autour de la position courante ([`move_xy`]) ;
//! - Beam : modulation de l'intensité ([`beam_w`]) ;
//! - Color : couleur RGB imposée ([`color_at`]).
//!
//! Dans une même catégorie, deux effets allumés ne partagent jamais une fixture (le dernier
//! allumé éteint l'autre). 4 emplacements par catégorie.
//!
//! Ce module ne fait que le calcul des formes et la gestion des effets ([`FxEngine`]) ;
//! l'application aux canaux DMX (pan/tilt, dimmer, RGB…) est faite par le moteur (`engine`),
//! qui appelle [`phase_at`] puis la fonction de forme pour chaque fixture.
//!
//! Les effets live vivent dans `FxEngine` (non sauvegardé) ; une scène peut en enregistrer une
//! copie figée ([`FxSpec`]) que le playback recharge quand il la joue.

use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

/// Nombre d'emplacements d'effets par catégorie.
pub const MAX_PER_CATEGORY: usize = 4;

/// Catégorie d'un effet : décide des canaux qu'il pilote.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FxCategory {
    /// Position (pan / tilt).
    Move,
    /// Intensité.
    Beam,
    /// Couleur.
    Color,
}

/// Forme d'un effet ; sa catégorie s'en déduit ([`FxShape::category`]).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FxShape {
    // Move : décalages pan/tilt autour de la position courante
    Circle,
    Eight,
    PanSweep,
    TiltSweep,
    Wave,
    Square,
    // Beam : intensité
    Pulse,
    Chase,
    Ramp,
    OnOff,
    RandomFlash,
    Strobe,
    /// « 1/2 » : appareils 1, 3, 5… allumés sur la première moitié du cycle, 2, 4, 6… sur la
    /// seconde (un temps chacun avec le cycle par défaut de 2 temps).
    Alternate,
    // Couleur
    Rainbow,
    TwoColors,
    Palette,
    PaletteFade,
    RandomColor,
    /// « 1/2 » en couleur : appareils 1, 3, 5… dans la 1re couleur et 2, 4, 6… dans la 2de, puis
    /// l'inverse sur la seconde moitié du cycle.
    AlternateColors,
}

impl FxShape {
    pub fn category(self) -> FxCategory {
        use FxShape::*;
        match self {
            Circle | Eight | PanSweep | TiltSweep | Wave | Square => FxCategory::Move,
            Pulse | Chase | Ramp | OnOff | RandomFlash | Strobe | Alternate => FxCategory::Beam,
            Rainbow | TwoColors | Palette | PaletteFade | RandomColor | AlternateColors => FxCategory::Color,
        }
    }

    /// Formes « 1/2 » : elles dépendent de la parité du rang de l'élément dans l'ordre de l'effet.
    pub fn by_halves(self) -> bool {
        matches!(self, FxShape::Alternate | FxShape::AlternateColors)
    }

    /// Formes qui demandent deux couleurs.
    fn needs_two_colors(self) -> bool {
        matches!(self, FxShape::TwoColors | FxShape::AlternateColors)
    }

    /// Réglages de départ d'une forme (cycle en temps, amplitude, décalage entre fixtures).
    pub(crate) fn defaults(self) -> FxParams {
        use FxShape::*;
        let (beats, size, spread) = match self {
            Circle | Eight | Wave | Square => (8.0, 0.25, 0.0),
            PanSweep | TiltSweep => (8.0, 0.3, 0.5),
            Pulse => (1.0, 1.0, 0.0),
            Chase => (1.0, 1.0, 1.0),
            Ramp => (1.0, 1.0, 0.0),
            OnOff => (1.0, 1.0, 0.5),
            RandomFlash => (0.5, 1.0, 0.0),
            Strobe => (0.25, 1.0, 0.0),
            Alternate => (2.0, 1.0, 0.0),
            Rainbow => (16.0, 1.0, 1.0),
            TwoColors => (2.0, 1.0, 0.5),
            Palette => (4.0, 1.0, 0.0),
            PaletteFade => (8.0, 1.0, 0.0),
            RandomColor => (2.0, 1.0, 0.0),
            AlternateColors => (2.0, 1.0, 0.0),
        };
        FxParams { beats, size, spread, reverse: false, level: 1.0, colors: default_colors(self), fine: true, order: FxOrder::List }
    }
}

/// Ordre de décalage entre fixtures : celui de la liste, ou le « numéro FX » donné à chaque
/// fixture dans le patch (même numéro = en phase), quels que soient les groupes sélectionnés.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FxOrder {
    /// Ordre de la liste des fixtures de l'effet (ordre de sélection). Les alias acceptent
    /// d'anciens ordres géométriques, désormais ramenés à celui-ci.
    #[default]
    #[serde(alias = "leftRight", alias = "backFront", alias = "bottomTop", alias = "centerOut")]
    List,
    /// Numéro FX du patch.
    Number,
    /// Par groupe : les fixtures d'un même groupe restent en phase (même motif sur chacune),
    /// l'effet passe d'un groupe à l'autre dans l'ordre de sélection.
    Group,
}

/// Couleurs de départ : rouge / bleu pour les formes à deux couleurs, une palette arc-en-ciel sinon.
fn default_colors(shape: FxShape) -> Vec<[u8; 3]> {
    match shape {
        s if s.needs_two_colors() => vec![[255, 0, 0], [0, 0, 255]],
        _ => vec![[255, 0, 0], [255, 220, 0], [0, 255, 0], [0, 255, 255], [0, 0, 255], [255, 0, 255]],
    }
}

/// Réglages d'un effet (communs à toutes les formes ; certains ne servent qu'à une catégorie).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxParams {
    /// Durée d'un cycle, en temps (0,25 à 32).
    pub beats: f32,
    /// Move : amplitude (1 = course complète) ; Beam : profondeur (1 = de 0 au niveau).
    pub size: f32,
    /// Décalage de phase entre fixtures (0 à 1).
    pub spread: f32,
    /// Sens de parcours inversé (phase qui recule).
    pub reverse: bool,
    /// Dosage global de l'effet (0 = sans effet).
    pub level: f32,
    /// Couleur : palette utilisée (16 au plus).
    pub colors: Vec<[u8; 3]>,
    /// Move : écrire aussi les canaux pan/tilt fins (16 bits). Décoché : pan/tilt seuls.
    #[serde(default = "yes")]
    pub fine: bool,
    #[serde(default)]
    pub order: FxOrder,
}

fn yes() -> bool {
    true
}

impl FxParams {
    /// Applique les réglages présents dans `p` (la forme est traitée par l'appelant), puis borne.
    pub fn apply_patch(&mut self, p: &FxPatch) {
        if let Some(v) = p.beats {
            self.beats = v;
        }
        if let Some(v) = p.size {
            self.size = v;
        }
        if let Some(v) = p.spread {
            self.spread = v;
        }
        if let Some(v) = p.reverse {
            self.reverse = v;
        }
        if let Some(v) = p.level {
            self.level = v;
        }
        if let Some(c) = &p.colors {
            self.colors = c.clone();
        }
        if let Some(v) = p.fine {
            self.fine = v;
        }
        if let Some(v) = p.order {
            self.order = v;
        }
        self.sanitize();
    }
}

impl FxParams {
    /// Ramène les réglages dans leurs bornes (valeurs venant de l'interface ou d'un fichier).
    pub(crate) fn sanitize(&mut self) {
        self.beats = self.beats.clamp(0.125, 64.0);
        self.size = self.size.clamp(0.0, 1.0);
        self.spread = self.spread.clamp(0.0, 1.0);
        self.level = self.level.clamp(0.0, 1.0);
        self.colors.truncate(16);
        if self.colors.is_empty() {
            self.colors.push([255, 255, 255]);
        }
    }
}

/// Effet live (état d'exécution, non sauvegardé dans le projet ; voir [`FxSpec`]).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Effect {
    pub id: u32,
    pub shape: FxShape,
    pub category: FxCategory,
    /// Emplacement dans la catégorie (0 à 3).
    pub slot: u8,
    /// Allumé : appliqué à la sortie. Éteint : garde ses réglages et reste synchronisé.
    pub on: bool,
    /// Fixtures, dans l'ordre d'application du décalage.
    pub fixtures: Vec<u32>,
    pub params: FxParams,
    /// Phase en cycles (partie entière = numéro du cycle, partie fractionnaire = position dedans).
    /// Avance de `1 / beats` par temps, même quand l'effet est éteint (il reste calé sur le tempo).
    #[serde(skip)]
    pub phase: f64,
}

/// Modification partielle d'un effet.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxPatch {
    pub shape: Option<FxShape>,
    pub beats: Option<f32>,
    pub size: Option<f32>,
    pub spread: Option<f32>,
    pub reverse: Option<bool>,
    pub level: Option<f32>,
    pub colors: Option<Vec<[u8; 3]>>,
    pub fine: Option<bool>,
    pub order: Option<FxOrder>,
    /// Effet de scène seulement (`SceneFxAdjust`) : allumé / éteint. Les effets live, eux, se
    /// basculent par `FxToggle`.
    pub on: Option<bool>,
}

/// Gestionnaire des effets live et du tempo global (un seul, possédé par le moteur).
pub struct FxEngine {
    /// Effets, triés par (catégorie, emplacement).
    pub effects: Vec<Effect>,
    /// Tempo global (20 à 300 BPM) ; une timeline avec tempo l'impose pendant sa lecture.
    pub bpm: f32,
    /// Compteur de temps (battements) depuis le démarrage.
    pub beat: f64,
    /// Instant du dernier `tick` (pour calculer le temps écoulé).
    last: Option<Instant>,
    /// Derniers appuis du tap tempo (8 au plus).
    taps: Vec<Instant>,
    next_id: u32,
}

impl Default for FxEngine {
    fn default() -> Self {
        Self { effects: vec![], bpm: 120.0, beat: 0.0, last: None, taps: vec![], next_id: 0 }
    }
}

impl FxEngine {
    /// Fait avancer le tempo et les phases (appelé à chaque image du moteur).
    /// Le pas est plafonné à 250 ms : après un blocage, les effets reprennent sans bond.
    pub fn tick(&mut self, now: Instant) {
        let dt = match self.last {
            Some(l) if now > l => now.duration_since(l).as_secs_f64().min(0.25),
            Some(_) => 0.0,
            None => 0.0,
        };
        self.last = Some(now);
        let db = dt * self.bpm as f64 / 60.0;
        self.beat += db;
        for e in &mut self.effects {
            e.phase += db / e.params.beats as f64;
        }
    }

    /// Crée un effet sur ces fixtures, ÉTEINT (on le règle avant de l'enclencher).
    /// - un effet de la même catégorie porte déjà exactement ces fixtures : sa forme change sur place
    ///   (il garde son état allumé / éteint) ;
    /// - sinon il occupe un emplacement libre (4 par catégorie).
    pub fn start(&mut self, shape: FxShape, fixtures: Vec<u32>) -> Result<u32, String> {
        if fixtures.is_empty() {
            return Err("sélectionnez d'abord des fixtures (ou un groupe)".into());
        }
        let cat = shape.category();
        let mut wanted = fixtures.clone();
        wanted.sort_unstable();
        let same = self.effects.iter_mut().find(|e| {
            let mut f = e.fixtures.clone();
            f.sort_unstable();
            e.category == cat && f == wanted
        });
        let id = match same {
            Some(e) => {
                if shape.needs_two_colors() && e.params.colors.len() < 2 {
                    e.params.colors = default_colors(shape);
                }
                e.shape = shape;
                e.id
            }
            None => {
                let used: Vec<u8> = self.effects.iter().filter(|e| e.category == cat).map(|e| e.slot).collect();
                let slot = (0..MAX_PER_CATEGORY as u8).find(|s| !used.contains(s)).ok_or_else(|| {
                    format!("{MAX_PER_CATEGORY} effets maximum par catégorie : supprimez-en un, ou gardez la même sélection pour changer de forme")
                })?;
                self.next_id += 1;
                // Synchronisé sur le temps courant : les effets démarrés ensemble restent calés.
                let phase = self.beat / shape.defaults().beats as f64;
                self.effects.push(Effect {
                    id: self.next_id,
                    shape,
                    category: cat,
                    slot,
                    on: false,
                    fixtures,
                    params: shape.defaults(),
                    phase,
                });
                self.effects.sort_by_key(|e| (e.category as u8, e.slot));
                self.next_id
            }
        };
        if self.effects.iter().any(|e| e.id == id && e.on) {
            self.exclusive(id);
        }
        Ok(id)
    }

    /// Éteint les autres effets allumés de la même catégorie qui partagent des fixtures avec `id`.
    fn exclusive(&mut self, id: u32) {
        let Some((cat, fixtures)) = self.effects.iter().find(|e| e.id == id).map(|e| (e.category, e.fixtures.clone())) else {
            return;
        };
        for e in self.effects.iter_mut() {
            if e.id != id && e.category == cat && e.on && e.fixtures.iter().any(|f| fixtures.contains(f)) {
                e.on = false;
            }
        }
    }

    /// Allume ou éteint un effet (None : bascule).
    pub fn set_on(&mut self, id: u32, on: Option<bool>) -> Result<(), String> {
        let e = self.effects.iter_mut().find(|e| e.id == id).ok_or("effet introuvable")?;
        e.on = on.unwrap_or(!e.on);
        if e.on {
            self.exclusive(id);
        }
        Ok(())
    }

    /// Éteint tous les effets (d'une catégorie, ou tous), sans les supprimer.
    pub fn all_off(&mut self, cat: Option<FxCategory>) {
        for e in self.effects.iter_mut().filter(|e| cat.is_none_or(|c| e.category == c)) {
            e.on = false;
        }
    }

    /// Applique une modification partielle (champs absents : inchangés). La forme ne peut pas
    /// changer de catégorie.
    pub fn update(&mut self, id: u32, p: FxPatch) -> Result<(), String> {
        let e = self.effects.iter_mut().find(|e| e.id == id).ok_or("effet introuvable")?;
        if let Some(s) = p.shape {
            if s.category() != e.category {
                return Err("forme d'une autre catégorie".into());
            }
            if s.needs_two_colors() && e.params.colors.len() < 2 && p.colors.is_none() {
                e.params.colors = default_colors(s);
            }
            e.shape = s;
        }
        if let Some(b) = p.beats {
            // Garde la position dans le cycle quand la vitesse change.
            let old = e.params.beats as f64;
            e.params.beats = b;
            e.params.sanitize();
            e.phase *= old / e.params.beats as f64;
        }
        e.params.apply_patch(&FxPatch { beats: None, shape: None, ..p });
        Ok(())
    }

    /// Supprime un effet (son emplacement se libère).
    pub fn stop(&mut self, id: u32) {
        self.effects.retain(|e| e.id != id);
    }

    /// Supprime tous les effets (d'une catégorie, ou tous).
    pub fn stop_all(&mut self, cat: Option<FxCategory>) {
        self.effects.retain(|e| cat.is_some_and(|c| e.category != c));
    }

    /// Retire des fixtures qui n'existent plus.
    pub fn retain_fixtures(&mut self, exists: impl Fn(u32) -> bool) {
        for e in &mut self.effects {
            e.fixtures.retain(|f| exists(*f));
        }
        self.effects.retain(|e| !e.fixtures.is_empty());
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.bpm = bpm.clamp(20.0, 300.0);
    }

    /// Tap tempo : moyenne des derniers intervalles ; recale aussi le temps sur le tap.
    pub fn tap(&mut self, now: Instant) {
        if self.taps.last().is_some_and(|l| now.duration_since(*l) > Duration::from_secs(2)) {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > 8 {
            self.taps.remove(0);
        }
        if self.taps.len() >= 2 {
            let span = now.duration_since(self.taps[0]).as_secs_f32();
            let avg = span / (self.taps.len() - 1) as f32;
            if avg > 0.0 {
                self.set_bpm((60.0 / avg * 10.0).round() / 10.0);
            }
        }
        // Recale le temps entier le plus proche sur l'appui : les effets tombent « sur le temps ».
        let shift = self.beat.round() - self.beat;
        self.beat += shift;
        for e in &mut self.effects {
            e.phase += shift / e.params.beats as f64;
        }
    }
}

/// Effet enregistré dans une scène (sans état d'exécution).
/// Quand un playback joue la scène, chaque spec est rechargée comme effet live ([`FxEngine::load_spec`])
/// et son intensité est dosée par le niveau du playback.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxSpec {
    pub shape: FxShape,
    pub fixtures: Vec<u32>,
    pub params: FxParams,
    /// Éteint : l'effet reste dans la scène mais ne joue pas (ON/OFF de la fenêtre FX).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub on: bool,
}

fn is_true(b: &bool) -> bool {
    *b
}

impl Effect {
    /// Copie figée de l'effet, pour l'enregistrer dans une scène.
    pub fn spec(&self) -> FxSpec {
        FxSpec { shape: self.shape, fixtures: self.fixtures.clone(), params: self.params.clone(), on: true }
    }
}

impl FxEngine {
    /// Recharge un effet enregistré dans les effets live (allumé : c'est le contenu d'une scène).
    pub fn load_spec(&mut self, spec: &FxSpec) -> Result<u32, String> {
        let id = self.start(spec.shape, spec.fixtures.clone())?;
        if let Some(e) = self.effects.iter_mut().find(|e| e.id == id) {
            e.params = spec.params.clone();
            e.params.sanitize();
            e.phase = self.beat / e.params.beats as f64;
        }
        self.set_on(id, Some(spec.on))?;
        Ok(id)
    }
}
/// Position dans le cycle pour un élément placé à `frac` (0..1) le long de l'ordre de l'effet.
/// Renvoie (position 0..1 dans le cycle, numéro du cycle). Le numéro de cycle sert de graine aux
/// formes aléatoires : le tirage change à chaque cycle mais reste stable pendant un cycle.
/// Formule : `phase × sens − spread × frac` ; plus l'élément est loin dans l'ordre, plus il est en retard.
pub fn phase_at(phase: f64, p: &FxParams, frac: f64) -> (f32, i64) {
    let dir = if p.reverse { -1.0 } else { 1.0 };
    let ph = phase * dir - p.spread as f64 * frac;
    let cycle = ph.floor();
    ((ph - cycle) as f32, cycle as i64)
}

/// Pseudo-aléatoire stable (0..1) pour une fixture et un cycle.
/// Sans état (mélange de bits type splitmix64) : le même couple donne toujours la même valeur,
/// ce qui rend les effets aléatoires et les chasers Random de timeline reproductibles.
pub(crate) fn hash(i: usize, cycle: i64) -> f32 {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (cycle as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Move : décalage (x = pan, y = tilt) dans -1..1, pour la position `p` (0..1) dans le cycle.
/// Le moteur le multiplie par `size` (et `level`) et l'ajoute à la position courante.
pub fn move_xy(shape: FxShape, p: f32) -> (f32, f32) {
    let a = TAU * p;
    match shape {
        FxShape::Circle => (a.cos(), a.sin()),
        FxShape::Eight => (a.sin(), (2.0 * a).sin()),
        FxShape::PanSweep => (a.sin(), 0.0),
        FxShape::TiltSweep => (0.0, a.sin()),
        FxShape::Wave => (a.sin(), 0.5 * (3.0 * a).sin()),
        FxShape::Square => {
            // Quatre côtés parcourus à vitesse constante : q = côté (0..3), f = position sur le côté.
            let q = p * 4.0;
            let f = q.fract() * 2.0 - 1.0;
            match q as u32 {
                0 => (f, -1.0),
                1 => (1.0, f),
                2 => (-f, 1.0),
                _ => (-1.0, -f),
            }
        }
        _ => (0.0, 0.0),
    }
}

/// Beam : intensité relative (0..1) de la fixture `i` à la position `p` du cycle `cycle`.
/// Le moteur en déduit l'intensité : `1 − size × (1 − w)` (size = profondeur), dosée par `level`.
pub fn beam_w(shape: FxShape, p: f32, i: usize, cycle: i64) -> f32 {
    match shape {
        // Respiration douce : 0 en début de cycle, 1 au milieu.
        FxShape::Pulse => 0.5 - 0.5 * (TAU * p).cos(),
        // Éclair puis décroissance rapide ; avec spread = 1, il « court » d'une fixture à l'autre.
        FxShape::Chase => (1.0 - p).powi(3),
        FxShape::Ramp => p,
        FxShape::OnOff => {
            if p < 0.5 { 1.0 } else { 0.0 }
        }
        FxShape::RandomFlash => {
            if hash(i, cycle) > 0.6 && p < 0.5 { 1.0 } else { 0.0 }
        }
        FxShape::Strobe => {
            if p < 0.2 { 1.0 } else { 0.0 }
        }
        // `i` = rang de l'élément dans l'ordre de l'effet (calculé par le moteur) : les rangs
        // pairs (appareils 1, 3…) sur la première moitié, les impairs (2, 4…) sur la seconde.
        FxShape::Alternate => {
            if (i % 2 == 0) == (p < 0.5) { 1.0 } else { 0.0 }
        }
        _ => 1.0,
    }
}

/// Teinte `h` (0..1, cyclique) en RGB à saturation et luminosité maximales.
pub(crate) fn hsv(h: f32) -> [u8; 3] {
    let h6 = (h.rem_euclid(1.0)) * 6.0;
    let x = 1.0 - (h6 % 2.0 - 1.0).abs();
    let (r, g, b) = match h6 as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
}

/// Couleur : RGB de la fixture `i` à la phase `p`.
pub fn color_at(shape: FxShape, p: f32, i: usize, cycle: i64, colors: &[[u8; 3]]) -> [u8; 3] {
    let n = colors.len().max(1);
    let c = |k: usize| colors.get(k % n).copied().unwrap_or([255, 255, 255]);
    match shape {
        FxShape::Rainbow => hsv(p),
        FxShape::TwoColors => {
            if p < 0.5 { c(0) } else { c(1) }
        }
        // `i` = rang de l'élément dans l'ordre de l'effet, comme pour `Alternate`.
        FxShape::AlternateColors => c(usize::from((i % 2 == 0) != (p < 0.5))),
        // Palette : le cycle est découpé en n tranches, une couleur franche par tranche.
        FxShape::Palette => c((p * n as f32) as usize),
        FxShape::PaletteFade => {
            // Même découpage, avec interpolation linéaire vers la couleur suivante (rebouclage).
            let x = p * n as f32;
            let k = x as usize;
            let t = x.fract();
            let (a, b) = (c(k), c(k + 1));
            [0, 1, 2].map(|j| (a[j] as f32 + (b[j] as f32 - a[j] as f32) * t).round() as u8)
        }
        FxShape::RandomColor => c((hash(i, cycle) * n as f32) as usize),
        _ => [255, 255, 255],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        let (x, y) = move_xy(FxShape::Circle, 0.25);
        assert!(x.abs() < 1e-5 && (y - 1.0).abs() < 1e-5);
        assert_eq!(move_xy(FxShape::Square, 0.0), (-1.0, -1.0));
        assert!((beam_w(FxShape::Pulse, 0.5, 0, 0) - 1.0).abs() < 1e-5);
        // « 1/2 » : rangs pairs sur la 1re moitié, impairs sur la 2de.
        let alt = |p, i| beam_w(FxShape::Alternate, p, i, 0);
        assert_eq!((alt(0.1, 0), alt(0.1, 1), alt(0.1, 2), alt(0.1, 3)), (1.0, 0.0, 1.0, 0.0));
        assert_eq!((alt(0.7, 0), alt(0.7, 1), alt(0.7, 2), alt(0.7, 3)), (0.0, 1.0, 0.0, 1.0));
        // « 1/2 » couleur : les deux couleurs en même temps, échangées à mi-cycle.
        let (r, b) = ([255, 0, 0], [0, 0, 255]);
        let alt = |p, i| color_at(FxShape::AlternateColors, p, i, 0, &[r, b]);
        assert_eq!((alt(0.1, 0), alt(0.1, 1), alt(0.1, 2)), (r, b, r));
        assert_eq!((alt(0.7, 0), alt(0.7, 1), alt(0.7, 2)), (b, r, b));
        assert_eq!(color_at(FxShape::Rainbow, 0.0, 0, 0, &[]), [255, 0, 0]);
        let fade = color_at(FxShape::PaletteFade, 0.25, 0, 0, &[[0, 0, 0], [255, 255, 255]]);
        assert_eq!(fade, [128, 128, 128]);
    }

    #[test]
    fn tempo() {
        let mut fx = FxEngine::default();
        let t = Instant::now();
        for k in 0..4 {
            fx.tap(t + Duration::from_millis(500 * k)); // 120 BPM
        }
        assert_eq!(fx.bpm, 120.0);
        fx.tick(t);
        fx.tick(t + Duration::from_millis(250)); // un demi-temps
        assert!((fx.beat.fract() - 0.5).abs() < 1e-6);

        let on = |fx: &FxEngine, id: u32| fx.effects.iter().find(|e| e.id == id).unwrap().on;
        // Un effet est créé éteint (réglable avant de l'enclencher).
        let a = fx.start(FxShape::Circle, vec![1, 2, 3]).unwrap();
        assert!(!on(&fx, a));
        fx.set_on(a, Some(true)).unwrap();
        let b = fx.start(FxShape::Eight, vec![2, 3]).unwrap();
        assert!(on(&fx, a) && !on(&fx, b));
        // Allumer un 2e effet Move sur des fixtures communes éteint le 1er, sans le supprimer.
        fx.set_on(b, Some(true)).unwrap();
        assert!(!on(&fx, a) && on(&fx, b));
        assert_eq!(fx.effects.iter().find(|e| e.id == a).unwrap().fixtures, vec![1, 2, 3]);
        // Rallumer le 1er éteint le 2e.
        fx.set_on(a, Some(true)).unwrap();
        assert!(on(&fx, a) && !on(&fx, b));
        // Même sélection : la forme change sur place (l'effet reste allumé).
        let a2 = fx.start(FxShape::Square, vec![3, 1, 2]).unwrap();
        assert_eq!(a2, a);
        assert!(on(&fx, a));
        assert_eq!(fx.effects.iter().find(|e| e.id == a).unwrap().shape, FxShape::Square);
        // Autre catégorie : cumul, sans effet sur les Move.
        let p = fx.start(FxShape::Pulse, vec![1]).unwrap();
        fx.set_on(p, Some(true)).unwrap();
        assert!(on(&fx, a) && on(&fx, p));
        // 4 effets maximum par catégorie, emplacements 0 à 3.
        fx.start(FxShape::PanSweep, vec![4]).unwrap();
        fx.start(FxShape::TiltSweep, vec![5]).unwrap();
        assert!(fx.start(FxShape::Wave, vec![6]).is_err());
        let slots: Vec<u8> = fx.effects.iter().filter(|e| e.category == FxCategory::Move).map(|e| e.slot).collect();
        assert_eq!(slots, vec![0, 1, 2, 3]);
        // Suppression : l'emplacement se libère et resservira.
        fx.stop(b);
        let w = fx.start(FxShape::Wave, vec![6]).unwrap();
        assert_eq!(fx.effects.iter().find(|e| e.id == w).unwrap().slot, 1);
        fx.all_off(Some(FxCategory::Move));
        assert!(fx.effects.iter().all(|e| e.on == (e.category == FxCategory::Beam)));
        fx.stop_all(Some(FxCategory::Move));
        assert_eq!(fx.effects.len(), 1);
    }
}
