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
  return (
    <header className="screen-head">
      {breadcrumb === undefined ? null : <div className="caption">{breadcrumb}</div>}
      <div className="screen-title"><h1 ref={heading} className="h1" tabIndex={-1}>
        {title}
      </h1>{actions === undefined ? null : <div className="acts">{actions}</div>}</div>
      {sub === undefined ? null : <p className="sub">{sub}</p>}
    </header>
  );
}
