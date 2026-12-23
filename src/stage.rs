//! Plateau 3D (visualiseur) : salle, éléments de décor et position des projecteurs.
//! Enregistré dans le projet ; l'interface le modifie en bloc (commande StageSet).
//!
//! Le moteur ne fait que stocker et valider ces données : tout le rendu 3D (faisceaux, fumée,
//! projections) est calculé dans le navigateur, à partir du plateau et des valeurs DMX envoyées.
//! Repère : mètres, x = largeur, y = hauteur, z = profondeur (vers le public) ; angles en degrés.

use serde::{Deserialize, Serialize};

/// Nombre maximal d'éléments de décor.
pub const MAX_OBJECTS: usize = 2000;

/// Vecteur borné à `lo..hi` ; une composante non finie (NaN, ∞) devient 0.
fn v3(v: [f32; 3], lo: f32, hi: f32) -> [f32; 3] {
    v.map(|x| if x.is_finite() { x.clamp(lo, hi) } else { 0.0 })
}

/// Élément de décor : praticable, structure, pied, public, instrument…
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StageObject {
    pub id: u32,
    /// Type d'élément (« deck », « truss », « person », « crowd »…), interprété par l'interface.
    pub kind: String,
    #[serde(default)]
    pub name: String,
    /// Position en mètres : x (largeur), y (hauteur), z (profondeur, vers le public).
    pub pos: [f32; 3],
    /// Rotation en degrés (x, y, z).
    #[serde(default)]
    pub rot: [f32; 3],
    /// Dimensions en mètres (sens selon le type).
    pub size: [f32; 3],
    /// Couleur « #rrggbb » (None : couleur par défaut du type).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Projecteur du patch placé sur le plateau.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FixturePlace {
    /// Id de la fixture patchée (`show::Patched::id`) ; une fixture non placée n'apparaît pas en 3D.
    pub fixture: u32,
    /// Position en mètres (même repère que les objets).
    pub pos: [f32; 3],
    /// Rotation en degrés ; sans rotation, le faisceau (pan / tilt au centre) part vers le haut.
    #[serde(default)]
    pub rot: [f32; 3],
    /// Angle de faisceau en degrés (None : valeur par défaut selon le type).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beam: Option<f32>,
    /// Flux lumineux en lumens (None : valeur par défaut selon le type).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lumens: Option<f32>,
}

/// Plateau complet (champ `Show::stage`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Stage {
    /// Salle : largeur, profondeur, hauteur (m).
    pub room: [f32; 3],
    /// Densité de fumée 0..1.
    pub haze: f32,
    #[serde(default)]
    pub objects: Vec<StageObject>,
    /// Placement des projecteurs (au plus un par fixture patchée).
    #[serde(default)]
    pub fixtures: Vec<FixturePlace>,
    /// Dernier id d'objet de décor attribué (les ids sont créés par l'interface).
    #[serde(default)]
    pub next_id: u32,
}

impl Default for Stage {
    fn default() -> Self {
        Self { room: [10.0, 20.0, 6.0], haze: 0.35, objects: vec![], fixtures: vec![], next_id: 0 }
    }
}

impl Stage {
    /// Bornes raisonnables, identifiants uniques, projecteurs encore patchés.
    /// Appelée à la lecture d'un projet et à chaque StageSet : les données viennent du navigateur
    /// (ou d'un fichier) et ne sont jamais prises telles quelles.
    pub fn sanitize(&mut self, patched: &[u32]) {
        self.room = [self.room[0].clamp(2.0, 200.0), self.room[1].clamp(2.0, 200.0), self.room[2].clamp(2.0, 50.0)];
        self.haze = if self.haze.is_finite() { self.haze.clamp(0.0, 1.0) } else { 0.0 };
        self.objects.truncate(MAX_OBJECTS);
        let mut seen = std::collections::HashSet::new();
        self.objects.retain(|o| seen.insert(o.id));
        for o in &mut self.objects {
            // Type réduit à un identifiant alphanumérique ; couleur acceptée seulement en « #rrggbb ».
            o.kind = o.kind.chars().filter(|c| c.is_ascii_alphanumeric()).take(24).collect();
            o.name = o.name.chars().take(60).collect();
            o.pos = v3(o.pos, -500.0, 500.0);
            o.rot = v3(o.rot, -720.0, 720.0);
            o.size = v3(o.size, 0.01, 200.0);
            o.color = o.color.take().filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()));
        }
        self.objects.retain(|o| !o.kind.is_empty());
        let mut seen = std::collections::HashSet::new();
        self.fixtures.retain(|f| patched.contains(&f.fixture) && seen.insert(f.fixture));
        for f in &mut self.fixtures {
            f.pos = v3(f.pos, -500.0, 500.0);
            f.rot = v3(f.rot, -720.0, 720.0);
            f.beam = f.beam.filter(|b| b.is_finite()).map(|b| b.clamp(1.0, 120.0));
            f.lumens = f.lumens.filter(|l| l.is_finite()).map(|l| l.clamp(10.0, 200_000.0));
        }
        let max = self.objects.iter().map(|o| o.id).max().unwrap_or(0);
        self.next_id = self.next_id.max(max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize() {
        let mut s = Stage::default();
        s.room = [1.0, 1000.0, f32::NAN.max(3.0)];
        s.objects.push(StageObject { id: 5, kind: "deck<>".into(), name: "".into(), pos: [0.0, f32::NAN, 1.0], rot: [0.0; 3], size: [6.0, 1.0, 4.0], color: Some("rouge".into()) });
        s.objects.push(StageObject { id: 5, kind: "truss".into(), name: "".into(), pos: [0.0; 3], rot: [0.0; 3], size: [1.0; 3], color: None });
        s.fixtures.push(FixturePlace { fixture: 1, pos: [0.0; 3], rot: [0.0; 3], beam: Some(500.0), lumens: None });
        s.fixtures.push(FixturePlace { fixture: 9, pos: [0.0; 3], rot: [0.0; 3], beam: None, lumens: None });
        s.sanitize(&[1, 2]);
        assert_eq!(s.room, [2.0, 200.0, 3.0]);
        assert_eq!(s.objects.len(), 1);
        assert_eq!(s.objects[0].kind, "deck");
        assert_eq!(s.objects[0].pos[1], 0.0);
        assert_eq!(s.objects[0].color, None);
        assert_eq!(s.fixtures.len(), 1);
        assert_eq!(s.fixtures[0].beam, Some(120.0));
        assert_eq!(s.next_id, 5);
    }
}
