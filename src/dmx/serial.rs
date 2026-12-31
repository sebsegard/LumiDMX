//! Sortie Open DMX via un port série (pilote ftdi_sio sous Linux : /dev/ttyUSB0, ou COMx).
//!
//! Même principe que ftd2xx.rs (break, MAB, start code + 512 canaux à 250 kbaud 8N2), mais en
//! passant par le pilote série standard du système plutôt que par D2XX. Utile sous Linux, où
//! le pilote noyau ftdi_sio prend l'interface et empêche D2XX de l'ouvrir. La précision du break
//! dépend alors du pilote série ; en pratique elle convient aux récepteurs courants.

use super::DmxPort;
use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};
use std::io::Write;
use std::thread;
use std::time::Duration;

/// Interface OpenDMX ouverte comme port série.
pub struct SerialDmx {
    port: Box<dyn SerialPort>,
    name: String,
    frame: [u8; 513],
}

impl SerialDmx {
    pub fn open(path: &str) -> Result<Self, String> {
        let port = serialport::new(path, 250_000)
            .data_bits(DataBits::Eight)
            .stop_bits(StopBits::Two)
            .parity(Parity::None)
            .flow_control(FlowControl::None)
            .timeout(Duration::from_secs(1))
            .open()
            .map_err(|e| format!("{path}: {e}"))?;
        Ok(Self { port, name: format!("{path} (série)"), frame: [0; 513] })
    }
}

/// Début du nom des ports série des interfaces FTDI, avec le pilote fourni par le système.
#[cfg(target_os = "macos")]
const PREFIX: &str = "/dev/cu.usbserial";
#[cfg(all(unix, not(target_os = "macos")))]
const PREFIX: &str = "/dev/ttyUSB";

/// Ports série candidats pour la détection automatique (Linux et macOS). Sous Windows, la liste est
/// vide : l'interface s'ouvre par D2XX, ou par un port indiqué avec `--output COM3`.
pub fn candidates() -> Vec<String> {
    #[cfg(unix)]
    {
        let mut v: Vec<String> = std::fs::read_dir("/dev")
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.path().to_string_lossy().into_owned())
                    .filter(|p| p.starts_with(PREFIX))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }
    #[cfg(not(unix))]
    {
        Vec::new()
    }
}
impl DmxPort for SerialDmx {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn send_frame(&mut self, data: &[u8; 512]) -> Result<(), String> {
        self.frame[0] = 0;
        self.frame[1..].copy_from_slice(data);
        // Break ≥ 88 µs puis MAB ≥ 8 µs, comme en D2XX ; flush attend la fin de l'émission
        // pour que le break de la trame suivante ne coupe pas celle-ci.
        self.port.set_break().map_err(|e| e.to_string())?;
        thread::sleep(Duration::from_micros(110));
        self.port.clear_break().map_err(|e| e.to_string())?;
        thread::sleep(Duration::from_micros(16));
        self.port.write_all(&self.frame).map_err(|e| e.to_string())?;
        self.port.flush().map_err(|e| e.to_string())?;
        Ok(())
    }
}
