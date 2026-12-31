//! Ports MIDI (midir : WinMM sous Windows, ALSA sous Linux, CoreMIDI sous macOS).
//! Un thread détecte les contrôleurs toutes les 2 s, s'y connecte (entrées et sorties) et envoie
//! le retour d'état calculé par le moteur (LED, faders motorisés).
//!
//! Entrées : midir appelle notre fermeture sur son propre thread à chaque message reçu ; elle
//! transmet directement les octets à `Engine::midi_in` avec le nom normalisé du contrôleur
//! (voir `midimap::normalize`), qui retrouve les mappings et applique les actions.
//! Sorties : le moteur prépare les messages de retour (dans `publish_levels`, côté thread DMX) ;
//! ce thread les récupère toutes les 20 ms (`take_midi_feedback`) et les envoie au bon port.
//! Brancher ou débrancher un contrôleur à chaud est géré par le nouveau scan suivant.

use crate::engine::Engine;
use crate::midimap::normalize;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Sorties à ne jamais utiliser pour le retour d'état (synthés logiciels).
fn is_synth(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("wavetable") || n.contains("gs synth") || n.contains("synthé") || n.contains("midi through")
}

/// Attente entre deux tours. Sous macOS, elle fait tourner la boucle d'événements de ce thread, celui
/// qui crée les clients CoreMIDI : c'est par elle que le système annonce les contrôleurs branchés ou
/// débranchés. Sans cela, la liste des ports resterait celle du démarrage.
fn pause(d: Duration) {
    #[cfg(target_os = "macos")]
    let d = {
        use core_foundation::runloop::{kCFRunLoopDefaultMode, CFRunLoop};
        let start = Instant::now();
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, d, false);
        d.saturating_sub(start.elapsed()) // sans client MIDI, la boucle rend la main aussitôt
    };
    thread::sleep(d);
}

/// Port ouvert par LumiDMX lui-même (ou par une autre instance). Sous Linux (ALSA), chaque connexion
/// crée un port visible de tous : s'y connecter en créerait un nouveau à chaque recherche, jusqu'à
/// épuiser les 192 clients du séquenceur (« open /dev/snd/seq failed: Cannot allocate memory »).
fn is_own(name: &str) -> bool {
    normalize(name).starts_with("lumidmx")
}

/// Lance le thread MIDI. Les connexions vivent dans ses vecteurs : retirer une connexion de la
/// liste la ferme (Drop de midir).
pub fn spawn(engine: Arc<Engine>) {
    thread::Builder::new()
        .name("midi".into())
        .spawn(move || {
            let mut inputs: Vec<(String, MidiInputConnection<()>)> = Vec::new();
            // Sorties : (nom du port, nom normalisé du contrôleur, connexion).
            let mut outputs: Vec<(String, String, MidiOutputConnection)> = Vec::new();
            let mut last_scan: Option<Instant> = None;
            loop {
                // Linux sans séquenceur ALSA : ne rien chercher (ALSA écrirait une erreur à chaque fois).
                let midi = !cfg!(target_os = "linux") || std::path::Path::new("/dev/snd/seq").exists();
                if midi && last_scan.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                    last_scan = Some(Instant::now());
                    scan_inputs(&engine, &mut inputs);
                    scan_outputs(&mut outputs);
                    engine.set_midi_devices(
                        inputs.iter().map(|(n, _)| n.clone()).collect(),
                        outputs.iter().map(|(n, _, _)| n.clone()).collect(),
                    );
                }
                // Retour d'état vers tous les ports de sortie du contrôleur visé.
                for (device, bytes) in engine.take_midi_feedback() {
                    for (_, norm, conn) in outputs.iter_mut().filter(|(_, n, _)| *n == device) {
                        if let Err(e) = conn.send(&bytes) {
                            tracing::debug!("retour MIDI vers {norm} : {e}");
                        }
                    }
                }
                pause(Duration::from_millis(20));
            }
        })
        .expect("thread MIDI");
}

/// Ferme les entrées disparues et se connecte aux nouvelles. Un `MidiInput` est consommé par
/// `connect`, d'où un objet « sonde » pour lister les ports et un objet neuf par connexion.
fn scan_inputs(engine: &Arc<Engine>, inputs: &mut Vec<(String, MidiInputConnection<()>)>) {
    let Ok(probe) = MidiInput::new("lumidmx-scan") else { return };
    let ports = probe.ports();
    let names: Vec<String> = ports.iter().map(|p| probe.port_name(p).unwrap_or_default()).collect();
    inputs.retain(|(n, _)| names.contains(n));
    for (port, name) in ports.iter().zip(&names) {
        if name.is_empty() || is_own(name) || inputs.iter().any(|(n, _)| n == name) {
            continue;
        }
        let Ok(mut mi) = MidiInput::new("lumidmx") else { continue };
        // Ignore SysEx, horloge et active sensing : seuls les messages de canal (notes, CC) servent.
        mi.ignore(Ignore::All);
        let device = normalize(name);
        let e = engine.clone();
        match mi.connect(port, "lumidmx-in", move |_, msg, _| e.midi_in(&device, msg), ()) {
            Ok(conn) => {
                tracing::info!("entrée MIDI connectée : {name}");
                inputs.push((name.clone(), conn));
            }
            Err(err) => tracing::warn!("entrée MIDI {name} indisponible : {err}"),
        }
    }
}

/// Même principe pour les sorties (synthés logiciels exclus).
fn scan_outputs(outputs: &mut Vec<(String, String, MidiOutputConnection)>) {
    let Ok(probe) = MidiOutput::new("lumidmx-scan") else { return };
    let ports = probe.ports();
    let names: Vec<String> = ports.iter().map(|p| probe.port_name(p).unwrap_or_default()).collect();
    outputs.retain(|(n, _, _)| names.contains(n));
    for (port, name) in ports.iter().zip(&names) {
        if name.is_empty() || is_own(name) || is_synth(name) || outputs.iter().any(|(n, _, _)| n == name) {
            continue;
        }
        let Ok(mo) = MidiOutput::new("lumidmx") else { continue };
        match mo.connect(port, "lumidmx-out") {
            Ok(conn) => {
                tracing::info!("sortie MIDI connectée : {name}");
                outputs.push((name.clone(), normalize(name), conn));
            }
            Err(err) => tracing::warn!("sortie MIDI {name} indisponible : {err}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noms de ports tels que les donne ALSA : « client:port n°client:n°port ».
    #[test]
    fn own_ports() {
        assert!(is_own("lumidmx:lumidmx-in 128:0"));
        assert!(is_own("lumidmx:lumidmx-out 129:0"));
        assert!(!is_own("BCF2000:BCF2000 MIDI 1 24:0"));
        assert!(!is_own("Midi Through:Midi Through Port-0 14:0"));
    }
}
