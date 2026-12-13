use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub type Outcome<T> = Result<T, &'static str>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notes {
    pub revisions: [u32; 2],
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
enum Phase {
    #[default]
    Editing,
    Closing,
    Approved,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Intent {
    Quit,
    Restart,
}

#[derive(Debug, PartialEq)]
pub enum Request {
    Begin(Option<Notes>),
    Pending,
    Approved,
}

struct Active {
    percent: u8,
    id: u32,
    owner: String,
    stop: Arc<AtomicBool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    revisions: [u32; 2],
    last_edit: u32,
    last_run: u32,
    active_job: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<u8>,
}

impl SessionView {
    pub fn covers(&self, edit: Option<u32>, run: Option<u32>) -> bool {
        self.last_edit >= edit.unwrap_or_default() && self.last_run >= run.unwrap_or_default()
    }
}

#[derive(Default)]
pub struct Session {
    notes: Notes,
    dirty: bool,
    phase: Phase,
    active: Option<Active>,
    serial: u32,
    last_edit: u32,
}

pub type Shared = Arc<Mutex<Session>>;

pub fn lock(state: &Shared) -> Outcome<MutexGuard<'_, Session>> {
    state.lock().map_err(|_| "state_unavailable")
}

pub fn authorize(label: &str) -> Outcome<()> {
    if label == "main" {
        Ok(())
    } else {
        Err("caller_denied")
    }
}

fn next_ticket(current: u32, ticket: u32) -> Outcome<()> {
    if ticket <= current {
        return Err("retired");
    }
    if current.checked_add(1) != Some(ticket) {
        return Err("invalid_ticket");
    }
    Ok(())
}

impl Session {
    pub fn new(notes: Notes) -> Self {
        Self {
            notes,
            ..Default::default()
        }
    }

    // Advance only the requested sequence under the same lock as admission.
    // Repeated reads of a retired ticket do not invalidate a later request.
    pub fn inspect(&mut self, retire_edit: Option<u32>, retire_run: Option<u32>) -> SessionView {
        // Validate the entire pair before retiring either request.
        let edit = self.last_edit.max(retire_edit.unwrap_or_default());
        let run = self.serial.max(retire_run.unwrap_or_default());
        if edit <= self.last_edit.saturating_add(1) && run <= self.serial.saturating_add(1) {
            self.last_edit = edit;
            self.serial = run;
        }
        SessionView {
            revisions: self.view().revisions,
            last_edit: self.last_edit,
            last_run: self.serial,
            active_job: self.active.as_ref().map(|job| job.id),
            progress: self.active.as_ref().map(|job| job.percent),
        }
    }

    pub fn apply_edit(&mut self, index: usize, ticket: u32) -> Outcome<SessionView> {
        next_ticket(self.last_edit, ticket)?;
        self.last_edit = ticket;
        self.edit(index)?;
        Ok(self.inspect(None, None))
    }

    pub fn view(&self) -> Notes {
        self.notes
    }

    fn editable(&self) -> Outcome<()> {
        if self.phase != Phase::Editing {
            return Err("closing");
        }
        Ok(())
    }

    pub fn edit(&mut self, index: usize) -> Outcome<Notes> {
        self.editable()?;
        let revision = self.notes.revisions.get_mut(index).ok_or("invalid_note")?;
        *revision = revision.checked_add(1).ok_or("revision_limit")?;
        self.dirty = true;
        Ok(self.notes)
    }

    pub fn request(&mut self) -> Request {
        match self.phase {
            Phase::Approved => return Request::Approved,
            Phase::Closing => return Request::Pending,
            Phase::Editing => {}
        }
        self.phase = Phase::Closing;
        if let Some(job) = &self.active {
            job.stop.store(true, Ordering::Release);
        }
        Request::Begin(self.dirty.then_some(self.notes))
    }

    pub fn resolve(&mut self, approved: bool) -> Outcome<()> {
        if self.phase != Phase::Closing {
            return Err("no_request");
        }
        if approved && self.busy() {
            return Err("worker_running");
        }
        self.phase = if approved {
            Phase::Approved
        } else {
            Phase::Editing
        };
        Ok(())
    }

    pub fn busy(&self) -> bool {
        self.active.is_some()
    }

    pub fn cancel(&self, owner: &str, id: u32) -> Outcome<()> {
        let active = self.active.as_ref().ok_or("inactive")?;
        if active.id != id || owner != active.owner {
            return Err("inactive");
        }
        active.stop.store(true, Ordering::Release);
        Ok(())
    }
}

pub struct Lease {
    pub id: u32,
    state: Shared,
    snapshot: Notes,
    stop: Arc<AtomicBool>,
}

impl Lease {
    #[cfg(test)]
    pub fn reserve(state: &Shared, owner: &str) -> Outcome<Self> {
        let ticket = lock(state)?.serial.checked_add(1).ok_or("job_limit")?;
        Self::admit(state, owner, ticket)
    }

    pub fn admit(state: &Shared, owner: &str, ticket: u32) -> Outcome<Self> {
        authorize(owner)?;
        let mut session = lock(state)?;
        next_ticket(session.serial, ticket)?;
        session.serial = ticket;
        session.editable()?;
        if session.busy() {
            return Err("busy");
        }
        let id = ticket;
        let stop = Arc::new(AtomicBool::new(false));
        session.active = Some(Active {
            percent: 0,
            id,
            owner: owner.to_owned(),
            stop: stop.clone(),
        });
        Ok(Self {
            id,
            state: state.clone(),
            snapshot: session.notes,
            stop,
        })
    }

    pub fn checkpoint(&self) -> Outcome<()> {
        if self.stop.load(Ordering::Acquire) {
            return Err("cancelled");
        }
        Ok(())
    }

    pub fn report(&self, percent: u8) -> Outcome<()> {
        self.checkpoint()?;
        let mut session = lock(&self.state)?;
        let active = session
            .active
            .as_mut()
            .filter(|job| job.id == self.id)
            .ok_or("inactive")?;
        active.percent = active.percent.max(percent.min(99));
        Ok(())
    }

    pub fn finish(self) -> Outcome<Notes> {
        let mut session = lock(&self.state)?;
        self.checkpoint()?;
        if session.notes != self.snapshot {
            return Err("stale");
        }
        session.active = None;
        Ok(self.snapshot)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut session) = self.state.lock() {
            if session.active.as_ref().map(|job| job.id) == Some(self.id) {
                session.active = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_pair_never_advances_either_cursor() {
        let state = Shared::default();
        for pair in [(1, u32::MAX), (2, 1), (u32::MAX, u32::MAX)] {
            let v = lock(&state).unwrap().inspect(Some(pair.0), Some(pair.1));
            assert_eq!((v.last_edit, v.last_run), (0, 0));
        }
        assert_eq!(
            lock(&state).unwrap().apply_edit(0, 2).unwrap_err(),
            "invalid_ticket"
        );
        assert_eq!(
            Lease::admit(&state, "main", u32::MAX).err(),
            Some("invalid_ticket")
        );
        assert!(lock(&state).unwrap().apply_edit(0, 1).is_ok());
        assert!(Lease::admit(&state, "main", 1).is_ok());
    }

    #[test]
    fn retired_requests_cannot_arrive_after_a_snapshot() {
        let state = Shared::default();
        lock(&state).unwrap().inspect(Some(1), Some(1));
        assert_eq!(
            lock(&state).unwrap().apply_edit(0, 1).unwrap_err(),
            "retired"
        );
        assert_eq!(Lease::admit(&state, "main", 1).err(), Some("retired"));
        let lease = Lease::admit(&state, "main", 2).unwrap();
        let mut session = lock(&state).unwrap();
        let v = session.apply_edit(1, 2).unwrap();
        assert_eq!(v.revisions, [0, 1]);
        assert_eq!(v.active_job, Some(lease.id));
        assert!(session.apply_edit(1, 2).is_err());
        assert_eq!(session.inspect(Some(1), Some(1)).last_run, 2);
        drop(session);
        drop(lease);
        assert!(lock(&state)
            .unwrap()
            .inspect(None, Some(2))
            .active_job
            .is_none());
    }

    #[test]
    fn one_prompt_blocks_both_notes_and_reopens_on_failure() {
        let mut session = Session::default();
        session.edit(0).unwrap();
        let data = session.edit(1).unwrap();
        assert_eq!(session.request(), Request::Begin(Some(data)));
        assert_eq!(session.request(), Request::Pending);
        assert_eq!(session.edit(1), Err("closing"));
        session.resolve(false).unwrap();
        assert_eq!(session.view(), data);
        assert!(session.edit(0).is_ok());
        assert!(matches!(session.request(), Request::Begin(Some(_))));
        session.resolve(true).unwrap();
        assert_eq!(session.request(), Request::Approved);
        assert!(session.resolve(true).is_err());
    }

    #[test]
    fn admission_and_cancel_are_scoped() {
        let s = Shared::default();
        assert!(Lease::reserve(&s, "preview").is_err());
        let job = Lease::reserve(&s, "main").unwrap();
        assert!(Lease::reserve(&s, "main").is_err());
        assert!(lock(&s).unwrap().cancel("preview", job.id).is_err());
        assert!(lock(&s).unwrap().cancel("main", job.id + 1).is_err());
        job.checkpoint().unwrap();
        lock(&s).unwrap().cancel("main", job.id).unwrap();
        assert_eq!(job.finish(), Err("cancelled"));
        assert!(!lock(&s).unwrap().busy());
    }

    #[test]
    fn close_cancels_worker_and_waits_for_release() {
        let s = Shared::default();
        let job = Lease::reserve(&s, "main").unwrap();
        assert_eq!(lock(&s).unwrap().request(), Request::Begin(None));
        assert!(lock(&s).unwrap().resolve(true).is_err());
        assert_eq!(job.checkpoint(), Err("cancelled"));
        drop(job);
        lock(&s).unwrap().resolve(true).unwrap();
    }

    #[test]
    fn stale_results_are_rejected_and_old_ids_retired() {
        let s = Shared::default();
        let job = Lease::reserve(&s, "main").unwrap();
        let id = job.id;
        lock(&s).unwrap().edit(0).unwrap();
        assert_eq!(job.finish(), Err("stale"));
        let next = Lease::reserve(&s, "main").unwrap();
        assert!(lock(&s).unwrap().cancel("main", id).is_err());
        assert_eq!(next.finish().unwrap().revisions, [1, 0]);
    }

    #[test]
    fn invalid_edits_do_not_dirty_state() {
        let mut s = Session::new(Notes {
            revisions: [0, u32::MAX],
        });
        assert!(s.edit(2).is_err());
        assert!(s.edit(1).is_err());
        assert_eq!(s.request(), Request::Begin(None));
    }
}
