/* oxlint-disable lingui/no-unlocalized-strings -- SVG path data. */
/** The line icons of the Settings page, 16px, drawn from the mock-up. */
import type { ReactNode } from 'react'

const PATHS = {
  general: <><circle cx="8" cy="8" r="2.2" /><path d="M8 1.6l1 1.9 2.1-.5.4 2.1 2.1.9-1.1 2 1.1 2-2.1.9-.4 2.1-2.1-.5-1 1.9-1-1.9-2.1.5-.4-2.1-2.1-.9 1.1-2-1.1-2 2.1-.9.4-2.1 2.1.5z" /></>,
  units: <><rect x="1.5" y="5" width="13" height="6" rx="1" /><path d="M4.5 5v2.5M7 5v3.5M9.5 5v2.5M12 5v3.5" /></>,
  view: <><path d="M1.5 8s2.4-4.3 6.5-4.3S14.5 8 14.5 8s-2.4 4.3-6.5 4.3S1.5 8 1.5 8z" /><circle cx="8" cy="8" r="2" /></>,
  editing: <path d="M10.8 2.3l2.9 2.9-8.2 8.2-3.4.5.5-3.4zM9.3 3.8l2.9 2.9" />,
  shortcuts: <><rect x="1.5" y="4" width="13" height="8.5" rx="1.5" /><path d="M4 6.8h.1M6.7 6.8h.1M9.3 6.8h.1M12 6.8h.1M5 10h6" /></>,
  spacemouse: <><path d="M2 12.5h12l-1.2-2.5H3.2z" /><path d="M5 10V6.8a3 1.7 0 016 0V10" /></>,
  appearance: <><path d="M8 1.8a6.2 6.2 0 100 12.4c1.2 0 1.5-.8 1.2-1.6-.4-1 .2-2 1.4-2h1.7c1.2 0 1.9-.9 1.9-2.1C14.2 4.6 11.4 1.8 8 1.8z" /><path d="M4.8 8h.1M6.2 5h.1M9.6 4.7h.1" /></>,
  library: <path d="M2.5 2.5h3v11h-3zM5.5 2.5h3v11h-3zM9.7 3.2l2.8-.7 2.3 10.5-2.8.7z" />,
  server: <><rect x="2" y="2.5" width="12" height="4.5" rx="1" /><rect x="2" y="9" width="12" height="4.5" rx="1" /><path d="M4.5 4.8h.1M4.5 11.3h.1" /></>,
  advanced: <><path d="M2 4.5h7M12 4.5h2M2 11.5h2M7 11.5h7" /><circle cx="10.5" cy="4.5" r="1.5" /><circle cx="5.5" cy="11.5" r="1.5" /></>,
  about: <><circle cx="8" cy="8" r="6.3" /><path d="M8 7.3V11M8 5h.1" /></>,
  back: <path d="M13.5 8h-11M7 3.5L2.5 8 7 12.5" />,
  menu: <path d="M2 4h12M2 8h12M2 12h12" />,
  search: <><circle cx="7" cy="7" r="4.5" /><path d="M10.4 10.4L14 14" /></>,
  close: <path d="M4 4l8 8M12 4l-8 8" />,
  chevronDown: <path d="M3.5 6L8 10.5 12.5 6" />,
  chevronForward: <path d="M6 3.5L10.5 8 6 12.5" />,
  reset: <path d="M3.2 6.2A5.2 5.2 0 112.8 8.8M2.8 2.8v3.6h3.6" />,
  globe: <><circle cx="8" cy="8" r="6.3" /><path d="M1.7 8h12.6M8 1.7c-4 3.5-4 9.1 0 12.6 4-3.5 4-9.1 0-12.6z" /></>,
  welcome: <><rect x="2" y="3" width="12" height="10" rx="1.5" /><path d="M2 6h12M5 9.5h6" /></>,
  download: <path d="M8 2v8M4.8 7L8 10.2 11.2 7M2.5 13.5h11" />,
  check: <path d="M3 8.5l3.2 3.2L13 4.8" />,
  update: <path d="M13 6.5A5.2 5.2 0 003.6 5M3 9.5a5.2 5.2 0 009.4 1.5M3.4 2.3v3h3M12.6 13.7v-3h-3" />,
  system: <path d="M2 13L13 2M4 13H2v-2M5.5 9.5L7 11M8 7l1.5 1.5M10.5 4.5L12 6" />,
  format: <path d="M2 4h12M2 8h8M2 12h10" />,
  decimal: <><path d="M3 12h.1" /><ellipse cx="7.5" cy="8" rx="2" ry="4.2" /><ellipse cx="12.5" cy="8" rx="2" ry="4.2" /></>,
  mark: <path d="M4.5 11h.1M11.5 11h.1M11.6 11c.1 1.6-.5 2.6-1.8 3.3" />,
  wheel: <><rect x="4.5" y="1.8" width="7" height="12.4" rx="3.5" /><path d="M8 4.5v3" /></>,
  camera: <><rect x="1.5" y="4.5" width="13" height="9" rx="1.5" /><path d="M5 4.5l1-2h4l1 2" /><circle cx="8" cy="9" r="2.5" /></>,
  trackpad: <><rect x="2" y="3" width="12" height="10" rx="1.5" /><path d="M2 9.5h12M8 9.5V13" /></>,
  hint: <path d="M2 3h12v8H8l-3 3v-3H2z" />,
  pointer: <path d="M3.5 2l9 5.5-4 1-2 4z" />,
  measure: <><rect x="1.5" y="2.5" width="13" height="11" rx="1.5" /><rect x="8" y="9" width="4.5" height="2.5" rx=".5" /></>,
  horizon: <><circle cx="8" cy="8" r="6.3" /><path d="M1.7 8h12.6" /></>,
  pivot: <><circle cx="8" cy="8" r="1.8" /><path d="M12.9 5.2A5.6 5.6 0 113.1 5.2M12.9 5.2V2.7M12.9 5.2h-2.5" /></>,
  crosshair: <path d="M8 2v4M8 10v4M2 8h4M10 8h4" />,
  link: <path d="M6.5 9.5l3-3M7 4.5l1.2-1.2a3 3 0 014.3 4.3L11 9M9 11.5l-1.2 1.2a3 3 0 01-4.3-4.3L5 7" />,
  bell: <path d="M3.5 11.5h9c-1-1-1.3-2-1.3-4a3.2 3.2 0 00-6.4 0c0 2-.3 3-1.3 4zM6.8 13.5h2.4" />,
  folder: <path d="M1.8 4h4.4l1.5 1.7h6.5v7H1.8z" />,
  newer: <><circle cx="8" cy="8" r="6.3" /><path d="M8 11V5.2M5.5 7.5L8 5l2.5 2.5" /></>,
  sources: <><circle cx="4" cy="12" r="1.3" /><path d="M3 7.5A5.5 5.5 0 018.5 13M3 3a10 10 0 0110 10" /></>,
  code: <path d="M5.5 4.5L2 8l3.5 3.5M10.5 4.5L14 8l-3.5 3.5" />,
  cloud: <path d="M4.5 12.5a3 3 0 01-.3-6 4 4 0 017.7.8 2.7 2.7 0 01-.4 5.2z" />,
  bug: <><rect x="5" y="5" width="6" height="8.5" rx="3" /><path d="M6 5a2 2 0 014 0M2 9h3M11 9h3M3 4.5l2.2 2M13 4.5l-2.2 2M3 13.5L5.3 12M13 13.5L10.7 12M8 8v5" /></>,
  flask: <path d="M6 2h4M6.8 2v4.5L3 13a.8.8 0 00.7 1.2h8.6A.8.8 0 0013 13L9.2 6.5V2M5 10h6" />,
  warn: <path d="M8 2.3l6.5 11.2h-13zM8 6.5v3.2M8 11.6h.1" />,
  plus: <path d="M8 3v10M3 8h10" />,
  eye: <><path d="M1.5 8s2.4-4.3 6.5-4.3S14.5 8 14.5 8s-2.4 4.3-6.5 4.3S1.5 8 1.5 8z" /><circle cx="8" cy="8" r="2" /></>,
  draw: <path d="M2.5 13.5l2-5.5 7-6L14 4.5l-6 7z" />,
  modify: <path d="M3 6.5L8 4l5 2.5L8 9zM3 6.5V11l5 2.5 5-2.5V6.5M8 9v4.5" />,
  inspect: <><rect x="1.5" y="5" width="13" height="6" rx="1" transform="rotate(-45 8 8)" /><path d="M6 8l1.2 1.2M8 6l1.2 1.2" /></>,
  file: <path d="M3.5 1.8h6l3 3v9.4h-9zM9.5 1.8v3h3" />,
  window: <><rect x="1.5" y="3" width="13" height="10" rx="1.5" /><path d="M10 3v10" /></>,
  help: <><circle cx="8" cy="8" r="6.3" /><path d="M6.2 6.2a1.8 1.8 0 113 1.4c-.8.5-1.2.9-1.2 1.7M8 11.5h.1" /></>,
  plugin: <path d="M6 3.2a1.5 1.5 0 013 0V4h3v3h.8a1.5 1.5 0 010 3H12v3.5H9v-.8a1.5 1.5 0 00-3 0v.8H2.5V10h.8a1.5 1.5 0 000-3h-.8V4H6z" />,
} satisfies Record<string, ReactNode>

export type IconName = keyof typeof PATHS

/** `flip` mirrors an icon that points along the reading direction. */
export function Icon({ name, className, flip }: { name: IconName; className?: string; flip?: boolean }) {
  const classes = ['hws-icon', flip ? 'hws-flip' : '', className ?? ''].filter(Boolean).join(' ')
  return (
    <svg className={classes} viewBox="0 0 16 16" aria-hidden="true">
      {PATHS[name]}
    </svg>
  )
}
