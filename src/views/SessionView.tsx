import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { kairo, type Mode, type Phase, type SessionState, type SlashCommand, type UsageBar, type Step } from "../lib/kairo";
import Logo from "./Logo";
import type { Item } from "../lib/thread";
import { UsageRow } from "./usage";

interface Props {
  session: SessionState;
  level: number;
  items: Item[];
  mode: Mode;
  standard: boolean;
  shortcut: string;
  modelsOk: boolean;
  asks: { id: number; kind: string; say: string }[];
  mic: { live: boolean; muted: boolean };
  terminal: string;
  usage: UsageBar[] | null;
  steps: Step[];
  onMic: () => void;
  onEnd: () => void;
  onLive: () => void;
  duplex: boolean;
  onDuplex: (on: boolean) => void;
  onInterrupt: () => void;
  onStopSession: () => void;
  onSend: (text: string) => void;
  onClear: () => void;
  phase: Phase;
}

export default function SessionView(p: Props) {
  const { session, level, items, mode, standard, shortcut, modelsOk, asks, mic, terminal, usage, steps, phase } = p;
  // the checklist stays while something runs or failed; when every step is done it goes away
  const showSteps = steps.length > 0 && steps.some((x) => x.state !== "ok");
  const [draft, setDraft] = useState("");
  const [slash, setSlash] = useState<SlashCommand[] | null>(null);
  const [pick, setPick] = useState(0);
  const [showTerm, setShowTerm] = useState(false);
  const [showUsage, setShowUsage] = useState(false);
  // "usage dikhao" (voice or /usage) opens the panel by itself
  const firstUsage = useRef(usage);
  useEffect(() => {
    if (usage !== null && usage !== firstUsage.current) setShowUsage(true);
  }, [usage]);
  const [note, setNote] = useState("");
  const endRef = useRef<HTMLDivElement>(null);
  const on = session === "on" || session === "starting";
  const live = session === "on" && (standard ? mic.live : true);
  const muted = live && mic.muted;

  const last = items[items.length - 1];
  const waiting =
    on &&
    (phase === "thinking" ||
      phase === "acting" ||
      (last?.kind === "you" && last.final) ||
      (last?.kind === "kairo" && !last.done && !last.text));
  // a reply that never comes must not leave the dots bouncing for ever
  const [stale, setStale] = useState(false);
  useEffect(() => {
    setStale(false);
    if (!waiting) return;
    const t = setTimeout(() => setStale(true), 45000);
    return () => clearTimeout(t);
  }, [waiting, items.length]);
  const thinking = waiting && !stale;
  // a reply is on its way: the send button becomes Stop (not during a live call, where Esc would hang up)
  const replying = on && !(standard && mic.live) && (thinking || (last?.kind === "kairo" && !last.done));

  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "end", behavior: "smooth" });
  }, [items, thinking]);

  // "/" opens the command list read from the CLI itself (Standard mode)
  const palette = draft.startsWith("/") && standard && on;
  useEffect(() => {
    if (palette && slash === null) {
      setSlash([]);
      kairo.slashList().then(setSlash, (e) => setNote(String(e)));
    }
  }, [palette, slash]);
  const matches = useMemo(() => {
    const q = draft.slice(1).split(" ")[0].toLowerCase();
    return (slash ?? []).filter((c) => c.name.toLowerCase().includes(q) || c.description.toLowerCase().includes(q)).slice(0, 40);
  }, [draft, slash]);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    let t = draft.trim();
    if (!t) return;
    if (palette && matches[pick] && !t.includes(" ") && t !== matches[pick].name) t = matches[pick].name;
    p.onSend(t);
    setDraft("");
    setPick(0);
  };

  const keys = (e: KeyboardEvent<HTMLInputElement>) => {
    if (!palette || matches.length === 0) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setPick((i) => Math.min(i + 1, matches.length - 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setPick((i) => Math.max(i - 1, 0));
    } else if (e.key === "Tab") {
      e.preventDefault();
      setDraft(matches[pick].name + " ");
    } else if (e.key === "Escape") {
      setDraft("");
    }
  };

  const refreshUsage = () => {
    setShowUsage(true);
    kairo.usage().catch((e) => setNote(String(e)));
  };


  return (
    <div className="session">
      <div className="toolbar">
        {standard && on && (
          <button className={`tool-button${showTerm ? " is-on" : ""}`} onClick={() => setShowTerm((v) => !v)}>
            {showTerm ? "Hide terminal" : "Show terminal"}
          </button>
        )}
        <button className={`tool-button${showUsage ? " is-on" : ""}`} onClick={() => (showUsage ? setShowUsage(false) : refreshUsage())}>
          Usage
        </button>
        <button className="tool-button" onClick={() => kairo.showNumbers().then((t) => setNote(t.split("\n")[0]), (e) => setNote(String(e)))}>
          Numbers
        </button>
        <button className="tool-button" onClick={() => kairo.undo().then(setNote, (e) => setNote(String(e)))}>
          Undo
        </button>
        {on && (
          <button className="tool-button" onClick={p.onStopSession} title="End the session (closes the CLI)">
            End session
          </button>
        )}
        {items.length > 0 && (
          <button className="link-button" onClick={p.onClear}>
            Clear
          </button>
        )}
        {note && (
          <span className="muted small toolbar-note" onClick={() => setNote("")}>
            {note}
          </span>
        )}
      </div>

      {showUsage && (
        <section className="usage">
          <div className="usage-head">
            <h2 className="field-label">Usage limits</h2>
            <button className="tool-button" onClick={refreshUsage}>
              Refresh
            </button>
          </div>
          {usage === null ? (
            <p className="muted small">Reading…</p>
          ) : usage.length === 0 ? (
            <p className="muted small">The CLI returned no limits.</p>
          ) : (
            usage.map((b, i) => <UsageRow key={i} b={b} />)
          )}
        </section>
      )}

      <div className="thread" aria-live="polite">
        {showSteps && (
          <ul className="steps" aria-label="Starting the session">
            <li className="steps-title">{steps.some((x) => x.state === "fail") ? "Started with problems" : "Starting the session"}</li>
            {steps.map((x) => (
              <li key={x.id} className={`step step-${x.state}`}>
                {x.state === "run" ? <span className="spinner small" aria-hidden /> : <span className="step-icon" aria-hidden />}
                <span>
                  <span className="step-label">{x.label}</span>
                  {x.detail && <span className="step-detail">{x.detail}</span>}
                </span>
              </li>
            ))}
          </ul>
        )}
        {items.length === 0 ? (
          <div className="empty">
            <Logo on={on} busy={on} size={56} />
            <h1 className="empty-title">{on ? (standard ? (mic.live ? "Live call on" : "Connected to Antigravity CLI") : "Listening") : "What should Kairo do?"}</h1>
            <p className="empty-body muted">
              {on
                ? standard
                  ? "Standard mode: the CLI hears and answers you itself; its conversation shows here. Type / for its commands."
                  : mode === "fast"
                    ? "Fast mode: common commands run locally at once; the rest goes to the brain."
                    : "Kairo acts once you finish the sentence."
                : `Type a message to start, or press Live to talk (${shortcut}). Speech stays on this laptop and only runs while a session is on.`}
            </p>
            {!modelsOk && <p className="hint">Speech model files are missing from the models folder.</p>}
          </div>
        ) : (
          <>
            {items.map((it) => (
              <Row key={it.id} item={it} />
            ))}
            {thinking && !(last?.kind === "kairo" && !last.done && last.text) && (
              <div className="row row-kairo row-thinking" aria-label="Kairo is thinking">
                <span className="row-who">Kairo</span>
                <p className="bubble bubble-kairo">
                  <span className="dots">
                    <i />
                    <i />
                    <i />
                  </span>
                </p>
              </div>
            )}
            <div ref={endRef} />
          </>
        )}
      </div>

      {showTerm && <Terminal text={terminal} onClose={() => setShowTerm(false)} />}

      {asks.map((a) => (
        <div key={a.id} className={`ask ask-${a.kind}`} role="alertdialog" aria-label="Kairo is asking">
          <p className="ask-text">{a.say}</p>
          <p className="muted small">Say "yes" / "go ahead" / "haan", or "no".</p>
          <div className="ask-buttons">
            <button className="button button-primary" onClick={() => kairo.answer(a.id, true)}>
              Yes
            </button>
            <button className="button" onClick={() => kairo.answer(a.id, false)}>
              No
            </button>
          </div>
        </div>
      ))}

      {palette && (
        <ul className="palette" role="listbox">
          {slash !== null && slash.length === 0 && <li className="muted small">Reading the CLI's commands…</li>}
          {matches.map((c, i) => (
            <li
              key={c.name}
              role="option"
              aria-selected={i === pick}
              className={i === pick ? "is-picked" : ""}
              onMouseDown={(e) => {
                e.preventDefault();
                p.onSend(c.name);
                setDraft("");
              }}
            >
              <span className="palette-name">{c.name}</span>
              <span className="muted small">{c.description}</span>
            </li>
          ))}
        </ul>
      )}

      <div className="composer">
        <form className="composer-form" onSubmit={submit}>
          <input
            className="composer-input"
            value={draft}
            onChange={(e) => {
              setDraft(e.target.value);
              setPick(0);
            }}
            onKeyDown={keys}
            placeholder={on ? (standard ? "Message Kairo, or / for the CLI's commands…" : "Message Kairo…") : "Message Kairo to start a session…"}
            aria-label="Message Kairo"
          />
          {replying && !draft.trim() ? (
            <button type="button" className="send send-stop" onClick={p.onInterrupt} aria-label="Stop the reply" title="Stop">
              <span className="stop-square" aria-hidden />
            </button>
          ) : (
            <button type="submit" className="send" disabled={!draft.trim()} aria-label="Send" title="Send (Enter)">
              <SendIcon />
            </button>
          )}
        </form>
        {standard && live && (
          <button
            className={`duplex${p.duplex ? " is-on" : ""}`}
            onClick={() => p.onDuplex(!p.duplex)}
            aria-pressed={p.duplex}
            title={p.duplex ? "Full duplex on: you can talk while it speaks (types /voice duplex off)" : "Turn full duplex on (types /voice duplex on)"}
          >
            <span className="duplex-dot" aria-hidden />
            Duplex
          </button>
        )}
        {live && (
          <button className={`mute${muted ? " is-muted" : ""}`} onClick={p.onMic} aria-pressed={muted} aria-label={muted ? "Unmute" : "Mute"} title={standard ? "Mute / unmute (F6)" : "Mute / unmute"}>
            {muted ? <MicOffIcon /> : <MicIcon />}
          </button>
        )}
        <button
          className={`live${live ? " is-live" : ""}${session === "starting" ? " is-starting" : ""}`}
          onClick={p.onLive}
          disabled={session === "stopping"}
          aria-pressed={live}
          title={live ? (standard ? "Hang up the live call (Esc)" : "End the session") : `Talk to Kairo live (${shortcut})`}
          style={{ boxShadow: live && !muted ? `0 0 0 ${2 + Math.round(level * 10)}px rgba(95, 211, 138, 0.25)` : undefined }}
        >
          <WaveIcon />
          <span>{live ? "Live" : session === "starting" ? "Starting…" : "Live"}</span>
        </button>
      </div>
    </div>
  );
}

/** The hidden terminal's screen. Keys typed here go to the CLI as they are. */
function Terminal({ text, onClose }: { text: string; onClose: () => void }) {
  const screen = useRef<HTMLPreElement>(null);
  useEffect(() => {
    const el = screen.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [text]);
  const map: Record<string, string> = {
    Enter: "\r",
    Escape: "\x1b",
    Backspace: "\x08",
    Tab: "\t",
    ArrowUp: "\x1b[A",
    ArrowDown: "\x1b[B",
    ArrowRight: "\x1b[C",
    ArrowLeft: "\x1b[D",
    F5: "\x1b[15~",
    F6: "\x1b[17~",
    F7: "\x1b[18~",
  };
  const onKey = (e: KeyboardEvent<HTMLPreElement>) => {
    let k = map[e.key];
    if (!k && e.ctrlKey && e.key.length === 1) k = String.fromCharCode(e.key.toUpperCase().charCodeAt(0) - 64);
    if (!k && e.key.length === 1 && !e.ctrlKey && !e.altKey) k = e.key;
    if (k) {
      e.preventDefault();
      kairo.terminalKeys(k);
    }
  };
  return (
    <div className="term">
      <div className="term-bar">
        <span className="term-lights" aria-hidden>
          <button className="term-light term-red" onClick={onClose} title="Hide terminal" />
          <i className="term-light term-amber" />
          <i className="term-light term-green" />
        </span>
        <span className="term-title">agy — Antigravity CLI</span>
        <span className="term-hint">click and type: keys go to the CLI</span>
      </div>
      <pre ref={screen} className="term-screen" tabIndex={0} onKeyDown={onKey} aria-label="Antigravity CLI terminal (keys go to the CLI)">
        {(text || "").split("\n").map((line, i) => (
          <span key={i} className={termClass(line)}>
            {line}
            {"\n"}
          </span>
        ))}
        <span className="term-cursor" aria-hidden />
      </pre>
    </div>
  );
}

/** Colours a terminal line the way a shell theme would: prompts, tree branches, errors, the status line. */
function termClass(line: string): string {
  const t = line.trimStart();
  if (t.startsWith(">")) return "t-prompt";
  if (/^[└├│╰L]\s/.test(t)) return "t-branch";
  if (/error|failed|isn't available|not available|denied/i.test(t)) return "t-error";
  if (/^\?\s|for shortcuts|auto-approved|shift\+tab/i.test(t)) return "t-dim";
  if (/^[─━-]{6,}$/.test(t)) return "t-rule";
  return "";
}

/** Kairo's words arrive like tokens: a word at a time, quickly, then the rest at once if it is long. */
const typedDone = new Set<string>();
function Typed({ id, text, streaming }: { id: string; text: string; streaming: boolean }) {
  const words = useMemo(() => text.split(/(\s+)/), [text]);
  const [n, setN] = useState(() => (typedDone.has(id) ? Number.MAX_SAFE_INTEGER : 0));
  useEffect(() => {
    if (n >= words.length) {
      if (!streaming) typedDone.add(id);
      return;
    }
    // long answers speed up so nobody waits on the animation
    const step = words.length > 240 ? 8 : words.length > 80 ? 3 : 1;
    const t = setTimeout(() => setN((x) => Math.min(x + step, words.length)), 28);
    return () => clearTimeout(t);
  }, [n, words.length, streaming, id]);
  const shown = n >= words.length ? text : words.slice(0, n).join("");
  return (
    <>
      {shown}
      {(n < words.length || streaming) && <span className="caret" aria-hidden />}
    </>
  );
}

function Row({ item }: { item: Item }) {
  if (item.kind === "you") {
    const tail = item.final ? "" : item.text.slice(item.stable.length);
    return (
      <div className={`row row-you${item.final ? "" : " is-live"}`}>
        <p className="bubble bubble-you">
          {item.final ? item.text : item.stable}
          {!item.final && (
            <span className="tail">
              {item.stable ? " " : ""}
              {tail.trim() || "…"}
            </span>
          )}
        </p>
      </div>
    );
  }
  if (item.kind === "action") {
    return (
      <div className="row row-action">
        <span className="chip">{item.instant ? "local" : "tool"}</span>
        <span className="row-action-text">{item.text}</span>
        {item.instant && item.ms > 0 && <span className="muted small">{(item.ms / 1000).toFixed(1)} s</span>}
      </div>
    );
  }
  if (item.kind === "notice") {
    return (
      <div className="row row-notice">
        <span className="chip">done</span>
        <span className="row-action-text">{item.text}</span>
        {item.detail && <pre className="row-detail">{item.detail}</pre>}
      </div>
    );
  }
  if (item.kind === "panel") {
    return (
      <div className="row row-panel">
        <span className="chip">{item.cmd}</span>
        <pre className="row-detail">{item.text}</pre>
      </div>
    );
  }
  return (
    <div className={`row row-kairo${item.ok ? "" : " is-error"}`}>
      <span className="row-who">Kairo</span>
      <p className="bubble bubble-kairo">
        <Typed id={item.id} text={item.text || "…"} streaming={!item.done} />
      </p>
      {item.done && item.seconds !== undefined && <span className="row-time">{item.seconds.toFixed(1)} s</span>}
    </div>
  );
}

function SendIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d="M12 19V5" />
      <path d="M5 12l7-7 7 7" />
    </svg>
  );
}

function WaveIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden>
      <path d="M4 10v4M8 7v10M12 4v16M16 7v10M20 10v4" />
    </svg>
  );
}

function MicIcon() {
  return (
    <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0" />
      <path d="M12 17.5V21" />
    </svg>
  );
}

function MicOffIcon() {
  return (
    <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0" />
      <path d="M12 17.5V21" />
      <path d="M4 4l16 16" />
    </svg>
  );
}
