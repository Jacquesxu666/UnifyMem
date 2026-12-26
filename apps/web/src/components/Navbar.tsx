import { useState } from "react";
import { Download, Github, Menu, Moon, Sun, X } from "lucide-react";
import type { SiteContent } from "../content";
import { SITE_CONFIG, type Lang, type ThemeMode } from "../siteConfig";

interface NavbarProps {
  content: SiteContent;
  lang: Lang;
  onToggleLang: () => void;
  theme: ThemeMode;
  onToggleTheme: () => void;
}

export function Navbar({
  content,
  lang,
  onToggleLang,
  theme,
  onToggleTheme,
}: NavbarProps) {
  const [menuOpen, setMenuOpen] = useState(false);

  const navItems = [
    { href: "#features", label: content.nav.features },
    { href: "#preview", label: content.nav.preview },
    { href: "#privacy", label: content.nav.privacy },
    { href: "#pricing", label: content.nav.pricing },
    { href: "#faq", label: content.nav.faq },
  ];

  return (
    <header className="glass-nav sticky top-0 z-40 border-b border-separator">
      <div className="mx-auto flex h-14 max-w-6xl items-center justify-between px-4 sm:px-6">
        <a
          href="#top"
          className="flex items-center gap-2.5 text-label transition-opacity hover:opacity-80"
        >
          <img
            src="/icon.png"
            alt="UnifyMem"
            className="h-7 w-7 rounded-[7px] shadow-control"
          />
          <span className="text-[15px] font-semibold tracking-tight">UnifyMem</span>
          <span className="hidden rounded-full bg-fill px-2 py-0.5 text-[11px] font-medium text-label-2 sm:inline-flex">
            {SITE_CONFIG.version}
          </span>
        </a>

        <nav className="hidden items-center gap-6 md:flex" aria-label="Primary">
          {navItems.map((item) => (
            <a
              key={item.href}
              href={item.href}
              className="text-[13px] font-medium text-label-2 transition-colors hover:text-label"
            >
              {item.label}
            </a>
          ))}
        </nav>

        <div className="flex items-center gap-1.5 sm:gap-2">
          <button
            type="button"
            onClick={onToggleLang}
            className="inline-flex h-8 items-center rounded-control px-2.5 text-[12px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
            aria-label="Switch language"
          >
            {lang === "en" ? "中文" : "EN"}
          </button>

          <button
            type="button"
            onClick={onToggleTheme}
            className="inline-flex h-8 w-8 items-center justify-center rounded-control text-label-2 transition-colors hover:bg-fill hover:text-label"
            aria-label="Toggle appearance"
          >
            {theme === "dark" ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
          </button>

          <a
            href={SITE_CONFIG.githubUrl}
            target="_blank"
            rel="noreferrer"
            className="hidden h-8 items-center gap-1.5 rounded-control px-2.5 text-[12px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label sm:inline-flex"
            aria-label={content.nav.github}
          >
            <Github className="h-4 w-4" />
            <span className="hidden lg:inline">{content.nav.github}</span>
          </a>

          <a
            href={SITE_CONFIG.dmgUrl}
            className="hidden h-8 items-center gap-1.5 rounded-control bg-accent px-3 text-[12px] font-semibold text-white shadow-control transition-opacity hover:opacity-90 sm:inline-flex"
          >
            <Download className="h-3.5 w-3.5" />
            {content.nav.download}
          </a>

          <button
            type="button"
            onClick={() => setMenuOpen((open) => !open)}
            className="inline-flex h-8 w-8 items-center justify-center rounded-control text-label-2 transition-colors hover:bg-fill hover:text-label md:hidden"
            aria-label="Toggle menu"
            aria-expanded={menuOpen}
          >
            {menuOpen ? <X className="h-4 w-4" /> : <Menu className="h-4 w-4" />}
          </button>
        </div>
      </div>

      {menuOpen && (
        <div className="border-t border-separator bg-surface px-4 py-3 md:hidden">
          <div className="flex flex-col gap-1">
            {navItems.map((item) => (
              <a
                key={item.href}
                href={item.href}
                onClick={() => setMenuOpen(false)}
                className="rounded-control px-3 py-2 text-[14px] font-medium text-label-2 transition-colors hover:bg-fill hover:text-label"
              >
                {item.label}
              </a>
            ))}
            <div className="mt-2 flex items-center gap-2 border-t border-separator pt-3">
              <a
                href={SITE_CONFIG.githubUrl}
                target="_blank"
                rel="noreferrer"
                className="inline-flex flex-1 items-center justify-center gap-1.5 rounded-control bg-fill px-3 py-2 text-[13px] font-medium text-label"
              >
                <Github className="h-4 w-4" />
                {content.nav.github}
              </a>
              <a
                href={SITE_CONFIG.dmgUrl}
                className="inline-flex flex-1 items-center justify-center gap-1.5 rounded-control bg-accent px-3 py-2 text-[13px] font-semibold text-white"
              >
                <Download className="h-3.5 w-3.5" />
                {content.nav.download}
              </a>
            </div>
          </div>
        </div>
      )}
    </header>
  );
}
