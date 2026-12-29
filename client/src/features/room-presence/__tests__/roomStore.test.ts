import { beforeEach, describe, expect, it } from 'vitest';
import parity from '../../../../../tests/room-candidate-parity.json';
import { DEFAULT_ROOM, readParticipants, roomFrame, roomSocketChanged, setRoomSocket, useRoomStore } from '../roomStore';

const ADA = `did:nostr:${'a'.repeat(64)}`;
let sent: Array<[string, unknown]>;
let open: boolean;
const room = () => useRoomStore.getState();
const inside = () => {
  room().join(DEFAULT_ROOM, 'Bob');
  roomFrame({ type: 'roomJoined', data: { room: DEFAULT_ROOM } });
};
const others = { type: 'roomParticipants', data: { participants: [{ did: ADA, name: 'Ada', surface: 'desk', selected: 7 }] } };

beforeEach(() => {
  setRoomSocket({ isOpen: () => open, send: (type, data) => { sent.push([type, data]); } });
  open = true;
  sent = [];
  room().leave();
  room().setSelected(null);
  room().setHeld(null);
  useRoomStore.setState({ notice: null });
  sent = [];
});

describe('the shared room', () => {
  it('sends nothing before the user asks, nor before the server has let them in', () => {
    room().setSelected(7);
    room().setHeld(7);
    roomSocketChanged(false);
    roomSocketChanged(true);
    expect(sent).toEqual([]);
    room().join(DEFAULT_ROOM, 'Bob');
    room().setSelected(8);
    expect(sent).toEqual([['roomJoin', { room: DEFAULT_ROOM, name: 'Bob' }]]);
    roomFrame({ type: 'roomJoined', data: { room: DEFAULT_ROOM } });
    expect(sent.slice(1)).toEqual([['roomState', { selected: 8, held: [7] }]]);
  });

  it('sends each change once while in the room, and nothing after leaving', () => {
    inside();
    sent = [];
    room().setSelected(7);
    room().setSelected(7);
    room().setSelected(null);
    expect(sent).toEqual([
      ['roomState', { selected: 7, held: [] }],
      ['roomState', { selected: null, held: [] }],
    ]);
    roomFrame(others);
    sent = [];
    room().leave();
    expect(room().participants).toEqual([]);
    room().setSelected(9);
    roomFrame(others);
    expect(sent).toEqual([['roomLeave', {}]]);
    expect(room().participants).toEqual([]);
  });

  it('forgets everybody when the connection drops, and comes back by itself', () => {
    inside();
    roomFrame(others);
    roomFrame({ type: 'roomHeads', data: { heads: [{ did: ADA, position: [1, 2, 3] }] } });
    expect(room().heads.get(ADA)).toEqual([1, 2, 3]);
    sent = [];
    open = false;
    roomSocketChanged(false);
    expect(room().participants).toEqual([]);
    expect(room().heads.size).toBe(0);
    room().setSelected(7);
    expect(sent).toEqual([]);
    open = true;
    roomSocketChanged(true);
    roomFrame({ type: 'roomJoined', data: { room: DEFAULT_ROOM } });
    expect(sent).toEqual([
      ['roomJoin', { room: DEFAULT_ROOM, name: 'Bob' }],
      ['roomState', { selected: 7, held: [] }],
    ]);
  });

  it('stays out after a refusal or being put out, and says why', () => {
    room().join(DEFAULT_ROOM, '');
    roomFrame({ type: 'roomRefused', data: { reason: 'not_admitted' } });
    expect(room().status).toBe('out');
    expect(room().notice).toMatch(/not admitted/);
    inside();
    roomFrame(others);
    roomFrame({ type: 'roomHeads', data: { heads: [{ did: ADA, position: [1, 2, 3] }] } });
    roomFrame({ type: 'roomLeft', data: { reason: 'replaced' } });
    expect(room().notice).toMatch(/another window/);
    // Put out of the room, so nobody's mark stays on the screen.
    expect(room().participants).toEqual([]);
    expect(room().heads.size).toBe(0);
    sent = [];
    roomSocketChanged(true);
    expect(sent).toEqual([]);
  });

  it('is not put out by the answer to its own earlier leaving', () => {
    inside();
    room().leave();
    room().join(DEFAULT_ROOM, 'Bob');
    roomFrame({ type: 'roomLeft', data: { reason: 'left' } });
    expect(room().status).toBe('joining');
  });

  it('asks for nothing with a bad room id or no connection', () => {
    room().join('somewhere', '');
    expect(room().notice).toMatch(/not a room id/);
    open = false;
    room().join(DEFAULT_ROOM, '');
    expect(room().notice).toMatch(/Not connected/);
    expect(sent).toEqual([]);
    expect(room().status).toBe('out');
  });

  it('reads past entries it cannot use', () => {
    inside();
    roomFrame({ type: 'roomParticipants', data: { participants: [null, { did: 1 }, { did: ADA, surface: 'sofa' }, { did: ADA, surface: 'headset', selected: 'x', held: [3, -1] }] } });
    expect(room().participants).toEqual([{ did: ADA, name: '', surface: 'headset', selected: null, held: [3], candidate: null }]);
    roomFrame({ type: 'roomHeads', data: { heads: [{ did: ADA, position: [1, null, 3] }, {}] } });
    expect(room().heads.size).toBe(0);
  });
});

describe('a question that is open in the room', () => {
  const ID = 'urn:visionclaw:candidate:sha256-12-0123456789ab';
  const states = () => sent.filter(([type]) => type === 'roomState').map(([, data]) => data);

  it('goes there only when it is shown, only its identifier, and not after it is taken back', () => {
    room().showQuestion(ID);
    expect(room().shownQuestion).toBeNull();
    inside();
    room().setSelected(7);
    expect(states()).toEqual([{ selected: 7, held: [] }]);
    room().showQuestion(ID);
    room().showQuestion(ID);
    room().setSelected(8);
    room().showQuestion(null);
    expect(states().slice(1)).toEqual([
      { selected: 7, held: [], candidate: ID },
      { selected: 8, held: [], candidate: ID },
      { selected: 8, held: [] },
    ]);
  });

  it.each<[string, () => void]>([
    ['leaving', () => room().leave()],
    ['being put out', () => roomFrame({ type: 'roomLeft', data: { reason: 'not_admitted' } })],
    ['another window', () => roomFrame({ type: 'roomLeft', data: { reason: 'replaced' } })],
    ['a lost connection', () => { roomSocketChanged(false); roomSocketChanged(true); }],
    ['joining another room', () => room().join('urn:visionclaw:room:sha256-12-0123456789ab', 'Bob')],
  ])('%s takes it back, and being in again does not show it again', (_name, end) => {
    inside();
    room().setSelected(7);
    room().showQuestion(ID);
    sent = [];
    end();
    expect(room().shownQuestion).toBeNull();
    if (room().status === 'out') room().join(DEFAULT_ROOM, 'Bob');
    roomFrame({ type: 'roomJoined', data: { room: DEFAULT_ROOM } });
    expect(states()).toEqual([{ selected: 7, held: [] }]);
  });

  // T30. The same file is read by the server's crate and by the headset.
  it.each(parity.lists)('reads a list: $what', ({ participants, candidates }) => {
    const people = readParticipants({ participants });
    expect(people.map((p) => p.candidate)).toEqual(candidates);
    expect(people.map((p) => p.selected)).toEqual(candidates.map(() => 7));
  });
});
