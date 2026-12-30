//! Grille Live pour les assistants (`set_live`, et la partie « live » de `get_show`).
//!
//! L'IA parle comme l'utilisateur devant l'écran : page, ligne, colonne, comptées à partir de 1. La
//! conversion en numéro d'emplacement (page × lignes × colonnes + …) reste ici.

use super::compose::{norm, Ctx};
use super::{flag, list, text, Ai};
use crate::engine::Event;
use crate::show::{ButtonMode, LiveLayout, Playback, Show, Target, LIVE_PAGES as PAGES};
use serde_json::{json, Value};

fn per_page(l: LiveLayout) -> usize {
    l.rows as usize * l.cols as usize
}

/// (page, ligne, colonne) à partir de 1.
fn place(l: LiveLayout, slot: usize) -> (usize, usize, usize) {
    let i = slot % per_page(l);
    (slot / per_page(l) + 1, i / l.cols as usize + 1, i % l.cols as usize + 1)
}

fn place_text(l: LiveLayout, slot: usize) -> String {
    let (p, r, c) = place(l, slot);
    format!("page {p}, ligne {r}, colonne {c}")
}

/// Nature et nom de ce que joue un emplacement.
fn target_name(show: &Show, t: Target) -> (&'static str, u32, String) {
    let (kind, id, name) = match t {
        Target::Scene(id) => ("scene", id, show.scenes.iter().find(|s| s.id == id).map(|s| &s.name)),
        Target::Chaser(id) => ("chaser", id, show.chasers.iter().find(|s| s.id == id).map(|s| &s.name)),
        Target::CueList(id) => ("cuelist", id, show.cuelists.iter().find(|s| s.id == id).map(|s| &s.name)),
    };
    (kind, id, name.cloned().unwrap_or_default())
}

/// Description de la grille : disposition et boutons occupés.
pub fn describe(show: &Show) -> Value {
    let l = show.live;
    let pads: Vec<Value> = show
        .playbacks
        .iter()
        .map(|p| {
            let ((page, row, col), (kind, id, name)) = (place(l, p.slot), target_name(show, p.target));
            json!({ "page": page, "row": row, "col": col, "kind": kind, "id": id, "name": name,
                    "fade_in": p.fade_in_ms as f64 / 1000.0, "fade_out": p.fade_out_ms as f64 / 1000.0, "button": p.button })
        })
        .collect();
    let names: Vec<Value> = show.live_pages.iter().enumerate().filter(|(_, n)| !n.is_empty()).map(|(i, n)| json!({ "page": i + 1, "name": n })).collect();
    json!({ "rows": l.rows, "cols": l.cols, "faders": l.faders, "pages": PAGES, "page_names": names, "pads": pads })
}

/// Entier entre 1 et `max` ; None si absent.
fn index(v: &Value, k: &str, max: usize) -> Result<Option<usize>, String> {
    match v.get(k).filter(|x| !x.is_null()) {
        None => Ok(None),
        Some(x) => x.as_u64().map(|n| n as usize).filter(|n| (1..=max).contains(n)).map(Some).ok_or(format!("« {k} » : {x} (attendu : 1 à {max})")),
    }
}

/// Ce qu'un bouton demandé doit jouer.
fn pad_target(ctx: &Ctx, show: &Show, p: &Value) -> Result<Target, String> {
    if let Some(v) = p.get("scene") {
        ctx.scene(v).map(Target::Scene)
    } else if let Some(v) = p.get("chaser") {
        ctx.chaser(v).map(Target::Chaser)
    } else if let Some(v) = p.get("cuelist") {
        let found = match v.as_u64() {
            Some(id) => show.cuelists.iter().find(|l| l.id as u64 == id),
            None => show.cuelists.iter().find(|l| v.as_str().is_some_and(|n| norm(n) == norm(&l.name))),
        };
        found.map(|l| Target::CueList(l.id)).ok_or(format!("liste de cues {v} introuvable (voir get_show)"))
    } else {
        Err("indiquer scene, chaser ou cuelist (ou clear: true pour vider le bouton)".into())
    }
}

/// Nouvelle disposition : chaque bouton garde sa page, sa ligne et sa colonne.
fn relayout(show: &mut Show, a: &Value) -> Result<(), String> {
    let old = show.live;
    let dim = |k: &str, min: u64, max: u64, cur: u8| match a.get(k) {
        None => Ok(cur),
        Some(v) => v.as_u64().filter(|n| (min..=max).contains(n)).map(|n| n as u8).ok_or(format!("« {k} » : {v} (attendu : {min} à {max})")),
    };
    let new = LiveLayout { rows: dim("rows", 1, 8, old.rows)?, cols: dim("cols", 2, 16, old.cols)?, faders: a.get("faders").and_then(Value::as_bool).unwrap_or(old.faders) };
    for p in &mut show.playbacks {
        let (page, row, col) = place(old, p.slot);
        if row > new.rows as usize || col > new.cols as usize {
            return Err(format!("grille trop petite : le bouton {} est occupé ; l'agrandir, ou vider d'abord ce bouton ou cette page (clear_pages)", place_text(old, p.slot)));
        }
        p.slot = (page - 1) * per_page(new) + (row - 1) * new.cols as usize + col - 1;
    }
    show.live = new;
    Ok(())
}

impl Ai {
    /// Pose des scènes, chasers ou listes de cues sur les boutons de la vue Live.
    pub fn set_live(&self, a: &Value) -> Result<Value, String> {
        let pads = list(a, "pads");
        let lit: Vec<usize> = self
            .snapshot()
            .into_iter()
            .filter_map(|e| if let Event::PlaybackState { list } = e { Some(list) } else { None })
            .flatten()
            .filter(|p| p.on || p.flash || p.level > 0.0)
            .map(|p| p.slot)
            .collect();
        self.edit(a, "set_live".into(), |show, res| {
            let (was, old) = (show.playbacks.clone(), show.live);
            for v in list(a, "clear_pages") {
                let n = v.as_u64().map(|n| n as usize).filter(|n| (1..=PAGES).contains(n)).ok_or(format!("clear_pages : {v} (attendu : 1 à {PAGES})"))?;
                show.playbacks.retain(|p| place(old, p.slot).0 != n);
            }
            relayout(show, a)?;
            for v in list(a, "page_names") {
                let page = index(v, "page", PAGES)?.ok_or("page_names : « page » manquant")?;
                show.live_page_name(page - 1, v.get("name").and_then(Value::as_str).ok_or("page_names : « name » manquant (vide pour effacer)")?)?;
            }
            let l = show.live;
            let (mut done, mut cleared, mut used) = (Vec::new(), Vec::new(), Vec::new());
            for (i, p) in pads.iter().enumerate() {
                let at = |e: String| format!("bouton {} de la liste : {e}", i + 1);
                let page = index(p, "page", PAGES).map_err(at)?.unwrap_or(1);
                let start = (page - 1) * per_page(l);
                let free = |show: &Show, s: &usize| !show.playbacks.iter().any(|x| x.slot == *s);
                let slot = match (index(p, "row", l.rows as usize).map_err(at)?, index(p, "col", l.cols as usize).map_err(at)?) {
                    (Some(r), Some(c)) => start + (r - 1) * l.cols as usize + c - 1,
                    (None, None) if !flag(p, "clear") => {
                        (start..start + per_page(l)).find(|s| free(show, s)).ok_or_else(|| at(format!("page {page} pleine ({} boutons)", per_page(l))))?
                    }
                    _ => return Err(at("donner « row » et « col » ensemble (ou aucun des deux : premier bouton libre de la page)".into())),
                };
                if used.contains(&slot) {
                    return Err(at(format!("{} demandé deux fois", place_text(l, slot))));
                }
                used.push(slot);
                if flag(p, "clear") {
                    show.playbacks.retain(|x| x.slot != slot);
                    cleared.push(place_text(l, slot));
                    continue;
                }
                let target = pad_target(&Ctx::new(show, res), show, p).map_err(at)?;
                if let Some(x) = show.playbacks.iter().find(|x| x.slot == slot && x.target != target) {
                    if !flag(a, "overwrite") {
                        return Err(at(format!(
                            "{} joue déjà « {} » ; choisir un autre bouton, ou overwrite: true avec l'accord de l'utilisateur",
                            place_text(l, slot),
                            target_name(show, x.target).2
                        )));
                    }
                }
                let ms = |k: &str| p.get(k).and_then(Value::as_f64).map(|s| (s.max(0.0) * 1000.0).round() as u32);
                let button = match text(p, "button").as_deref().map(norm).as_deref() {
                    None => None,
                    Some("toggle") => Some(ButtonMode::Toggle),
                    Some("flash") => Some(ButtonMode::Flash),
                    Some(x) => return Err(at(format!("button « {x} » : toggle ou flash"))),
                };
                show.playback_assign(slot, Some(target), ms("fade_in"), ms("fade_out"), button).map_err(at)?;
                let (page, row, col) = place(l, slot);
                done.push(json!({ "page": page, "row": row, "col": col, "name": target_name(show, target).2 }));
            }
            // Un bouton allumé ne change pas sous les doigts de l'utilisateur.
            let on = |list: &[Playback], s: usize| list.iter().find(|p| p.slot == s).map(|p| p.target);
            if let Some(s) = lit.iter().find(|s| on(&was, **s) != on(&show.playbacks, **s)) {
                return Err(format!("le bouton {} est allumé : demander à l'utilisateur de l'éteindre avant de le changer", place_text(old, *s)));
            }
            Ok(json!({ "rows": l.rows, "cols": l.cols, "faders": l.faders, "assigned": done, "cleared": cleared }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Command;

    #[test]
    fn live_grid() {
        let (e, ai, _) = crate::ai::tests::setup();
        for n in ["Bleu", "Rouge", "Vert"] {
            ai.save_scene(&json!({ "name": n, "looks": [{ "target": "PAR", "dimmer": 1 }] })).unwrap();
        }
        ai.save_cuelist(&json!({ "name": "Acte", "cues": [{ "scene": "Bleu" }] })).unwrap();
        let slots = || e.read_show(|s, _| s.playbacks.iter().map(|p| p.slot).collect::<Vec<_>>());
        // Disposition, place choisie ou première libre, fondus en secondes.
        let r = ai.set_live(&json!({ "rows": 2, "cols": 4, "faders": false, "pads": [
            { "page": 2, "row": 2, "col": 3, "scene": "Bleu", "fade_in": 1.5, "button": "flash" },
            { "page": 2, "scene": "Rouge" }, { "page": 2, "cuelist": "acte" } ] })).unwrap();
        assert_eq!(r["assigned"][2], json!({ "page": 2, "row": 1, "col": 2, "name": "Acte" }));
        assert_eq!(slots(), [8, 9, 14]);
        let g = ai.show()["live"].clone();
        assert_eq!((g["rows"].as_u64(), g["pads"][2]["name"].as_str(), g["pads"][2]["fade_in"].as_f64()), (Some(2), Some("Bleu"), Some(1.5)));
        assert_eq!(g["pads"][2]["button"], "flash");
        // Noms de pages.
        ai.set_live(&json!({ "page_names": [{ "page": 2, "name": " Acte I " }] })).unwrap();
        assert_eq!(ai.show()["live"]["page_names"], json!([{ "page": 2, "name": "Acte I" }]));
        assert!(e.apply(Command::LivePageName { page: 8, name: "X".into() }).is_err());
        e.apply(Command::LivePageName { page: 1, name: "".into() }).unwrap();
        assert!(e.read_show(|s, _| s.live_pages.is_empty()));
        // Bouton occupé, hors grille, demandé deux fois : refus, rien ne change.
        let vert = json!([{ "page": 2, "row": 1, "col": 1, "scene": "Vert" }]);
        assert!(ai.set_live(&json!({ "pads": vert })).unwrap_err().contains("Rouge"));
        assert!(ai.set_live(&json!({ "pads": [{ "row": 3, "col": 1, "scene": "Vert" }] })).unwrap_err().contains("1 à 2"));
        assert!(ai.set_live(&json!({ "pads": [{ "row": 1, "col": 1, "scene": "Vert" }, { "row": 1, "col": 1, "scene": "Bleu" }] })).is_err());
        assert_eq!(slots(), [8, 9, 14]);
        ai.set_live(&json!({ "overwrite": true, "pads": vert })).unwrap();
        assert_eq!(ai.show()["live"]["pads"][0]["name"], "Vert");
        // Grille agrandie : chaque bouton garde sa place à l'écran ; trop petite : refus.
        ai.set_live(&json!({ "rows": 3, "cols": 5 })).unwrap();
        assert_eq!(slots(), [15, 16, 22]);
        assert!(ai.set_live(&json!({ "rows": 1 })).unwrap_err().contains("trop petite"));
        // Bouton allumé : ni remplacé ni déplacé, les autres restent modifiables.
        e.apply(Command::PlaybackToggle { slot: 15 }).unwrap();
        assert!(ai.set_live(&json!({ "clear_pages": [2] })).unwrap_err().contains("allumé"));
        assert!(ai.set_live(&json!({ "cols": 6 })).unwrap_err().contains("allumé"));
        ai.set_live(&json!({ "pads": [{ "page": 2, "row": 1, "col": 2, "clear": true }] })).unwrap();
        assert_eq!(slots(), [15, 22]);
        e.apply(Command::PlaybackReleaseAll).unwrap();
        ai.set_live(&json!({ "clear_pages": [2] })).unwrap();
        assert!(slots().is_empty());
        ai.undo(&json!({})).unwrap();
        assert_eq!(slots(), [15, 22]);
    }
}
