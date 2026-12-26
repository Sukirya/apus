package dev.apus;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.MotionEvent;
import android.view.View;

/** Only in the smoke APK. Draws the app's view without capturing the device screen. */
public final class Smoke extends Instrumentation {
    @Override public void onCreate(Bundle args) {
        super.onCreate(args);
        start();
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            Intent intent = new Intent(getTargetContext(), MainActivity.class);
            Activity activity = startActivitySync(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            waitForIdleSync();
            runOnMainSync(new Runnable() {
                @Override public void run() {
                    try {
                        verifyCounter(activity);
                        result.putString("apus", "passed");
                    } catch (Throwable error) {
                        result.putString("error", error.toString());
                    } finally {
                        activity.finish();
                    }
                }
            });
        } catch (Throwable error) {
            result.putString("error", error.toString());
        }
        finish(result.containsKey("apus") ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private static Bitmap render(View view) {
        Bitmap frame = Bitmap.createBitmap(view.getWidth(), view.getHeight(), Bitmap.Config.ARGB_8888);
        view.draw(new Canvas(frame));
        return frame;
    }

    private void verifyCounter(Activity activity) {
        View view = activity.findViewById(android.R.id.content);
        Bitmap before = render(view);
        // Locate the mint button by its fill on both sides of the label.
        int w = before.getWidth(), top = -1, bottom = -1;
        for (int y = 0; y < before.getHeight(); y++) {
            if (before.getPixel(w / 3, y) == 0xff72dec1 && before.getPixel(2 * w / 3, y) == 0xff72dec1) {
                if (top < 0) top = y;
                bottom = y;
            }
        }
        if (top < 1 || bottom <= top) throw new AssertionError("Add one is not visible");
        long time = SystemClock.uptimeMillis();
        for (int action : new int[] { MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP }) {
            MotionEvent event = MotionEvent.obtain(time, time, action, w / 2f, (top + bottom) / 2f, 0);
            try {
                if (!view.dispatchTouchEvent(event)) throw new AssertionError("Tap rejected");
            } finally {
                event.recycle();
            }
        }
        Bitmap after = render(view);
        if (before.sameAs(after)) throw new AssertionError("Tap did not update the counter");
        before.recycle();
        callActivityOnPause(activity);
        callActivityOnResume(activity);
        if (!after.sameAs(render(view))) throw new AssertionError("Counter lost on resume");
    }
}
