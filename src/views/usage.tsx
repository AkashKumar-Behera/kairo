import type { UsageBar } from "../lib/kairo";

/** "Resets in 13h 27m", like the Antigravity app. */
export function resetsIn(iso?: string | null): string {
  if (!iso) return "";
  const ms = new Date(iso).getTime() - Date.now();
  if (!Number.isFinite(ms)) return "";
  if (ms <= 0) return "Resets now";
  const m = Math.round(ms / 60000);
  const d = Math.floor(m / 1440);
  const h = Math.floor((m % 1440) / 60);
  const min = m % 60;
  return `Resets in ${d > 0 ? `${d}d ${h}h` : h > 0 ? `${h}h ${min}m` : `${min}m`}`;
}

/** One usage row: how much is LEFT (what the Antigravity app shows), not how much was used. */
export function UsageRow({ b }: { b: UsageBar }) {
  const left = b.left_percent ?? (b.used_percent == null ? null : 100 - b.used_percent);
  const label = `${b.group} · ${b.name.replace(/ Remaining$/, "")}`;
  return (
    <div className="usage-row">
      <span>{label}</span>
      <span className="bar" aria-label={`${left ?? "?"}% left`}>
        <span className={`bar-fill${left != null && left <= 20 ? " is-high" : ""}`} style={{ width: `${left ?? 0}%` }} />
      </span>
      <span className="usage-num">{left == null ? "?" : `${left}% left`}</span>
      {b.resets && <span className="muted small usage-reset">{resetsIn(b.resets)}</span>}
    </div>
  );
}
