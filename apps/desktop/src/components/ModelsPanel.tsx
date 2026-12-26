import React from "react";
import { Cpu, HardDrive, Library } from "lucide-react";
import { SegmentedControl } from "./ui";

export type ModelsTab = "engines" | "library" | "disk";

interface ModelsPanelProps {
  tab: ModelsTab;
  onTabChange: (tab: ModelsTab) => void;
  /** Composed existing views: MemoryTelemetry + EngineGrid, ModelLibrary, AssetsPanel. */
  engines: React.ReactNode;
  library: React.ReactNode;
  disk: React.ReactNode;
}

export const MODELS_TABS: { value: ModelsTab; label: string; icon: React.ReactNode }[] = [
  { value: "engines", label: "Engines", icon: <Cpu /> },
  { value: "library", label: "Library", icon: <Library /> },
  { value: "disk", label: "Disk", icon: <HardDrive /> },
];

export const ModelsPanel: React.FC<ModelsPanelProps> = ({ tab, onTabChange, engines, library, disk }) => (
  <div className="flex flex-col gap-5">
    <div className="flex justify-center">
      <SegmentedControl aria-label="Models view" value={tab} onChange={onTabChange} options={MODELS_TABS} />
    </div>
    {tab === "engines" && <div className="flex flex-col gap-6">{engines}</div>}
    {tab === "library" && library}
    {tab === "disk" && disk}
  </div>
);
