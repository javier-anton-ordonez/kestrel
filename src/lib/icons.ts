/**
 * Shared vocabulary of line icons (spec §11: line icons, ~1.5px stroke, 14-16px
 * on screen, `currentColor`, no external assets). Shapes are SVG path data on a
 * 24×24 grid, rendered by `LineIcon.svelte`, so a name asked for by two
 * components draws the same mark in both.
 *
 * This module is the only source of functional icons in `src/`: every component
 * asks for a name here instead of drawing its own `<svg>`, so one glyph per
 * meaning and one stroke, colour and scale everywhere. The single raw `<svg>`
 * left in the tree is the brand logo in `App.svelte` — a mark at 32px with a
 * fixed 2.6 stroke and white, not a functional icon. `icons.test.ts` fails on
 * any other raw `<svg>` and on any `LineIcon` size outside 14/15/16px.
 *
 * Round shapes (dots, rings, the database drum) are arcs in a path instead of
 * `<circle>`/`<ellipse>` so an icon stays a plain list of `d` strings.
 */
export const LINE_ICONS = {
  back: ["M19 12H5", "m11 6-6 6 6 6"],
  filter: ["M4 5h16l-6 7v5l-4 2v-7Z"],
  eye: [
    "M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z",
    "M12 9.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 1 1 0-5",
  ],
  key: ["M7.5 11a4.5 4.5 0 1 1 0 9 4.5 4.5 0 1 1 0-9", "m10.5 12.5 9-9M18 4.5 21 7.5M14.5 8l2.5 2.5"],
  link: [
    "M10.5 13.5a3.5 3.5 0 0 0 5 0l3-3a3.5 3.5 0 0 0-5-5l-1.5 1.5",
    "M13.5 10.5a3.5 3.5 0 0 0-5 0l-3 3a3.5 3.5 0 0 0 5 5l1.5-1.5",
  ],
  gear: [
    "M12 9a3 3 0 1 1 0 6 3 3 0 1 1 0-6",
    "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z",
  ],
  panel: [
    "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z",
    "M9.5 4v16",
  ],
  search: ["M11 4a7 7 0 1 1 0 14 7 7 0 1 1 0-14", "m20 20-3.4-3.4"],
  plus: ["M12 5v14M5 12h14"],
  trash: [
    "M4 7h16",
    "M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2",
    "M6 7l1 12.1a2 2 0 0 0 2 1.9h6a2 2 0 0 0 2-1.9L18 7",
    "M10 11v6M14 11v6",
  ],
  play: ["m8 5 11 7-11 7Z"],
  check: ["m4.5 12.5 5 5 10-11"],
  alert: ["M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0", "M12 7.5v5.5M12 16.5v.01"],
  close: ["M6 6l12 12M18 6 6 18"],
  refresh: ["M21 12a9 9 0 1 1-2.64-6.36", "M21 3v6h-6"],
  pencil: ["M12 20h9", "M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"],
  bolt: ["M13 2 3 14h9l-1 8 10-12h-9l1-8Z"],
  openExternal: ["M7 17 17 7", "M8 7h9v9"],
  minimize: ["M5 12h14"],
  maximize: ["M7 5h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2Z"],
  restore: [
    "M5.5 8.5h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-8a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2Z",
    "M8.5 8.5V5.5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-3",
  ],
  chevronDown: ["m6 9 6 6 6-6"],
  chevronLeft: ["m15 18-6-6 6-6"],
  chevronRight: ["m9 18 6-6-6-6"],
  folder: ["M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z"],
  folderPlus: [
    "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z",
    "M12 10v6M9 13h6",
  ],
  table: [
    "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z",
    "M3 9h18M3 15h18M9 3v18M15 3v18",
  ],
  nodes: [
    "M8.5 6a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0",
    "M20.5 8a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0",
    "M11.5 18a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0",
    "m8 7.5 8-.5M7.2 8.4 10 15.9M17.5 10.4 11 16.6",
  ],
  drum: [
    "M19.5 5.5a7.5 2.8 0 1 1-15 0 7.5 2.8 0 1 1 15 0Z",
    "M4.5 5.5v13c0 1.55 3.36 2.8 7.5 2.8s7.5-1.25 7.5-2.8v-13",
    "M4.5 12c0 1.55 3.36 2.8 7.5 2.8s7.5-1.25 7.5-2.8",
  ],
  code: ["m9 7-5 5 5 5", "m15 7 5 5-5 5"],
  terminal: [
    "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z",
    "m7 9 3 3-3 3",
    "M12.5 15H17",
  ],
} as const;

export type LineIconName = keyof typeof LINE_ICONS;
