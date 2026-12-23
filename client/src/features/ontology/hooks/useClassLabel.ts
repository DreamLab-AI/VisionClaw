import { useCallback } from 'react';
import { useOntologyContributionStore } from './useOntologyStore';

/** The last part of an IRI, for a class that is not loaded or carries no label. */
export const localName = (iri: string): string => iri.split(/[#/]/).filter(Boolean).pop() || iri;

/** Returns a reader from class IRI to its label. Show the IRI itself only as a title. */
export function useClassLabel(): (iri: string) => string {
  const classes = useOntologyContributionStore((s) => s.classes);
  const getClassByIri = useOntologyContributionStore((s) => s.getClassByIri);
  return useCallback(
    (iri) => {
      const label = getClassByIri(iri)?.label;
      return label && label !== iri ? label : localName(iri);
    },
    // `classes` is a dependency because getClassByIri reads it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [getClassByIri, classes],
  );
}
