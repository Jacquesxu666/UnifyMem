import React from "react";
import { ChevronRight } from "lucide-react";
import { cn, toneBg, toneSoft, toneText, type Tone } from "./cn";

/* ───────────────────────── Card ───────────────────────── */

export interface CardProps extends React.HTMLAttributes<HTMLDivElement> {
  padding?: "none" | "sm" | "md" | "lg";
}

const pad = { none: "", sm: "p-3", md: "p-4", lg: "p-6" };

export const Card: React.FC<CardProps> = ({ padding = "md", className, children, ...rest }) => (
  <div className={cn("rounded-card bg-surface shadow-card", pad[padding], className)} {...rest}>
    {children}
  </div>
);

/* ───────────────────────── Section ───────────────────────── */

export interface SectionProps {
  title?: React.ReactNode;
  description?: React.ReactNode;
  actions?: React.ReactNode;
  children?: React.ReactNode;
  className?: string;
}

/** Titled block: 13/600 title, optional secondary description and right-aligned actions. */
export const Section: React.FC<SectionProps> = ({ title, description, actions, children, className }) => (
  <section className={cn("flex flex-col gap-2", className)}>
    {(title || actions) && (
      <div className="flex min-h-[28px] items-end justify-between gap-3 px-1">
        <div className="min-w-0">
          {title && <h2 className="text-headline text-label">{title}</h2>}
          {description && <p className="mt-0.5 text-callout text-label-2">{description}</p>}
        </div>
        {actions && <div className="flex shrink-0 items-center gap-1.5">{actions}</div>}
      </div>
    )}
    {children}
  </section>
);

/** Large page header (26/600) with contextual actions. */
export const PageHeader: React.FC<{
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  actions?: React.ReactNode;
  className?: string;
}> = ({ title, subtitle, actions, className }) => (
  <header className={cn("flex items-end justify-between gap-4", className)}>
    <div className="min-w-0">
      <h1 className="text-largetitle text-label">{title}</h1>
      {subtitle && <p className="mt-0.5 truncate text-body text-label-2">{subtitle}</p>}
    </div>
    {actions && <div className="flex shrink-0 items-center gap-2">{actions}</div>}
  </header>
);

/* ───────────────────────── GroupedList / ListRow ───────────────────────── */

export interface GroupedListProps {
  header?: React.ReactNode;
  footer?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
}

/** System Settings–style inset group: rounded white card, hairline separators between rows. */
export const GroupedList: React.FC<GroupedListProps> = ({ header, footer, children, className }) => (
  <div className={cn("flex flex-col gap-1.5", className)}>
    {header && <div className="px-3 text-callout font-medium text-label-2">{header}</div>}
    <div className="overflow-hidden rounded-card bg-surface shadow-card [&>*+*]:shadow-[inset_0_0.5px_0_var(--separator)]">
      {children}
    </div>
    {footer && <div className="px-3 text-caption text-label-2">{footer}</div>}
  </div>
);

export interface ListRowProps {
  icon?: React.ReactNode;
  /** Background class for a colored squircle behind the icon, e.g. "bg-accent" | "bg-success" | "bg-purple". */
  iconBg?: string;
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  /** Secondary value text shown on the right. */
  detail?: React.ReactNode;
  /** Right-side control (Toggle, Button, Select…). */
  accessory?: React.ReactNode;
  onClick?: () => void;
  chevron?: boolean;
  selected?: boolean;
  disabled?: boolean;
  className?: string;
}

export const ListRow: React.FC<ListRowProps> = ({
  icon,
  iconBg,
  title,
  subtitle,
  detail,
  accessory,
  onClick,
  chevron,
  selected,
  disabled,
  className,
}) => {
  const interactive = !!onClick && !disabled;
  const Comp: React.ElementType = interactive ? "button" : "div";
  return (
    <Comp
      type={interactive ? "button" : undefined}
      onClick={interactive ? onClick : undefined}
      className={cn(
        "flex min-h-[40px] w-full items-center gap-3 px-3 py-2 text-left",
        interactive && "transition-colors hover:bg-fill active:bg-fill-2",
        selected && "bg-accent/10",
        disabled && "opacity-45",
        className
      )}
    >
      {icon && (
        <span
          className={cn(
            "flex h-6 w-6 shrink-0 items-center justify-center rounded-[6px] [&_svg]:h-3.5 [&_svg]:w-3.5 [&_svg]:stroke-[2]",
            iconBg ? cn(iconBg, "text-white") : "text-label-2 [&_svg]:h-4 [&_svg]:w-4 [&_svg]:stroke-[1.75]"
          )}
        >
          {icon}
        </span>
      )}
      <span className="min-w-0 flex-1">
        <span className="block truncate text-body text-label">{title}</span>
        {subtitle && <span className="mt-0.5 block truncate text-caption text-label-2">{subtitle}</span>}
      </span>
      {detail != null && <span className="shrink-0 text-body tabular-nums text-label-2">{detail}</span>}
      {accessory && <span className="no-drag flex shrink-0 items-center gap-1.5">{accessory}</span>}
      {chevron && <ChevronRight className="h-4 w-4 shrink-0 stroke-[2] text-label-3" />}
    </Comp>
  );
};

/* ───────────────────────── Badge / StatusDot ───────────────────────── */

export interface BadgeProps {
  tone?: Tone;
  dot?: boolean;
  icon?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
  title?: string;
}

export const Badge: React.FC<BadgeProps> = ({ tone = "neutral", dot, icon, children, className, title }) => (
  <span
    title={title}
    className={cn(
      "inline-flex h-[18px] shrink-0 items-center gap-1 whitespace-nowrap rounded-[5px] px-1.5 text-caption font-medium [&_svg]:h-3 [&_svg]:w-3 [&_svg]:stroke-[2]",
      toneSoft[tone],
      className
    )}
  >
    {dot && <span className={cn("h-1.5 w-1.5 rounded-full", toneBg[tone])} />}
    {icon}
    {children}
  </span>
);

export const StatusDot: React.FC<{ tone?: Tone; pulse?: boolean; className?: string; title?: string }> = ({
  tone = "success",
  pulse,
  className,
  title,
}) => (
  <span title={title} className={cn("relative inline-flex h-2 w-2 shrink-0", className)}>
    {pulse && <span className={cn("absolute inset-0 animate-ping rounded-full opacity-50", toneBg[tone])} />}
    <span className={cn("relative h-2 w-2 rounded-full", toneBg[tone])} />
  </span>
);

/* ───────────────────────── ProgressBar / StackedBar ───────────────────────── */

export interface ProgressBarProps {
  value: number;
  max?: number;
  tone?: Tone;
  height?: number;
  className?: string;
}

export const ProgressBar: React.FC<ProgressBarProps> = ({ value, max = 100, tone = "accent", height = 6, className }) => {
  const pct = max > 0 ? Math.min(100, Math.max(0, (value / max) * 100)) : 0;
  return (
    <div className={cn("w-full overflow-hidden rounded-full bg-fill", className)} style={{ height }}>
      <div className={cn("h-full rounded-full transition-[width] duration-500 ease-apple", toneBg[tone])} style={{ width: `${pct}%` }} />
    </div>
  );
};

export interface StackedSegment {
  value: number;
  /** Tailwind bg class, e.g. "bg-accent", "bg-purple", "bg-label-3". */
  className: string;
  label?: string;
}

export interface StackedBarProps {
  segments: StackedSegment[];
  total: number;
  height?: number;
  className?: string;
  /** Render a legend row under the bar using `label` + optional formatter. */
  legend?: boolean;
  format?: (value: number) => string;
}

export const StackedBar: React.FC<StackedBarProps> = ({ segments, total, height = 10, className, legend, format }) => (
  <div className={cn("flex flex-col gap-2", className)}>
    <div className="flex w-full gap-px overflow-hidden rounded-full bg-fill" style={{ height }}>
      {segments.map((s, i) =>
        s.value > 0 ? (
          <div
            key={i}
            title={s.label}
            className={cn("h-full transition-[width] duration-500 ease-apple first:rounded-l-full last:rounded-r-full", s.className)}
            style={{ width: `${total > 0 ? Math.min(100, (s.value / total) * 100) : 0}%` }}
          />
        ) : null
      )}
    </div>
    {legend && (
      <div className="flex flex-wrap gap-x-4 gap-y-1">
        {segments.map((s, i) => (
          <span key={i} className="inline-flex items-center gap-1.5 text-caption text-label-2">
            <span className={cn("h-2 w-2 rounded-[3px]", s.className)} />
            {s.label}
            {format && <span className="tabular-nums text-label">{format(s.value)}</span>}
          </span>
        ))}
      </div>
    )}
  </div>
);

/* ───────────────────────── Stat ───────────────────────── */

export interface StatProps {
  label: React.ReactNode;
  value: React.ReactNode;
  unit?: React.ReactNode;
  hint?: React.ReactNode;
  tone?: Tone;
  className?: string;
}

export const Stat: React.FC<StatProps> = ({ label, value, unit, hint, tone, className }) => (
  <div className={cn("flex min-w-0 flex-col gap-0.5", className)}>
    <span className="truncate text-caption font-medium text-label-2">{label}</span>
    <span className={cn("text-title2 tabular-nums", tone ? toneText[tone] : "text-label")}>
      {value}
      {unit && <span className="ml-0.5 text-body font-normal text-label-2">{unit}</span>}
    </span>
    {hint && <span className="truncate text-caption text-label-3">{hint}</span>}
  </div>
);

/* ───────────────────────── EmptyState / Skeleton ───────────────────────── */

export interface EmptyStateProps {
  icon?: React.ReactNode;
  title: React.ReactNode;
  description?: React.ReactNode;
  action?: React.ReactNode;
  className?: string;
}

export const EmptyState: React.FC<EmptyStateProps> = ({ icon, title, description, action, className }) => (
  <div className={cn("flex flex-col items-center justify-center gap-2 px-6 py-10 text-center", className)}>
    {icon && <div className="mb-1 text-label-3 [&_svg]:h-8 [&_svg]:w-8 [&_svg]:stroke-[1.5]">{icon}</div>}
    <div className="text-title3 text-label">{title}</div>
    {description && <p className="max-w-sm text-body text-label-2">{description}</p>}
    {action && <div className="mt-2">{action}</div>}
  </div>
);

export const Skeleton: React.FC<{ className?: string; style?: React.CSSProperties }> = ({ className, style }) => (
  <div className={cn("animate-shimmer rounded-[6px] bg-fill", className)} style={style} />
);

export const SkeletonText: React.FC<{ lines?: number; className?: string }> = ({ lines = 3, className }) => (
  <div className={cn("flex flex-col gap-2", className)}>
    {Array.from({ length: lines }).map((_, i) => (
      <Skeleton key={i} className="h-3" style={{ width: `${i === lines - 1 ? 60 : 100 - i * 6}%` }} />
    ))}
  </div>
);

/* ───────────────────────── Table helpers ───────────────────────── */

export const Table: React.FC<React.TableHTMLAttributes<HTMLTableElement>> = ({ className, ...rest }) => (
  <div className="w-full overflow-x-auto">
    <table className={cn("w-full border-collapse text-body", className)} {...rest} />
  </div>
);

export const THead: React.FC<React.HTMLAttributes<HTMLTableSectionElement>> = ({ className, ...rest }) => (
  <thead className={cn("hairline-b", className)} {...rest} />
);

export const TBody: React.FC<React.HTMLAttributes<HTMLTableSectionElement>> = ({ className, ...rest }) => (
  <tbody className={cn("[&>tr+tr]:shadow-[inset_0_0.5px_0_var(--separator)]", className)} {...rest} />
);

export const TR: React.FC<React.HTMLAttributes<HTMLTableRowElement> & { interactive?: boolean }> = ({
  className,
  interactive,
  ...rest
}) => <tr className={cn(interactive && "transition-colors hover:bg-fill", className)} {...rest} />;

export const TH: React.FC<React.ThHTMLAttributes<HTMLTableCellElement> & { numeric?: boolean }> = ({
  className,
  numeric,
  ...rest
}) => (
  <th
    className={cn(
      "h-7 whitespace-nowrap px-3 text-caption font-medium text-label-2",
      numeric ? "text-right" : "text-left",
      className
    )}
    {...rest}
  />
);

export const TD: React.FC<React.TdHTMLAttributes<HTMLTableCellElement> & { numeric?: boolean; muted?: boolean }> = ({
  className,
  numeric,
  muted,
  ...rest
}) => (
  <td
    className={cn(
      "h-9 px-3 align-middle",
      numeric && "text-right tabular-nums",
      muted ? "text-label-2" : "text-label",
      className
    )}
    {...rest}
  />
);
