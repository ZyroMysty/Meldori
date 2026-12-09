// Zustand des laufenden Exports (auch sichtbar, wenn der Dialog zu ist).
import { listen } from '@tauri-apps/api/event';
import type { ExportProgress, ExportReport } from './api';

export const exporting = $state<{
  running: boolean;
  progress: ExportProgress | null;
  report: ExportReport | null;
  error: string | null;
  dialogOpen: boolean;
}>({ running: false, progress: null, report: null, error: null, dialogOpen: false });

let started = false;
export function listenExport() {
  if (started) return;
  started = true;
  listen<ExportProgress>('export-progress', (e) => (exporting.progress = e.payload));
  listen<ExportReport>('export-done', (e) => {
    exporting.running = false;
    exporting.report = e.payload;
  });
  listen<{ message: string; cancelled: boolean }>('export-error', (e) => {
    exporting.running = false;
    exporting.error = e.payload.cancelled ? null : e.payload.message;
  });
}
