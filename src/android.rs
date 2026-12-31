//! Application Android : démarre le moteur dans le processus de l'application, appelé par
//! `Engine.start` (packaging/android). L'interface s'affiche dans une WebView, servie en HTTP sur la
//! boucle locale : aucune connexion depuis le réseau. Seule sortie : l'Art-Net.

use crate::{dmx, engine, server};
use jni::objects::{JClass, JObject, JString};
use jni::sys::jint;
use jni::JNIEnv;
use std::ffi::{c_char, c_int, CString};
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;

/// Port habituel : le garder d'un lancement à l'autre conserve les réglages d'affichage de la WebView,
/// rangés par adresse. S'il est pris, le système en choisit un autre.
const PORT: u16 = 8765;

#[link(name = "log")]
extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

/// Écrit une ligne dans le journal du système (`adb logcat -s LumiDMX`).
fn logcat(prio: c_int, text: &str) {
    if let Ok(t) = CString::new(text.trim_end().replace('\0', "")) {
        // SAFETY : deux chaînes C valides pendant l'appel.
        unsafe { __android_log_write(prio, c"LumiDMX".as_ptr(), t.as_ptr()) };
    }
}

/// Destination du journal de `tracing` (une ligne par écriture).
struct Logcat;
impl Write for Logcat {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        logcat(4, &String::from_utf8_lossy(buf));
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// `static native int start(Context context, String dataDir)` : démarre tout et renvoie le port de
/// l'interface, ou -1. À n'appeler qu'une fois par processus (`Engine.java` s'en charge).
#[no_mangle]
pub extern "system" fn Java_io_github_sebsegard_lumidmx_Engine_start(mut env: JNIEnv, _: JClass, context: JObject, dir: JString) -> jint {
    let _ = tracing_subscriber::fmt().with_env_filter("lumidmx=info").with_ansi(false).without_time().with_writer(|| Logcat).try_init();
    std::panic::set_hook(Box::new(|p| logcat(6, &format!("erreur interne : {p}"))));
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| start(&mut env, &context, &dir))) {
        Ok(Ok(port)) => jint::from(port),
        Ok(Err(e)) => {
            logcat(6, &format!("démarrage impossible : {e}"));
            -1
        }
        Err(_) => -1,
    }
}

fn start(env: &mut JNIEnv, context: &JObject, dir: &JString) -> Result<u16, String> {
    let data: PathBuf = String::from(env.get_string(dir).map_err(|e| e.to_string())?).into();
    std::fs::create_dir_all(&data).map_err(|e| format!("{} : {e}", data.display()))?;

    // La sortie audio (cpal) interroge le système par ce contexte : il doit vivre autant que le processus.
    let vm = env.get_java_vm().map_err(|e| e.to_string())?;
    let ctx = std::mem::ManuallyDrop::new(env.new_global_ref(context).map_err(|e| e.to_string())?);
    // SAFETY : machine Java du processus et référence globale jamais libérée ; appelé une seule fois.
    unsafe { ndk_context::initialize_android_context(vm.get_java_vm_pointer().cast(), ctx.as_raw().cast()) };

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT))
        .or_else(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))
        .map_err(|e| format!("port de l'interface : {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;

    let engine = engine::Engine::new(data);
    dmx::spawn_output(engine.clone(), dmx::OutputSpec::None, 30.0);

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("serveur".into())
        .spawn(move || {
            runtime.block_on(async move {
                let net = server::NetInfo::new(&[], port, None, None, None);
                let app = server::router(engine, net).into_make_service_with_connect_info::<SocketAddr>();
                let served = match tokio::net::TcpListener::from_std(listener) {
                    Ok(l) => axum::serve(l, app).await,
                    Err(e) => Err(e),
                };
                if let Err(e) = served {
                    tracing::error!("interface arrêtée : {e}");
                }
            })
        })
        .map_err(|e| e.to_string())?;
    tracing::info!("LumiDMX {} : interface sur le port {port}", env!("CARGO_PKG_VERSION"));
    Ok(port)
}
