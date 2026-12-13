import test from 'node:test'
import assert from 'node:assert/strict'
import { Session, BufferState, command, explain } from './src/model.ts'

const stamp = { id: 2, revision: 1 }
const next = { id: 2, revision: 2 }
const initial = { text: 'a', stamp, dirty: false }

test('a late acknowledgement never overwrites a newer edit', async () => {
  const b = new BufferState(initial)
  b.text = 'b'
  const done = b.flush(async () => [next, true])
  b.text = 'c'
  await done
  assert.equal(b.view.text,'b')
  assert.equal(b.text,'c')
  assert.equal(b.pending,true)
  await b.flush(async s => [{ ...s, revision: 3 }, false])
  assert.equal(b.pending,false)
  assert.equal(b.view.dirty,false)
})
test('failed checkpoints remain retryable', async () => {
  const b = new BufferState(initial)
  b.text = 'changes'
  await assert.rejects(b.flush(async () => { throw Error('database') }))
  assert.equal(b.pending,true)
  assert.deepEqual(b.view,initial)
})
test('wrong document or revision cannot advance a stamp', async () => {
  const b = new BufferState(initial)
  b.text = 'changes'
  for (const bad of [stamp, { id: 3, revision: 2 }]) {
    await assert.rejects(b.flush(async () => [bad,true]), /stale/)
  }
  assert.equal(b.pending,true)
})
test('unchanged text requires no write', async () => {
  await new BufferState(initial).flush(() => assert.fail())
})
test('external requests contain no path and cannot direct a write', () => {
  assert.deepEqual(command('incoming', stamp), ['open_note',{ stamp, kind: 'incoming' }])
  assert.throws(() => command('/tmp/secret.md', stamp))
})
test('Save As and Save use separate modes', () => {
  assert.equal(command('saveAs', stamp)[1].asNew, true)
  assert.equal(command('save', stamp)[1].asNew, false)
})
test('errors and cancel do not expose raw strings', () => {
  assert.equal(explain('cancelled'),'')
  assert.doesNotMatch(explain('/home/a/secret'),/secret/)
  assert.match(explain('conflict'),/changed/)
})

test('failed recovery cannot veto saving the current buffer or closing with consent', async () => {
  for (const action of ['save','saveAs','close']) {
    const calls = []
    const session = new Session(initial, async (cmd, args) => {
      calls.push(cmd)
      if (cmd === 'pick_save') return
      if (cmd === 'commit_note') throw 'recovery_failed'
      if (cmd === 'close_note') {
        assert.equal(args.pending, true)
        throw 'cancelled'
      }
      assert.equal(args.pending, 'current')
      assert.equal(args.asNew, action === 'saveAs')
      return {...initial, operation:args.operation, stamp:next, text:args.pending}
    })
    session.state.text = 'current'
    await assert.rejects(session.checkpoint(), e => e === 'recovery_failed')
    if (action === 'close') {
      await assert.rejects(session.action(action), e => e === 'cancelled')
      assert.equal(session.state.pending,true)
    } else {
      await session.action(action)
      assert.equal(session.state.pending,false)
    }
    assert.deepEqual(calls,['commit_note',...(action==='saveAs'?['pick_save']:[]),action === 'close' ? 'close_note' : 'save_note'])
  }
})

test('lost commit response preserves newer input', async () => {
  let core = initial
  const session = new Session(initial, async (cmd, args) => {
    if (cmd === 'desk_view') return core
    core = {...initial,stamp:next,operation:args.operation,text:args.text}
    throw Error('lost')
  })
  session.state.text='first'
  const result = session.checkpoint()
  await Promise.resolve()
  session.state.text='second'
  await result
  assert.equal(session.state.view.text,'first')
  assert.equal(session.state.text,'second')
  assert.equal(session.state.pending,true)
})

test('lost save or open is reconciled without a duplicate mutation', async () => {
  for (const action of ['save','saveAs','open']) {
    let calls=0, core
    const session = new Session(initial, async (cmd,args) => {
      if (cmd === 'desk_view') return core
      if (cmd === 'pick_save') return
      calls++
      const opening = action === 'open'
      const stamp = action === 'save' ? next : {id:3,revision:opening ? 0 : 2}
      core = {...initial,stamp,operation:args.operation,text:opening ? 'opened' : 'a'}
      throw Error('lost')
    })
    await session.action(action)
    assert.equal(calls,1)
    assert.equal(session.state.view,core)
    assert.equal(session.state.text,core.text)
  }
})

test('an unrelated receipt never overwrites local edits', async () => {
  let exported
  const session = new Session(initial, async (cmd,args) => {
    if (cmd === 'desk_view') return {...initial,stamp:next,text:'unrelated',operation:null}
    if (cmd === 'pick_save') return
    if (cmd === 'export_copy') { exported=args.text; return }
    throw 'stale'
  })
  session.state.text='preserve'
  await assert.rejects(session.checkpoint(),e => e === 'desynced')
  await assert.rejects(session.action('save'),e => e === 'desynced')
  assert.equal(await session.action('saveAs'),'exported')
  assert.equal(exported,'preserve')
  assert.equal(session.state.text,'preserve')
})

test('retry after delayed reconciliation does not save twice', async () => {
  let saved, reads=0, writes=0
  const session = new Session(initial, async (cmd,args) => {
    if (cmd === 'desk_view') {
      if (++reads === 1) throw Error('offline')
      return saved
    }
    writes++
    saved={...initial,stamp:next,operation:args.operation}
    throw Error('lost')
  })
  await assert.rejects(session.action('save'),/offline/)
  assert.equal(await session.action('save'),'reconciled')
  assert.equal(writes,1)
})

test('late open cannot transfer intervening edits to a different file', async () => {
  let opened, reads=0, orphan
  const probe = Promise.withResolvers()
  const session = new Session(initial, async (cmd,args) => {
    if (cmd === 'pick_save') return
    if (cmd === 'export_copy') { orphan=args.text; return }
    if (cmd === 'desk_view') {
      if (++reads === 1) throw Error('offline')
      return probe.promise
    }
    assert.equal(cmd,'open_note')
    opened = {stamp:{id:3,revision:0},text:'B',operation:args.operation}
    throw Error('lost')
  },10)
  const opening = session.action('open')
  await new Promise(resolve=>setImmediate(resolve))
  assert.equal(session.uncertain,true)
  session.state.text = 'later edits in A'
  assert.equal(session.canReceive,false)
  await assert.rejects(session.checkpoint(),e => e === 'retry')
  probe.resolve(opened)
  await assert.rejects(opening,e => e === 'desynced')
  assert.equal(reads,2)
  await assert.rejects(session.action('save'),e => e === 'desynced')
  await session.action('saveAs')
  assert.equal(orphan,'later edits in A')
  assert.equal(session.state.view,initial)
})
test('a late checkpoint reply cannot overwrite the next revision', {timeout:1000}, async () => {
  const wait = Promise.withResolvers()
  let core = initial, writes = 0
  const s = new Session(initial, async (cmd,args) => {
    if (cmd === 'desk_view') return core
    assert.equal(cmd,'commit_note')
    const stamp = {id:2,revision:++writes + 1}
    core = {...initial,stamp,operation:args.operation,text:args.text,dirty:true}
    return writes === 1 ? wait.promise : [stamp,true]
  }, 15)
  s.state.text='first'
  await s.checkpoint()
  s.state.text='later'
  await s.checkpoint()
  wait.resolve([next,true])
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(s.state.view.text,'later')
  assert.equal(s.state.view.stamp.revision,3)
  assert.equal(writes,2)
})

test('an uncertain read times out, leaving an independent export available', {timeout:1000}, async () => {
  const calls=[]
  const s = new Session(initial, async (cmd,args) => {
    calls.push(cmd)
    if (cmd === 'pick_save') return
    if (cmd === 'export_copy') { assert.equal(args.text,'local'); return }
    return new Promise(()=>{})
  },10)
  s.state.text='local'
  await assert.rejects(s.checkpoint(),e => e==='timeout')
  assert.equal(s.uncertain,true)
  assert.equal(await s.action('saveAs'),'exported')
  assert.deepEqual(calls,['commit_note','desk_view','pick_save','export_copy'])
  assert.equal(s.canReceive,false)
})

test('an unresolved operation blocks clean status even after undo', async () => {
  let core=initial, reads=0, writes=0
  const gate=Promise.withResolvers()
  const s=new Session(initial, async (cmd,args)=>{
    if (cmd==='desk_view') {
      if (++reads===1) throw Error('offline')
      return core
    }
    const stamp={id:2,revision:++writes+1}
    core={...initial,text:args.text,dirty:args.text!=='a',stamp,operation:args.operation}
    return writes===1 ? gate.promise : [stamp,core.dirty]
  })
  s.state.text='b'
  const result=s.checkpoint()
  await new Promise(resolve=>setImmediate(resolve))
  s.state.text='a'
  gate.reject(Error('offline'))
  await assert.rejects(result,/offline/)
  assert.equal(s.uncertain,true)
  await s.checkpoint()
  await s.checkpoint()
  assert.equal(writes,2)
  assert.equal(core.text,'a')
  assert.equal(s.uncertain,false)
  assert.equal(s.canReceive,true)
})

test('conflict exit requires a current export and preserves the other draft', async () => {
  const other={...initial,text:'other',stamp:next,dirty:true,operation:null}
  const exits=[]
  let cancel=true
  const s=new Session(initial, async (cmd,args)=>{
    if (cmd==='desk_view') return other
    if (cmd==='pick_save') return
    if (cmd==='export_copy') return
    if (cmd==='close_note') {
      exits.push(args)
      if (cancel) throw 'cancelled'
      return
    }
    throw 'stale'
  })
  s.state.text='mine'
  await assert.rejects(s.checkpoint(),e=>e==='desynced')
  await assert.rejects(s.action('close'),e=>e==='desynced')
  await s.action('saveAs')
  await assert.rejects(s.action('close'),e=>e==='cancelled')
  s.state.text='edit after export'
  await assert.rejects(s.action('close'),e=>e==='desynced')
  assert.equal(exits.length,1)
  await s.action('saveAs')
  cancel=false
  await s.action('close')
  assert.deepEqual(exits[1],{stamp:next,pending:false,preserve:true})
  assert.equal(other.text,'other')
})

test('recovery-only actions export and close without touching SQLite', async ()=>{
  const calls=[]
  const s=new Session({...initial,degraded:true},async (cmd,args)=>{calls.push([cmd,args])})
  for(const name of ['new','open','incoming','save','wrap']) {
    await assert.rejects(s.action(name),e=>e==='read_only_profile')
  }
  await s.action('saveAs')
  await s.action('close')
  const operation=calls[0][1].operation
  assert.equal(operation.length,4)
  assert.deepEqual(calls,[['pick_save',{stamp:null,operation,picker:1}],['export_copy',{text:'a',operation}],['close_note',{stamp,pending:false,preserve:true}]])
})
for(const first of ['save_note','commit_note']) {
  test('reconnect checkpoints current buffer after a lost '+first+' without replaying file writes', async()=>{
    const calls=[]
    let online=false
    let snapshot
    const s=new Session(initial,async (cmd,args)=>{
      calls.push(cmd)
      if (cmd==='desk_view') {
        if(!online) throw Error('offline')
        return snapshot
      }
      if(!online) {
        snapshot=first==='save_note'
          ? {...initial,stamp:next,text:'saved',operation:args.operation}
          : {...initial,stamp:next,retired:stamp,operation:null}
        throw Error('lost')
      }
      assert.equal(cmd,'commit_note')
      assert.deepEqual(args.stamp,next)
      assert.equal(args.text,'latest')
      return [{id:2,revision:3},true]
    })
    s.state.text=first==='save_note'?'saved':'latest'
    await assert.rejects(first==='save_note'?s.action('save'):s.checkpoint(),/offline/)
    s.state.text='latest'
    online=true
    assert.ok(s.recovering)
    await s.checkpoint()
    assert.equal(s.state.view.text,'latest')
    assert.equal(s.state.pending,false)
    assert.deepEqual(calls,[first,'desk_view','desk_view','commit_note'])
  })
}

test('repeated retired checkpoint attempts stop after one fresh send',async()=>{
  let core=initial, writes=0
  const s=new Session(initial,async(cmd,args)=>{
    if(cmd==='desk_view') return core
    writes++
    core={...initial,stamp:{id:2,revision:args.stamp.revision+1},retired:args.stamp,operation:null}
    throw Error('not delivered')
  })
  s.state.text='latest'
  await assert.rejects(s.checkpoint(), e=>e==='retry')
  assert.equal(writes,2)
  assert.equal(s.state.pending,true)
  assert.equal(s.uncertain,false)
})
test('an unaccepted file write expires without an automatic replay',async()=>{
  let sends=0
  const s=new Session(initial,async(cmd,args)=>{
    if(cmd==='desk_view') return {...initial,stamp:next,retired:stamp,operation:null}
    assert.equal(cmd,'save_note')
    sends++
    return new Promise(()=>{})
  },15)
  s.state.text='local'
  await assert.rejects(s.action('save'),e=>e==='retry')
  assert.equal(sends,1)
  assert.equal(s.state.pending,true)
  assert.equal(s.state.text,'local')
  assert.deepEqual(s.state.view.stamp,next)
})

test('picker cancellation does not start a write or reconciliation',async()=>{
  const calls=[]
  const s=new Session(initial,async name=>{calls.push(name);throw 'cancelled'})
  s.state.text='b'
  await assert.rejects(s.action('saveAs'),e=>e==='cancelled')
  assert.deepEqual(calls,['pick_save'])
  assert.equal(s.uncertain,false)
  assert.equal(s.state.pending,true)
})

test('busy replay is bounded and limited to the latest draft',async()=>{
  const writes=[]
  const s=new Session(initial,async(cmd,args)=>{
    assert.equal(cmd,'commit_note')
    writes.push(args.text)
    throw 'busy'
  })
  s.state.text='b'
  await assert.rejects(s.checkpoint(),e=>e==='busy')
  s.state.text='c'
  for(let i=0;i<4;i++) await assert.rejects(s.retryDraft(),e=>e==='busy')
  assert.equal(s.retryPending,false)
  await s.retryDraft()
  assert.deepEqual(writes,['b','c','c','c','c'])
  assert.equal(s.state.pending,true)
})

test('successful save supersedes a pending busy retry',async()=>{
  const calls=[]
  const s=new Session(initial,async(cmd,args)=>{
    calls.push(cmd)
    if(cmd==='commit_note') throw 'busy'
    return {...initial,stamp:next,text:args.pending,operation:args.operation}
  })
  s.state.text='b'
  await assert.rejects(s.checkpoint(),e=>e==='busy')
  await s.action('save')
  await s.retryDraft()
  assert.deepEqual(calls,['commit_note','save_note'])
})

test('export timeout cannot authorize conflict exit',async()=>{
  const s=new Session(initial,async cmd=>{
    if(cmd==='desk_view') return {...initial,stamp:next,operation:null}
    if(cmd==='pick_save') return
    if(cmd==='export_copy') return new Promise(()=>{})
    throw 'stale'
  },15)
  s.state.text='mine'
  await assert.rejects(s.checkpoint(),e=>e==='desynced')
  await assert.rejects(s.action('saveAs'),e=>e==='export_unknown')
  assert.equal(s.hasCopy,false)
  await assert.rejects(s.action('close'),e=>e==='desynced')
})

test('a delayed fence cannot renew the same snapshot retry budget',async()=>{
  let reads=0, writes=0, core=initial
  const s=new Session(initial,async(cmd,args)=>{
    if(cmd==='commit_note') {
      writes++
      const advanced={id:2,revision:args.stamp.revision+1}
      if(args.text==='c') return [advanced,true]
      core={...initial,stamp:advanced,retired:args.stamp,operation:null}
      throw Error('offline')
    }
    assert.equal(cmd,'desk_view')
    if(++reads%2===1) throw 'busy'
    return core
  })
  s.state.text='b'
  for(const reason of ['busy','busy','retry','retry']) {
    await assert.rejects(s.checkpoint(),err=>err===reason)
  }
  assert.equal(writes,2)
  assert.equal(s.state.pending,true)
  assert.equal(s.uncertain,false)
  s.state.text='c'
  await s.checkpoint()
  assert.equal(writes,3)
  assert.equal(s.state.pending,false)
})

test('explicit save reconciles a previous draft even without an intervening poll',async()=>{
  let reads=0, core=initial
  const calls=[]
  const s=new Session(initial,async(cmd,args)=>{
    calls.push(cmd)
    if(cmd==='desk_view'){
      if(++reads===1) throw 'busy'
      return core
    }
    if(cmd==='commit_note'){
      core={...initial,text:args.text,dirty:true,stamp:next,operation:args.operation}
      throw Error('lost')
    }
    assert.equal(cmd,'save_note')
    assert.deepEqual(args.stamp,next)
    return {...core,dirty:false,stamp:{id:2,revision:3},operation:args.operation}
  })
  s.state.text='b'
  await assert.rejects(s.checkpoint(),e=>e==='busy')
  await s.action('save')
  assert.deepEqual(calls,['commit_note','desk_view','desk_view','save_note'])
  assert.equal(s.state.view.dirty,false)
})

test('timer cannot renew an exhausted busy budget for unchanged input',async()=>{
  const texts=[]
  const s=new Session(initial,async(cmd,args)=>{
    assert.equal(cmd,'commit_note')
    texts.push(args.text)
    throw 'busy'
  })
  s.state.text='b'
  for(let i=0;i<6;i++) await assert.rejects(s.checkpoint(),e=>e==='busy')
  assert.deepEqual(texts,['b','b','b','b'])
  s.state.text='c'
  await assert.rejects(s.checkpoint(),e=>e==='busy')
  assert.equal(texts.at(-1),'c')
})

for (const kind of ['commit_note','save_note']) {
  test('lost close after export retains a previously accepted '+kind, {timeout:1500}, async()=>{
    const first={...initial,stamp:{...stamp}}
    let core=first, offline=true, writes=0, closes=0
    const s=new Session(first,async(cmd,args)=>{
      if(cmd===kind){
        writes++
        core={...first,text:'draft',dirty:kind==='commit_note',stamp:next,operation:args.operation}
        throw Error('lost')
      }
      if(cmd==='desk_view'){
        if(offline) throw 'busy'
        if(args?.fence?.revision===core.stamp.revision){
          core={...core,stamp:{id:2,revision:3},retired:core.stamp,operation:null}
        }
        return core
      }
      if(cmd==='pick_save'||cmd==='export_copy')return
      if(cmd==='close_note'){
        closes++
        assert.equal(args.preserve,true)
        assert.deepEqual(args.stamp,next)
        return new Promise(()=>{})
      }
      throw Error(cmd)
    },15)
    s.state.text='draft'
    const write=kind==='commit_note'?s.checkpoint():s.action('save')
    await assert.rejects(write,e=>e==='busy')
    await s.action('saveAs')
    offline=false
    await s.action('close')
    await s.checkpoint()
    assert.equal(s.exiting,false)
    assert.equal(s.uncertain,false)
    assert.equal(s.conflicted,false)
    assert.equal(s.hasCopy,true)
    assert.equal(s.state.text,'draft')
    assert.deepEqual(s.state.view.stamp,{id:2,revision:3})
    if(kind==='save_note')assert.equal(await s.action('save'),'reconciled')
    assert.equal(writes,1)
    assert.equal(closes,1)
  })
}

test('a late New invalidates an export even when both documents are empty',async()=>{
  const first={...initial,text:''}
  let active=first, online=false, closes=0
  const s=new Session(first,async(cmd,args)=>{
    if(cmd==='open_note'){
      active={...first,stamp:{id:3,revision:0},operation:args.operation}
      throw Error('late')
    }
    if(cmd==='desk_view'){if(!online)throw 'busy';return active}
    if(cmd==='pick_save'||cmd==='export_copy')return
    if(cmd==='close_note'){closes++;throw 'cancelled'}
    throw Error(cmd)
  })
  await assert.rejects(s.action('new'),e=>e==='busy')
  await s.action('saveAs')
  online=true
  assert.equal(await s.action('close'),'reconciled')
  assert.equal(s.hasCopy,false)
  assert.equal(closes,0)
  await assert.rejects(s.action('close'),e=>e==='cancelled')
  assert.equal(closes,1)
})

test('repeated close probes do not renew or drop the busy retry budget',async()=>{
  const revisions=[]
  const s=new Session(initial,async(cmd,args)=>{
    if(cmd==='commit_note'){revisions.push(args.stamp.revision);throw 'busy'}
    if(cmd==='close_note')throw Error('lost')
    if(cmd==='desk_view')return {...initial,retired:args.fence,operation:null,
      stamp:{id:stamp.id,revision:args.fence.revision+1}}
    throw Error(cmd)
  })
  s.state.text='draft'
  for(let i=0;i<6;i++){
    await assert.rejects(s.checkpoint(),e=>e==='busy')
    await s.action('close')
    assert.equal(s.conflicted,false)
  }
  assert.deepEqual(revisions,[1,2,3,4])
  assert.equal(s.retryPending,false)
})

test('a changed document cannot inherit the pending retry after close',async()=>{
  let attempts=0
  const s=new Session(initial,async(cmd,args)=>{
    if(cmd==='commit_note'){attempts++;throw 'busy'}
    if(cmd==='close_note')throw Error('lost')
    if(cmd==='desk_view')return {...initial,retired:args.fence,stamp:{id:3,revision:2}}
    throw Error(cmd)
  })
  s.state.text='draft'
  await assert.rejects(s.checkpoint(),e=>e==='busy')
  await s.action('close')
  assert.equal(s.conflicted,true)
  await s.retryDraft()
  assert.equal(attempts,1)
  assert.equal(s.state.text,'draft')
})

test('busy after a fenced write counts the text actually sent',async()=>{
  const read=Promise.withResolvers()
  const entered=Promise.withResolvers()
  const writes=[]
  const s=new Session(initial,async(cmd,args)=>{
    if(cmd==='desk_view'){entered.resolve();return read.promise}
    if(cmd==='commit_note'){
      writes.push(args.text)
      if(writes.length===1)throw Error('lost')
      throw 'busy'
    }
    throw Error(cmd)
  })
  s.state.text='first'
  const started=s.checkpoint()
  await entered.promise
  s.state.text='second'
  read.resolve({...initial,stamp:next,retired:stamp,operation:null})
  await assert.rejects(started,e=>e==='busy')
  for(let i=0;i<6;i++)await s.retryDraft().catch(e=>assert.equal(e,'busy'))
  assert.deepEqual(writes,['first','second','second','second','second'])
})

test('LF and CRLF checkouts produce identical frontend files', async t => {
  const { cp, mkdtemp, readFile, rm, writeFile } = await import('node:fs/promises')
  const { join } = await import('node:path')
  const { build } = await import('vite')
  const root = await mkdtemp(join(import.meta.dirname, '.line-endings-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  for (const name of ['src', 'vite.config.mjs', 'package.json']) {
    await cp(join(import.meta.dirname, name), join(root, name), { recursive: true })
  }
  const html = await readFile(join(import.meta.dirname, 'index.html'), 'utf8')
  async function bundle(ending) {
    await writeFile(join(root, 'index.html'), html.replace(/\r?\n/g, ending))
    const result = await build({ root, logLevel: 'silent', build: { write: false } })
    const files = new Map()
    for (const { output } of [result].flat()) {
      for (const file of output) {
        files.set(file.fileName, Buffer.from(file.type === 'asset' ? file.source : file.code))
      }
    }
    assert.ok(files.has('index.html') && files.size >= 3)
    return files
  }
  assert.deepEqual(await bundle('\n'), await bundle('\r\n'))
})

test('I03 an unacknowledged probe can be retired together with the next manual choice',async()=>{
  const late=Promise.withResolvers()
  const picks=[]
  const session=new Session({...initial,picker:0},async(cmd,args)=>{
    if(cmd==='pick_save'){
      picks.push([args.picker,args.retire])
      if(picks.length===1)return late.promise
      throw 'cancelled'
    }
    assert.equal(cmd,'desk_view')
    late.reject('busy')
    return new Promise(()=>{})
  },20)
  await assert.rejects(session.action('saveAs'),e=>e==='busy')
  await assert.rejects(session.action('saveAs'),e=>e==='cancelled')
  assert.deepEqual(picks,[[1,undefined],[2,1]])
})

test('I03 recover a lost second selection without leaving a gap',async()=>{
  const late=Promise.withResolvers()
  let choices=0
  const probes=[]
  const s=new Session({...initial,picker:0},async(cmd,args)=>{
    if(cmd==='pick_save')return ++choices===1?late.promise:new Promise(()=>{})
    assert.equal(cmd,'desk_view')
    probes.push(args.probe[0])
    if(probes.length===1){
      late.reject('busy')
      return new Promise(()=>{})
    }
    return {...initial,picker:args.probe[0],chosen:false}
  },20)
  await assert.rejects(s.action('saveAs'),e=>e==='busy')
  await assert.rejects(s.action('saveAs'),e=>e==='cancelled')
  assert.deepEqual(probes,[1,1,2])
  assert.equal(choices,2)
})

test('explicit preservation close retries a slow snapshot without replaying a dialog',async()=>{
  let reads=0, closes=0
  const s=new Session(initial,async(cmd,args)=>{
    if(cmd==='open_note')return {...initial,stamp:next}
    if(cmd==='pick_save'||cmd==='export_copy')return
    if(cmd==='desk_view'){
      if(++reads===1)return new Promise(()=>{})
      return initial
    }
    assert.equal(cmd,'close_note')
    assert.equal(args.preserve,true)
    closes++
    throw 'cancelled'
  },25)
  await assert.rejects(s.action('open'),e=>e==='desynced')
  await s.action('saveAs')
  await assert.rejects(s.action('close'),e=>e==='timeout')
  await assert.rejects(s.action('close'),e=>e==='cancelled')
  assert.equal(closes,1)
  assert.equal(reads,2)
})

test('J03 only a complete checkpoint can update a draft', async () => {
  const b = new BufferState(initial)
  b.text = 'b'
  for (const invalid of [null, {}, [next, true, false], [null, true], [{id:2}, false],
    [{id:'2',revision:2}, true], [{id:2,revision:'2'}, false], [next,'false']]) {
    await assert.rejects(b.flush(async () => invalid), /stale/)
    assert.equal(b.view,initial)
    assert.equal(b.pending,true)
  }
  await b.flush(async () => [next,false])
  assert.equal(b.view.dirty,false)
  assert.equal(b.pending,false)
})

test('J03 damaged draft and receipt keep the same operation until confirmation', async () => {
  let writes = 0, reads = 0, operation
  const s = new Session(initial, async (name, args) => {
    if (name === 'commit_note') {
      writes++
      operation = args.operation
      return [next,null]
    }
    assert.equal(name,'desk_view')
    assert.deepEqual(args.fence,stamp)
    return { stamp:next, text:'b', dirty:++reads === 1 ? null : true, operation }
  })
  s.state.text='b'
  await assert.rejects(s.checkpoint(),e=>e==='retry')
  assert.ok(s.uncertain && s.state.pending)
  await s.checkpoint()
  assert.equal(s.uncertain,false)
  assert.equal(s.state.view.dirty,true)
  assert.equal(writes,1)
  assert.equal(reads,2)
})

for(const reply of [false,{ok:false}]){
  test('M02 invalid close reply fences the operation '+JSON.stringify(reply),async()=>{
    const calls=[]
    const session=new Session(initial,async(cmd,args)=>{
      calls.push(cmd)
      if(cmd==='close_note')return reply
      assert.deepEqual(args.fence,stamp)
      return {...initial,stamp:next,retired:stamp}
    })
    await session.action('close')
    assert.deepEqual(calls,['close_note','desk_view'])
    assert.equal(session.exiting,false)
    assert.deepEqual(session.state.view.stamp,next)
  })
  test('M02 invalid wrap reply preserves native revision '+JSON.stringify(reply),async()=>{
    const view={...initial,wrap:true,wrap_revision:0}
    const expected=[]
    const session=new Session({...view},async(cmd,args)=>{
      if(cmd==='desk_view')return {...view}
      expected.push(args.expected)
      return expected.length===1?reply:null
    })
    await session.action('wrap')
    assert.equal(session.state.view.wrap,true)
    await session.action('wrap')
    assert.deepEqual(expected,[0,0])
    assert.equal(session.state.view.wrap,false)
  })
  for(const chosen of [false,true]){
    test('M02 invalid picker reply requires matching probe '+JSON.stringify({reply,chosen}),async()=>{
      const calls=[]
      let operation
      const session=new Session({...initial,degraded:true},async(cmd,args)=>{
        calls.push(cmd)
        if(cmd==='pick_save'){operation=args.operation;return reply}
        if(cmd==='desk_view'){
          assert.deepEqual(args.probe,[1,operation])
          return {picker:1,chosen}
        }
        assert.deepEqual(args.operation,operation)
        return null
      },10)
      if(chosen)assert.equal(await session.action('saveAs'),'exported')
      else await assert.rejects(session.action('saveAs'),e=>e==='cancelled')
      assert.deepEqual(calls,chosen?['pick_save','desk_view','export_copy']:['pick_save','desk_view'])
    })
  }
}
