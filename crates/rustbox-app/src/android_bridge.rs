use std::collections::VecDeque;
use std::sync::Mutex;

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Debug, Clone)]
pub enum AndroidInputEvent {
    Text(String),
    Key {
        key_code: i32,
        action: i32,
        meta_state: i32,
        unicode_char: i32,
    },
    Mouse {
        x: u16,
        y: u16,
        button_mask: u8,
        vscroll: f32,
        hscroll: f32,
    },
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
pub struct CanvasBounds {
    pub left_px: f32,
    pub top_px: f32,
    pub right_px: f32,
    pub bottom_px: f32,
    pub fb_width: u16,
    pub fb_height: u16,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
static INPUT_QUEUE: Mutex<VecDeque<AndroidInputEvent>> = Mutex::new(VecDeque::new());
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
static CANVAS_BOUNDS: Mutex<Option<CanvasBounds>> = Mutex::new(None);
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
static ISO_COPY_STATUS: Mutex<(u64, u64, String)> = Mutex::new((0, 0, String::new()));

pub fn get_iso_copy_status() -> (u64, u64, String) {
    ISO_COPY_STATUS
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| (0, 0, String::new()))
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn push_android_input(ev: AndroidInputEvent) {
    if let Ok(mut q) = INPUT_QUEUE.lock() {
        if q.len() > 256 {
            q.pop_front();
        }
        q.push_back(ev);
    }
}

pub fn drain_android_inputs() -> Vec<AndroidInputEvent> {
    if let Ok(mut q) = INPUT_QUEUE.lock() {
        q.drain(..).collect()
    } else {
        Vec::new()
    }
}

pub fn set_vm_canvas_bounds(bounds: Option<CanvasBounds>) {
    if let Ok(mut guard) = CANVAS_BOUNDS.lock() {
        *guard = bounds;
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn map_pixel_to_fb(x_px: f32, y_px: f32, force_capture: bool) -> Option<(u16, u16)> {
    let guard = CANVAS_BOUNDS.lock().ok()?;
    let b = (*guard)?;
    let w = b.right_px - b.left_px;
    let h = b.bottom_px - b.top_px;
    if w <= 1.0 || h <= 1.0 || b.fb_width == 0 || b.fb_height == 0 {
        return None;
    }
    let inside = x_px >= b.left_px && x_px <= b.right_px && y_px >= b.top_px && y_px <= b.bottom_px;
    if !inside && !force_capture {
        return None;
    }
    let rel_x = ((x_px - b.left_px) / w).clamp(0.0, 1.0);
    let rel_y = ((y_px - b.top_px) / h).clamp(0.0, 1.0);
    let gx = (rel_x * (b.fb_width.saturating_sub(1)) as f32).round() as u16;
    let gy = (rel_y * (b.fb_height.saturating_sub(1)) as f32).round() as u16;
    Some((gx, gy))
}

/// Maps Android `KeyEvent.KEYCODE_*` + `unicodeChar` to an X11 keysym for RFB/VNC.
pub fn android_keycode_to_keysym(key_code: i32, meta_state: i32, unicode_char: i32) -> Option<u32> {
    use rustbox_core::vnc::keysym;

    // Android KeyEvent constants (stable across API levels)
    match key_code {
        66 | 160 => return Some(keysym::RETURN),      // KEYCODE_ENTER | KEYCODE_NUMPAD_ENTER
        67 => return Some(keysym::BACKSPACE),          // KEYCODE_DEL
        112 => return Some(keysym::DELETE),            // KEYCODE_FORWARD_DEL
        61 => return Some(keysym::TAB),                // KEYCODE_TAB
        111 => return Some(keysym::ESCAPE),            // KEYCODE_ESCAPE
        62 => return Some(keysym::SPACE),              // KEYCODE_SPACE
        19 => return Some(keysym::UP),                 // KEYCODE_DPAD_UP
        20 => return Some(keysym::DOWN),               // KEYCODE_DPAD_DOWN
        21 => return Some(keysym::LEFT),               // KEYCODE_DPAD_LEFT
        22 => return Some(keysym::RIGHT),              // KEYCODE_DPAD_RIGHT
        122 => return Some(keysym::HOME),              // KEYCODE_MOVE_HOME
        123 => return Some(keysym::END),               // KEYCODE_MOVE_END
        92 => return Some(keysym::PAGE_UP),            // KEYCODE_PAGE_UP
        93 => return Some(keysym::PAGE_DOWN),          // KEYCODE_PAGE_DOWN
        124 => return Some(keysym::INSERT),            // KEYCODE_INSERT
        120 => return Some(keysym::PRINT),             // KEYCODE_SYSRQ
        121 => return Some(keysym::PAUSE),             // KEYCODE_BREAK
        115 => return Some(keysym::CAPS_LOCK),         // KEYCODE_CAPS_LOCK
        116 => return Some(keysym::SCROLL_LOCK),       // KEYCODE_SCROLL_LOCK
        143 => return Some(keysym::NUM_LOCK),          // KEYCODE_NUM_LOCK
        82 => return Some(keysym::MENU),               // KEYCODE_MENU
        113 => return Some(keysym::CONTROL_L),         // KEYCODE_CTRL_LEFT
        114 => return Some(keysym::CONTROL_R),         // KEYCODE_CTRL_RIGHT
        57 => return Some(keysym::ALT_L),              // KEYCODE_ALT_LEFT
        58 => return Some(keysym::ALT_R),              // KEYCODE_ALT_RIGHT
        59 => return Some(keysym::SHIFT_L),            // KEYCODE_SHIFT_LEFT
        60 => return Some(keysym::SHIFT_R),            // KEYCODE_SHIFT_RIGHT
        117 => return Some(keysym::SUPER_L),           // KEYCODE_META_LEFT
        118 => return Some(keysym::SUPER_R),           // KEYCODE_META_RIGHT
        131..=142 => return Some(keysym::F1 + (key_code - 131) as u32), // KEYCODE_F1..F12
        _ => {}
    }

    // When Ctrl/Alt/Meta is held, unicodeChar can be 0 or a control byte (< 0x20),
    // so map A-Z and 0-9 directly by key_code before checking unicodeChar.
    let ctrl_or_alt_or_meta = (meta_state & (0x1000 | 0x0002 | 0x10000)) != 0;
    if ctrl_or_alt_or_meta || unicode_char <= 0 || unicode_char < 0x20 {
        match key_code {
            29..=54 => {
                let shift = (meta_state & 0x0001) != 0;
                let base = if shift { b'A' } else { b'a' };
                return Some((base + (key_code - 29) as u8) as u32);
            }
            7..=16 => return Some((b'0' + (key_code - 7) as u8) as u32),
            68 => return Some(b'`' as u32),  // KEYCODE_GRAVE
            69 => return Some(b'-' as u32),  // KEYCODE_MINUS
            70 => return Some(b'=' as u32),  // KEYCODE_EQUALS
            71 => return Some(b'[' as u32),  // KEYCODE_LEFT_BRACKET
            72 => return Some(b']' as u32),  // KEYCODE_RIGHT_BRACKET
            73 => return Some(b'\\' as u32), // KEYCODE_BACKSLASH
            74 => return Some(b';' as u32),  // KEYCODE_SEMICOLON
            75 => return Some(b'\'' as u32), // KEYCODE_APOSTROPHE
            76 => return Some(b'/' as u32),  // KEYCODE_SLASH
            55 => return Some(b',' as u32),  // KEYCODE_COMMA
            56 => return Some(b'.' as u32),  // KEYCODE_PERIOD
            144..=153 => return Some((b'0' + (key_code - 144) as u8) as u32), // NUMPAD_0..9
            154 => return Some(b'/' as u32),
            155 => return Some(b'*' as u32),
            156 => return Some(b'-' as u32),
            157 => return Some(b'+' as u32),
            158 => return Some(b'.' as u32),
            _ => {}
        }
    }

    if unicode_char >= 0x20 {
        if let Some(ch) = char::from_u32(unicode_char as u32) {
            return rustbox_core::vnc::char_to_keysym(ch);
        }
    }

    None
}

#[cfg(target_os = "android")]
mod imp {
    use super::{
        map_pixel_to_fb, push_android_input, AndroidInputEvent,
    };
    use jni::objects::{GlobalRef, JClass, JObject, JString};
    use jni::sys::{jboolean, jfloat, jint};
    use jni::{JNIEnv, JavaVM};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};

    static INTERNAL_DATA_PATH: OnceLock<PathBuf> = OnceLock::new();
    static ACTIVITY_REF: Mutex<Option<GlobalRef>> = Mutex::new(None);
    static TOP_INSET_BITS: AtomicU32 = AtomicU32::new(0);
    static BOTTOM_INSET_BITS: AtomicU32 = AtomicU32::new(0);
    static VM_KEY_CAPTURE_ACTIVE: AtomicBool = AtomicBool::new(false);
    static APP_IN_FOREGROUND: AtomicBool = AtomicBool::new(true);

    pub fn set_internal_data_path(path: PathBuf) {
        let _ = INTERNAL_DATA_PATH.set(path);
    }

    pub fn set_vm_key_capture_active(active: bool) {
        VM_KEY_CAPTURE_ACTIVE.store(active, Ordering::Relaxed);
    }

    pub fn is_app_in_foreground() -> bool {
        APP_IN_FOREGROUND.load(Ordering::Relaxed)
    }

    fn clear_exception(env: &mut JNIEnv<'_>) {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeSetSafeInsets(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
        top_dp: f32,
        bottom_dp: f32,
    ) {
        if top_dp.is_finite() && top_dp >= 0.0 {
            TOP_INSET_BITS.store(top_dp.to_bits(), Ordering::Relaxed);
        }
        if bottom_dp.is_finite() && bottom_dp >= 0.0 {
            BOTTOM_INSET_BITS.store(bottom_dp.to_bits(), Ordering::Relaxed);
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeShouldInterceptKey(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) -> jboolean {
        if VM_KEY_CAPTURE_ACTIVE.load(Ordering::Relaxed) {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeOnImeText(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        text: JString<'_>,
    ) {
        if let Ok(jstr) = env.get_string(&text) {
            let s: String = jstr.into();
            if !s.is_empty() {
                push_android_input(AndroidInputEvent::Text(s));
            }
        } else {
            clear_exception(&mut env);
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeOnImeKey(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
        key_code: jint,
        action: jint,
        meta_state: jint,
        unicode_char: jint,
    ) {
        push_android_input(AndroidInputEvent::Key {
            key_code,
            action,
            meta_state,
            unicode_char,
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeOnMouseEvent(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
        x_px: jfloat,
        y_px: jfloat,
        button_state: jint,
        vscroll: jfloat,
        hscroll: jfloat,
        force_capture: jboolean,
    ) -> jboolean {
        let Some((gx, gy)) = map_pixel_to_fb(x_px, y_px, force_capture != 0) else {
            return 0;
        };
        // Android MotionEvent: BUTTON_PRIMARY=1, BUTTON_SECONDARY=2, BUTTON_TERTIARY=4
        // RFB PointerEvent: bit0=left(1), bit1=middle(2), bit2=right(4)
        let mut mask: u8 = 0;
        if (button_state & 1) != 0 {
            mask |= 1;
        }
        if (button_state & 4) != 0 {
            mask |= 2;
        }
        if (button_state & 2) != 0 {
            mask |= 4;
        }
        push_android_input(AndroidInputEvent::Mouse {
            x: gx,
            y: gy,
            button_mask: mask,
            vscroll,
            hscroll,
        });
        1
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeSetIsoCopyProgress(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        copied_bytes: jni::sys::jlong,
        total_bytes: jni::sys::jlong,
        error_msg: JString<'_>,
    ) {
        let err = if !error_msg.is_null() {
            if let Ok(jstr) = env.get_string(&error_msg) {
                String::from(jstr)
            } else {
                clear_exception(&mut env);
                String::new()
            }
        } else {
            String::new()
        };
        if let Ok(mut guard) = super::ISO_COPY_STATUS.lock() {
            *guard = (copied_bytes.max(0) as u64, total_bytes.max(0) as u64, err);
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeSetAppInForeground(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
        foreground: jboolean,
    ) {
        APP_IN_FOREGROUND.store(foreground != 0, Ordering::Relaxed);
    }

    pub fn request_battery_unrestricted() {
        let _ = with_main_activity(|env, activity| {
            env.call_method(activity, "requestBatteryUnrestricted", "()V", &[])?;
            Ok(())
        });
    }

    pub fn request_storage_permission() {
        let _ = with_main_activity(|env, activity| {
            env.call_method(activity, "requestStoragePermission", "()V", &[])?;
            Ok(())
        });
    }

    pub fn has_storage_permission() -> bool {
        with_main_activity(|env, activity| {
            let val = env.call_method(activity, "hasStoragePermission", "()Z", &[])?;
            Ok(val.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn get_safe_insets_dp() -> (f32, f32) {
        let top = f32::from_bits(TOP_INSET_BITS.load(Ordering::Relaxed));
        let bottom = f32::from_bits(BOTTOM_INSET_BITS.load(Ordering::Relaxed));
        // Enforce safe minimum padding below Android status bar/cutout and above nav bar
        (top.max(36.0), bottom.max(24.0))
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeAttachActivity(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        activity: JObject<'_>,
        files_dir: JString<'_>,
    ) {
        if let Ok(jstr) = env.get_string(&files_dir) {
            let path_str: String = jstr.into();
            if !path_str.is_empty() {
                set_internal_data_path(PathBuf::from(path_str));
            }
        } else {
            clear_exception(&mut env);
        }
        if let Ok(global) = env.new_global_ref(activity) {
            if let Ok(mut guard) = ACTIVITY_REF.lock() {
                *guard = Some(global);
            }
        } else {
            clear_exception(&mut env);
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_rustbox_vm_MainActivity_nativeDetachActivity(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
    ) {
        if let Ok(mut guard) = ACTIVITY_REF.lock() {
            *guard = None;
        }
    }

    fn with_attached_vm<F, R>(f: F) -> Option<R>
    where
        F: FnOnce(&mut JNIEnv<'_>) -> Result<R, jni::errors::Error>,
    {
        let ctx = ndk_context::android_context();
        let vm_ptr = ctx.vm();
        if vm_ptr.is_null() {
            return None;
        }
        let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        match f(&mut env) {
            Ok(v) => Some(v),
            Err(e) => {
                log::warn!("JNI call failed: {e}");
                clear_exception(&mut env);
                None
            }
        }
    }

    fn with_main_activity<F, R>(f: F) -> Option<R>
    where
        F: FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<R, jni::errors::Error>,
    {
        let global = ACTIVITY_REF.lock().ok().and_then(|g| g.as_ref().cloned())?;
        with_attached_vm(|env| f(env, global.as_obj()))
    }

    /// Queries Application.getFilesDir().getAbsolutePath() safely from ndk_context.
    fn query_context_files_dir() -> Option<PathBuf> {
        with_attached_vm(|env| {
            let ctx = ndk_context::android_context();
            if ctx.context().is_null() {
                return Err(jni::errors::Error::NullPtr("android_context"));
            }
            let app_obj = unsafe { JObject::from_raw(ctx.context().cast()) };
            let file_res = env.call_method(&app_obj, "getFilesDir", "()Ljava/io/File;", &[]);
            std::mem::forget(app_obj);
            let file_obj = file_res?.l()?;
            if file_obj.is_null() {
                return Err(jni::errors::Error::NullPtr("getFilesDir"));
            }
            let path_val = env.call_method(&file_obj, "getAbsolutePath", "()Ljava/lang/String;", &[])?;
            let jstr = JString::from(path_val.l()?);
            let s: String = env.get_string(&jstr)?.into();
            if s.is_empty() {
                Err(jni::errors::Error::NullPtr("empty filesDir"))
            } else {
                Ok(PathBuf::from(s))
            }
        })
    }

    pub fn get_app_data_dir() -> PathBuf {
        if let Some(p) = INTERNAL_DATA_PATH.get() {
            return p.clone();
        }
        if let Some(p) = query_context_files_dir() {
            set_internal_data_path(p.clone());
            return p;
        }
        PathBuf::from("/data/user/0/com.rustbox.vm/files")
    }

    pub fn request_pick_iso() {
        let _ = with_main_activity(|env, activity| {
            env.call_method(activity, "pickIsoFile", "()V", &[])?;
            Ok(())
        });
    }

    pub fn get_clipboard_text() -> Option<String> {
        with_main_activity(|env, activity| {
            let val = env.call_method(activity, "getClipboardText", "()Ljava/lang/String;", &[])?;
            let obj = val.l()?;
            if obj.is_null() {
                return Ok(None);
            }
            let jstr = JString::from(obj);
            let s: String = env.get_string(&jstr)?.into();
            if s.is_empty() { Ok(None) } else { Ok(Some(s)) }
        }).flatten()
    }

    pub fn poll_picked_iso() -> Option<PathBuf> {
        with_main_activity(|env, activity| {
            let val = env.call_method(activity, "consumePickedIsoPath", "()Ljava/lang/String;", &[])?;
            let obj = val.l()?;
            if obj.is_null() {
                return Ok(None);
            }
            let jstr = JString::from(obj);
            let s: String = env.get_string(&jstr)?.into();
            if s.is_empty() { Ok(None) } else { Ok(Some(PathBuf::from(s))) }
        }).flatten()
    }

    pub fn open_url(url: &str) {
        let _ = with_main_activity(|env, activity| {
            let jurl = env.new_string(url)?;
            env.call_method(
                activity,
                "openExternalUrl",
                "(Ljava/lang/String;)V",
                &[(&jurl).into()],
            )?;
            Ok(())
        });
    }

    pub fn show_soft_keyboard() {
        let _ = with_main_activity(|env, activity| {
            env.call_method(activity, "showSoftKeyboard", "()V", &[])?;
            Ok(())
        });
    }

    pub fn hide_soft_keyboard() {
        let _ = with_main_activity(|env, activity| {
            env.call_method(activity, "hideSoftKeyboard", "()V", &[])?;
            Ok(())
        });
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use std::path::PathBuf;

    pub fn set_vm_key_capture_active(_active: bool) {}

    pub fn is_app_in_foreground() -> bool {
        true
    }

    pub fn request_battery_unrestricted() {}

    pub fn get_safe_insets_dp() -> (f32, f32) {
        (0.0, 0.0)
    }

    pub fn get_app_data_dir() -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".local/share/rustbox-vm")
    }

    pub fn request_pick_iso() {}

    pub fn request_storage_permission() {}

    pub fn has_storage_permission() -> bool {
        true
    }

    pub fn get_clipboard_text() -> Option<String> {
        None
    }

    pub fn poll_picked_iso() -> Option<PathBuf> {
        None
    }

    pub fn open_url(url: &str) {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }

    pub fn show_soft_keyboard() {}

    pub fn hide_soft_keyboard() {}
}

pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;
    use rustbox_core::vnc::keysym;

    #[test]
    fn maps_android_keycodes_and_ctrl_combos() {
        assert_eq!(android_keycode_to_keysym(66, 0, 0), Some(keysym::RETURN));
        assert_eq!(android_keycode_to_keysym(67, 0, 0), Some(keysym::BACKSPACE));
        assert_eq!(android_keycode_to_keysym(113, 0, 0), Some(keysym::CONTROL_L));
        assert_eq!(android_keycode_to_keysym(131, 0, 0), Some(keysym::F1));
        assert_eq!(android_keycode_to_keysym(142, 0, 0), Some(keysym::F12));
        // Ctrl+C on Android often sets unicodeChar to 0x03 (ETX)
        assert_eq!(android_keycode_to_keysym(31, 0x1000, 3), Some(b'c' as u32));
        // Shift+A
        assert_eq!(android_keycode_to_keysym(29, 0x0001, b'A' as i32), Some(b'A' as u32));
    }

    #[test]
    fn maps_android_mouse_pixels_to_framebuffer() {
        set_vm_canvas_bounds(Some(CanvasBounds {
            left_px: 100.0,
            top_px: 200.0,
            right_px: 500.0,
            bottom_px: 400.0,
            fb_width: 801,
            fb_height: 401,
        }));
        assert_eq!(map_pixel_to_fb(50.0, 250.0, false), None);
        assert_eq!(map_pixel_to_fb(50.0, 250.0, true), Some((0, 100)));
        assert_eq!(map_pixel_to_fb(300.0, 300.0, false), Some((400, 200)));
        set_vm_canvas_bounds(None);
    }
}
