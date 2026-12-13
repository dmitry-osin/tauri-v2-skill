import { invoke } from '@tauri-apps/api/core';

export async function showGreeting(element: HTMLElement): Promise<void> {
  try {
    const greeting = await invoke<string>('greet', { name: 'Ada', locale: 'en' });
    const version = await invoke<string>('version');
    element.textContent = greeting + ' · ' + version;
  } catch {
    element.textContent = 'Greeting unavailable';
  }
}
