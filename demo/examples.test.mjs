import { test, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { mockIPC, mockWindows, clearMocks } from '@tauri-apps/api/mocks';
import { emit } from '@tauri-apps/api/event';
import { BaseDirectory } from '@tauri-apps/plugin-fs';
import { showGreeting } from './src/greeting.ts';
import { calculateExample } from './src/samples/ipc-patterns-0.ts';
import { track } from './src/samples/ipc-patterns-1.ts';
import { watchDocument } from './src/samples/ipc-patterns-2.ts';
import { readPreferences } from './src/samples/plugin-reference-0.ts';

globalThis.window = { crypto: globalThis.crypto };
afterEach(() => clearMocks());

test('greeting uses the expected commands and arguments', async () => {
  const calls = [];
  mockIPC((cmd, args) => {
    calls.push(cmd);
    if (cmd === 'version') return '0.1.0';
    assert.deepEqual(args, { name: 'Ada', locale: 'en' });
    return 'Hello, Ada!';
  });
  const element = {};
  await showGreeting(element);
  assert.deepEqual(calls, ['greet', 'version']);
  assert.equal(element.textContent, 'Hello, Ada! · 0.1.0');
});

test('greeting hides raw errors', async () => {
  mockIPC(() => Promise.reject('test failure'));
  const element = {};
  await showGreeting(element);
  assert.equal(element.textContent, 'Greeting unavailable');
});

test('calculate uses the nested camelCase payload', async () => {
  mockIPC((cmd, args) => {
    assert.equal(cmd, 'calculate');
    assert.deepEqual(args.input, { leftValue: 10, rightValue: 5, operation: 'div' });
    return 2;
  });
  assert.equal(await calculateExample(), 2);
});

test('calculate maps the known error code', async () => {
  mockIPC(() => Promise.reject('division_by_zero'));
  await assert.rejects(calculateExample(), /nonzero divisor/);
});

test('the command finishes progress exactly once', async () => {
  const seen = [];
  mockIPC((cmd, { onEvent }) => {
    assert.equal(cmd, 'demo_progress');
    for (const percent of [25, 50, 75, 100]) {
      onEvent.onmessage({ event: 'advanced', data: { percent } });
    }
    onEvent.onmessage({ event: 'complete' });
    onEvent.onmessage({ event: 'complete' });
    onEvent.onmessage({ event: 'advanced', data: { percent: 5 } });
  });
  await track(value => seen.push(value));
  assert.deepEqual(seen, [25, 50, 75, 99, 100]);
});

test('a failed channel never reports completion', async () => {
  mockIPC(() => Promise.reject(new Error('receiver_closed')));
  const seen = [];
  await assert.rejects(track(value => seen.push(value)), /receiver_closed/);
  assert.deepEqual(seen, []);
});

test('document listener can be removed', async () => {
  mockWindows('main');
  mockIPC(() => {}, { shouldMockEvents: true });
  let calls = 0;
  const off = await watchDocument(() => calls++);
  await emit('document-changed');
  await off();
  await emit('document-changed');
  assert.equal(calls, 1);
});

test('preferences stay in AppConfig', async () => {
  mockIPC((cmd, { path, options }) => {
    assert.equal(cmd, 'plugin:fs|read_text_file');
    assert.equal(path, 'preferences.json');
    assert.equal(options.baseDir, BaseDirectory.AppConfig);
    return [123, 125];
  });
  assert.equal(await readPreferences(), '{}');
});
import { classify } from './src/policy.ts';

test('permission failures are specific to the attempted command', () => {
  assert.equal(classify('Command greet not allowed by ACL', 'greet'), 'ACL denied');
  assert.equal(classify('version not allowed on window "preview"', 'version'), 'ACL denied');
  assert.equal(classify('locale_denied', 'greet'), 'Locale denied');
});

test('missing commands and transport failures never pass as ACL denials', () => {
  for (const error of ['not allowed', 'Command version not allowed by ACL', 'offline', null]) {
    assert.equal(classify(error, 'greet'), 'IPC error');
  }
});

test('completion before or after rejection cannot render success', async () => {
  for (const early of [false, true]) {
    const seen = [];
    let channel;
    mockIPC((_, { onEvent }) => {
      channel = onEvent;
      if (early) channel.onmessage({event:'complete'});
      throw Error('transport');
    });
    await assert.rejects(track(x => seen.push(x)), /transport/);
    channel.onmessage({event:'complete'});
    assert.deepEqual(seen, []);
  }
});

test('a late completion after resolution is ignored', async () => {
  let channel;
  mockIPC((_, { onEvent }) => { channel = onEvent; });
  const seen = [];
  await track(x => seen.push(x));
  channel.onmessage({event:'complete'});
  assert.deepEqual(seen, [100]);
});
