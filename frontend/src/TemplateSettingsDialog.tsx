import { useEffect, useState } from "react";
import type { FormEvent } from "react";
import type { RuntimeTemplate } from "./api";
import { SettingsDialog, SettingsSection, type SettingsTab } from "@/components/settings-dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { dockerImageError } from "./dockerImage";

const DYNAMIPS_PLATFORMS = ["c1700", "c2600", "c2691", "c3600", "c3725", "c3745", "c7200"];
const CHASSIS: Record<string, string[]> = {
  c1700: ["1720", "1721", "1750", "1751", "1760"],
  c2600: ["2610", "2611", "2620", "2610XM", "2620XM", "2650XM", "2621", "2611XM", "2621XM", "2651XM"],
  c3600: ["3620", "3640", "3660"],
};
const chassisDefault: Record<string, string> = { c1700: "1760", c2600: "2610", c3600: "3640" };
const ramDefault: Record<string, number> = { c1700: 160, c2600: 160, c2691: 192, c3600: 192, c3725: 128, c3745: 256, c7200: 512 };
const nvramDefault: Record<string, number> = { c1700: 128, c2600: 128, c2691: 256, c3600: 128, c3725: 256, c3745: 256, c7200: 512 };
function defaultSlot0(platform: string, chassis: string) {
  if (platform === "c1700") return "C1700-MB-1FE";
  if (platform === "c2600") return chassis === "2611" ? "C2600-MB-2E" : ["2620", "2610XM", "2620XM", "2650XM"].includes(chassis) ? "C2600-MB-1FE" : ["2621", "2611XM", "2621XM", "2651XM"].includes(chassis) ? "C2600-MB-2FE" : "C2600-MB-1E";
  if (platform === "c3600") return chassis === "3660" ? "Leopard-2FE" : "NM-1FE-TX";
  if (["c2691", "c3725", "c3745"].includes(platform)) return "GT96100-FE";
  return "C7200-IO-FE";
}

export function TemplateSettingsDialog({ template, open, onOpenChange, onSave }: {
  template: RuntimeTemplate;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSave: (id: string, patch: Record<string, unknown>) => Promise<void>;
}) {
  const [draft, setDraft] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    setDraft({
      name: template.name,
      adapters: String("adapters" in template ? template.adapters : 1),
      memory: String("memory" in template ? template.memory : 0),
      cpus: String("cpus" in template ? template.cpus : 0),
      ...(template.template_type === "qemu" ? {
        adapter_type: template.adapter_type ?? "e1000",
        hda_disk_interface: template.hda_disk_interface ?? "ide",
        boot_priority: template.boot_priority ?? "c",
      } : {}),
      ...(template.template_type === "docker" ? {
        image: template.image ?? "",
        start_command: template.start_command ?? "",
        environment: template.environment ?? "",
        extra_hosts: template.extra_hosts ?? "",
        extra_volumes: (template.extra_volumes ?? []).join("\n"),
      } : {}),
      ...(template.template_type === "dynamips" ? {
        platform: template.platform,
        chassis: template.chassis || chassisDefault[template.platform] || "",
        slot0: template.slot0 ?? defaultSlot0(template.platform, template.chassis ?? chassisDefault[template.platform] ?? ""),
        memory: String(template.memory ?? ramDefault[template.platform] ?? 512),
        nvram: String(template.nvram),
        idlepc: template.idlepc,
      } : {}),
      ...(template.template_type === "vpcs" ? { startup_script: template.startup_script ?? "" } : {}),
    });
    setError("");
  }, [open, template]);

  const field = (name: string, label: string, type = "text", helper?: string, error?: string) => <div className="grid min-w-0 content-start gap-2" key={name}>
    <Label htmlFor={`template-${template.template_id}-${name}`}>{label}</Label>
    <Input id={`template-${template.template_id}-${name}`} type={type} required={name === "name" || name === "image" || type === "number"} step={name === "cpus" && template.template_type === "docker" ? "0.25" : undefined} value={draft[name] ?? ""} min={type === "number" ? "0" : undefined} aria-invalid={error ? true : undefined} aria-describedby={error ? `template-${template.template_id}-${name}-error` : undefined} onChange={(event) => setDraft((current) => ({ ...current, [name]: event.target.value }))} />
    {error && <span id={`template-${template.template_id}-${name}-error`} role="alert" className="text-xs text-destructive">{error}</span>}
    {helper && !error && <span className="text-xs text-muted-foreground">{helper}</span>}
  </div>;
  const selectField = (name: string, label: string, values: string[]) => <div className="grid min-w-0 content-start gap-2" key={name}>
    <Label>{label}</Label>
    <Select value={draft[name] ?? values[0]} onValueChange={(value) => setDraft((current) => ({ ...current, [name]: value }))}>
      <SelectTrigger aria-label={label}><SelectValue /></SelectTrigger>
      <SelectContent position="popper" align="start">{values.map((value) => <SelectItem key={value} value={value}>{value}</SelectItem>)}</SelectContent>
    </Select>
  </div>;
  const textArea = (name: string, label: string, helper: string) => <div className="grid min-w-0 content-start gap-2" key={name}>
    <Label htmlFor={`template-${template.template_id}-${name}`}>{label}</Label>
    <Textarea id={`template-${template.template_id}-${name}`} value={draft[name] ?? ""} onChange={(event) => setDraft((current) => ({ ...current, [name]: event.target.value }))} className="min-h-24 font-mono text-xs leading-relaxed" rows={name === "start_command" ? 3 : 6} />
    <span className="text-xs text-muted-foreground">{helper}</span>
  </div>;

  const changeDynamipsPlatform = (platform: string) => {
    const chassis = chassisDefault[platform] ?? "";
    setDraft((current) => ({ ...current, platform, chassis, slot0: defaultSlot0(platform, chassis), memory: String(ramDefault[platform] ?? 512), nvram: String(nvramDefault[platform] ?? 128) }));
  };

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const imageError = template.template_type === "docker" ? dockerImageError(draft.image) : "";
    if (imageError) { setError(imageError); return; }
    setSaving(true);
    setError("");
    const patch: Record<string, unknown> = { name: draft.name?.trim() };
    if (template.template_type === "qemu" || template.template_type === "docker") patch.adapters = Number(draft.adapters);
    if (template.template_type === "qemu" || template.template_type === "docker" || template.template_type === "dynamips") patch.memory = Number(draft.memory);
    if (template.template_type === "qemu") {
      patch.cpus = Number(draft.cpus);
      patch.adapter_type = draft.adapter_type;
      patch.hda_disk_interface = draft.hda_disk_interface;
      patch.boot_priority = draft.boot_priority;
    } else if (template.template_type === "docker") {
      patch.cpus = Number(draft.cpus);
      patch.image = draft.image ?? "";
      patch.start_command = draft.start_command ?? "";
      patch.environment = draft.environment ?? "";
      patch.extra_hosts = draft.extra_hosts ?? "";
      patch.extra_volumes = (draft.extra_volumes ?? "").split("\n").map((path) => path.trim()).filter(Boolean);
    } else if (template.template_type === "dynamips") {
      patch.platform = draft.platform;
      patch.chassis = draft.chassis ?? "";
      patch.slot0 = draft.slot0;
      patch.nvram = Number(draft.nvram);
      patch.idlepc = draft.idlepc;
    } else if (template.template_type === "vpcs") {
      patch.startup_script = draft.startup_script ?? "";
    }
    try {
      await onSave(template.template_id, patch);
      onOpenChange(false);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not save template settings");
    } finally {
      setSaving(false);
    }
  }

  const kind = template.template_type;
  const imageError = kind === "docker" ? dockerImageError(draft.image) : "";
  const tabs: SettingsTab[] = [{ id: "general", label: "General", content: <>
    <SettingsSection title="Template identity">{field("name", "Template name")}{kind === "docker" && field("image", "Docker image", "text", "Reference of an installed Docker image, for example alpine:latest.", imageError)}</SettingsSection>
    {(["qemu", "docker", "dynamips"].includes(kind)) && <SettingsSection title="Compute resources" columns>
      {field("memory", kind === "docker" ? "Memory limit (MB)" : "RAM (MB)", "number", kind === "docker" ? "0 means no Docker memory limit." : undefined)}
      {(kind === "qemu" || kind === "docker") && field("cpus", kind === "qemu" ? "vCPUs" : "CPU limit", "number", kind === "docker" ? "0 means no Docker CPU limit." : undefined)}
      {kind === "dynamips" && field("nvram", "NVRAM (KB)", "number")}
    </SettingsSection>}
    {kind === "dynamips" && <SettingsSection title="Router platform" columns>
      <div className="grid min-w-0 gap-2"><Label>Dynamips platform</Label><Select value={draft.platform ?? template.platform} onValueChange={changeDynamipsPlatform}><SelectTrigger aria-label="Dynamips platform"><SelectValue /></SelectTrigger><SelectContent position="popper" align="start">{DYNAMIPS_PLATFORMS.map((value) => <SelectItem key={value} value={value}>{value}</SelectItem>)}</SelectContent></Select></div>
      {CHASSIS[draft.platform ?? template.platform] && selectField("chassis", "Chassis", CHASSIS[draft.platform ?? template.platform])}
    </SettingsSection>}
  </> }];
  if (kind === "qemu" || kind === "docker" || kind === "dynamips") tabs.push({ id: "network", label: "Network", content: <SettingsSection title="Network adapters" columns>
    {kind === "dynamips" ? field("slot0", "Slot 0 adapter") : field("adapters", "Network adapters", "number")}
    {kind === "qemu" && selectField("adapter_type", "Network adapter model", ["e1000", "virtio-net-pci", "rtl8139", "vmxnet3"])}
    {kind === "docker" && <div className="sm:col-span-2">{textArea("extra_hosts", "Extra hosts", "One host:address entry per line.")}</div>}
  </SettingsSection> });
  if (kind === "qemu") tabs.push({ id: "storage", label: "Storage & boot", content: <SettingsSection title="Disk and boot defaults" columns>
    {selectField("hda_disk_interface", "Primary disk interface", ["ide", "scsi", "virtio", "sd"])}
    {selectField("boot_priority", "Boot priority", ["c", "d", "n", "dc", "cd"])}
  </SettingsSection> });
  if (kind === "docker" || kind === "vpcs") tabs.push({ id: "startup", label: "Startup", content: <SettingsSection title="Startup defaults" description="Used when creating a device from this template.">
    {kind === "docker" ? <>{textArea("start_command", "Start command", "Shell-like command arguments passed to Docker; leave blank to use the image default.")}{textArea("environment", "Environment variables", "One KEY=VALUE entry per line.")}</> : textArea("startup_script", "Startup script", "VPCS commands executed when a node starts.")}
  </SettingsSection> });
  if (kind === "docker") tabs.push({ id: "storage", label: "Storage", content: <SettingsSection title="Persistent storage">{textArea("extra_volumes", "Persistent container paths", "One absolute path inside the container per line. Data is stored under the project runtime directory.")}</SettingsSection> });
  if (kind === "dynamips") tabs.push({ id: "advanced", label: "Advanced", content: <SettingsSection title="Runtime tuning">{field("idlepc", "Idle-PC value", "text", "Leave blank to let the router use its normal idle behavior.")}</SettingsSection> });
  return <SettingsDialog open={open} onOpenChange={onOpenChange} title="Configure template" context={template.name} description="Global defaults for new devices. Existing devices keep their current settings." tabs={tabs} onSubmit={(event) => void save(event)} saving={saving} saveDisabled={!draft.name?.trim() || Boolean(imageError)} saveLabel="Save template" error={error} />;
}
