//! Schéma `response:` et fenêtre d'aperçu d'une page reçue d'un serveur (docs/06, section 10).
//!
//! L'aperçu a sa propre webview, sans commande, sans script et sans mémoire. Un cadre dans la fenêtre principale ne
//! suffirait pas : `preconnect` en sort malgré la CSP, et un tableau géant la gèlerait.

use crate::api::ResponseId;
use crate::shell::{Shell, hold};
use crate::window::DEAD_PROXY;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::webview::{NewWindowResponse, WebviewWindowBuilder};
use tauri::{AppHandle, Manager, UriSchemeContext, UriSchemeResponder, Url, WebviewUrl, Wry};
use tauri::{async_runtime, http};

pub const LABEL: &str = "preview";
/// Dossier de sa webview, effacé au démarrage.
pub const FOLDER: &str = "apercu";
const SCHEME: &str = "response";

/// Pas même les images de la page (`data:`) : 350 Ko peuvent en décrire une de 64 millions de points, soit 750 Mo.
const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/// Une ouverture à la fois : un double clic en demande deux.
static OPENING: Mutex<()> = Mutex::new(());

/// Temps laissé à l'aperçu précédent pour disparaître.
const PATIENCE: Duration = Duration::from_secs(5);

/// Lu sur un fil de travail : une image a jusqu'à 10 Mo.
pub fn serve(
    context: UriSchemeContext<'_, Wry>,
    request: http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let shell = Arc::clone(&context.app_handle().state::<Arc<Shell>>());
    let webview = context.webview_label().to_owned();
    async_runtime::spawn_blocking(move || {
        let served = shell.served(&webview, request.uri().path());
        responder.respond(answer(served));
    });
}

pub fn answer(served: Option<(&'static str, Vec<u8>)>) -> http::Response<Vec<u8>> {
    let mut answer = http::Response::new(Vec::new());
    let Some((kind, content)) = served else {
        *answer.status_mut() = http::StatusCode::NOT_FOUND;
        return answer;
    };
    let headers = answer.headers_mut();
    for (name, value) in [
        ("content-type", kind),
        ("content-security-policy", POLICY),
        ("x-content-type-options", "nosniff"),
        ("cache-control", "no-store"),
    ] {
        headers.insert(name, http::HeaderValue::from_static(value));
    }
    *answer.body_mut() = content;
    answer
}

/// Adresse de cette page, telle que la webview la nomme : Windows ne connaît que `http`.
fn address(response: &ResponseId) -> tauri::Result<Url> {
    let origin = match cfg!(windows) {
        true => format!("http://{SCHEME}.localhost"),
        false => format!("{SCHEME}://localhost"),
    };
    Url::parse(&format!("{origin}/html/{}", response.0)).map_err(tauri::Error::InvalidUrl)
}

/// Remplace l'aperçu déjà ouvert : une page qui l'a figé ne pourrait plus céder la place. À appeler hors du fil principal.
pub fn open(app: &AppHandle, response: &ResponseId, title: &str) -> tauri::Result<()> {
    let _opening = hold(&OPENING);
    if let Some(former) = app.get_webview_window(LABEL) {
        former.destroy()?;
    }
    let deadline = Instant::now() + PATIENCE;
    while app.get_webview_window(LABEL).is_some() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    let page = address(response)?;
    let own = page.clone();
    let folder = app.state::<Arc<Shell>>().data.join(FOLDER);
    // Refusée par `on_navigation` : elle ne sert qu'à créer la webview. Un réglage posé ensuite, comme ce menu sous Windows,
    // ne vaut qu'à partir de la page suivante.
    let nothing = Url::parse("about:blank").map_err(tauri::Error::InvalidUrl)?;
    let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(nothing))
        .title(title)
        .inner_size(1000.0, 720.0)
        .data_directory(folder)
        // Sous Linux, WebKit laisse un processus de 11 Mo derrière chaque session éphémère. Sans script ni réseau, rien n'entre
        // dans ce dossier, qui n'est qu'à elle.
        .incognito(cfg!(windows))
        .disable_javascript()
        .devtools(false)
        .general_autofill_enabled(false)
        .proxy_url(Url::parse(DEAD_PROXY).map_err(tauri::Error::InvalidUrl)?)
        .on_navigation(move |url| *url == own)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false);
    #[cfg(windows)]
    let builder = builder
        .additional_browser_args(crate::window::ISOLATION)
        .browser_accelerator_keys(false);
    #[cfg(windows)]
    without_menu(app)?;
    let window = builder.build()?;
    #[cfg(target_os = "linux")]
    without_menu(&window)?;
    window.navigate(page)
}

/// Le menu de WebView2 sait enregistrer et imprimer la page. Ce greffon n'agit que sur les webviews créées après lui : celle de
/// l'application garde le sien, qui sert dans ses champs.
#[cfg(windows)]
fn without_menu(app: &AppHandle) -> tauri::Result<()> {
    use tauri_plugin_prevent_default::{Builder, PlatformOptions};
    let menu = PlatformOptions::new().default_context_menus(false);
    // Sans son script, inutile ici.
    app.plugin(Builder::new().platform(menu).build_with_manual_injection())
}

/// Le menu de WebKit propose d'ouvrir ou d'enregistrer un lien. Ces gestes sont refusés, mais il n'a rien à offrir ici.
#[cfg(target_os = "linux")]
fn without_menu(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use gtk::glib::Propagation;
    use gtk::prelude::WidgetExt;
    window.with_webview(|webview| {
        let webview = webview.inner();
        webview.connect_button_press_event(|_, press| match press.button() {
            gtk::gdk::BUTTON_SECONDARY => Propagation::Stop,
            _ => Propagation::Proceed,
        });
        webview.connect_popup_menu(|_| true);
    })
}
