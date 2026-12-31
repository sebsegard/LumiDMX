//! Sorties DMX et boucle d'envoi temps réel (thread dédié, indépendant de l'interface).
//!
//! Le DMX512 n'a pas de notion d'événement : un récepteur garde les dernières valeurs reçues et
//! attend un flux continu de trames complètes (512 canaux). Le thread `dmx-output` est donc
//! l'horloge de la console : à chaque période (30 Hz par défaut) il demande au moteur de
//! calculer la trame (`Engine::render`, tous les univers du projet), l'envoie en Art-Net
//! (tous les univers) et sur l'interface USB (un seul univers, choisi dans les réglages), puis
//! publie les niveaux (`Engine::publish_levels`, qui fait aussi avancer les timelines et
//! alimente l'interface, le visualiseur 3D et le retour MIDI).
//!
//! Sans interface USB, la boucle continue en simulation et retente l'ouverture toutes les 2 s :
//! la console, l'Art-Net et la 3D fonctionnent sans matériel, et un débranchement en plein
//! spectacle se rattrape tout seul.

pub mod artnet;
pub mod ftd2xx;
#[cfg(not(target_os = "android"))]
pub mod serial;
/// Android : pas de port série (ni d'interface USB).
#[cfg(target_os = "android")]
mod serial {
    pub struct SerialDmx;
    impl SerialDmx {
        pub fn open(_: &str) -> Result<super::NullPort, String> {
            Err("pas de port série sur Android".into())
        }
    }
    pub fn candidates() -> Vec<String> {
        Vec::new()
    }
}

use crate::engine::{Engine, OutputStatus, CHANNELS, UNIVERSE};
use artnet::{ArtNetSender, ArtNetStatus};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Interface DMX physique (un univers). Une erreur d'envoi est traitée comme un débranchement :
/// le port est fermé et la boucle repasse en reconnexion.
pub trait DmxPort: Send {
    fn name(&self) -> String;
    /// Envoie une trame complète : break, MAB, start code, 512 canaux.
    fn send_frame(&mut self, data: &[u8; UNIVERSE]) -> Result<(), String>;
}

/// Sortie fictive, pour travailler sans interface branchée.
struct NullPort;
impl DmxPort for NullPort {
    fn name(&self) -> String {
        "aucune (simulation)".into()
    }
    fn send_frame(&mut self, _: &[u8; UNIVERSE]) -> Result<(), String> {
        Ok(())
    }
}

/// Choix de la sortie USB (option `--output`).
#[derive(Clone, Debug)]
pub enum OutputSpec {
    /// Première interface FTDI trouvée via D2XX, sinon premier port série candidat.
    Auto,
    /// Interface FTDI n° n (ordre du pilote D2XX).
    Ftd2xx(u32),
    /// Port série nommé (/dev/ttyUSB0, COM3…).
    Serial(String),
    /// Pas d'interface USB : simulation (l'Art-Net reste possible).
    None,
}

impl OutputSpec {
    /// `auto`, `none`, `ftd2xx`, `ftd2xx:1`, `serial:/dev/ttyUSB0`, `/dev/ttyUSB0`, `COM3`
    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        Ok(match s.to_ascii_lowercase().as_str() {
            "auto" => Self::Auto,
            "none" | "aucune" => Self::None,
            "ftd2xx" | "d2xx" => Self::Ftd2xx(0),
            l if l.starts_with("ftd2xx:") || l.starts_with("d2xx:") => {
                let n = l.split(':').nth(1).unwrap_or("0");
                Self::Ftd2xx(n.parse().map_err(|_| format!("index FTDI invalide : {n}"))?)
            }
            l if l.starts_with("serial:") => Self::Serial(s["serial:".len()..].to_string()),
            l if l.starts_with("/dev/") || l.starts_with("com") => Self::Serial(s.to_string()),
            _ => return Err(format!("sortie inconnue : {s}")),
        })
    }
}

/// Ouvre la sortie demandée. En `Auto`, les erreurs de chaque essai sont cumulées pour être
/// affichées ensemble dans l'interface (état de la sortie).
fn open(spec: &OutputSpec) -> Result<Box<dyn DmxPort>, String> {
    match spec {
        OutputSpec::None => Ok(Box::new(NullPort)),
        OutputSpec::Ftd2xx(i) => Ok(Box::new(ftd2xx::Ftd2xxDmx::open(*i)?)),
        OutputSpec::Serial(p) => Ok(Box::new(serial::SerialDmx::open(p)?)),
        OutputSpec::Auto => {
            let mut errors = Vec::new();
            match ftd2xx::list() {
                Ok(devs) if !devs.is_empty() => match ftd2xx::Ftd2xxDmx::open(devs[0].0) {
                    Ok(d) => return Ok(Box::new(d)),
                    Err(e) => errors.push(e),
                },
                // Linux, macOS : le port série du système suffit, ne pas réclamer un pilote D2XX inutile.
                _ if cfg!(unix) => {}
                Ok(_) => {}
                // À distinguer d'une interface absente : sous Windows, l'Open DMX ne marchera pas sans lui.
                Err(e) if cfg!(windows) && e.contains("introuvable") => {
                    errors.push("pilote FTDI D2XX absent : à installer pour utiliser l'Open DMX".into())
                }
                Err(e) => errors.push(e),
            }
            for p in serial::candidates() {
                match serial::SerialDmx::open(&p) {
                    Ok(d) => return Ok(Box::new(d)),
                    Err(e) => errors.push(linux_hint(&p, e)),
                }
            }
            if errors.is_empty() {
                errors.push("aucune interface Open DMX branchée".into());
            }
            Err(errors.join(" ; "))
        }
    }
}

/// Accès refusé à un port série (Linux, sans la règle udev du paquet .deb) : dire quoi faire.
fn linux_hint(port: &str, error: String) -> String {
    if error.to_lowercase().contains("permission denied") {
        return format!("accès refusé à {port} : débrancher et rebrancher l'interface, ou lancer « sudo usermod -aG dialout $USER » puis redémarrer");
    }
    error
}

/// Affiche les interfaces détectées (option --list).
pub fn print_devices() {
    match ftd2xx::list() {
        Ok(devs) if devs.is_empty() => println!("FTDI D2XX : aucune interface"),
        Ok(devs) => {
            for (i, d, s) in devs {
                println!("ftd2xx:{i}  {d}  (n° série {s})");
            }
        }
        Err(e) => println!("FTDI D2XX : {e}"),
    }
    for p in serial::candidates() {
        println!("serial:{p}");
    }
}

/// Lance le thread de sortie. Il se reconnecte tout seul si l'interface est débranchée.
pub fn spawn_output(engine: Arc<Engine>, spec: OutputSpec, rate_hz: f32) {
    // 40 Hz max : une trame DMX complète (break + 513 octets à 250 kbaud) dure environ 23 ms ;
    // au-delà, l'OpenDMX n'aurait plus le temps de l'émettre.
    let rate = rate_hz.clamp(1.0, 40.0);
    let period = Duration::from_secs_f32(1.0 / rate);
    thread::Builder::new()
        .name("dmx-output".into())
        .spawn(move || {
            let mut net = Net::new();
            // Boucle externe : ouverture de l'interface → envoi jusqu'à erreur → simulation 2 s → nouvel essai.
            loop {
            // Sortie USB désactivée dans l'interface : port fermé, rien n'est cherché.
            if !engine.artnet_config().usb_enabled {
                engine.set_output_status(OutputStatus { connected: false, device: String::new(), fps: 0.0, error: None });
                simulate(&engine, &mut net, period, Duration::from_secs(2), true);
                continue;
            }
            match open(&spec) {
                Ok(mut port) => {
                    let device = port.name();
                    tracing::info!("sortie DMX ouverte : {device} à {rate} Hz");
                    engine.set_output_status(OutputStatus {
                        connected: true,
                        device: device.clone(),
                        fps: 0.0,
                        error: None,
                    });
                    // Tampon de tous les univers bout à bout (CHANNELS = MAX_UNIVERSES × 512).
                    let mut buf = [0u8; CHANNELS];
                    let mut next = Instant::now();
                    let mut frames = 0u32;
                    let mut window = Instant::now();
                    // Boucle temps réel : une itération = une trame.
                    let err = loop {
                        engine.render(&mut buf);
                        net.send(&engine, &buf);
                        // Interface USB : un seul univers (réglable).
                        let cfg = engine.artnet_config();
                        if !cfg.usb_enabled {
                            break None;
                        }
                        let u = cfg.usb_universe as usize;
                        if let Err(e) = port.send_frame(buf[u * UNIVERSE..(u + 1) * UNIVERSE].try_into().unwrap()) {
                            break Some(e);
                        }
                        engine.publish_levels(&buf);
                        // Cadence réelle mesurée chaque seconde (affichée dans l'interface).
                        frames += 1;
                        let el = window.elapsed();
                        if el >= Duration::from_secs(1) {
                            let fps = (frames as f32 / el.as_secs_f32() * 10.0).round() / 10.0;
                            engine.set_output_status(OutputStatus {
                                connected: true,
                                device: device.clone(),
                                fps,
                                error: None,
                            });
                            frames = 0;
                            window = Instant::now();
                        }
                        // Échéance absolue (et non « dormir une période ») : le temps de calcul et
                        // d'envoi ne décale pas la cadence. En cas de retard, on repart de maintenant
                        // au lieu d'enchaîner des trames en rafale pour rattraper.
                        next += period;
                        let now = Instant::now();
                        if next > now {
                            thread::sleep(next - now);
                        } else {
                            next = now;
                        }
                    };
                    let Some(err) = err else {
                        tracing::info!("sortie DMX USB désactivée");
                        continue; // le port se ferme ici
                    };
                    tracing::warn!("sortie DMX perdue : {err}");
                    engine.set_output_status(OutputStatus {
                        connected: false,
                        device,
                        fps: 0.0,
                        error: Some(err),
                    });
                }
                Err(e) => {
                    engine.set_output_status(OutputStatus {
                        connected: false,
                        device: String::new(),
                        fps: 0.0,
                        error: Some(e),
                    });
                }
            }
            // Interface absente : on continue de calculer la sortie (console, visualiseur 3D)
            // en attendant la prochaine tentative de connexion.
            simulate(&engine, &mut net, period, Duration::from_secs(2), false);
            }
        })
        .expect("thread de sortie DMX");
}

/// Calcule et publie les trames sans les envoyer sur l'USB, pendant `dur` (même cadence que la
/// boucle normale). L'Art-Net, lui, continue d'être envoyé. `disabled` : la sortie USB est
/// désactivée ; on rend la main dès qu'elle est réactivée.
fn simulate(engine: &Engine, net: &mut Net, period: Duration, dur: Duration, disabled: bool) {
    let end = Instant::now() + dur;
    let mut buf = [0u8; CHANNELS];
    let mut next = Instant::now();
    while Instant::now() < end && !(disabled && engine.artnet_config().usb_enabled) {
        engine.render(&mut buf);
        net.send(engine, &buf);
        engine.publish_levels(&buf);
        next += period;
        let now = Instant::now();
        if next > now {
            thread::sleep(next - now);
        } else {
            next = now;
        }
    }
}

/// Sortie Art-Net, appelée à chaque trame (avec ou sans interface USB).
/// Envoie tous les univers du projet et remonte son état au moteur ; `last_ok` sert seulement à
/// ne journaliser que les changements (début d'envoi, première erreur) et pas chaque trame.
struct Net {
    sender: ArtNetSender,
    last_ok: Option<Instant>,
}

impl Net {
    fn new() -> Self {
        Self { sender: ArtNetSender::new(), last_ok: None }
    }

    fn send(&mut self, engine: &Engine, buf: &[u8; CHANNELS]) {
        let cfg = engine.artnet_config();
        let n = engine.universes();
        let status = match self.sender.send(&cfg, &buf[..n * UNIVERSE]) {
            Ok(false) => return,
            Ok(true) => {
                if self.last_ok.is_none() {
                    tracing::info!("Art-Net : envoi vers {} (univers {})", cfg.target, cfg.universe);
                }
                self.last_ok = Some(Instant::now());
                ArtNetStatus { sending: true, error: None }
            }
            Err(e) => {
                if self.last_ok.take().is_some() {
                    tracing::warn!("Art-Net : {e}");
                }
                ArtNetStatus { sending: false, error: Some(e) }
            }
        };
        engine.set_artnet_status(status);
    }
}