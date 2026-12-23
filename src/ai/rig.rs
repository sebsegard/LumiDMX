//! Description du matériel pour une IA, déduite des définitions de fixtures : aucun modèle n'est
//! codé en dur, tout se lit dans le patch de l'utilisateur.
//!
//! Pour chaque fixture : capacités en clair (intensité, mélange de couleurs ou roue avec la liste
//! de ses couleurs, gobos, prisme, pan / tilt et zone de sécurité, zoom, strobe, cellules) et un
//! **rôle** proposé (lyre spot, lyre wash, barre à cellules, PAR / wash fixe, blinder…). Les guides
//! de style raisonnent en rôles, ce qui les rend valables pour n'importe quel parc.

use crate::fixture::Attr;
use crate::show::{FixtureView, Group, NamedPosition};
use serde::Serialize;
use std::collections::BTreeMap;

/// Roue de gobos : nom du canal et emplacements (dans l'ordre des valeurs DMX).
#[derive(Serialize, Debug, Clone)]
pub struct GoboWheel {
    pub channel: String,
    pub slots: Vec<String>,
}

/// Capacités d'une fixture, en clair.
#[derive(Serialize, Debug, Clone, Default)]
pub struct Caps {
    /// Comment régler l'intensité : « dimmer », « couleurs » (pas de dimmer : on dose les
    /// émetteurs), « blancs ».
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intensity: Option<&'static str>,
    /// Émetteurs mélangés (rouge, vert, bleu, blanc, ambre, UV…).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub color_mix: Vec<&'static str>,
    /// Couleurs d'une roue (la plus proche est choisie pour une couleur demandée).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub color_wheel: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gobos: Vec<GoboWheel>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gobo_rotation: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub prism: bool,
    /// Amplitude en degrés (0 si inconnue) ; absent = pas de mouvement sur cet axe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pan: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub zoom: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub focus: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub frost: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strobe: bool,
    /// Nombre de cellules pilotables séparément (barres LED à pixels).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cells: Option<usize>,
}

/// Zone de sécurité pan / tilt (fractions 0..1 de la course).
#[derive(Serialize, Debug, Clone)]
pub struct Zone {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pan: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tilt: Option<[f64; 2]>,
}

/// Zone arrondie au millième (les valeurs f32 du projet donneraient 0.4000000059604645).
fn zone_r(r: Option<[f32; 2]>) -> Option<[f64; 2]> {
    r.map(|[a, b]| [(a as f64 * 1000.0).round() / 1000.0, (b as f64 * 1000.0).round() / 1000.0])
}

#[derive(Serialize, Debug, Clone)]
pub struct RigFixture {
    pub id: u32,
    pub name: String,
    pub model: String,
    pub mode: String,
    /// « univers.adresse » (univers à partir de 1).
    pub address: String,
    pub role: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    pub caps: Caps,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone: Option<Zone>,
    /// Définition introuvable dans la bibliothèque : la fixture n'émet rien.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct RigGroup {
    pub id: u32,
    pub name: String,
    pub fixtures: Vec<String>,
    /// Rôles présents dans le groupe.
    pub roles: Vec<&'static str>,
}

#[derive(Serialize, Debug, Clone)]
pub struct Rig {
    pub universes: u8,
    /// Nombre de fixtures par rôle.
    pub roles: BTreeMap<&'static str, usize>,
    pub groups: Vec<RigGroup>,
    pub fixtures: Vec<RigFixture>,
    /// Positions nommées du projet (« public »…) et réglage de chaque fixture.
    pub positions: Vec<RigPosition>,
    pub note: &'static str,
}

#[derive(Serialize, Debug, Clone)]
pub struct RigPosition {
    pub name: String,
    pub fixtures: Vec<RigPosFixture>,
}

#[derive(Serialize, Debug, Clone)]
pub struct RigPosFixture {
    pub fixture: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pan: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f64>,
}

fn color_name(a: Attr) -> Option<&'static str> {
    use Attr::*;
    Some(match a {
        Red => "rouge",
        Green => "vert",
        Blue => "bleu",
        White => "blanc",
        WarmWhite => "blanc chaud",
        ColdWhite => "blanc froid",
        Amber => "ambre",
        Uv => "UV",
        Lime => "lime",
        Indigo => "indigo",
        Cyan => "cyan",
        Magenta => "magenta",
        Yellow => "jaune",
        _ => return None,
    })
}

/// Capacités et rôle d'une fixture d'après les fonctions de ses canaux.
pub fn caps_and_role(f: &FixtureView) -> (Caps, &'static str) {
    let mut c = Caps::default();
    let main: Vec<_> = f.channels.iter().filter(|ch| !ch.fine).collect();
    let has = |a: Attr| main.iter().any(|ch| ch.attr == a);
    for ch in &main {
        if let Some(n) = color_name(ch.attr) {
            if !c.color_mix.contains(&n) {
                c.color_mix.push(n);
            }
        }
        match ch.attr {
            Attr::ColorWheel => {
                for k in &ch.caps {
                    if !c.color_wheel.contains(&k.name) {
                        c.color_wheel.push(k.name.clone());
                    }
                }
            }
            Attr::Gobo => c.gobos.push(GoboWheel { channel: ch.name.clone(), slots: ch.caps.iter().map(|k| k.name.clone()).collect() }),
            Attr::GoboRotation => c.gobo_rotation = true,
            Attr::Prism => c.prism = true,
            Attr::Zoom => c.zoom = true,
            Attr::Focus => c.focus = true,
            Attr::Frost => c.frost = true,
            Attr::Shutter => c.strobe = true,
            _ => {}
        }
    }
    if has(Attr::Pan) {
        c.pan = Some(f.pan_max.unwrap_or(0.0));
    }
    if has(Attr::Tilt) {
        c.tilt = Some(f.tilt_max.unwrap_or(0.0));
    }
    if f.heads.len() > 1 {
        c.cells = Some(f.heads.len());
    }
    let rgb = has(Attr::Red) && has(Attr::Green) && has(Attr::Blue) || has(Attr::Cyan) && has(Attr::Magenta) && has(Attr::Yellow);
    let whites_only = !rgb && (has(Attr::White) || has(Attr::WarmWhite) || has(Attr::ColdWhite)) && c.color_wheel.is_empty();
    c.intensity = if has(Attr::Dimmer) {
        Some("dimmer")
    } else if rgb || !c.color_mix.is_empty() {
        Some(if whites_only { "blancs" } else { "couleurs" })
    } else {
        None
    };
    let kind = f.kind.to_lowercase();
    let role = if kind.contains("laser") {
        "laser"
    } else if kind.contains("smoke") || kind.contains("hazer") || kind.contains("fumée") {
        "machine à fumée"
    } else if c.pan.is_some() && c.tilt.is_some() {
        if c.gobos.is_empty() { "lyre wash" } else { "lyre spot" }
    } else if c.cells.is_some() {
        if c.pan.is_some() || c.tilt.is_some() { "barre à cellules motorisée" } else { "barre à cellules" }
    } else if whites_only {
        // Avant le type déclaré : beaucoup de blinders sont rangés en « Strobe » dans QLC+.
        "blinder"
    } else if kind.contains("strobe") {
        "stroboscope"
    } else if rgb || !c.color_wheel.is_empty() || !c.color_mix.is_empty() {
        "PAR / wash fixe"
    } else if has(Attr::Dimmer) {
        "gradateur"
    } else {
        "autre"
    };
    (c, role)
}

/// Description complète du matériel.
pub fn describe(fixtures: &[FixtureView], groups: &[Group], universes: u8, positions: &[NamedPosition]) -> Rig {
    let name_of = |id: u32| fixtures.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_else(|| format!("#{id}"));
    let mut roles = BTreeMap::new();
    let mut role_of = BTreeMap::new();
    let list: Vec<RigFixture> = fixtures
        .iter()
        .map(|f| {
            let (caps, role) = caps_and_role(f);
            *roles.entry(role).or_insert(0) += 1;
            role_of.insert(f.id, role);
            let zone = (f.pan_range.is_some() || f.tilt_range.is_some()).then(|| Zone { pan: zone_r(f.pan_range), tilt: zone_r(f.tilt_range) });
            RigFixture {
                id: f.id,
                name: f.name.clone(),
                model: format!("{} {}", f.manufacturer, f.model),
                mode: f.mode.clone(),
                address: format!("{}.{}", f.universe as u16 + 1, f.address),
                role,
                groups: groups.iter().filter(|g| g.fixtures.contains(&f.id)).map(|g| g.name.clone()).collect(),
                caps,
                zone,
                missing: f.missing,
            }
        })
        .collect();
    let groups = groups
        .iter()
        .map(|g| {
            let mut rs: Vec<&'static str> = Vec::new();
            for id in &g.fixtures {
                if let Some(r) = role_of.get(id) {
                    if !rs.contains(r) {
                        rs.push(r);
                    }
                }
            }
            RigGroup { id: g.id, name: g.name.clone(), fixtures: g.fixtures.iter().map(|&id| name_of(id)).collect(), roles: rs }
        })
        .collect();
    let r = |v: Option<f32>| v.map(|x| (x as f64 * 1000.0).round() / 1000.0);
    let positions = positions
        .iter()
        .map(|p| RigPosition {
            name: p.name.clone(),
            fixtures: p.fixtures.iter().map(|(id, [pan, tilt])| RigPosFixture { fixture: name_of(*id), pan: r(*pan), tilt: r(*tilt) }).collect(),
        })
        .collect();
    Rig {
        universes,
        roles,
        groups,
        fixtures: list,
        positions,
        note: "Rôles déduits des définitions (à confirmer avec l'utilisateur). Positions pan / tilt : \
               fractions 0..1 de la zone de sécurité de chaque fixture ; le sens dépend de l'accrochage \
               (une lyre tête en bas inverse le tilt) : vérifier avec l'utilisateur avant de viser le public, \
               puis l'enregistrer avec save_position pour s'en servir par son nom.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Capability;
    use crate::show::ChannelView;

    fn ch(name: &str, attr: Attr, caps: &[&str]) -> ChannelView {
        ChannelView {
            name: name.into(),
            attr,
            fine: false,
            caps: caps.iter().enumerate().map(|(i, n)| Capability { min: i as u8 * 10, max: i as u8 * 10 + 9, name: (*n).into(), color: None, image: None }).collect(),
        }
    }

    fn fx(id: u32, name: &str, kind: &str, channels: Vec<ChannelView>, heads: usize) -> FixtureView {
        FixtureView {
            id,
            name: name.into(),
            def: "x/y".into(),
            manufacturer: "Fab".into(),
            model: "Modèle".into(),
            kind: kind.into(),
            mode: "m".into(),
            modes: vec!["m".into()],
            address: 1,
            universe: 0,
            footprint: channels.len(),
            missing: false,
            channels,
            pan_max: Some(540.0),
            tilt_max: Some(270.0),
            pan_range: None,
            tilt_range: Some([0.0, 0.5]),
            heads: (0..heads).map(|h| vec![h]).collect(),
            fx_pos: None,
        }
    }

    #[test]
    fn roles_from_capabilities() {
        use Attr::*;
        let spot = fx(1, "Spot 1", "Moving Head", vec![ch("Dim", Dimmer, &[]), ch("Pan", Pan, &[]), ch("Tilt", Tilt, &[]), ch("Roue", ColorWheel, &["Blanc", "Rouge"]), ch("Gobo", Gobo, &["Ouvert", "Étoile"])], 0);
        let wash = fx(2, "Wash 1", "Moving Head", vec![ch("Dim", Dimmer, &[]), ch("Pan", Pan, &[]), ch("Tilt", Tilt, &[]), ch("R", Red, &[]), ch("G", Green, &[]), ch("B", Blue, &[])], 0);
        let bar = fx(3, "Barre", "LED Bar (Pixels)", vec![ch("R", Red, &[]), ch("G", Green, &[]), ch("B", Blue, &[]), ch("Tilt", Tilt, &[])], 10);
        let par = fx(4, "PAR", "Color Changer", vec![ch("R", Red, &[]), ch("G", Green, &[]), ch("B", Blue, &[]), ch("Strobe", Shutter, &[])], 0);
        let blinder = fx(5, "Blinder", "Strobe", vec![ch("Dim", Dimmer, &[]), ch("Chaud", WarmWhite, &[]), ch("Froid", ColdWhite, &[])], 0);
        let dim = fx(6, "Gradateur", "Dimmer", vec![ch("Dim", Dimmer, &[])], 0);
        let all = [spot, wash, bar, par, blinder, dim];
        let roles: Vec<&str> = all.iter().map(|f| caps_and_role(f).1).collect();
        assert_eq!(roles, ["lyre spot", "lyre wash", "barre à cellules motorisée", "PAR / wash fixe", "blinder", "gradateur"]);
        let (c, _) = caps_and_role(&all[0]);
        assert_eq!(c.color_wheel, ["Blanc", "Rouge"]);
        assert_eq!(c.gobos[0].slots, ["Ouvert", "Étoile"]);
        assert_eq!(caps_and_role(&all[2]).0.intensity, Some("couleurs"));
        assert_eq!(caps_and_role(&all[2]).0.cells, Some(10));
        let pos = NamedPosition { name: "Public".into(), fixtures: [(1, [Some(0.5), Some(0.2)])].into_iter().collect() };
        let rig = describe(&all, &[Group { id: 9, name: "Lyres".into(), fixtures: vec![1, 2] }], 1, &[pos]);
        assert_eq!((rig.positions[0].fixtures[0].fixture.as_str(), rig.positions[0].fixtures[0].tilt), ("Spot 1", Some(0.2)));
        assert_eq!(rig.groups[0].roles, ["lyre spot", "lyre wash"]);
        assert_eq!(rig.fixtures[0].groups, ["Lyres"]);
        assert_eq!(rig.fixtures[0].address, "1.1");
        assert_eq!(rig.roles["lyre spot"], 1);
    }
}
