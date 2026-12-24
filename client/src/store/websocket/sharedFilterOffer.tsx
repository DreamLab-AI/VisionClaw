/**
 * A colleague saved a node filter. Taking it silently makes nodes vanish from this
 * person's view with no explanation, so the change is offered instead: Apply takes it,
 * closing the notice or ignoring it keeps the filter in use here.
 */
import React from 'react';
import { toast, ToastAction } from '../../features/design-system/components/Toast';
import { useSettingsStore } from '../settingsStore';

type FilterDocument = Record<string, unknown>;

const NOTICE_MS = 30_000;
let shown: { dismiss: () => void } | null = null;

const applyFilter = (filter: FilterDocument): void =>
  // `true`: server state, not a local edit, so it is not saved back.
  useSettingsStore.getState().set('nodeFilter', filter, true);

/** Whether applying `theirs` would change anything `mine` says. */
export function filterDiffers(mine: FilterDocument, theirs: FilterDocument): boolean {
  return Object.keys(theirs).some((key) => theirs[key] !== mine[key]);
}

/** Offer a colleague's saved filter. The newest offer replaces one still showing. */
export function offerSharedFilter(theirs: FilterDocument): void {
  shown?.dismiss();
  shown = null;

  const mine = useSettingsStore.getState().settings?.nodeFilter as FilterDocument | undefined;
  if (!mine) {
    // Nothing chosen or loaded here yet, so there is no view to protect.
    applyFilter(theirs);
    return;
  }
  if (!filterDiffers(mine, theirs)) return;

  shown = toast({
    title: 'A colleague changed the shared filter',
    description: 'Your view has not changed.',
    duration: NOTICE_MS,
    action: (
      <ToastAction altText="Apply the shared filter to your view" onClick={() => applyFilter(theirs)}>
        Apply
      </ToastAction>
    ),
  });
}
