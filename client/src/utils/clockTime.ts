/** The time of day of `at`, with the date in front when that was another day. */
export function clockTime(at: number, options?: Intl.DateTimeFormatOptions, now: number = Date.now()): string {
  const d = new Date(at);
  const today = new Date(now);
  const time = d.toLocaleTimeString([], options);
  if (d.toDateString() === today.toDateString()) return time;
  const year = d.getFullYear() === today.getFullYear() ? undefined : 'numeric';
  return `${d.toLocaleDateString([], { day: 'numeric', month: 'short', year })}, ${time}`;
}
