package io.github.sebsegard.lumidmx;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.net.wifi.WifiManager;
import android.os.IBinder;
import android.os.PowerManager;
import android.os.Process;

/**
 * Garde LumiDMX en marche écran éteint ou derrière une autre application : service au premier plan
 * (notification permanente), processeur et Wi-Fi maintenus éveillés. « Arrêter » coupe tout.
 */
public final class EngineService extends Service {
    private static final String CHANNEL = "moteur";
    private static final String STOP = "stop";

    private PowerManager.WakeLock cpu;
    private WifiManager.WifiLock wifi;
    private WifiManager.MulticastLock broadcast;

    @Override
    public void onCreate() {
        super.onCreate();
        NotificationManager nm = getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel(CHANNEL, "LumiDMX en marche", NotificationManager.IMPORTANCE_LOW));

        cpu = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "LumiDMX:moteur");
        cpu.acquire();
        WifiManager wm = getApplicationContext().getSystemService(WifiManager.class);
        if (wm != null) {
            // Sans cela, le Wi-Fi se met en veille entre deux trames et l'Art-Net arrive par à-coups.
            wifi = wm.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "LumiDMX:artnet");
            wifi.acquire();
            // Réponses des nœuds Art-Net, parfois envoyées à tout le réseau.
            broadcast = wm.createMulticastLock("LumiDMX:recherche");
            broadcast.acquire();
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        startForeground(1, notification());
        if (intent != null && STOP.equals(intent.getAction())) {
            stopForeground(STOP_FOREGROUND_REMOVE);
            stopSelf();
            // Le moteur vit autant que le processus ; le projet est sauvegardé en continu.
            MainActivity.closeAll();
            Process.killProcess(Process.myPid());
            return START_NOT_STICKY;
        }
        // Processus tué par Android faute de mémoire : au redémarrage du service, la lumière revient.
        Engine.ensureStarted(this);
        return START_STICKY;
    }

    private Notification notification() {
        PendingIntent open = PendingIntent.getActivity(
                this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(
                this, 1, new Intent(this, EngineService.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_media_play)
                .setContentTitle("LumiDMX est en marche")
                .setContentText("La lumière continue, même écran éteint.")
                .setContentIntent(open)
                .addAction(new Notification.Action.Builder(null, "Arrêter", stop).build())
                .setOngoing(true)
                .build();
    }

    @Override
    public void onDestroy() {
        if (broadcast != null) broadcast.release();
        if (wifi != null) wifi.release();
        cpu.release();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
