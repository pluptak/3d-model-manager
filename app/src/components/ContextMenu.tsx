// A right-click menu (useApp.openMenu). A submenu replaces the list, with a way back. Closes on a
// choice, a click elsewhere, Escape, scrolling or the window losing focus.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useApp, type MenuItem } from "../store";
import { Icon } from "./Icon";

export function ContextMenu() {
  const menu = useApp((s) => s.menu);
  const { closeMenu } = useApp.getState();
  const [stack, setStack] = useState<MenuItem[][]>([]);
  const [pos, setPos] = useState({ x: 0, y: 0 });
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => setStack(menu ? [menu.items] : []), [menu]);

  // Keep the menu on screen.
  useLayoutEffect(() => {
    if (!menu || !ref.current) return;
    const r = ref.current.getBoundingClientRect();
    setPos({ x: Math.min(menu.x, window.innerWidth - r.width - 8), y: Math.min(menu.y, window.innerHeight - r.height - 8) });
  }, [menu, stack]);

  useEffect(() => {
    if (!menu) return;
    const onDown = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && closeMenu();
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && closeMenu();
    window.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey);
    window.addEventListener("blur", closeMenu);
    window.addEventListener("wheel", closeMenu, { passive: true });
    return () => {
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("blur", closeMenu);
      window.removeEventListener("wheel", closeMenu);
    };
  }, [menu, closeMenu]);

  if (!menu || !stack.length) return null;
  const items = stack[stack.length - 1];

  return (
    <div ref={ref} className="context-menu" role="menu" style={{ left: pos.x, top: pos.y }}>
      {stack.length > 1 && (
        <button className="menu-item back" role="menuitem" onClick={() => setStack(stack.slice(0, -1))}>
          <Icon name="chevronLeft" size={14} /> Back
        </button>
      )}
      {items.map((item) => (
        <button
          key={item.label}
          role="menuitem"
          className={`menu-item ${item.danger ? "danger" : ""}`}
          disabled={item.disabled}
          data-menu={item.label}
          onClick={() => {
            if (item.submenu) {
              setStack([...stack, item.submenu]);
            } else {
              closeMenu();
              item.onSelect?.();
            }
          }}
        >
          <span>{item.label}</span>
          {item.submenu && <Icon name="chevronRight" size={14} />}
        </button>
      ))}
    </div>
  );
}
