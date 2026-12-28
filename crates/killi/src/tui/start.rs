use super::*;
pub(super) use crate::crash::crash_line;

pub(super) fn wants_fullscreen(setting: Option<bool>, terminal: &str) -> bool {
    setting.unwrap_or(terminal == "kil")
}

#[cfg(unix)]
pub(super) fn query_ground() -> Option<Ground> {
    use std::io::{IsTerminal, Read};
    if !std::io::stdin().is_terminal() || !stdout().is_terminal() {
        return None;
    }
    terminal::enable_raw_mode().ok()?;
    let answer = (|| {
        let mut out = stdout();
        write!(out, "\x1b]11;?\x1b\\\x1b]10;?\x1b\\").ok()?;
        out.flush().ok()?;
        let mut reply = Vec::new();
        let mut limit = Instant::now() + Duration::from_millis(200);
        let mut waited_for_foreground = false;
        loop {
            let left = limit.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let mut poll = libc::pollfd {
                fd: libc::STDIN_FILENO,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `poll` points at one pollfd that lives for the whole call.
            if unsafe { libc::poll(&mut poll, 1, left.as_millis() as i32) } <= 0 {
                break;
            }
            let mut bytes = [0u8; 64];
            let n = std::io::stdin().lock().read(&mut bytes).ok()?;
            if n == 0 {
                break;
            }
            reply.extend_from_slice(&bytes[..n]);
            let seen = String::from_utf8_lossy(&reply);
            if parse_background(&seen).is_some() {
                if parse_foreground(&seen).is_some() {
                    break;
                }
                if !std::mem::replace(&mut waited_for_foreground, true) {
                    limit = limit.min(Instant::now() + Duration::from_millis(40));
                }
            }
        }
        parse_ground(&String::from_utf8_lossy(&reply))
    })();
    let _ = terminal::disable_raw_mode();
    answer
}

#[cfg(windows)]
pub(super) fn query_ground() -> Option<Ground> {
    None
}

#[cfg(any(unix, test))]
pub(super) fn parse_ground(reply: &str) -> Option<Ground> {
    Some(Ground {
        background: parse_background(reply)?,
        foreground: parse_foreground(reply),
    })
}

#[cfg(any(unix, test))]
pub(super) fn parse_background(reply: &str) -> Option<(u8, u8, u8)> {
    parse_osc_color(reply, 11)
}

#[cfg(any(unix, test))]
pub(super) fn parse_foreground(reply: &str) -> Option<(u8, u8, u8)> {
    parse_osc_color(reply, 10)
}

#[cfg(any(unix, test))]
fn parse_osc_color(reply: &str, code: u8) -> Option<(u8, u8, u8)> {
    let marker = format!("\x1b]{code};");
    let start = reply.find(&marker)? + marker.len();
    let body = reply[start..].strip_prefix("rgb:")?;
    let end = body.find(['\x07', '\x1b'])?;
    let channel = |hex: &str| {
        let value = u32::from_str_radix(hex, 16).ok()?;
        Some(match hex.len() {
            1 => (value * 17) as u8,
            n @ 2..=4 => (value >> (4 * (n - 2))) as u8,
            _ => return None,
        })
    };
    let mut channels = body[..end].split('/').map(channel);
    let (r, g, b) = (channels.next()??, channels.next()??, channels.next()??);
    Some((r, g, b))
}

static TITLE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub(super) fn set_title(text: &str) {
    if cfg!(test) {
        return;
    }
    let mut last = TITLE.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_deref() == Some(text) {
        return;
    }
    *last = Some(text.to_string());
    let text: String = text
        .chars()
        .filter(|c| !matches!(c, '\u{1b}' | '\u{7}' | '\n' | '\r'))
        .collect();
    let mut out = stdout();
    let _ = write!(out, "\x1b]0;{text}\x07");
    let _ = out.flush();
}

#[cfg(unix)]
pub(super) fn terminal_gone(fd: libc::c_int) -> bool {
    if fd < 0 {
        return true;
    }
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLHUP,
        revents: 0,
    };
    // SAFETY: `poll` points at one pollfd that lives for the whole call.
    if unsafe { libc::poll(&mut poll, 1, 0) } < 0 {
        return true;
    }

    (poll.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0
}

#[cfg(windows)]
pub(super) fn terminal_gone(_fd: libc::c_int) -> bool {
    false
}

#[cfg(unix)]
pub(super) fn resume_command(log: &Path) -> String {
    let path = log.to_string_lossy();
    let plain = path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-@+:,=".contains(c));
    if plain {
        format!("killi -r {path}")
    } else {
        format!("killi -r '{}'", path.replace('\'', r"'\''"))
    }
}

#[cfg(windows)]
pub(super) fn resume_command(log: &Path) -> String {
    let path = log.to_string_lossy();
    let plain = path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || r"\/._-@+:,=".contains(c));
    if plain {
        format!("killi -r {path}")
    } else {
        format!("killi -r \"{path}\"")
    }
}

pub(super) struct TerminalGuard;

pub(super) static ENHANCED: AtomicBool = AtomicBool::new(false);

static FULLSCREEN: AtomicBool = AtomicBool::new(false);

pub(super) static CURSOR_ROW: AtomicUsize = AtomicUsize::new(0);

pub(super) static RESUMED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
static SAVED_STDERR: AtomicI32 = AtomicI32::new(-1);

#[cfg(unix)]
static SUSPEND_PIPE: AtomicI32 = AtomicI32::new(-1);

static MARK_MOUSE: AtomicBool = AtomicBool::new(false);

pub(super) fn mark_mouse(shown: bool) {
    if FULLSCREEN.load(Ordering::Relaxed) {
        MARK_MOUSE.store(false, Ordering::Relaxed);
        return;
    }
    if MARK_MOUSE.swap(shown, Ordering::Relaxed) == shown {
        return;
    }
    if cfg!(test) {
        return;
    }
    let mut out = stdout();
    let _ = write!(
        out,
        "{}",
        if shown {
            "\x1b[?1002h\x1b[?1006h"
        } else {
            "\x1b[?1006l\x1b[?1002l"
        }
    );
    let _ = out.flush();
}

static RESUMED_NOTIFY: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub(super) async fn resumed() {
    RESUMED_NOTIFY.notified().await;
}

impl TerminalGuard {
    pub(super) fn enter(fullscreen: bool) -> Result<Self> {
        terminal::enable_raw_mode()?;
        let enhanced = terminal::supports_keyboard_enhancement().unwrap_or(false);
        take_terminal(fullscreen, enhanced)?;
        install_crash_hook();
        #[cfg(unix)]
        suspend_cleanly();
        Ok(Self)
    }
}

pub(super) fn take_terminal(fullscreen: bool, enhanced: bool) -> Result<()> {
    terminal::enable_raw_mode()?;
    quiet_stderr();
    let mut out = stdout();
    execute!(out, EnableBracketedPaste)?;
    if enhanced {
        execute!(
            out,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        ENHANCED.store(true, Ordering::Relaxed);
    }
    if fullscreen {
        execute!(
            out,
            EnterAlternateScreen,
            Clear(ClearType::All),
            MoveTo(0, 0)
        )?;
        write!(out, "\x1b[?1002h\x1b[?1006h")?;
        out.flush()?;
        FULLSCREEN.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[cfg(unix)]
extern "C" fn on_suspend_signal(_: libc::c_int) {
    let fd = SUSPEND_PIPE.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: a one-byte write to a pipe this process opened; async-signal-safe.
        unsafe { libc::write(fd, [0u8].as_ptr().cast(), 1) };
    }
}

#[cfg(unix)]
fn suspend_cleanly() {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: pipe fills the two descriptors; fcntl acts on one this function owns.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    let [reader, writer] = fds;
    // SAFETY: as above.
    unsafe { libc::fcntl(writer, libc::F_SETFL, libc::O_NONBLOCK) };
    SUSPEND_PIPE.store(writer, Ordering::Relaxed);
    // SAFETY: a zeroed sigaction is valid; the handler only writes a byte to the pipe, and

    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_suspend_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(libc::SIGTSTP, &action, std::ptr::null_mut());

        let mut ignore: libc::sigaction = std::mem::zeroed();
        ignore.sa_sigaction = libc::SIG_IGN;
        libc::sigemptyset(&mut ignore.sa_mask);
        libc::sigaction(libc::SIGTTOU, &ignore, std::ptr::null_mut());
    }
    std::thread::spawn(move || {
        // SAFETY: the set holds only SIGTSTP, so its handler runs on the main thread, not here.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGTSTP);
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
        let mut bytes = [0u8; 16];
        // SAFETY: reads into a buffer of the given length.
        let mut read = || unsafe { libc::read(reader, bytes.as_mut_ptr().cast(), bytes.len()) };
        loop {
            let n = read();
            if n == 0
                || (n < 0
                    && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted)
            {
                return;
            }
            if n < 0 {
                continue;
            }
            let taken = terminal::is_raw_mode_enabled().unwrap_or(false);
            let (fullscreen, enhanced) = (
                FULLSCREEN.load(Ordering::Relaxed),
                ENHANCED.load(Ordering::Relaxed),
            );
            if taken && !fullscreen {
                let mut out = stdout();
                let row = CURSOR_ROW.load(Ordering::Relaxed);
                if row > 0 {
                    let _ = queue!(out, MoveUp(row as u16));
                }
                let _ = execute!(out, MoveToColumn(0), Clear(ClearType::FromCursorDown));
            }
            restore_terminal();
            // SAFETY: stops this process; the shell continues it with `fg`.
            unsafe { libc::kill(libc::getpid(), libc::SIGSTOP) };

            loop {
                let mut poll = libc::pollfd {
                    fd: reader,
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: `poll` points at one pollfd that lives for the whole call.
                if unsafe { libc::poll(&mut poll, 1, 0) } <= 0 || read() <= 0 {
                    break;
                }
            }
            if taken {
                let _ = take_terminal(fullscreen, enhanced);
                RESUMED.store(true, Ordering::Relaxed);

                RESUMED_NOTIFY.notify_one();
            }
        }
    });
}

pub(super) fn leave_fullscreen(out: &mut impl Write) {
    if FULLSCREEN.swap(false, Ordering::Relaxed) {
        let _ = write!(out, "\x1b[?1006l\x1b[?1002l");
        let _ = execute!(out, LeaveAlternateScreen);
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

pub fn install_crash_hook() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        crate::tools::kill_all();
        crate::live::leave();
        crate::crash::append_record(|ts| crash_line(&panic_message(info), ts));
        restore_terminal();
        report(info);
    }));
}

fn panic_message(info: &std::panic::PanicHookInfo) -> String {
    let message = if let Some(text) = info.payload().downcast_ref::<&str>() {
        text.to_string()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        return info.to_string();
    };
    located(message, info.location())
}

pub(super) fn located(message: String, at: Option<&std::panic::Location>) -> String {
    match at {
        Some(at) => format!("{message} (at {}:{}:{})", at.file(), at.line(), at.column()),
        None => message,
    }
}

pub fn restore_terminal() {
    restore_stderr();
    if !terminal::is_raw_mode_enabled().unwrap_or(false) {
        return;
    }
    let mut out = stdout();
    leave_fullscreen(&mut out);
    if MARK_MOUSE.swap(false, Ordering::Relaxed) {
        let _ = write!(out, "\x1b[?1006l\x1b[?1002l");
    }
    if ENHANCED.swap(false, Ordering::Relaxed) {
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(out, DisableBracketedPaste, Show);
    let _ = terminal::disable_raw_mode();
    let _ = writeln!(out);
}

#[cfg(unix)]
fn quiet_stderr() {
    use std::io::IsTerminal;
    if SAVED_STDERR.load(Ordering::Relaxed) >= 0 || !std::io::stderr().is_terminal() {
        return;
    }
    // SAFETY: dup, open, dup2 and close act on descriptors this process owns.
    unsafe {
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
        if null < 0 {
            return;
        }
        let saved = libc::fcntl(libc::STDERR_FILENO, libc::F_DUPFD_CLOEXEC, 3);
        if saved >= 0 && libc::dup2(null, libc::STDERR_FILENO) >= 0 {
            SAVED_STDERR.store(saved, Ordering::Relaxed);
        } else if saved >= 0 {
            libc::close(saved);
        }
        libc::close(null);
    }
}

#[cfg(windows)]
fn quiet_stderr() {}

#[cfg(unix)]
fn restore_stderr() {
    let saved = SAVED_STDERR.swap(-1, Ordering::Relaxed);
    if saved >= 0 {
        // SAFETY: `saved` is the duplicate `quiet_stderr` made and nothing else closes.
        unsafe {
            libc::dup2(saved, libc::STDERR_FILENO);
            libc::close(saved);
        }
    }
}

#[cfg(windows)]
fn restore_stderr() {}
