//! Bibliothèque de fixtures : modèle interne + import QLC+ (.qxf) et Open Fixture Library (.json).
//!
//! Une « fixture » est un appareil (lyre, PAR LED, barre, gradateur…). Sa définition décrit :
//! - ses canaux DMX (`ChannelDef`) : nom, fonction normalisée (`Attr`), octet fin éventuel
//!   (16 bits : le canal « fin » complète le canal principal), valeur par défaut et plages de
//!   valeurs nommées (`Capability` : couleur d'une roue, gobo, strobe…) ;
//! - ses modes (`ModeDef`) : liste ordonnée des canaux occupés à partir de l'adresse DMX ;
//! - ses têtes éventuelles (cellules d'une barre LED) : sous-ensembles de canaux pilotables
//!   comme des projecteurs indépendants par les effets.
//! Les formats d'origine (QLC+, OFL) sont convertis vers ce modèle commun : le reste du moteur
//! ne raisonne que sur des `Attr` et ignore la provenance.
//!
//! Les fixtures intégrées (dossier `fixtures/`, embarqué) sont chargées d'abord, puis celles du
//! dossier utilisateur `data/fixtures/` (imports et éditeur), qui les remplacent à clé égale.
//! La clé d'une fixture est « fabricant/modèle » en slug (ex. `generic/moving-head-spot`).

pub mod ofl;
pub mod qxf;

use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Fonction d'un canal, normalisée quelle que soit la source.
/// C'est elle qui permet au moteur d'agir « par fonction » (couleur, position, intensité…)
/// sans connaître le brochage de chaque appareil.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Attr {
    Dimmer,
    Red,
    Green,
    Blue,
    White,
    WarmWhite,
    ColdWhite,
    Amber,
    Uv,
    Lime,
    Indigo,
    Cyan,
    Magenta,
    Yellow,
    Pan,
    Tilt,
    PanTiltSpeed,
    ColorWheel,
    Gobo,
    GoboRotation,
    Shutter,
    Prism,
    Zoom,
    Focus,
    Iris,
    Frost,
    Speed,
    Effect,
    Maintenance,
    Nothing,
    Generic,
}

impl Attr {
    /// Canaux qui produisent de la lumière (le master et le blackout agissent dessus).
    pub fn is_intensity(self) -> bool {
        use Attr::*;
        matches!(
            self,
            Dimmer | Red | Green | Blue | White | WarmWhite | ColdWhite | Amber | Uv | Lime | Indigo
        )
    }

    /// Nom de couleur (anglais, comme dans QLC+ et OFL) → attribut d'émetteur.
    pub fn from_color_name(c: &str) -> Option<Attr> {
        use Attr::*;
        Some(match c.trim().to_ascii_lowercase().as_str() {
            "red" => Red,
            "green" => Green,
            "blue" => Blue,
            "white" => White,
            "warm white" | "warmwhite" => WarmWhite,
            "cold white" | "cool white" | "coldwhite" => ColdWhite,
            "amber" => Amber,
            "uv" | "ultraviolet" => Uv,
            "lime" => Lime,
            "indigo" => Indigo,
            "cyan" => Cyan,
            "magenta" => Magenta,
            "yellow" => Yellow,
            _ => return None,
        })
    }
}

/// Plage de valeurs d'un canal avec sa signification (ex. 10..19 = « Rouge » sur une roue de
/// couleurs). Sert aux menus de l'interface et au rendu du visualiseur 3D (couleur, gobo).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Capability {
    pub min: u8,
    pub max: u8,
    pub name: String,
    /// Couleur affichée (« #rrggbb »), pour les roues de couleurs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Image (gobo) : chemin servi sous /gobos/, ex. « builtin/etoile.svg ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// Définition éditable (éditeur de fixtures) : les modes listent des noms de canaux.
/// Format d'échange avec l'interface (JSON) ; enregistrée sur disque au format QLC+ (`qxf::write`).
/// `FixtureDef`, lui, est le format interne résolu (index de canaux), utilisé par le moteur.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditDef {
    pub manufacturer: String,
    pub model: String,
    /// Type d'appareil (« Moving Head », « Color Changer »…), repris de la source.
    #[serde(default)]
    pub kind: String,
    /// Amplitude totale du pan / du tilt en degrés (ex. 540 / 270) : sert à convertir les
    /// valeurs DMX en angles (effets de mouvement, visualiseur 3D).
    #[serde(default)]
    pub pan_max: Option<f32>,
    #[serde(default)]
    pub tilt_max: Option<f32>,
    pub channels: Vec<EditChannel>,
    pub modes: Vec<EditMode>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditChannel {
    pub name: String,
    pub attr: Attr,
    #[serde(default)]
    pub fine: bool,
    #[serde(default)]
    pub default: u8,
    #[serde(default)]
    pub caps: Vec<Capability>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EditMode {
    pub name: String,
    pub channels: Vec<String>,
    /// Têtes (cellules d'une barre LED, pixels) : canaux de chaque tête, par nom.
    /// Les effets Beam et Couleur traitent chaque tête comme un projecteur.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heads: Vec<Vec<String>>,
}

impl From<&FixtureDef> for EditDef {
    fn from(d: &FixtureDef) -> Self {
        EditDef {
            manufacturer: d.manufacturer.clone(),
            model: d.model.clone(),
            kind: d.kind.clone(),
            pan_max: d.pan_max,
            tilt_max: d.tilt_max,
            channels: d
                .channels
                .iter()
                .map(|c| EditChannel {
                    name: c.name.clone(),
                    attr: c.attr,
                    fine: c.fine,
                    default: c.default,
                    caps: c.capabilities.clone(),
                })
                .collect(),
            modes: d
                .modes
                .iter()
                .map(|m| {
                    let name_at = |pos: usize| m.channels.get(pos).map(|&i| d.channels[i].name.clone());
                    EditMode {
                        name: m.name.clone(),
                        channels: m.channels.iter().map(|&i| d.channels[i].name.clone()).collect(),
                        heads: m.heads.iter().map(|h| h.iter().filter_map(|&p| name_at(p)).collect()).collect(),
                    }
                })
                .collect(),
        }
    }
}

impl EditDef {
    /// Vérifie la cohérence avant enregistrement.
    pub fn validate(&mut self) -> Result<(), String> {
        self.manufacturer = self.manufacturer.trim().to_string();
        self.model = self.model.trim().to_string();
        if self.manufacturer.is_empty() || self.model.is_empty() {
            return Err("fabricant et modèle sont obligatoires".into());
        }
        if self.channels.is_empty() {
            return Err("ajoutez au moins un canal".into());
        }
        let mut names = std::collections::HashSet::new();
        for c in &mut self.channels {
            c.name = c.name.trim().to_string();
            if c.name.is_empty() {
                return Err("un canal n'a pas de nom".into());
            }
            if !names.insert(c.name.clone()) {
                return Err(format!("deux canaux s'appellent « {} »", c.name));
            }
            c.caps.retain(|k| k.min <= k.max);
            c.caps.sort_by_key(|k| k.min);
            for w in c.caps.windows(2) {
                if w[1].min <= w[0].max {
                    return Err(format!("canal « {} » : plages {}-{} et {}-{} qui se chevauchent", c.name, w[0].min, w[0].max, w[1].min, w[1].max));
                }
            }
        }
        if self.modes.is_empty() {
            self.modes.push(EditMode {
                name: format!("{} canaux", self.channels.len()),
                channels: self.channels.iter().map(|c| c.name.clone()).collect(),
                heads: vec![],
            });
        }
        let mut mode_names = std::collections::HashSet::new();
        for m in &self.modes {
            if m.name.trim().is_empty() || !mode_names.insert(m.name.trim().to_string()) {
                return Err("chaque mode doit avoir un nom unique".into());
            }
            if m.channels.is_empty() {
                return Err(format!("le mode « {} » n'a aucun canal", m.name));
            }
            if let Some(bad) = m.channels.iter().find(|n| !names.contains(*n)) {
                return Err(format!("mode « {} » : canal « {bad} » inconnu", m.name));
            }
            if let Some(bad) = m.heads.iter().flatten().find(|n| !m.channels.contains(n)) {
                return Err(format!("mode « {} » : la tête utilise « {bad} », absent du mode", m.name));
            }
        }
        Ok(())
    }

    pub fn file_name(&self) -> String {
        format!("{}-{}.qxf", slug(&self.manufacturer), slug(&self.model))
    }
}

/// Canal d'une définition. `fine` = octet de poids faible d'un canal 16 bits (même `attr`
/// que le canal principal, par ex. « Pan fin »).
#[derive(Clone, Debug)]
pub struct ChannelDef {
    pub name: String,
    pub attr: Attr,
    pub fine: bool,
    pub default: u8,
    pub capabilities: Vec<Capability>,
}

#[derive(Clone, Debug)]
pub struct ModeDef {
    pub name: String,
    /// Index dans `FixtureDef::channels`, dans l'ordre des adresses.
    pub channels: Vec<usize>,
    /// Têtes (fixtures multi-cellules) : positions dans le mode (pas des index de canaux).
    /// Reprises à la résolution du patch (show.rs) pour les effets Beam et Couleur par cellule.
    #[allow(dead_code)]
    pub heads: Vec<Vec<usize>>,
}

/// Définition complète, partagée en lecture (`Arc`) entre la bibliothèque et le patch.
#[derive(Clone, Debug)]
pub struct FixtureDef {
    pub key: String,
    pub manufacturer: String,
    pub model: String,
    pub kind: String,
    /// Provenance affichée, ex. « QLC+ (intégrée) », « OFL (utilisateur) ».
    pub source: String,
    pub channels: Vec<ChannelDef>,
    pub modes: Vec<ModeDef>,
    pub pan_max: Option<f32>,
    pub tilt_max: Option<f32>,
}

impl FixtureDef {
    /// Dernière étape commune des lecteurs : mode par défaut (tous les canaux) si la source n'en
    /// définit aucun, et calcul de la clé.
    fn finalize(mut self) -> Result<Self, String> {
        if self.channels.is_empty() {
            return Err("aucun canal défini".into());
        }
        if self.modes.is_empty() {
            self.modes.push(ModeDef {
                name: format!("{} canaux", self.channels.len()),
                channels: (0..self.channels.len()).collect(),
                heads: vec![],
            });
        }
        self.key = format!("{}/{}", slug(&self.manufacturer), slug(&self.model));
        Ok(self)
    }

    pub fn mode(&self, name: &str) -> Option<(usize, &ModeDef)> {
        self.modes.iter().enumerate().find(|(_, m)| m.name == name)
    }
}

/// Identifiant ASCII minuscule, mots séparés par des tirets (clés et noms de fichiers).
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// « american-dj » → « American Dj » : nom de fabricant déduit du dossier (fichiers OFL).
fn title(s: &str) -> String {
    s.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeSummary {
    pub name: String,
    pub channels: usize,
}

/// Résumé d'une fixture pour la liste de la bibliothèque (choix au patch).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntry {
    pub key: String,
    pub manufacturer: String,
    pub model: String,
    pub kind: String,
    pub source: String,
    pub modes: Vec<ModeSummary>,
}

/// Fixtures intégrées à l'exécutable (dossier `fixtures/` du dépôt).
#[derive(RustEmbed)]
#[folder = "fixtures/"]
struct Builtin;

/// Ensemble des définitions chargées, indexées par clé. Les fichiers illisibles ne bloquent
/// pas le chargement : leurs erreurs sont gardées dans `errors` pour être signalées.
#[derive(Default)]
pub struct Library {
    defs: BTreeMap<String, Arc<FixtureDef>>,
    pub errors: Vec<String>,
}

impl Library {
    /// Fixtures intégrées, puis celles du dossier utilisateur (qui les remplacent à clé égale).
    pub fn load(user_dir: &Path) -> Self {
        let mut lib = Self::default();
        for name in Builtin::iter() {
            if let Some(f) = Builtin::get(&name) {
                // Le dossier parent donne le fabricant des fichiers OFL (qui ne l'indiquent pas toujours).
                let hint = Path::new(name.as_ref())
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|s| s.to_string_lossy().into_owned());
                let r = Self::parse_bytes(&name, &f.data, hint.as_deref(), "intégrée");
                lib.add_result(&name, r);
            }
        }
        let mut files = Vec::new();
        walk(user_dir, &mut files);
        for p in files {
            let hint = p
                .parent()
                .filter(|d| *d != user_dir)
                .and_then(|d| d.file_name())
                .map(|s| s.to_string_lossy().into_owned());
            let label = p.display().to_string();
            match fs::read(&p) {
                Ok(data) => {
                    let r = Self::parse_bytes(&label, &data, hint.as_deref(), "utilisateur");
                    lib.add_result(&label, r);
                }
                Err(e) => lib.errors.push(format!("{label} : {e}")),
            }
        }
        lib
    }

    fn add_result(&mut self, name: &str, r: Result<FixtureDef, String>) {
        match r {
            Ok(d) => {
                self.defs.insert(d.key.clone(), Arc::new(d));
            }
            Err(e) => self.errors.push(format!("{name} : {e}")),
        }
    }

    /// Lit une définition ; le format est choisi d'après l'extension du nom de fichier.
    /// Le BOM UTF-8 éventuel (fréquent sous Windows) est retiré.
    pub fn parse_bytes(
        name: &str,
        data: &[u8],
        manufacturer_hint: Option<&str>,
        source: &str,
    ) -> Result<FixtureDef, String> {
        let text = String::from_utf8_lossy(data);
        let text = text.trim_start_matches('\u{feff}');
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".qxf") {
            qxf::parse(text, source)
        } else if lower.ends_with(".json") {
            ofl::parse(text, manufacturer_hint, source)
        } else {
            Err("format non reconnu (.qxf QLC+ ou .json Open Fixture Library attendu)".into())
        }
    }

    pub fn get(&self, key: &str) -> Option<Arc<FixtureDef>> {
        self.defs.get(key).cloned()
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn entries(&self) -> Vec<LibraryEntry> {
        self.defs
            .values()
            .map(|d| LibraryEntry {
                key: d.key.clone(),
                manufacturer: d.manufacturer.clone(),
                model: d.model.clone(),
                kind: d.kind.clone(),
                source: d.source.clone(),
                modes: d
                    .modes
                    .iter()
                    .map(|m| ModeSummary { name: m.name.clone(), channels: m.channels.len() })
                    .collect(),
            })
            .collect()
    }
}

/// Fichiers JSON d'une copie du dépôt OFL qui ne sont pas des fixtures.
const IGNORED_JSON: &[&str] = &["manufacturers.json", "register.json", "package.json"];

/// Collecte récursive des fichiers .qxf et .json (on peut déposer un dossier OFL entier).
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
            continue;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if name.ends_with(".qxf") || (name.ends_with(".json") && !IGNORED_JSON.contains(&name.as_str())) {
            out.push(p);
        }
    }
}

/// Met de côté (`.bak`, plus lus) les fichiers du dossier utilisateur qui définissent cette fixture,
/// avant de la remplacer : quel que soit leur nom, ils passeraient sinon devant la nouvelle version.
pub fn set_aside(user_dir: &Path, key: &str) -> Result<(), String> {
    let mut files = vec![];
    walk(user_dir, &mut files);
    for p in files {
        let hint = p.parent().filter(|d| *d != user_dir).and_then(|d| d.file_name()).map(|s| s.to_string_lossy().into_owned());
        let def = fs::read(&p).ok().and_then(|d| Library::parse_bytes(&p.display().to_string(), &d, hint.as_deref(), "").ok());
        if def.is_some_and(|d| d.key == key) {
            fs::rename(&p, p.with_extension("bak")).map_err(|e| format!("{} : {e}", p.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_parse() {
        let lib = Library::load(Path::new("dossier-inexistant"));
        assert!(lib.errors.is_empty(), "{:?}", lib.errors);
        assert!(lib.len() >= 6);

        let mh = lib.get("generic/moving-head-spot").expect("lyre");
        let (_, m) = mh.mode("11 canaux").unwrap();
        assert_eq!(m.channels.len(), 11);
        let pan_fine = &mh.channels[m.channels[1]];
        assert_eq!((pan_fine.attr, pan_fine.fine), (Attr::Pan, true));
        assert_eq!(mh.pan_max, Some(540.0));
        let wheel = mh.channels.iter().find(|c| c.attr == Attr::ColorWheel).unwrap();
        assert!(wheel.capabilities.iter().any(|c| c.color.as_deref() == Some("#ff0000")));

        let par = lib.get("generic/led-par-rgb-7ch").expect("par");
        let (_, m3) = par.mode("3 canaux (RGB)").unwrap();
        let attrs: Vec<Attr> = m3.channels.iter().map(|&c| par.channels[c].attr).collect();
        assert_eq!(attrs, vec![Attr::Red, Attr::Green, Attr::Blue]);

        let dim = lib.get("generic/dimmer").expect("gradateur");
        assert_eq!(dim.channels[0].attr, Attr::Dimmer);

        let wash = lib.get("generic/wash-rgbwa-uv").expect("wash OFL");
        assert_eq!(wash.manufacturer, "Generic");
        let (_, m8) = wash.mode("8 canaux").unwrap();
        let attrs: Vec<Attr> = m8.channels.iter().map(|&c| wash.channels[c].attr).collect();
        use Attr::*;
        assert_eq!(attrs, vec![Dimmer, Red, Green, Blue, White, Amber, Uv, Shutter]);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Wash RGBWA+UV"), "wash-rgbwa-uv");
        assert_eq!(title("american-dj"), "American Dj");
    }
}
