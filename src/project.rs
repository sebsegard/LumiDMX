//! Projets : fichiers de show nommés dans `data/projects/`, plus une sauvegarde
//! automatique de secours (`data/autosave.json`) qui permet de reprendre exactement
//! là où on en était, même sans avoir enregistré.
//!
//! Format : JSON lisible, enveloppe [`ProjectFile`] (`format`, `version`, nom, `dirty`) autour du
//! [`Show`]. La sauvegarde automatique a le même format : elle retient aussi le nom du projet
//! ouvert et s'il avait des modifications non enregistrées, ce qui permet au moteur, au
//! démarrage, de rouvrir le même projet dans le même état. Le moteur la réécrit après chaque
//! modification du show.
//!
//! Toutes les écritures passent par [`write`] (atomique) : une coupure de courant pendant
//! l'enregistrement laisse l'ancien fichier intact au lieu d'un fichier tronqué.

use crate::show::Show;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Signature du format (champ `format`), pour refuser un JSON qui n'est pas un projet.
pub const FORMAT: &str = "lumidmx";
/// Version du format. Les évolutions passent par des champs `#[serde(default)]` dans `Show`,
/// ce qui garde les anciens fichiers lisibles sans changer ce numéro.
pub const VERSION: u32 = 1;

/// Contenu d'un fichier de projet (ou de la sauvegarde automatique).
#[derive(Serialize, Deserialize)]
pub struct ProjectFile {
    pub format: String,
    pub version: u32,
    /// Nom du projet ouvert (None : projet sans nom, jamais enregistré).
    #[serde(default)]
    pub name: Option<String>,
    /// Utilisé seulement par la sauvegarde automatique : modifications non enregistrées.
    #[serde(default)]
    pub dirty: bool,
    pub show: Show,
}

/// Entrée de la liste des projets envoyée à l'interface.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub name: String,
    /// Date de dernière modification (secondes Unix).
    pub modified: u64,
    pub fixtures: usize,
}

/// Dossier des projets (`data/projects/`).
pub fn dir(data: &Path) -> PathBuf {
    data.join("projects")
}

/// Fichier d'un projet : `data/projects/<nom>.json` (nom déjà validé par [`safe_name`]).
pub fn path(data: &Path, name: &str) -> PathBuf {
    dir(data).join(format!("{name}.json"))
}

/// Nom de projet utilisable comme nom de fichier.
/// Liste blanche de caractères (pas de « / », « \ », « : »…) et pas de point initial : le nom
/// ne peut ni sortir de `data/projects/` (« ../ ») ni créer de fichier caché.
pub fn safe_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("nom de projet vide".into());
    }
    if n.chars().count() > 80 {
        return Err("nom de projet trop long (80 caractères maximum)".into());
    }
    if n.starts_with('.') || n.chars().any(|c| !(c.is_alphanumeric() || " -_.()'&+,".contains(c))) {
        return Err("caractères autorisés : lettres, chiffres, espace et - _ . ( ) ' & + ,".into());
    }
    Ok(n.to_string())
}

/// Remplace les caractères interdits par « - » (pour un nom venant d'un fichier importé).
pub fn sanitize(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_.()'&+,".contains(c) { c } else { '-' })
        .take(80)
        .collect();
    s.trim_start_matches('.').trim().to_string()
}

/// Lit un projet ; accepte aussi un ancien `show.json` (show seul).
pub fn parse(text: &str) -> Result<ProjectFile, String> {
    if let Ok(p) = serde_json::from_str::<ProjectFile>(text) {
        if p.format != FORMAT {
            return Err(format!("format inconnu : {}", p.format));
        }
        return Ok(p);
    }
    // Ancien format (show seul) : considéré comme non enregistré sous le nouveau format.
    let show: Show = serde_json::from_str(text).map_err(|e| format!("fichier de projet invalide : {e}"))?;
    Ok(ProjectFile { format: FORMAT.into(), version: VERSION, name: None, dirty: true, show })
}

/// Lit et normalise un fichier de projet (`Show::normalize` : données incohérentes corrigées).
pub fn read(path: &Path) -> Result<ProjectFile, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{} : {e}", path.display()))?;
    let mut p = parse(&text)?;
    p.show.normalize();
    Ok(p)
}

/// Sérialise un projet en JSON indenté (aussi utilisé pour l'export / téléchargement).
pub fn to_json(name: Option<&str>, dirty: bool, show: &Show) -> String {
    let file = ProjectFile {
        format: FORMAT.into(),
        version: VERSION,
        name: name.map(String::from),
        dirty,
        show: show.clone(),
    };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// Écriture atomique (fichier temporaire puis renommage).
/// Le renommage remplace la cible d'un seul coup : un lecteur voit soit l'ancien fichier
/// complet, soit le nouveau, jamais un fichier à moitié écrit.
pub fn write(path: &Path, name: Option<&str>, dirty: bool, show: &Show) -> Result<(), String> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, to_json(name, dirty, show)).map_err(|e| format!("écriture impossible : {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("écriture impossible : {e}"))
}

/// Projets de `data/projects/`, du plus récemment modifié au plus ancien. Chaque fichier est
/// lu pour compter ses fixtures (un fichier illisible apparaît avec 0 fixture).
pub fn list(data: &Path) -> Vec<ProjectInfo> {
    let mut out: Vec<ProjectInfo> = fs::read_dir(dir(data))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension()? != "json" {
                        return None;
                    }
                    let name = p.file_stem()?.to_string_lossy().into_owned();
                    let modified = e
                        .metadata()
                        .ok()?
                        .modified()
                        .ok()?
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let fixtures = read(&p).map(|f| f.show.fixtures.len()).unwrap_or(0);
                    Some(ProjectInfo { name, modified, fixtures })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

/// Nom libre dérivé d'un nom souhaité : « Concert », « Concert (2) », …
pub fn unique_name(data: &Path, wanted: &str) -> String {
    if !path(data, wanted).exists() {
        return wanted.to_string();
    }
    (2..)
        .map(|i| format!("{wanted} ({i})"))
        .find(|n| !path(data, n).exists())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(safe_name("  Concert été 2027 ").unwrap(), "Concert été 2027");
        assert!(safe_name("").is_err());
        assert!(safe_name("../etc").is_err());
        assert!(safe_name("a/b").is_err());
        assert!(safe_name(".cache").is_err());
    }

    #[test]
    fn legacy_show() {
        let p = parse(r#"{"fixtures":[],"groups":[],"next_id":3}"#).unwrap();
        assert!(p.dirty);
        assert_eq!(p.show.next_id, 3);
    }
}
