//! « Connecter une IA » : inscrit LumiDMX dans les réglages des applications Claude et ChatGPT
//! installées sur ce PC, et dit si l'assistant est en train de l'utiliser.
//!
//! Ces fichiers appartiennent à l'utilisateur : on n'y touche qu'à sa demande, on ne change que
//! l'entrée « lumidmx », on garde une copie de l'original, et un fichier illisible est laissé tel quel.
//! Leur contenu (qui peut comporter des clés) n'est jamais renvoyé à l'interface.

use serde_json::{json, value::RawValue, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Nom de l'entrée ajoutée.
const NAME: &str = "lumidmx";
/// La passerelle se signale toutes les 10 s ; au-delà de ce silence, l'assistant est parti.
const ALIVE: Duration = Duration::from_secs(25);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum App {
    Claude,
    ChatGpt,
}

impl App {
    pub const ALL: [App; 2] = [App::Claude, App::ChatGpt];

    pub fn id(self) -> &'static str {
        match self {
            App::Claude => "claude",
            App::ChatGpt => "chatgpt",
        }
    }
    pub fn from_id(id: &str) -> Option<App> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }
    /// Application d'après le nom qu'annonce le client MCP (« claude-ai », « codex-mcp-client »…).
    fn from_client(name: &str) -> Option<App> {
        let n = name.to_lowercase();
        if n.contains("claude") {
            Some(App::Claude)
        } else if ["codex", "chatgpt", "openai"].iter().any(|k| n.contains(k)) {
            Some(App::ChatGpt)
        } else {
            None
        }
    }
}

// ——— Présence des assistants ———

static SEEN: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());

/// Note qu'un client MCP (nom annoncé à la connexion) vient de se manifester.
pub fn seen(client: &str) {
    let name: String = client.chars().filter(|c| c.is_ascii_alphanumeric() || " -_.".contains(*c)).take(60).collect();
    if name.is_empty() {
        return;
    }
    let mut l = SEEN.lock().unwrap();
    l.retain(|(n, t)| *n != name && t.elapsed() < ALIVE);
    l.push((name, Instant::now()));
}

fn active() -> Vec<String> {
    SEEN.lock().unwrap().iter().filter(|(_, t)| t.elapsed() < ALIVE).map(|(n, _)| n.clone()).collect()
}

// ——— Fichiers de réglages ———

type Env<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

fn system_env(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Sous-dossiers de `dir` dont le nom commence par `prefix` (sans tenir compte de la casse).
fn subdirs(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(prefix))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v
}

/// Dossiers où Claude peut ranger ses réglages, du plus probable au moins probable. Sous Windows,
/// l'emplacement dépend de la version et du mode d'installation (Microsoft Store ou non).
fn claude_dirs(env: Env) -> Vec<PathBuf> {
    let mut v = vec![];
    if cfg!(windows) {
        if let Some(local) = env("LOCALAPPDATA") {
            v.extend(subdirs(&local.join("Claude-Data"), "claude_"));
            for p in subdirs(&local.join("Packages"), "claude_") {
                v.extend(subdirs(&p.join("LocalCache/Local/Claude-Data"), "claude_"));
                v.push(p.join("LocalCache/Roaming/Claude"));
            }
        }
        v.extend(env("APPDATA").map(|d| d.join("Claude")));
    } else if cfg!(target_os = "macos") {
        v.extend(env("HOME").map(|h| h.join("Library/Application Support/Claude")));
    } else {
        v.extend(env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config"))).map(|d| d.join("Claude")));
    }
    v
}

/// Fichiers à régler : le dossier le plus probable, et les autres s'ils contiennent déjà un fichier
/// (l'application n'en lit qu'un, sans dire lequel). Vide : application absente.
fn files(app: App, env: Env) -> Vec<PathBuf> {
    match app {
        App::Claude => {
            let dirs: Vec<PathBuf> = claude_dirs(env).into_iter().filter(|d| d.is_dir()).collect();
            dirs.iter().enumerate().map(|(i, d)| (i, d.join("claude_desktop_config.json"))).filter(|(i, f)| *i == 0 || f.is_file()).map(|(_, f)| f).collect()
        }
        // L'application ChatGPT et Codex partagent ce fichier.
        App::ChatGpt => env("CODEX_HOME")
            .or_else(|| env(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|h| h.join(".codex")))
            .filter(|d| d.is_dir())
            .map(|d| vec![d.join("config.toml")])
            .unwrap_or_default(),
    }
}

/// Commande que l'assistant doit lancer pour joindre ce LumiDMX.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
}

impl Launch {
    /// Cet exécutable, avec son port et son dossier de données (l'assistant le lance depuis un autre
    /// dossier : le chemin doit être complet pour retrouver les mêmes projets).
    pub fn current(port: u16, data: &Path) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let data = std::path::absolute(data).map_err(|e| e.to_string())?;
        let mut args = vec!["--mcp".to_string()];
        if port != 8080 {
            args.extend(["--port".into(), port.to_string()]);
        }
        args.extend(["--data".into(), data.to_string_lossy().into_owned()]);
        Ok(Self { command: exe.to_string_lossy().into_owned(), args })
    }
}

fn read(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(t) => Ok(t.trim_start_matches('\u{feff}').to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("lecture impossible de {} : {e}", path.display())),
    }
}

fn parse_json(text: &str) -> Result<Value, String> {
    let v = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|e| e.to_string())? };
    let ok = v.is_object() && v.get("mcpServers").is_none_or(Value::is_object);
    ok.then_some(v).ok_or("contenu inattendu".into())
}

/// Objet JSON dont l'ordre et le texte de chaque valeur sont conservés.
#[derive(Default)]
struct RawObject(Vec<(String, Box<RawValue>)>);

impl<'de> serde::Deserialize<'de> for RawObject {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = RawObject;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("un objet JSON")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<RawObject, A::Error> {
                let mut v = vec![];
                while let Some(e) = m.next_entry()? {
                    v.push(e);
                }
                Ok(RawObject(v))
            }
        }
        d.deserialize_map(V)
    }
}

impl RawObject {
    fn set(&mut self, key: &str, text: String) -> Result<(), String> {
        let raw = RawValue::from_string(text).map_err(|e| e.to_string())?;
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = raw,
            None => self.0.push((key.into(), raw)),
        }
        Ok(())
    }
    /// Texte de l'objet ; `pad` : retrait de sa ligne d'ouverture.
    fn text(&self, pad: &str) -> String {
        if self.0.is_empty() {
            return "{}".into();
        }
        let lines: Vec<String> = self.0.iter().map(|(k, v)| format!("{pad}  {}: {}", json!(k), v.get())).collect();
        format!("{{\n{}\n{pad}}}", lines.join(",\n"))
    }
}

/// Texte du fichier de Claude avec (Some) ou sans (None) l'entrée LumiDMX ; le reste est conservé.
fn edit_json(text: &str, launch: Option<&Launch>) -> Result<String, String> {
    parse_json(text)?;
    let read = |t: &str| serde_json::from_str::<RawObject>(t).map_err(|e| e.to_string());
    let mut root = if text.trim().is_empty() { RawObject::default() } else { read(text)? };
    let mut servers = match root.0.iter().find(|(k, _)| k == "mcpServers") {
        Some((_, v)) => read(v.get())?,
        None if launch.is_none() => return Ok(text.into()),
        None => RawObject::default(),
    };
    match launch {
        Some(l) => servers.set(NAME, format!("{{\n      \"command\": {},\n      \"args\": {}\n    }}", json!(l.command), json!(l.args)))?,
        None => servers.0.retain(|(k, _)| k != NAME),
    }
    root.set("mcpServers", servers.text("  "))?;
    Ok(root.text("") + "\n")
}

fn parse_toml(text: &str) -> Result<toml_edit::Document<String>, String> {
    toml_edit::Document::parse(text.to_string()).map_err(|e| e.message().to_string())
}

/// Même chose pour ChatGPT (TOML). Le texte est retouché sur place : commentaires et mise en forme
/// restent, et le résultat est relu avant d'être accepté.
fn edit_toml(text: &str, launch: Option<&Launch>) -> Result<String, String> {
    let doc = parse_toml(text)?;
    let mine = doc.get("mcp_servers").and_then(|s| s.get(NAME));
    let mut out = text.to_string();
    match (launch, mine) {
        (Some(l), Some(e)) => {
            // Entrée déjà là : seules la commande et ses arguments changent (délais, autorisations gardés).
            let span = |k: &str| e.get(k).and_then(|v| v.span()).ok_or("entrée « lumidmx » incomplète");
            let mut edits = [(span("command")?, json!(l.command).to_string()), (span("args")?, json!(l.args).to_string())];
            edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
            for (r, new) in edits {
                out.replace_range(r, &new);
            }
        }
        (Some(l), None) => {
            if !out.is_empty() {
                out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
            }
            // Les chaînes JSON (guillemets, \\ doublés) sont aussi des chaînes TOML.
            out.push_str(&format!("[mcp_servers.{NAME}]\ncommand = {}\nargs = {}\n", json!(l.command), json!(l.args)));
        }
        (None, Some(_)) => {
            let ours = |line: &str| line.trim().strip_prefix("[mcp_servers.lumidmx").is_some_and(|r| r.starts_with([']', '.']));
            let mut skip = false;
            out = text
                .split_inclusive('\n')
                .filter(|l| {
                    if l.starts_with('[') {
                        skip = ours(l);
                    }
                    !skip
                })
                .collect();
            if text.trim_end().len() > out.trim_end().len() && text.starts_with(out.trim_end()) {
                out = out.trim_end().to_string() + if out.trim().is_empty() { "" } else { "\n" }; // était en fin de fichier
            }
        }
        (None, None) => {}
    }
    match entry(App::ChatGpt, &out) {
        Ok(e) if e.as_ref() == launch => Ok(out),
        _ => Err("mise en forme inhabituelle, à régler à la main".into()),
    }
}

fn edit(app: App, text: &str, launch: Option<&Launch>) -> Result<String, String> {
    match app {
        App::Claude => edit_json(text, launch),
        App::ChatGpt => edit_toml(text, launch),
    }
}

/// Entrée LumiDMX présente dans le fichier.
fn entry(app: App, text: &str) -> Result<Option<Launch>, String> {
    let of = |c: Option<&str>, args: Vec<String>| c.map(|c| Launch { command: c.into(), args });
    Ok(match app {
        App::Claude => {
            let v = parse_json(text)?;
            let e = &v["mcpServers"][NAME];
            of(e["command"].as_str(), e["args"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect())
        }
        App::ChatGpt => {
            let doc = parse_toml(text)?;
            let e = doc.get("mcp_servers").and_then(|s| s.get(NAME));
            of(
                e.and_then(|e| e.get("command")).and_then(|c| c.as_str()),
                e.and_then(|e| e.get("args")).and_then(|a| a.as_array()).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect(),
            )
        }
    })
}

/// Remplace le fichier d'un coup, avec les mêmes droits ; l'original est copié à côté.
fn replace(path: &Path, text: &str) -> Result<(), String> {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()); // lien symbolique : écrire dans sa cible
    let with = |ext: &str| {
        let mut n = path.file_name().unwrap_or_default().to_os_string();
        n.push(ext);
        path.with_file_name(n)
    };
    let err = |e: std::io::Error| format!("écriture impossible dans {} : {e}", path.display());
    let tmp = with(".lumidmx-tmp");
    if path.exists() {
        fs::copy(&path, with(".avant-lumidmx")).map_err(err)?;
        fs::copy(&path, &tmp).map_err(err)?; // reprend les droits d'accès du fichier
    }
    fs::write(&tmp, text).and_then(|_| fs::rename(&tmp, &path)).map_err(err)
}

fn set_with(app: App, launch: Option<&Launch>, env: Env) -> Result<(), String> {
    let list = files(app, env);
    if list.is_empty() {
        return Err("application introuvable sur ce PC : l'installer, l'ouvrir une fois, puis réessayer".into());
    }
    // Tout est préparé avant d'écrire : un fichier illisible n'interrompt pas à mi-chemin.
    let mut todo = vec![];
    for f in &list {
        let old = read(f)?;
        if launch.is_none() && old.is_empty() {
            continue;
        }
        let new = edit(app, &old, launch).map_err(|e| format!("le fichier {} contient une erreur, il n'a pas été modifié ({e})", f.display()))?;
        if entry(app, &old).ok().flatten().as_ref() != launch {
            todo.push((f, new));
        }
    }
    for (f, new) in todo {
        replace(f, &new)?;
        tracing::info!("réglages de {} : LumiDMX {} ({})", app.id(), if launch.is_some() { "ajouté" } else { "retiré" }, f.display());
    }
    Ok(())
}

/// Ajoute (Some) ou retire (None) LumiDMX des réglages de l'application.
pub fn set(app: App, launch: Option<&Launch>) -> Result<(), String> {
    set_with(app, launch, &system_env)
}

fn status_with(launch: &Launch, env: Env) -> Value {
    let clients = active();
    let apps: Vec<Value> = App::ALL
        .into_iter()
        .map(|app| {
            let list = files(app, env);
            let read_all: Vec<Result<Option<Launch>, String>> = list.iter().map(|f| read(f).and_then(|t| entry(app, &t))).collect();
            let state = if list.is_empty() {
                "absent"
            } else if read_all.iter().any(Result::is_err) {
                "unreadable"
            } else if read_all.iter().all(|r| matches!(r, Ok(Some(l)) if l == launch)) {
                "ready"
            } else if read_all.iter().any(|r| matches!(r, Ok(Some(_)))) {
                "outdated" // autre emplacement de LumiDMX ou de ses données
            } else {
                "off"
            };
            json!({
                "id": app.id(),
                "state": state,
                "online": clients.iter().any(|c| App::from_client(c) == Some(app)),
                "files": list.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "apps": apps,
        "others": clients.iter().filter(|c| App::from_client(c).is_none()).collect::<Vec<_>>(),
        "command": launch.command,
        "args": launch.args,
    })
}

/// État pour l'interface : applications trouvées, réglage fait ou non, assistants en ligne.
pub fn status(launch: &Launch) -> Value {
    status_with(launch, &system_env)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch() -> Launch {
        Launch { command: r"C:\Program Files\LumiDMX\lumidmx.exe".into(), args: vec!["--mcp".into(), "--data".into(), r"D:\Été\data".into()] }
    }

    #[test]
    fn claude_config_keeps_the_rest() {
        let l = launch();
        for empty in ["", "  \n", "{}"] {
            assert_eq!(entry(App::Claude, &edit_json(empty, Some(&l)).unwrap()).unwrap(), Some(l.clone()));
        }
        let old = r#"{ "zeta": 1, "mcpServers": { "autre": { "command": "npx", "env": { "CLE": "secret" } } }, "alpha": { "b": [1, 2.5] } }"#;
        let new = edit_json(old, Some(&l)).unwrap();
        assert!(new.find("zeta").unwrap() < new.find("alpha").unwrap()); // ordre gardé
        assert!(new.contains(r#"{ "command": "npx", "env": { "CLE": "secret" } }"#)); // texte gardé
        let back = edit_json(&new, None).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&back).unwrap(), serde_json::from_str::<Value>(old).unwrap());
        for bad in ["{", "[]", r#"{"mcpServers": 3}"#] {
            assert!(edit_json(bad, Some(&l)).is_err(), "{bad}");
        }
    }

    #[test]
    fn chatgpt_config_keeps_the_rest() {
        let l = launch();
        let old = "# mes réglages\nmodel = \"x\"\n\n[mcp_servers.autre]\ncommand = \"npx\" # gardé\n\n[features]\na = true\n";
        let new = edit_toml(old, Some(&l)).unwrap();
        assert!(new.contains("# mes réglages") && new.contains("# gardé") && new.contains("[mcp_servers.lumidmx]") && new.contains("[features]"));
        assert_eq!(entry(App::ChatGpt, &new).unwrap(), Some(l.clone()));
        assert_eq!(edit_toml(&new, None).unwrap(), old);
        // Autres réglages de l'entrée conservés à la mise à jour ; fichier vide accepté.
        let mine = edit_toml("[mcp_servers.lumidmx]\ncommand = \"vieux\" # ici\nargs = [\n  \"a\",\n]\ntool_timeout_sec = 90\n\n[mcp_servers.lumidmx.tools.undo]\napproval_mode = \"approve\"\n", Some(&l)).unwrap();
        assert!(mine.contains("tool_timeout_sec = 90") && mine.contains("# ici") && mine.contains("tools.undo") && !mine.contains("vieux"));
        assert_eq!(edit_toml(&(mine + "\n[fin]\nb = 1\n"), None).unwrap(), "[fin]\nb = 1\n");
        let fresh = edit_toml("", Some(&l)).unwrap();
        assert!(fresh.starts_with("[mcp_servers.lumidmx]"), "{fresh}");
        assert!(edit_toml("a = [", Some(&l)).is_err());
        assert!(edit_toml("mcp_servers = 3", Some(&l)).is_err());
    }

    #[test]
    fn finds_writes_and_backs_up() {
        let root = std::env::temp_dir().join(format!("lumidmx-connect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let r = root.clone();
        let env = move |k: &str| match k {
            "LOCALAPPDATA" => Some(r.join("Local")),
            "APPDATA" => Some(r.join("Roaming")),
            "USERPROFILE" | "HOME" => Some(r.clone()),
            _ => None,
        };
        let l = launch();
        assert!(set_with(App::Claude, Some(&l), &env).unwrap_err().contains("introuvable"));
        assert_eq!(status_with(&l, &env)["apps"][0]["state"], "absent");
        let main = if cfg!(windows) {
            fs::create_dir_all(root.join("Roaming/Claude")).unwrap(); // reste vide d'une ancienne version : ignoré
            root.join("Local/Claude-Data/claude_abc")
        } else if cfg!(target_os = "macos") {
            root.join("Library/Application Support/Claude")
        } else {
            root.join(".config/Claude")
        };
        fs::create_dir_all(&main).unwrap();
        fs::create_dir_all(root.join(".codex")).unwrap();
        let f = main.join("claude_desktop_config.json");
        fs::write(&f, "\u{feff}{\"a\":1}").unwrap(); // marque d'ordre du Bloc-notes
        assert_eq!(files(App::Claude, &env), vec![f.clone()]);
        for app in App::ALL {
            set_with(app, Some(&l), &env).unwrap();
        }
        let s = status_with(&l, &env);
        assert_eq!((&s["apps"][0]["state"], &s["apps"][1]["state"]), (&json!("ready"), &json!("ready")));
        assert!(fs::read_to_string(main.join("claude_desktop_config.json.avant-lumidmx")).unwrap().contains("{\"a\":1}"));
        let moved = Launch { command: "ailleurs".into(), ..l.clone() };
        assert_eq!(status_with(&moved, &env)["apps"][0]["state"], "outdated");
        set_with(App::Claude, None, &env).unwrap();
        assert_eq!(status_with(&l, &env)["apps"][0]["state"], "off");
        // Fichier abîmé : signalé, et laissé intact.
        fs::write(&f, "{ oups").unwrap();
        assert!(set_with(App::Claude, Some(&l), &env).unwrap_err().contains("pas été modifié"));
        assert_eq!(fs::read_to_string(&f).unwrap(), "{ oups");
        assert_eq!(status_with(&l, &env)["apps"][0]["state"], "unreadable");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn clients() {
        assert_eq!(App::from_client("claude-ai"), Some(App::Claude));
        assert_eq!(App::from_client("codex-mcp-client"), Some(App::ChatGpt));
        assert_eq!(App::from_client("Cursor"), None);
        seen("Essai\r\nX: 1");
        assert!(active().contains(&"EssaiX 1".to_string()));
    }
}
