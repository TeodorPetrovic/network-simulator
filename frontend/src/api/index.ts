import { authApi } from "./auth";
import { projectsApi } from "./projects";
import { nodesApi } from "./nodes";
import { linksApi } from "./links";
import { templatesApi } from "./templates";
import { computesApi } from "./computes";
import { appliancesApi } from "./appliances";
import { systemApi } from "./system";
import { copilotApi } from "./copilot";
import { getAuthToken, request } from "./client";
import { serverBase } from "./server";

export const api = { ...authApi, ...systemApi, ...templatesApi, ...appliancesApi, ...projectsApi, ...computesApi, ...nodesApi, ...linksApi, ...copilotApi };
export type * from "./copilot";
export type * from "../api-types";
export { getAuthToken } from "./client";
export * from "./server";

export function projectNotificationsUrl(projectId: string, after: number): Promise<string> {
  return withSocketTicket(`/v3/projects/${projectId}/notifications/ws`, { after: String(after) });
}
async function withSocketTicket(path: string, query: Record<string, string> = {}): Promise<string> {
  const url = new URL(path, serverBase());
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  for (const [key, value] of Object.entries(query)) url.searchParams.set(key, value);
  if (getAuthToken()) url.searchParams.set("ticket", await api.accessTicket(path));
  return url.toString();
}
export function qemuConsoleUrl(projectId: string, nodeId: string): Promise<string> { return withSocketTicket(`/v3/compute/projects/${projectId}/qemu/nodes/${nodeId}/console/ws`); }
export function dockerConsoleUrl(projectId: string, nodeId: string): Promise<string> { return withSocketTicket(`/v3/compute/projects/${projectId}/docker/nodes/${nodeId}/console/ws`); }
export function dockerAuxConsoleUrl(projectId: string, nodeId: string): Promise<string> { return withSocketTicket(`/v3/compute/projects/${projectId}/docker/nodes/${nodeId}/aux_console/ws`); }
export function dockerHttpConsoleUrl(protocol: "http" | "https", host: string, port: number, path: string): string | null {
  if (!host.trim() || !Number.isInteger(port) || port < 1 || port > 65_535) return null;
  try { const url = new URL(`${protocol}://${host}`); url.port = String(port); url.pathname = path.startsWith("/") ? path : `/${path}`; return url.toString(); } catch { return null; }
}
/** Link to a Docker HTTP console: the controller proxies each one on its own port, away from the app's origin. */
export async function dockerWebProxyUrl(projectId: string, nodeId: string): Promise<string> {
  const result = await request<{ url: string; port: number }>(`/compute/projects/${projectId}/docker/nodes/${nodeId}/web_session`, { method: "POST" });
  const url = new URL(result.url, serverBase());
  url.port = String(result.port);
  return url.toString();
}
export function symbolRawUrl(symbolId: string): string { return `/v3/symbols/${encodeURIComponent(symbolId)}/raw`; }
export function vpcsConsoleUrl(projectId: string, nodeId: string): Promise<string> { return withSocketTicket(`/v3/compute/projects/${projectId}/vpcs/nodes/${nodeId}/console/ws`); }
export function dynamipsConsoleUrl(projectId: string, nodeId: string): Promise<string> { return withSocketTicket(`/v3/compute/projects/${projectId}/dynamips/nodes/${nodeId}/console/ws`); }
export function vncConsoleUrl(runtime: "qemu" | "docker", projectId: string, nodeId: string): Promise<string> { return withSocketTicket(`/v3/compute/projects/${projectId}/${runtime}/nodes/${nodeId}/vnc/ws`); }
export function webWiresharkUrl(path: string): string {
  const url = new URL(path, serverBase());
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  if (getAuthToken()) url.searchParams.set("token", getAuthToken()!);
  return url.toString();
}
export function webWiresharkClientUrl(path: string): string {
  const target = new URL("/xpra/index.html", serverBase());
  const socket = new URL(webWiresharkUrl(path));
  target.searchParams.set("server", socket.hostname);
  if (socket.port) target.searchParams.set("port", socket.port);
  target.searchParams.set("ssl", String(socket.protocol === "wss:"));
  target.searchParams.set("path", `${socket.pathname}${socket.search}`);
  for (const [key, value] of Object.entries({ encoding: "auto", reconnect: "true", clipboard: "false", sound: "false", keyboard: "false", xpramenu: "false", cursor_lock_button: "false", fullscreen_button: "true" })) target.searchParams.set(key, value);
  return target.toString();
}
