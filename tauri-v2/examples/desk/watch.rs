use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use same_file::Handle;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

const RESCAN: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(1);

#[cfg(unix)]
fn directory(path: &Path) -> Option<Handle> {
    use rustix::fs::{open, Mode, OFlags};
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    Handle::from_file(fd.into()).ok()
}

#[cfg(not(unix))]
fn directory(path: &Path) -> Option<Handle> {
    let handle = Handle::from_path(path).ok()?;
    handle.as_file().metadata().ok()?.is_dir().then_some(handle)
}

#[derive(Default)]
struct Signals {
    dirty: AtomicBool,
    lost: AtomicBool,
}

impl Signals {
    fn record(&self, event: notify::Result<notify::Event>) {
        match event {
            Ok(e) if e.need_rescan() => self.lost.store(true, Ordering::Release),
            Err(_) => self.lost.store(true, Ordering::Release),
            Ok(e) if matches!(e.kind, EventKind::Access(_)) => return,
            _ => {}
        }
        self.dirty.store(true, Ordering::Release);
    }
}

struct Registration {
    _watcher: RecommendedWatcher,
    identity: Handle,
    signals: Arc<Signals>,
}

impl Registration {
    fn bind(parent: &Path) -> Option<Self> {
        let identity = directory(parent)?;
        let signals = Arc::new(Signals::default());
        let sink = signals.clone();
        let mut watcher = notify::recommended_watcher(move |event| sink.record(event)).ok()?;
        watcher.watch(parent, RecursiveMode::NonRecursive).ok()?;
        if directory(parent)? != identity {
            return None;
        }
        Some(Self {
            _watcher: watcher,
            identity,
            signals,
        })
    }

    fn healthy(&self, parent: &Path) -> bool {
        !self.signals.lost.load(Ordering::Acquire)
            && directory(parent).as_ref() == Some(&self.identity)
    }
}

pub struct Monitor {
    parent: PathBuf,
    registration: Option<Registration>,
    last: Instant,
    retry_at: Instant,
    delay: Duration,
}

impl Monitor {
    pub fn new(path: &Path) -> Self {
        let parent = path.parent().unwrap_or(Path::new("")).to_owned();
        let now = Instant::now();
        Self {
            registration: Registration::bind(&parent),
            parent,
            last: now,
            retry_at: now + RETRY,
            delay: RETRY,
        }
    }

    pub fn native(&self) -> bool {
        self.registration
            .as_ref()
            .is_some_and(|r| !r.signals.lost.load(Ordering::Acquire))
    }

    fn refresh(&mut self, now: Instant) -> bool {
        if let Some(r) = &self.registration {
            if r.healthy(&self.parent) {
                return r.signals.dirty.swap(false, Ordering::AcqRel);
            }
            // Drop old callbacks and handles before trying a new registration.
            self.registration = None;
            self.retry_at = now + RETRY;
            self.delay = RETRY;
            return true;
        }
        if now < self.retry_at {
            return false;
        }
        self.registration = Registration::bind(&self.parent);
        self.delay = (self.delay * 2).min(Duration::from_secs(30));
        self.retry_at = now + self.delay;
        self.registration.is_some()
    }

    pub fn due(&mut self) -> bool {
        let now = Instant::now();
        if self.refresh(now) || now.duration_since(self.last) >= RESCAN {
            self.last = now;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn coalesces_events_and_rescans_after_timeout() {
        let root = tempfile::tempdir().unwrap();
        let mut m = Monitor::new(&root.path().join("a.md"));
        let signals = m.registration.as_ref().unwrap().signals.clone();
        signals.dirty.store(true, Ordering::Release);
        signals.dirty.store(true, Ordering::Release);
        assert!(m.due());
        assert!(!m.due());
        m.last -= Duration::from_secs(6);
        assert!(m.due());
    }

    #[test]
    fn error_degrades_then_rebinds_without_old_callbacks() {
        let root = tempfile::tempdir().unwrap();
        let mut m = Monitor::new(&root.path().join("a.md"));
        let old = m.registration.as_ref().unwrap().signals.clone();
        old.record(Err(notify::Error::generic("lost")));
        assert!(!m.native());
        assert!(m.due());
        assert!(!m.native());
        m.retry_at = Instant::now();
        assert!(m.due());
        old.record(Err(notify::Error::generic("stale")));
        assert!(m.native());
    }

    #[test]
    fn missing_parent_backs_off_and_recovers() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("notes");
        let mut m = Monitor::new(&parent.join("a.md"));
        for _ in 0..8 {
            m.retry_at = Instant::now();
            m.due();
            assert!(!m.native());
        }
        assert_eq!(m.delay, Duration::from_secs(30));
        fs::create_dir(parent).unwrap();
        assert!(!m.native());
        m.retry_at = Instant::now();
        assert!(m.due());
        assert!(m.native());
    }

    #[cfg(target_os = "linux")]
    fn await_event(m: &mut Monitor) {
        for _ in 0..100 {
            if m.due() && m.native() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no native filesystem notification");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn detects_sibling_replacement_on_linux() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("active.md");
        fs::write(&path, "a").unwrap();
        let mut m = Monitor::new(&path);
        assert!(m.native());
        crate::files::replace(&path, Some(b"a"), b"b").unwrap();
        await_event(&mut m);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn observes_changes_after_parent_replacement() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("current");
        fs::create_dir(&parent).unwrap();
        let path = parent.join("note.md");
        let mut m = Monitor::new(&path);
        assert!(m.native());
        fs::rename(&parent, root.path().join("previous")).unwrap();
        fs::create_dir(&parent).unwrap();
        assert!(m.due());
        assert!(!m.native());
        m.retry_at = Instant::now();
        assert!(m.due());
        assert!(m.native());
        fs::write(&path, "b").unwrap();
        await_event(&mut m);
        fs::write(&path, "c").unwrap();
        await_event(&mut m);
    }
}
