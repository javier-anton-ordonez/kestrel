/**
 * Shared vocabulary of line icons (spec §11: line icons, ~1.5px stroke, 14-16px
 * on screen, `currentColor`, no external assets). Shapes are SVG path data on a
 * 24×24 grid, rendered by `LineIcon.svelte`, so a name asked for by two
 * components draws the same mark in both.
 *
 * This is where new icons go, not a claim about the whole app: the components
 * that predate it (and the app logo, which is not a line icon) still embed their
 * own `<svg>`, and moving them over is a separate ticket.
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
  chevronDown: ["m6 9 6 6 6-6"],
  chevronLeft: ["m15 18-6-6 6-6"],
  chevronRight: ["m9 18 6-6-6-6"],
  folder: ["M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z"],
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
