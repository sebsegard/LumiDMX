package io.github.sebsegard.lumidmx;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.WindowManager;
import android.webkit.URLUtil;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Toast;
import java.io.InputStream;
import java.io.OutputStream;
import java.lang.ref.WeakReference;
import java.net.HttpURLConnection;
import java.net.URL;

/** Écran unique : l'interface web de LumiDMX, servie par le moteur du même processus. */
public final class MainActivity extends Activity {
    private static final int PICK_FILE = 1;
    private static final int SAVE_FILE = 2;

    private static WeakReference<MainActivity> current = new WeakReference<>(null);

    private WebView web;
    private String origin;
    /** Import : réponse attendue par la page. Export : adresse du fichier à enregistrer. */
    private ValueCallback<Uri[]> picking;
    private String saving;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        current = new WeakReference<>(this);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);

        int port = Engine.ensureStarted(this);
        if (port <= 0) {
            new AlertDialog.Builder(this)
                    .setTitle("LumiDMX n'a pas démarré")
                    .setMessage("Fermer l'application et la relancer. Si cela continue, le signaler.")
                    .setOnDismissListener(d -> finish())
                    .show();
            return;
        }
        origin = "http://127.0.0.1:" + port + "/";
        startForegroundService(new Intent(this, EngineService.class));
        if (Build.VERSION.SDK_INT >= 33) {
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0);
        }

        web = new WebView(this);
        web.setBackgroundColor(0xFF111317);
        setContentView(web);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        // L'interface reconnaît l'application à ce nom (web/src/lib/platform.ts).
        s.setUserAgentString(s.getUserAgentString() + " LumiDMXAndroid");
        // Prototype : page inspectable depuis un PC relié en USB (aussi utilisé par l'essai automatique).
        WebView.setWebContentsDebuggingEnabled(true);

        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                if (request.getUrl().toString().startsWith(origin)) return false;
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW, request.getUrl()));
                } catch (ActivityNotFoundException e) {
                    toast("Aucun navigateur pour ouvrir ce lien.");
                }
                return true;
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> reply, FileChooserParams params) {
                if (picking != null) picking.onReceiveValue(null);
                picking = reply;
                // Tous les types : Android ne connaît pas les extensions .lumidmx et .qxf.
                Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE)
                        .setType("*/*")
                        .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
                return launch(i, PICK_FILE);
            }
        });
        web.setDownloadListener((url, agent, disposition, mime, length) -> {
            if (!url.startsWith(origin)) return;
            saving = url;
            launch(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("application/octet-stream")
                    .putExtra(Intent.EXTRA_TITLE, fileName(url, disposition)), SAVE_FILE);
        });
        web.loadUrl(origin + "#live");
    }

    /** Nom proposé par le moteur (en-tête Content-Disposition, forme UTF-8 de préférence). */
    private static String fileName(String url, String disposition) {
        if (disposition != null) {
            int i = disposition.indexOf("filename*=UTF-8''");
            if (i >= 0) return Uri.decode(disposition.substring(i + 17).split(";")[0].trim());
        }
        return URLUtil.guessFileName(url, disposition, null);
    }

    private boolean launch(Intent i, int code) {
        try {
            startActivityForResult(i, code);
            return true;
        } catch (ActivityNotFoundException e) {
            toast("Aucun gestionnaire de fichiers sur cet appareil.");
            picking = null;
            return false;
        }
    }

    @Override
    protected void onActivityResult(int code, int result, Intent data) {
        if (code == PICK_FILE && picking != null) {
            Uri[] files = null;
            if (result == RESULT_OK && data != null) {
                if (data.getClipData() != null) {
                    files = new Uri[data.getClipData().getItemCount()];
                    for (int i = 0; i < files.length; i++) files[i] = data.getClipData().getItemAt(i).getUri();
                } else if (data.getData() != null) {
                    files = new Uri[] {data.getData()};
                }
            }
            picking.onReceiveValue(files);
            picking = null;
        } else if (code == SAVE_FILE && result == RESULT_OK && data != null && data.getData() != null) {
            save(saving, data.getData());
        }
    }

    private void save(String url, Uri target) {
        new Thread(() -> {
            String message = "Fichier enregistré.";
            try {
                HttpURLConnection c = (HttpURLConnection) new URL(url).openConnection();
                try (InputStream in = c.getInputStream();
                        OutputStream out = getContentResolver().openOutputStream(target, "wt")) {
                    byte[] buf = new byte[1 << 16];
                    for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
                } finally {
                    c.disconnect();
                }
            } catch (Exception e) {
                message = "Enregistrement impossible : " + e.getMessage();
            }
            String text = message;
            runOnUiThread(() -> toast(text));
        }).start();
    }

    private void toast(String text) {
        Toast.makeText(this, text, Toast.LENGTH_LONG).show();
    }

    @Override
    public void onWindowFocusChanged(boolean focus) {
        super.onWindowFocusChanged(focus);
        if (focus) {
            getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                    | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                    | View.SYSTEM_UI_FLAG_LAYOUT_STABLE);
        }
    }

    /** Retour : quitter l'écran sans rien arrêter (l'arrêt se fait depuis la notification). */
    @Override
    public void onBackPressed() {
        moveTaskToBack(true);
    }

    @Override
    protected void onDestroy() {
        if (web != null) web.destroy();
        super.onDestroy();
    }

    static void closeAll() {
        MainActivity a = current.get();
        if (a != null) a.finishAndRemoveTask();
    }
}
