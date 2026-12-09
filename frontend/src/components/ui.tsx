import { useEffect, type ButtonHTMLAttributes, type ReactNode } from "react";

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  pending?: boolean;
  variant?: "primary" | "secondary" | "danger";
  size?: "md" | "lg";
};

export function Button({ pending, variant = "primary", size = "md", className = "", children, disabled, ...rest }: ButtonProps) {
  return (
    <button
      className={`btn btn-${variant} btn-${size} ${className}`}
      disabled={disabled || pending}
      aria-busy={pending}
      {...rest}
    >
      {pending ? <span className="spinner" aria-hidden /> : null}
      {children}
    </button>
  );
}

/** A dismissable error banner that clears itself after a few seconds. */
export function ErrorToast({ message, onClose }: { message: string | null; onClose: () => void }) {
  useEffect(() => {
    if (!message) return;
    const t = setTimeout(onClose, 5000);
    return () => clearTimeout(t);
  }, [message, onClose]);
  if (!message) return null;
  return (
    <div className="toast" role="alert" onClick={onClose}>
      {message}
    </div>
  );
}

export function ConnectionDot({ connected }: { connected: boolean }) {
  return (
    <span className={`conn ${connected ? "conn-on" : "conn-off"}`} title={connected ? "Live" : "Reconnecting…"}>
      {connected ? "live" : "reconnecting…"}
    </span>
  );
}

export function Centered({ children }: { children: ReactNode }) {
  return <div className="centered">{children}</div>;
}

export function Loading({ label = "Connecting…" }: { label?: string }) {
  return (
    <Centered>
      <span className="spinner spinner-lg" aria-hidden />
      <p className="muted">{label}</p>
    </Centered>
  );
}

/**
 * A prompt's text. Prompts may italicise titles with `<i>…</i>`; those tags
 * become `<em>` and any other markup is shown as plain text.
 */
export function PromptText({ text }: { text: string }) {
  return (
    <>
      {text.split(/<i>(.*?)<\/i>/g).map((part, i) => (i % 2 === 1 ? <em key={i}>{part}</em> : part))}
    </>
  );
}
