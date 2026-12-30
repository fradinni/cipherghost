import { useEffect, useRef, useState, type FormEvent } from "react";
import { api, errorText, LINKS, on, type ProgressEvent } from "../lib/api";
import { useStore } from "../lib/store";
import { Banner, Spinner } from "./Common";
import { Ghost, Icon } from "./Icons";

/** Runs the privileged system setup and shows its live log. */
export function SetupRunner({ onDone, autoStart }: { onDone: (ok: boolean) => void; autoStart?: boolean }) {
  const [running, setRunning] = useState(false);
  const [step, setStep] = useState<string | null>(null);
  const [lines, setLines] = useState<string[]>([]);
  const [result, setResult] = useState<{ ok: boolean; message?: string | null } | null>(null);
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
    setResult(null);
    setLines([]);
    setStep("Waiting for authorization");
    try {
      const r = await api.runSystemSetup();
      setResult(r);
      onDone(r.ok);
    } catch (e) {
      setResult({ ok: false, message: errorText(e) });
      onDone(false);
    } finally {
      setRunning(false);
      setStep(null);
    }
  };

  useEffect(() => {
    if (autoStart) run();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <div className="setup-runner">
      {!running && !result?.ok && (
        <button className="btn primary wide" onClick={run}>
          <Icon.Shield size={16} /> Install components
        </button>
      )}
      {running && (
        <div className="setup-step">
          <Spinner size={16} /> {step ?? "Working"}…
        </div>
      )}
      {result && (
        <Banner kind={result.ok ? "success" : "error"}>
          {result.ok ? "Setup completed successfully." : result.message ?? "The setup did not complete."}
        </Banner>
      )}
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

  const items: { ok: boolean; label: string; detail: string }[] = [
    {
      ok: env.cliInstalled && !env.cliUpdateAvailable,
      label: "CyberGhost CLI engine",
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
          CyberGhost VPN needs a few system components to create VPN tunnels. They are installed once, with your administrator password.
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
            This build does not contain the installation files. Install the CyberGhost CLI with the official installer, then restart.
          </Banner>
        )}
        {env.pkexec && env.payloadAvailable && (
          <SetupRunner
            onDone={async (ok) => {
              const e = await store.refreshEnv();
              if (ok && e && !e.needsSetup) setDone(true);
            }}
          />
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
        </div>
      </div>
    </div>
  );
}

export function LoginScreen() {
  useCompactWindow();
  const store = useStore();
  const [username, setUsername] = useState(store.account?.username ?? "");
  const [password, setPassword] = useState("");
  const [show, setShow] = useState(false);
  const [busy, setBusy] = useState(false);
  const [step, setStep] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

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

  const helperMissing = !store.env?.helperInstalled;

  return (
    <div className="onboard login">
      <form className="onboard-card" onSubmit={submit}>
        <Ghost size={72} />
        <div className="wordmark">
          CyberGhost <span>VPN</span>
        </div>
        <h1>Log In</h1>
        <p className="onboard-text">
          Use the username and password of your CyberGhost account (you find them in your order confirmation email).
        </p>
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
        <button type="button" className="link yellow align-left" onClick={() => api.open(LINKS.forgot)}>
          Oops, I forgot my password
        </button>
        {error && <Banner kind="error">{error}</Banner>}
        {helperMissing && <Banner kind="warn">The system components are not installed yet. Run the setup from the previous screen first.</Banner>}
        <button className="btn primary wide" type="submit" disabled={!username || !password || busy || helperMissing}>
          {busy ? (
            <>
              <Spinner size={16} /> {step ?? "Logging in"}…
            </>
          ) : (
            "Log in"
          )}
        </button>
        <p className="onboard-small">
          Don't have a CyberGhost account?{" "}
          <button type="button" className="link yellow" onClick={() => api.open(LINKS.signup)}>
            Click here to create one.
          </button>
        </p>
      </form>
    </div>
  );
}
