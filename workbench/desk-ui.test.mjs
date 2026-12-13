// Run from the full archive after installing both companion frontends.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { JSDOM } from 'jsdom'
import { mockIPC, clearMocks } from '@tauri-apps/api/mocks'

// Run the same behavior tests against the SSR harness or the shipped JS chunk.
const production = process.env.DESK_PRODUCTION === '1'
const pageUrl = new URL(production?'../desktop/dist/index.html':'../desktop/index.html',import.meta.url)
const html = readFileSync(pageUrl,'utf8')
const entry = production
  ? new URL('.'+html.match(/<script[^>]+src="(\/assets\/[^"]+\.js)"/)[1],pageUrl).href
  : '../desktop/.test-build/main.js'

const settle = () => new Promise(resolve => setImmediate(resolve))

async function run(action) {
  const page = new JSDOM(html,
    {url:'http://localhost:5193/'})
  globalThis.window = page.window
  globalThis.document = window.document
  const calls = []
  const saved = new Map()
  let tick
  let id = 0
  window.setInterval = fn => { tick = fn; return 0 }
  window.setTimeout = fn => { saved.set(++id,fn); return id }
  window.clearTimeout = n => { saved.delete(n) }
  mockIPC(async (name,args) => {
    calls.push(name)
    if (name === 'desk_view') return {name:'new',stamp:{id:0,revision:0},text:'',wrap:true,wrap_revision:0,volatile:false}
    if (name === 'next_action') return {action,delivery:action==='incoming'?null:1}
    if (name === 'pick_save') return
    if (name === 'commit_note') {
      assert.equal(args.text,'latest')
      return [{id:0,revision:1},true]
    }
    if (name !== 'set_wrap') throw 'cancelled'
  })
  try {
    await import(entry+'?' + action)
    await settle()
    const field = document.querySelector('textarea')
    field.value = 'latest'
    field.dispatchEvent(new window.Event('input'))
    tick()
    await settle()
    const timer = [...saved.values()].at(-1)
    assert.ok(timer, 'checkpoint timer must survive the action')
    timer()
    await settle()
    assert.equal(calls.at(-1), 'commit_note')
    assert.equal(document.getElementById('status').textContent, 'Draft saved in SQLite')
    return calls
  } finally {
    clearMocks()
    page.window.close()
  }
}

for (const [action, name] of [['wrap','set_wrap'],['close','close_note'],['saveAs','save_note']]) {
  test(action + ' preserves a pending checkpoint', async () => {
    assert.deepEqual(await run(action), ['desk_view','next_action',...(action==='saveAs'?['pick_save']:[]),name,'commit_note'])
  })
}
test('defer an incoming file until local edits have been checkpointed', async () => {
  assert.deepEqual(await run('incoming'), ['desk_view','next_action','commit_note'])
})
// Advance only application timers. Native picker promises remain under user control.
async function withDesk(name, handle, check) {
  const page = new JSDOM(html,
    {url:'http://localhost:5193/'})
  globalThis.window = page.window
  globalThis.document = window.document
  const prior = {setTimeout,clearTimeout}
  const timers = new Map()
  let counter = 0, tick
  window.setInterval = fn => { tick = fn; return 0 }
  window.setTimeout = globalThis.setTimeout = (fn,delay) => {
    timers.set(++counter,{fn,delay})
    return counter
  }
  window.clearTimeout = globalThis.clearTimeout = id => timers.delete(id)
  // Simulate the serialization boundary without sharing mutable fixture objects.
  mockIPC(async (...args) => structuredClone(await handle(...args)))
  try {
    await import(entry+'?' + name)
    await settle()
    const field = document.querySelector('textarea')
    await check({
      field,
      button: action => document.querySelector('[data-action="' + action + '"]'),
      waiting: ms => [...timers.values()].some(t=>t.delay===ms),
      status: () => document.querySelector('#status').textContent,
      edit: value => { field.value=value; field.dispatchEvent(new window.Event('input')) },
      poll: async () => { tick(); await settle() },
      fire: async delay => {
        const entry = [...timers].find(([,timer]) => timer.delay===delay)
        assert.ok(entry,'timer ' + delay + ' must be scheduled')
        timers.delete(entry[0])
        entry[1].fn()
        await settle()
      }
    })
  } finally {
    Object.assign(globalThis,prior)
    clearMocks()
    page.window.close()
  }
}

const opening = {wrap_revision:0,volatile:false,name:'A',text:'a',stamp:{id:5,revision:0},dirty:false,wrap:true}

test('unanswered checkpoint releases Save As and polling without waiting for a late reply',async()=>{
  const gate=Promise.withResolvers()
  let core=opening
  const calls=[]
  await withDesk('hold',async(cmd,args)=>{
    calls.push(cmd)
    if(cmd==='desk_view') return core
    if(cmd==='commit_note') {
      core={...opening,text:args.text,stamp:{id:5,revision:1},dirty:true,operation:args.operation}
      return gate.promise
    }
    if(cmd==='pick_save') return
    if(cmd==='save_note') return {...core,operation:args.operation,stamp:{id:6,revision:2},dirty:false}
    if(cmd==='next_action') return {action:null}
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    ui.button('saveAs').click()
    await ui.fire(2400)
    await ui.poll()
    assert.deepEqual(calls,['desk_view','commit_note','desk_view','pick_save','save_note','next_action'])
    gate.resolve([{id:5,revision:1},true])
    await settle()
    assert.equal(ui.status(),'No changes')
    assert.equal(ui.field.value,'b')
  })
})

test('undo stays unconfirmed during outage and converges after reconnection',async()=>{
  const gate=Promise.withResolvers()
  let core=opening, online=true, writes=0
  await withDesk('undo',async(cmd,args)=>{
    if(cmd==='desk_view') {
      if(!online) throw Error('offline')
      return core
    }
    if(cmd==='next_action') return {action:null}
    assert.equal(cmd,'commit_note')
    const stamp={id:5,revision:++writes}
    core={...core,stamp,operation:args.operation,text:args.text,dirty:args.text!=='a'}
    return writes===1 ? gate.promise : [stamp,core.dirty]
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    ui.edit('a')
    assert.equal(ui.status(),'Write unconfirmed')
    online=false
    gate.reject(Error('offline'))
    await settle()
    await ui.fire(350)
    assert.equal(ui.status(),'Write unconfirmed')
    assert.equal(core.text,'b')
    online=true
    await ui.poll()
    await ui.poll()
    assert.equal(core.text,'a')
    assert.equal(writes,2)
    assert.equal(ui.status(),'No changes')
  })
})

test('read-only recovery offers a copy and explains invalid window geometry',async()=>{
  await withDesk('readOnly',async()=>({...opening,degraded:true,frame_invalid:true}),async ui=>{
    assert.equal(ui.field.readOnly,true)
    for (const action of ['new','open','save','wrap']) assert.equal(ui.button(action).disabled,true)
    assert.equal(ui.button('saveAs').disabled,false)
    assert.match(document.querySelector('#notice').textContent,/window position/)
    assert.equal(ui.status(),'Read-only')
  })
})
for(const first of ['save_note','commit_note']) {
  test('polling recovers after offline '+first+' and an expired debounce', async()=>{
    let core=opening, online=true, writes=0, saves=0
    await withDesk('rejoin-'+first,async(cmd,args)=>{
      if(cmd==='desk_view') {
        if(!online) throw Error('offline')
        return core
      }
      if(cmd==='next_action') return {action:null}
      if(cmd==='save_note') saves++
      if(!writes++) {
        assert.equal(cmd,first)
        online=false
        core=first==='save_note'
          ? {...opening,text:args.pending,stamp:{id:5,revision:1},operation:args.operation}
          : {...opening,stamp:{id:5,revision:1},operation:null,retired:args.stamp}
        throw Error('lost')
      }
      assert.equal(cmd,'commit_note')
      assert.deepEqual(args.stamp,core.stamp)
      core={...core,text:args.text,dirty:true,stamp:{id:5,revision:2},operation:args.operation}
      return [core.stamp,true]
    },async ui=>{
      ui.edit('b')
      if(first==='save_note') {
        ui.button('save').click()
        await settle()
        ui.edit('c')
      }
      await ui.fire(350)
      assert.equal(ui.status(),'Write unconfirmed')
      online=true
      await ui.poll()
      await ui.poll()
      assert.equal(core.text,first==='save_note'?'c':'b')
      assert.equal(writes,2)
      assert.equal(saves,first==='save_note'?1:0)
      assert.equal(ui.status(),'Draft saved in SQLite')
    })
  })
}
for (const action of ['save','saveAs','untitled']) {
  test(action+' releases the UI after the write deadline without limiting picker time',async()=>{
    const choice=Promise.withResolvers()
    const reply=Promise.withResolvers()
    const calls=[]
    let selected, core={...opening,needs_picker:action==='untitled'}
    await withDesk('ack-'+action,async(cmd,args)=>{
      calls.push(cmd)
      if(cmd==='desk_view') return core
      if(cmd==='next_action') return {action:null}
      if(cmd==='pick_save') {
        selected=args
        return choice.promise
      }
      assert.equal(cmd,'save_note')
      if(selected) assert.deepEqual(args.operation,selected.operation)
      core={...core,operation:args.operation,text:args.pending,needs_picker:false,
        stamp:{id:selected?6:5,revision:1}}
      return reply.promise
    },async ui=>{
      ui.edit('b')
      ui.button(action==='saveAs'?'saveAs':'save').click()
      await settle()
      if(action!=='save') {
        assert.deepEqual(selected.stamp,opening.stamp)
        assert.equal(ui.waiting(2400),true)
        assert.equal(calls.includes('save_note'),false)
        choice.resolve()
        await settle()
      }
      assert.equal(ui.field.readOnly,true)
      await ui.fire(2400)
      assert.equal(ui.field.readOnly,false)
      assert.equal(ui.button('saveAs').disabled,false)
      assert.equal(ui.status(),'No changes')
      await ui.poll()
      assert.equal(calls.at(-1),'next_action')
      assert.equal(calls.filter(n=>n==='save_note').length,1)
      ui.edit('c')
      reply.resolve(core)
      await settle()
      assert.equal(ui.field.value,'c')
    })
  })
}

test('poll timeout redelivers close, cancellation and repeated IDs never run it twice',async()=>{
  const delayed=Promise.withResolvers()
  let reads=0, closes=0
  const ack=[]
  await withDesk('receipts',async(cmd,args)=>{
    if(cmd==='desk_view') return opening
    if(cmd==='close_note') {closes++;throw 'cancelled'}
    assert.equal(cmd,'next_action')
    ack.push(args?.ack)
    if(++reads===1) return delayed.promise
    return {action:'close',delivery:reads===4?8:7}
  },async ui=>{
    await ui.poll()
    await ui.fire(2400)
    delayed.resolve({action:'close',delivery:7})
    await settle()
    assert.equal(closes,0)
    await ui.poll()
    await ui.poll()
    assert.equal(closes,1)
    await ui.poll()
    assert.equal(closes,2)
    assert.deepEqual(ack,[null,null,7,7])
  })
})

test('temporary busy after slow poll retries the current draft on idle',async()=>{
  const poll=Promise.withResolvers()
  let slow=true, attempts=0, core=opening
  await withDesk('busy-poll',async(cmd,args)=>{
    if(cmd==='desk_view') return core
    if(cmd==='next_action') return slow?poll.promise:{action:null}
    assert.equal(cmd,'commit_note')
    attempts++
    if(slow) throw 'busy'
    core={...core,text:args.text,dirty:true,stamp:{id:5,revision:1}}
    return [core.stamp,true]
  },async ui=>{
    await ui.poll()
    ui.edit('b')
    await ui.fire(350)
    await ui.fire(2400)
    assert.equal(attempts,1)
    slow=false
    poll.resolve({action:null})
    await ui.poll()
    await ui.poll()
    assert.equal(core.text,'b')
    assert.equal(ui.status(),'Draft saved in SQLite')
    assert.equal(attempts,2)
  })
})

test('damaged format metadata raises a visible recovery message',async()=>{
  await withDesk('damaged-marker',async()=>({...opening,degraded:true,format_conflict:true}),async ui=>{
    assert.equal(ui.field.readOnly,true)
    assert.equal(ui.button('saveAs').disabled,false)
    assert.match(document.querySelector('#notice').textContent,/original bytes/)
  })
})

test('a click during background reconciliation cannot replay the file write',async()=>{
  const gate=Promise.withResolvers()
  let reads=0, saves=0, core=opening
  await withDesk('receipt-click',async(cmd,args)=>{
    if(cmd==='desk_view') {
      if(++reads===1) return opening
      if(reads===2) throw 'busy'
      return gate.promise
    }
    if(cmd==='save_note') {
      saves++
      core={...opening,text:args.pending,stamp:{id:5,revision:1},operation:args.operation}
      throw Error('lost')
    }
    if(cmd==='next_action') return {action:null}
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    ui.button('save').click()
    await settle()
    await ui.poll()
    assert.equal(reads,3)
    assert.equal(ui.status(),'Write unconfirmed')
    ui.button('save').click()
    gate.resolve(core)
    await settle()
    await ui.poll()
    assert.equal(saves,1)
    assert.equal(ui.status(),'No changes')
    assert.equal(ui.field.value,'b')
  })
})

for(const control of ['menu','button']) {
  test('save while the file receipt is pending via '+control,async()=>{
    const gate=Promise.withResolvers()
    let reads=0, core=opening, queued=false
    const calls=[]
    await withDesk('file-'+control,async(cmd,args)=>{
      calls.push(cmd)
      if(cmd==='desk_view') {
        if(++reads===1) return opening
        if(reads===2) throw 'busy'
        return gate.promise
      }
      if(cmd==='pick_save') return
      if(cmd==='export_copy') return
      if(cmd==='save_note') {
        core={...core,text:args.pending??core.text,stamp:{id:args.asNew?6:5,revision:core.stamp.revision+1},operation:args.operation}
        if(core.stamp.revision===1) throw Error('lost')
        return core
      }
      if(cmd==='next_action' && queued){
        queued=false
        return {action:'save',delivery:42}
      }
      if(cmd==='next_action') return {action:null}
      throw Error(cmd)
    },async ui=>{
      ui.edit('b')
      ui.button('save').click()
      await settle()
      await ui.poll()
      assert.equal(reads,3)
      assert.equal(ui.status(),'Write unconfirmed')
      if(control==='menu') queued=true
      else ui.button('save').click()
      gate.resolve(core)
      await settle()
      await ui.poll()
      assert.equal(calls.filter(n=>n==='save_note').length,1,'file writes')
      assert.equal(ui.status(),'No changes')
    })
  })
}
test('first explicit save during initial draft reconciliation',async()=>{
  let core=opening, reads=0
  const calls=[]
  const gate=Promise.withResolvers()
  await withDesk('draft',async(cmd,args)=>{
    calls.push(cmd)
    if(cmd==='desk_view') return ++reads===1?opening:gate.promise
    if(cmd==='commit_note') {
      core={...opening,text:args.text,dirty:true,stamp:{id:5,revision:1},operation:args.operation}
      throw Error('lost')
    }
    if(cmd==='save_note') return {...core,operation:args.operation,dirty:false,stamp:{id:5,revision:2}}
    if(cmd==='next_action') return {action:null}
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    assert.equal(reads,2)
    assert.equal(ui.button('save').disabled,false)
    ui.button('save').click()
    gate.resolve(core)
    await settle()
    await ui.poll()
    assert.equal(calls.filter(n=>n==='save_note').length,1,'first explicit file write')
    assert.equal(ui.status(),'No changes')
  })
})
test('a busy checkpoint during polling clears the maximum-delay timer',async()=>{
  let count=0
  await withDesk('busy-double',async(cmd,args)=>{
    if(cmd==='desk_view') return opening
    if(cmd==='commit_note') {count++; throw 'busy'}
    if(cmd==='next_action'&&!count) return new Promise(()=>{})
    if(cmd==='next_action') return {action:null}
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.poll()
    await ui.fire(350)
    assert.equal(count,1)
    assert.equal(ui.waiting(2500),false)
    await ui.fire(2400)
    // The pending menu response must not block or duplicate the first checkpoint.
    for(let i=0;i<5;i++) await ui.poll()
    assert.equal(count,4)
    assert.equal(ui.field.value,'b')
  })
})

for (const control of ['menu', 'button']) {
  for (const first of ['save', 'saveAs']) {
    test(control + ' never saves a later edit during ' + first + ' reconciliation', async () => {
      const gate = Promise.withResolvers()
      const writes = [], drafts = []
      let reads = 0, queued = false, core = opening
      await withDesk('change-' + control + first, async (cmd,args) => {
        if (cmd === 'desk_view') {
          if (++reads === 1) return opening
          if (reads === 2) throw 'busy'
          return gate.promise
        }
        if (cmd === 'pick_save') return
        if (cmd === 'next_action') return queued ? {action:'save',delivery:42} : {action:null}
        if (cmd === 'commit_note') {
          drafts.push(args.text)
          core = {...core,text:args.text,dirty:true,stamp:{...core.stamp,revision:2}}
          return [core.stamp,true]
        }
        assert.equal(cmd,'save_note')
        const text = args.pending ?? core.text
        writes.push(text)
        const stamp = {id:args.asNew ? 6 : core.stamp.id,revision:core.stamp.revision + 1}
        core = {...core,text,stamp,dirty:false,operation:args.operation}
        if (writes.length === 1) throw Error('lost')
        return core
      }, async ui => {
        ui.edit('b')
        ui.button(first).click()
        await settle()
        await ui.poll()
        if (control === 'menu') queued = true
        else ui.button('save').click()
        ui.edit('c')
        gate.resolve(core)
        await settle()
        assert.deepEqual(writes,['b'])
        assert.deepEqual(drafts,['c'])
        assert.equal(ui.field.value,'c')
        assert.match(document.querySelector('#notice').textContent,/Try again/)
        ui.button('save').click()
        await settle()
        assert.deepEqual(writes,['b','c'])
        assert.equal(ui.status(),'No changes')
      })
    })
  }
  test(control + ' keeps the file error until the next successful save', async () => {
    let count = 0
    await withDesk('notice-' + control, async (cmd,args) => {
      if (cmd === 'desk_view') return opening
      if (cmd === 'next_action') return {action:'save',delivery:22}
      if (cmd === 'commit_note') return [{id:5,revision:1},true]
      assert.equal(cmd,'save_note')
      if (++count === 1) throw 'write_failed'
      return {...opening,text:'b',stamp:{id:5,revision:2},operation:args.operation}
    }, async ui => {
      ui.edit('b')
      if (control === 'menu') await ui.poll()
      else ui.button('save').click()
      await settle()
      const notice = document.querySelector('#notice')
      assert.match(notice.textContent,/Write failed/)
      await ui.fire(350)
      assert.match(notice.textContent,/Write failed/)
      ui.button('save').click()
      await settle()
      assert.equal(notice.textContent,'')
      assert.equal(count,2)
    })
  })
}

test('explicit open can checkpoint after exhausting automatic busy retries',async()=>{
  let writes=0, opens=0
  await withDesk('switch-after-busy',async cmd=>{
    if(cmd==='desk_view') return opening
    if(cmd==='next_action') return {action:null}
    if(cmd==='commit_note') {
      if(++writes<=4) throw 'busy'
      return [{id:5,revision:1},true]
    }
    assert.equal(cmd,'open_note')
    opens++
    throw 'cancelled'
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    for(let i=0;i<5;i++) await ui.poll()
    assert.equal(writes,4)
    ui.button('open').click()
    await settle()
    assert.equal(writes,5)
    assert.equal(opens,1)
    assert.equal(ui.field.value,'b')
  })
})

const notice = () => document.querySelector('#notice').textContent
const title = () => document.querySelector('#name').textContent
const save = async(ui,name='save')=>{ui.button(name).click();await settle()}

for(const pendingRead of [false,true]) {
  test('copy after read budget, delayed receipt = '+pendingRead,async()=>{
    let core=opening, online=false
    const gate=Promise.withResolvers(), calls=[]
    await withDesk('copy-'+pendingRead,async(cmd,args)=>{
      if(cmd==='desk_view') {
        if(core===opening) return core
        if(!online) throw 'busy'
        return gate.promise
      }
      if(cmd==='next_action')return {action:null}
      if(cmd==='commit_note') {
        core={...opening,text:args.text,dirty:true,stamp:{id:5,revision:1},operation:args.operation}
        throw Error('lost')
      }
      calls.push(cmd)
      if(cmd==='pick_save'||cmd==='export_copy')return
      if(cmd==='save_note')return {...core,name:'B',stamp:{id:6,revision:2},dirty:false,operation:args.operation}
      throw Error(cmd)
    },async ui=>{
      ui.edit('b')
      await ui.fire(350)
      for(let i=0;i<3;i++)await ui.poll()
      assert.match(notice(),/to save a copy/)
      online=true
      if(pendingRead){
        ui.edit('bx')
        ui.edit('b')
        await ui.fire(350)
      }
      assert.match(notice(),/to save a copy/)
      assert.equal(ui.status(),'Write unconfirmed')
      await save(ui,'saveAs')
      gate.resolve(core)
      await settle()
      assert.deepEqual(calls,['pick_save','export_copy'])
      assert.match(title(),/A$/)
      assert.match(notice(),/Copy saved/)
    })
  })
}

test('new snapshot after 3 busy responses gets a retry when available',async()=>{
  let blocked=true
  const texts=[]
  await withDesk('late-busy',async(cmd,args)=>{
    if(cmd==='desk_view')return opening
    if(cmd==='next_action')return {action:null}
    if(cmd==='commit_note'){
      texts.push(args.text)
      if(blocked)throw 'busy'
      return [{id:5,revision:1},true]
    }
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    await ui.poll()
    await ui.poll()
    ui.edit('c')
    await ui.poll()
    blocked=false
    await ui.fire(350)
    for(let i=0;i<5;i++)await ui.poll()
    assert.deepEqual(texts,['b','b','b','c','c'])
    assert.equal(ui.status(),'Draft saved in SQLite')
  })
})

test('accepted second save clears earlier failed save warning after reconnect',async()=>{
  let core=opening, writes=0, reads=0
  await withDesk('stale-error',async(cmd,args)=>{
    if(cmd==='desk_view'){
      if(++reads===2) throw 'busy'
      return core
    }
    if(cmd==='next_action')return {action:null}
    if(cmd==='save_note'){
      if(++writes===1) throw 'write_failed'
      core={...opening,text:args.pending,stamp:{id:5,revision:1},operation:args.operation}
      throw Error('lost')
    }
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await save(ui)
    assert.match(notice(),/Write failed/)
    await save(ui)
    await ui.poll()
    await ui.fire(350)
    await ui.poll()
    assert.equal(writes,2)
    assert.equal(core.text,'b')
    assert.equal(ui.status(),'No changes')
    assert.doesNotMatch(notice(),/Write failed/)
  })
})

test('clean new note unlocks input if the completed operation loses its response',async()=>{
  let core=opening
  const gate=Promise.withResolvers()
  const calls=[]
  await withDesk('new-clean',async(cmd,args)=>{
    calls.push(cmd)
    if(cmd==='desk_view')return core
    if(cmd==='next_action')return {action:null}
    assert.equal(cmd,'open_note')
    assert.equal(args.kind,'new')
    core={...opening,name:'New',text:'',stamp:{id:6,revision:0},operation:args.operation}
    return gate.promise
  },async ui=>{
    try {
      await save(ui,'new')
      if(ui.waiting(2400))await ui.fire(2400)
      for(let i=0;i<8;i++)await ui.poll()
      assert.equal(ui.field.readOnly,false)
      assert.equal(ui.field.value,'')
      assert.equal(calls.filter(cmd=>cmd==='open_note').length,1)
      ui.edit('new text')
    } finally { gate.resolve(core); await settle() }
    assert.equal(ui.field.value,'new text')
  })
})

for (const duringPoll of [true,false]) {
  test('menu copy never becomes a file switch, reconciliation in poll = '+duringPoll,async()=>{
    let core=opening, online=false, delivery=null
    const gate=Promise.withResolvers(), writes=[]
    await withDesk('menu-export-'+duringPoll,async(cmd,args)=>{
      if(cmd==='desk_view') {
        if(core===opening) return core
        if(!online) throw 'busy'
        return gate.promise
      }
      if(cmd==='next_action') return {action:delivery?'saveAs':null, delivery}
      if(cmd==='commit_note') {
        core={...opening,text:args.text,dirty:true,stamp:{id:5,revision:1},operation:args.operation}
        throw Error('lost')
      }
      writes.push(cmd)
      if(cmd==='pick_save') assert.equal(args.stamp,null)
      if(cmd==='export_copy') assert.equal(args.text,'b')
    },async ui=>{
      ui.edit('b')
      await ui.fire(350)
      online=true
      if(duringPoll) await ui.poll()
      else {
        ui.edit('bx')
        ui.edit('b')
        await ui.fire(350)
      }
      delivery=5
      gate.resolve(core)
      await settle()
      await ui.poll()
      assert.deepEqual(writes,duringPoll?['pick_save','export_copy']:[])
      if(!duringPoll) assert.match(notice(),/Try again/)
      assert.match(title(),/A$/)
      assert.equal(ui.status(),'Draft saved in SQLite')
    })
  })
}

for(const dirty of [true,false]){
  test('new note preserves the buffer when not accepted, dirty = '+dirty,async()=>{
    const gate=Promise.withResolvers()
    const original={...opening,dirty}
    let attempts=0
    await withDesk('decline-new-'+dirty,async(cmd,args)=>{
      if(cmd==='desk_view' && !args?.fence) return original
      if(cmd==='desk_view') return {...original,stamp:{id:5,revision:1},retired:opening.stamp}
      assert.equal(cmd,'open_note')
      attempts++
      return gate.promise
    },async ui=>{
      await save(ui,'new')
      assert.equal(ui.waiting(2400),true)
      if(dirty) gate.reject('cancelled')
      else await ui.fire(2400)
      await settle()
      assert.equal(ui.field.readOnly,false)
      assert.equal(ui.field.value,'a')
      assert.equal(attempts,1)
      if(!dirty) assert.match(notice(),/Try again/)
    })
  })
}

test('new note and receipt both missing leave a usable local buffer',async()=>{
  let reads=0, attempts=0
  await withDesk('offline-new',async cmd=>{
    if(cmd==='desk_view' && ++reads===1) return opening
    if(cmd==='open_note') attempts++
    return new Promise(()=>{})
  },async ui=>{
    await save(ui,'new')
    await ui.fire(2400)
    await ui.fire(2400)
    assert.equal(ui.field.readOnly,false)
    assert.equal(ui.button('saveAs').disabled,false)
    assert.equal(ui.field.value,'a')
    assert.equal(ui.status(),'Write unconfirmed')
    assert.match(notice(),/Click Save to verify/)
    assert.equal(attempts,1)
  })
})

test('successful recovery export clears an earlier export error', async()=>{
  let attempts=0
  await withDesk('retry-export',async cmd=>{
    if(cmd==='desk_view') return {...opening,degraded:true}
    if(cmd==='pick_save') return
    assert.equal(cmd,'export_copy')
    if(++attempts===1) throw 'write_failed'
  },async ui=>{
    await save(ui,'saveAs')
    assert.match(notice(),/Write failed/)
    await save(ui,'saveAs')
    assert.equal(attempts,2)
    assert.match(notice(),/Copy saved/)
    assert.doesNotMatch(notice(),/Write failed/)
  })
})

for(const changed of [true,false]){
  test('manual verification after two lost responses, later text '+changed,async()=>{
    let core=opening, online=false
    const calls=[]
    await withDesk('manual'+changed,async(cmd,args)=>{
      calls.push(cmd)
      if(cmd==='desk_view' && (online||core===opening)) return core
      if(cmd==='open_note') core={...opening,name:'New',text:'',stamp:{id:6,revision:0},operation:args.operation}
      return new Promise(()=>{})
    },async ui=>{
      ui.button('new').click()
      await settle()
      await ui.fire(2400)
      await ui.fire(2400)
      assert.match(document.querySelector('#notice').textContent,/Click Save to verify/)
      if(changed) ui.edit('local draft')
      online=true
      ui.button('save').click()
      await settle()
      assert.deepEqual(calls,['desk_view','open_note','desk_view','desk_view'])
      assert.equal(ui.field.value,changed?'local draft':'')
      assert.equal(ui.status(),changed?'Version conflict':'No changes')
    })
  })
}

for(const afterReceipt of [false,true]){
  test('copy while the prompt is visible, receipt already accepted: '+afterReceipt,async()=>{
    const receipt=Promise.withResolvers(), pulse=Promise.withResolvers()
    let core=opening, online=false
    const writes=[]
    await withDesk('copy-pulse-'+afterReceipt,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(core===opening) return core
        if(!online) throw 'busy'
        return receipt.promise
      }
      if(cmd==='commit_note'){
        core={...opening,stamp:{id:5,revision:1},text:args.text,dirty:true,operation:args.operation}
        throw Error('lost')
      }
      if(cmd==='next_action')return online?pulse.promise:{action:null}
      writes.push(cmd)
      if(cmd==='save_note')return {...core,name:'B',stamp:{id:6,revision:2},dirty:false,operation:args.operation}
      if(cmd==='export_copy'||cmd==='pick_save')return
      throw Error(cmd)
    },async ui=>{
      ui.edit('b')
      await ui.fire(350)
      await ui.poll()
      await ui.poll()
      online=true
      await ui.poll()
      ui.edit('bx')
      ui.edit('b')
      if(afterReceipt){receipt.resolve(core);await settle()}
      const prompt=notice()
      assert.match(prompt,/to save a copy/)
      await save(ui,'saveAs')
      receipt.resolve(core)
      pulse.resolve({action:null})
      await settle()
      const name=document.querySelector('#name').textContent
      assert.deepEqual(writes,['pick_save','export_copy'])
      assert.match(name,/A$/)
    })
  })
}

test('a second lost checkpoint can recover after a prior outage',async()=>{
  let core=opening,online=false
  const calls=[]
  await withDesk('second-receipt',async(cmd,args)=>{
    if(cmd==='desk_view'){
      calls.push('read '+core.text)
      if(core===opening || online) return core
      throw 'busy'
    }
    if(cmd==='commit_note'){
      calls.push('write '+args.text)
      core={...core,stamp:{id:5,revision:core.stamp.revision+1},text:args.text,dirty:true,operation:args.operation}
      online=false
      throw Error('lost')
    }
    if(cmd==='next_action') return {action:null}
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    for(let i=0;i<3;i++)await ui.poll()
    assert.match(notice(),/to save a copy/)
    online=true
    ui.edit('c')
    await ui.fire(350)
    online=true
    for(let i=0;i<5;i++)await ui.poll()
    assert.equal(calls.filter(s=>s==='write c').length,1)
    assert.equal(calls.filter(s=>s==='read c').length,2)
    assert.equal(ui.status(),'Draft saved in SQLite')
  })
})

test('lost reply to a cancelled close does not disable editing indefinitely',async()=>{
  const gate=Promise.withResolvers()
  let polls=0
  await withDesk('cancel-close',async(cmd,args)=>{
    if(cmd==='desk_view')return args?.fence?fresh(args.fence):opening
    if(cmd==='commit_note')return [{id:5,revision:2},true]
    if(cmd==='next_action')return ++polls===1?{action:'close',delivery:8}:{action:null}
    if(cmd==='close_note')return gate.promise
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.poll()
    try {
      await ui.fire(350)
      await ui.fire(2500)
      for(let i=0;i<8;i++){
        if(ui.waiting(2400))await ui.fire(2400)
        await ui.poll()
      }
      assert.equal(ui.field.readOnly,false)
    }finally{gate.reject('cancelled');await settle()}
  })
})

test('wrap preference converges after an accepted write loses the reply',async()=>{
  let core=opening
  await withDesk('lost-wrap',async(cmd,args)=>{
    if(cmd==='desk_view')return core
    if(cmd==='next_action')return {action:null}
    if(cmd==='set_wrap'){
      core={...core,wrap:args.value,wrap_revision:args.expected+1}
      return new Promise(()=>{})
    }
    throw Error(cmd)
  },async ui=>{
    await save(ui,'wrap')
    await ui.fire(2400)
    for(let i=0;i<6;i++)await ui.poll()
    assert.equal(ui.field.wrap,core.wrap?'soft':'off')
    assert.equal(ui.button('wrap').getAttribute('aria-pressed'),'false')
  })
})

for(const approved of [false,true]) {
  test('close waits for the native decision, approved = '+approved,async()=>{
    let requests=0,probes=0
    const late=Promise.withResolvers()
    await withDesk('modal-'+approved,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(!args?.fence)return opening
        assert.deepEqual(args.fence,opening.stamp)
        if(++probes<3)throw 'busy'
        if(approved)throw 'closing'
        return {...opening,retired:opening.stamp,stamp:{id:5,revision:1}}
      }
      if(cmd==='next_action')return {action:'close',delivery:17}
      if(cmd==='close_note'){requests++;return late.promise}
      if(cmd==='commit_note'){
        assert.equal(args.stamp.revision,1)
        return [{id:5,revision:2},true]
      }
      throw Error(cmd)
    },async ui=>{
      ui.edit('local draft')
      await ui.poll()
      for(let i=0;i<2;i++){
        await ui.fire(2400)
        assert.equal(ui.field.readOnly,true)
        assert.equal(ui.button('save').disabled,true)
      }
      await ui.fire(2400)
      assert.equal(probes,3)
      assert.equal(ui.field.readOnly,approved)
      assert.equal(ui.field.value,'local draft')
      await ui.fire(350)
      await ui.poll()
      assert.equal(requests,1)
      if(!approved) assert.equal(ui.status(),'Draft saved in SQLite')
      late.reject('cancelled')
      await settle()
      assert.equal(ui.field.readOnly,approved)
    })
  })
}

test('rejected wrap preserves local edits and the native value',async()=>{
  await withDesk('wrap-refused',async cmd=>{
    if(cmd==='desk_view')return opening
    if(cmd==='set_wrap')throw 'database'
    if(cmd==='next_action')return {wrap:true}
    throw Error(cmd)
  },async ui=>{
    ui.edit('local')
    await save(ui,'wrap')
    await ui.poll()
    assert.equal(ui.field.wrap,'soft')
    assert.equal(ui.field.value,'local')
    assert.equal(ui.button('wrap').getAttribute('aria-pressed'),'true')
    assert.match(notice(),/SQLite/)
  })
})

test('late native wrap change reaches the button without replacing a pending draft',async()=>{
  await withDesk('wrap-late',async cmd=>{
    if(cmd==='desk_view')return opening
    if(cmd==='set_wrap')return new Promise(()=>{})
    if(cmd==='next_action')return {wrap:false,wrap_revision:1}
    throw Error(cmd)
  },async ui=>{
    ui.edit('later')
    await save(ui,'wrap')
    await ui.fire(2400)
    assert.equal(ui.field.wrap,'soft')
    assert.match(notice(),/Word wrap unconfirmed/)
    await ui.poll()
    assert.equal(notice(),'')
    assert.equal(ui.field.wrap,'off')
    assert.equal(ui.button('wrap').getAttribute('aria-pressed'),'false')
    assert.equal(ui.field.value,'later')
    assert.equal(ui.status(),'Changes in memory')
  })
})

const pending = () => new Promise(()=>{})
const fresh = (before) => ({...opening,stamp:{id:5,revision:1},retired:before,operation:null})
const pulse = (closing) => closing ? {action:'close',delivery:42} : {action:null}
for(const manual of [true,false]){
  test('C01 New receipt via '+(manual?'explicit reconciliation':'close'),async()=>{
    let core=opening, online=false, closing=false, exported, written
    await withDesk('new-'+manual,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(args?.fence && !online)throw 'busy'
        return structuredClone(core)
      }
      if(cmd==='open_note'){
        core={...opening,name:'New',text:'',stamp:{id:6,revision:0},needs_picker:true,operation:args.operation}
        return pending()
      }
      if(cmd==='pick_save')return
      if(cmd==='export_copy'){exported=args.text;return}
      if(cmd==='close_note')throw 'cancelled'
      if(cmd==='next_action')return pulse(closing)
      if(cmd==='save_note'){
        written=args.pending??core.text
        return {...core,text:written,stamp:{id:7,revision:1},name:'B',operation:args.operation}
      }
      throw Error(cmd)
    },async ui=>{
      await save(ui,'new')
      await ui.fire(2400)
      await save(ui,'saveAs')
      assert.equal(exported,'a')
      online=true
      closing=true
      if(manual)await save(ui,'save')
      else await ui.poll()
      const visible=ui.field.value
      assert.equal(visible,'')
      assert.equal(document.querySelector('#name').textContent,'New')
      assert.doesNotMatch(notice(),/[Cc]onflict/)
      await save(ui,'save')
      assert.equal(written,'')
      assert.equal(written,visible)
    })
  })
}
for(const reads of [0,1,2,3]){
  test('C02 close after independent copy, elapsed polls '+reads,async()=>{
    let core=opening, online=false, keep, shown, exported
    await withDesk('copy-'+reads,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(args?.fence && !online)throw 'busy'
        return structuredClone(core)
      }
      if(cmd==='commit_note'){
        core={...opening,text:args.text,dirty:true,stamp:{id:5,revision:1},operation:args.operation}
        return pending()
      }
      if(cmd==='pick_save')return
      if(cmd==='export_copy'){exported=args.text;return}
      if(cmd==='next_action')return pulse(online)
      if(cmd==='close_note'){shown=notice();keep=args.preserve===true;throw 'cancelled'}
      throw Error(cmd)
    },async ui=>{
      ui.edit('b')
      await ui.fire(350)
      await ui.fire(2400)
      for(let i=0;i<reads;i++)await ui.poll()
      await save(ui,'saveAs')
      assert.equal(exported,'b')
      assert.match(notice(),/draft will remain/)
      online=true
      await ui.poll()
      assert.match(shown,/draft will remain/)
      assert.equal(keep,true)
    })
  })
}
for(const lost of [false,true]){
  test('C03 retry busy draft after close, lost reply '+lost,async()=>{
    const attempts=[]
    let closeSent=false
    await withDesk('draft-'+lost,async(cmd,args)=>{
      if(cmd==='desk_view')return args?.fence?fresh(args.fence):structuredClone(opening)
      if(cmd==='commit_note'){
        attempts.push(args.stamp.revision)
        if(attempts.length===1)throw 'busy'
        return [{id:5,revision:args.stamp.revision+1},true]
      }
      if(cmd==='next_action')return pulse(!closeSent)
      if(cmd==='close_note'){closeSent=true;if(lost)return pending();throw 'cancelled'}
      throw Error(cmd)
    },async ui=>{
      ui.edit('b')
      await ui.fire(350)
      await ui.poll()
      if(lost)await ui.fire(2400)
      for(let i=0;i<5;i++)await ui.poll()
      assert.equal(ui.field.value,'b')
      assert.equal(ui.status(),'Draft saved in SQLite')
      assert.deepEqual(attempts,[0,Number(lost)])
    })
  })
}

test('late wrap confirmation leaves a file failure visible',async()=>{
  await withDesk('wrap-and-save',async cmd=>{
    if(cmd==='desk_view')return structuredClone(opening)
    if(cmd==='save_note')throw 'write_failed'
    if(cmd==='set_wrap')return pending()
    if(cmd==='next_action')return {wrap:false,wrap_revision:1,action:null}
    throw Error(cmd)
  },async ui=>{
    await save(ui)
    await save(ui,'wrap')
    await ui.fire(2400)
    assert.match(notice(),/Word wrap unconfirmed/)
    await ui.poll()
    assert.doesNotMatch(notice(),/Word wrap/)
    assert.match(notice(),/Write failed/)
  })
})

test('a busy native preference write leaves no stale retry advice',async()=>{
  let online=false
  await withDesk('wrap-busy',async cmd=>{
    if(cmd==='desk_view' && online)return opening
    if(cmd==='set_wrap'){online=false;return pending()}
    if(cmd==='next_action' && online)return {action:null,wrap:false,wrap_revision:1}
    throw 'busy'
  },async ui=>{
    online=true
    await ui.poll()
    await save(ui,'wrap')
    await ui.fire(2400)
    await ui.poll()
    assert.match(notice(),/Word wrap unconfirmed/)
    online=true
    await ui.poll()
    assert.equal(ui.field.wrap,'off')
    assert.equal(notice(),'')
  })
})

for(const saved of [true,false]){
  for(const polls of [0,1,2,3]){
    test('D01 cancelled close after export, prior accepted='+saved+', polls='+polls,async()=>{
      let online=false, core=opening, closed=false, copy, preserve
      const writes=[]
      await withDesk('checkpoint-'+saved+'-'+polls, async(cmd,args)=>{
        if(cmd==='desk_view'){
          if(args?.fence && !online)throw 'busy'
          if(args?.fence && core.stamp.revision===args.fence.revision) core=fresh(args.fence)
          return structuredClone(core)
        }
        if(cmd==='commit_note'){
          writes.push(args.text)
          if(writes.length===1 && !saved)return pending()
          core={...core,dirty:true,text:args.text,operation:args.operation,
            stamp:{id:5,revision:args.stamp.revision+1}}
          if(writes.length===1)return pending()
          return [core.stamp,true]
        }
        if(cmd==='pick_save')return
        if(cmd==='export_copy'){copy=args.text;return}
        if(cmd==='next_action')return pulse(online&&!closed)
        if(cmd==='close_note'){closed=true;preserve=args.preserve;throw 'cancelled'}
        throw Error(cmd)
      },async ui=>{
        ui.edit('b')
        await ui.fire(350)
        await ui.fire(2400)
        if(saved){
          ui.edit('c')
          await ui.fire(350)
        }
        for(let i=0;i<polls;i++)await ui.poll()
        const latest=saved?'c':'b'
        await save(ui,'saveAs')
        assert.equal(copy,latest)
        online=true
        for(let i=0;i<8;i++)await ui.poll()
        assert.equal(closed,true)
        assert.equal(preserve,true)
        assert.equal(ui.field.value,latest)
        assert.equal(core.text,latest)
        assert.equal(ui.status(),'Draft saved in SQLite')
      })
    })
  }
}

for(const polls of [0,1,2,3]){
  test('D01 picker cancelled with no separate copy, polls='+polls,async()=>{
    let core={...opening,name:'New',text:'',needs_picker:true}, online=false, picker=false
    const writes=[]
    await withDesk('picker-'+polls,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(args?.fence && !online)throw 'busy'
        return structuredClone(core)
      }
      if(cmd==='next_action')return pulse(false)
      if(cmd==='commit_note'){
        writes.push(args.text)
        core={...core,stamp:{id:5,revision:args.stamp.revision+1},text:args.text,dirty:true,operation:args.operation}
        if(writes.length===1)return pending()
        return [core.stamp,true]
      }
      if(cmd==='pick_save'){picker=true;throw 'cancelled'}
      throw Error(cmd)
    },async ui=>{
      ui.edit('b')
      await ui.fire(350)
      await ui.fire(2400)
      ui.edit('c')
      await ui.fire(350)
      for(let i=0;i<polls;i++)await ui.poll()
      online=true
      if(polls<3)await ui.poll()
      await save(ui,'save')
      for(let i=0;i<8;i++)await ui.poll()
      assert.equal(picker,true)
      assert.equal(ui.field.value,'c')
      assert.equal(core.text,'c')
    })
  })
}

test('D06 export notice in a memory-only session',async()=>{
  let core={...opening,volatile:true}
  await withDesk('volatile',async(cmd,args)=>{
    if(cmd==='desk_view'){
      if(args?.fence)throw 'busy'
      return core
    }
    if(cmd==='commit_note')return pending()
    if(cmd==='pick_save'||cmd==='export_copy')return
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    await ui.fire(2400)
    await save(ui,'saveAs')
    assert.match(notice(),/Copy saved/)
    assert.doesNotMatch(notice(),/draft will remain/)
  })
})

const idle = async ui => {
  for (let i=0;i<8;i++) await ui.poll()
}

for(const mode of ['idle','manual','new-retired']) {
  test('E01 resume local checkpoint after '+mode, async()=>{
    let core=opening, online=false
    const calls=[]
    const isNew=mode==='new-retired'
    await withDesk('E01'+mode,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(!args?.fence)return core
        if(!online)throw 'busy'
        if(isNew)core={...opening,stamp:{id:5,revision:1},retired:opening.stamp,operation:null}
        return core
      }
      if(cmd==='next_action')return {action:null}
      calls.push(cmd)
      if(cmd==='pick_save')return
      if(cmd==='open_note')return new Promise(()=>{})
      if(cmd==='save_note'){
        core={...opening,name:'B.md',stamp:{id:6,revision:1},operation:args.operation}
        return new Promise(()=>{})
      }
      if(cmd==='commit_note'){
        assert.deepEqual(args.stamp,core.stamp)
        core={...core,stamp:{id:core.stamp.id,revision:2},text:args.text,dirty:true}
        return [core.stamp,true]
      }
      throw Error(cmd)
    },async ui=>{
      ui.button(isNew?'new':'saveAs').click()
      await settle()
      await ui.fire(2400)
      assert.equal(ui.field.readOnly,false)
      ui.edit('c')
      await ui.fire(350)
      if(mode!=='idle')await idle(ui)
      online=true
      if(mode!=='idle')ui.button('save').click()
      await settle()
      await idle(ui)
      assert.equal(ui.status(),'Draft saved in SQLite')
      assert.equal(calls.filter(c=>c==='save_note').length,Number(!isNew))
      assert.equal(ui.field.value,'c')
      assert.equal(core.text,'c')
    })
  })
}

for(const lost of [false,true]) {
  test('E02 picker closed, lost response = '+lost, async()=>{
    let closed=false, reads=0, writes=0
    await withDesk('E02'+lost,async(cmd,args)=>{
      if(cmd==='desk_view')return opening
      if(cmd==='next_action'){reads++;return {action:null}}
      if(cmd==='pick_save'){
        closed=true
        if(lost)return new Promise(()=>{})
        throw 'cancelled'
      }
      if(cmd==='commit_note'){writes++;return [{id:5,revision:1},true]}
      throw Error(cmd)
    },async ui=>{
      ui.edit('b')
      ui.button('saveAs').click()
      await settle()
      await ui.fire(350)
      for(let i=0;i<24;i++){
        if(ui.waiting(2400))await ui.fire(2400)
        await ui.poll()
      }
      assert.ok(reads>0)
      assert.equal(closed,true)
      assert.equal(ui.field.readOnly,false)
      assert.equal(writes,1)
    })
  })
}

test('E02 control: keep a running dialog exclusive until cancelled', async()=>{
  const dialog=Promise.withResolvers()
  let writes=0, picks=0
  await withDesk('E02-running',async(cmd,args)=>{
    if(cmd==='desk_view'){
      if(args?.probe)throw 'busy'
      return opening
    }
    if(cmd==='next_action')return {action:null}
    if(cmd==='pick_save'){picks++;return dialog.promise}
    if(cmd==='commit_note'){writes++;return [{id:5,revision:1},true]}
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    ui.button('saveAs').click()
    await settle()
    await ui.fire(350)
    await ui.fire(2400)
    await idle(ui)
    assert.equal(ui.field.readOnly,true)
    assert.equal(writes,0)
    dialog.reject('cancelled')
    await settle()
    assert.equal(ui.field.readOnly,false)
    assert.equal(writes,1)
    assert.equal(picks,1)
  })
})

for(const degraded of [false,true]) {
  test('E02 lost picker receipt resolves exactly one approved path, export='+degraded,async()=>{
    const choice=Promise.withResolvers()
    let selected,probes=0
    const writes=[]
    const base={...opening,degraded,picker:0}
    await withDesk('E02-chosen'+degraded,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(!args?.probe)return base
        assert.deepEqual(args.probe,[1,selected.operation])
        if(++probes===1)throw 'busy'
        return {...base,picker:1,chosen:true}
      }
      if(cmd==='next_action')return {action:null}
      if(cmd==='pick_save'){
        assert.equal(args.picker,1)
        assert.deepEqual(args.stamp,degraded?null:base.stamp)
        selected=args
        return choice.promise
      }
      assert.deepEqual(args.operation,selected.operation)
      writes.push(cmd)
      if(cmd==='export_copy')return null
      return {...base,operation:args.operation,stamp:{id:6,revision:1}}
    },async ui=>{
      await save(ui,'saveAs')
      await ui.fire(2400)
      assert.ok(ui.button('saveAs').disabled)
      assert.equal(writes.length,0)
      await ui.fire(2400)
      choice.resolve()
      await settle()
      assert.deepEqual(writes,[degraded?'export_copy':'save_note'])
      assert.equal(ui.button('saveAs').disabled,false)
    })
  })
}

test('E02 an old selection does not authorize an export or a file write',async()=>{
  let writes=0
  await withDesk('E02-wrong',async(cmd,args)=>{
    if(cmd==='desk_view')return {...opening,picker:0,chosen:!!args?.probe}
    if(cmd==='pick_save')return pending()
    writes++
  },async ui=>{
    await save(ui,'saveAs')
    await ui.fire(2400)
    assert.equal(writes,0)
    assert.equal(ui.field.readOnly,false)
  })
})

test('E06 absent storage metadata is visibly unconfirmed',async()=>{
  await withDesk('E06-missing',async(cmd,args)=>{
    if(cmd==='desk_view'){
      if(args?.fence)throw 'busy'
      return {...opening,volatile:undefined}
    }
    if(cmd==='commit_note')return pending()
    if(cmd==='pick_save'||cmd==='export_copy')return
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    await ui.fire(2400)
    await save(ui,'saveAs')
    assert.match(notice(),/Disk write unconfirmed/)
    assert.doesNotMatch(notice(),/draft on disk will remain/)
  })
})

test('a busy second wrap attempt retains the unconfirmed first write',async()=>{
  let sends=0
  await withDesk('wrap-again',async cmd=>{
    if(cmd==='desk_view')return opening
    if(cmd==='set_wrap' && ++sends===1)return pending()
    if(cmd==='next_action')return {wrap:false,wrap_revision:1,action:null}
    throw 'busy'
  },async ui=>{
    await save(ui,'wrap')
    await ui.fire(2400)
    await save(ui,'wrap')
    assert.match(notice(),/Word wrap unconfirmed/)
    await ui.poll()
    assert.equal(ui.field.wrap,'off')
    assert.doesNotMatch(notice(),/Word wrap unconfirmed/)
  })
})

for (const kind of ['new','incoming','open']) {
  test('F01 lost switch receipt after a live dialog '+kind,async()=>{
    let core={...opening,dirty:true}, calls=0, busy=true
    await withDesk('switch-'+kind,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(args?.fence && busy)throw 'busy'
        return core
      }
      if(cmd==='next_action')return {action:'incoming',delivery:null}
      assert.equal(cmd,'open_note')
      calls++
      core={...core,stamp:{id:6,revision:0},operation:args.operation,text:'next',dirty:false}
      return pending()
    },async ui=>{
      if(kind==='incoming')await ui.poll()
      else await save(ui,kind)
      await ui.fire(2400)
      assert.ok(ui.field.readOnly)
      busy=false
      await ui.fire(2400)
      assert.equal(ui.field.value,'next')
      assert.equal(ui.field.readOnly,false)
      assert.equal(calls,1)
    })
  })
}

for(const reason of ['cancelled','encoding','recovery_failed']){
  test('F01 preserve late native decision '+reason,async()=>{
    const gate=Promise.withResolvers()
    let busy=true, stamp
    await withDesk('decision-'+reason,async(cmd,args)=>{
      if(cmd==='open_note')return gate.promise
      if(cmd==='commit_note'){
        stamp=args.stamp
        return [{id:5,revision:2},true]
      }
      if(!args?.fence)return opening
      if(busy)throw 'busy'
      return {...opening,stamp:{id:5,revision:1},retired:opening.stamp}
    },async ui=>{
      await save(ui,'open')
      await ui.fire(2400)
      gate.reject(reason)
      busy=false
      await ui.fire(2400)
      assert.equal(ui.field.readOnly,false)
      if(reason==='cancelled')assert.equal(notice(),'')
      else assert.match(notice(),reason==='encoding'?/UTF-8/:/Draft failed/)
      ui.edit('after')
      await ui.fire(350)
      assert.deepEqual(stamp,{id:5,revision:1})
    })
  })
}

test('F01 a lost retirement reply cannot release a stale stamp',async()=>{
  let reads=0, attempts=0
  await withDesk('retire-lost',async(cmd,args)=>{
    if(cmd==='open_note'){attempts++;return pending()}
    if(!args?.fence)return opening
    if(++reads===1)return pending()
    return {...opening,stamp:{id:5,revision:1},retired:opening.stamp}
  },async ui=>{
    await save(ui,'open')
    await ui.fire(2400)
    await ui.fire(2400)
    assert.equal(ui.field.readOnly,true)
    await ui.fire(2400)
    assert.equal(ui.field.value,'a')
    assert.equal(ui.field.readOnly,false)
    assert.equal(attempts,1)
    assert.match(notice(),/Try/)
  })
})

for(const volatile of [null,undefined,0,'false']){
  test('F02 unknown storage after checkpoint '+String(volatile),async()=>{
    await withDesk('storage-'+String(volatile),async cmd=>{
      if(cmd==='desk_view')return {...opening,volatile}
      if(cmd==='commit_note')return [{id:5,revision:1},true]
      throw Error(cmd)
    },async ui=>{
      ui.edit('draft')
      await ui.fire(350)
      assert.equal(ui.status(),'Write unconfirmed')
      assert.match(notice(),/Disk write unconfirmed/)
    })
  })
}

test('F03 reject invalid deliveries before invoking or acknowledging',async()=>{
  const ids=[undefined,null,0,-1,0.5,'1',2**32,1,1]
  const acks=[]
  let requests=0
  await withDesk('delivery',async(cmd,args)=>{
    if(cmd==='desk_view')return opening
    if(cmd==='next_action'){
      acks.push(args.ack)
      return {action:'open',delivery:ids.shift()}
    }
    requests++
    throw 'cancelled'
  },async ui=>{
    for(let i=0;i<7;i++)await ui.poll()
    assert.equal(requests,0)
    assert.match(notice(),/queue/)
    await ui.poll()
    await ui.poll()
    assert.equal(requests,1)
    assert.deepEqual(acks,[...Array(8).fill(null),1])
  })
})

test('F04 preserve the newest preference through reordered admission',async()=>{
  let core=opening, first
  const versions=[]
  function accept(args){
    if(args.expected!==core.wrap_revision)throw 'stale'
    core={...core,wrap_revision:args.expected+1,wrap:args.value}
  }
  await withDesk('wrap-version',async(cmd,args)=>{
    if(cmd==='desk_view')return core
    if(cmd==='next_action')return {...core,action:null,delivery:null}
    versions.push(args.expected)
    if(!first){first=args;return pending()}
    accept(args)
  },async ui=>{
    await save(ui,'wrap')
    await ui.fire(2400)
    await save(ui,'wrap')
    await save(ui,'wrap')
    assert.deepEqual(versions,[0,0,1])
    assert.throws(()=>accept(first),e=>e==='stale')
    await ui.poll()
    assert.equal(ui.field.wrap,'soft')
    assert.equal(notice(),'')
  })
})

test('F04 editing and the draft survive both unanswered preference calls',async()=>{
  const drafts=[]
  let reads=0
  await withDesk('wrap-input',async(cmd,args)=>{
    if(cmd==='desk_view')return reads++ ? pending() : opening
    if(cmd==='set_wrap')return pending()
    if(cmd==='commit_note'){
      drafts.push(args.text)
      return [{id:5,revision:1},true]
    }
    throw Error(cmd)
  },async ui=>{
    await save(ui,'wrap')
    assert.equal(ui.field.readOnly,false)
    ui.edit('during write')
    await ui.fire(2400)
    assert.equal(ui.field.readOnly,false)
    ui.edit('during read')
    await ui.fire(350)
    await ui.fire(2400)
    assert.deepEqual(drafts,['during read'])
    assert.equal(ui.field.value,'during read')
    assert.equal(ui.status(),'Draft saved in SQLite')
  })
})

test('F04 a partial poll cannot erase the current preference version',async()=>{
  const expected=[]
  await withDesk('wrap-poll',async(cmd,args)=>{
    if(cmd==='desk_view')return {...opening,wrap_revision:7}
    if(cmd==='next_action')return {action:null,delivery:null,wrap:true}
    if(cmd==='set_wrap')expected.push(args.expected)
  },async ui=>{
    await ui.poll()
    await save(ui,'wrap')
    assert.deepEqual(expected,[7])
  })
})
for (const match of [true,false]) {
  test('G01 allow a slower guarded read and check the operation, match='+match,async()=>{
    let calls=0, reads=0, receipt
    const late=Promise.withResolvers()
    await withDesk('slow-fence-'+match,async(cmd,args)=>{
      if(cmd==='open_note'){
        calls++
        receipt={...opening,stamp:{id:6,revision:0},text:'B',
          operation:match?args.operation:[]}
        return pending()
      }
      if(!args?.fence)return opening
      assert.deepEqual(args.fence,opening.stamp)
      return ++reads===1?pending():late.promise
    },async ui=>{
      await save(ui,'open')
      await ui.fire(2400)
      await ui.fire(2400)
      await ui.fire(2400)
      assert.ok(ui.waiting(4800))
      assert.equal(ui.field.readOnly,true)
      late.resolve(receipt)
      await settle()
      assert.equal(calls,1)
      assert.equal(ui.field.value,match?'B':'a')
      assert.equal(ui.field.readOnly,false)
      if(!match)assert.match(ui.status(),/[Cc]onflict/)
    })
  })
}

for(const second of ['new','open']){
  test('G03 reject a queued '+second+' after switching files',async()=>{
    const gate=Promise.withResolvers()
    const calls=[]
    await withDesk('queued-switch-'+second,async(cmd,args)=>{
      if(cmd==='desk_view')return opening
      if(cmd==='set_wrap')return gate.promise
      calls.push([cmd,args.stamp.id])
      return {...opening,wrap:false,wrap_revision:1,stamp:{id:6,revision:0},
        operation:args.operation,text:'B'}
    },async ui=>{
      await save(ui,'wrap')
      await save(ui,'open')
      await save(ui,second)
      gate.resolve()
      await settle()
      assert.deepEqual(calls,[['open_note',5]])
      assert.equal(ui.field.value,'B')
      assert.match(notice(),/Try/)
    })
  })
}

for(const via of ['desk_view','next_action']){
  for(const n of [undefined,6,7,8.5,-1,2**32,null,'8',8]){
    test('G04 verify preference revision in '+via+' '+typeof n+' '+n,async()=>{
      const initial={...opening,wrap_revision:7}
      const update={...initial,wrap:false,wrap_revision:n,action:null,delivery:null}
      if(n===undefined)delete update.wrap_revision
      let writing=false
      await withDesk('revision-'+via+typeof n+n,async cmd=>{
        if(!writing && cmd==='desk_view')return initial
        if(cmd==='set_wrap'){writing=true;return pending()}
        if(cmd===via)return update
        throw 'busy'
      },async ui=>{
        await save(ui,'wrap')
        await ui.fire(2400)
        if(via==='next_action')await ui.poll()
        assert.equal(ui.field.wrap,n===8?'off':'soft')
        assert.equal(ui.button('wrap').getAttribute('aria-pressed'),String(n!==8))
        assert.equal(notice().includes('Word wrap'),n!==8)
      })
    })
  }
}

test('G05 a burst of clicks leaves one wait ahead of the ready draft',async()=>{
  let writes=0
  const drafts=[]
  await withDesk('one-toggle',async(cmd,args)=>{
    if(cmd==='desk_view')return writes===0?opening:pending()
    if(cmd==='set_wrap'){writes++;return pending()}
    if(cmd==='commit_note'){
      drafts.push(args.text)
      return [{id:5,revision:1},true]
    }
    throw Error(cmd)
  },async ui=>{
    await save(ui,'wrap')
    ui.edit('local draft')
    assert.ok(ui.button('wrap').disabled)
    for(let i=0;i<3;i++)await save(ui,'wrap')
    await ui.fire(350)
    await ui.fire(2400)
    await ui.fire(2500)
    await ui.fire(2400)
    assert.equal(writes,1)
    assert.deepEqual(drafts,['local draft'])
    assert.equal(ui.button('wrap').disabled,false)
    assert.equal(ui.status(),'Draft saved in SQLite')
  })
})

test('G01 an immediate transport error cannot end a pending native decision',async()=>{
  let calls=0, probes=0, receipt
  await withDesk('open-transport',async(cmd,args)=>{
    if(cmd==='open_note'){
      calls++
      receipt={...opening,stamp:{id:6,revision:0},text:'B',operation:args.operation}
      throw Error('disconnected')
    }
    if(!args?.fence)return opening
    probes++
    if(probes===1)throw 'busy'
    if(probes===2)return opening
    return receipt
  },async ui=>{
    await save(ui,'open')
    for(let i=0;i<2;++i){
      assert.ok(ui.field.readOnly)
      assert.ok(ui.button('saveAs').disabled)
      await ui.fire(2400)
    }
    assert.equal(calls,1)
    assert.equal(probes,3)
    assert.equal(ui.field.value,'B')
    assert.equal(ui.field.readOnly,false)
  })
})

test('H01 a slow startup can recover and a late first reply cannot reload the page',async()=>{
  const first=Promise.withResolvers(), second=Promise.withResolvers()
  let reads=0
  await withDesk('startup-slow',async cmd=>{
    if(cmd==='desk_view')return ++reads===1?first.promise:second.promise
    throw Error(cmd)
  },async ui=>{
    await ui.fire(2400)
    assert.ok(ui.field.readOnly)
    await ui.poll()
    assert.ok(ui.waiting(4800))
    second.resolve(opening)
    await settle()
    assert.equal(ui.field.value,'a')
    assert.equal(ui.field.readOnly,false)
    ui.edit('local draft')
    first.resolve({...opening,text:'obsolete'})
    await settle()
    assert.equal(ui.field.value,'local draft')
    assert.equal(reads,2)
  })
})

for(const reason of ['busy','unchanged','lost']){
  test('H01 verify close retirement after '+reason, async()=>{
    const slow=Promise.withResolvers()
    let probes=0, closes=0, committed
    await withDesk('slow-close-'+reason,async(cmd,args)=>{
      if(cmd==='next_action')return {action:'close',delivery:42}
      if(cmd==='close_note'){closes++;return pending()}
      if(cmd==='commit_note'){
        committed=args.stamp
        return [{id:5,revision:2},true]
      }
      if(!args?.fence)return opening
      assert.deepEqual(args.fence,opening.stamp)
      if(++probes>1)return slow.promise
      if(reason==='busy')throw 'busy'
      return reason==='lost'?pending():opening
    },async ui=>{
      await ui.poll()
      await ui.fire(2400)
      if(reason==='lost')await ui.fire(2400)
      assert.ok(ui.field.readOnly)
      await ui.fire(2400)
      assert.ok(ui.waiting(4800))
      assert.ok(ui.button('save').disabled)
      slow.resolve(fresh(opening.stamp))
      await settle()
      assert.equal(closes,1)
      assert.equal(ui.field.readOnly,false)
      ui.edit('continued')
      await ui.fire(350)
      assert.deepEqual(committed,{id:5,revision:1})
    })
  })
}

for(const mode of ['file','export','expired','wrong']){
  test('H01 slow picker confirmation '+mode,async()=>{
    const slow=Promise.withResolvers()
    const base={...opening,picker:0,degraded:mode==='export'}
    let picks=0, probes=0, selected
    const writes=[]
    await withDesk('slow-path-'+mode,async(cmd,args)=>{
      if(cmd==='pick_save'){picks++;selected=args;return pending()}
      if(cmd==='desk_view'){
        if(!args?.probe)return base
        assert.deepEqual(args.probe,[1,selected.operation])
        return ++probes===1?pending():slow.promise
      }
      writes.push(cmd)
      assert.deepEqual(args.operation,selected.operation)
      if(cmd==='export_copy')return null
      return {...base,operation:args.operation,stamp:{id:6,revision:1}}
    },async ui=>{
      await save(ui,'saveAs')
      for(let i=0;i<3;i++)await ui.fire(2400)
      assert.ok(ui.waiting(4800))
      assert.ok(ui.field.readOnly)
      slow.resolve({...base,picker:mode==='wrong'?2:1,chosen:mode!=='expired'})
      await settle()
      assert.equal(picks,1)
      assert.equal(probes,2)
      assert.deepEqual(writes,mode==='export'?['export_copy']:mode==='file'?['save_note']:[])
      assert.equal(ui.field.readOnly,!!base.degraded)
      assert.equal(ui.button('saveAs').disabled,false)
    })
  })
}

for(const action of ['save','close']){
  test('I01 slow native '+action+' allows draft progress and executes once',async()=>{
    const slow=Promise.withResolvers()
    let polls=0, commits=0, actions=0
    const ack=[]
    const pulse={action,delivery:5,external:false}
    await withDesk('menu-slow-'+action,async(cmd,args)=>{
      if(cmd==='desk_view')return opening
      if(cmd==='next_action'){
        ack.push(args.ack)
        if(++polls===1)return pending()
        return polls===2?slow.promise:pulse
      }
      if(cmd==='commit_note'){
        commits++
        return [{id:5,revision:1},true]
      }
      if(action==='save')assert.equal(args.menu,5)
      actions++
      throw 'cancelled'
    },async ui=>{
      await ui.poll()
      await ui.fire(2400)
      ui.edit('b')
      await ui.poll()
      assert.ok(ui.waiting(4800))
      await ui.fire(350)
      assert.equal(commits,1)
      assert.equal(ui.field.readOnly,false)
      slow.resolve(pulse)
      await settle()
      await ui.poll()
      assert.equal(actions,1)
      assert.deepEqual(ack,[null,null,5])
    })
  })
}

test('I01 a detached menu reply cannot change the next document',async()=>{
  const delayed=Promise.withResolvers()
  let reads=0, opened=0, saves=0
  await withDesk('menu-old-document',async(cmd,args)=>{
    if(cmd==='desk_view')return opening
    if(cmd==='next_action'){
      if(++reads===1)return delayed.promise
      assert.equal(args.ack,null)
      return {action:'document-changed',delivery:7}
    }
    if(cmd==='open_note'){
      opened++
      return {...opening,text:'B',stamp:{id:6,revision:0},operation:args.operation}
    }
    saves++
    throw 'stale'
  },async ui=>{
    await ui.poll()
    ui.button('open').click()
    await settle()
    assert.equal(opened,1)
    delayed.resolve({action:'save',delivery:7})
    await settle()
    assert.equal(ui.field.value,'B')
    await ui.poll()
    assert.match(notice(),/Try again/)
    assert.equal(saves,0)
  })
})

for(const manual of [true,false]){
  test('I01 late save receipt is accepted once, manual='+manual,async()=>{
    let writes=0, core=opening, probes=0
    const slow=Promise.withResolvers()
    await withDesk('save-probe-'+manual,async(cmd,args)=>{
      if(cmd==='desk_view'){
        if(!args?.fence)return opening
        return ++probes===1?pending():slow.promise
      }
      if(cmd==='next_action')return {action:null}
      assert.equal(cmd,'save_note')
      writes++
      core={...opening,stamp:{id:5,revision:1},operation:args.operation}
      return pending()
    },async ui=>{
      await save(ui,'save')
      await ui.fire(2400)
      await ui.fire(2400)
      if(manual)await save(ui,'save')
      else await ui.poll()
      assert.ok(ui.waiting(4800))
      slow.resolve(core)
      await settle()
      assert.equal(ui.status(),'No changes')
      assert.equal(writes,1)
      assert.equal(probes,2)
    })
  })
}

const filePulse = external => ({action:null,delivery:null,external,wrap:true,wrap_revision:0,available:false,shortcut:false})
for (const late of [false,true]) {
  test('J02 pre-save watch reply, late='+late,async()=>{
    const watch=Promise.withResolvers()
    let polls=0, writes=0
    await withDesk('watch-'+late, async(cmd,args)=>{
      if(cmd==='desk_view')return opening
      if(cmd==='next_action')return ++polls===1 ? watch.promise : filePulse(false)
      assert.equal(cmd,'save_note')
      writes++
      return {...opening,stamp:{id:5,revision:1},text:'b',external:false,operation:args.operation}
    },async ui=>{
      ui.edit('b')
      await ui.poll()
      // The first scan saw a transient read error. The baseline is available again at save.
      if(!late){watch.resolve(filePulse(true));await settle()}
      await save(ui)
      if(late){watch.resolve(filePulse(true));await settle()}
      assert.equal(writes,1)
      assert.equal(ui.status(),'No changes')
      const afterSave=notice()
      await save(ui)
      await ui.poll()
      await save(ui)
      assert.equal(writes,1)
      assert.doesNotMatch(afterSave,/File changed/)
      assert.doesNotMatch(notice(),/File changed/)
    })
  })
}
for (const marker of [true,undefined,null,0]) {
  test('J03 checkpoint dirty='+String(marker), async()=>{
    const stamp={id:5,revision:1}
    await withDesk('dirty-'+String(marker),async(cmd,args)=>{
      if(cmd==='desk_view' && !args?.fence)return opening
      if(cmd==='desk_view')throw 'busy'
      assert.equal(cmd,'commit_note')
      return marker===undefined?[stamp]:[stamp,marker]
    },async ui=>{
      ui.edit('b')
      await ui.fire(350)

      assert.equal(ui.field.value,'b')
      if(marker===true)assert.equal(ui.status(),'Draft saved in SQLite')
      else assert.equal(ui.status(),'Write unconfirmed')
    })
  })
}

test('J01 a new menu delivery only writes the changed snapshot', async()=>{
  const texts=[]
  let index=0
  await withDesk('menu-repeated-save',async(cmd,args)=>{
    if(cmd==='desk_view')return opening
    if(cmd==='next_action'){
      assert.equal(args.ack,index || null)
      return {...filePulse(false),action:'save',delivery:++index}
    }
    assert.equal(cmd,'save_note')
    assert.equal(args.menu,index)
    texts.push(args.pending)
    return {...opening,stamp:{id:5,revision:texts.length},operation:args.operation,text:args.pending}
  },async ui=>{
    ui.edit('b')
    await ui.poll()
    ui.edit('c')
    await ui.poll()
    await ui.poll()
    assert.equal(index,3)
    assert.deepEqual(texts,['b','c'])
    assert.equal(ui.status(),'No changes')
  })
})

test('J02 fresh divergence stays visible until a later matching observation',async()=>{
  let external=true
  await withDesk('fresh-divergence',async(cmd,args)=>{
    if(cmd==='desk_view')return opening
    if(cmd==='next_action')return filePulse(external)
    assert.equal(cmd,'save_note')
    return {...opening,stamp:{id:5,revision:1},text:'b',operation:args.operation}
  },async ui=>{
    ui.edit('b')
    await save(ui)
    await ui.poll()
    await save(ui)
    assert.match(notice(),/File changed/)
    external=false
    await ui.poll()
    await save(ui)
    assert.doesNotMatch(notice(),/File changed/)
  })
})

test('J02 a stale scan still delivers new wrap and a close action',async()=>{
  const watch=Promise.withResolvers()
  let closes=0
  await withDesk('stale-watch-fresh-menu',async(cmd,args)=>{
    if(cmd==='desk_view')return opening
    if(cmd==='next_action')return watch.promise
    if(cmd==='save_note')return {...opening,stamp:{id:5,revision:1},text:'b',operation:args.operation}
    assert.equal(cmd,'close_note')
    closes++
    throw 'cancelled'
  },async ui=>{
    ui.edit('b')
    await ui.poll()
    await save(ui)
    watch.resolve({...filePulse(true),wrap:false,wrap_revision:1,action:'close',delivery:1})
    await settle()
    assert.equal(closes,1)
    assert.equal(ui.field.wrap,'off')
    assert.doesNotMatch(notice(),/File changed/)
  })
})

test('J05 an older empty menu reply cannot authorize a switch after the export prompt',async()=>{
  const read=Promise.withResolvers(),empty=Promise.withResolvers()
  let core=opening, online=false, pendingMenu=false, selected=0
  await withDesk('late-empty-after-export',async(cmd,args)=>{
    if(cmd==='desk_view'){
      if(core===opening)return core
      if(!online)throw 'busy'
      return read.promise
    }
    if(cmd==='commit_note'){
      core={...opening,text:args.text,dirty:true,stamp:{id:5,revision:1},operation:args.operation}
      throw Error('lost')
    }
    if(cmd==='next_action'){
      if(!online)return filePulse(false)
      if(!pendingMenu)return empty.promise
      return {...filePulse(false),action:'saveAs',delivery:args.ack?8:7}
    }
    if(cmd==='pick_save'){selected++;throw 'cancelled'}
    throw Error(cmd)
  },async ui=>{
    ui.edit('b')
    await ui.fire(350)
    await ui.poll()
    await ui.poll()
    online=true
    await ui.poll()
    ui.edit('bx')
    ui.edit('b')
    read.resolve(core)
    await settle()
    assert.match(notice(),/to save a copy/)
    pendingMenu=true
    empty.resolve(filePulse(false))
    await settle()
    await ui.poll()
    assert.equal(selected,0)
    assert.match(notice(),/Try again/)
    await ui.poll()
    assert.equal(selected,1)
  })
})
const uncertain = /Export unconfirmed.*Check the file/
async function click(ui, action) {
  assert.ok(!ui.button(action).disabled)
  ui.button(action).click()
  await settle()
}

for (const mode of ['success','exists','timeout','lost']) {
  test('K02 export ' + mode, async () => {
    const copies = []
    function handle(cmd, args) {
      if (cmd === 'desk_view') return {...opening, degraded:true}
      if (cmd === 'pick_save') return
      assert.equal(cmd,'export_copy')
      if (mode === 'exists') throw 'exists'
      copies.push(args.text)
      if (mode === 'timeout') return new Promise(()=>{})
      if (mode === 'lost') throw new Error('transport interrupted')
    }
    await withDesk('copy-'+mode,handle,async ui => {
      await click(ui,'saveAs')
      if (mode === 'timeout') await ui.fire(2400)
      assert.deepEqual(copies, mode === 'exists' ? [] : ['a'])
      const expected = {exists:/Name already in use/,success:/Copy saved/}
      assert.match(notice(),expected[mode] ?? uncertain)
    })
  })
}

test('K02 export warning survives automatic draft acknowledgement',async () => {
  let core = opening, online = false
  const copies = []
  function handle(cmd,args) {
    switch (cmd) {
      case 'desk_view':
        if (core === opening || online) return core
        throw 'busy'
      case 'commit_note':
        core = {...opening,text:args.text,dirty:true,stamp:{id:5,revision:1},operation:args.operation}
        throw new Error('draft response lost')
      case 'pick_save': return
      case 'export_copy':
        copies.push(args.text)
        return new Promise(()=>{})
      case 'next_action': return {action:null,delivery:null,external:false,wrap:true,wrap_revision:0}
      default: assert.fail(cmd)
    }
  }
  await withDesk('ack-draft',handle,async ui => {
    ui.edit('b')
    await ui.fire(350)
    await click(ui,'saveAs')
    await ui.fire(2400)
    assert.match(notice(),uncertain)
    online=true
    await ui.poll()
    assert.equal(ui.status(),'Draft saved in SQLite')
    assert.deepEqual(copies,['b'])
    assert.match(notice(),uncertain)
  })
})

for (const late of [false,true]) {
  test('K03 read-only rejection '+(late?'after':'before')+' deadline',async () => {
    const reply = Promise.withResolvers()
    const fence = Promise.withResolvers()
    function handle(cmd,args) {
      if (cmd === 'desk_view') return args?.fence ? fence.promise : opening
      assert.equal(cmd,'save_note')
      return reply.promise
    }
    await withDesk('save-'+late,handle,async ui => {
      ui.edit('b')
      await click(ui,'save')
      if (late) await ui.fire(2400)
      reply.reject('read_only')
      await settle()
      if (late) {
        fence.resolve({...opening,stamp:{id:5,revision:1},retired:opening.stamp,operation:null})
        await settle()
      }
      assert.equal(ui.field.value,'b')
      assert.match(notice(),/Read-only.*Create a copy/)
    })
  })
}

for (const known of [false,true]) {
  test('K03 busy then a '+(known?'known':'missing')+' rejection',async () => {
    const reply = Promise.withResolvers()
    let probes = 0
    function handle(cmd,args) {
      switch (cmd) {
        case 'desk_view':
          if (!args?.fence) return opening
          if (++probes === 1) throw 'busy'
          return {...opening,stamp:{id:5,revision:1},retired:opening.stamp,operation:null}
        case 'save_note': return reply.promise
        case 'commit_note': return [{id:5,revision:2},true]
        case 'next_action': return {action:null,delivery:null,external:false,wrap:true,wrap_revision:0}
        default: assert.fail(cmd)
      }
    }
    await withDesk('busy-'+known,handle,async ui => {
      ui.edit('b')
      await click(ui,'save')
      await ui.fire(2400)
      assert.equal(probes,1)
      if (known) reply.reject('read_only')
      await settle()
      await ui.poll()
      assert.equal(probes,2)
      assert.equal(ui.field.value,'b')
      assert.match(notice(),known ? /Read-only.*Create a copy/ : /Try again/)
    })
  })
}

test('K01 watcher mode follows current scan and ignores a stale revision',async()=>{
  const delayed = Promise.withResolvers()
  const watch = () => document.querySelector('#watch').textContent
  let polls = 0
  await withDesk('mode-update', (cmd,args) => {
    if(cmd==='desk_view')return {...opening,native:true}
    if(cmd==='next_action'){
      if(++polls===3)return delayed.promise
      return {...filePulse(false),native:polls===2}
    }
    assert.equal(cmd,'save_note')
    return {...opening,native:true,stamp:{id:5,revision:1},text:'b',operation:args.operation}
  },async ui=>{
    await ui.poll()
    assert.equal(watch(),'Polling file')
    await ui.poll()
    assert.equal(watch(),'Watching file')
    ui.edit('b')
    await ui.poll()
    await save(ui)
    delayed.resolve({...filePulse(false),native:false})
    await settle()
    assert.equal(watch(),'Watching file')
  })
})

test('K02 only an explicit check releases an uncertain export for retry',async()=>{
  let copies = 0
  await withDesk('export-check',cmd=>{
    if(cmd==='desk_view')return {...opening,degraded:true}
    if(cmd==='next_action')return filePulse(false)
    if(cmd==='pick_save')return
    assert.equal(cmd,'export_copy')
    if(++copies===1)throw new Error('private data')
  },async ui=>{
    await click(ui,'saveAs')
    await ui.poll()
    assert.match(notice(),uncertain)
    assert.doesNotMatch(notice(),/private data|Copy saved/)
    const check = document.querySelector('#checked')
    assert.ok(!check.hidden && !check.disabled)
    assert.ok(ui.button('saveAs').disabled)
    assert.equal(copies,1)
    check.click()
    assert.ok(check.hidden)
    assert.doesNotMatch(notice(),/Export|Copy saved/)
    await click(ui,'saveAs')
    assert.match(notice(),/Copy saved/)
    assert.equal(copies,2)
  })
})

test('K03 late rejection applies only to its own failed save', async()=>{
  const reply=Promise.withResolvers()
  let writes=0
  await withDesk('late-cause', (cmd,args)=>{
    if(cmd==='desk_view' && !args?.fence)return opening
    if(cmd==='desk_view')return {...opening,stamp:{id:5,revision:1},retired:opening.stamp}
    assert.equal(cmd,'save_note')
    if(++writes===1)return reply.promise
    return {...opening,stamp:{id:5,revision:2},text:'b',operation:args.operation}
  },async ui=>{
    ui.edit('b')
    await save(ui)
    await ui.fire(2400)
    assert.match(notice(),/Try/)
    await save(ui)
    reply.reject('read_only')
    await settle()
    assert.equal(ui.status(),'No changes')
    assert.equal(notice(),'')
  })
})
for(const [mode,reply] of [['unit',null],['void',undefined],['false',false],['object',{ok:false}]]) {
  test('L04 export reply '+mode,async()=>{
    let writes=0
    await withDesk('receipt-'+mode,(cmd,args)=>{
      if(cmd==='desk_view')return {...opening,degraded:true}
      if(cmd==='pick_save')return
      assert.equal(cmd,'export_copy')
      writes++
      return reply
    },async ui=>{
      await click(ui,'saveAs')
      assert.equal(writes,1)
      if(reply==null)return assert.match(notice(),/Copy saved/)
      assert.doesNotMatch(notice(),/Copy saved/)
      assert.match(notice(),uncertain)
    })
  })
}
