import { useCallback, useEffect, useState } from "react";
import { kairo, type Phase, type SessionState, type Settings, type Status } from "./lib/kairo";
import { applyEvent, type Item, type LogLine } from "./lib/thread";
import SessionView from "./views/SessionView";
import ActivityView from "./views/ActivityView";
import SettingsView from "./views/SettingsView";

type View = "session" | "activity" | "settings";

const NAV: { id: View; label: string }[] = [
  { id: "session", label: "Session" },
  { id: "activity", label: "Activity" },
  { id: "settings", label: "Settings" },
];

export default function App() {
  const [view, setView] = useState<View>("session");
  const [status, setStatus] = useState<Status | null>(null);
  const [session, setSession] = useState<SessionState>("off");
  const [phase, setPhase] = useState<Phase>("idle");
  const [line, setLine] = useState("Starting…");
  const [level, setLevel] = useState(0);
  const [items, setItems] = useState<Item[]>([]);
  const [logs, setLogs] = useState<LogLine[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    kairo.status().then(
      (s) => {
        setStatus(s);
        setSession(s.session);
        setPhase(s.phase);
        setLine(s.text);
      },
      (e) => setError(String(e)),
    );
    let logId = 0;
    const off = kairo.onEvent((e) => {
      switch (e.type) {
        case "session":
          setSession(e.state);
          if (e.state === "off") setLevel(0);
          break;
        case "status":
          setPhase(e.phase);
          setLine(e.text);
          break;
        case "level":
          setLevel(e.value);
          break;
        case "log":
          setLogs((l) => [...l.slice(-499), { id: ++logId, at: new Date(), level: e.level, text: e.text }]);
          break;
        default:
          setItems((it) => applyEvent(it, e));
      }
    });
    return () => {
      off.then((f) => f());
    };
  }, []);

  const saveSettings = useCallback(async (s: Settings) => {
    setStatus((st) => (st ? { ...st, settings: s } : st));
    await kairo.saveSettings(s);
  }, []);

  const send = useCallback(async (text: string) => {
    try {
      await kairo.send(text);
    } catch (e) {
      setLine(String(e));
      setPhase("error");
    }
  }, []);

  const mode = status?.settings.mode ?? "standard";

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand">
          <span className={`brand-mark${session === "on" ? " is-on" : ""}`} aria-hidden />
          <span className="brand-name">Kairo</span>
        </div>
        <nav className="nav">
          {NAV.map((n) => (
            <button key={n.id} className={`nav-item${view === n.id ? " is-active" : ""}`} onClick={() => setView(n.id)}>
              {n.label}
              {n.id === "activity" && logs.some((l) => l.level === "error") && <span className="nav-flag" aria-label="has errors" />}
            </button>
          ))}
        </nav>
        <div className="sidebar-foot">
          <span className="muted">v{status?.version ?? "…"}</span>
        </div>
      </aside>

      <main className="main">
        <section className="stage">
          {view === "session" && (
            <SessionView
              session={session}
              level={level}
              items={items}
              mode={mode}
              shortcut={status?.shortcut ?? ""}
              modelsOk={status?.models_ok ?? true}
              onToggle={() => kairo.toggle()}
              onSend={send}
              onClear={() => setItems([])}
            />
          )}
          {view === "activity" && <ActivityView logs={logs} onClear={() => setLogs([])} />}
          {view === "settings" && status && <SettingsView settings={status.settings} session={session} onChange={saveSettings} />}
        </section>

        <footer className="statusbar">
          <span className={`dot dot-${error ? "error" : phase}`} aria-hidden />
          <span className="statusbar-text">{error ? `Could not reach the app core: ${error}` : line}</span>
          <span className="statusbar-right muted">
            {status ? `${mode === "fast" ? "Fast" : "Standard"} · ${status.brain_model} · ${status.shortcut}` : ""}
          </span>
        </footer>
      </main>
    </div>
  );
}
