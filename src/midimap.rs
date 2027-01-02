//! Mappings MIDI : commande (CC ou note, canal, numéro) d'un contrôleur → action de la console.
//! Enregistrés dans le projet (ils visent ses scènes, groupes et effets). Les anciennes versions
//! les gardaient dans `data/midi.json`, commun à tous les projets : ce fichier est migré une fois
//! dans les projets au démarrage puis renommé `midi.json.bak` (voir engine.rs).
//!
//! Une même commande peut déclencher plusieurs actions, et un même contrôleur peut être identifié
//! de façon stable grâce à son nom normalisé (les noms de ports diffèrent selon le système).
//! Les raccourcis clavier de l'interface réutilisent exactement les mêmes actions (`KeyMap`).
//! Ce module ne fait que décrire et (dé)coder : l'exécution des actions est dans le moteur.

use crate::fx::FxCategory;
use crate::show::Target;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

/// Type de message MIDI pris en charge : Control Change (faders, potards) ou Note (pads, boutons).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MsgKind {
    Cc,
    Note,
}

/// Action déclenchée par une commande MIDI. Les index de playback sont relatifs à la page MIDI
/// courante : emplacement = page × (lignes × colonnes de la page Live) + index.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum MidiAction {
    PlaybackLevel { index: usize },
    PlaybackGo { index: usize },
    PlaybackFlash { index: usize },
    PlaybackNext { index: usize },
    Master,
    Blackout,
    Tap,
    PageNext,
    PagePrev,
    FxToggle { category: FxCategory, slot: u8 },
    FxLevel { category: FxCategory, slot: u8 },
    FxAllOff,
    ReleaseAll,
    /// GO d'une scène ou d'un chaser (placé sur le premier emplacement libre s'il n'est sur aucun).
    TargetGo { target: Target },
    /// Lance les playbacks mis en attente dans le Live, et éteint les autres.
    ArmedGo,
    /// Flash d'une scène ou d'un chaser (tant que la commande est appuyée).
    TargetFlash { target: Target },
    /// Valeur directe d'un ou plusieurs canaux DMX (adresses 1..512), comme les faders de la vue Canaux.
    DmxChannels { channels: Vec<u16> },
    /// Niveau direct des canaux dimmer des fixtures d'un groupe (HTP avec le reste).
    GroupDimmer { group: u32 },
    /// Master de groupe : proportion de l'intensité des fixtures du groupe (100 % par défaut).
    GroupMaster { group: u32 },
    /// Bouton rapide (Strobe, Magic, Blinder), maintenu ou bascule selon son réglage.
    Quick { kind: crate::show::QuickKind },
    /// Timeline : lecture / pause de la timeline choisie.
    TimelinePlay,
    /// Timeline : arrêt et retour au début.
    TimelineStop,
    /// Reset : tout arrêter et jouer la scène de départ du projet.
    Reset,
    /// Liste de cues : cue précédente (le GO passe par `TargetGo`).
    CueBack { target: Target },
    /// Enchaînement : morceau suivant (lancé aussitôt).
    SetlistNext,
    /// Machines à fumée : marche / arrêt de toutes.
    AtmosRun,
    /// Machines à fumée : jet manuel de toutes (sa durée est réglée par machine).
    AtmosJet,
}

/// Un mapping : la commande (contrôleur, type, canal, numéro) et l'action qu'elle déclenche.
/// La valeur reçue (0..127) sert de niveau pour les actions continues (faders) ; pour les
/// actions de type bouton, « appuyé » = CC > 63 ou note de vélocité non nulle (voir `Engine::midi_in`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiMap {
    pub id: u32,
    /// Nom normalisé du contrôleur (ex. « bcf2000 ») ; vide = n'importe lequel (pas de retour d'état).
    pub device: String,
    pub kind: MsgKind,
    /// Canal MIDI 0..15 (affiché 1..16).
    pub channel: u8,
    pub number: u8,
    pub action: MidiAction,
}

/// Message reçu (pour le moniteur et l'apprentissage).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiMsg {
    pub device: String,
    pub kind: MsgKind,
    pub channel: u8,
    pub number: u8,
    /// Valeur du CC, ou vélocité de la note (0 = relâchée).
    pub value: u8,
}

/// Raccourci clavier : touche (valeur `KeyboardEvent.key`, lettres en majuscules) → action.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyMap {
    pub id: u32,
    pub key: String,
    pub action: MidiAction,
}

/// Mappings MIDI et raccourcis clavier d'un projet. `next_id` est commun aux deux listes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MidiConfig {
    #[serde(default)]
    pub maps: Vec<MidiMap>,
    /// Raccourcis clavier (mêmes actions que le MIDI).
    #[serde(default)]
    pub keys: Vec<KeyMap>,
    #[serde(default)]
    pub next_id: u32,
}

impl MidiConfig {
    /// Lecture d'un fichier au format de `MidiConfig` (sert à la migration de l'ancien `midi.json`).
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Ancien format (un fichier commun) : sert seulement aux tests de migration.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self).unwrap_or_default()).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    /// Ajoute une action à une commande (une commande peut en avoir plusieurs ; pas de doublon).
    pub fn set(&mut self, device: &str, kind: MsgKind, channel: u8, number: u8, action: MidiAction) -> u32 {
        if let Some(m) = self
            .maps
            .iter()
            .find(|m| m.device == device && m.kind == kind && m.channel == channel && m.number == number && m.action == action)
        {
            return m.id;
        }
        self.next_id += 1;
        let id = self.next_id;
        self.maps.push(MidiMap { id, device: device.to_string(), kind, channel, number, action });
        id
    }

    /// Ajoute une action à une touche (pas de doublon).
    pub fn set_key(&mut self, key: &str, action: MidiAction) -> Result<u32, String> {
        let key = key.trim();
        if key.is_empty() || key.chars().count() > 20 {
            return Err("touche invalide".into());
        }
        if let Some(k) = self.keys.iter().find(|k| k.key == key && k.action == action) {
            return Ok(k.id);
        }
        self.next_id += 1;
        let id = self.next_id;
        self.keys.push(KeyMap { id, key: key.to_string(), action });
        Ok(id)
    }
}

/// Nom de port → nom de contrôleur normalisé, identique en entrée et en sortie. C'est la clé qui
/// relie un mapping (champ `device`) au port d'entrée qui l'a reçu et au port de sortie du retour :
/// « BCF2000 » / « MIDIIN2 (BCF2000) » (Windows) / « BCF2000:BCF2000 MIDI 1 24:0 » (Linux) → « bcf2000 ».
pub fn normalize(port: &str) -> String {
    let l = port.trim().to_lowercase();
    let inner = match (l.find('('), l.rfind(')')) {
        (Some(a), Some(b)) if a < b && (l.starts_with("midiin") || l.starts_with("midiout")) => l[a + 1..b].to_string(),
        _ => l.split(':').next().unwrap_or(&l).to_string(),
    };
    inner.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Décode un message de canal : (type, canal, numéro, valeur). Les autres messages sont ignorés.
/// Octet de statut : 4 bits de poids fort = type (0x9 Note On, 0x8 Note Off, 0xB CC), 4 bits de
/// poids faible = canal. Note Off est ramené à une Note de vélocité 0 (convention MIDI courante).
pub fn parse(bytes: &[u8]) -> Option<(MsgKind, u8, u8, u8)> {
    let (&status, rest) = bytes.split_first()?;
    let ch = status & 0x0f;
    match (status & 0xf0, rest) {
        (0x90, [n, v, ..]) => Some((MsgKind::Note, ch, *n, *v)),
        (0x80, [n, _, ..]) => Some((MsgKind::Note, ch, *n, 0)),
        (0xb0, [n, v, ..]) => Some((MsgKind::Cc, ch, *n, *v)),
        _ => None,
    }
}

/// Message de retour d'état (LED, faders motorisés) : la même commande que celle du mapping,
/// renvoyée au contrôleur avec la valeur courante (Note Off pour une LED éteinte).
pub fn encode(kind: MsgKind, channel: u8, number: u8, value: u8) -> Vec<u8> {
    match kind {
        MsgKind::Cc => vec![0xb0 | (channel & 0x0f), number & 0x7f, value & 0x7f],
        MsgKind::Note if value > 0 => vec![0x90 | (channel & 0x0f), number & 0x7f, value & 0x7f],
        MsgKind::Note => vec![0x80 | (channel & 0x0f), number & 0x7f, 0],
    }
}

/// Modèles de départ, à vérifier avec le moniteur MIDI (les réglages d'usine varient selon les presets).
/// Renvoie des mappings prêts à ajouter au projet pour un contrôleur connu (« bcf2000 », « mpd218 »).
pub fn template(name: &str) -> Option<Vec<(String, MsgKind, u8, u8, MidiAction)>> {
    use FxCategory::*;
    use MidiAction::*;
    let mut v = Vec::new();
    match name {
        // Behringer BCF2000, preset d'usine 1 (canal 1) : faders CC 81-88, boutons du haut CC 65-72
        // et 73-80, encodeurs CC 1-8, poussoirs des encodeurs CC 33-40.
        "bcf2000" => {
            let d = "bcf2000".to_string();
            for i in 0..8u8 {
                v.push((d.clone(), MsgKind::Cc, 0, 81 + i, PlaybackLevel { index: i as usize }));
                v.push((d.clone(), MsgKind::Cc, 0, 65 + i, PlaybackGo { index: i as usize }));
                v.push((d.clone(), MsgKind::Cc, 0, 73 + i, PlaybackFlash { index: i as usize }));
            }
            v.push((d.clone(), MsgKind::Cc, 0, 1, Master));
            v.push((d.clone(), MsgKind::Cc, 0, 2, FxLevel { category: Move, slot: 0 }));
            v.push((d.clone(), MsgKind::Cc, 0, 3, FxLevel { category: Beam, slot: 0 }));
            v.push((d.clone(), MsgKind::Cc, 0, 4, FxLevel { category: Color, slot: 0 }));
            v.push((d.clone(), MsgKind::Cc, 0, 33, Blackout));
            v.push((d.clone(), MsgKind::Cc, 0, 34, FxToggle { category: Move, slot: 0 }));
            v.push((d.clone(), MsgKind::Cc, 0, 35, FxToggle { category: Beam, slot: 0 }));
            v.push((d.clone(), MsgKind::Cc, 0, 36, FxToggle { category: Color, slot: 0 }));
            v.push((d.clone(), MsgKind::Cc, 0, 37, Tap));
            v.push((d.clone(), MsgKind::Cc, 0, 38, ReleaseAll));
            v.push((d.clone(), MsgKind::Cc, 0, 39, PagePrev));
            v.push((d, MsgKind::Cc, 0, 40, PageNext));
        }
        // Akai MPD218, preset d'usine : pads notes 36-51 sur le canal 10, potards CC 3, 9, 12, 13, 14, 15.
        "mpd218" => {
            let d = "mpd218".to_string();
            for i in 0..12u8 {
                v.push((d.clone(), MsgKind::Note, 9, 36 + i, PlaybackGo { index: i as usize }));
            }
            v.push((d.clone(), MsgKind::Note, 9, 48, Tap));
            v.push((d.clone(), MsgKind::Note, 9, 49, Blackout));
            v.push((d.clone(), MsgKind::Note, 9, 50, PagePrev));
            v.push((d.clone(), MsgKind::Note, 9, 51, PageNext));
            v.push((d.clone(), MsgKind::Cc, 0, 3, Master));
            v.push((d.clone(), MsgKind::Cc, 0, 9, FxLevel { category: Move, slot: 0 }));
            v.push((d.clone(), MsgKind::Cc, 0, 12, FxLevel { category: Beam, slot: 0 }));
            v.push((d, MsgKind::Cc, 0, 13, FxLevel { category: Color, slot: 0 }));
        }
        _ => return None,
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_messages() {
        assert_eq!(normalize("BCF2000"), "bcf2000");
        assert_eq!(normalize("MIDIIN2 (BCF2000)"), "bcf2000");
        assert_eq!(normalize("MIDIOUT2 (BCF2000)"), "bcf2000");
        assert_eq!(normalize("BCF2000:BCF2000 MIDI 1 24:0"), "bcf2000");
        assert_eq!(normalize("MPD218"), "mpd218");
        assert_eq!(parse(&[0xb0, 81, 100]), Some((MsgKind::Cc, 0, 81, 100)));
        assert_eq!(parse(&[0x99, 36, 90]), Some((MsgKind::Note, 9, 36, 90)));
        assert_eq!(parse(&[0x89, 36, 64]), Some((MsgKind::Note, 9, 36, 0)));
        assert_eq!(parse(&[0xf8]), None);
        assert_eq!(encode(MsgKind::Cc, 0, 81, 127), vec![0xb0, 81, 127]);
        assert_eq!(encode(MsgKind::Note, 9, 36, 0), vec![0x89, 36, 0]);
        assert_eq!(template("bcf2000").unwrap().len(), 24 + 12);
    }

    #[test]
    fn several_actions_per_control() {
        let mut c = MidiConfig::default();
        c.set("bcf2000", MsgKind::Cc, 0, 81, MidiAction::Master);
        c.set("bcf2000", MsgKind::Cc, 0, 81, MidiAction::Tap);
        c.set("bcf2000", MsgKind::Cc, 0, 81, MidiAction::Tap); // doublon ignoré
        assert_eq!(c.maps.len(), 2);
        c.set_key("A", MidiAction::Tap).unwrap();
        c.set_key("A", MidiAction::Blackout).unwrap();
        c.set_key("A", MidiAction::Tap).unwrap();
        assert_eq!(c.keys.len(), 2);
        assert!(c.set_key("", MidiAction::Tap).is_err());
    }
}
