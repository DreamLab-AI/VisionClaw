---
type: Class
public: true
resource: 'urn:ngm:class:bad[1]'
status: draft
generated: { by: did:nostr:b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a, at: '2026-12-01T00:00:00Z' }
is-a: ['[[Adversarial Root]]']
---
A class whose own identifier is not an IRI: `[` and `]` are outside the
grammar. An identifier is never rewritten, so the build refuses it rather than
percent-encoding it into a different class.
