//! Sortie Art-Net (DMX sur réseau, UDP port 6454) : paquets ArtDmx et recherche des nœuds (ArtPoll).
//!
//! Elle fonctionne en parallèle de l'interface USB (OpenDMX), à la même cadence, mais envoie
//! tous les univers du projet (un paquet ArtDmx par univers et par trame), alors que l'USB
//! n'en sort qu'un.
//!
//! Art-Net (Artistic Licence) : chaque paquet commence par « Art-Net\0 », puis un OpCode
//! (petit-boutiste, exception du protocole) et la version (gros-boutiste). Un univers est
//! désigné par un « Port-Address » sur 15 bits : Net (7 bits) · Sub-Net (4 bits) · Universe (4 bits).
//! ArtPoll / ArtPollReply servent à découvrir les nœuds (boîtiers Art-Net → DMX) du réseau.

use crate::engine::UNIVERSE;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

pub const PORT: u16 = 6454;
const ID: &[u8; 8] = b"Art-Net\0";
const OP_POLL: u16 = 0x2000;
const OP_POLL_REPLY: u16 = 0x2100;
const OP_DMX: u16 = 0x5000;
const PROT_VER: u16 = 14;

/// Réglages des sorties (enregistrés dans `data/artnet.json` : propres au PC, pas au projet).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtNetConfig {
    pub enabled: bool,
    /// Adresse IP du nœud, ou « broadcast » (tous les nœuds du réseau).
    pub target: String,
    /// Port-Address Art-Net (0..32767) du 1er univers DMX (net × 256 + sous-réseau × 16 + univers) ;
    /// l'univers DMX n part sur ce numéro + n − 1.
    pub universe: u16,
    /// Univers DMX envoyé sur l'interface USB (0 = le premier).
    pub usb_universe: u8,
    /// Sortie USB (Open DMX) utilisée ; sinon l'interface est refermée et n'est plus cherchée.
    pub usb_enabled: bool,
}

impl Default for ArtNetConfig {
    fn default() -> Self {
        Self { enabled: false, target: "broadcast".into(), universe: 0, usb_universe: 0, usb_enabled: true }
    }
}

impl ArtNetConfig {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("écriture de {} impossible : {e}", path.display()))
    }

    /// Normalise et vérifie les réglages venant de l'interface.
    pub fn sanitize(mut self) -> Result<Self, String> {
        self.target = self.target.trim().to_string();
        if self.target.is_empty() || self.target.eq_ignore_ascii_case("broadcast") {
            self.target = "broadcast".into();
        }
        self.universe = self.universe.min(0x7fff);
        self.usb_universe = self.usb_universe.min(crate::engine::MAX_UNIVERSES as u8 - 1);
        target_addr(&self.target)?;
        Ok(self)
    }
}

/// Adresse de destination des trames.
pub fn target_addr(target: &str) -> Result<SocketAddr, String> {
    if target.eq_ignore_ascii_case("broadcast") {
        return Ok(SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), PORT));
    }
    let ip: Ipv4Addr = target.parse().map_err(|_| format!("adresse IP invalide : {target}"))?;
    Ok(SocketAddr::new(IpAddr::V4(ip), PORT))
}

/// État de la sortie Art-Net affiché dans l'interface.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ArtNetStatus {
    /// Dernière trame envoyée sans erreur.
    pub sending: bool,
    pub error: Option<String>,
}

/// Paquet ArtDmx (512 canaux) : en-tête de 18 octets puis les données.
/// Le numéro de séquence permet au nœud de remettre dans l'ordre (ou d'écarter) des paquets UDP
/// arrivés en désordre.
pub fn dmx_packet(universe: u16, sequence: u8, data: &[u8; UNIVERSE]) -> Vec<u8> {
    let mut p = Vec::with_capacity(18 + UNIVERSE);
    p.extend_from_slice(ID);
    p.extend_from_slice(&OP_DMX.to_le_bytes());
    p.extend_from_slice(&PROT_VER.to_be_bytes());
    p.push(sequence);
    p.push(0); // physique
    p.push((universe & 0xff) as u8); // SubUni : sous-réseau + univers
    p.push(((universe >> 8) & 0x7f) as u8); // Net
    p.extend_from_slice(&(UNIVERSE as u16).to_be_bytes());
    p.extend_from_slice(data);
    p
}

/// Émetteur appelé à chaque trame par le thread de sortie.
/// La socket et l'adresse de destination sont gardées entre les trames et recréées seulement
/// quand les réglages changent ou après une erreur réseau.
pub struct ArtNetSender {
    socket: Option<UdpSocket>,
    sequence: u8,
    dest: Option<(ArtNetConfig, SocketAddr)>,
}

impl ArtNetSender {
    pub fn new() -> Self {
        Self { socket: None, sequence: 0, dest: None }
    }

    /// Envoie les univers DMX (data : univers bout à bout, 512 canaux chacun) selon les réglages ;
    /// Ok(false) = Art-Net désactivé.
    pub fn send(&mut self, cfg: &ArtNetConfig, data: &[u8]) -> Result<bool, String> {
        if !cfg.enabled {
            self.socket = None;
            return Ok(false);
        }
        if self.dest.as_ref().is_none_or(|(c, _)| c != cfg) {
            self.dest = Some((cfg.clone(), target_addr(&cfg.target)?));
        }
        if self.socket.is_none() {
            let s = UdpSocket::bind(("0.0.0.0", 0)).map_err(|e| format!("socket UDP : {e}"))?;
            s.set_broadcast(true).map_err(|e| format!("broadcast : {e}"))?;
            self.socket = Some(s);
        }
        // Séquence 1..255 (0 = pas de séquence).
        self.sequence = if self.sequence == 255 { 1 } else { self.sequence + 1 };
        let addr = self.dest.as_ref().unwrap().1;
        // Univers DMX n° i du projet → Port-Address `universe + i`.
        for (i, chunk) in data.chunks_exact(UNIVERSE).enumerate() {
            let port = (cfg.universe as usize + i).min(0x7fff) as u16;
            let pkt = dmx_packet(port, self.sequence, chunk.try_into().unwrap());
            if let Err(e) = self.socket.as_ref().unwrap().send_to(&pkt, addr) {
                self.socket = None; // réseau changé (Wi-Fi coupé…) : nouvelle socket au prochain essai
                return Err(format!("envoi vers {addr} impossible : {e}"));
            }
        }
        Ok(true)
    }
}

/// Nœud Art-Net trouvé par ArtPoll.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ArtNode {
    pub ip: String,
    pub name: String,
    pub long_name: String,
    /// Port-Address des sorties DMX du nœud.
    pub universes: Vec<u16>,
}

/// Paquet ArtPoll : « qui est là ? ». Chaque nœud répond par un ArtPollReply.
fn poll_packet() -> Vec<u8> {
    let mut p = Vec::with_capacity(14);
    p.extend_from_slice(ID);
    p.extend_from_slice(&OP_POLL.to_le_bytes());
    p.extend_from_slice(&PROT_VER.to_be_bytes());
    p.push(0); // Flags
    p.push(0); // DiagPriority
    p
}

fn text(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}

/// Décode un ArtPollReply (positions des champs selon la spécification Art-Net 4 :
/// IP en 10..14, NetSwitch 18, SubSwitch 19, ShortName 26..44, LongName 44..108,
/// NumPorts 172..174, PortTypes 174..178, SwOut 190..194).
pub fn parse_reply(b: &[u8]) -> Option<ArtNode> {
    if b.len() < 194 || &b[..8] != ID || u16::from_le_bytes([b[8], b[9]]) != OP_POLL_REPLY {
        return None;
    }
    let ip = Ipv4Addr::new(b[10], b[11], b[12], b[13]);
    let (net, sub) = (b[18] as u16 & 0x7f, b[19] as u16 & 0x0f);
    let ports = (u16::from_be_bytes([b[172], b[173]]) as usize).min(4);
    // Sorties : bit 7 du type de port.
    let universes = (0..ports)
        .filter(|i| b[174 + i] & 0x80 != 0)
        .map(|i| (net << 8) | (sub << 4) | (b[190 + i] as u16 & 0x0f))
        .collect();
    Some(ArtNode { ip: ip.to_string(), name: text(&b[26..44]), long_name: text(&b[44..108]), universes })
}

/// Recherche les nœuds du réseau (ArtPoll en broadcast, réponses pendant `wait`).
/// Bloquant pendant `wait` : à appeler hors du thread de sortie et hors des tâches réseau.
pub fn discover(local_ips: &[IpAddr], wait: Duration) -> Result<Vec<ArtNode>, String> {
    // Les nœuds répondent sur le port 6454 ; s'il est pris (autre logiciel Art-Net), port libre.
    let sock = UdpSocket::bind(("0.0.0.0", PORT))
        .or_else(|_| UdpSocket::bind(("0.0.0.0", 0)))
        .map_err(|e| format!("socket UDP : {e}"))?;
    sock.set_broadcast(true).map_err(|e| e.to_string())?;
    let pkt = poll_packet();
    let mut dests = vec![Ipv4Addr::BROADCAST];
    for ip in local_ips {
        if let IpAddr::V4(v4) = ip {
            let o = v4.octets();
            dests.push(Ipv4Addr::new(o[0], o[1], o[2], 255)); // réseau /24 (le plus courant)
            if o[0] == 2 || o[0] == 10 {
                dests.push(Ipv4Addr::new(o[0], 255, 255, 255)); // plans d'adressage Art-Net classiques
            }
        }
    }
    dests.dedup();
    for d in &dests {
        let _ = sock.send_to(&pkt, (*d, PORT));
    }
    let end = Instant::now() + wait;
    let mut nodes: Vec<ArtNode> = vec![];
    let mut buf = [0u8; 1024];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        sock.set_read_timeout(Some(left)).map_err(|e| e.to_string())?;
        match sock.recv_from(&mut buf) {
            Ok((n, _)) => {
                if let Some(node) = parse_reply(&buf[..n]) {
                    if !nodes.iter().any(|x| x.ip == node.ip && x.universes == node.universes) {
                        nodes.push(node);
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => break,
            Err(_) => continue, // ex. Windows : ICMP « port inaccessible » remonté sur la socket
        }
    }
    nodes.sort_by(|a, b| a.ip.cmp(&b.ip));
    Ok(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dmx_packet_layout() {
        let mut data = [0u8; UNIVERSE];
        data[0] = 255;
        data[511] = 7;
        let p = dmx_packet(0x0123, 9, &data);
        assert_eq!(p.len(), 530);
        assert_eq!(&p[..8], b"Art-Net\0");
        assert_eq!((p[8], p[9]), (0x00, 0x50)); // OpDmx, petit-boutiste
        assert_eq!((p[10], p[11]), (0, 14)); // version de protocole
        assert_eq!(p[12], 9);
        assert_eq!((p[14], p[15]), (0x23, 0x01)); // SubUni, Net
        assert_eq!((p[16], p[17]), (0x02, 0x00)); // 512 canaux
        assert_eq!((p[18], p[529]), (255, 7));
    }

    #[test]
    fn reply_and_config() {
        let mut r = vec![0u8; 239];
        r[..8].copy_from_slice(ID);
        r[8..10].copy_from_slice(&OP_POLL_REPLY.to_le_bytes());
        r[10..14].copy_from_slice(&[192, 168, 1, 50]);
        r[18] = 1; // net
        r[19] = 2; // sous-réseau
        r[26..31].copy_from_slice(b"Node1");
        r[173] = 2; // 2 ports
        r[174] = 0x80; // sortie DMX
        r[175] = 0x40; // entrée seulement
        r[190] = 3;
        let n = parse_reply(&r).unwrap();
        assert_eq!(n.ip, "192.168.1.50");
        assert_eq!(n.name, "Node1");
        assert_eq!(n.universes, vec![0x123]);

        let c = ArtNetConfig { enabled: true, target: " ".into(), universe: 40000, ..Default::default() }.sanitize().unwrap();
        assert_eq!((c.target.as_str(), c.universe), ("broadcast", 0x7fff));
        assert!(ArtNetConfig { target: "nœud".into(), ..Default::default() }.sanitize().is_err());
        // Réglages d'une version précédente : la sortie USB reste active.
        let old: ArtNetConfig = serde_json::from_str(r#"{"enabled":false,"target":"broadcast","universe":0,"usb_universe":0}"#).unwrap();
        assert!(old.usb_enabled);
    }

    #[test]
    fn sends_to_local_node() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        // Envoi vers le port 6454 de 127.0.0.1 : on vérifie seulement l'absence d'erreur
        // (le port de réception d'un test ne peut pas être 6454).
        let mut s = ArtNetSender::new();
        let cfg = ArtNetConfig { enabled: true, target: "127.0.0.1".into(), ..Default::default() };
        let data = [1u8; UNIVERSE];
        assert_eq!(s.send(&cfg, &data), Ok(true));
        assert_eq!(s.send(&ArtNetConfig::default(), &data), Ok(false));
        drop(rx);
    }
}
