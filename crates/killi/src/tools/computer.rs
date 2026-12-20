use super::Output;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::ffi::{CStr, c_char};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(crate) struct Window {
    pid: i32,
    id: u32,
    bounds: [f64; 4],
}

struct Cancel(Arc<AtomicBool>);

impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

unsafe extern "C" {
    fn KilRun(
        json: *const u8,
        len: usize,
        window: *mut Window,
        cancelled: *const AtomicBool,
        result: *mut libc::c_void,
    );
}

#[unsafe(no_mangle)]
unsafe extern "C" fn KilCancelled(flag: *const AtomicBool) -> bool {
    unsafe { (*flag).load(Ordering::Acquire) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn KilResult(
    out: *mut Output,
    bytes: *const u8,
    len: usize,
    error: *const c_char,
) {
    let out = unsafe { &mut *out };
    if !error.is_null() {
        *out = Output::error(unsafe { CStr::from_ptr(error) }.to_string_lossy());
    } else if !bytes.is_null() && len > 0 {
        let mut url = String::with_capacity(24 + len.div_ceil(3) * 4);
        url.push_str("data:image/jpeg;base64,");
        STANDARD.encode_string(unsafe { std::slice::from_raw_parts(bytes, len) }, &mut url);
        *out =
            Output::ok("Window captured. Verify the result in the image.").brief("window captured");
        out.image = Some(url);
    }
}

pub(crate) fn app() -> Option<String> {
    std::env::var("KILLI_COMPUTER_APP")
        .ok()
        .filter(|s| valid_app(s))
}

pub(crate) fn valid_app(id: &str) -> bool {
    id.len() <= 128
        && id.contains('.')
        && id
            .split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

pub(crate) async fn run(args: &Value, previous: &mut Window, app: &str) -> Output {
    let window = std::mem::take(previous);
    if !args.is_object() || args["action"].as_str().is_none() || args.get("app").is_some() {
        return Output::error("Invalid computer arguments.");
    }
    if window.id == 0 && args["action"] != "screenshot" {
        return Output::error("Take a screenshot first.");
    }
    let mut request = args.clone();
    request["app"] = Value::String(app.into());
    let json = request.to_string();
    if json.chars().count() > 320
        || json
            .chars()
            .any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return Output::error(
            "Use short actions without directional controls so the user can review them.",
        );
    }
    let guard = Cancel(Arc::default());
    let flag = guard.0.clone();
    let task = tokio::task::spawn_blocking(move || {
        let lock = std::fs::File::open(crate::config::home()).map_err(|_| "Cannot lock desktop")?;
        lock.try_lock().map_err(|_| "Desktop busy or unavailable")?;
        Ok::<_, &str>(execute(&json, window, &flag))
    });
    match task.await {
        Ok(Ok((window, out))) => {
            if out.image.is_some() {
                *previous = window;
            }
            out
        }
        Ok(Err(reason)) => Output::error(reason),
        Err(_) => Output::error("Computer worker stopped."),
    }
}

fn execute(json: &str, mut window: Window, flag: &AtomicBool) -> (Window, Output) {
    let mut out = Output::error("Computer failed.");
    unsafe {
        KilRun(
            json.as_ptr(),
            json.len(),
            &mut window,
            flag,
            std::ptr::from_mut(&mut out).cast(),
        )
    };
    (window, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_caller_stops_the_native_worker_before_capture() {
        let flag = Arc::new(AtomicBool::new(false));
        drop(Cancel(flag.clone()));
        let (_, out) = execute(
            r#"{"action":"screenshot","app":"test.invalid"}"#,
            Window::default(),
            &flag,
        );
        assert!(out.is_error && out.image.is_none());
        assert!(
            out.text == "Cancelled" || out.text.contains("macOS 14"),
            "{}",
            out.text
        );
    }

    #[test]
    fn native_frame_is_copied_before_the_pool_drains() {
        let mut out = Output::error("no frame");
        let bytes = [0xff, 0xd8, 0xff];
        unsafe { KilResult(&mut out, bytes.as_ptr(), bytes.len(), std::ptr::null()) };
        assert_eq!(out.image.as_deref(), Some("data:image/jpeg;base64,/9j/"));
        assert!(!out.is_error);
    }
}
