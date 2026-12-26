// Vrai cœur : une commande Rust par méthode, de même nom (`docSave` : `doc_save`).

import { Channel, convertFileSrc, invoke } from '@tauri-apps/api/core'
import type { Api, AppEvent, Commands } from './index'

const commandName = (method: string) => method.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`)

const commands = new Proxy({} as Commands, {
  get: (_, method) => (args?: Record<string, unknown>) => invoke(commandName(String(method)), args),
})

export const tauri: Api = Object.assign(Object.create(commands) as Commands, {
  start(onEvent: (event: AppEvent) => void) {
    const events = new Channel<AppEvent>(onEvent)
    return invoke<Awaited<ReturnType<Api['start']>>>('start', { events })
  },
  responseImageUrl: (response: string) => convertFileSrc(`image/${response}`, 'response'),
})
