---
title: Nostr Authentication Implementation
description: VisionClaw client now enforces Nostr authentication before allowing access to the application. Each API request and WebSocket connection is signed with the person's Nostr key.
category: how-to
tags:
  - tutorial
  - api
  - api
  - frontend
updated-date: 2026-12-28
difficulty-level: intermediate
---


# Nostr Authentication Implementation

## Overview
VisionClaw client now enforces Nostr authentication before allowing access to the application. Each API request and WebSocket connection is signed with the person's Nostr key (NIP-98). There is no
login token to store: the server checks the signature on the request itself.

## Components Implemented

### 1. **useNostrAuth Hook** (`/client/src/hooks/useNostrAuth.ts`)
- React hook that manages authentication state
- Provides `authenticated`, `isLoading`, `user`, `login()`, `logout()` functions
- Automatically initializes and subscribes to auth state changes
- Handles errors gracefully

### 2. **SignInCard Component** (`/client/src/components/SignInCard.tsx`)
- Shown to anybody who is not signed in
- Offers the NIP-07 signing extension where the browser has one, and one's own key (`nsec1…` or 64 hex characters)
- Keeps an entered key in the memory of the tab only (`nostrAuthService.loginWithKey`)
- `nostr_user` in localStorage notes `signer: 'key'` for such a person: after a reload they sign in again, also when an extension is there
- When the extension signs with another account than the one shown, the request is not sent with that signature and the sign-in ends (`signWithNip07`, `fetchWithAuth`)
- There is no passkey sign-in: its server is gone (ADR-2238)

### 3. **LoadingScreen Component** (`/client/src/components/LoadingScreen.tsx`)
- Reusable loading screen with spinner
- Used while checking auth status
- Clean, professional design

## Integration Points

### 4. **App.tsx Updates**
```typescript
// Check auth state first
const { authenticated, isLoading, user } = useNostrAuth();

// Show loading while checking auth
if (isLoading) {
  return <LoadingScreen message="Checking your sign-in" />;
}

// Force login if not authenticated
if (!authenticated) {
  return <SignInCard />;
}

// Sync auth state with settings store
useEffect(() => {
  if (authenticated && user) {
    settingsStore.setAuthenticated(true);
    settingsStore.setUser({
      isPowerUser: user.isPowerUser,
      pubkey: user.pubkey
    });
  }
}, [authenticated, user]);
```

### 5. **Request signing** (`/client/src/services/api/authInterceptor.ts`)
`computeAuthHeaders(url, method, body)` gives a signed request
`Authorization: Nostr <signed event>`, made for that address, method and body by
`nostrAuthService.signRequest`: with the entered key, or with a session key bound to the
extension's key (ADR-2205), or by the extension itself for the requests that need the real
signer. A development build sends `Authorization: Bearer dev-session-token` instead, which a
server accepts only under the conditions in
[Identity and authority](../../IDENTITY-authority-chain.md#dev-auth-triple-gate).

### 6. **WebSocket Service Updates** (`/client/src/services/WebSocketService.ts`)
The client signs the upgrade itself (NIP-98, in a `nostr.<base64url>`
subprotocol); no token goes into the address. See the
[WebSocket protocol](../../reference/websocket-protocol.md#authentication).

### 7. **Settings Store Updates** (`/client/src/store/settingsStore.ts`)
- Waits for auth to be ready before initializing
- Stores authenticated state and user info
- All settings operations happen after successful auth

## User Flow

1. **User opens app** → Shows LoadingScreen ("Checking your sign-in")
2. **No auth found** → Shows the sign-in card
3. **User clicks "Sign in with your signing extension"** → Extension prompts; or enters a key
4. **Auth successful** → User info synced, app initializes normally
5. **All API calls** → Signed, one signature for each request
6. **WebSocket connects** → Signs its upgrade

## Error Handling

- **No NIP-07 Extension**: The card says so; install one and reload, or use a key
- **Login Rejected**: Shows error message, allows retry
- **Extension switched to another account**: The sign-in ends and the card says why
- **Session key expired** (401 `session_key_expired`): The client binds a new one and sends the request again

## Security Features

- No login token is stored. `nostr_user` in localStorage notes who signed in, so that a reload can ask them to sign again
- An entered key stays in the memory of the tab
- Each signature names the address and method, and the server accepts it once (ADR-2002)
- WebSocket authenticated by a signed upgrade

## What the server does

1. Verifies `Authorization: Nostr <signed event>` on each request and takes the public key from it
2. Accepts WebSocket upgrades signed for one of its own addresses
3. Accepts an `authenticate` message carrying a signed event (`{type, event}`)

Bearer session tokens from the former login route are off unless the operator sets
`VISIONCLAW_LEGACY_SESSIONS`.

## File Paths

### New Files Created
- `/client/src/hooks/useNostrAuth.ts` - Auth hook
- `/client/src/components/SignInCard.tsx` - Login UI
- `/client/src/components/SignInCard.css` - Login styles
- `/client/src/components/LoadingScreen.tsx` - Loading UI
- `/client/src/components/LoadingScreen.css` - Loading styles

### Modified Files
- `/client/src/app/App.tsx` - Added auth gate
- `/client/src/services/api/authInterceptor.ts` - Signs each request
- `/client/src/services/WebSocketService.ts` - Added auth to WS
- `/client/src/store/settingsStore.ts` - Already had auth state (no changes needed)

## Testing

To test the implementation:
1. Install Alby or nos2x browser extension
2. Clear localStorage to reset auth state
3. Reload the app
4. Should see login screen
5. Click "Login with Nostr"
6. Approve signature in extension
7. App should load normally
8. Check Network tab - API requests carry `Authorization: Nostr …`
9. Check the WebSocket upgrade - a `nostr.…` subprotocol, and no token in the address

---

## Related Documentation

- [Documentation Contributing Guidelines](../../CONTRIBUTING.md)
- [Agent Orchestration Guide](../agent-orchestration.md)
- [Pipeline Operator Runbook](../operations/pipeline-operator-runbook.md)
- [Client-Side Filtering Implementation](filtering-nodes.md)
- [Physics & GPU Engine](../../explanation/physics-gpu-engine.md)

## Notes

- Authentication uses existing `nostrAuthService.ts` singleton
- No changes needed to `settingsStore.ts` - it already had auth state variables
- WebSocket will automatically reconnect with auth if connection drops
- All existing functionality preserved - just gated behind auth now
