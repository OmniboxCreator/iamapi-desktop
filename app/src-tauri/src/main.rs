//! Coquille de l'application : son dossier de données, sa fenêtre, ses commandes (docs/06-interface.md).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod address;
mod agreements;
mod api;
mod certificates;
mod collections;
mod commands;
mod curl;
mod data;
mod db;
mod document;
mod documents;
mod fields;
mod flights;
mod gestures;
mod given;
mod host;
mod identity;
mod imports;
mod jars;
mod kept;
#[path = "../../../cli/src/launch.rs"]
mod launch;
mod page;
mod preview;
mod reading;
#[cfg(target_os = "linux")]
mod rendering;
mod renewed;
mod response;
mod routes;
mod safe;
mod sandbox;
mod secrets;
mod sending;
mod series;
mod shell;
mod shown;
#[cfg(test)]
mod tests;
mod tokens;
#[cfg(essai)]
mod trial;
mod trust;
mod updates;
mod values;
mod variables;
mod watching;
mod window;
mod writes;

use data::{DataDir, Refused};
use db::Unusable;
#[cfg(target_os = "linux")]
use gtk::prelude::DialogExt;
use iamapi_core::i18n::{self, Lang};
use shell::{Ground, Shell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{panic, process, thread};
use tauri::{Manager, RunEvent, WindowEvent};

fn main() -> Result<(), tauri::Error> {
    // Avant tout le reste : l'enfant qui joue les scripts est ce même exécutable, sans données, ni fenêtre, ni rendu à essayer.
    iamapi_core::script::serve_if_child();
    let Some(ground) = prepare() else {
        return Ok(());
    };
    let dir = ground.data.path().to_owned();
    let data = dir.clone();
    let built = tauri::Builder::default()
        .setup(move |app| {
            // Tauri n'en ferait qu'une panique.
            if let Err(error) = window::open(app, ground) {
                give_up(&data, &*error);
            }
            Ok(())
        })
        .invoke_handler(commands::handler())
        .register_asynchronous_uri_scheme_protocol("response", sandbox::serve)
        .build(tauri::generate_context!());
    let app = match built {
        Ok(app) => app,
        Err(error) => give_up(&dir, &error),
    };
    app.run(|app, event| match event {
        // L'aperçu se ferme et prend le focus sans que l'application s'en mêle.
        RunEvent::WindowEvent { label, event, .. } if label == window::LABEL => match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                window::close(app);
            }
            WindowEvent::Focused(true) => app.state::<Arc<Shell>>().reread_all(),
            _ => {}
        },
        // Fermer pendant le démarrage n'est pas un échec de rendu.
        #[cfg(target_os = "linux")]
        RunEvent::ExitRequested { .. } => rendering::closed(),
        _ => {}
    });
    Ok(())
}

/// Ouvre les données avant toute fenêtre : un refus se dit alors dans une boîte du système. `None` : renoncer.
fn prepare() -> Option<Ground> {
    let Some(dir) = data::find() else {
        notice("ui.data_refused", Path::new(""));
        return None;
    };
    let data = match DataDir::open(&dir) {
        Ok(data) => data,
        Err(Refused::Busy) => {
            notice("ui.already_open", &dir);
            return None;
        }
        Err(Refused::Unusable) => {
            notice("ui.data_refused", &dir);
            return None;
        }
    };
    tell_panics(dir.clone());
    // Remplace le processus : le verrou se relâche, et se reprend au tour suivant.
    #[cfg(target_os = "linux")]
    rendering::apply(&dir);
    match Ground::open(data) {
        Ok(ground) => Some(ground),
        Err(Unusable::Newer) => {
            notice("ui.data_newer", &dir);
            None
        }
        Err(_) => {
            notice("ui.data_refused", &dir);
            None
        }
    }
}

/// Sans fenêtre, il n'y a plus d'application : le dire, et partir.
fn give_up(dir: &Path, error: &dyn std::error::Error) -> ! {
    data::journal(dir, &format!("fenêtre : {error}"));
    notice("ui.window_refused", dir);
    process::exit(1)
}

/// Une panique du fil principal arrête l'application. Sous Windows, rien ne le montrerait. Le journal dit où, pas quoi : son
/// message peut citer une donnée.
fn tell_panics(dir: PathBuf) {
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        let place = panic.location().map(ToString::to_string);
        data::journal(&dir, &format!("panique : {}", place.unwrap_or_default()));
        usual(panic);
        if cfg!(windows) && thread::current().name() == Some("main") {
            notice("ui.stopped", &dir);
        }
    }));
}

fn notice(key: &str, dir: &Path) {
    let params = BTreeMap::from([("path", dir.display().to_string())]);
    let text = i18n::text(Lang::system(), key, &params).unwrap_or_else(|| key.to_owned());
    // Une fois GTK ouvert ici, `rfd` attendrait sans fin : il l'emploie depuis un autre fil.
    #[cfg(target_os = "linux")]
    if gtk::is_initialized_main_thread() {
        window::question(
            None,
            gtk::MessageType::Error,
            &text,
            gtk::ButtonsType::Close,
        )
        .run();
        return;
    }
    let dialog = rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error);
    dialog.set_title("IamApi").set_description(text).show();
}
