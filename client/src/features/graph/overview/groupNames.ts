/**
 * Community names for the label pass (ADR-2206 D6). ClusterHulls knows where
 * the communities are; InstancedLabels owns the collision grid. This is the
 * hand-over, so a name and a node title can never be drawn on top of each other.
 */
export interface GroupName {
  id: number;
  /** In capitals, as a map sets the names of areas, so that no page title looks like it. */
  text: string;
  /** A smaller second line: what the community is about, while the legend is not saying it. */
  detail?: string;
  /** CSS colour, from state/groupColours.ts (`nameCss`). */
  color: string;
  /** World anchor: the core's centre. */
  x: number; y: number; z: number;
}

/**
 * A community's name as it is drawn. By the same rule for every reader, not by the browser's language: Turkish would
 * dot each I. The micro sign and \u0149 have no capital the glyph atlas could draw.
 */
export const areaName = (name: string): string => name.replace(/[^\u00b5\u0149]+/g, (s) => s.toUpperCase());

/** Names drawn at most; the largest groups come first. */
export const GROUP_NAME_MAX = 32;

class GroupNames {
  private _list: readonly GroupName[] = [];
  /** Largest group first. */
  get list(): readonly GroupName[] { return this._list; }
  set(list: readonly GroupName[]): void { this._list = list.slice(0, GROUP_NAME_MAX); }
}

export const groupNames = new GroupNames();
