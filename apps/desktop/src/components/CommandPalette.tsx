import React, { useEffect, useMemo, useRef, useState } from "react";
import { ArrowDownToLine, CornerDownLeft, Flame, Moon, RefreshCw, Search, SunMoon, Sun, MonitorSmartphone } from "lucide-react";
import { NAV_ITEMS, type SectionId } from "./Sidebar";
import { Kbd, Sheet, cn } from "./ui";
import { setAppearance, cycleAppearance } from "../theme";

interface Command {
  id: string;
  group: string;
  label: string;
  icon: React.ReactNode;
  shortcut?: string;
  keywords?: string;
  run: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  onNavigate: (id: SectionId) => void;
  onUnloadIdle: () => void;
  onPurge: () => void;
  onSearchMemory: (query: string) => void;
  onRefresh: () => void;
  onAppearanceChanged?: (label: string) => void;
}

const ic = "h-4 w-4 stroke-[1.6]";

export const CommandPalette: React.FC<CommandPaletteProps> = ({
  open,
  onClose,
  onNavigate,
  onUnloadIdle,
  onPurge,
  onSearchMemory,
  onRefresh,
  onAppearanceChanged,
}) => {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setIndex(0);
    }
  }, [open]);

  const commands = useMemo<Command[]>(() => {
    const nav: Command[] = NAV_ITEMS.map((n, i) => ({
      id: `go-${n.id}`,
      group: "Go to",
      label: n.label,
      icon: n.icon,
      shortcut: `⌘${i + 1}`,
      run: () => onNavigate(n.id),
    }));
    const actions: Command[] = [
      { id: "unload-idle", group: "Actions", label: "Unload idle models", icon: <ArrowDownToLine className={ic} />, keywords: "free evict", run: onUnloadIdle },
      { id: "purge", group: "Actions", label: "Purge model memory…", icon: <Flame className={ic} />, keywords: "free ram unload all", run: onPurge },
      { id: "refresh", group: "Actions", label: "Refresh status", icon: <RefreshCw className={ic} />, keywords: "reload telemetry", run: onRefresh },
      {
        id: "appearance-cycle",
        group: "Appearance",
        label: "Toggle appearance",
        icon: <SunMoon className={ic} />,
        keywords: "theme dark light mode",
        run: () => {
          const next = cycleAppearance();
          onAppearanceChanged?.(next === "system" ? "System" : next === "dark" ? "Dark" : "Light");
        },
      },
      { id: "appearance-light", group: "Appearance", label: "Use light appearance", icon: <Sun className={ic} />, keywords: "theme", run: () => { setAppearance("light"); onAppearanceChanged?.("Light"); } },
      { id: "appearance-dark", group: "Appearance", label: "Use dark appearance", icon: <Moon className={ic} />, keywords: "theme", run: () => { setAppearance("dark"); onAppearanceChanged?.("Dark"); } },
      { id: "appearance-system", group: "Appearance", label: "Match system appearance", icon: <MonitorSmartphone className={ic} />, keywords: "theme auto", run: () => { setAppearance("system"); onAppearanceChanged?.("System"); } },
    ];
    return [...nav, ...actions];
  }, [onNavigate, onUnloadIdle, onPurge, onRefresh, onAppearanceChanged]);

  const results = useMemo<Command[]>(() => {
    const q = query.trim().toLowerCase();
    const filtered = q
      ? commands.filter((c) => `${c.group} ${c.label} ${c.keywords ?? ""}`.toLowerCase().includes(q))
      : commands;
    const search: Command[] = q
      ? [
          {
            id: "search-memory",
            group: "Memory",
            label: `Search memory for “${query.trim()}”`,
            icon: <Search className={ic} />,
            run: () => onSearchMemory(query.trim()),
          },
        ]
      : [];
    return [...filtered, ...search];
  }, [commands, query, onSearchMemory]);

  useEffect(() => {
    setIndex((i) => Math.min(i, Math.max(0, results.length - 1)));
  }, [results.length]);

  useEffect(() => {
    listRef.current?.querySelector<HTMLElement>(`[data-index="${index}"]`)?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const execute = (c?: Command) => {
    if (!c) return;
    onClose();
    window.setTimeout(c.run, 0);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setIndex((i) => (results.length ? (i + 1) % results.length : 0));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setIndex((i) => (results.length ? (i - 1 + results.length) % results.length : 0));
    } else if (e.key === "Enter") {
      e.preventDefault();
      execute(results[index]);
    }
  };

  let lastGroup = "";
  return (
    <Sheet open={open} onClose={onClose} width={560} className="overflow-hidden">
      <div onKeyDown={onKeyDown}>
        <div className="flex items-center gap-2.5 px-4 hairline-b">
          <Search className="h-[18px] w-[18px] shrink-0 stroke-[1.75] text-label-3" />
          <input
            data-autofocus
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setIndex(0);
            }}
            placeholder="Search commands, or type to search memory…"
            className="h-12 w-full bg-transparent text-[15px] text-label outline-none placeholder:text-label-3"
            aria-label="Command"
          />
          <Kbd>esc</Kbd>
        </div>
        <div ref={listRef} className="max-h-[360px] overflow-y-auto p-1.5" role="listbox">
          {results.length === 0 && <div className="px-3 py-8 text-center text-body text-label-2">No matching commands</div>}
          {results.map((c, i) => {
            const header = c.group !== lastGroup ? c.group : null;
            lastGroup = c.group;
            const selected = i === index;
            return (
              <React.Fragment key={c.id}>
                {header && <div className="px-2.5 pb-1 pt-2 text-caption font-medium text-label-3">{header}</div>}
                <button
                  type="button"
                  role="option"
                  aria-selected={selected}
                  data-index={i}
                  onMouseMove={() => setIndex(i)}
                  onClick={() => execute(c)}
                  className={cn(
                    "flex h-8 w-full items-center gap-2.5 rounded-[6px] px-2.5 text-left text-body",
                    selected ? "bg-accent text-white" : "text-label"
                  )}
                >
                  <span className={cn("flex w-4 justify-center [&_svg]:h-4 [&_svg]:w-4", selected ? "text-white" : "text-label-2")}>{c.icon}</span>
                  <span className="flex-1 truncate">{c.label}</span>
                  {c.shortcut && <span className={cn("text-caption", selected ? "text-white/80" : "text-label-3")}>{c.shortcut}</span>}
                  {selected && <CornerDownLeft className="h-3.5 w-3.5 stroke-[2] text-white/80" />}
                </button>
              </React.Fragment>
            );
          })}
        </div>
      </div>
    </Sheet>
  );
};
