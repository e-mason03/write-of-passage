// Link rules (Phase 1 spec §4.4, Phase 2 spec §2.4). `isValidHref` mirrors
// src-tauri/src/storage/href.rs; both are checked against tests/fixtures/urls.json.

export const MAX_HREF_BYTES = 2048;
export const LINK_ERROR = "Only web (https://) and email links are supported";

// Rust's `char::is_control`: the Cc category.
// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;
const bytes = new TextEncoder();

/** True for an absolute `http`, `https` or `mailto` URL the app can store as a link. */
export function isValidHref(href: string): boolean {
  if (
    href === "" ||
    bytes.encode(href).length > MAX_HREF_BYTES ||
    CONTROL.test(href)
  )
    return false;
  const colon = href.indexOf(":");
  if (colon < 0) return false;
  const scheme = href.slice(0, colon).toLowerCase();
  const rest = href.slice(colon + 1);
  if (scheme !== "http" && scheme !== "https" && scheme !== "mailto")
    return false;
  let url: URL;
  try {
    url = new URL(href);
  } catch {
    return false;
  }
  if (url.protocol !== `${scheme}:`) return false;
  if (scheme === "mailto") return rest.trim() !== "";
  // WHATWG would read `http:///path` as host `path`.
  return (
    url.hostname !== "" &&
    rest.startsWith("//") &&
    !rest.slice(2).startsWith("/") &&
    !rest.slice(2).startsWith("\\")
  );
}

export type Completion =
  { href: string; completed: boolean } | { error: string };

// A scheme, but not `host:port`.
const HAS_SCHEME = /^[a-z][a-z0-9+.-]*:(?!\d)/i;

/** Checks what the user typed in the link popover, adding `https://` or `mailto:` where it helps. */
export function completeHref(input: string): Completion {
  const text = input.trim();
  if (isValidHref(text)) return { href: text, completed: false };
  if (text !== "" && !HAS_SCHEME.test(text) && !/\s/.test(text)) {
    const guess =
      text.includes("@") && !text.includes("/")
        ? `mailto:${text}`
        : `https://${text}`;
    if (isValidHref(guess)) return { href: guess, completed: true };
  }
  return { error: LINK_ERROR };
}

const AUTOLINK_START = /^(https?:\/\/|mailto:|www\.)/i;
const TRAILING = /[.,:;!?'"”’\]}>]$/;

/**
 * The URL that ends `textBefore`, for automatic linking when a space or
 * punctuation is typed after it. Offsets are into `textBefore`.
 */
export function findAutolink(
  textBefore: string,
): { start: number; end: number; href: string } | null {
  const m = /\S+$/.exec(textBefore);
  if (!m) return null;
  let word = m[0];
  let start = m.index;
  // An opening bracket before the URL isn't part of it.
  while (/^[([{<"'“‘]/.test(word) && !AUTOLINK_START.test(word)) {
    word = word.slice(1);
    start++;
  }
  for (;;) {
    if (TRAILING.test(word)) word = word.slice(0, -1);
    else if (
      word.endsWith(")") &&
      (word.match(/\(/g)?.length ?? 0) < (word.match(/\)/g)?.length ?? 0)
    )
      word = word.slice(0, -1);
    else break;
  }
  if (!AUTOLINK_START.test(word)) return null;
  const href = /^www\./i.test(word) ? `https://${word}` : word;
  if (!isValidHref(href)) return null;
  return { start, end: start + word.length, href };
}
