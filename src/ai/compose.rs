//! Composition générique, valable pour n'importe quel patch :
//! - « looks » (cible, intensité, couleur, cellules, position, gobo, prisme, obturateur, zoom…)
//!   traduits en valeurs de canaux d'après la fonction de chaque canal (`Attr`) et les plages
//!   nommées de la définition (roue de couleurs, gobos, rotation, prisme, strobe) ;
//! - effets (formes du moteur) sur les fixtures capables de les jouer ;
//! - l'inverse : description lisible d'une scène (ou de la sortie), regroupée par fixtures
//!   identiques ;
//! - temps de timeline en mesures et temps (`"13.1"`, `{"bar": 13, "beat": 1}`) ou en secondes.
//!
//! Aucune fixture n'est connue à l'avance : une capacité absente est signalée par un
//! avertissement, jamais une erreur bloquante (une même scène vise souvent des appareils variés).

use super::rig;
use crate::engine::{color_targets_in, fx_eligible};
use crate::fixture::{Attr, Capability};
use crate::fx::{FxCategory, FxOrder, FxShape, FxSpec, MAX_PER_CATEGORY};
use crate::show::{self, Preset, PresetKind, Resolved, Show, Values};
use crate::timeline::{ClipTarget, Timeline};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};

/// Arrondi au centième (valeurs 0..1 affichées).
fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Arrondi au millième (secondes).
fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// Forme normalisée d'un nom pour les comparaisons : minuscules, sans accents ni espaces doubles.
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.trim().to_lowercase().chars() {
        out.push(match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            '_' | '-' => ' ',
            c => c,
        });
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Contexte de composition : projet, fixtures résolues, rôles.
pub struct Ctx<'a> {
    pub show: &'a Show,
    pub resolved: &'a [Resolved],
    roles: HashMap<u32, &'static str>,
    /// Noms de canaux par fixture (dans l'ordre du mode).
    chan_names: HashMap<u32, Vec<String>>,
}

impl<'a> Ctx<'a> {
    pub fn new(show: &'a Show, resolved: &'a [Resolved]) -> Self {
        let mut roles = HashMap::new();
        let mut chan_names = HashMap::new();
        for (p, r) in show.fixtures.iter().zip(resolved) {
            let v = show::view(p, r);
            roles.insert(p.id, rig::caps_and_role(&v).1);
            chan_names.insert(p.id, v.channels.iter().map(|c| c.name.clone()).collect());
        }
        Self { show, resolved, roles, chan_names }
    }

    fn res(&self, id: u32) -> Option<&Resolved> {
        self.resolved.iter().find(|r| r.id == id)
    }

    /// Rôle proposé (« blinder », « lyre spot »…).
    pub fn role(&self, id: u32) -> &'static str {
        self.roles.get(&id).copied().unwrap_or("autre")
    }

    pub fn name(&self, id: u32) -> String {
        self.show.fixtures.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_else(|| format!("#{id}"))
    }

    /// Noms d'une liste de fixtures, remplacée par le nom du groupe si elle correspond exactement
    /// à un groupe.
    pub fn names(&self, ids: &[u32]) -> Value {
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        for g in &self.show.groups {
            let mut gs = g.fixtures.clone();
            gs.sort_unstable();
            if gs == sorted && !gs.is_empty() {
                return json!(format!("groupe {}", g.name));
            }
        }
        json!(ids.iter().map(|&id| self.name(id)).collect::<Vec<_>>())
    }

    /// Fixtures visées : id (fixture ou groupe), nom de groupe, nom de fixture, rôle (« lyre
    /// spot »…), « tout », ou une liste de tout cela. Ordre conservé (il compte pour les effets).
    pub fn targets(&self, v: &Value) -> Result<Vec<u32>, String> {
        let mut out: Vec<u32> = Vec::new();
        let push = |ids: Vec<u32>, out: &mut Vec<u32>| {
            for id in ids {
                if !out.contains(&id) && self.res(id).is_some_and(|r| !r.channels.is_empty()) {
                    out.push(id);
                }
            }
        };
        let items: Vec<&Value> = match v {
            Value::Array(a) => a.iter().collect(),
            x => vec![x],
        };
        for it in items {
            match it {
                Value::Number(n) => {
                    let id = n.as_u64().unwrap_or(0) as u32;
                    if let Some(g) = self.show.groups.iter().find(|g| g.id == id) {
                        push(g.fixtures.clone(), &mut out);
                    } else if self.show.fixtures.iter().any(|f| f.id == id) {
                        push(vec![id], &mut out);
                    } else {
                        return Err(format!("aucune fixture ni groupe d'id {id}"));
                    }
                }
                Value::String(s) => {
                    let n = norm(s);
                    if ["tout", "tous", "toutes", "all", "everything"].contains(&n.as_str()) {
                        // Sans les machines à fumée, qu'aucune scène ne pilote.
                        push(self.show.fixtures.iter().map(|f| f.id).filter(|id| !self.resolved.iter().any(|r| r.id == *id && r.is_atmos_only())).collect(), &mut out);
                    } else if let Some(g) = self.show.groups.iter().find(|g| norm(&g.name) == n) {
                        push(g.fixtures.clone(), &mut out);
                    } else if let Some(f) = self.show.fixtures.iter().find(|f| norm(&f.name) == n) {
                        push(vec![f.id], &mut out);
                    } else {
                        // Rôle, au singulier ou au pluriel (« lyres spot », « PAR »…).
                        let sing = n.split(' ').map(|w| w.strip_suffix('s').unwrap_or(w)).collect::<Vec<_>>().join(" ");
                        let by_role: Vec<u32> = self
                            .show
                            .fixtures
                            .iter()
                            .filter(|f| {
                                let r = norm(self.roles.get(&f.id).copied().unwrap_or(""));
                                let rs = r.split(' ').map(|w| w.strip_suffix('s').unwrap_or(w)).collect::<Vec<_>>().join(" ");
                                rs == sing || r.starts_with(&format!("{n} ")) || r.starts_with(&format!("{sing} "))
                            })
                            .map(|f| f.id)
                            .collect();
                        if by_role.is_empty() {
                            let groups: Vec<&str> = self.show.groups.iter().map(|g| g.name.as_str()).collect();
                            let mut roles: Vec<&str> = self.roles.values().copied().collect();
                            roles.sort_unstable();
                            roles.dedup();
                            return Err(format!(
                                "cible « {s} » inconnue. Groupes : {} ; rôles : {} ; ou un nom de fixture, un id, « tout »",
                                groups.join(", "),
                                roles.join(", ")
                            ));
                        }
                        push(by_role, &mut out);
                    }
                }
                _ => return Err("cible : nom de groupe, de fixture ou de rôle, id, ou liste".into()),
            }
        }
        if out.is_empty() {
            return Err("la cible ne contient aucune fixture utilisable".into());
        }
        Ok(out)
    }

    /// Scène par id ou par nom (exact, sinon unique contenant le texte).
    pub fn scene(&self, v: &Value) -> Result<u32, String> {
        if let Some(id) = v.as_u64() {
            return self.show.scenes.iter().find(|s| s.id == id as u32).map(|s| s.id).ok_or(format!("scène {id} introuvable"));
        }
        let q = norm(v.as_str().ok_or("scène : id ou nom attendu")?);
        let exact: Vec<_> = self.show.scenes.iter().filter(|s| norm(&s.name) == q).collect();
        let list = if exact.is_empty() { self.show.scenes.iter().filter(|s| norm(&s.name).contains(&q)).collect() } else { exact };
        match list.as_slice() {
            [s] => Ok(s.id),
            [] => Err(format!("scène « {q} » introuvable (voir get_show)")),
            many => Err(format!(
                "plusieurs scènes s'appellent ainsi : {} ; préciser l'id",
                many.iter().map(|s| format!("{} (id {}, dossier « {} »)", s.name, s.id, s.folder)).collect::<Vec<_>>().join(", ")
            )),
        }
    }

    pub fn chaser(&self, v: &Value) -> Result<u32, String> {
        if let Some(id) = v.as_u64() {
            return self.show.chasers.iter().find(|c| c.id == id as u32).map(|c| c.id).ok_or(format!("chaser {id} introuvable"));
        }
        let q = norm(v.as_str().ok_or("chaser : id ou nom attendu")?);
        self.show.chasers.iter().find(|c| norm(&c.name) == q).map(|c| c.id).ok_or(format!("chaser « {q} » introuvable"))
    }

    pub fn timeline(&self, v: &Value) -> Result<u32, String> {
        find_timeline(self.show, v)
    }
}

/// Timeline par id ou par nom.
pub fn find_timeline(show: &Show, v: &Value) -> Result<u32, String> {
    if let Some(id) = v.as_u64() {
        return show.timelines.iter().find(|t| t.id == id as u32).map(|t| t.id).ok_or(format!("timeline {id} introuvable"));
    }
    let q = norm(v.as_str().ok_or("timeline : id ou nom attendu")?);
    show.timelines
        .iter()
        .find(|t| norm(&t.name) == q)
        .map(|t| t.id)
        .ok_or_else(|| format!("timeline « {q} » introuvable ; timelines : {}", show.timelines.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ")))
}

// ——— Couleurs ———

/// Couleurs nommées (français et anglais).
const COLORS: &[(&str, [u8; 3])] = &[
    ("blanc", [255, 255, 255]),
    ("rouge", [255, 0, 0]),
    ("vert", [0, 255, 0]),
    ("bleu", [0, 0, 255]),
    ("jaune", [255, 255, 0]),
    ("orange", [255, 110, 0]),
    ("ambre", [255, 170, 0]),
    ("cyan", [0, 255, 255]),
    ("bleu ciel", [0, 170, 255]),
    ("turquoise", [0, 255, 170]),
    ("magenta", [255, 0, 255]),
    ("rose", [255, 70, 150]),
    ("violet", [140, 0, 255]),
    ("uv", [90, 0, 255]),
    ("lime", [160, 255, 0]),
    ("blanc chaud", [255, 200, 130]),
    ("blanc froid", [200, 225, 255]),
    ("noir", [0, 0, 0]),
];

const COLOR_ALIASES: &[(&str, &str)] = &[
    ("white", "blanc"),
    ("red", "rouge"),
    ("green", "vert"),
    ("blue", "bleu"),
    ("yellow", "jaune"),
    ("amber", "ambre"),
    ("light blue", "bleu ciel"),
    ("pink", "rose"),
    ("purple", "violet"),
    ("warm white", "blanc chaud"),
    ("cold white", "blanc froid"),
    ("cool white", "blanc froid"),
    ("black", "noir"),
    ("off", "noir"),
];

/// Couleur : nom (« rouge », « blanc chaud »…), « #rrggbb » ou `{r, g, b}` (0..255).
pub fn parse_color(v: &Value) -> Result<[u8; 3], String> {
    if let Some(o) = v.as_object() {
        let c = |k: &str| o.get(k).and_then(Value::as_f64).map(|x| x.clamp(0.0, 255.0).round() as u8).ok_or(format!("couleur : composante « {k} » manquante"));
        return Ok([c("r")?, c("g")?, c("b")?]);
    }
    let s = v.as_str().ok_or("couleur : nom, « #rrggbb » ou {r, g, b}")?;
    if let Some(h) = s.trim().strip_prefix('#') {
        if h.len() == 6 {
            if let Ok(n) = u32::from_str_radix(h, 16) {
                return Ok([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            }
        }
        return Err(format!("couleur « {s} » invalide"));
    }
    let n = norm(s);
    let n = COLOR_ALIASES.iter().find(|(a, _)| *a == n).map(|(_, f)| f.to_string()).unwrap_or(n);
    COLORS.iter().find(|(name, _)| *name == n).map(|(_, c)| *c).ok_or_else(|| {
        format!("couleur « {s} » inconnue ; noms : {} ; ou « #rrggbb »", COLORS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", "))
    })
}

/// Nom de la couleur la plus proche (teinte normalisée à pleine intensité).
pub fn color_name(c: [u8; 3]) -> String {
    let m = *c.iter().max().unwrap_or(&0);
    if m == 0 {
        return "noir".into();
    }
    let k = 255.0 / m as f64;
    let n = c.map(|x| (x as f64 * k).round() as i32);
    let best = COLORS
        .iter()
        .filter(|(name, _)| *name != "noir")
        .min_by_key(|(_, rgb)| (0..3).map(|i| (rgb[i] as i32 - n[i]).pow(2)).sum::<i32>())
        .map(|(name, _)| *name)
        .unwrap_or("?");
    format!("{best} #{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

// ——— Plages nommées ———

fn cap_at(caps: &[Capability], v: u8) -> Option<&Capability> {
    caps.iter().find(|c| v >= c.min && v <= c.max)
}

fn mid(c: &Capability) -> u8 {
    ((c.min as u16 + c.max as u16) / 2) as u8
}

fn has_word(name: &str, words: &[&str]) -> bool {
    let n = norm(name);
    words.iter().any(|w| n.contains(w))
}

const OPEN: &[&str] = &["ouvert", "open"];
const CLOSED: &[&str] = &["ferme", "closed", "blackout", "noir"];
const STROBE: &[&str] = &["strob", "flash", "puls"];
const CCW: &[&str] = &["anti", "ccw", "counter", "inverse", "gauche"];
const CW: &[&str] = &["horaire", "cw", "clockwise", "droite", "rotation"];
const NONE: &[&str] = &["sans", "aucun", "no ", "off", "pas de", "non precise", "neutre"];

/// Plage par nom : exact, sinon unique contenant le texte.
fn cap_named<'c>(caps: &'c [Capability], q: &str) -> Option<&'c Capability> {
    let q = norm(q);
    caps.iter().find(|c| norm(&c.name) == q).or_else(|| {
        let m: Vec<_> = caps.iter().filter(|c| norm(&c.name).contains(&q)).collect();
        (m.len() == 1).then(|| m[0])
    })
}

/// Valeur dans une plage graduée : `s` 0..1 du plus lent au plus rapide (d'après le nom :
/// « rapide → lent » inverse le sens).
fn in_range(c: &Capability, s: f64) -> u8 {
    let n = norm(&c.name);
    let reversed = n.contains("rapide → lent") || n.contains("rapide->lent") || n.contains("fast → slow") || n.contains("fast->slow") || n.contains("fast-slow") || n.contains("rapide - lent");
    let s = if reversed { 1.0 - s } else { s };
    (c.min as f64 + s.clamp(0.0, 1.0) * (c.max as f64 - c.min as f64)).round() as u8
}

// ——— Looks → valeurs ———

/// Résultat de la traduction d'une scène.
pub struct Built {
    pub values: Values,
    pub effects: Vec<FxSpec>,
    pub warnings: Vec<String>,
    /// Presets utilisés, par fixture (`Scene::refs`).
    pub refs: BTreeMap<u32, Vec<u32>>,
}

/// Écriture des valeurs d'une fixture.
struct Writer<'r> {
    r: &'r Resolved,
    vals: Vec<Option<u8>>,
    /// Presets appliqués.
    refs: Vec<u32>,
}

impl<'r> Writer<'r> {
    fn set(&mut self, pos: usize, v: u8) {
        if let Some(x) = self.vals.get_mut(pos) {
            *x = Some(v);
        }
    }
    fn positions(&self, a: Attr) -> Vec<usize> {
        self.r.channels.iter().enumerate().filter(|(_, c)| c.attr == a && !c.fine).map(|(p, _)| p).collect()
    }
    fn has(&self, a: Attr) -> bool {
        !self.positions(a).is_empty()
    }
    /// Valeur 0..1 sur tous les canaux de cette fonction (16 bits si canal fin).
    fn set16(&mut self, a: Attr, v: f64) -> bool {
        let v16 = (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
        let mut any = false;
        for (pos, c) in self.r.channels.iter().enumerate() {
            if c.attr == a {
                let x = if c.fine { (v16 & 0xff) as u8 } else { (v16 >> 8) as u8 };
                self.vals[pos] = Some(x);
                any |= !c.fine;
            }
        }
        any
    }
    fn caps(&self, pos: usize) -> &'r [Capability] {
        let r: &'r Resolved = self.r;
        r.capabilities(pos)
    }
}

/// Avertissements regroupés : (message, fixtures concernées).
#[derive(Default)]
struct Warn(BTreeMap<String, Vec<u32>>);

impl Warn {
    fn add(&mut self, msg: impl Into<String>, id: u32) {
        let e = self.0.entry(msg.into()).or_default();
        if !e.contains(&id) {
            e.push(id);
        }
    }
    fn finish(self, ctx: &Ctx, out: &mut Vec<String>) {
        for (msg, ids) in self.0 {
            let who = match ctx.names(&ids) {
                Value::String(s) => s,
                v => v.as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
            };
            out.push(format!("{who} : {msg}"));
        }
    }
}

/// Sélecteur de cellules (index 1..n) : « toutes », « paires », « impaires », liste, `{from, to}`.
fn cells_sel(v: &Value, n: usize) -> Result<Vec<usize>, String> {
    let all: Vec<usize> = (0..n).collect();
    match v {
        Value::Null => Ok(all),
        Value::String(s) => match norm(s).as_str() {
            "toutes" | "tout" | "all" => Ok(all),
            "paires" | "paire" | "even" => Ok(all.into_iter().filter(|i| i % 2 == 1).collect()),
            "impaires" | "impaire" | "odd" => Ok(all.into_iter().filter(|i| i % 2 == 0).collect()),
            "gauche" | "premiere moitie" | "left" => Ok(all.into_iter().take(n / 2).collect()),
            "droite" | "seconde moitie" | "right" => Ok(all.into_iter().skip(n / 2).collect()),
            "centre" | "center" => Ok(all.into_iter().filter(|i| *i >= n / 4 && *i < n - n / 4).collect()),
            "bords" | "edges" => Ok(all.into_iter().filter(|i| *i < n / 4 || *i >= n - n / 4).collect()),
            _ => Err(format!("cellules « {s} » : toutes, paires, impaires, gauche, droite, centre, bords, liste [1, 3…] ou {{from, to}}")),
        },
        Value::Array(a) => Ok(a.iter().filter_map(Value::as_u64).filter(|i| *i >= 1 && (*i as usize) <= n).map(|i| i as usize - 1).collect()),
        Value::Object(o) => {
            let from = o.get("from").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
            let to = o.get("to").and_then(Value::as_u64).map(|x| x as usize).unwrap_or(n).min(n);
            Ok((from - 1..to).collect())
        }
        _ => Err("cellules : texte, liste ou {from, to}".into()),
    }
}

const LOOK_KEYS: &[&str] = &[
    "target", "preset", "dimmer", "color", "cells", "position", "gobo", "gobo_rotation", "prism", "shutter", "zoom", "focus", "frost", "iris", "raw",
];

/// Preset par nom (et famille, si donnée).
pub fn find_preset<'c>(ctx: &'c Ctx, name: &str, kind: Option<PresetKind>) -> Result<&'c Preset, String> {
    let q = norm(name);
    let ok = |p: &&Preset| kind.is_none_or(|k| p.kind == k);
    ctx.show.presets.iter().filter(ok).find(|p| norm(&p.name) == q).ok_or_else(|| {
        let list: Vec<String> = ctx.show.presets.iter().filter(ok).map(|p| p.name.clone()).collect();
        let what = if kind == Some(PresetKind::Position) { "position" } else { "preset" };
        format!("{what} « {name} » inconnu ; enregistrés : {} (save_position ou save_preset pour en créer)", if list.is_empty() { "aucun".into() } else { list.join(", ") })
    })
}

/// Écrit les valeurs d'un preset sur une fixture et note la référence (la scène suivra le preset).
fn apply_preset(ctx: &Ctx, w: &mut Writer, p: &Preset, warn: &mut Warn) {
    match ctx.show.preset_values(p, w.r.id).filter(|v| v.len() == w.vals.len()) {
        Some(v) => {
            for (pos, x) in v.into_iter().enumerate() {
                if x.is_some() {
                    w.vals[pos] = x;
                }
            }
            if !w.refs.contains(&p.id) {
                w.refs.push(p.id);
            }
        }
        None => warn.add(format!("preset « {} » sans valeurs pour cette fixture (ni pour son modèle) : ignoré", p.name), w.r.id),
    }
}

/// Applique un look à une fixture.
fn apply_look(ctx: &Ctx, w: &mut Writer, look: &Map<String, Value>, warn: &mut Warn) -> Result<(), String> {
    let id = w.r.id;
    let num = |k: &str| look.get(k).and_then(Value::as_f64);
    // Presets d'abord : les réglages explicites du look passent par-dessus.
    let mut color_preset = false;
    if let Some(p) = look.get("preset") {
        let names: Vec<&Value> = match p {
            Value::Array(a) => a.iter().collect(),
            x => vec![x],
        };
        for n in names {
            let pr = find_preset(ctx, n.as_str().ok_or("preset : nom ou liste de noms")?, None)?;
            color_preset |= pr.kind == PresetKind::Color;
            apply_preset(ctx, w, pr, warn);
        }
    }
    let color = look.get("color").map(parse_color).transpose()?;
    let cells = look.get("cells");
    // Dimmer : défaut 1 dès qu'une couleur est donnée (sinon la fixture resterait éteinte).
    let dimmer = num("dimmer").or((color.is_some() || cells.is_some() || color_preset).then_some(1.0)).map(|d| d.clamp(0.0, 1.0));
    let has_dimmer = w.has(Attr::Dimmer);
    let rgb_mix = (w.has(Attr::Red) && w.has(Attr::Green) && w.has(Attr::Blue)) || (w.has(Attr::Cyan) && w.has(Attr::Magenta) && w.has(Attr::Yellow));
    let wheel = w.has(Attr::ColorWheel);
    let whites: Vec<Attr> = [Attr::White, Attr::WarmWhite, Attr::ColdWhite].into_iter().filter(|a| w.has(*a)).collect();
    // Fixture sans dimmer : l'intensité dose les émetteurs.
    let scale = |c: [u8; 3], d: Option<f64>| -> [u8; 3] {
        if has_dimmer {
            c
        } else {
            let k = d.unwrap_or(1.0);
            c.map(|x| (x as f64 * k).round() as u8)
        }
    };
    let heads = w.r.heads.clone();
    let mut colored = color_preset;
    if let Some(c) = color {
        if rgb_mix || wheel {
            let c2 = scale(c, dimmer);
            for (pos, v) in color_targets_in(w.r, None, c2[0], c2[1], c2[2]) {
                w.set(pos, v);
            }
            colored = true;
            if !rgb_mix {
                for pos in w.positions(Attr::ColorWheel) {
                    if let Some(cap) = w.vals[pos].and_then(|v| cap_at(w.caps(pos), v)) {
                        if norm(&cap.name) != norm(&color_name(c).split(" #").next().unwrap_or("").to_string()) {
                            warn.add(format!("roue de couleurs : « {} », la plus proche de {}", cap.name, color_name(c)), id);
                        }
                    }
                }
            }
        } else if !whites.is_empty() {
            if c != [255, 255, 255] && c != [0, 0, 0] {
                warn.add(format!("ne fait que du blanc ({} ignoré)", color_name(c)), id);
            }
        } else {
            warn.add("pas de couleur", id);
        }
    }
    if let Some(sel) = cells {
        if heads.len() < 2 {
            if color.is_none() {
                warn.add("pas de cellules (cells ignoré)", id);
            }
        } else {
            let list: Vec<&Value> = match sel {
                Value::Array(a) => a.iter().collect(),
                x => vec![x],
            };
            for item in list {
                let o = item.as_object().ok_or("cells : liste de {cells, color}")?;
                let c = scale(parse_color(o.get("color").ok_or("cells : « color » manquant")?)?, dimmer);
                for h in cells_sel(o.get("cells").unwrap_or(&Value::Null), heads.len())? {
                    for (pos, v) in color_targets_in(w.r, Some(&heads[h]), c[0], c[1], c[2]) {
                        w.set(pos, v);
                    }
                }
            }
            colored = true;
        }
    }
    if let Some(d) = dimmer {
        if has_dimmer {
            w.set16(Attr::Dimmer, d);
        } else if !colored && (rgb_mix || !heads.is_empty()) {
            // Pas de couleur donnée sur une fixture sans dimmer : blanc dosé.
            let c = scale([255, 255, 255], Some(d));
            for (pos, v) in color_targets_in(w.r, None, c[0], c[1], c[2]) {
                w.set(pos, v);
            }
        } else if !has_dimmer && whites.is_empty() && !rgb_mix && heads.is_empty() {
            warn.add("pas de réglage d'intensité", id);
        }
        // Blancs seuls (blinders) : allumés au niveau demandé (pleins si un dimmer dose).
        if !rgb_mix && !whites.is_empty() && color.is_none_or(|c| c != [0, 0, 0]) {
            let v = if has_dimmer { 255 } else { (d * 255.0).round() as u8 };
            for a in &whites {
                for pos in w.positions(*a) {
                    w.set(pos, v);
                }
            }
        }
        // Obturateur ouvert si la fixture est allumée et que le look ne dit rien de l'obturateur.
        if d > 0.0 && !look.contains_key("shutter") {
            for pos in w.positions(Attr::Shutter) {
                if let Some(c) = w.caps(pos).iter().find(|c| has_word(&c.name, OPEN)) {
                    let v = mid(c);
                    w.set(pos, v);
                }
            }
        }
    }
    if let Some(p) = look.get("position") {
        let (pan, tilt) = match p {
            // Position nommée : preset de position du projet.
            Value::String(name) => {
                let p = find_preset(ctx, name, Some(PresetKind::Position))?;
                apply_preset(ctx, w, p, warn);
                (None, None)
            }
            Value::Object(o) => {
                let (pan, tilt) = (o.get("pan").and_then(Value::as_f64), o.get("tilt").and_then(Value::as_f64));
                if pan.is_none() && tilt.is_none() {
                    return Err("position : {pan, tilt} attendu (0..1)".into());
                }
                (pan, tilt)
            }
            _ => return Err("position : {pan, tilt} (0..1, fractions de la zone de sécurité) ou nom d'une position enregistrée".into()),
        };
        let mut moved = false;
        if let Some(v) = pan {
            moved |= w.set16(Attr::Pan, v);
        }
        if let Some(v) = tilt {
            moved |= w.set16(Attr::Tilt, v);
        }
        if !moved && (pan.is_some() || tilt.is_some()) {
            warn.add("pas de pan / tilt (position ignorée)", id);
        }
    }
    if let Some(g) = look.get("gobo") {
        let wheels = w.positions(Attr::Gobo);
        if wheels.is_empty() {
            warn.add("pas de gobo", id);
        } else {
            let names = ctx.chan_names.get(&id).cloned().unwrap_or_default();
            let (wheel_q, slot_q) = match g {
                Value::String(s) => (None, s.clone()),
                Value::Object(o) => (o.get("wheel").cloned(), o.get("slot").and_then(Value::as_str).ok_or("gobo : {wheel?, slot}")?.to_string()),
                _ => return Err("gobo : nom de l'emplacement (voir get_rig) ou {wheel, slot}".into()),
            };
            let pos = match &wheel_q {
                None => wheels[0],
                Some(Value::Number(n)) => *wheels.get((n.as_u64().unwrap_or(1).max(1) - 1) as usize).ok_or("gobo : roue inexistante")?,
                Some(Value::String(s)) => {
                    let q = norm(s);
                    *wheels.iter().find(|p| names.get(**p).is_some_and(|n| norm(n) == q)).ok_or(format!("gobo : roue « {s} » inexistante"))?
                }
                _ => return Err("gobo : wheel = nom du canal ou numéro (1..)".into()),
            };
            match cap_named(w.caps(pos), &slot_q) {
                Some(c) => {
                    let v = mid(c);
                    w.set(pos, v);
                }
                None => warn.add(
                    format!("gobo « {slot_q} » introuvable sur {} ; emplacements : {}", names.get(pos).cloned().unwrap_or_default(), w.caps(pos).iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")),
                    id,
                ),
            }
        }
    }
    if let Some(s) = num("gobo_rotation") {
        let rots = w.positions(Attr::GoboRotation);
        if rots.is_empty() {
            warn.add("pas de rotation de gobo", id);
        }
        for pos in rots {
            let caps = w.caps(pos);
            let ccw = caps.iter().find(|c| has_word(&c.name, CCW));
            let cw = caps.iter().find(|c| has_word(&c.name, CW) && !has_word(&c.name, CCW));
            let stop = caps.iter().find(|c| has_word(&c.name, &["stop", "index", "sans", "arret", "fixe"]));
            let v = if s.abs() < 0.01 {
                stop.map(|c| c.min).unwrap_or(0)
            } else {
                match if s > 0.0 { cw } else { ccw } {
                    Some(c) => in_range(c, s.abs()),
                    None => {
                        warn.add(format!("pas de rotation de gobo dans le sens {}", if s > 0.0 { "horaire" } else { "anti-horaire" }), id);
                        continue;
                    }
                }
            };
            w.set(pos, v);
        }
    }
    if let Some(p) = look.get("prism") {
        let ps = w.positions(Attr::Prism);
        if ps.is_empty() {
            warn.add("pas de prisme", id);
        }
        for pos in ps {
            let caps = w.caps(pos);
            let c = match p {
                Value::Bool(false) => caps.iter().find(|c| has_word(&c.name, NONE)).or(caps.first()),
                Value::Bool(true) => caps.iter().find(|c| has_word(&c.name, &["prism", "facet"]) && !has_word(&c.name, NONE) && !has_word(&c.name, &["rotation"])).or_else(|| caps.iter().find(|c| !has_word(&c.name, NONE))),
                Value::String(s) => cap_named(caps, s),
                _ => return Err("prism : true, false ou nom de la plage (voir get_rig)".into()),
            };
            match c {
                Some(c) => {
                    let v = if matches!(p, Value::Bool(false)) { c.min } else { mid(c) };
                    w.set(pos, v);
                }
                None => w.set(pos, if matches!(p, Value::Bool(false)) { 0 } else { 255 }),
            }
        }
    }
    if let Some(sh) = look.get("shutter") {
        let ps = w.positions(Attr::Shutter);
        if ps.is_empty() {
            warn.add("pas d'obturateur ni de strobe", id);
        }
        for pos in ps {
            let caps = w.caps(pos);
            let v = match sh {
                Value::String(s) if has_word(s, &["ouvert", "open"]) => caps.iter().find(|c| has_word(&c.name, OPEN)).map(mid),
                Value::String(s) if has_word(s, &["ferme", "closed"]) => caps.iter().find(|c| has_word(&c.name, CLOSED)).map(|c| c.min).or(Some(0)),
                Value::Number(n) => caps.iter().find(|c| has_word(&c.name, STROBE)).map(|c| in_range(c, n.as_f64().unwrap_or(0.5))),
                Value::Object(o) if o.contains_key("strobe") => {
                    caps.iter().find(|c| has_word(&c.name, STROBE)).map(|c| in_range(c, o["strobe"].as_f64().unwrap_or(0.5)))
                }
                _ => return Err("shutter : « ouvert », « fermé », ou vitesse de strobe 0..1 ({\"strobe\": 0.5})".into()),
            };
            match v {
                Some(v) => w.set(pos, v),
                None => warn.add("plage d'obturateur introuvable", id),
            }
        }
    }
    for (k, a) in [("zoom", Attr::Zoom), ("focus", Attr::Focus), ("frost", Attr::Frost), ("iris", Attr::Iris)] {
        if let Some(v) = num(k) {
            if !w.set16(a, v) {
                warn.add(format!("pas de {k}"), id);
            }
        }
    }
    if let Some(raw) = look.get("raw") {
        let names = ctx.chan_names.get(&id).cloned().unwrap_or_default();
        for item in raw.as_array().ok_or("raw : liste de {channel, value}")? {
            let ch = &item["channel"];
            let pos = match ch {
                Value::Number(n) => n.as_u64().unwrap_or(0).checked_sub(1).map(|p| p as usize),
                Value::String(s) => names.iter().position(|n| norm(n) == norm(s)),
                _ => None,
            };
            let v = item["value"].as_f64().map(|v| v.clamp(0.0, 255.0).round() as u8).ok_or("raw : value 0..255 attendu")?;
            match pos.filter(|p| *p < w.vals.len()) {
                Some(p) => w.set(p, v),
                None => warn.add(format!("canal {ch} inexistant (raw ignoré)"), id),
            }
        }
    }
    Ok(())
}

/// Forme d'effet : nom du moteur (camelCase ou snake_case) ou alias français.
pub fn parse_shape(s: &str) -> Result<FxShape, String> {
    let n = norm(s).replace(' ', "");
    let canon = match n.as_str() {
        "cercle" => "circle",
        "huit" => "eight",
        "balayagepan" | "pansweep" => "panSweep",
        "balayagetilt" | "tiltsweep" => "tiltSweep",
        "vague" => "wave",
        "carre" => "square",
        "pulsation" => "pulse",
        "chenillard" => "chase",
        "rampe" => "ramp",
        "onoff" | "clignotant" => "onOff",
        "randomflash" | "flashaleatoire" => "randomFlash",
        "1/2" | "alterne" | "alternance" | "pairimpair" => "alternate",
        "arcenciel" => "rainbow",
        "twocolors" | "deuxcouleurs" => "twoColors",
        "alternatecolors" | "1/2couleur" | "1/2couleurs" | "alternancecouleurs" => "alternateColors",
        "palettefade" | "palettefondu" => "paletteFade",
        "randomcolor" | "couleuraleatoire" => "randomColor",
        other => other,
    };
    serde_json::from_value(json!(canon)).map_err(|_| {
        format!("forme « {s} » inconnue ; formes : circle, eight, panSweep, tiltSweep, wave, square (mouvement) ; pulse, chase, ramp, onOff, randomFlash, strobe, alternate (intensité) ; rainbow, twoColors, palette, paletteFade, randomColor, alternateColors (couleur)")
    })
}

const FX_KEYS: &[&str] = &["shape", "target", "beats", "size", "spread", "order", "reverse", "colors", "level"];

/// Traduit `looks` et `effects` d'une demande save_scene.
pub fn build_scene(ctx: &Ctx, looks: &[Value], effects: &[Value]) -> Result<Built, String> {
    let mut writers: Vec<Writer> = Vec::new();
    let mut warn = Warn::default();
    let mut warnings = Vec::new();
    for (i, look) in looks.iter().enumerate() {
        let o = look.as_object().ok_or(format!("look {} : objet attendu", i + 1))?;
        for k in o.keys().filter(|k| !LOOK_KEYS.contains(&k.as_str())) {
            warnings.push(format!("look {} : champ « {k} » inconnu, ignoré (champs : {})", i + 1, LOOK_KEYS.join(", ")));
        }
        let ids = ctx.targets(o.get("target").ok_or(format!("look {} : « target » manquant", i + 1))?).map_err(|e| format!("look {} : {e}", i + 1))?;
        for id in ids {
            let r = ctx.res(id).expect("cible vérifiée");
            let wi = match writers.iter().position(|w| w.r.id == id) {
                Some(p) => p,
                None => {
                    writers.push(Writer { r, vals: vec![None; r.channels.len()], refs: vec![] });
                    writers.len() - 1
                }
            };
            apply_look(ctx, &mut writers[wi], o, &mut warn).map_err(|e| format!("look {} : {e}", i + 1))?;
        }
    }
    let mut specs: Vec<FxSpec> = Vec::new();
    for (i, e) in effects.iter().enumerate() {
        let o = e.as_object().ok_or(format!("effet {} : objet attendu", i + 1))?;
        for k in o.keys().filter(|k| !FX_KEYS.contains(&k.as_str())) {
            warnings.push(format!("effet {} : champ « {k} » inconnu, ignoré (champs : {})", i + 1, FX_KEYS.join(", ")));
        }
        let shape = parse_shape(o.get("shape").and_then(Value::as_str).ok_or(format!("effet {} : « shape » manquant", i + 1))?)?;
        let cat = shape.category();
        let ids = ctx.targets(o.get("target").ok_or(format!("effet {} : « target » manquant", i + 1))?).map_err(|e| format!("effet {} : {e}", i + 1))?;
        let (ok, ko): (Vec<u32>, Vec<u32>) = ids.into_iter().partition(|id| ctx.res(*id).is_some_and(|r| fx_eligible(r, cat)));
        let why = match cat {
            FxCategory::Move => "pas de pan / tilt",
            FxCategory::Beam => "pas d'intensité",
            FxCategory::Color => "pas de mélange de couleurs",
        };
        for id in ko {
            warn.add(format!("effet {} ({shape:?}) ignoré : {why}", i + 1), id);
        }
        if ok.is_empty() {
            return Err(format!("effet {} : aucune fixture de la cible ne peut jouer cette forme ({why})", i + 1));
        }
        let mut p = shape.defaults();
        let f = |k: &str| o.get(k).and_then(Value::as_f64).map(|x| x as f32);
        if let Some(x) = f("beats") {
            p.beats = x;
        }
        if let Some(x) = f("size") {
            p.size = x;
        }
        if let Some(x) = f("spread") {
            p.spread = x;
        }
        if let Some(x) = f("level") {
            p.level = x;
        }
        if let Some(x) = o.get("reverse").and_then(Value::as_bool) {
            p.reverse = x;
        }
        if let Some(s) = o.get("order").and_then(Value::as_str) {
            p.order = match norm(s).as_str() {
                "liste" | "list" => FxOrder::List,
                "numero" | "number" | "numero fx" => FxOrder::Number,
                "groupe" | "group" => FxOrder::Group,
                _ => return Err(format!("effet {} : order = liste, numero ou groupe", i + 1)),
            };
        }
        if let Some(cs) = o.get("colors") {
            p.colors = cs.as_array().ok_or("colors : liste de couleurs")?.iter().map(parse_color).collect::<Result<_, _>>()?;
        }
        p.sanitize();
        if specs.iter().filter(|s| s.shape.category() == cat).count() >= MAX_PER_CATEGORY {
            return Err(format!("{MAX_PER_CATEGORY} effets au plus par catégorie ({cat:?}) dans une scène"));
        }
        specs.push(FxSpec { shape, fixtures: ok, params: p, on: true });
    }
    warn.finish(ctx, &mut warnings);
    let writers: Vec<Writer> = writers.into_iter().filter(|w| w.vals.iter().any(Option::is_some)).collect();
    let refs = writers.iter().filter(|w| !w.refs.is_empty()).map(|w| (w.r.id, w.refs.clone())).collect();
    let values: Values = writers.into_iter().map(|w| (w.r.id, w.vals)).collect();
    if values.is_empty() && specs.is_empty() {
        return Err("la scène serait vide : aucun look n'a produit de valeur".into());
    }
    Ok(Built { values, effects: specs, warnings, refs })
}

/// Valeurs d'un preset à partir d'un look (cible + réglages), limitées à sa famille.
pub fn build_preset(ctx: &Ctx, look: &Value, kind: PresetKind) -> Result<(Values, Vec<String>), String> {
    let built = build_scene(ctx, std::slice::from_ref(look), &[])?;
    let values: Values = built
        .values
        .into_iter()
        .filter_map(|(id, v)| {
            let r = ctx.res(id)?;
            let f: Vec<Option<u8>> = r.channels.iter().zip(v).map(|(c, x)| if PresetKind::of(c.attr) == Some(kind) { x } else { None }).collect();
            f.iter().any(Option::is_some).then_some((id, f))
        })
        .collect();
    if values.is_empty() {
        return Err(format!("aucune valeur de la famille {kind:?} dans ce look (ex. couleur : color ou cells ; position : position ; faisceau : gobo, prism, zoom…)"));
    }
    Ok((values, built.warnings))
}

// ——— Description lisible ———

/// Description d'une fixture d'après ses valeurs (None = canal non touché).
/// `lit_only` : sortie réelle (tous les canaux ont une valeur) ; on omet alors ce qui ne se voit pas.
fn describe_fixture(ctx: &Ctx, r: &Resolved, vals: &[Option<u8>], lit_only: bool) -> Map<String, Value> {
    let mut m = Map::new();
    let names = ctx.chan_names.get(&r.id).cloned().unwrap_or_default();
    let get = |pos: usize| vals.get(pos).copied().flatten();
    let pos_of = |a: Attr| r.channels.iter().position(|c| c.attr == a && !c.fine);
    let g16 = |a: Attr| -> Option<f64> {
        let p = pos_of(a)?;
        let hi = get(p)? as f64;
        let lo = r.channels.iter().position(|c| c.attr == a && c.fine).and_then(get);
        Some(match lo {
            Some(lo) => (hi * 256.0 + lo as f64) / 65535.0,
            None => hi / 255.0,
        })
    };
    let mut used = vec![false; r.channels.len()];
    let mark = |a: Attr, used: &mut Vec<bool>| {
        for (p, c) in r.channels.iter().enumerate() {
            if c.attr == a {
                used[p] = true;
            }
        }
    };
    // Intensité : tous les dimmers (le premier sert de résumé).
    let dims: Vec<usize> = r.channels.iter().enumerate().filter(|(_, c)| c.attr == Attr::Dimmer && !c.fine).map(|(p, _)| p).collect();
    if dims.len() == 1 {
        if let Some(d) = g16(Attr::Dimmer) {
            m.insert("dimmer".into(), json!(r2(d)));
        }
    } else if !dims.is_empty() {
        let list: Vec<Value> = dims.iter().filter_map(|p| get(*p).map(|v| json!({ "canal": names.get(*p), "niveau": r2(v as f64 / 255.0) }))).collect();
        if !list.is_empty() {
            m.insert("dimmers".into(), json!(list));
        }
    }
    mark(Attr::Dimmer, &mut used);
    // Couleur d'un ensemble de canaux (fixture entière ou une cellule).
    let rgb_in = |only: Option<&[usize]>| -> Option<[u8; 3]> {
        let inside = |p: usize| only.is_none_or(|o| o.contains(&p));
        let at = |a: Attr| r.channels.iter().enumerate().find(|(p, c)| c.attr == a && !c.fine && inside(*p)).and_then(|(p, _)| get(p));
        if let (Some(rr), Some(gg), Some(bb)) = (at(Attr::Red), at(Attr::Green), at(Attr::Blue)) {
            let w = at(Attr::White).unwrap_or(0) as u16;
            return Some([(rr as u16 + w).min(255) as u8, (gg as u16 + w).min(255) as u8, (bb as u16 + w).min(255) as u8]);
        }
        if let (Some(c), Some(mg), Some(y)) = (at(Attr::Cyan), at(Attr::Magenta), at(Attr::Yellow)) {
            return Some([255 - c, 255 - mg, 255 - y]);
        }
        None
    };
    if r.heads.len() >= 2 {
        let cells: Vec<Option<[u8; 3]>> = r.heads.iter().map(|h| rgb_in(Some(h))).collect();
        let first = cells[0];
        if cells.iter().all(|c| *c == first) {
            if let Some(c) = first {
                m.insert("color".into(), json!(color_name(c)));
            }
        } else {
            let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (i, c) in cells.iter().enumerate() {
                if let Some(c) = c {
                    by.entry(color_name(*c)).or_default().push(i + 1);
                }
            }
            m.insert("cells".into(), json!(by.into_iter().map(|(c, ids)| json!({ "cells": ids, "color": c })).collect::<Vec<_>>()));
        }
    } else if let Some(c) = rgb_in(None) {
        m.insert("color".into(), json!(color_name(c)));
    }
    for a in [Attr::Red, Attr::Green, Attr::Blue, Attr::White, Attr::Cyan, Attr::Magenta, Attr::Yellow] {
        mark(a, &mut used);
    }
    // Blancs, ambre, UV seuls (blinders…) ou en plus du RGB.
    for (a, k) in [(Attr::WarmWhite, "blanc chaud"), (Attr::ColdWhite, "blanc froid"), (Attr::Amber, "ambre"), (Attr::Uv, "UV"), (Attr::Lime, "lime"), (Attr::Indigo, "indigo")] {
        let vs: Vec<u8> = r.channels.iter().enumerate().filter(|(_, c)| c.attr == a && !c.fine).filter_map(|(p, _)| get(p)).collect();
        if let Some(mx) = vs.iter().max().filter(|v| **v > 0) {
            m.insert(k.into(), json!(r2(*mx as f64 / 255.0)));
        }
        mark(a, &mut used);
    }
    if !r.channels.iter().any(|c| c.attr == Attr::Red) {
        // Blancs seuls : niveau des canaux blancs.
        let vs: Vec<u8> = r.channels.iter().enumerate().filter(|(_, c)| c.attr == Attr::White).filter_map(|(p, _)| get(p)).collect();
        if let Some(mx) = vs.iter().max().filter(|v| !lit_only || **v > 0) {
            m.insert("blanc".into(), json!(r2(*mx as f64 / 255.0)));
        }
    }
    // Plages nommées.
    let named = |a: Attr, key: &str, m: &mut Map<String, Value>, used: &mut Vec<bool>| {
        let ps: Vec<usize> = r.channels.iter().enumerate().filter(|(_, c)| c.attr == a && !c.fine).map(|(p, _)| p).collect();
        let items: Vec<(String, String)> = ps
            .iter()
            .filter_map(|p| {
                let v = get(*p)?;
                let label = cap_at(r.capabilities(*p), v).map(|c| c.name.clone()).unwrap_or_else(|| v.to_string());
                Some((names.get(*p).cloned().unwrap_or_default(), label))
            })
            .collect();
        // Une seule roue : la plage seule ; plusieurs (gobos 1 et 2…) : avec le nom du canal.
        match if ps.len() > 1 && !items.is_empty() { items.len().max(2) } else { items.len() } {
            0 => {}
            1 => {
                m.insert(key.into(), json!(items[0].1));
            }
            _ => {
                m.insert(key.into(), json!(items.into_iter().map(|(c, l)| json!({ "canal": c, "plage": l })).collect::<Vec<_>>()));
            }
        }
        for p in ps {
            used[p] = true;
        }
        mark(a, used);
    };
    named(Attr::ColorWheel, "color_wheel", &mut m, &mut used);
    named(Attr::Gobo, "gobo", &mut m, &mut used);
    named(Attr::GoboRotation, "gobo_rotation", &mut m, &mut used);
    named(Attr::Prism, "prism", &mut m, &mut used);
    named(Attr::Shutter, "shutter", &mut m, &mut used);
    // Sortie réelle : la zone de sécurité est déjà appliquée ; on revient en fractions de la
    // zone, comme dans les scènes.
    let unzone = |v: f64, range: Option<[f32; 2]>| match range {
        Some([lo, hi]) if lit_only && hi > lo => ((v - lo as f64) / (hi - lo) as f64).clamp(0.0, 1.0),
        _ => v,
    };
    let (pan, tilt) = (g16(Attr::Pan).map(|v| unzone(v, r.pan_range)), g16(Attr::Tilt).map(|v| unzone(v, r.tilt_range)));
    if pan.is_some() || tilt.is_some() {
        let mut p = Map::new();
        if let Some(v) = pan {
            p.insert("pan".into(), json!(r2(v)));
        }
        if let Some(v) = tilt {
            p.insert("tilt".into(), json!(r2(v)));
        }
        m.insert("position".into(), Value::Object(p));
    }
    mark(Attr::Pan, &mut used);
    mark(Attr::Tilt, &mut used);
    for (a, k) in [(Attr::Zoom, "zoom"), (Attr::Focus, "focus"), (Attr::Frost, "frost"), (Attr::Iris, "iris")] {
        if let Some(v) = g16(a) {
            m.insert(k.into(), json!(r2(v)));
        }
        mark(a, &mut used);
    }
    if !lit_only {
        let others: Vec<Value> = (0..r.channels.len())
            .filter(|p| !used[*p] && !r.channels[*p].fine)
            .filter_map(|p| {
                let v = get(p)?;
                let label = cap_at(r.capabilities(p), v).map(|c| format!("{} ({v})", c.name)).unwrap_or_else(|| v.to_string());
                Some(json!({ "canal": names.get(p), "valeur": label }))
            })
            .collect();
        if !others.is_empty() {
            m.insert("autres".into(), json!(others));
        }
    }
    m
}

/// Fixtures aux descriptions identiques regroupées.
fn group_descriptions(ctx: &Ctx, items: Vec<(u32, Map<String, Value>)>) -> Vec<Value> {
    let mut groups: Vec<(Map<String, Value>, Vec<u32>)> = Vec::new();
    for (id, d) in items {
        match groups.iter_mut().find(|(g, _)| *g == d) {
            Some((_, ids)) => ids.push(id),
            None => groups.push((d, vec![id])),
        }
    }
    groups
        .into_iter()
        .map(|(d, ids)| {
            let mut o = Map::new();
            o.insert("fixtures".into(), ctx.names(&ids));
            o.extend(d);
            Value::Object(o)
        })
        .collect()
}

fn describe_effects(ctx: &Ctx, effects: &[FxSpec]) -> Vec<Value> {
    effects
        .iter()
        .map(|e| {
            let mut o = json!({
                "shape": e.shape, "category": e.shape.category(), "fixtures": ctx.names(&e.fixtures),
                "beats": e.params.beats, "size": r2(e.params.size as f64), "spread": r2(e.params.spread as f64),
                "level": r2(e.params.level as f64), "reverse": e.params.reverse, "order": e.params.order,
            });
            if e.shape.category() == FxCategory::Color {
                o["colors"] = json!(e.params.colors.iter().map(|c| color_name(*c)).collect::<Vec<_>>());
            }
            o
        })
        .collect()
}

/// Description lisible d'une scène (valeurs et effets).
pub fn describe_scene(ctx: &Ctx, values: &Values, effects: &[FxSpec], refs: &BTreeMap<u32, Vec<u32>>) -> Value {
    let items: Vec<(u32, Map<String, Value>)> = values
        .iter()
        .filter_map(|(id, v)| {
            let mut d = describe_fixture(ctx, ctx.res(*id)?, v, false);
            let names: Vec<String> = refs.get(id).into_iter().flatten().filter_map(|p| ctx.show.presets.iter().find(|x| x.id == *p).map(|x| x.name.clone())).collect();
            if !names.is_empty() {
                d.insert("presets".into(), json!(names));
            }
            Some((*id, d))
        })
        .collect();
    json!({ "looks": group_descriptions(ctx, items), "effects": describe_effects(ctx, effects) })
}

/// Ce qui est allumé dans une trame de sortie (adresses absolues).
pub fn describe_output(ctx: &Ctx, levels: &[u8]) -> Value {
    let mut lit = Vec::new();
    let mut dark = Vec::new();
    for r in ctx.resolved {
        if r.channels.is_empty() || r.channels.iter().any(|c| c.addr >= levels.len()) {
            continue;
        }
        let vals: Vec<Option<u8>> = r.channels.iter().map(|c| Some(levels[c.addr])).collect();
        // Allumée : dimmer ouvert (s'il y en a) et au moins un émetteur.
        let dim_ok = r.channels.iter().filter(|c| c.attr == Attr::Dimmer && !c.fine).all(|c| levels[c.addr] > 3);
        let colors: Vec<&_> = r.channels.iter().filter(|c| c.attr.is_intensity() && c.attr != Attr::Dimmer).collect();
        let emit = colors.is_empty() || colors.iter().any(|c| levels[c.addr] > 3);
        if dim_ok && emit {
            lit.push((r.id, describe_fixture(ctx, r, &vals, true)));
        } else {
            dark.push(r.id);
        }
    }
    json!({ "lit": group_descriptions(ctx, lit), "dark": ctx.names(&dark) })
}

// ——— Temps de timeline ———

/// Durée d'un temps (s) et date du premier temps, si le tempo est réglé.
fn tempo(tl: &Timeline) -> Option<(f64, f64)> {
    tl.bpm.map(|b| (60.0 / b as f64, tl.offset))
}

/// Date en secondes : nombre (secondes), « 13 » ou « 13.2 » (mesure.temps, 4 temps par mesure,
/// temps décimal possible : « 13.2.5 » = mesure 13, temps 2 et demi), ou `{bar, beat}`.
pub fn parse_time(v: &Value, tl: &Timeline) -> Result<f64, String> {
    let need = || tempo(tl).ok_or(format!("la timeline « {} » n'a pas de tempo : donner les dates en secondes (nombre) ou régler bpm avec save_timeline", tl.name));
    let at = |bar: f64, beat: f64| -> Result<f64, String> {
        let (b, off) = need()?;
        Ok(off + ((bar - 1.0) * 4.0 + (beat - 1.0)) * b)
    };
    match v {
        Value::Number(n) => n.as_f64().ok_or("date invalide".into()),
        Value::String(s) => {
            let parts: Vec<&str> = s.trim().split('.').collect();
            let p = |i: usize| parts.get(i).map(|x| x.trim().parse::<f64>().map_err(|_| format!("date « {s} » : mesure.temps attendu (ex. « 13.1 »)"))).transpose();
            let bar = p(0)?.ok_or(format!("date « {s} » invalide"))?;
            let beat = p(1)?.unwrap_or(1.0) + p(2)?.map(|f| f / 10f64.powi(parts[2].trim().len() as i32)).unwrap_or(0.0);
            at(bar, beat)
        }
        Value::Object(o) => {
            if let Some(s) = o.get("seconds").and_then(Value::as_f64) {
                return Ok(s);
            }
            let bar = o.get("bar").and_then(Value::as_f64).ok_or("date : {bar, beat} ou secondes")?;
            at(bar, o.get("beat").and_then(Value::as_f64).unwrap_or(1.0))
        }
        _ => Err("date : secondes, « mesure.temps » ou {bar, beat}".into()),
    }
}

/// Durée en secondes : nombre (secondes), `{beats: n}` ou `{bars: n}`.
pub fn parse_dur(v: &Value, tl: &Timeline) -> Result<f64, String> {
    match v {
        Value::Number(n) => n.as_f64().ok_or("durée invalide".into()),
        Value::Object(o) => {
            let (b, _) = tempo(tl).ok_or("durée en temps : la timeline n'a pas de tempo")?;
            if let Some(n) = o.get("beats").and_then(Value::as_f64) {
                Ok(n * b)
            } else if let Some(n) = o.get("bars").and_then(Value::as_f64) {
                Ok(n * 4.0 * b)
            } else {
                Err("durée : secondes, {beats: n} ou {bars: n}".into())
            }
        }
        _ => Err("durée : secondes, {beats: n} ou {bars: n}".into()),
    }
}

/// Position musicale « mesure.temps » d'une date (temps au dixième si pas entier).
pub fn fmt_pos(t: f64, tl: &Timeline) -> Option<String> {
    let (b, off) = tempo(tl)?;
    let beats = ((t - off) / b * 100.0).round() / 100.0;
    let bar = (beats / 4.0).floor();
    let beat = beats - bar * 4.0 + 1.0;
    let beat = (beat * 10.0).round() / 10.0;
    Some(if (beat - beat.round()).abs() < 1e-6 { format!("{}.{}", bar as i64 + 1, beat as i64) } else { format!("{}.{beat}", bar as i64 + 1) })
}

/// Clips d'une timeline, lisibles (triés par début).
pub fn describe_clips(ctx: &Ctx, tl: &Timeline) -> Vec<Value> {
    let mut clips: Vec<_> = tl.clips.iter().collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.lane.cmp(&b.lane)));
    clips
        .iter()
        .map(|c| {
            let target = match c.target {
                ClipTarget::Scene(id) => json!({ "scene": ctx.show.scenes.iter().find(|s| s.id == id).map(|s| s.name.clone()), "id": id }),
                ClipTarget::Chaser(id) => json!({ "chaser": ctx.show.chasers.iter().find(|s| s.id == id).map(|s| s.name.clone()), "id": id }),
                ClipTarget::Quick(k) => json!({ "quick": k }),
            };
            let mut o = json!({ "clip": c.id, "lane": c.lane, "start": r3(c.start), "end": r3(c.end()) });
            if let Some(p) = fmt_pos(c.start, tl) {
                o["start_pos"] = json!(p);
                o["end_pos"] = json!(fmt_pos(c.end(), tl));
            }
            if let Value::Object(t) = target {
                for (k, v) in t {
                    o[k] = v;
                }
            }
            if c.fade_in > 0.0 {
                o["fade_in"] = json!(r3(c.fade_in));
            }
            if c.fade_out > 0.0 {
                o["fade_out"] = json!(r3(c.fade_out));
            }
            if c.level < 1.0 {
                o["level"] = json!(r2(c.level as f64));
            }
            o
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tl() -> Timeline {
        let mut t = Timeline::new(1, "Morceau".into());
        t.bpm = Some(120.0);
        t.offset = 0.5;
        t
    }

    #[test]
    fn times() {
        let t = tl();
        assert_eq!(parse_time(&json!("1.1"), &t).unwrap(), 0.5);
        assert_eq!(parse_time(&json!("2"), &t).unwrap(), 2.5);
        assert!((parse_time(&json!("3.2.5"), &t).unwrap() - (0.5 + 9.5 * 0.5)).abs() < 1e-9);
        assert_eq!(parse_time(&json!({"bar": 2, "beat": 3}), &t).unwrap(), 3.5);
        assert_eq!(parse_time(&json!(12.25), &t).unwrap(), 12.25);
        assert_eq!(parse_dur(&json!({"bars": 2}), &t).unwrap(), 4.0);
        assert_eq!(fmt_pos(3.5, &t).as_deref(), Some("2.3"));
        assert_eq!(fmt_pos(3.75, &t).as_deref(), Some("2.3.5"));
        let mut free = tl();
        free.bpm = None;
        assert!(parse_time(&json!("2.1"), &free).is_err());
    }

    #[test]
    fn colors_and_names() {
        assert_eq!(parse_color(&json!("Rouge")).unwrap(), [255, 0, 0]);
        assert_eq!(parse_color(&json!("warm white")).unwrap(), [255, 200, 130]);
        assert_eq!(parse_color(&json!("#00ff80")).unwrap(), [0, 255, 128]);
        assert_eq!(parse_color(&json!({"r": 10, "g": 20, "b": 30})).unwrap(), [10, 20, 30]);
        assert!(parse_color(&json!("plaid")).is_err());
        assert!(color_name([128, 0, 0]).starts_with("rouge"));
        assert_eq!(norm("  Lyres_Spot  É "), "lyres spot e");
        assert_eq!(parse_shape("pan_sweep").unwrap(), FxShape::PanSweep);
        assert_eq!(parse_shape("chenillard").unwrap(), FxShape::Chase);
        assert!(parse_shape("zigzag").is_err());
    }
}
