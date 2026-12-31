// Texts of the window. They live in app/lang, one file for a language, and come
// from the program: the tray and the dialogs take theirs from the same files.

let current = { language: "en", system: "en", languages: [], texts: {} };
let percents = new Intl.NumberFormat("en", { style: "percent" });

/** Takes the answer of `get_texts`. Pages have to be drawn anew after it. */
export function setTexts(next) {
  current = next;
  percents = new Intl.NumberFormat(next.language, { style: "percent" });
  // Also picks the right shapes of Chinese and Japanese characters.
  document.documentElement.lang = next.language;
}

/** The language in use, the one of Windows and all there are, as [code, name]. */
export const languages = () => current;

/** The text for a key; `{name}` in it is replaced with `values.name`. */
export const t = (key, values = {}) =>
  (current.texts[key] ?? key).replace(/\{(\w+)\}/g, (whole, name) => values[name] ?? whole);

/** A share from 0 to 1, written the way the language does it. */
export const percent = (value) => percents.format(value);
