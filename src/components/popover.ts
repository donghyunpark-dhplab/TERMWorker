import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";

/** Least gap kept between a menu and the window edge. */
const EDGE = 6;

/**
 * Keeps the `.popover` inside `ref` within the window: when it would stick out
 * on the right (or the left), it is moved sideways by exactly that much, so a
 * menu opened near an edge is never cut off. Measured in a layout effect, so it
 * is settled before paint, and again when the window is resized. Menus that
 * place themselves (`.sim-add-menu`) are left alone.
 */
export function useKeepInWindow(open: boolean, ref: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    if (!open) return;
    const fit = () => {
      const menu = ref.current?.querySelector<HTMLElement>(".popover:not(.sim-add-menu)");
      if (!menu) return;
      menu.style.translate = "";
      const r = menu.getBoundingClientRect();
      const room = document.documentElement.clientWidth;
      let dx = 0;
      if (r.right > room - EDGE) dx = room - EDGE - r.right;
      if (r.left + dx < EDGE) dx = EDGE - r.left;
      if (dx) menu.style.translate = `${Math.round(dx)}px 0`;
    };
    fit();
    window.addEventListener("resize", fit);
    return () => window.removeEventListener("resize", fit);
  }, [open, ref]);
}

/**
 * Open/close state for a popover menu next to its button (`ref` goes on the
 * wrapper that holds both). It closes on a click anywhere outside the wrapper
 * and on Escape.
 *
 * The listeners are in the capture phase: panels such as the Simulator stop
 * mousedown from bubbling, and the terminal handles Escape itself, so a bubble
 * listener on window would never see either.
 */
export function usePopover() {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    const onMouse = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Only the menu gets this Escape; it should not also reach the terminal.
      e.stopPropagation();
      e.preventDefault();
      setOpen(false);
    };
    window.addEventListener("mousedown", onMouse, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("mousedown", onMouse, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);
  useKeepInWindow(open, ref);
  return { open, setOpen, ref };
}
