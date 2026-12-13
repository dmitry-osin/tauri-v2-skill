import { invoke } from '@tauri-apps/api/core'

export type Unit = 'bytes' | 'scalars'

export async function measure(text: string, unit: Unit): Promise<number> {
  const result = await invoke<unknown>('plugin:metrics|measure', { text, unit })
  if (typeof result !== 'number' || !Number.isSafeInteger(result) || result < 0 || result > 65536) {
    throw Error('invalid_response')
  }
  return result
}

export function classify(error: unknown): string {
  if (error === 'unit_denied') return 'Scope denied'
  if (error === 'too_large') return 'Size limit exceeded'
  if (error === 'Command plugin:metrics|measure not allowed by ACL') return 'ACL denied'
  if (typeof error === 'string' && error.startsWith('metrics.measure not allowed on window ')) {
    return 'ACL denied'
  }
  return 'IPC error'
}
