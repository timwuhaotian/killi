use std::cell::RefCell;
#[cfg(target_os = "macos")]
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
#[cfg(windows)]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
#[cfg(windows)]
use std::thread::{JoinHandle, park_timeout};
#[cfg(windows)]
use std::time::Duration;

#[derive(Default, Clone)]
pub struct Awake(Rc<RefCell<State>>);

#[derive(Default)]
struct State {
    holds: u32,
    pauses: u32,
    #[cfg(target_os = "macos")]
    child: Option<Child>,
    #[cfg(windows)]
    thread: Option<AwakeThread>,
}

pub struct Hold(Rc<RefCell<State>>);

pub struct Pause(Rc<RefCell<State>>);

impl Awake {
    pub fn hold(&self) -> Hold {
        self.0.borrow_mut().holds += 1;
        refresh(&self.0);
        Hold(self.0.clone())
    }

    pub fn pause(&self) -> Pause {
        self.0.borrow_mut().pauses += 1;
        refresh(&self.0);
        Pause(self.0.clone())
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.borrow_mut().holds -= 1;
        refresh(&self.0);
    }
}

impl Drop for Pause {
    fn drop(&mut self) {
        self.0.borrow_mut().pauses -= 1;
        refresh(&self.0);
    }
}

impl Drop for State {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        release(&mut self.child);
        #[cfg(windows)]
        self.thread.take();
    }
}

#[cfg(windows)]
struct AwakeThread {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

#[cfg(windows)]
impl AwakeThread {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            unsafe { SetThreadExecutionState(0x8000_0001) };
            while !stopped.load(Ordering::Acquire) {
                park_timeout(Duration::from_secs(30));
                if !stopped.load(Ordering::Acquire) {
                    unsafe { SetThreadExecutionState(0x8000_0001) };
                }
            }
            unsafe { SetThreadExecutionState(0x8000_0000) };
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

#[cfg(windows)]
impl Drop for AwakeThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    unsafe fn SetThreadExecutionState(flags: u32) -> u32;
}

fn refresh(_state: &RefCell<State>) {
    #[cfg(any(target_os = "macos", windows))]
    {
        #[allow(unused_mut)]
        let mut state = _state.borrow_mut();
        let wanted = state.holds > 0 && state.pauses == 0;
        #[cfg(windows)]
        if wanted && state.thread.is_none() {
            state.thread = Some(AwakeThread::start());
        } else if !wanted {
            state.thread.take();
        }
        #[cfg(target_os = "macos")]
        if wanted && state.child.is_none() {
            state.child = spawn();
        } else if !wanted {
            release(&mut state.child);
        }
    }
}

#[cfg(target_os = "macos")]
fn release(child: &mut Option<Child>) {
    if let Some(mut child) = child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(target_os = "macos")]
fn spawn() -> Option<Child> {
    if cfg!(test) {
        return None;
    }
    start()
}

#[cfg(target_os = "macos")]
fn start() -> Option<Child> {
    Command::new("/usr/bin/caffeinate")
        .args(["-i", "-w", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn spawns_nothing_under_tests() {
        let awake = Awake::default();
        let _hold = awake.hold();
        assert!(awake.0.borrow().child.is_none());
    }

    #[test]
    fn a_pause_lifts_the_hold_until_it_drops() {
        let awake = Awake::default();
        let wanted = |awake: &Awake| {
            let state = awake.0.borrow();
            state.holds > 0 && state.pauses == 0
        };
        let hold = awake.hold();
        assert!(wanted(&awake));
        let pause = awake.pause();
        assert!(!wanted(&awake));
        drop(pause);
        assert!(wanted(&awake));
        drop(hold);
        assert!(!wanted(&awake));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn caffeinate_lasts_until_released() {
        let mut child = start();
        let pid = child.as_ref().expect("caffeinate starts").id();
        assert!(child.as_mut().unwrap().try_wait().unwrap().is_none());
        release(&mut child);
        let alive = Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "released");
    }
}
