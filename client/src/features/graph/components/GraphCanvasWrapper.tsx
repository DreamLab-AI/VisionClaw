import React from 'react';
import GraphCanvas from './GraphCanvas';
import { DeviceLossGuard } from './DeviceLossGuard';
import { GraphLoadOverlay } from './GraphLoadOverlay';
import { releaseView } from '../state/heldView';
import { fallBackToWebGL } from '../../../rendering/rendererFactory';

/**
 * Catches what the canvas throws while rendering. If it ran on WebGPU it is built again on WebGL2,
 * once, before anything is said; an error that is not WebGPU's comes back and is then shown.
 */
export class CanvasErrorBoundary extends React.Component<
  { children: React.ReactNode },
  { hasError: boolean; error: Error | null }
> {
  state = { hasError: false, error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { hasError: true, error };
  }

  componentDidCatch() {
    if (fallBackToWebGL()) this.retry();
  }

  retry = () => {
    // The held selection may be what the failed render tripped over.
    releaseView();
    this.setState({ hasError: false, error: null });
  };

  render() {
    if (this.state.hasError) {
      return (
        <div style={{ padding: 20, color: '#c9d1d9', background: '#1a1a2e', borderRadius: 8, margin: 10 }}>
          <h3 style={{ color: '#e8a87c' }}>3D Rendering Error</h3>
          <p>The graph visualization encountered an error.</p>
          <button
            style={{ padding: '6px 16px', marginBottom: 8, cursor: 'pointer', borderRadius: 4, border: '1px solid #444', background: '#2a2a3e', color: '#c9d1d9' }}
            onClick={this.retry}
          >
            Retry
          </button>
          <details><summary>Details</summary><pre style={{ color: '#8b949e' }}>{this.state.error?.message}</pre></details>
        </div>
      );
    }
    return this.props.children;
  }
}

const GraphCanvasWrapper: React.FC = () => {
    return (
        <>
            <DeviceLossGuard>
                <CanvasErrorBoundary>
                    <GraphCanvas />
                </CanvasErrorBoundary>
            </DeviceLossGuard>
            <GraphLoadOverlay />
        </>
    );
};

export default GraphCanvasWrapper;
