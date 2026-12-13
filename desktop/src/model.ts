export interface Stamp { id: number, revision: number }
export interface View {
  stamp: Stamp
  text: string
  dirty: boolean
  name: string
  wrap: boolean
  wrap_revision: number
  external: boolean
  recovered: boolean
  recovery_pending: boolean
  native: boolean
  volatile: boolean
  picker: number
  chosen: boolean
  degraded: boolean
  frame_invalid: boolean
  format_conflict: boolean
  needs_picker: boolean
  retired: Stamp | null
  operation: number[] | null
}
export interface Pulse {
  wrap: boolean
  wrap_revision: number
  action: string | null
  delivery: number | null
  shortcut: boolean
  available: boolean
  external: boolean
  native: boolean
}

export class BufferState {
  view: View
  text: string
  constructor(view: View) {
    this.view = view
    this.text = view.text
  }
  get pending() { return this.view.text !== this.text }
  async flush(write: (stamp: Stamp, text: string) => Promise<[Stamp,boolean]>) {
    if (!this.pending) return
    const { stamp } = this.view
    const text = this.text
    const reply = await write(stamp, text)
    if (!Array.isArray(reply) || reply.length !== 2) throw Error('stale')
    const [next, dirty] = reply
    if (typeof dirty !== 'boolean' || next?.id !== stamp.id ||
        next.revision !== stamp.revision + 1 || (next.revision >>> 0) !== next.revision ||
        (next.id >>> 0) !== next.id) throw Error('stale')
    this.view = { ...this.view, text, stamp: next, dirty, recovery_pending: false }
  }
}

export function command(action: string, stamp: Stamp, pending = true): [string, Record<string, unknown>] {
  switch (action) {
    case 'open': case 'incoming': case 'new':
      return ['open_note', { stamp, kind: action }]
    case 'save': case 'saveAs':
      return ['save_note', { stamp, asNew: action === 'saveAs' }]
    case 'close':
      return ['close_note', {stamp, pending}]
    default: throw Error('invalid_action')
  }
}

const retry = 'Try again.'
const exitAdvice = 'Save a copy and quit.'
const errors: Record<string, string> = {
  cancelled: '',
  'document-changed': retry,
  desynced: 'Conflict. ' + exitAdvice,
  choose_file: 'Try selecting the file again.',
  export_unknown: 'Export unconfirmed. Check the file.',
  pulse: 'Command queue error.',
  timeout: 'No response.',
  read_only_profile: exitAdvice,
  busy: 'Busy.',
  retry,
  conflict: 'File changed. Save a copy.',
  saved_recovery_pending: 'File saved. The draft remains.',
  exists: 'Name already in use.',
  write_failed: 'Write failed.',
  extension: 'Choose a .md or .markdown file.',
  unsupported_file: 'Choose a Markdown file up to 1 MiB.',
  read_only: 'Read-only. Create a copy.',
  encoding: 'Use UTF-8 with LF or CRLF line endings and no NUL characters.',
  too_large: 'Reduce the text to 1 MiB or less.',
  recovery_failed: 'Draft failed. Save the file.',
  database: 'SQLite error. Copy the text.',
  'hotkey-error': 'Shortcut error.'
}
function refused(error: unknown): error is string {
  return error !== 'timeout' && known(error)
}
function known(error: unknown): error is string {
  return typeof error === 'string' && Object.hasOwn(errors, error)
}
export function explain(error: unknown) {
  return known(error)
    ? errors[error] : 'Error. Save a copy.'
}

type Transport = <T>(name: string, args?: Record<string, unknown>) => Promise<T>
type Receipt = { rejection?: string, operation: number[], before: Stamp, kind: string, text: string }

function same(a: Stamp, b: Stamp) {
  return a.id === b.id && a.revision === b.revision
}

function accepted(tx: Receipt, view: View) {
  const operation = view.operation
  if (!operation || operation.length !== tx.operation.length) return false
  if (!tx.operation.every((word, i) => operation[i] === word)) return false
  if (tx.kind === 'open_note') return view.stamp.id === tx.before.id + 1
  const nextId = view.stamp.id === tx.before.id + 1 && tx.kind === 'save_note'
  return (view.stamp.id === tx.before.id || nextId) &&
    view.stamp.revision === tx.before.revision + 1 && view.text === tx.text
}

// Give each sequence of snapshot reads its own bounded backoff.
export function readWindow(base = 2400) {
  let ms = base
  return () => {
    const current = ms
    ms = Math.min(2 * ms, 16 * base)
    return current
  }
}

// A deadline ends the caller's wait. It never cancels a native operation.
export async function bounded<T>(result: Promise<T>, delay = 2400): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const limit = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject('timeout'), delay)
  })
  try {
    return await Promise.race([result, limit])
  } finally {
    clearTimeout(timer)
  }
}

// An incompatible acknowledgement requires the same checks as a missing one.
function unit(reply: unknown) {
  if (reply !== null && reply !== undefined) throw 'timeout'
}

export class Session {
  state: BufferState
  fileError = ''
  pendingWrap?: boolean
  reads = 0
  exiting = false
  #receiptWindow = readWindow()
  #unknown?: Receipt
  #conflict = false
  private send: Transport

  #writing = false
  #saved?: Stamp
  #busyDraft?: {stamp:Stamp, text:string, left:number}
  #retiredDraft?: {stamp:Stamp, text:string, exhausted:boolean}
  #exported?: string
  #delivery?: number | null
  #preserveWindow: () => number
  #retire?: number
  #picker: number
  #delay: number

  constructor(view: View, send: Transport, delay = 2400) {
    this.#picker = view.picker ?? 0
    this.#delay = delay
    this.#preserveWindow = readWindow(delay)
    this.state = new BufferState(view)
    this.send = send
  }

  #accept(view: View, tx: Receipt) {
    const editedDuringSwitch = tx.kind === 'open_note' && tx.text !== this.state.text
    if (editedDuringSwitch || !accepted(tx, view)) {
      this.#unknown = undefined
      this.#conflict = true
      throw 'desynced'
    }
    this.state.view = view
    if (tx.kind !== 'commit_note') this.fileError = ''
    this.#saved = tx.kind === 'save_note' ? view.stamp : undefined
    this.#retiredDraft = undefined
    // A delayed receipt keeps an independent copy valid only for the same document.
    if (view.stamp.id !== tx.before.id || !this.#unknown) this.#exported = undefined
    if (tx.kind === 'open_note') this.state.text = view.text
    this.#unknown = undefined
  }

  #retireDraft(tx: Receipt, stamp: Stamp) {
    // Limit retries per snapshot even if reconciliation spans several polls.
    const prior = this.#retiredDraft
    const exhausted = !!prior && same(prior.stamp, tx.before) && prior.text === tx.text
    this.#retiredDraft = {stamp, text:tx.text, exhausted}
    if (exhausted && tx.text === this.state.text) throw 'retry'
  }

  #retired(view: View, before: Stamp) {
    return view.retired && same(view.retired, before) && !view.operation &&
      view.stamp.id === before.id && view.stamp.revision === before.revision + 1 &&
      view.text === this.state.view.text
  }

  #pause() { return new Promise(resolve => setTimeout(resolve, this.#delay)) }

  // Once a probe could have retired the stamp, wait for a confirmed snapshot.
  async #resolveDialog() {
    for (;;) {
      try {
        return await this.#reconcile()
      } catch (error) {
        if (!this.#unknown) throw error
        await this.#pause()
      }
    }
  }

  async #reconcile() {
    const tx = this.#unknown
    if (!tx) return
    const fresh = await bounded(this.send<View>('desk_view', {fence: tx.before}), this.#receiptWindow())
    if (tx.kind === 'commit_note' && typeof fresh.dirty !== 'boolean') throw 'retry'
    if (this.#retired(fresh, tx.before)) {
      this.state.view = fresh
      this.#unknown = undefined
      if (tx.kind === 'commit_note') this.#retireDraft(tx, fresh.stamp)
      if (tx.kind === 'save_note' && tx.rejection) this.fileError = explain(tx.rejection)
      return 'retired'
    }
    if (same(fresh.stamp, tx.before)) {
      // An unchanged stamp does not retire a delayed switch.
      if (tx.kind !== 'open_note') this.#unknown = undefined
      throw 'retry'
    }
    this.#accept(fresh, tx)
  }

  async #pick(stamp: Stamp | null, operation: number[]) {
    const picker = ++this.#picker
    let probed = false
    const retire = this.#retire === picker - 1 ? this.#retire : undefined
    const payload: Record<string, unknown> = {stamp, operation, picker}
    if (this.#delivery) payload.menu = this.#delivery
    const reply = this.send('pick_save', retire ? {...payload, retire} : payload).then(unit).catch(error => {
      // Only a native rejection establishes that the dialog is finished.
      if (['busy','cancelled','closing','stale','read_only_profile','unsupported_file'].includes(error)) throw error
      return new Promise<never>(() => {})
    })
    const next = readWindow(this.#delay)
    // Never replay the dialog. A busy probe leaves the original promise live.
    for (;;) {
      try {
        await bounded(reply, this.#delay)
        return
      } catch (error) {
        if (error === 'busy') {
          // A lost probe may already have retired this number. Let Rust settle the gap.
          if (probed) this.#retire = picker
          else this.#picker--
        }
        if (error !== 'timeout') throw error
      }
      // If another reply is lost, settle the predecessor before probing the new number.
      if (retire && !probed) {
        const prior = this.send<View>('desk_view', {probe:[retire, operation]})
        if (!await bounded(prior, next()).catch(() => null)) continue
      }
      probed = true
      const probe = this.send<View>('desk_view', {probe:[picker, operation]})
      const view = await bounded(probe, next()).catch(() => null)
      if (!view) continue
      if (view.picker !== picker || view.chosen !== true) throw 'cancelled'
      return
    }
  }

  private async mutate(kind: string, args: Record<string, unknown>) {
    const operation = Array.from(crypto.getRandomValues(new Uint32Array(4)))
    const tx: Receipt = { operation, kind, before: this.state.view.stamp, text: this.state.text }
    if (kind === 'save_note' && (args.asNew || this.state.view.needs_picker)) {
      await this.#pick(tx.before, operation)
    }
    this.#writing = true
    try {
      if (kind === 'commit_note') {
        await this.state.flush((stamp, text) =>
          bounded(this.send<[Stamp,boolean]>(kind, {stamp, text, operation}), this.#delay))
        this.#retiredDraft = undefined
        return
      }
      if (this.#delivery) args.menu = this.#delivery
      const reply = this.send<View>(kind, {...args, operation})
      // A late refusal is diagnostic only after this exact operation has been fenced.
      void reply.catch(error => {
        if (refused(error) && this.#unknown === tx) tx.rejection = error
      })
      const view = await bounded(reply, this.#delay)
      this.#accept(view, tx)
    } catch (error) {
      if (refused(error) || (typeof error === 'string' &&
        ['closing','missing','linked_file','read_failed','limit','invalid_action'].includes(error))) throw error
      this.#receiptWindow = readWindow(this.#delay)
      this.#unknown = tx
      this.reads = 3
      const dialog = kind === 'open_note' && (args.kind !== 'new' || this.state.view.dirty)
      const result = dialog ? await this.#resolveDialog() : await this.#reconcile()
      if (result === 'retired' && kind !== 'commit_note') throw tx.rejection ?? 'retry'
      return result
    } finally {
      this.#writing = false
    }
  }

  get copyOnly() { return !!this.#unknown || this.#conflict || this.state.view.degraded }
  get uncertain() { return this.#writing || !!this.#unknown }
  get recovering() {
    return this.#unknown?.kind === 'commit_note' || this.#unknown?.kind === 'save_note'
  }
  get conflicted() { return this.#conflict }
  get hasCopy() { return this.#exported === this.state.text }

  get canReceive() {
    return !this.state.view.degraded && !this.state.pending && !this.#unknown && !this.#conflict
  }

  async checkpoint() {
    if (this.#conflict) throw 'desynced'
    if (this.#unknown && !this.recovering) throw 'retry'
    const tx = this.#unknown
    const retired = await this.#reconcile() === 'retired'
    if (this.state.pending) await this.#writeDraft()
    if (retired && tx?.kind === 'save_note') throw tx.rejection ?? 'retry'
  }

  get retryPending() {
    const retry = this.#busyDraft
    return !!retry && retry.left > 0 && same(retry.stamp,this.state.view.stamp)
      && this.state.pending && !this.#conflict && !this.uncertain && !this.state.view.degraded
  }

  async retryDraft() {
    if (this.retryPending) await this.#writeDraft()
  }

  async #writeDraft() {
    // Capture a new snapshot for the single follow-up after a verified fence.
    if (await this.#attemptDraft() !== 'retired' || !this.state.pending) return
    if (await this.#attemptDraft() === 'retired') throw 'retry'
  }

  async #attemptDraft() {
    let left = 3
    const {view, text} = this.state
    const busy = this.#busyDraft
    if (busy && same(busy.stamp, view.stamp) && busy.text === text) {
      if (!busy.left) throw 'busy'
      left = busy.left - 1
    }
    const prior = this.#retiredDraft
    if (prior?.exhausted && same(prior.stamp, this.state.view.stamp) &&
        prior.text === this.state.text) throw 'retry'
    this.#busyDraft = undefined
    try {
      return await this.mutate('commit_note', {})
    } catch (error) {
      if (error === 'busy' && !this.uncertain) {
        this.#busyDraft = {stamp:view.stamp, text, left}
      }
      throw error
    }
  }

  async #exportCopy() {
    const text = this.state.text
    const operation = Array.from(crypto.getRandomValues(new Uint32Array(4)))
    await this.#pick(null, operation)
    try {
      unit(await bounded(this.send('export_copy', {text, operation}), this.#delay))
    } catch (error) {
      if (refused(error)) throw error
      throw 'export_unknown'
    }
    this.#exported = text
    return 'exported'
  }

  async #restricted(action: string) {
    const profile = this.state.view.degraded
    const reason = profile ? 'read_only_profile' : 'desynced'
    if (action === 'saveAs') return this.#exportCopy()
    if (action !== 'close' || (!profile && !this.hasCopy)) throw reason
    const current = profile ? this.state.view :
      await bounded(this.send<View>('desk_view'), this.#preserveWindow())
    this.#preserveWindow = readWindow(this.#delay)
    if (!profile && !this.hasCopy) throw reason
    await this.#close(current.stamp, false, true)
  }

  async #close(stamp: Stamp, pending: boolean, preserve?: boolean) {
    const [name, args] = command('close', stamp, pending)
    if (preserve) args.preserve = true
    try {
      unit(await bounded(this.send(name, args), this.#delay))
      this.exiting = true
    } catch (error) {
      if (error === 'closing') { this.exiting = true; return }
      if (error === 'cancelled' || error === 'busy' || error === 'stale') throw error
      await this.#checkClose(stamp)
    }
  }

  async #checkClose(fence: Stamp) {
    const next = readWindow(this.#delay)
    // The native guard rejects probes during a dialog. A successful fence
    // invalidates any late close before editing can resume.
    for (;;) {
      try {
        const view = await bounded(this.send<View>('desk_view', {fence}), next())
        this.#resume(view, fence)
        return
      } catch (error) {
        if (error === 'closing') { this.exiting = true; return }
        await this.#pause()
      }
    }
  }

  #resume(view: View, fence: Stamp) {
    if (!same(fence, this.state.view.stamp)) return
    if (same(view.stamp, fence)) throw 'retry'
    if (!this.#retired(view, fence)) {
      this.#conflict = true
      return
    }
    // A close fence changes the stamp without starting a new retry budget.
    for (const draft of [this.#busyDraft, this.#retiredDraft]) {
      if (draft && same(draft.stamp, fence)) draft.stamp = view.stamp
    }
    if (this.#saved && same(this.#saved, fence)) this.#saved = view.stamp
    this.state.view = view
  }

  async observe<T>(read: Promise<T>, delay = this.#delay) {
    try {
      return await bounded(read, delay)
    } catch (error) {
      // While the native preference write is running, its warning covers transient reads.
      if (this.pendingWrap !== undefined && (error === 'busy' || error === 'timeout')) return
      throw error
    }
  }

  syncWrap(p: Pick<View,'wrap'|'wrap_revision'>) {
    const v = this.state.view
    const n = p.wrap_revision
    // Equal revisions carry no new information. Ignore incomplete pairs.
    if (typeof p.wrap !== 'boolean' || (n >>> 0) !== n || n <= (v.wrap_revision ?? -1)) return
    v.wrap = p.wrap
    v.wrap_revision = n
  }

  async #toggleWrap() {
    const view = this.state.view
    const value = !view.wrap
    const expected = view.wrap_revision ?? 0
    if (view.wrap_revision == null && this.pendingWrap !== undefined) throw 'busy'
    try {
      unit(await bounded(this.send('set_wrap', {value, expected}), this.#delay))
      view.wrap = value
      view.wrap_revision = expected + 1
    } catch (error) {
      if (error !== 'timeout') throw error
      this.pendingWrap = value
      const latest = await this.observe(this.send<View>('desk_view'))
      if (latest) this.syncWrap(latest)
    }
  }

  async #saveFile(action: string) {
    // Reconcile the previous operation without repeating an accepted file write.
    const tx = this.#unknown
    const b = this.state
    if (tx && await this.#reconcile() === 'retired' && tx.kind === 'save_note') throw tx.rejection ?? 'retry'
    if (tx && tx.before.id !== b.view.stamp.id && b.pending) throw 'document-changed'
    if (action === 'save' && this.#saved && same(this.#saved,b.view.stamp) && !b.pending) {
      if (b.view.external) throw 'conflict'
      return 'reconciled'
    }
    const [name, args] = command(action, b.view.stamp)
    await this.mutate(name, {...args, pending:b.pending ? b.text : null})
  }

  async action(action: string, copyOnly = false, delivery?: number | null) {
    this.#delivery = delivery
    if (this.#conflict || this.state.view.degraded) return this.#restricted(action)
    if (action === 'save' && this.recovering) return this.#saveFile(action)
    if ((copyOnly || this.#unknown) && action === 'saveAs') return this.#exportCopy()
    if (this.#unknown && action === 'close' && this.hasCopy) {
      // Consume the prior receipt before a close probe can retire its revision.
      const id = this.state.view.stamp.id
      await this.#reconcile()
      if (id !== this.state.view.stamp.id) return 'reconciled'
      return this.#restricted(action)
    }
    if (this.#unknown) {
      if (this.recovering) await this.checkpoint()
      else if (await this.#reconcile() === 'retired') throw 'retry'
      return 'reconciled'
    }
    const b = this.state
    if (action === 'close') return this.#close(b.view.stamp, b.pending, this.hasCopy)
    if (action === 'wrap') return this.#toggleWrap()
    if (action === 'save' || action === 'saveAs') return this.#saveFile(action)
    // An explicit switch may retry after the automatic busy budget is spent.
    this.#busyDraft = undefined
    await this.checkpoint()
    const [name, args] = command(action, b.view.stamp)
    await this.mutate(name, args)
  }
}
