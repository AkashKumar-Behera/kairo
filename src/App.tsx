import { useEffect, useState } from "react";
import { getStatus, type Status } from "./lib/kairo";

type View = "session" | "activity" | "settings";

const NAV: { id: View; label: string }[] = [
  { id: "session", label: "Session" },
  { id: "activity", label: "Activity" },
  { id: "settings", label: "Settings" },
];

export default function App() {
  const [view, setView] = useState<View>("session");
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getStatus().then(setStatus, (e) => setError(String(e)));
  }, []);

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand">
          <span className="brand-mark" aria-hidden />
          <span className="brand-name">Kairo</span>
        </div>
        <nav className="nav">
          {NAV.map((n) => (
            <button
              key={n.id}
              className={`nav-item${view === n.id ? " is-active" : ""}`}
              onClick={() => setView(n.id)}
            >
              {n.label}
            </button>
          ))}
        </nav>
        <div className="sidebar-foot">
          <span className="muted">v{status?.version ?? "…"}</span>
        </div>
      </aside>

      <main className="main">
        <section className="stage">
          {view === "session" && <SessionEmpty />}
          {view === "activity" && <Placeholder title="Activity" body="What Kairo did, step by step, will show here." />}
          {view === "settings" && <Placeholder title="Settings" body="Mode, microphone, models and folders arrive in Phase 2." />}
        </section>

        <footer className="statusbar">
          <span className={`dot ${status?.session === "on" ? "dot-on" : "dot-off"}`} aria-hidden />
          <span>{error ? `Could not reach the app core: ${error}` : statusLine(status)}</span>
          <span className="statusbar-right muted">
            {status ? `${status.mode === "fast" ? "Fast" : "Standard"} · ${status.brain_model}` : ""}
          </span>
        </footer>
      </main>
    </div>
  );
}

function statusLine(s: Status | null): string {
  if (!s) return "Starting…";
  if (s.session === "off") return "Session off · nothing is listening or running";
  if (s.session === "starting") return "Starting session…";
  return "Listening";
}

function SessionEmpty() {
  return (
    <div className="empty">
      <button className="mic" disabled aria-label="Microphone (arrives in Phase 2)" title="Voice arrives in Phase 2">
        <MicIcon />
      </button>
      <h1 className="empty-title">Kairo is off</h1>
      <p className="empty-body muted">
        Start a session to talk. Speech and vision stay on this laptop and only run while a session is on.
      </p>
      <p className="hint">Voice arrives in Phase 2.</p>
    </div>
  );
}

function Placeholder({ title, body }: { title: string; body: string }) {
  return (
    <div className="empty">
      <h1 className="empty-title">{title}</h1>
      <p className="empty-body muted">{body}</p>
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
