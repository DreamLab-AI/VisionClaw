/** A source of the roster that answered and then stopped (`sourceSilent` of `/bots/data`), else null. */
export interface SourceSilence {
  /** When it last answered. */
  lastAnswer: string;
  /** No source that ever answered still does, so no polled agent is of now. */
  everySource: boolean;
}

/** A time of today by the clock, an older one with its day. */
function clock(iso: string, now: Date): string | undefined {
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return undefined;
  const time = at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  return at.toDateString() === now.toDateString() ? time : `${at.toLocaleDateString()} ${time}`;
}

/** What to say beside the agents while a source of them is silent. */
export function sourceSilenceText(silence: SourceSilence | null | undefined, now = new Date()): string | undefined {
  if (!silence) return undefined;
  const at = clock(silence.lastAnswer, now);
  if (silence.everySource) return at ? `Agents as of ${at}, source not answering` : 'Agent source not answering';
  return `One agent source not answering${at ? ` since ${at}` : ''}`;
}

/** What the last polls brought, as `BotsDataContext` gives it. */
interface Polls {
  error?: Error | null;
  /** When the list shown was received (epoch ms); 0 before the first. */
  lastUpdate?: number;
  sourceSilent?: SourceSilence | null;
}

/** Why the agents shown may not be those of now, for a place with one line. */
export function rosterNotice(polls: Polls | undefined, now = new Date()): string | undefined {
  if (!polls?.error) return sourceSilenceText(polls?.sourceSilent, now);
  const at = polls.lastUpdate ? clock(new Date(polls.lastUpdate).toISOString(), now) : undefined;
  return at ? `Agents as of ${at}, roster not available` : 'Agent roster not available';
}
