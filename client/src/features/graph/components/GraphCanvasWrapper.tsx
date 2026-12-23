import React, { useEffect, useState } from 'react';
import GraphCanvas from './GraphCanvas';
import { DeviceLossGuard } from './DeviceLossGuard';
import { GraphLoadOverlay } from './GraphLoadOverlay';
import { releaseView } from '../state/heldView';
import { createLogger } from '../../../utils/loggerConfig';

class CanvasErrorBoundary extends React.Component<
  { children: React.ReactNode },
  { hasError: boolean; error: Error | null }
> {
  state = { hasError: false, error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { hasError: true, error };
  }

  render() {
    if (this.state.hasError) {
      return (
        <div style={{ padding: 20, color: '#c9d1d9', background: '#1a1a2e', borderRadius: 8, margin: 10 }}>
          <h3 style={{ color: '#e8a87c' }}>3D Rendering Error</h3>
          <p>The graph visualization encountered an error.</p>
          <button
            style={{ padding: '6px 16px', marginBottom: 8, cursor: 'pointer', borderRadius: 4, border: '1px solid #444', background: '#2a2a3e', color: '#c9d1d9' }}
            onClick={() => {
              // The held selection may be what the failed render tripped over.
              releaseView();
              this.setState({ hasError: false, error: null });
            }}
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

const logger = createLogger('GraphCanvasWrapper');


const detectTestMode = (): boolean => {
    
    if (typeof window !== 'undefined') {
        const params = new URLSearchParams(window.location.search);
        if (params.get('testMode') === 'true' || params.get('bypassWebGL') === 'true') {
            logger.info('Test mode enabled via query parameter');
            return true;
        }
    }

    
    if (typeof navigator !== 'undefined') {
        const userAgent = navigator.userAgent.toLowerCase();

        
        if (userAgent.includes('headless') ||
            userAgent.includes('phantomjs') ||
            userAgent.includes('nightmare') ||
            userAgent.includes('electron')) {
            logger.info('Headless browser detected, enabling test mode');
            return true;
        }

        
        if (userAgent.includes('playwright')) {
            logger.info('Playwright detected, enabling test mode');
            return true;
        }
    }

    
    if (typeof document !== 'undefined') {
        try {
            const canvas = document.createElement('canvas');
            const gl = canvas.getContext('webgl') || canvas.getContext('experimental-webgl');

            if (!gl) {
                logger.warn('WebGL not available, enabling test mode');
                return true;
            }

            
            const glContext = gl as WebGL2RenderingContext;
            const debugInfo = glContext.getExtension('WEBGL_debug_renderer_info');
            if (debugInfo) {
                const renderer = glContext.getParameter(debugInfo.UNMASKED_RENDERER_WEBGL);
                if (renderer && typeof renderer === 'string') {
                    const rendererLower = renderer.toLowerCase();
                    if (rendererLower.includes('swiftshader') ||
                        rendererLower.includes('llvmpipe') ||
                        rendererLower.includes('software') ||
                        rendererLower.includes('mesa')) {
                        logger.info(`Software renderer detected (${renderer}), enabling test mode`);
                        return true;
                    }
                }
            }
        } catch (error) {
            logger.error('Error checking WebGL support:', error);
            return true;
        }
    }

    
    if (typeof process !== 'undefined' && process.env) {
        if (process.env.NODE_ENV === 'test' ||
            process.env.VISIONCLAW_TEST_MODE === 'true' ||
            process.env.BYPASS_WEBGL === 'true') {
            logger.info('Test mode enabled via environment variable');
            return true;
        }
    }

    
    if (typeof window !== 'undefined') {
        
        if (!window.WebGLRenderingContext || !window.WebGL2RenderingContext) {
            logger.warn('WebGL rendering context not available, enabling test mode');
            return true;
        }

        
        const w = window as unknown as Record<string, unknown>;
        if ((navigator as unknown as Record<string, unknown>).webdriver === true ||
            w.__nightmare ||
            w.__selenium_unwrapped ||
            w.callPhantom) {
            logger.info('Automation tool detected, enabling test mode');
            return true;
        }
    }

    return false;
};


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