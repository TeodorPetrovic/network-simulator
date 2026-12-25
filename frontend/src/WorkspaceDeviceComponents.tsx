import { useEffect, useRef, useState } from "react";
import { Activity, Check, Pause, Pencil, Play, Plus, Power, Settings2, Terminal, Trash2 } from "lucide-react";
import type { Node, RuntimeTemplate } from "./api";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { canApplyLifecycle } from "./lifecycle";
import type { LifecycleAction } from "./lifecycle";
import { TemplateSettingsDialog } from "./TemplateSettingsDialog";
import { iconForType, imageName, templateDescription } from "./map/TopologyCanvas";

export function DeviceTemplateCard({ template, onAdd, onSave }: { template: RuntimeTemplate; onAdd: () => void; onSave: (id: string, patch: Record<string, unknown>) => Promise<void> }) {
  const Icon = iconForType(template.template_type);
  const [settingsOpen, setSettingsOpen] = useState(false);
  return <>
  <div className="group flex items-center gap-2 rounded-md border border-transparent px-2 py-2 hover:border-border hover:bg-accent/50" draggable onDragStart={(event) => {
    event.dataTransfer.effectAllowed = "copy";
    event.dataTransfer.setData("application/x-network-simulator-template", template.template_id);
    event.dataTransfer.setData("text/plain", template.name);
    event.dataTransfer.setDragImage(event.currentTarget, 24, 18);
  }}>
    <span className="grid size-8 shrink-0 place-items-center rounded-md bg-muted text-muted-foreground" draggable={false} style={{ pointerEvents: "none" }}><Icon size={17} /></span>
    <span className="flex min-w-0 flex-1 flex-col"><b className="truncate text-xs font-medium" title={template.name}>{template.name}</b><small className="truncate text-[11px] text-muted-foreground">{templateDescription(template)}</small></span>
    <Button variant="ghost" size="icon-xs" onClick={() => setSettingsOpen(true)} aria-label={`Configure ${template.name} template`} title="Configure template"><Settings2 /></Button>
    <Button variant="ghost" size="icon-xs" onClick={onAdd} aria-label={`Add ${template.name}`} title="Add to topology"><Plus /></Button>
  </div>
    <TemplateSettingsDialog template={template} open={settingsOpen} onOpenChange={setSettingsOpen} onSave={onSave} />
  </>;
}

export function RenameNodeDialog({ node, open, onOpenChange, onRename }: {
  node: Node | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onRename: (id: string, name: string) => void | Promise<void>;
}) {
  const [name, setName] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open || !node) return;
    setName(node.name);
    setError("");
    setSaving(false);
    const focus = () => {
      inputRef.current?.focus();
      inputRef.current?.select();
    };
    focus();
    const timer = window.setTimeout(focus, 0);
    return () => window.clearTimeout(timer);
  }, [open, node]);

  async function save() {
    if (!node || saving) return;
    const trimmed = name.trim();
    if (!trimmed) { setError("Enter a device name."); return; }
    if (trimmed === node.name) { onOpenChange(false); return; }
    setSaving(true);
    setError("");
    try {
      await onRename(node.node_id, trimmed);
      onOpenChange(false);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not rename device.");
    } finally {
      setSaving(false);
    }
  }

  return <Dialog open={open} onOpenChange={(next) => { if (!saving) onOpenChange(next); }}>
    <DialogContent showCloseButton={false}>
      <DialogHeader>
        <DialogTitle>Edit device name</DialogTitle>
        <DialogDescription>Enter a new name for {node?.name ?? "this device"}.</DialogDescription>
      </DialogHeader>
      <Input
        ref={inputRef}
        data-rename-node
        autoFocus
        aria-label="Device name"
        value={name}
        disabled={saving}
        onChange={(event) => { setName(event.target.value); setError(""); }}
        onKeyDown={(event) => {
          if (event.key === "Enter") { event.preventDefault(); void save(); }
          if (event.key === "Escape") { event.preventDefault(); if (!saving) onOpenChange(false); }
        }}
      />
      {error && <p role="alert" className="text-xs text-destructive">{error}</p>}
      <DialogFooter>
        <Button type="button" variant="outline" disabled={saving} onClick={() => onOpenChange(false)}>Cancel</Button>
        <Button type="button" disabled={saving || !name.trim()} onClick={() => void save()}>{saving ? "Saving…" : "Save"}</Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>;
}

export function NodeInspector({ node, onLifecycle, onOpenConsole, onRename, onConfigure, onDelete }: {
  node: Node;
  onLifecycle: (id: string, action: LifecycleAction) => void;
  onOpenConsole: (node: Node, auxiliary?: boolean) => void;
  onRename: (id: string, name: string) => void | Promise<void>;
  onConfigure: () => void;
  onDelete: () => void;
}) {
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(node.name);
  const [saving, setSaving] = useState(false);
  const canOpenConsole = ["docker", "qemu", "vpcs", "dynamips"].includes(node.node_type ?? "") && node.status === "started";

  async function saveName() {
    const trimmed = name.trim();
    if (!trimmed || trimmed === node.name) { setEditing(false); setName(node.name); return; }
    setSaving(true);
    try { await onRename(node.node_id, trimmed); setEditing(false); }
    catch { /* The parent reports the controller error in the application status area. */ }
    finally { setSaving(false); }
  }

  const configurable = ["qemu", "docker", "vpcs", "dynamips", "iou", "ethernet_switch", "ethernet_hub", "hub", "cloud", "nat"].includes(node.node_type ?? "");
  const num = (v: unknown) => (typeof v === "number" || (typeof v === "string" && v !== "") ? v : null);
  const cpus = num(node.cpus ?? (node as Record<string, unknown>).vcpus), ram = num(node.ram ?? node.memory);
  const resources = [Number(cpus) > 0 ? `${cpus} CPU` : null, Number(ram) > 0 ? `${ram} MB RAM` : null].filter(Boolean).join(" · ");
  const rows: [string, string][] = [["Type", node.node_type ?? "device"], ["Image", imageName(node)], ...(resources ? [["Limits", resources] as [string, string]] : []), ["ID", node.node_id.slice(0, 8)]];
  const tone = node.status === "started" ? "bg-success/15 text-success" : "bg-muted text-muted-foreground";
  return <div className="border-y border-l-2 border-l-primary bg-primary/5 px-3 py-2 text-xs">
    <div className="flex items-center gap-1.5">
      {editing ? <><Input data-rename-node autoFocus className="h-6 text-xs" value={name} onChange={(event) => setName(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") void saveName(); if (event.key === "Escape") { setEditing(false); setName(node.name); } }} aria-label="Device name" /><Button size="icon-xs" disabled={saving || !name.trim()} onClick={() => void saveName()} aria-label="Save device name"><Check /></Button></> : <><h3 className="min-w-0 truncate text-sm font-semibold" title={node.name}>{node.name}</h3><span className={`shrink-0 rounded-full px-2 py-0.5 text-[10px] font-medium capitalize ${tone}`}>{node.status ?? "stopped"}</span><span className="ml-auto flex shrink-0"><Button variant="ghost" size="icon-xs" onClick={() => { setName(node.name); setEditing(true); }} aria-label="Rename device"><Pencil /></Button><Button variant="ghost" size="icon-xs" onClick={onDelete} aria-label="Delete device"><Trash2 /></Button></span></>}
    </div>
    <dl className="mt-2 grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1">{rows.map(([k, v]) => <div key={k} className="contents"><dt className="text-muted-foreground">{k}</dt><dd className="min-w-0 break-words font-medium" title={v}>{v}</dd></div>)}</dl>
    {node.runtime_supported === false && <p role="status" className="mt-1 text-destructive">Runtime unavailable</p>}
    {node.node_type === "iou" && node.runtime_supported === false && <p role="status" className="mt-1 text-warning">IOU configuration is saved with this project. Install an IOU runtime binary to start this node.</p>}
    <div className="mt-2 grid grid-cols-2 gap-1 [&>button]:w-full">
      {configurable && <Button variant="outline" size="xs" onClick={onConfigure}><Settings2 />Configure</Button>}
      {canApplyLifecycle(node, "start") && <Button size="xs" disabled={Boolean(node.runtime_missing || node.image_missing)} onClick={() => onLifecycle(node.node_id, "start")}><Play />Start</Button>}
      {canApplyLifecycle(node, "stop") && <Button variant="outline" size="xs" onClick={() => onLifecycle(node.node_id, "stop")}><Power />Stop</Button>}
      {canOpenConsole && <Button variant="outline" size="xs" onClick={() => onOpenConsole(node)}><Terminal />Open console</Button>}
      {canApplyLifecycle(node, "suspend") && <Button variant="outline" size="xs" onClick={() => onLifecycle(node.node_id, "suspend")} aria-label="Suspend device"><Pause />Suspend</Button>}
      {canApplyLifecycle(node, "reload") && <Button variant="outline" size="xs" onClick={() => onLifecycle(node.node_id, "reload")} aria-label="Restart device"><Activity />Restart</Button>}
    </div>
  </div>;
}
