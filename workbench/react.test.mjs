import { test, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { act, createElement, StrictMode } from 'react';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
let App, page = 0;

globalThis.IS_REACT_ACT_ENVIRONMENT = true;
const dom = new JSDOM('<div id="root"></div>', { url: 'http://localhost:5183/' });
globalThis.window = dom.window;
globalThis.document = window.document;
const { createRoot } = await import('react-dom/client');
const host = document.getElementById('root');
let root;

async function mount() {
  App ??= (await import('./.test-build/App.js?page=' + ++page)).App;
  root = createRoot(host);
  await act(async () => root.render(createElement(StrictMode, null, createElement(App))));
}

async function unmount() {
  await act(async () => root.unmount());
  root = undefined;
}

afterEach(async () => {
  if (root) await unmount();
  App = undefined;
  clearMocks();
});

test('StrictMode ignores the obsolete initial response and clicks edit exactly once', async () => {
  const first = Promise.withResolvers();
  let reads = 0, edits = 0;
  mockIPC((cmd, args) => {
    if (cmd === 'session_view') return ++reads === 1 ? first.promise : state({revisions:[1,2]});
    assert.equal(cmd, 'edit_note');
    assert.equal(args.index, 1);
    edits++;
    return state({revisions:[1,3],lastEdit:1});
  });
  await mount();
  assert.equal(reads, 2);
  await act(async () => first.resolve(state({revisions:[6,9]})));
  assert.equal(host.querySelector('strong').textContent, 'Revision 1');
  await act(async () => host.querySelectorAll('article button')[1].click());
  assert.equal(edits, 1);
  assert.equal(host.querySelectorAll('strong')[1].textContent, 'Revision 3');
});

test('unmount cancels once, even if the worker has not sent the first tick', async () => {
  const pending = Promise.withResolvers();
  const ids = [];
  let channel;
  mockIPC((cmd, args) => {
    if (cmd === 'session_view') return state();
    if (cmd === 'cancel_job') { ids.push(args.id); return; }
    channel = args.onProgress;
    return pending.promise;
  });
  await mount();
  await act(async () => host.querySelector('footer button').click());
  await unmount();
  channel.onmessage({ id: 1, percent: 5 });
  channel.onmessage({ id: 1, percent: 12 });
  pending.reject('cancelled');
  await mount();
  assert.deepEqual(ids, [1]);
  assert.equal(host.querySelector('progress').value, 0);
});

test('100 percent requires a successful terminal response', async () => {
  const pending = Promise.withResolvers();
  let channel;
  mockIPC((cmd, args) => {
    if (cmd === 'session_view') return state({revisions:[2,1]});
    channel = args.onProgress;
    return pending.promise;
  });
  await mount();
  await act(async () => host.querySelector('footer button').click());
  await act(async () => channel.onmessage({ id: 1, percent: 100 }));
  assert.equal(host.querySelector('progress').value, 99);
  await act(async () => pending.resolve({ revisions: [2, 1] }));
  assert.equal(host.querySelector('progress').value, 100);
  await act(async () => channel.onmessage({ id: 1, percent: 11 }));
  assert.equal(host.querySelector('progress').value, 100);
});

const state = (overrides = {}) => ({
  revisions:[0,0], lastEdit:0, lastRun:0, activeJob:null, ...overrides
});
const click = button => act(async () => button.click());
const advance = (t, ms) => act(async () => t.mock.timers.tick(ms));

for (const active of [false,true]) {
  test('lost terminal reply, worker active at first probe = '+active, async t => {
    t.mock.timers.enable({apis:['setTimeout']});
    const result = Promise.withResolvers();
    let live=active, channel;
    const runs=[], checks=[], cancels=[];
    mockIPC((cmd,args)=>{
      if (cmd==='session_view') {
        if (!args.retireRun) return state({lastRun:4});
        checks.push(args.retireRun);
        return state({lastRun:5,activeJob:live?5:null});
      }
      if (cmd==='cancel_job') { cancels.push(args.id); return; }
      channel=args.onProgress;
      runs.push(args.ticket);
      return runs.length===1 ? result.promise : {revisions:[2,1]};
    });
    await mount();
    const [start,cancel]=host.querySelectorAll('footer button');
    await click(start);
    await act(async()=>channel.onmessage({id:5,percent:10}));
    await click(cancel);
    await advance(t,8000);
    if(active) {
      assert.equal(start.disabled,true);
      live=false;
      await click(host.querySelector('footer button:last-child'));
    }
    assert.equal(start.disabled,false);
    assert.deepEqual(checks,active?[5,5]:[5]);
    assert.deepEqual(cancels,[5]);
    assert.equal(host.querySelector('progress').value,10);
    await click(start);
    assert.deepEqual(runs,[5,6]);
    await act(async()=>result.resolve({revisions:[9,9]}));
    assert.match(host.querySelector('[role=status]').textContent,/2 and 1/);
  });
}

test('failed probe forbids restart and a later check can retire a missing run',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  let probes=0;
  mockIPC((cmd,args)=>{
    if(cmd==='run_job')return new Promise(()=>{});
    if(!args.retireRun)return state();
    if(++probes===1)throw Error('offline');
    return state({lastRun:1});
  });
  await mount();
  const start=host.querySelector('footer button');
  await click(start);
  await advance(t,8000);
  assert.equal(start.disabled,true);
  await click(host.querySelector('footer button:last-child'));
  assert.equal(start.disabled,false);
  assert.equal(host.querySelector('progress').value,0);
});

for (const applied of [true,false]) {
  test('lost edit and failed read: manual reconciliation, applied = '+applied,async t=>{
    t.mock.timers.enable({apis:['setTimeout']});
    const late=Promise.withResolvers();
    let reads=0;
    const edits=[];
    mockIPC((cmd,args)=>{
      if(cmd==='edit_note') {
        edits.push(args.ticket);
        if(edits.length===1)return late.promise;
        return state({lastEdit:9,revisions:[2,0]});
      }
      if(!args.retireEdit)return state({lastEdit:7});
      if(++reads===1)throw Error('unavailable');
      return state({lastEdit:args.retireEdit,revisions:[Number(applied),0]});
    });
    await mount();
    const button=host.querySelector('article button');
    await click(button);
    await advance(t,2400);
    assert.equal(button.disabled,true);
    await click(host.querySelector('main > button'));
    assert.equal(button.disabled,false);
    assert.deepEqual(edits,[8]);
    assert.equal(host.querySelector('strong').textContent,'Revision '+Number(applied));
    await click(button);
    await act(async()=>late.resolve(state({lastEdit:8,revisions:[1,0]})));
    assert.deepEqual(edits,[8,9]);
    assert.equal(host.querySelector('strong').textContent,'Revision 2');
  });
}

test('slow manual snapshot wins over a late initial reply and resets its deadline',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  const first=Promise.withResolvers(), retry=Promise.withResolvers();
  let reads=0, edits=0;
  mockIPC((cmd,args)=>{
    if(cmd==='edit_note'){edits++;throw Error('offline');}
    assert.equal(cmd,'session_view');
    reads++;
    if(reads<=2)return first.promise;
    if(reads===3)return retry.promise;
    assert.equal(args.retireEdit,1);
    return new Promise(()=>{});
  });
  await mount();
  await advance(t,2400);
  await click(host.querySelector('main > button'));
  await advance(t,2700);
  await act(async()=>retry.resolve(state({revisions:[2,7]})));
  await act(async()=>first.resolve(state({revisions:[0,0]})));
  assert.equal(host.querySelector('strong').textContent,'Revision 2');
  await click(host.querySelector('article button'));
  await advance(t,2400);
  assert.ok(host.querySelector('main > button'));
  assert.equal(edits,1);
});

test('manual job verification can outlast the first missed snapshot',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  const late=Promise.withResolvers();
  let runs=0, probes=0;
  mockIPC((cmd,args)=>{
    if(cmd==='run_job'){runs++;return new Promise(()=>{});}
    if(!args.retireRun)return state();
    assert.equal(args.retireRun,1);
    return ++probes===1?new Promise(()=>{}):late.promise;
  });
  await mount();
  const start=host.querySelector('footer button');
  await click(start);
  await advance(t,8000);
  await advance(t,2400);
  await click(host.querySelector('footer button:last-child'));
  await advance(t,2700);
  await act(async()=>late.resolve(state({lastRun:1})));
  assert.equal(start.disabled,false);
  assert.equal(runs,1);
  assert.equal(probes,2);
});

test('revision growth alone cannot confirm a missing edit ticket',async()=>{
  let edits=0;
  mockIPC(async(cmd,args)=>{
    if(cmd==='edit_note'){edits++;throw Error('offline');}
    return args.retireEdit?state({revisions:[1,0]}):state();
  });
  await mount();
  await click(host.querySelector('article button'));
  assert.ok(host.querySelector('main > button'));
  assert.equal(host.querySelector('article button').disabled,true);
  assert.equal(host.querySelector('strong').textContent,'Revision 0');
  assert.equal(edits,1);
});
const launchState={revisions:[0,0], lastEdit:0, lastRun:0, activeJob:null}
for (const mode of ['failure','inactive']) {
  test('L02 React status after '+mode,async t=>{
    t.mock.timers.enable({apis:['setTimeout']})
    const done = Promise.withResolvers()
    let channel, cancels=0
    mockIPC((cmd,args)=>{
      if(cmd==='session_view'){
        if(!args.retireRun)return launchState
        return new Promise(()=>{})
      }
      if(cmd==='run_job'){
        channel=args.onProgress
        return done.promise
      }
      assert.equal(cmd,'cancel_job')
      if(++cancels===1)throw mode
    })
    await mount()
    const [start,cancel] = host.querySelectorAll('footer button')
    await click(start)
    await click(cancel)
    await act(async()=>t.mock.timers.tick(2400))
    await act(async()=>channel.onmessage({id:1,percent:65}))
    const status = host.querySelector('[role=status]').textContent
    const actual = host.querySelector('progress').value
    console.log({mode,status,actual,manual:!cancel.disabled})
    assert.equal(cancels,1)
    assert.ok(!cancel.disabled)
    await click(cancel)
    assert.equal(cancels,2)
    await act(async()=>done.reject('cancelled'))
    assert.match(host.querySelector('[role=status]').textContent,/Job cancelled/)
    assert.equal(actual,65)
    assert.match(status,/Cancellation unconfirmed/)
  })
}

test('M01 React shows progress from the second job after receiver_closed',async t=>{
  t.mock.timers.enable({apis:['setInterval']});
  const {App:Page}=await import('./.test-build/App.js?fresh-page');
  const done=Promise.withResolvers();
  let active=0,reads=0,channel;
  mockIPC((cmd,args)=>{
    if(cmd==='session_view'){
      if(active!==2)return state();
      assert.equal(args.retireRun,undefined);
      return state({lastRun:2,activeJob:2,progress:++reads===1?37:75});
    }
    active=args.ticket;
    if(active===1){
      channel=args.onProgress.id;
      window.__TAURI_INTERNALS__.runCallback(channel,{index:0,message:{id:1,percent:10}});
      throw 'receiver_closed';
    }
    assert.equal(args.onProgress,'snapshot');
    return done.promise;
  });
  root=createRoot(host);
  await act(async()=>root.render(createElement(StrictMode,null,createElement(Page))));
  const start=host.querySelector('footer button');
  await click(start);
  assert.equal(start.disabled,false);
  window.__TAURI_INTERNALS__.runCallback(channel,{index:2,end:true});
  await click(start);
  for(const percent of [37,75]){
    await act(async()=>t.mock.timers.tick(250));
    assert.equal(host.querySelector('progress').value,percent);
  }
  await act(async()=>done.resolve({revisions:[1,2]}));
  assert.equal(host.querySelector('progress').value,100);
  await act(async()=>t.mock.timers.tick(1000));
  assert.equal(reads,2);
});

const clickRun=()=>act(async()=>host.querySelector('footer button').click())

function transport(mode) {
  const calls=[],gate=Promise.withResolvers()
  const old=Promise.withResolvers(),live=Promise.withResolvers()
  let serial=0,active=null,cancelled=false
  async function invoke(cmd,args) {
    if(cmd==='session_view'){
      if(args.retireRun!=null){
        if(mode==='probe-late')await gate.promise
        serial=Math.max(serial,args.retireRun)
      }
      return {lastRun:serial,activeJob:active,lastEdit:0,revisions:[1,2]}
    }
    if(cmd==='run_job'){
      calls.push(args.ticket)
      if(calls.length===1 && mode!=='admitted')return old.promise
      if(args.ticket<=serial)throw 'retired'
      if(args.ticket!==serial+1)throw 'invalid_ticket'
      serial=args.ticket
      if(active!==null)throw 'busy'
      active=args.ticket
      return calls.length===1?old.promise:live.promise
    }
    assert.equal(cmd,'cancel_job')
    if(mode==='cancel-late')await gate.promise
    if(active!==args.id)throw 'inactive'
    active=null
    if(calls.length===1)old.reject('cancelled')
    else {cancelled=true;live.reject('cancelled')}
    return null
  }
  return {invoke,calls,gate,old,live,wasCancelled:()=>cancelled}
}
for(const mode of ['admitted','retired','cancel-late','probe-late']){
  test('N03 remount '+mode,async()=>{
    const native=transport(mode)
    mockIPC(native.invoke)
    await mount()
    await clickRun()
    await unmount()
    await mount()
    await clickRun()
    await act(async()=>native.gate.resolve())
    await act(async()=>native.old.reject('retired'))
    await act(async()=>native.live.resolve({revisions:[1,2]}))
    assert.deepEqual(native.calls,[1,2])
    assert.equal(native.wasCancelled(),false)
    assert.match(host.querySelector('[role=status]').textContent,/Verified revisions/)
  })
}

for(const mode of ['cancel','unmount']){
  test('N03 abandon reconciliation on '+mode,async()=>{
    const native=transport('probe-late')
    mockIPC(native.invoke)
    await mount()
    await clickRun()
    await unmount()
    await mount()
    await clickRun()
    if(mode==='cancel')await act(async()=>host.querySelectorAll('footer button')[1].click())
    else await unmount()
    await act(async()=>native.gate.resolve())
    await act(async()=>native.old.reject('retired'))
    assert.deepEqual(native.calls,[1])
  })
}

function editor(mode) {
  const gate = Promise.withResolvers()
  let serial = 0, value = 0
  const tickets = []
  async function invoke(cmd, args) {
    if (cmd === 'session_view') {
      if (args.retireEdit === serial+1) serial++
      return state({lastEdit:serial,revisions:[value,0]})
    }
    assert.equal(cmd,'edit_note')
    tickets.push(args.ticket)
    if (tickets.length===1 && mode!=='normal') await gate.promise
    if (args.ticket<=serial) throw 'retired'
    if (args.ticket!==serial+1) throw 'invalid_ticket'
    serial++
    value++
    return state({lastEdit:serial,revisions:[value,0]})
  }
  return {invoke,gate,tickets,actual:()=>value}
}

for (const mode of ['normal','delayed-before-mount','after-mount','after-next-click']) {
  test('O01 edit across remount '+mode, async () => {
    const native = editor(mode)
    mockIPC(native.invoke)
    await mount()
    await click(host.querySelector('article button'))
    await unmount()
    if (mode==='delayed-before-mount') native.gate.resolve()
    await mount()
    if (mode.startsWith('after-')) {
      assert.match(host.querySelector('[role=alert]').textContent,/not applied/)
    }
    if (mode!=='after-next-click') await act(async()=>native.gate.resolve())
    const before = {actual:native.actual(),shown:Number(host.querySelector('strong').textContent.split(' ').pop())}
    await click(host.querySelector('article button'))
    await act(async()=>native.gate.resolve())
    const after = {actual:native.actual(),shown:Number(host.querySelector('strong').textContent.split(' ').pop()),warning:host.querySelector('[role=alert]')?.textContent}
    assert.equal(before.actual,before.shown)
    assert.equal(after.warning,undefined)
    // The second click must own its ticket. A retired first intent may be skipped.
    assert.deepEqual(native.tickets,[1,2])
    assert.equal(after.actual,before.actual+1)
    assert.equal(after.shown,after.actual)
  })
}

function delayedReader(delay) {
  const tickets = []
  const pending = Promise.withResolvers()
  let serial=0, reads=0
  async function invoke(cmd,args) {
    if (cmd==='session_view') {
      if (args.retireRun!=null) {
        reads++
        serial = Math.max(serial,args.retireRun)
        await new Promise(resolve=>setTimeout(resolve,delay))
      }
      return state({lastRun:serial})
    }
    if (cmd==='cancel_job') {
      pending.reject('cancelled')
      return null
    }
    assert.equal(cmd,'run_job')
    if (args.ticket!==serial+1) throw 'invalid_ticket'
    serial++
    tickets.push(serial)
    if (tickets.length===1) return pending.promise
    return {revisions:[0,0]}
  }
  return {invoke,tickets,reads:()=>reads}
}

for (const delay of [100,2300,2700,4000]) {
  test('O02 reconcile detached job, delay '+delay+' ms', async t => {
    t.mock.timers.enable({apis:['setTimeout','setInterval']})
    const native=delayedReader(delay)
    mockIPC(native.invoke)
    await mount()
    await clickRun()
    await unmount()
    await mount()
    await clickRun()
    if (delay > 2400) {
      await advance(t,2400)
      assert.deepEqual(native.tickets,[1])
      assert.match(host.querySelector('[role=status]').textContent,/Try starting it again/)
      await advance(t,delay-2400)
      await clickRun()
    }
    await advance(t,delay)
    assert.equal(native.reads(),delay>2400?2:1)
    assert.deepEqual(native.tickets,[1,2])
    assert.match(host.querySelector('[role=status]').textContent,/Verified revisions/)
  })
}

test('O01 keep the old intent through failed reads and a second remount',async()=>{
  const delayed=Promise.withResolvers()
  const edits=[]
  let offline=false
  mockIPC((cmd,args)=>{
    if(cmd==='edit_note'){
      edits.push([args.index,args.ticket])
      if(edits.length===1)return delayed.promise
      return state({lastEdit:2,revisions:[0,1]})
    }
    if(offline)throw Error('offline')
    return state({lastEdit:args.retireEdit??0})
  })
  await mount()
  await click(host.querySelector('article button'))
  await unmount()
  offline=true
  await mount()
  assert.equal(host.querySelector('article'),null)
  assert.equal(host.querySelector('footer button').disabled,true)
  await unmount()
  offline=false
  await mount()
  assert.match(host.querySelector('[role=alert]').textContent,/not applied/)
  await click(host.querySelectorAll('article button')[1])
  await act(async()=>delayed.reject('retired'))
  assert.deepEqual(edits,[[0,1],[1,2]])
  assert.equal(host.querySelectorAll('strong')[1].textContent,'Revision 1')
})

for (const mode of ['cancel','unmount']) {
  test('O02 ignore late read after '+mode+' on a slow retry',async t=>{
    t.mock.timers.enable({apis:['setTimeout','setInterval']})
    const native=delayedReader(2700)
    mockIPC(native.invoke)
    await mount()
    await clickRun()
    await unmount()
    await mount()
    await clickRun()
    await advance(t,2400)
    await clickRun()
    if(mode==='cancel')await click(host.querySelectorAll('footer button')[1])
    else await unmount()
    await advance(t,3000)
    assert.deepEqual(native.tickets,[1])
    if(mode==='unmount')await mount()
    await clickRun()
    await advance(t,2700)
    assert.deepEqual(native.tickets,[1,2])
  })
}

test('O02 retain the ticket while busy and reset the timeout for a different job',async t=>{
  t.mock.timers.enable({apis:['setTimeout','setInterval']})
  let serial=0,busy=true
  const jobs=[]
  mockIPC((cmd,args)=>{
    if(cmd==='run_job'){
      serial=args.ticket
      jobs.push(Promise.withResolvers())
      return jobs.at(-1).promise
    }
    if(cmd==='cancel_job'){jobs.at(-1).reject('cancelled');return null}
    if(args.retireRun!=null){
      const response=state({lastRun:serial,activeJob:busy?serial:null})
      return new Promise(resolve=>setTimeout(()=>resolve(response),2700))
    }
    return state({lastRun:serial})
  })
  await mount()
  await clickRun()
  await unmount()
  await mount()
  await clickRun()
  await advance(t,2400)
  await clickRun()
  await advance(t,2700)
  assert.equal(jobs.length,1)
  assert.match(host.querySelector('[role=status]').textContent,/already running/)
  busy=false
  await clickRun()
  await advance(t,2700)
  assert.equal(jobs.length,2)
  await unmount()
  await mount()
  await clickRun()
  await advance(t,2400)
  assert.match(host.querySelector('[role=status]').textContent,/Try starting it again/)
  await advance(t,300)
  assert.equal(jobs.length,2)
})

test('O01 a keyed replacement adopts the old edit in the same commit',async()=>{
  const native=editor('after-mount')
  mockIPC(native.invoke)
  await mount()
  await click(host.querySelector('article button'))
  await act(async()=>root.render(createElement(StrictMode,null,createElement(App,{key:'next'}))))
  await act(async()=>native.gate.resolve())
  const warning=host.querySelector('[role=alert]')?.textContent
  await click(host.querySelector('article button'))
  assert.deepEqual(native.tickets,[1,2])
  assert.match(warning,/not applied/)
  assert.equal(native.actual(),1)
})

test('O02 manual deadline doubles to a maximum of 38400 ms', async t=>{
  t.mock.timers.enable({apis:['setTimeout','setInterval']})
  const native=delayedReader(1000000)
  mockIPC(native.invoke)
  await mount()
  await clickRun()
  await unmount()
  await mount()
  for(const ms of [2400,4800,9600,19200,38400,38400]) {
    await clickRun()
    await advance(t,ms-1)
    assert.match(host.querySelector('[role=status]').textContent,/Checking the previous/)
    await advance(t,1)
    assert.match(host.querySelector('[role=status]').textContent,/Try starting it again/)
  }
  assert.equal(native.reads(),6)
  assert.deepEqual(native.tickets,[1])
})
