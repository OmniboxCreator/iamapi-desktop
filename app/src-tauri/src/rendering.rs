//! Linux : choix automatique du rendu WebKitGTK et repli après un démarrage raté (D-LIN-01).
//!
//! 1. Pilote NVIDIA propriétaire : contournement documenté par Tauri, selon X11 ou Wayland.
//! 2. Démarrage précédent mort avant la première image, sans fermeture demandée : un cran de plus.
//! 3. L'utilisateur garde la main : `iamapi --rendu <0 à 3>`, ou toute variable déjà posée.
//!
//! Les variables doivent exister avant GTK. Modifier son propre environnement est `unsafe` : l'application se
//! remplace donc elle-même (`exec`, même pid) avec les bonnes variables.
use iamapi_core::files;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Du plus rapide au plus sûr. Chaque cran ajoute sa variable à celles des crans précédents.
const LEVELS: [&str; 3] = [
    "__NV_DISABLE_EXPLICIT_SYNC",
    "WEBKIT_DISABLE_DMABUF_RENDERER",
    "WEBKIT_DISABLE_COMPOSITING_MODE",
];
/// Où Mesa et le pilote NVIDIA gardent leurs programmes compilés. D'origine, dans `~/.cache` : l'application n'écrit que
/// dans son dossier (D-CONF-04).
const CACHES: [&str; 2] = ["MESA_SHADER_CACHE_DIR", "__GL_SHADER_DISK_CACHE_PATH"];

/// Fichier d'état. Vide tant que [`apply`] n'a pas été appelé : rien n'est alors lu ni écrit.
static STATE: OnceLock<PathBuf> = OnceLock::new();

/// Niveau posé par `apply` avant de se relancer. Absent : l'utilisateur a choisi ses variables lui-même.
const APPLIED: &str = "IAMAPI_RENDERING";

/// À appeler avant GTK. `data` : dossier de données, où se garde le niveau.
pub fn apply(data: &Path) {
    let _ = STATE.set(data.join("rendu"));
    let is_chosen_by_user = LEVELS.iter().any(|name| env::var_os(name).is_some());
    if env::var_os(APPLIED).is_some() || is_chosen_by_user {
        return;
    }
    let before = read();
    let level = match forced(env::args_os()) {
        Some(level) => level,
        None => advised(has_nvidia(), is_wayland(), next_level(&before)),
    };
    // « en cours » tant que la première image n'est pas confirmée ; le niveau d'avant suit, pour `closed`.
    write(&format!(
        "{level} {} {}",
        std::process::id(),
        confirmed_level(&before)
    ));
    let Ok(program) = env::current_exe() else {
        return;
    };
    let mut command = Command::new(program);
    command
        .args(env::args_os().skip(1))
        .env(APPLIED, level.to_string());
    for name in &LEVELS[..level] {
        command.env(name, "1");
    }
    for name in CACHES.iter().filter(|name| env::var_os(name).is_none()) {
        command.env(name, data.join("rendu.cache"));
    }
    // `exec` ne rend la main qu'en cas d'échec : on continue alors sans contournement.
    let _failure = command.exec();
}

/// Première image affichée : garder ce niveau pour la prochaine fois.
// shortcut: niveau gardé pour toujours, y associer la version de WebKitGTK et du pilote pour le réessayer après une mise à jour.
pub fn confirm() {
    if let Some(level) = applied() {
        write(&format!("{level} ok"));
    }
}

/// Fermeture demandée. Avant la première image, elle ne dit rien du rendu : revenir au niveau d'avant.
pub fn closed() {
    if applied().is_none() {
        return;
    }
    if let Some(level) = pending(&read()) {
        write(&format!("{level} ok"));
    }
}

fn applied() -> Option<usize> {
    env::var(APPLIED).ok()?.parse().ok()
}

/// Un argument peut ne pas être de l'UTF-8 : `env::args` paniquerait.
fn forced(mut args: impl Iterator<Item = OsString>) -> Option<usize> {
    args.find(|arg| arg == "--rendu")?;
    args.next()?
        .to_str()?
        .parse()
        .ok()
        .filter(|level| *level <= LEVELS.len())
}

/// Nombre de contournements à appliquer, de 0 à 3.
fn advised(nvidia: bool, wayland: bool, remembered: usize) -> usize {
    let advised = match (nvidia, wayland) {
        (false, _) => 0,
        (true, true) => 1,
        (true, false) => 2,
    };
    // Sans NVIDIA, la première variable est sans effet : passer directement à la suivante.
    let remembered = if remembered == 1 && !nvidia {
        2
    } else {
        remembered
    };
    advised.max(remembered).min(LEVELS.len())
}

/// Présent avec le pilote propriétaire et avec les modules ouverts de NVIDIA, absent avec nouveau.
fn has_nvidia() -> bool {
    Path::new("/proc/driver/nvidia/version").exists()
}

fn is_wayland() -> bool {
    match env::var("GDK_BACKEND") {
        Ok(backend) => backend.starts_with("wayland"),
        Err(_) => env::var_os("WAYLAND_DISPLAY").is_some(),
    }
}

fn read() -> String {
    let file = STATE.get().map(fs::read_to_string);
    file.and_then(Result::ok).unwrap_or_default()
}

/// Un état perdu coûte au pire un essai de plus : il ne doit pas empêcher de démarrer.
fn write(state: &str) {
    if let Some(file) = STATE.get() {
        let _ = files::write_private(file, state.as_bytes());
    }
}

/// Niveau à essayer d'après l'état laissé par le démarrage précédent.
fn next_level(state: &str) -> usize {
    let mut parts = state.split_whitespace();
    let level = parts
        .next()
        .and_then(|level| level.parse().ok())
        .unwrap_or(0);
    match parts.next() {
        None | Some("ok") => level,
        // Une autre instance est en train de démarrer : ce n'est pas un échec.
        Some(pid) if Path::new("/proc").join(pid).exists() => level,
        Some(_) => level + 1,
    }
}

/// Dernier niveau confirmé : celui d'avant si le démarrage précédent n'a pas abouti.
fn confirmed_level(state: &str) -> usize {
    pending(state).unwrap_or_else(|| next_level(state))
}

/// Niveau d'avant, si l'état est encore « en cours ».
fn pending(state: &str) -> Option<usize> {
    state.split_whitespace().nth(2)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    #[test]
    fn follows_documented_workarounds() {
        assert_eq!(advised(false, true, 0), 0);
        assert_eq!(advised(true, true, 0), 1);
        assert_eq!(advised(true, false, 0), 2);
    }

    #[test]
    fn failed_start_raises_the_level() {
        assert_eq!(next_level(""), 0);
        assert_eq!(next_level("0 ok"), 0);
        assert_eq!(next_level("2 ok"), 2);
        assert_eq!(next_level(&format!("0 {} 0", std::process::id())), 0);
        assert_eq!(next_level("0 999999999 0"), 1);
        assert_eq!(advised(false, true, 1), 2); // la variable NVIDIA ne servirait à rien ici
        assert_eq!(advised(true, true, next_level("3 999999999 2")), 3);
    }

    #[test]
    fn a_requested_close_during_startup_keeps_the_previous_level() {
        assert_eq!(pending("2 1234 0"), Some(0));
        assert_eq!(pending("2 ok"), None); // première image déjà confirmée
        assert_eq!(confirmed_level("2 ok"), 2);
        assert_eq!(confirmed_level("2 999999999 0"), 0);
    }

    #[test]
    fn the_user_can_force_a_level_without_the_interface() {
        let forced = |args: &[&str]| forced(args.iter().map(OsString::from));
        assert_eq!(forced(&["iamapi", "--rendu", "2"]), Some(2));
        assert_eq!(forced(&["iamapi", "--rendu", "7"]), None);
        assert_eq!(forced(&["iamapi", "--rendu"]), None);
        assert_eq!(forced(&["iamapi"]), None);
    }

    #[test]
    fn an_argument_that_is_not_text_is_ignored() {
        let broken = || OsString::from_vec(vec![0xff]);
        let args = |list: Vec<OsString>| forced(list.into_iter());
        assert_eq!(args(vec![broken()]), None);
        assert_eq!(args(vec!["--rendu".into(), broken()]), None);
        assert_eq!(args(vec![broken(), "--rendu".into(), "1".into()]), Some(1));
    }
}
