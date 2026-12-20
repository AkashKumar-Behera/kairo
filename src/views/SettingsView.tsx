import { useEffect, useState, type ReactNode } from "react";
import { kairo, type RemoteStatus, type SessionState, type Settings } from "../lib/kairo";

interface Props {
  settings: Settings;
  session: SessionState;
  adminHelper: boolean;
  diaryEntries: number;
  onChange: (s: Settings) => void;
}

const lines = (t: string) => t.split("\n").map((x) => x.trim()).filter(Boolean);

export default function SettingsView({ settings, session, adminHelper, diaryEntries, onChange }: Props) {
  const [admin, setAdmin] = useState(adminHelper ? "Installed and running." : "");
  const [mics, setMics] = useState<string[]>([]);
  useEffect(() => {
    kairo.mics().then(setMics, () => setMics([]));
  }, []);
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => onChange({ ...settings, [k]: v });
  const running = session !== "off";

  return (
    <div className="page settings">
      <header className="page-head">
        <h1 className="page-title">Settings</h1>
      </header>
      {running && <p className="notice">Mode, speech and microphone changes restart the session. Safety settings apply at once.</p>}

      <Field label="Mode">
        <div className="segmented" role="radiogroup" aria-label="Mode">
          {(["standard", "fast"] as const).map((m) => (
            <button key={m} role="radio" aria-checked={settings.mode === m} className={settings.mode === m ? "is-on" : ""} onClick={() => set("mode", m)}>
              {m === "standard" ? "Standard" : "Fast"}
            </button>
          ))}
        </div>
        <p className="help">
          {settings.mode === "standard"
            ? "The Antigravity CLI runs in a hidden terminal with live voice: it hears and speaks itself. Kairo mirrors the conversation, handles the stop word and Yes/No questions."
            : "Kairo's own speech recognition: common commands and learned phrases run locally at once; the rest goes to Helium."}
        </p>
      </Field>

      {settings.mode === "fast" && (
        <Field label="Early partials">
          <Toggle checked={settings.partials_to_brain} onChange={(v) => set("partials_to_brain", v)}>
            Also send one early partial to the brain while you are still speaking
          </Toggle>
          <p className="help">Can act sooner on longer commands, but each brain turn takes 2–3 s and turns run one after another.</p>
        </Field>
      )}

      <Field label="Microphone">
        <select className="select" value={settings.mic} onChange={(e) => set("mic", e.target.value)}>
          <option value="">Windows default</option>
          {mics.map((m) => (
            <option key={m} value={m}>
              {m}
            </option>
          ))}
        </select>
      </Field>

      <Field label="How you speak">
        <select className="select" value={settings.speech} onChange={(e) => set("speech", e.target.value as Settings["speech"])}>
          <option value="hinglish">Hinglish · Hindi + English in Roman letters (small model)</option>
          <option value="english">English only · fastest (base.en)</option>
          <option value="hindi">Hindi · Devanagari (small model)</option>
        </select>
        <p className="help">No automatic language guess: it turned short Hinglish commands into other languages.</p>
        <Toggle checked={settings.use_gpu} onChange={(v) => set("use_gpu", v)}>
          Use the GPU for speech
        </Toggle>
      </Field>

      <Field label="Parallel work">
        <Toggle checked={settings.parallel_agents} onChange={(v) => set("parallel_agents", v)}>
          Use the other signed-in accounts at the same time (Fast mode)
        </Toggle>
        <p className="help">"Find my resume aur cricket score batao": independent parts go to different accounts' agents. Steps that use the screen stay in order.</p>
      </Field>

      <Field label="Show mode">
        <Toggle checked={settings.show_mode} onChange={(v) => set("show_mode", v)}>
          Show Kairo's cursor moving to each button before pressing it
        </Toggle>
        <p className="help">About half a second slower per step. Your own mouse is not moved.</p>
        <Toggle checked={settings.work_glow} onChange={(v) => set("work_glow", v)}>
          Glow round the screen while Kairo is working
        </Toggle>
        <p className="help">A coloured frame, like a browser agent's, so you can see when Kairo is using the screen.</p>
        <select className="select" value={settings.work_display} onChange={(e) => set("work_display", e.target.value as Settings["work_display"])}>
          <option value="main">Open apps on the main display</option>
          <option value="second">Open apps on the second display (if one is connected)</option>
        </select>
        <p className="help">With a second or virtual display, Kairo works there and your laptop screen stays yours.</p>
      </Field>

      <Field label="Remote (iPad, Mac, browser)">
        <Toggle checked={settings.remote} onChange={(v) => set("remote", v)}>
          Use Kairo and see this screen from your other devices
        </Toggle>
        <RemotePanel on={settings.remote} />
      </Field>

      <Field label="Reply language">
        <select className="select" value={settings.reply_language} onChange={(e) => set("reply_language", e.target.value as Settings["reply_language"])}>
          <option value="hinglish">Hinglish · Hindi + English in Roman letters</option>
          <option value="english">English</option>
          <option value="hindi">Hindi · Devanagari</option>
        </select>
        <p className="help">How Kairo and Antigravity answer you, typed and spoken.</p>
      </Field>

      <Field label="Voice (Standard)">
        <select className="select" value={settings.voice_speaker} onChange={(e) => set("voice_speaker", e.target.value)}>
          {VOICES.map((v) => (
            <option key={v} value={v}>
              {v || "Antigravity default"}
            </option>
          ))}
        </select>
        <p className="help">Takes effect at the next voice call. The mic button starts agy's live call (/voice) with this voice.</p>
      </Field>

      <Field label="Stop word">
        <textarea className="text-input" rows={3} value={settings.stop_words.join("\n")} onChange={(e) => set("stop_words", lines(e.target.value))} spellCheck={false} />
        <p className="help">One per line. Saying any of these stops every action at once and answers open questions with no.</p>
      </Field>

      <Field label="Deleting files">
        <Toggle checked={settings.allow_delete} onChange={(v) => set("allow_delete", v)}>
          Kairo may delete files (it always says what and asks first)
        </Toggle>
        <p className="help">Deleted files go to the Recycle Bin unless you say "permanently". After you confirm once, deletes to the Recycle Bin inside that folder no longer ask.</p>
        {settings.delete_allow.length > 0 && (
          <ul className="allow-list">
            {settings.delete_allow.map((f) => (
              <li key={f}>
                <code>{f}</code>
                <button className="link-button" onClick={() => set("delete_allow", settings.delete_allow.filter((x) => x !== f))}>
                  Remove
                </button>
              </li>
            ))}
          </ul>
        )}
      </Field>

      <Field label="Admin helper">
        <p className="help">
          Lets Kairo install or update software (winget, by exact package id) without a Windows prompt each time. Kairo still says what it will do and asks you,
          unless the package id is on the list below. Installing the helper shows one Windows prompt.
        </p>
        <div className="row-buttons">
          <button
            className="button"
            onClick={() => {
              setAdmin("Waiting for the Windows prompt…");
              kairo.installAdmin().then(setAdmin, (e) => setAdmin(String(e)));
            }}
          >
            {adminHelper ? "Reinstall admin helper" : "Install admin helper"}
          </button>
          {admin && <span className="muted small">{admin}</span>}
        </div>
        <textarea className="text-input" rows={2} placeholder="Package ids that need no question, one per line (e.g. Google.Chrome)" value={settings.admin_allow.join("\n")} onChange={(e) => set("admin_allow", lines(e.target.value))} spellCheck={false} />
      </Field>

      <Field label="Coding tasks">
        <select className="select" value={settings.coding_tool} onChange={(e) => set("coding_tool", e.target.value as Settings["coding_tool"])}>
          <option value="claude">Claude Code</option>
          <option value="antigravity">Antigravity CLI</option>
        </select>
        <p className="help">Kairo opens a terminal in the project folder and runs this with your words, then tells you when it is done.</p>
      </Field>

      <Field label="Browser">
        <select className="select" value={settings.browser} onChange={(e) => set("browser", e.target.value as Settings["browser"])}>
          <option value="extension">Your open Chrome / Brave (Playwright extension)</option>
          <option value="cdp">Chrome with remote debugging on port 9222 (fallback)</option>
        </select>
      </Field>

      <Field label="Status bubble">
        <Toggle checked={settings.bubble} onChange={(v) => set("bubble", v)}>
          Show a small bubble with what Kairo is doing while the window is minimised
        </Toggle>
        <p className="help">Clicks pass through it, and screenshots never include it.</p>
      </Field>

      <Field label="Learning diary">
        <p className="help">{diaryEntries} learned phrases. Say "error" right after a wrong action and Kairo fixes it and replaces the entry.</p>
      </Field>

      <Field label="Kairo folder">
        <input className="text-input" value={settings.workspace} onChange={(e) => set("workspace", e.target.value)} spellCheck={false} />
        <p className="help">Holds AGENTS.md, skills, memory and the models folder. The brain runs here.</p>
      </Field>
    </div>
  );
}

/** Links for Kairo Remote. Only devices on your Tailscale network can open them, and only with the token in the link. */
function RemotePanel({ on }: { on: boolean }) {
  const [st, setSt] = useState<RemoteStatus | null>(null);
  const [copied, setCopied] = useState("");
  useEffect(() => {
    let live = true;
    const tick = () => kairo.remoteStatus().then((s) => live && setSt(s));
    tick();
    const t = setInterval(tick, 3000);
    return () => { live = false; clearInterval(t); };
  }, [on]);
  if (!on) {
    return <p className="help">Kairo serves a page with your chat and this laptop's live screen. Open it in Safari on the iPad or a browser on the Mac. Needs Tailscale on both devices.</p>;
  }
  if (!st) return null;
  const ts = st.links.filter((l) => !l.includes("127.0.0.1"));
  const copy = (l: string) => navigator.clipboard.writeText(l).then(() => { setCopied(l); setTimeout(() => setCopied(""), 1500); });
  return (
    <div className="remote">
      {!st.on && <p className="help">Starting…</p>}
      {st.on && st.tailscale.length === 0 && <p className="help">Tailscale is not running on this laptop, so only this laptop can open the page. Start Tailscale, then switch Remote off and on.</p>}
      {ts.map((l) => (
        <div className="remote-link" key={l}>
          <code>{l.replace(/#t=.*/, "#t=•••")}</code>
          <button className="button" onClick={() => copy(l)}>{copied === l ? "Copied" : "Copy link"}</button>
        </div>
      ))}
      {st.on && <p className="help">{st.viewers ? `${st.viewers} device${st.viewers > 1 ? "s" : ""} connected.` : "No device connected."} Treat the link like a password: it can control this laptop.</p>}
      {st.on && <button className="button" onClick={() => kairo.remoteNewLink().then(setSt)}>New link (old links stop working)</button>}
    </div>
  );
}

/** agy 1.6's live voices (`/voice speaker <name>`). */
const VOICES = ["", "Arlo", "Cleo", "Cora", "Fola", "Gero", "Lora"];

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section className="field">
      <h2 className="field-label">{label}</h2>
      <div className="field-body">{children}</div>
    </section>
  );
}

function Toggle({ checked, onChange, children }: { checked: boolean; onChange: (v: boolean) => void; children: ReactNode }) {
  return (
    <label className="toggle">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span className="toggle-track" aria-hidden />
      <span>{children}</span>
    </label>
  );
}
