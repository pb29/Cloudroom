package com.cloudroom.android;

import android.app.Activity;
import android.os.Bundle;
import android.view.View;
import android.view.WindowManager;
import android.widget.*;

/** Separate test APK activity: no production UI, credentials or personal screen content. */
public final class TouchProbeActivity extends Activity {
    private int taps;
    public void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        LinearLayout layout = new LinearLayout(this); layout.setOrientation(LinearLayout.VERTICAL);
        layout.setPadding(32, 80, 32, 32);
        TextView title = new TextView(this); title.setText("Cloudroom background touch test"); layout.addView(title);
        View blank = new View(this); layout.addView(blank, new LinearLayout.LayoutParams(-1, 220));
        Button button = new Button(this); button.setText("Tap count: 0"); button.setOnClickListener(v -> button.setText("Tap count: " + (++taps))); layout.addView(button);
        EditText editor = new EditText(this); editor.setSingleLine(true); editor.setHint("Touch probe typing"); editor.setContentDescription("Touch probe typing"); layout.addView(editor);
        layout.setFocusableInTouchMode(true); layout.requestFocus();
        setContentView(layout);
    }
}
