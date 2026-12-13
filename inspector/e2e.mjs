import { createServer } from 'vite'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('.', import.meta.url))
const native = fileURLToPath(new URL('./src-tauri/', import.meta.url))
const mode = process.argv[2]
if (!['dev', 'embedded'].includes(mode)) throw Error('Expected dev or embedded')
const args = ['run', '--locked', '--example', 'native_smoke']
if (mode === 'embedded') args.push('--features', 'tauri/custom-protocol')
const server = mode === 'dev' ? await createServer({
  root, configFile: false, server: { host: 'localhost', port: 5203, strictPort: true }
}) : null
try {
  await server?.listen()
  const child = spawn('cargo', args, {
    cwd: native, stdio: 'inherit', shell: false, windowsHide: true,
    env: { ...process.env, INSPECTOR_MODE: mode }
  })
  const [code] = await once(child, 'close')
  if (code !== 0) throw Error('Native E2E failed: ' + mode)
} finally {
  await server?.close()
}
