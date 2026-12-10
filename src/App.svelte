<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import logo from '../assets/logo.svg';
  import Sidebar from './lib/Sidebar.svelte';
  import { installing, loadPlugins, manager } from './lib/plugins.svelte';
  import { catalog, listenCatalog } from './lib/catalog.svelte';
  import PluginManager from './lib/PluginManager.svelte';
  import InstallDialog from './lib/InstallDialog.svelte';
  import Preview from './lib/Preview.svelte';
  import Timeline from './lib/Timeline.svelte';
  import Inspector from './lib/Inspector.svelte';
  import ExportDialog from './lib/ExportDialog.svelte';
  import ProjectFormat from './lib/ProjectFormat.svelte';
  import { exporting, listenExport } from './lib/export.svelte';
  import { appReady, ffmpegInfo, seconds, timelineDuration } from './lib/api';
  import * as store from './lib/store.svelte';
  import { editor } from './lib/store.svelte';
  import { t } from './lib/i18n/index.svelte';
  import { isPack, requestInstall } from './lib/plugins.svelte';
  import { listen } from '@tauri-apps/api/event';
  import { loadSettings, saveSettings, settings } from './lib/settings.svelte';
  import { checkForUpdate, updater } from './lib/updater.svelte';
  import SettingsDialog from './lib/SettingsDialog.svelte';
  import UpdateDialog from './lib/UpdateDialog.svelte';
  import ContextMenu from './lib/ContextMenu.svelte';
  import DragGhost from './lib/DragGhost.svelte';
  import AutoDialogs from './lib/AutoDialogs.svelte';
  import SubtitleDialog from './lib/SubtitleDialog.svelte';
  import SubtitleEditor from './lib/SubtitleEditor.svelte';
  import { listenSubtitles, subs } from './lib/subtitles.svelte';
  listenSubtitles();
  import { contextMenu } from './lib/menu.svelte';
  import { dnd } from './lib/dnd.svelte';
  import { pendingFiles } from './lib/api';

  let preview: Preview;
  let timeline: Timeline;
  let gplWarning = $state(false);

  const view = $derived(editor.view);
  const duration = $derived(view ? seconds(timelineDuration(view.project)) : 0);
  const fileName = $derived(view?.file?.split(/[\\/]/).pop() ?? t('file.untitled'));

  // Sicherheitsnetz: FFmpeg darf nie unter GPL gebaut sein (siehe PLAN.md).
  ffmpegInfo().then((i) => (gplWarning = /GPL/i.test(i.license) && !/LGPL/i.test(i.license)));

  /** Dateien aus dem Explorer: Pakete installieren, Projekte öffnen. */
  function openFiles(paths: string[]) {
    const pack = paths.find(isPack);
    if (pack) requestInstall(pack);
    const project = paths.find((p) => /\.meld$/i.test(p));
    if (project) store.openProjectPath(project);
  }

  $effect(() => {
    store.refresh().then(async () => {
      appReady(); // Start erfolgreich → kein abgesicherter Modus beim nächsten Mal
      await store.checkRecovery();
      openFiles(await pendingFiles()); // Doppelklick auf .meld/.meldpack beim Start
    });
    listen<string[]>('open-files', (e) => openFiles(e.payload));
    loadSettings().then(() => {
      // Einmaliger Hinweis auf den Profi-Modus
      if (!settings.proHintShown && !settings.proMode) {
        setTimeout(() => store.toast(t('settings.proIntro')), 1500);
        saveSettings({ proHintShown: true });
      }
      // Kurz nach dem Start leise nach Updates suchen (nicht im Entwicklungsmodus)
      if (settings.checkUpdates && !import.meta.env.DEV) setTimeout(() => checkForUpdate(true), 4000);
    });
    loadPlugins();
    listenCatalog();
    listenExport();
    const win = getCurrentWindow();
    const unlisten = win.onCloseRequested(async (e) => {
      if (!editor.view?.history.dirty) return;
      e.preventDefault();
      if (await store.confirmDiscard()) await win.destroy();
    });
    if (import.meta.env.DEV) (window as any).__meldoriTest = { store, timeline: () => timeline };
    return () => void unlisten.then((f) => f());
  });

  $effect(() => {
    document.title = `${view?.history.dirty ? '• ' : ''}${fileName} – Meldori`;
  });

  function onkey(e: KeyboardEvent) {
    if (e.target instanceof Element && e.target.closest('input, textarea, select')) return;
    // Offener Dialog: Tastenkürzel des Editors aus (Leertaste soll den fokussierten Knopf drücken)
    if (document.querySelector('[aria-modal="true"]')) return;
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    const actions: Record<string, () => unknown> = ctrl
      ? {
          z: () => (e.shiftKey ? store.redo() : store.undo()),
          y: store.redo,
          s: () => store.saveProject(e.shiftKey),
          o: store.openProject,
          n: store.newProject,
          b: () => timeline.split(),
          c: () => timeline.copy(),
          x: () => timeline.cut(),
          v: () => timeline.paste(),
          d: () => timeline.duplicate(),
          a: () => timeline.selectAll(),
        }
      : {
          ' ': () => preview.toggle(),
          s: () => timeline.split(),
          delete: () => timeline.remove(e.shiftKey),
          backspace: () => timeline.remove(e.shiftKey),
          arrowleft: () => timeline.step(-1),
          arrowright: () => timeline.step(1),
          home: () => timeline.jump('start'),
          end: () => timeline.jump('end'),
          '+': () => timeline.zoom(1.25),
          '-': () => timeline.zoom(0.8),
        };
    const action = actions[k];
    if (action) {
      e.preventDefault();
      action();
    }
  }
</script>

<svelte:window
  onkeydown={onkey}
  oncontextmenu={(e) => {
    // Kein Browser-Menü („Neu laden“, „Untersuchen“); in Textfeldern bleibt Kopieren/Einfügen.
    if (!(e.target instanceof Element && e.target.closest('input, textarea'))) e.preventDefault();
  }}
/>

<div class="app">
  <header>
    <img src={logo} alt="" />
    <h1>Meldori</h1>
    <span class="file">{view?.history.dirty ? '• ' : ''}{fileName}</span>
    <nav>
      <button onclick={store.newProject} title="Strg+N">{t('file.new')}</button>
      <button onclick={store.openProject} title="Strg+O">{t('file.open')}</button>
      <button onclick={() => store.saveProject()} title="Strg+S">{t('file.save')}</button>
      <span class="sep"></span>
      <button onclick={store.undo} disabled={!view?.history.undo} title={`${t('edit.undo')}: ${view?.history.undo ?? '–'} (Strg+Z)`} aria-label={t('edit.undo')}>↶</button>
      <button onclick={store.redo} disabled={!view?.history.redo} title={`${t('edit.redo')}: ${view?.history.redo ?? '–'} (Strg+Y)`} aria-label={t('edit.redo')}>↷</button>
      <button onclick={() => timeline.split()} title={`${t('edit.split')} (S)`} aria-label={t('edit.split')}>✂</button>
    </nav>
    {#if gplWarning}<span class="warn">{t('status.gpl')}</span>{/if}
    <span class="spacer"></span>
    <ProjectFormat />
    <button onclick={() => (manager.open = true)} title={catalog.updates.length ? t('catalog.updatesAvailable') : ''}>
      {t('plugins.button')}{#if catalog.updates.length}<span class="dot" aria-label={t('catalog.updatesAvailable')}></span>{/if}
    </button>
    <button class="export" onclick={() => (exporting.dialogOpen = true)}>
      {exporting.running && exporting.progress ? `${t('export.title')} ${Math.floor((exporting.progress.done / Math.max(1, exporting.progress.total)) * 100)} %` : t('export.button')}
    </button>
    {#if updater.available && !updater.dialogOpen}
      <button class="update" onclick={() => (updater.dialogOpen = true)}>{t('update.badge').replace('{v}', updater.available.version)}</button>
    {/if}
    <button onclick={() => (settings.open = true)} title={t('settings.title')} aria-label={t('settings.title')}>⚙</button>
  </header>
  <main>
    <Sidebar
      onappend={(id) => timeline.append(id)}
      oninsert={(id) => timeline.insertAtPlayhead(id)}
      onapplyplugin={(p) => timeline.applyPlugin(p)}
    />
    <Preview bind:this={preview} {duration} />
    <Inspector />
  </main>
  <Timeline bind:this={timeline} />
  {#if exporting.dialogOpen}<ExportDialog />{/if}
  {#if manager.open}<PluginManager />{/if}
  {#if installing.path}<InstallDialog />{/if}
  {#if settings.open}<SettingsDialog />{/if}
  {#if updater.dialogOpen}<UpdateDialog />{/if}
  {#if contextMenu.open}<ContextMenu />{/if}
  {#if dnd.active}<DragGhost />{/if}
  <AutoDialogs />
  {#if subs.dialog}<SubtitleDialog />{/if}
  <SubtitleEditor />
  {#if editor.toast}<div class="toast" role="status">{editor.toast}</div>{/if}
</div>

<style>
  .app { display: grid; grid-template-rows: auto minmax(0, 1fr) auto; height: 100%; position: relative; }
  header { display: flex; align-items: center; gap: 10px; padding: 8px 16px; border-bottom: 1px solid var(--border); background: var(--panel); }
  header img { width: 26px; height: 26px; }
  h1 { margin: 0; font-size: 16px; font-weight: 600; }
  .file { color: var(--muted); font-size: 13px; margin-right: 8px; }
  nav { display: flex; gap: 6px; align-items: center; }
  .sep { width: 1px; height: 20px; background: var(--border); margin: 0 4px; }
  .spacer { flex: 1; }
  .warn { color: var(--bad); font-size: 13px; }
  main { display: grid; grid-template-columns: 280px 1fr 280px; min-height: 0; }
  .export { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; }
  .toast { position: absolute; left: 50%; bottom: 24px; transform: translateX(-50%); background: #2d2650; border: 1px solid var(--accent); padding: 8px 16px; border-radius: 10px; font-size: 13px; z-index: 10; }
  .dot { display: inline-block; width: 7px; height: 7px; margin-left: 6px; border-radius: 50%; background: #ff8ea8; vertical-align: middle; }
  .update { background: var(--accent); color: var(--bg); border-color: var(--accent); font-weight: 600; }
</style>
