package io.github.sebsegard.lumidmx;

import android.content.Context;
import java.io.File;

/** Le moteur LumiDMX (Rust, src/android.rs) : un seul par processus, démarré une fois. */
final class Engine {
    static {
        System.loadLibrary("lumidmx");
    }

    private static int port;

    private Engine() {}

    /** Démarre le moteur si besoin ; renvoie le port de l'interface, ou -1 en cas d'échec. */
    static synchronized int ensureStarted(Context context) {
        if (port == 0) {
            Context app = context.getApplicationContext();
            port = start(app, new File(app.getFilesDir(), "data").getPath());
        }
        return port;
    }

    private static native int start(Context context, String dataDir);
}
