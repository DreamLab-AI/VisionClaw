// D2 / D8 steering + observability surface (PRD-023 WP-3).
//
// Mounts `AgentDetailPanel` (per-agent steering: submit-task / interrupt) behind
// a node selection, alongside the `SwarmObservabilityPanel` aggregate (D8). The
// panel opens when an agent node is selected (`visionclaw:node-selected`
// resolves to a known agent), and an always-present ambient pill toggles it open
// too so the surface is reachable when agent-node raycasting is not wired.
//
// This closes the WP-3 falsification: `AgentDetailPanel` is mounted (not merely
// exported), and its submit-task / interrupt controls invoke the live routes
// from a mounted panel (each fires `CANARY-VC-D2-STEER` server-side).

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Bot } from 'lucide-react';
import { useBotsDataOptional } from '../../bots/contexts/BotsDataContext';
import { AgentDetailPanel } from '../../bots/components/AgentDetailPanel';
import { SwarmObservabilityPanel } from '../../bots/components/SwarmObservabilityPanel';
import { ActivityLogPanel } from '../../bots/components/ActivityLogPanel';
import { ChainPaymentsPanel } from '../../bots/chain/ChainPaymentsPanel';
import { sourceSilenceText } from '../../bots/sourceSilence';
import { useNamelessAgents } from '../../bots/namedAgents';
import { useSelectedAgent } from '../../bots/selectedAgentStore';
import { DemoBadge } from '../../bots/components/DemoBadge';
import { isAgentNodeDetail, resolveSelectedAgentId, type NodeSelectedDetail } from '../../bots/agentSelection';
import { useAgentRows } from '../../bots/hooks/useAgentRows';
import type { AgentRow } from '../../bots/agentRows';
import { useAgentDemo } from '../../bots/agentDemo';
import { GlassPanel } from '../primitives/GlassPanel';

/** Dock/other surfaces can summon the AgentOps panel with this event. */
export const OPEN_AGENT_OPS_EVENT = 'visionclaw:open-agent-ops';

export const AgentOpsSurface: React.FC = () => {
  const bots = useBotsDataOptional();
  const botsData = bots?.botsData ?? null;
  const silence = sourceSilenceText(bots?.pollingStatus?.sourceSilent);
  const [open, setOpen] = useState(false);
  const [selectedKey, setSelectedKey] = useState<string | undefined>(undefined);
  const agents = botsData?.agents;
  const rows = useAgentRows();
  const rowsRef = useRef(rows);
  rowsRef.current = rows;
  // A selection lasts only as long as its agent does.
  const selected = rows.find(r => r.key === selectedKey);
  const selectedWireId = selected?.wireId;
  useEffect(() => { useSelectedAgent.setState({ wireId: selectedWireId }); }, [selectedWireId]);
  const nameless = useNamelessAgents(s => s.ids.size);

  // Open behind an agent-node selection: a roster agent, or a marker the roster has never heard of (demo).
  useEffect(() => {
    const onSelected = (event: Event) => {
      const detail = (event as CustomEvent).detail as NodeSelectedDetail | null;
      // A marker names its agent by wire id; the looser matches (name, DID) could pick a namesake.
      const marked = isAgentNodeDetail(detail)
        ? rowsRef.current.find(r => r.wireId !== undefined && String(r.wireId) === detail?.nodeId) : undefined;
      const rosterId = marked ? null : resolveSelectedAgentId(detail, agents);
      const row = marked ?? (rosterId ? rowsRef.current.find(r => r.rosterId === rosterId) : undefined);
      if (row) {
        setSelectedKey(row.key);
        setOpen(true);
      }
    };
    window.addEventListener('visionclaw:node-selected', onSelected);
    return () => window.removeEventListener('visionclaw:node-selected', onSelected);
  }, [agents]);

  // Open on the explicit summon event (the dock affordance / ambient pill).
  useEffect(() => {
    const onOpen = () => setOpen(true);
    window.addEventListener(OPEN_AGENT_OPS_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_AGENT_OPS_EVENT, onOpen);
  }, []);

  const demo = useAgentDemo();
  const selectRow = useCallback((row: AgentRow) => setSelectedKey(k => (k === row.key ? undefined : row.key)), []);
  const handleAgentSelect = useCallback(
    (id: string) => setSelectedKey(rowsRef.current.find(r => r.rosterId === id)?.key),
    [],
  );

  return (
    <div className="cc-corner-raised relative flex flex-col items-start gap-2" data-corner-item="agents">
      {open && (
        <GlassPanel
          elevation="overlay"
          data-testid="agent-ops-panel"
          data-scene-occluder=""
          role="region"
          aria-label="Agent operations"
          className="cc-corner-raised__panel w-80 overflow-y-auto p-3 text-foreground"
        >
          <div className="flex items-center justify-between mb-2">
            <span className="text-sm font-semibold">Agent Ops</span>
            <button
              type="button"
              aria-label="Close agent operations"
              onClick={() => setOpen(false)}
              className="text-xs text-muted-foreground hover:text-foreground"
            >
              ✕
            </button>
          </div>

          {/* Shared demo (ADR-2142): one producer on the server, so the headset sees the same six
              agents working the same nodes, and either client's button starts or stops it. */}
          <div className="mb-3 flex items-center justify-between gap-2" data-testid="agent-demo-row">
            <span className="text-xs text-muted-foreground">
              {demo.running ? 'Demo running for all clients' : 'Run six agents on the graph'}
            </span>
            <button
              type="button"
              data-testid="agent-demo-toggle"
              aria-pressed={demo.running}
              disabled={demo.busy}
              onClick={() => void demo.toggle()}
              className={`rounded px-2 py-1 text-xs font-medium ${demo.running ? 'bg-emerald-600 text-white' : 'bg-cyan-600 text-white'} disabled:opacity-50`}
            >
              {demo.running ? 'Stop Agent Demo' : 'Start Agent Demo'}
            </button>
          </div>
          {demo.error && (
            <p role="alert" data-testid="agent-demo-error" className="mb-2 text-xs text-red-400">
              {demo.error}
            </p>
          )}

          <SwarmObservabilityPanel className="mb-3" selectedKey={selected?.key} onSelectAgent={selectRow}>
            {/* What agents did, to which node, narrowed to the selected agent. */}
            <ActivityLogPanel
              className="mt-3 pt-2 border-t border-white/10"
              filter={selected?.wireId !== undefined ? { wireId: selected.wireId, name: selected.name } : undefined}
              onShowAll={() => setSelectedKey(undefined)}
            />
          </SwarmObservabilityPanel>

          {/* S5: sidechain payments between agents, with mirror links. */}
          <ChainPaymentsPanel className="mb-3 pt-2 border-t border-white/10" />

          <div className="pt-2 border-t border-white/10">
            {selectedKey && !selected ? (
              <p className="text-xs text-muted-foreground">The selected agent has left. Select another to steer it.</p>
            ) : selected && !selected.rosterId ? (
              <p className="text-xs text-muted-foreground">
                {selected.name}{selected.demo && <> <DemoBadge /></>} has no roster record, so there is nothing to steer.
              </p>
            ) : (
              <AgentDetailPanel
                selectedAgentId={selected?.rosterId}
                onAgentSelect={handleAgentSelect}
              />
            )}
          </div>
        </GlassPanel>
      )}

      <button
        type="button"
        data-testid="agent-ops-toggle"
        aria-label="Agent operations"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className="cc-glass flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs text-foreground hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <Bot size={13} aria-hidden="true" />
        Agents
        <span className="cc-value-readout">{rows.length}</span>
        {silence && !open && <span data-testid="agents-source-silent" className="text-amber-300">{silence}</span>}
        {nameless > 0 && <span data-testid="agents-nameless" className="text-muted-foreground">{nameless} more without a name on the graph</span>}
      </button>
    </div>
  );
};

AgentOpsSurface.displayName = 'AgentOpsSurface';

export default AgentOpsSurface;
