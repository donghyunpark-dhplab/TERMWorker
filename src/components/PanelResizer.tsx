import { useCallback, useState, type RefObject } from "react";

/**
 * Height the terminal keeps when panels docked under it are dragged taller: about
 * six rows of the 14 px font plus the pane's padding. The same floor is the
 * terminal area's CSS min-height (styles.css), so panels shrink instead when the
 * window gets smaller.
 */
export const TERMINAL_MIN = 112;

const KEY = "termworker.panelHeight.";

function load(name: string, fallback: number): number {
  const v = Number(localStorage.getItem(KEY + name));
  return Number.isFinite(v) && v > 0 ? v : fallback;
}

/** A docked panel's height, remembered across runs (localStorage, like the other UI settings). */
export function usePanelHeight(name: string, fallback: number) {
  const [height, setHeight] = useState(() => load(name, fallback));
  const set = useCallback(
    (h: number | null) => {
      const next = h ?? fallback;
      if (h === null) localStorage.removeItem(KEY + name);
      else localStorage.setItem(KEY + name, String(Math.round(next)));
      setHeight(next);
    },
    [name, fallback],
  );
  return [height, set] as const;
}

/**
 * The top edge of a panel docked under the terminal: drag to change its height,
 * double-click for the default. While dragging, the height is set on the element
 * directly (no React render per mouse move); the terminal follows through its
 * ResizeObserver, and the backend hears the new size at a limited rate
 * (TermSession).
 */
export function ResizeEdge({
  panel,
  min,
  fallback,
  onResize,
}: {
  panel: RefObject<HTMLElement | null>;
  min: number;
  /** The default height. */
  fallback: number;
  /** The new height, or null for the default. */
  onResize: (height: number | null) => void;
}) {
  const start = (e: React.MouseEvent) => {
    const el = panel.current;
    if (e.button !== 0 || !el) return;
    e.preventDefault();
    const startY = e.clientY;
    const startH = el.getBoundingClientRect().height;
    const area = document.querySelector<HTMLElement>(".terminal-area");
    const room = area ? Math.max(0, area.getBoundingClientRect().height - TERMINAL_MIN) : 0;
    const max = Math.max(min, startH + room);
    let h = startH;
    const move = (ev: MouseEvent) => {
      h = Math.round(Math.min(max, Math.max(min, startH + startY - ev.clientY)));
      el.style.height = `${h}px`;
    };
    const end = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", end);
      document.body.classList.remove("resizing-rows");
      if (h !== startH) onResize(h);
    };
    document.body.classList.add("resizing-rows");
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", end);
  };
  return (
    <div
      className="panel-resize"
      title="Drag to resize · Double-click for the default height"
      onMouseDown={start}
      onDoubleClick={() => {
        if (panel.current) panel.current.style.height = `${fallback}px`;
        onResize(null);
      }}
    />
  );
}
