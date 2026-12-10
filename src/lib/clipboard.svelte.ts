// Zwischenablage für Clips (innerhalb von Meldori).
import type { Clip } from './api';

export const clipboard = $state<{ items: { trackId: string; clip: Clip }[] }>({ items: [] });
