import { invoke } from '@tauri-apps/api/core'
import { bounded, readWindow, Session, explain, type Pulse, type View } from './model'

const box = document.querySelector('textarea')!
const buttons = document.querySelectorAll<HTMLButtonElement>('nav button')
const el = (id: string) => document.getElementById(id)!
const conflict = explain('conflict')
const startup = readWindow()
let polling = false
let pollWindow = readWindow()
let session: Session | undefined
let failure = ''
const checked = el('checked') as HTMLButtonElement
checked.onclick = () => { checked.hidden = true; render() }
let queue = Promise.resolve()
let queued = 0
let timer = 0
let deadline = 0
let flushQueued = false
let displayedCopy = false
let received: number | null = null
let copyOffered = 0
let wrapQueued = false

function statusText(session: Session) {
  const {pending,view} = session.state
  if (session.conflicted) return 'Version conflict'
  if (session.uncertain || (view.dirty && typeof view.volatile !== 'boolean')) return 'Write unconfirmed'
  if (view.degraded) return 'Read-only'
  if (pending || (view.dirty && view.volatile === true)) return 'Changes in memory'
  if (view.recovery_pending) return 'Draft still on disk'
  return view.dirty ? 'Draft saved in SQLite' : 'No changes'
}

function render() {
  const state = session?.state
  if (!state || !session) { el('notice').textContent = failure; return }
  displayedCopy = session.copyOnly
  if (displayedCopy) copyOffered++
  const manual = session.recovering ? !session.reads : session.uncertain && displayedCopy
  const fileError = session.fileError
  const v = state.view
  if (v.wrap === session.pendingWrap) session.pendingWrap = undefined
  const dirty = state.pending || v.dirty || session.uncertain || session.conflicted
  const restricted = v.degraded || session.conflicted
  buttons.forEach(b => {
    const action = b.dataset.action
    b.disabled = action === 'saveAs' ? displayedCopy && !checked.hidden : restricted || (wrapQueued && action === 'wrap')
  })
  box.readOnly = !!v.degraded
  el('name').textContent = (dirty ? '● ' : '') + v.name
  el('notice').textContent = [
    session.pendingWrap !== undefined && 'Word wrap unconfirmed.',
    !checked.hidden && explain('export_unknown'),
    failure, fileError !== failure && fileError,
    manual ? 'Click Save to verify or Save As… to save a copy.' : '',
    v.degraded && explain('read_only_profile'),
    v.format_conflict && 'LF/CRLF mismatch. The copy will preserve the original bytes.',
    v.frame_invalid && 'Unknown window position.',
    session.conflicted && !session.hasCopy && failure !== explain('desynced') ? explain('desynced') : '',
    session.hasCopy && (restricted || session.uncertain) &&
      'Copy saved. ' + (v.volatile === true ? 'The draft will be lost on exit.' :
        'The draft will remain after saving.'),
    v.volatile === true ? 'Drafts are kept in memory only.' :
      v.volatile !== false && dirty && 'Disk write unconfirmed.',
    v.recovery_pending && explain('saved_recovery_pending'),
    v.external && conflict,
    v.recovered && 'Choose a new name.'
  ].filter(Boolean).join(' ')
  el('status').textContent = statusText(session)
  el('watch').textContent = v.native ? 'Watching file' : 'Polling file'
  box.wrap = v.wrap ? 'soft' : 'off'
  el('wrap').setAttribute('aria-pressed', String(v.wrap))
}

function load(view: View) {
  session = new Session(view, invoke)
  box.value = view.text
}

function schedule(task: () => Promise<void>) {
  queued++
  queue = queue.then(() => session?.exiting ? undefined : task()).catch(error => { failure = explain(error) }).finally(() => {
    queued--
    if (!session?.exiting && !(task === tick && polling)) render()
  })
}

function clearTimers() {
  window.clearTimeout(timer)
  window.clearTimeout(deadline)
  deadline = 0
}

function queueFlush() {
  // Both timers may fire while the poll is still ahead of us.
  if (flushQueued) return
  flushQueued = true
  schedule(flush)
}

async function flush() {
  flushQueued = false
  clearTimers()
  if (!session || session.conflicted || session.state.view.degraded) return
  if (!session.state.pending && !session.recovering) return
  await session.checkpoint()
  failure = ''
}

function freeze(value: boolean) {
  if (value) el('status').textContent = 'Waiting…'
  checked.disabled = value
  box.readOnly = value
  buttons.forEach(b => { b.disabled = value })
}

function target() {
  const b = session!.state
  return {id:b.view.stamp.id, text:b.text, offer:copyOffered, copyOnly:displayedCopy || session!.copyOnly}
}

async function execute(action: string, before: ReturnType<typeof target>, delivery?: number | null) {
  if (!session) return
  if (action === 'hotkey-error' || action === 'document-changed') throw action
  const file = action === 'save' || action === 'saveAs'
  const b = session.state
  const switched = before.id !== b.view.stamp.id
  if (switched && (action === 'new' || action === 'open' || (action === 'close' && before.copyOnly))) throw 'document-changed'
  if (file && (switched || before.text !== b.text)) throw 'document-changed'
  const copy = action === 'saveAs' && (before.copyOnly || session.copyOnly)
  if (copy && !checked.hidden) return
  const resume = session.uncertain
  if (action === 'wrap' && !resume) {
    failure = ''
    await session.action(action)
    return
  }
  freeze(true)
  try {
    failure = ''
    const result = await session.action(action, before.copyOnly, delivery)
    if (result === 'exported' && !session.copyOnly) failure = 'Copy saved.'
    if (result === 'exported' && !session.hasCopy) failure = 'Text changed. Export again.'
    if (result === 'reconciled') failure = 'Confirmed.'
  } catch (error) {
    if (copy && error === 'export_unknown') { checked.hidden = false; return }
    if (file && !copy && error !== 'cancelled' && !session.uncertain) session.fileError = explain(error)
    throw error
  } finally {
    // A switch can succeed even when a later step fails.
    if (box.value !== session.state.text) box.value = session.state.text
    if (!session.exiting) {
      freeze(false)
      box.focus()
      // A confirmed Save As continues the same buffer with a new ID.
      // An actual Open either replaces the buffer or blocks flush as a conflict.
      if (resume && !session.uncertain && b.pending && !session.conflicted) queueFlush()
    }
  }
}

async function tick() {
  if (!session) {
    load(await bounded(invoke<View>('desk_view'), startup()))
    failure = ''
    freeze(false)
    box.focus()
    return
  }
  const before = target()
  if (session.recovering && session.reads > 0) {
    session.reads--
    try {
      await session.checkpoint()
      failure = ''
    } catch (error) {
      failure = explain(error)
    }
  }
  // Wait outside the mutation queue. Only delivery and state changes serialize.
  polling = true
  const current = session
  const {id, revision} = current.state.view.stamp
  current.observe(invoke<Pulse>('next_action', {ack:received}), pollWindow())
    .then(p => {
      if (!p) return
      pollWindow = readWindow()
      schedule(async () => {
        if (session === current && current.state.view.stamp.id === id) {
          await receive(current, p, before, revision)
        }
      })
    }, error => schedule(async () => { throw error }))
    .finally(() => { polling = false })
}

async function receive(session: Session, p: Pulse, before: ReturnType<typeof target>, revision: number) {
  const id = p.delivery
  if (p.action && p.action !== 'incoming'
      ? !Number.isInteger(id) || !id || id < 1 || id > 0xffffffff
      : id != null) throw 'pulse'
  // Only the file observation expires on a newer revision. Keep menu and wrap delivery.
  const v = session.state.view
  if (v.stamp.revision === revision && typeof p.external === 'boolean') {
    if (v.external && !p.external && session.fileError === conflict) {
      session.fileError = ''
      if (failure === conflict) failure = ''
    }
    v.external = p.external
    if (typeof p.native === 'boolean') v.native = p.native
  }
  session.syncWrap(p)
  el('hotkey').textContent = p.shortcut ? 'Ctrl/Cmd+Shift+F9' :
    p.available ? 'Disabled' : 'Unavailable'
  await deliver(session, p, before)
}

async function deliver(current: Session, p: Pulse, before: ReturnType<typeof target>) {
  // Only an empty poll begun in normal mode can clear an earlier export prompt.
  if (!before.copyOnly && before.offer === copyOffered && (!p.action || p.action === 'incoming')) copyOffered = 0
  const duplicate = p.delivery != null && received === p.delivery
  const deferred = p.action === 'incoming' && !current.canReceive
  if (p.action && !duplicate && !deferred) {
    // Acknowledge receipt even on user cancellation. Never replay a file action.
    if (p.delivery != null) received = p.delivery
    // A native click can predate the poll. Require a fresh choice if its mode is ambiguous.
    if (p.action === 'saveAs' && copyOffered && !before.copyOnly) {
      copyOffered = 0
      throw 'document-changed'
    }
    await execute(p.action, before, p.delivery)
    return
  }
  if (current.retryPending) {
    await current.retryDraft()
    failure = ''
  }
}

box.addEventListener('input', () => {
  if (!session || session.state.view.degraded || box.readOnly) return
  session.state.text = box.value
  render()
  window.clearTimeout(timer)
  if (!deadline) deadline = window.setTimeout(queueFlush, 2500)
  timer = window.setTimeout(queueFlush, 350)
})
buttons.forEach(b => b.addEventListener('click', () => {
  const action = b.dataset.action!
  const before = target()
  if (action !== 'wrap') return schedule(() => execute(action, before))
  // Only accept one toggle for the displayed preference. Keep typing enabled.
  if (wrapQueued) return
  wrapQueued = b.disabled = true
  schedule(async () => {
    try { await execute(action, before) }
    finally { wrapQueued = false }
  })
}))
freeze(true)
schedule(tick)
window.setInterval(() => { if (!queued && !polling) schedule(tick) }, 450)
