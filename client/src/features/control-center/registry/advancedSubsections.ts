/**
 * Subsections the desktop settings panel shows folded until someone opens them.
 *
 * They hold tuning that most analysts never touch. This is display only: every field
 * keeps its section and subsection (ADR-2189), search still finds it, and jumping to
 * a setting unfolds the subsection it is in. The headset menu does not read this.
 */
import type { SectionId } from './placement';

export const ADVANCED_SUBSECTIONS: Partial<Record<SectionId, readonly string[]>> = {
  layout: [
    'Forces › Advanced',
    'Forces › Communities & constraints',
    'Semantic forces › DAG Layering',
    'Semantic forces › Type Clustering',
    'Semantic forces › Collision',
    'Semantic forces › Weighted Springs',
    'Semantic forces › Physicality Clustering',
    'Semantic forces › Role Clustering',
    'Semantic forces › Maturity Layering',
    'Semantic forces › Cross-Domain Links',
    'Simulation',
    'Simulation › Bounds',
  ],
  look: ['Close-up nodes (gems)', 'Emphasis glow', 'Animation', 'Motion smoothing'],
  agents: ['Agent colours', 'Governance › Timeline'],
  system: ['Services', 'Developer'],
};

export function isAdvancedSubsection(sectionId: string, subsection: string | undefined): boolean {
  if (!subsection) return false;
  return (ADVANCED_SUBSECTIONS as Record<string, readonly string[] | undefined>)[sectionId]?.includes(subsection) ?? false;
}

/** Key for the panel's record of unfolded subsections. */
export const subsectionKey = (sectionId: string, subsection: string): string => `${sectionId}|${subsection}`;
