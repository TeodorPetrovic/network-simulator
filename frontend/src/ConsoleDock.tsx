import { useEffect, useRef, useState } from "react";
import { popOutWindow, useFloatingFront } from "./floating";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { ChevronDown, ChevronUp, Terminal, X, ExternalLink, RotateCcw, AppWindow } from "lucide-react";
import { dockerAuxConsoleUrl, dockerConsoleUrl, dynamipsConsoleUrl, qemuConsoleUrl, vpcsConsoleUrl } from "./api";
import { Button } from "@/components/ui/button";

export type ConsoleTarget = {
  id: string;
  projectId: string;
  nodeId: string;
  nodeName: string;
  nodeType: "docker" | "qemu" | "vpcs" | "dynamips";
  auxiliary?: boolean;
  /** Bumped when the user opens this console again; a closed session then reconnects. */
  reconnect?: number;
};

export const CONSOLE_RECONNECT_HINT = "Console disconnected. Press Enter or open the console again to reconnect.";

export function dockerResizeControlFrame(rows: number, columns: number): string | null {
  if (!Number.isInteger(rows) || !Number.isInteger(columns) || rows < 1 || columns < 1 || rows > 65_535 || columns > 65_535) return null;
  return JSON.stringify({ type: "resize", rows, columns });
}

export function sendDockerResizeControl(socket: Pick<WebSocket, "readyState" | "send">, rows: number, columns: number): boolean {
  const frame = dockerResizeControlFrame(rows, columns);
  if (!frame || socket.readyState !== WebSocket.OPEN) return false;
  socket.send(frame);
  return true;
}

export function ConsoleDock({
  targets,
  activeNodeId,
  minimized,
  onSelect,
  onMinimize,
  onRestore,
  onClose,
}: {
  targets: ConsoleTarget[];
  activeNodeId: string | null;
  minimized: boolean;
  onSelect: (nodeId: string) => void;
  onMinimize: () => void;
  onRestore: () => void;
  onHide: () => void;
  onClose: (nodeId: string) => void;
}) {
  const defaultPosition = () => { const width = 620, height = 300; const w = typeof window === "undefined" ? 1500 : window.innerWidth; const h = typeof window === "undefined" ? 900 : window.innerHeight; return { x: Math.max(8, w - width - 270), y: Math.max(8, h - height - 48), width, height }; };
  const clampPos = (p: { x: number; y: number; width: number; height: number }) => {
    const vw = typeof window === "undefined" ? 1500 : window.innerWidth, vh = typeof window === "undefined" ? 900 : window.innerHeight;
    const width = Math.max(Math.min(360, vw), Math.min(p.width, vw)), height = Math.max(Math.min(160, vh), Math.min(p.height, vh - 8));
    return { x: Math.max(0, Math.min(vw - width, p.x)), y: Math.max(0, Math.min(vh - height, p.y)), width, height };
  };
  const [position, setPosition] = useState(() => { const d = defaultPosition(); try { const v = JSON.parse(localStorage.getItem("ns.console.float") ?? "{}"); return clampPos({ x: v.x ?? d.x, y: v.y ?? d.y, width: v.width ?? d.width, height: v.height ?? d.height }); } catch { return clampPos(d); } });
  useEffect(() => { try { localStorage.setItem("ns.console.float", JSON.stringify({...position,minimized,open:true})); } catch {} }, [position, minimized]);
  const { z, front } = useFloatingFront();
  const resize = useRef<{ x: number; y: number; width: number; height: number; userSelect: string } | null>(null);
  const save = (next: typeof position) => { setPosition(next); try { localStorage.setItem("ns.console.float", JSON.stringify({...next,minimized,open:true})); } catch {} };
  const PILL = 148;
  const snap = (mode: "reset" | "left" | "right" | "bottom" | "max") => {
    const vw = window.innerWidth, vh = window.innerHeight;
    const d = defaultPosition();
    save(clampPos(mode === "reset" ? d : mode === "left" ? { x: 0, y: 0, width: vw / 2, height: vh } : mode === "right" ? { x: vw / 2, y: 0, width: vw / 2, height: vh }
      : mode === "bottom" ? { x: 0, y: vh * 0.55, width: vw, height: vh * 0.45 } : { x: 0, y: 0, width: vw, height: vh }));
  };
  useEffect(() => {
    const onResize = () => setPosition((p) => clampPos(p));
    // Ctrl+Alt+Home resets the dock; Ctrl+Alt+Left/Right/Down/Up snap it to the left half, right half, bottom or whole window.
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey && e.altKey)) return;
      const mode = ({ Home: "reset", ArrowLeft: "left", ArrowRight: "right", ArrowDown: "bottom", ArrowUp: "max" } as const)[e.key as "Home"];
      if (mode) { e.preventDefault(); snap(mode); }
    };
    window.addEventListener("resize", onResize); window.addEventListener("keydown", onKey);
    return () => { window.removeEventListener("resize", onResize); window.removeEventListener("keydown", onKey); };
  });
  const beginDrag = (event: React.PointerEvent) => {
    if (event.button !== 0) return;
    // Anchor on what is drawn: the whole window, or the pill at the window's bottom-right corner.
    const ox = minimized ? position.width - PILL : 0, oy = 0;
    const w = minimized ? PILL : position.width;
    const start = { x: position.x + ox, y: position.y + oy, px: event.clientX, py: event.clientY };
    let moved = false;
    const move = (pointer: PointerEvent) => {
      if (pointer.buttons === 0) { stop(); return; }
      if (!moved) { if (Math.hypot(pointer.clientX - start.px, pointer.clientY - start.py) < 4) return; moved = true; }
      const nx = Math.max(0, Math.min(window.innerWidth - Math.min(w, 120), start.x + pointer.clientX - start.px));
      const ny = Math.max(0, Math.min(window.innerHeight - 36, start.y + pointer.clientY - start.py));
      setPosition((current) => ({ ...current, x: nx - ox, y: ny - oy }));
    };
    const stop = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", stop); window.removeEventListener("pointercancel", stop); };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", stop); window.addEventListener("pointercancel", stop);
  };
  const beginResize = (edge: string) => (e: React.PointerEvent) => {
    e.preventDefault(); e.stopPropagation();
    const start = { ...position, px: e.clientX, py: e.clientY, userSelect: document.body.style.userSelect };
    resize.current = start; document.body.style.userSelect = "none";
    const MINW = 360, MINH = 160;
    const move = (event: PointerEvent) => {
      if (event.buttons === 0) return;
      const dx = event.clientX - start.px, dy = event.clientY - start.py;
      let { x, y, width, height } = start;
      if (edge.includes("e")) width = Math.max(MINW, Math.min(window.innerWidth - x, start.width + dx));
      if (edge.includes("s")) height = Math.max(MINH, Math.min(window.innerHeight - y, start.height + dy));
      if (edge.includes("w")) { const nx = Math.max(0, Math.min(start.x + start.width - MINW, start.x + dx)); width = start.x + start.width - nx; x = nx; }
      if (edge.includes("n")) { const ny = Math.max(0, Math.min(start.y + start.height - MINH, start.y + dy)); height = start.y + start.height - ny; y = ny; }
      save({ x, y, width, height });
    };
    const stop = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", stop); window.removeEventListener("pointercancel", stop); document.body.style.userSelect = start.userSelect; resize.current = null; };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", stop); window.addEventListener("pointercancel", stop);
  };
  const left = minimized ? position.x + position.width - PILL : position.x;
  return <section onPointerDownCapture={front} style={{ left, top: position.y, width: minimized ? PILL : position.width, height: minimized ? 36 : position.height, zIndex: z }} className={`fixed z-40 flex flex-col overflow-hidden border border-border bg-card text-card-foreground shadow-xl ${minimized ? "rounded-full" : "rounded-lg"}`} aria-label="Device consoles">
    <header className={`flex select-none touch-none cursor-grab items-stretch justify-between active:cursor-grabbing ${minimized ? "h-9 pl-3 pr-1" : "h-9 border-b border-border"}`} onDoubleClick={(event) => { if (!(event.target as HTMLElement).closest("button")) snap("reset"); }} onPointerDown={(event) => { if ((event.target as HTMLElement).closest("button")) return; beginDrag(event); }}>
      {minimized
        ? <div className="flex min-w-0 items-center gap-2 whitespace-nowrap text-xs text-muted-foreground"><Terminal size={14} className="shrink-0" /><span className="truncate">Console{targets.length ? ` · ${targets.length}` : ""}</span></div>
        : <div className="flex min-w-0 overflow-x-auto overflow-y-hidden [scrollbar-width:none] [&::-webkit-scrollbar]:hidden" role="tablist" aria-label="Open consoles">
          {targets.map((target) => <div className={`flex h-full min-w-28 shrink-0 items-center gap-1 border-r border-border pl-2.5 ${activeNodeId === target.id ? "border-t-2 border-t-primary bg-card" : "border-t-2 border-t-transparent bg-muted/40"}`} key={target.id}>
            <Button variant="ghost" className={`flex h-full min-w-0 flex-1 justify-start gap-2 overflow-hidden px-0 text-xs font-medium hover:bg-transparent ${activeNodeId === target.id ? "text-foreground" : "text-muted-foreground"}`} role="tab" aria-selected={activeNodeId === target.id} onClick={() => { onSelect(target.id); onRestore(); }}><span className="size-1.5 shrink-0 rounded-full bg-success" /><span className="truncate">{target.nodeName}{target.auxiliary ? " · Aux" : ""}</span></Button>
            <Button variant="ghost" size="icon-xs" aria-label={`Close ${target.nodeName}${target.auxiliary ? " auxiliary" : ""} console`} onClick={() => onClose(target.id)}><X /></Button>
          </div>)}
        </div>}
      <div className="flex shrink-0 items-center gap-0.5 px-1">
        {!minimized && <Button variant="ghost" size="icon-sm" aria-label="Reset console position" title="Snap back to default size and position (Ctrl+Alt+Home)" onClick={() => snap("reset")}><RotateCcw /></Button>}
        {!minimized && targets.length > 0 && <Button variant="ghost" size="icon-sm" aria-label="Move all consoles to new window" title="Move the entire console view (all tabs) to a new window" onClick={() => { const list = targets.map((t) => ({ id: t.id, projectId: t.projectId, nodeId: t.nodeId, nodeName: t.nodeName, nodeType: t.nodeType, ...(t.auxiliary ? { auxiliary: true } : {}) })); const q = new URLSearchParams({ targets: JSON.stringify(list), active: activeNodeId ?? "" }); popOutWindow(`/console?${q}`, 980, 620, "Consoles"); for (const t of targets) onClose(t.id); }}><AppWindow /></Button>}
        {!minimized && activeNodeId && <Button variant="ghost" size="icon-sm" aria-label="Pop out console" title="Open this tab in a new window" onClick={() => { const t = targets.find((item) => item.id === activeNodeId); if (!t) return; const q = new URLSearchParams({ projectId: t.projectId, nodeId: t.nodeId, nodeName: t.nodeName, nodeType: t.nodeType, ...(t.auxiliary ? { auxiliary: "1" } : {}) }); popOutWindow(`/console?${q}`, 820, 520, t.nodeName); onClose(t.id); }}><ExternalLink /></Button>}
        {minimized
          ? <Button variant="ghost" size="icon-sm" className="rounded-full" onClick={onRestore} aria-label="Restore console dock"><ChevronUp /></Button>
          : <Button variant="ghost" size="icon-sm" onClick={() => { try { localStorage.setItem("ns.console.float", JSON.stringify({ ...position, minimized: true, open: true })); } catch {} onMinimize(); }} aria-label="Minimize console dock"><ChevronDown /></Button>}
      </div>
    </header>
    <div className={`relative flex min-h-0 flex-1 ${minimized ? "hidden" : ""}`}>
      {targets.length ? targets.map((target) => <ConsoleSession key={target.id} target={target} active={target.id === activeNodeId && !minimized} />) : <div className="grid min-h-0 flex-1 place-items-center text-[11px] text-muted-foreground">Console · Open a device console to start a session.</div>}
    </div>
    {!minimized && <footer className="flex h-5 shrink-0 cursor-grab touch-none select-none items-center justify-between border-t border-border bg-muted/40 px-2 text-[10px] text-muted-foreground active:cursor-grabbing" aria-label="Move console dock" onDoubleClick={() => snap("reset")} onPointerDown={beginDrag}><span>Drag to move · double-click to reset</span><span>Ctrl+Alt+Home reset · Ctrl+Alt+←/→/↓/↑ snap</span></footer>}
    {!minimized && <>{([["n", "top-0 left-2 right-2 h-1.5 cursor-ns-resize"], ["s", "bottom-0 left-2 right-2 h-1.5 cursor-ns-resize"], ["e", "right-0 top-2 bottom-2 w-1.5 cursor-ew-resize"], ["w", "left-0 top-2 bottom-2 w-1.5 cursor-ew-resize"], ["nw", "top-0 left-0 size-3 cursor-nwse-resize"], ["ne", "top-0 right-0 size-3 cursor-nesw-resize"], ["sw", "bottom-0 left-0 size-3 cursor-nesw-resize"], ["se", "bottom-0 right-0 size-3 cursor-nwse-resize"]] as const).map(([edge, cls]) => <div key={edge} className={`absolute z-20 touch-none ${cls}`} role="separator" aria-label={edge === "se" ? "Resize console dock" : `Resize console ${edge}`} onPointerDown={beginResize(edge)} />)}</>}
  </section>;
}

const SERIAL_COLUMNS = 80;

export function ConsoleSession({ target, active }: { target: ConsoleTarget; active: boolean }) {
  const terminalElement = useRef<HTMLDivElement>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const terminalRef = useRef<Xterm | null>(null);
  const reconnectRef = useRef<(() => void) | null>(null);
  const activeRef = useRef(active);
  activeRef.current = active;
  const docker = target.nodeType === "docker";
  const auxiliary = Boolean(target.auxiliary);
  const vpcs = target.nodeType === "vpcs";
  const dynamips = target.nodeType === "dynamips";
  const serialFixedWidth = !docker && !vpcs && !dynamips;

  useEffect(() => {
    if (!terminalElement.current) return;
    const terminal = new Xterm({
      convertEol: true,
      cursorBlink: true,
      fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace",
      fontSize: 12,
      theme: terminalTheme(),
    });
    const fit = new FitAddon();
    fitRef.current = fit;
    terminal.loadAddon(fit);
    terminal.open(terminalElement.current);
    terminalRef.current = terminal;
    if (activeRef.current) terminal.focus();
    let socket: WebSocket | null = null;
    let cancelled = false;
    let pending = false;
    let lastResizeFrame: string | null = null;
    const sendResize = () => {
      if (!docker || auxiliary) return;
      const frame = dockerResizeControlFrame(terminal.rows, terminal.cols);
      if (socket && frame && frame !== lastResizeFrame && sendDockerResizeControl(socket, terminal.rows, terminal.cols)) lastResizeFrame = frame;
    };
    const fitVisibleTerminal = () => {
      if (terminalElement.current?.offsetWidth && terminalElement.current.offsetHeight) {
        if (serialFixedWidth) {
          // A serial console (RouterOS, ...) measures the terminal once at login and never again. Any other width makes
          // its line editor redraw at the wrong column, so backspace in the middle of a command duplicates text.
          const size = fit.proposeDimensions?.();
          if (size && Number.isFinite(size.rows)) terminal.resize(SERIAL_COLUMNS, Math.max(5, size.rows));
        } else fit.fit();
        sendResize();
      }
    };
    const resize = terminal.onResize(sendResize);
    requestAnimationFrame(fitVisibleTerminal);
    const detach = (current: WebSocket) => {
      current.onopen = null;
      current.onmessage = null;
      current.onerror = null;
      current.onclose = null;
    };
    // A session ends when the node stops (the server closes the attach stream). Keep the tab and
    // reconnect on demand, so a restarted node gets a fresh `docker attach` instead of a dead tab.
    const connect = () => {
      if (cancelled || pending || (socket && socket.readyState !== WebSocket.CLOSED && socket.readyState !== WebSocket.CLOSING)) return;
      pending = true;
      if (socket) detach(socket);
      socket = null;
      lastResizeFrame = null;
      const socketUrl = docker
        ? auxiliary ? dockerAuxConsoleUrl(target.projectId, target.nodeId) : dockerConsoleUrl(target.projectId, target.nodeId)
        : vpcs ? vpcsConsoleUrl(target.projectId, target.nodeId) : dynamips ? dynamipsConsoleUrl(target.projectId, target.nodeId) : qemuConsoleUrl(target.projectId, target.nodeId);
      void Promise.resolve(socketUrl).then((url) => {
        pending = false;
        if (cancelled) return;
        const current = new WebSocket(url);
        socket = current;
        current.binaryType = "arraybuffer";
        current.onopen = () => {
          terminal.writeln(docker ? auxiliary ? "Attached to Docker auxiliary console." : "Attached to Docker container terminal." : vpcs ? "Connected to VPCS console." : dynamips ? "Connected to Cisco IOS console." : "Connected to QEMU serial port.");
          sendResize();
        };
        current.onmessage = (event) => terminal.write(typeof event.data === "string" ? event.data : new Uint8Array(event.data as ArrayBuffer));
        current.onerror = () => terminal.writeln("\r\nConsole connection failed.");
        current.onclose = () => terminal.writeln(`\r\n${CONSOLE_RECONNECT_HINT}`);
      }).catch(() => {
        pending = false;
        terminal.writeln(`\r\nConsole connection failed. ${CONSOLE_RECONNECT_HINT}`);
      });
    };
    reconnectRef.current = connect;
    connect();
    const input = terminal.onData((data) => {
      if (socket?.readyState === WebSocket.OPEN) socket.send(data);
      else if (data.includes("\r")) connect();
    });
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(fitVisibleTerminal);
    observer?.observe(terminalElement.current);
    window.addEventListener("resize", fitVisibleTerminal);
    return () => {
      cancelled = true;
      window.removeEventListener("resize", fitVisibleTerminal);
      observer?.disconnect();
      input.dispose();
      resize.dispose();
      reconnectRef.current = null;
      if (socket) {
        detach(socket);
        socket.close();
      }
      terminal.dispose();
      fitRef.current = null;
      terminalRef.current = null;
    };
  }, [auxiliary, docker, dynamips, serialFixedWidth, target.nodeId, target.projectId, vpcs]);

  useEffect(() => {
    if (target.reconnect) reconnectRef.current?.();
  }, [target.reconnect]);

  useEffect(() => {
    if (!active) return;
    const frame = requestAnimationFrame(() => { fitRef.current?.fit(); terminalRef.current?.focus(); });
    return () => cancelAnimationFrame(frame);
  }, [active]);

  return <div className={`${active ? "flex" : "hidden"} h-full min-w-0 flex-1 flex-col`} role="region" aria-label={`${target.auxiliary ? "Auxiliary console" : "Console"} for ${target.nodeName}`} aria-hidden={!active}>
    <div ref={terminalElement} className="min-h-0 w-full flex-1 px-2.5 py-1.5 [&_.xterm]:h-full [&_.xterm-viewport]:!overflow-y-auto" />
  </div>;
}

function terminalTheme() {
  const css = getComputedStyle(document.documentElement);
  const color = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  return { background: color("--card", "#10151d"), foreground: color("--foreground", "#d6dee9"), cursor: color("--primary", "#9db3ff"), selectionBackground: color("--accent", "#2a3550") };
}
