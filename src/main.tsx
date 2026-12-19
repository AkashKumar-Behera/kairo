import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { Bubble, Overlay } from "./views/Glass";
import "./styles.css";

// The same page serves three windows: the app, the status bubble (#bubble) and the numbers overlay (#overlay).
const glass = location.hash.slice(1);
if (glass) document.documentElement.classList.add("glass");

createRoot(document.getElementById("root")!).render(
  <StrictMode>{glass === "bubble" ? <Bubble /> : glass === "overlay" ? <Overlay /> : <App />}</StrictMode>,
);
