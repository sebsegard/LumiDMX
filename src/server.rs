//! Serveur HTTP : interface web embarquée, API bibliothèque, WebSocket temps réel.
//!
//! Deux canaux vers le navigateur :
//! - des routes HTTP classiques pour ce qui est volumineux ou ponctuel (bibliothèque de fixtures,
//!   import/export de projet, gobos, fichiers audio) ;
//! - une WebSocket (`/ws`) pour tout le pilotage temps réel : le client reçoit un instantané
//!   complet à la connexion, puis envoie des commandes JSON (`engine::Command`, appliquées par
//!   `Engine::apply`) et reçoit les événements diffusés par le moteur (`engine::Event`).
//! Le serveur ne garde aucun état propre : tout est dans le moteur, partagé entre tous les clients.

use crate::engine::{Command, Engine, Event};
use crate::fixture::EditDef;
use crate::package::Refused;
use axum::{
    body::Bytes,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use rust_embed::RustEmbed;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;

/// Interface Svelte compilée (`web/dist/`), incluse dans l'exécutable à la compilation :
/// un seul fichier à distribuer, pas de serveur web séparé.
#[derive(RustEmbed)]
#[folder = "web/dist/"]
struct Assets;

/// Adresses pour joindre la console depuis le téléphone (QR code) et autorité HTTPS à installer.
/// Calculé une fois au démarrage et servi par `/api/info`.
#[derive(Clone)]
pub struct NetInfo {
    json: serde_json::Value,
    ca_der: Option<Arc<Vec<u8>>>,
    /// Commande qui relie un assistant IA à ce moteur (connect.rs).
    launch: Option<crate::connect::Launch>,
}

impl NetInfo {
    pub fn new(ips: &[std::net::IpAddr], port: u16, https_port: Option<u16>, ca_der: Option<Vec<u8>>, launch: Option<crate::connect::Launch>) -> Self {
        let json = serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "ips": ips.iter().map(|i| i.to_string()).collect::<Vec<_>>(),
            "port": port,
            "httpsPort": https_port,
            "ca": ca_der.is_some(),
        });
        Self { json, ca_der: ca_der.map(Arc::new), launch }
    }
}

/// Table des routes. Le même routeur sert en HTTP et en HTTPS ; toute route inconnue renvoie
/// vers l'interface embarquée (`static_handler`).
pub fn router(engine: Arc<Engine>, net: NetInfo) -> Router {
    let info = net.clone();
    let ca = net.ca_der.clone();
    let (launch, launch2) = (net.launch.clone(), net.launch);
    let router = Router::new()
        .route("/api/info", get(move || async move { Json(info.json.clone()) }))
        // Autorité locale à installer sur le téléphone pour que l'HTTPS soit reconnu (voir tls.rs).
        .route(
            "/lumidmx-ca.crt",
            get(move || async move {
                match ca {
                    Some(der) => ([(header::CONTENT_TYPE, "application/x-x509-ca-cert")], der.as_ref().clone()).into_response(),
                    None => (StatusCode::NOT_FOUND, "HTTPS désactivé").into_response(),
                }
            }),
        )
        .route("/ws", get(ws_handler))
        .route("/api/library", get(library))
        .route("/api/library/import", post(import))
        .route("/api/library/def", get(library_def))
        .route("/api/library/save", post(library_save))
        // Formes 3D de l'utilisateur (types d'éléments du plateau, voir shapes.rs).
        .route(
            "/api/shapes",
            post(shape_import).delete(shape_remove).layer(axum::extract::DefaultBodyLimit::max(crate::shapes::MAX_BYTES + 1024)),
        )
        .route("/shapes/{kind}", get(shape_file))
        .route("/api/gobos", get(gobo_list))
        .route("/api/gobos/upload", post(gobo_upload))
        .route("/gobos/{*path}", get(gobo_file))
        // Paquet complet (`?only=project` : le projet seul, en JSON) ; `contents` : ce qu'il contiendra.
        .route("/api/project/export", get(project_export))
        .route("/api/project/contents", get(project_contents))
        .route("/api/project/import", post(project_import).layer(axum::extract::DefaultBodyLimit::max(crate::package::MAX_BYTES)))
        // Musiques des timelines (jusqu'à 200 Mo).
        .route("/api/audio/upload", post(audio_upload).layer(axum::extract::DefaultBodyLimit::max(200 * 1024 * 1024)))
        .route("/audio/{name}", get(audio_file))
        .fallback(static_handler);
    // Pas d'assistant IA sur Android : ni réglages à modifier, ni serveur MCP ouvert aux autres applications.
    #[cfg(target_os = "android")]
    let router = {
        let _ = (launch, launch2);
        router
    };
    #[cfg(not(target_os = "android"))]
    let router = router
        // Branchement des assistants IA : modifie des réglages de ce PC, donc réservé à ce PC.
        .route(
            "/api/assistants",
            get(move |peer, headers| assistants(launch, None, peer, headers))
                .post(move |Query(q): Query<HashMap<String, String>>, peer, headers| assistants(launch2, Some(q), peer, headers)),
        )
        // Serveur MCP pour les assistants IA (connexions locales uniquement, voir mcp.rs).
        .route("/mcp", post(crate::mcp::http).get(|| async { StatusCode::METHOD_NOT_ALLOWED }));
    router.with_state(engine)
}

/// Fichiers de l'interface. Un chemin inconnu renvoie `index.html` (application d'une seule page).
async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let (path, file) = match Assets::get(path) {
        Some(f) => (path, f),
        None => match Assets::get("index.html") {
            Some(f) => ("index.html", f),
            None => return (StatusCode::NOT_FOUND, "interface web non compilée").into_response(),
        },
    };
    let mime = if path.ends_with(".webmanifest") {
        "application/manifest+json".to_string()
    } else {
        mime_guess::from_path(path).first_or_octet_stream().essence_str().to_string()
    };
    // assets/ : noms contenant un hachage du contenu (Vite), donc cache permanent sans risque.
    // Fichiers à noms fixes : toujours revalidés (sinon le téléphone garde une ancienne interface).
    let cache = if path.starts_with("assets/") { "max-age=31536000, immutable" } else { "no-cache" };
    ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache.to_string())], file.data).into_response()
}

/// Liste de la bibliothèque de fixtures. Les accès disque et l'analyse des fichiers passent par
/// `spawn_blocking` pour ne pas bloquer les tâches réseau (WebSocket) du runtime.
async fn library(State(engine): State<Arc<Engine>>) -> Response {
    let e = engine.clone();
    match tokio::task::spawn_blocking(move || e.library_entries()).await {
        Ok(entries) => Json(entries).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Import d'un fichier de fixture (.qxf ou .json OFL) envoyé tel quel dans le corps ;
/// `?name=` donne le nom du fichier, qui détermine le format.
async fn import(
    State(engine): State<Arc<Engine>>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let name = q.get("name").cloned().unwrap_or_default();
    match tokio::task::spawn_blocking(move || engine.import_fixture(&name, &body)).await {
        Ok(Ok(key)) => Json(serde_json::json!({ "key": key })).into_response(),
        Ok(Err(msg)) => (StatusCode::BAD_REQUEST, msg).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Définition complète d'une fixture, au format de l'éditeur (`EditDef`).
async fn library_def(State(engine): State<Arc<Engine>>, Query(q): Query<HashMap<String, String>>) -> Response {
    let key = q.get("key").cloned().unwrap_or_default();
    match engine.fixture_def(&key) {
        Some(d) => Json(d).into_response(),
        None => (StatusCode::NOT_FOUND, "fixture introuvable").into_response(),
    }
}

/// Enregistrement depuis l'éditeur de fixtures (écrit un .qxf dans le dossier utilisateur).
async fn library_save(State(engine): State<Arc<Engine>>, Json(def): Json<EditDef>) -> Response {
    match tokio::task::spawn_blocking(move || engine.save_fixture(def)).await {
        Ok(Ok(key)) => Json(serde_json::json!({ "key": key })).into_response(),
        Ok(Err(msg)) => (StatusCode::BAD_REQUEST, msg).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Import d'une forme 3D. Corps : modèle .glb (nom, groupe et dimensions dans l'adresse) ou recette
/// JSON complète (`shapes::Shape`). `replace=1` : remplace une forme du même nom (sinon 409).
async fn shape_import(State(engine): State<Arc<Engine>>, Query(q): Query<HashMap<String, String>>, body: Bytes) -> Response {
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    let replace = get("replace") == "1";
    let glb = body.starts_with(b"glTF");
    let shape = if glb {
        let n = |k: &str| get(k).parse::<f32>().unwrap_or(0.0);
        Ok(crate::shapes::Shape {
            kind: String::new(),
            label: get("label"),
            group: get("group"),
            size: [n("w"), n("h"), n("d")],
            color: None,
            parts: vec![],
            model: true,
            rev: 0,
        })
    } else {
        serde_json::from_slice::<crate::shapes::Shape>(&body).map_err(|e| format!("ni un modèle .glb, ni une forme LumiDMX (.json) : {e}"))
    };
    let shape = match shape {
        Ok(s) => s,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    let kind = crate::shapes::kind_of(&shape.label);
    if !replace && engine.shapes().iter().any(|s| s.kind == kind) {
        return (StatusCode::CONFLICT, format!("la forme « {} » existe déjà", shape.label.trim())).into_response();
    }
    match tokio::task::spawn_blocking(move || engine.save_shape(shape, glb.then_some(&body[..]), replace)).await {
        Ok(Ok(s)) => Json(s).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn shape_remove(State(engine): State<Arc<Engine>>, Query(q): Query<HashMap<String, String>>) -> Response {
    let kind = q.get("kind").cloned().unwrap_or_default();
    match tokio::task::spawn_blocking(move || engine.remove_shape(&kind)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Modèle .glb d'une forme connue du moteur (le chemin ne vient jamais de la requête).
async fn shape_file(State(engine): State<Arc<Engine>>, axum::extract::Path(kind): axum::extract::Path<String>) -> Response {
    let Some(path) = engine.shape_model(&kind) else { return StatusCode::NOT_FOUND.into_response() };
    match tokio::task::spawn_blocking(move || std::fs::read(path)).await {
        Ok(Ok(d)) => ([(header::CONTENT_TYPE, "model/gltf-binary"), (header::CACHE_CONTROL, "max-age=3600")], d).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// État des assistants IA ; avec `change` (`id`, `on`), ajoute ou retire d'abord LumiDMX de leurs réglages.
async fn assistants(
    launch: Option<crate::connect::Launch>,
    change: Option<HashMap<String, String>>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: axum::http::HeaderMap,
) -> Response {
    if !crate::mcp::is_local(&peer, &headers) {
        return (StatusCode::FORBIDDEN, "À faire sur le PC où tourne LumiDMX, à l'adresse http://localhost.").into_response();
    }
    let Some(launch) = launch else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "emplacement de LumiDMX introuvable").into_response();
    };
    let work = move || {
        if let Some(q) = change {
            let get = |k: &str| q.get(k).map(String::as_str).unwrap_or("");
            let app = crate::connect::App::from_id(get("id")).ok_or("assistant inconnu")?;
            crate::connect::set(app, (get("on") == "1").then_some(&launch))?;
        }
        Ok::<_, String>(crate::connect::status(&launch))
    };
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Gobos fournis avec LumiDMX (dossier `gobos/` du projet, embarqué).
#[derive(RustEmbed)]
#[folder = "gobos/"]
struct BuiltinGobos;

const GOBO_EXT: &[&str] = &["svg", "png", "jpg", "jpeg", "webp", "gif"];

fn gobo_ext_ok(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| GOBO_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

/// Gobos disponibles : `builtin/…` (embarqués) puis `user/…` (ajoutés par l'utilisateur).
async fn gobo_list(State(engine): State<Arc<Engine>>) -> Response {
    let mut list: Vec<String> = BuiltinGobos::iter().map(|n| format!("builtin/{n}")).collect();
    if let Ok(rd) = std::fs::read_dir(engine.gobo_dir()) {
        let mut user: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| gobo_ext_ok(n))
            .map(|n| format!("user/{n}"))
            .collect();
        user.sort();
        list.extend(user);
    }
    Json(list).into_response()
}

/// Nom de fichier de gobo sûr (pas de dossier ni de remontée), avec une extension connue.
pub fn gobo_name(raw: &str) -> Option<String> {
    let base = std::path::Path::new(raw).file_name()?.to_string_lossy().into_owned();
    let safe: String = base.chars().map(|c| if c.is_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    (!safe.starts_with('.') && gobo_ext_ok(&safe)).then_some(safe)
}

/// Ajout d'une image de gobo. Le nom est réduit à un nom de fichier simple et sûr
/// (pas de chemin, caractères limités) avant écriture dans le dossier des gobos.
async fn gobo_upload(State(engine): State<Arc<Engine>>, Query(q): Query<HashMap<String, String>>, body: Bytes) -> Response {
    let Some(safe) = gobo_name(q.get("name").map(String::as_str).unwrap_or("")) else {
        return (StatusCode::BAD_REQUEST, "image attendue : svg, png, jpg, webp ou gif").into_response();
    };
    if body.len() > 2 * 1024 * 1024 {
        return (StatusCode::BAD_REQUEST, "image trop lourde (2 Mo maximum)").into_response();
    }
    let dir = engine.gobo_dir();
    let res = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join(&safe), &body));
    match res {
        Ok(()) => Json(serde_json::json!({ "path": format!("user/{safe}") })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// Sert une image de gobo (utilisée par l'interface et le visualiseur 3D).
async fn gobo_file(State(engine): State<Arc<Engine>>, axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    let mime = mime_guess::from_path(&path).first_or_octet_stream().essence_str().to_string();
    let data: Option<Vec<u8>> = if let Some(n) = path.strip_prefix("builtin/") {
        BuiltinGobos::get(n).map(|f| f.data.into_owned())
    } else if let Some(n) = path.strip_prefix("user/") {
        // Pas de sous-dossier ni de remontée : nom de fichier simple uniquement.
        if n.contains(['/', '\\']) || n.starts_with('.') || !gobo_ext_ok(n) {
            None
        } else {
            std::fs::read(engine.gobo_dir().join(n)).ok()
        }
    } else {
        None
    };
    match data {
        Some(d) => ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "max-age=3600".to_string())], d).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn project_contents(State(engine): State<Arc<Engine>>) -> Response {
    match tokio::task::spawn_blocking(move || engine.package_contents()).await {
        Ok(c) => Json(c).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Téléchargement du projet courant : paquet .lumidmx (voir package.rs), ou .lumidmx.json.
async fn project_export(State(engine): State<Arc<Engine>>, Query(q): Query<HashMap<String, String>>) -> Response {
    let alone = q.get("only").is_some_and(|v| v == "project");
    let work = move || {
        if alone {
            let (name, json) = engine.export_project();
            return Ok((name, json.into_bytes()));
        }
        engine.export_package()
    };
    let (filename, body) = match tokio::task::spawn_blocking(work).await {
        Ok(Ok(r)) => r,
        Ok(Err(msg)) => return (StatusCode::BAD_REQUEST, msg).into_response(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    // Paquet : type neutre, pour qu'aucun navigateur ne le décompresse ou n'ajoute « .zip ».
    let (mime, plain) = if alone { ("application/json; charset=utf-8", "projet.lumidmx.json") } else { ("application/octet-stream", "projet.lumidmx") };
    // Nom de fichier encodé (RFC 5987) pour les accents.
    let encoded: String = filename
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b".-_".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    (
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")),
        ],
        body,
    )
        .into_response()
}

/// Import d'un projet exporté ; renvoie `package::Imported`. Des fixtures, gobos ou formes différents
/// sur ce PC : 409 avec leur liste, et l'interface renvoie le fichier avec `?replace=1` ou `0`.
async fn project_import(
    State(engine): State<Arc<Engine>>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let name = q.get("name").cloned().unwrap_or_default();
    let replace = q.get("replace").map(|v| v == "1");
    match tokio::task::spawn_blocking(move || engine.import_project(&name, &body, replace)).await {
        Ok(Ok(r)) => Json(r).into_response(),
        Ok(Err(Refused::Conflicts(list))) => (StatusCode::CONFLICT, Json(list)).into_response(),
        Ok(Err(Refused::Error(msg))) => (StatusCode::BAD_REQUEST, msg).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

const AUDIO_EXT: &[&str] = &["mp3", "wav", "flac"];

/// Nom de fichier audio sûr (pas de dossier ni de remontée), avec une extension connue.
pub fn audio_name(raw: &str) -> Option<String> {
    let base = std::path::Path::new(raw).file_name()?.to_string_lossy().into_owned();
    let safe: String = base.chars().map(|c| if c.is_alphanumeric() || "._- ()'&+,".contains(c) { c } else { '_' }).collect();
    let ext = std::path::Path::new(&safe).extension()?.to_str()?.to_ascii_lowercase();
    (!safe.starts_with('.') && AUDIO_EXT.contains(&ext.as_str())).then_some(safe)
}

/// Ajout d'une musique de timeline dans le dossier audio.
async fn audio_upload(State(engine): State<Arc<Engine>>, Query(q): Query<HashMap<String, String>>, body: Bytes) -> Response {
    let Some(name) = audio_name(q.get("name").map(String::as_str).unwrap_or("")) else {
        return (StatusCode::BAD_REQUEST, "fichier audio attendu : mp3 (ou wav, flac)").into_response();
    };
    let dir = engine.audio_dir();
    let res = tokio::task::spawn_blocking(move || std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join(&name), &body)).map(|_| name)).await;
    match res {
        Ok(Ok(name)) => Json(serde_json::json!({ "name": name })).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Sert une musique au navigateur (éditeur de timeline). Le nom demandé doit déjà être un nom
/// « sûr » (identique à sa version assainie) : sinon, refus, ce qui interdit toute remontée de dossier.
async fn audio_file(State(engine): State<Arc<Engine>>, axum::extract::Path(raw): axum::extract::Path<String>) -> Response {
    let Some(name) = audio_name(&raw).filter(|n| *n == raw) else { return StatusCode::NOT_FOUND.into_response() };
    let mime = mime_guess::from_path(&name).first_or_octet_stream().essence_str().to_string();
    let path = engine.audio_dir().join(&name);
    match tokio::task::spawn_blocking(move || std::fs::read(path)).await {
        Ok(Ok(d)) => ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "max-age=3600".to_string())], d).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Passage de la connexion HTTP en WebSocket ; chaque client a sa propre tâche `client`.
async fn ws_handler(ws: WebSocketUpgrade, State(engine): State<Arc<Engine>>) -> Response {
    ws.on_upgrade(move |socket| client(socket, engine))
}

/// Désabonne le client des trames à la déconnexion, quelle qu'en soit la cause.
/// Le moteur compte les abonnés et ne produit les événements `Frame` (lourds, une par trame DMX)
/// que s'il y en a au moins un ; le `Drop` garantit que le compteur redescend.
struct FramesGuard(Arc<Engine>, std::cell::Cell<bool>);

impl Drop for FramesGuard {
    fn drop(&mut self) {
        if self.1.get() {
            self.0.frames_subscribe(false);
        }
    }
}

/// Événement → message texte JSON (format `{"t": "...", ...}` défini par serde dans engine.rs).
fn encode(ev: &Event) -> Message {
    Message::Text(serde_json::to_string(ev).unwrap_or_default().into())
}

/// Boucle d'un client WebSocket : attend en même temps (`select!`) ses messages entrants et les
/// événements du canal de diffusion du moteur (`tokio::sync::broadcast`, un récepteur par client).
async fn client(socket: WebSocket, engine: Arc<Engine>) {
    let (mut sink, mut stream) = socket.split();
    // Un événement émis entre l'abonnement et l'instantané sera reçu en double au pire, ce qui est
    // sans conséquence (les événements décrivent un état, ex. niveaux ou liste des playbacks).
    let mut rx = engine.subscribe(); // avant l'instantané, pour ne rien rater
    for ev in engine.snapshot() {
        if sink.send(encode(&ev)).await.is_err() {
            return;
        }
    }
    // Abonnement aux trames temps réel (visualiseur 3D) : {"t":"frames","on":true}.
    let mut frames = false;
    let guard = FramesGuard(engine.clone(), std::cell::Cell::new(false));
    loop {
        tokio::select! {
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(t))) if t.as_str().starts_with(r#"{"t":"frames""#) => {
                    let on = serde_json::from_str::<serde_json::Value>(t.as_str()).ok().and_then(|v| v["on"].as_bool()).unwrap_or(false);
                    if on != frames {
                        frames = on;
                        guard.1.set(on);
                        engine.frames_subscribe(on);
                    }
                }
                // Toute autre commande : le moteur l'applique ; ses effets reviennent à tous les clients
                // sous forme d'événements. Seule une erreur est renvoyée directement à l'émetteur.
                Some(Ok(Message::Text(t))) => match serde_json::from_str::<Command>(t.as_str()) {
                    Ok(cmd) => {
                        if let Err(msg) = engine.apply(cmd) {
                            if sink.send(encode(&Event::Error { msg })).await.is_err() { break }
                        }
                    }
                    Err(e) => tracing::debug!("commande invalide {t}: {e}"),
                },
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
            ev = rx.recv() => match ev {
                // Trames réservées aux clients abonnés (visualiseur 3D ouvert).
                Ok(Event::Frame { .. }) if !frames => {}
                Ok(ev) => if sink.send(encode(&ev)).await.is_err() { break },
                // Client trop lent (réseau Wi-Fi faible…) : le canal a écrasé des événements qu'il
                // n'a pas lus. Plutôt que de rester incohérent, on lui renvoie l'état complet.
                Err(RecvError::Lagged(_)) => {
                    for ev in engine.snapshot() {
                        if sink.send(encode(&ev)).await.is_err() { return; }
                    }
                }
                Err(RecvError::Closed) => break,
            },
        }
    }
}
