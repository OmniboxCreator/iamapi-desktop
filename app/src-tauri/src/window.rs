//! La fenêtre principale, et les services du système qui lui sont attachés.

use crate::api::{ResponseId, Settings, Theme};
use crate::data::journal;
use crate::host::Host;
use crate::launch;
use crate::sandbox;
use crate::shell::{Ground, Shell};
#[cfg(target_os = "linux")]
use gtk::{ResponseType, prelude::*};
use iamapi_core::vault::{KeyStore, SystemKeyring};
use iamapi_core::{files, store};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;
use tauri::utils::config::WindowConfig;
use tauri::webview::{NewWindowResponse, WebviewWindowBuilder};
use tauri::{App, AppHandle, Manager, PhysicalPosition, PhysicalSize, Url, WebviewWindow};

pub const LABEL: &str = "main";

/// Adresse morte : l'application n'a rien à charger, la webview ne doit donc rien pouvoir joindre.
pub const DEAD_PROXY: &str = "http://127.0.0.1:9";

/// Essayées dans `spikes/windows`. Le premier groupe est celui que Tauri pose lui-même : le remplacer sans le
/// reprendre rouvrirait SmartScreen et les fenêtres de WebView2.
#[cfg(windows)]
pub const ISOLATION: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --proxy-server=http://127.0.0.1:9 --proxy-bypass-list=<-loopback> \
    --host-resolver-rules=\"MAP * ~NOTFOUND\" \
    --webrtc-ip-handling-policy=disable_non_proxied_udp --disable-background-networking \
    --disable-component-update --disable-domain-reliability --no-pings";

/// Rien de ce que montre l'interface ne change les objets dont elle se sert. Pas le réglage de Tauri, qui vaut pour toutes les fenêtres :
/// il casserait celle des pages de scripts, où Handlebars et bien des bibliothèques redéfinissent `toString`.
const FROZEN: &str = "Object.freeze(Object.prototype)";

/// Temps laissé à la webview pour confier ses dernières frappes. Au-delà, l'utilisateur choisit.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// Essais de création de la webview, et attente entre deux.
const ATTEMPTS: u32 = 10;
const PAUSE: Duration = Duration::from_millis(500);

/// Clé de SQLite.
const PLACE: &str = "window";

/// Partie de la barre de titre qui doit rester à l'écran pour qu'on puisse la saisir.
const GRIP: (i32, i32) = (120, 30);

/// Place de la fenêtre à la dernière fermeture, en pixels de l'écran.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

/// Écran : son coin et sa taille.
pub type Screen = (PhysicalPosition<i32>, PhysicalSize<u32>);

impl Place {
    /// Même place si sa barre de titre se voit encore. Un écran débranché ou réduit ne doit pas la cacher : elle revient
    /// alors au milieu du premier, sans le dépasser.
    pub fn on(self, screens: &[Screen]) -> Self {
        let is_seen = |(corner, size): &Screen| {
            let covered = |start: i32, length: u32, from: i32, span: u32| {
                let end = (start + length as i32).min(from + span as i32);
                end - start.max(from)
            };
            covered(self.x, self.width, corner.x, size.width) >= GRIP.0
                && self.y >= corner.y
                && self.y + GRIP.1 <= corner.y + size.height as i32
        };
        let Some((corner, size)) = screens.first().filter(|_| !screens.iter().any(is_seen)) else {
            return self;
        };
        let (width, height) = (self.width.min(size.width), self.height.min(size.height));
        Self {
            x: corner.x + ((size.width - width) / 2) as i32,
            y: corner.y + ((size.height - height) / 2) as i32,
            width,
            height,
            ..self
        }
    }
}

/// Ouvre la fenêtre, puis confie l'application aux commandes.
pub fn open(app: &mut App, ground: Ground) -> Result<(), Box<dyn std::error::Error>> {
    let config = app.config().app.windows.first().cloned();
    let config = config.ok_or("aucune fenêtre dans tauri.conf.json")?;
    let (settings, place) = (ground.settings.clone(), ground.note::<Place>(PLACE));
    let (data, webview) = (ground.data.path().to_owned(), ground.data.join("webview"));
    files::create_private_dir(&webview)?;
    // Une image de la mémoire du navigateur, frappes comprises : ne pas la laisser traîner, ni partir plus tard.
    #[cfg(windows)]
    let _ = std::fs::remove_dir_all(webview.join("EBWebView/Crashpad"));
    // Avant la fenêtre : la page appelle `start` dès qu'elle est chargée.
    let host = Window {
        app: app.handle().clone(),
    };
    let keys = || -> Box<dyn KeyStore> { Box::<SystemKeyring>::default() };
    app.manage(Shell::new(ground, Box::new(host), Box::new(keys)));
    let window = built(app.handle(), &config, &settings, &webview)?;
    // Une place perdue ou un zoom refusé n'empêchent pas de travailler.
    if let Err(error) = put_back(&window, &settings, place) {
        journal(&data, &format!("place de la fenêtre : {error}"));
    }
    window.show()?;
    #[cfg(essai)]
    crate::trial::watch(app.handle().clone(), Arc::clone(&app.state::<Arc<Shell>>()));
    Ok(())
}

/// Juste après un arrêt brutal, les processus de l'ancienne webview peuvent encore tenir son dossier : l'attendre vaut mieux
/// que renoncer.
fn built(
    app: &AppHandle,
    config: &WindowConfig,
    settings: &Settings,
    webview: &Path,
) -> tauri::Result<WebviewWindow> {
    let mut left = ATTEMPTS;
    loop {
        left -= 1;
        match build(app, config, settings, webview) {
            Err(_) if left > 0 => thread::sleep(PAUSE),
            built => return built,
        }
    }
}

fn build(
    app: &AppHandle,
    config: &WindowConfig,
    settings: &Settings,
    webview: &Path,
) -> tauri::Result<WebviewWindow> {
    let builder = WebviewWindowBuilder::from_config(app, config)?
        .visible(false)
        .initialization_script(FROZEN)
        .theme(theme(settings))
        // Sinon elle en crée un dans le profil. L'interface n'y garde rien.
        .data_directory(webview.to_owned())
        .proxy_url(Url::parse(DEAD_PROXY).map_err(tauri::Error::InvalidUrl)?)
        // WebView2 garderait sinon ce qui se tape dans tout champ qui ne s'en défend pas (`autocomplete`).
        .general_autofill_enabled(false)
        .on_navigation(is_own_page)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false);
    #[cfg(windows)]
    let builder = builder
        .additional_browser_args(ISOLATION)
        .browser_accelerator_keys(false)
        .disable_drag_drop_handler();
    #[cfg(essai)]
    let builder = builder.initialization_script(crate::trial::PULSE);
    // Le faux cœur ne peut pas appeler `app_ready`.
    #[cfg(all(demo, target_os = "linux"))]
    let builder = builder.on_page_load(|_, _| crate::rendering::confirm());
    builder.build()
}

fn put_back(
    window: &WebviewWindow,
    settings: &Settings,
    place: Option<Place>,
) -> tauri::Result<()> {
    window.set_zoom(f64::from(settings.zoom) / 100.0)?;
    let Some(place) = place else { return Ok(()) };
    let screens = window.available_monitors()?;
    let screens = screens
        .iter()
        .map(|screen| (*screen.position(), *screen.size()));
    let place = place.on(&screens.collect::<Vec<_>>());
    window.set_size(PhysicalSize::new(place.width, place.height))?;
    window.set_position(PhysicalPosition::new(place.x, place.y))?;
    if place.maximized {
        window.maximize()?;
    }
    Ok(())
}

/// Seule adresse que Tauri donne à l'application sur ce système. Même nom d'hôte, un autre port ou un autre schéma est
/// une autre page.
pub fn is_own_page(url: &Url) -> bool {
    let (scheme, host) = match cfg!(windows) {
        true => ("http", "tauri.localhost"),
        false => ("tauri", "localhost"),
    };
    (url.scheme(), url.host_str(), url.port()) == (scheme, Some(host), None)
}

/// `None` : celui du système.
fn theme(settings: &Settings) -> Option<tauri::Theme> {
    match settings.theme {
        Theme::Dark => Some(tauri::Theme::Dark),
        Theme::Light => Some(tauri::Theme::Light),
        Theme::System => None,
    }
}

static IS_CLOSING: AtomicBool = AtomicBool::new(false);

/// Fermeture demandée. Sur un autre fil : un dialogue et la webview ont besoin du fil principal.
pub fn close(app: &AppHandle) {
    if IS_CLOSING.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        let shell = Arc::clone(&app.state::<Arc<Shell>>());
        if let Some(place) = app
            .get_webview_window(LABEL)
            .and_then(|window| place(&window, &shell))
        {
            shell.set_note(PLACE, &place);
        }
        let has_confided = shell.close(LAST_WORDS);
        if !shell.may_quit(has_confided) {
            IS_CLOSING.store(false, Ordering::Release);
            return;
        }
        app.exit(0);
    });
}

/// Réduite, une fenêtre n'a pas de place. Agrandie, elle garde celle d'avant pour quand elle ne le sera plus.
fn place(window: &WebviewWindow, shell: &Shell) -> Option<Place> {
    if window.is_minimized().unwrap_or(true) {
        return None;
    }
    let (corner, size) = (window.outer_position().ok()?, window.inner_size().ok()?);
    let now = Place {
        x: corner.x,
        y: corner.y,
        width: size.width,
        height: size.height,
        maximized: window.is_maximized().ok()?,
    };
    if !now.maximized {
        return Some(now);
    }
    let before = shell.db.note::<Place>(PLACE).ok().flatten();
    let place = before.unwrap_or(now);
    Some(Place {
        maximized: true,
        ..place
    })
}

/// Propose un texte aux autres programmes. Sensible, il porte la marque que respectent les gestionnaires d'historique
/// (Klipper, GPaste, CopyQ…).
#[cfg(target_os = "linux")]
fn offer(text: String, sensitive: bool) -> bool {
    use gtk::{TargetEntry, TargetFlags, gdk};
    const TEXT: u32 = 0;
    const HINT: u32 = 1;
    let target = |name: &str, info| TargetEntry::new(name, TargetFlags::empty(), info);
    let mut targets: Vec<_> = ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain"]
        .map(|name| target(name, TEXT))
        .into();
    if sensitive {
        targets.push(target("x-kde-passwordManagerHint", HINT));
    }
    let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
    // Servi sur le fil des fenêtres : `set_text` recopierait ce texte deux fois de plus.
    clipboard.set_with_data(&targets, move |_, data, info| match info {
        HINT => data.set(&data.target(), 8, b"secret"),
        _ => data.set(&data.target(), 8, text.as_bytes()),
    })
}

/// Boîte du système, pas encore montrée. À créer sur le fil principal.
#[cfg(target_os = "linux")]
pub fn question(
    parent: Option<&gtk::ApplicationWindow>,
    kind: gtk::MessageType,
    text: &str,
    buttons: gtk::ButtonsType,
) -> gtk::MessageDialog {
    let dialog = gtk::MessageDialog::new(parent, gtk::DialogFlags::MODAL, kind, buttons, text);
    dialog.set_title("IamApi");
    dialog
}

struct Window {
    app: AppHandle,
}

impl Window {
    /// Un dialogue se crée sur le fil principal, et sa réponse s'attend sur un autre.
    fn ask<T: Send + 'static, A: Future<Output = T> + Send + 'static>(
        &self,
        dialog: impl FnOnce(Option<&WebviewWindow>) -> A + Send + 'static,
    ) -> Option<T> {
        let (answer, answered) = mpsc::sync_channel(1);
        let app = self.app.clone();
        let started = self.app.run_on_main_thread(move || {
            let asked = dialog(app.get_webview_window(LABEL).as_ref());
            thread::spawn(move || answer.send(tauri::async_runtime::block_on(asked)));
        });
        started.ok()?;
        answered.recv().ok()
    }
}

/// Dialogue de fichiers, attaché à la fenêtre.
fn file_dialog(title: String, window: Option<&WebviewWindow>) -> rfd::AsyncFileDialog {
    let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
    // GTK s'ouvre sinon sur « Récents », où aucun dossier ne peut être choisi. Windows reprend le dernier lieu.
    #[cfg(target_os = "linux")]
    if let Some(home) = std::env::home_dir() {
        dialog = dialog.set_directory(home);
    }
    if let Some(window) = window {
        dialog = dialog.set_parent(window);
    }
    dialog
}

impl Host for Window {
    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        let title = title.to_owned();
        let picked = self.ask(|window| file_dialog(title, window).pick_folder());
        picked.flatten().map(|folder| folder.path().to_owned())
    }

    fn pick_file(&self, title: &str) -> Option<PathBuf> {
        let title = title.to_owned();
        let picked = self.ask(|window| {
            let dialog = file_dialog(title, window);
            dialog.add_filter("JSON", &["json"]).pick_file()
        });
        picked.flatten().map(|file| file.path().to_owned())
    }

    fn save_as(&self, title: &str, name: &str) -> Option<PathBuf> {
        let (title, name) = (title.to_owned(), name.to_owned());
        let picked = self.ask(|window| file_dialog(title, window).set_file_name(name).save_file());
        picked.flatten().map(|file| file.path().to_owned())
    }

    fn preview(&self, response: &ResponseId, title: &str, is_made: bool) -> bool {
        let opened = sandbox::open(&self.app, response, title, is_made);
        if let Err(error) = &opened {
            self.app
                .state::<Arc<Shell>>()
                .log(&format!("aperçu : {error}"));
        }
        opened.is_ok()
    }

    fn raise_page(&self) {
        if let Some(page) = self.app.get_webview_window(sandbox::MADE) {
            // Restée derrière, elle est ouverte quand même.
            let _ = page.set_focus();
        }
    }

    fn pick_files(&self, title: &str, many: bool) -> Vec<PathBuf> {
        let title = title.to_owned();
        let picked = self.ask(move |window| {
            let dialog = file_dialog(title, window);
            async move {
                match many {
                    true => dialog.pick_files().await,
                    false => dialog.pick_file().await.map(|file| vec![file]),
                }
            }
        });
        let files = picked.flatten().unwrap_or_default().into_iter();
        files.map(|file| file.path().to_owned()).collect()
    }

    fn browse(&self, address: &str) {
        let address = address.to_owned();
        // Un programme peut chercher longtemps avant de renoncer, ou attendre que le navigateur se ferme.
        thread::spawn(move || launch::launch(&address, || true));
    }

    /// Notre propre boîte : celle de `rfd` présélectionne « oui », et rend la même réponse pour ses deux boutons.
    #[cfg(target_os = "linux")]
    fn confirm(&self, text: &str, yes: &str, no: &str) -> bool {
        let [text, yes, no] = [text, yes, no].map(str::to_owned);
        let (answer, answered) = mpsc::channel();
        let app = self.app.clone();
        let asked = self.app.run_on_main_thread(move || {
            let window = app.get_webview_window(LABEL);
            let parent = window.and_then(|window| window.gtk_window().ok());
            let (kind, none) = (gtk::MessageType::Warning, gtk::ButtonsType::None);
            let dialog = question(parent.as_ref(), kind, &text, none);
            dialog.add_button(&no, ResponseType::Cancel);
            dialog.add_button(&yes, ResponseType::Accept);
            dialog.set_default_response(ResponseType::Cancel);
            dialog.connect_response(move |dialog, chosen| {
                let _ = answer.send(chosen == ResponseType::Accept);
                // Échap la ferme déjà.
                if chosen != ResponseType::DeleteEvent {
                    dialog.close();
                }
            });
            dialog.show_all();
        });
        asked.is_ok() && answered.recv().unwrap_or(false)
    }

    #[cfg(windows)]
    fn confirm(&self, text: &str, yes: &str, no: &str) -> bool {
        let [text, accepted, no] = [text, yes, no].map(str::to_owned);
        let yes = accepted.clone();
        let answer = self.ask(|window| {
            // Entrée choisit le premier bouton, Échap aucun des deux : c'est « non » dans les deux cas.
            let buttons = rfd::MessageButtons::OkCancelCustom(no, yes);
            let mut dialog = rfd::AsyncMessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("IamApi")
                .set_description(text)
                .set_buttons(buttons);
            if let Some(window) = window {
                dialog = dialog.set_parent(window);
            }
            dialog.show()
        });
        matches!(answer, Some(rfd::MessageDialogResult::Custom(chosen)) if chosen == accepted)
    }

    fn trash(&self, place: &Path) -> io::Result<()> {
        store::to_trash(place)
    }

    #[cfg(windows)]
    fn copy(&self, text: &str, sensitive: bool) -> bool {
        use arboard::SetExtWindows;
        let Ok(mut clipboard) = arboard::Clipboard::new() else {
            return false;
        };
        let copy = clipboard.set().exclude_from_cloud();
        let copy = match sensitive {
            true => copy.exclude_from_history(),
            false => copy,
        };
        copy.text(text).is_ok()
    }

    #[cfg(target_os = "linux")]
    fn copy(&self, text: &str, sensitive: bool) -> bool {
        let text = text.to_owned();
        let copied = self.ask(move |_| std::future::ready(offer(text, sensitive)));
        copied.unwrap_or(false)
    }

    fn dress(&self, settings: &Settings) {
        if let Some(window) = self.app.get_webview_window(LABEL) {
            // Une barre de titre de l'autre couleur n'empêche rien.
            let _ = window.set_theme(theme(settings));
            let _ = window.set_zoom(f64::from(settings.zoom) / 100.0);
        }
    }

    fn painted(&self) {
        #[cfg(target_os = "linux")]
        crate::rendering::confirm();
    }
}
