import React from 'react';
import GraphCanvasWrapper from '../features/graph/components/GraphCanvasWrapper';
import { ControlCenter, StatusSurface } from '../features/control-center';
import { NodeContextMenu } from '../features/graph/components/NodeContextMenu';
import { AgentOpsSurface } from '../features/control-center/agents/AgentOpsSurface';
import { AcspCaseQueue } from '../features/control-center/governance/AcspCaseQueue';
import { HeadsetSignerPairing } from '../features/control-center/governance/HeadsetSignerPairing';
import { KpiPanel } from '../features/control-center/kpi/KpiPanel';
import { PeopleAndRoles } from '../features/people-and-roles/PeopleAndRoles';
import { CandidatePanel } from '../features/co-analysis/CandidatePanel';
import { RoomStrip } from '../features/room-presence/RoomStrip';

/**
 * Places the canvas and the surfaces over it. It subscribes to nothing, so a slider
 * drag or a graph load never re-renders the page: each surface reads its own stores.
 */
const MainLayout: React.FC = () => {
  return (
    <main
      role="main"
      aria-label="VisionClaw Graph Visualization"
      style={{
        position: 'fixed',
        top: 0,
        left: 0,
        width: '100vw',
        height: '100vh',
        backgroundColor: '#000022'
      }}
    >
      {/* Skip link for keyboard navigation */}
      <a
        href="#control-panel"
        className="sr-only focus:not-sr-only focus:absolute focus:z-50 focus:top-2 focus:left-2 focus:bg-white focus:text-black focus:p-2 focus:rounded"
      >
        Skip to controls
      </a>

      <section aria-label="Graph visualization canvas">
        <GraphCanvasWrapper />
      </section>

      <nav id="control-panel" aria-label="Visualization controls">
        <ControlCenter />
      </nav>

      {/* Node detail lives in the control centre's right-hand drawer (ADR-2189 §3). */}

      {/* Right-click additive-expansion menu — driven by visionclaw:node-contextmenu */}
      <NodeContextMenu />

      {/* ADR-2189 §4: the corner chips share one bottom row below the dock, so
          no chip can cover a dock control. Left: agents, then governance. */}
      <div className="cc-corner cc-corner--left" data-testid="corner-left">
        {/* D2/D8 (PRD-023 WP-3): per-agent steering + swarm observability, opened
            behind an agent-node selection or the ambient "Agents" pill. */}
        <AgentOpsSurface />

        {/* REC-2/D3 (PRD-023 WP-4): broker case queue + ambient ACSP open-case
            indicator, driven by broker:* WS events. */}
        <AcspCaseQueue />

        {/* Pair the human's own NIP-46 signer so a headset can ask it to sign decisions. */}
        <HeadsetSignerPairing />

        {/* Owners and admins only: who has a role, and so who may enter shared rooms. */}
        <PeopleAndRoles />

        {/* Editors only, and only where the server runs the co-analysis experiment (ADR-2282). */}
        <CandidatePanel />
      </div>

      {/* Right: who shares the room, then KPIs, then status (outermost). In the order
          they are seen, so that Tab goes from left to right. */}
      <div className="cc-corner cc-corner--right" data-testid="corner-right">
        <RoomStrip />

        {/* REC-4 (PRD-023 WP-8, ADR-043 resurrection): four-KPI dashboard —
            Augmentation Ratio + Trust Variance computed live; Mesh Velocity +
            HITL Precision render "awaiting data source". */}
        <KpiPanel />

        {/* Unified system-status surface: connection telemetry, agent summary,
            the SpacePilot connect + secure-context guidance, the layout mode and
            an honest layout-motion readout. */}
        <aside aria-label="System status">
          <StatusSurface />
        </aside>
      </div>

      {/* OntologyPanel is accessed via the control panel's ontology tab, not rendered as overlay */}

      {/* ADR-2189 §4: voice availability is reported in the Status flyout (a dot on
          the Status chip), not as a fixed warning over the dock. */}
    </main>
  );
};

export default MainLayout;
