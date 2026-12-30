import React, { useState, useEffect, useCallback, useLayoutEffect, useRef } from 'react';
import { useSettingsStore } from '../../../store/settingsStore';
import { nodePageUrl } from '../utils/pageLinks';
import { domainWords } from '../utils/domainColors';
import type { NodeConnection } from '../utils/graphIndex';
import { NodeConnections } from './NodeConnections';
import { PinControls } from '../pins/PinControls';
import { drawnPosition } from '../pins/pinStore';
import { PathControls } from '../paths/PathControls';
import { usePathStore } from '../paths/pathStore';
import { FootingSection } from '../footing/FootingSection';
import { DemoBadge } from '../../bots/components/DemoBadge';
import { isDemoAgentDetail } from '../../bots/agentSelection';
import { NodeAgentActivity } from '../../bots/components/NodeAgentActivity';

/**
 * Assertion-version attribution (ADR-049) threaded into the node-selected event
 * by GraphManager/useGraphSelection. The panel renders it only — it never
 * fetches. `signatureValid` reflects native-envelope signature verification;
 * the agent identity is the authenticated principal (did:nostr), never a
 * client-chosen field.
 */
export interface NodeAttribution {
  didNostr: string;
  activityUrn: string;
  generatedAtTime: string;
  signatureValid: boolean;
}

export interface NodeSelectionDetail {
  nodeId: string;
  /** On an update: the number this same page had before the graph was loaded again. */
  previousNodeId?: string;
  label: string;
  /** The page slug, when the server sent one. */
  metadataId?: string;
  metadata?: Record<string, any>;
  connectionCount: number;
  /** One entry per edge; absent for selections that are not graph nodes (agent markers). */
  connections?: NodeConnection[];
  attribution?: NodeAttribution;
  /** The page is missing from the graph held; nothing else here says anything about it. */
  notShown?: boolean;
}

/**
 * Slide-in panel that displays details for the currently selected graph node.
 * Listens for 'visionclaw:node-selected' custom events dispatched by GraphManager.
 */
export interface NodeDetailPanelProps {
  /**
   * Render inside the control centre's right-hand drawer (ADR-2189 §3): no fixed
   * positioning or slide-in, no own close button (the drawer owns closing, Esc
   * and focus). Standalone (the default) keeps the legacy slide-in panel.
   */
  embedded?: boolean;
}

export const NodeDetailPanel: React.FC<NodeDetailPanelProps> = ({ embedded = false }) => {
  const [detail, setDetail] = useState<NodeSelectionDetail | null>(null);
  const [visible, setVisible] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const titleRef = useRef<HTMLHeadingElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  /** Set when a node is chosen, until the panel has shown it: whether focus was in the panel then. */
  const chosen = useRef<{ focusWasHere: boolean } | null>(null);
  const shownId = useRef<string | undefined>(undefined);
  // W-G phase-1 client-only flag (default-off). When off, the attribution
  // section renders nothing even if the payload carries attribution.
  const showAttribution = useSettingsStore(
    s => s.settings?.provenance?.showAttribution ?? false
  );
  const showFooting = useSettingsStore(s => s.settings?.provenance?.showFooting ?? false);

  const handleNodeSelected = useCallback((event: Event) => {
    const customEvent = event as CustomEvent<NodeSelectionDetail | null>;
    const payload = customEvent.detail;
    if (payload) {
      chosen.current = { focusWasHere: !!rootRef.current?.contains(document.activeElement) };
      // Not every producer sends the full shape: an agent-marker selection
      // (bots/agentSelection.ts) has no connections or connectionCount.
      setDetail({
        ...payload,
        connections: Array.isArray(payload.connections) ? payload.connections : [],
        connectionCount: typeof payload.connectionCount === 'number' ? payload.connectionCount : 0,
      });
      setVisible(true);
    } else {
      setVisible(false);
      // The drawer hides at once, so nothing of the page need stay behind it.
      if (embedded) setDetail(null);
    }
  }, [embedded]);

  // Fresh data for the node already shown. It never makes the panel visible, and an
  // update for another node (an agent marker is showing) is ignored.
  const handleNodeUpdated = useCallback((event: Event) => {
    const payload = (event as CustomEvent<NodeSelectionDetail | null>).detail;
    if (!payload) return;
    setDetail(cur => (cur && cur.nodeId === (payload.previousNodeId ?? payload.nodeId) ? { ...payload, connections: payload.connections ?? [] } : cur));
  }, []);

  useEffect(() => {
    window.addEventListener('visionclaw:node-selected', handleNodeSelected);
    window.addEventListener('visionclaw:node-updated', handleNodeUpdated);
    return () => {
      window.removeEventListener('visionclaw:node-selected', handleNodeSelected);
      window.removeEventListener('visionclaw:node-updated', handleNodeUpdated);
    };
  }, [handleNodeSelected, handleNodeUpdated]);

  // Another node starts at its top. Following a link takes the link away, and focus with it: the new name gets it.
  // New data for the node shown, even under another number, moves nothing.
  useLayoutEffect(() => {
    const choice = chosen.current;
    chosen.current = null;
    const another = shownId.current !== detail?.nodeId;
    shownId.current = detail?.nodeId;
    if (!choice) return;
    if (another && contentRef.current) contentRef.current.scrollTop = 0;
    if (choice.focusWasHere && document.activeElement === document.body) titleRef.current?.focus({ preventScroll: true });
  }, [detail]);

  const handleClose = useCallback(() => {
    setVisible(false);
    // Dispatch deselection so GraphManager clears highlight edges
    window.dispatchEvent(new CustomEvent('visionclaw:node-deselect'));
  }, []);

  const handleNeighborClick = useCallback((neighborId: string) => {
    // Dispatch a search event to fly to the neighbor and select it
    window.dispatchEvent(new CustomEvent('visionclaw:search', {
      detail: { query: '', nodeId: neighborId },
    }));
  }, []);

  // The only thing here that leaves this origin, and only on a click: the address
  // carries the node's name to a public site.
  const handleOpenFullPage = useCallback(() => {
    if (!detail) return;
    // Slug-first resolution against the path-routed site (see pageLinks.ts);
    // the legacy #/page/<Title> hash route no longer resolves.
    const url = nodePageUrl(detail as Parameters<typeof nodePageUrl>[0]);
    if (url) {
      window.open(url, '_blank', 'noopener,noreferrer');
    }
  }, [detail]);

  if (!detail) return null;

  if (detail.notShown) {
    return (
      <div data-testid="node-detail-panel" className="p-4 text-[13px] text-muted-foreground">
        <p>The selected page is not in the graph shown.</p>
        <p className="mt-2">A filter or the population chosen may hide it, or it may have been withdrawn. Its details come back with it.</p>
      </div>
    );
  }

  const connections = detail.connections ?? [];
  const contentPreview = extractContentPreview(detail.metadata);
  // Agent markers are not graph nodes and have no page behind them.
  const isAgent = detail.metadata?.node_type === 'agent' || detail.metadata?.type === 'agent';

  return (
    <div
      ref={rootRef}
      role={embedded ? undefined : 'complementary'}
      aria-label={embedded ? undefined : 'Node details'}
      data-testid="node-detail-panel"
      style={embedded ? {
        display: 'flex',
        flexDirection: 'column',
        minHeight: 0,
        height: '100%',
        color: '#e0e0e0',
        fontFamily: '"Inter", "Segoe UI", sans-serif',
        fontSize: 13,
        overflow: 'hidden',
      } : {
        position: 'fixed',
        top: 0,
        right: visible ? 0 : -340,
        width: 320,
        height: '100vh',
        backgroundColor: 'rgba(10, 10, 30, 0.92)',
        backdropFilter: 'blur(12px)',
        borderLeft: '1px solid rgba(255, 255, 255, 0.1)',
        color: '#e0e0e0',
        fontFamily: '"Inter", "Segoe UI", sans-serif',
        fontSize: 13,
        zIndex: 1100,
        transition: 'right 0.25s ease-out',
        display: 'flex',
        flexDirection: 'column',
        overflow: 'hidden',
        pointerEvents: 'auto',
      }}
    >
      {/* Header */}
      <div style={{
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        padding: '16px 16px 12px',
        borderBottom: '1px solid rgba(255, 255, 255, 0.08)',
      }}>
        <h2 ref={titleRef} tabIndex={-1} style={{
          margin: 0,
          fontSize: 15,
          fontWeight: 600,
          color: '#ffffff',
          // In full: this is where a name cut elsewhere is read.
          overflowWrap: 'anywhere',
          flex: 1,
          marginRight: 8,
        }}>
          {detail.label}{isDemoAgentDetail(detail) && <> <DemoBadge /></>}
        </h2>
        {!embedded && (
        <button
          onClick={handleClose}
          aria-label="Close node details"
          style={{
            background: 'rgba(255, 255, 255, 0.06)',
            border: '1px solid rgba(255, 255, 255, 0.12)',
            borderRadius: 4,
            color: '#aaa',
            cursor: 'pointer',
            fontSize: 16,
            width: 28,
            height: 28,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            flexShrink: 0,
          }}
        >
          x
        </button>
        )}
      </div>

      {/* Content */}
      <div ref={contentRef} style={{ flex: 1, overflowY: 'auto', padding: '12px 16px' }}>
        {/* Attribution (ADR-049 assertion-version provenance) */}
        {showAttribution && detail.attribution && (
          <div style={{ marginBottom: 14 }}>
            <h3 style={{
              margin: '0 0 8px',
              fontSize: 12,
              fontWeight: 600,
              textTransform: 'uppercase',
              letterSpacing: 0.5,
              color: '#b4b4b4',
            }}>
              Attribution
            </h3>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
              <Badge label="Agent" value={truncateMiddle(detail.attribution.didNostr, 28)} />
              <Badge label="Activity" value={truncateMiddle(detail.attribution.activityUrn, 28)} />
              <Badge
                label="Generated"
                value={formatTimestamp(detail.attribution.generatedAtTime)}
              />
              <span style={{
                display: 'inline-flex',
                alignItems: 'center',
                gap: 6,
                alignSelf: 'flex-start',
                padding: '3px 10px',
                borderRadius: 999,
                fontSize: 11,
                fontWeight: 600,
                border: `1px solid ${detail.attribution.signatureValid ? 'rgba(78, 205, 120, 0.5)' : 'rgba(230, 180, 60, 0.5)'}`,
                backgroundColor: detail.attribution.signatureValid ? 'rgba(78, 205, 120, 0.15)' : 'rgba(230, 180, 60, 0.15)',
                color: detail.attribution.signatureValid ? '#6fdca0' : '#e6c24a',
              }}>
                {detail.attribution.signatureValid ? 'Signature verified' : 'Signature unverified'}
              </span>
            </div>
          </div>
        )}

        {/* Content preview */}
        {contentPreview && (
          <div style={{
            backgroundColor: 'rgba(255, 255, 255, 0.04)',
            borderRadius: 6,
            padding: '10px 12px',
            marginBottom: 14,
            lineHeight: 1.5,
            fontSize: 12,
            color: '#c0c0c0',
          }}>
            {contentPreview}
          </div>
        )}

        {!isAgent && <PageFacts detail={detail} />}
        {showFooting && !isAgent && <FootingSection nodeId={detail.nodeId} label={detail.label} pageId={detail.metadataId} onOpen={handleNeighborClick} />}
        {!isAgent && <NodeAgentActivity nodeId={detail.nodeId} headingStyle={sectionHeadingStyle} />}
        {!isAgent && <NodeTools nodeId={detail.nodeId} label={detail.label} onOpen={handleNeighborClick} />}

        {connections.length > 0 && (
          <section aria-label="Connections">
            <div style={{ display: 'flex', alignItems: 'baseline', justifyContent: 'space-between' }}>
              <h3 style={sectionHeadingStyle}>Connections ({connections.length})</h3>
              {!isAgent && <ExpandRelationsButton nodeId={detail.nodeId} label={detail.label} />}
            </div>
            <NodeConnections nodeId={detail.nodeId} connections={connections} onOpen={handleNeighborClick} />
          </section>
        )}
      </div>

      {/* Footer: Open full page */}
      <div style={{
        padding: '12px 16px',
        borderTop: '1px solid rgba(255, 255, 255, 0.08)',
      }}>
        <button
          onClick={handleOpenFullPage}
          style={{
            width: '100%',
            padding: '8px 12px',
            backgroundColor: 'rgba(78, 205, 196, 0.15)',
            border: '1px solid rgba(78, 205, 196, 0.3)',
            borderRadius: 6,
            color: '#4ECDC4',
            cursor: 'pointer',
            fontSize: 13,
            fontFamily: 'inherit',
            fontWeight: 500,
          }}
        >
          Open full page
        </button>
      </div>
    </div>
  );
};

const sectionHeadingStyle: React.CSSProperties = {
  margin: '0 0 8px',
  fontSize: 12,
  fontWeight: 600,
  textTransform: 'uppercase',
  letterSpacing: 0.5,
  color: '#b4b4b4',
};

/** Kept for the session: whoever works with paths or pins wants them open on the next node too. */
let toolsOpen = false;

/**
 * Distance, paths and pins. Folded, because the neighbours below are what most
 * selections are for and a hub has too many to put anything after them. Opens by
 * itself when a path or a distance is shown.
 */
const NodeTools: React.FC<{ nodeId: string; label: string; onOpen: (id: string) => void }> = ({ nodeId, label, onOpen }) => {
  const showing = usePathStore((s) => s.distances !== null || s.path !== null || s.pathFrom !== null);
  const [open, setOpen] = useState(toolsOpen || showing);
  const toggle = (next: boolean) => { toolsOpen = next; setOpen(next); };
  useEffect(() => { if (showing) toggle(true); }, [showing]);
  return (
    <section aria-label="Tools for this node" style={{ marginBottom: 14 }}>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => toggle(!open)}
        style={{ ...sectionHeadingStyle, marginBottom: open ? 8 : 0, background: 'transparent', border: 'none', padding: 0, cursor: 'pointer', fontFamily: 'inherit' }}
      >
        <span aria-hidden="true" style={{ display: 'inline-block', width: 14 }}>{open ? '▾' : '▸'}</span>
        Distance, paths and pins
      </button>
      {open && (
        <>
          <PathControls nodeId={nodeId} label={label} onOpen={onOpen} />
          <PinControls nodeId={nodeId} />
        </>
      )}
    </section>
  );
};

/** The keyboard route to the canvas's right-click menu. */
const ExpandRelationsButton: React.FC<{ nodeId: string; label: string }> = ({ nodeId, label }) => (
  <button
    type="button"
    aria-haspopup="menu"
    onClick={(e) => {
      const at = e.currentTarget.getBoundingClientRect();
      window.dispatchEvent(new CustomEvent('visionclaw:node-contextmenu', {
        detail: { nodeId, label, x: at.left, y: at.bottom + 4, position: drawnPosition(nodeId) },
      }));
    }}
    style={{ background: 'transparent', border: 'none', color: '#8ecfff', cursor: 'pointer', fontSize: 11, fontFamily: 'inherit', textDecoration: 'underline' }}
  >
    Expand relations
  </button>
);

const NOT_RECORDED = 'not recorded';

/** What the last sync read from the page's approval stamp (ADR-2267). It does not check signatures, so no wording says that a page is approved. */
const APPROVAL: Record<string, string> = {
  approval_claimed: 'approval claimed, not verified',
  approval_mismatch: 'does not match its approval stamp',
  never_approved: 'never approved',
  unconfirmed: 'stamp cannot be confirmed',
};

const Facts: React.FC<{ title: string; rows: Array<[name: string, value: string | null]> }> = ({ title, rows }) => (
  <section aria-label={title} style={{ marginBottom: 14 }}>
    <h3 style={sectionHeadingStyle}>{title}</h3>
    <dl style={{ display: 'grid', gridTemplateColumns: '92px minmax(0, 1fr)', gap: '4px 10px', margin: 0, fontSize: 12 }}>
      {rows.map(([name, value]) => (
        <React.Fragment key={name}>
          <dt style={{ color: '#b4b4b4' }}>{name}</dt>
          <dd style={{ margin: 0, color: value ? '#ddd' : '#b4b4b4', overflowWrap: 'anywhere' }}>{value ?? NOT_RECORDED}</dd>
        </React.Fragment>
      ))}
    </dl>
  </section>
);

/**
 * What the node is and where it comes from, then how good its page is. Quality and
 * maturity describe the page, not how sure a relation is: that is on each link.
 */
const PageFacts: React.FC<{ detail: NodeSelectionDetail }> = ({ detail }) => {
  const m = detail.metadata ?? {};
  const changed = text(m.last_commit) ?? text(m.last_modified);
  const changes = Number(text(m.change_count) ?? NaN);
  const file = text(m.source_file);
  const authority = score(m.authority_score);
  const approval = APPROVAL[text(m.approval_state) ?? ''];
  return (
    <>
      <Facts title="About this node" rows={[
        ['Type', text(m.type)?.replace(/_/g, ' ') ?? null],
        ...(text(m.domain) ? [['Domain', domainWords(String(m.domain))] as [string, string]] : []),
        file ? ['Source file', file] : ['Page', text(m.slug) ?? text(detail.metadataId)],
        ['Last change', changed && `${formatDay(changed)}${changes > 0 ? ` (${changes} ${changes === 1 ? 'change' : 'changes'})` : ''}`],
      ]} />
      <Facts title="Page quality" rows={[
        ['Maturity', text(m.maturity)],
        ['Quality', score(m.quality_score)],
        // Nothing in the corpus import writes this, so an empty row would be on every node.
        ...(authority ? [['Authority', authority] as [string, string]] : []),
        ...(approval ? [['Approval', approval] as [string, string]] : []),
      ]} />
    </>
  );
};

/** A date as a day, in the form the Explore timeline uses; the raw text if it is not a date. */
function formatDay(iso: string): string {
  const d = new Date(iso);
  return isNaN(d.getTime()) ? iso : d.toLocaleDateString('en-GB', { year: 'numeric', month: 'short', day: 'numeric' });
}

/** A metadata value as text; null when it is missing or blank. */
function text(v: unknown): string | null {
  if (v === undefined || v === null) return null;
  const s = String(v).trim();
  return s === '' ? null : s;
}

/** A 0 to 1 score to two places; null when it is missing or not a number. */
function score(v: unknown): string | null {
  const s = text(v);
  const n = s === null ? NaN : Number(s);
  return Number.isFinite(n) ? n.toFixed(2) : null;
}

const Badge: React.FC<{ label: string; value: string }> = ({ label, value }) => (
  <span style={{
    display: 'inline-flex',
    alignItems: 'center',
    gap: 4,
    padding: '3px 8px',
    backgroundColor: 'rgba(255, 255, 255, 0.06)',
    borderRadius: 4,
    fontSize: 11,
    color: '#bbb',
  }}>
    <span style={{ color: '#b4b4b4' }}>{label}:</span>
    <span style={{ color: '#ddd' }}>{value}</span>
  </span>
);

/** Middle-ellipsis a long mono identifier (did / URN) to `max` chars. */
function truncateMiddle(value: string, max: number): string {
  if (!value || value.length <= max) return value;
  const keep = Math.max(4, Math.floor((max - 1) / 2));
  return `${value.slice(0, keep)}…${value.slice(-keep)}`;
}

/** Render an ISO prov:generatedAtTime as a locale string; fall back to raw. */
function formatTimestamp(iso: string): string {
  const d = new Date(iso);
  return isNaN(d.getTime()) ? iso : d.toLocaleString();
}

function extractContentPreview(metadata?: Record<string, any>): string | null {
  if (!metadata) return null;
  // The page's own leading paragraph (github_sync_service.rs): shown whole.
  const definition = text(metadata.definition);
  if (definition) return definition;
  const content = metadata.content || metadata.description || metadata.summary
    || metadata.body || metadata.text || metadata.excerpt;
  if (!content || typeof content !== 'string') return null;
  return content.length > 300 ? content.slice(0, 300) + '...' : content;
}

export default NodeDetailPanel;
