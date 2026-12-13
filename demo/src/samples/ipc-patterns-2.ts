import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';

export async function watchDocument(refresh: () => void): Promise<() => void> {
  return getCurrentWebviewWindow().listen('document-changed', () => refresh());
}
