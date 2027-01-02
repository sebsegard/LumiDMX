//! Couche d'actions de haut niveau pour les assistants IA, indépendante du protocole (le serveur
//! MCP, `crate::mcp`, n'en est qu'une façade). Voir docs/MCP.md.
//!
//! Les lectures partent de l'instantané du moteur (`Engine::snapshot`, le même que celui envoyé à
//! une interface qui se connecte) : aucune donnée n'est dupliquée, et rien ne dépend d'un matériel
//! particulier.
//!
//! Les modifications du projet passent par `Engine::edit_show` : la demande est traduite sur une
//! copie du show (`compose`), puis la copie remplace le show d'un coup (ou rien, en cas d'erreur
//! ou d'essai `dry_run`). Le show d'avant est gardé comme point de retour (`undo`). La lecture et
//! la prévisualisation passent par des `Command` ordinaires.

pub mod audio;
pub mod compose;
pub mod fixtures;
pub mod live;
pub mod plateau;
pub mod rig;

use crate::engine::{Command, Engine, Event};
use crate::fixture::Library;
use crate::show::{folder_path, PresetKind, QuickKind, Show};
use crate::timeline::{Clip, ClipTarget, Setlist, TimelinePatch, MAX_LANES};
use compose::{find_timeline, norm, Ctx};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// Guides pour l'IA (embarqués dans l'exécutable) : nom, titre, texte Markdown.
pub const GUIDES: &[(&str, &str, &str)] = &[
    ("style", "Guide de style : composer un show par genre (en rôles, pour tout parc)", include_str!("guides/style.md")),
    ("effets", "Guide des effets : formes, réglages, limites, valeurs de départ", include_str!("guides/effets.md")),
    ("fixtures", "Guide : écrire une définition de fixture à partir d'une notice", include_str!("guides/fixtures.md")),
    ("plan", "Guide : du plan de feu au patch et à la vue 3D", include_str!("guides/plan.md")),
];

/// Texte d'un guide par son nom.
pub fn guide(name: &str) -> Result<&'static str, String> {
    let n = compose::norm(name);
    GUIDES
        .iter()
        .find(|(k, _, _)| *k == n || (n == "effects" && *k == "effets"))
        .map(|(_, _, t)| *t)
        .ok_or_else(|| format!("guide « {name} » inconnu ; guides : {}", GUIDES.iter().map(|(k, _, _)| *k).collect::<Vec<_>>().join(", ")))
}

/// Points de retour gardés pour `undo`.
const MAX_UNDO: usize = 30;

/// Point de retour : le show avant une modification par l'IA, et l'empreinte du show juste après
/// (pour savoir si quelqu'un l'a modifié depuis, dans l'interface).
struct Checkpoint {
    label: String,
    at: SystemTime,
    before: Show,
    after: u64,
}

/// Point d'entrée des actions IA (partagé par les connexions MCP).
pub struct Ai {
    engine: Arc<Engine>,
    /// Enveloppes audio déjà calculées : fichier → (date de modification, enveloppes).
    /// Le décodage d'un morceau prend une à deux secondes ; les analyses suivantes sont immédiates.
    cache: Mutex<HashMap<String, (SystemTime, Arc<audio::Features>)>>,
    history: Mutex<Vec<Checkpoint>>,
    /// Effets live chargés par une prévisualisation de scène (arrêtés à la fin de l'aperçu).
    preview_fx: Mutex<Vec<u32>>,
}

/// Empreinte d'un show (contenu sérialisé).
fn show_hash(s: &Show) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_vec(s).unwrap_or_default().hash(&mut h);
    h.finish()
}

fn flag(a: &Value, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn list<'a>(a: &'a Value, k: &str) -> &'a [Value] {
    a.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn text(a: &Value, k: &str) -> Option<String> {
    a.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// Groupe par id ou par nom.
fn find_group(show: &Show, v: &Value) -> Result<u32, String> {
    if let Some(id) = v.as_u64() {
        return show.groups.iter().find(|g| g.id == id as u32).map(|g| g.id).ok_or(format!("groupe {id} introuvable"));
    }
    let q = norm(v.as_str().ok_or("groupe : id ou nom attendu")?);
    show.groups.iter().find(|g| norm(&g.name) == q).map(|g| g.id).ok_or(format!("groupe « {q} » introuvable"))
}

/// Ajoute `dry_run: true` au résultat d'un essai.
fn mark_dry(mut v: Value, dry: bool) -> Value {
    if dry {
        v["dry_run"] = json!(true);
        v["note"] = json!("essai : rien n'a été modifié ; relancer sans dry_run pour appliquer");
    }
    v
}

/// Arrondi au millième (affichage des secondes).
fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

impl Ai {
    pub fn new(engine: Arc<Engine>) -> Arc<Self> {
        Arc::new(Self { engine, cache: Mutex::new(HashMap::new()), history: Mutex::new(vec![]), preview_fx: Mutex::new(vec![]) })
    }

    fn snapshot(&self) -> Vec<Event> {
        self.engine.snapshot()
    }

    /// État de la console : sorties, lecture, live en cours.
    pub fn status(&self) -> Value {
        let mut v = json!({});
        for ev in self.snapshot() {
            match ev {
                Event::Project { name, dirty } => {
                    v["project"] = json!({ "name": name, "modified": dirty });
                }
                Event::Output(o) => {
                    v["usb_output"] = json!({ "connected": o.connected, "device": o.device, "fps": o.fps, "error": o.error });
                }
                Event::ArtNet { config, status } => {
                    v["artnet"] = json!({ "config": config, "sending": status.sending, "error": status.error });
                }
                Event::Master { v: m } => v["grand_master"] = json!(r3(m as f64 / 255.0)),
                Event::Blackout { on } => v["blackout"] = json!(on),
                Event::Universes { count } => v["universes"] = json!(count),
                Event::Programmer { values } => v["programmer_fixtures"] = json!(values.len()),
                Event::Fx { effects, bpm } => {
                    v["bpm"] = json!(r3(bpm as f64));
                    v["live_effects"] = json!({ "total": effects.len(), "on": effects.iter().filter(|e| e.on).count() });
                }
                Event::Quick { active, .. } => v["quick_buttons_on"] = json!(active),
                Event::Transport(t) => {
                    v["timeline"] = json!({
                        "selected": t.current, "playing": t.playing, "on_output": t.active,
                        "position": r3(t.pos), "audio": t.audio, "music_duration": t.music.map(r3),
                        "error": t.error, "setlist_index": t.setlist,
                    });
                }
                _ => {}
            }
        }
        v
    }

    /// Matériel : fixtures, capacités, rôles, groupes.
    pub fn rig(&self) -> rig::Rig {
        let (mut fixtures, mut groups, mut universes) = (vec![], vec![], 1);
        for ev in self.snapshot() {
            match ev {
                Event::Patch { fixtures: f } => fixtures = f,
                Event::Groups { groups: g } => groups = g,
                Event::Universes { count } => universes = count,
                _ => {}
            }
        }
        let presets = self.engine.read_show(|s, _| s.presets.clone());
        rig::describe(&fixtures, &groups, universes, &presets)
    }

    /// Contenu du projet : dossiers, scènes, chasers, grille Live, timelines, enchaînement.
    pub fn show(&self) -> Value {
        let mut v = json!({});
        let mut timelines = vec![];
        let mut setlist = None;
        for ev in self.snapshot() {
            match ev {
                Event::Project { name, .. } => v["project"] = json!(name),
                Event::Folders { folders } => v["folders"] = json!(folders),
                Event::Scenes { scenes } => {
                    v["scenes"] = json!(scenes
                        .iter()
                        .map(|s| json!({ "id": s.id, "name": s.name, "folder": s.folder, "fixtures": s.fixtures, "effects": s.effects }))
                        .collect::<Vec<_>>());
                }
                Event::Chasers { chasers } => {
                    v["chasers"] = json!(chasers
                        .iter()
                        .map(|c| json!({ "id": c.id, "name": c.name, "folder": c.folder, "steps": c.steps, "hold_ms": c.hold_ms, "fade_ms": c.fade_ms, "beats": c.beats }))
                        .collect::<Vec<_>>());
                }
                Event::CueLists { cuelists } => {
                    v["cuelists"] = json!(cuelists
                        .iter()
                        .map(|l| json!({ "id": l.id, "name": l.name, "folder": l.folder, "cues": l.cues.len(), "tracking": l.tracking, "wrap": l.wrap }))
                        .collect::<Vec<_>>());
                }
                Event::Timelines { timelines: t } => timelines = t,
                Event::Setlist { setlist: s } => setlist = Some(s),
                _ => {}
            }
        }
        v["timelines"] = json!(timelines
            .iter()
            .map(|t| {
                let bars = t.bpm.map(|b| ((t.duration - t.offset).max(0.0) / (240.0 / b as f64)).ceil() as u32);
                json!({ "id": t.id, "name": t.name, "audio": t.audio, "duration": r3(t.duration), "bpm": t.bpm.map(|b| (b as f64 * 100.0).round() / 100.0),
                        "first_beat": r3(t.offset), "bars": bars, "clips": t.clips.len() })
            })
            .collect::<Vec<_>>());
        if let Some(s) = setlist {
            let name = |id: &u32| timelines.iter().find(|t| t.id == *id).map(|t| t.name.clone()).unwrap_or_else(|| format!("#{id}"));
            v["setlist"] = json!({ "items": s.items.iter().map(name).collect::<Vec<_>>(), "gap": s.gap, "auto": s.auto });
        }
        v["live"] = self.engine.read_show(|s, _| live::describe(s));
        v
    }

    /// Fichiers audio du projet (data/audio), avec leur durée si déjà analysés.
    pub fn list_audio(&self) -> Value {
        let dir = self.engine.audio_dir();
        let mut list = vec![];
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let cache = self.cache.lock().unwrap();
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let lower = name.to_lowercase();
                if !(lower.ends_with(".mp3") || lower.ends_with(".wav") || lower.ends_with(".flac")) {
                    continue;
                }
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                let mut item = json!({ "file": name, "size_mb": (size as f64 / 1048576.0 * 10.0).round() / 10.0 });
                if let Some((_, f)) = cache.get(&name) {
                    item["duration"] = json!(r3(f.duration));
                }
                list.push(item);
            }
        }
        list.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
        json!({ "folder": dir.display().to_string(), "files": list })
    }

    /// Chemin d'un fichier audio du projet (nom simple, sans dossier).
    fn audio_path(&self, file: &str) -> Result<PathBuf, String> {
        let name = file.trim();
        if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
            return Err("nom de fichier attendu, tel que donné par list_audio".into());
        }
        let p = self.engine.audio_dir().join(name);
        if !p.is_file() {
            return Err(format!("« {name} » introuvable dans les musiques du projet (voir list_audio)"));
        }
        Ok(p)
    }

    /// Analyse d'une musique (bloquant : décodage au premier appel ; à lancer hors du runtime async).
    pub fn analyze_audio(&self, file: &str, opt: audio::Options) -> Result<audio::Analysis, String> {
        let path = self.audio_path(file)?;
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let key = file.trim().to_string();
        let cached = self.cache.lock().unwrap().get(&key).filter(|(t, _)| *t == mtime).map(|(_, f)| f.clone());
        let feats = match cached {
            Some(f) => f,
            None => {
                let (samples, sr) = audio::decode(&path)?;
                let f = Arc::new(audio::Features::compute(&samples, sr));
                self.cache.lock().unwrap().insert(key, (mtime, f.clone()));
                f
            }
        };
        audio::analyze(&feats, opt)
    }

    // ——— Lecture détaillée ———

    /// Contenu lisible d'une scène.
    pub fn get_scene(&self, a: &Value) -> Result<Value, String> {
        self.engine.read_show(|show, res| {
            let ctx = Ctx::new(show, res);
            let id = ctx.scene(a.get("scene").ok_or("paramètre « scene » manquant")?)?;
            let s = show.scenes.iter().find(|s| s.id == id).expect("scène trouvée");
            Ok(json!({ "id": s.id, "name": s.name, "folder": s.folder, "content": compose::describe_scene(&ctx, &s.values, &s.effects, &s.refs) }))
        })
    }

    /// Propriétés et clips d'une timeline.
    pub fn get_timeline(&self, a: &Value) -> Result<Value, String> {
        self.engine.read_show(|show, res| {
            let ctx = Ctx::new(show, res);
            let id = ctx.timeline(a.get("timeline").ok_or("paramètre « timeline » manquant")?)?;
            let t = show.timelines.iter().find(|t| t.id == id).expect("timeline trouvée");
            let bars = t.bpm.map(|b| ((t.duration - t.offset).max(0.0) / (240.0 / b as f64)).ceil() as u32);
            Ok(json!({
                "id": t.id, "name": t.name, "audio": t.audio, "duration": r3(t.duration),
                "bpm": t.bpm.map(|b| (b as f64 * 1000.0).round() / 1000.0), "first_beat": r3(t.offset), "bars": bars,
                "lanes": MAX_LANES, "note": "piste 0 = prioritaire pour les couleurs et positions ; les intensités se cumulent",
                "clips": compose::describe_clips(&ctx, t),
            }))
        })
    }

    // ——— Modifications ———

    /// Garde un point de retour après une modification réussie.
    fn checkpoint(&self, label: String, before: Show) {
        let after = self.engine.read_show(|s, _| show_hash(s));
        let mut h = self.history.lock().unwrap();
        h.push(Checkpoint { label, at: SystemTime::now(), before, after });
        if h.len() > MAX_UNDO {
            h.remove(0);
        }
    }

    /// Modification du show : essai (`dry_run`) ou application avec point de retour.
    fn edit<R: Into<Value>>(&self, a: &Value, label: String, f: impl FnOnce(&mut Show, &[crate::show::Resolved]) -> Result<R, String>) -> Result<Value, String> {
        self.edit_lib(a, label, |s, r, _| f(s, r))
    }

    /// Comme `edit`, avec la bibliothèque de fixtures (patch).
    fn edit_lib<R: Into<Value>>(&self, a: &Value, label: String, f: impl FnOnce(&mut Show, &[crate::show::Resolved], &Library) -> Result<R, String>) -> Result<Value, String> {
        let dry = flag(a, "dry_run");
        let (r, before) = self.engine.edit_show(dry, f)?;
        if !dry {
            self.checkpoint(label, before);
        }
        Ok(mark_dry(r.into(), dry))
    }

    /// Crée ou remplace une scène à partir de looks génériques et d'effets.
    pub fn save_scene(&self, a: &Value) -> Result<Value, String> {
        let name = text(a, "name");
        let folder = text(a, "folder");
        let (looks, effects) = (list(a, "looks"), list(a, "effects"));
        if looks.is_empty() && effects.is_empty() {
            return Err("« looks » et « effects » vides : rien à enregistrer".into());
        }
        let label = format!("save_scene « {} »", name.clone().unwrap_or_default());
        self.edit(a, label, |show, res| {
            let ctx = Ctx::new(show, res);
            let built = compose::build_scene(&ctx, looks, effects)?;
            let content = compose::describe_scene(&ctx, &built.values, &built.effects, &built.refs);
            let existing = match a.get("id") {
                Some(v) => Some(ctx.scene(v)?),
                None => {
                    let f = folder_path(folder.as_deref().unwrap_or(""))?;
                    name.as_ref().and_then(|n| show.scenes.iter().find(|s| norm(&s.name) == norm(n) && s.folder == f).map(|s| s.id))
                }
            };
            if existing.is_none() && name.is_none() {
                return Err("paramètre « name » manquant".into());
            }
            drop(ctx);
            let id = show.scene_record(existing, name.clone(), built.values, folder.clone(), Some(built.effects))?;
            if let Some(s) = show.scenes.iter_mut().find(|s| s.id == id) {
                s.refs = built.refs;
                if let Some(f) = &folder {
                    s.folder = folder_path(f)?;
                }
            }
            let mut out = json!({ "scene": id, "action": if existing.is_some() { "remplacée" } else { "créée" }, "content": content });
            if !built.warnings.is_empty() {
                out["warnings"] = json!(built.warnings);
            }
            Ok(out)
        })
    }

    /// Crée ou modifie une timeline. Avec une musique et sans tempo donné, le tempo et le premier
    /// temps viennent de l'analyse (bloquant au premier appel : décodage).
    pub fn save_timeline(&self, a: &Value) -> Result<Value, String> {
        let name = text(a, "name");
        let audio = text(a, "audio");
        let num = |k: &str| a.get(k).and_then(Value::as_f64);
        let (mut bpm, mut first, mut duration) = (num("bpm"), num("first_beat"), num("duration"));
        let mut analysed = false;
        if let Some(au) = &audio {
            self.audio_path(au)?;
            if bpm.is_none() || first.is_none() || duration.is_none() {
                let an = self.analyze_audio(au, audio::Options::default())?;
                analysed = bpm.is_none() || first.is_none();
                bpm = bpm.or(Some(an.bpm));
                first = first.or(Some(an.first_beat));
                // Fin du son (+ 1 s pour une dernière résonance), pas le bout du fichier : beaucoup
                // de MP3 finissent par plusieurs secondes de silence, le show s'arrête avec la musique.
                duration = duration.or(Some((an.music_end + 1.0).min(an.duration)));
            }
        }
        let label = format!("save_timeline « {} »", name.clone().unwrap_or_default());
        self.edit(a, label, |show, _| {
            let (id, created) = match a.get("id") {
                Some(v) => (find_timeline(show, v)?, false),
                None => {
                    let n = name.clone().ok_or("paramètre « name » (ou « id ») manquant")?;
                    match show.timelines.iter().find(|t| norm(&t.name) == norm(&n)) {
                        Some(t) => (t.id, false),
                        None => (show.timeline_create(Some(n)), true),
                    }
                }
            };
            let t = show.timelines.iter_mut().find(|t| t.id == id).expect("timeline trouvée");
            t.apply(TimelinePatch {
                name: if a.get("id").is_some() { name.clone() } else { None },
                audio: audio.clone().map(Some),
                duration,
                bpm: bpm.map(|b| Some(b as f32)),
                offset: first,
            })?;
            let bars = t.bpm.map(|b| ((t.duration - t.offset).max(0.0) / (240.0 / b as f64)).ceil() as u32);
            let mut out = json!({
                "timeline": id, "action": if created { "créée" } else { "modifiée" }, "name": t.name, "audio": t.audio,
                "duration": r3(t.duration), "bpm": t.bpm.map(|b| r3(b as f64)), "first_beat": r3(t.offset), "bars": bars,
            });
            if analysed {
                out["note"] = json!("tempo et premier temps repris de l'analyse : à confirmer avec l'utilisateur");
            }
            Ok(out)
        })
    }

    /// Pose des clips sur une timeline (ajout, remplacement complet ou d'une plage).
    pub fn set_clips(&self, a: &Value) -> Result<Value, String> {
        let mode = text(a, "mode").unwrap_or_else(|| "add".into());
        let clips = list(a, "clips");
        let remove_ids: Vec<u32> = list(a, "remove_ids").iter().filter_map(Value::as_u64).map(|x| x as u32).collect();
        self.edit(a, format!("set_clips ({mode})"), |show, res| {
            let ctx = Ctx::new(show, res);
            let tid = ctx.timeline(a.get("timeline").ok_or("paramètre « timeline » manquant")?)?;
            let tl = show.timelines.iter().find(|t| t.id == tid).expect("timeline trouvée").clone();
            let mut new = Vec::new();
            let mut warnings = Vec::new();
            for (i, c) in clips.iter().enumerate() {
                let e = |m: String| format!("clip {} : {m}", i + 1);
                let lane = c.get("lane").and_then(Value::as_u64).unwrap_or(0);
                if lane >= MAX_LANES as u64 {
                    return Err(e(format!("piste 0 à {} ", MAX_LANES - 1)));
                }
                let start = compose::parse_time(c.get("start").ok_or_else(|| e("« start » manquant".into()))?, &tl).map_err(e)?;
                let len = match (c.get("end"), c.get("len")) {
                    (Some(end), _) => compose::parse_time(end, &tl).map_err(e)? - start,
                    (None, Some(l)) => compose::parse_dur(l, &tl).map_err(e)?,
                    _ => return Err(e("« end » ou « len » manquant".into())),
                };
                if len < 0.05 {
                    return Err(e(format!("fin avant le début (durée {len:.3} s)")));
                }
                let target = if let Some(s) = c.get("scene") {
                    ClipTarget::Scene(ctx.scene(s).map_err(e)?)
                } else if let Some(s) = c.get("chaser") {
                    ClipTarget::Chaser(ctx.chaser(s).map_err(e)?)
                } else if let Some(q) = c.get("quick").and_then(Value::as_str) {
                    ClipTarget::Quick(serde_json::from_value::<QuickKind>(json!(norm(q))).map_err(|_| e("quick : strobe, blinder ou magic".into()))?)
                } else {
                    return Err(e("« scene », « chaser » ou « quick » manquant".into()));
                };
                let dur = |k: &str| c.get(k).map(|v| compose::parse_dur(v, &tl)).transpose().map(|x| x.unwrap_or(0.0));
                let fade_in = dur("fade_in").map_err(e)?;
                let fade_out = dur("fade_out").map_err(e)?;
                if fade_in + fade_out > len + 1e-6 {
                    warnings.push(e("fondus plus longs que le clip : raccourcis".into()));
                }
                if start + len > tl.duration + 0.01 {
                    warnings.push(e(format!("finit après la fin de la timeline ({:.1} s)", tl.duration)));
                }
                let level = c.get("level").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                new.push(Clip { id: 0, lane: lane as u8, start, len, target, fade_in, fade_out, level });
            }
            drop(ctx);
            let t = show.timelines.iter_mut().find(|t| t.id == tid).expect("timeline trouvée");
            let before = t.clips.len();
            match mode.as_str() {
                "add" => {}
                "replace_all" => t.clips.clear(),
                "replace_range" => {
                    let from = compose::parse_time(a.get("from").ok_or("replace_range : « from » manquant")?, &tl)?;
                    let to = compose::parse_time(a.get("to").ok_or("replace_range : « to » manquant")?, &tl)?;
                    t.clips.retain(|c| c.start < from - 1e-6 || c.start >= to - 1e-6);
                }
                m => return Err(format!("mode « {m} » : add, replace_all ou replace_range")),
            }
            t.clips.retain(|c| !remove_ids.contains(&c.id));
            let removed = before - t.clips.len();
            let ids: Vec<u32> = new.into_iter().map(|c| t.save_clip(c)).collect();
            // Recouvrements sur une même piste (souvent involontaires).
            let mut by_lane: Vec<&Clip> = t.clips.iter().collect();
            by_lane.sort_by(|x, y| x.lane.cmp(&y.lane).then(x.start.total_cmp(&y.start)));
            for w in by_lane.windows(2) {
                if w[0].lane == w[1].lane && w[1].start < w[0].end() - 0.01 && (ids.contains(&w[0].id) || ids.contains(&w[1].id)) {
                    warnings.push(format!("piste {} : clips {} et {} se recouvrent à {:.2} s", w[0].lane, w[0].id, w[1].id, w[1].start));
                }
            }
            let mut out = json!({ "timeline": tid, "added": ids, "removed": removed, "total": t.clips.len() });
            if !warnings.is_empty() {
                out["warnings"] = json!(warnings);
            }
            Ok(out)
        })
    }

    /// Crée ou remplace une liste de cues (même nom dans le même dossier, ou id donné).
    pub fn save_cuelist(&self, a: &Value) -> Result<Value, String> {
        let name = text(a, "name").ok_or("paramètre « name » manquant")?;
        let folder = text(a, "folder");
        self.edit(a, format!("save_cuelist « {name} »"), |show, res| {
            let ctx = Ctx::new(show, res);
            let secs = |c: &Value, k: &str| c.get(k).and_then(Value::as_f64).map(|s| (s.max(0.0) * 1000.0).round() as u32);
            let mut cues = Vec::new();
            for (i, c) in list(a, "cues").iter().enumerate() {
                let scene = ctx.scene(c.get("scene").ok_or(format!("cue {} : « scene » manquant", i + 1))?).map_err(|e| format!("cue {} : {e}", i + 1))?;
                cues.push(crate::show::Cue { scene, name: text(c, "name"), fade_ms: secs(c, "fade").unwrap_or(0), delay_ms: secs(c, "delay").unwrap_or(0), follow_ms: secs(c, "follow") });
            }
            if cues.is_empty() {
                return Err("« cues » vide".into());
            }
            let f = folder_path(folder.as_deref().unwrap_or(""))?;
            let existing = match a.get("id").and_then(Value::as_u64) {
                Some(id) => Some(id as u32),
                None => show.cuelists.iter().find(|l| norm(&l.name) == norm(&name) && l.folder == f).map(|l| l.id),
            };
            drop(ctx);
            let n = cues.len();
            let id = show.cuelist_save(existing, name.clone(), cues, flag(a, "tracking"), flag(a, "wrap"), folder.clone())?;
            Ok(json!({ "cuelist": id, "action": if existing.is_some() { "remplacée" } else { "créée" }, "cues": n,
                       "note": "à jouer depuis un playback (vue Live) : chaque GO passe à la cue suivante" }))
        })
    }

    /// Enchaînement des timelines.
    pub fn set_setlist(&self, a: &Value) -> Result<Value, String> {
        self.edit(a, "set_setlist".into(), |show, _| {
            let items = list(a, "items").iter().map(|v| find_timeline(show, v)).collect::<Result<Vec<_>, _>>()?;
            let cur = show.setlist.clone();
            let ids: Vec<u32> = show.timelines.iter().map(|t| t.id).collect();
            show.setlist = Setlist {
                items,
                gap: a.get("gap").and_then(Value::as_f64).unwrap_or(cur.gap),
                auto: a.get("auto").and_then(Value::as_bool).unwrap_or(cur.auto),
            }
            .sanitize(|id| ids.contains(&id));
            let names: Vec<String> = show.setlist.items.iter().filter_map(|id| show.timelines.iter().find(|t| t.id == *id).map(|t| t.name.clone())).collect();
            Ok(json!({ "items": names, "gap": show.setlist.gap, "auto": show.setlist.auto }))
        })
    }

    /// Supprime des scènes, chasers, timelines ou dossiers.
    pub fn delete_items(&self, a: &Value) -> Result<Value, String> {
        let kind = text(a, "kind").ok_or("paramètre « kind » manquant : scene, chaser, timeline, folder, group, position ou fixture")?;
        let items = list(a, "items");
        if items.is_empty() {
            return Err("« items » vide".into());
        }
        self.edit(a, format!("delete_items ({kind})"), |show, res| {
            let mut done = Vec::new();
            for it in items {
                match norm(&kind).as_str() {
                    "scene" => {
                        let id = Ctx::new(show, res).scene(it)?;
                        done.push(show.scenes.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default());
                        show.scene_delete(id);
                    }
                    "chaser" => {
                        let id = Ctx::new(show, res).chaser(it)?;
                        done.push(show.chasers.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default());
                        show.chaser_delete(id);
                    }
                    "timeline" => {
                        let id = find_timeline(show, it)?;
                        done.push(show.timelines.iter().find(|t| t.id == id).map(|t| t.name.clone()).unwrap_or_default());
                        show.timelines.retain(|t| t.id != id);
                        show.setlist.items.retain(|x| *x != id);
                    }
                    "folder" => {
                        let p = it.as_str().ok_or("dossier : chemin attendu (« A » ou « A/B »)")?;
                        show.folder_delete(p)?;
                        done.push(p.to_string());
                    }
                    "group" => {
                        let g = find_group(show, it)?;
                        done.push(show.groups.iter().find(|x| x.id == g).map(|x| x.name.clone()).unwrap_or_default());
                        show.group_delete(g);
                    }
                    "position" | "preset" => {
                        let id = match it.as_u64() {
                            Some(id) => show.presets.iter().find(|p| p.id == id as u32).map(|p| p.id).ok_or(format!("preset {id} introuvable"))?,
                            None => {
                                let q = norm(it.as_str().ok_or("preset : nom ou id attendu")?);
                                show.presets.iter().find(|p| norm(&p.name) == q).map(|p| p.id).ok_or(format!("preset « {q} » introuvable"))?
                            }
                        };
                        done.push(show.presets.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default());
                        show.preset_delete(id);
                    }
                    "fixture" => {
                        let ids = Ctx::new(show, res).targets(it)?;
                        done.extend(show.fixtures.iter().filter(|f| ids.contains(&f.id)).map(|f| f.name.clone()));
                        show.remove(&ids);
                    }
                    k => return Err(format!("kind « {k} » : scene, chaser, timeline, folder, group, preset (ou position) ou fixture")),
                }
            }
            let mut out = json!({ "deleted": done });
            if norm(&kind) == "folder" {
                out["note"] = json!("le contenu des dossiers supprimés remonte d'un niveau");
            }
            Ok(out)
        })
    }

    /// Revient en arrière (ou liste les points de retour).
    pub fn undo(&self, a: &Value) -> Result<Value, String> {
        let mut h = self.history.lock().unwrap();
        let fmt_list = |h: &[Checkpoint]| -> Vec<Value> {
            h.iter()
                .rev()
                .enumerate()
                .map(|(i, c)| {
                    let ago = c.at.elapsed().map(|d| d.as_secs()).unwrap_or(0);
                    json!({ "steps": i + 1, "undoes": c.label, "seconds_ago": ago })
                })
                .collect()
        };
        if flag(a, "list") {
            return Ok(json!({ "checkpoints": fmt_list(&h) }));
        }
        let steps = a.get("steps").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
        if steps > h.len() {
            return Err(format!("{} point(s) de retour disponible(s) seulement (modifications faites par l'IA depuis le démarrage du moteur)", h.len()));
        }
        let last = h.last().expect("historique non vide");
        let current = self.engine.read_show(|s, _| show_hash(s));
        if current != last.after && !flag(a, "force") {
            return Err("le projet a été modifié depuis la dernière action de l'IA (dans l'interface ?) : revenir en arrière annulerait aussi ces changements. Demander à l'utilisateur, puis relancer avec force: true".into());
        }
        let target = h[h.len() - steps].before.clone();
        self.engine.edit_show(false, |show, _, _| {
            *show = target;
            Ok(())
        })?;
        let keep = h.len() - steps;
        let undone: Vec<String> = h.drain(keep..).rev().map(|c| c.label).collect();
        Ok(json!({ "undone": undone, "remaining": h.len() }))
    }

    // ——— Matériel ———

    /// Modèles de la bibliothèque correspondant à une recherche (tous les mots, sans accents).
    pub fn search_fixtures(&self, a: &Value) -> Result<Value, String> {
        let q = norm(&text(a, "query").ok_or("paramètre « query » manquant (fabricant, modèle, type…)")?);
        let words: Vec<&str> = q.split(' ').collect();
        let limit = a.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 100) as usize;
        let mut found: Vec<_> = self
            .engine
            .library_entries()
            .into_iter()
            .filter(|e| {
                let hay = norm(&format!("{} {} {} {}", e.manufacturer, e.model, e.key, e.kind));
                words.iter().all(|w| hay.contains(w))
            })
            .collect();
        found.sort_by(|x, y| (&x.manufacturer, &x.model).cmp(&(&y.manufacturer, &y.model)));
        let total = found.len();
        let results: Vec<Value> = found
            .into_iter()
            .take(limit)
            .map(|e| {
                json!({ "model": e.key, "manufacturer": e.manufacturer, "name": e.model, "kind": e.kind,
                        "modes": e.modes.iter().map(|m| json!({ "mode": m.name, "channels": m.channels })).collect::<Vec<_>>() })
            })
            .collect();
        let mut out = json!({ "total": total, "results": results });
        if total == 0 {
            out["note"] = json!("aucun modèle trouvé : essayer d'autres mots, ou demander à l'utilisateur d'importer la définition (fichier .qxf de QLC+ ou .json d'Open Fixture Library) dans la bibliothèque, depuis l'onglet Patch de l'interface");
        }
        Ok(out)
    }

    /// Définition d'un modèle de la bibliothèque, au format de save_fixture_def.
    pub fn get_fixture_def(&self, a: &Value) -> Result<Value, String> {
        let key = text(a, "model").ok_or("paramètre « model » manquant (clé donnée par search_fixtures)")?;
        let d = self.engine.fixture_def(&key).ok_or(format!("modèle « {key} » absent de la bibliothèque (voir search_fixtures)"))?;
        let (_, modes, warnings) = fixtures::review(&d)?;
        let mut extra = serde_json::Map::new();
        extra.insert("definition".into(), fixtures::to_json(&d));
        Ok(fixtures::result(&key, modes, warnings, extra))
    }

    /// Crée ou remplace une définition de fixture (bibliothèque de l'utilisateur, data/fixtures).
    /// Avec dry_run : seulement ce que LumiDMX en comprend et les avertissements.
    pub fn save_fixture_def(&self, a: &Value) -> Result<Value, String> {
        let d = fixtures::parse_def(a.get("definition").ok_or("paramètre « definition » manquant")?)?;
        let (key, modes, mut warnings) = fixtures::review(&d)?;
        let dry = flag(a, "dry_run");
        let existing = self.library_source(&key);
        let patched: Vec<(String, String)> = self.engine.read_show(|s, _| s.fixtures.iter().filter(|f| f.def == key).map(|f| (f.name.clone(), f.mode.clone())).collect());
        let broken = fixtures::broken_modes(&patched, &d);
        if !broken.is_empty() {
            warnings.push(format!("ces fixtures du patch utilisent un mode qui disparaît et n'émettront plus rien : {}", broken.join(", ")));
        }
        let mut extra = serde_json::Map::new();
        if let Some(src) = &existing {
            extra.insert("replaces".into(), json!(format!("définition existante ({src})")));
            if !patched.is_empty() {
                extra.insert("patched".into(), json!(patched.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()));
            }
        }
        if dry {
            return Ok(mark_dry(fixtures::result(&key, modes, warnings, extra), true));
        }
        if self.engine.ai_locked() {
            return Err("mode spectacle actif : les modifications par l'IA sont désactivées (à lever par l'utilisateur dans l'onglet Projet)".into());
        }
        if existing.is_some() && !flag(a, "overwrite") {
            return Err(format!(
                "« {key} » existe déjà dans la bibliothèque ({}) : demander à l'utilisateur, puis relancer avec overwrite: true pour la remplacer (get_fixture_def pour partir de l'existante)",
                existing.unwrap_or_default()
            ));
        }
        let saved = self.engine.save_fixture(d)?;
        extra.insert("note".into(), json!(format!("enregistrée dans la bibliothèque de l'utilisateur ; à patcher avec patch_fixtures (model « {saved} »). Pas d'undo pour une définition : garder l'ancienne (get_fixture_def) avant de la remplacer")));
        Ok(fixtures::result(&saved, modes, warnings, extra))
    }

    /// Provenance d'un modèle de la bibliothèque (None s'il n'existe pas).
    fn library_source(&self, key: &str) -> Option<String> {
        self.engine.library_entries().into_iter().find(|e| e.key == key).map(|e| e.source)
    }

    /// Patche des fixtures (première place libre par défaut) et les range éventuellement dans un groupe.
    pub fn patch_fixtures(&self, a: &Value) -> Result<Value, String> {
        let key = text(a, "model").ok_or("paramètre « model » manquant (clé donnée par search_fixtures)")?;
        let count = a.get("count").and_then(Value::as_u64).unwrap_or(1).clamp(1, 512) as u16;
        let name = text(a, "name");
        let universe = a.get("universe").and_then(Value::as_u64).map(|u| u.clamp(1, crate::engine::MAX_UNIVERSES as u64) as u8 - 1);
        let address = a.get("address").and_then(Value::as_u64).map(|x| x.clamp(1, 512) as u16);
        let group = text(a, "group");
        // Adresses une par une (plan de feu) : (univers, adresse), « 2.37 » ou 37 dans `universe`.
        let spots: Vec<(u8, u16)> = list(a, "addresses")
            .iter()
            .map(|v| {
                let bad = || format!("adresse {v} : entier 1..512, ou texte « univers.adresse » (ex. \"2.37\")");
                let (u, x) = match (v.as_u64(), v.as_str()) {
                    (Some(x), _) => (universe.map_or(1, |u| u as u64 + 1), x),
                    (None, Some(s)) => match s.trim().split_once(['.', '/', ':']) {
                        Some((u, x)) => (u.trim().parse().map_err(|_| bad())?, x.trim().parse().map_err(|_| bad())?),
                        None => (universe.map_or(1, |u| u as u64 + 1), s.trim().parse().map_err(|_| bad())?),
                    },
                    _ => return Err(bad()),
                };
                if !(1..=crate::engine::MAX_UNIVERSES as u64).contains(&u) || !(1..=512).contains(&x) {
                    return Err(bad());
                }
                Ok((u as u8 - 1, x as u16))
            })
            .collect::<Result<_, String>>()?;
        let names: Vec<String> = list(a, "names").iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).collect();
        if !names.is_empty() && names.len() != if spots.is_empty() { count as usize } else { spots.len() } {
            return Err(format!("« names » : un nom par appareil attendu, {} reçus", names.len()));
        }
        self.edit_lib(a, format!("patch_fixtures « {key} »"), |show, _, lib| {
            let def = lib.get(&key).ok_or(format!("modèle « {key} » absent de la bibliothèque : chercher la clé avec search_fixtures"))?;
            let mode = match text(a, "mode") {
                Some(m) => def.modes.iter().find(|x| norm(&x.name) == norm(&m)).map(|x| x.name.clone()).ok_or_else(|| {
                    format!("mode « {m} » inconnu ; modes : {}", def.modes.iter().map(|x| format!("{} ({} canaux)", x.name, x.channels.len())).collect::<Vec<_>>().join(", "))
                })?,
                None if def.modes.len() == 1 => def.modes[0].name.clone(),
                None => {
                    return Err(format!(
                        "plusieurs modes : préciser « mode » (celui réglé sur l'appareil) parmi {}",
                        def.modes.iter().map(|x| format!("{} ({} canaux)", x.name, x.channels.len())).collect::<Vec<_>>().join(", ")
                    ))
                }
            };
            let mut notes = Vec::new();
            if let Some(u) = spots.iter().map(|s| s.0).chain(universe).max() {
                if u >= show.universes.0 {
                    show.set_universes(u + 1)?;
                    notes.push(format!("le projet passe à {} univers", u + 1));
                }
            }
            let before: Vec<u32> = show.fixtures.iter().map(|f| f.id).collect();
            if spots.is_empty() {
                show.add(lib, &key, &mode, address, universe, count, name.clone())?;
            }
            for (i, (u, x)) in spots.iter().enumerate() {
                show.add(lib, &key, &mode, Some(*x), Some(*u), 1, name.clone()).map_err(|e| format!("appareil {} ({}.{x}) : {e}", i + 1, u + 1))?;
            }
            // Dans l'ordre demandé (les ids croissent), et non dans l'ordre des adresses.
            let mut new: Vec<u32> = show.fixtures.iter().map(|f| f.id).filter(|id| !before.contains(id)).collect();
            new.sort_unstable();
            for (i, id) in new.iter().enumerate() {
                let Some(f) = show.fixtures.iter_mut().find(|f| f.id == *id) else { continue };
                if let Some(n) = names.get(i).filter(|n| !n.is_empty()) {
                    f.name = n.clone();
                } else if let (false, Some(n)) = (spots.len() < 2, &name) {
                    f.name = format!("{n} {}", i + 1);
                }
            }
            let channels = def.mode(&mode).map(|(_, m)| m.channels.len()).unwrap_or(0);
            let added: Vec<Value> = show
                .fixtures
                .iter()
                .filter(|f| new.contains(&f.id))
                .map(|f| json!({ "id": f.id, "name": f.name, "address": format!("{}.{}", f.universe as u16 + 1, f.address), "channels": channels }))
                .collect();
            if let Some(g) = &group {
                match show.groups.iter_mut().find(|x| norm(&x.name) == norm(g)) {
                    Some(x) => x.fixtures.extend(new.iter().copied()),
                    None => show.group_save(None, g.clone(), new.clone())?,
                }
            }
            notes.push("régler ces adresses DMX (et le mode) sur les appareils ; pour des lyres, régler ensuite la zone de sécurité (set_zone)".into());
            Ok(json!({ "added": added, "mode": mode, "group": group, "notes": notes }))
        })
    }

    /// Crée ou modifie un groupe (remplacer, ajouter ou retirer des fixtures).
    pub fn save_group(&self, a: &Value) -> Result<Value, String> {
        let name = text(a, "name");
        let mode = text(a, "mode").unwrap_or_else(|| "replace".into());
        self.edit(a, format!("save_group « {} »", name.clone().unwrap_or_default()), |show, res| {
            let existing = match a.get("id") {
                Some(v) => Some(find_group(show, v)?),
                None => name.as_ref().and_then(|n| show.groups.iter().find(|g| norm(&g.name) == norm(n)).map(|g| g.id)),
            };
            let ids = Ctx::new(show, res).targets(a.get("fixtures").ok_or("paramètre « fixtures » manquant")?)?;
            let cur: Vec<u32> = existing.and_then(|id| show.groups.iter().find(|g| g.id == id)).map(|g| g.fixtures.clone()).unwrap_or_default();
            let list: Vec<u32> = match mode.as_str() {
                "replace" => ids,
                "add" => cur.iter().copied().chain(ids.into_iter().filter(|i| !cur.contains(i))).collect(),
                "remove" => cur.into_iter().filter(|i| !ids.contains(i)).collect(),
                m => return Err(format!("mode « {m} » : replace, add ou remove")),
            };
            let gname = name.clone().or_else(|| existing.and_then(|id| show.groups.iter().find(|g| g.id == id)).map(|g| g.name.clone())).ok_or("paramètre « name » manquant")?;
            show.group_save(existing, gname.clone(), list.clone())?;
            let id = existing.unwrap_or_else(|| show.groups.last().map(|g| g.id).unwrap_or(0));
            let names: Vec<String> = list.iter().filter_map(|i| show.fixtures.iter().find(|f| f.id == *i).map(|f| f.name.clone())).collect();
            Ok(json!({ "group": id, "name": gname, "action": if existing.is_some() { "modifié" } else { "créé" }, "fixtures": names }))
        })
    }

    /// Zone de sécurité pan / tilt (fractions 0..1 de la course) ; null = course complète.
    pub fn set_zone(&self, a: &Value) -> Result<Value, String> {
        let pair = |k: &str| -> Result<Option<Option<[f32; 2]>>, String> {
            match a.get(k) {
                None => Ok(None),
                Some(Value::Null) => Ok(Some(None)),
                Some(Value::Array(v)) if v.len() == 2 => {
                    let x = |i: usize| v[i].as_f64().map(|f| f.clamp(0.0, 1.0) as f32).ok_or(format!("{k} : [min, max] entre 0 et 1"));
                    Ok(Some(Some([x(0)?, x(1)?])))
                }
                _ => Err(format!("{k} : [min, max] entre 0 et 1, ou null pour la course complète")),
            }
        };
        let (pan, tilt) = (pair("pan")?, pair("tilt")?);
        if pan.is_none() && tilt.is_none() {
            return Err("« pan » et/ou « tilt » attendus : [min, max] (fractions de la course), ou null".into());
        }
        self.edit(a, "set_zone".into(), |show, res| {
            let ids = Ctx::new(show, res).targets(a.get("fixtures").ok_or("paramètre « fixtures » manquant")?)?;
            let mut skipped = Vec::new();
            for id in &ids {
                let moving = res.iter().find(|r| r.id == *id).is_some_and(|r| r.channels.iter().any(|c| matches!(c.attr, crate::fixture::Attr::Pan | crate::fixture::Attr::Tilt)));
                let Some(f) = show.fixtures.iter().find(|f| f.id == *id) else { continue };
                if !moving {
                    skipped.push(f.name.clone());
                    continue;
                }
                let (p, t) = (pan.unwrap_or(f.pan_range), tilt.unwrap_or(f.tilt_range));
                show.set_zone(&[*id], p, t);
            }
            let zones: Vec<Value> = show
                .fixtures
                .iter()
                .filter(|f| ids.contains(&f.id) && !skipped.contains(&f.name))
                .map(|f| {
                    let z = |r: Option<[f32; 2]>| r.map(|[a, b]| [r3(a as f64), r3(b as f64)]);
                    json!({ "fixture": f.name, "pan": z(f.pan_range), "tilt": z(f.tilt_range) })
                })
                .collect();
            let mut out = json!({ "zones": zones, "note": "null = course complète ; les positions des scènes et des effets restent des fractions de la zone" });
            if !skipped.is_empty() {
                out["warnings"] = json!([format!("sans pan / tilt, ignorées : {}", skipped.join(", "))]);
            }
            Ok(out)
        })
    }

    /// Enregistre une position nommée pour des fixtures (fractions 0..1 de leur zone). Une liste
    /// [début, fin] répartit les valeurs en éventail dans l'ordre des fixtures.
    pub fn save_position(&self, a: &Value) -> Result<Value, String> {
        let name = text(a, "name").ok_or("paramètre « name » manquant")?;
        if a.get("pan").is_none() && a.get("tilt").is_none() {
            return Err("« pan » et/ou « tilt » attendus (0..1, ou [début, fin] pour un éventail)".into());
        }
        let axis = |k: &str, i: usize, n: usize| -> Result<Option<f32>, String> {
            match a.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Number(x)) => Ok(x.as_f64().map(|v| v.clamp(0.0, 1.0) as f32)),
                Some(Value::Array(v)) if v.len() == 2 => {
                    let (s, e) = (v[0].as_f64().ok_or(format!("{k} : nombres attendus"))?, v[1].as_f64().ok_or(format!("{k} : nombres attendus"))?);
                    let t = if n > 1 { i as f64 / (n - 1) as f64 } else { 0.5 };
                    Ok(Some((s + (e - s) * t).clamp(0.0, 1.0) as f32))
                }
                _ => Err(format!("{k} : nombre 0..1 ou [début, fin]")),
            }
        };
        self.edit(a, format!("save_position « {name} »"), |show, res| {
            let ids = Ctx::new(show, res).targets(a.get("fixtures").ok_or("paramètre « fixtures » manquant")?)?;
            let existing = show.presets.iter().find(|p| p.kind == PresetKind::Position && norm(&p.name) == norm(&name)).cloned();
            let n = ids.len();
            let mut values = crate::show::Values::new();
            let mut skipped = Vec::new();
            for (i, id) in ids.iter().enumerate() {
                let Some(r) = res.iter().find(|r| r.id == *id) else { continue };
                if !r.channels.iter().any(|c| matches!(c.attr, crate::fixture::Attr::Pan | crate::fixture::Attr::Tilt)) {
                    skipped.push(show.fixtures.iter().find(|f| f.id == *id).map(|f| f.name.clone()).unwrap_or_default());
                    continue;
                }
                // Complète la position existante de cette fixture (un seul axe peut changer).
                let mut v = existing.as_ref().and_then(|p| p.values.get(id).cloned()).filter(|v| v.len() == r.channels.len()).unwrap_or_else(|| vec![None; r.channels.len()]);
                for (attr, x) in [(crate::fixture::Attr::Pan, axis("pan", i, n)?), (crate::fixture::Attr::Tilt, axis("tilt", i, n)?)] {
                    let Some(x) = x else { continue };
                    let v16 = (x as f64 * 65535.0).round() as u16;
                    for (pos, c) in r.channels.iter().enumerate() {
                        if c.attr == attr {
                            v[pos] = Some(if c.fine { (v16 & 0xff) as u8 } else { (v16 >> 8) as u8 });
                        }
                    }
                }
                values.insert(*id, v);
            }
            let id = show.preset_record(existing.map(|p| p.id), Some(name.clone()), PresetKind::Position, values)?;
            let p = show.presets.iter().find(|p| p.id == id).expect("preset enregistré").clone();
            let list: Vec<Value> = p
                .values
                .iter()
                .filter_map(|(fid, v)| {
                    let r = res.iter().find(|r| r.id == *fid)?;
                    let get = |attr| {
                        let hi = r.channels.iter().position(|c| c.attr == attr && !c.fine).and_then(|p| v[p])? as f64;
                        let lo = r.channels.iter().position(|c| c.attr == attr && c.fine).and_then(|p| v[p]).unwrap_or(0) as f64;
                        Some(r3((hi * 256.0 + lo) / 65535.0))
                    };
                    Some(json!({ "fixture": show.fixtures.iter().find(|f| f.id == *fid).map(|f| f.name.clone()), "pan": get(crate::fixture::Attr::Pan), "tilt": get(crate::fixture::Attr::Tilt) }))
                })
                .collect();
            let mut out = json!({ "position": p.name, "preset": p.id, "fixtures": list, "note": format!("preset de position, utilisable dans save_scene : \"position\": \"{}\" ; le modifier met à jour les scènes qui l'utilisent", p.name) });
            if !skipped.is_empty() {
                out["warnings"] = json!([format!("sans pan / tilt, ignorées : {}", skipped.join(", "))]);
            }
            Ok(out)
        })
    }

    /// Crée ou complète un preset (couleur, position, faisceau, intensité) à partir d'un look.
    pub fn save_preset(&self, a: &Value) -> Result<Value, String> {
        let name = text(a, "name").ok_or("paramètre « name » manquant")?;
        let kind: PresetKind = match text(a, "kind").map(|k| norm(&k)).as_deref() {
            Some("color" | "couleur") => PresetKind::Color,
            Some("position") => PresetKind::Position,
            Some("beam" | "faisceau") => PresetKind::Beam,
            Some("intensity" | "intensite") => PresetKind::Intensity,
            _ => return Err("paramètre « kind » : color, position, beam ou intensity".into()),
        };
        let mut look = a.clone();
        if let Some(o) = look.as_object_mut() {
            for k in ["name", "kind", "dry_run"] {
                o.remove(k);
            }
            let t = o.remove("fixtures").ok_or("paramètre « fixtures » manquant")?;
            o.insert("target".into(), t);
        }
        self.edit(a, format!("save_preset « {name} »"), |show, res| {
            let ctx = Ctx::new(show, res);
            let (values, warnings) = compose::build_preset(&ctx, &look, kind)?;
            let existing = show.presets.iter().find(|p| p.kind == kind && norm(&p.name) == norm(&name)).map(|p| p.id);
            let content = compose::describe_scene(&ctx, &values, &[], &Default::default());
            drop(ctx);
            let id = show.preset_record(existing, Some(name.clone()), kind, values)?;
            let used = show.scenes.iter().filter(|s| s.refs.values().any(|r| r.contains(&id))).count();
            let mut out = json!({ "preset": id, "name": name, "kind": kind, "action": if existing.is_some() { "complété" } else { "créé" }, "content": content,
                                  "note": format!("utilisable dans save_scene : \"preset\": \"{name}\" ; scènes qui l'utilisent (mises à jour) : {used}") });
            if !warnings.is_empty() {
                out["warnings"] = json!(warnings);
            }
            Ok(out)
        })
    }

    // ——— Prévisualisation et lecture ———

    fn live_check(&self) -> Result<(), String> {
        if self.engine.ai_locked() {
            return Err("mode spectacle actif : la prévisualisation et la lecture par l'IA sont désactivées".into());
        }
        Ok(())
    }

    fn fx_ids(&self) -> Vec<u32> {
        self.snapshot()
            .into_iter()
            .find_map(|e| match e {
                Event::Fx { effects, .. } => Some(effects.iter().map(|e| e.id).collect()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Ce qui est allumé sur la sortie (avant grand master), après le temps d'un rafraîchissement.
    fn output_now(&self) -> Value {
        std::thread::sleep(Duration::from_millis(350));
        let levels = self.engine.levels_pre();
        self.engine.read_show(|show, res| compose::describe_output(&Ctx::new(show, res), &levels))
    }

    /// Montre une scène (dans le programmer) ou une timeline à une date ; `off` termine l'aperçu.
    pub fn preview(&self, a: &Value) -> Result<Value, String> {
        self.live_check()?;
        let apply = |c: Command| self.engine.apply(c);
        if flag(a, "off") {
            apply(Command::ProgClear)?;
            for id in self.preview_fx.lock().unwrap().drain(..) {
                let _ = apply(Command::FxStop { id });
            }
            apply(Command::TlStop)?;
            return Ok(json!({ "preview": "terminé" }));
        }
        if let Some(t) = a.get("timeline") {
            let (tid, at) = self.engine.read_show(|show, _| -> Result<(u32, f64), String> {
                let id = find_timeline(show, t)?;
                let tl = show.timelines.iter().find(|x| x.id == id).expect("timeline trouvée");
                Ok((id, compose::parse_time(a.get("at").ok_or("paramètre « at » manquant")?, tl)?))
            })?;
            apply(Command::TimelineSelect { id: Some(tid) })?;
            apply(Command::TlSeek { at })?;
            return Ok(json!({ "timeline": tid, "at": r3(at), "output": self.output_now(), "note": "la timeline reste affichée à cette date ; preview {off: true} pour finir" }));
        }
        if let Some(s) = a.get("scene") {
            let id = self.engine.read_show(|show, res| Ctx::new(show, res).scene(s))?;
            let prog_used = self.snapshot().into_iter().any(|e| matches!(e, Event::Programmer { values } if !values.is_empty()));
            if prog_used && !flag(a, "force") && self.preview_fx.lock().unwrap().is_empty() {
                return Err("le programmer contient un travail en cours de l'utilisateur : l'aperçu le remplacerait. Demander à l'utilisateur, puis relancer avec force: true".into());
            }
            for fid in self.preview_fx.lock().unwrap().drain(..) {
                let _ = apply(Command::FxStop { id: fid });
            }
            let before = self.fx_ids();
            apply(Command::ProgClear)?;
            apply(Command::SceneLoad { id })?;
            let added: Vec<u32> = self.fx_ids().into_iter().filter(|x| !before.contains(x)).collect();
            *self.preview_fx.lock().unwrap() = added;
            return Ok(json!({ "scene": id, "output": self.output_now(), "note": "scène chargée dans le programmer ; preview {off: true} pour finir" }));
        }
        Err("preview : « scene », « timeline » + « at », ou « off »".into())
    }

    /// Lecture de la timeline.
    pub fn transport(&self, a: &Value) -> Result<Value, String> {
        self.live_check()?;
        let apply = |c: Command| self.engine.apply(c);
        let action = text(a, "action").ok_or("paramètre « action » : play, pause, stop ou seek")?;
        let tl = a.get("timeline").map(|t| self.engine.read_show(|show, _| find_timeline(show, t))).transpose()?;
        if let Some(id) = tl {
            apply(Command::TimelineSelect { id: Some(id) })?;
        }
        if let Some(at) = a.get("at") {
            // Instantané pris avant read_show (les deux prennent le verrou d'état).
            let cur = self.snapshot().into_iter().find_map(|e| match e {
                Event::Transport(t) => t.current,
                _ => None,
            });
            let at = self.engine.read_show(|show, _| -> Result<f64, String> {
                let id = tl.or(cur).ok_or("aucune timeline choisie")?;
                compose::parse_time(at, show.timelines.iter().find(|t| t.id == id).ok_or("timeline introuvable")?)
            })?;
            apply(Command::TlSeek { at })?;
        }
        match norm(&action).as_str() {
            "play" => apply(Command::TlPlay)?,
            "pause" => apply(Command::TlPause)?,
            "stop" => apply(Command::TlStop)?,
            "seek" => {}
            x => return Err(format!("action « {x} » : play, pause, stop ou seek")),
        }
        std::thread::sleep(Duration::from_millis(100));
        Ok(self.status()["timeline"].clone())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::engine::CHANNELS;

    /// Moteur de test : un PAR LED 7 canaux (adresse 1 : dimmer, R, G, B…) et deux lyres
    /// génériques 11 canaux (adresses 10 et 21) dans le groupe « Lyres ».
    pub fn setup() -> (Arc<Engine>, Arc<Ai>, Vec<u32>) {
        let dir = std::env::temp_dir().join(format!("lumidmx-ai-test-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        let e = Engine::new(dir);
        let add = |def: &str, mode: &str, address: u16, count: u16, name: &str| {
            e.apply(Command::PatchAdd { def: def.into(), mode: mode.into(), address: Some(address), count: Some(count), name: Some(name.into()), universe: None }).unwrap();
        };
        add("generic/led-par-rgb-7ch", "7 canaux", 1, 1, "PAR");
        add("generic/moving-head-spot", "11 canaux", 10, 2, "Spot");
        let ids: Vec<u32> = e.read_show(|s, _| s.fixtures.iter().map(|f| f.id).collect());
        e.apply(Command::GroupSave { id: None, name: "Lyres".into(), fixtures: ids[1..].to_vec() }).unwrap();
        let ai = Ai::new(e.clone());
        (e, ai, ids)
    }

    fn scene_vals(e: &Engine, name: &str, fixture: u32) -> Vec<Option<u8>> {
        e.read_show(|s, _| s.scenes.iter().find(|x| x.name == name).unwrap().values[&fixture].clone())
    }

    #[test]
    fn scene_from_generic_looks() {
        let (e, ai, ids) = setup();
        let req = json!({ "name": "Refrain", "folder": "TimeLine/Test", "looks": [
            { "target": "Lyres", "dimmer": 1, "color": "rouge", "position": { "pan": 0.5, "tilt": 0.25 }, "gobo": "Gobo 2", "gobo_rotation": 0.5, "prism": true },
            { "target": "PAR / wash fixe", "color": "bleu", "dimmer": 0.5 } ],
            "effects": [ { "shape": "cercle", "target": "Lyres", "beats": 16, "size": 0.3 }, { "shape": "chase", "target": "tout" } ] });
        // Essai : rien n'est créé.
        let dry = ai.save_scene(&json!({ "dry_run": true, "name": "Refrain", "looks": req["looks"] })).unwrap();
        assert_eq!(dry["dry_run"], true);
        assert!(e.read_show(|s, _| s.scenes.is_empty()));

        let r = ai.save_scene(&req).unwrap();
        assert_eq!(r["action"], "créée");
        let spot = scene_vals(&e, "Refrain", ids[1]);
        assert_eq!(spot[0..4], [Some(128), Some(0), Some(64), Some(0)]); // pan 0,5 / tilt 0,25 en 16 bits
        assert_eq!(spot[5], Some(255)); // dimmer
        assert_eq!(spot[6], Some(11)); // obturateur ouvert (plage « Ouvert » 8..15), sans qu'on le demande
        assert_eq!(spot[7], Some(14)); // roue : Rouge
        assert_eq!(spot[8], Some(24)); // Gobo 2
        assert_eq!(spot[9], Some(192)); // rotation à mi-vitesse
        assert_eq!(spot[10], Some(191)); // prisme
        let par = scene_vals(&e, "Refrain", ids[0]);
        assert_eq!((par[0], par[1], par[3]), (Some(128), Some(0), Some(255)));
        let (folder, fx) = e.read_show(|s, _| {
            let sc = s.scenes.iter().find(|x| x.name == "Refrain").unwrap();
            (sc.folder.clone(), sc.effects.iter().map(|f| (f.shape, f.fixtures.len(), f.params.beats)).collect::<Vec<_>>())
        });
        assert_eq!(folder, "TimeLine/Test");
        assert_eq!(fx, vec![(FxShapeT::Circle, 2, 16.0), (FxShapeT::Chase, 3, 1.0)]);

        // Description lisible et regroupée.
        let d = ai.get_scene(&json!({ "scene": "refrain" })).unwrap();
        let looks = d["content"]["looks"].as_array().unwrap();
        let lyres = looks.iter().find(|l| l["fixtures"] == "groupe Lyres").expect("lyres regroupées");
        assert_eq!(lyres["color_wheel"], "Rouge");
        assert_eq!(lyres["gobo"], "Gobo 2");
        assert_eq!(lyres["position"]["tilt"], 0.25);

        // Même nom, même dossier : remplacée (même id).
        let id = r["scene"].clone();
        let r2 = ai.save_scene(&json!({ "name": "Refrain", "folder": "TimeLine/Test", "looks": [ { "target": "Spot 1", "dimmer": 0.2, "gobo_rotation": -1 } ] })).unwrap();
        assert_eq!((r2["action"].as_str(), &r2["scene"]), (Some("remplacée"), &id));
        // Capacité absente : avertissement, pas d'erreur.
        assert!(r2["warnings"][0].as_str().unwrap().contains("rotation"), "{r2}");

        // Cible inconnue : erreur qui liste groupes et rôles.
        let err = ai.save_scene(&json!({ "name": "X", "looks": [ { "target": "Lasers", "dimmer": 1 } ] })).unwrap_err();
        assert!(err.contains("Lyres") && err.contains("lyre spot"), "{err}");
    }

    #[test]
    fn timeline_clips_undo_and_lock() {
        let (e, ai, ids) = setup();
        ai.save_scene(&json!({ "name": "Bleu", "looks": [ { "target": "PAR", "color": "bleu" } ] })).unwrap();
        let t = ai.save_timeline(&json!({ "name": "Morceau", "bpm": 120, "first_beat": 0.5, "duration": 60 })).unwrap();
        assert_eq!((t["action"].as_str(), t["bars"].as_u64()), (Some("créée"), Some(30)));
        let c = ai.set_clips(&json!({ "timeline": "Morceau", "clips": [
            { "scene": "Bleu", "start": "2.1", "end": "4.1", "lane": 1 },
            { "quick": "Blinder", "start": { "bar": 3, "beat": 3 }, "len": { "beats": 1 } } ] })).unwrap();
        assert_eq!(c["added"].as_array().unwrap().len(), 2);
        let g = ai.get_timeline(&json!({ "timeline": "morceau" })).unwrap();
        let clips = g["clips"].as_array().unwrap();
        assert_eq!((clips[0]["start"].as_f64(), clips[0]["end"].as_f64()), (Some(2.5), Some(6.5)));
        assert_eq!((clips[0]["start_pos"].as_str(), clips[1]["start_pos"].as_str()), (Some("2.1"), Some("3.3")));

        // La timeline joue bien la scène (PAR : dimmer au canal 1, bleu au canal 4).
        let tid = t["timeline"].as_u64().unwrap() as u32;
        e.apply(Command::TimelineSelect { id: Some(tid) }).unwrap();
        e.apply(Command::TlSeek { at: 3.0 }).unwrap();
        let mut out = [0u8; CHANNELS];
        e.render(&mut out);
        assert_eq!((out[0], out[3]), (255, 255));
        e.apply(Command::TlStop).unwrap();

        // Remplacement d'une plage.
        let c = ai.set_clips(&json!({ "timeline": tid, "mode": "replace_range", "from": "1", "to": "3", "clips": [ { "scene": "Bleu", "start": "1.1", "len": { "bars": 1 } } ] })).unwrap();
        assert_eq!((c["removed"].as_u64(), c["total"].as_u64()), (Some(1), Some(2)));

        // Retour arrière : la plage remplacée revient.
        let u = ai.undo(&json!({})).unwrap();
        assert_eq!(u["undone"][0], "set_clips (replace_range)");
        assert_eq!(ai.get_timeline(&json!({ "timeline": tid })).unwrap()["clips"][0]["start"].as_f64(), Some(2.5));
        // Modifié dans l'interface depuis : refus sans force.
        e.apply(Command::GroupSave { id: None, name: "Tout".into(), fixtures: ids.clone() }).unwrap();
        assert!(ai.undo(&json!({})).unwrap_err().contains("force"));
        assert!(ai.undo(&json!({ "force": true })).is_ok());

        // Liste de cues.
        let c = ai.save_cuelist(&json!({ "name": "Acte", "tracking": true, "cues": [ { "scene": "Bleu", "fade": 1.5, "follow": 2 } ] })).unwrap();
        assert_eq!((c["action"].as_str(), c["cues"].as_u64()), (Some("créée"), Some(1)));
        assert_eq!(e.read_show(|s, _| s.cuelists[0].cues[0].fade_ms), 1500);
        assert_eq!(ai.show()["cuelists"][0]["name"], "Acte");

        // Enchaînement et suppression.
        assert_eq!(ai.set_setlist(&json!({ "items": ["Morceau"] })).unwrap()["items"][0], "Morceau");
        assert_eq!(ai.delete_items(&json!({ "kind": "scene", "items": ["Bleu"] })).unwrap()["deleted"][0], "Bleu");
        assert!(e.read_show(|s, _| s.timelines[0].clips.iter().all(|c| matches!(c.target, ClipTarget::Quick(_)))));

        // Mode spectacle : modifications refusées, essais autorisés.
        e.apply(Command::AiLock { on: true }).unwrap();
        assert!(ai.save_timeline(&json!({ "name": "Autre" })).unwrap_err().contains("mode spectacle"));
        assert!(ai.save_timeline(&json!({ "name": "Autre", "dry_run": true })).is_ok());
        assert!(ai.transport(&json!({ "action": "play" })).is_err());
        e.apply(Command::AiLock { on: false }).unwrap();
    }

    #[test]
    fn hardware_and_positions() {
        let (e, ai, ids) = setup();
        // Bibliothèque : recherche sans accents, tous les mots.
        let s = ai.search_fixtures(&json!({ "query": "generic spot" })).unwrap();
        assert_eq!(s["results"][0]["model"], "generic/moving-head-spot");
        assert_eq!(ai.search_fixtures(&json!({ "query": "zzz" })).unwrap()["total"], 0);

        // Patch : mode obligatoire s'il y en a plusieurs, première place libre, groupe créé.
        assert!(ai.patch_fixtures(&json!({ "model": "generic/moving-head-spot", "count": 2 })).unwrap_err().contains("11 canaux"));
        let p = ai.patch_fixtures(&json!({ "model": "generic/moving-head-spot", "mode": "9 canaux", "count": 2, "name": "Wash", "group": "Contre" })).unwrap();
        let added = p["added"].as_array().unwrap();
        assert_eq!((added[0]["name"].as_str(), added[0]["address"].as_str(), added[1]["address"].as_str()), (Some("Wash 1"), Some("1.32"), Some("1.41")));
        assert_eq!(ai.rig().groups.iter().find(|g| g.name == "Contre").unwrap().fixtures, ["Wash 1", "Wash 2"]);
        // Univers 2 demandé : ajouté au projet.
        let p2 = ai.patch_fixtures(&json!({ "model": "generic/dimmer", "universe": 2, "address": 1 })).unwrap();
        assert_eq!(p2["added"][0]["address"], "2.1");

        // Groupe : ajout, retrait.
        ai.save_group(&json!({ "name": "Lyres", "fixtures": "Wash 1", "mode": "add" })).unwrap();
        let g = ai.save_group(&json!({ "name": "Lyres", "fixtures": ["Spot 1"], "mode": "remove" })).unwrap();
        assert_eq!(g["fixtures"], json!(["Spot 2", "Wash 1"]));

        // Zone : seul le tilt change ; le PAR (sans pan / tilt) est ignoré.
        let z = ai.set_zone(&json!({ "fixtures": ["Spot 1", "PAR"], "tilt": [0.0, 0.5] })).unwrap();
        assert!(z["warnings"][0].as_str().unwrap().contains("PAR"));
        assert_eq!(e.read_show(|s, _| s.fixtures.iter().find(|f| f.id == ids[1]).unwrap().tilt_range), Some([0.0, 0.5]));

        // Position nommée en éventail, puis utilisée par son nom.
        let pos = ai.save_position(&json!({ "name": "Public", "fixtures": ["Spot 1", "Spot 2"], "pan": [0.4, 0.6], "tilt": 0.2 })).unwrap();
        assert_eq!(pos["fixtures"][1]["pan"], 0.6);
        let r = ai.save_scene(&json!({ "name": "Face", "looks": [ { "target": "tout", "dimmer": 1, "position": "public" } ] })).unwrap();
        assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("sans valeurs")), "{r}");
        let spot2 = scene_vals(&e, "Face", ids[2]);
        assert_eq!((spot2[0], spot2[2]), (Some(153), Some(51))); // pan 0,6 / tilt 0,2
        assert!(ai.save_scene(&json!({ "name": "X", "looks": [ { "target": "tout", "position": "plafond" } ] })).unwrap_err().contains("Public"));
        assert_eq!(ai.rig().presets[0].fixtures.len(), 2);
        // La position change : la scène suit (preset référencé).
        ai.save_position(&json!({ "name": "Public", "fixtures": "Spot 2", "tilt": 0.4 })).unwrap();
        let spot2 = scene_vals(&e, "Face", ids[2]);
        assert_eq!((spot2[0], spot2[2]), (Some(153), Some(102)));

        // Preset de couleur : enregistré sur un PAR, appliqué par son nom, propagé.
        ai.save_preset(&json!({ "name": "Ambre", "kind": "couleur", "fixtures": "PAR", "color": "ambre" })).unwrap();
        ai.save_scene(&json!({ "name": "Chaud", "looks": [ { "target": "PAR", "preset": "Ambre" } ] })).unwrap();
        let par = scene_vals(&e, "Chaud", ids[0]);
        assert_eq!((par[0], par[1], par[2]), (Some(255), Some(255), Some(170))); // dimmer par défaut, R, G
        ai.save_preset(&json!({ "name": "Ambre", "kind": "couleur", "fixtures": "PAR", "color": "#ff8000" })).unwrap();
        assert_eq!(scene_vals(&e, "Chaud", ids[0])[2], Some(128));
        let d = ai.get_scene(&json!({ "scene": "Chaud" })).unwrap();
        assert_eq!(d["content"]["looks"][0]["presets"][0], "Ambre");

        // Suppression d'une fixture : retirée des presets et des scènes.
        ai.delete_items(&json!({ "kind": "fixture", "items": ["Spot 1"] })).unwrap();
        assert_eq!(ai.rig().presets[0].fixtures.len(), 1);
        assert_eq!(ai.delete_items(&json!({ "kind": "position", "items": ["public"] })).unwrap()["deleted"][0], "Public");
        assert_eq!(ai.delete_items(&json!({ "kind": "group", "items": ["Contre"] })).unwrap()["deleted"][0], "Contre");
    }

    /// Du plan de feu au plateau : patch aux adresses données, salle, ponts, projecteurs, retour arrière.
    #[test]
    fn lighting_plan_to_stage() {
        let (e, ai, ids) = setup();
        let par = "generic/led-par-rgb-7ch";
        // Adresses dans l'ordre du plan, univers 2 ajouté ; noms = repères du plan.
        let p = ai
            .patch_fixtures(&json!({ "model": par, "mode": "7 canaux", "addresses": ["2.20", "2.1", 60], "names": ["P1", "P2", "P3"], "group": "Face" }))
            .unwrap();
        let g = ai.rig().groups.into_iter().find(|g| g.name == "Face").unwrap();
        assert_eq!(g.fixtures, ["P1", "P2", "P3"], "{p}");
        let addr = |n: &str| ai.rig().fixtures.into_iter().find(|f| f.name == n).unwrap().address;
        assert_eq!((addr("P1"), addr("P2"), addr("P3")), ("2.20".into(), "2.1".into(), "1.60".into()));
        // Adresse déjà prise : refus, et rien n'est patché à moitié.
        let n = ai.rig().fixtures.len();
        assert!(ai.patch_fixtures(&json!({ "model": par, "mode": "7 canaux", "addresses": [200, "2.3"] })).unwrap_err().contains("2.3"));
        assert!(ai.patch_fixtures(&json!({ "model": par, "mode": "7 canaux", "addresses": ["2.600"] })).is_err());
        assert_eq!(ai.rig().fixtures.len(), n);

        // Salle : essai sans effet, puis création.
        let room = json!({ "room": { "width": 12, "depth": 16, "height": 6 }, "objects": [
            { "kind": "deck", "name": "Scène", "pos": [0, 0, -5.5], "size": [8, 1, 5] },
            { "kind": "truss", "name": "Pont de face", "pos": [0, 4.5, -2], "size": [8, 0.3, 0.3] },
            { "kind": "truss", "name": "Latéral", "pos": [-5, 4, 0], "size": [6, 0.3, 0.3], "rot": [0, 90, 0] },
            { "kind": "tower", "name": "Tour", "pos": [5, 0, -2] }
        ] });
        let mut dry = room.clone();
        dry["dry_run"] = json!(true);
        ai.set_stage(&dry).unwrap();
        assert!(ai.get_stage()["objects"].as_array().unwrap().is_empty());
        let r = ai.set_stage(&room).unwrap();
        assert!(r.get("warnings").is_none(), "{r}");
        assert!(ai.set_stage(&json!({ "objects": [{ "kind": "pont", "pos": [0, 0, 0] }] })).unwrap_err().contains("truss"));

        let r = ai
            .place_fixtures(&json!({ "placements": [
                { "fixtures": "Face", "on": "pont de face", "positions": [-3, 0, 3], "beam": 30 },
                { "fixtures": ["Spot 1", "Spot 2"], "on": "Latéral" },
                { "fixtures": "PAR", "on": "Tour", "positions": [2] }
            ] }))
            .unwrap();
        assert_eq!(r["not_placed"], json!([]));
        assert!(r.get("warnings").is_none(), "{r}");
        let place = |name: &str| {
            e.read_show(|s, _| {
                let id = s.fixtures.iter().find(|f| f.name == name).unwrap().id;
                s.stage.fixtures.iter().find(|f| f.fixture == id).unwrap().clone()
            })
        };
        let p1 = place("P1");
        assert_eq!((p1.pos, p1.beam), ([-3.0, 4.48, -2.0], Some(30.0)));
        // Vise les musiciens : 1,3 m derrière le nez de scène, à hauteur de visage.
        assert_eq!(p1.rot, plateau::aim(p1.pos, [-1.35, 2.5, -4.3]));
        // Pont tourné : les lyres suivent sa longueur (z), tête en bas ; gauche du pont = vers le public.
        let (s1, s2) = (place("Spot 1"), place("Spot 2"));
        assert!((s1.pos[2] - 2.75).abs() < 0.01 && (s2.pos[2] + 2.75).abs() < 0.01 && (s1.pos[0] + 5.0).abs() < 0.01, "{:?} {:?}", s1.pos, s2.pos);
        assert_eq!(s1.rot, [180.0, 90.0, 0.0]);
        assert_eq!(place("PAR").pos[1], 2.0);

        // Nombre de positions faux, support inconnu, hors de la salle.
        assert!(ai.place_fixtures(&json!({ "placements": [{ "fixtures": "Face", "on": "Pont de face", "positions": [1] }] })).unwrap_err().contains("3 nombres"));
        assert!(ai.place_fixtures(&json!({ "placements": [{ "fixtures": "PAR", "on": "Pont 9" }] })).unwrap_err().contains("Pont de face"));
        let r = ai.place_fixtures(&json!({ "placements": [{ "fixtures": "Spot 1", "at": [9, 0, 0], "aim": "public" }] })).unwrap();
        assert_eq!(r["warnings"].as_array().unwrap().len(), 2, "{r}");
        assert_eq!(place("Spot 1").rot, [0.0, 0.0, 0.0]); // au sol : posée
        // Retour arrière : la lyre retrouve sa place sur le pont.
        ai.undo(&json!({})).unwrap();
        assert_eq!(place("Spot 1").rot, [180.0, 90.0, 0.0]);

        // Modifier un élément par son nom ne touche que ce qui est donné ; mode spectacle : refusé.
        ai.set_stage(&json!({ "objects": [{ "id": "Pont de face", "pos": [0, 5, -2] }] })).unwrap();
        let o = e.read_show(|s, _| s.stage.objects.iter().find(|o| o.name == "Pont de face").unwrap().clone());
        assert_eq!((o.pos[1], o.size[0]), (5.0, 8.0));
        ai.place_fixtures(&json!({ "remove": "PAR" })).unwrap();
        assert_eq!(ai.get_stage()["not_placed"], json!(["PAR"]));
        e.apply(Command::AiLock { on: true }).unwrap();
        assert!(ai.set_stage(&json!({ "haze": 0.1 })).unwrap_err().contains("mode spectacle"));
        let _ = ids;
    }

    #[test]
    fn create_fixture_definition() {
        let (e, ai, _) = setup();
        let def = json!({ "manufacturer": "Acme", "model": "Wash 7", "kind": "Moving Head", "pan_max": 540, "tilt_max": 200,
            "channels": [ { "name": "Pan", "attr": "pan" }, { "name": "Tilt", "attr": "tilt" }, { "name": "Dimmer", "attr": "dimmer" },
                          { "name": "R", "attr": "rouge" }, { "name": "V", "attr": "vert" }, { "name": "B", "attr": "bleu" },
                          { "name": "Strobe", "attr": "shutter", "caps": [ { "min": 0, "max": 9, "name": "Ouvert" }, { "min": 10, "max": 255, "name": "Strobe lent → rapide" } ] } ] });
        // Essai : rôle déduit, rien d'écrit.
        let dry = ai.save_fixture_def(&json!({ "definition": def, "dry_run": true })).unwrap();
        assert_eq!((dry["model"].as_str(), dry["modes"][0]["role"].as_str()), (Some("acme/wash-7"), Some("lyre wash")));
        assert_eq!(ai.search_fixtures(&json!({ "query": "acme" })).unwrap()["total"], 0);
        // Enregistrement, puis patch et scène.
        ai.save_fixture_def(&json!({ "definition": def })).unwrap();
        let got = ai.get_fixture_def(&json!({ "model": "acme/wash-7" })).unwrap();
        assert_eq!(got["definition"]["panMax"], 540.0);
        assert_eq!(got["definition"]["modes"][0]["name"], "7 canaux"); // mode par défaut
        ai.patch_fixtures(&json!({ "model": "acme/wash-7", "count": 2, "group": "Wash" })).unwrap();
        let r = ai.save_scene(&json!({ "name": "Rouge", "looks": [ { "target": "Wash", "color": "rouge" } ] })).unwrap();
        assert!(r.get("warnings").is_none(), "{r}");
        let id = e.read_show(|s, _| s.fixtures.iter().find(|f| f.def == "acme/wash-7").unwrap().id);
        assert_eq!(scene_vals(&e, "Rouge", id)[2..7], [Some(255), Some(255), Some(0), Some(0), Some(4)]); // dimmer, R, V, B, obturateur ouvert
        // Remplacement : refusé sans overwrite ; un mode qui disparaît est signalé.
        let mut v2 = def.clone();
        v2["modes"] = json!([ { "name": "3 canaux", "channels": ["Dimmer", "R", "V"] } ]);
        assert!(ai.save_fixture_def(&json!({ "definition": v2 })).unwrap_err().contains("overwrite"));
        let d2 = ai.save_fixture_def(&json!({ "definition": v2, "dry_run": true })).unwrap();
        assert!(d2["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("Wash 7 1")), "{d2}");
        assert!(ai.save_fixture_def(&json!({ "definition": v2, "overwrite": true })).is_ok());
        assert_eq!(ai.get_fixture_def(&json!({ "model": "acme/wash-7" })).unwrap()["modes"][0]["channels"], 3);
    }

    use crate::fx::FxShape as FxShapeT;
}
