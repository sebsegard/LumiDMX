//! Lecture des définitions QLC+ (.qxf, XML). Gère l'ancien format (<Group>) et le nouveau (Preset=).
//!
//! Structure d'un .qxf : <FixtureDefinition> contient les <Channel> (nom, groupe ou preset,
//! <Capability Min Max>) puis les <Mode>, qui listent les canaux par nom avec leur numéro
//! (<Channel Number="n">) et éventuellement des <Head> (positions des canaux de chaque cellule).
//! <Physical><Focus PanMax TiltMax> donne l'amplitude des mouvements.
//!
//! Ce module sait aussi écrire ce format (`write`) : l'éditeur de fixtures de LumiDMX enregistre
//! en .qxf, donc les définitions créées restent lisibles par QLC+.

use super::{Attr, Capability, ChannelDef, EditDef, FixtureDef, ModeDef};
use roxmltree::{Document, Node, ParsingOptions};

/// Enfants directs de `n` portant la balise `tag`.
fn el<'a, 'i>(n: Node<'a, 'i>, tag: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(move |c| c.is_element() && c.tag_name().name() == tag)
}

fn text_of(n: Node, tag: &'static str) -> Option<String> {
    el(n, tag).next().and_then(|c| c.text()).map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// (PanMax, TiltMax) en degrés, lus dans <Physical><Focus> (au niveau fixture ou mode).
fn physical(n: Node) -> (Option<f32>, Option<f32>) {
    let Some(f) = el(n, "Physical").next().and_then(|p| el(p, "Focus").next()) else {
        return (None, None);
    };
    let num = |a: &str| f.attribute(a).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0);
    (num("PanMax"), num("TiltMax"))
}

/// Format récent : attribut `Preset="IntensityRed"`, `"PositionPanFine"`… Le suffixe « Fine »
/// indique l'octet de poids faible d'un canal 16 bits.
fn from_preset(p: &str) -> (Attr, bool) {
    use Attr::*;
    let fine = p.ends_with("Fine");
    let base = p.strip_suffix("Fine").unwrap_or(p);
    let attr = match base {
        "IntensityMasterDimmer" | "IntensityDimmer" => Dimmer,
        "IntensityRed" => Red,
        "IntensityGreen" => Green,
        "IntensityBlue" => Blue,
        "IntensityWhite" => White,
        "IntensityAmber" => Amber,
        "IntensityUV" => Uv,
        "IntensityLime" => Lime,
        "IntensityIndigo" => Indigo,
        "IntensityCyan" => Cyan,
        "IntensityMagenta" => Magenta,
        "IntensityYellow" => Yellow,
        "PositionPan" | "PositionXAxis" => Pan,
        "PositionTilt" | "PositionYAxis" => Tilt,
        "ColorWheel" | "ColorMacro" => ColorWheel,
        "GoboWheel" => Gobo,
        "GoboIndex" => GoboRotation,
        "NoFunction" => Nothing,
        s if s.starts_with("SpeedPan") || s.starts_with("SpeedTilt") => PanTiltSpeed,
        s if s.starts_with("Speed") => Speed,
        s if s.starts_with("Gobo") => GoboRotation,
        s if s.starts_with("ShutterStrobe") => Shutter,
        s if s.starts_with("ShutterIris") => Iris,
        s if s.starts_with("BeamFocus") => Focus,
        s if s.starts_with("BeamZoom") => Zoom,
        s if s.starts_with("Prism") => Prism,
        _ => Generic,
    };
    (attr, fine)
}

/// Ancien format : <Group>Intensity</Group> + <Colour>Red</Colour>. Le groupe est trop grossier
/// (ex. « Beam » couvre zoom, focus, iris…) : le nom du canal sert à préciser la fonction.
fn from_group(group: &str, colour: Option<&str>, name: &str) -> Attr {
    use Attr::*;
    let lname = name.to_ascii_lowercase();
    match group {
        "Intensity" => colour
            .and_then(Attr::from_color_name)
            .or_else(|| {
                ["red", "green", "blue", "white", "amber", "uv", "cyan", "magenta", "yellow", "lime"]
                    .iter()
                    .find(|c| lname.split_whitespace().any(|w| w == **c))
                    .and_then(|c| Attr::from_color_name(c))
            })
            .unwrap_or(Dimmer),
        "Colour" => ColorWheel,
        "Gobo" => {
            if lname.contains("rot") { GoboRotation } else { Gobo }
        }
        "Prism" => Prism,
        "Shutter" => Shutter,
        "Beam" => {
            if lname.contains("zoom") {
                Zoom
            } else if lname.contains("focus") {
                Focus
            } else if lname.contains("iris") {
                Iris
            } else if lname.contains("frost") {
                Frost
            } else {
                Generic
            }
        }
        "Speed" => {
            if lname.contains("pan") || lname.contains("tilt") { PanTiltSpeed } else { Speed }
        }
        "Effect" => Effect,
        "Pan" => Pan,
        "Tilt" => Tilt,
        "Maintenance" => Maintenance,
        "Nothing" => Nothing,
        _ => Generic,
    }
}

/// Lit un .qxf. Priorité pour la fonction d'un canal : `LumiAttr` (écrit par LumiDMX),
/// puis `Preset`, puis l'ancien <Group>.
pub fn parse(xml: &str, source: &str) -> Result<FixtureDef, String> {
    // Les fichiers QLC+ commencent par <!DOCTYPE FixtureDefinition>.
    let opts = ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = Document::parse_with_options(xml, opts).map_err(|e| format!("XML invalide : {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "FixtureDefinition" {
        return Err("ce n'est pas une définition de fixture QLC+".into());
    }
    let manufacturer = text_of(root, "Manufacturer").unwrap_or_else(|| "Inconnu".into());
    let model = text_of(root, "Model").ok_or("modèle manquant")?;
    let kind = text_of(root, "Type").unwrap_or_default();

    let mut channels = Vec::new();
    for ch in el(root, "Channel") {
        let name = ch.attribute("Name").unwrap_or("?").to_string();
        let default = ch.attribute("Default").and_then(|d| d.parse().ok()).unwrap_or(0);
        // LumiAttr : attribut exact écrit par l'éditeur de LumiDMX (ignoré par QLC+).
        let lumi = ch
            .attribute("LumiAttr")
            .and_then(|a| serde_json::from_value::<Attr>(serde_json::Value::String(a.to_string())).ok());
        let byte_fine = el(ch, "Group").next().and_then(|g| g.attribute("Byte")) == Some("1");
        let (attr, fine) = if let Some(a) = lumi {
            (a, byte_fine)
        } else {
            match ch.attribute("Preset") {
                Some(p) => from_preset(p),
                None => {
                    let g = el(ch, "Group").next();
                    let group = g.and_then(|g| g.text()).unwrap_or("").trim().to_string();
                    let colour = text_of(ch, "Colour");
                    (from_group(&group, colour.as_deref(), &name), byte_fine)
                }
            }
        };
        // Ressource d'une capacité (attributs Color / Res1 / Res selon les versions de QLC+) :
        // « #rrggbb » = couleur, sinon chemin d'image (gobo).
        let capabilities = el(ch, "Capability")
            .map(|c| {
                let res = ["Color", "Res1", "Res"].iter().filter_map(|a| c.attribute(*a)).collect::<Vec<_>>();
                Capability {
                    min: c.attribute("Min").and_then(|v| v.parse().ok()).unwrap_or(0),
                    max: c.attribute("Max").and_then(|v| v.parse().ok()).unwrap_or(255),
                    name: c.text().unwrap_or("").trim().to_string(),
                    color: res.iter().find(|v| v.starts_with('#')).map(|v| v.to_ascii_lowercase()),
                    image: res.iter().find(|v| !v.starts_with('#') && !v.is_empty()).map(|v| v.to_string()),
                }
            })
            .collect();
        channels.push(ChannelDef { name, attr, fine, default, capabilities });
    }

    let (mut pan_max, mut tilt_max) = physical(root);
    let mut modes = Vec::new();
    for m in el(root, "Mode") {
        let name = m.attribute("Name").unwrap_or("Mode").to_string();
        let mut list = Vec::new();
        for (i, c) in el(m, "Channel").enumerate() {
            let num: usize = c.attribute("Number").and_then(|n| n.parse().ok()).unwrap_or(i);
            let cname = c.text().unwrap_or("").trim();
            let idx = channels
                .iter()
                .position(|d: &ChannelDef| d.name == cname)
                .ok_or_else(|| format!("mode « {name} » : canal « {cname} » introuvable"))?;
            list.push((num, idx));
        }
        // L'ordre des adresses est donné par Number, pas par l'ordre dans le fichier.
        list.sort_by_key(|x| x.0);
        let heads = el(m, "Head")
            .map(|h| el(h, "Channel").filter_map(|c| c.text()?.trim().parse().ok()).collect())
            .collect();
        // Amplitudes : celles de la fixture si présentes, sinon celles du premier mode qui en donne.
        let (p, t) = physical(m);
        pan_max = pan_max.or(p);
        tilt_max = tilt_max.or(t);
        modes.push(ModeDef { name, channels: list.into_iter().map(|x| x.1).collect(), heads });
    }

    FixtureDef {
        key: String::new(),
        manufacturer,
        model,
        kind,
        source: format!("QLC+ ({source})"),
        channels,
        modes,
        pan_max,
        tilt_max,
    }
    .finalize()
}

/// Échappement XML des textes et attributs.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Groupe QLC+ (et couleur éventuelle) d'un attribut, pour que QLC+ comprenne le fichier écrit.
/// La correspondance perd de l'information (ex. WarmWhite → White) : `LumiAttr` la conserve.
fn qlc_group(a: Attr) -> (&'static str, Option<&'static str>) {
    use Attr::*;
    match a {
        Dimmer => ("Intensity", None),
        Red => ("Intensity", Some("Red")),
        Green => ("Intensity", Some("Green")),
        Blue => ("Intensity", Some("Blue")),
        White | WarmWhite | ColdWhite => ("Intensity", Some("White")),
        Amber => ("Intensity", Some("Amber")),
        Uv => ("Intensity", Some("UV")),
        Lime => ("Intensity", Some("Lime")),
        Indigo => ("Intensity", Some("Indigo")),
        Cyan => ("Intensity", Some("Cyan")),
        Magenta => ("Intensity", Some("Magenta")),
        Yellow => ("Intensity", Some("Yellow")),
        Pan => ("Pan", None),
        Tilt => ("Tilt", None),
        PanTiltSpeed | Speed => ("Speed", None),
        ColorWheel => ("Colour", None),
        Gobo | GoboRotation => ("Gobo", None),
        Shutter => ("Shutter", None),
        Prism => ("Prism", None),
        Zoom | Focus | Iris | Frost => ("Beam", None),
        Maintenance => ("Maintenance", None),
        Nothing => ("Nothing", None),
        Effect | Generic => ("Effect", None),
    }
}

/// Écrit une définition au format QLC+ (.qxf). L'attribut `LumiAttr` garde la fonction exacte.
pub fn write(d: &EditDef) -> String {
    let mut x = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE FixtureDefinition>\n<FixtureDefinition xmlns=\"http://www.qlcplus.org/FixtureDefinition\">\n <Creator>\n  <Name>LumiDMX</Name>\n  <Version>0.1</Version>\n  <Author>LumiDMX</Author>\n </Creator>\n",
    );
    x += &format!(" <Manufacturer>{}</Manufacturer>\n <Model>{}</Model>\n <Type>{}</Type>\n", esc(&d.manufacturer), esc(&d.model), esc(if d.kind.is_empty() { "Other" } else { &d.kind }));
    for c in &d.channels {
        let attr = serde_json::to_value(c.attr).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        x += &format!(" <Channel Name=\"{}\" Default=\"{}\" LumiAttr=\"{}\">\n", esc(&c.name), c.default, attr);
        let (group, colour) = qlc_group(c.attr);
        x += &format!("  <Group Byte=\"{}\">{group}</Group>\n", if c.fine { 1 } else { 0 });
        if let Some(col) = colour {
            x += &format!("  <Colour>{col}</Colour>\n");
        }
        if c.caps.is_empty() {
            x += &format!("  <Capability Min=\"0\" Max=\"255\">{}</Capability>\n", esc(&c.name));
        }
        for k in &c.caps {
            let mut attrs = format!("Min=\"{}\" Max=\"{}\"", k.min, k.max);
            if let Some(col) = &k.color {
                attrs += &format!(" Color=\"{}\"", esc(col));
            }
            if let Some(img) = &k.image {
                attrs += &format!(" Res1=\"{}\"", esc(img));
            }
            x += &format!("  <Capability {attrs}>{}</Capability>\n", esc(&k.name));
        }
        x += " </Channel>\n";
    }
    for m in &d.modes {
        x += &format!(" <Mode Name=\"{}\">\n", esc(&m.name));
        if d.pan_max.is_some() || d.tilt_max.is_some() {
            x += &format!(
                "  <Physical>\n   <Focus Type=\"Head\" PanMax=\"{}\" TiltMax=\"{}\"/>\n  </Physical>\n",
                d.pan_max.unwrap_or(0.0),
                d.tilt_max.unwrap_or(0.0)
            );
        }
        for (i, n) in m.channels.iter().enumerate() {
            x += &format!("  <Channel Number=\"{i}\">{}</Channel>\n", esc(n));
        }
        for h in &m.heads {
            x += "  <Head>\n";
            for n in h {
                if let Some(pos) = m.channels.iter().position(|c| c == n) {
                    x += &format!("   <Channel>{pos}</Channel>\n");
                }
            }
            x += "  </Head>\n";
        }
        x += " </Mode>\n";
    }
    x += "</FixtureDefinition>\n";
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{EditChannel, EditMode};

    #[test]
    fn write_then_parse() {
        let mut d = EditDef {
            manufacturer: "Test & Co".into(),
            model: "Spot <1>".into(),
            kind: "Moving Head".into(),
            pan_max: Some(540.0),
            tilt_max: Some(180.0),
            channels: vec![
                EditChannel { name: "Pan".into(), attr: Attr::Pan, fine: false, default: 0, caps: vec![] },
                EditChannel { name: "Pan fin".into(), attr: Attr::Pan, fine: true, default: 0, caps: vec![] },
                EditChannel { name: "Iris".into(), attr: Attr::Iris, fine: false, default: 0, caps: vec![] },
                EditChannel {
                    name: "Gobo".into(),
                    attr: Attr::Gobo,
                    fine: false,
                    default: 0,
                    caps: vec![
                        Capability { min: 0, max: 9, name: "Ouvert".into(), color: None, image: None },
                        Capability { min: 10, max: 19, name: "Étoile".into(), color: None, image: Some("builtin/etoile.svg".into()) },
                    ],
                },
                EditChannel {
                    name: "Couleur".into(),
                    attr: Attr::ColorWheel,
                    fine: false,
                    default: 0,
                    caps: vec![Capability { min: 0, max: 255, name: "Rouge".into(), color: Some("#ff0000".into()), image: None }],
                },
            ],
            modes: vec![EditMode {
                name: "5 canaux".into(),
                channels: vec!["Pan".into(), "Pan fin".into(), "Iris".into(), "Gobo".into(), "Couleur".into()],
                heads: vec![vec!["Iris".into()], vec!["Gobo".into(), "Couleur".into()]],
            }],
        };
        d.validate().unwrap();
        let back = parse(&write(&d), "test").unwrap();
        assert_eq!(back.model, "Spot <1>");
        assert_eq!(back.key, "test-co/spot-1");
        assert_eq!(back.pan_max, Some(540.0));
        let attrs: Vec<(Attr, bool)> = back.channels.iter().map(|c| (c.attr, c.fine)).collect();
        assert_eq!(attrs, vec![(Attr::Pan, false), (Attr::Pan, true), (Attr::Iris, false), (Attr::Gobo, false), (Attr::ColorWheel, false)]);
        assert_eq!(back.channels[3].capabilities[1].image.as_deref(), Some("builtin/etoile.svg"));
        assert_eq!(back.channels[4].capabilities[0].color.as_deref(), Some("#ff0000"));
        // Têtes : positions dans le mode, relues à l'identique.
        assert_eq!(back.modes[0].heads, vec![vec![2], vec![3, 4]]);
        assert_eq!(EditDef::from(&back).modes[0].heads, d.modes[0].heads);
        // Chevauchement refusé
        d.channels[3].caps[1].min = 5;
        assert!(d.validate().is_err());
    }
}
