import React, { forwardRef } from "react";
import { Loader2, ChevronDown, Check } from "lucide-react";
import { cn } from "./cn";

/* ───────────────────────── Button ───────────────────────── */

export type ButtonVariant =
  | "primary"
  | "secondary"
  | "plain"
  | "destructive"
  | "destructive-secondary";
export type ControlSize = "sm" | "md";

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ControlSize;
  icon?: React.ReactNode;
  loading?: boolean;
}

const buttonVariant: Record<ButtonVariant, string> = {
  primary:
    "bg-accent text-white shadow-control hover:brightness-110 active:brightness-95 disabled:bg-fill-2 disabled:text-label-3 disabled:shadow-none",
  secondary:
    "bg-surface text-label shadow-control hover:bg-surface-2 active:bg-surface-3 disabled:opacity-40 dark:bg-surface-3 dark:hover:bg-surface-3/80",
  plain: "bg-transparent text-accent hover:bg-fill active:bg-fill-2 disabled:opacity-40",
  destructive:
    "bg-danger text-white shadow-control hover:brightness-110 active:brightness-95 disabled:bg-fill-2 disabled:text-label-3 disabled:shadow-none",
  "destructive-secondary":
    "bg-surface text-danger shadow-control hover:bg-danger/10 active:bg-danger/15 disabled:opacity-40 dark:bg-surface-3",
};

const buttonSize: Record<ControlSize, string> = {
  sm: "h-6 gap-1 px-2 text-callout [&_svg]:h-3.5 [&_svg]:w-3.5",
  md: "h-8 gap-1.5 px-3 text-body [&_svg]:h-4 [&_svg]:w-4",
};

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(
  ({ variant = "secondary", size = "md", icon, loading, className, children, disabled, type = "button", ...rest }, ref) => (
    <button
      ref={ref}
      type={type}
      disabled={disabled || loading}
      className={cn(
        "no-drag inline-flex shrink-0 select-none items-center justify-center whitespace-nowrap rounded-control font-medium transition-[background-color,filter,color] duration-100 disabled:pointer-events-none [&_svg]:shrink-0 [&_svg]:stroke-[1.75]",
        buttonVariant[variant],
        buttonSize[size],
        className
      )}
      {...rest}
    >
      {loading ? <Loader2 className="animate-spin" /> : icon}
      {children}
    </button>
  )
);
Button.displayName = "Button";

/* ───────────────────────── IconButton ───────────────────────── */

export interface IconButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  icon: React.ReactNode;
  /** Accessible label; also used as tooltip. */
  label: string;
  size?: ControlSize;
  variant?: "plain" | "secondary";
  active?: boolean;
}

export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(
  ({ icon, label, size = "md", variant = "plain", active, className, type = "button", ...rest }, ref) => (
    <button
      ref={ref}
      type={type}
      aria-label={label}
      title={label}
      className={cn(
        "no-drag inline-flex shrink-0 items-center justify-center rounded-control text-label-2 transition-colors duration-100 hover:text-label disabled:pointer-events-none disabled:opacity-40 [&_svg]:stroke-[1.75]",
        size === "sm" ? "h-6 w-6 [&_svg]:h-3.5 [&_svg]:w-3.5" : "h-8 w-8 [&_svg]:h-4 [&_svg]:w-4",
        variant === "secondary"
          ? "bg-surface shadow-control hover:bg-surface-2 dark:bg-surface-3"
          : "hover:bg-fill active:bg-fill-2",
        active && "bg-fill-2 text-label",
        className
      )}
      {...rest}
    >
      {icon}
    </button>
  )
);
IconButton.displayName = "IconButton";

/* ───────────────────────── SegmentedControl ───────────────────────── */

export interface SegmentOption<T extends string> {
  value: T;
  label: React.ReactNode;
  icon?: React.ReactNode;
  disabled?: boolean;
}

export interface SegmentedControlProps<T extends string> {
  value: T;
  onChange: (value: T) => void;
  options: SegmentOption<T>[];
  size?: ControlSize;
  fullWidth?: boolean;
  className?: string;
  "aria-label"?: string;
}

export function SegmentedControl<T extends string>({
  value,
  onChange,
  options,
  size = "md",
  fullWidth,
  className,
  ...rest
}: SegmentedControlProps<T>) {
  return (
    <div
      role="tablist"
      aria-label={rest["aria-label"]}
      className={cn(
        "no-drag inline-flex rounded-control bg-fill p-0.5",
        fullWidth && "flex w-full",
        className
      )}
    >
      {options.map((o) => {
        const selected = o.value === value;
        return (
          <button
            key={o.value}
            type="button"
            role="tab"
            aria-selected={selected}
            disabled={o.disabled}
            onClick={() => onChange(o.value)}
            className={cn(
              "inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-[6px] font-medium transition-colors duration-100 disabled:opacity-40 [&_svg]:stroke-[1.75]",
              size === "sm" ? "h-5 px-2 text-caption [&_svg]:h-3 [&_svg]:w-3" : "h-7 px-3 text-callout [&_svg]:h-3.5 [&_svg]:w-3.5",
              fullWidth && "flex-1",
              selected
                ? "bg-surface text-label shadow-control dark:bg-surface-3"
                : "text-label-2 hover:text-label"
            )}
          >
            {o.icon}
            {o.label}
          </button>
        );
      })}
    </div>
  );
}

/* ───────────────────────── Toggle (macOS switch) ───────────────────────── */

export interface ToggleProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  size?: ControlSize;
  label?: string;
  className?: string;
}

export const Toggle: React.FC<ToggleProps> = ({ checked, onChange, disabled, size = "md", label, className }) => {
  const sm = size === "sm";
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        "no-drag relative inline-flex shrink-0 items-center rounded-full transition-colors duration-200 disabled:opacity-40",
        sm ? "h-[16px] w-[26px]" : "h-[22px] w-[38px]",
        checked ? "bg-accent" : "bg-fill-2",
        className
      )}
    >
      <span
        className={cn(
          "absolute rounded-full bg-white shadow-[0_0_0_0.5px_rgba(0,0,0,0.08),0_1px_2px_rgba(0,0,0,0.25)] transition-transform duration-200 ease-apple",
          sm ? "left-[2px] h-[12px] w-[12px]" : "left-[2px] h-[18px] w-[18px]",
          checked && (sm ? "translate-x-[10px]" : "translate-x-[16px]")
        )}
      />
    </button>
  );
};

/* ───────────────────────── Checkbox ───────────────────────── */

export interface CheckboxProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label?: React.ReactNode;
  disabled?: boolean;
  className?: string;
}

export const Checkbox: React.FC<CheckboxProps> = ({ checked, onChange, label, disabled, className }) => (
  <label className={cn("no-drag inline-flex select-none items-center gap-2 text-body text-label", disabled && "opacity-40", className)}>
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        "flex h-4 w-4 shrink-0 items-center justify-center rounded-[4px] transition-colors",
        checked ? "bg-accent text-white" : "bg-surface shadow-control dark:bg-surface-3"
      )}
    >
      {checked && <Check className="h-3 w-3 stroke-[3]" />}
    </button>
    {label}
  </label>
);

/* ───────────────────────── Inputs ───────────────────────── */

const fieldBase =
  "no-drag w-full rounded-control bg-surface text-label placeholder:text-label-3 shadow-control outline-none transition-shadow focus:shadow-[0_0_0_3px_rgb(var(--c-accent)/0.25),0_0_0_1px_rgb(var(--c-accent)/0.7)] disabled:opacity-50 dark:bg-surface-3/60";

export interface InputProps extends Omit<React.InputHTMLAttributes<HTMLInputElement>, "size"> {
  size?: ControlSize;
  leadingIcon?: React.ReactNode;
  trailing?: React.ReactNode;
}

export const Input = forwardRef<HTMLInputElement, InputProps>(
  ({ size = "md", leadingIcon, trailing, className, ...rest }, ref) => {
    const input = (
      <input
        ref={ref}
        className={cn(
          fieldBase,
          size === "sm" ? "h-6 px-2 text-callout" : "h-8 px-2.5 text-body",
          leadingIcon ? (size === "sm" ? "pl-6" : "pl-8") : undefined,
          trailing ? "pr-8" : undefined,
          !leadingIcon && !trailing && className
        )}
        {...rest}
      />
    );
    if (!leadingIcon && !trailing) return input;
    return (
      <div className={cn("relative w-full", className)}>
        {leadingIcon && (
          <span
            className={cn(
              "pointer-events-none absolute top-1/2 -translate-y-1/2 text-label-3 [&_svg]:stroke-[1.75]",
              size === "sm" ? "left-1.5 [&_svg]:h-3.5 [&_svg]:w-3.5" : "left-2.5 [&_svg]:h-4 [&_svg]:w-4"
            )}
          >
            {leadingIcon}
          </span>
        )}
        {input}
        {trailing && <span className="absolute right-1.5 top-1/2 -translate-y-1/2">{trailing}</span>}
      </div>
    );
  }
);
Input.displayName = "Input";

export interface SelectProps extends Omit<React.SelectHTMLAttributes<HTMLSelectElement>, "size"> {
  size?: ControlSize;
}

export const Select = forwardRef<HTMLSelectElement, SelectProps>(
  ({ size = "md", className, children, ...rest }, ref) => (
    <div className={cn("relative inline-flex", className)}>
      <select
        ref={ref}
        className={cn(
          fieldBase,
          "appearance-none pr-7",
          size === "sm" ? "h-6 pl-2 text-callout" : "h-8 pl-2.5 text-body"
        )}
        {...rest}
      >
        {children}
      </select>
      <ChevronDown className="pointer-events-none absolute right-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 stroke-[2] text-label-2" />
    </div>
  )
);
Select.displayName = "Select";

export type TextAreaProps = React.TextareaHTMLAttributes<HTMLTextAreaElement>;

export const TextArea = forwardRef<HTMLTextAreaElement, TextAreaProps>(({ className, ...rest }, ref) => (
  <textarea ref={ref} className={cn(fieldBase, "min-h-[72px] resize-y px-2.5 py-2 text-body leading-[18px]", className)} {...rest} />
));
TextArea.displayName = "TextArea";

export interface FieldProps {
  label: React.ReactNode;
  hint?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
}

export const Field: React.FC<FieldProps> = ({ label, hint, children, className }) => (
  <label className={cn("flex flex-col gap-1", className)}>
    <span className="text-callout font-medium text-label-2">{label}</span>
    {children}
    {hint && <span className="text-caption text-label-3">{hint}</span>}
  </label>
);

export const Kbd: React.FC<{ children: React.ReactNode; className?: string }> = ({ children, className }) => (
  <kbd
    className={cn(
      "inline-flex h-[18px] min-w-[18px] items-center justify-center rounded-[4px] bg-fill px-1 font-sans text-footnote font-medium text-label-2",
      className
    )}
  >
    {children}
  </kbd>
);
