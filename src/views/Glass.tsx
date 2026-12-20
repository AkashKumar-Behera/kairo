import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { kairo, type Element, type Phase } from "../lib/kairo";

/** The bubble while Kairo's window is behind other windows: what Kairo is doing, and its replies (Fast: the brain's
 *  answer; Standard: what Antigravity says). A reply stays ~10 s, then the live status returns. Click-through. */
export function Bubble() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [status, setStatus] = useState("");
  const [reply, setReply] = useState("");
  useEffect(() => {
    // the app core may not be ready yet when this window loads: ask again for a few seconds
    let alive = true;
    let timer = 0;
    const ask = (tries: number) =>
      kairo.status().then(
        (s) => {
          if (!alive) return;
          setPhase(s.phase);
          setStatus(s.text);
        },
        () => {
          if (alive && tries > 0) setTimeout(() => ask(tries - 1), 300);
        },
      );
    ask(40);
    const say = (t: string) => {
      setReply(t);
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setReply(""), Math.min(20000, 6000 + t.length * 60));
    };
    let streaming = "";
    const off = kairo.onEvent((e) => {
      if (e.type === "status") {
        setPhase(e.phase);
        setStatus(e.text);
      } else if (e.type === "action") setStatus(e.text);
      else if (e.type === "reply_delta") {
        streaming += e.delta;
        say(streaming);
      } else if (e.type === "reply") {
        streaming = "";
        if (e.text) say(e.text);
      } else if (e.type === "mirror" && e.who !== "owner" && e.text) say(e.text);
      else if (e.type === "ask") {
        setPhase("acting");
        say(`Asking you: ${e.say}`);
      }
    });
    return () => {
      alive = false;
      window.clearTimeout(timer);
      off.then((f) => f());
    };
  }, []);
  return (
    <div className="bubble-wrap">
      <div className={`bubble${reply ? " has-reply" : ""}`}>
        <span className={`bubble-dot dot-${phase}`} aria-hidden />
        <span className="bubble-text">{reply || status || "Kairo"}</span>
      </div>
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

/** Show mode: Kairo's own cursor, gliding to what it is about to press (the real mouse stays with the owner). */
export function Cursor() {
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const [click, setClick] = useState(0);
  useEffect(() => {
    const off = listen<{ x: number; y: number }>("cursor-move", (e) => {
      setPos({ x: e.payload.x, y: e.payload.y });
      // the press happens as the glide ends: show a small ring there
      window.setTimeout(() => setClick((c) => c + 1), 480);
    });
    return () => {
      off.then((f) => f());
    };
  }, []);
  const dpr = window.devicePixelRatio || 1;
  if (!pos) return null;
  const style = { transform: `translate(${pos.x / dpr}px, ${pos.y / dpr}px)` };
  return (
    <div className="kcursor" style={style} aria-hidden>
      <svg width="26" height="26" viewBox="0 0 24 24">
        <path d="M3 2l7.5 19 2.6-7.9L21 10.5z" fill="#d97757" stroke="#fff" strokeWidth="1.5" strokeLinejoin="round" />
      </svg>
      <span key={click} className="kcursor-ring" />
    </div>
  );
}

/** A glowing frame round the screen while Kairo works on it (tool calls, browser steps). Click-through. */
export function Glow() {
  const [on, setOn] = useState(false);
  useEffect(() => {
    const off = listen<boolean>("glow", (e) => setOn(e.payload));
    return () => {
      off.then((f) => f());
    };
  }, []);
  return (
    <div className={`kglow${on ? " is-on" : ""}`} aria-hidden>
      <span className="kglow-tag">
        <span className="kglow-dot" />
        Kairo is working
      </span>
    </div>
  );
}
