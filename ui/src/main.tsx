import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { loadLanguage, savedLanguage } from "./language";

// The browser's own menu (reload, print, ...) makes no sense in an app. Text fields keep theirs.
document.addEventListener("contextmenu", (event) => {
  if (!(event.target instanceof HTMLElement && event.target.closest("input, textarea, pre"))) event.preventDefault();
});

// Without its language file, the app starts in English.
await loadLanguage(savedLanguage()).catch(() => {});
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
