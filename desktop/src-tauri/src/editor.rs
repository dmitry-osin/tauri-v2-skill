use crate::{
    files::{self, Format},
    store::{Event, Store},
    watch::Monitor,
    ResultCode,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Copy, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stamp {
    pub id: u32,
    pub revision: u32,
}

#[derive(Serialize)]
pub struct View {
    pub stamp: Stamp,
    pub name: String,
    pub text: String,
    pub dirty: bool,
    pub recovered: bool,
    pub wrap: bool,
    pub wrap_revision: u32,
    pub external: bool,
    pub native: bool,
    pub recovery_pending: bool,
    pub degraded: bool,
    pub frame_invalid: bool,
    pub format_conflict: bool,
    pub needs_picker: bool,
    pub retired: Option<Stamp>,
    pub volatile: bool,
    pub picker: u32,
    pub chosen: bool,
    pub operation: Option<[u32; 4]>,
}

#[derive(Default)]
struct Note {
    stamp: Stamp,
    path: Option<PathBuf>,
    base: Vec<u8>,
    format: Format,
    text: String,
    dirty: bool,
    recovered: bool,
    external: bool,
    monitor: Option<Monitor>,
    recovery_pending: bool,
}

struct Destination {
    operation: [u32; 4],
    stamp: Stamp,
    export: bool,
    path: PathBuf,
    chosen: std::time::Instant,
}

pub struct Editor {
    destination: Option<Destination>,
    picker: u32,
    pub store: Store,
    note: Note,
    wrap: bool,
    pub wrap_revision: u32,
    pub closing: bool,
    retired: Option<Stamp>,
    original: Option<Vec<u8>>,
    format_conflict: bool,
    pub operation: Option<[u32; 4]>,
}

impl Editor {
    pub fn new(mut store: Store) -> ResultCode<Self> {
        let mut note = Note::default();
        let mut original = None;
        let mut format_conflict = false;
        if let Some(data) = store.draft()? {
            (note.text, note.format) = files::decode_draft(&data, store.bom()?)?;
            if let Some(crlf) = store.crlf()? {
                if note.text.contains('\n') {
                    format_conflict = crlf != note.format.crlf;
                } else {
                    note.format.crlf = crlf;
                }
            }
            if format_conflict {
                store.restrict_writes()?;
            }
            if store.degraded {
                original = Some(data);
            }
            note.dirty = true;
            note.recovered = true;
        }
        Ok(Self {
            destination: None,
            picker: 0,
            wrap: store.wrap()?,
            wrap_revision: 0,
            store,
            note,
            closing: false,
            retired: None,
            original,
            format_conflict,
            operation: None,
        })
    }

    pub fn wrap(&self) -> bool {
        self.wrap
    }

    pub fn set_wrap(&mut self, value: bool, expected: u32) -> ResultCode<()> {
        if self.wrap_revision != expected {
            return Err("stale");
        }
        let next = expected.checked_add(1).ok_or("limit")?;
        self.store.set_wrap(value)?;
        self.wrap_revision = next;
        self.wrap = value;
        Ok(())
    }

    pub fn view(&self) -> View {
        let n = &self.note;
        let name = n
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|p| p.to_str())
            .unwrap_or("New note")
            .to_owned();
        View {
            stamp: n.stamp,
            name,
            text: n.text.clone(),
            dirty: n.dirty,
            recovered: n.recovered,
            wrap: self.wrap,
            wrap_revision: self.wrap_revision,
            recovery_pending: n.recovery_pending,
            degraded: self.store.degraded,
            needs_picker: self.needs_picker(),
            format_conflict: self.format_conflict,
            frame_invalid: self.store.frame_invalid,
            retired: self.retired,
            volatile: self.store.volatile,
            picker: self.picker,
            chosen: false,
            operation: self.operation,
            external: n.external,
            native: self.native(),
        }
    }

    // Retire an unchanged revision before a delayed writer can claim it.
    pub fn snapshot(&mut self, fence: Option<Stamp>) -> ResultCode<View> {
        self.check(self.note.stamp)?;
        if fence == Some(self.note.stamp) {
            self.retired = fence;
            self.note.stamp.revision = self.note.stamp.revision.checked_add(1).ok_or("limit")?;
            self.operation = None;
        }
        Ok(self.view())
    }

    pub fn check_write(&self, stamp: Stamp) -> ResultCode<()> {
        self.check(stamp)?;
        if self.store.degraded {
            return Err("read_only_profile");
        }
        Ok(())
    }

    pub fn finish_preserving(&mut self, stamp: Stamp) -> ResultCode<()> {
        self.check(stamp)?;
        self.finish();
        Ok(())
    }

    pub fn check(&self, stamp: Stamp) -> ResultCode<bool> {
        if self.closing {
            return Err("closing");
        }
        if stamp != self.note.stamp {
            return Err("stale");
        }
        Ok(self.note.dirty)
    }

    pub fn open(&mut self, stamp: Stamp, path: Option<PathBuf>) -> ResultCode<View> {
        self.check_write(stamp)?;
        let mut note = Note::default();
        note.stamp.id = stamp.id.checked_add(1).ok_or("limit")?;
        if let Some(path) = path {
            note.base = files::raw(&path)?;
            (note.text, note.format) = files::decode(&note.base)?;
            note.monitor = Some(Monitor::new(&path));
            note.path = Some(path);
        }
        self.store.checkpoint(None)?;
        self.note = note;
        self.store.log(Event::Open);
        Ok(self.view())
    }

    pub fn commit(&mut self, stamp: Stamp, text: String) -> ResultCode<Stamp> {
        self.check_write(stamp)?;
        let bytes = self.note.format.encode(&text)?;
        let revision = stamp.revision.checked_add(1).ok_or("limit")?;
        let dirty = self.note.recovered
            || !self
                .note
                .format
                .matches_file(&text, &bytes, &self.note.base);
        self.store.write_draft(
            dirty.then_some(bytes.as_slice()),
            Some(self.note.format.crlf),
            Some(self.note.format.bom),
        )?;
        self.note.recovery_pending = false;
        self.note.dirty = dirty;
        self.note.text = text;
        self.note.stamp.revision = revision;
        Ok(self.note.stamp)
    }

    pub fn export_bytes(&self, text: &str) -> ResultCode<Vec<u8>> {
        if !self.store.degraded {
            return Format::default().file_bytes(text);
        }
        if text != self.note.text {
            return Err("read_only_profile");
        }
        Ok(self.original.clone().unwrap_or_default())
    }

    // Admission and reconciliation share the native worker guard. A probe that
    // wins before admission retires just that picker, never a document revision.
    // Resolve only the immediate predecessor, under the same worker guard as admission.
    pub fn admit_after(
        &mut self,
        picker: u32,
        stamp: Option<Stamp>,
        retire: Option<u32>,
    ) -> ResultCode<()> {
        if let Some(previous) = retire {
            if previous == 0 || previous.checked_add(1) != Some(picker) {
                return Err("stale");
            }
            if self.picker.checked_add(1) == Some(previous) {
                self.picker = previous;
            }
        }
        self.admit_picker(picker, stamp)
    }

    pub fn admit_picker(&mut self, picker: u32, stamp: Option<Stamp>) -> ResultCode<()> {
        if self.picker.checked_add(1) != Some(picker) {
            return Err("stale");
        }
        self.picker = picker;
        self.begin_choice(stamp)
    }

    pub fn probe_picker(&mut self, picker: u32, operation: [u32; 4]) -> ResultCode<View> {
        self.check(self.note.stamp)?;
        if self.picker.checked_add(1) == Some(picker) {
            self.picker = picker;
            self.destination = None;
        }
        if picker > self.picker || picker == 0 {
            return Err("stale");
        }
        let mut view = self.view();
        view.chosen = picker == self.picker
            && self.destination.as_ref().is_some_and(|choice| {
                choice.operation == operation
                    && choice.stamp == self.note.stamp
                    && choice.chosen.elapsed() <= std::time::Duration::from_secs(120)
            });
        Ok(view)
    }

    pub fn begin_choice(&mut self, stamp: Option<Stamp>) -> ResultCode<()> {
        self.destination = None;
        if let Some(s) = stamp {
            self.check_write(s)?;
        } else {
            self.check(self.note.stamp)?;
        }
        Ok(())
    }

    pub fn remember_choice(
        &mut self,
        operation: [u32; 4],
        stamp: Option<Stamp>,
        path: PathBuf,
    ) -> ResultCode<()> {
        self.begin_choice(stamp)?;
        self.destination = Some(Destination {
            operation,
            stamp: self.note.stamp,
            export: stamp.is_none(),
            path,
            chosen: std::time::Instant::now(),
        });
        Ok(())
    }

    pub fn take_choice(&mut self, operation: [u32; 4], export: bool) -> ResultCode<PathBuf> {
        // A delayed export cannot consume another operation's destination.
        let choice = self
            .destination
            .take_if(|entry| entry.operation == operation && entry.export == export)
            .ok_or("choose_file")?;
        self.check(choice.stamp)?;
        if choice.chosen.elapsed() > std::time::Duration::from_secs(120) {
            return Err("choose_file");
        }
        Ok(choice.path)
    }

    pub fn needs_picker(&self) -> bool {
        self.note.path.is_none()
    }

    #[cfg(test)]
    pub fn save(&mut self, stamp: Stamp, new_path: Option<PathBuf>) -> ResultCode<View> {
        self.save_current(stamp, new_path, None)
    }

    pub fn save_current(
        &mut self,
        stamp: Stamp,
        new_path: Option<PathBuf>,
        pending: Option<String>,
    ) -> ResultCode<View> {
        self.check_write(stamp)?;
        let n = &mut self.note;
        let target = new_path
            .as_ref()
            .or(n.path.as_ref())
            .ok_or("choose_file")?
            .clone();
        let bytes = n.format.file_bytes(pending.as_deref().unwrap_or(&n.text))?;
        let id = if new_path.is_some() {
            stamp.id.checked_add(1).ok_or("limit")?
        } else {
            stamp.id
        };
        let revision = stamp.revision.checked_add(1).ok_or("limit")?;
        let old = new_path.is_none().then_some(n.base.as_slice());
        files::replace(&target, old, &bytes)?;
        if let Some(text) = pending {
            n.text = text;
        }
        n.path = Some(target.clone());
        // Keep the known document format independent of any temporary escape.
        n.base = bytes;
        n.monitor = Some(Monitor::new(&target));
        n.external = false;
        n.recovered = false;
        self.store.log(Event::Save);
        // The disk commit is authoritative, even if recovery cleanup fails.
        n.recovery_pending = self.store.checkpoint(None).is_err();
        if n.recovery_pending {
            self.store.log(Event::Error);
        }
        n.dirty = false;
        n.stamp = Stamp { id, revision };
        Ok(self.view())
    }

    pub fn native(&self) -> bool {
        self.note.monitor.as_ref().is_some_and(Monitor::native)
    }

    pub fn scan(&mut self, force: bool) -> bool {
        let n = &mut self.note;
        let Some(path) = &n.path else {
            return false;
        };
        let due = n.monitor.as_mut().is_some_and(Monitor::due);
        if !force && !due {
            return n.external;
        }
        let external = !matches!(files::raw(path), Ok(data) if data == n.base);
        if external != n.external {
            self.store.log(Event::Change);
        }
        n.external = external;
        external
    }

    pub fn close(&mut self, stamp: Stamp) -> ResultCode<()> {
        self.check(stamp)?;
        self.store.checkpoint(None)?;
        self.finish();
        Ok(())
    }

    pub fn finish(&mut self) {
        self.closing = true;
        self.store.log(Event::Exit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn later_selection(late: bool, export: bool) {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let previous = [10; 4];
        let current = [11; 4];
        e.admit_after(1, None, None).unwrap();
        e.remember_choice(previous, None, dir.path().join("old.md"))
            .unwrap();
        // Export request A has timed out before reaching the worker.
        let stamp = (!export).then_some(e.view().stamp);
        let path = dir.path().join("new.md");
        e.admit_after(2, stamp, None).unwrap();
        e.remember_choice(current, stamp, path.clone()).unwrap();
        if late {
            assert_eq!(e.take_choice(previous, true), Err("choose_file"));
        }
        assert_eq!(e.take_choice(current, export), Ok(path));
        assert_eq!(e.take_choice(current, export), Err("choose_file"));
    }
    #[test]
    fn choice_normal_export() {
        later_selection(false, true);
    }
    #[test]
    fn choice_delayed_export_before_export() {
        later_selection(true, true);
    }
    #[test]
    fn choice_delayed_export_before_save_as() {
        later_selection(true, false);
    }

    #[test]
    fn wrong_purpose_leaves_matching_choice_available() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let path = dir.path().join("chosen.md");
        e.remember_choice([4; 4], None, path.clone()).unwrap();
        assert_eq!(e.take_choice([4; 4], false), Err("choose_file"));
        assert_eq!(e.take_choice([4; 4], true), Ok(path));
        assert_eq!(e.take_choice([4; 4], true), Err("choose_file"));
    }

    #[test]
    fn fence_prevents_a_delayed_checkpoint_and_survives_lost_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(tmp.path()).unwrap()).unwrap();
        let old = e.view().stamp;
        let current = e.snapshot(Some(old)).unwrap();
        assert_eq!(current.retired, Some(old));
        assert_eq!(e.snapshot(Some(old)).unwrap().stamp, current.stamp);
        assert_eq!(e.commit(old, "late".into()), Err("stale"));
        let accepted = e.commit(current.stamp, "next".into()).unwrap();
        e.operation = Some([1, 2, 3, 4]);
        let result = e.snapshot(Some(current.stamp)).unwrap();
        assert_eq!(result.operation, e.operation);
        assert_eq!(result.stamp, accepted);
    }

    #[test]
    fn export_exit_keeps_the_other_draft_on_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let stamp = e.commit(Stamp::default(), "B".into()).unwrap();
        assert_eq!(e.finish_preserving(Stamp::default()), Err("stale"));
        assert!(!e.closing);
        e.finish_preserving(stamp).unwrap();
        drop(e);
        let restored = Editor::new(Store::open(dir.path()).unwrap())
            .unwrap()
            .view();
        assert_eq!(restored.text, "B");
        assert!(restored.recovered);
    }

    #[test]
    fn undo_after_lost_reply_is_clean_on_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let file = dir.path().join("original.md");
        std::fs::write(&file, b"a").unwrap();
        let original = e.open(Stamp::default(), Some(file.clone())).unwrap();
        let b = e.commit(original.stamp, "b".into()).unwrap();
        assert_eq!(e.snapshot(Some(original.stamp)).unwrap().stamp, b);
        e.commit(b, "a".into()).unwrap();
        drop(e);
        let store = Store::open(dir.path()).unwrap();
        assert!(store.draft().unwrap().is_none());
        assert_eq!(std::fs::read(file).unwrap(), b"a");
    }

    #[test]
    fn read_only_export_preserves_original_encoding_and_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let data = b"\xef\xbb\xbfA\r\nB";
        Store::open(dir.path())
            .unwrap()
            .checkpoint(Some(data))
            .unwrap();
        let file = dir.path().join("desk.sqlite");
        rusqlite::Connection::open(&file)
            .unwrap()
            .execute_batch("DELETE FROM prefs")
            .unwrap();
        let before = std::fs::read(&file).unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let view = e.view();
        assert_eq!(e.export_bytes(&view.text).unwrap(), data);
        assert_eq!(e.export_bytes("other"), Err("read_only_profile"));
        e.finish_preserving(view.stamp).unwrap();
        drop(e);
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    #[test]
    fn restart_recovers_only_a_copy_and_new_id_rejects_stale_calls() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(tmp.path()).unwrap()).unwrap();
        let s = e.commit(Stamp::default(), "hello".into()).unwrap();
        assert_eq!(e.commit(Stamp::default(), "old".into()), Err("stale"));
        drop(e);
        let mut restored = Editor::new(Store::open(tmp.path()).unwrap()).unwrap();
        let view = restored.view();
        assert!(view.recovered && view.dirty && restored.needs_picker());
        assert_eq!(view.text, "hello");
        let p = tmp.path().join("recovered.md");
        let clean = restored.save(view.stamp, Some(p)).unwrap();
        assert!(!clean.dirty && !clean.recovered);
        assert_eq!(restored.check(s), Err("stale"));
        assert_eq!(restored.store.draft().unwrap(), None);
    }

    #[test]
    fn external_change_delete_and_own_save() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("source.md");
        std::fs::write(&p, b"one").unwrap();
        let mut e = Editor::new(Store::open(temp.path()).unwrap()).unwrap();
        let first = e.open(Stamp::default(), Some(p.clone())).unwrap();
        let s = e.commit(first.stamp, "two".into()).unwrap();
        let saved = e.save(s, None).unwrap();
        assert!(!e.scan(true));
        std::fs::write(&p, b"other").unwrap();
        assert!(e.scan(true));
        assert!(matches!(e.save(saved.stamp, None), Err("conflict")));
        assert_eq!(std::fs::read(&p).unwrap(), b"other");
        std::fs::remove_file(&p).unwrap();
        assert!(e.scan(true));
        assert!(e.save(saved.stamp, None).is_err());
        assert!(!p.exists());
    }

    #[test]
    fn failed_cleanup_returns_committed_identity() {
        let temp = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(temp.path()).unwrap()).unwrap();
        let s = e.commit(Stamp::default(), "keep".into()).unwrap();
        let db = rusqlite::Connection::open(temp.path().join("desk.sqlite")).unwrap();
        db.execute_batch("CREATE TRIGGER broken BEFORE DELETE ON recovery BEGIN SELECT RAISE(FAIL,'blocked'); END;").unwrap();
        let p = temp.path().join("other.md");
        let v = e.save(s, Some(p.clone())).unwrap();
        assert_eq!(v.name, "other.md");
        assert!(v.recovery_pending && !v.dirty);
        assert_eq!(e.check(s), Err("stale"));
        assert_eq!(std::fs::read(&p).unwrap(), b"keep");
        db.execute_batch("DROP TRIGGER broken;").unwrap();
        assert!(!e.save(v.stamp, None).unwrap().recovery_pending);
    }

    #[test]
    fn failed_open_and_save_preserve_pending_changes() {
        let temp = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(temp.path()).unwrap()).unwrap();
        let s = e.commit(Stamp::default(), "pending".into()).unwrap();
        let p = temp.path().join("taken.md");
        std::fs::write(&p, b"\xff").unwrap();
        assert!(e.open(s, Some(p.clone())).is_err());
        assert!(e.save(s, Some(p)).is_err());
        assert!(e.check(s).unwrap());
        assert_eq!(e.store.draft().unwrap().unwrap(), b"pending");
        e.close(s).unwrap();
        assert_eq!(e.check(s), Err("closing"));
    }

    #[test]
    fn next_picker_settles_either_outcome_of_a_lost_probe() {
        for reached in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let mut e = Editor::new(Store::open(tmp.path()).unwrap()).unwrap();
            if reached {
                e.probe_picker(1, [1; 4]).unwrap();
            }
            e.admit_after(2, None, Some(1)).unwrap();
            assert_eq!(e.view().picker, 2);
            assert_eq!(e.admit_picker(1, None), Err("stale"));
            assert!(!e.probe_picker(1, [1; 4]).unwrap().chosen);
            assert_eq!(e.admit_after(2, None, Some(1)), Err("stale"));
        }
    }

    #[test]
    fn invalid_picker_gaps_are_rejected_without_advancing() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(tmp.path()).unwrap()).unwrap();
        for (next, previous) in [
            (2, None),
            (2, Some(0)),
            (2, Some(2)),
            (3, Some(2)),
            (0, Some(u32::MAX)),
        ] {
            assert_eq!(e.admit_after(next, None, previous), Err("stale"));
            assert_eq!(e.view().picker, 0);
        }
    }

    #[test]
    fn picker_probe_retires_late_admission_without_changing_the_note() {
        let d = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        let s = e.view().stamp;
        let v = e.probe_picker(1, [1; 4]).unwrap();
        assert!(!v.chosen);
        assert_eq!(v.stamp, s);
        assert!(e.admit_picker(1, Some(s)).is_err());
        assert!(e.probe_picker(u32::MAX, [2; 4]).is_err());
        e.admit_picker(2, None).unwrap();
        assert!(!e.probe_picker(2, [2; 4]).unwrap().chosen);
    }

    #[test]
    fn picker_receipt_is_specific_and_non_consuming() {
        let d = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        let path = d.path().join("copy.md");
        e.admit_picker(1, None).unwrap();
        e.admit_picker(2, None).unwrap();
        e.remember_choice([2; 4], None, path.clone()).unwrap();
        assert!(!e.probe_picker(1, [2; 4]).unwrap().chosen);
        assert!(!e.probe_picker(2, [1; 4]).unwrap().chosen);
        assert!(e.probe_picker(2, [2; 4]).unwrap().chosen);
        assert_eq!(e.take_choice([2; 4], true).unwrap(), path);
        assert!(!e.probe_picker(2, [2; 4]).unwrap().chosen);
    }

    #[test]
    fn destination_is_one_shot_scoped_to_operation_and_purpose() {
        let d = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        let path = d.path().join("fresh.md");
        let stamp = Some(e.view().stamp);
        e.remember_choice([1; 4], stamp, path.clone()).unwrap();
        assert_eq!(e.take_choice([2; 4], false), Err("choose_file"));
        e.remember_choice([1; 4], stamp, path.clone()).unwrap();
        assert_eq!(e.take_choice([1; 4], true), Err("choose_file"));
        e.remember_choice([1; 4], stamp, path.clone()).unwrap();
        assert_eq!(e.take_choice([1; 4], false).unwrap(), path);
        assert_eq!(e.take_choice([1; 4], false), Err("choose_file"));
    }

    #[test]
    fn cancelled_choice_and_revision_change_invalidate_destination() {
        let d = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        let path = d.path().join("fresh.md");
        e.remember_choice([1; 4], None, path.clone()).unwrap();
        e.begin_choice(None).unwrap();
        assert_eq!(e.take_choice([1; 4], true), Err("choose_file"));
        e.remember_choice([1; 4], None, path.clone()).unwrap();
        e.commit(e.view().stamp, "new".into()).unwrap();
        assert_eq!(e.take_choice([1; 4], true), Err("stale"));
        assert!(!path.exists());
    }

    #[test]
    fn close_probe_fences_a_delayed_request_and_cannot_reopen_after_approval() {
        let d = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(d.path()).unwrap()).unwrap();
        let before = e.view().stamp;
        let fresh = e.snapshot(Some(before)).unwrap();
        assert_eq!(fresh.retired, Some(before));
        assert_eq!(e.close(before), Err("stale"));
        e.close(fresh.stamp).unwrap();
        assert_eq!(e.snapshot(Some(before)).err(), Some("closing"));
        assert_eq!(e.snapshot(None).err(), Some("closing"));
    }

    #[test]
    fn export_preserves_active_file_and_draft_while_save_as_switches() {
        for export in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let a = dir.path().join("A.md");
            let b = dir.path().join("B.md");
            std::fs::write(&a, b"a").unwrap();
            let mut editor = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
            let stamp = editor
                .open(Stamp::default(), Some(a.clone()))
                .unwrap()
                .stamp;
            let stamp = editor.commit(stamp, "b".into()).unwrap();
            let op = [8, 7, 6, 5];
            editor
                .remember_choice(op, (!export).then_some(stamp), b.clone())
                .unwrap();
            let path = editor.take_choice(op, export).unwrap();
            if export {
                files::replace(&path, None, &editor.export_bytes("b").unwrap()).unwrap();
            } else {
                editor.save_current(stamp, Some(path), None).unwrap();
            }
            let v = editor.view();
            let draft = editor.store.draft().unwrap();

            assert_eq!(v.name, if export { "A.md" } else { "B.md" });
            assert_eq!(v.dirty, export);
            assert_eq!(draft, export.then_some(vec![b'b']));
            assert_eq!(std::fs::read(a).unwrap(), b"a");
            assert_eq!(std::fs::read(b).unwrap(), b"b");
        }
    }
}

#[cfg(test)]
mod revision_tests {
    use super::*;
    #[test]
    fn old_wrap_revision_cannot_revert_an_acknowledged_preference() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        editor.set_wrap(false, 0).unwrap();
        editor.set_wrap(true, 1).unwrap();
        assert_eq!(editor.set_wrap(false, 0), Err("stale"));
        assert_eq!(editor.view().wrap_revision, 2);
        drop(editor);
        assert!(Store::open(dir.path()).unwrap().wrap().unwrap());
    }

    #[test]
    fn data_marker_and_real_bom_survive_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let path = dir.path().join("input.md");
        std::fs::write(&path, b"\xef\xbb\xbfA\r\nB").unwrap();
        let view = editor.open(Stamp::default(), Some(path)).unwrap();
        let content = "\u{feff}A\nB";
        editor.commit(view.stamp, content.into()).unwrap();
        drop(editor);
        let mut recovered = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let view = recovered.view();
        assert_eq!(view.text, content);
        let out = dir.path().join("output.md");
        recovered
            .save_current(view.stamp, Some(out.clone()), None)
            .unwrap();
        assert_eq!(
            std::fs::read(out).unwrap(),
            b"\xef\xbb\xbf\xef\xbb\xbfA\r\nB"
        );
    }

    fn round_trip(restart: bool, content: &str) -> (String, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let load = || Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let mut editor = load();
        let initial = format!("p{content}");
        let first = editor.commit(Stamp::default(), initial).unwrap();
        editor.commit(first, content.to_owned()).unwrap();
        assert_eq!(editor.view().text, content);
        if restart {
            drop(editor);
            editor = load();
        }
        let view = editor.view();
        let next = format!("x{}", view.text);
        let stamp = editor.commit(view.stamp, next).unwrap();
        let path = dir.path().join("output.md");
        editor
            .save_current(stamp, Some(path.clone()), None)
            .unwrap();
        (view.text, std::fs::read(path).unwrap())
    }

    #[test]
    fn recovery_control_inner_mark() {
        let input = "a\u{feff}b";
        assert_eq!(round_trip(true, input), round_trip(false, input));
    }

    #[test]
    fn recovery_leading_mark() {
        let input = "\u{feff}b";
        assert_eq!(round_trip(true, input), round_trip(false, input));
    }

    #[test]
    fn recovery_original_bom() {
        let dir = tempfile::tempdir().unwrap();
        let load = || Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let mut editor = load();
        let path = dir.path().join("input.md");
        std::fs::write(&path, b"\xef\xbb\xbftext").unwrap();
        let view = editor.open(Stamp::default(), Some(path)).unwrap();
        assert_eq!(view.text, "text");
        editor.commit(view.stamp, "edited".to_owned()).unwrap();
        drop(editor);
        let mut restored = load();
        let view = restored.view();
        assert_eq!(view.text, "edited");
        let new_path = dir.path().join("saved.md");
        restored
            .save_current(view.stamp, Some(new_path.clone()), None)
            .unwrap();
        assert_eq!(std::fs::read(new_path).unwrap(), b"\xef\xbb\xbfedited");
    }
}
#[cfg(test)]
mod external_tests {
    use super::*;
    use crate::files::LIMIT;

    fn edit_cycle(reopen: bool, export: bool, body: &str) -> (String, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let a = dir.path().join("a.md");
        let s = e.commit(Stamp::default(), body.into()).unwrap();
        if export {
            files::replace(&a, None, &e.export_bytes(body).unwrap()).unwrap();
            assert!(e.view().dirty);
        } else {
            e.save_current(s, Some(a.clone()), None).unwrap();
        }
        if reopen {
            e.open(e.view().stamp, Some(a)).unwrap();
        }
        let v = e.view();
        let stamp = e.commit(v.stamp, format!("x{}", v.text)).unwrap();
        let b = dir.path().join("b.md");
        e.save_current(stamp, Some(b.clone()), None).unwrap();
        (v.text, std::fs::read(b).unwrap())
    }

    #[test]
    fn leading_content_survives_file_and_export() {
        for export in [false, true] {
            for body in ["\u{feff}b", "\u{feff}\u{feff}b", "a\u{feff}b", "\u{feff}"] {
                let actual = edit_cycle(true, export, body);
                assert_eq!(actual, edit_cycle(false, export, body));
                assert_eq!(actual.0, body);
                assert_eq!(actual.1, format!("x{body}").as_bytes());
            }
        }
    }

    #[test]
    fn escaped_baseline_survives_undo_and_crlf() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let a = dir.path().join("a.md");
        let raw = "\u{feff}\u{feff}a\r\nb";
        std::fs::write(&a, raw).unwrap();
        let v = e.open(Stamp::default(), Some(a.clone())).unwrap();
        assert_eq!(v.text, "\u{feff}a\nb");
        let s = e.commit(v.stamp, "other".into()).unwrap();
        let s = e.commit(s, v.text).unwrap();
        assert!(!e.view().dirty);
        e.save_current(s, None, None).unwrap();
        assert_eq!(std::fs::read(a).unwrap(), raw.as_bytes());
    }

    #[test]
    fn escape_counts_towards_file_limit_without_truncating_the_draft() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let path = dir.path().join("limit.md");
        let mut body = format!("\u{feff}{}", "a".repeat(LIMIT - 6));
        assert_eq!(e.export_bytes(&body).unwrap().len(), LIMIT);
        body.push('b');
        let s = e.commit(Stamp::default(), body.clone()).unwrap();
        assert_eq!(e.export_bytes(&body), Err("too_large"));
        assert_eq!(
            e.save_current(s, Some(path.clone()), None).err(),
            Some("too_large")
        );
        assert!(!path.exists());
        drop(e);
        let reopened = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        assert_eq!(reopened.view().text, body);
    }

    #[test]
    fn escaped_save_keeps_known_bom_even_when_reopening_would_be_ambiguous() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let path = dir.path().join("marker.md");
        std::fs::write(&path, "\u{feff}b").unwrap();
        let stamp = e.open(Stamp::default(), Some(path.clone())).unwrap().stamp;
        let content = "\u{feff}b".to_string();
        assert!(e
            .save_current(stamp, Some(path.clone()), Some(content.clone()))
            .is_err());
        assert!(e.note.format.bom);
        e.save_current(stamp, None, Some(content)).unwrap();
        let bytes = std::fs::read(path).unwrap();
        let (body, format) = files::decode(&bytes).unwrap();
        assert!(e.note.format.bom);
        assert!(!format.bom);
        assert_eq!(format.file_bytes(&body).unwrap(), bytes);
        assert_eq!(e.view().text, body);
        assert_eq!(bytes, "\u{feff}\u{feff}b".as_bytes());
    }

    #[test]
    fn restoring_the_text_restores_the_original_bytes_in_one_session() {
        for marker in ["", "\u{feff}"] {
            for eol in ["\n", "\r\n"] {
                let dir = tempfile::tempdir().unwrap();
                let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
                let path = dir.path().join("roundtrip.md");
                let raw = format!("{marker}a{eol}b");
                std::fs::write(&path, &raw).unwrap();
                let v = e.open(Stamp::default(), Some(path.clone())).unwrap();
                let escaped = format!("\u{feff}{}", v.text);
                let v = e
                    .save_current(v.stamp, None, Some(escaped.clone()))
                    .unwrap();
                assert_eq!(
                    std::fs::read(&path).unwrap(),
                    format!("\u{feff}\u{feff}a{eol}b").as_bytes()
                );
                let unchanged = e.commit(v.stamp, escaped).unwrap();
                assert!(!e.view().dirty);
                let changed = e.commit(unchanged, "a\nb".into()).unwrap();
                assert!(e.view().dirty);
                e.save_current(changed, None, None).unwrap();
                assert_eq!(std::fs::read(path).unwrap(), raw.as_bytes());
            }
        }
    }

    #[test]
    fn known_bom_survives_escape_and_draft_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        let path = dir.path().join("source.md");
        std::fs::write(&path, "\u{feff}a").unwrap();
        let opened = e.open(Stamp::default(), Some(path)).unwrap();
        let saved = e
            .save_current(opened.stamp, None, Some("\u{feff}a".into()))
            .unwrap();
        e.commit(saved.stamp, "\u{feff}b".into()).unwrap();
        drop(e);
        let mut recovered = Editor::new(Store::open(dir.path()).unwrap()).unwrap();
        assert_eq!(recovered.view().text, "\u{feff}b");
        let target = dir.path().join("restored.md");
        recovered
            .save_current(
                recovered.view().stamp,
                Some(target.clone()),
                Some("b".into()),
            )
            .unwrap();
        assert_eq!(std::fs::read(target).unwrap(), "\u{feff}b".as_bytes());
    }
}
