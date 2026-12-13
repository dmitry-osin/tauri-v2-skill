import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { isTauri } from '@tauri-apps/api/core';
import { App } from './App.tsx';

const root = document.getElementById('root')!;
if (isTauri()) createRoot(root).render(<StrictMode><App /></StrictMode>);
else root.textContent = 'Start the app with npm run tauri dev to run the check';
