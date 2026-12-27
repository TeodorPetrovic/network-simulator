import { useEffect, useMemo, useRef, useState } from "react";
import type { DragEvent, PointerEvent } from "react";
import { Network } from "lucide-react";
import type { Drawing, Link, LinkEndpoint, Node } from "../api";
import { sanitizeDrawingSvg } from "../topology";
import { moveSelectionDelta, selectionBoxIds } from "./helpers";
import { useCanvasKeyboardShortcuts } from "./useCanvasKeyboardShortcuts";
import { defaultCanvasSymbolAsset, resolveCanvasSymbol } from "./symbols";
import cloudSymbolUrl from "./gns3-symbols/cloud.svg?url";
import dockerSymbolUrl from "./gns3-symbols/docker_guest.svg?url";
import switchSymbolUrl from "./gns3-symbols/ethernet_switch.svg?url";
import hubSymbolUrl from "./gns3-symbols/hub.svg?url";
import natSymbolUrl from "./gns3-symbols/nat.svg?url";
import qemuSymbolUrl from "./gns3-symbols/qemu_guest.svg?url";
import routerSymbolUrl from "./gns3-symbols/router.svg?url";
import vpcsSymbolUrl from "./gns3-symbols/vpcs_guest.svg?url";
import { iconForSymbolName, iconForType, localPortPoint, portCount, portIndex, portLabel, portPoint } from "./topologyUtils";
export { deviceGroupLabel, endpointLabel, iconForSymbolName, iconForType, imageName, kindLabel, localPortPoint, messageFor, nodeHasAuxConsole, nodePorts, portCount, portIndex, portLabel, portPoint, safeFileName, sameEndpoint, templateDescription, valuesFromDrawing } from "./topologyUtils";

import { linkDash, linkPath, svgTextStyle } from "./linkGeometry";
export { AuthenticatedSymbolImage, resizeSvgMarkup } from "./AuthenticatedSymbolImage";
import { AuthenticatedSymbolImage, resizeSvgMarkup } from "./AuthenticatedSymbolImage";

export const scene = { width: 1440, height: 920 };
export const maxZoom = 4;
const defaultSymbolUrls: Record<string, string> = { "cloud.svg": cloudSymbolUrl, "docker_guest.svg": dockerSymbolUrl, "ethernet_switch.svg": switchSymbolUrl, "hub.svg": hubSymbolUrl, "nat.svg": natSymbolUrl, "qemu_guest.svg": qemuSymbolUrl, "router.svg": routerSymbolUrl, "vpcs_guest.svg": vpcsSymbolUrl };

export type Selection = { kind: "node" | "link"; id: string } | null;
type CanvasProps = {
  nodes: Node[];
  links: Link[];
  drawings: Drawing[];
  symbolDefaults: Record<string, string>;
  customSymbolIds: string[];
  zoom: number;
  centerX: number;
  centerY: number;
  gridVisible: boolean;
  snapToGrid: boolean;
  showInterfaceLabels?: boolean;
  onToggleInterfaceLabels?: () => void;
  projectLocked: boolean;
  selectedNodeIds: string[];
  selectedDrawingId: string | null;
  onCenterChange: (x: number, y: number) => void;
  selection: Selection;
  connecting: boolean;
  linkEndpoints: LinkEndpoint[];
  onNodeClick: (id: string) => void;
  onMultiSelectNode: (id: string) => void;
  onMultiSelect: (ids: string[]) => void;
  onLinkClick: (id: string) => void;
  onCanvasClick: (point: { x: number; y: number }) => void;
  onPortClick: (endpoint: LinkEndpoint) => void;
  onNodeContext: (id: string) => void;
  onNodeDoubleClick: (id: string) => void;
  onNodeMove: (id: string, x: number, y: number) => void;
  onNodeMoveEnd: (positions: Array<{ id: string; x: number; y: number }>) => void;
  onNodeLabelMove: (id: string, x: number, y: number) => void;
  onLinkEndpointLabelMove: (linkId: string, nodeId: string, x: number, y: number) => void;
  onDrawingClick: (id: string) => void;
  onDrawingMove: (id: string, x: number, y: number) => void | Promise<void>;
  onDrawingResize?: (id: string, width: number, height: number, svg: string) => void | Promise<void>;
  onDeleteSelected: () => void;
  onCopy: () => void;
  onPaste: () => void;
  onClearSelection: () => void;
  onZoom: (delta: number) => void;
  onDropTemplate: (templateId: string, x: number, y: number) => void;
};

type DragState = { nodeIds: string[]; pointerId: number; start: { x: number; y: number }; origins: Map<string, { x: number; y: number }> };
type LabelDragState = { nodeId: string; pointerId: number; start: { x: number; y: number }; origin: { x: number; y: number } };
type LinkLabelDragState = { linkId: string; nodeId: string; pointerId: number; start: { x: number; y: number }; origin: { x: number; y: number } };
// Drawings with z_index >= this are drawn above links and devices; lower ones sit beneath them.
export const FRONT_LAYER_Z = 1000;

type DrawingDragState = { drawingId: string; pointerId: number; start: { x: number; y: number }; origin: { x: number; y: number } };
type PanState = { pointerId: number; startX: number; startY: number; centerX: number; centerY: number };

export function TopologyCanvas(props: CanvasProps) {
  const svgRef = useRef<SVGSVGElement | null>(null);
  const surfaceRef = useRef<HTMLDivElement | null>(null);
  const dragRef = useRef<DragState | null>(null);
  const labelDragRef = useRef<LabelDragState | null>(null);
  const linkLabelDragRef = useRef<LinkLabelDragState | null>(null);
  const drawingDragRef = useRef<DrawingDragState | null>(null);
  const selectionRef = useRef<{ pointerId: number; start: { x: number; y: number }; additive: boolean } | null>(null);
  const panRef = useRef<PanState | null>(null);
  const panMovedRef = useRef(false);
  const movedRef = useRef(false);
  const draggedNodeRef = useRef(false);
  const lastMoveRef = useRef<Map<string, { x: number; y: number }> | null>(null);
  const { spaceDownRef, onKeyDown, onKeyUp, onBlur } = useCanvasKeyboardShortcuts(props, lastMoveRef);
  const [dropActive, setDropActive] = useState(false);
  const [surfaceSize, setSurfaceSize] = useState({ width: 0, height: 0 });
  const [selectionBox, setSelectionBox] = useState<{ x: number; y: number; width: number; height: number } | null>(null);
  useEffect(() => {
    const element = surfaceRef.current;
    if (!element) return;
    const measure = () => {
      const rect = element.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      setSurfaceSize((current) => current.width === rect.width && current.height === rect.height ? current : { width: rect.width, height: rect.height });
    };
    measure();
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(measure) : null;
    observer?.observe(element);
    window.addEventListener("resize", measure);
    return () => { observer?.disconnect(); window.removeEventListener("resize", measure); };
  }, []);
  const [drawingSizes, setDrawingSizes] = useState<Record<string, { width: number; height: number }>>({});
  const [drawingPositions, setDrawingPositions] = useState<Record<string, { x: number; y: number }>>({});
  const [labelPositions, setLabelPositions] = useState<Record<string, { x: number; y: number }>>({});
  const [linkLabelPositions, setLinkLabelPositions] = useState<Record<string, { x: number; y: number }>>({});
  const [cursorPoint, setCursorPoint] = useState<{ x: number; y: number } | null>(null);
  const view = { width: scene.width / props.zoom, height: scene.height / props.zoom, x: props.centerX - scene.width / props.zoom / 2, y: props.centerY - scene.height / props.zoom / 2 };
  const renderedScale = surfaceSize.width > 0 && surfaceSize.height > 0
    ? Math.min(surfaceSize.width / view.width, surfaceSize.height / view.height)
    : props.zoom;
  const nodeLabelFontSize = renderedScale > 0 ? Math.max(12, Math.min(48, 11 / renderedScale)) : 12;
  const minimumHitSize = renderedScale > 0 ? 28 / renderedScale : 96;
  const nodeHitWidth = Math.max(96, Math.min(200, minimumHitSize));
  const nodeHitHeight = Math.max(104, Math.min(220, minimumHitSize));
  const hitExtraY = (nodeHitHeight - 104) / 2;
  const nodeMap = useMemo(() => new Map(props.nodes.map((node) => [node.node_id, node])), [props.nodes]);
  const renderedDrawings = useMemo(() => props.drawings.flatMap((drawing) => {
    const markup = typeof drawing.svg === "string" ? sanitizeDrawingSvg(drawing.svg) : "";
    return markup ? [{ drawing, markup }] : [];
  }), [props.drawings]);
  const orderedDrawings = useMemo(() => [...renderedDrawings].sort((left, right) => Number(left.drawing.z_index ?? 0) - Number(right.drawing.z_index ?? 0)), [renderedDrawings]);

  useEffect(() => {
    const svg = svgRef.current;
    if (!svg) return;
    const wheel = (event: WheelEvent) => {
      event.preventDefault();
      const rect = svg.getBoundingClientRect();
      const scale = Math.min(rect.width / view.width, rect.height / view.height);
      const offsetX = (rect.width - view.width * scale) / 2;
      const offsetY = (rect.height - view.height * scale) / 2;
      const anchor = { x: view.x + (event.clientX - rect.left - offsetX) / scale, y: view.y + (event.clientY - rect.top - offsetY) / scale };
      if (event.ctrlKey || event.metaKey) {
        const nextZoom = Math.max(0.1, Math.min(4, props.zoom * Math.exp(-event.deltaY * 0.0015)));
        const ratio = props.zoom / nextZoom;
        props.onCenterChange(anchor.x + (props.centerX - anchor.x) * ratio, anchor.y + (props.centerY - anchor.y) * ratio);
        props.onZoom(nextZoom - props.zoom);
      } else {
        props.onCenterChange(props.centerX + event.deltaX / scale, props.centerY + event.deltaY / scale);
      }
    };
    svg.addEventListener("wheel", wheel, { passive: false });
    return () => svg.removeEventListener("wheel", wheel);
  }, [props.zoom, props.centerX, props.centerY, props.onCenterChange, props.onZoom, view.height, view.width, view.x, view.y]);

  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if (event.code !== "Space" || /^(INPUT|TEXTAREA|SELECT)$/.test((event.target as HTMLElement | null)?.tagName ?? "")) return;
      spaceDownRef.current = true;
      event.preventDefault();
    };
    const keyup = (event: KeyboardEvent) => { if (event.code === "Space") spaceDownRef.current = false; };
    const blur = () => { spaceDownRef.current = false; };
    window.addEventListener("keydown", keydown);
    window.addEventListener("keyup", keyup);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("keydown", keydown);
      window.removeEventListener("keyup", keyup);
      window.removeEventListener("blur", blur);
    };
  }, [spaceDownRef]);

  const scenePoint = (clientX: number, clientY: number, rect: DOMRect, snap = props.snapToGrid) => {
    const scale = Math.min(rect.width / view.width, rect.height / view.height);
    const offsetX = (rect.width - view.width * scale) / 2;
    const offsetY = (rect.height - view.height * scale) / 2;
    const x = view.x + (clientX - rect.left - offsetX) / scale;
    const y = view.y + (clientY - rect.top - offsetY) / scale;
    return snap ? { x: Math.round(x / 10) * 10, y: Math.round(y / 10) * 10 } : { x: Math.round(x), y: Math.round(y) };
  };

  function startMove(event: PointerEvent<SVGGElement>, node: Node) {
    if (event.button === 2) {
      props.onNodeContext(node.node_id);
      return;
    }
    if (props.connecting || props.projectLocked || node.locked || event.button !== 0 || (event.target as Element).closest("[data-interface-port], [data-node-label]")) return;
    if (event.metaKey || event.ctrlKey || !svgRef.current) return;
    draggedNodeRef.current = false;
    event.stopPropagation();
    const nodeIds = (props.selectedNodeIds.includes(node.node_id) ? props.selectedNodeIds : [node.node_id]).filter((id) => !nodeMap.get(id)?.locked);
    const origins = new Map(nodeIds.map((id) => { const item = nodeMap.get(id); return [id, { x: Number(item?.x ?? 0), y: Number(item?.y ?? 0) }] as const; }));
    dragRef.current = { nodeIds, pointerId: event.pointerId, start: scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect(), false), origins };
    if (!props.selectedNodeIds.includes(node.node_id)) props.onMultiSelect(nodeIds);
    if (nodeIds.length === 1 && (props.selection?.kind !== "node" || props.selection.id !== node.node_id)) props.onNodeClick(node.node_id);
    movedRef.current = false;
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function startLabelMove(event: PointerEvent<SVGTextElement>, node: Node) {
    if (props.projectLocked || node.locked || event.button !== 0 || props.connecting || !svgRef.current) return;
    event.stopPropagation();
    const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
    const label = node.label && typeof node.label === "object" ? node.label as Record<string, unknown> : {};
    labelDragRef.current = { nodeId: node.node_id, pointerId: event.pointerId, start: point, origin: { x: Number(label.x ?? 0), y: Number(label.y ?? 52) } };
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function startLinkLabelMove(event: PointerEvent<SVGTextElement>, link: Link, endpoint: LinkEndpoint, node: Node) {
    if (props.projectLocked || node.locked || event.button !== 0 || props.connecting || !svgRef.current) return;
    event.stopPropagation();
    const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
    const label = endpoint.label;
    const port = localPortPoint(portIndex(node, endpoint), portCount(node));
    linkLabelDragRef.current = {
      linkId: link.link_id,
      nodeId: endpoint.node_id,
      pointerId: event.pointerId,
      start: point,
      origin: { x: Number(label?.x ?? port.x + 8), y: Number(label?.y ?? port.y + 4) },
    };
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function startDrawingResize(event: PointerEvent<SVGElement>, drawing: Drawing) {
    if (props.projectLocked || event.button !== 0 || !svgRef.current || typeof drawing.svg !== "string") return;
    event.stopPropagation(); event.preventDefault();
    const rect = svgRef.current.getBoundingClientRect();
    const start = scenePoint(event.clientX, event.clientY, rect);
    const w0 = Number(drawing.width ?? 160), h0 = Number(drawing.height ?? 90);
    const size = (e: globalThis.PointerEvent) => { const p = scenePoint(e.clientX, e.clientY, svgRef.current?.getBoundingClientRect() ?? rect); return { width: Math.max(8, Math.round(w0 + p.x - start.x)), height: Math.max(8, Math.round(h0 + p.y - start.y)) }; };
    const move = (e: globalThis.PointerEvent) => setDrawingSizes((current) => ({ ...current, [drawing.drawing_id]: size(e) }));
    const stop = (e: globalThis.PointerEvent) => {
      window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", stop);
      const next = size(e);
      setDrawingSizes((current) => ({ ...current, [drawing.drawing_id]: next }));
      void Promise.resolve(props.onDrawingResize?.(drawing.drawing_id, next.width, next.height, resizeSvgMarkup(drawing.svg as string, next.width, next.height))).finally(() => setDrawingSizes((current) => { const copy = { ...current }; delete copy[drawing.drawing_id]; return copy; }));
    };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", stop);
  }

  function startDrawingMove(event: PointerEvent<SVGGElement>, drawing: Drawing) {
    if (props.projectLocked || event.button !== 0 || !svgRef.current) return;
    event.stopPropagation();
    const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
    drawingDragRef.current = { drawingId: drawing.drawing_id, pointerId: event.pointerId, start: point, origin: { x: Number(drawing.x ?? 0), y: Number(drawing.y ?? 0) } };
    props.onDrawingClick(drawing.drawing_id);
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function startPan(event: PointerEvent<SVGSVGElement>) {
    const isBackground = event.target === event.currentTarget || (event.target as Element).tagName === "rect";
    const panButton = event.button === 1 || (event.button === 0 && spaceDownRef.current);
    if (!isBackground || (event.button !== 0 && event.button !== 1) || !svgRef.current) return;
    if (panButton) {
      event.preventDefault();
      panRef.current = { pointerId: event.pointerId, startX: event.clientX, startY: event.clientY, centerX: props.centerX, centerY: props.centerY };
      panMovedRef.current = false;
      svgRef.current.setPointerCapture(event.pointerId);
      return;
    }
    const start = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
    selectionRef.current = { pointerId: event.pointerId, start, additive: event.shiftKey || event.metaKey || event.ctrlKey };
    setSelectionBox({ x: start.x, y: start.y, width: 0, height: 0 });
    panMovedRef.current = false;
    svgRef.current.setPointerCapture(event.pointerId);
  }

  function moveNode(event: PointerEvent<SVGSVGElement>) {
    if (props.connecting && props.linkEndpoints.length === 1 && svgRef.current) setCursorPoint(scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect()));
    const selection = selectionRef.current;
    if (selection && selection.pointerId === event.pointerId && svgRef.current) {
      const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
      if (Math.abs(point.x - selection.start.x) + Math.abs(point.y - selection.start.y) > 2) panMovedRef.current = true;
      setSelectionBox({ x: Math.min(selection.start.x, point.x), y: Math.min(selection.start.y, point.y), width: Math.abs(point.x - selection.start.x), height: Math.abs(point.y - selection.start.y) });
      return;
    }
    const pan = panRef.current;
    if (pan && pan.pointerId === event.pointerId && svgRef.current) {
      const rect = svgRef.current.getBoundingClientRect();
      const scale = Math.min(rect.width / view.width, rect.height / view.height);
      const dx = (event.clientX - pan.startX) / scale;
      const dy = (event.clientY - pan.startY) / scale;
      if (Math.abs(dx) + Math.abs(dy) > 2) panMovedRef.current = true;
      props.onCenterChange(pan.centerX - dx, pan.centerY - dy);
      return;
    }
    const linkLabelDrag = linkLabelDragRef.current;
    if (linkLabelDrag && linkLabelDrag.pointerId === event.pointerId && svgRef.current) {
      const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
      movedRef.current = true;
      const key = `${linkLabelDrag.linkId}:${linkLabelDrag.nodeId}`;
      setLinkLabelPositions((current) => ({ ...current, [key]: { x: linkLabelDrag.origin.x + point.x - linkLabelDrag.start.x, y: linkLabelDrag.origin.y + point.y - linkLabelDrag.start.y } }));
      return;
    }
    const labelDrag = labelDragRef.current;
    if (labelDrag && labelDrag.pointerId === event.pointerId && svgRef.current) {
      const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
      movedRef.current = true;
      setLabelPositions((current) => ({ ...current, [labelDrag.nodeId]: { x: labelDrag.origin.x + point.x - labelDrag.start.x, y: labelDrag.origin.y + point.y - labelDrag.start.y } }));
      return;
    }
    const drawingDrag = drawingDragRef.current;
    if (drawingDrag && drawingDrag.pointerId === event.pointerId && svgRef.current) {
      const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
      movedRef.current = true;
      setDrawingPositions((current) => ({ ...current, [drawingDrag.drawingId]: { x: drawingDrag.origin.x + point.x - drawingDrag.start.x, y: drawingDrag.origin.y + point.y - drawingDrag.start.y } }));
      return;
    }
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId || !svgRef.current) return;
    const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect(), false);
    movedRef.current = true;
    draggedNodeRef.current = true;
    const delta = moveSelectionDelta(drag.start, point, props.snapToGrid, drag.origins.values());
    drag.nodeIds.forEach((id) => { const origin = drag.origins.get(id); if (origin) props.onNodeMove(id, origin.x + delta.x, origin.y + delta.y); });
  }

  function endMove(event: PointerEvent<SVGSVGElement>) {
    const selection = selectionRef.current;
    if (selection && selection.pointerId === event.pointerId && svgRef.current) {
      selectionRef.current = null;
      const end = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
      const ids = selectionBoxIds(props.nodes, selection.start, end);
      props.onMultiSelect(selection.additive ? Array.from(new Set([...props.selectedNodeIds, ...ids])) : ids);
      if (ids.length === 1) props.onNodeClick(ids[0]!);
      setSelectionBox(null);
      return;
    }
    if (panRef.current?.pointerId === event.pointerId) {
      panRef.current = null;
      return;
    }
    const linkLabelDrag = linkLabelDragRef.current;
    if (linkLabelDrag?.pointerId === event.pointerId) {
      linkLabelDragRef.current = null;
      const key = `${linkLabelDrag.linkId}:${linkLabelDrag.nodeId}`;
      if (movedRef.current && svgRef.current) {
        const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
        props.onLinkEndpointLabelMove(
          linkLabelDrag.linkId,
          linkLabelDrag.nodeId,
          linkLabelDrag.origin.x + point.x - linkLabelDrag.start.x,
          linkLabelDrag.origin.y + point.y - linkLabelDrag.start.y,
        );
      }
      setLinkLabelPositions((current) => { const next = { ...current }; delete next[key]; return next; });
      movedRef.current = false;
      return;
    }
    const labelDrag = labelDragRef.current;
    if (labelDrag?.pointerId === event.pointerId) {
      labelDragRef.current = null;
      if (movedRef.current && svgRef.current) {
        const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
        props.onNodeLabelMove(labelDrag.nodeId, labelDrag.origin.x + point.x - labelDrag.start.x, labelDrag.origin.y + point.y - labelDrag.start.y);
      }
      setLabelPositions((current) => { const next = { ...current }; delete next[labelDrag.nodeId]; return next; });
      movedRef.current = false;
      return;
    }
    const drawingDrag = drawingDragRef.current;
      if (drawingDrag?.pointerId === event.pointerId) {
      drawingDragRef.current = null;
      if (movedRef.current && svgRef.current) {
        const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
        const x = drawingDrag.origin.x + point.x - drawingDrag.start.x;
        const y = drawingDrag.origin.y + point.y - drawingDrag.start.y;
        // Keep the dragged position until the server confirms, so the drawing doesn't snap back first.
        setDrawingPositions((current) => ({ ...current, [drawingDrag.drawingId]: { x, y } }));
        void Promise.resolve(props.onDrawingMove(drawingDrag.drawingId, x, y)).finally(() => setDrawingPositions((current) => { const next = { ...current }; delete next[drawingDrag.drawingId]; return next; }));
      }
      movedRef.current = false;
      return;
    }
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) return;
    dragRef.current = null;
    if (movedRef.current && svgRef.current) {
      const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect(), false);
      const delta = moveSelectionDelta(drag.start, point, props.snapToGrid, drag.origins.values());
      lastMoveRef.current = drag.origins;
      props.onNodeMoveEnd(drag.nodeIds.flatMap((id) => { const origin = drag.origins.get(id); return origin ? [{ id, x: origin.x + delta.x, y: origin.y + delta.y }] : []; }));
    }
  }

  function dropTemplate(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    setDropActive(false);
    const templateId = event.dataTransfer.getData("application/x-network-simulator-template");
    if (!templateId || !svgRef.current) return;
    const point = scenePoint(event.clientX, event.clientY, svgRef.current.getBoundingClientRect());
    props.onDropTemplate(templateId, point.x, point.y);
  }

  useEffect(() => {
    const type = "application/x-network-simulator-template";
    const over = (event: globalThis.DragEvent) => {
      if (!event.dataTransfer?.types.includes(type) || surfaceRef.current?.contains(event.target as globalThis.Node | null)) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "copy";
    };
    const drop = (event: globalThis.DragEvent) => {
      if (!event.dataTransfer?.types.includes(type) || surfaceRef.current?.contains(event.target as globalThis.Node | null) || !svgRef.current) return;
      event.preventDefault();
      const templateId = event.dataTransfer.getData(type);
      if (!templateId) return;
      const rect = svgRef.current.getBoundingClientRect();
      // Dropping back on the device sidebar cancels; a drop on the docks beside the map still lands on the map edge.
      if ((event.target as Element | null)?.closest?.("[data-device-rail]")) return;
      const x = Math.min(Math.max(event.clientX, rect.left + 40), rect.right - 40);
      const y = Math.min(Math.max(event.clientY, rect.top + 40), rect.bottom - 40);
      const point = scenePoint(x, y, rect);
      props.onDropTemplate(templateId, point.x, point.y);
    };
    window.addEventListener("dragover", over);
    window.addEventListener("drop", drop);
    return () => { window.removeEventListener("dragover", over); window.removeEventListener("drop", drop); };
  });

  const drawingLayer = (front: boolean) => orderedDrawings.filter(({ drawing }) => (Number(drawing.z_index ?? 0) >= FRONT_LAYER_Z) === front).map(({ drawing, markup }) => {
        const position = drawingPositions[drawing.drawing_id] ?? { x: Number(drawing.x ?? 0), y: Number(drawing.y ?? 0) };
        const selected = props.selectedDrawingId === drawing.drawing_id;
        const live = drawingSizes[drawing.drawing_id];
        const width = live?.width ?? Number(drawing.width ?? 160); const height = live?.height ?? Number(drawing.height ?? 90);
        const shownMarkup = live ? sanitizeDrawingSvg(resizeSvgMarkup(typeof drawing.svg === "string" ? drawing.svg : "", live.width, live.height)) || markup : markup;
        return <g key={drawing.drawing_id} data-canvas-drawing="true" className="cursor-move" transform={`translate(${position.x},${position.y}) rotate(${Number(drawing.rotation ?? 0)})`} onPointerDown={(event) => startDrawingMove(event, drawing)} onClick={(event) => { event.stopPropagation(); props.onDrawingClick(drawing.drawing_id); }} onContextMenu={() => props.onDrawingClick(drawing.drawing_id)}>
          {selected && <rect className="fill-none stroke-primary stroke-2 [stroke-dasharray:6_4]" x="-3" y="-3" width={width + 6} height={height + 6} />}
          <g dangerouslySetInnerHTML={{ __html: shownMarkup }} />
          {selected && !props.projectLocked && <rect className="fill-primary stroke-card stroke-2 [cursor:nwse-resize]" x={width - 5} y={height - 5} width="10" height="10" rx="2" onPointerDown={(event) => startDrawingResize(event, drawing)} />}
        </g>;
      });
  return <div ref={surfaceRef} className={`relative h-full min-h-0 w-full overflow-hidden bg-background ${dropActive ? "outline outline-2 outline-primary" : ""}`} onDragOver={(event) => { if (event.dataTransfer.types.includes("application/x-network-simulator-template")) { event.preventDefault(); event.dataTransfer.dropEffect = "copy"; setDropActive(true); } }} onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget as globalThis.Node | null)) setDropActive(false); }} onDrop={dropTemplate}>
    <svg ref={svgRef} viewBox={`${view.x} ${view.y} ${view.width} ${view.height}`} role="group" aria-label="Network topology canvas" tabIndex={0} onPointerDown={startPan} onPointerMove={moveNode} onPointerUp={endMove} onPointerCancel={endMove} onKeyDown={onKeyDown} onKeyUp={onKeyUp} onBlur={onBlur}  onClick={(event) => {
      if (panMovedRef.current) { panMovedRef.current = false; return; }
      if (event.target === event.currentTarget || (event.target as Element).tagName === "rect") {
        const point = scenePoint(event.clientX, event.clientY, svgRef.current!.getBoundingClientRect());
        props.onCanvasClick(point);
      }
    }} onContextMenu={(event) => { if ((event.target as Element).tagName === "rect" && !(event.target as Element).closest("[data-canvas-node], [data-canvas-link], [data-canvas-drawing]")) props.onClearSelection(); }}>
      <defs><pattern id="sim-grid" width="24" height="24" patternUnits="userSpaceOnUse"><circle cx="1" cy="1" r="1" fill="currentColor" /></pattern></defs>
      <rect className={`fill-foreground/10 ${props.gridVisible ? "" : "hidden"}`} x={view.x} y={view.y} width={view.width} height={view.height} fill="url(#sim-grid)" />
      {drawingLayer(false)}
      {props.links.map((link, linkIndex) => {
        const endpoints = (link.nodes ?? []).map((endpoint) => ({ endpoint, node: nodeMap.get(endpoint.node_id) })).filter((item): item is { endpoint: LinkEndpoint; node: Node } => Boolean(item.node));
        const source = endpoints[0];
        if (!source || endpoints.length < 2) return null;
        const selected = props.selection?.kind === "link" && props.selection.id === link.link_id;
        // Several cables between the same two devices (e.g. a bond) are drawn side by side instead of on top of each other.
        const pairKey = (l: Link) => (l.nodes ?? []).map((e) => e.node_id).sort().join("|");
        const siblings = props.links.filter((l) => pairKey(l) === pairKey(link) && (l.nodes ?? []).length === 2);
        const sibling = siblings.indexOf(link);
        const spacing = siblings.length > 1 && sibling >= 0 ? (sibling - (siblings.length - 1) / 2) * 14 : 0;
        const pdx = Number(endpoints[1].node.x ?? 0) - Number(source.node.x ?? 0); const pdy = Number(endpoints[1].node.y ?? 0) - Number(source.node.y ?? 0);
        const plen = Math.hypot(pdx, pdy) || 1;
        const shift = { x: -pdy / plen * spacing, y: pdx / plen * spacing };
        const shifted = (point: { x: number; y: number }) => ({ x: point.x + shift.x, y: point.y + shift.y });
        const sourcePoint = shifted(portPoint(source.node, source.endpoint));
        const targetPoint = shifted(portPoint(endpoints[1].node, endpoints[1].endpoint));
        void linkIndex;
        const style = (link.link_style && typeof link.link_style === "object" ? link.link_style : {}) as Record<string, unknown>;
        const stroke = typeof style.color === "string" ? style.color : undefined;
        const strokeWidth = Number.isFinite(Number(style.width)) && Number(style.width) > 0 ? Number(style.width) : 2;
        const dash = link.suspend ? "6 4" : linkDash(style.type);
        return <g key={link.link_id} data-canvas-link="true" className="cursor-pointer" onClick={(event) => { event.stopPropagation(); props.onLinkClick(link.link_id); }} onContextMenu={() => props.onLinkClick(link.link_id)} onKeyDown={(event) => { if (event.key === "Enter" || event.key === " ") props.onLinkClick(link.link_id); }} role="button" aria-label={`Ethernet segment connecting ${endpoints.map(({ node }) => node.name).join(", ")}`} tabIndex={0}>
          {endpoints.slice(1).map(({ endpoint, node }) => { const point = shifted(portPoint(node, endpoint)); const d = linkPath(sourcePoint, point, style); return <g key={`${endpoint.node_id}:${endpoint.adapter_number}:${endpoint.port_number}`}><path className={`${selected ? "stroke-primary" : "stroke-foreground"} ${link.suspend ? "[stroke-dasharray:6_4]" : ""}`} d={d} fill="none" style={{ stroke, strokeWidth: selected ? Math.max(strokeWidth, 2.5) : strokeWidth, strokeDasharray: dash, opacity: Number(style.type) === 0 ? 0 : undefined }} /><path className="fill-none stroke-transparent [stroke-width:14]" d={d} /></g>; })}
          {Boolean(link.capturing) && <g className="pointer-events-none" transform={`translate(${(sourcePoint.x+targetPoint.x)/2},${(sourcePoint.y+targetPoint.y)/2-12})`}><rect className={link.wireshark ? "fill-primary" : "fill-destructive"} x="-25" y="-10" width="50" height="18" rx="9"/><text className="fill-primary-foreground" y="3" textAnchor="middle" fontSize="10" fontWeight="700">{link.wireshark ? "◉ WS" : "● CAP"}</text></g>}
          {endpoints.map(({ endpoint, node }, index) => {
            const other = endpoints[index === 0 ? 1 : 0]?.node;
            const dx = other ? Number(other.x ?? 0) - Number(node.x ?? 0) : 0;
            const dy = other ? Number(other.y ?? 0) - Number(node.y ?? 0) : 0;
            const distance = Math.hypot(dx, dy) || 1;
            return <circle key={`status:${endpoint.node_id}`} className={node.status === "started" ? "fill-success" : "fill-muted-foreground"} cx={Number(node.x ?? 0) + dx / distance * 27 + shift.x} cy={Number(node.y ?? 0) + dy / distance * 27 + shift.y} r="3" />;
          })}
          {endpoints.map(({ endpoint, node }) => {
            const localPort = localPortPoint(portIndex(node, endpoint), portCount(node));
            const key = `${link.link_id}:${endpoint.node_id}`;
            const savedLabel = endpoint.label;
            const text = savedLabel ? String(savedLabel.text ?? "") : portLabel(node, endpoint);
            if (!props.showInterfaceLabels || !text) return null;
            // Default spot: out along the link, clear of the device icon and its name (which sits below the icon).
            const peer = endpoints.find((item) => item.node.node_id !== node.node_id)?.node;
            const dx = peer ? Number(peer.x ?? 0) - Number(node.x ?? 0) : 1; const dy = peer ? Number(peer.y ?? 0) - Number(node.y ?? 0) : 0;
            const len = Math.hypot(dx, dy) || 1;
            const along = { x: dx / len * 46 - dy / len * 7 + shift.x, y: dy / len * 46 + dx / len * 7 + shift.y };
            void localPort;
            const position = linkLabelPositions[key] ?? { x: Number(savedLabel?.x ?? along.x), y: Number(savedLabel?.y ?? along.y) };
            return <g key={`label:${endpoint.node_id}`} transform={`translate(${Number(node.x ?? 0)},${Number(node.y ?? 0)})`}>
              <text className="fill-foreground text-[11px] [paint-order:stroke] [stroke:var(--background)] [stroke-width:3px]" style={svgTextStyle(savedLabel?.style)} x={position.x} y={position.y} transform={Number(savedLabel?.rotation) ? `rotate(${Number(savedLabel?.rotation)}, ${position.x}, ${position.y})` : undefined} onPointerDown={(event) => startLinkLabelMove(event, link, endpoint, node)} onClick={(event) => event.stopPropagation()} onContextMenu={(event) => event.stopPropagation()}>{text}</text>
            </g>;
          })}
        </g>;
      })}
      {props.connecting && props.linkEndpoints.length === 1 && cursorPoint && (() => {
        const endpoint = props.linkEndpoints[0]!;
        const node = nodeMap.get(endpoint.node_id);
        if (!node) return null;
        const point = portPoint(node, endpoint);
        return <line className="stroke-primary [stroke-width:2] [stroke-dasharray:6_4]" x1={point.x} y1={point.y} x2={cursorPoint.x} y2={cursorPoint.y} />;
      })()}
      {props.nodes.map((node) => {
        const x = Number(node.x ?? 0);
        const y = Number(node.y ?? 0);
        const selected = (props.selection?.kind === "node" && props.selection.id === node.node_id) || props.selectedNodeIds.includes(node.node_id);
        const symbol = resolveCanvasSymbol(node.node_type ?? "", node.symbol, props.symbolDefaults, props.customSymbolIds);
        const symbolAsset = symbol.kind === "default" ? defaultCanvasSymbolAsset(node.node_type ?? "", symbol.name) : null;
        const Icon = symbol.kind === "default" ? iconForSymbolName(symbol.name, node.node_type ?? "") : iconForType(node.node_type ?? "");
        const label = node.label && typeof node.label === "object" ? node.label as Record<string, unknown> : {};
        const labelPosition = labelPositions[node.node_id] ?? { x: Number(label.x ?? 0), y: Number(label.y ?? 56) };
        const suspended = node.status === "suspended" || node.status === "suspending";
        return <g
          key={node.node_id}
          data-canvas-node="true"
          transform={`translate(${x},${y})`}
          className={`[pointer-events:all] ${props.connecting ? "cursor-crosshair" : node.locked || props.projectLocked ? "cursor-not-allowed" : "cursor-move"} outline-none focus:outline-none focus-visible:outline-none`}
          style={{ pointerEvents: "all" }}
          onPointerDown={(event) => startMove(event, node)}
          onClick={(event) => {
            event.stopPropagation();
            if (props.connecting) {
              event.currentTarget.dispatchEvent(new MouseEvent("contextmenu", {
                bubbles: true,
                cancelable: true,
                button: 2,
                clientX: event.clientX,
                clientY: event.clientY,
              }));
            } else if (event.metaKey || event.ctrlKey) {
              props.onMultiSelectNode(node.node_id);
            } else if (!movedRef.current) {
              props.onNodeClick(node.node_id);
            }
            movedRef.current = false;
          }}
          onContextMenu={() => props.onNodeContext(node.node_id)}
          onDoubleClick={(event) => {
            event.stopPropagation();
            if (!draggedNodeRef.current) props.onNodeDoubleClick(node.node_id);
            draggedNodeRef.current = false;
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" || event.key === " ") {
              event.preventDefault();
              props.onNodeClick(node.node_id);
            }
          }}
          role="button"
          aria-label={`Node ${node.name}`}
          tabIndex={0}
        >
          <rect className="fill-transparent [pointer-events:all]" x={-nodeHitWidth / 2} y={-36 - hitExtraY} width={nodeHitWidth} height={nodeHitHeight} pointerEvents="all" />
          {selected && <rect className="fill-primary/10 stroke-primary stroke-2" x="-48" y="-36" width="96" height="101" rx="6" />}
          {symbol.kind === "custom" ? <AuthenticatedSymbolImage symbolId={symbol.symbolId} fallback={null} /> : <>
            <Icon className="stroke-foreground" x={-24} y={-24} width={48} height={48} strokeWidth={1.5} />
            {symbolAsset && <image className="[pointer-events:none]" href={defaultSymbolUrls[symbolAsset]} x="-32" y="-32" width="64" height="64" preserveAspectRatio="xMidYMid meet" />}
          </>}
          <circle className={node.status === "started" ? "fill-success" : suspended ? "fill-warning" : "fill-muted-foreground"} cx="22" cy="-21" r="4" />
          {(node.locked || props.projectLocked) && <text className="fill-muted-foreground text-xs" x="-22" y="-17" aria-label="Locked">🔒</text>}
          <text className="fill-foreground text-xs [text-anchor:middle] [paint-order:stroke] [stroke:var(--background)] [stroke-width:4px]" data-node-label="true" style={{ ...svgTextStyle(label.style), fontSize: nodeLabelFontSize }} transform={Number(label.rotation) ? `rotate(${Number(label.rotation)}, ${labelPosition.x}, ${labelPosition.y})` : undefined} x={labelPosition.x} y={labelPosition.y} onPointerDown={(event) => startLabelMove(event, node)} onClick={(event) => event.stopPropagation()}>{String(label.text ?? node.name)}</text>
        </g>;
        })}
      {drawingLayer(true)}
      {selectionBox && <rect className="fill-primary/10 stroke-primary [stroke-dasharray:5_3]" x={selectionBox.x} y={selectionBox.y} width={selectionBox.width} height={selectionBox.height} />}
      {props.nodes.length === 0 && <g className="fill-muted-foreground text-sm [text-anchor:middle]"><Network className="stroke-muted-foreground" x={-16} y={-30} width={32} height={32} /><text y="54">Your canvas is ready</text><text className="fill-muted-foreground text-xs" y="77">Drop a device here or add one from the library on the left.</text></g>}
    </svg>
  </div>;
}
