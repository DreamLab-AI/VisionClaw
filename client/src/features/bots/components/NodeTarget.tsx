/** A node an agent is working on: a button that flies the camera to it, when the node is loaded. */
import React from 'react';
import { Crosshair } from 'lucide-react';
import { focusNodeById } from '../../visualisation/cameraFocus';
import { getActualNodeId } from '../../../types/binaryProtocol';

export const NodeTarget: React.FC<{ nodeId: number; label: string | undefined }> = ({ nodeId, label }) =>
  label === undefined ? (
    <span className="text-muted-foreground">node #{getActualNodeId(nodeId)} (not loaded)</span>
  ) : (
    <button
      type="button"
      aria-label={`Focus node ${label}`}
      title={`Fly to ${label}`}
      onClick={() => focusNodeById(nodeId)}
      className="inline-flex max-w-full items-center gap-1 rounded text-left text-primary hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <Crosshair size={11} aria-hidden="true" className="flex-shrink-0" />
      <span className="truncate">{label}</span>
    </button>
  );
