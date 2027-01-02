//! Show : tout le contenu d'un projet, c'est-à-dire ce qui est enregistré dans le fichier
//! (le moteur y ajoute un état d'exécution non sauvegardé : niveaux, effets live, programmer…).
//!
//! Contenu : patch des fixtures, groupes, scènes, chasers, playbacks (et disposition de la page
//! Live), dossiers, plateau 3D, boutons rapides, mappings MIDI, timelines, setlist et nombre
//! d'univers. Tous les éléments nommés partagent un même compteur d'identifiants (`next_id`).
//!
//! Deux représentations d'une fixture :
//! - [`Patched`] : ce que l'utilisateur a patché (définition, mode, univers, adresse) — sérialisé ;
//! - [`Resolved`] : la même fixture « résolue » avec la bibliothèque, en liste de canaux à adresse
//!   absolue, prête pour le calcul de la sortie DMX (recalculée par le moteur à chaque modif du patch).
//!
//! Adressage multi-univers : la sortie est un seul tableau de `CHANNELS` canaux (MAX_UNIVERSES × 512) ;
//! l'adresse absolue d'un canal vaut `univers × 512 + adresse − 1`. Une fixture ne chevauche
//! jamais deux univers et deux fixtures ne partagent jamais un canal (vérifié à chaque patch).

use crate::engine::{CHANNELS, MAX_UNIVERSES, UNIVERSE};
use crate::fixture::{Attr, Capability, FixtureDef, Library};
use crate::fx::FxSpec;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Valeurs par fixture et par position de canal (None = canal non touché).
/// Clé : id de la fixture ; index du vecteur : position du canal dans le mode (pas l'adresse DMX),
/// ce qui permet de repatcher une fixture à une autre adresse sans toucher aux scènes.
pub type Values = BTreeMap<u32, Vec<Option<u8>>>;

/// Scène : un « état » lumineux enregistré (valeurs de canaux, plus d'éventuels effets).
/// Elle ne joue rien seule : un playback, un chaser ou un clip de timeline la dose.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub id: u32,
    pub name: String,
    pub values: Values,
    /// Dossier (« », « A » ou « A/B »).
    #[serde(default)]
    pub folder: String,
    /// Effets enregistrés avec la scène (joués par le playback, dosés par son niveau).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<FxSpec>,
    /// Presets utilisés, par fixture : quand un preset change, ses valeurs sont réécrites dans
    /// `values` (la scène reste une liste de valeurs : rien à résoudre pendant la lecture).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refs: BTreeMap<u32, Vec<u32>>,
}

/// Famille de paramètres d'un preset.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "camelCase")]
pub enum PresetKind {
    Intensity,
    Color,
    Position,
    Beam,
}

impl PresetKind {
    /// Famille d'une fonction de canal (None : hors presets, ex. vitesse, macros).
    pub fn of(a: Attr) -> Option<Self> {
        use Attr::*;
        Some(match a {
            Dimmer => Self::Intensity,
            Red | Green | Blue | White | WarmWhite | ColdWhite | Amber | Uv | Lime | Indigo | Cyan | Magenta | Yellow | ColorWheel => Self::Color,
            Pan | Tilt => Self::Position,
            Gobo | GoboRotation | Prism | Zoom | Focus | Iris | Frost | Shutter => Self::Beam,
            _ => return None,
        })
    }
}

/// Preset (palette) : valeurs d'une famille de paramètres (couleur, position…) par fixture.
/// Appliqué à une fixture absente de ses valeurs, il reprend celles d'une fixture du même modèle
/// et du même mode : un « rouge » enregistré sur un PAR vaut pour tous les PAR identiques.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub id: u32,
    pub name: String,
    pub kind: PresetKind,
    pub values: Values,
}

/// Ordre de parcours des pas d'un chaser.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChaserMode {
    /// 1, 2, 3, 1, 2, 3…
    #[default]
    Loop,
    /// Aller-retour : 1, 2, 3, 2, 1, 2…
    PingPong,
    /// Pas au hasard (jamais deux fois le même de suite).
    Random,
    /// Une seule fois, puis reste sur le dernier pas.
    Once,
}

/// Chaser : suite de scènes jouées l'une après l'autre (période d'un pas = fondu + maintien).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chaser {
    pub id: u32,
    pub name: String,
    /// Identifiants de scènes, dans l'ordre.
    pub steps: Vec<u32>,
    /// Durée de maintien de chaque pas (après le fondu).
    pub hold_ms: u32,
    /// Fondu enchaîné entre deux pas.
    pub fade_ms: u32,
    #[serde(default)]
    pub mode: ChaserMode,
    #[serde(default)]
    pub folder: String,
    /// Calé sur le tempo : durée d'un pas en temps (None : durées en ms ci-dessus).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<f32>,
    /// Calé sur le tempo : part du pas occupée par le fondu enchaîné (0 = coupe franche, 1 = tout le pas).
    #[serde(default)]
    pub beat_fade: f32,
}

/// Cue d'une liste : une scène, avec son fondu d'entrée, un délai avant ce fondu, et
/// éventuellement un enchaînement automatique sur la cue suivante.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub scene: u32,
    /// Nom affiché (défaut : celui de la scène).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Fondu enchaîné depuis la cue précédente.
    #[serde(default)]
    pub fade_ms: u32,
    /// Attente avant le fondu (après le GO).
    #[serde(default)]
    pub delay_ms: u32,
    /// Enchaînement automatique : passe à la cue suivante ce temps après la fin du fondu
    /// (None : attend le GO).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_ms: Option<u32>,
}

/// Liste de cues (conduite) : jouée par un playback, chaque GO passe à la cue suivante.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CueList {
    pub id: u32,
    pub name: String,
    pub cues: Vec<Cue>,
    /// Suivi (tracking) : ce qu'une cue ne règle pas garde la valeur laissée par les cues
    /// précédentes. Sinon chaque cue remplace complètement la précédente.
    #[serde(default)]
    pub tracking: bool,
    /// Après la dernière cue, le GO repart de la première (sinon il reste sur la dernière).
    #[serde(default)]
    pub wrap: bool,
    #[serde(default)]
    pub folder: String,
}

/// Ce que joue un playback (JSON : `{"kind": "scene", "id": 12}`).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum Target {
    Scene(u32),
    Chaser(u32),
    CueList(u32),
}

/// Action du bouton principal d'un playback.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ButtonMode {
    /// GO : allume / éteint (avec les fondus).
    #[default]
    Toggle,
    /// Flash : 100 % tant qu'on appuie.
    Flash,
}

/// Emplacement de playback ; l'interface les range en pages de `rows × cols`.
/// Seule l'affectation est stockée ici ; l'état vivant (niveau, fondu, pas courant) est dans
/// `playback::Playbacks`, indexé par `slot`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playback {
    /// Numéro d'emplacement global (page × rows × cols + index), unique.
    pub slot: usize,
    pub target: Target,
    /// Fondus du bouton GO (le fader, lui, est direct).
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    #[serde(default)]
    pub button: ButtonMode,
}

/// Disposition de la page Live (enregistrée dans le projet).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LiveLayout {
    pub rows: u8,
    pub cols: u8,
    /// Faders affichés (sinon : grille de boutons).
    pub faders: bool,
}

impl Default for LiveLayout {
    fn default() -> Self {
        Self { rows: 1, cols: 8, faders: true }
    }
}

impl LiveLayout {
    /// Ramène la grille dans les bornes affichables (1..8 lignes, 2..16 colonnes).
    pub fn sanitized(self) -> Self {
        Self { rows: self.rows.clamp(1, 8), cols: self.cols.clamp(2, 16), faders: self.faders }
    }
}

/// Résumé d'une scène pour les listes de l'interface (sans les valeurs, plus léger).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneSummary {
    pub id: u32,
    pub name: String,
    pub fixtures: usize,
    pub channels: usize,
    pub folder: String,
    pub effects: usize,
}

/// Type d'élément rangeable dans un dossier.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Scene,
    Chaser,
    CueList,
}

/// Profondeur maximale des dossiers (dossier / sous-dossier).
pub const MAX_FOLDER_DEPTH: usize = 2;

/// Chemin de dossier valide : « » (racine), « A » ou « A/B ».
pub fn folder_path(path: &str) -> Result<String, String> {
    let parts: Vec<&str> = path.split('/').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.len() > MAX_FOLDER_DEPTH {
        return Err(format!("{MAX_FOLDER_DEPTH} niveaux de dossiers au maximum"));
    }
    if parts.iter().any(|p| p.chars().count() > 60) {
        return Err("nom de dossier trop long".into());
    }
    Ok(parts.join("/"))
}

/// Dossier parent (« A/B » → « A », « A » → « »).
fn parent(path: &str) -> String {
    path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default()
}

/// 8 pages de 8 × 16 au maximum.
pub const MAX_SLOTS: usize = 1024;
/// Pages de la vue Live (comme `PAGES` dans web/src/lib/shows.ts).
pub const LIVE_PAGES: usize = 8;
/// Fondus et maintiens bornés à 10 minutes.
const MAX_MS: u32 = 600_000;

/// Fixture telle que patchée par l'utilisateur (forme sérialisée dans le projet).
/// Les canaux ne sont pas stockés : ils se déduisent de la définition (`def` + `mode`) via
/// [`resolve`].
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Patched {
    pub id: u32,
    pub name: String,
    /// Clé de la définition dans la bibliothèque (« fabricant/modèle »).
    pub def: String,
    pub mode: String,
    /// Adresse DMX dans son univers, de 1 à 512.
    pub address: u16,
    /// Univers DMX (0 = le premier).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub universe: u8,
    /// Zone d'intervention pan / tilt (fractions 0..1 de la course) ; None = course complète.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan_range: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_range: Option<[f32; 2]>,
    /// Position dans les effets (ordre « numéro FX ») : fixtures de même numéro en phase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fx_pos: Option<f32>,
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

impl Patched {
    /// Adresse absolue (0..) du premier canal, tous univers confondus.
    pub fn start(&self) -> usize {
        self.universe as usize * UNIVERSE + self.address as usize - 1
    }
}

/// Normalise une zone pan / tilt : bornes ordonnées dans 0..1 ; une zone quasi nulle ou couvrant
/// toute la course équivaut à « pas de zone » (None).
fn sane_range(r: Option<[f32; 2]>) -> Option<[f32; 2]> {
    let [a, b] = r?;
    let (lo, hi) = (a.min(b).clamp(0.0, 1.0), a.max(b).clamp(0.0, 1.0));
    if hi - lo < 0.01 || (lo <= 0.0 && hi >= 1.0) {
        return None;
    }
    Some([lo, hi])
}

/// Groupe de fixtures (sélection rapide, cible des effets et des boutons rapides).
/// L'ordre de `fixtures` compte : c'est l'ordre de décalage des effets.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    pub id: u32,
    pub name: String,
    pub fixtures: Vec<u32>,
}

/// Contenu complet d'un projet (voir l'en-tête du module). Tous les champs ont une valeur par
/// défaut à la lecture : un ancien fichier sans les champs récents reste lisible.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Show {
    #[serde(default)]
    pub fixtures: Vec<Patched>,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub chasers: Vec<Chaser>,
    #[serde(default)]
    pub playbacks: Vec<Playback>,
    #[serde(default)]
    pub live: LiveLayout,
    /// Noms des pages Live, par numéro de page (vide : page sans nom).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live_pages: Vec<String>,
    /// Dossiers de scènes et chasers (gardés même vides).
    #[serde(default)]
    pub folders: Vec<String>,
    /// Dernier identifiant attribué (commun aux fixtures, groupes, scènes, chasers, timelines).
    #[serde(default)]
    pub next_id: u32,
    /// Plateau du visualiseur 3D.
    #[serde(default)]
    pub stage: crate::stage::Stage,
    /// Nombre d'univers DMX utilisés (1 à 8).
    #[serde(default)]
    pub universes: UniverseCount,
    /// Boutons rapides (Strobe, Magic, Blinder) : groupes concernés et comportement.
    #[serde(default)]
    pub quick: QuickConfig,
    /// Mappings MIDI et raccourcis clavier (ils visent les scènes, groupes et effets du projet).
    #[serde(default)]
    pub midi: crate::midimap::MidiConfig,
    /// Shows timecodés (un par morceau).
    #[serde(default)]
    pub timelines: Vec<crate::timeline::Timeline>,
    /// Enchaînement des timelines (setlist).
    #[serde(default)]
    pub setlist: crate::timeline::Setlist,
    /// Presets (palettes de couleur, position, faisceau, intensité). Les positions nommées
    /// (« public », « plafond »…) sont des presets de position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<Preset>,
    /// Listes de cues (conduites).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuelists: Vec<CueList>,
    /// Scène (ou chaser) jouée par le bouton Reset, une fois tout arrêté (None : noir).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_target: Option<Target>,
    /// Machines à fumée et à brouillard (voir `atmos`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub atmos: Vec<crate::atmos::Atmos>,
}

/// Bouton rapide du bandeau (à côté du Blackout).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum QuickKind {
    Strobe,
    Magic,
    Blinder,
}

/// Réglages d'un bouton rapide.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuickButton {
    /// Groupes concernés ; vide = toutes les fixtures.
    #[serde(default)]
    pub groups: Vec<u32>,
    /// Actif tant qu'on appuie (sinon : bascule marche / arrêt).
    #[serde(default)]
    pub hold: bool,
    /// Strobe : éclairs par seconde.
    #[serde(default = "default_rate")]
    pub rate: f32,
    /// Strobe : en blanc (sinon garde les couleurs en cours).
    #[serde(default = "default_true")]
    pub white: bool,
    /// Blinder : fondu de sortie au relâchement, en ms (0 = coupure nette).
    #[serde(default)]
    pub fade_out_ms: u32,
}

/// Nombre d'univers (1 par défaut, y compris pour un projet neuf).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct UniverseCount(pub u8);

impl Default for UniverseCount {
    fn default() -> Self {
        Self(1)
    }
}

fn default_rate() -> f32 {
    10.0
}
fn default_true() -> bool {
    true
}

impl QuickButton {
    fn new(hold: bool) -> Self {
        QuickButton { groups: vec![], hold, rate: default_rate(), white: true, fade_out_ms: 0 }
    }
}

/// Configuration des trois boutons rapides (Strobe et Blinder : maintenus par défaut ;
/// Magic : bascule).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuickConfig {
    #[serde(default = "strobe_default")]
    pub strobe: QuickButton,
    #[serde(default = "magic_default")]
    pub magic: QuickButton,
    #[serde(default = "blinder_default")]
    pub blinder: QuickButton,
}

fn strobe_default() -> QuickButton {
    QuickButton::new(true)
}
fn magic_default() -> QuickButton {
    QuickButton::new(false)
}
fn blinder_default() -> QuickButton {
    QuickButton::new(true)
}

impl Default for QuickConfig {
    fn default() -> Self {
        QuickConfig { strobe: strobe_default(), magic: magic_default(), blinder: blinder_default() }
    }
}

impl QuickConfig {
    pub fn get(&self, k: QuickKind) -> &QuickButton {
        match k {
            QuickKind::Strobe => &self.strobe,
            QuickKind::Magic => &self.magic,
            QuickKind::Blinder => &self.blinder,
        }
    }
    pub fn get_mut(&mut self, k: QuickKind) -> &mut QuickButton {
        match k {
            QuickKind::Strobe => &mut self.strobe,
            QuickKind::Magic => &mut self.magic,
            QuickKind::Blinder => &mut self.blinder,
        }
    }
}

/// Canal d'une fixture patchée, prêt pour le calcul de la sortie.
pub struct ResolvedChannel {
    /// Fonction du canal (dimmer, rouge, pan…), qui décide de son traitement (HTP/LTP, effets).
    pub attr: Attr,
    /// Octet de poids faible d'un couple 16 bits (pan fin, tilt fin…).
    pub fine: bool,
    /// Valeur au repos, quand rien ne pilote le canal.
    pub default: u8,
    /// Adresse absolue, tous univers confondus (univers × 512 + adresse − 1).
    pub addr: usize,
    /// Canal « master » : le master général et le blackout agissent dessus, et il se fusionne
    /// en HTP × niveau dans les playbacks (voir `playback`). C'est le dimmer s'il existe,
    /// sinon les canaux d'intensité/couleur (fixture RGB sans dimmer).
    pub master: bool,
}

/// Fixture résolue : la définition de bibliothèque appliquée au patch. Non sérialisée ;
/// le moteur garde un `Vec<Resolved>` parallèle à `Show::fixtures` (plus une table id → index).
pub struct Resolved {
    pub id: u32,
    /// None si la définition n'est plus dans la bibliothèque (fixture « manquante », sans canal).
    pub def: Option<Arc<FixtureDef>>,
    pub mode_idx: usize,
    /// Canaux dans l'ordre du mode (index = position, comme dans [`Values`]).
    pub channels: Vec<ResolvedChannel>,
    pub pan_range: Option<[f32; 2]>,
    pub tilt_range: Option<[f32; 2]>,
    /// Têtes (cellules) : positions des canaux de chaque tête dans la fixture.
    pub heads: Vec<Vec<usize>>,
    pub fx_pos: Option<f32>,
    /// Canaux réservés à la machine à fumée (positions) : hors de l'éclairage, voir `atmos`.
    pub claimed: Vec<usize>,
}

impl Resolved {
    /// Machine à fumée sans rien d'autre à piloter : n'a pas sa place parmi les projecteurs.
    pub fn is_atmos_only(&self) -> bool {
        !self.claimed.is_empty() && self.claimed.len() == self.channels.len()
    }

    /// Plages de valeurs nommées (gobos, roues de couleur…) du canal à la position `pos`.
    pub fn capabilities(&self, pos: usize) -> &[Capability] {
        match &self.def {
            Some(d) => d
                .modes
                .get(self.mode_idx)
                .and_then(|m| m.channels.get(pos))
                .map(|&ci| d.channels[ci].capabilities.as_slice())
                .unwrap_or(&[]),
            None => &[],
        }
    }
}

/// Description d'un canal pour l'interface.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelView {
    pub name: String,
    pub attr: Attr,
    pub fine: bool,
    pub caps: Vec<Capability>,
}

/// Fixture telle qu'envoyée à l'interface web : patch + informations de la définition
/// (canaux, modes, courses pan/tilt…), pour que le navigateur n'ait pas besoin de la bibliothèque.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureView {
    pub id: u32,
    pub name: String,
    pub def: String,
    pub manufacturer: String,
    pub model: String,
    /// Type QLC+ (« Moving Head », « Color Changer », « Dimmer »…).
    pub kind: String,
    pub mode: String,
    pub modes: Vec<String>,
    pub address: u16,
    pub universe: u8,
    /// Nombre de canaux occupés.
    pub footprint: usize,
    /// Définition introuvable (ou mode inconnu) : la fixture n'émet rien.
    pub missing: bool,
    pub channels: Vec<ChannelView>,
    /// Courses pan / tilt en degrés (pour la 3D et les effets).
    pub pan_max: Option<f32>,
    pub tilt_max: Option<f32>,
    pub pan_range: Option<[f32; 2]>,
    pub tilt_range: Option<[f32; 2]>,
    /// Têtes (cellules) : positions des canaux de chaque tête.
    pub heads: Vec<Vec<usize>>,
    pub fx_pos: Option<f32>,
    /// Canaux réservés à la machine à fumée (positions).
    pub claimed: Vec<usize>,
}

/// Résout une fixture patchée avec la bibliothèque : liste de ses canaux à adresse absolue,
/// rôle « master » de chacun et têtes (cellules). Définition ou mode introuvable : aucun canal.
pub fn resolve(p: &Patched, lib: &Library) -> Resolved {
    let def = lib.get(&p.def);
    let mut channels = Vec::new();
    let mut mode_idx = 0;
    if let Some(d) = &def {
        if let Some((mi, m)) = d.mode(&p.mode) {
            mode_idx = mi;
            let has_dimmer = m.channels.iter().any(|&c| d.channels[c].attr == Attr::Dimmer);
            // Lyre (pan et tilt) : au repos au centre de sa course, pas en butée.
            let has = |a: Attr| m.channels.iter().any(|&c| d.channels[c].attr == a && !d.channels[c].fine);
            let moving_head = has(Attr::Pan) && has(Attr::Tilt);
            for (pos, &ci) in m.channels.iter().enumerate() {
                let c = &d.channels[ci];
                // Une fixture ne déborde pas sur l'univers suivant.
                if p.address as usize + pos > UNIVERSE || p.universe as usize >= MAX_UNIVERSES {
                    break;
                }
                let addr = p.start() + pos;
                // Avec un dimmer général, le master n'agit que sur lui ; sinon sur les couleurs.
                let master = if has_dimmer { c.attr == Attr::Dimmer } else { c.attr.is_intensity() };
                // Une valeur par défaut choisie dans la définition (autre que 0) l'emporte.
                let centered = moving_head && matches!(c.attr, Attr::Pan | Attr::Tilt) && !c.fine && c.default == 0;
                let default = if centered { 128 } else { c.default };
                channels.push(ResolvedChannel { attr: c.attr, fine: c.fine, default, addr, master });
            }
        }
    }
    let n = channels.len();
    // Têtes : on ne garde que les positions effectivement résolues (canaux tronqués en fin d'univers).
    let heads = def
        .as_ref()
        .and_then(|d| d.modes.get(mode_idx))
        .map(|m| m.heads.iter().map(|h| h.iter().copied().filter(|&p| p < n).collect::<Vec<_>>()).filter(|h| !h.is_empty()).collect())
        .unwrap_or_default();
    Resolved { id: p.id, def, mode_idx, channels, pan_range: p.pan_range, tilt_range: p.tilt_range, heads, fx_pos: p.fx_pos, claimed: vec![] }
}

/// Construit la vue interface d'une fixture à partir de son patch et de sa résolution.
pub fn view(p: &Patched, r: &Resolved) -> FixtureView {
    let kind = r.def.as_ref().map(|d| d.kind.clone()).unwrap_or_default();
    let (manufacturer, model, modes, chans, pan_max, tilt_max) = match &r.def {
        Some(d) => {
            let chans = d
                .mode(&p.mode)
                .map(|(_, m)| {
                    m.channels
                        .iter()
                        .take(r.channels.len())
                        .map(|&ci| {
                            let c = &d.channels[ci];
                            ChannelView { name: c.name.clone(), attr: c.attr, fine: c.fine, caps: c.capabilities.clone() }
                        })
                        .collect()
                })
                .unwrap_or_default();
            (
                d.manufacturer.clone(),
                d.model.clone(),
                d.modes.iter().map(|m| m.name.clone()).collect(),
                chans,
                d.pan_max,
                d.tilt_max,
            )
        }
        None => ("?".into(), p.def.clone(), vec![], vec![], None, None),
    };
    FixtureView {
        id: p.id,
        name: p.name.clone(),
        def: p.def.clone(),
        manufacturer,
        model,
        kind,
        mode: p.mode.clone(),
        modes,
        address: p.address,
        universe: p.universe,
        footprint: r.channels.len(),
        missing: r.channels.is_empty(),
        channels: chans,
        pan_max,
        tilt_max,
        pan_range: p.pan_range,
        tilt_range: p.tilt_range,
        heads: r.heads.clone(),
        fx_pos: p.fx_pos,
        claimed: r.claimed.clone(),
    }
}

/// Nombre de canaux d'une fixture patchée (1 si la définition manque : elle réserve quand même
/// son adresse).
fn footprint(lib: &Library, p: &Patched) -> usize {
    lib.get(&p.def).and_then(|d| d.mode(&p.mode).map(|(_, m)| m.channels.len())).unwrap_or(1)
}

/// Vérifie qu'une fixture de `fp` canaux tient à l'adresse `addr` (1..512) de l'univers `uni`.
/// Elle ne doit ni déborder de l'univers ni chevaucher un canal déjà occupé (`occ` : carte
/// d'occupation absolue, voir `Show::occupancy`).
fn check_free(occ: &[Option<u32>], uni: u8, addr: u32, fp: usize, universes: u8) -> Result<(), String> {
    if uni >= universes {
        return Err(format!("univers {} absent (le projet en a {universes} : en ajouter dans le Patch)", uni + 1));
    }
    if addr < 1 || addr as usize + fp - 1 > UNIVERSE {
        return Err(format!("adresse {addr} hors univers ({fp} canaux à partir de {addr} dépassent 512)"));
    }
    let start = uni as usize * UNIVERSE + addr as usize - 1;
    if let Some(i) = (start..start + fp).find(|&i| occ[i].is_some()) {
        return Err(format!("conflit d'adresse : le canal {} de l'univers {} est déjà utilisé", i % UNIVERSE + 1, uni + 1));
    }
    Ok(())
}

/// Première adresse libre (1..512) de l'univers uni.
fn first_free(occ: &[Option<u32>], uni: u8, fp: usize) -> Option<u32> {
    let base = uni as usize * UNIVERSE;
    (0..=UNIVERSE.saturating_sub(fp))
        .find(|&s| occ[base + s..base + s + fp].iter().all(|o| o.is_none()))
        .map(|s| s as u32 + 1)
}

impl Show {
    /// À appeler après lecture d'un fichier : écarte les adresses invalides, recale le compteur d'id.
    /// Ajuste aussi le nombre d'univers (au moins ceux utilisés), les emplacements, la grille Live,
    /// les dossiers et le plateau 3D : un fichier édité à la main ou ancien ne peut pas casser le moteur.
    pub fn normalize(&mut self) {
        self.fixtures.retain(|f| (1..=UNIVERSE as u16).contains(&f.address) && (f.universe as usize) < MAX_UNIVERSES);
        self.fixtures.sort_by_key(|f| f.start());
        let used = self.fixtures.iter().map(|f| f.universe + 1).max().unwrap_or(1);
        self.universes.0 = self.universes.0.clamp(1, MAX_UNIVERSES as u8).max(used);
        let max_id = self
            .fixtures
            .iter()
            .map(|f| f.id)
            .chain(self.groups.iter().map(|g| g.id))
            .chain(self.scenes.iter().map(|s| s.id))
            .chain(self.chasers.iter().map(|c| c.id))
            .chain(self.timelines.iter().map(|t| t.id))
            .chain(self.presets.iter().map(|p| p.id))
            .chain(self.cuelists.iter().map(|c| c.id))
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(max_id);
        self.playbacks.retain(|p| p.slot < MAX_SLOTS);
        self.live = self.live.sanitized();
        self.live_pages.truncate(LIVE_PAGES);
        self.sync_folders();
        let ids: Vec<u32> = self.fixtures.iter().map(|f| f.id).collect();
        self.stage.sanitize(&ids);
    }

    /// Liste de dossiers complète et triée : dossiers des éléments et dossiers parents inclus.
    fn sync_folders(&mut self) {
        let mut all: Vec<String> = self
            .folders
            .iter()
            .cloned()
            .chain(self.scenes.iter().map(|s| s.folder.clone()))
            .chain(self.chasers.iter().map(|c| c.folder.clone()))
            .chain(self.cuelists.iter().map(|c| c.folder.clone()))
            .filter_map(|f| folder_path(&f).ok())
            .filter(|f| !f.is_empty())
            .collect();
        let parents: Vec<String> = all.iter().map(|f| parent(f)).filter(|p| !p.is_empty()).collect();
        all.extend(parents);
        all.sort_by_key(|f| f.to_lowercase());
        all.dedup();
        self.folders = all;
    }

    // ---- Dossiers -----------------------------------------------------------------------

    pub fn folder_create(&mut self, path: &str) -> Result<(), String> {
        let path = folder_path(path)?;
        if path.is_empty() {
            return Err("nom de dossier vide".into());
        }
        self.folders.push(path);
        self.sync_folders();
        Ok(())
    }

    /// Renomme le dernier niveau d'un dossier (sous-dossiers et contenu suivent).
    pub fn folder_rename(&mut self, path: &str, name: &str) -> Result<(), String> {
        let path = folder_path(path)?;
        let name = name.trim();
        if path.is_empty() || name.is_empty() || name.contains('/') {
            return Err("nom de dossier invalide (sans « / »)".into());
        }
        let p = parent(&path);
        let new = if p.is_empty() { name.to_string() } else { format!("{p}/{name}") };
        let remap = |f: &str| -> Option<String> {
            if f == path {
                Some(new.clone())
            } else {
                f.strip_prefix(&format!("{path}/")).map(|rest| format!("{new}/{rest}"))
            }
        };
        for f in &mut self.folders {
            if let Some(n) = remap(f) {
                *f = n;
            }
        }
        for s in &mut self.scenes {
            if let Some(n) = remap(&s.folder) {
                s.folder = n;
            }
        }
        for c in &mut self.chasers {
            if let Some(n) = remap(&c.folder) {
                c.folder = n;
            }
        }
        for c in &mut self.cuelists {
            if let Some(n) = remap(&c.folder) {
                c.folder = n;
            }
        }
        self.sync_folders();
        Ok(())
    }

    /// Supprime un dossier : son contenu (et ses sous-dossiers) remonte d'un niveau.
    pub fn folder_delete(&mut self, path: &str) -> Result<(), String> {
        let path = folder_path(path)?;
        let up = parent(&path);
        let lift = |f: &str| -> Option<String> {
            if f == path {
                Some(up.clone())
            } else {
                f.strip_prefix(&format!("{path}/")).map(|rest| if up.is_empty() { rest.to_string() } else { format!("{up}/{rest}") })
            }
        };
        self.folders.retain(|f| *f != path);
        for f in &mut self.folders {
            if let Some(n) = lift(f) {
                *f = n;
            }
        }
        for s in &mut self.scenes {
            if let Some(n) = lift(&s.folder) {
                s.folder = n;
            }
        }
        for c in &mut self.chasers {
            if let Some(n) = lift(&c.folder) {
                c.folder = n;
            }
        }
        for c in &mut self.cuelists {
            if let Some(n) = lift(&c.folder) {
                c.folder = n;
            }
        }
        self.sync_folders();
        Ok(())
    }

    /// Range une scène ou un chaser dans un dossier (« » = racine).
    pub fn item_move(&mut self, kind: ItemKind, id: u32, folder: &str) -> Result<(), String> {
        let folder = folder_path(folder)?;
        match kind {
            ItemKind::Scene => self.scenes.iter_mut().find(|s| s.id == id).ok_or("scène introuvable")?.folder = folder,
            ItemKind::Chaser => self.chasers.iter_mut().find(|c| c.id == id).ok_or("chaser introuvable")?.folder = folder,
            ItemKind::CueList => self.cuelists.iter_mut().find(|c| c.id == id).ok_or("liste de cues introuvable")?.folder = folder,
        }
        self.sync_folders();
        Ok(())
    }

    /// Carte d'occupation de tous les canaux absolus (id de la fixture qui l'occupe), en ignorant
    /// éventuellement une fixture (celle qu'on est en train de modifier).
    fn occupancy(&self, lib: &Library, exclude: Option<u32>) -> Vec<Option<u32>> {
        let mut occ = vec![None; CHANNELS];
        for f in self.fixtures.iter().filter(|f| Some(f.id) != exclude) {
            let start = f.start();
            for o in occ.iter_mut().skip(start).take(footprint(lib, f)) {
                *o = Some(f.id);
            }
        }
        occ
    }

    /// Une autre fixture de même modèle et de même mode est déjà à cette adresse : les deux appareils
    /// peuvent la partager (réglés pareil, ils font la même chose), comme souvent sur un plan de feu.
    fn shares(&self, def: &str, mode: &str, universe: u8, address: u32, exclude: Option<u32>) -> bool {
        self.fixtures
            .iter()
            .any(|f| Some(f.id) != exclude && f.def == def && f.mode == mode && f.universe == universe && f.address as u32 == address)
    }

    /// Ids donnés, suivis des fixtures qui partagent leur adresse (elles réagissent ensemble).
    pub fn with_twins(&self, ids: &[u32]) -> Vec<u32> {
        let starts: Vec<usize> = self.fixtures.iter().filter(|f| ids.contains(&f.id)).map(|f| f.start()).collect();
        let twins = self.fixtures.iter().filter(|f| !ids.contains(&f.id) && starts.contains(&f.start())).map(|f| f.id);
        ids.iter().copied().chain(twins).collect()
    }

    fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    /// Patche `count` fixtures identiques. Adresse donnée : fixtures consécutives à partir de
    /// celle-ci ; sinon première place libre (dans l'univers donné, ou univers après univers).
    /// Seul un appareil identique (modèle et mode) peut partager l'adresse d'un autre.
    /// Tout ou rien : au premier conflit, aucune fixture n'est ajoutée.
    pub fn add(
        &mut self,
        lib: &Library,
        def_key: &str,
        mode: &str,
        address: Option<u16>,
        universe: Option<u8>,
        count: u16,
        name: Option<String>,
    ) -> Result<(), String> {
        let def = lib.get(def_key).ok_or_else(|| format!("fixture inconnue : {def_key}"))?;
        let (_, m) = def.mode(mode).ok_or_else(|| format!("mode inconnu : {mode}"))?;
        let fp = m.channels.len();
        if fp == 0 {
            return Err("ce mode n'a aucun canal".into());
        }
        let count = count.clamp(1, 512);
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let numbered = name.is_none() || count > 1;
        let base = name.unwrap_or_else(|| def.model.clone());
        let existing = self.fixtures.iter().filter(|f| f.name.starts_with(&base)).count();
        let mut occ = self.occupancy(lib, None);
        let mut added = Vec::new();
        for i in 0..count as usize {
            let (uni, addr) = match (address, universe) {
                (Some(a), u) => (u.unwrap_or(0), a as u32 + (i * fp) as u32),
                (None, Some(u)) => (u, first_free(&occ, u, fp).ok_or_else(|| format!("plus assez de place libre dans l'univers {}", u + 1))?),
                // Ni adresse ni univers : première place libre, univers après univers.
                (None, None) => (0..self.universes.0)
                    .find_map(|u| first_free(&occ, u, fp).map(|a| (u, a)))
                    .ok_or("plus assez de place libre dans les univers du projet (en ajouter dans le Patch)")?,
            };
            if !self.shares(&def.key, mode, uni, addr, None) {
                check_free(&occ, uni, addr, fp, self.universes.0)?;
            }
            let id = self.new_id();
            for o in occ.iter_mut().skip(uni as usize * UNIVERSE + addr as usize - 1).take(fp) {
                *o = Some(id);
            }
            added.push(Patched {
                id,
                name: if numbered { format!("{base} {}", existing + i + 1) } else { base.clone() },
                def: def.key.clone(),
                mode: mode.to_string(),
                address: addr as u16,
                universe: uni,
                pan_range: None,
                tilt_range: None,
                fx_pos: None,
            });
        }
        self.fixtures.extend(added);
        self.fixtures.sort_by_key(|f| f.start());
        Ok(())
    }

    /// Modifie le nom, l'adresse, l'univers ou le mode d'une fixture ; la nouvelle place est
    /// vérifiée (hors fixture elle-même) avant d'appliquer quoi que ce soit.
    pub fn update(
        &mut self,
        lib: &Library,
        id: u32,
        name: Option<String>,
        address: Option<u16>,
        universe: Option<u8>,
        mode: Option<String>,
    ) -> Result<(), String> {
        let idx = self.fixtures.iter().position(|f| f.id == id).ok_or("fixture introuvable")?;
        let mut p = self.fixtures[idx].clone();
        if let Some(n) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
            p.name = n;
        }
        if let Some(m) = mode {
            let def = lib.get(&p.def).ok_or("définition absente de la bibliothèque")?;
            def.mode(&m).ok_or_else(|| format!("mode inconnu : {m}"))?;
            p.mode = m;
        }
        if let Some(a) = address {
            p.address = a;
        }
        if let Some(u) = universe {
            p.universe = u;
        }
        if !self.shares(&p.def, &p.mode, p.universe, p.address as u32, Some(id)) {
            check_free(&self.occupancy(lib, Some(id)), p.universe, p.address as u32, footprint(lib, &p), self.universes.0)?;
        }
        self.fixtures[idx] = p;
        self.fixtures.sort_by_key(|f| f.start());
        Ok(())
    }

    /// Nombre d'univers du projet ; on ne peut pas retirer un univers où des fixtures sont patchées.
    pub fn set_universes(&mut self, n: u8) -> Result<(), String> {
        let n = n.clamp(1, MAX_UNIVERSES as u8);
        if let Some(f) = self.fixtures.iter().find(|f| f.universe >= n) {
            return Err(format!("l'univers {} contient des fixtures ({}) : les déplacer ou les retirer d'abord", f.universe + 1, f.name));
        }
        self.universes = UniverseCount(n);
        Ok(())
    }

    /// Dé-patche des fixtures et les retire partout où elles sont référencées (groupes, scènes,
    /// plateau 3D). Les effets live sont nettoyés côté moteur (`FxEngine::retain_fixtures`).
    pub fn remove(&mut self, ids: &[u32]) {
        self.fixtures.retain(|f| !ids.contains(&f.id));
        for g in &mut self.groups {
            g.fixtures.retain(|f| !ids.contains(f));
        }
        for s in &mut self.scenes {
            s.values.retain(|f, _| !ids.contains(f));
        }
        self.stage.fixtures.retain(|f| !ids.contains(&f.fixture));
        for s in &mut self.scenes {
            s.refs.retain(|f, _| !ids.contains(f));
        }
        for p in &mut self.presets {
            p.values.retain(|f, _| !ids.contains(f));
        }
        self.presets.retain(|p| !p.values.is_empty());
        let presets: Vec<u32> = self.presets.iter().map(|p| p.id).collect();
        for s in &mut self.scenes {
            for r in s.refs.values_mut() {
                r.retain(|id| presets.contains(id));
            }
            s.refs.retain(|_, r| !r.is_empty());
        }
    }

    // ---- Presets ------------------------------------------------------------------------

    /// Valeurs d'un preset pour une fixture : les siennes, sinon celles d'une fixture du même
    /// modèle et du même mode (même nombre de canaux).
    pub fn preset_values(&self, p: &Preset, fixture: u32) -> Option<Vec<Option<u8>>> {
        if let Some(v) = p.values.get(&fixture) {
            return Some(v.clone());
        }
        let f = self.fixtures.iter().find(|x| x.id == fixture)?;
        p.values.iter().find_map(|(id, v)| {
            let o = self.fixtures.iter().find(|x| x.id == *id)?;
            (o.def == f.def && o.mode == f.mode).then(|| v.clone())
        })
    }

    /// Crée (id None) ou complète un preset avec des valeurs (déjà limitées à sa famille).
    /// Un preset existant reçoit les nouvelles valeurs fixture par fixture, puis les scènes qui
    /// l'utilisent sont mises à jour. Renvoie l'id.
    pub fn preset_record(&mut self, id: Option<u32>, name: Option<String>, kind: PresetKind, values: Values) -> Result<u32, String> {
        let values: Values = values.into_iter().filter(|(_, v)| v.iter().any(Option::is_some)).collect();
        if values.is_empty() {
            return Err("rien à enregistrer : aucune valeur de cette famille dans le programmer pour ces fixtures".into());
        }
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let id = match id.and_then(|id| self.presets.iter().position(|p| p.id == id)) {
            Some(i) => {
                let p = &mut self.presets[i];
                if p.kind != kind {
                    return Err("ce preset est d'une autre famille".into());
                }
                p.values.extend(values);
                if let Some(n) = name {
                    p.name = n;
                }
                p.id
            }
            None => {
                let id = self.new_id();
                let name = name.unwrap_or_else(|| format!("Preset {}", self.presets.iter().filter(|p| p.kind == kind).count() + 1));
                self.presets.push(Preset { id, name, kind, values });
                id
            }
        };
        self.preset_propagate(id);
        Ok(id)
    }

    /// Réécrit les valeurs d'un preset dans les scènes qui l'utilisent.
    pub fn preset_propagate(&mut self, id: u32) {
        let Some(p) = self.presets.iter().find(|p| p.id == id).cloned() else { return };
        let mut updates = Vec::new();
        for (si, s) in self.scenes.iter().enumerate() {
            for (fid, refs) in &s.refs {
                if refs.contains(&id) {
                    if let Some(v) = self.preset_values(&p, *fid) {
                        updates.push((si, *fid, v));
                    }
                }
            }
        }
        for (si, fid, v) in updates {
            let vals = self.scenes[si].values.entry(fid).or_insert_with(|| vec![None; v.len()]);
            if vals.len() == v.len() {
                for (slot, x) in vals.iter_mut().zip(v) {
                    if x.is_some() {
                        *slot = x;
                    }
                }
            }
        }
    }

    pub fn preset_rename(&mut self, id: u32, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("nom vide".into());
        }
        self.presets.iter_mut().find(|p| p.id == id).ok_or("preset introuvable")?.name = name.to_string();
        Ok(())
    }

    /// Supprime un preset ; les scènes gardent leurs valeurs (sans lien avec le preset).
    pub fn preset_delete(&mut self, id: u32) {
        self.presets.retain(|p| p.id != id);
        for s in &mut self.scenes {
            for r in s.refs.values_mut() {
                r.retain(|x| *x != id);
            }
            s.refs.retain(|_, r| !r.is_empty());
        }
    }

    /// Zone d'intervention pan / tilt des fixtures (None = course complète).
    pub fn set_zone(&mut self, ids: &[u32], pan: Option<[f32; 2]>, tilt: Option<[f32; 2]>) {
        for f in self.fixtures.iter_mut().filter(|f| ids.contains(&f.id)) {
            f.pan_range = sane_range(pan);
            f.tilt_range = sane_range(tilt);
        }
    }

    /// Numéros FX : une valeur par fixture (None = pas de numéro).
    pub fn set_fx_pos(&mut self, items: &[(u32, Option<f32>)]) {
        for (id, pos) in items {
            if let Some(f) = self.fixtures.iter_mut().find(|f| f.id == *id) {
                f.fx_pos = pos.filter(|v| v.is_finite());
            }
        }
    }

    // ---- Scènes -------------------------------------------------------------------------

    pub fn scene_summaries(&self) -> Vec<SceneSummary> {
        self.scenes
            .iter()
            .map(|s| SceneSummary {
                id: s.id,
                name: s.name.clone(),
                fixtures: s.values.len(),
                channels: s.values.values().map(|v| v.iter().filter(|x| x.is_some()).count()).sum(),
                folder: s.folder.clone(),
                effects: s.effects.len(),
            })
            .collect()
    }

    /// Crée une scène (id None) ou remplace le contenu d'une scène existante.
    /// Une nouvelle scène va dans `folder` (racine par défaut).
    /// `effects` : None = effets inchangés (scène existante) ou aucun (nouvelle scène).
    pub fn scene_record(
        &mut self,
        id: Option<u32>,
        name: Option<String>,
        values: Values,
        folder: Option<String>,
        effects: Option<Vec<FxSpec>>,
    ) -> Result<u32, String> {
        let folder = folder_path(folder.as_deref().unwrap_or(""))?;
        // Une fixture sans aucun canal touché n'a rien à faire dans la scène.
        let values: Values = values.into_iter().filter(|(_, v)| v.iter().any(|x| x.is_some())).collect();
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let existing = id.and_then(|id| self.scenes.iter().position(|s| s.id == id));
        let effects = effects.unwrap_or_else(|| existing.map(|i| self.scenes[i].effects.clone()).unwrap_or_default());
        if values.is_empty() && effects.is_empty() {
            return Err("rien à enregistrer : le programmer est vide et aucun effet n'est inclus".into());
        }
        if let Some(i) = existing {
            let s = &mut self.scenes[i];
            s.values = values;
            s.effects = effects;
            s.refs.clear(); // l'appelant renseigne les presets du nouveau contenu
            if let Some(n) = name {
                s.name = n;
            }
            return Ok(s.id);
        }
        let id = self.new_id();
        let name = name.unwrap_or_else(|| format!("Scène {}", self.scenes.len() + 1));
        self.scenes.push(Scene { id, name, values, folder, effects, refs: BTreeMap::new() });
        self.sync_folders();
        Ok(id)
    }

    pub fn scene_rename(&mut self, id: u32, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("nom vide".into());
        }
        let s = self.scenes.iter_mut().find(|s| s.id == id).ok_or("scène introuvable")?;
        s.name = name.to_string();
        Ok(())
    }

    /// Supprime une scène et toutes ses références (pas de chasers, playbacks, clips de timeline).
    pub fn scene_delete(&mut self, id: u32) {
        self.scenes.retain(|s| s.id != id);
        if self.start_target == Some(Target::Scene(id)) {
            self.start_target = None;
        }
        for c in &mut self.chasers {
            c.steps.retain(|s| *s != id);
        }
        for l in &mut self.cuelists {
            l.cues.retain(|c| c.scene != id);
        }
        self.playbacks.retain(|p| p.target != Target::Scene(id));
        for t in &mut self.timelines {
            t.retain_targets(|s| s != id, |_| true);
        }
    }

    /// Crée une timeline vide (« Morceau n » par défaut) ; renvoie son id.
    pub fn timeline_create(&mut self, name: Option<String>) -> u32 {
        let id = self.new_id();
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Morceau {}", self.timelines.len() + 1));
        self.timelines.push(crate::timeline::Timeline::new(id, name));
        id
    }

    // ---- Chasers ------------------------------------------------------------------------

    /// Crée (id None) ou remplace un chaser ; toutes ses scènes doivent exister.
    /// `folder` None : dossier inchangé (chaser existant) ou racine (nouveau).
    pub fn chaser_save(
        &mut self,
        id: Option<u32>,
        name: String,
        steps: Vec<u32>,
        hold_ms: u32,
        fade_ms: u32,
        mode: ChaserMode,
        folder: Option<String>,
    ) -> Result<u32, String> {
        let folder = folder.map(|f| folder_path(&f)).transpose()?;
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("nom de chaser vide".into());
        }
        if let Some(bad) = steps.iter().find(|s| !self.scenes.iter().any(|sc| sc.id == **s)) {
            return Err(format!("scène {bad} introuvable"));
        }
        let (hold_ms, fade_ms) = (hold_ms.min(MAX_MS), fade_ms.min(MAX_MS));
        if let Some(c) = id.and_then(|id| self.chasers.iter_mut().find(|c| c.id == id)) {
            let folder = folder.unwrap_or_else(|| c.folder.clone());
            *c = Chaser { id: c.id, name, steps, hold_ms, fade_ms, mode, folder, beats: c.beats, beat_fade: c.beat_fade };
            let id = c.id;
            self.sync_folders();
            return Ok(id);
        }
        let id = self.new_id();
        self.chasers.push(Chaser { id, name, steps, hold_ms, fade_ms, mode, folder: folder.unwrap_or_default(), beats: None, beat_fade: 0.0 });
        self.sync_folders();
        Ok(id)
    }

    /// Cale un chaser sur le tempo (`beats` temps par pas), ou le remet en ms (None).
    /// `fade` : part du pas en fondu (None : inchangée).
    pub fn chaser_beats(&mut self, id: u32, beats: Option<f32>, fade: Option<f32>) -> Result<(), String> {
        let c = self.chasers.iter_mut().find(|c| c.id == id).ok_or("chaser introuvable")?;
        c.beats = beats.filter(|b| b.is_finite()).map(|b| b.clamp(0.125, 64.0));
        if let Some(f) = fade.filter(|f| f.is_finite()) {
            c.beat_fade = f.clamp(0.0, 1.0);
        }
        Ok(())
    }

    /// Supprime un chaser et ses références (playbacks, clips de timeline).
    pub fn chaser_delete(&mut self, id: u32) {
        self.chasers.retain(|c| c.id != id);
        if self.start_target == Some(Target::Chaser(id)) {
            self.start_target = None;
        }
        self.playbacks.retain(|p| p.target != Target::Chaser(id));
        for t in &mut self.timelines {
            t.retain_targets(|_| true, |c| c != id);
        }
    }

    // ---- Listes de cues -----------------------------------------------------------------

    /// Crée (id None) ou remplace une liste de cues ; toutes ses scènes doivent exister.
    pub fn cuelist_save(&mut self, id: Option<u32>, name: String, cues: Vec<Cue>, tracking: bool, wrap: bool, folder: Option<String>) -> Result<u32, String> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("nom de liste vide".into());
        }
        if let Some(c) = cues.iter().find(|c| !self.scenes.iter().any(|s| s.id == c.scene)) {
            return Err(format!("scène {} introuvable", c.scene));
        }
        if cues.len() > 999 {
            return Err("999 cues au plus".into());
        }
        let cues: Vec<Cue> = cues
            .into_iter()
            .map(|mut c| {
                c.fade_ms = c.fade_ms.min(MAX_MS);
                c.delay_ms = c.delay_ms.min(MAX_MS);
                c.follow_ms = c.follow_ms.map(|f| f.min(MAX_MS));
                c.name = c.name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
                c
            })
            .collect();
        let folder = folder.map(|f| folder_path(&f)).transpose()?;
        if let Some(l) = id.and_then(|id| self.cuelists.iter_mut().find(|l| l.id == id)) {
            l.name = name;
            l.cues = cues;
            l.tracking = tracking;
            l.wrap = wrap;
            if let Some(f) = folder {
                l.folder = f;
            }
            return Ok(l.id);
        }
        let id = self.new_id();
        self.cuelists.push(CueList { id, name, cues, tracking, wrap, folder: folder.unwrap_or_default() });
        self.sync_folders();
        Ok(id)
    }

    /// Supprime une liste de cues et ses playbacks.
    pub fn cuelist_delete(&mut self, id: u32) {
        self.cuelists.retain(|l| l.id != id);
        self.playbacks.retain(|p| p.target != Target::CueList(id));
        if self.start_target == Some(Target::CueList(id)) {
            self.start_target = None;
        }
    }

    /// La cible (scène, chaser, liste de cues) existe-t-elle ?
    pub fn target_exists(&self, t: Target) -> bool {
        match t {
            Target::Scene(id) => self.scenes.iter().any(|s| s.id == id),
            Target::Chaser(id) => self.chasers.iter().any(|c| c.id == id),
            Target::CueList(id) => self.cuelists.iter().any(|c| c.id == id),
        }
    }

    // ---- Playbacks ----------------------------------------------------------------------

    /// Nomme une page Live (à partir de 0) ; un nom vide l'efface.
    pub fn live_page_name(&mut self, page: usize, name: &str) -> Result<(), String> {
        if page >= LIVE_PAGES {
            return Err(format!("page {} hors limites (1 à {LIVE_PAGES})", page + 1));
        }
        if self.live_pages.len() <= page {
            self.live_pages.resize(page + 1, String::new());
        }
        self.live_pages[page] = name.trim().chars().take(40).collect();
        while self.live_pages.last().is_some_and(|n| n.is_empty()) {
            self.live_pages.pop();
        }
        Ok(())
    }

    /// Affecte (ou vide, target None) un emplacement de playback.
    /// Cas particulier : target None mais un réglage fourni (fondus, mode du bouton) = ne modifier
    /// que les réglages de l'affectation existante. Réglages absents : valeurs précédentes conservées.
    pub fn playback_assign(
        &mut self,
        slot: usize,
        target: Option<Target>,
        fade_in_ms: Option<u32>,
        fade_out_ms: Option<u32>,
        button: Option<ButtonMode>,
    ) -> Result<(), String> {
        if slot >= MAX_SLOTS {
            return Err(format!("emplacement {slot} hors limites"));
        }
        let existing = self.playbacks.iter().position(|p| p.slot == slot);
        let settings_only = fade_in_ms.is_some() || fade_out_ms.is_some() || button.is_some();
        let Some(target) = target.or_else(|| existing.map(|i| self.playbacks[i].target).filter(|_| settings_only)) else {
            self.playbacks.retain(|p| p.slot != slot);
            return Ok(());
        };
        if !self.target_exists(target) {
            return Err("scène, chaser ou liste de cues introuvable".into());
        }
        let prev = existing.map(|i| self.playbacks[i].clone());
        let pb = Playback {
            slot,
            target,
            fade_in_ms: fade_in_ms.or(prev.as_ref().map(|p| p.fade_in_ms)).unwrap_or(0).min(MAX_MS),
            fade_out_ms: fade_out_ms.or(prev.as_ref().map(|p| p.fade_out_ms)).unwrap_or(0).min(MAX_MS),
            button: button.or(prev.as_ref().map(|p| p.button)).unwrap_or_default(),
        };
        match existing {
            Some(i) => self.playbacks[i] = pb,
            None => {
                self.playbacks.push(pb);
                self.playbacks.sort_by_key(|p| p.slot);
            }
        }
        Ok(())
    }

    /// Crée (id None ou inconnu) ou remplace un groupe ; les fixtures non patchées sont ignorées.
    pub fn group_save(&mut self, id: Option<u32>, name: String, fixtures: Vec<u32>) -> Result<(), String> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("nom de groupe vide".into());
        }
        let fixtures: Vec<u32> = fixtures.into_iter().filter(|f| self.fixtures.iter().any(|p| p.id == *f)).collect();
        match id.and_then(|id| self.groups.iter_mut().find(|g| g.id == id)) {
            Some(g) => {
                g.name = name;
                g.fixtures = fixtures;
            }
            None => {
                let id = self.new_id();
                self.groups.push(Group { id, name, fixtures });
            }
        }
        Ok(())
    }

    pub fn group_delete(&mut self, id: u32) {
        self.groups.retain(|g| g.id != id);
    }
}
