import { invoke } from '@tauri-apps/api/core';

export async function calculateExample(): Promise<number> {
  try {
    return await invoke<number>('calculate', {
      input: { leftValue: 10, rightValue: 5, operation: 'div' }
    });
  } catch (reason: unknown) {
    if (reason === 'division_by_zero') throw new Error('Choose a nonzero divisor');
    throw new Error('Calculation unavailable');
  }
}
