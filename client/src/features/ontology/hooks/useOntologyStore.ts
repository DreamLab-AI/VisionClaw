import { create } from 'zustand';
import { produce } from 'immer';
import { createLogger, createErrorMetadata } from '../../../utils/loggerConfig';
import { debugState } from '../../../utils/clientDebugState';
import { webSocketService } from '../../../store/websocketStore';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { sessionEpoch } from '../../../services/session';

const logger = createLogger('OntologyContributionStore');

// Ontology entity types
export interface OntologyClass {
  iri: string;
  label: string;
  parentClass?: string;
  description?: string;
  annotations?: Record<string, string>;
}

export interface OntologyProperty {
  iri: string;
  label: string;
  domain?: string;
  range?: string;
  propertyType: 'object' | 'data' | 'annotation';
  description?: string;
}

export interface OntologyTreeNode {
  iri: string;
  label: string;
  type: 'class' | 'property';
  children: OntologyTreeNode[];
  expanded?: boolean;
  propertyCount?: number;
}

interface OntologyContributionState {
  // Public ontology data
  classes: OntologyClass[];
  properties: OntologyProperty[];
  classTree: OntologyTreeNode[];
  propertyTree: OntologyTreeNode[];

  // UI state
  loading: boolean;
  error: string | null;
  searchQuery: string;
  selectedNode: string | null;

  // WebSocket subscription state
  subscribed: boolean;
  lastUpdate: number | null;

  // Actions
  fetchOntology: () => Promise<void>;
  // Search and browse
  setSearchQuery: (query: string) => void;
  setSelectedNode: (iri: string | null) => void;
  toggleNodeExpanded: (iri: string) => void;

  // WebSocket
  subscribeToUpdates: () => () => void;
  handleOntologyUpdate: (update: any) => void;

  // Utilities
  getClassByIri: (iri: string) => OntologyClass | undefined;
  getPropertyByIri: (iri: string) => OntologyProperty | undefined;
  searchOntology: (query: string) => Array<{ type: 'class' | 'property'; item: OntologyClass | OntologyProperty }>;

  // Reset
  clearError: () => void;
  reset: () => void;
}

// Unwrap the backend StandardResponse envelope ({ success, data }) to the
// inner array, tolerating endpoints that return a bare array.
function unwrapData(body: unknown): any[] {
  if (Array.isArray(body)) return body;
  const data = (body as { data?: unknown })?.data;
  return Array.isArray(data) ? data : [];
}

// Map the snake_case OwlClass domain shape onto the client OntologyClass model.
// `label` is Option<String> server-side, so fall back to the IRI; `parent_classes`
// is a Vec — the client tree only models a single parent, so take the first.
function mapOwlClasses(raw: any[]): OntologyClass[] {
  return raw.map((c) => ({
    iri: String(c.iri),
    label: c.label || String(c.iri),
    parentClass: Array.isArray(c.parent_classes) ? c.parent_classes[0] : undefined,
    description: c.description ?? undefined,
    annotations: c.properties && typeof c.properties === 'object' ? c.properties : undefined,
  }));
}

// Map the snake_case OwlProperty domain shape onto OntologyProperty. The server
// enum is "ObjectProperty" | "DataProperty" | "AnnotationProperty"; domain/range
// are Vecs collapsed to their first member for the contribution UI.
function mapOwlProperties(raw: any[]): OntologyProperty[] {
  const typeMap: Record<string, OntologyProperty['propertyType']> = {
    ObjectProperty: 'object',
    DataProperty: 'data',
    AnnotationProperty: 'annotation',
  };
  return raw.map((p) => ({
    iri: String(p.iri),
    label: p.label || String(p.iri),
    domain: Array.isArray(p.domain) ? p.domain[0] : undefined,
    range: Array.isArray(p.range) ? p.range[0] : undefined,
    propertyType: typeMap[p.property_type] ?? 'object',
  }));
}

// Build tree structure from flat class list
function buildClassTree(classes: OntologyClass[]): OntologyTreeNode[] {
  const nodeMap = new Map<string, OntologyTreeNode>();
  const roots: OntologyTreeNode[] = [];

  // Create nodes for all classes
  for (const cls of classes) {
    nodeMap.set(cls.iri, {
      iri: cls.iri,
      label: cls.label,
      type: 'class',
      children: [],
      expanded: false
    });
  }

  // Build hierarchy
  for (const cls of classes) {
    const node = nodeMap.get(cls.iri)!;
    if (cls.parentClass && nodeMap.has(cls.parentClass)) {
      nodeMap.get(cls.parentClass)!.children.push(node);
    } else {
      roots.push(node);
    }
  }

  // Sort by label
  const sortNodes = (nodes: OntologyTreeNode[]): OntologyTreeNode[] => {
    nodes.sort((a, b) => a.label.localeCompare(b.label));
    nodes.forEach(node => sortNodes(node.children));
    return nodes;
  };

  return sortNodes(roots);
}

// Build tree structure for properties grouped by domain
function buildPropertyTree(properties: OntologyProperty[]): OntologyTreeNode[] {
  const domainMap = new Map<string, OntologyProperty[]>();

  for (const prop of properties) {
    const domain = prop.domain || 'owl:Thing';
    if (!domainMap.has(domain)) {
      domainMap.set(domain, []);
    }
    domainMap.get(domain)!.push(prop);
  }

  const roots: OntologyTreeNode[] = [];

  for (const [domain, props] of domainMap) {
    roots.push({
      iri: domain,
      label: domain.split(/[#/]/).pop() || domain,
      type: 'class',
      expanded: false,
      propertyCount: props.length,
      children: props.map(prop => ({
        iri: prop.iri,
        label: prop.label,
        type: 'property' as const,
        children: [],
        expanded: false
      }))
    });
  }

  return roots.sort((a, b) => a.label.localeCompare(b.label));
}

export const useOntologyContributionStore = create<OntologyContributionState>()(
    (set, get) => ({
      // Initial state
      classes: [],
      properties: [],
      classTree: [],
      propertyTree: [],
      loading: false,
      error: null,
      searchQuery: '',
      selectedNode: null,
      subscribed: false,
      lastUpdate: null,

      fetchOntology: async () => {
        const epoch = sessionEpoch();
        set({ loading: true, error: null });

        try {
          // The backend exposes OWL classes/properties as two public read-only
          // endpoints (safe GETs bypass auth via `mutations_only()`); there is no
          // combined `/public` route. Fetch both in parallel and map the
          // snake_case OwlClass/OwlProperty domain shapes onto the client model.
          const [classesRes, propertiesRes] = await Promise.all([
            unifiedApiClient.get('/ontology/classes'),
            unifiedApiClient.get('/ontology/properties'),
          ]);

          const classes = mapOwlClasses(unwrapData(classesRes.data));
          const properties = mapOwlProperties(unwrapData(propertiesRes.data));
          if (epoch !== sessionEpoch()) return;

          set({
            classes,
            properties,
            classTree: buildClassTree(classes),
            propertyTree: buildPropertyTree(properties),
            loading: false,
            lastUpdate: Date.now()
          });

          if (debugState.isEnabled()) {
            logger.info('Ontology fetched', {
              classCount: classes.length,
              propertyCount: properties.length
            });
          }
        } catch (error) {
          if (epoch !== sessionEpoch()) return; // The next person did not ask.
          const message = error instanceof Error ? error.message : 'Unknown error';
          logger.error('Failed to fetch ontology:', createErrorMetadata(error));
          set({ loading: false, error: message });
          throw error;
        }
      },

      setSearchQuery: (query) => {
        set({ searchQuery: query });
      },

      setSelectedNode: (iri) => {
        set({ selectedNode: iri });
      },

      toggleNodeExpanded: (iri) => {
        set(state => {
          const toggleInTree = (nodes: OntologyTreeNode[]): OntologyTreeNode[] => {
            return nodes.map(node => ({
              ...node,
              expanded: node.iri === iri ? !node.expanded : node.expanded,
              children: toggleInTree(node.children)
            }));
          };

          return {
            classTree: toggleInTree(state.classTree),
            propertyTree: toggleInTree(state.propertyTree)
          };
        });
      },

      subscribeToUpdates: () => {
        const handleUpdate = get().handleOntologyUpdate;

        // Subscribe to WebSocket ontology updates
        const unsubscribe = webSocketService.on('ontology_update', handleUpdate);

        // Request subscription
        webSocketService.sendMessage('subscribe_ontology', {});

        set({ subscribed: true });

        if (debugState.isEnabled()) {
          logger.info('Subscribed to ontology updates');
        }

        return () => {
          unsubscribe();
          webSocketService.sendMessage('unsubscribe_ontology', {});
          set({ subscribed: false });

          if (debugState.isEnabled()) {
            logger.info('Unsubscribed from ontology updates');
          }
        };
      },

      handleOntologyUpdate: (update) => {
        if (debugState.isEnabled()) {
          logger.info('Received ontology update', update);
        }

        set(state => {
          switch (update.type) {
            case 'class_added':
              return produce(state, draft => {
                draft.classes.push(update.data);
                draft.classTree = buildClassTree(draft.classes);
                draft.lastUpdate = Date.now();
              });

            case 'class_removed':
              return produce(state, draft => {
                draft.classes = draft.classes.filter(c => c.iri !== update.iri);
                draft.classTree = buildClassTree(draft.classes);
                draft.lastUpdate = Date.now();
              });

            case 'property_added':
              return produce(state, draft => {
                draft.properties.push(update.data);
                draft.propertyTree = buildPropertyTree(draft.properties);
                draft.lastUpdate = Date.now();
              });

            case 'property_removed':
              return produce(state, draft => {
                draft.properties = draft.properties.filter(p => p.iri !== update.iri);
                draft.propertyTree = buildPropertyTree(draft.properties);
                draft.lastUpdate = Date.now();
              });

            case 'full_refresh':
              return produce(state, draft => {
                draft.classes = update.classes || [];
                draft.properties = update.properties || [];
                draft.classTree = buildClassTree(draft.classes);
                draft.propertyTree = buildPropertyTree(draft.properties);
                draft.lastUpdate = Date.now();
              });

            default:
              return state;
          }
        });
      },

      getClassByIri: (iri) => {
        return get().classes.find(c => c.iri === iri);
      },

      getPropertyByIri: (iri) => {
        return get().properties.find(p => p.iri === iri);
      },

      searchOntology: (query) => {
        const lowerQuery = query.toLowerCase();
        const results: Array<{ type: 'class' | 'property'; item: OntologyClass | OntologyProperty }> = [];

        for (const cls of get().classes) {
          if (
            cls.label.toLowerCase().includes(lowerQuery) ||
            cls.iri.toLowerCase().includes(lowerQuery) ||
            cls.description?.toLowerCase().includes(lowerQuery)
          ) {
            results.push({ type: 'class', item: cls });
          }
        }

        for (const prop of get().properties) {
          if (
            prop.label.toLowerCase().includes(lowerQuery) ||
            prop.iri.toLowerCase().includes(lowerQuery) ||
            prop.description?.toLowerCase().includes(lowerQuery)
          ) {
            results.push({ type: 'property', item: prop });
          }
        }

        return results;
      },

      clearError: () => {
        set({ error: null });
      },

      reset: () => {
        set({
          classes: [],
          properties: [],
          classTree: [],
          propertyTree: [],
          loading: false,
          error: null,
          searchQuery: '',
          selectedNode: null,
          subscribed: false,
          lastUpdate: null
        });
      }
    })
);

// Convenience hooks
export const useOntologyClasses = () => useOntologyContributionStore(state => state.classes);
export const useOntologyProperties = () => useOntologyContributionStore(state => state.properties);
export const useOntologyLoading = () => useOntologyContributionStore(state => state.loading);
export const useOntologyError = () => useOntologyContributionStore(state => state.error);
