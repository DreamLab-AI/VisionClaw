import { nostrAuth } from '../../../../services/nostrAuthService';

/**
 * Whether a request that nobody asked for may go out now. Each one would open the signer's window while
 * no session key is live. Ask at the moment of sending: the key can lapse while a timer runs.
 */
export const mayAskUnprompted = (): boolean => !(nostrAuth.isAuthenticated() && nostrAuth.mayPromptToSign());
