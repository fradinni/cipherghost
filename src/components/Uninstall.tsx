import { useState } from "react";
import { api, errorText } from "../lib/api";
import { useStore } from "../lib/store";
import { Banner, Modal, Spinner } from "./Common";

/** Confirmation dialog that removes CipherGhost, then lets the backend close the app. */
export function UninstallDialog({ onClose }: { onClose: () => void }) {
  const { env, setToast, refreshEnv } = useStore();
  const [removing, setRemoving] = useState(false);
  const [removeData, setRemoveData] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const close = () => {
    if (removing) return;
    setRemoveData(false);
    setError(null);
    onClose();
  };

  const remove = async () => {
    setRemoving(true);
    setError(null);
    let removed = false;
    try {
      const r = await api.runSystemUninstall(removeData);
      if (r.ok) {
        removed = true;
        setToast(removeData ? "CipherGhost has been removed." : "CipherGhost has been removed. Your settings and VPN login were kept.");
        onClose();
        window.setTimeout(() => {
          void api.quit(false).catch(() => undefined);
        }, 1500);
      } else {
        setError(r.message ?? "Removal failed.");
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      setRemoving(false);
      if (!removed) void refreshEnv();
    }
  };

  return (
    <Modal
      title="Uninstall CipherGhost?"
      onClose={removing ? undefined : close}
      actions={
        <>
          <button className="btn outline" disabled={removing} onClick={close}>
            Cancel
          </button>
          <button className="btn danger" disabled={removing} onClick={remove}>
            {removing && <Spinner size={14} />} {removing ? "Removing" : "Uninstall"}
          </button>
        </>
      }
    >
      {env?.isAppimage ? (
        <p>
          This removes the privileged helper, the polkit policy, the VPN engine installed by this app and the AppImage file itself.
          The VPN will be disconnected and the kill switch turned off. Distribution packages such as OpenVPN stay installed.
        </p>
      ) : (
        <p>
          This removes the CipherGhost package with your distribution&apos;s package manager, along with the VPN engine and system
          components it installed. The VPN will be disconnected and the kill switch turned off. Distribution packages such as OpenVPN
          stay installed.
        </p>
      )}
      <label className="check-row">
        <input type="checkbox" checked={removeData} disabled={removing} onChange={(e) => setRemoveData(e.target.checked)} />
        <span>
          <strong>Also remove my settings and VPN login</strong>
          <small>
            Deletes ~/.cyberghost, ~/.config/cipherghost and the app cache and data. The autostart entry is always removed.
          </small>
        </span>
      </label>
      <p>You need your administrator password. CipherGhost closes after removal.</p>
      {error && <Banner kind="error">{error}</Banner>}
    </Modal>
  );
}
