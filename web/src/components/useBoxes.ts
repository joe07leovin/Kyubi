import { useLayoutEffect, useState, type RefObject } from 'react';

/** A drawn box, relative to the picture that holds it. */
export interface Box { readonly left: number; readonly right: number; readonly top: number; readonly bottom: number }

/**
 * Where each marked box of a picture sits, measured after layout and again whenever the picture
 * or a box changes size, so wires drawn between boxes follow them. Boxes are the elements under
 * `root` carrying `data-<attribute>`; the map is keyed by that attribute's value.
 */
export function useBoxes(root: RefObject<HTMLElement | null>, attribute: string, deps: readonly unknown[]): ReadonlyMap<string, Box> {
  const [boxes, setBoxes] = useState<ReadonlyMap<string, Box>>(new Map());
  useLayoutEffect(() => {
    const element = root.current;
    if (element === null) { return; }
    const selector = `[data-${attribute}]`;
    const measure = () => {
      const origin = element.getBoundingClientRect();
      setBoxes(new Map([...element.querySelectorAll<HTMLElement>(selector)].map((node) => {
        const r = node.getBoundingClientRect();
        return [node.getAttribute(`data-${attribute}`) ?? '', { left: r.left - origin.left, right: r.right - origin.left, top: r.top - origin.top, bottom: r.bottom - origin.top }];
      })));
    };
    measure();
    if (typeof ResizeObserver === 'undefined') { window.addEventListener('resize', measure); return () => { window.removeEventListener('resize', measure); }; }
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    for (const node of element.querySelectorAll(selector)) { observer.observe(node); }
    return () => { observer.disconnect(); };
    // The caller names what moves the boxes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [root, attribute, ...deps]);
  return boxes;
}
