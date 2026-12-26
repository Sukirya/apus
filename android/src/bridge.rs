use super::*;
use jni::{
    objects::{JByteArray, JClass, JObject, JString},
    JNIEnv,
};
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static APPS: RefCell<HashMap<i64, App>> = RefCell::new(HashMap::new());
}

fn call<T: Default>(mut env: JNIEnv, job: impl FnOnce(&mut JNIEnv) -> Result<T>) -> T {
    match job(&mut env) {
        Ok(value) => value,
        Err(error) => {
            if !env.exception_check().unwrap_or(true) {
                env.throw_new("java/lang/IllegalStateException", error.to_string()).expect("throw JNI exception");
            }
            T::default()
        }
    }
}

fn with_app<T>(id: i64, job: impl FnOnce(&mut App) -> Result<T>) -> Result<T> {
    APPS.with_borrow_mut(|apps| job(apps.get_mut(&id).ok_or("Apus view unavailable")?))
}

#[no_mangle]
pub extern "system" fn Java_dev_apus_MainActivity_create(env: JNIEnv, _: JClass, source: JByteArray) -> i64 {
    call(env, |env| {
        let bytes = env.convert_byte_array(source)?;
        let app = App::new(std::str::from_utf8(&bytes)?)?;
        APPS.with_borrow_mut(|apps| {
            let id = apps.keys().max().copied().unwrap_or(0) + 1;
            apps.insert(id, app);
            Ok(id)
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_apus_MainActivity_destroy(_: JNIEnv, _: JClass, id: i64) {
    APPS.with_borrow_mut(|apps| apps.remove(&id));
}

#[no_mangle]
pub extern "system" fn Java_dev_apus_MainActivity_pause(env: JNIEnv, _: JClass, id: i64) {
    call(env, |_| {
        with_app(id, |app| {
            app.pause();
            Ok(())
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_apus_MainActivity_tap(env: JNIEnv, _: JClass, id: i64, x: f32, y: f32) -> u8 {
    call(env, |_| with_app(id, |app| app.tap(x, y).map(u8::from)))
}

#[no_mangle]
pub extern "system" fn Java_dev_apus_MainActivity_scroll(env: JNIEnv, _: JClass, id: i64, x: f32, y: f32, delta: f32) {
    call(env, |_| {
        with_app(id, |app| {
            app.scroll(x, y, delta);
            Ok(())
        })
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_apus_MainActivity_edit(env: JNIEnv, _: JClass, id: i64, action: i32, text: JString) {
    call(env, |env| {
        let value: String = env.get_string(&text)?.into();
        with_app(id, |app| app.edit(action, &value))
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_apus_MainActivity_draw(
    env: JNIEnv,
    _: JClass,
    id: i64,
    bitmap: JObject,
    density: f32,
) -> i64 {
    call(env, |env| with_app(id, |app| present(env, bitmap, app, ScaleFactor(density))))
}

fn present(env: &JNIEnv, bitmap: JObject, app: &mut App, scale: ScaleFactor) -> Result<i64> {
    use jni::sys::{jobject, JNIEnv as RawEnv};
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Default)]
    struct Info {
        width: u32,
        height: u32,
        stride: u32,
        format: i32,
        flags: u32,
    }
    #[link(name = "jnigraphics")]
    extern "C" {
        fn AndroidBitmap_getInfo(env: *mut RawEnv, bitmap: jobject, info: *mut Info) -> i32;
        fn AndroidBitmap_lockPixels(env: *mut RawEnv, bitmap: jobject, pixels: *mut *mut c_void) -> i32;
        fn AndroidBitmap_unlockPixels(env: *mut RawEnv, bitmap: jobject) -> i32;
    }
    let env = env.get_raw();
    let obj = bitmap.as_raw();
    let mut info = Info::default();
    // SAFETY: The view passes a live local Bitmap reference on the calling JNI thread.
    if unsafe { AndroidBitmap_getInfo(env, obj, &mut info) } != 0 || info.format != 1 || info.stride / 4 < info.width {
        return Err("Expected an RGBA_8888 bitmap".into());
    }
    let size = PhysicalSize { width: info.width, height: info.height };
    let (delay, repaint) = app.draw(size, scale)?;
    let millis = delay.map_or(-1, |d| d.as_millis().min(i32::MAX as u128) as i64);
    if !repaint {
        return Ok(millis);
    }
    let frame = app.frame.as_ref().unwrap();
    let mut pixels = std::ptr::null_mut();
    // SAFETY: The mutable software bitmap belongs to this view and is only updated on the UI thread.
    if unsafe { AndroidBitmap_lockPixels(env, obj, &mut pixels) } != 0 {
        return Err("Cannot lock bitmap".into());
    }
    // SAFETY: The lock pins stride * height writable bytes through unlock, disjoint from the Rust framebuffer.
    unsafe {
        for (y, row) in frame.pixels.chunks_exact(size.width as usize * 4).enumerate() {
            std::ptr::copy_nonoverlapping(row.as_ptr(), pixels.cast::<u8>().add(y * info.stride as usize), row.len());
        }
        if AndroidBitmap_unlockPixels(env, obj) != 0 {
            return Err("Cannot unlock bitmap".into());
        }
    }
    Ok(millis)
}
