import { BaseDirectory, readTextFile } from '@tauri-apps/plugin-fs';

export function readPreferences(): Promise<string> {
  return readTextFile('preferences.json', { baseDir: BaseDirectory.AppConfig });
}
