package com.rustbox.vm;

import android.Manifest;
import android.app.NativeActivity;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.database.Cursor;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.text.InputType;
import android.util.Log;
import android.view.DisplayCutout;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;

public class MainActivity extends NativeActivity {
    private static final String TAG = "RustBoxVM";
    static {
        try {
            System.loadLibrary("rustbox_app");
        } catch (Throwable t) {
            Log.e(TAG, "Failed loading librustbox_app.so", t);
        }
    }
    private static final int REQ_PICK_ISO = 4201;
    private static final int REQ_PERM_STORAGE = 4202;
    public static volatile MainActivity instance = null;
    private volatile String pickedIsoPath = null;
    private volatile boolean imeActive = false;
    private volatile boolean mouseCaptured = false;
    private InputBridgeEditText inputBridgeView = null;

    private static native void nativeAttachActivity(MainActivity activity, String filesDir);
    private static native void nativeDetachActivity();
    private static native void nativeSetSafeInsets(float topDp, float bottomDp);
    private static native void nativeOnImeText(String text);
    private static native void nativeOnImeKey(int keyCode, int action, int metaState, int unicodeChar);
    private static native boolean nativeShouldInterceptKey();
    private static native boolean nativeOnMouseEvent(float xPx, float yPx, int buttonState, float vscroll, float hscroll, boolean forceCapture);
    private static native void nativeSetIsoCopyProgress(long copiedBytes, long totalBytes, String errorMsg);
    private static native void nativeSetAppInForeground(boolean foreground);

    private class InputBridgeEditText extends EditText {
        private String composing = "";

        InputBridgeEditText(Context ctx) {
            super(ctx);
            setFocusable(true);
            setFocusableInTouchMode(true);
            setSingleLine(true);
            setBackgroundColor(Color.TRANSPARENT);
            setTextColor(Color.TRANSPARENT);
            setHighlightColor(Color.TRANSPARENT);
            setCursorVisible(false);
            setPadding(0, 0, 0, 0);
            setAlpha(0.01f);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            outAttrs.inputType = InputType.TYPE_CLASS_TEXT
                    | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                    | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD;
            outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI
                    | EditorInfo.IME_FLAG_NO_FULLSCREEN
                    | EditorInfo.IME_ACTION_NONE;
            composing = "";
            return new BaseInputConnection(this, false) {
                private void sendBackspaceCount(int count) {
                    for (int i = 0; i < count; i++) {
                        nativeOnImeKey(KeyEvent.KEYCODE_DEL, KeyEvent.ACTION_DOWN, 0, 0);
                        nativeOnImeKey(KeyEvent.KEYCODE_DEL, KeyEvent.ACTION_UP, 0, 0);
                    }
                }

                private void applyTextDiff(String next, boolean keepComposing) {
                    int common = 0;
                    int minLen = Math.min(composing.length(), next.length());
                    while (common < minLen && composing.charAt(common) == next.charAt(common)) {
                        common++;
                    }
                    int backspaces = composing.length() - common;
                    if (backspaces > 0) {
                        sendBackspaceCount(backspaces);
                    }
                    String suffix = next.substring(common);
                    if (!suffix.isEmpty()) {
                        nativeOnImeText(suffix);
                    }
                    composing = keepComposing ? next : "";
                }

                @Override
                public boolean commitText(CharSequence text, int newCursorPosition) {
                    String s = text != null ? text.toString() : "";
                    if (!composing.isEmpty()) {
                        applyTextDiff(s, false);
                    } else if (!s.isEmpty()) {
                        nativeOnImeText(s);
                    }
                    return true;
                }

                @Override
                public boolean setComposingText(CharSequence text, int newCursorPosition) {
                    String s = text != null ? text.toString() : "";
                    applyTextDiff(s, true);
                    return true;
                }

                @Override
                public boolean finishComposingText() {
                    composing = "";
                    return true;
                }

                @Override
                public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                    if (beforeLength > 0) {
                        if (!composing.isEmpty()) {
                            int keep = Math.max(0, composing.length() - beforeLength);
                            composing = composing.substring(0, keep);
                        }
                        sendBackspaceCount(beforeLength);
                    }
                    for (int i = 0; i < afterLength; i++) {
                        nativeOnImeKey(KeyEvent.KEYCODE_FORWARD_DEL, KeyEvent.ACTION_DOWN, 0, 0);
                        nativeOnImeKey(KeyEvent.KEYCODE_FORWARD_DEL, KeyEvent.ACTION_UP, 0, 0);
                    }
                    return true;
                }

                @Override
                public boolean sendKeyEvent(KeyEvent event) {
                    if (event == null) return false;
                    if (event.getKeyCode() == KeyEvent.KEYCODE_DEL
                            && event.getAction() == KeyEvent.ACTION_DOWN
                            && !composing.isEmpty()) {
                        composing = composing.substring(0, composing.length() - 1);
                    }
                    nativeOnImeKey(
                            event.getKeyCode(),
                            event.getAction(),
                            event.getMetaState(),
                            event.getUnicodeChar()
                    );
                    return true;
                }

                @Override
                public boolean performEditorAction(int editorAction) {
                    composing = "";
                    nativeOnImeKey(KeyEvent.KEYCODE_ENTER, KeyEvent.ACTION_DOWN, 0, '\n');
                    nativeOnImeKey(KeyEvent.KEYCODE_ENTER, KeyEvent.ACTION_UP, 0, '\n');
                    return true;
                }
            };
        }

        @Override
        public boolean onKeyPreIme(int keyCode, KeyEvent event) {
            if (keyCode == KeyEvent.KEYCODE_BACK && event.getAction() == KeyEvent.ACTION_UP) {
                imeActive = false;
                clearFocus();
            }
            return super.onKeyPreIme(keyCode, event);
        }

        @Override
        public boolean onKeyDown(int keyCode, KeyEvent event) {
            if (isSystemPassthroughKey(keyCode)) {
                return super.onKeyDown(keyCode, event);
            }
            nativeOnImeKey(keyCode, KeyEvent.ACTION_DOWN, event.getMetaState(), event.getUnicodeChar());
            return true;
        }

        @Override
        public boolean onKeyUp(int keyCode, KeyEvent event) {
            if (isSystemPassthroughKey(keyCode)) {
                return super.onKeyUp(keyCode, event);
            }
            nativeOnImeKey(keyCode, KeyEvent.ACTION_UP, event.getMetaState(), event.getUnicodeChar());
            return true;
        }
    }

    private static boolean isSystemPassthroughKey(int keyCode) {
        return keyCode == KeyEvent.KEYCODE_BACK
                || keyCode == KeyEvent.KEYCODE_HOME
                || keyCode == KeyEvent.KEYCODE_POWER
                || keyCode == KeyEvent.KEYCODE_VOLUME_UP
                || keyCode == KeyEvent.KEYCODE_VOLUME_DOWN
                || keyCode == KeyEvent.KEYCODE_VOLUME_MUTE;
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        ensureKeepAliveService();
        instance = this;
        try {
            inputBridgeView = new InputBridgeEditText(this);
            addContentView(inputBridgeView, new ViewGroup.LayoutParams(4, 4));
        } catch (Throwable t) {
            Log.w(TAG, "Failed creating InputBridgeEditText", t);
        }
        try {
            File dir = getFilesDir();
            String path = dir != null ? dir.getAbsolutePath() : "";
            nativeAttachActivity(this, path);
        } catch (Throwable t) {
            Log.e(TAG, "nativeAttachActivity failed", t);
        }

        try {
            View decor = getWindow().getDecorView();
            decor.setOnApplyWindowInsetsListener((v, insets) -> {
                updateSafeInsets(insets);
                return v.onApplyWindowInsets(insets);
            });
            decor.requestApplyInsets();
        } catch (Throwable ignored) {
        }

        try {
            if (Build.VERSION.SDK_INT >= 23
                    && checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(new String[]{Manifest.permission.READ_EXTERNAL_STORAGE}, REQ_PERM_STORAGE);
            }
        } catch (Throwable ignored) {
        }
    }

    private void ensureKeepAliveService() {
        try {
            Intent svc = new Intent(this, MainActivity.VmKeepAliveService.class);
            if (Build.VERSION.SDK_INT >= 26) startForegroundService(svc);
            else startService(svc);
        } catch (Throwable t) {
            Log.w(TAG, "ensureKeepAliveService failed", t);
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        ensureKeepAliveService();
        try {
            nativeSetAppInForeground(true);
        } catch (Throwable ignored) {
        }
    }

    @Override
    protected void onPause() {
        try {
            nativeSetAppInForeground(false);
        } catch (Throwable ignored) {
        }
        super.onPause();
    }

    public void requestBatteryUnrestricted() {
        runOnUiThread(() -> {
            try {
                if (Build.VERSION.SDK_INT >= 23) {
                    android.os.PowerManager pm = (android.os.PowerManager) getSystemService(POWER_SERVICE);
                    if (pm != null && !pm.isIgnoringBatteryOptimizations(getPackageName())) {
                        Intent intent = new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS);
                        intent.setData(Uri.parse("package:" + getPackageName()));
                        startActivity(intent);
                    }
                }
            } catch (Throwable t) {
                Log.w(TAG, "requestBatteryUnrestricted failed", t);
            }
        });
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (event != null) {
            int keyCode = event.getKeyCode();
            if (!isSystemPassthroughKey(keyCode)) {
                boolean intercept = false;
                try {
                    intercept = imeActive || nativeShouldInterceptKey();
                } catch (Throwable ignored) {
                }
                if (intercept) {
                    int action = event.getAction();
                    if (action == KeyEvent.ACTION_DOWN || action == KeyEvent.ACTION_UP) {
                        nativeOnImeKey(keyCode, action, event.getMetaState(), event.getUnicodeChar());
                        return true;
                    } else if (action == KeyEvent.ACTION_MULTIPLE && event.getCharacters() != null) {
                        nativeOnImeText(event.getCharacters());
                        return true;
                    }
                }
            }
        }
        return super.dispatchKeyEvent(event);
    }

    private static boolean isMouseEvent(MotionEvent ev) {
        if (ev == null) return false;
        int tool = ev.getPointerCount() > 0 ? ev.getToolType(0) : MotionEvent.TOOL_TYPE_UNKNOWN;
        if (tool == MotionEvent.TOOL_TYPE_MOUSE) return true;
        int src = ev.getSource();
        return (src & InputDevice.SOURCE_MOUSE) == InputDevice.SOURCE_MOUSE
                || (src & InputDevice.SOURCE_MOUSE_RELATIVE) == InputDevice.SOURCE_MOUSE_RELATIVE;
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent ev) {
        if (isMouseEvent(ev)) {
            int action = ev.getActionMasked();
            float vscroll = 0.0f;
            float hscroll = 0.0f;
            if (action == MotionEvent.ACTION_SCROLL) {
                vscroll = ev.getAxisValue(MotionEvent.AXIS_VSCROLL);
                hscroll = ev.getAxisValue(MotionEvent.AXIS_HSCROLL);
            }
            try {
                if (nativeOnMouseEvent(ev.getX(), ev.getY(), ev.getButtonState(), vscroll, hscroll, false)) {
                    return true;
                }
            } catch (Throwable ignored) {
            }
        }
        return super.dispatchGenericMotionEvent(ev);
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        if (isMouseEvent(ev)) {
            int action = ev.getActionMasked();
            boolean isDown = action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_BUTTON_PRESS;
            boolean isUp = action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL || action == MotionEvent.ACTION_BUTTON_RELEASE;
            try {
                boolean handled = nativeOnMouseEvent(
                        ev.getX(),
                        ev.getY(),
                        ev.getButtonState(),
                        0.0f,
                        0.0f,
                        mouseCaptured
                );
                if (isDown && handled) {
                    mouseCaptured = true;
                }
                if (isUp) {
                    mouseCaptured = false;
                }
                if (handled) {
                    return true;
                }
            } catch (Throwable ignored) {
            }
        }
        return super.dispatchTouchEvent(ev);
    }

    private void updateSafeInsets(WindowInsets insets) {
        try {
            float density = getResources().getDisplayMetrics().density;
            if (density <= 0.0f) density = 1.0f;
            int topPx = insets.getSystemWindowInsetTop();
            int bottomPx = insets.getSystemWindowInsetBottom();
            if (Build.VERSION.SDK_INT >= 28) {
                DisplayCutout cutout = insets.getDisplayCutout();
                if (cutout != null) {
                    if (cutout.getSafeInsetTop() > topPx) {
                        topPx = cutout.getSafeInsetTop();
                    }
                    if (cutout.getSafeInsetBottom() > bottomPx) {
                        bottomPx = cutout.getSafeInsetBottom();
                    }
                }
            }
            nativeSetSafeInsets(topPx / density, bottomPx / density);
        } catch (Throwable ignored) {
        }
    }

    @Override
    protected void onDestroy() {
        try {
            nativeDetachActivity();
        } catch (Throwable ignored) {
        }
        super.onDestroy();
    }

    public String getRustBoxDir() {
        File dir = getFilesDir();
        return dir != null ? dir.getAbsolutePath() : "";
    }

    public static void staticPickIsoFile() {
        MainActivity act = instance;
        if (act != null) act.pickIsoFile();
    }

    public static void staticRequestStoragePermission() {
        MainActivity act = instance;
        if (act != null) act.requestStoragePermission();
    }

    public static boolean staticHasStoragePermission() {
        MainActivity act = instance;
        return act != null && act.hasStoragePermission();
    }

    public static String staticConsumePickedIsoPath() {
        MainActivity act = instance;
        return act != null ? act.consumePickedIsoPath() : null;
    }

    public String getClipboardText() {
        return staticGetClipboardText();
    }

    public static String staticGetClipboardText() {
        try {
            MainActivity act = instance;
            if (act == null) return "";
            android.content.ClipboardManager cm = (android.content.ClipboardManager) act.getSystemService(android.content.Context.CLIPBOARD_SERVICE);
            if (cm != null && cm.hasPrimaryClip() && cm.getPrimaryClip().getItemCount() > 0) {
                CharSequence cs = cm.getPrimaryClip().getItemAt(0).coerceToText(act);
                return cs != null ? cs.toString() : "";
            }
        } catch (Throwable ignored) {}
        return "";
    }

    public boolean hasStoragePermission() {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                if (Environment.isExternalStorageManager()) {
                    return true;
                }
            }
            if (Build.VERSION.SDK_INT >= 23) {
                return checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED;
            }
            return true;
        } catch (Throwable ignored) {
            return false;
        }
    }

    public void requestStoragePermission() {
        runOnUiThread(() -> {
            try {
                if (Build.VERSION.SDK_INT >= 30 && !Environment.isExternalStorageManager()) {
                    try {
                        Intent intent = new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION);
                        intent.setData(Uri.parse("package:" + getPackageName()));
                        startActivity(intent);
                        return;
                    } catch (Throwable ignored) {
                    }
                }
                if (Build.VERSION.SDK_INT >= 23) {
                    requestPermissions(
                            new String[]{
                                    Manifest.permission.READ_EXTERNAL_STORAGE,
                                    Manifest.permission.WRITE_EXTERNAL_STORAGE
                            },
                            REQ_PERM_STORAGE
                    );
                }
            } catch (Throwable t) {
                Log.w(TAG, "requestStoragePermission failed", t);
            }
        });
    }

    public void pickIsoFile() {
        runOnUiThread(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
                if (Build.VERSION.SDK_INT >= 26) {
                    intent.putExtra(
                            DocumentsContract.EXTRA_INITIAL_URI,
                            Uri.parse("content://com.android.externalstorage.documents/document/primary%3ADownload")
                    );
                }
                startActivityForResult(intent, REQ_PICK_ISO);
            } catch (Throwable t) {
                try {
                    Intent fallback = new Intent(Intent.ACTION_GET_CONTENT);
                    fallback.addCategory(Intent.CATEGORY_OPENABLE);
                    fallback.setType("*/*");
                    startActivityForResult(Intent.createChooser(fallback, "Select ISO file"), REQ_PICK_ISO);
                } catch (Throwable ignored) {
                }
            }
        });
    }

    public String consumePickedIsoPath() {
        String p = pickedIsoPath;
        pickedIsoPath = null;
        return p;
    }

    public void openExternalUrl(final String url) {
        runOnUiThread(() -> {
            try {
                Intent i = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                startActivity(i);
            } catch (Throwable ignored) {
            }
        });
    }

    public void showSoftKeyboard() {
        runOnUiThread(() -> {
            try {
                View target = inputBridgeView != null ? inputBridgeView : getWindow().getDecorView();
                imeActive = true;
                if (inputBridgeView != null) {
                    inputBridgeView.setVisibility(View.VISIBLE);
                    inputBridgeView.setText("");
                }
                target.setFocusable(true);
                target.setFocusableInTouchMode(true);
                target.requestFocus();
                target.requestFocusFromTouch();
                target.postDelayed(() -> {
                    try {
                        target.requestFocus();
                        InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
                        boolean shown = false;
                        if (imm != null) {
                            imm.restartInput(target);
                            shown = imm.showSoftInput(target, InputMethodManager.SHOW_IMPLICIT);
                            if (!shown) {
                                shown = imm.showSoftInput(target, InputMethodManager.SHOW_FORCED);
                            }
                        }
                        if (Build.VERSION.SDK_INT >= 30) {
                            WindowInsetsController wic = target.getWindowInsetsController();
                            if (wic != null) {
                                wic.show(WindowInsets.Type.ime());
                            }
                        }
                        Log.i(TAG, "showSoftKeyboard triggered, shown=" + shown);
                    } catch (Throwable t) {
                        Log.w(TAG, "showSoftKeyboard delayed failed", t);
                    }
                }, 80);
            } catch (Throwable t) {
                Log.w(TAG, "showSoftKeyboard failed", t);
            }
        });
    }

    public void hideSoftKeyboard() {
        runOnUiThread(() -> {
            try {
                imeActive = false;
                View target = inputBridgeView != null ? inputBridgeView : getWindow().getDecorView();
                InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.hideSoftInputFromWindow(target.getWindowToken(), 0);
                }
                if (Build.VERSION.SDK_INT >= 30) {
                    WindowInsetsController wic = target.getWindowInsetsController();
                    if (wic != null) {
                        wic.hide(WindowInsets.Type.ime());
                    }
                }
                if (inputBridgeView != null) {
                    inputBridgeView.clearFocus();
                }
            } catch (Throwable ignored) {
            }
        });
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQ_PICK_ISO && resultCode == RESULT_OK && data != null) {
            final Uri uri = data.getData();
            if (uri == null) return;
            try {
                getContentResolver().takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            } catch (Throwable ignored) {
            }
            new Thread(() -> handlePickedUri(uri)).start();
        }
    }

    private void handlePickedUri(Uri uri) {
        String direct = resolveDirectFilePath(uri);
        if (direct != null) {
            File f = new File(direct);
            if (f.exists() && f.isFile() && f.canRead()) {
                Log.i(TAG, "Using direct ISO path without copying: " + direct);
                nativeSetIsoCopyProgress(0, 0, "");
                pickedIsoPath = f.getAbsolutePath();
                return;
            }
        }
        copyUriToIsosDir(uri);
    }

    private String resolveDirectFilePath(Uri uri) {
        try {
            if ("file".equalsIgnoreCase(uri.getScheme())) {
                return uri.getPath();
            }
            String auth = uri.getAuthority();
            if ("com.android.externalstorage.documents".equals(auth)) {
                String docId = DocumentsContract.getDocumentId(uri);
                String[] parts = docId.split(":", 2);
                if (parts.length == 2 && "primary".equalsIgnoreCase(parts[0])) {
                    return Environment.getExternalStorageDirectory().getAbsolutePath() + "/" + parts[1];
                }
            } else if ("com.android.providers.downloads.documents".equals(auth)) {
                String docId = DocumentsContract.getDocumentId(uri);
                if (docId != null && docId.startsWith("raw:")) {
                    return docId.substring(4);
                }
                String name = queryDisplayName(uri);
                if (name != null && !name.isEmpty()) {
                    File dl = new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), name);
                    if (dl.exists()) {
                        return dl.getAbsolutePath();
                    }
                }
            }
            String name = queryDisplayName(uri);
            if (name != null && !name.isEmpty()) {
                File dl = new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), name);
                if (dl.exists() && dl.canRead()) {
                    return dl.getAbsolutePath();
                }
            }
        } catch (Throwable t) {
            Log.w(TAG, "resolveDirectFilePath failed", t);
        }
        return null;
    }

    private void copyUriToIsosDir(Uri uri) {
        String name = queryDisplayName(uri);
        if (name == null || name.isEmpty()) {
            name = "external-" + System.currentTimeMillis() + ".iso";
        }
        name = name.replaceAll("[^A-Za-z0-9._-]", "_");
        long totalSize = queryFileSize(uri);
        File filesDir = getFilesDir();
        if (filesDir == null) return;
        File isosDir = new File(filesDir, "isos");
        if (!isosDir.exists()) {
            isosDir.mkdirs();
        }
        File outFile = new File(isosDir, name);
        nativeSetIsoCopyProgress(0, totalSize, "");
        try (InputStream in = getContentResolver().openInputStream(uri);
             FileOutputStream out = new FileOutputStream(outFile)) {
            if (in == null) {
                nativeSetIsoCopyProgress(0, 0, "Could not open selected file");
                return;
            }
            byte[] buf = new byte[262144];
            long copied = 0;
            long lastReport = 0;
            int n;
            while ((n = in.read(buf)) > 0) {
                out.write(buf, 0, n);
                copied += n;
                if (copied - lastReport >= 4 * 1024 * 1024) {
                    lastReport = copied;
                    nativeSetIsoCopyProgress(copied, totalSize, "");
                }
            }
            out.flush();
            nativeSetIsoCopyProgress(0, 0, "");
            pickedIsoPath = outFile.getAbsolutePath();
        } catch (Throwable t) {
            Log.e(TAG, "copyUriToIsosDir failed", t);
            nativeSetIsoCopyProgress(0, 0, "Copy failed: " + t.getMessage());
        }
    }

    private String queryDisplayName(Uri uri) {
        try (Cursor c = getContentResolver().query(uri, null, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                int idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (idx >= 0) return c.getString(idx);
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    private long queryFileSize(Uri uri) {
        try (Cursor c = getContentResolver().query(uri, null, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                int idx = c.getColumnIndex(OpenableColumns.SIZE);
                if (idx >= 0 && !c.isNull(idx)) return c.getLong(idx);
            }
        } catch (Throwable ignored) {
        }
        return 0L;
    }

    public static class VmKeepAliveService extends android.app.Service {
        private static final String CHANNEL_ID = "rustbox_vm_alive";
        private android.os.PowerManager.WakeLock wakeLock;

        @Override
        public void onCreate() {
            super.onCreate();
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) {
                android.app.NotificationChannel ch = new android.app.NotificationChannel(
                    CHANNEL_ID, "RustBox VM Background Engine", android.app.NotificationManager.IMPORTANCE_LOW
                );
                android.app.NotificationManager nm = getSystemService(android.app.NotificationManager.class);
                if (nm != null) nm.createNotificationChannel(ch);
            }
            android.os.PowerManager pm = (android.os.PowerManager) getSystemService(POWER_SERVICE);
            if (pm != null) {
                wakeLock = pm.newWakeLock(android.os.PowerManager.PARTIAL_WAKE_LOCK, "RustBoxVM::EngineLock");
                wakeLock.acquire();
            }
        }

        @Override
        public int onStartCommand(android.content.Intent intent, int flags, int startId) {
            android.content.Intent openIntent = new android.content.Intent(this, MainActivity.class);
            android.app.PendingIntent pi = android.app.PendingIntent.getActivity(this, 0, openIntent, android.app.PendingIntent.FLAG_IMMUTABLE);
            android.app.Notification.Builder nb = android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O
                ? new android.app.Notification.Builder(this, CHANNEL_ID)
                : new android.app.Notification.Builder(this);
            android.app.Notification notif = nb
                .setContentTitle("RustBox VM Active")
                .setContentText("Virtual machine engine running at full speed in background")
                .setSmallIcon(android.R.drawable.ic_media_play)
                .setContentIntent(pi)
                .setOngoing(true)
                .build();
            try {
                if (Build.VERSION.SDK_INT >= 29) {
                    startForeground(101, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
                } else {
                    startForeground(101, notif);
                }
            } catch (Throwable t) {
                Log.w(TAG, "startForeground failed", t);
            }
            return START_STICKY;
        }

        @Override
        public void onDestroy() {
            if (wakeLock != null && wakeLock.isHeld()) wakeLock.release();
            super.onDestroy();
        }

        @Override
        public android.os.IBinder onBind(android.content.Intent intent) { return null; }
    }
}
