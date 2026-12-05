import { useEffect, useState } from "react";
import { Icon } from "./Icon";

export interface ToastMsg {
  id: number;
  text: string;
  action?: { label: string; run: () => void };
  /** Stays until closed (with a ×) or its action is used, instead of 5 s:
   *  for news shown once that you may not be looking at, like an update. */
  persist?: boolean;
  /** Runs however the toast goes away by the user's hand: × or the action. */
  onDismiss?: () => void;
}

export function Toast({ toast, onDone }: { toast: ToastMsg | null; onDone: () => void }) {
  // Reached with arrows or a controller: it waits, so it can't vanish while chosen.
  const [held, setHeld] = useState(false);
  useEffect(() => setHeld(false), [toast?.id]);
  useEffect(() => {
    if (!toast || toast.persist || held) return;
    const t = setTimeout(onDone, 5000);
    return () => clearTimeout(t);
  }, [toast, onDone, held]);
  if (!toast) return null;
  const dismiss = () => {
    setHeld(false);
    toast.onDismiss?.();
    onDone();
  };
  return (
    <div className="toast" role="status" key={toast.id} onFocus={() => setHeld(true)} onBlur={() => setHeld(false)}>
      {toast.text}
      {toast.action && (
        <button
          data-nav
          onClick={() => {
            toast.action!.run();
            dismiss();
          }}
        >
          {toast.action.label}
        </button>
      )}
      {toast.persist && (
        <button data-nav className="toast-close" aria-label="Close" title="Close" onClick={dismiss}>
          <Icon name="close" size={14} />
        </button>
      )}
    </div>
  );
}
