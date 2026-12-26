import React from "react";

interface BrandMarkProps {
  className?: string;
}

/**
 * UnifyMem app icon (squircle). Served from public/unifymem-icon-256.png
 * (1024px master in public/unifymem-icon-1024.png).
 */
export const BrandMark: React.FC<BrandMarkProps> = ({ className = "h-8 w-8" }) => (
  <img
    src="/unifymem-icon-256.png"
    alt="UnifyMem"
    draggable={false}
    className={`shrink-0 select-none object-contain drop-shadow-[0_1px_1.5px_rgba(0,0,0,0.18)] ${className}`}
  />
);
