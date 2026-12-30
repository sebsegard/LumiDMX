//! Plateau 3D pour les assistants : salle et décor (`set_stage`), projecteurs placés à partir d'un
//! plan de feu (`place_fixtures`), lecture (`get_stage`).
//!
//! L'IA parle comme un plan (« ces 4 lyres sur le pont de face, à −3, −1, 1 et 3 m »), jamais en
//! rotations : l'orientation se déduit de l'accrochage et de la cible visée. Même repère que
//! l'interface (web/src/lib/viz) : x vers la droite vu du public, y vers le haut, z vers le public,
//! fond de salle en z = −profondeur / 2. La position d'un élément est le centre de sa base.

use super::compose::{norm, Ctx};
use super::{flag, list, r3, text, Ai};
use crate::fixture::Attr;
use crate::show::Show;
use crate::stage::{FixturePlace, Stage, StageObject, MAX_OBJECTS};
use serde_json::{json, Value};

/// Types d'éléments de décor et taille par défaut (largeur, hauteur, profondeur en m).
/// Même liste que `CATALOG` dans web/src/lib/viz/objects.ts (un test le vérifie).
pub const CATALOG: &[(&str, &str, [f32; 3])] = &[
    ("deck", "Praticable / scène", [2.0, 0.6, 1.0]),
    ("stairs", "Escalier", [1.2, 1.0, 1.2]),
    ("truss", "Pont de truss", [6.0, 0.3, 0.3]),
    ("tower", "Tour de truss", [0.3, 4.0, 0.3]),
    ("tbar", "Pied en T", [1.6, 3.0, 0.1]),
    ("tripod", "Pied trépied", [0.9, 2.2, 0.9]),
    ("person", "Personne", [0.5, 1.75, 0.3]),
    ("crowd", "Public (zone)", [8.0, 1.75, 6.0]),
    ("choir", "Chorale debout (zone)", [2.0, 1.7, 1.0]),
    ("violin", "Violoniste assis", [0.7, 1.3, 0.9]),
    ("cello", "Violoncelliste assis", [0.7, 1.3, 0.9]),
    ("flute", "Flûtiste assis", [0.7, 1.3, 0.9]),
    ("clarinet", "Clarinettiste assis", [0.7, 1.3, 0.9]),
    ("trumpet", "Trompettiste assis", [0.7, 1.3, 0.9]),
    ("drums", "Batterie", [2.0, 1.2, 1.6]),
    ("mallets", "Marimba / xylophone", [1.9, 0.9, 0.7]),
    ("bassdrum", "Grosse caisse", [1.0, 1.2, 0.6]),
    ("timpani", "Timbales", [1.5, 0.85, 0.8]),
    ("amp", "Ampli guitare", [0.7, 0.6, 0.3]),
    ("bassamp", "Ampli basse", [0.6, 1.3, 0.45]),
    ("keyboard", "Clavier", [1.3, 0.95, 0.4]),
    ("mic", "Pied de micro", [0.3, 1.6, 0.3]),
    ("guitar", "Guitare sur stand", [0.4, 1.05, 0.35]),
    ("dj", "Régie DJ", [1.8, 1.1, 0.7]),
    ("speaker", "Enceinte", [0.5, 0.8, 0.45]),
    ("sub", "Caisson de basse", [0.6, 0.6, 0.7]),
    ("monitor", "Retour de scène", [0.6, 0.35, 0.45]),
    ("screen", "Écran / toile", [4.0, 2.5, 0.05]),
    ("curtain", "Pendrillon", [2.0, 5.0, 0.15]),
    ("wall", "Mur / panneau", [4.0, 3.0, 0.2]),
    ("box", "Boîte", [1.0, 1.0, 1.0]),
    ("column", "Colonne", [0.5, 3.0, 0.5]),
];

const AXES: &str = "mètres ; x = largeur, 0 au centre, positif vers la droite vue du public (cour), négatif à gauche (jardin) ; y = hauteur ; z = profondeur, 0 au milieu de la salle, positif vers le public, fond de salle à −profondeur/2 ; pos = centre de la base de l'élément (pour un pont : son dessous)";

/// Au-dessus de cette hauteur, un projecteur placé sans support est supposé accroché tête en bas.
const HANG_ABOVE: f32 = 2.0;

fn vec3(v: &Value, k: &str) -> Result<[f32; 3], String> {
    match v.as_array().map(|a| a.iter().filter_map(Value::as_f64).map(|x| x as f32).collect::<Vec<_>>()).as_deref() {
        Some([x, y, z]) if v.as_array().is_some_and(|a| a.len() == 3) => Ok([*x, *y, *z]),
        _ => Err(format!("« {k} » : trois nombres [x, y, z] attendus")),
    }
}

fn opt_vec3(v: &Value, k: &str) -> Result<Option<[f32; 3]>, String> {
    v.get(k).filter(|x| !x.is_null()).map(|x| vec3(x, k)).transpose()
}

fn m(v: [f32; 3]) -> [f64; 3] {
    v.map(|x| (x as f64 * 100.0).round() / 100.0)
}

/// Orientation (degrés, ordre YXZ) qui dirige le faisceau (axe +y local) de `from` vers `to` :
/// même calcul que `Stage3D.aim` de l'interface.
pub fn aim(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]].map(|x| x as f64);
    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if n < 1e-6 {
        return [0.0; 3];
    }
    let [dx, dy, dz] = d.map(|x| x / n);
    if dy < -0.999_999 {
        return [180.0, 0.0, 0.0]; // droit vers le bas : tête en bas
    }
    // Quaternion le plus court de +y vers la direction : (dz, 0, −dx, 1 + dy), normalisé.
    let l = (dz * dz + dx * dx + (1.0 + dy) * (1.0 + dy)).sqrt();
    let (x, z, w) = (dz / l, -dx / l, (1.0 + dy) / l);
    let m23 = -2.0 * w * x;
    let ex = -m23.clamp(-1.0, 1.0).asin();
    let (ey, ez) = if m23.abs() < 0.999_999_9 {
        ((2.0 * x * z).atan2(1.0 - 2.0 * x * x), (2.0 * w * z).atan2(1.0 - 2.0 * (x * x + z * z)))
    } else {
        ((-2.0 * x * z).atan2(1.0 - 2.0 * z * z), 0.0)
    };
    [ex, ey, ez].map(|a| ((a.to_degrees() * 10.0).round() / 10.0) as f32)
}

/// Élément de décor par id ou par nom (qui doit alors être unique).
fn find_object<'a>(stage: &'a Stage, v: &Value) -> Result<&'a StageObject, String> {
    let names = || stage.objects.iter().map(|o| format!("{} ({})", o.name, o.id)).collect::<Vec<_>>().join(", ");
    if let Some(id) = v.as_u64() {
        return stage.objects.iter().find(|o| o.id as u64 == id).ok_or_else(|| format!("élément {id} absent du plateau ; éléments : {}", names()));
    }
    let q = norm(v.as_str().ok_or("élément du plateau : id ou nom attendu")?);
    let mut it = stage.objects.iter().filter(|o| norm(&o.name) == q);
    match (it.next(), it.next()) {
        (Some(o), None) => Ok(o),
        (Some(_), Some(_)) => Err(format!("plusieurs éléments s'appellent « {q} » : donner l'id (get_stage)")),
        _ => Err(format!("élément « {q} » absent du plateau (le créer avec set_stage) ; éléments : {}", names())),
    }
}

/// Scène principale : le plus grand praticable.
fn main_deck(stage: &Stage) -> Option<&StageObject> {
    stage.objects.iter().filter(|o| o.kind == "deck").max_by(|a, b| (a.size[0] * a.size[2]).total_cmp(&(b.size[0] * b.size[2])))
}

/// Point visé : « scène », « public », « bas », « haut », un élément du plateau, ou [x, y, z].
fn target_point(stage: &Stage, v: &Value, from: [f32; 3]) -> Result<[f32; 3], String> {
    if v.is_array() {
        return vec3(v, "aim");
    }
    let word = v.as_str().map(norm).unwrap_or_default();
    Ok(match word.as_str() {
        "bas" | "sol" => [from[0], from[1] - 1.0, from[2]],
        "haut" | "plafond" => [from[0], from[1] + 1.0, from[2]],
        // Les musiciens : 1,3 m derrière le nez de scène, à hauteur de visage (comme l'interface).
        "scene" => match main_deck(stage) {
            Some(d) => [d.pos[0] + (from[0] - d.pos[0]) * 0.45, d.pos[1] + d.size[1] + 1.5, d.pos[2] + (d.size[2] / 2.0 - 1.3).max(0.0)],
            None => [from[0] * 0.45, 1.5, -stage.room[1] / 4.0],
        },
        "public" | "salle" => match stage.objects.iter().find(|o| o.kind == "crowd") {
            Some(c) => [from[0] * 0.6, c.pos[1] + 1.6, c.pos[2]],
            None => [from[0] * 0.6, 1.6, stage.room[1] / 4.0],
        },
        _ => {
            let o = find_object(stage, v).map_err(|e| format!("« aim » : scène, public, bas, haut, [x, y, z] ou un élément. {e}"))?;
            [o.pos[0], o.pos[1] + o.size[1] / 2.0, o.pos[2]]
        }
    })
}

/// `n` valeurs réparties de a à b (le milieu s'il n'y en a qu'une).
fn spread(n: usize, a: f32, b: f32) -> Vec<f32> {
    (0..n).map(|i| if n == 1 { (a + b) / 2.0 } else { a + (b - a) * i as f32 / (n - 1) as f32 }).collect()
}

/// Emplacements d'une ligne de `place_fixtures` : positions, orientation du support (degrés autour
/// de la verticale), tête en bas ou non, et contre une tour (couché) ou non.
struct Spots {
    pos: Vec<[f32; 3]>,
    yaw: f32,
    hung: bool,
    side: bool,
}

fn spots(stage: &Stage, p: &Value, n: usize, warnings: &mut Vec<String>) -> Result<Spots, String> {
    let asked = match text(p, "mount").map(|s| norm(&s)).as_deref() {
        None => None,
        Some("dessous" | "accroche" | "tete en bas") => Some(true),
        Some("dessus" | "pose") => Some(false),
        Some(x) => return Err(format!("« mount » : dessous ou dessus (reçu « {x} »)")),
    };
    let along = match p.get("positions").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => {
            let l: Vec<f32> = v.as_array().into_iter().flatten().filter_map(Value::as_f64).map(|x| x as f32).collect();
            if l.len() != n {
                return Err(format!("« positions » : {n} nombres attendus (un par projecteur, dans l'ordre), {} reçus", l.len()));
            }
            Some(l)
        }
    };
    if let Some(on) = p.get("on").filter(|v| !v.is_null()) {
        let o = find_object(stage, on)?;
        if o.rot[0].abs() > 0.5 || o.rot[2].abs() > 0.5 {
            warnings.push(format!("« {} » est incliné : les projecteurs sont placés comme s'il était droit", o.name));
        }
        if o.kind == "tower" {
            // Contre la tour, côté public, à des hauteurs données depuis sa base.
            let hs = along.unwrap_or_else(|| spread(n, if n == 1 { o.size[1] - 0.6 } else { 1.0f32.min(o.size[1]) }, o.size[1] - 0.6));
            let (s, c) = o.rot[1].to_radians().sin_cos();
            let d = o.size[2] / 2.0 + 0.02;
            let pos = hs.iter().map(|h| [o.pos[0] + d * s, o.pos[1] + h, o.pos[2] + d * c]).collect();
            return Ok(Spots { pos, yaw: o.rot[1], hung: false, side: true });
        }
        let half = o.size[0] / 2.0;
        let edge = (half - 0.25).max(0.0);
        let xs = along.unwrap_or_else(|| spread(n, -edge, edge));
        if xs.iter().any(|x| x.abs() > half + 0.01) {
            warnings.push(format!("« {} » fait {} m de large : des projecteurs dépassent (positions comptées depuis son centre)", o.name, r3(o.size[0] as f64)));
        }
        let hung = asked.unwrap_or(matches!(o.kind.as_str(), "truss" | "tbar"));
        let y = match (o.kind.as_str(), hung) {
            // Un pont se tient par le dessous (pos) ; la barre d'un pied en T est à son sommet.
            ("truss", true) => o.pos[1] - 0.02,
            ("tbar", true) => o.pos[1] + o.size[1] - 0.04,
            _ => o.pos[1] + o.size[1],
        };
        let (s, c) = o.rot[1].to_radians().sin_cos();
        let pos = xs.iter().map(|x| [o.pos[0] + x * c, y, o.pos[2] - x * s]).collect();
        return Ok(Spots { pos, yaw: o.rot[1], hung, side: false });
    }
    let pos: Vec<[f32; 3]> = match (opt_vec3(p, "at")?, opt_vec3(p, "from")?, opt_vec3(p, "to")?) {
        (Some(at), None, None) if n == 1 => vec![at],
        (Some(_), None, None) => return Err(format!("« at » place un seul projecteur ({n} donnés) : utiliser from et to, ou une ligne par projecteur")),
        (None, Some(a), Some(b)) => {
            let ax = [0, 1, 2].map(|i| spread(n, a[i], b[i]));
            (0..n).map(|i| [ax[0][i], ax[1][i], ax[2][i]]).collect()
        }
        _ => return Err("emplacement : « on » (élément du plateau), « at » [x, y, z], ou « from » et « to »".into()),
    };
    let hung = asked.unwrap_or(pos.iter().all(|q| q[1] > HANG_ABOVE));
    Ok(Spots { pos, yaw: 0.0, hung, side: false })
}

fn outside(stage: &Stage, p: [f32; 3]) -> bool {
    p[0].abs() > stage.room[0] / 2.0 + 0.01 || p[2].abs() > stage.room[1] / 2.0 + 0.01 || p[1] < -0.01 || p[1] > stage.room[2] + 0.01
}

fn describe(show: &Show) -> Value {
    let st = &show.stage;
    let name = |id: u32| show.fixtures.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_default();
    let missing: Vec<&str> = show.fixtures.iter().filter(|f| !st.fixtures.iter().any(|p| p.fixture == f.id)).map(|f| f.name.as_str()).collect();
    json!({
        "axes": AXES,
        "room": { "width": r3(st.room[0] as f64), "depth": r3(st.room[1] as f64), "height": r3(st.room[2] as f64) },
        "haze": r3(st.haze as f64),
        "objects": st.objects.iter().map(|o| {
            let mut v = json!({ "id": o.id, "kind": o.kind, "name": o.name, "pos": m(o.pos), "size": m(o.size) });
            if o.rot != [0.0; 3] {
                v["rot"] = json!(m(o.rot));
            }
            v
        }).collect::<Vec<_>>(),
        "fixtures": st.fixtures.iter().map(|f| json!({ "id": f.fixture, "name": name(f.fixture), "pos": m(f.pos), "rot": m(f.rot) })).collect::<Vec<_>>(),
        "not_placed": missing,
    })
}

impl Ai {
    /// Plateau 3D : salle, décor, projecteurs placés et restant à placer, types d'éléments.
    pub fn get_stage(&self) -> Value {
        let mut v = self.engine.read_show(|s, _| describe(s));
        let own = self.engine.shapes();
        v["kinds"] = CATALOG
            .iter()
            .map(|(k, label, size)| json!({ "kind": k, "label": label, "size": m(*size) }))
            .chain(own.iter().map(|s| json!({ "kind": s.kind, "label": s.label, "size": m(s.size), "user": true })))
            .collect();
        v
    }

    /// Crée ou remplace une forme 3D de l'utilisateur : assemblage de pièces simples.
    pub fn save_shape(&self, a: &Value) -> Result<Value, String> {
        let mut s: crate::shapes::Shape = serde_json::from_value(json!({
            "label": text(a, "name").ok_or("paramètre « name » manquant")?,
            "group": text(a, "group").unwrap_or_default(),
            "size": a.get("size").ok_or("paramètre « size » manquant ([largeur, hauteur, profondeur] en m)")?,
            "color": text(a, "color"),
            "parts": list(a, "parts"),
        }))
        .map_err(|e| format!("forme invalide : {e}"))?;
        s.validate()?;
        if s.parts.is_empty() {
            return Err("« parts » vide : au moins une pièce".into());
        }
        let exists = self.engine.shapes().iter().any(|x| x.kind == s.kind);
        let mut r = json!({ "kind": s.kind, "name": s.label, "group": s.group, "size": m(s.size), "parts": s.parts.len(),
            "hint": "à poser avec set_stage (kind ci-dessus) ; modifier la forme met à jour tous les éléments qui l'utilisent ; pas d'undo pour une forme" });
        if exists {
            r["replaces"] = json!(true);
        }
        // Pièces qui dépassent nettement : en général une erreur de repère (pos = centre de la pièce).
        let out: Vec<usize> = (0..s.parts.len())
            .filter(|&i| {
                let p = s.parts[i].pos;
                p[0].abs() > s.size[0] * 0.75 || p[2].abs() > s.size[2] * 0.75 || p[1] < -0.05 || p[1] > s.size[1] * 1.25
            })
            .map(|i| i + 1)
            .collect();
        if !out.is_empty() {
            r["warnings"] = json!([format!("pièces dont le centre sort des dimensions annoncées : {out:?}")]);
        }
        if flag(a, "dry_run") {
            r["dry_run"] = json!(true);
            return Ok(r);
        }
        if self.engine.ai_locked() {
            return Err("mode spectacle actif : les modifications par l'IA sont désactivées (à lever par l'utilisateur dans l'onglet Projet)".into());
        }
        if exists && !flag(a, "overwrite") {
            return Err(format!("la forme « {} » existe déjà : autre nom, ou overwrite: true avec l'accord de l'utilisateur", s.label));
        }
        self.engine.save_shape(s, None, true)?;
        Ok(r)
    }

    /// Salle, fumée et décor : ajoute, modifie (par id) ou retire des éléments.
    pub fn set_stage(&self, a: &Value) -> Result<Value, String> {
        // Types intégrés, puis formes ajoutées par l'utilisateur.
        let own = self.engine.shapes();
        let kinds: Vec<(&str, &str, [f32; 3])> = CATALOG.iter().copied().chain(own.iter().map(|s| (s.kind.as_str(), s.label.as_str(), s.size))).collect();
        self.edit(a, "set_stage".into(), |show, _| {
            let st = &mut show.stage;
            let mut warnings = Vec::new();
            if let Some(r) = a.get("room").filter(|v| !v.is_null()) {
                for (i, k) in ["width", "depth", "height"].into_iter().enumerate() {
                    if let Some(x) = r.get(k).and_then(Value::as_f64) {
                        st.room[i] = x as f32;
                    }
                }
                st.room = [st.room[0].clamp(2.0, 200.0), st.room[1].clamp(2.0, 200.0), st.room[2].clamp(2.0, 50.0)];
            }
            if let Some(h) = a.get("haze").and_then(Value::as_f64) {
                st.haze = h.clamp(0.0, 1.0) as f32;
            }
            let mut removed = Vec::new();
            if flag(a, "replace") {
                removed = st.objects.drain(..).map(|o| o.name).collect();
            }
            for v in list(a, "remove") {
                let id = find_object(st, v)?.id;
                removed.extend(st.objects.iter().filter(|o| o.id == id).map(|o| o.name.clone()));
                st.objects.retain(|o| o.id != id);
            }
            let mut done = Vec::new();
            for v in list(a, "objects") {
                let kind = match text(v, "kind") {
                    None => None,
                    Some(k) => Some(kinds.iter().find(|(c, _, _)| *c == k).ok_or_else(|| {
                        format!("type d'élément « {k} » inconnu ; types : {} (en créer un : save_shape)", kinds.iter().map(|(c, l, _)| format!("{c} ({l})")).collect::<Vec<_>>().join(", "))
                    })?),
                };
                let (pos, size, rot) = (opt_vec3(v, "pos")?, opt_vec3(v, "size")?, opt_vec3(v, "rot")?);
                let id = match v.get("id").filter(|x| !x.is_null()) {
                    Some(id) => find_object(st, id)?.id,
                    None => {
                        let (k, label, def) = kind.ok_or("élément à créer : « kind » manquant (« id » pour modifier un élément existant)")?;
                        if st.objects.len() >= MAX_OBJECTS {
                            return Err(format!("{MAX_OBJECTS} éléments au plus"));
                        }
                        let id = st.objects.iter().map(|o| o.id).max().unwrap_or(0).max(st.next_id) + 1;
                        st.next_id = id;
                        let pos = pos.ok_or(format!("« {} » : « pos » [x, y, z] manquant", text(v, "name").unwrap_or_else(|| label.to_string())))?;
                        st.objects.push(StageObject { id, kind: k.to_string(), name: label.to_string(), pos, rot: [0.0; 3], size: *def, color: None });
                        id
                    }
                };
                let o = st.objects.iter_mut().find(|o| o.id == id).ok_or("élément introuvable")?;
                if let Some((k, _, _)) = kind {
                    o.kind = k.to_string();
                }
                if let Some(n) = text(v, "name") {
                    o.name = n;
                }
                o.pos = pos.unwrap_or(o.pos);
                o.size = size.unwrap_or(o.size);
                o.rot = rot.unwrap_or(o.rot);
                if let Some(c) = text(v, "color") {
                    o.color = Some(c);
                }
                done.push(id);
            }
            let out: Vec<String> = st.objects.iter().filter(|o| done.contains(&o.id) && outside(st, o.pos)).map(|o| o.name.clone()).collect();
            if !out.is_empty() {
                warnings.push(format!("hors de la salle ({} × {} m, hauteur {} m) : {}", st.room[0], st.room[1], st.room[2], out.join(", ")));
            }
            let mut r = json!({
                "room": { "width": st.room[0], "depth": st.room[1], "height": st.room[2] },
                "objects": st.objects.iter().filter(|o| done.contains(&o.id)).map(|o| json!({ "id": o.id, "name": o.name, "kind": o.kind, "pos": m(o.pos), "size": m(o.size) })).collect::<Vec<_>>(),
                "hint": "déplacer un pont ne déplace pas ses projecteurs : relancer place_fixtures ; résultat visible dans l'onglet 3D",
            });
            if !removed.is_empty() {
                r["removed"] = json!(removed);
            }
            if !warnings.is_empty() {
                r["warnings"] = json!(warnings);
            }
            Ok(r)
        })
    }

    /// Place des projecteurs patchés : sur un élément (pont, pied, tour, praticable) ou à des coordonnées.
    pub fn place_fixtures(&self, a: &Value) -> Result<Value, String> {
        self.edit(a, "place_fixtures".into(), |show, res| {
            let mut stage = show.stage.clone();
            let mut warnings = Vec::new();
            let mut placed: Vec<u32> = Vec::new();
            let mut removed = Vec::new();
            {
                let ctx = Ctx::new(show, res);
                if let Some(v) = a.get("remove").filter(|v| !v.is_null()) {
                    let ids = ctx.targets(v)?;
                    stage.fixtures.retain(|f| !ids.contains(&f.fixture));
                    removed = ids.iter().map(|id| ctx.name(*id)).collect();
                }
                let rows = list(a, "placements");
                if rows.is_empty() && removed.is_empty() {
                    return Err("« placements » : au moins une ligne { fixtures, on | at | from + to }".into());
                }
                for p in rows {
                    let ids = ctx.targets(p.get("fixtures").ok_or("placement : « fixtures » manquant")?)?;
                    if ids.is_empty() {
                        return Err("placement : aucune fixture trouvée".into());
                    }
                    let sp = spots(&stage, p, ids.len(), &mut warnings)?;
                    let forced = opt_vec3(p, "rotation")?;
                    let beam = p.get("beam").and_then(Value::as_f64).map(|x| x as f32);
                    let mut not_aimed = Vec::new();
                    for (id, pos) in ids.iter().zip(&sp.pos) {
                        let moving = res.iter().find(|r| r.id == *id).is_some_and(|r| r.channels.iter().any(|c| matches!(c.attr, Attr::Pan | Attr::Tilt)));
                        // Base du projecteur : couché contre une tour, tête en bas, ou posé.
                        let base = [if sp.side { 90.0 } else if sp.hung { 180.0 } else { 0.0 }, sp.yaw, 0.0];
                        let rot = if let Some(r) = forced {
                            r
                        } else if moving {
                            // Une tête motorisée vise par son pan / tilt : seul l'accrochage compte.
                            if p.get("aim").is_some_and(|v| !v.is_null()) {
                                not_aimed.push(ctx.name(*id));
                            }
                            base
                        } else {
                            let default = if ctx.role(*id) == "blinder" {
                                json!("public")
                            } else if sp.hung || sp.side || pos[1] > HANG_ABOVE {
                                json!("scène")
                            } else {
                                json!("haut")
                            };
                            let to = target_point(&stage, p.get("aim").filter(|v| !v.is_null()).unwrap_or(&default), *pos)?;
                            aim(*pos, to)
                        };
                        let old = stage.fixtures.iter().find(|f| f.fixture == *id).cloned();
                        stage.fixtures.retain(|f| f.fixture != *id);
                        stage.fixtures.push(FixturePlace {
                            fixture: *id,
                            pos: *pos,
                            rot,
                            beam: beam.or(old.as_ref().and_then(|o| o.beam)),
                            lumens: old.and_then(|o| o.lumens),
                        });
                        if placed.contains(id) {
                            warnings.push(format!("« {} » est placé deux fois : dernière position gardée", ctx.name(*id)));
                        } else {
                            placed.push(*id);
                        }
                    }
                    if !not_aimed.is_empty() {
                        warnings.push(format!("« aim » ignoré pour les têtes motorisées (elles visent par pan / tilt : save_position) : {}", not_aimed.join(", ")));
                    }
                }
                let out: Vec<String> = stage.fixtures.iter().filter(|f| placed.contains(&f.fixture) && outside(&stage, f.pos)).map(|f| ctx.name(f.fixture)).collect();
                if !out.is_empty() {
                    warnings.push(format!("hors de la salle ({} × {} m, hauteur {} m) : {}", stage.room[0], stage.room[1], stage.room[2], out.join(", ")));
                }
            }
            show.stage = stage;
            let d = describe(show);
            let mut r = json!({
                "placed": d["fixtures"].as_array().into_iter().flatten().filter(|f| placed.iter().any(|id| f["id"] == json!(id))).collect::<Vec<_>>(),
                "not_placed": d["not_placed"],
                "hint": "résultat visible dans l'onglet 3D ; demander à l'utilisateur de vérifier les hauteurs et le sens des lyres",
            });
            if !removed.is_empty() {
                r["removed"] = json!(removed);
            }
            if !warnings.is_empty() {
                r["warnings"] = json!(warnings);
            }
            Ok(r)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Direction du faisceau (+y local) pour une orientation YXZ en degrés.
    fn beam(rot: [f32; 3]) -> [f64; 3] {
        let [x, y, z] = rot.map(|a| (a as f64).to_radians());
        // R = Ry · Rx · Rz appliquée à (0, 1, 0).
        let v = [-z.sin(), z.cos(), 0.0];
        let v = [v[0], v[1] * x.cos(), v[1] * x.sin()];
        [v[0] * y.cos() + v[2] * y.sin(), v[1], -v[0] * y.sin() + v[2] * y.cos()]
    }

    #[test]
    fn aim_points_at_target() {
        for (from, to) in [
            ([2.0, 5.0, 1.0], [0.5, 1.5, -6.0]),
            ([-3.0, 4.0, 0.0], [0.0, 1.6, 8.0]),
            ([0.0, 1.0, 0.0], [0.0, 1.0, 5.0]),
            ([0.0, 1.0, 0.0], [4.0, 1.0, 0.0]),
            ([1.0, 0.0, 1.0], [1.0, 3.0, 1.0]),
            ([1.0, 5.0, 1.0], [1.0, 0.0, 1.0]),
        ] {
            let d: Vec<f64> = (0..3).map(|i| (to[i] - from[i]) as f64).collect();
            let n = d.iter().map(|x| x * x).sum::<f64>().sqrt();
            let b = beam(aim(from, to));
            for i in 0..3 {
                assert!((b[i] - d[i] / n).abs() < 0.01, "{from:?} → {to:?} : {b:?}");
            }
        }
    }

    /// Le catalogue suit celui de l'interface.
    #[test]
    fn catalog_matches_interface() {
        let ts = include_str!("../../web/src/lib/viz/objects.ts");
        let lines: Vec<&str> = ts.lines().filter(|l| l.trim_start().starts_with("{ kind: '")).collect();
        assert_eq!(lines.len(), CATALOG.len());
        for ((kind, label, size), l) in CATALOG.iter().zip(lines) {
            let s = format!("size: [{}, {}, {}]", size[0], size[1], size[2]);
            assert!(l.contains(&format!("kind: '{kind}'")) && l.contains(label) && l.contains(&s), "{kind} : {l}");
        }
    }

    #[test]
    fn user_shapes() {
        let (e, ai, _) = crate::ai::tests::setup();
        let part = json!({ "form": "box", "pos": [0, 0.5, 0], "size": [0.4, 1, 0.4] });
        let a = json!({ "name": "Harpe", "group": "Instruments", "size": [0.5, 1.8, 1], "parts": [part] });
        assert!(ai.set_stage(&json!({ "objects": [{ "kind": "xharpe", "pos": [0, 0, 0] }] })).unwrap_err().contains("save_shape"));
        let mut dry = a.clone();
        dry["dry_run"] = json!(true);
        assert_eq!(ai.save_shape(&dry).unwrap()["kind"], "xharpe");
        assert!(e.shapes().is_empty());
        ai.save_shape(&a).unwrap();
        assert!(ai.save_shape(&a).unwrap_err().contains("existe déjà"));
        let r = ai.set_stage(&json!({ "objects": [{ "kind": "xharpe", "pos": [0, 0, 0] }] })).unwrap();
        assert_eq!(r["objects"][0]["size"], json!([0.5, 1.8, 1.0]));
        assert!(ai.get_stage()["kinds"].as_array().unwrap().iter().any(|k| k["kind"] == "xharpe" && k["user"] == true));
        // Remplacée par un modèle .glb, puis supprimée ; l'élément du plateau reste.
        let mut s = e.shapes().remove(0);
        let glb = crate::shapes::tests::glb(r#"{"meshes":[{}]}"#);
        assert!(e.save_shape(s.clone(), Some(&glb), false).is_err());
        let rev = s.rev;
        s = e.save_shape(s, Some(&glb), true).unwrap();
        assert!(s.model && s.parts.is_empty() && s.rev > rev);
        assert!(e.shape_model("xharpe").is_some_and(|p| p.exists()));
        e.remove_shape("xharpe").unwrap();
        assert!(e.shape_model("xharpe").is_none() && e.shapes().is_empty());
        assert!(e.read_show(|s, _| s.stage.objects.iter().any(|o| o.kind == "xharpe")));
    }
}
