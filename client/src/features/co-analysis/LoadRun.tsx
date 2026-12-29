/** An administrator loads the bundle of a run (ADR-2282, point 2). Nobody else sees this. */
import React, { useId, useState } from 'react';
import { canManageRoles } from '../people-and-roles/roleModel';
import { useMyRole } from '../people-and-roles/useMyRole';
import { useCandidateStore } from './candidateStore';
import { Button } from './controls';

export const LoadRun: React.FC<{ busy: boolean }> = ({ busy }) => {
  const { me } = useMyRole();
  const [file, setFile] = useState<File | null>(null);
  const [said, setSaid] = useState('');
  const fieldId = useId();
  // Who manages roles is an administrator or the owner, and so is who loads runs.
  if (!me || !canManageRoles(me.role)) return null;

  const load = async (): Promise<void> => {
    if (!file) return;
    setSaid('');
    let bundle: string;
    try {
      bundle = await file.text();
    } catch {
      setSaid('The file could not be read.');
      return;
    }
    if (await useCandidateStore.getState().loadRun(bundle)) setSaid('The run has been loaded.');
  };
  return (
    <div className="text-xs">
      <label htmlFor={fieldId} className="block font-medium">Load a run (administrators)</label>
      <input
        id={fieldId}
        type="file"
        accept="application/json,.json"
        className="my-1 block w-full text-[11px]"
        onChange={(e) => setFile(e.target.files?.[0] ?? null)}
      />
      <Button disabled={busy || !file} onClick={() => void load()}>Load the bundle</Button>
      <span role="status" className="ml-2 text-[11px]">{said}</span>
    </div>
  );
};
