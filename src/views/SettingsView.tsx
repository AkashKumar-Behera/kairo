import { useEffect, useState, type ReactNode } from "react";
import { kairo, type SessionState, type Settings } from "../lib/kairo";

interface Props {
  settings: Settings;
  session: SessionState;
  onChange: (s: Settings) => void;
}

export default function SettingsView({ settings, session, onChange }: Props) {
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
      {running && <p className="notice">Mode changes apply now. Everything else applies when the next session starts.</p>}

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
            ? "Kairo waits until you finish the sentence (0.8 s of silence), then the brain acts."
            : "Partial speech is checked while you talk: app and site names open at once, and the brain gets the sentence after 0.45 s of silence."}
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

      <Field label="Speech model">
        <select className="select" value={settings.speech_model} onChange={(e) => set("speech_model", e.target.value as Settings["speech_model"])}>
          <option value="english">English · fastest (base.en, 60 MB)</option>
          <option value="multilingual">Hindi + English (small, 190 MB)</option>
        </select>
        {settings.speech_model === "multilingual" && (
          <select className="select" value={settings.language} onChange={(e) => set("language", e.target.value as Settings["language"])}>
            <option value="auto">Detect language</option>
            <option value="en">English</option>
            <option value="hi">Hindi</option>
          </select>
        )}
        <Toggle checked={settings.use_gpu} onChange={(v) => set("use_gpu", v)}>
          Use the GPU for speech
        </Toggle>
      </Field>

      <Field label="Kairo folder">
        <input className="text-input" value={settings.workspace} onChange={(e) => set("workspace", e.target.value)} spellCheck={false} />
        <p className="help">Holds AGENTS.md, skills, memory and the models folder. The brain runs here.</p>
      </Field>
    </div>
  );
}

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
