/** "What does this rest on?" in the node panel (ADR-2283). It answers when asked and never by itself. */
import React, { useEffect, useState } from 'react';
import { ANSWERS, answerFooting, askFooting, checksText, pageKey, setReliance, useFootingStore } from './footingStore';

const button: React.CSSProperties = {
  background: 'rgba(255, 255, 255, 0.08)', color: '#ddd', border: '1px solid rgba(255, 255, 255, 0.18)', borderRadius: 4,
  padding: '4px 10px', cursor: 'pointer', fontSize: 12, fontFamily: 'inherit',
};
const chosen: React.CSSProperties = { ...button, background: 'rgba(78, 205, 196, 0.25)', borderColor: '#4ECDC4', color: '#fff' };
const link: React.CSSProperties = {
  background: 'transparent', border: 'none', color: '#8ecfff', cursor: 'pointer', padding: '3px 0', fontSize: 12,
  fontFamily: 'inherit', textAlign: 'left', overflowWrap: 'anywhere',
};
const heading: React.CSSProperties = { margin: '10px 0 4px', fontSize: 12, fontWeight: 600, color: '#cfd8dc' };
const note: React.CSSProperties = { margin: '6px 0 0', color: '#b4b4b4', fontSize: 11 };
const list: React.CSSProperties = { listStyle: 'none', margin: 0, padding: 0 };
/** Dashed: a place that may be empty, not something the graph says. */
const card: React.CSSProperties = { border: '1px dashed rgba(255, 255, 255, 0.35)', borderRadius: 6, padding: '8px 10px', marginBottom: 8 };

interface Props {
  nodeId: string;
  label: string;
  /** The page's identity across loads of the graph; absent for a node without one. */
  pageId?: string;
  onOpen: (id: string) => void;
}

export const FootingSection: React.FC<Props> = ({ nodeId, label, pageId, onOpen }) => {
  const { askedFor, footing, asked } = useFootingStore();
  const [copied, setCopied] = useState('');
  const page = { page: pageKey(pageId, label), label };
  const mine = asked[page.page];
  const open = askedFor === nodeId;
  const answered = Object.values(asked).some((a) => Object.keys(a.answers).length > 0);
  useEffect(() => { setCopied(''); }, [asked, nodeId]);
  const copy = async () => {
    try { await navigator.clipboard.writeText(checksText(asked)); setCopied('Copied.'); } catch { setCopied('The browser did not allow copying.'); }
  };
  return (
    <section aria-label="What this rests on" style={{ marginBottom: 14, fontSize: 12 }}>
      <button type="button" style={button} aria-expanded={open} onClick={() => askFooting(open ? null : nodeId)}>What does this rest on?</button>
      {open && footing?.told === 'no' && <p role="status" style={note}>Cannot say: the links held here do not tell which of them are needs. Reloading the page usually brings that back.</p>}
      {open && footing && footing.told !== 'no' && (
        <>
          {footing.told === 'partly' && <p style={note}>Some links of this page do not tell whether they are needs, so this may be incomplete.</p>}
          <h4 style={heading}>Recorded as needed</h4>
          {footing.known.length === 0 ? <p style={note}>{footing.told === 'partly' ? 'None that the links held here tell.' : 'Nothing is recorded.'}</p> : (
            <ul aria-label="Recorded as needed" style={list}>
              {footing.known.map((n) => <li key={n.id}><button type="button" style={link} onClick={() => onOpen(n.id)}>{n.label}</button></li>)}
            </ul>
          )}
          <h4 style={heading}>May also need</h4>
          {footing.suggested.length === 0 ? <p style={note}>Nothing to suggest: no page near this one has a recorded need that is new here.</p> : (
            <>
              <label style={{ ...note, display: 'block', margin: '0 0 8px' }}>
                What are you relying on this page for? (optional)
                <input type="text" maxLength={300} value={mine?.reliance ?? ''} onChange={(e) => setReliance(page, e.target.value)}
                  style={{ ...button, display: 'block', width: '100%', boxSizing: 'border-box', cursor: 'text', marginTop: 4 }} />
              </label>
              <ul aria-label="May also need" style={list}>
                {footing.suggested.map((need) => (
                  <li key={need.id} style={card}>
                    <button type="button" style={link} onClick={() => onOpen(need.id)}>{need.label}</button>
                    {need.because.length > 0 && <p style={{ ...note, margin: '2px 0 6px' }}>Needed by {need.because.join(', ')}</p>}
                    <div role="group" aria-label={`Your answer about ${need.label}`} style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                      {ANSWERS.map(([key, words]) => {
                        const on = mine?.answers[need.page]?.answer === key;
                        return <button key={key} type="button" aria-pressed={on} style={on ? chosen : button} onClick={() => answerFooting(page, need, key)}>{words}</button>;
                      })}
                    </div>
                  </li>
                ))}
              </ul>
              <p style={note}>Suggested because linked or similar pages need it. The graph does not say that this page does, and some will not apply. Your answers stay in this browser tab until you reload or sign out.</p>
            </>
          )}
          {answered && <div style={{ marginTop: 8 }}><button type="button" style={button} onClick={copy}>Copy my checks</button> <span role="status" style={{ color: '#b4b4b4' }}>{copied}</span></div>}
        </>
      )}
    </section>
  );
};
