/**
 * Source group — Provenance (id `provenance`). registry/placement.ts (ADR-2189) decides which section shows each field.
 *
 * Phase-1 W-G client surface for the assertion-version provenance subsystem
 * (ADR-049). The fields are CLIENT-ONLY and DEFAULT-OFF: they gate whether the
 * node detail panel renders attribution (did:nostr / activity URN /
 * prov:generatedAtTime / signature) and the timeline scrubber. Paths carry no
 * server bucket (serverBucketFor → null).
 */
import type { GroupData, RegistryField } from '../types';

const fields: RegistryField[] = [
  {
    key: 'showAttribution',
    subgroup: 'Attribution',
    label: 'Show Node Attribution',
    type: 'toggle',
    path: 'provenance.showAttribution',
    default: false,
    description: 'Show the provenance attribution section (did:nostr, activity URN, generated-at time, signature status) on the node detail panel.',
  },
  {
    key: 'enableTimeline',
    subgroup: 'Timeline',
    label: 'Enable Timeline Scrubber',
    type: 'toggle',
    path: 'provenance.enableTimeline',
    default: false,
    description: 'Mount the bottom-docked bi-temporal timeline scrubber (ADR-049 state-at). Fades/highlights nodes by the runtime assertion subjects valid at the scrubbed instant. Overlays the atemporal corpus backdrop; does not replace it.',
  },
  {
    key: 'diffMode',
    subgroup: 'Timeline',
    label: 'Timeline diff',
    type: 'toggle',
    path: 'provenance.diffMode',
    default: false,
    description: 'Compare two instants: marks subjects added (green) or retracted (red) between t1 and t2. The same control as the Diff checkbox on the timeline scrubber.',
  },
  {
    key: 'showFooting',
    subgroup: 'Footing',
    label: 'Offer "What Does This Rest On?"',
    type: 'toggle',
    path: 'provenance.showFooting',
    default: false,
    description: 'Experiment: a button on the node detail panel lists the pages this page is recorded to need, and up to three it may also need, with the reason. Worked out in the browser from the links shown. Answers are not sent or stored.',
  },
];

export const provenance: GroupData = {
  id: 'provenance',
  label: 'Provenance',
  description: 'Client-only overlays for assertion-version attribution and the timeline.',
  loadPaths: ['provenance'],
  fields,
};
