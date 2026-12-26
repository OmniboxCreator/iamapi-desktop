//! Ce qui demande à la commande de s'arrêter.

use std::io;
use tokio::signal::ctrl_c;

/// Ctrl+C, Ctrl+\, un terminal qu'on ferme, `timeout`, l'arrêt d'une tâche ou de la machine. Sans cela, le système tuerait la
/// commande, et le début de la réponse resterait sur le disque.
#[cfg(unix)]
pub async fn stopped() -> io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminated = signal(SignalKind::terminate())?;
    let mut quit = signal(SignalKind::quit())?;
    let closed = async {
        if is_hangup_ignored() {
            return std::future::pending().await;
        }
        signal(SignalKind::hangup())?.recv().await;
        Ok(())
    };
    tokio::select! {
        done = ctrl_c() => done,
        done = closed => done,
        _ = terminated.recv() => Ok(()),
        _ = quit.recv() => Ok(()),
    }
}

/// `nohup` demande de survivre au terminal ; écouter ce signal passerait outre. Hors de Linux, rien ne le dit.
#[cfg(unix)]
fn is_hangup_ignored() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mut lines = status.lines();
    let ignored = lines.find_map(|line| line.strip_prefix("SigIgn:"));
    let ignored = ignored.and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok());
    // Un bit par signal, le premier pour SIGHUP.
    ignored.is_some_and(|mask| mask & 1 == 1)
}

/// Même chose sous Windows, qui laisse quelques secondes pour finir.
#[cfg(windows)]
pub async fn stopped() -> io::Result<()> {
    use tokio::signal::windows::{ctrl_break, ctrl_close};
    let (mut interrupted, mut closed) = (ctrl_break()?, ctrl_close()?);
    tokio::select! {
        done = ctrl_c() => done,
        _ = interrupted.recv() => Ok(()),
        _ = closed.recv() => Ok(()),
    }
}
