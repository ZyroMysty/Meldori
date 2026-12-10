// Rechtsklick-Menüs. Ein Menü besteht aus Einträgen, Trennlinien und (eine Ebene tiefen) Untermenüs.

export type MenuItem =
  | { label: string; action: () => unknown; shortcut?: string; disabled?: boolean; danger?: boolean; checked?: boolean; icon?: string }
  | { label: string; submenu: MenuItem[]; disabled?: boolean; icon?: string }
  | { separator: true };

export const contextMenu = $state<{ open: boolean; x: number; y: number; items: MenuItem[] }>({ open: false, x: 0, y: 0, items: [] });

/** Menü an der Mausposition öffnen. Leere Gruppen und doppelte Trennlinien werden entfernt. */
export function openMenu(e: MouseEvent, items: (MenuItem | false | null | undefined)[]) {
  e.preventDefault();
  e.stopPropagation();
  const clean: MenuItem[] = [];
  for (const it of items) {
    if (!it) continue;
    if ('separator' in it && (!clean.length || 'separator' in clean[clean.length - 1])) continue;
    clean.push(it);
  }
  while (clean.length && 'separator' in clean[clean.length - 1]) clean.pop();
  if (!clean.length) return;
  Object.assign(contextMenu, { open: true, x: e.clientX, y: e.clientY, items: clean });
}

export function closeMenu() {
  contextMenu.open = false;
}

export const sep: MenuItem = { separator: true };
