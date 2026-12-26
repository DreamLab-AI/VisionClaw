/** The colours agents are drawn in. No positions: those come from the marker pass (ADR-2142 / ADR-2135). */
import type { AgentColorsSettings } from '../settings/config/settings';

/** The lines between agents that work together. */
export const AGENT_EDGE_COLOUR = '#3498DB';

/** The colour a kind of agent has while none is set for it. */
export const generateAgentTypeColor = (agentType: string): string => {
  let hash = 0;
  for (let i = 0; i < agentType.length; i++) {
    const char = agentType.charCodeAt(i);
    hash = ((hash << 5) - hash) + char;
    hash = hash & hash;
  }

  const coordColors  = ['#F1C40F', '#F39C12', '#E67E22', '#D68910', '#B7950B'];
  const devColors    = ['#2ECC71', '#27AE60', '#1ABC9C', '#16A085', '#229954'];
  const specialColors = ['#9B59B6', '#8E44AD', '#E74C3C', '#C0392B', '#3498DB'];

  const coordTypes = ['queen', 'coordinator', 'architect', 'monitor', 'manager'];
  const devTypes   = ['coder', 'tester', 'reviewer', 'documenter', 'developer'];

  let colorPalette = specialColors;
  if (coordTypes.some(type => agentType.toLowerCase().includes(type))) {
    colorPalette = coordColors;
  } else if (devTypes.some(type => agentType.toLowerCase().includes(type))) {
    colorPalette = devColors;
  }

  const colorIndex = Math.abs(hash) % colorPalette.length;
  return colorPalette[colorIndex];
};

/** A kind's colour: the one set for it, else the one set for "Default / Other", else its own. */
export const agentTypeColour = (set: AgentColorsSettings | undefined) => (agentType: string): string =>
  set?.[agentType as keyof AgentColorsSettings] || set?.default || generateAgentTypeColor(agentType);
