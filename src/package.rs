//! Paquet de projet (`.lumidmx`) : le projet et tout ce dont il a besoin sur un autre PC.
//!
//! C'est une archive zip ordinaire (renommer en `.zip` pour regarder dedans), sans compression :
//! l'essentiel du poids est du MP3, déjà compressé, et aucune dépendance n'est nécessaire.
//! - `projet.json` : le projet, au même format que dans `data/projects/` ;
//! - `fixtures/*.qxf` : définitions des appareils patchés, y compris celles intégrées à LumiDMX
//!   (l'autre PC peut avoir une version différente) ;
//! - `musiques/`, `gobos/`, `formes/` : musiques des timelines, images de gobos des fixtures
//!   ci-dessus, formes 3D posées sur le plateau.
//!
//! À l'import, tout est vérifié avant la première écriture. Ce qui est déjà identique sur ce PC est
//! laissé tel quel. Une musique différente mais de même nom est ajoutée à côté, sous un autre nom ;
//! une fixture, un gobo ou une forme différents sont communs à tous les projets de ce PC : c'est à
//! l'utilisateur de choisir ([`conflicts`]).

use crate::fixture::{qxf, EditDef, FixtureDef, Library};
use crate::project::{self, ProjectFile};
use crate::server::{audio_name, gobo_name};
use crate::shapes::{self, Shape};
use crate::show::Show;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

/// Extension des paquets.
pub const EXT: &str = "lumidmx";
/// Taille maximale d'un paquet (il est tenu en mémoire pendant l'export et l'import).
pub const MAX_BYTES: usize = 1024 * 1024 * 1024;
const PROJECT: &str = "projet.json";

/// Recherche d'une définition dans la bibliothèque.
pub type Defs<'a> = &'a dyn Fn(&str) -> Option<Arc<FixtureDef>>;

// ---- Archive zip (entrées « stockées ») -------------------------------------------------------

const CRC: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |c, b| CRC[((c ^ *b as u32) & 0xFF) as usize] ^ (c >> 8))
}

#[derive(Default)]
struct ZipWriter {
    out: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl ZipWriter {
    fn add(&mut self, name: &str, data: &[u8]) {
        let offset = self.out.len() as u32;
        // Commun aux deux en-têtes : version 2.0, noms en UTF-8, stocké, 1er janvier 1980, CRC, tailles.
        let mut h = vec![];
        for v in [20u16, 0x0800, 0, 0, 0x21] {
            h.extend(v.to_le_bytes());
        }
        for v in [crc32(data), data.len() as u32, data.len() as u32] {
            h.extend(v.to_le_bytes());
        }
        h.extend((name.len() as u16).to_le_bytes());
        h.extend([0, 0]); // pas de champ supplémentaire
        self.out.extend(b"PK\x03\x04");
        self.out.extend(&h);
        self.out.extend(name.as_bytes());
        self.out.extend(data);
        self.central.extend(b"PK\x01\x02");
        self.central.extend(20u16.to_le_bytes());
        self.central.extend(&h);
        self.central.extend([0; 10]); // commentaire, disque, attributs
        self.central.extend(offset.to_le_bytes());
        self.central.extend(name.as_bytes());
        self.count += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        let (start, len) = (self.out.len() as u32, self.central.len() as u32);
        self.out.append(&mut self.central);
        self.out.extend(b"PK\x05\x06\0\0\0\0");
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(len.to_le_bytes());
        self.out.extend(start.to_le_bytes());
        self.out.extend([0, 0]);
        self.out
    }
}

/// Entrées d'une archive : (nom, contenu vérifié). Les dossiers sont ignorés.
fn unzip(data: &[u8]) -> Result<Vec<(String, &[u8])>, String> {
    const BAD: &str = "paquet abîmé ou incomplet : l'exporter ou le copier à nouveau";
    let u16_at = |i: usize| data.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or(BAD);
    let u32_at = |i: usize| data.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or(BAD);
    // La fin de l'archive est suivie d'un commentaire de 64 Ko au plus.
    let last = data.len().checked_sub(22).ok_or(BAD)?;
    let end = (last.saturating_sub(65_535)..=last).rev().find(|&i| data[i..].starts_with(b"PK\x05\x06")).ok_or(BAD)?;
    let (count, mut p) = (u16_at(end + 10)?, u32_at(end + 16)?);
    let mut out = vec![];
    for _ in 0..count {
        if data.get(p..p + 4) != Some(b"PK\x01\x02") {
            return Err(BAD.into());
        }
        let (method, crc, len, name_len) = (u16_at(p + 10)?, u32_at(p + 16)?, u32_at(p + 24)?, u16_at(p + 28)?);
        let local = u32_at(p + 42)?;
        let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + name_len).ok_or(BAD)?).replace('\\', "/");
        p += 46 + name_len + u16_at(p + 30)? + u16_at(p + 32)?;
        if name.ends_with('/') {
            continue;
        }
        if method != 0 {
            return Err("ce paquet a été recompressé par un autre logiciel : importer le fichier d'origine, tel qu'exporté par LumiDMX".into());
        }
        if data.get(local..local + 4) != Some(b"PK\x03\x04") {
            return Err(BAD.into());
        }
        let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let body = data.get(start..start + len).ok_or(BAD)?;
        if crc32(body) as usize != crc {
            return Err(BAD.into());
        }
        out.push((name, body));
    }
    Ok(out)
}

// ---- Contenu nécessaire à un projet -----------------------------------------------------------

/// Résumé affiché à l'export.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Contents {
    pub fixtures: usize,
    pub audio: usize,
    pub gobos: usize,
    pub shapes: usize,
    /// Taille des fichiers joints (octets).
    pub bytes: u64,
    /// Ce dont le projet a besoin et qui n'est pas sur ce PC.
    pub missing: Vec<String>,
}

struct Needs {
    defs: Vec<Arc<FixtureDef>>,
    audio: Vec<String>,
    /// Noms de fichier dans `data/gobos/`.
    gobos: Vec<String>,
    shapes: Vec<Shape>,
    contents: Contents,
}

/// Images de l'utilisateur citées par une définition (« user/étoile.png » → « étoile.png »).
fn gobos_of(def: &FixtureDef) -> impl Iterator<Item = &str> {
    def.channels.iter().flat_map(|c| &c.capabilities).filter_map(|k| k.image.as_deref()?.strip_prefix("user/"))
}

fn needs(show: &Show, data: &Path, defs: Defs, user_shapes: &[Shape]) -> Needs {
    let mut n = Needs { defs: vec![], audio: vec![], gobos: vec![], shapes: vec![], contents: Contents::default() };
    let c = &mut n.contents;
    for key in show.fixtures.iter().map(|f| f.def.as_str()).collect::<BTreeSet<_>>() {
        match defs(key) {
            Some(d) => n.defs.push(d),
            None => c.missing.push(format!("fixture {key}")),
        }
    }
    let mut file = |path: std::path::PathBuf| fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| c.bytes += m.len()).is_some();
    let mut missing = vec![];
    for a in show.timelines.iter().filter_map(|t| t.audio.as_deref()).collect::<BTreeSet<_>>() {
        if audio_name(a).as_deref() == Some(a) && file(data.join("audio").join(a)) {
            n.audio.push(a.into());
        } else {
            missing.push(format!("musique {a}"));
        }
    }
    for g in n.defs.iter().flat_map(|d| gobos_of(d)).collect::<BTreeSet<_>>() {
        if gobo_name(g).as_deref() == Some(g) && file(data.join("gobos").join(g)) {
            n.gobos.push(g.into());
        } else {
            missing.push(format!("gobo {g}"));
        }
    }
    for kind in show.stage.objects.iter().map(|o| o.kind.as_str()).filter(|k| k.starts_with(shapes::PREFIX)).collect::<BTreeSet<_>>() {
        match user_shapes.iter().find(|s| s.kind == kind) {
            Some(s) if !s.model || file(shapes::dir(data).join(format!("{kind}.glb"))) => n.shapes.push(s.clone()),
            _ => missing.push(format!("forme 3D {kind}")),
        }
    }
    c.missing.extend(missing);
    (c.fixtures, c.audio, c.gobos, c.shapes) = (n.defs.len(), n.audio.len(), n.gobos.len(), n.shapes.len());
    n
}

pub fn contents(show: &Show, data: &Path, defs: Defs, user_shapes: &[Shape]) -> Contents {
    needs(show, data, defs, user_shapes).contents
}

/// Fabrique le paquet du projet.
pub fn build(name: &str, show: &Show, data: &Path, defs: Defs, user_shapes: &[Shape]) -> Result<Vec<u8>, String> {
    let n = needs(show, data, defs, user_shapes);
    if n.contents.bytes as usize > MAX_BYTES - 32 * 1024 * 1024 {
        return Err(format!("projet trop lourd : {} Mo de fichiers (1 Go maximum)", n.contents.bytes / 1_000_000));
    }
    let read = |p: std::path::PathBuf| fs::read(&p).map_err(|e| format!("{} : {e}", p.display()));
    let mut z = ZipWriter::default();
    z.add(PROJECT, project::to_json(Some(name), false, show).as_bytes());
    for d in &n.defs {
        let e = EditDef::from(&**d);
        z.add(&format!("fixtures/{}", e.file_name()), qxf::write(&e).as_bytes());
    }
    for a in &n.audio {
        z.add(&format!("musiques/{a}"), &read(data.join("audio").join(a))?);
    }
    for g in &n.gobos {
        z.add(&format!("gobos/{g}"), &read(data.join("gobos").join(g))?);
    }
    for s in &n.shapes {
        z.add(&format!("formes/{}.json", s.kind), &serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?);
        if s.model {
            z.add(&format!("formes/{}.glb", s.kind), &read(shapes::dir(data).join(format!("{}.glb", s.kind)))?);
        }
    }
    Ok(z.finish())
}

// ---- Import -----------------------------------------------------------------------------------

/// Paquet ouvert et vérifié ; rien n'est encore écrit.
pub struct Package<'a> {
    pub project: ProjectFile,
    fixtures: Vec<FixtureDef>,
    audio: Vec<(String, &'a [u8])>,
    gobos: Vec<(String, &'a [u8])>,
    pub shapes: Vec<(Shape, Option<&'a [u8]>)>,
}

/// Le fichier est-il un paquet (et non un projet seul, en JSON) ?
pub fn is_package(data: &[u8]) -> bool {
    data.starts_with(b"PK")
}

pub fn open(data: &[u8]) -> Result<Package<'_>, String> {
    let entries = unzip(data)?;
    let find = |name: &str| entries.iter().find(|(n, _)| n == name).map(|(_, d)| *d);
    let text = find(PROJECT).ok_or("ce fichier n'est pas un paquet LumiDMX (projet.json absent)")?;
    let mut project = project::parse(&String::from_utf8_lossy(text))?;
    project.show.normalize();
    let mut pkg = Package { project, fixtures: vec![], audio: vec![], gobos: vec![], shapes: vec![] };
    for (path, body) in &entries {
        // Le nom ne sert qu'une fois reconnu sûr : une archive trafiquée ne peut pas écrire ailleurs.
        let Some((dir, name)) = path.split_once('/') else { continue };
        let bad = || format!("paquet refusé : nom de fichier inattendu « {path} »");
        match dir {
            "fixtures" => pkg.fixtures.push(Library::parse_bytes(name, body, None, "utilisateur").map_err(|e| format!("{path} : {e}"))?),
            "musiques" => pkg.audio.push((audio_name(name).filter(|n| n == name).ok_or_else(bad)?, body)),
            "gobos" => pkg.gobos.push((gobo_name(name).filter(|n| n == name).ok_or_else(bad)?, body)),
            "formes" => {
                let Some(kind) = name.strip_suffix(".json") else { continue };
                let mut s: Shape = serde_json::from_slice(body).map_err(|e| format!("{path} : {e}"))?;
                s.validate().map_err(|e| format!("{path} : {e}"))?;
                if s.kind != kind {
                    return Err(bad());
                }
                let glb = s.model.then(|| find(&format!("formes/{kind}.glb")).ok_or_else(|| format!("{path} : modèle 3D absent"))).transpose()?;
                if let Some(b) = glb {
                    shapes::check_glb(b).map_err(|e| format!("{path} : {e}"))?;
                }
                pkg.shapes.push((s, glb));
            }
            _ => {}
        }
    }
    Ok(pkg)
}

/// Texte de référence d'une définition, le même quel que soit son format d'origine : une fixture OFL
/// passée par un paquet (donc réécrite en .qxf) reste reconnue comme identique.
fn canon(def: &FixtureDef) -> String {
    let once = qxf::write(&EditDef::from(def));
    qxf::parse(&once, "").map(|d| qxf::write(&EditDef::from(&d))).unwrap_or(once)
}

/// Le fichier existe avec ce contenu ? None : il n'existe pas.
fn same_file(path: &Path, data: &[u8]) -> Option<bool> {
    let m = fs::metadata(path).ok()?;
    Some(m.len() == data.len() as u64 && fs::read(path).is_ok_and(|d| d == data))
}

/// État d'une forme sur ce PC : None absente, sinon identique ou non.
fn same_shape(s: &Shape, glb: Option<&[u8]>, data: &Path, user_shapes: &[Shape]) -> Option<bool> {
    let mine = user_shapes.iter().find(|x| x.kind == s.kind)?;
    let plain = |s: &Shape| Shape { rev: 0, ..s.clone() };
    Some(plain(mine) == plain(s) && glb.is_none_or(|b| same_file(&shapes::dir(data).join(format!("{}.glb", s.kind)), b) == Some(true)))
}

impl Package<'_> {
    /// Éléments partagés par tous les projets de ce PC, présents sous le même nom mais différents.
    pub fn conflicts(&self, data: &Path, defs: Defs, user_shapes: &[Shape]) -> Vec<String> {
        let mut out = vec![];
        for d in &self.fixtures {
            if defs(&d.key).is_some_and(|mine| canon(&mine) != canon(d)) {
                out.push(format!("fixture {} {}", d.manufacturer, d.model));
            }
        }
        for (g, body) in &self.gobos {
            if same_file(&data.join("gobos").join(g), body) == Some(false) {
                out.push(format!("gobo {g}"));
            }
        }
        for (s, glb) in &self.shapes {
            if same_shape(s, *glb, data, user_shapes) == Some(false) {
                out.push(format!("forme 3D {}", s.label));
            }
        }
        out
    }

    /// Formes à enregistrer : absentes, ou différentes si `replace`.
    pub fn shapes_to_save(&self, data: &Path, user_shapes: &[Shape], replace: bool) -> Vec<(Shape, Option<&[u8]>)> {
        self.shapes.iter().filter(|(s, glb)| wanted(same_shape(s, *glb, data, user_shapes), replace)).cloned().collect()
    }

    /// Copie les fichiers du paquet (sauf les formes, enregistrées par le moteur) et corrige dans le
    /// projet le nom des musiques renommées. Renvoie le nombre de fixtures, musiques et gobos ajoutés.
    pub fn install(&mut self, data: &Path, defs: Defs, replace: bool) -> Result<Added, String> {
        let mut added = Added::default();
        let dir = data.join("gobos");
        for (g, body) in &self.gobos {
            if wanted(same_file(&dir.join(g), body), replace) {
                write(&dir, g, body)?;
                added.gobos += 1;
            }
        }
        let dir = data.join("fixtures");
        for d in &self.fixtures {
            if wanted(defs(&d.key).map(|mine| canon(&mine) == canon(d)), replace) {
                crate::fixture::set_aside(&dir, &d.key)?;
                let e = EditDef::from(d);
                write(&dir, &e.file_name(), qxf::write(&e).as_bytes())?;
                added.fixtures += 1;
            }
        }
        let dir = data.join("audio");
        let mut renamed = BTreeMap::new();
        for (a, body) in &self.audio {
            let (stem, ext) = a.rsplit_once('.').unwrap_or((a, ""));
            for name in std::iter::once(a.clone()).chain((2..).map(|i| format!("{stem} ({i}).{ext}"))) {
                match same_file(&dir.join(&name), body) {
                    Some(false) => continue,
                    Some(true) => {}
                    None => {
                        write(&dir, &name, body)?;
                        added.audio += 1;
                    }
                }
                renamed.insert(a.clone(), name);
                break;
            }
        }
        for a in self.project.show.timelines.iter_mut().filter_map(|t| t.audio.as_mut()) {
            if let Some(n) = renamed.get(a) {
                a.clone_from(n);
            }
        }
        Ok(added)
    }
}

/// Élément à écrire, selon sa présence (None : absent, sinon identique ou non).
fn wanted(same: Option<bool>, replace: bool) -> bool {
    same.is_none_or(|s| !s && replace)
}

/// Éléments ajoutés sur ce PC par un import.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Added {
    pub fixtures: usize,
    pub audio: usize,
    pub gobos: usize,
    pub shapes: usize,
}

/// Résultat d'un import.
#[derive(Debug, Serialize)]
pub struct Imported {
    pub name: String,
    pub added: Added,
    /// Ce qui manque encore au projet sur ce PC (projet importé seul, paquet incomplet).
    pub missing: Vec<String>,
}

/// Import refusé : erreur, ou choix à demander à l'utilisateur.
#[derive(Debug)]
pub enum Refused {
    Conflicts(Vec<String>),
    Error(String),
}

impl From<String> for Refused {
    fn from(e: String) -> Self {
        Refused::Error(e)
    }
}

fn write(dir: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    let tmp = dir.join(format!("{name}.tmp"));
    fs::create_dir_all(dir)
        .and_then(|_| fs::write(&tmp, data))
        .and_then(|_| fs::rename(&tmp, dir.join(name)))
        .map_err(|e| format!("écriture de « {name} » impossible : {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_round_trip() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926); // valeur de contrôle du CRC-32
        let mut z = ZipWriter::default();
        z.add("projet.json", b"{}");
        z.add("musiques/\u{e9}t\u{e9}.mp3", &[7; 1000]);
        let zip = z.finish();
        let e = unzip(&zip).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!((e[1].0.as_str(), e[1].1.len()), ("musiques/été.mp3", 1000));
        let mut bad = zip.clone();
        bad[200] ^= 1; // un octet de la musique
        assert!(unzip(&bad).unwrap_err().contains("abîmé"));
        // Coupé n'importe où : une erreur, jamais une panique.
        for n in 0..zip.len() {
            assert!(unzip(&zip[..n]).is_err());
        }
    }

    /// Passer par un paquet ne change aucune fixture intégrée (sinon : faux conflits à l'import).
    #[test]
    fn fixtures_survive() {
        let lib = Library::load(Path::new("dossier-inexistant"));
        for e in lib.entries() {
            let d = lib.get(&e.key).unwrap();
            let back = qxf::parse(&qxf::write(&EditDef::from(&*d)), "").unwrap();
            assert_eq!(back.key, d.key);
            assert_eq!(canon(&back), canon(&d), "{}", e.key);
        }
    }

    #[test]
    fn refuses_bad_names() {
        for name in ["musiques/../../x.mp3", "gobos/a/b.png", "musiques/x.exe"] {
            let mut z = ZipWriter::default();
            z.add(PROJECT, project::to_json(Some("P"), false, &Show::default()).as_bytes());
            z.add(name, b"x");
            assert!(open(&z.finish()).err().unwrap().contains("inattendu"), "{name}");
        }
        assert!(open(&ZipWriter::default().finish()).err().unwrap().contains("projet.json"));
    }
}
