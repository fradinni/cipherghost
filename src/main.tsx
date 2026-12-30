import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "flag-icons/css/flag-icons.min.css";
import "./styles/app.css";
import App from "./App";
import { StoreProvider } from "./lib/store";

// Block the browser context menu and reload shortcuts: this is an app, not a page.
window.addEventListener("contextmenu", (e) => {
  const t = e.target as HTMLElement;
  if (!t.closest("input, textarea, pre")) e.preventDefault();
});
window.addEventListener("keydown", (e) => {
  if ((e.key === "F5" || (e.ctrlKey && e.key.toLowerCase() === "r")) && !import.meta.env.DEV) e.preventDefault();
});

async function start() {
  // In a plain browser (UI development) there is no Tauri backend: use a mock.
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window && (window as { __TAURI_INTERNALS__?: { invoke?: unknown } }).__TAURI_INTERNALS__?.invoke)) {
    (await import("./lib/mock")).installMock();
  }
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <StoreProvider>
        <App />
      </StoreProvider>
    </StrictMode>,
  );
}

start();
