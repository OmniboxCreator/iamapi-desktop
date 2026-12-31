//! Schéma `response:` et fenêtre d'aperçu d'une page reçue d'un serveur (docs/06, section 10).
//!
//! L'aperçu a sa propre webview, sans commande, sans script et sans mémoire. Un cadre dans la fenêtre principale ne
//! suffirait pas : `preconnect` en sort malgré la CSP, et un tableau géant la gèlerait.
//!
//! La page que des scripts ont préparée ([`crate::page`]) a la sienne, où ses propres scripts jouent. Aucune commande n'y est permise, et
//! rien n'en sort que par ce schéma : [`crate::shell::Shell::served`] demande alors l'accord de l'utilisateur.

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
/// Celle des pages préparées par des scripts.
pub const MADE: &str = "page";
/// Dossier de sa webview, effacé au démarrage.
pub const FOLDER: &str = "apercu";
const SCHEME: &str = "response";

/// Pas même les images de la page (`data:`) : 350 Ko peuvent en décrire une de 64 millions de points, soit 750 Mo.
const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/// Ses scripts, eux, jouent, et beaucoup de bibliothèques évaluent du texte. Son origine est opaque, et son proxy est mort.
const MADE_POLICY: &str = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' response: http://response.localhost; \
    style-src 'unsafe-inline' response: http://response.localhost; img-src data: blob: response: http://response.localhost; \
    font-src data: response: http://response.localhost; form-action 'none'; base-uri 'none'; webrtc 'block'; sandbox allow-scripts";

/// Avant tout script de la page, et dans chaque cadre qu'elle ouvrirait : la connexion directe chercherait un nom hors du proxy. Le pont vers
/// l'application, lui, ne se retire pas sous Linux : aucune commande n'y est permise, et rien n'y attend (voir `commands::start`).
const SEALED: &str = "for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection']) \
    try { Object.defineProperty(window, name, { value: undefined }) } catch {}";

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
        responder.respond(answer(served, webview == MADE));
    });
}

pub fn answer(served: Option<(&'static str, Vec<u8>)>, is_made: bool) -> http::Response<Vec<u8>> {
    let mut answer = http::Response::new(Vec::new());
    let Some((kind, content)) = served else {
        *answer.status_mut() = http::StatusCode::NOT_FOUND;
        return answer;
    };
    let headers = answer.headers_mut();
    for (name, value) in [
        ("content-type", kind),
        (
            "content-security-policy",
            if is_made { MADE_POLICY } else { POLICY },
        ),
        ("x-content-type-options", "nosniff"),
        ("cache-control", "no-store"),
    ] {
        headers.insert(name, http::HeaderValue::from_static(value));
    }
    if is_made {
        // Son origine est opaque : une police, ou une bibliothèque à l'empreinte écrite (`integrity`), ne se lirait pas sans lui.
        let anyone = http::HeaderValue::from_static("*");
        headers.insert("access-control-allow-origin", anyone);
    }
    *answer.body_mut() = content;
    answer
}

/// Début de l'adresse de ce que rend [`crate::shell::Shell::served`], telle que la webview la nomme : Windows ne connaît que `http`.
pub fn address(what: &str, id: &str) -> String {
    let origin = match cfg!(windows) {
        true => format!("http://{SCHEME}.localhost"),
        false => format!("{SCHEME}://localhost"),
    };
    format!("{origin}/{what}/{id}")
}

/// Remplace l'aperçu déjà ouvert : une page qui l'a figé ne pourrait plus céder la place. À appeler hors du fil principal.
pub fn open(
    app: &AppHandle,
    response: &ResponseId,
    title: &str,
    is_made: bool,
) -> tauri::Result<()> {
    let _opening = hold(&OPENING);
    let (label, what) = if is_made {
        (MADE, MADE)
    } else {
        (LABEL, "html")
    };
    if let Some(former) = app.get_webview_window(label) {
        former.destroy()?;
    }
    let deadline = Instant::now() + PATIENCE;
    while app.get_webview_window(label).is_some() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    let page = Url::parse(&address(what, &response.0)).map_err(tauri::Error::InvalidUrl)?;
    let own = page.clone();
    let folder = app.state::<Arc<Shell>>().data.join(FOLDER);
    // Refusée par `on_navigation` : elle ne sert qu'à créer la webview. Un réglage posé ensuite, comme ce menu sous Windows,
    // ne vaut qu'à partir de la page suivante.
    let nothing = Url::parse("about:blank").map_err(tauri::Error::InvalidUrl)?;
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(nothing))
        .title(title)
        .inner_size(1000.0, 720.0)
        .center()
        .prevent_overflow()
        .data_directory(folder)
        // Sous Linux, WebKit laisse un processus de 11 Mo derrière chaque session éphémère. Sans script ni réseau, rien n'entre
        // dans ce dossier, qui n'est qu'à elle.
        .incognito(cfg!(windows))
        .devtools(false)
        .general_autofill_enabled(false)
        .proxy_url(Url::parse(DEAD_PROXY).map_err(tauri::Error::InvalidUrl)?)
        .on_navigation(move |url| *url == own)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false);
    let builder = match is_made {
        true => builder.initialization_script_for_all_frames(SEALED),
        false => builder.disable_javascript(),
    };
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
