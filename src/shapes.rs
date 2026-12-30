//! Formes 3D ajoutées par l'utilisateur : nouveaux types d'éléments du plateau, sans toucher au code.
//!
//! Dossier `data/shapes/` (propre au PC, commun à tous les projets). Une forme = `<kind>.json`
//! ([`Shape`] : nom, groupe, taille par défaut) avec, au choix :
//! - `<kind>.glb` : modèle glTF binaire, exporté de Blender ou téléchargé ;
//! - `parts` : une recette, assemblage de formes simples (c'est ce qu'écrit un assistant IA).
//!
//! Le moteur stocke, valide et sert ces fichiers ; l'affichage est fait par l'interface
//! (web/src/lib/viz/userShapes.ts). Un élément du plateau y fait référence par `StageObject::kind`.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Préfixe des types de l'utilisateur : aucun type intégré ne commence par « x ».
pub const PREFIX: char = 'x';
/// Nombre maximal de pièces d'une recette.
pub const MAX_PARTS: usize = 200;
/// Taille maximale d'un modèle importé.
pub const MAX_BYTES: usize = 40 * 1024 * 1024;

/// Pièce de base d'une recette.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Form {
    Box,
    /// Axe vertical (y) ; `taper` rétrécit le haut.
    Cylinder,
    /// Pointe en haut.
    Cone,
    Sphere,
    /// Anneau à plat (axe y) : sa hauteur est l'épaisseur du boudin.
    Torus,
    /// Personne debout.
    Person,
    /// Personne assise sur une chaise, face au public.
    Seated,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub form: Form,
    /// Centre de la pièce (m), depuis le centre de la base de la forme ; y vers le haut, z vers le public.
    pub pos: [f32; 3],
    /// Largeur, hauteur, profondeur (m), avant rotation.
    pub size: [f32; 3],
    /// Rotation en degrés (x, y, z).
    #[serde(default)]
    pub rot: [f32; 3],
    /// « #rrggbb » ; None : couleur de l'élément, réglable sur le plateau.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Aspect métallique.
    #[serde(default)]
    pub metal: bool,
    /// Cylindre : diamètre du haut par rapport au bas (0..1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Shape {
    /// Identifiant (`StageObject::kind`), déduit du nom.
    #[serde(default)]
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub group: String,
    /// Dimensions par défaut (m) ; l'élément peut ensuite être étiré.
    pub size: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Recette ; vide pour un modèle .glb.
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Affichée depuis `<kind>.glb`.
    #[serde(default)]
    pub model: bool,
    /// Change à chaque enregistrement : l'interface recharge alors le modèle.
    #[serde(default)]
    pub rev: u64,
}

fn color_ok(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

/// Identifiant d'une forme d'après son nom : « Harpe d'orchestre » → « xharpedorchestre ».
pub fn kind_of(label: &str) -> String {
    let low = label.to_lowercase();
    let plain = low.chars().filter_map(|c| match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' => Some('a'),
        'é' | 'è' | 'ê' | 'ë' => Some('e'),
        'î' | 'ï' | 'í' => Some('i'),
        'ô' | 'ö' | 'ó' | 'õ' => Some('o'),
        'ù' | 'û' | 'ü' | 'ú' => Some('u'),
        'ç' => Some('c'),
        'ñ' => Some('n'),
        c if c.is_ascii_alphanumeric() => Some(c),
        _ => None,
    });
    std::iter::once(PREFIX).chain(plain.take(23)).collect()
}

/// Identifiant utilisable comme nom de fichier (pas de chemin possible).
pub fn kind_ok(kind: &str) -> bool {
    kind.len() > 1 && kind.len() <= 24 && kind.starts_with(PREFIX) && kind.chars().all(|c| c.is_ascii_alphanumeric())
}

impl Shape {
    /// Vérifie et complète une forme reçue (interface, fichier, assistant IA).
    pub fn validate(&mut self) -> Result<(), String> {
        self.label = self.label.trim().chars().take(60).collect();
        self.kind = kind_of(&self.label);
        if !kind_ok(&self.kind) {
            return Err("nom de la forme manquant (au moins une lettre ou un chiffre)".into());
        }
        self.group = self.group.trim().chars().take(40).collect();
        if self.group.is_empty() {
            self.group = "Mes formes".into();
        }
        if !self.size.iter().all(|x| x.is_finite() && (0.01..=200.0).contains(x)) {
            return Err("dimensions : trois valeurs entre 0,01 et 200 m (largeur, hauteur, profondeur)".into());
        }
        if self.color.as_ref().is_some_and(|c| !color_ok(c)) {
            return Err("couleur : « #rrggbb » attendu".into());
        }
        if self.parts.len() > MAX_PARTS {
            return Err(format!("{MAX_PARTS} pièces au plus ({} données)", self.parts.len()));
        }
        for (i, p) in self.parts.iter().enumerate() {
            let bad = |what: &str| Err(format!("pièce {} : {what}", i + 1));
            if !p.size.iter().all(|x| x.is_finite() && (0.001..=200.0).contains(x)) {
                return bad("« size » entre 0,001 et 200 m");
            }
            if !p.pos.iter().chain(&p.rot).all(|x| x.is_finite() && x.abs() <= 1000.0) {
                return bad("« pos » ou « rot » hors limites");
            }
            if p.color.as_ref().is_some_and(|c| !color_ok(c)) {
                return bad("couleur « #rrggbb » attendue");
            }
            if p.taper.is_some_and(|t| !(0.0..=1.0).contains(&t)) {
                return bad("« taper » entre 0 et 1");
            }
        }
        Ok(())
    }
}

/// Vérifie qu'un fichier est un modèle .glb autonome et lisible par l'interface.
pub fn check_glb(data: &[u8]) -> Result<(), String> {
    if data.len() > MAX_BYTES {
        return Err(format!("modèle trop lourd ({} Mo maximum)", MAX_BYTES / 1024 / 1024));
    }
    let word = |i: usize| data.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if data.get(..4) != Some(b"glTF") {
        return Err("fichier .glb attendu (glTF binaire ; dans Blender : Exporter → glTF 2.0, format « glTF binaire »)".into());
    }
    if word(4) != Some(2) || word(8).map(|n| n as usize) != Some(data.len()) || data.get(16..20) != Some(b"JSON") {
        return Err("fichier .glb abîmé ou d'une ancienne version (glTF 2.0 attendu)".into());
    }
    let end = 20 + word(12).unwrap_or(0) as usize;
    let json: serde_json::Value = data.get(20..end).and_then(|b| serde_json::from_slice(b).ok()).ok_or("fichier .glb illisible")?;
    let items = |k: &str| json[k].as_array().cloned().unwrap_or_default();
    if items("meshes").is_empty() {
        return Err("ce modèle ne contient aucune forme".into());
    }
    if items("buffers").iter().chain(&items("images")).any(|x| x["uri"].as_str().is_some_and(|u| !u.starts_with("data:"))) {
        return Err("ce modèle dépend d'autres fichiers : l'exporter en un seul fichier .glb".into());
    }
    let packed: Vec<String> = items("extensionsRequired")
        .iter()
        .filter_map(|x| x.as_str())
        .filter(|x| ["KHR_draco_mesh_compression", "EXT_meshopt_compression", "KHR_texture_basisu"].contains(x))
        .map(String::from)
        .collect();
    if !packed.is_empty() {
        return Err(format!("modèle compressé ({}) : l'exporter sans compression", packed.join(", ")));
    }
    Ok(())
}

pub fn dir(data: &Path) -> PathBuf {
    data.join("shapes")
}

/// Formes du dossier, par nom ; un fichier illisible est ignoré (et signalé dans le journal).
pub fn load(data: &Path) -> Vec<Shape> {
    let dir = dir(data);
    let mut out: Vec<Shape> = vec![];
    for p in fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
        if p.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let read = fs::read(&p).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<Shape>(&b).map_err(|e| e.to_string()));
        match read.and_then(|mut s| s.validate().map(|_| s)) {
            Ok(mut s) => {
                s.model = dir.join(format!("{}.glb", s.kind)).exists();
                if !out.iter().any(|x| x.kind == s.kind) && (s.model || !s.parts.is_empty()) {
                    out.push(s);
                }
            }
            Err(e) => tracing::warn!("forme 3D ignorée ({}) : {e}", p.display()),
        }
    }
    sort(&mut out);
    out
}

pub fn sort(list: &mut [Shape]) {
    list.sort_by_key(|s| s.label.to_lowercase());
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data).and_then(|_| fs::rename(&tmp, path)).map_err(|e| format!("écriture impossible : {e}"))
}

/// Enregistre une forme déjà validée ; `glb` : modèle, sinon la recette `parts`.
pub fn save(data: &Path, shape: &Shape, glb: Option<&[u8]>) -> Result<(), String> {
    let dir = dir(data);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let model = dir.join(format!("{}.glb", shape.kind));
    match glb {
        Some(b) => write(&model, b)?,
        None if model.exists() => fs::remove_file(&model).map_err(|e| e.to_string())?,
        None => {}
    }
    write(&dir.join(format!("{}.json", shape.kind)), &serde_json::to_vec_pretty(shape).map_err(|e| e.to_string())?)
}

pub fn remove(data: &Path, kind: &str) -> Result<(), String> {
    for ext in ["json", "glb"] {
        let p = dir(data).join(format!("{kind}.{ext}"));
        if p.exists() {
            fs::remove_file(p).map_err(|e| format!("suppression impossible : {e}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Fichier .glb minimal dont le bloc JSON est donné.
    pub fn glb(json: &str) -> Vec<u8> {
        let mut j = json.as_bytes().to_vec();
        while j.len() % 4 != 0 {
            j.push(b' ');
        }
        let mut v = b"glTF".to_vec();
        v.extend(2u32.to_le_bytes());
        v.extend((20 + j.len() as u32).to_le_bytes());
        v.extend((j.len() as u32).to_le_bytes());
        v.extend(b"JSON");
        v.extend(j);
        v
    }

    #[test]
    fn names_and_validation() {
        assert_eq!(kind_of("Harpe d'été"), "xharpedete");
        assert!(kind_ok("xharpe") && !kind_ok("x") && !kind_ok("deck") && !kind_ok("x../a"));
        let mut s: Shape = serde_json::from_str(r##"{"label":" Harpe ","size":[0.6,1.8,1],"parts":[{"form":"box","pos":[0,1,0],"size":[0.1,2,0.1],"color":"#aa8800"}]}"##).unwrap();
        s.validate().unwrap();
        assert_eq!((s.kind.as_str(), s.group.as_str()), ("xharpe", "Mes formes"));
        s.parts[0].size[0] = f32::NAN;
        assert!(s.validate().unwrap_err().contains("pièce 1"));
        s.label = "!!!".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn glb_checks() {
        assert!(check_glb(&glb(r#"{"meshes":[{}]}"#)).is_ok());
        assert!(check_glb(b"PK..").unwrap_err().contains(".glb attendu"));
        assert!(check_glb(&glb(r#"{"meshes":[]}"#)).is_err());
        assert!(check_glb(&glb(r#"{"meshes":[{}],"buffers":[{"uri":"a.bin"}]}"#)).unwrap_err().contains("autres fichiers"));
        assert!(check_glb(&glb(r#"{"meshes":[{}],"extensionsRequired":["KHR_draco_mesh_compression"]}"#)).unwrap_err().contains("sans compression"));
        let mut cut = glb(r#"{"meshes":[{}]}"#);
        cut.pop();
        assert!(check_glb(&cut).unwrap_err().contains("abîmé"));
    }
}
