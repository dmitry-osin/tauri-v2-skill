//! Portable state model. Native code owns grants and assigns the opaque IDs.
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Ticket {
    id: u64,
    epoch: u64,
}

#[derive(Default)]
struct Delivery {
    epoch: u64,
    ready: bool,
    pending: VecDeque<u64>,
    active: Option<Ticket>,
}

impl Delivery {
    fn receive(&mut self, id: u64) -> Result<(), &'static str> {
        if self.pending.contains(&id) {
            return Ok(());
        }
        if self.pending.len() >= 8 {
            return Err("queue_full");
        }
        self.pending.push_back(id);
        Ok(())
    }

    fn attach(&mut self) -> Option<Ticket> {
        self.ready = true;
        self.next()
    }

    fn next(&mut self) -> Option<Ticket> {
        if !self.ready || self.active.is_some() {
            return None;
        }
        let ticket = Ticket {
            id: *self.pending.front()?,
            epoch: self.epoch,
        };
        self.active = Some(ticket);
        Some(ticket)
    }

    fn settle(&mut self, ticket: Ticket) -> Result<(), &'static str> {
        if self.active != Some(ticket) {
            return Err("stale");
        }
        self.active = None;
        self.pending.pop_front();
        Ok(())
    }

    fn detach(&mut self) {
        self.epoch = self.epoch.checked_add(1).expect("epoch exhausted");
        self.ready = false;
        self.active = None;
    }

    fn revoke(&mut self, id: u64) {
        if self.active.is_some_and(|t| t.id == id) {
            self.active = None;
        }
        self.pending.retain(|v| *v != id);
    }
}

#[test]
fn cold_start_waits_for_ready_and_warm_requests_queue() {
    let mut q = Delivery::default();
    q.receive(1).unwrap();
    assert_eq!(q.next(), None);
    let first = q.attach().unwrap();
    q.receive(2).unwrap();
    assert_eq!(q.next(), None);
    q.settle(first).unwrap();
    assert_eq!(q.next().unwrap().id, 2);
}

#[test]
fn replaced_activity_rejects_late_native_reply() {
    let mut q = Delivery::default();
    q.receive(10).unwrap();
    let t = q.attach().unwrap();
    q.detach();
    let fresh = q.attach().unwrap();
    assert_eq!(q.settle(t), Err("stale"));
    assert_eq!(q.settle(fresh), Ok(()));
    assert_eq!(q.settle(fresh), Err("stale"));
}

#[test]
fn revoked_grants_cannot_commit() {
    let mut q = Delivery::default();
    q.receive(5).unwrap();
    let t = q.attach().unwrap();
    q.revoke(5);
    assert_eq!(q.settle(t), Err("stale"));
    assert_eq!(q.next(), None);
}

#[test]
fn duplicate_delivery_does_not_consume_capacity() {
    let mut q = Delivery::default();
    for id in 1..=8 {
        q.receive(id).unwrap();
    }
    q.receive(1).unwrap();
    assert_eq!(q.receive(9), Err("queue_full"));
    q.revoke(4);
    q.receive(9).unwrap();
}

#[test]
fn new_process_has_no_implicit_uri_grant() {
    let mut q = Delivery::default();
    q.receive(2).unwrap();
    let _ = q.attach();
    let mut restarted = Delivery::default();
    assert_eq!(restarted.attach(), None);
}
