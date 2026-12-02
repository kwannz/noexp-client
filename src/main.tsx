import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { detectInitialLocale, I18nProvider } from "@/core/i18n";
import { installGlobalErrorLogging } from "@/core/log";
// The bundled OFL variable fonts behind the --font-* tokens (CREAO-UI-01): same-origin files
// emitted by the build, so both the desktop and the HTTP shell CSP (font-src 'self') load them.
import "@fontsource-variable/instrument-sans";
import "@fontsource-variable/dm-sans";
import "@fontsource-variable/eb-garamond";
import "@fontsource-variable/jetbrains-mono";
import "./index.css";

installGlobalErrorLogging();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <I18nProvider initialLocale={detectInitialLocale()}>
      <App />
    </I18nProvider>
  </React.StrictMode>,
);
