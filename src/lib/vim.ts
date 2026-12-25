/**
 * Opt-in Vim-style keyboard navigation mapping (`j/k/h/l`, `gg`/`G`, `/`).
 */

export type VimAction =
  | { kind: "down"; extend: boolean }
  | { kind: "up"; extend: boolean }
  | { kind: "left" }
  | { kind: "right" }
  | { kind: "top"; extend: boolean }
  | { kind: "bottom"; extend: boolean }
  | { kind: "filter" }
  | { kind: "wait-g" };

/**
 * Translates an unmodified key press into a Vim navigation action.
 * Returns `null` for keys outside the preset so standard shortcuts keep working.
 */
export function matchVimKey(key: string, shiftKey: boolean, pendingG: boolean): VimAction | null {
  if (pendingG && key === "g" && !shiftKey) {
    return { kind: "top", extend: false };
  }
  switch (key) {
    case "j":
    case "J":
      return { kind: "down", extend: shiftKey };
    case "k":
    case "K":
      return { kind: "up", extend: shiftKey };
    case "h":
      return shiftKey ? null : { kind: "left" };
    case "l":
      return shiftKey ? null : { kind: "right" };
    case "g":
      return shiftKey ? null : { kind: "wait-g" };
    case "G":
      return { kind: "bottom", extend: false };
    case "/":
      return { kind: "filter" };
    default:
      return null;
  }
}
