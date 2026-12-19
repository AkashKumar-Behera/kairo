import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { kairo, type Element, type Phase } from "../lib/kairo";

/** The status bubble while Kairo is minimised: what Kairo / Helium is doing now. Click-through, not in captures. */
export function Bubble() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [text, setText] = useState("");
  useEffect(() => {
    kairo.status().then((s) => {
      setPhase(s.phase);
      setText(s.text);
    });
    const off = kairo.onEvent((e) => {
      if (e.type === "status") {
        setPhase(e.phase);
        setText(e.text);
      } else if (e.type === "action") setText(e.text);
      else if (e.type === "reply" && e.text) setText(e.text);
      else if (e.type === "ask") {
        setPhase("acting");
        setText(`Asking you: ${e.say}`);
      }
    });
    return () => {
      off.then((f) => f());
    };
  }, []);
  return (
    <div className="bubble">
      <span className={`bubble-dot dot-${phase}`} aria-hidden />
      <span className="bubble-text">{text || "Kairo"}</span>
    </div>
  );
}

/** Numbers drawn over the owner's front window, so they can say "press 5". */
export function Overlay() {
  const [items, setItems] = useState<Element[]>([]);
  const [origin, setOrigin] = useState({ x: 0, y: 0 });
  useEffect(() => {
    let timer = 0;
    const off1 = kairo.onEvent((e) => {
      if (e.type === "numbers") {
        setItems(e.items);
        window.clearTimeout(timer);
        timer = window.setTimeout(() => {
          setItems([]);
          kairo.overlayHide();
        }, 20000);
      }
    });
    const off2 = listen<{ x: number; y: number }>("overlay-origin", (e) => setOrigin(e.payload));
    return () => {
      off1.then((f) => f());
      off2.then((f) => f());
    };
  }, []);
  const dpr = window.devicePixelRatio || 1;
  return (
    <div className="overlay">
      {items.map((it) => (
        <span
          key={it.n}
          className="overlay-num"
          style={{ left: (it.rect[0] - origin.x) / dpr, top: (it.rect[1] - origin.y) / dpr }}
          title={it.name}
        >
          {it.n}
        </span>
      ))}
    </div>
  );
}
