import { useEffect, useRef } from 'react';

/**
 * The screen's title. It takes the keyboard focus when the screen opens, so after choosing a
 * screen in the rail the next Tab goes into that screen and a screen reader says where you are.
 */
export function ScreenHeader({ title, sub }: { readonly title: string; readonly sub?: string }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus();
  }, []);
  return (
    <header className="screen-head">
      <h1 ref={heading} className="h1" tabIndex={-1}>
        {title}
      </h1>
      {sub === undefined ? null : <p className="sub">{sub}</p>}
    </header>
  );
}
