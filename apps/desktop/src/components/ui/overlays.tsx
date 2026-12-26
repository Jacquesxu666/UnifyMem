import React, { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";
import { Button } from "./controls";
import { cn } from "./cn";

/* ───────────────────────── Sheet (base modal) ───────────────────────── */

export interface SheetProps {
  open: boolean;
  onClose: () => void;
  children: React.ReactNode;
  width?: number;
  /** "center" = centered modal; "top" = macOS sheet dropping from the top area. */
  placement?: "center" | "top";
  className?: string;
  labelledBy?: string;
}

export const Sheet: React.FC<SheetProps> = ({ open, onClose, children, width = 420, placement = "top", className, labelledBy }) => {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    const t = window.setTimeout(() => {
      const el = ref.current?.querySelector<HTMLElement>("[data-autofocus], input, textarea, button");
      el?.focus();
    }, 10);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.clearTimeout(t);
    };
  }, [open, onClose]);

  if (!open) return null;
  return createPortal(
    <div
      className={cn(
        "fixed inset-0 z-[100] flex justify-center bg-black/20 p-4 animate-fade-in dark:bg-black/40",
        placement === "top" ? "items-start pt-[12vh]" : "items-center"
      )}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby={labelledBy}
        style={{ width, maxWidth: "100%" }}
        className={cn("animate-sheet-in rounded-card bg-surface shadow-sheet dark:bg-surface-2", className)}
      >
        {children}
      </div>
    </div>,
    document.body
  );
};

/* ───────────────────────── ConfirmDialog ───────────────────────── */

export interface ConfirmDialogProps {
  open: boolean;
  title: React.ReactNode;
  message?: React.ReactNode;
  /** Extra content between message and buttons (checkbox, code label…). */
  children?: React.ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  destructive?: boolean;
  busy?: boolean;
  icon?: React.ReactNode;
  onConfirm: () => void;
  onCancel: () => void;
}

export const ConfirmDialog: React.FC<ConfirmDialogProps> = ({
  open,
  title,
  message,
  children,
  confirmLabel = "Confirm",
  cancelLabel = "Cancel",
  destructive,
  busy,
  icon,
  onConfirm,
  onCancel,
}) => (
  <Sheet open={open} onClose={busy ? () => undefined : onCancel} width={360} labelledBy="confirm-title">
    <div className="flex flex-col items-center px-5 pb-4 pt-5 text-center">
      <div
        className={cn(
          "mb-3 flex h-12 w-12 items-center justify-center rounded-[12px] [&_svg]:h-6 [&_svg]:w-6 [&_svg]:stroke-[1.75]",
          destructive ? "bg-danger/10 text-danger" : "bg-accent/10 text-accent"
        )}
      >
        {icon ?? (destructive ? <AlertTriangle /> : <Info />)}
      </div>
      <h3 id="confirm-title" className="text-headline text-label">
        {title}
      </h3>
      {message && <div className="mt-1 text-callout text-label-2">{message}</div>}
      {children && <div className="mt-3 w-full text-left">{children}</div>}
      <div className="mt-4 grid w-full grid-cols-2 gap-2">
        <Button variant="secondary" onClick={onCancel} disabled={busy}>
          {cancelLabel}
        </Button>
        <Button variant={destructive ? "destructive" : "primary"} onClick={onConfirm} loading={busy} data-autofocus>
          {confirmLabel}
        </Button>
      </div>
    </div>
  </Sheet>
);

/* ───────────────────────── Toast ───────────────────────── */

export type ToastTone = "success" | "warn" | "error" | "info";

export interface ToastData {
  id?: number;
  message: string;
  tone?: ToastTone;
}

export interface ToastProps {
  toast: ToastData | null;
  onDismiss: () => void;
}

const toastIcon: Record<ToastTone, React.ReactNode> = {
  success: <CheckCircle2 className="h-4 w-4 text-success" />,
  warn: <AlertTriangle className="h-4 w-4 text-warning" />,
  error: <XCircle className="h-4 w-4 text-danger" />,
  info: <Info className="h-4 w-4 text-accent" />,
};

/** Bottom-centered HUD-style notification. Owner controls auto-dismiss timing. */
export const Toast: React.FC<ToastProps> = ({ toast, onDismiss }) => {
  if (!toast) return null;
  return createPortal(
    <div className="pointer-events-none fixed inset-x-0 bottom-5 z-[110] flex justify-center px-4">
      <div
        key={toast.id ?? toast.message}
        role="status"
        className="pointer-events-auto flex max-w-[520px] animate-toast-in items-center gap-2.5 rounded-[10px] bg-surface py-2 pl-3 pr-1.5 text-body text-label shadow-popover dark:bg-surface-3"
      >
        <span className="shrink-0 [&_svg]:stroke-[2]">{toastIcon[toast.tone ?? "success"]}</span>
        <span className="min-w-0 flex-1">{toast.message}</span>
        <button
          type="button"
          onClick={onDismiss}
          aria-label="Dismiss"
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-[6px] text-label-3 hover:bg-fill hover:text-label"
        >
          <X className="h-3.5 w-3.5 stroke-[2]" />
        </button>
      </div>
    </div>,
    document.body
  );
};
