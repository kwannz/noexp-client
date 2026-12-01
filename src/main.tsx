import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { detectInitialLocale, I18nProvider } from "@/core/i18n";
import { installGlobalErrorLogging } from "@/core/log";
import "./index.css";

installGlobalErrorLogging();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <I18nProvider initialLocale={detectInitialLocale()}>
      <App />
    </I18nProvider>
  </React.StrictMode>,
);
