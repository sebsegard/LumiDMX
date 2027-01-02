//! Définitions de fixtures pour une IA : lire une définition de la bibliothèque, en créer ou en
//! modifier une (typiquement à partir de la notice du fabricant fournie par l'utilisateur).
//!
//! Le format est celui de l'éditeur de fixtures de l'interface (`EditDef`), enregistré au format
//! QLC+ dans data/fixtures par `Engine::save_fixture`. Avant d'enregistrer, la définition est
//! relue comme le fera la bibliothèque, et LumiDMX montre ce qu'il en comprend (rôle, capacités
//! par mode) et ce qui risque de mal fonctionner (roue sans couleurs, obturateur sans plage
//! « ouvert »…), pour que l'IA corrige avant que l'utilisateur ne patche.

use super::compose::norm;
use super::rig;
use crate::fixture::{qxf, Attr, EditDef, FixtureDef};
use crate::show::{ChannelView, FixtureView};
use serde_json::{json, Map, Value};

/// Fonctions de canal acceptées : nom du moteur (camelCase, snake_case, avec espaces) ou alias
/// français courant.
const ATTRS: &[(&str, Attr)] = &[
    ("dimmer", Attr::Dimmer),
    ("intensite", Attr::Dimmer),
    ("gradateur", Attr::Dimmer),
    ("red", Attr::Red),
    ("rouge", Attr::Red),
    ("green", Attr::Green),
    ("vert", Attr::Green),
    ("blue", Attr::Blue),
    ("bleu", Attr::Blue),
    ("white", Attr::White),
    ("blanc", Attr::White),
    ("warmwhite", Attr::WarmWhite),
    ("blancchaud", Attr::WarmWhite),
    ("coldwhite", Attr::ColdWhite),
    ("coolwhite", Attr::ColdWhite),
    ("blancfroid", Attr::ColdWhite),
    ("amber", Attr::Amber),
    ("ambre", Attr::Amber),
    ("uv", Attr::Uv),
    ("lime", Attr::Lime),
    ("indigo", Attr::Indigo),
    ("cyan", Attr::Cyan),
    ("magenta", Attr::Magenta),
    ("yellow", Attr::Yellow),
    ("jaune", Attr::Yellow),
    ("pan", Attr::Pan),
    ("tilt", Attr::Tilt),
    ("pantiltspeed", Attr::PanTiltSpeed),
    ("vitessepantilt", Attr::PanTiltSpeed),
    ("colorwheel", Attr::ColorWheel),
    ("rouedecouleurs", Attr::ColorWheel),
    ("rouecouleurs", Attr::ColorWheel),
    ("gobo", Attr::Gobo),
    ("gobowheel", Attr::Gobo),
    ("rouedegobos", Attr::Gobo),
    ("goborotation", Attr::GoboRotation),
    ("rotationgobo", Attr::GoboRotation),
    ("shutter", Attr::Shutter),
    ("strobe", Attr::Shutter),
    ("obturateur", Attr::Shutter),
    ("prism", Attr::Prism),
    ("prisme", Attr::Prism),
    ("zoom", Attr::Zoom),
    ("focus", Attr::Focus),
    ("mise au point", Attr::Focus),
    ("iris", Attr::Iris),
    ("frost", Attr::Frost),
    ("speed", Attr::Speed),
    ("vitesse", Attr::Speed),
    ("effect", Attr::Effect),
    ("effet", Attr::Effect),
    ("macro", Attr::Effect),
    ("maintenance", Attr::Maintenance),
    ("reset", Attr::Maintenance),
    ("nothing", Attr::Nothing),
    ("rien", Attr::Nothing),
    ("generic", Attr::Generic),
    ("autre", Attr::Generic),
];

fn parse_attr(s: &str) -> Option<Attr> {
    let n = norm(s).replace(' ', "");
    ATTRS.iter().find(|(k, _)| k.replace(' ', "") == n).map(|(_, a)| *a)
}

fn attr_list() -> String {
    "dimmer, red, green, blue, white, warmWhite, coldWhite, amber, uv, lime, indigo, cyan, magenta, yellow, pan, tilt, \
     panTiltSpeed, colorWheel, gobo, goboRotation, shutter, prism, zoom, focus, iris, frost, speed, effect, maintenance, nothing, generic"
        .into()
}

/// Définition reçue de l'IA → `EditDef` (noms de champs en snake_case acceptés, fonctions de
/// canal tolérantes), puis validation de l'éditeur.
pub fn parse_def(v: &Value) -> Result<EditDef, String> {
    let mut v = v.clone();
    let o = v.as_object_mut().ok_or("definition : objet attendu")?;
    for (from, to) in [("pan_max", "panMax"), ("tilt_max", "tiltMax"), ("type", "kind")] {
        if let Some(x) = o.remove(from) {
            o.insert(to.into(), x);
        }
    }
    // Sans modes : un mode avec tous les canaux (créé par la validation).
    o.entry("modes").or_insert_with(|| json!([]));
    let chans = o.get_mut("channels").and_then(Value::as_array_mut).ok_or("definition : « channels » manquant (liste des canaux)")?;
    for (i, c) in chans.iter_mut().enumerate() {
        let co = c.as_object_mut().ok_or(format!("canal {} : objet attendu", i + 1))?;
        if let Some(x) = co.remove("capabilities").or_else(|| co.remove("ranges")) {
            co.insert("caps".into(), x);
        }
        let name = co.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
        let a = co.get("attr").and_then(Value::as_str).ok_or(format!("canal « {name} » : « attr » manquant ({})", attr_list()))?;
        let attr = parse_attr(a).ok_or(format!("canal « {name} » : fonction « {a} » inconnue ; fonctions : {}", attr_list()))?;
        co.insert("attr".into(), serde_json::to_value(attr).expect("Attr sérialisable"));
        if let Some(caps) = co.get_mut("caps").and_then(Value::as_array_mut) {
            for k in caps.iter_mut() {
                // [min, max] accepté sous la forme "range".
                if let Some(r) = k.get("range").and_then(Value::as_array).cloned() {
                    if r.len() == 2 {
                        k["min"] = r[0].clone();
                        k["max"] = r[1].clone();
                    }
                    k.as_object_mut().map(|m| m.remove("range"));
                }
            }
        }
    }
    let mut d: EditDef = serde_json::from_value(v).map_err(|e| format!("definition invalide : {e}"))?;
    d.validate()?;
    Ok(d)
}

/// Vue d'une définition dans un mode, comme une fixture patchée (pour les rôles et capacités).
fn view(def: &FixtureDef, mode_idx: usize) -> FixtureView {
    let m = &def.modes[mode_idx];
    FixtureView {
        id: 0,
        name: def.model.clone(),
        def: def.key.clone(),
        manufacturer: def.manufacturer.clone(),
        model: def.model.clone(),
        kind: def.kind.clone(),
        mode: m.name.clone(),
        modes: def.modes.iter().map(|x| x.name.clone()).collect(),
        address: 1,
        universe: 0,
        footprint: m.channels.len(),
        missing: false,
        channels: m
            .channels
            .iter()
            .map(|&ci| {
                let c = &def.channels[ci];
                ChannelView { name: c.name.clone(), attr: c.attr, fine: c.fine, caps: c.capabilities.clone() }
            })
            .collect(),
        pan_max: def.pan_max,
        tilt_max: def.tilt_max,
        pan_range: None,
        tilt_range: None,
        heads: m.heads.clone(),
        fx_pos: None,
        claimed: vec![],
    }
}

/// Ce que LumiDMX comprend d'une définition (par mode) et ce qui risque de mal fonctionner.
pub fn review(d: &EditDef) -> Result<(String, Value, Vec<String>), String> {
    // Relue exactement comme la bibliothèque le fera (format QLC+).
    let def = qxf::parse(&qxf::write(d), "utilisateur")?;
    let modes: Vec<Value> = (0..def.modes.len())
        .map(|i| {
            let v = view(&def, i);
            let (caps, role) = rig::caps_and_role(&v);
            json!({ "mode": v.mode, "channels": v.footprint, "role": role, "caps": caps })
        })
        .collect();
    let mut w = Vec::new();
    let has = |a: Attr| d.channels.iter().any(|c| c.attr == a && !c.fine);
    if (has(Attr::Pan) && d.pan_max.is_none()) || (has(Attr::Tilt) && d.tilt_max.is_none()) {
        w.push("pan / tilt sans amplitude en degrés (panMax, tiltMax) : effets de mouvement et vue 3D approximatifs".into());
    }
    for c in &d.channels {
        let words = |k: &str, list: &[&str]| list.iter().any(|x| norm(k).contains(x));
        match c.attr {
            Attr::ColorWheel if !c.caps.iter().any(|k| k.color.is_some()) => {
                w.push(format!("« {} » : aucune plage n'a de couleur (#rrggbb) : une couleur demandée ne pourra pas choisir l'emplacement le plus proche", c.name));
            }
            // Sans plage « Ouvert », pas grave si la valeur au repos est hors strobe (« Pas de strobe »).
            Attr::Shutter
                if !c.caps.iter().any(|k| words(&k.name, &["ouvert", "open"]))
                    && c.caps.iter().find(|k| c.default >= k.min && c.default <= k.max).is_none_or(|k| {
                        words(&k.name, &["strob", "ferme", "closed", "flash"]) && !words(&k.name, &["pas de", "sans", "no ", "off"])
                    }) =>
            {
                w.push(format!("« {} » : pas de plage « Ouvert » : LumiDMX ne pourra pas ouvrir l'obturateur automatiquement (valeur par défaut : {})", c.name, c.default));
            }
            Attr::Shutter if !c.caps.iter().any(|k| words(&k.name, &["strob", "flash"])) => {
                w.push(format!("« {} » : pas de plage de strobe (nom contenant « strobe »)", c.name));
            }
            Attr::Gobo | Attr::Prism | Attr::GoboRotation if c.caps.is_empty() => {
                w.push(format!("« {} » : aucune plage nommée : gobos, prisme ou rotation ne pourront pas être choisis par leur nom", c.name));
            }
            _ => {}
        }
        if c.fine && !d.channels.iter().any(|x| x.attr == c.attr && !x.fine) {
            w.push(format!("« {} » : canal fin sans canal principal de même fonction", c.name));
        }
    }
    for m in &d.modes {
        if m.heads.len() == 1 {
            w.push(format!("mode « {} » : une seule tête déclarée (inutile : les têtes servent aux barres à plusieurs cellules)", m.name));
        }
    }
    Ok((def.key, json!(modes), w))
}

/// Définition de la bibliothèque, au format de save_fixture_def (prête à être copiée / corrigée).
pub fn to_json(d: &EditDef) -> Value {
    let mut v = serde_json::to_value(d).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        // Champs vides omis : réponse plus courte.
        for c in o.get_mut("channels").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(co) = c.as_object_mut() {
                co.retain(|k, x| !(k == "fine" && x == false) && !(k == "default" && x == 0) && !(k == "caps" && x.as_array().is_some_and(Vec::is_empty)));
            }
        }
        o.retain(|_, x| !x.is_null());
    }
    v
}

/// Fixtures du patch touchées par le remplacement d'une définition (mode disparu).
pub fn broken_modes(patched: &[(String, String)], d: &EditDef) -> Vec<String> {
    patched.iter().filter(|(_, mode)| !d.modes.iter().any(|m| &m.name == mode)).map(|(name, mode)| format!("{name} (mode « {mode} »)")).collect()
}

/// Résultat lisible d'un examen ou d'un enregistrement.
pub fn result(key: &str, modes: Value, warnings: Vec<String>, extra: Map<String, Value>) -> Value {
    let mut o = Map::new();
    o.insert("model".into(), json!(key));
    o.insert("modes".into(), modes);
    if !warnings.is_empty() {
        o.insert("warnings".into(), json!(warnings));
    }
    o.extend(extra);
    Value::Object(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot() -> Value {
        json!({
            "manufacturer": "Acme", "model": "Spot 60", "type": "Moving Head", "pan_max": 540, "tilt_max": 270,
            "channels": [
                { "name": "Pan", "attr": "pan" }, { "name": "Pan fin", "attr": "pan", "fine": true },
                { "name": "Tilt", "attr": "tilt" },
                { "name": "Dimmer", "attr": "intensité" },
                { "name": "Strobe", "attr": "obturateur", "default": 255, "capabilities": [
                    { "min": 0, "max": 9, "name": "Fermé" }, { "range": [10, 249], "name": "Strobe lent → rapide" }, { "min": 250, "max": 255, "name": "Ouvert" } ] },
                { "name": "Couleur", "attr": "roue de couleurs", "caps": [
                    { "min": 0, "max": 9, "name": "Blanc", "color": "#ffffff" }, { "min": 10, "max": 19, "name": "Rouge", "color": "#ff0000" } ] },
                { "name": "Gobo", "attr": "gobo_wheel", "caps": [ { "min": 0, "max": 9, "name": "Ouvert" }, { "min": 10, "max": 19, "name": "Étoile" } ] }
            ],
            "modes": [
                { "name": "7 canaux", "channels": ["Pan", "Pan fin", "Tilt", "Dimmer", "Strobe", "Couleur", "Gobo"] },
                { "name": "5 canaux", "channels": ["Pan", "Tilt", "Dimmer", "Couleur", "Gobo"] }
            ]
        })
    }

    #[test]
    fn parse_and_review() {
        let d = parse_def(&spot()).unwrap();
        assert_eq!((d.kind.as_str(), d.pan_max), ("Moving Head", Some(540.0)));
        assert_eq!(d.channels[3].attr, Attr::Dimmer);
        assert_eq!(d.channels[4].caps[1].min, 10);
        let (key, modes, warnings) = review(&d).unwrap();
        assert_eq!(key, "acme/spot-60");
        assert_eq!(modes[0]["role"], "lyre spot");
        assert_eq!(modes[1]["channels"], 5);
        assert!(warnings.is_empty(), "{warnings:?}");

        // Problèmes signalés : roue sans couleurs, obturateur sans « Ouvert », pas d'amplitude.
        let mut bad = spot();
        bad.as_object_mut().unwrap().remove("tilt_max");
        bad["channels"][4]["capabilities"] = json!([{ "min": 0, "max": 255, "name": "Strobe" }]);
        bad["channels"][5]["caps"] = json!([{ "min": 0, "max": 255, "name": "Couleurs" }]);
        let (_, _, w) = review(&parse_def(&bad).unwrap()).unwrap();
        assert_eq!(w.len(), 3, "{w:?}");

        // Erreurs claires.
        let mut e = spot();
        e["channels"][0]["attr"] = json!("tourne");
        assert!(parse_def(&e).unwrap_err().contains("fonctions"));
        let mut e = spot();
        e["modes"][1]["channels"] = json!(["Pan", "Zoom"]);
        assert!(parse_def(&e).unwrap_err().contains("Zoom"));
        assert_eq!(broken_modes(&[("Spot 1".into(), "16 canaux".into())], &d), ["Spot 1 (mode « 16 canaux »)"]);
    }
}
