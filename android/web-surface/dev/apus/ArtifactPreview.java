package dev.apus;

import android.util.Base64;
import android.view.ViewGroup;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;

public final class ArtifactPreview implements AutoCloseable {
    private static final String PREFIX = "<!doctype html><meta charset=utf-8>"
        + "<meta http-equiv=Content-Security-Policy content=\"default-src 'none'; style-src 'unsafe-inline'; "
        + "img-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'\">";
    private final WebView surface;
    private boolean closed;

    public ArtifactPreview(ViewGroup parent, ViewGroup.LayoutParams bounds) {
        surface = new WebView(parent.getContext());
        WebSettings settings = surface.getSettings();
        settings.setJavaScriptEnabled(false);
        settings.setAllowContentAccess(false);
        settings.setAllowFileAccess(false);
        settings.setBlockNetworkLoads(true);
        settings.setDomStorageEnabled(false);
        settings.setGeolocationEnabled(false);
        settings.setCacheMode(WebSettings.LOAD_NO_CACHE);
        surface.setDownloadListener(new android.webkit.DownloadListener() {
            @Override public void onDownloadStart(String url, String agent, String disposition, String type, long length) {}
        });
        surface.setOnLongClickListener(new android.view.View.OnLongClickListener() {
            @Override public boolean onLongClick(android.view.View view) { return true; }
        });
        surface.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView view, String url) { return true; }
            @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) { return true; }
            @Override public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
                return new WebResourceResponse("text/plain", "utf-8", new ByteArrayInputStream(new byte[0]));
            }
        });
        parent.addView(surface, bounds);
    }

    public void show(String html) {
        if (closed) throw new IllegalStateException("Preview closed");
        byte[] bytes = (PREFIX + html).getBytes(StandardCharsets.UTF_8);
        surface.loadData(Base64.encodeToString(bytes, Base64.NO_WRAP), "text/html", "base64");
    }

    @Override public void close() {
        if (closed) return;
        closed = true;
        surface.stopLoading();
        if (surface.getParent() instanceof ViewGroup) ((ViewGroup) surface.getParent()).removeView(surface);
        surface.destroy();
    }
}
