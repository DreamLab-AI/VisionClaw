/**
 * How the selected node is connected: one group per relation and direction, with
 * where each link came from (ADR-2204 provenance) beside it.
 */
import React, { useMemo, useState } from 'react';
import type { ConnectionProvenance, NodeConnection } from '../utils/graphIndex';

/** Rows a group shows before it is expanded. */
export const GROUP_LIMIT = 30;

const nf = new Intl.NumberFormat('en-GB');

const PROVENANCE: Record<NonNullable<ConnectionProvenance> | 'none', { label: string; title: string; color: string }> = {
  asserted: { label: 'asserted', title: 'Written by an author', color: '#6fdca0' },
  inferred: { label: 'inferred', title: 'Worked out by the reasoner', color: '#e6c24a' },
  derived: { label: 'derived', title: 'Made by the import, not by an author', color: '#b9a7f0' },
  none: { label: 'not recorded', title: 'The server did not say where this link came from', color: '#b4b4b4' },
};

export interface ConnectionGroup {
  key: string;
  relation: string | null;
  direction: NodeConnection['direction'];
  items: NodeConnection[];
}

/** Largest group first; ties by name, outgoing before incoming. */
export function groupConnections(connections: readonly NodeConnection[]): ConnectionGroup[] {
  const groups = new Map<string, ConnectionGroup>();
  for (const c of connections) {
    const key = `${c.direction}:${c.relation ?? ''}`;
    const g = groups.get(key);
    if (g) g.items.push(c); else groups.set(key, { key, relation: c.relation, direction: c.direction, items: [c] });
  }
  return [...groups.values()].sort((a, b) => b.items.length - a.items.length
    || (a.relation ?? '').localeCompare(b.relation ?? '') || b.direction.localeCompare(a.direction));
}

/** camelCase or snake_case relation → words ("dependsOn" → "depends on"). */
export function relationWords(relation: string | null): string {
  if (!relation) return 'linked, no relation given';
  return relation.replace(/([a-z])([A-Z])/g, '$1 $2').replace(/[_-]+/g, ' ').toLowerCase();
}

const Group: React.FC<{ group: ConnectionGroup; marked: boolean; onOpen: (id: string) => void }> = ({ group, marked, onOpen }) => {
  const [expanded, setExpanded] = useState(false);
  const outgoing = group.direction === 'outgoing';
  const words = relationWords(group.relation);
  const hidden = group.items.length - GROUP_LIMIT;
  const shown = expanded ? group.items : group.items.slice(0, GROUP_LIMIT);
  return (
    <section aria-label={`${words}, ${group.direction}`} data-testid="connection-group" style={{ marginBottom: 12 }}>
      <h4 style={{ margin: '0 0 2px', fontSize: 12, fontWeight: 600, color: '#cfd8dc' }}>
        <span aria-hidden="true" style={{ color: '#8ecfff', marginRight: 6 }}>{outgoing ? '→' : '←'}</span>
        {words} <span style={{ color: '#b4b4b4', fontWeight: 400 }}>{group.direction}, {nf.format(group.items.length)}</span>
      </h4>
      <ul style={{ listStyle: 'none', padding: 0, margin: 0 }}>
        {shown.map((c, i) => {
          const p = PROVENANCE[c.provenance ?? 'none'];
          return (
            // Two edges of one relation may join the same pair, so the id alone is not a key.
            <li key={`${c.id}:${i}`} style={{ display: 'flex', alignItems: 'baseline', gap: 8, borderBottom: '1px solid rgba(255, 255, 255, 0.04)' }}>
              <button
                type="button"
                onClick={() => onOpen(c.id)}
                title={c.label}
                style={{
                  flex: 1, minWidth: 0, textAlign: 'left', background: 'transparent', border: 'none', color: '#8ecfff',
                  cursor: 'pointer', padding: '5px 4px', fontSize: 12, fontFamily: 'inherit',
                  overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
                }}
              >
                {c.label}
              </button>
              {marked && <span title={p.title} style={{ color: p.color, fontSize: 11, flexShrink: 0 }}>{p.label}</span>}
            </li>
          );
        })}
      </ul>
      {hidden > 0 && (
        <button
          type="button"
          aria-expanded={expanded}
          onClick={() => setExpanded((v) => !v)}
          style={{
            background: 'transparent', border: 'none', color: '#bbb', cursor: 'pointer',
            padding: '6px 4px', fontSize: 11, fontFamily: 'inherit', textDecoration: 'underline',
          }}
        >
          {expanded ? `Show the first ${GROUP_LIMIT}` : `Show ${nf.format(hidden)} more`}
        </button>
      )}
    </section>
  );
};

export const NodeConnections: React.FC<{
  /** Groups expand per node, so a new node starts collapsed. */
  nodeId: string;
  connections: readonly NodeConnection[];
  onOpen: (id: string) => void;
}> = ({ nodeId, connections, onOpen }) => {
  const groups = useMemo(() => groupConnections(connections), [connections]);
  // The same two words on every row say nothing: once is enough when no link has an origin.
  const marked = connections.some((c) => c.provenance !== null);
  return (
    <>
      {!marked && connections.length > 0 && (
        <p style={{ margin: '0 0 8px', fontSize: 11, color: '#b4b4b4' }}>The server did not say where these links came from.</p>
      )}
      {groups.map((g) => <Group key={`${nodeId}:${g.key}`} group={g} marked={marked} onOpen={onOpen} />)}
    </>
  );
};
