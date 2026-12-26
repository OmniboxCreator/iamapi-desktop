//! Essais seulement : note les blocages de la fenêtre et ce que la page montre. Absent de l'application livrée.

use crate::api::Failure;
use crate::shell::Shell;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, State};

/// Au-delà, en ms, un blocage se note. Deux images et un peu plus.
const NOTED: u128 = 34;

/// Note chaque trou entre deux images de la page, chaque tâche qui y retient son fil, et ce que le parcours attend : un
/// résultat de recherche arrivé dans la partie visible du volet, une adresse vide qui a le focus, une réponse affichée, des
/// rangées plus larges que le volet ou non.
pub const PULSE: &str = "(() => { \
    const tell = (text) => window.__TAURI_INTERNALS__.invoke('essai_note', { text }); \
    const note = (what, gap) => gap > 34 && tell(`${what} ${Math.round(gap)}`); \
    const seen = {}; \
    const say = (what, now) => { if (now && now !== seen[what]) tell(`${what} ${now}`); seen[what] = now }; \
    setInterval(() => { \
        const found = document.querySelector('[data-zone=response] .cm-searchMatch'); \
        const box = found?.getBoundingClientRect(), pane = found?.closest('.rows-scroller, .cm-scroller').getBoundingClientRect(); \
        const isShown = box && box.top >= pane.top && box.bottom <= pane.bottom && box.left >= pane.left && box.right <= pane.right; \
        say('affiche', isShown ? found.textContent : ''); \
        const address = document.querySelector('[data-zone=address] input'); \
        say('adresse', address && address === document.activeElement && !address.value ? 'vide' : ''); \
        const status = document.querySelector('[data-zone=response] .code')?.textContent.trim() ?? ''; \
        say('statut', /^\\d/.test(status) ? status : ''); \
        const rows = document.querySelector('.rows-scroller'); \
        say('déborde', rows ? (rows.scrollWidth > rows.clientWidth ? 'oui' : 'non') : ''); \
    }, 100); \
    let frame = 0, tick = performance.now(); \
    setInterval(() => { const now = performance.now(); note('tâche', now - tick - 4); tick = now }, 4); \
    requestAnimationFrame(function step() { const now = performance.now(); if (frame) note('image', now - frame); frame = now; requestAnimationFrame(step) }) })()";

#[tauri::command]
pub async fn essai_note(shell: State<'_, Arc<Shell>>, text: String) -> Result<(), Failure> {
    note(&shell, &text);
    Ok(())
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn note(shell: &Shell, text: &str) {
    use std::io::Write;
    let line = format!("{} {text}\n", now().as_millis());
    // D'un seul tenant : plusieurs fils y notent.
    let _ = crate::data::append_private(&shell.data.join("essai.txt"))
        .and_then(|mut file| file.write_all(line.as_bytes()));
}

/// Note chaque attente du fil principal, celui de toutes les fenêtres.
pub fn watch(app: AppHandle, shell: Arc<Shell>) {
    thread::spawn(move || {
        loop {
            let asked = Instant::now();
            let (said, heard) = mpsc::sync_channel(1);
            let sent = app.run_on_main_thread(move || {
                let _ = said.send(());
            });
            if sent.is_err() || heard.recv().is_err() {
                return;
            }
            let waited = asked.elapsed().as_millis();
            if waited > NOTED {
                note(&shell, &format!("principal {waited}"));
            }
            thread::sleep(Duration::from_millis(5));
        }
    });
}
