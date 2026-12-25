/** Which look the app uses: follow the OS, or force one. */
export type Theme = "system" | "light" | "dark";

/** Built-in curated colour palettes, each with Light and Dark variants. */
export type Palette = "default" | "sand" | "nord" | "catppuccin" | "sage" | "rose";

/** Optional accent override; "auto" uses the active palette's own accent. */
export type Accent = "auto" | "blue" | "indigo" | "teal" | "green" | "amber" | "rose";

/** Also read by the inline script in app.html, which sets the theme before first paint. */
const KEY = "folio.theme";
const PALETTE_KEY = "folio.palette";
const ACCENT_KEY = "folio.accent";

export const themes: Theme[] = ["system", "light", "dark"];

export interface PaletteInfo {
  id: Palette;
  name: string;
  /** Preview swatches: [lightWindow, lightSidebar, lightAccent, darkWindow, darkSidebar, darkAccent]. */
  swatches: {
    light: [string, string, string];
    dark: [string, string, string];
  };
}

export const PALETTES: readonly PaletteInfo[] = [
  {
    id: "default",
    name: "Default",
    swatches: {
      light: ["#ffffff", "#f4f4f7", "#4561f2"],
      dark: ["#1c1c1f", "#252529", "#6c85ff"],
    },
  },
  {
    id: "sand",
    name: "Warm Sand",
    swatches: {
      light: ["#fbf8f3", "#f2ece2", "#b3541e"],
      dark: ["#1f1c19", "#282420", "#e8915c"],
    },
  },
  {
    id: "nord",
    name: "Nord",
    swatches: {
      light: ["#f7f9fc", "#eceff4", "#3b6ea5"],
      dark: ["#242933", "#2e3440", "#88c0d0"],
    },
  },
  {
    id: "catppuccin",
    name: "Catppuccin",
    swatches: {
      light: ["#eff1f5", "#e6e9ef", "#6c4ed2"],
      dark: ["#1e1e2e", "#181825", "#b4befe"],
    },
  },
  {
    id: "sage",
    name: "Forest",
    swatches: {
      light: ["#f6f9f6", "#ebf1ec", "#236b43"],
      dark: ["#18201b", "#202a24", "#6fd49a"],
    },
  },
  {
    id: "rose",
    name: "Rosé",
    swatches: {
      light: ["#faf4ed", "#f2e9e1", "#a63d5c"],
      dark: ["#191724", "#1f1d2e", "#eb98b2"],
    },
  },
];

export interface AccentInfo {
  id: Accent;
  name: string;
  /** Representative swatch colour for the picker button. */
  swatch: string | null;
}

export const ACCENTS: readonly AccentInfo[] = [
  { id: "auto", name: "Palette default", swatch: null },
  { id: "blue", name: "Blue", swatch: "#4561f2" },
  { id: "indigo", name: "Indigo", swatch: "#5b4ce2" },
  { id: "teal", name: "Teal", swatch: "#0f766e" },
  { id: "green", name: "Forest", swatch: "#236b43" },
  { id: "amber", name: "Amber", swatch: "#b3541e" },
  { id: "rose", name: "Rose", swatch: "#b03258" },
];

export const PALETTE_IDS: readonly Palette[] = PALETTES.map((p) => p.id);
export const ACCENT_IDS: readonly Accent[] = ACCENTS.map((a) => a.id);

export function isPalette(v: unknown): v is Palette {
  return typeof v === "string" && (PALETTE_IDS as readonly string[]).includes(v);
}

export function isAccent(v: unknown): v is Accent {
  return typeof v === "string" && (ACCENT_IDS as readonly string[]).includes(v);
}

export function loadTheme(): Theme {
  try {
    const stored = localStorage.getItem(KEY);
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    // Storage can be unavailable; fall back to following the OS.
  }
  return "system";
}

/** Shows `theme` in this window. "system" hands the choice back to the OS. */
export function applyTheme(theme: Theme) {
  if (theme === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
}

/** Applies and remembers `theme`; every window picks it up through `onThemeChange`. */
export function setTheme(theme: Theme) {
  applyTheme(theme);
  try {
    if (theme === "system") localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, theme);
  } catch {
    // The choice still applies to this window, it just won't outlive it.
  }
}

/** Calls `fn` when another window changes the theme; returns how to stop. */
export function onThemeChange(fn: (theme: Theme) => void): () => void {
  const handler = (e: StorageEvent) => {
    if (e.key === KEY || e.key === null) fn(loadTheme());
  };
  window.addEventListener("storage", handler);
  return () => window.removeEventListener("storage", handler);
}

export function loadPalette(): Palette {
  try {
    const stored = localStorage.getItem(PALETTE_KEY);
    if (isPalette(stored)) return stored;
  } catch {
    // Storage unavailable: fall back to the default palette.
  }
  return "default";
}

export function applyPalette(palette: Palette) {
  if (palette === "default") delete document.documentElement.dataset.palette;
  else document.documentElement.dataset.palette = palette;
}

export function setPalette(palette: Palette) {
  applyPalette(palette);
  try {
    if (palette === "default") localStorage.removeItem(PALETTE_KEY);
    else localStorage.setItem(PALETTE_KEY, palette);
  } catch {
    // Applies to this window only.
  }
}

export function onPaletteChange(fn: (palette: Palette) => void): () => void {
  const handler = (e: StorageEvent) => {
    if (e.key === PALETTE_KEY || e.key === null) fn(loadPalette());
  };
  window.addEventListener("storage", handler);
  return () => window.removeEventListener("storage", handler);
}

export function loadAccent(): Accent {
  try {
    const stored = localStorage.getItem(ACCENT_KEY);
    if (isAccent(stored)) return stored;
  } catch {
    // Storage unavailable: fall back to palette default.
  }
  return "auto";
}

export function applyAccent(accent: Accent) {
  if (accent === "auto") delete document.documentElement.dataset.accent;
  else document.documentElement.dataset.accent = accent;
}

export function setAccent(accent: Accent) {
  applyAccent(accent);
  try {
    if (accent === "auto") localStorage.removeItem(ACCENT_KEY);
    else localStorage.setItem(ACCENT_KEY, accent);
  } catch {
    // Applies to this window only.
  }
}

export function onAccentChange(fn: (accent: Accent) => void): () => void {
  const handler = (e: StorageEvent) => {
    if (e.key === ACCENT_KEY || e.key === null) fn(loadAccent());
  };
  window.addEventListener("storage", handler);
  return () => window.removeEventListener("storage", handler);
}
