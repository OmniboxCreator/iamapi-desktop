import { createContext } from 'svelte'
import type { Workspace } from './workspace.svelte'

/** Donné par `App`, lu par tous les composants. */
export const [useWorkspace, provideWorkspace] = createContext<Workspace>()
