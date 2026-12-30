import { useEffect, useRef, useState, type FormEvent } from "react";
import { api, errorText, LINKS, on, type ProgressEvent } from "../lib/api";
import { useStore } from "../lib/store";
import { Banner, Spinner } from "./Common";
import { UninstallDialog } from "./Uninstall";
import { Ghost, Icon } from "./Icons";
import { APP_NAME, APP_TAGLINE } from "../lib/brand";

type SetupResult = { kind: "success" | "warn" | "error"; text: string };

/** Runs the privileged system setup and shows its live log. */
export function SetupRunner({ onDone, onRunningChange }: { onDone?: (ready: boolean) => void; onRunningChange?: (running: boolean) => void }) {
  const { refreshEnv } = useStore();
  const [running, setRunning] = useState(false);
  const [step, setStep] = useState<string | null>(null);
  const [lines, setLines] = useState<string[]>([]);
  const [result, setResult] = useState<SetupResult | null>(null);
  const logRef = useRef<HTMLPreElement>(null);

  useEffect(() => {
    const sub = on<ProgressEvent>("setup-progress", (e) => {
      if (e.kind === "step") setStep(e.text);
      else setLines((l) => [...l.slice(-400), e.text]);
    });
    return () => {
      sub.then((u) => u());
    };
  }, []);

  useEffect(() => {
    logRef.current?.scrollTo({ top: logRef.current.scrollHeight });
  }, [lines]);

  const run = async () => {
    setRunning(true);
    onRunningChange?.(true);
    setResult(null);
    setLines([]);
    setStep("Waiting for authorization");
    let ok = false;
    let message: string | null = null;
    try {
      const r = await api.runSystemSetup();
      ok = r.ok;
      message = r.message ?? null;
    } catch (e) {
      message = errorText(e);
    }
    // Only claim success when the components are really there now.
    const env = await refreshEnv();
    const ready = ok && !!env && !env.needsSetup;
    if (ready) setResult({ kind: "success", text: "Setup completed successfully." });
    else if (ok && env) {
      const left = env.missing.length ? env.missing.join(", ") : env.helperOutdated ? "an up-to-date privileged helper" : "some components";
      setResult({ kind: "warn", text: `The setup finished, but this is still missing: ${left}.` });
    } else if (ok) setResult({ kind: "warn", text: "The setup finished, but the components could not be checked again." });
    else setResult({ kind: "error", text: message ?? "The setup did not complete." });
    setRunning(false);
    setStep(null);
    onRunningChange?.(false);
    onDone?.(ready);
  };

  return (
    <div className="setup-runner">
      {!running && result?.kind !== "success" && (
        <button className="btn primary wide" onClick={run}>
          <Icon.Shield size={16} /> {result ? "Try again" : "Install components"}
        </button>
      )}
      {running && (
        <div className="setup-step" role="status">
          <Spinner size={16} /> {step ?? "Working"}…
        </div>
      )}
      {result && <Banner kind={result.kind}>{result.text}</Banner>}
      {lines.length > 0 && <pre className="setup-log" ref={logRef}>{lines.join("\n")}</pre>}
    </div>
  );
}

function useCompactWindow() {
  useEffect(() => {
    api.setWindowMode(false).catch(() => undefined);
  }, []);
}

export function SetupScreen({ onContinue }: { onContinue: () => void }) {
  useCompactWindow();
  const store = useStore();
  const env = store.env!;
  const [done, setDone] = useState(false);
  const [uninstallOpen, setUninstallOpen] = useState(false);

  const items: { ok: boolean; label: string; detail: string }[] = [
    {
      ok: env.cliInstalled && !env.cliUpdateAvailable,
      label: "VPN engine (official CLI)",
      detail: env.cliInstalled ? `installed ${env.cliVersion ?? ""}` : `bundled ${env.bundledCliVersion ?? ""} → /usr/local/cyberghost`,
    },
    {
      ok: env.helperInstalled && env.policyInstalled && !env.helperOutdated,
      label: "Privileged helper",
      detail: "lets the app connect without a terminal (polkit)",
    },
    { ok: env.openvpn, label: "OpenVPN", detail: "distribution package" },
    { ok: env.wireguard, label: "WireGuard tools", detail: "distribution package" },
    { ok: env.nft, label: "nftables", detail: "used by the kill switch" },
  ];

  return (
    <div className="onboard">
      <div className="onboard-card">
        <Ghost size={64} />
        <h1>One-time setup</h1>
        <p className="onboard-text">
          {APP_NAME} needs a few system components to create VPN tunnels. They are installed once, with your administrator password.
          {env.isAppimage ? " Everything except the distribution packages ships inside this AppImage." : ""}
        </p>
        <ul className="components">
          {items.map((i) => (
            <li key={i.label} className={i.ok ? "ok" : "missing"}>
              {i.ok ? <Icon.Check size={16} /> : <Icon.Download size={16} />}
              <span>{i.label}</span>
              <small>{i.ok ? "ready" : i.detail}</small>
            </li>
          ))}
        </ul>
        {!env.pkexec && (
          <Banner kind="error">
            polkit (pkexec) is missing. Install it with your package manager (for example <code>sudo apt install pkexec</code> or{" "}
            <code>sudo dnf install polkit</code>) and restart the app.
          </Banner>
        )}
        {!env.payloadAvailable && (
          <Banner kind="warn">
            This build does not contain the installation files. Install the official command line client with its own installer, then restart.
          </Banner>
        )}
        {env.pkexec && env.payloadAvailable && (
          <SetupRunner onDone={(ready) => ready && setDone(true)} />
        )}
        <div className="onboard-footer">
          {done ? (
            <button className="btn primary wide" onClick={onContinue}>
              Continue
            </button>
          ) : (
            <button className="link" onClick={onContinue}>
              Skip for now
            </button>
          )}
          <button type="button" className="link danger-link" onClick={() => setUninstallOpen(true)}>
            Uninstall CipherGhost
          </button>
        </div>
      </div>
      {uninstallOpen && <UninstallDialog onClose={() => setUninstallOpen(false)} />}
    </div>
  );
}

export function LoginScreen({ onRunSetup }: { onRunSetup: () => void }) {
  useCompactWindow();
  const store = useStore();
  const [username, setUsername] = useState(store.account?.username ?? "");
  const [password, setPassword] = useState("");
  const [show, setShow] = useState(false);
  const [busy, setBusy] = useState(false);
  const [step, setStep] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [uninstallOpen, setUninstallOpen] = useState(false);

  useEffect(() => {
    const sub = on<ProgressEvent>("login-progress", (e) => e.kind === "step" && setStep(e.text));
    return () => {
      sub.then((u) => u());
    };
  }, []);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!username || !password || busy) return;
    setBusy(true);
    setError(null);
    setStep("Logging in");
    try {
      const info = await api.login(username, password);
      store.setAccount(info);
      await store.reload();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
      setStep(null);
    }
  };

  const env = store.env;
  const helperMissing = !env?.helperInstalled || !env.policyInstalled || env.helperOutdated;

  return (
    <div className="onboard login">
      <form className="onboard-card" onSubmit={submit}>
        <Ghost size={72} />
        <div className="wordmark">{APP_NAME}</div>
        <p className="wordmark-sub">{APP_TAGLINE}</p>
        <h1>Sign in</h1>
        <p className="onboard-text">Use your CyberGhost VPN username and password. You find them in your order confirmation email.</p>
        <label className="field">
          <Icon.User size={18} />
          <input
            autoFocus
            placeholder="Username"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            autoComplete="username"
            spellCheck={false}
            disabled={busy}
          />
        </label>
        <label className="field">
          <Icon.Key size={18} />
          <input
            placeholder="Password"
            type={show ? "text" : "password"}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="current-password"
            disabled={busy}
          />
          <button type="button" className="icon-btn small" onClick={() => setShow((s) => !s)} aria-label={show ? "Hide password" : "Show password"}>
            <Icon.Eye size={16} off={show} />
          </button>
        </label>
        <button type="button" className="link accent align-left" onClick={() => api.open(LINKS.forgot)}>
          Forgot your password?
        </button>
        {error && <Banner kind="error">{error}</Banner>}
        {helperMissing && (
          <Banner
            kind="warn"
            actions={
              <button type="button" className="btn small primary" onClick={onRunSetup}>
                Run setup
              </button>
            }
          >
            {env?.helperOutdated && env.helperInstalled && env.policyInstalled
              ? "The system components need an update before you can log in."
              : "The system components are not installed yet. Run the one-time setup first."}
          </Banner>
        )}
        <button className="btn primary wide" type="submit" disabled={!username || !password || busy || helperMissing}>
          {busy ? (
            <>
              <Spinner size={16} /> {step ?? "Logging in"}…
            </>
          ) : (
            "Sign in"
          )}
        </button>
        <p className="onboard-small">
          No subscription yet?{" "}
          <button type="button" className="link accent" onClick={() => api.open(LINKS.signup)}>
            Get one
          </button>
        </p>
        <button type="button" className="link danger-link onboard-small" onClick={() => setUninstallOpen(true)}>
          Uninstall CipherGhost
        </button>
      </form>
      {uninstallOpen && <UninstallDialog onClose={() => setUninstallOpen(false)} />}
    </div>
  );
}
