//! Ouvrir une adresse dans le navigateur du système. Partagé avec l'application (`app/src-tauri/src/main.rs`).

use std::process::Stdio;

/// Peut porter la phrase de passe du coffre.
pub const PASSPHRASE: &str = "IAMAPI_PASSPHRASE";

/// `false` : rien n'a pu s'ouvrir. Ne rend la main qu'une fois le programme fini, et n'en essaie pas d'autre si l'accord
/// n'est plus attendu.
///
/// L'adresse vient d'une collection, peut-être hostile. `core` ne donne ici que du `http` ou du `https`, et aucun
/// interpréteur de commandes ne la relit. Le paquet `open` la confie à `ShellExecuteExW` sous Windows, grâce à l'option
/// `shellexecute-on-windows`, et en un seul argument à `xdg-open` sous Linux, sinon à `gio` ou `kde-open`.
///
/// Ce que `ShellExecuteExW` lance reçoit tout notre environnement. Quand la phrase de passe s'y trouve, c'est donc
/// PowerShell qui ouvre l'adresse, lue dans une variable et jamais comme du code ; de même sous WSL.
pub fn launch(address: &str, is_awaited: impl Fn() -> bool) -> bool {
    if cfg!(windows) && std::env::var_os(PASSPHRASE).is_none() {
        return open::that_detached(address).is_ok();
    }
    for mut command in open::commands(address) {
        // Le navigateur la garderait bien après nous, et la donnerait à chaque programme qu'il lance.
        command.env_remove(PASSPHRASE);
        command.stdin(Stdio::null());
        command.stdout(Stdio::null()).stderr(Stdio::null());
        // Ctrl+C, tapé dans ce terminal, n'arrête que la commande.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let Ok(mut child) = command.spawn() else {
            continue;
        };
        // Son code de sortie n'annonce pas un échec.
        if command.get_program() == "explorer.exe" {
            return true;
        }
        let has_opened = child.wait().is_ok_and(|status| status.success());
        // Sous Windows, le refus de PowerShell est celui du système : `explorer.exe`, qui ne sert que si PowerShell est
        // interdit, demanderait la même chose sans pouvoir dire que rien ne s'ouvre.
        if has_opened || cfg!(windows) || !is_awaited() {
            return has_opened;
        }
    }
    false
}
