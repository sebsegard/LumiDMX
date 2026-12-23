//! Lecture des fixtures Open Fixture Library (format JSON natif OFL).
//! Les fixtures matricielles (canaux modèles $pixelKey) ne sont pas encore gérées.
//!
//! Structure OFL : `availableChannels` (dictionnaire nom → canal, avec une `capability` unique
//! ou une liste `capabilities` typées : Intensity, ColorIntensity, WheelSlot, Pan…), `wheels`
//! (contenu des roues de couleurs / gobos), et `modes` (listes de noms de canaux ; `null` =
//! canal inutilisé). Les canaux 16 bits sont déclarés par `fineChannelAliases`.
//! Le fabricant est généralement absent du fichier : il vient alors du dossier
//! (`manufacturer_hint`), comme dans le dépôt OFL où chaque fabricant a son répertoire.

use super::{title, Attr, Capability, ChannelDef, FixtureDef, ModeDef};
use serde_json::Value;

/// Type de capacité OFL → attribut. Pour une roue, son nom (« Gobo Wheel »…) distingue gobo
/// et couleur.
fn attr_of(typ: &str, c: &Value, ch_name: &str) -> Attr {
    use Attr::*;
    match typ {
        "Intensity" => Dimmer,
        "ColorIntensity" => c["color"].as_str().and_then(Attr::from_color_name).unwrap_or(Generic),
        "ColorPreset" => ColorWheel,
        "WheelSlot" | "WheelShake" | "WheelSlotRotation" | "WheelRotation" => {
            let wheel = c["wheel"].as_str().unwrap_or(ch_name).to_ascii_lowercase();
            if wheel.contains("gobo") {
                if typ.contains("Rotation") { GoboRotation } else { Gobo }
            } else {
                ColorWheel
            }
        }
        "Pan" | "PanContinuous" => Pan,
        "Tilt" | "TiltContinuous" => Tilt,
        "PanTiltSpeed" => PanTiltSpeed,
        "ShutterStrobe" | "StrobeSpeed" | "StrobeDuration" => Shutter,
        "Prism" | "PrismRotation" => Prism,
        "Zoom" => Zoom,
        "Focus" => Focus,
        "Iris" | "IrisEffect" => Iris,
        "Frost" | "FrostEffect" => Frost,
        "Effect" | "EffectSpeed" | "EffectDuration" | "EffectParameter" | "SoundSensitivity" => Effect,
        "Speed" | "Time" => Speed,
        "Maintenance" => Maintenance,
        "NoFunction" => Nothing,
        _ => Generic,
    }
}

/// Emplacement de roue visé par une capacité (`slotNumber` commence à 1 ; une valeur
/// fractionnaire = position entre deux emplacements, ignorée). La roue porte par défaut le nom du canal.
fn wheel_slot<'a>(c: &Value, ch_name: &str, wheels: &'a Value) -> Option<&'a Value> {
    let wheel = c["wheel"].as_str().unwrap_or(ch_name);
    let n = c["slotNumber"].as_f64()?;
    if n.fract() != 0.0 || n < 1.0 {
        return None;
    }
    wheels[wheel]["slots"].get(n as usize - 1)
}

/// Libellé d'une capacité : le commentaire OFL s'il existe, sinon le type complété d'un détail.
fn cap_name(typ: &str, c: &Value, ch_name: &str, wheels: &Value) -> String {
    if let Some(s) = c["comment"].as_str() {
        return s.to_string();
    }
    let extra = match typ {
        "WheelSlot" => wheel_slot(c, ch_name, wheels)
            .and_then(|s| s["name"].as_str().or(s["type"].as_str()))
            .map(String::from),
        "ShutterStrobe" => c["shutterEffect"].as_str().map(String::from),
        "ColorIntensity" => c["color"].as_str().map(String::from),
        "Effect" => c["effectName"].as_str().map(String::from),
        _ => None,
    };
    match extra {
        Some(e) => format!("{typ} {e}"),
        None => typ.to_string(),
    }
}

/// Couleur affichée (première couleur listée) d'un preset ou d'un emplacement de roue.
fn cap_color(typ: &str, c: &Value, ch_name: &str, wheels: &Value) -> Option<String> {
    let colors = match typ {
        "ColorPreset" => &c["colors"],
        "WheelSlot" => &wheel_slot(c, ch_name, wheels)?["colors"],
        _ => return None,
    };
    colors.get(0)?.as_str().map(|s| s.to_ascii_lowercase())
}

/// « 540deg » → 540.
fn degrees(v: &Value) -> Option<f32> {
    v.as_str()?.strip_suffix("deg")?.trim().parse().ok()
}

pub fn parse(text: &str, manufacturer_hint: Option<&str>, source: &str) -> Result<FixtureDef, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("JSON invalide : {e}"))?;
    let model = v["name"].as_str().ok_or("pas une fixture OFL (champ « name » manquant)")?.to_string();
    let manufacturer = v["manufacturer"]
        .as_str()
        .map(String::from)
        .or_else(|| manufacturer_hint.map(title))
        .unwrap_or_else(|| "Inconnu".into());
    let kind = v["categories"][0].as_str().unwrap_or("").to_string();
    let avail = v["availableChannels"].as_object().ok_or("« availableChannels » manquant")?;
    let wheels = &v["wheels"];

    let mut channels: Vec<ChannelDef> = Vec::new();
    let (mut pan_max, mut tilt_max) = (None, None);
    for (name, ch) in avail {
        let caps_json: Vec<&Value> = match ch.get("capability") {
            Some(c) => vec![c],
            None => ch["capabilities"].as_array().map(|a| a.iter().collect()).unwrap_or_default(),
        };
        // Plages exprimées en 16 bits (0..65535) : ramenées sur 8 bits (÷ 257), le modèle interne
        // décrivant les capacités sur le canal principal uniquement.
        let big = caps_json.iter().any(|c| c["dmxRange"][1].as_u64().unwrap_or(0) > 255);
        let scale = |x: u64| if big { (x / 257).min(255) as u8 } else { x.min(255) as u8 };
        let mut attr = None;
        let mut capabilities = Vec::new();
        for c in &caps_json {
            let typ = c["type"].as_str().unwrap_or("Generic");
            // Fonction du canal = celle de la première capacité significative (une plage
            // « NoFunction » en tête, fréquente, ne doit pas en décider).
            let a = attr_of(typ, c, name);
            if attr.is_none() && a != Attr::Nothing {
                attr = Some(a);
            }
            if typ == "Pan" || typ == "Tilt" {
                if let (Some(s), Some(e)) = (degrees(&c["angleStart"]), degrees(&c["angleEnd"])) {
                    let span = Some((e - s).abs());
                    if typ == "Pan" { pan_max = span } else { tilt_max = span }
                }
            }
            let (min, max) = match c["dmxRange"].as_array() {
                Some(r) if r.len() == 2 => (scale(r[0].as_u64().unwrap_or(0)), scale(r[1].as_u64().unwrap_or(255))),
                _ => (0, 255),
            };
            capabilities.push(Capability {
                min,
                max,
                name: cap_name(typ, c, name, wheels),
                color: cap_color(typ, c, name, wheels),
                image: None,
            });
        }
        let attr = attr.unwrap_or(Attr::Nothing);
        let default = ch["defaultValue"].as_u64().map(|d| scale(d)).unwrap_or(0);
        channels.push(ChannelDef { name: name.clone(), attr, fine: false, default, capabilities });
        // Canaux fins : même fonction que le canal principal, sans capacités propres.
        for alias in ch["fineChannelAliases"].as_array().into_iter().flatten() {
            if let Some(a) = alias.as_str() {
                channels.push(ChannelDef { name: a.to_string(), attr, fine: true, default: 0, capabilities: vec![] });
            }
        }
    }

    let mut modes = Vec::new();
    for m in v["modes"].as_array().into_iter().flatten() {
        let name = m["name"].as_str().unwrap_or("Mode").to_string();
        let mut list = Vec::new();
        for c in m["channels"].as_array().into_iter().flatten() {
            match c {
                Value::String(s) => list.push(
                    channels
                        .iter()
                        .position(|d| &d.name == s)
                        .ok_or_else(|| format!("mode « {name} » : canal « {s} » introuvable (fixture matricielle ?)"))?,
                ),
                // Emplacement vide du mode : un canal factice « (inutilisé) » partagé, pour garder
                // le décalage des adresses suivantes.
                Value::Null => {
                    let idx = match channels.iter().position(|d| d.name == "(inutilisé)") {
                        Some(i) => i,
                        None => {
                            channels.push(ChannelDef {
                                name: "(inutilisé)".into(),
                                attr: Attr::Nothing,
                                fine: false,
                                default: 0,
                                capabilities: vec![],
                            });
                            channels.len() - 1
                        }
                    };
                    list.push(idx);
                }
                _ => return Err("fixtures matricielles OFL pas encore prises en charge".into()),
            }
        }
        modes.push(ModeDef { name, channels: list, heads: vec![] });
    }

    FixtureDef {
        key: String::new(),
        manufacturer,
        model,
        kind,
        source: format!("OFL ({source})"),
        channels,
        modes,
        pan_max,
        tilt_max,
    }
    .finalize()
}
