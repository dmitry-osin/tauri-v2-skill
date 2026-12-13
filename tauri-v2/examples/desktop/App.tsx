import { useEffect, useRef, useState } from 'react';
import { edit, snapshot, startJob, type Job, type View } from './bridge.ts';

function message(reason: unknown) {
  switch (reason) {
    case 'unconfirmed': return 'The job is no longer active. Its result is unconfirmed.';
    case 'cancelled': return 'Job cancelled';
    case 'stale': return 'The notes changed. Run the check again.';
    case 'closing': return 'The app is closing';
    case 'busy': return 'A check is already running';
    default: return 'Action unavailable';
  }
}

type PendingEdit = { ticket: number, index: number, before: number };

// This page has one mounted editor. Keep unresolved intents across React remounts.
let detachedEdit: (PendingEdit & { delay: number }) | null = null;

function useSession() {
  const [notes, setNotes] = useState<View>();
  const [editing, setEditing] = useState(false);
  const [error, setError] = useState('');
  const [retry, setRetry] = useState(false);
  const generation = useRef(0);
  const delay = useRef(2400);
  const pending = useRef<PendingEdit | null>(null);
  const next = useRef(0);

  function publish(view: View) {
    next.current = Math.max(next.current, view.lastEdit);
    delay.current = 2400;
    setNotes(view);
    pending.current = null;
    detachedEdit = null;
    setRetry(false);
    setError('');
  }

  async function refresh() {
    const current = ++generation.current;
    const request = pending.current;
    setRetry(false);
    try {
      const view = await snapshot(request?.ticket, undefined, delay.current);
      if (current !== generation.current) return;
      if (request && view.lastEdit < request.ticket) throw Error('unconfirmed');
      publish(view);
      if (request && view.revisions[request.index] === request.before) {
        setError('The change was not applied. Try again.');
      }
    } catch {
      if (current !== generation.current) return;
      delay.current = Math.min(delay.current * 2, 38400);
      setRetry(true);
      setError('Could not verify the revisions. Try again.');
    } finally {
      if (current === generation.current) setEditing(false);
    }
  }

  useEffect(() => {
    // A keyed replacement renders before the previous editor has cleaned up.
    pending.current = detachedEdit;
    delay.current = detachedEdit?.delay ?? 2400;
    void refresh();
    return () => {
      ++generation.current;
      if (pending.current) detachedEdit = { ...pending.current, delay: delay.current };
    };
  }, []);

  async function change(index: number) {
    if (!notes || pending.current) return;
    if (next.current >= 0xffffffff) { setError('Edit limit reached'); return; }
    const current = generation.current;
    const ticket = ++next.current;
    pending.current = {ticket, index, before: notes.revisions[index]};
    setEditing(true);
    setError('');
    try {
      const updated = await edit(index, ticket);
      if (updated.lastEdit !== ticket) throw Error('unconfirmed');
      if (current === generation.current) publish(updated);
    } catch {
      // Resolve the original intent through a read, never by repeating the increment.
      if (current === generation.current) await refresh();
    } finally {
      if (current === generation.current) setEditing(false);
    }
  }
  return { notes, change, error, editing: editing || retry || !!pending.current, retry, refresh };
}

// Keep the last detached ticket across React mounts of this page.
type DetachedRun = { ticket: number, delay: number };
let detachedRun: DetachedRun | undefined;

async function reconcile({ ticket, delay }: DetachedRun) {
  const view = await snapshot(undefined, ticket, delay);
  if (view.lastRun < ticket) throw Error('unconfirmed');
  if (view.activeJob !== null) throw 'busy';
  return view.lastRun;
}

function useJob(lastRun = 0) {
  const attempt = useRef<symbol | null>(null);
  const serial = useRef(0);
  const [uncertain, setUncertain] = useState(false);
  const active = useRef<Job | null>(null);
  const [status, setStatus] = useState('Ready');
  const [percent, setPercent] = useState(0);
  const [running, setRunning] = useState(false);

  useEffect(() => () => {
    const previous = active.current;
    active.current = null;
    attempt.current = null;
    if (previous) detachedRun = { ticket: serial.current, delay: 2400 };
    previous?.dispose();
  }, []);

  function cancel() {
    if (!attempt.current) return active.current?.cancel();
    attempt.current = null;
    setRunning(false);
    setStatus('Start cancelled');
  }

  async function resume(previous: DetachedRun) {
    const token = Symbol();
    attempt.current = token;
    setRunning(true);
    setStatus('Checking the previous job…');
    try {
      const confirmed = await reconcile(previous);
      if (attempt.current !== token) return;
      serial.current = Math.max(serial.current, confirmed);
      if (detachedRun === previous) detachedRun = undefined;
    } catch (reason) {
      if (attempt.current === token) {
        if (reason === 'timeout') previous.delay = Math.min(previous.delay * 2, 38400);
        setStatus(reason === 'busy' ? message(reason) : 'Could not verify the job. Try starting it again.');
      }
      return;
    } finally {
      if (attempt.current === token) {
        attempt.current = null;
        setRunning(false);
      }
    }
    void launch();
  }

  function run() {
    if (active.current || attempt.current) return;
    if (detachedRun !== undefined) return resume(detachedRun);
    return launch();
  }

  async function launch() {
    const ticket = Math.max(serial.current, lastRun) + 1;
    if (ticket > 0xffffffff) { setStatus('Job limit reached'); return; }
    serial.current = ticket;
    setUncertain(false);
    setPercent(0);
    setRunning(true);
    setStatus('Checking revisions…');
    const job = startJob(
      // An adapter may deliver its first tick before startJob returns.
      value => queueMicrotask(() => { if (active.current === job) setPercent(value); }),
      () => {
        if (active.current === job) setStatus('Cancellation unconfirmed. Try again.');
      },
      { ticket, uncertain: () => {
        if (active.current !== job) return;
        setUncertain(true);
        setStatus('Result unconfirmed. Check the job status.');
      } },
    );
    active.current = job;
    try {
      const result = await job.result;
      if (active.current !== job) return;
      setPercent(100);
      setStatus('Verified revisions ' + result.revisions.join(' and '));
    } catch (reason) {
      if (active.current === job) setStatus(message(reason));
    } finally {
      if (active.current === job) {
        active.current = null;
        setUncertain(false);
        setRunning(false);
      }
    }
  }
  return { run, uncertain, verify: () => active.current?.verify(), cancel, running, status, percent };
}

export function App() {
  const { notes, change, error, editing, retry, refresh } = useSession();
  const job = useJob(notes?.lastRun);
  return <main>
    <header>TAURI 2.13 &nbsp; / &nbsp; REACT 19</header>
    <h1>Two Notes</h1>
    <p>Edit a note during a check or cancel the job. You can save both revision counters when you close the app.</p>
    <section>{notes?.revisions.map((value, i) =>
      <article key={i}>
        <span>Note {i + 1}</span>
        <strong>Revision {value}</strong>
        <button disabled={editing} onClick={() => void change(i)}>Edit</button>
      </article>
    )}</section>
    {retry && <button onClick={() => void refresh()}>Verify revisions</button>}
    {error && <p role="alert">{error}</p>}
    <div role="status">{job.status}</div>
    <progress max={100} value={job.percent} aria-label="Check progress" />
    <footer>
      <button disabled={!notes || job.running || editing} onClick={() => void job.run()}>Run check</button>
      <button disabled={!job.running} onClick={job.cancel}>Cancel</button>
      {job.uncertain && <button onClick={() => void job.verify()}>Check job status</button>}
    </footer>
  </main>;
}
