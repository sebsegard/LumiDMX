//! LumiDMX : console lumière DMX. Point d'entrée du programme.
//!
//! Principe : un unique moteur partagé (`engine::Engine`, derrière un `Arc`) détient tout l'état
//! de la console (projet, playbacks, effets, timelines…). Autour de lui :
//! - le thread `dmx-output` calcule les trames à cadence fixe et les envoie (USB et/ou Art-Net) ;
//! - le thread `midi` connecte les contrôleurs et renvoie leur retour d'état ;
//! - les serveurs HTTP (et HTTPS) servent l'interface web et la WebSocket temps réel.
//! L'interface (navigateur, téléphone) ne calcule rien : elle envoie des commandes au moteur
//! et affiche les événements qu'il diffuse.

// La liste des outils MCP (`mcp::tools`, un seul `json!`) dépasse la profondeur par défaut.
#![recursion_limit = "512"]

mod ai;
mod audio;
mod connect;
mod dmx;
mod engine;
mod fixture;
mod fx;
mod mcp;
mod midi;
mod midimap;
mod package;
mod playback;
mod project;
mod server;
mod shapes;
mod show;
mod sound;
mod stage;
mod timeline;
mod tls;

use clap::Parser;
use std::net::SocketAddr;

/// Options de la ligne de commande (clap).
#[derive(Parser)]
#[command(name = "lumidmx", version, about = "Console lumière DMX")]
struct Args {
    /// Port HTTP de l'interface web
    #[arg(long, default_value_t = 8080)]
    port: u16,
    /// Port HTTPS (télécommande installable sur Android)
    #[arg(long, default_value_t = 8443)]
    https_port: u16,
    /// Pas de serveur HTTPS
    #[arg(long)]
    no_https: bool,
    /// Sortie DMX : auto, none, ftd2xx[:n], serial:/dev/ttyUSB0, COM3
    #[arg(long, default_value = "auto")]
    output: String,
    /// Fréquence de rafraîchissement DMX en Hz (1 à 40)
    #[arg(long, default_value_t = 30.0)]
    rate: f32,
    /// Liste les interfaces DMX détectées et quitte
    #[arg(long)]
    list: bool,
    /// Dossier des données (projets, fixtures ajoutées, musiques, réglages). Par défaut : `data/`
    /// du dossier courant ou de l'exécutable s'il existe (mode portable), sinon le dossier
    /// utilisateur du système (voir `default_data_dir`).
    #[arg(long)]
    data: Option<std::path::PathBuf>,
    /// Ouvre l'interface dans le navigateur au démarrage (raccourcis des installateurs). Si LumiDMX
    /// tourne déjà, ouvre simplement son interface.
    #[arg(long)]
    open: bool,
    /// Serveur MCP sur stdio pour les assistants IA (Claude Desktop…) : relaie vers le moteur qui
    /// tourne sur `--port`, et le démarre au besoin. Voir docs/MCP.md.
    #[arg(long)]
    mcp: bool,
}

/// Dossier des données par défaut.
/// - Mode portable : un dossier `data/` existe déjà dans le dossier courant ou à côté de
///   l'exécutable (archive décompressée, dossier de développement) : on le garde.
/// - Sinon (version installée : le dossier du programme n'est pas modifiable) :
///   Windows `%LOCALAPPDATA%\LumiDMX`, macOS `~/Library/Application Support/LumiDMX`,
///   Linux `$XDG_DATA_HOME/lumidmx` (par défaut `~/.local/share/lumidmx`).
fn default_data_dir() -> std::path::PathBuf {
    use std::path::PathBuf;
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("data"))) {
        if dir.is_dir() {
            return dir;
        }
    }
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let user = if cfg!(windows) {
        env("LOCALAPPDATA").or_else(|| env("APPDATA")).map(|d| d.join("LumiDMX"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support/LumiDMX"))
    } else {
        env("XDG_DATA_HOME").map(|d| d.join("lumidmx")).or_else(|| env("HOME").map(|h| h.join(".local/share/lumidmx")))
    };
    user.unwrap_or(local)
}

/// Message d'accueil de la console : nom et numéro de version, encadrés.
fn banner() -> String {
    let lines = [format!("LumiDMX {}", env!("CARGO_PKG_VERSION")), "Console lumière DMX".to_string()];
    let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) + 6;
    let bar = "─".repeat(width);
    let body: String = lines.iter().map(|l| format!("  │{l:^width$}│\n")).collect();
    format!("\n  ╭{bar}╮\n{body}  ╰{bar}╯\n")
}

/// Ouvre une adresse dans le navigateur par défaut du système (sans attendre).
fn open_browser(url: &str) {
    let res = if cfg!(windows) {
        std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = res {
        tracing::warn!("navigateur non ouvert ({e}) : ouvrir {url} à la main");
    }
}

/// Démarrage : options, moteur, threads temps réel (DMX, MIDI), puis serveurs web.
/// Le runtime tokio ne sert qu'au réseau (HTTP, WebSocket) ; la sortie DMX et le MIDI tournent
/// sur des threads système dédiés pour ne jamais dépendre de la charge du serveur.
#[tokio::main]
async fn main() {
    let args = Args::parse();
    // Journal : niveau réglable par la variable RUST_LOG (par défaut « lumidmx=info »). En mode
    // MCP stdio, la sortie standard est réservée au protocole : le journal va sur stderr.
    let filter = || tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "lumidmx=info".into());
    if args.mcp {
        tracing_subscriber::fmt().with_env_filter(filter()).with_writer(std::io::stderr).init();
        mcp::stdio_bridge(args.port, args.data.clone());
        return;
    }
    tracing_subscriber::fmt().with_env_filter(filter()).init();

    if args.list {
        dmx::print_devices();
        return;
    }
    let spec = match dmx::OutputSpec::parse(&args.output) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };

    println!("{}", banner());

    // Le port HTTP est pris avant de démarrer le moteur : si LumiDMX tourne déjà (double-clic sur le
    // raccourci), on ouvre simplement son interface au lieu de lancer une seconde console.
    let addr = SocketAddr::from(([0, 0, 0, 0], args.port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) if args.open && e.kind() == std::io::ErrorKind::AddrInUse => {
            println!("LumiDMX tourne déjà : ouverture de son interface.");
            open_browser(&format!("http://localhost:{}", args.port));
            return;
        }
        Err(e) => {
            eprintln!("impossible d'écouter sur {addr} : {e}");
            std::process::exit(1);
        }
    };

    let data = args.data.clone().unwrap_or_else(default_data_dir);
    println!("Données : {}", data.display());
    // Le moteur charge la bibliothèque de fixtures et le dernier projet depuis le dossier data/.
    let engine = engine::Engine::new(data.clone());
    // Commande à donner aux assistants IA (« Connecter une IA »).
    let launch = connect::Launch::current(args.port, &data).ok();
    // Thread de sortie : c'est lui qui « fait tourner » la console (rendu à chaque trame,
    // avance des timelines, publication des niveaux), même sans interface DMX branchée.
    dmx::spawn_output(engine.clone(), spec, args.rate);
    midi::spawn(engine.clone());

    // HTTP sur toutes les interfaces (port pris plus haut) : la console est joignable depuis un
    // téléphone du même réseau.
    let ips = tls::local_ips();
    // HTTPS : même interface, certificat signé par l'autorité locale. Nécessaire uniquement pour
    // installer la télécommande comme application (PWA) sur Android, qui exige un contexte sécurisé.
    // En cas d'échec, la console reste utilisable en HTTP.
    let mut https_port = None;
    let mut ca_der = None;
    if !args.no_https {
        #[allow(deprecated)] // fournisseur « ring » : pas de dépendance à CMake/NASM pour compiler
        let _ = rustls::crypto::ring::default_provider().install_default();
        match tls::prepare(&data.join("tls"), &ips) {
            Ok(files) => match axum_server::tls_rustls::RustlsConfig::from_pem(files.cert_pem.into_bytes(), files.key_pem.into_bytes()).await {
                Ok(cfg) => {
                    https_port = Some(args.https_port);
                    ca_der = Some(files.ca_der);
                    let https_addr = SocketAddr::from(([0, 0, 0, 0], args.https_port));
                    let net = server::NetInfo::new(&ips, args.port, https_port, ca_der.clone(), launch.clone());
                    let app = server::router(engine.clone(), net);
                    // Serveur HTTPS en tâche de fond ; le serveur HTTP ci-dessous tient le programme en vie.
                    tokio::spawn(async move {
                        if let Err(e) = axum_server::bind_rustls(https_addr, cfg).serve(app.into_make_service_with_connect_info::<SocketAddr>()).await {
                            tracing::error!("HTTPS indisponible sur {https_addr} : {e}");
                        }
                    });
                }
                Err(e) => tracing::warn!("HTTPS désactivé : {e}"),
            },
            Err(e) => tracing::warn!("HTTPS désactivé (certificat) : {e}"),
        }
    }
    println!("Interface : http://localhost:{}", args.port);
    for ip in &ips {
        println!("Depuis le téléphone (même Wi-Fi) : http://{ip}:{}", args.port);
        if let Some(p) = https_port {
            println!("  télécommande installable : https://{ip}:{p}/?remote");
        }
    }
    if args.open {
        open_browser(&format!("http://localhost:{}", args.port));
    }
    println!("Fermer cette fenêtre (ou Ctrl+C) arrête LumiDMX.");
    // Serveur HTTP principal, jusqu'à Ctrl+C (les threads DMX et MIDI s'arrêtent avec le processus).
    let net = server::NetInfo::new(&ips, args.port, https_port, ca_der, launch);
    // Adresse du client fournie aux routes (le serveur MCP n'accepte que les connexions locales).
    axum::serve(listener, server::router(engine, net).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .unwrap();
}
