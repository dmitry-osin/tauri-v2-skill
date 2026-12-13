use crate::{files, store::Frame};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const HOTKEY: &str = "CommandOrControl+Shift+F9";

#[derive(Default)]
pub struct Inbox {
    paths: VecDeque<PathBuf>,
    actions: VecDeque<(u32, &'static str)>,
    serial: u32,
    issued: Option<u32>,
    dialog: bool,
}

impl Inbox {
    pub fn file(&mut self, path: PathBuf) {
        if self.paths.len() < 12 && !self.paths.contains(&path) && files::markdown(&path) {
            self.paths.push_back(path);
        }
    }

    pub fn action(&mut self, action: &'static str) {
        if action == "close" {
            // Retain a pending close ID, but supersede any intervening commands.
            self.actions.retain(|(_, name)| *name == "close");
        }
        let file_action = matches!(action, "save" | "saveAs" | "open" | "new");
        if self.dialog && file_action {
            return;
        }
        // A completed picker may still be waiting for its delivery acknowledgement.
        let issued = self.issued.filter(|_| file_action);
        if self
            .actions
            .iter()
            .any(|(id, name)| *name == action && Some(*id) != issued)
        {
            return;
        }
        if self.actions.len() >= 12 {
            return;
        }
        self.serial = self.serial.wrapping_add(1).max(1);
        self.actions.push_back((self.serial, action));
    }

    fn begin_dialog(&mut self, menu: Option<u32>) -> crate::ResultCode<()> {
        if let Some(id) = menu {
            if !self.current(id) {
                return Err("cancelled");
            }
            // Coalesce a second click made before the first dialog even appeared.
            let name = self.actions[0].1;
            self.actions
                .retain(|&(n, action)| n == id || action != name);
        }
        self.dialog = true;
        Ok(())
    }

    // Invalidate old menu intents without consuming a delivery or an incoming path.
    pub fn document_changed(&mut self) {
        for (_, name) in &mut self.actions {
            if matches!(*name, "save" | "saveAs" | "new" | "open") {
                *name = "document-changed";
            }
        }
    }

    // A reply already in transit can outlive the action that produced it.
    pub fn current(&self, id: u32) -> bool {
        matches!(self.actions.front(), Some((n, "save" | "saveAs" | "open" | "new")) if *n == id)
    }

    // Polling consumes a matching delivery. Close separately supersedes older actions.
    pub fn poll(&mut self, ack: Option<u32>) -> (Option<&'static str>, Option<u32>) {
        if self.actions.front().is_some_and(|(id, _)| Some(*id) == ack) {
            self.actions.pop_front();
        }
        self.issued = self.actions.front().map(|(id, _)| *id);
        if let Some(&(id, name)) = self.actions.front() {
            return (Some(name), Some(id));
        }
        ((!self.paths.is_empty()).then_some("incoming"), None)
    }

    pub fn take_path(&mut self) -> Option<PathBuf> {
        self.paths.pop_front()
    }
}

#[derive(Default)]
pub struct Shell {
    pub inbox: Mutex<Inbox>,
    pub approved: AtomicBool,
    pub busy: AtomicBool,
    pub shortcut: AtomicBool,
    switching: AtomicBool,
    held: AtomicBool,
    pub available: AtomicBool,
}

pub struct DialogGuard<'a>(&'a Mutex<Inbox>);

impl Drop for DialogGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut inbox) = self.0.lock() {
            inbox.dialog = false;
        }
    }
}

impl Shell {
    pub fn dialog(&self, menu: Option<u32>) -> crate::ResultCode<DialogGuard<'_>> {
        self.inbox.lock().map_err(|_| "state")?.begin_dialog(menu)?;
        Ok(DialogGuard(&self.inbox))
    }
}

fn reveal(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window
            .unminimize()
            .and_then(|_| window.show())
            .and_then(|_| window.set_focus());
    }
}

pub fn arguments<I, S>(shell: &Shell, args: I, cwd: &Path)
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    if let Ok(mut q) = shell.inbox.lock() {
        for arg in args.into_iter().skip(1).take(12) {
            if let Some(path) = files::incoming(arg.as_ref(), cwd) {
                q.file(path);
            }
        }
    }
}

pub fn forwarded(app: &AppHandle, args: Vec<String>, cwd: String) {
    arguments(&app.state::<Shell>(), args, Path::new(&cwd));
    reveal(app);
}

pub fn enqueue(app: &AppHandle, id: &'static str) {
    if let Ok(mut q) = app.state::<Shell>().inbox.lock() {
        q.action(id);
    }
    reveal(app);
}

fn hotkey(app: &AppHandle) {
    let state = app.state::<Shell>();
    if !state.available.load(Ordering::Acquire) || state.switching.swap(true, Ordering::AcqRel) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let shell = handle.state::<Shell>();
        let active = shell.shortcut.load(Ordering::Acquire);
        let manager = handle.global_shortcut();
        let change = if active {
            manager.unregister(HOTKEY)
        } else {
            manager.on_shortcut(HOTKEY, |app, _, event| {
                let pressed = event.state == ShortcutState::Pressed;
                let held = app.state::<Shell>().held.swap(pressed, Ordering::AcqRel);
                if pressed && !held {
                    reveal(app);
                }
            })
        };
        if change.is_ok() {
            shell.held.store(false, Ordering::Release);
            shell.shortcut.store(!active, Ordering::Release);
        } else {
            enqueue(&handle, "hotkey-error");
        }
        shell.switching.store(false, Ordering::Release);
    });
}

fn handle(app: &AppHandle, id: &str) {
    match id {
        "desk-open" => enqueue(app, "open"),
        "desk-new" => enqueue(app, "new"),
        "desk-save" => enqueue(app, "save"),
        "desk-copy" => enqueue(app, "saveAs"),
        "desk-close" => enqueue(app, "close"),
        "desk-emergency" => crate::emergency_exit(app),
        "desk-show" => reveal(app),
        "desk-hotkey" => hotkey(app),
        _ => {}
    }
}

pub fn install(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
    use tauri::tray::TrayIconBuilder;
    let shortcut_ready = app
        .handle()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .is_ok();
    app.state::<Shell>()
        .available
        .store(shortcut_ready, Ordering::Release);
    let mut group = SubmenuBuilder::new(app, "File");
    let items = [
        ("desk-new", "New", "CmdOrCtrl+N"),
        ("desk-open", "Open…", "CmdOrCtrl+O"),
        ("desk-save", "Save", "CmdOrCtrl+S"),
        ("desk-copy", "Save As…", "CmdOrCtrl+Shift+S"),
        ("desk-close", "Quit", "CmdOrCtrl+Q"),
    ];
    for (id, text, key) in items {
        group = group.item(
            &MenuItemBuilder::with_id(id, text)
                .accelerator(key)
                .build(app)?,
        );
    }
    let hot = MenuItemBuilder::with_id("desk-hotkey", "Global shortcut — Ctrl/Cmd+Shift+F9")
        .enabled(shortcut_ready)
        .build(app)?;
    let menu = MenuBuilder::new(app)
        .item(
            &group
                .separator()
                .item(&hot)
                .separator()
                .text("desk-emergency", "Quit if the window is unresponsive…")
                .build()?,
        )
        .item(
            &SubmenuBuilder::new(app, "Edit")
                .undo()
                .redo()
                .separator()
                .cut()
                .copy()
                .paste()
                .select_all()
                .build()?,
        )
        .build()?;
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| handle(app, event.id.as_ref()));
    let tray_menu = MenuBuilder::new(app)
        .text("desk-show", "Show window")
        .text("desk-open", "Open file…")
        .text("desk-close", "Quit")
        .build()?;
    if let Some(icon) = app.default_window_icon() {
        if TrayIconBuilder::new()
            .icon(icon.clone())
            .menu(&tray_menu)
            .build(app)
            .is_err()
        {
            eprintln!("Tray unavailable");
        }
    }
    Ok(())
}

pub fn capture<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Option<Frame> {
    if window.is_minimized().ok()? || window.is_maximized().ok()? || window.is_fullscreen().ok()? {
        return None;
    }
    let p = window.outer_position().ok()?;
    let size = window
        .inner_size()
        .ok()?
        .to_logical::<u32>(window.scale_factor().ok()?);
    Some(Frame {
        x: p.x,
        y: p.y,
        width: size.width,
        height: size.height,
    })
}

fn fit(frame: Frame, area: Frame, scale: f64) -> Option<Frame> {
    if !scale.is_finite() || !(0.5..=8.0).contains(&scale) {
        return None;
    }
    let x = i64::from(frame.x) - i64::from(area.x);
    let y = i64::from(frame.y) - i64::from(area.y);
    if x < 0 || y < 0 || x + 96 > i64::from(area.width) || y + 48 > i64::from(area.height) {
        return None;
    }
    let max_w = (area.width.saturating_sub(32) as f64 / scale) as u32;
    let max_h = (area.height.saturating_sub(96) as f64 / scale) as u32;
    if max_w < 490 || max_h < 380 {
        return None;
    }
    let width = frame.width.clamp(490, max_w);
    let height = frame.height.clamp(380, max_h);
    let dx = (area.width as f64 - f64::from(width) * scale - 32.0).max(0.0) as i32;
    let dy = (area.height as f64 - f64::from(height) * scale - 96.0).max(0.0) as i32;
    Some(Frame {
        x: frame.x.min(area.x.saturating_add(dx)),
        y: frame.y.min(area.y.saturating_add(dy)),
        width,
        height,
    })
}

pub fn restore(window: &WebviewWindow, frame: Frame) {
    let Ok(monitors) = window.available_monitors() else {
        return;
    };
    let mut fallback = None;
    for m in monitors {
        let r = m.work_area();
        let area = Frame {
            x: r.position.x,
            y: r.position.y,
            width: r.size.width,
            height: r.size.height,
        };
        if fallback.is_none() {
            fallback = fit(
                Frame {
                    x: area.x,
                    y: area.y,
                    ..frame
                },
                area,
                m.scale_factor(),
            );
        }
        if let Some(f) = fit(frame, area, m.scale_factor()) {
            let _ = window.set_position(PhysicalPosition::new(f.x, f.y));
            let _ = window.set_size(LogicalSize::new(f.width, f.height));
            return;
        }
    }
    if let Some(f) = fallback {
        let _ = window.set_position(PhysicalPosition::new(f.x, f.y));
        let _ = window.set_size(LogicalSize::new(f.width, f.height));
    }
    let _ = window.center();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpi_negative_coordinates_and_unplugged_monitor() {
        let area = Frame {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let saved = Frame {
            x: -1680,
            y: 50,
            width: 1440,
            height: 950,
        };
        let fitted = fit(saved, area, 2.0).unwrap();
        assert_eq!(fitted.width, 944);
        assert!(fitted.x < 0 && fitted.height < 600);
        assert!(fit(saved, Frame { x: 0, ..area }, 1.0).is_none());
        assert!(fit(saved, area, f64::NAN).is_none());
    }
    #[test]
    fn duplicate_paths_are_coalesced_and_close_has_priority() {
        let shell = Shell::default();
        let dir = tempfile::tempdir().unwrap();
        arguments(&shell, ["editor", "one.md", "one.md", "two.md"], dir.path());
        let mut q = shell.inbox.lock().unwrap();
        q.action("save");
        q.action("close");
        let (action, id) = q.poll(None);
        assert_eq!(action, Some("close"));
        assert_eq!(q.poll(id), (Some("incoming"), None));
        assert_eq!(q.take_path(), Some(dir.path().join("one.md")));
        assert_eq!(q.take_path(), Some(dir.path().join("two.md")));
        assert_eq!(q.poll(None), (None, None));
    }

    #[test]
    fn lost_poll_preserves_close_until_matching_ack() {
        let mut q = Inbox::default();
        q.action("save");
        let (_, old) = q.poll(None);
        q.action("close");
        let close = q.poll(old);
        assert_eq!(close.0, Some("close"));
        assert_ne!(close.1, old);
        q.action("close");
        assert_eq!(q.poll(None), close);
        assert_eq!(q.poll(old), close);
        assert_eq!(q.poll(close.1), (None, None));
        q.action("close");
        let later = q.poll(close.1);
        assert_eq!(later.0, Some("close"));
        assert_ne!(later.1, close.1);
    }

    #[test]
    fn cancelled_picker_accepts_one_new_command_before_ack() {
        for action in ["open", "saveAs", "new"] {
            let shell = Shell::default();
            let enqueue = || shell.inbox.lock().unwrap().action(action);
            enqueue();
            let first = shell.inbox.lock().unwrap().poll(None);
            let guard = shell.dialog(first.1).unwrap();
            enqueue();
            drop(guard);
            enqueue();
            enqueue();
            let mut queue = shell.inbox.lock().unwrap();
            let next = queue.poll(first.1);
            assert_eq!(next.0, Some(action));
            assert_ne!(next.1, first.1);
            assert_eq!(queue.poll(first.1), next);
            assert_eq!(queue.poll(next.1), (None, None));
        }
    }

    #[test]
    fn pending_and_modal_clicks_cannot_replay_a_dialog() {
        for action in ["open", "saveAs", "new"] {
            let shell = Shell::default();
            let enqueue = || shell.inbox.lock().unwrap().action(action);
            enqueue();
            let first = shell.inbox.lock().unwrap().poll(None);
            enqueue();
            let guard = shell.dialog(first.1).unwrap();
            enqueue();
            drop(guard);
            assert_eq!(shell.inbox.lock().unwrap().poll(first.1), (None, None));
        }
    }

    #[test]
    fn quit_supersedes_even_a_guarded_picker() {
        let shell = Shell::default();
        shell.inbox.lock().unwrap().action("open");
        let first = shell.inbox.lock().unwrap().poll(None);
        let guard = shell.dialog(first.1).unwrap();
        shell.inbox.lock().unwrap().action("close");
        drop(guard);
        assert!(matches!(shell.dialog(first.1), Err("cancelled")));
        assert_eq!(shell.inbox.lock().unwrap().poll(first.1).0, Some("close"));
    }

    #[test]
    fn replayed_ack_does_not_consume_next_command() {
        let mut q = Inbox::default();
        q.action("save");
        q.action("wrap");
        let first = q.poll(None);
        assert_eq!(first, q.poll(None));
        let next = q.poll(first.1);
        assert_eq!(next.0, Some("wrap"));
        assert_eq!(q.poll(first.1), next);
        assert_eq!(q.poll(next.1), (None, None));
    }

    #[test]
    fn queued_saves_do_not_follow_a_document_switch() {
        let mut q = Inbox::default();
        q.action("save");
        q.action("saveAs");
        let old = q.poll(None);
        q.document_changed();
        assert_eq!(q.poll(None), (Some("document-changed"), old.1));
        let copy = q.poll(old.1);
        assert_eq!(copy.0, Some("document-changed"));
        q.action("save");
        assert_eq!(q.poll(copy.1).0, Some("save"));
    }

    #[test]
    fn old_switch_requests_keep_their_delivery_but_cannot_change_the_new_document() {
        for (first, second) in [("open", "new"), ("new", "open")] {
            let mut q = Inbox::default();
            q.action(first);
            q.action(second);
            let (action, ack) = q.poll(None);
            assert_eq!(action, Some(first));
            q.document_changed();
            let next = q.poll(ack);
            assert_eq!(next.0, Some("document-changed"));
            assert_ne!(next.1, ack);
            assert_eq!(q.poll(ack), next);
            assert_eq!(q.poll(next.1), (None, None));
        }
    }

    #[test]
    fn incoming_and_fresh_clicks_survive_switching() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("incoming.md");
        let mut q = Inbox::default();
        q.file(path.clone());
        q.action("open");
        q.document_changed();
        q.action("open");
        let stale = q.poll(None);
        assert_eq!(stale.0, Some("document-changed"));
        let fresh = q.poll(stale.1);
        assert_eq!(fresh.0, Some("open"));
        assert_eq!(q.poll(fresh.1), (Some("incoming"), None));
        assert_eq!(q.take_path(), Some(path));
    }

    #[test]
    fn repeated_exit_keeps_its_id_and_drops_intervening_actions() {
        for action in ["save", "new", "open", "saveAs"] {
            let mut q = Inbox::default();
            q.action("close");
            let first = q.poll(None);
            q.action(action);
            q.action("close");
            q.action("wrap");
            assert_eq!(q.poll(None), first);
            let fresh = q.poll(first.1);
            assert_eq!(fresh.0, Some("wrap"));
            assert_eq!(q.poll(fresh.1), (None, None));
        }
    }

    #[test]
    fn in_flight_command_is_invalid_after_quit_or_document_change() {
        for action in ["save", "saveAs", "open", "new"] {
            let mut queue = Inbox::default();
            queue.action(action);
            let id = queue.poll(None).1.unwrap();
            assert!(queue.current(id));
            queue.action("close");
            assert!(!queue.current(id));
            let close = queue.poll(Some(id));
            assert_eq!(close.0, Some("close"));
            queue.action(action);
            let fresh = queue.poll(close.1).1.unwrap();
            assert!(queue.current(fresh));
            queue.document_changed();
            assert!(!queue.current(fresh));
        }
    }
    fn save_again(ack_first: bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.md");
        std::fs::write(&path, "A").unwrap();
        let mut e =
            crate::editor::Editor::new(crate::store::Store::open(dir.path()).unwrap()).unwrap();
        let mut q = Inbox::default();
        let initial = e.open(e.view().stamp, Some(path.clone())).unwrap();
        q.action("save");
        let (name, id) = q.poll(None);
        assert_eq!(name, Some("save"));
        assert!(q.current(id.unwrap()));
        let saved = e
            .save_current(initial.stamp, None, Some("B".into()))
            .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "B");
        if ack_first {
            q.poll(id);
        }
        let edited = e.commit(saved.stamp, "C".into()).unwrap();
        q.action("save");
        let (second, other) = q.poll(id);
        if second == Some("save") && other != id && q.current(other.unwrap()) {
            e.save_current(edited, None, None).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "C");
    }
    #[test]
    fn menu_save_after_ack() {
        save_again(true);
    }
    #[test]
    fn menu_save_before_ack() {
        save_again(false);
    }
    #[test]
    fn menu_repeated_before_dispatch() {
        let mut q = Inbox::default();
        q.action("save");
        q.action("save");
        let (_, id) = q.poll(None);
        assert!(id.is_some());
        assert_eq!(q.poll(id), (None, None));
    }

    #[test]
    fn issued_save_has_only_one_waiting_successor() {
        let mut q = Inbox::default();
        q.action("save");
        let first = q.poll(None);
        q.action("save");
        q.action("save");
        assert_eq!(q.poll(None), first);
        let second = q.poll(first.1);
        assert_eq!(second.0, Some("save"));
        assert_ne!(second.1, first.1);
        assert_eq!(q.poll(first.1), second);
        assert_eq!(q.poll(second.1), (None, None));
    }

    #[test]
    fn waiting_save_cannot_survive_quit_or_target_another_document() {
        for quit in [true, false] {
            let mut q = Inbox::default();
            q.action("save");
            let first = q.poll(None);
            q.action("save");
            let expected = if quit {
                q.action("close");
                "close"
            } else {
                q.document_changed();
                "document-changed"
            };
            let next = q.poll(first.1);
            assert_eq!(next.0, Some(expected));
            assert_ne!(next.1, first.1);
            assert_eq!(q.poll(next.1), (None, None));
        }
    }
}
