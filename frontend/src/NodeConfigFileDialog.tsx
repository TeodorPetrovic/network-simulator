import { useEffect, useMemo, useRef, useState } from "react";
import { Download, Plus, Trash2, Upload } from "lucide-react";
import type { Node } from "./api";
import { api } from "./api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { SettingsDialog, SettingsNotice, SettingsSection } from "@/components/settings-dialog";
import { Textarea } from "@/components/ui/textarea";

type DockerConfigFile = { target: string; content: string };

/** The node property holding the editable startup configuration, as in GNS3's Edit config action. */
export function configFieldForNode(node: Node): "startup_script" | "startup_config" | null {
  if (node.node_type === "vpcs") return "startup_script";
  if (node.node_type === "dynamips" || node.node_type === "iou") return "startup_config";
  return null;
}

/** Docker nodes keep network config as a project file and expose additional template/node files. */
export const DOCKER_NETWORK_FILE = "etc/network/interfaces";
export const isDockerNetworkConfig = (node: Node) => node.node_type === "docker";
export const canEditNodeConfig = (node: Node) => configFieldForNode(node) !== null || isDockerNetworkConfig(node);

export function defaultNetworkConfig(node: Node): string {
  const adapters = Math.min(Number(node.adapters ?? 4) || 4, 16);
  const header = "#\n# This is a sample network config, please uncomment lines to configure the network\n#\n\n# Uncomment this line to load custom interface files\n# source /etc/network/interfaces.d/*\n";
  const blocks = Array.from({ length: adapters }, (_, i) => `\n# Static config for eth${i}\n#auto eth${i}\n#iface eth${i} inet static\n#\taddress 192.168.${i + 1}.2\n#\tnetmask 255.255.255.0\n#\tgateway 192.168.${i + 1}.1\n#\tup echo nameserver 192.168.${i + 1}.1 > /etc/resolv.conf\n\n# DHCP config for eth${i}\n#auto eth${i}\n#iface eth${i} inet dhcp\n#\thostname ${node.name}\n`);
  return header + blocks.join("");
}

export function configFileName(node: Node): string {
  if (isDockerNetworkConfig(node)) return "interfaces";
  return `${node.name}_startup.${node.node_type === "vpcs" ? "vpc" : "cfg"}`;
}

function dockerConfigFiles(node: Node | null): DockerConfigFile[] {
  const configs = node?.extra_configs;
  if (!Array.isArray(configs)) return [];
  return configs.flatMap((config) => {
    if (!config || typeof config !== "object") return [];
    const value = config as Record<string, unknown>;
    return typeof value.target === "string" && typeof value.content === "string"
      ? [{ target: value.target, content: value.content }]
      : [];
  });
}

function downloadText(text: string, name: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}

export function downloadNodeConfig(node: Node) {
  const field = configFieldForNode(node);
  if (!field) return;
  downloadText(String(node[field] ?? ""), configFileName(node));
}

export function NodeConfigFileDialog({ node, projectId, open, onOpenChange, onSave }: {
  node: Node | null; projectId?: string; open: boolean; onOpenChange: (open: boolean) => void;
  onSave: (id: string, patch: Record<string, unknown>) => Promise<void>;
}) {
  const field = node ? configFieldForNode(node) : null;
  const docker = node ? isDockerNetworkConfig(node) : false;
  const configuredDockerFiles = useMemo(() => dockerConfigFiles(node), [node?.extra_configs]);
  const [dockerFiles, setDockerFiles] = useState<DockerConfigFile[]>([]);
  const [dockerFile, setDockerFile] = useState(DOCKER_NETWORK_FILE);
  const [newFilePath, setNewFilePath] = useState("");
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);
  const dockerDrafts = useRef<Record<string, string>>({});
  const dockerDirty = useRef<Record<string, boolean>>({});
  const selectedNetworkFile = dockerFile === DOCKER_NETWORK_FILE;
  const selectedDockerFile = dockerFiles.find((config) => config.target === dockerFile);
  const fileOptions = useMemo(
    () => [DOCKER_NETWORK_FILE, ...dockerFiles.map((config) => config.target)],
    [dockerFiles],
  );

  useEffect(() => {
    if (!open || !node) return;
    setError("");
    setNewFilePath("");
    dockerDrafts.current = {};
    dockerDirty.current = {};
    setDockerFiles(configuredDockerFiles);
    setDockerFile(DOCKER_NETWORK_FILE);
    if (field) setText(String(node[field] ?? ""));
  }, [open, node, field, configuredDockerFiles]);

  useEffect(() => {
    if (!open || !node || !docker || !projectId) return;
    let cancelled = false;
    if (Object.prototype.hasOwnProperty.call(dockerDrafts.current, dockerFile)) {
      setText(dockerDrafts.current[dockerFile]);
      return () => { cancelled = true; };
    }
    if (dockerFile === DOCKER_NETWORK_FILE) {
      setText("");
      api.readNodeFile(projectId, node.node_id, DOCKER_NETWORK_FILE)
        .then((content) => {
          if (!cancelled) {
            const loaded = content ?? defaultNetworkConfig(node);
            dockerDrafts.current[dockerFile] = loaded;
            setText(loaded);
          }
        })
        .catch((reason) => {
          if (!cancelled) {
            const loaded = defaultNetworkConfig(node);
            dockerDrafts.current[dockerFile] = loaded;
            setText(loaded);
            setError(reason instanceof Error ? reason.message : "Could not load the saved configuration.");
          }
        });
    } else {
      const loaded = configuredDockerFiles.find((config) => config.target === dockerFile)?.content ?? "";
      dockerDrafts.current[dockerFile] = loaded;
      setText(loaded);
    }
    return () => { cancelled = true; };
  }, [open, node, docker, projectId, dockerFile, configuredDockerFiles]);

  if (!node || (!field && !docker)) return null;

  const addDockerFile = () => {
    const target = newFilePath.trim();
    if (target === "/etc/network/interfaces") {
      setError("/etc/network/interfaces is already managed as the Docker network config file.");
      return;
    }
    if (!target.startsWith("/") || target.includes("..") || target.includes("\\")) {
      setError("Enter a safe absolute path inside the container, such as /etc/frr/frr.conf.");
      return;
    }
    if (fileOptions.includes(target)) {
      setError("A config file with that path is already listed.");
      return;
    }
    setError("");
    dockerDrafts.current[target] = "";
    dockerDirty.current[target] = true;
    setDockerFiles((current) => [...current, { target, content: "" }]);
    setDockerFile(target);
    setText("");
    setNewFilePath("");
  };

  const save = async () => {
    setSaving(true);
    setError("");
    try {
      if (docker) {
        const networkDirty = dockerDirty.current[DOCKER_NETWORK_FILE] === true;
        const extraFilesDirty = dockerFiles.some((config) => dockerDirty.current[config.target] === true);
        if (extraFilesDirty && node.status !== "stopped") {
          throw new Error("Stop the device before changing its Docker config files.");
        }
        if (extraFilesDirty) {
          const configs = dockerFiles.map((config) => ({
            ...config,
            content: dockerDrafts.current[config.target] ?? config.content,
          }));
          await onSave(node.node_id, { extra_configs: configs });
        }
        if (networkDirty) {
          if (!projectId) throw new Error("Open the device from a project to edit its network configuration.");
          await api.writeNodeFile(
            projectId,
            node.node_id,
            DOCKER_NETWORK_FILE,
            dockerDrafts.current[DOCKER_NETWORK_FILE] ?? text,
          );
        }
        dockerDirty.current = {};
      } else if (field) {
        await onSave(node.node_id, { [field]: text });
      }
      onOpenChange(false);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not save the configuration. Stop the device first.");
    } finally {
      setSaving(false);
    }
  };

  const removeDockerFile = async () => {
    if (!node || node.status !== "stopped") return;
    const configs = dockerFiles.filter((config) => config.target !== dockerFile);
    const networkDirty = dockerDirty.current[DOCKER_NETWORK_FILE] === true;
    const networkContent = dockerDrafts.current[DOCKER_NETWORK_FILE] ?? "";
    setSaving(true);
    setError("");
    try {
      await onSave(node.node_id, { extra_configs: configs });
      if (networkDirty) {
        if (!projectId) throw new Error("Open the device from a project to edit its network configuration.");
        await api.writeNodeFile(projectId, node.node_id, DOCKER_NETWORK_FILE, networkContent);
      }
      dockerDirty.current = {};
      delete dockerDrafts.current[dockerFile];
      delete dockerDirty.current[dockerFile];
      setDockerFiles(configs);
      setDockerFile(DOCKER_NETWORK_FILE);
      setText("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Could not remove the config file.");
    } finally {
      setSaving(false);
    }
  };

  const selectedFileName = docker
    ? dockerFile.split("/").filter(Boolean).at(-1) ?? "config"
    : configFileName(node);
  const canChangeDockerFiles = docker && node.status === "stopped";
  const title = selectedNetworkFile ? "Network configuration" : "Docker config file";
  const description = docker
    ? selectedNetworkFile
      ? "Network configuration (ifupdown) applied inside the container each time it starts or reloads."
      : "This file is mounted read-only into the Docker device. Stop the device before changing it; saving recreates the container with the updated file."
    : field === "startup_script"
      ? "VPCS startup script, run when the device starts."
      : "Startup configuration written before the device starts.";

  return <SettingsDialog
    open={open}
    onOpenChange={onOpenChange}
    title={`Edit config · ${node.name}`}
    description={description}
    onSubmit={(event) => { event.preventDefault(); void save(); }}
    saving={saving}
    saveDisabled={(!docker || !selectedNetworkFile) && node.status !== "stopped"}
    saveLabel="Save"
    error={error}
    notice={docker
      ? selectedNetworkFile
        ? node.status === "started" ? <SettingsNotice>Changes apply the next time this device starts or reloads. Reload it to apply them now.</SettingsNotice> : undefined
        : node.status !== "stopped" ? <SettingsNotice>Stop the device before changing or removing this mounted config file.</SettingsNotice> : undefined
      : node.status !== "stopped" ? <SettingsNotice>Stop this device before saving its startup configuration.</SettingsNotice> : undefined}
  >
    <SettingsSection title={docker ? title : "Startup configuration"}>
      {docker && <div className="grid gap-3 rounded-lg border bg-muted/30 p-3 sm:grid-cols-[minmax(0,1fr)_auto]">
        <div className="grid min-w-0 gap-2">
          <Select value={dockerFile} onValueChange={setDockerFile}>
            <SelectTrigger aria-label="Config file"><SelectValue /></SelectTrigger>
            <SelectContent position="popper" align="start">
              <SelectItem value={DOCKER_NETWORK_FILE}>/etc/network/interfaces</SelectItem>
              {dockerFiles.map((config) => <SelectItem key={config.target} value={config.target}>{config.target}</SelectItem>)}
            </SelectContent>
          </Select>
          <div className="flex gap-2">
            <Input aria-label="New config file path" placeholder="/etc/frr/frr.conf" value={newFilePath} disabled={!canChangeDockerFiles} onChange={(event) => setNewFilePath(event.target.value)} />
            <Button type="button" variant="outline" onClick={addDockerFile} disabled={!canChangeDockerFiles || !newFilePath.trim()}><Plus />Add file</Button>
          </div>
        </div>
        <div className="flex flex-wrap items-start gap-2">
          <Button type="button" size="sm" variant="outline" onClick={() => fileInput.current?.click()} disabled={docker && !selectedNetworkFile && !canChangeDockerFiles}><Upload />Import</Button>
          <Button type="button" size="sm" variant="outline" onClick={() => downloadText(text, selectedFileName)}><Download />Export</Button>
          {selectedDockerFile && <Button type="button" size="sm" variant="outline" onClick={() => void removeDockerFile()} disabled={!canChangeDockerFiles || saving}><Trash2 />Remove</Button>}
        </div>
      </div>}
      {!docker && <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border bg-muted/30 p-3">
        <span className="min-w-0 break-all font-mono text-xs text-muted-foreground">{selectedFileName}</span>
        <div className="flex flex-wrap gap-2">
          <Button type="button" size="sm" variant="outline" onClick={() => fileInput.current?.click()}><Upload />Import from file</Button>
          <Button type="button" size="sm" variant="outline" onClick={() => downloadText(text, selectedFileName)}><Download />Export to file</Button>
        </div>
      </div>}
      <Textarea aria-label="Configuration" className="min-h-64 resize-y font-mono text-xs leading-relaxed" rows={16} spellCheck={false} value={text} disabled={docker ? !selectedNetworkFile && !canChangeDockerFiles : node.status !== "stopped"} onChange={(event) => {
        const value = event.target.value;
        setText(value);
        if (docker) {
          dockerDrafts.current[dockerFile] = value;
          dockerDirty.current[dockerFile] = true;
          if (!selectedNetworkFile) {
            setDockerFiles((current) => current.map((config) => config.target === dockerFile ? { ...config, content: value } : config));
          }
        }
      }} />
      <input ref={fileInput} type="file" className="hidden" aria-label="Import configuration file" onChange={async (event) => {
        const input = event.currentTarget;
        const file = input.files?.[0];
        try { if (file) setText(await file.text()); }
        catch { setError("Could not read the configuration file."); }
        finally { input.value = ""; }
      }} />
    </SettingsSection>
  </SettingsDialog>;
}
