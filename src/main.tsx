import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { Bubble, Cursor, Glow, Overlay } from "./views/Glass";
import "./styles.css";

// The same page serves four windows: the app, the status bubble (#bubble), the numbers overlay (#overlay) and
// Show mode's cursor (#cursor) and the at-work glow (#glow).
const glass = location.hash.slice(1);
if (glass) document.documentElement.classList.add("glass");

createRoot(document.getElementById("root")!).render(
  <StrictMode>{glass === "bubble" ? <Bubble /> : glass === "overlay" ? <Overlay /> : glass === "cursor" ? <Cursor /> : glass === "glow" ? <Glow /> : <App />}</StrictMode>,
);
