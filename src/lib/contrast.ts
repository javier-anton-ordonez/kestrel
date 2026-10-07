/**
 * Contrast arithmetic for the design tokens, so "the UI is legible" is a
 * property a test can check instead of a look someone has to give it.
 *
 * It is pure: the tokens are parsed from a stylesheet's text, and the ratios
 * are computed here, so the checks run without a webview. What each token is
 * used for is what decides its floor — normal text needs 4.5:1 under WCAG AA,
 * large text and graphics 3:1 — and that is why the pairs below are declared
 * rather than inferred.
 */

export interface Rgb {
  r: number;
  g: number;
  b: number;
}

export interface ContrastPair {
  /** What the pair stands for, in the failure message. */
  role: string;
  foreground: string;
  background: string;
  /** Minimum WCAG AA ratio: 4.5 for normal text, 3 for large text. */
  min: number;
}

/** The surfaces every text token can land on. */
const SURFACES = [
  "--bg",
  "--surface",
  "--surface-elevated",
  "--surface-hover",
  "--surface-selected",
] as const;

/** Text that reads a text-role token, on any of the surfaces above. */
const TEXT_TOKENS = [
  "--text-primary",
  "--text-secondary",
  "--text-muted",
  "--accent-text",
  "--error-text",
  "--warning",
  "--green",
  "--success",
] as const;

const NORMAL_TEXT = 4.5;

export const COLOR_PAIRS: ContrastPair[] = [
  ...TEXT_TOKENS.flatMap((foreground) =>
    SURFACES.map((background) => ({
      role: `${foreground} on ${background}`,
      foreground,
      background,
      min: NORMAL_TEXT,
    })),
  ),
  {
    role: "the title role",
    foreground: "--text-primary",
    background: "--surface",
    min: 3,
  },
];

/** The editor paints every code token on `--surface`, the editor's own fill. */
export const CODE_PAIRS: ContrastPair[] = (
  [
    "--code-keyword",
    "--code-string",
    "--code-number",
    "--code-comment",
    "--code-punctuation",
    "--code-identifier",
    "--code-function",
  ] as const
).map((foreground) => ({
  role: `${foreground} on the editor background`,
  foreground,
  background: "--surface",
  min: NORMAL_TEXT,
}));

/** The solid action fills a label sits on, each with its hover and pressed shade. */
const FILLS = [
  "--accent",
  "--accent-hover",
  "--accent-pressed",
  "--error",
  "--error-hover",
  "--error-active",
] as const;

export const FILL_PAIRS: ContrastPair[] = FILLS.map((background) => ({
  role: `--on-fill on ${background}`,
  foreground: "--on-fill",
  background,
  min: NORMAL_TEXT,
}));

/** The colours a stylesheet declares, keyed by token name. */
export function tokenColours(css: string): Map<string, Rgb> {
  const colours = new Map<string, Rgb>();
  for (const match of css.matchAll(/(--[a-zA-Z0-9-]+)\s*:\s*(#[0-9a-fA-F]{6})\b/g)) {
    const rgb = parseHexColour(match[2]);
    if (rgb !== null) colours.set(match[1], rgb);
  }
  return colours;
}

/** Every token a stylesheet declares, whatever its value's kind. */
export function declaredTokens(css: string): Set<string> {
  return new Set([...css.matchAll(/^\s*(--[a-zA-Z0-9-]+)\s*:/gm)].map((match) => match[1]));
}

export function parseHexColour(value: string): Rgb | null {
  const match = /^#([0-9a-fA-F]{6})$/.exec(value.trim());
  if (match === null) return null;
  return {
    r: Number.parseInt(match[1].slice(0, 2), 16),
    g: Number.parseInt(match[1].slice(2, 4), 16),
    b: Number.parseInt(match[1].slice(4, 6), 16),
  };
}

function channel(value: number): number {
  const fraction = value / 255;
  return fraction <= 0.03928 ? fraction / 12.92 : ((fraction + 0.055) / 1.055) ** 2.4;
}

export function relativeLuminance(rgb: Rgb): number {
  return 0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b);
}

export function contrastRatio(a: Rgb, b: Rgb): number {
  const [high, low] = [relativeLuminance(a), relativeLuminance(b)].sort((x, y) => y - x);
  return (high + 0.05) / (low + 0.05);
}

/**
 * The pairs that fail, as `role: ratio (minimum)`. A pair whose tokens are not
 * both declared is also a failure: a colour that falls back to the webview's
 * default is exactly the black-on-black this checks against.
 */
export function contrastFailures(
  colours: Map<string, Rgb>,
  pairs: readonly ContrastPair[],
): string[] {
  const failures: string[] = [];
  for (const pair of pairs) {
    const foreground = colours.get(pair.foreground);
    const background = colours.get(pair.background);
    if (foreground === undefined || background === undefined) {
      failures.push(`${pair.role}: a token is not declared`);
      continue;
    }
    const ratio = contrastRatio(foreground, background);
    if (ratio < pair.min) {
      failures.push(`${pair.role}: ${ratio.toFixed(2)}:1 (minimum ${pair.min}:1)`);
    }
  }
  return failures;
}

/**
 * Every `var(--x)` a stylesheet reads whose token the palette does not declare.
 * A missing token is not a harmless default: in a `color` it invalidates the
 * declaration and the text inherits the webview's black.
 */
export function undeclaredTokens(
  sources: readonly { path: string; text: string }[],
  declared: ReadonlySet<string>,
): string[] {
  const missing: string[] = [];
  for (const { path, text } of sources) {
    for (const match of text.matchAll(/var\((--[a-zA-Z0-9-]+)/g)) {
      if (!declared.has(match[1])) missing.push(`${path}: ${match[1]}`);
    }
  }
  return missing;
}
