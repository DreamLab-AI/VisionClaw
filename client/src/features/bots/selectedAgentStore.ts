/** The agent chosen in the Agents panel (by its list or by a click on its marker), by flagged wire id. */
import { create } from 'zustand';

export const useSelectedAgent = create<{ wireId?: number }>(() => ({}));
