import { useLayoutEffect, useRef, useState, type RefObject } from "react";

/**
 * A one-row bar that never wraps gives way in steps, by what fits: tier 0 shows
 * everything, each higher tier hides or folds a little more, up to `max`.
 *
 * The step is measured, not computed from widths, so other fonts need no
 * retuning: after each render, while the row's contents overflow it
 * (`scrollWidth > clientWidth`), go one tier up (layout effect, so it settles
 * before paint). Anything that can change the contents' width (the row's own
 * width, the items shown, their labels) belongs in `key`: a new key starts
 * again from tier 0, so widening never leaves the row stuck in a tighter tier.
 * The tier only rises between key changes, so it cannot oscillate. Items that
 * shrink on their own (an ellipsis) give way first; only when they are at
 * their minimum and the row still overflows does the next tier start.
 */
export function useFitTier(row: RefObject<HTMLElement | null>, key: string, max: number): number {
  const [tier, setTier] = useState(0);
  const last = useRef(key);
  useLayoutEffect(() => {
    if (last.current !== key) {
      last.current = key;
      if (tier !== 0) {
        setTier(0);
        return;
      }
    }
    const el = row.current;
    if (el && tier < max && el.scrollWidth > el.clientWidth) setTier(tier + 1);
  });
  // A smaller `max` (e.g. a serial tab became a TCP tab) caps a tier left from before.
  return Math.min(tier, max);
}

/** Width of `ref`'s element (its clientWidth), followed with a ResizeObserver. */
export function useElementWidth(ref: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const read = () => setWidth(el.clientWidth);
    read();
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return width;
}
