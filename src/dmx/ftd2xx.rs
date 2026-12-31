//! Sortie Open DMX via le pilote FTDI D2XX (ftd2xx.dll / libftd2xx.so), chargé dynamiquement.
//! Le FT232R n'a pas de microcontrôleur : le PC génère break + MAB + 513 octets à chaque trame.
//!
//! Rappel du signal DMX512 (liaison RS-485 à 250 kbit/s, 8 bits, sans parité, 2 bits de stop) :
//! BREAK (ligne à 0 pendant au moins 88 µs) → MAB « Mark After Break » (ligne à 1, au moins
//! 8 µs) → start code (0 pour des niveaux lumineux) → jusqu'à 512 octets de canaux.
//! L'UART du FT232R sait produire le break sur commande (FT_SetBreakOn/Off) ; le reste est un
//! simple envoi série.
//!
//! La bibliothèque est chargée à l'exécution (libloading) plutôt que liée à la compilation :
//! le programme démarre même si le pilote FTDI n'est pas installé (simulation, Art-Net, port série).
//! Les signatures ci-dessous reproduisent celles de ftd2xx.h (convention « system » = stdcall sous Windows).

use super::DmxPort;
use libloading::Library;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

type Handle = *mut c_void;
type Status = u32;
const FT_OK: Status = 0;

#[cfg(windows)]
const LIB_NAMES: &[&str] = &["ftd2xx.dll"];
#[cfg(any(target_os = "linux", target_os = "android"))]
const LIB_NAMES: &[&str] = &["libftd2xx.so", "libftd2xx.so.1"];
#[cfg(target_os = "macos")]
const LIB_NAMES: &[&str] = &["libftd2xx.dylib"];

/// Pointeurs vers les fonctions du pilote. La `Library` est gardée avec eux : la décharger
/// rendrait les pointeurs invalides.
struct Api {
    _lib: Library,
    create_device_info_list: unsafe extern "system" fn(*mut u32) -> Status,
    get_device_info_detail: unsafe extern "system" fn(
        u32, *mut u32, *mut u32, *mut u32, *mut u32, *mut u8, *mut u8, *mut Handle,
    ) -> Status,
    open: unsafe extern "system" fn(i32, *mut Handle) -> Status,
    close: unsafe extern "system" fn(Handle) -> Status,
    reset_device: unsafe extern "system" fn(Handle) -> Status,
    set_baud_rate: unsafe extern "system" fn(Handle, u32) -> Status,
    set_data_characteristics: unsafe extern "system" fn(Handle, u8, u8, u8) -> Status,
    set_flow_control: unsafe extern "system" fn(Handle, u16, u8, u8) -> Status,
    clr_rts: unsafe extern "system" fn(Handle) -> Status,
    purge: unsafe extern "system" fn(Handle, u32) -> Status,
    set_latency_timer: unsafe extern "system" fn(Handle, u8) -> Status,
    set_break_on: unsafe extern "system" fn(Handle) -> Status,
    set_break_off: unsafe extern "system" fn(Handle) -> Status,
    write: unsafe extern "system" fn(Handle, *const c_void, u32, *mut u32) -> Status,
}

fn load() -> Result<Api, String> {
    let lib = LIB_NAMES
        .iter()
        .find_map(|n| unsafe { Library::new(n).ok() })
        .ok_or_else(|| format!("pilote FTDI D2XX introuvable ({})", LIB_NAMES.join(", ")))?;
    // sym!("FT_Xxx") : cherche le symbole (nom terminé par \0) et copie le pointeur de fonction.
    macro_rules! sym {
        ($name:literal) => {
            unsafe {
                *lib.get(concat!($name, "\0").as_bytes())
                    .map_err(|e| format!("{}: {e}", $name))?
            }
        };
    }
    Ok(Api {
        create_device_info_list: sym!("FT_CreateDeviceInfoList"),
        get_device_info_detail: sym!("FT_GetDeviceInfoDetail"),
        open: sym!("FT_Open"),
        close: sym!("FT_Close"),
        reset_device: sym!("FT_ResetDevice"),
        set_baud_rate: sym!("FT_SetBaudRate"),
        set_data_characteristics: sym!("FT_SetDataCharacteristics"),
        set_flow_control: sym!("FT_SetFlowControl"),
        clr_rts: sym!("FT_ClrRts"),
        purge: sym!("FT_Purge"),
        set_latency_timer: sym!("FT_SetLatencyTimer"),
        set_break_on: sym!("FT_SetBreakOn"),
        set_break_off: sym!("FT_SetBreakOff"),
        write: sym!("FT_Write"),
        _lib: lib,
    })
}

/// Pilote chargé une seule fois pour toute la durée du programme (l'échec aussi est mémorisé :
/// pas de nouvelle tentative de chargement à chaque reconnexion).
fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(load).as_ref().map_err(|e| e.clone())
}

fn check(st: Status, what: &str) -> Result<(), String> {
    if st == FT_OK { Ok(()) } else { Err(format!("{what} a échoué (FT_STATUS {st})")) }
}

fn cstr(buf: &[u8]) -> String {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// Liste les interfaces FTDI : (index, description, numéro de série).
/// Tout composant FTDI apparaît (pas seulement les interfaces DMX) : c'est à l'utilisateur de
/// choisir le bon index si plusieurs sont branchés.
pub fn list() -> Result<Vec<(u32, String, String)>, String> {
    let a = api()?;
    let mut n = 0u32;
    check(unsafe { (a.create_device_info_list)(&mut n) }, "FT_CreateDeviceInfoList")?;
    let mut out = Vec::new();
    for i in 0..n {
        let (mut flags, mut typ, mut id, mut loc) = (0, 0, 0, 0);
        let mut serial = [0u8; 16];
        let mut desc = [0u8; 64];
        let mut h: Handle = std::ptr::null_mut();
        let st = unsafe {
            (a.get_device_info_detail)(
                i, &mut flags, &mut typ, &mut id, &mut loc,
                serial.as_mut_ptr(), desc.as_mut_ptr(), &mut h,
            )
        };
        if st == FT_OK {
            out.push((i, cstr(&desc), cstr(&serial)));
        }
    }
    Ok(out)
}

/// Interface OpenDMX ouverte via D2XX.
pub struct Ftd2xxDmx {
    h: Handle,
    name: String,
    /// Trame à émettre : start code + 512 canaux (réutilisée pour éviter une allocation par trame).
    frame: [u8; 513],
}

// Le handle n'est utilisé que par le thread de sortie.
unsafe impl Send for Ftd2xxDmx {}

impl Ftd2xxDmx {
    /// Ouvre l'interface n° `index` et règle l'UART pour le DMX : 250 kbaud, 8N2, sans contrôle
    /// de flux. RTS est forcé bas (sur certaines interfaces il pilote l'émetteur RS-485).
    /// Latence de 2 ms (16 ms par défaut chez FTDI) : les octets partent sans attendre.
    /// Purge (3 = réception + émission) : on repart d'un tampon vide.
    pub fn open(index: u32) -> Result<Self, String> {
        let a = api()?;
        let devices = list()?;
        let (_, desc, serial) = devices
            .iter()
            .find(|d| d.0 == index)
            .cloned()
            .ok_or_else(|| format!("aucune interface FTDI n°{index}"))?;
        let mut h: Handle = std::ptr::null_mut();
        check(unsafe { (a.open)(index as i32, &mut h) }, "FT_Open")?;
        let dev = Self { h, name: format!("{desc} [{serial}] (D2XX)"), frame: [0; 513] };
        unsafe {
            check((a.reset_device)(h), "FT_ResetDevice")?;
            check((a.set_baud_rate)(h, 250_000), "FT_SetBaudRate")?;
            check((a.set_data_characteristics)(h, 8, 2, 0), "FT_SetDataCharacteristics")?; // 8N2
            check((a.set_flow_control)(h, 0, 0, 0), "FT_SetFlowControl")?;
            check((a.clr_rts)(h), "FT_ClrRts")?;
            let _ = (a.set_latency_timer)(h, 2);
            check((a.purge)(h, 3), "FT_Purge")?;
        }
        Ok(dev)
    }
}

impl DmxPort for Ftd2xxDmx {
    fn name(&self) -> String {
        self.name.clone()
    }

    /// Durées du break et du MAB prises avec marge : `thread::sleep` peut dormir plus longtemps
    /// que demandé (sans gêne, la norme fixe des minimums), jamais moins. FT_Write est bloquant
    /// jusqu'à la remise des octets au pilote.
    fn send_frame(&mut self, data: &[u8; 512]) -> Result<(), String> {
        let a = api()?;
        self.frame[0] = 0; // start code
        self.frame[1..].copy_from_slice(data);
        unsafe {
            check((a.set_break_on)(self.h), "FT_SetBreakOn")?;
            thread::sleep(Duration::from_micros(110)); // break >= 88 µs
            check((a.set_break_off)(self.h), "FT_SetBreakOff")?;
            thread::sleep(Duration::from_micros(16)); // MAB >= 8 µs
            let mut written = 0u32;
            check(
                (a.write)(self.h, self.frame.as_ptr() as *const c_void, 513, &mut written),
                "FT_Write",
            )?;
            if written != 513 {
                return Err(format!("écriture incomplète ({written}/513 octets)"));
            }
        }
        Ok(())
    }
}

impl Drop for Ftd2xxDmx {
    fn drop(&mut self) {
        if let Ok(a) = api() {
            unsafe {
                (a.close)(self.h);
            }
        }
    }
}
