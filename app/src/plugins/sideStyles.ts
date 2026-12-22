/* oxlint-disable lingui/no-unlocalized-strings -- stylesheet text, not copy. */
/** The Plugins side's styles, over the theme's tokens. The frame's own classes
 *  (`hwlib__…`) come from `LibraryDialog`. */
export const SIDE_CSS = `
.hwplg-center {
  flex: 1 1 auto;
  min-width: 0;
  overflow-y: auto;
  container-type: inline-size;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 14px;
  font-size: 12.5px;
}
.hwplg-head, .hwplg-tools, .hwplg-actions { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
.hwplg-head h2 { flex: 1 1 auto; margin: 0; font-size: 14px; font-weight: 600; color: var(--text-primary); }
.hwplg-seg { display: flex; gap: 2px; }
.hwplg-seg button {
  padding: 3px 10px;
  border: 1px solid var(--border-panel);
  border-radius: var(--radius-control);
  background: var(--surface-input);
  color: var(--text-muted);
  font: inherit;
  cursor: pointer;
}
.hwplg-seg button[aria-pressed='true'] { background: var(--accent-base); color: #fff; }
/* At the end of its line, wrapped or not, so the menu (which opens toward the
   start) stays inside the column. */
.hwplg-menu-wrap { position: relative; margin-inline-start: auto; }
.hwplg-menu {
  position: absolute;
  inset-inline-end: 0;
  top: calc(100% + 4px);
  z-index: 2;
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 170px;
  padding: 6px;
  background: var(--surface-window);
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-control);
  box-shadow: var(--shadow-window);
}
.hwplg-list { display: flex; flex-direction: column; gap: 4px; }
.hwplg-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(200px, 100%), 1fr)); gap: 8px; }
.hwplg-item {
  min-width: 0;
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-control);
  padding: 8px 10px;
  cursor: pointer;
}
.hwplg-item[aria-selected='true'] { border-color: var(--accent-base); background: var(--accent-tint-15); }
.hwplg-cell { display: flex; align-items: center; gap: 10px; }
.hwplg-grid .hwplg-cell { flex-direction: column; align-items: stretch; gap: 6px; }
.hwplg-title { display: flex; align-items: baseline; gap: 8px; min-width: 0; }
.hwplg-name { color: var(--text-primary); font-weight: 600; }
.hwplg-faint { color: var(--text-faint); font-size: 11.5px; }
/* Why a tile's plugin cannot be had or read: it wraps, inside an unbroken word
   too, so none of it is cut off. */
.hwplg-reason { overflow-wrap: anywhere; }
/* A row or tile cuts its text and never wraps it. */
.hwplg-item .hwplg-name, .hwplg-line { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.hwplg-version, .hwplg-badge, .hwplg-control { flex: none; white-space: nowrap; }
.hwplg-line { color: var(--text-faint); font-size: 11.5px; }
.hwplg-line > * + *::before { content: ' · '; }
.hwplg-line > .hwplg-why { flex: none; }
.hwplg-line > .hwplg-why::before { content: none; }
.hwplg-clamp { display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 2; }
.hwplg-foot { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.hwplg-foot > .hwplg-badge { margin-inline-start: auto; }
/* The switch's word stays whole beside a long status. */
.hwplg-control > label, .hwplg-status > label { flex: none; white-space: nowrap; }
/* A list row: two lines, the switch on the first. */
.hwplg-list .hwplg-cell { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; gap: 2px 10px; }
.hwplg-list .hwplg-cell > :first-child { grid-area: 1 / 1 / span 2; }
.hwplg-list .hwplg-title { grid-area: 1 / 2; }
.hwplg-list .hwplg-line { grid-area: 2 / 2 / auto / -1; }
.hwplg-list .hwplg-control { grid-area: 1 / 3; }
/* A button is taller than a line of text, so it stands beside both. */
.hwplg-list .hwplg-action { grid-row: 1 / span 2; }
.hwplg-list .hwplg-line:has(~ .hwplg-action) { grid-column: 2; }
/* The window warning wraps under the row's two lines; none of it is cut. */
.hwplg-list .hwplg-warn { grid-column: 2 / -1; }
.hwplg-badge {
  display: inline-block;
  padding: 1px 6px;
  border: 1px solid var(--status-warning);
  border-radius: var(--radius-control);
  color: var(--text-primary);
  font-size: 11px;
}
.hwplg-center [data-tone='warning'], .hwlib__sidebar [data-tone='warning'] { color: var(--status-warning); }
.hwplg-icon { flex: 0 0 auto; width: 32px; height: 32px; object-fit: contain; }
.hwplg-empty { display: flex; flex-direction: column; align-items: flex-start; gap: 10px; color: var(--text-muted); }
.hwplg-empty p { margin: 0; max-width: 36em; line-height: 1.5; }
.hwplg-status { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.hwplg-link {
  align-self: flex-start;
  padding: 4px 6px;
  border: none;
  background: none;
  color: var(--accent-base);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}
.hwplg-link:disabled { color: var(--text-faint); cursor: default; }
.hwplg-pane h3 { margin: 6px 0 2px; font-size: 12px; font-weight: 600; color: var(--text-primary); }
.hwplg-pane ul { margin: 0; padding-inline-start: 18px; line-height: 1.5; }
.hwplg-pane { font-size: 12.5px; overflow-wrap: anywhere; }
/* Room for a blocked row's sentence and its link: the link keeps its whole
   text and what is beside it gets cut. Narrower, the link stands alone and the
   line cuts it, which a flex box cannot do. */
@container (min-width: 360px) {
  .hwplg-line:has(> .hwplg-why) { display: flex; gap: 6px; }
  .hwplg-line:has(> .hwplg-why) > .hwplg-state, .hwplg-line:has(> .hwplg-why) > .hwplg-source { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .hwplg-line:has(> .hwplg-why) > .hwplg-source { flex-shrink: 1000; }
}
/* One line: the badge, where it came from, then the run status, which is what
   gets cut. */
@container (min-width: 560px) {
  .hwplg-list .hwplg-cell { display: flex; }
  .hwplg-list .hwplg-cell:has(> .hwplg-warn) { flex-wrap: wrap; }
  .hwplg-list .hwplg-warn { flex-basis: 100%; }
  .hwplg-list .hwplg-title { flex: 0 1 auto; max-width: 50%; }
  .hwplg-list .hwplg-line { display: flex; flex: 1 1 0; align-items: center; justify-content: flex-end; gap: 4px; }
  .hwplg-line > .hwplg-source { order: 1; flex: none; }
  .hwplg-line > .hwplg-why { order: 3; }
  .hwplg-line:has(> .hwplg-why) > .hwplg-source { flex: none; }
  .hwplg-line > .hwplg-state { order: 2; min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .hwplg-line > .hwplg-source::before, .hwplg-line > .hwplg-state::before { content: none; }
  .hwplg-line > .hwplg-badge ~ .hwplg-source::before,
  .hwplg-line > .hwplg-badge ~ .hwplg-state::before,
  .hwplg-line > .hwplg-state:has(~ .hwplg-source)::before { content: '· '; }
}
/* The narrowest column keeps the name, the switch, the badge and the status. */
@container (max-width: 359px) {
  .hwplg-list .hwplg-version, .hwplg-list .hwplg-source, .hwplg-list [role='switch'] + span { display: none; }
  /* Beside its link a blocked line would be cut to a letter; the link says it. */
  .hwplg-list .hwplg-line:has(> .hwplg-why) > .hwplg-state { display: none; }
}
`
