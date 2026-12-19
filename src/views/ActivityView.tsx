import type { LogLine } from "../lib/thread";

export default function ActivityView({ logs, onClear }: { logs: LogLine[]; onClear: () => void }) {
  return (
    <div className="page">
      <header className="page-head">
        <h1 className="page-title">Activity</h1>
        {logs.length > 0 && (
          <button className="link-button" onClick={onClear}>
            Clear
          </button>
        )}
      </header>
      {logs.length === 0 ? (
        <p className="muted">Nothing yet. Session steps, warnings and errors show here.</p>
      ) : (
        <ol className="log">
          {logs
            .slice()
            .reverse()
            .map((l) => (
              <li key={l.id} className={`log-line log-${l.level}`}>
                <time className="log-time">{l.at.toLocaleTimeString()}</time>
                <span className="log-text">{l.text}</span>
              </li>
            ))}
        </ol>
      )}
    </div>
  );
}
