//! LumiDMX : console lumière DMX. Point d'entrée du programme.
//!
//! Principe : un unique moteur partagé (`engine::Engine`, derrière un `Arc`) détient tout l'état
//! de la console (projet, playbacks, effets, timelines…). Autour de lui :
//! - le thread `dmx-output` calcule les trames à cadence fixe et les envoie (USB et/ou Art-Net) ;
//! - le thread `midi` connecte les contrôleurs et renvoie leur retour d'état ;
//! - les serveurs HTTP (et HTTPS) servent l'interface web et la WebSocket temps réel.
//! L'interface (navigateur, téléphone) ne calcule rien : elle envoie des commandes au moteur
//! et affiche les événements qu'il diffuse.

mod audio;
mod dmx;
mod engine;
mod fixture;
mod fx;
mod midi;
mod midimap;
mod playback;
mod project;
mod server;
mod show;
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
    /// Dossier des données : show.json et fixtures/ (fixtures QLC+ et OFL ajoutées)
    #[arg(long, default_value = "data")]
    data: std::path::PathBuf,
}

/// Démarrage : options, moteur, threads temps réel (DMX, MIDI), puis serveurs web.
/// Le runtime tokio ne sert qu'au réseau (HTTP, WebSocket) ; la sortie DMX et le MIDI tournent
/// sur des threads système dédiés pour ne jamais dépendre de la charge du serveur.
#[tokio::main]
async fn main() {
    // Journal : niveau réglable par la variable RUST_LOG (par défaut « lumidmx=info »).
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "lumidmx=info".into()),
        )
        .init();

    let args = Args::parse();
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

    // Le moteur charge la bibliothèque de fixtures et le dernier projet depuis le dossier data/.
    let engine = engine::Engine::new(args.data.clone());
    // Thread de sortie : c'est lui qui « fait tourner » la console (rendu à chaque trame,
    // avance des timelines, publication des niveaux), même sans interface DMX branchée.
    dmx::spawn_output(engine.clone(), spec, args.rate);
    midi::spawn(engine.clone());

    // HTTP sur toutes les interfaces : la console est joignable depuis un téléphone du même réseau.
    let addr = SocketAddr::from(([0, 0, 0, 0], args.port));
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap_or_else(|e| {
        eprintln!("impossible d'écouter sur {addr} : {e}");
        std::process::exit(1);
    });
    let ips = tls::local_ips();
    // HTTPS : même interface, certificat signé par l'autorité locale. Nécessaire uniquement pour
    // installer la télécommande comme application (PWA) sur Android, qui exige un contexte sécurisé.
    // En cas d'échec, la console reste utilisable en HTTP.
    let mut https_port = None;
    let mut ca_der = None;
    if !args.no_https {
        #[allow(deprecated)] // fournisseur « ring » : pas de dépendance à CMake/NASM pour compiler
        let _ = rustls::crypto::ring::default_provider().install_default();
        match tls::prepare(&args.data.join("tls"), &ips) {
            Ok(files) => match axum_server::tls_rustls::RustlsConfig::from_pem(files.cert_pem.into_bytes(), files.key_pem.into_bytes()).await {
                Ok(cfg) => {
                    https_port = Some(args.https_port);
                    ca_der = Some(files.ca_der);
                    let https_addr = SocketAddr::from(([0, 0, 0, 0], args.https_port));
                    let net = server::NetInfo::new(&ips, args.port, https_port, ca_der.clone());
                    let app = server::router(engine.clone(), net);
                    // Serveur HTTPS en tâche de fond ; le serveur HTTP ci-dessous tient le programme en vie.
                    tokio::spawn(async move {
                        if let Err(e) = axum_server::bind_rustls(https_addr, cfg).serve(app.into_make_service()).await {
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
    // Serveur HTTP principal, jusqu'à Ctrl+C (les threads DMX et MIDI s'arrêtent avec le processus).
    let net = server::NetInfo::new(&ips, args.port, https_port, ca_der);
    axum::serve(listener, server::router(engine, net))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .unwrap();
}
