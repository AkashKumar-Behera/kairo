/** Kairo's mark: a ring whose colour slowly drifts; with the session on, rings ripple out of it,
 *  faster while Kairo is thinking or acting. */
export default function Logo({ on = false, busy = false, size = 18 }: { on?: boolean; busy?: boolean; size?: number }) {
  return (
    <span
      className={`logo${on ? " is-on" : ""}${busy ? " is-busy" : ""}`}
      style={{ width: size, height: size }}
      aria-hidden
    >
      {on && (
        <>
          <span className="logo-wave" />
          <span className="logo-wave logo-wave-2" />
        </>
      )}
      <span className="logo-ring" />
      <span className="logo-core" />
    </span>
  );
}
