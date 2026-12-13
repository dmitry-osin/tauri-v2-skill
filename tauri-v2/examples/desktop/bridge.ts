import { Channel, invoke } from '@tauri-apps/api/core';

export type Notes = { revisions: [number, number] };
export type Tick = { id: number, percent: number };
export type Job = { result: Promise<Notes>, cancel: () => void, dispose: () => void, verify: () => Promise<void> };
type Unlisten = () => Promise<void> | void;

function validCounter(x: unknown): x is number {
  return typeof x === 'number' && Number.isInteger(x) && x >= 0 && x <= 0xffffffff;
}

export function parseNotes(value: unknown): Notes {
  const values = (value as Partial<Notes> | null)?.revisions;
  if (!Array.isArray(values) || values.length !== 2 || !values.every(validCounter)) {
    throw new Error('invalid_response');
  }
  return { revisions: [values[0], values[1]] };
}

export type View = Notes & { lastEdit: number, lastRun: number, activeJob: number | null, progress?: number };

function parseView(value: unknown): View {
  const view = parseNotes(value);
  const { lastEdit, lastRun, activeJob, progress } = value as View;
  if (!validCounter(lastEdit) || !validCounter(lastRun) ||
      !(activeJob === null || (validCounter(activeJob) && activeJob > 0 && activeJob <= lastRun))) {
    throw new Error('invalid_response');
  }
  if (progress === undefined) return { ...view, lastEdit, lastRun, activeJob };
  if (activeJob === null || !validCounter(progress) || progress > 99) throw Error('invalid_progress');
  return { ...view, lastEdit, lastRun, activeJob, progress };
}

async function bounded<T>(result: Promise<T>, delay = 2400): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject('timeout'), delay);
  });
  try {
    return await Promise.race([result, timeout]);
  } finally {
    clearTimeout(timer);
  }
}

// Keep one deadline per reader. A completed read restores the initial deadline.
export const snapshot = (retireEdit?: number, retireRun?: number, delay = 2400) =>
  bounded(invoke<unknown>('session_view', { retireEdit, retireRun }), delay).then(parseView);
export const edit = (index: number, ticket: number) =>
  bounded(invoke<unknown>('edit_note', { index, ticket })).then(parseView);

type Observer = { ticket: number, uncertain: () => void };

type Probe = 'active' | 'idle' | 'unknown';

function trackResult(ticket: number, uncertain: () => void) {
  let delay = 2400;
  let finished = false;
  let overdue = false;
  let covered = false;
  let checking: Promise<Probe> | undefined;
  let stop!: (reason: string) => void;
  const retired = new Promise<never>((_, reject) => { stop = reject; });

  function idle(): Probe {
    if (stream) retireStream();
    stop('unconfirmed');
    return 'idle';
  }

  function observe(current: View) {
    if (finished || current.activeJob !== null || current.lastRun < ticket) return;
    covered = true;
    if (overdue && !checking) idle();
  }

  async function check(): Promise<Probe> {
    uncertain();
    try {
      const current = await snapshot(undefined, ticket, delay);
      delay = 2400;
      if (finished || current.lastRun < ticket) return 'unknown';
      if (current.activeJob === ticket) return 'active';
      if (current.activeJob !== null) return 'unknown';
      return idle();
    } catch {
      delay = Math.min(delay * 2, 38400);
      return 'unknown';
    }
  }

  // A cancellation may join an already pending status read.
  function probe(): Promise<Probe> {
    if (finished) return Promise.resolve('unknown');
    checking ??= check().finally(() => { checking = undefined; });
    return checking;
  }

  const verify = async () => { await probe(); };
  const watch = setTimeout(() => {
    overdue = true;
    void verify();
  }, 8000);
  const finish = () => { finished = true; clearTimeout(watch); };
  const waiting = () => covered && (!overdue || !!checking);
  return { retired, verify, probe, finish, observe, waiting };
}

// A single trusted page owns one lazy channel. The native session retains
// its matching sender, including its message index, between jobs.
let stream: Channel<Tick> | undefined;
let snapshotsOnly = false;

function retireStream() {
  snapshotsOnly = true;
  if (stream) stream.onmessage = () => {};
  stream = undefined;
}
const routes = new Map<number, (tick: Tick) => void>();

function progressChannel() {
  if (snapshotsOnly) return 'snapshot';
  stream ??= new Channel<Tick>(tick => routes.get(tick?.id)?.(tick));
  return stream;
}

async function launch(ticket: number) {
  const request = {
    ticket,
    get onProgress() { return progressChannel(); },
  };
  return invoke<unknown>('run_job', request);
}

// Reads never retire a ticket. A stalled stream cannot block the next job.
function followProgress(
  id: number, receive: (tick: Tick) => void, paused: () => boolean,
  observe: (current: View) => void,
) {
  let silent = 0;
  let reading = false;
  let stopped = false;

  async function poll() {
    if (stopped || reading || paused()) return;
    if (!snapshotsOnly && ++silent < 4) return;
    reading = true;
    try {
      const current = await snapshot();
      if (stopped || paused()) return;
      observe(current);
      if (current.activeJob !== id || current.progress === undefined) return;
      if (!snapshotsOnly && silent < 4) return;
      if (!snapshotsOnly) retireStream();
      receive({id, percent: current.progress});
    } catch {
      // A failed read cannot establish that the job has ended.
    } finally {
      reading = false;
    }
  }

  const timer = setInterval(() => void poll(), 250);
  return {
    heard: () => { silent = 0; },
    stop: () => { stopped = true; clearInterval(timer); },
  };
}

export function startJob(
  render: (percent: number) => void,
  onCancelFailure: () => void = () => {},
  observer: Observer,
): Job {
  const {ticket, uncertain} = observer;
  if (!validCounter(ticket) || !ticket) throw Error('invalid_ticket');
  if (routes.has(ticket)) throw Error('duplicate_ticket');
  const id = ticket;
  let highest = -1;
  let closed = false;
  let cancelRequested = false;
  let checkedInactive = false;
  const monitor = trackResult(ticket, uncertain);

  async function sendCancel(): Promise<void> {
    try {
      const reply = await bounded(invoke('cancel_job', { id }));
      if (reply !== null && reply !== undefined) throw Error('invalid_cancel');
      return;
    } catch (reason) {
      if (closed) return;
      if (reason === 'inactive' && !checkedInactive) {
        checkedInactive = true;
        const outcome = await monitor.probe();
        if (closed || outcome === 'idle') return;
        if (outcome === 'active') return sendCancel();
      }
      cancelRequested = false;
      onCancelFailure();
    }
  }

  const cancel = () => {
    if (closed || cancelRequested) return;
    cancelRequested = true;
    void sendCancel();
  };
  const receive = (tick: Tick) => {
    if (closed || cancelRequested || tick?.id !== id || !validCounter(tick.percent) || tick.percent > 100) return;
    const percent = Math.min(99, tick.percent);
    if (percent <= highest) return;
    highest = percent;
    render(percent);
  };
  const progress = followProgress(id, receive, () => cancelRequested || monitor.waiting(), monitor.observe);
  const route = (tick: Tick) => {
    progress.heard();
    receive(tick);
  };
  routes.set(id, route);
  const detach = () => {
    progress.stop();
    if (routes.get(id) === route) routes.delete(id);
  };
  const dispose = () => {
    detach();
    cancel();
  };
  const task = launch(ticket).then(parseNotes).catch(reason => {
    if (reason === 'receiver_closed') retireStream();
    if (['busy','cancelled','closing','stale','worker_failed','receiver_closed','retired'].includes(reason)) {
      throw reason;
    }
    // A transport failure can precede admission. Settle the ticket before
    // issuing another one so there is no gap in the sequence.
    void monitor.verify();
    return monitor.retired;
  });
  const result = Promise.race([task, monitor.retired]).finally(() => {
    closed = true;
    detach();
    monitor.finish();
  });
  return { result, cancel, dispose, verify: monitor.verify };
}

// Useful for screens with event grants. The demo itself needs no event permission.
export function subscribeSafely(
  subscribe: (refresh: () => void) => Promise<Unlisten>,
  refresh: () => void,
  report: () => void,
): () => void {
  let live = true;
  let stop: Unlisten | undefined;
  const remove = (fn: Unlisten) => { void Promise.resolve().then(fn).catch(report); };
  void subscribe(() => { if (live) refresh(); }).then(fn => {
    if (live) stop = fn;
    else remove(fn);
  }).catch(() => { if (live) report(); });
  return () => {
    if (!live) return;
    live = false;
    if (stop) remove(stop);
  };
}
