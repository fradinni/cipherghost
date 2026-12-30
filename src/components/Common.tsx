import type { ReactNode } from "react";
import { Icon } from "./Icons";

/** Round country flag (flag-icons, square variant). */
export function Flag({ code, size = 32 }: { code?: string | null; size?: number }) {
  const cc = (code || "").toLowerCase();
  const valid = /^[a-z]{2}$/.test(cc);
  return (
    <span
      className={valid ? `flag fi fis fi-${cc === "uk" ? "gb" : cc}` : "flag flag-empty"}
      style={{ width: size, height: size, fontSize: size }}
      aria-hidden="true"
    />
  );
}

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
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      className={`toggle ${checked ? "on" : ""}`}
      onClick={() => onChange(!checked)}
    >
      <span className="toggle-track">
        <span className="toggle-knob" />
      </span>
      <span className="toggle-text">{checked ? "On" : "Off"}</span>
    </button>
  );
}

export function Spinner({ size = 18 }: { size?: number }) {
  return <span className="spinner" style={{ width: size, height: size }} aria-label="Loading" />;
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
  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose?.()}>
      <div className="modal" role="dialog" aria-modal="true" aria-label={title}>
        <h3>{title}</h3>
        <div className="modal-body">{children}</div>
        <div className="modal-actions">{actions}</div>
      </div>
    </div>
  );
}
