import { classify } from './policy';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';

const summary = document.querySelector<HTMLElement>('#summary')!;
const button = document.querySelector('button')!;
const list = document.querySelector('ul')!;
type Check = { cmd: 'greet' | 'version', locale: string, result: string };

const editor: Check[] = [
  { cmd: 'greet', locale: 'en', result: 'Hello, Ada!' },
  { cmd: 'version', locale: 'en', result: '0.1.0' },
  { cmd: 'greet', locale: 'fr', result: 'locale_denied' }
];

async function probe({ cmd, locale }: Check): Promise<string> {
  const args = cmd === 'greet' ? { name: 'Ada', locale } : {};
  try {
    const value = await invoke<string>(cmd, args);
    return 'Received ' + value;
  } catch (error) {
    return classify(error, cmd);
  }
}

function expected(check: Check, preview: boolean): string {
  if (preview) return 'ACL denied';
  return check.result === 'locale_denied' ? 'Locale denied' : 'Received ' + check.result;
}

async function run(preview: boolean): Promise<void> {
  button.disabled = true;
  list.replaceChildren();
  summary.textContent = 'Checking permissions…';
  let passed = true;
  for (const check of editor) {
    const actual = await probe(check);
    const item = document.createElement('li');
    const code = document.createElement('code');
    code.textContent = check.cmd === 'version' ? 'version()' : 'greet(' + check.locale + ')';
    item.append(code, actual);
    const ok = actual === expected(check, preview);
    item.classList.toggle('failed', !ok);
    passed = passed && ok;
    list.append(item);
  }
  summary.textContent = passed ? 'All three checks passed' : 'Unexpected permissions or response';
  summary.classList.toggle('failed', !passed);
  button.disabled = false;
}

function start(): void {
  if (!isTauri()) {
    summary.textContent = 'Start the app with npm run tauri dev';
    return;
  }
  const label = getCurrentWebviewWindow().label;
  if (label !== 'main' && label !== 'preview') {
    summary.textContent = 'Unknown window';
    return;
  }
  document.querySelector('#label')!.textContent = label;
  document.querySelector('h1')!.textContent = label === 'main' ? 'Editor' : 'Preview';
  button.onclick = () => run(label === 'preview');
  void run(label === 'preview');
}

start();
