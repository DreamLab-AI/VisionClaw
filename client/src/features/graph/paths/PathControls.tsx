/** "How far, and by what route?" in the node panel. */
import React from 'react';
import * as THREE from 'three';
import { relationWords } from '../components/NodeConnections';
import { hopColour, linkWords, showDistancesFrom, startPathFrom, UNREACHABLE_COLOUR, usePathStore, type NodeDistances, type NodePath } from './pathStore';

const nf = new Intl.NumberFormat('en-GB');
const colour = new THREE.Color();

const button: React.CSSProperties = {
  background: 'rgba(255, 255, 255, 0.08)', color: '#ddd', border: '1px solid rgba(255, 255, 255, 0.18)', borderRadius: 4,
  padding: '4px 10px', cursor: 'pointer', fontSize: 12, fontFamily: 'inherit',
};
const nodeButton: React.CSSProperties = {
  background: 'transparent', border: 'none', color: '#8ecfff', cursor: 'pointer', padding: '3px 0', fontSize: 12,
  fontFamily: 'inherit', textAlign: 'left', overflowWrap: 'anywhere',
};
const heading: React.CSSProperties = { margin: 0, fontSize: 12, fontWeight: 600, color: '#cfd8dc', overflowWrap: 'anywhere', flex: 1 };
const block: React.CSSProperties = { marginTop: 10 };
const note: React.CSSProperties = { margin: '6px 0 0', color: '#b4b4b4', fontSize: 11 };

export const PathControls: React.FC<{ nodeId: string; label: string; onOpen: (id: string) => void }> = ({ nodeId, label, onOpen }) => {
  const { distances, path, pathFrom } = usePathStore();
  return (
    <section aria-label="Distance and paths" style={{ marginBottom: 14, fontSize: 12 }}>
      <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
        <button type="button" style={button} aria-pressed={distances?.sourceId === nodeId}
          onClick={() => showDistancesFrom(distances?.sourceId === nodeId ? null : nodeId)}>Colour by distance from here</button>
        <button type="button" style={button} aria-pressed={pathFrom === nodeId}
          onClick={() => startPathFrom(pathFrom === nodeId ? null : nodeId)}>Find a path from here</button>
      </div>
      <div role="status">
        {pathFrom === nodeId && <p style={note}>Path starts here. Now select another node, in the graph or in Explore.</p>}
        {path?.toId === nodeId && <PathBlock path={path} label={label} onOpen={onOpen} />}
      </div>
      {distances && <DistanceBlock distances={distances} nodeId={nodeId} />}
      {(distances || path) && (
        <p style={note}>Distance is the number of links, in either direction, including nodes your filters grey out or hide.</p>
      )}
    </section>
  );
};

const PathBlock: React.FC<{ path: NodePath; label: string; onOpen: (id: string) => void }> = ({ path, label, onOpen }) => (
  <div style={block}>
    <div style={{ display: 'flex', gap: 8, alignItems: 'flex-start' }}>
      <h4 style={heading}>
        {path.links ? `${linkWords(path.links.length)} from ${path.fromLabel}` : `No links join ${path.fromLabel} and ${label}`}
      </h4>
      <button type="button" style={button} onClick={() => startPathFrom(null)}>Clear path</button>
    </div>
    {path.links && (
      <ol aria-label="Path" style={{ listStyle: 'none', margin: '6px 0 0', padding: 0 }}>
        <li><button type="button" style={nodeButton} onClick={() => onOpen(path.fromId)}>{path.fromLabel}</button></li>
        {path.links.map((l) => (
          <li key={l.id}>
            <span style={{ display: 'block', color: '#b4b4b4', fontSize: 11, paddingLeft: 10 }}>
              <span aria-hidden="true">{l.direction === 'outgoing' ? '↓ ' : '↑ '}</span>
              {relationWords(l.relation)}{l.direction === 'incoming' && <span> (link points back)</span>}
            </span>
            {l.id === path.toId
              ? <span style={{ color: '#fff', overflowWrap: 'anywhere' }}>{l.label}</span>
              : <button type="button" style={nodeButton} onClick={() => onOpen(l.id)}>{l.label}</button>}
          </li>
        ))}
      </ol>
    )}
  </div>
);

const DistanceBlock: React.FC<{ distances: NodeDistances; nodeId: string }> = ({ distances: d, nodeId }) => {
  const here = d.hops.get(nodeId);
  const rows = d.counts.map((count, hops) => ({ name: linkWords(hops), count, css: `#${hopColour(hops, d.counts.length - 1, colour).getHexString()}` })).slice(1);
  if (d.unreachable > 0) rows.push({ name: 'Not joined', count: d.unreachable, css: UNREACHABLE_COLOUR });
  return (
    <div style={block}>
      <div style={{ display: 'flex', gap: 8, alignItems: 'flex-start' }}>
        <h4 style={heading}>Distance from {d.sourceLabel}</h4>
        <button type="button" style={button} onClick={() => showDistancesFrom(null)}>Clear distances</button>
      </div>
      {d.sourceId !== nodeId && (
        <p style={{ margin: '4px 0 0' }}>{here === undefined ? 'No links join it to this node.' : `This node is ${linkWords(here)} away.`}</p>
      )}
      <ul aria-label="Nodes at each distance" style={{ listStyle: 'none', margin: '6px 0 0', padding: 0 }}>
        {rows.map((r) => (
          <li key={r.name} style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '2px 0' }}>
            <span aria-hidden="true" style={{ width: 10, height: 10, borderRadius: 5, background: r.css, flexShrink: 0 }} />
            <span style={{ flex: 1 }}>{r.name}</span>
            <span>{nf.format(r.count)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
};
