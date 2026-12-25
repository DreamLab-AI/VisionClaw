/** What is half-written on the page, by kind only: at a sign-out it is dropped, and the person is told so. */
import { useEffect } from 'react';

const open = new Map<symbol, string>();

/** `what` names the kind of work ("a pod file"), never its words; null while there is none. */
export function useUnsavedWork(what: string | null): void {
  useEffect(() => {
    if (what === null) return;
    const key = Symbol(what);
    open.set(key, what);
    return () => { open.delete(key); };
  }, [what]);
}

export const unsavedWork = (): string[] => [...new Set(open.values())];
