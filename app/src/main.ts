import { mount } from 'svelte'
import App from './App.svelte'
import './app.css'
import { tauri } from './lib/api/tauri'

// Hors du mode `fake`, cette branche et son module disparaissent de la construction.
const api = __FAKE_API__ ? (await import('./lib/api/fake')).createFake(new URLSearchParams(location.search)) : tauri

// Construction de mesure (docs/06, section 16) : chaque blocage de la page va au journal. Rien n'en reste dans l'application.
if (__MEASURES_STALLS__) {
  let last = performance.now()
  setInterval(() => {
    const now = performance.now()
    if (now - last > 30) void tauri.errorLog({ message: `blocage ${Math.round(now - last)} ms` })
    last = now
  }, 2)
}

mount(App, { target: document.getElementById('app')!, props: { api } })
