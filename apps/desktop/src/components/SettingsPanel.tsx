import React, { useState } from "react";
import { Info, Network, Paintbrush, Route, Shield, Users, ExternalLink } from "lucide-react";
import { version as APP_VERSION } from "../../package.json";
import { useTheme, type Appearance } from "../theme";
import { BrandMark } from "./BrandMark";
import { Badge, GroupedList, ListRow, Section, Toggle, cn } from "./ui";

export type SettingsSection = "appearance" | "routing" | "gateway" | "privacy" | "about";

interface SettingsPanelProps {
  section: SettingsSection;
  onSectionChange: (s: SettingsSection) => void;
  /** Composed existing views. */
  routing: React.ReactNode;
  gateway: React.ReactNode;
  privacy: React.ReactNode;
  hostname?: string;
  chip?: string;
  onNotify?: (m: string, tone?: "success" | "warn") => void;
}

const NAV: { id: SettingsSection; label: string; icon: React.ReactNode; iconBg: string }[] = [
  { id: "appearance", label: "Appearance", icon: <Paintbrush />, iconBg: "bg-indigo" },
  { id: "routing", label: "Routing", icon: <Route />, iconBg: "bg-warning" },
  { id: "gateway", label: "Gateway & API", icon: <Network />, iconBg: "bg-accent" },
  { id: "privacy", label: "Privacy & MCP", icon: <Shield />, iconBg: "bg-success" },
  { id: "about", label: "About", icon: <Info />, iconBg: "bg-label-3" },
];

const AppearanceTile: React.FC<{ value: Appearance; label: string; selected: boolean; onSelect: () => void }> = ({
  value,
  label,
  selected,
  onSelect,
}) => {
  const light = (
    <div className="flex h-full w-full overflow-hidden rounded-[6px] bg-[#F5F5F7]">
      <div className="w-1/3 bg-[#E8E8ED]" />
      <div className="flex-1 p-1.5">
        <div className="h-2 w-3/4 rounded-sm bg-white shadow-[0_0_0_0.5px_rgba(0,0,0,0.08)]" />
        <div className="mt-1 h-5 rounded-sm bg-white shadow-[0_0_0_0.5px_rgba(0,0,0,0.08)]" />
      </div>
    </div>
  );
  const dark = (
    <div className="flex h-full w-full overflow-hidden rounded-[6px] bg-[#1C1C1E]">
      <div className="w-1/3 bg-[#2A2A2C]" />
      <div className="flex-1 p-1.5">
        <div className="h-2 w-3/4 rounded-sm bg-[#3A3A3C]" />
        <div className="mt-1 h-5 rounded-sm bg-[#2C2C2E]" />
      </div>
    </div>
  );
  return (
    <button type="button" onClick={onSelect} className="flex flex-col items-center gap-1.5" aria-pressed={selected} aria-label={`${label} appearance`} title={label}>
      <div
        className={cn(
          "h-[54px] w-[78px] rounded-[9px] p-[3px] transition-shadow",
          selected ? "shadow-[0_0_0_2.5px_rgb(var(--c-accent))]" : "shadow-[0_0_0_1px_var(--separator-strong)]"
        )}
      >
        {value === "light" ? light : value === "dark" ? dark : (
          <div className="relative h-full w-full overflow-hidden rounded-[6px]">
            {light}
            <div className="absolute inset-0 [clip-path:polygon(100%_0,100%_100%,0_100%)]">{dark}</div>
          </div>
        )}
      </div>
      <span className={cn("text-callout", selected ? "font-medium text-label" : "text-label-2")}>{label}</span>
    </button>
  );
};

const AppearanceSettings: React.FC = () => {
  const { appearance, setAppearance, reduceMotion, setReduceMotion } = useTheme();
  return (
    <div className="flex flex-col gap-6">
      <GroupedList footer="Auto follows the macOS appearance. Keyboard: ⌘K opens the command palette, ⌘1–⌘6 switch sections.">
        <div className="flex items-center justify-between gap-6 px-4 py-4">
          <span className="text-body text-label">Theme</span>
          <div className="flex gap-5">
            <AppearanceTile value="light" label="Light" selected={appearance === "light"} onSelect={() => setAppearance("light")} />
            <AppearanceTile value="dark" label="Dark" selected={appearance === "dark"} onSelect={() => setAppearance("dark")} />
            <AppearanceTile value="system" label="Auto" selected={appearance === "system"} onSelect={() => setAppearance("system")} />
          </div>
        </div>
        <ListRow
          title="Reduce motion"
          subtitle="Turns off animated transitions and progress shimmer"
          accessory={<Toggle checked={reduceMotion} onChange={setReduceMotion} label="Reduce motion" />}
        />
      </GroupedList>
    </div>
  );
};

const LINKS = [
  { label: "Website & source code", href: "https://github.com/unifymem/unifymem" },
  { label: "Release notes", href: "https://github.com/unifymem/unifymem/blob/main/CHANGELOG.md" },
  { label: "Report an issue", href: "https://github.com/unifymem/unifymem/issues" },
  { label: "Privacy policy", href: "https://github.com/unifymem/unifymem/blob/main/docs/PRIVACY.md" },
];

type Notify = (m: string, tone?: "success" | "warn") => void;

/** No opener plugin in the Tauri shell: in the app we copy the link; in a browser we open it. */
const openExternal = async (href: string, onNotify?: Notify) => {
  if ((window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__) {
    try {
      await navigator.clipboard.writeText(href);
      onNotify?.("Link copied to clipboard");
    } catch {
      onNotify?.(href, "warn");
    }
    return;
  }
  window.open(href, "_blank", "noopener");
};

const AboutSettings: React.FC<{ hostname?: string; chip?: string; onNotify?: Notify }> = ({ hostname, chip, onNotify }) => (
  <div className="flex flex-col gap-6">
    <div className="flex flex-col items-center gap-2 py-4 text-center">
      <BrandMark className="h-20 w-20" />
      <div className="text-title2 text-label">UnifyMem</div>
      <div className="text-body text-label-2">Version {APP_VERSION}</div>
      <div className="max-w-sm text-callout text-label-3">
        The private AI brain for your home — one memory pool, one gateway and one memory for every model on your Macs.
      </div>
    </div>
    <GroupedList>
      <ListRow title="Version" detail={APP_VERSION} />
      {hostname && <ListRow title="This Mac" detail={hostname} />}
      {chip && <ListRow title="Chip" detail={chip} />}
      <ListRow title="License" detail="MIT or Apache-2.0" />
    </GroupedList>
    <GroupedList>
      {LINKS.map((l) => (
        <ListRow
          key={l.href}
          title={l.label}
          onClick={() => void openExternal(l.href, onNotify)}
          accessory={<ExternalLink className="h-3.5 w-3.5 stroke-[1.75] text-label-3" />}
        />
      ))}
    </GroupedList>
    <GroupedList header="Acknowledgements" footer="Each dependency is used under its own open-source license.">
      <ListRow title="Tauri" subtitle="Apache-2.0 / MIT" />
      <ListRow title="React" subtitle="MIT" />
      <ListRow title="Tailwind CSS" subtitle="MIT" />
      <ListRow title="Lucide icons" subtitle="ISC" />
      <ListRow title="SQLite" subtitle="Public domain" />
    </GroupedList>
  </div>
);

export const SettingsPanel: React.FC<SettingsPanelProps> = ({
  section,
  onSectionChange,
  routing,
  gateway,
  privacy,
  hostname,
  chip,
  onNotify,
}) => {
  const [familyHint, setFamilyHint] = useState(false);
  const current = NAV.find((n) => n.id === section) ?? NAV[0];
  return (
    <div className="flex gap-6">
      <nav className="sticky top-0 w-[208px] shrink-0 self-start" aria-label="Settings sections">
        <GroupedList>
          {NAV.map((n) => (
            <ListRow
              key={n.id}
              icon={n.icon}
              iconBg={n.iconBg}
              title={n.label}
              selected={n.id === section}
              onClick={() => onSectionChange(n.id)}
            />
          ))}
        </GroupedList>
        <GroupedList className="mt-4" footer={familyHint ? "Members, roles and private spaces arrive in v0.7." : undefined}>
          <div onMouseEnter={() => setFamilyHint(true)} onMouseLeave={() => setFamilyHint(false)}>
            <ListRow
              icon={<Users />}
              iconBg="bg-purple"
              title="Family"
              disabled
              accessory={<Badge>v0.7</Badge>}
            />
          </div>
        </GroupedList>
      </nav>
      <div className="min-w-0 flex-1">
        <Section title={current.label} className="gap-3">
          {section === "appearance" && <AppearanceSettings />}
          {section === "routing" && routing}
          {section === "gateway" && gateway}
          {section === "privacy" && privacy}
          {section === "about" && <AboutSettings hostname={hostname} chip={chip} onNotify={onNotify} />}
        </Section>
      </div>
    </div>
  );
};
