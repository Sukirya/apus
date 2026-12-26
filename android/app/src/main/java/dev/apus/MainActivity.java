package dev.apus;

import android.app.Activity;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Rect;
import android.os.Bundle;
import android.text.InputType;
import android.view.GestureDetector;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;

public final class MainActivity extends Activity {
    static { System.loadLibrary("apus_android"); }
    private static native long create(byte[] source);
    private static native void destroy(long id);
    private static native void pause(long id);
    private static native boolean tap(long id, float x, float y);
    private static native void scroll(long id, float x, float y, float delta);
    private static native void edit(long id, int action, String text);
    private static native long draw(long id, Bitmap bitmap, float density);

    private static final int COMPOSE = 0, COMMIT = 1, BACKSPACE = 2, ENTER = 3, DELETE = 4;
    private long app;
    private Surface surface;
    private boolean active;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        try (InputStream stream = getAssets().open("main.js")) {
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            byte[] chunk = new byte[8192];
            int count;
            while ((count = stream.read(chunk)) != -1) bytes.write(chunk, 0, count);
            app = create(bytes.toByteArray());
        } catch (IOException e) {
            throw new IllegalStateException(e);
        }
        FrameLayout root = new FrameLayout(this);
        root.setFitsSystemWindows(true);
        surface = new Surface();
        root.addView(surface);
        setContentView(root);
    }

    @Override protected void onResume() {
        super.onResume();
        active = true;
        surface.invalidate();
    }

    @Override protected void onPause() {
        active = false;
        surface.removeCallbacks(surface);
        surface.bitmap = null;
        pause(app);
        super.onPause();
    }

    @Override protected void onDestroy() {
        destroy(app);
        super.onDestroy();
    }

    private final class Surface extends View implements Runnable {
        @Override public void run() { invalidate(); }
        private final GestureDetector gestures;
        private final Rect bounds = new Rect();
        private Bitmap bitmap;
        private float ratio = 1;
        private boolean editing;

        Surface() {
            super(MainActivity.this);
            setFocusableInTouchMode(true);
            gestures = new GestureDetector(getContext(), new GestureDetector.SimpleOnGestureListener() {
                @Override public boolean onDown(MotionEvent e) { return true; }
                @Override public boolean onSingleTapUp(MotionEvent e) {
                    editing = tap(app, e.getX() * ratio, e.getY() * ratio);
                    InputMethodManager ime = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                    if (editing) {
                        requestFocus();
                        ime.restartInput(Surface.this);
                        ime.showSoftInput(Surface.this, 0);
                    } else {
                        ime.hideSoftInputFromWindow(getWindowToken(), 0);
                    }
                    invalidate();
                    return true;
                }
                @Override public boolean onScroll(MotionEvent start, MotionEvent e, float dx, float dy) {
                    if (start == null) return false;
                    scroll(app, start.getX() * ratio, start.getY() * ratio, dy * ratio);
                    invalidate();
                    return true;
                }
            });
            gestures.setIsLongpressEnabled(false);
        }

        @Override public boolean onTouchEvent(MotionEvent e) { return active && gestures.onTouchEvent(e); }

        @Override protected void onDraw(Canvas canvas) {
            int w = getWidth(), h = getHeight();
            if (!active || w == 0 || h == 0) return;
            removeCallbacks(this);
            float density = getResources().getDisplayMetrics().density;
            ratio = (float) Math.min(1, Math.min(4 / density, Math.sqrt(4_194_304.0 / w / h)));
            int bw = Math.max(1, (int) (w * ratio)), bh = Math.max(1, (int) (h * ratio));
            if (bitmap == null || bitmap.getWidth() != bw || bitmap.getHeight() != bh) {
                bitmap = Bitmap.createBitmap(bw, bh, Bitmap.Config.ARGB_8888);
            }
            long delay = MainActivity.draw(app, bitmap, density * ratio);
            bounds.set(0, 0, w, h);
            canvas.drawBitmap(bitmap, null, bounds, null);
            if (delay == 0) postInvalidateOnAnimation();
            else if (delay > 0) postDelayed(this, delay);
        }

        @Override public boolean onCheckIsTextEditor() { return editing; }

        @Override public InputConnection onCreateInputConnection(EditorInfo info) {
            if (!editing) return null;
            info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            info.imeOptions = EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
            return new BaseInputConnection(this, false) {
                private String composing = "";
                private boolean send(int action, String text) {
                    if (!active || !editing) return false;
                    edit(app, action, text);
                    invalidate();
                    return true;
                }
                @Override public boolean setComposingText(CharSequence text, int cursor) {
                    composing = text.toString();
                    return send(COMPOSE, composing);
                }
                @Override public boolean commitText(CharSequence text, int cursor) {
                    composing = "";
                    return send(COMMIT, text.toString());
                }
                @Override public boolean finishComposingText() {
                    return composing.isEmpty() || commitText(composing, 1);
                }
                @Override public boolean deleteSurroundingText(int before, int after) {
                    if (before == 1 && after == 0) return send(BACKSPACE, "");
                    if (before == 0 && after == 1) return send(DELETE, "");
                    return false;
                }
                @Override public boolean performEditorAction(int action) { return send(ENTER, ""); }
                @Override public boolean sendKeyEvent(KeyEvent e) {
                    if (e.getAction() != KeyEvent.ACTION_DOWN) return true;
                    if (e.getKeyCode() == KeyEvent.KEYCODE_DEL) return send(BACKSPACE, "");
                    if (e.getKeyCode() == KeyEvent.KEYCODE_ENTER) return send(ENTER, "");
                    return super.sendKeyEvent(e);
                }
            };
        }
    }
}
