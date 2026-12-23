//! Lecteur audio de la timeline (MP3), sur la carte son du PC qui fait tourner le moteur.
//!
//! L'horloge de la timeline est la position de lecture de la musique ; sans musique (ou sans
//! carte son, ou après la fin du morceau), une horloge interne prend le relais, sans saut.
//!
//! Architecture :
//! - la sortie audio de rodio (`OutputStream`) n'est pas `Send` : elle vit dans un thread dédié
//!   (« audio »), créé au démarrage, qui l'ouvre à la première demande et fabrique les `Sink`
//!   (pistes de lecture) qu'on lui demande par canal ([`Req`]) ;
//! - le `Sink`, lui, est partageable : [`Player`] le garde (derrière un `Mutex`) et le pilote
//!   directement (lecture, pause, recherche, volume) depuis le thread du moteur ;
//! - [`Clock`] mémorise la position ; pendant la lecture, [`Player::pos`] la recale à chaque appel
//!   sur la position réelle de la musique, de sorte qu'à la fin du morceau (sink vide) l'horloge
//!   interne continue depuis la dernière position connue, sans à-coup.

use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Horloge de lecture : position (secondes) et marche / arrêt.
/// Position = `base` + temps écoulé depuis `at` (en lecture), ou `base` (à l'arrêt).
struct Clock {
    playing: bool,
    /// Position au moment `at` (ou position figée à l'arrêt).
    base: f64,
    at: Instant,
}

impl Clock {
    fn pos(&self) -> f64 {
        if self.playing {
            self.base + self.at.elapsed().as_secs_f64()
        } else {
            self.base
        }
    }
    /// Recale l'horloge sur `pos` maintenant (sans changer marche / arrêt).
    fn set(&mut self, pos: f64) {
        self.base = pos;
        self.at = Instant::now();
    }
}

/// État protégé par le mutex du lecteur.
struct Inner {
    clock: Clock,
    /// Piste de lecture de la musique chargée (None : pas de musique, ou erreur).
    sink: Option<Arc<Sink>>,
    /// Fichier chargé (pour le recharger quand le morceau a été lu jusqu'au bout).
    file: Option<PathBuf>,
    /// Durée de la musique chargée (None : inconnue ou pas de musique).
    duration: Option<f64>,
    /// Dernière erreur de chargement (affichée par l'interface).
    error: Option<String>,
}

/// Commandes vers le thread qui possède la sortie audio (non transférable entre threads).
enum Req {
    /// Demande un nouveau `Sink` ; la réponse revient par le canal fourni.
    Open(mpsc::Sender<Result<Arc<Sink>, String>>),
}

/// Lecteur audio de la timeline (un seul, partagé par le moteur). Toutes les méthodes prennent
/// `&self` : l'état est derrière un `Mutex`.
pub struct Player {
    inner: Mutex<Inner>,
    req: mpsc::Sender<Req>,
}

/// Décode un fichier audio ; renvoie la source et sa durée si connue.
fn decode(path: &Path) -> Result<(rodio::Decoder<BufReader<File>>, Option<f64>), String> {
    let f = File::open(path).map_err(|e| format!("{} : {e}", path.display()))?;
    let dec = rodio::Decoder::new(BufReader::new(f)).map_err(|e| format!("fichier audio illisible : {e}"))?;
    let dur = dec.total_duration().map(|d| d.as_secs_f64());
    Ok((dec, dur))
}

impl Player {
    pub fn new() -> Self {
        let (req, rx) = mpsc::channel::<Req>();
        // Thread propriétaire de la sortie audio : ouverte à la première musique chargée.
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || {
                let mut stream: Option<(OutputStream, OutputStreamHandle)> = None;
                while let Ok(Req::Open(reply)) = rx.recv() {
                    if stream.is_none() {
                        match OutputStream::try_default() {
                            Ok(s) => stream = Some(s),
                            Err(e) => {
                                let _ = reply.send(Err(format!("pas de sortie audio : {e}")));
                                continue;
                            }
                        }
                    }
                    let handle = &stream.as_ref().unwrap().1;
                    let _ = reply.send(Sink::try_new(handle).map(Arc::new).map_err(|e| format!("sortie audio : {e}")));
                }
            })
            .expect("thread audio");
        Self {
            inner: Mutex::new(Inner {
                clock: Clock { playing: false, base: 0.0, at: Instant::now() },
                sink: None,
                file: None,
                duration: None,
                error: None,
            }),
            req,
        }
    }

    /// Demande un `Sink` au thread audio (attente bornée à 5 s pour ne pas bloquer le moteur).
    fn open_sink(&self) -> Result<Arc<Sink>, String> {
        let (tx, rx) = mpsc::channel();
        self.req.send(Req::Open(tx)).map_err(|_| "thread audio arrêté".to_string())?;
        rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "sortie audio : pas de réponse".to_string())?
    }

    /// Charge une musique (None : pas de musique). Remet la lecture à l'arrêt en 0.
    pub fn load(&self, path: Option<PathBuf>) {
        let mut g = self.inner.lock().unwrap();
        if let Some(s) = g.sink.take() {
            s.stop();
        }
        g.clock.playing = false;
        g.clock.set(0.0);
        g.duration = None;
        g.error = None;
        g.file = path.clone();
        let Some(path) = path else { return };
        let res = decode(&path).and_then(|(dec, dur)| {
            let sink = self.open_sink()?;
            // Sink en pause : la musique est prête mais ne part qu'avec `play`.
            sink.pause();
            sink.append(dec);
            Ok((sink, dur))
        });
        match res {
            Ok((sink, dur)) => {
                g.sink = Some(sink);
                g.duration = dur;
            }
            Err(e) => {
                tracing::warn!("audio : {e}");
                g.error = Some(e);
            }
        }
    }

    /// Recharge la source si le morceau est arrivé au bout (le sink se vide).
    fn ensure_source(g: &mut Inner) {
        let (Some(sink), Some(file)) = (&g.sink, &g.file) else { return };
        if sink.empty() {
            if let Ok((dec, _)) = decode(file) {
                sink.pause();
                sink.append(dec);
            }
        }
    }

    /// Position courante (secondes) : l'horloge de la timeline.
    pub fn pos(&self) -> f64 {
        let mut g = self.inner.lock().unwrap();
        let clock = g.clock.pos();
        let Some(sink) = &g.sink else { return clock };
        if !g.clock.playing || sink.empty() {
            return clock;
        }
        // En lecture : la musique fait foi ; l'horloge interne la suit (relais sans saut à la fin).
        let p = sink.get_pos().as_secs_f64();
        g.clock.set(p);
        p
    }

    /// Horloge en marche (musique en lecture, ou horloge interne seule).
    pub fn playing(&self) -> bool {
        self.inner.lock().unwrap().clock.playing
    }

    /// Lance la lecture depuis la position courante. Au-delà de la fin de la musique, seule
    /// l'horloge interne tourne (la timeline peut durer plus longtemps que le morceau).
    pub fn play(&self) {
        let pos = self.pos();
        let mut g = self.inner.lock().unwrap();
        if g.clock.playing {
            return;
        }
        Self::ensure_source(&mut g);
        let in_music = g.duration.is_none_or(|d| pos < d);
        if let Some(sink) = &g.sink {
            if in_music {
                let _ = sink.try_seek(Duration::from_secs_f64(pos));
                sink.play();
            }
        }
        g.clock.playing = true;
        g.clock.set(pos);
    }

    /// Met en pause et fige l'horloge à la position atteinte.
    pub fn pause(&self) {
        let pos = self.pos();
        let mut g = self.inner.lock().unwrap();
        if let Some(sink) = &g.sink {
            sink.pause();
        }
        g.clock.playing = false;
        g.clock.set(pos);
    }

    /// Saute à `pos` (secondes), en lecture comme à l'arrêt.
    pub fn seek(&self, pos: f64) {
        let pos = pos.max(0.0);
        let mut g = self.inner.lock().unwrap();
        Self::ensure_source(&mut g);
        let in_music = g.duration.is_none_or(|d| pos < d);
        let playing = g.clock.playing;
        if let Some(sink) = &g.sink {
            if in_music {
                if sink.try_seek(Duration::from_secs_f64(pos)).is_err() {
                    // Source sans recherche possible : on se contente de le signaler ; la musique
                    // reste à sa position actuelle tandis que l'horloge saute à `pos`.
                    tracing::debug!("audio : recherche impossible");
                }
                if playing {
                    sink.play();
                }
            } else {
                sink.pause(); // après la fin de la musique : horloge seule
            }
        }
        g.clock.set(pos);
    }

    /// Durée de la musique (si connue).
    pub fn duration(&self) -> Option<f64> {
        self.inner.lock().unwrap().duration
    }

    pub fn error(&self) -> Option<String> {
        self.inner.lock().unwrap().error.clone()
    }

    pub fn file(&self) -> Option<PathBuf> {
        self.inner.lock().unwrap().file.clone()
    }

    /// Volume de la musique (1 = nominal, jusqu'à 1,5 d'amplification).
    pub fn set_volume(&self, v: f32) {
        if let Some(s) = &self.inner.lock().unwrap().sink {
            s.set_volume(v.clamp(0.0, 1.5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_without_music() {
        let p = Player::new();
        p.load(None);
        assert_eq!(p.pos(), 0.0);
        p.seek(12.5);
        assert!((p.pos() - 12.5).abs() < 1e-9);
        p.play();
        std::thread::sleep(Duration::from_millis(60));
        let t = p.pos();
        assert!(t > 12.53 && t < 12.9, "{t}");
        p.pause();
        let t = p.pos();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(p.pos(), t);
        p.load(Some("introuvable.mp3".into()));
        assert!(p.error().is_some());
        assert_eq!(p.pos(), 0.0);
    }
}
