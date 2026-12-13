import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow'
import { isTauri } from '@tauri-apps/api/core'
import { measure, classify, type Unit } from './guest'

const button = document.querySelector('button')!
const rows = document.querySelector('ul')!
const summary = document.getElementById('summary')!
const checks: [Unit, string, string][] = [
  ['bytes', 'é', 'UTF-8 bytes · 2'],
  ['scalars', 'é', 'Scope denied'],
  ['bytes', 'x'.repeat(65537), 'Size limit exceeded']
]

async function probe(unit: Unit, text: string) {
  try {
    return 'UTF-8 bytes · ' + await measure(text, unit)
  } catch (error) {
    return classify(error)
  }
}

async function run(label: string) {
  button.disabled = true
  rows.replaceChildren()
  summary.textContent = 'Checking permissions…'
  for (const [unit, text, expected] of checks) {
    const actual = await probe(unit, text)
    const row = document.createElement('li')
    const name = document.createElement('code')
    name.textContent = text.length > 65536 ? '64 KiB + 1' : unit
    row.append(name, actual)
    row.classList.toggle('failed', actual !== (label === 'main' ? expected : 'ACL denied'))
    rows.append(row)
  }
  summary.textContent = rows.querySelector('.failed') ? 'Check failed' : 'All three checks passed'
  button.disabled = false
}

if (isTauri()) {
  const label = getCurrentWebviewWindow().label
  document.getElementById('label')!.textContent = label
  document.querySelector('h1')!.textContent = label === 'main' ? 'Metrics plugin' : 'Preview'
  button.onclick = () => run(label)
  void run(label)
} else {
  summary.textContent = 'Start the app with Tauri'
}
