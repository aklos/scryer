/**
 * Toast notifications: `ToastProvider` stacks transient messages (error by
 * default, or success / info), each dismissing itself after five seconds, and
 * `useToast()` hands callers the `toast` function. A toast can carry one
 * action (Undo), which runs and dismisses it.
 */

import { createContext, useCallback, useContext, useRef, useState } from "react";
import type { ReactNode } from "react";

type ToastVariant = "error" | "success" | "info";

/** A toast's one action, such as Undo. */
export interface ToastAction {
  label: string;
  run: () => void;
}

interface Toast {
  id: number;
  message: string;
  variant: ToastVariant;
  action?: ToastAction;
}

export type ToastFn = (message: string, variant?: ToastVariant, action?: ToastAction) => void;

interface ToastContextValue {
  toast: ToastFn;
}

const ToastContext = createContext<ToastContextValue>({ toast: () => {} });

export const useToast = () => useContext(ToastContext);

const VARIANT_ICON: Record<ToastVariant, string> = {
  error: "!",
  success: "\u2713",
  info: "\u2022",
};

const VARIANT_CLASSES: Record<ToastVariant, string> = {
  error: "text-red-600 dark:text-red-400",
  success: "text-emerald-600 dark:text-emerald-400",
  info: "text-[var(--text-tertiary)]",
};

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const nextId = useRef(0);

  const toast = useCallback<ToastFn>((message, variant = "error", action) => {
    const id = nextId.current++;
    setToasts((prev) => [...prev, { id, message, variant, action }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, action ? 10000 : 5000); // an Undo needs time to be read and reached
  }, []);

  const dismiss = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  return (
    <ToastContext.Provider value={{ toast }}>
      {children}
      {toasts.length > 0 && (
        <div className="fixed bottom-12 right-4 z-50 flex flex-col gap-1.5 max-w-[280px]">
          {toasts.map((t) => (
            <div
              key={t.id}
              className="flex items-center gap-1.5 rounded border border-[var(--border-overlay)] bg-[var(--surface-overlay)] backdrop-blur-md px-2.5 py-1.5 text-xs shadow-sm cursor-pointer animate-in slide-in-from-bottom-2"
              onClick={() => dismiss(t.id)}
            >
              <span className={`shrink-0 text-2xs font-medium ${VARIANT_CLASSES[t.variant]}`}>{VARIANT_ICON[t.variant]}</span>
              <span className="text-[var(--text-secondary)]">{t.message}</span>
              {t.action && (
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    t.action!.run();
                    dismiss(t.id);
                  }}
                  className="ml-auto shrink-0 rounded px-1.5 py-0.5 font-medium text-[var(--text)] hover:bg-[var(--surface-hover)]"
                >
                  {t.action.label}
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </ToastContext.Provider>
  );
}
