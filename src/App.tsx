import { useCallback, useEffect, useState } from "react";
import { kairo, type Phase, type SessionState, type Settings, type Status, type Step, type UsageBar } from "./lib/kairo";
import { applyEvent, type Item, type LogLine } from "./lib/thread";
import SessionView from "./views/SessionView";
import Logo from "./views/Logo";
import AccountsView from "./views/AccountsView";
import ActivityView from "./views/ActivityView";
import SettingsView from "./views/SettingsView";

type View = "session" | "accounts" | "activity" | "settings";

const NAV: { id: View; label: string }[] = [
  { id: "session", label: "Session" },
  { id: "accounts", label: "Accounts" },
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
  const [asks, setAsks] = useState<{ id: number; kind: string; say: string }[]>([]);
  const [mic, setMic] = useState({ live: false, muted: false });
  const [terminal, setTerminal] = useState("");
  const [usage, setUsage] = useState<UsageBar[] | null>(null);
  const [steps, setSteps] = useState<Step[]>([]);

  useEffect(() => {
    // The app core registers its state at the end of start-up; the window can ask before that ("state not managed").
    // Ask again for a few seconds before showing an error.
    let alive = true;
    const ask = (tries: number) =>
      kairo.status().then(
        (s) => {
          if (!alive) return;
          setError(null);
          setStatus(s);
          setSession(s.session);
          setPhase(s.phase);
          setLine(s.text);
        },
        (e) => {
          if (!alive) return;
          if (tries > 0) setTimeout(() => ask(tries - 1), 300);
          else setError(String(e));
        },
      );
    ask(40);
    let logId = 0;
    const off = kairo.onEvent((e) => {
      switch (e.type) {
        case "session":
          setSession(e.state);
          if (e.state === "starting")
            setSteps([
              { id: "account", label: "Account", state: "wait", detail: "" },
              { id: "agent", label: "Agent", state: "wait", detail: "" },
              { id: "apps", label: "Installed apps", state: "wait", detail: "" },
              { id: "mic", label: "Microphone", state: "wait", detail: "" },
            ]);
          if (e.state === "off") setSteps([]);
          if (e.state === "off") {
            setLevel(0);
            setAsks([]);
          }
          if (e.state === "on") kairo.status().then(setStatus, () => {});
          break;
        case "status":
          setPhase(e.phase);
          setLine(e.text);
          break;
        case "level":
          setLevel(e.value);
          break;
        case "ask":
          setAsks((a) => [...a, { id: e.id, kind: e.kind, say: e.say }]);
          break;
        case "ask_done":
          setAsks((a) => a.filter((x) => x.id !== e.id));
          break;
        case "mic":
          setMic({ live: e.live, muted: e.muted });
          break;
        case "terminal":
          setTerminal(e.text);
          break;
        case "step":
          setSteps((l) => {
            const next = { id: e.id, label: e.label, state: e.state, detail: e.detail };
            return l.some((x) => x.id === e.id) ? l.map((x) => (x.id === e.id ? next : x)) : [...l, next];
          });
          break;
        case "usage":
          setUsage(e.bars);
          break;
        case "settings":
          setStatus((st) => (st ? { ...st, settings: e.settings } : st));
          break;
        case "log":
          setLogs((l) => [...l.slice(-499), { id: ++logId, at: new Date(), level: e.level, text: e.text }]);
          break;
        default:
          setItems((it) => applyEvent(it, e));
      }
    });
    return () => {
      alive = false;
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
      {!status && !error && (
        <div className="boot" role="status" aria-live="polite">
          <div className="boot-card">
            <span className="spinner" aria-hidden />
            <p className="boot-title">Starting Kairo</p>
            <p className="muted small">Connecting to the app core…</p>
          </div>
        </div>
      )}
      <aside className="sidebar">
        <div className="brand">
          <Logo on={session === "on"} busy={phase === "thinking" || phase === "acting"} />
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
              standard={status?.standard ?? mode === "standard"}
              asks={asks}
              mic={mic}
              terminal={terminal}
              usage={usage}
              steps={steps}
              phase={phase}
              onMic={() => kairo.mic()}
              onEnd={() => kairo.end()}
              onLive={() => kairo.live()}
              duplex={status?.settings.voice_duplex ?? false}
              onDuplex={(on) => {
                if (status) saveSettings({ ...status.settings, voice_duplex: on });
                kairo.runSlash(`/voice duplex ${on ? "on" : "off"}`).catch(() => {});
              }}
              onInterrupt={() => kairo.interrupt()}
              onStopSession={() => kairo.stop()}
              onSend={send}
              onClear={() => setItems([])}
            />
          )}
          {view === "accounts" && (
            <AccountsView session={session} onSettings={(s) => setStatus((st) => (st ? { ...st, settings: s } : st))} />
          )}
          {view === "activity" && <ActivityView logs={logs} onClear={() => setLogs([])} />}
          {view === "settings" && status && (
            <SettingsView settings={status.settings} session={session} adminHelper={status.admin_helper} diaryEntries={status.diary_entries} onChange={saveSettings} />
          )}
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
