import { Channel, invoke } from '@tauri-apps/api/core';

type Progress = { event: 'advanced', data: { percent: number } } | { event: 'complete' };

export async function track(render: (value: number) => void): Promise<void> {
  const events = new Channel<Progress>();
  let done = false;
  events.onmessage = item => {
    if (done) return;
    if (item.event === 'complete') {
      done = true;
    } else {
      render(Math.max(0, Math.min(99, item.data.percent)));
    }
  };
  try {
    await invoke<void>('demo_progress', { onEvent: events });
  } finally {
    done = true;
  }
  render(100);
}
