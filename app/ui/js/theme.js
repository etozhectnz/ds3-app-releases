// Themes of the window. The colours themselves are in style.css; the choice
// belongs to this window and not to a profile.

export const THEMES = ["warm", "night"];
const KEY = "theme";

export const currentTheme = () => (THEMES.includes(localStorage.getItem(KEY)) ? localStorage.getItem(KEY) : "warm");

export function setTheme(theme) {
  localStorage.setItem(KEY, theme);
  document.documentElement.dataset.theme = theme;
}

setTheme(currentTheme());
