/** Pin, Unpin and Unpin all for the node panel. */
import React from 'react';
import { pinNode, unpinAll, unpinNode, useNodePin } from './pinStore';

export const SHARED_LAYOUT_NOTE = 'A pin moves the shared layout: everyone sees this node held in place.';

const button: React.CSSProperties = {
  background: 'rgba(255, 255, 255, 0.08)', color: '#ddd', border: '1px solid rgba(255, 255, 255, 0.18)', borderRadius: 4,
  padding: '4px 10px', cursor: 'pointer', fontSize: 12, fontFamily: 'inherit',
};

export const PinControls: React.FC<{ nodeId: string }> = ({ nodeId }) => {
  const pin = useNodePin(nodeId);
  if (!pin.known) return null;
  const busy = pin.pending !== null;
  const status = pin.pending === 'nodePin' ? 'Pinning…' : pin.pending === 'nodeUnpin' ? 'Unpinning…' : pin.pinned ? 'Pinned here' : '';
  return (
    <section aria-label="Pin" style={{ marginBottom: 14, fontSize: 12 }}>
      <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 8 }}>
        {/* aria-disabled, not disabled: a disabled button would drop keyboard focus while it waits. */}
        <button type="button" style={button} aria-disabled={busy} onClick={() => { if (!busy) pinNode(nodeId); }}>Pin</button>
        <button type="button" style={button} aria-disabled={busy} title="Also releases a pin made earlier, or by someone else"
          onClick={() => { if (!busy) unpinNode(nodeId); }}>Unpin</button>
        {pin.pinnedCount > 0 && (
          <button type="button" style={button} title="Releases every pin made from this page since it was opened" onClick={unpinAll}>
            Unpin all ({pin.pinnedCount})
          </button>
        )}
        <span role="status" style={{ color: '#6fdca0' }}>{status}</span>
      </div>
      <p style={{ margin: '6px 0 0', color: '#b4b4b4', fontSize: 11 }}>{SHARED_LAYOUT_NOTE}</p>
      {pin.problem && <p role="alert" style={{ margin: '6px 0 0', color: '#e6a24a' }}>{pin.problem}</p>}
    </section>
  );
};
