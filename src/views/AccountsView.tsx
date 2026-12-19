import { useCallback, useEffect, useState } from "react";
import { kairo, type AccountStatus, type SessionState, type Settings, type UsageBar } from "../lib/kairo";
import { UsageRow } from "./usage";

interface Props {
  session: SessionState;
  onSettings: (s: Settings) => void;
}


/** The last list and usage, kept while the tab is closed: reopening shows them at once and refreshes in the background. */
let cached: AccountStatus[] | null = null;
let cachedUsage: Record<string, UsageBar[]> = {};

export default function AccountsView({ session, onSettings }: Props) {
  const [list, setListState] = useState<AccountStatus[] | null>(cached);
  const setList = useCallback((l: AccountStatus[] | null) => {
    cached = l;
    setListState(l);
  }, []);
  const [busy, setBusy] = useState(false);
  const [usage, setUsageState] = useState<Record<string, UsageBar[]>>(cachedUsage);
  const [loading, setLoading] = useState<Record<string, boolean>>({});
  const setUsage = useCallback((id: string, bars: UsageBar[]) => {
    cachedUsage = { ...cachedUsage, [id]: bars };
    setUsageState(cachedUsage);
  }, []);
  /** Usage takes ~8 s per account (agy starts its server for it), so it loads after the list, all accounts at once. */
  const loadUsage = useCallback(
    (l: AccountStatus[]) => {
      for (const a of l.filter((x) => x.signed_in)) {
        setLoading((m) => ({ ...m, [a.id]: true }));
        kairo
          .accountUsage(a.id)
          .then((b) => setUsage(a.id, b), () => {})
          .finally(() => setLoading((m) => ({ ...m, [a.id]: false })));
      }
    },
    [setUsage],
  );
  const [label, setLabel] = useState("");
  const [note, setNote] = useState("");

  const refresh = useCallback(async () => {
    setBusy(true);
    try {
      const l = await kairo.accounts();
      setList(l);
      loadUsage(l);
    } catch (e) {
      setNote(String(e));
    } finally {
      setBusy(false);
    }
  }, [setList, loadUsage]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  const act = async (f: () => Promise<Settings | void>, after?: string, recheck = true) => {
    try {
      const s = await f();
      if (s) onSettings(s);
      if (after) setNote(after);
      if (recheck) refresh();
    } catch (e) {
      setNote(String(e));
    }
  };

  /** "Use this" changes only which account is in use: mark it at once, no agy calls needed. */
  const use = (id: string, label: string) => {
    if (list) setList(list.map((a) => ({ ...a, active: a.id === id })));
    act(() => kairo.accountUse(id), `Kairo will use ${label}.`, false);
  };

  return (
    <div className="page accounts">
      <header className="page-head">
        <h1 className="page-title">Accounts</h1>
        <button className="button" onClick={refresh} disabled={busy}>
          {busy ? "Checking…" : "Refresh"}
        </button>
      </header>
      <p className="help">
        Each Antigravity account has its own folder and its own sign-in inside Kairo, so one Windows login can hold several
        Google accounts, and signing in or out in the Antigravity app or a terminal never signs Kairo out. Kairo's brain and
        Standard mode use the account marked <b>In use</b>. You sign in yourself in your browser; Kairo never sees the password.
      </p>
      {session !== "off" && <p className="notice">Switching the account applies the next time the session starts.</p>}
      {note && (
        <p className="notice" onClick={() => setNote("")}>
          {note}
        </p>
      )}

      {list === null && <p className="muted">Checking accounts…</p>}
      {list !== null && busy && <p className="muted small">Updating…</p>}
      {list?.map((a) => (
        <section key={a.id} className={`account${a.active ? " is-active" : ""}`}>
          <div className="account-head">
            <span className={`dot ${a.signed_in ? "dot-listening" : "dot-error"}`} aria-hidden />
            <span className="account-name">{a.label}</span>
            <span className="muted small">{a.signed_in ? "Signed in" : "Not signed in"}</span>
            {a.active && <span className="chip">In use</span>}
            <span className="account-actions">
              {!a.active && a.signed_in && (
                <button className="button" onClick={() => use(a.id, a.label)}>
                  Use this
                </button>
              )}
              <button className="button" onClick={() => act(() => kairo.accountSignIn(a.id), "Sign in in the window that opened, then press Refresh.")}>
                {a.signed_in ? "Sign in again" : "Sign in"}
              </button>
              {a.id !== "main" && (
                <>
                  <button
                    className="button"
                    onClick={() => {
                      const n = window.prompt("Name for this account", a.label);
                      if (n && n.trim()) {
                        if (list) setList(list.map((x) => (x.id === a.id ? { ...x, label: n.trim() } : x)));
                        act(() => kairo.accountRename(a.id, n), undefined, false);
                      }
                    }}
                  >
                    Rename
                  </button>
                  <button
                    className="button"
                    onClick={() => {
                      if (window.confirm(`Remove "${a.label}"? It is signed out and its folder in Kairo is deleted.`)) act(() => kairo.accountRemove(a.id));
                    }}
                  >
                    Remove
                  </button>
                </>
              )}
            </span>
          </div>
          {a.error && <p className="muted small">{a.error}</p>}
          {a.signed_in && loading[a.id] && !(usage[a.id]?.length) && <p className="muted small">Loading usage…</p>}
          {a.signed_in && (usage[a.id]?.length ?? 0) > 0 && (
            <div className="usage">
              {usage[a.id].map((b, i) => (
                <UsageRow key={i} b={b} />
              ))}
            </div>
          )}
        </section>
      ))}

      <section className="account account-new">
        <div className="account-head">
          <span className="account-name">Connect another account</span>
        </div>
        <div className="account-connect">
          <input className="input" placeholder="Name (e.g. Account 2 or its email)" value={label} onChange={(e) => setLabel(e.target.value)} />
          <button
            className="button"
            onClick={() =>
              act(async () => {
                const s = await kairo.accountConnect(label);
                setLabel("");
                return s;
              }, "A sign-in window opened: sign in with the Google account you want, then press Refresh.")
            }
          >
            Connect
          </button>
        </div>
        <p className="help">Kairo makes the account's folder and opens a window running <code>agy login</code>. Sign in there in your browser.</p>
      </section>
    </div>
  );
}
