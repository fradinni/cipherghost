import { createContext, useContext, useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Icon } from "./Icons";

// Square flags only; each file is emitted as its own asset (see vite.config.ts).
const FLAGS = import.meta.glob<string>("/node_modules/flag-icons/flags/1x1/??.svg", {
  base: "/node_modules/flag-icons/flags/1x1/",
  query: "?url",
  import: "default",
  eager: true,
});

/** Round country flag. */
export function Flag({ code, size = 32 }: { code?: string | null; size?: number }) {
  const cc = (code || "").toLowerCase();
  const url = /^[a-z]{2}$/.test(cc) ? FLAGS[`./${cc === "uk" ? "gb" : cc}.svg`] : undefined;
  if (!url) return <span className="flag flag-empty" style={{ width: size, height: size }} aria-hidden="true" />;
  return <img className="flag" src={url} width={size} height={size} alt="" aria-hidden="true" draggable={false} />;
}

/** Ids of the visible label and description of the setting row a control sits in. */
export const FieldLabel = createContext<{ labelledBy?: string; describedBy?: string }>({});

export function Toggle({
  checked,
  onChange,
  disabled,
  label,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
  label?: string;
}) {
  const field = useContext(FieldLabel);
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      aria-labelledby={label ? undefined : field.labelledBy}
      aria-describedby={field.describedBy}
      disabled={disabled}
      className={`toggle ${checked ? "on" : ""}`}
      onClick={() => onChange(!checked)}
    >
      <span className="toggle-track">
        <span className="toggle-knob" />
      </span>
      <span className="toggle-text" aria-hidden="true">
        {checked ? "On" : "Off"}
      </span>
    </button>
  );
}

/** With a label it is announced as a status; without one it is decorative (next to a text). */
export function Spinner({ size = 18, label }: { size?: number; label?: string }) {
  return label ? (
    <span className="spinner" style={{ width: size, height: size }} role="status" aria-label={label} />
  ) : (
    <span className="spinner" style={{ width: size, height: size }} aria-hidden="true" />
  );
}

export function LoadBar({ value }: { value: number }) {
  const v = Math.max(0, Math.min(100, value));
  const level = v >= 75 ? "high" : v >= 50 ? "mid" : "low";
  return (
    <span className="loadbar" title={`${v}% load`}>
      <span className={`loadbar-fill ${level}`} style={{ width: `${v}%` }} />
    </span>
  );
}

export function Banner({
  kind = "info",
  children,
  onClose,
  actions,
}: {
  kind?: "info" | "error" | "warn" | "success";
  children: ReactNode;
  onClose?: () => void;
  actions?: ReactNode;
}) {
  const IconCmp = kind === "error" || kind === "warn" ? Icon.Alert : kind === "success" ? Icon.Check : Icon.Info;
  return (
    <div className={`banner banner-${kind}`} role={kind === "error" ? "alert" : "status"}>
      <IconCmp size={18} />
      <div className="banner-body">
        <div>{children}</div>
        {actions && <div className="banner-actions">{actions}</div>}
      </div>
      {onClose && (
        <button className="icon-btn small" onClick={onClose} aria-label="Dismiss">
          <Icon.Close size={14} />
        </button>
      )}
    </div>
  );
}

const FOCUSABLE = 'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';
let openModals = 0;

/**
 * Modal dialog, rendered at the end of the body (outside the themed views). The rest of the
 * app is inert while it is open, Tab stays inside, Escape and a click on the backdrop call
 * onClose (omit it to make the dialog impossible to dismiss), and focus goes back to where
 * it was when the dialog closes.
 */
export function Modal({
  title,
  children,
  actions,
  onClose,
}: {
  title: string;
  children: ReactNode;
  actions: ReactNode;
  onClose?: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useEffect(() => {
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const root = document.getElementById("root");
    openModals++;
    root?.setAttribute("inert", "");
    const box = ref.current;
    const first = box?.querySelector<HTMLElement>("[autofocus]") ?? box?.querySelector<HTMLElement>(FOCUSABLE) ?? box;
    first?.focus();
    return () => {
      openModals--;
      if (openModals === 0) root?.removeAttribute("inert");
      if (previous?.isConnected) previous.focus();
    };
  }, []);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      closeRef.current?.();
      return;
    }
    if (e.key !== "Tab" || !ref.current) return;
    const items = Array.from(ref.current.querySelectorAll<HTMLElement>(FOCUSABLE));
    const firstItem = items[0];
    const lastItem = items[items.length - 1];
    if (!firstItem || !lastItem) {
      e.preventDefault();
      return;
    }
    if (e.shiftKey && (document.activeElement === firstItem || document.activeElement === ref.current)) {
      e.preventDefault();
      lastItem.focus();
    } else if (!e.shiftKey && document.activeElement === lastItem) {
      e.preventDefault();
      firstItem.focus();
    }
  };

  return createPortal(
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && closeRef.current?.()}>
      <div className="modal" role="dialog" aria-modal="true" aria-labelledby={titleId} ref={ref} tabIndex={-1} onKeyDown={onKeyDown}>
        <h3 id={titleId}>{title}</h3>
        <div className="modal-body">{children}</div>
        <div className="modal-actions">{actions}</div>
      </div>
    </div>,
    document.body,
  );
}
