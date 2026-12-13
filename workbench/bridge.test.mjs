import { test, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { mockIPC, clearMocks } from '@tauri-apps/api/mocks';
import { parseNotes, edit, snapshot, subscribeSafely, startJob as beginJob } from './src/bridge.ts';

globalThis.window = { crypto: globalThis.crypto };
afterEach(() => clearMocks());
const revisions = [1, 2];
const startJob = (render, failed) => beginJob(render, failed, {ticket:1, uncertain:()=>{}});
const settle = () => new Promise(resolve => setImmediate(resolve));

test('rejects malformed, truncated or unsafe counters', () => {
  for (const data of [null, {}, [1], [1, -1], [1, '2'], [1, 2 ** 32], [1, 1.5]]) {
    assert.throws(() => parseNotes({ revisions: data }));
  }
  assert.deepEqual(parseNotes({ revisions }), { revisions });
});

test('view and edit use the expected command contracts', async () => {
  const calls = [];
  const view={revisions,lastEdit:1,lastRun:0,activeJob:null};
  mockIPC((cmd, args) => { calls.push([cmd, args.index]); return view; });
  assert.deepEqual(await snapshot(), view);
  assert.deepEqual(await edit(1,1), view);
  assert.deepEqual(calls, [['session_view', undefined], ['edit_note', 1]]);
});

test('early cancellation uses the launch ticket and is sent only once', async () => {
  const result = Promise.withResolvers();
  let channel;
  const cancelled = [];
  mockIPC((cmd, args) => {
    if (cmd === 'cancel_job') { cancelled.push(args.id); return; }
    channel = args.onProgress;
    return result.promise;
  });
  const updates = [];
  const job = startJob(x => updates.push(x));
  job.cancel();
  channel.onmessage({ id: 1, percent: 5 });
  channel.onmessage({ id: 1, percent: 10 });
  job.cancel();
  result.reject('cancelled');
  await assert.rejects(job.result, e => e === 'cancelled');
  assert.deepEqual(cancelled, [1]);
  assert.deepEqual(updates, []);
});

test('late and foreign ticks never report success', async () => {
  let channel;
  mockIPC((cmd, args) => {
    channel = args.onProgress;
    return { revisions };
  });
  const updates = [];
  const job = startJob(x => updates.push(x));
  channel.onmessage({ id: 1, percent: 10 });
  channel.onmessage({ id: 7, percent: 15 });
  channel.onmessage({ id: 1, percent: 10 });
  channel.onmessage({ id: 1, percent: 2 });
  channel.onmessage({ id: 1, percent: 100 });
  await job.result;
  channel.onmessage({ id: 1, percent: 4 });
  assert.deepEqual(updates, [10, 99]);
});

test('stale work never yields a successful snapshot', async () => {
  mockIPC(() => Promise.reject('stale'));
  await assert.rejects(startJob(() => {}).result, e => e === 'stale');
});

test('cleanup before async registration still unsubscribes exactly once', async () => {
  const ready = Promise.withResolvers();
  let listener, calls = 0, removed = 0;
  const stop = subscribeSafely(fn => { listener = fn; return ready.promise; },
    () => calls++, () => assert.fail());
  stop();
  stop();
  listener();
  ready.resolve(() => { removed++; });
  await settle();
  assert.equal(removed, 1);
  assert.equal(calls, 0);
});

test('setup, cleanup and setup keep one active listener', async () => {
  const listeners = new Set();
  const subscribe = async fn => {
    listeners.add(fn);
    return () => { listeners.delete(fn); };
  };
  let count = 0;
  const mount = () => subscribeSafely(subscribe, () => count++, () => assert.fail());
  mount()();
  const stop = mount();
  await settle();
  for (const fn of listeners) fn();
  assert.equal(count, 1);
  stop();
  await settle();
  assert.equal(listeners.size, 0);
});

test('a failed cancel can be retried while the same job continues', async () => {
  const result = Promise.withResolvers();
  let channel, errors = 0;
  const calls = [], progress = [];
  mockIPC((name, args) => {
    if (name === 'run_job') { channel = args.onProgress; return result.promise; }
    calls.push(args.id);
    if (calls.length === 1) throw Error('transport');
  });
  const job = startJob(x => progress.push(x), () => errors++);
  channel.onmessage({id:1,percent:5});
  job.cancel();
  await settle();
  channel.onmessage({id:1,percent:60});
  job.cancel();
  result.resolve({revisions});
  await job.result;
  job.cancel();
  assert.equal(errors, 1);
  assert.deepEqual(progress, [5,60]);
  assert.deepEqual(calls, [1,1]);
});

test('an unanswered cancel allows a manual retry and ignores the earlier rejection', async t => {
  t.mock.timers.enable({apis:['setTimeout']});
  const result = Promise.withResolvers();
  const first = Promise.withResolvers();
  let channel, errors = 0;
  const ids = [];
  mockIPC((name,args)=>{
    if (name==='run_job') { channel=args.onProgress; return result.promise; }
    ids.push(args.id);
    if (ids.length===1) return first.promise;
  });
  const job = startJob(()=>{},()=>errors++);
  channel.onmessage({id:1,percent:5});
  job.cancel();
  t.mock.timers.tick(2400);
  await settle();
  assert.equal(errors,1);
  channel.onmessage({id:1,percent:25});
  assert.deepEqual(ids,[1]);
  job.cancel();
  first.reject('late');
  await settle();
  job.cancel();
  assert.deepEqual(ids,[1,1]);
  result.resolve({revisions});
  await job.result;
  t.mock.timers.tick(5000);
  assert.equal(errors,1);
});

test('verification never repeats a delivered cancellation without ticks',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  const result=Promise.withResolvers();
  const ids=[];
  mockIPC((cmd,args)=>{
    if(cmd==='run_job')return result.promise;
    if(cmd==='session_view')return {revisions,lastEdit:0,lastRun:3,activeJob:3};
    ids.push(args.id);
  });
  const job=beginJob(()=>{},undefined,{ticket:3,uncertain:()=>{}});
  job.cancel();
  t.mock.timers.tick(8000);
  await settle();
  await job.verify();
  assert.deepEqual(ids,[3]);
  result.reject('cancelled');
  await assert.rejects(job.result,e=>e==='cancelled');
});

test('partial session metadata cannot establish idle state',async()=>{
  for(const payload of [{},{lastRun:3},{lastEdit:1,lastRun:3,activeJob:4},{lastEdit:1,lastRun:-1,activeJob:null}]){
    mockIPC(()=>({revisions,...payload}));
    await assert.rejects(snapshot(),/invalid_response/);
    clearMocks();
  }
});

for(const first of [5,4,0]){
  test('E05 progress for ticket 5, first id '+first,async()=>{
    const done=Promise.withResolvers()
    let channel,confirmed=0
    const sent=[],progress=[]
    mockIPC((cmd,args)=>{
      if(cmd==='run_job'){
        assert.equal(args.ticket,5)
        channel=args.onProgress
        return done.promise
      }
      if(cmd==='cancel_job'){
        sent.push(args.id)
        if(args.id!==5)throw 'inactive'
        return
      }
      if(cmd==='session_view'){
        confirmed++
        return {revisions:[1,2],lastRun:5,lastEdit:0,activeJob:5}
      }
      throw Error(cmd)
    })
    const job=beginJob(value=>progress.push(value),()=>{},{ticket:5,uncertain:()=>{}})
    channel.onmessage({id:first,percent:10})
    channel.onmessage({id:5,percent:20})
    job.cancel()
    await settle()
    await job.verify()
    if(first!==5)job.cancel()
    await settle()
    done.reject('cancelled')
    await assert.rejects(job.result,e=>e==='cancelled')
    assert.equal(confirmed,1)
    assert.deepEqual(sent,[5])
    assert.deepEqual(progress,first===5?[10,20]:[20])
  })
}

test('inactive cancellation checks admission before one addressed retry',async()=>{
  const done=Promise.withResolvers();
  const calls=[];
  mockIPC((cmd,args)=>{
    if(cmd==='run_job')return done.promise;
    if(cmd==='session_view'){
      calls.push(args.retireRun);
      return {revisions,lastEdit:0,lastRun:3,activeJob:3};
    }
    calls.push(args.id);
    if(calls.length===1)throw 'inactive';
  });
  const job=beginJob(()=>{},undefined,{ticket:3,uncertain:()=>{}});
  job.cancel();
  await settle();
  assert.deepEqual(calls,[3,3,3]);
  done.reject('cancelled');
  await assert.rejects(job.result,e=>e==='cancelled');
});

test('a failed launch transport retires the missing ticket before restart',async()=>{
  let last=0;
  mockIPC((cmd,args)=>{
    if(cmd==='run_job')throw Error('offline');
    last=args.retireRun;
    return {revisions,lastEdit:0,lastRun:last,activeJob:null};
  });
  const adapter=await import('./src/bridge.ts?page=offline');
  const job=adapter.startJob(()=>{},undefined,{ticket:1,uncertain:()=>{}});
  await assert.rejects(job.result,e=>e==='unconfirmed');
  assert.equal(last,1);
});

for(const invalid of [101,255,-1,NaN,2.5]){
  test('F06 ignore invalid percent before establishing progress '+invalid,async()=>{
    const result=Promise.withResolvers()
    let channel
    mockIPC((cmd,args)=>{channel=args.onProgress;return result.promise})
    const values=[]
    const job=startJob(x=>values.push(x))
    for(const percent of [invalid,20,invalid,40,100])channel.onmessage({id:1,percent})
    result.resolve({revisions})
    await job.result
    assert.deepEqual(values,[20,40,99])
  })
}

test('L02 a lost inactive probe resumes progress and permits a manual retry',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  let channel, failures=0, cancels=0;
  const done=Promise.withResolvers();
  mockIPC((cmd,args)=>{
    if(cmd==='run_job'){channel=args.onProgress;return done.promise;}
    if(cmd==='session_view')return new Promise(()=>{});
    if(++cancels===1)throw 'inactive';
  });
  const updates=[];
  const job=startJob(x=>updates.push(x),()=>failures++);
  job.cancel();
  await settle();
  t.mock.timers.tick(2400);
  await settle();
  channel.onmessage({id:1,percent:65});
  assert.deepEqual(updates,[65]);
  assert.equal(failures,1);
  assert.equal(cancels,1);
  job.cancel();
  done.reject('cancelled');
  await assert.rejects(job.result,e=>e==='cancelled');
  assert.equal(cancels,2);
});

test('L03 serialized transport failures leave one inert callback until end',async t=>{
  t.mock.timers.enable({apis:['setInterval']});
  const terminal=Promise.withResolvers();
  // Start a fresh adapter instance for this mock page.
  const adapter=await import('./src/bridge.ts?page=serialized');
  const registry=window.__TAURI_INTERNALS__;
  let sender;
  const updates=[];
  mockIPC((cmd,args)=>{
    if(cmd==='session_view')return args.retireRun===undefined
      ? {revisions,lastEdit:0,lastRun:21,activeJob:21,progress:61}
      : {revisions,lastEdit:0,lastRun:args.retireRun,activeJob:null};
    const payload=JSON.parse(JSON.stringify(args));
    assert.deepEqual(Object.keys(payload).sort(),['onProgress','ticket']);
    sender??=args.onProgress.id;
    assert.equal(payload.onProgress,args.ticket===1?'__CHANNEL__:'+sender:'snapshot');
    if(args.ticket<=20)throw Error('delivery failed after serialization');
    registry.runCallback(sender,{index:0,message:{id:20,percent:81}});
    registry.runCallback(sender,{index:1,message:{id:21,percent:93}});
    return terminal.promise;
  });
  const callbacks=registry.callbacks;
  const run=ticket=>adapter.startJob(x=>updates.push(x),undefined,{ticket,uncertain:()=>{}});
  assert.throws(()=>run(0),/invalid_ticket/);
  assert.equal(callbacks.size,0);
  for(let ticket=1;ticket<=20;ticket++){
    await assert.rejects(run(ticket).result,e=>e==='unconfirmed');
    assert.equal(callbacks.size,1);
  }
  const current=run(21);
  t.mock.timers.tick(250);
  await new Promise(resolve=>setImmediate(resolve));
  terminal.resolve({revisions});
  await current.result;
  registry.runCallback(sender,{index:2,message:{id:21,percent:72}});
  assert.deepEqual(updates,[61]);
  registry.runCallback(sender,{index:3,end:true});
  assert.equal(callbacks.size,0);
});

test('L03 failure before payload access never opens a channel',async()=>{
  const adapter=await import('./src/bridge.ts?page=unsent');
  mockIPC((cmd,args)=>{
    if(cmd==='run_job')throw Error('not sent');
    return {revisions,lastEdit:0,lastRun:args.retireRun,activeJob:null};
  });
  for(let ticket=1;ticket<=5;ticket++){
    const job=adapter.startJob(()=>{},undefined,{ticket,uncertain:()=>{}});
    await assert.rejects(job.result,e=>e==='unconfirmed');
  }
  assert.equal(window.__TAURI_INTERNALS__.callbacks.size,0);
});

test('M01 a missing channel index cannot stall future jobs or multiply registrations', async t => {
  t.mock.timers.enable({apis:['setInterval']});
  const adapter=await import('./src/bridge.ts?page=failed-send');
  let active,done,sender,reads=0;
  mockIPC((name,args)=>{
    if(name==='session_view'){
      assert.equal(args.retireRun,undefined);
      return {revisions,lastEdit:0,lastRun:active,activeJob:active,progress:++reads%2?37:75};
    }
    assert.equal(name,'run_job');
    active=args.ticket;
    if(active===1){
      sender=args.onProgress.id;
      window.__TAURI_INTERNALS__.runCallback(sender,{index:0,message:{id:1,percent:10}});
      throw 'receiver_closed';
    }
    assert.equal(args.onProgress,'snapshot');
    done=Promise.withResolvers();
    return done.promise;
  });
  const api=window.__TAURI_INTERNALS__;
  const run=(ticket,out)=>adapter.startJob(n=>out.push(n),undefined,{ticket,uncertain:()=>{}});
  await assert.rejects(run(1,[]).result,e=>e==='receiver_closed');
  api.runCallback(sender,{index:2,end:true});
  for(let id=2;id<=21;id++){
    const values=[];
    const job=run(id,values);
    for(let i=0;i<2;i++){ t.mock.timers.tick(250); await settle(); }
    done.resolve({revisions});
    await job.result;
    assert.deepEqual(values,[37,75]);
    assert.ok(api.callbacks.size<=1);
  }
  t.mock.timers.tick(2000);
  assert.equal(reads,40);
  api.runCallback(sender,{index:1,message:{id:1,percent:50}});
  assert.equal(api.callbacks.size,0);
});

test('M01 fallback detects silence, rejects foreign progress and stops on disposal',async t=>{
  t.mock.timers.enable({apis:['setInterval']});
  const adapter=await import('./src/bridge.ts?page=silent');
  const done=Promise.withResolvers(),read=Promise.withResolvers();
  let calls=0;
  const values=[];
  mockIPC((cmd,args)=>{
    if(cmd==='run_job'){void args.onProgress;return done.promise;}
    if(cmd==='cancel_job')return null;
    const frame={revisions,lastEdit:0,lastRun:2,activeJob:2,progress:63};
    calls++;
    if(calls===1)return {...frame,activeJob:1};
    if(calls===2)return {...frame,progress:100};
    if(calls===3)return frame;
    return read.promise;
  });
  const job=adapter.startJob(n=>values.push(n),undefined,{ticket:2,uncertain:()=>{}});
  t.mock.timers.tick(1000);
  await settle();
  for(let i=0;i<3;i++){t.mock.timers.tick(250);await settle();}
  assert.deepEqual(values,[63]);
  t.mock.timers.tick(1000);
  assert.equal(calls,4);
  job.dispose();
  read.resolve({revisions,lastEdit:0,lastRun:2,activeJob:2,progress:95});
  await settle();
  t.mock.timers.tick(2000);
  assert.equal(calls,4);
  assert.deepEqual(values,[63]);
  done.reject('cancelled');
  await assert.rejects(job.result,e=>e==='cancelled');
});

for(const reply of [false,{ok:false}]){
  test('M02 incompatible cancel reply '+JSON.stringify(reply),async()=>{
    const done=Promise.withResolvers();
    let stream,attempts=0,failures=0;
    const values=[];
    mockIPC((cmd,args)=>{
      if(cmd==='run_job'){stream=args.onProgress;return done.promise;}
      attempts++;
      return attempts===1?reply:null;
    });
    const job=startJob(n=>values.push(n),()=>failures++);
    job.cancel();
    await settle();
    stream.onmessage({id:1,percent:65});
    job.cancel();
    await settle();
    done.reject('cancelled');
    await assert.rejects(job.result,e=>e==='cancelled');
    assert.deepEqual({values,failures,attempts},{values:[65],failures:1,attempts:2});
  });
}

{

const page=key=>import('./src/bridge.ts?audit17='+key)
const turn=()=>new Promise(resolve=>setImmediate(resolve))
const never=()=>new Promise(()=>{})
const notes={revisions:[1,2]}
const state=(lastRun,activeJob=null)=>({...notes,lastEdit:0,lastRun,activeJob})
const run=(adapter,ticket,show=()=>{})=>adapter.startJob(show,undefined,{ticket,uncertain:()=>{}})
const outcome=job=>job.result.then(()=> 'complete',error=>error)
async function advance(t,ms){
  for(let n=0;n<ms;n+=250){
    t.mock.timers.tick(250)
    await turn()
  }
}

for(const mode of ['delivered','generic-error','missing','late']){
  test('N01 follow-up after '+mode,async t=>{
    t.mock.timers.enable({apis:['setInterval','setTimeout']})
    const adapter=await page(mode)
    const late=Promise.withResolvers()
    const keys=[]
    let dead
    mockIPC((cmd,args)=>{
      if(cmd==='session_view')return state(1)
      assert.equal(cmd,'run_job')
      const key=JSON.parse(JSON.stringify(args)).onProgress
      keys.push(key)
      if(args.ticket===1){
        dead=key
        if(mode==='delivered')throw 'receiver_closed'
        if(mode==='generic-error')throw Error('response unavailable')
        if(mode==='late')return late.promise
        return never()
      }
      // The matching disconnected native sender refuses the dead key.
      if(key===dead)throw 'receiver_closed'
      return notes
    })
    const first=outcome(run(adapter,1))
    await turn()
    await advance(t,8250)
    assert.equal(await first,mode==='delivered'?'receiver_closed':'unconfirmed')
    const second=await outcome(run(adapter,2))
    if(mode==='late'){late.reject('receiver_closed');await turn()}
    const third=await outcome(run(adapter,3))
    assert.deepEqual(keys.slice(1),['snapshot','snapshot'])
    assert.equal(keys.length,3)
    assert.equal(third,'complete')
    assert.equal(second,'complete')
  })
}

for(const mode of ['completed','lost-result','probe-error','probe-timeout','dispose']){
  test('N02 bounded polling '+mode,async t=>{
    t.mock.timers.enable({apis:['setTimeout','setInterval']})
    const adapter=await page('poll-'+mode)
    let idle=false,polls=0,probes=0
    const terminal=Promise.withResolvers()
    mockIPC((cmd,args)=>{
      if(cmd==='run_job')return terminal.promise
      if(cmd==='cancel_job')return null
      assert.equal(cmd,'session_view')
      if(args.retireRun!=null){
        probes++
        if(probes===1 && mode==='probe-error')throw Error('temporary outage')
        if(probes===1 && mode==='probe-timeout')return never()
      }else polls++
      return idle?state(1):{...state(1,1),progress:45}
    })
    const job=run(adapter,1)
    let settled=false
    const result=outcome(job).then(x=>{settled=true;return x})
    await advance(t,4000)
    idle=true
    if(mode==='completed')terminal.resolve(notes)
    if(mode==='dispose')job.dispose()
    await turn()
    await advance(t,8000)
    const before=polls
    await advance(t,10000)
    const extra=polls-before
    assert.equal(settled,true)
    // Release any remaining job by a manual check, without crediting it to the timer.
    if(!settled)await job.verify()
    assert.equal(await result,mode==='completed'?'complete':'unconfirmed')
    assert.equal(extra,0,'continued progress reads while repeatedly confirmed idle')
  })
}

for (const mode of ['uncovered','foreign','slow-success']) {
  test('N02 no premature settlement for '+mode, async t => {
    t.mock.timers.enable({apis:['setInterval','setTimeout']})
    const adapter=await page(mode)
    const result=Promise.withResolvers()
    let reads=0,done=false
    mockIPC((cmd,args)=>{
      if(cmd==='run_job')return result.promise
      if(args.retireRun!=null)throw Error('offline')
      reads++
      if(mode==='foreign')return state(2,2)
      return state(mode==='uncovered'?0:1)
    })
    const pending=outcome(run(adapter,1)).finally(()=>{done=true})
    await advance(t,mode==='slow-success'?7500:12000)
    assert.equal(done,false)
    if(mode==='slow-success')assert.equal(reads,1)
    result.resolve(notes)
    assert.equal(await pending,'complete')
  })
}
}
