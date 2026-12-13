import { test, afterEach } from 'node:test'
import assert from 'node:assert/strict'
import { mockIPC, clearMocks } from '@tauri-apps/api/mocks'
import { classify, measure } from './src/guest.ts'

globalThis.window = {crypto: globalThis.crypto}
afterEach(() => clearMocks())

test('uses the plugin namespace and exact DTO', async () => {
  mockIPC((name, args) => {
    assert.equal(name, 'plugin:metrics|measure')
    assert.deepEqual(args, { unit: 'bytes', text: 'é' })
    return 2
  })
  assert.equal(await measure('é', 'bytes'), 2)
})
test('invalid success values fail the contract', async () => {
  for (const value of [-1, 0.1, 65537, '2', null]) {
    mockIPC(() => value)
    await assert.rejects(measure('é', 'bytes'), /invalid_response/)
  }
})
test('transport errors never count as a denial', () => {
  for (const v of ['disconnected', 'command not allowed', Error('too_large'), 'other.measure not allowed on window x']) {
    assert.equal(classify(v), 'IPC error')
  }
})
test('maps both release and debug forms of a real denial', () => {
  assert.equal(classify('Command plugin:metrics|measure not allowed by ACL'), 'ACL denied')
  assert.equal(classify('metrics.measure not allowed on window "preview"'), 'ACL denied')
  assert.equal(classify('unit_denied'), 'Scope denied')
  assert.equal(classify('too_large'), 'Size limit exceeded')
})
