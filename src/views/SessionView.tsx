import { useEffect, useRef, useState, type FormEvent } from "react";
import type { Mode, SessionState } from "../lib/kairo";
import type { Item } from "../lib/thread";

interface Props {
  session: SessionState;
  level: number;
  items: Item[];
  mode: Mode;
  shortcut: string;
  modelsOk: boolean;
  onToggle: () => void;
  onSend: (text: string) => void;
  onClear: () => void;
}

export default function SessionView({ session, level, items, mode, shortcut, modelsOk, onToggle, onSend, onClear }: Props) {
  const [draft, setDraft] = useState("");
  const endRef = useRef<HTMLDivElement>(null);
  const on = session === "on" || session === "starting";

  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "end" });
  }, [items]);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const t = draft.trim();
    if (!t) return;
    onSend(t);
    setDraft("");
  };

  return (
    <div className="session">
      <div className="thread" aria-live="polite">
        {items.length === 0 ? (
          <div className="empty">
            <h1 className="empty-title">{on ? "Listening" : "Kairo is off"}</h1>
            <p className="empty-body muted">
              {on
                ? mode === "fast"
                  ? "Fast mode: app and site names open while you are still speaking."
                  : "Standard mode: Kairo acts once you finish the sentence."
                : `Start a session with the mic or ${shortcut}. Speech stays on this laptop and only runs while a session is on.`}
            </p>
            {!modelsOk && <p className="hint">Speech model files are missing from the models folder.</p>}
          </div>
        ) : (
          <>
            <div className="thread-head">
              <button className="link-button" onClick={onClear}>
                Clear
              </button>
            </div>
            {items.map((it) => (
              <Row key={it.id} item={it} />
            ))}
            <div ref={endRef} />
          </>
        )}
      </div>

      <div className="composer">
        <button
          className={`mic mic-${session}`}
          onClick={onToggle}
          disabled={session === "stopping"}
          aria-pressed={on}
          aria-label={on ? "Stop session" : "Start session"}
          title={on ? `Stop session (${shortcut})` : `Start session (${shortcut})`}
          style={{ boxShadow: session === "on" ? `0 0 0 ${2 + Math.round(level * 10)}px var(--ring)` : undefined }}
        >
          <MicIcon />
        </button>
        <form className="composer-form" onSubmit={submit}>
          <input
            className="composer-input"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            placeholder={on ? "Or type a command…" : "Start a session to type or talk"}
            disabled={!on}
            aria-label="Type a command"
          />
        </form>
      </div>
    </div>
  );
}

function Row({ item }: { item: Item }) {
  if (item.kind === "you") {
    const tail = item.final ? "" : item.text.slice(item.stable.length);
    return (
      <div className={`row row-you${item.final ? "" : " is-live"}`}>
        <span className="row-who">You</span>
        <p className="row-text">
          {item.final ? item.text : item.stable}
          {!item.final && <span className="tail">{item.stable ? " " : ""}{tail.trim() || "…"}</span>}
        </p>
      </div>
    );
  }
  if (item.kind === "action") {
    return (
      <div className="row row-action">
        <span className="chip">{item.instant ? "instant" : "tool"}</span>
        <span className="row-action-text">{item.text}</span>
        {item.instant && item.ms > 0 && <span className="muted small">{(item.ms / 1000).toFixed(1)} s after you started speaking</span>}
      </div>
    );
  }
  return (
    <div className={`row row-kairo${item.ok ? "" : " is-error"}`}>
      <span className="row-who">Kairo</span>
      <p className="row-text">{item.text || "…"}</p>
      {item.done && item.seconds !== undefined && <span className="muted small">{item.seconds.toFixed(1)} s</span>}
    </div>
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
