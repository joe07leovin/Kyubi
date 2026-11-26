import { useEffect, useRef, type ReactNode } from 'react';

/**
 * The screen's title. It takes the keyboard focus when the screen opens, so after choosing a
 * screen in the rail the next Tab goes into that screen and a screen reader says where you are.
 */
export function ScreenHeader({ title, sub, actions, breadcrumb }: { readonly title: string; readonly sub?: string | undefined; readonly actions?: ReactNode; readonly breadcrumb?: ReactNode }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus();
  }, []);
  const name = <h1 ref={heading} className="sr-only" tabIndex={-1}>{title}</h1>;
  if (breadcrumb === undefined && actions === undefined && sub === undefined) { return name; }
  return (
    <header className="screen-head">
      {name}
      {breadcrumb}
      {sub === undefined ? null : <p className="sub">{sub}</p>}
      {actions === undefined ? null : <div className="acts">{actions}</div>}
    </header>
  );
}
