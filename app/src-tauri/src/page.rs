//! Page que les scripts d'un envoi ont préparée (`pm.visualizer`), dans sa propre fenêtre : ses scripts y jouent, sans commande ni réseau.
//!
//! Un fichier d'ailleurs, une bibliothèque de graphiques le plus souvent, passe par ici : la page connaît la réponse, donc son serveur est à
//! accepter comme pour les scripts eux-mêmes (D-SEC-07).

use crate::agreements::accepted;
use crate::api::*;
use crate::collections::Space;
use crate::kept::Kept;
use crate::shell::{Shell, hold};
use iamapi_core::net::origin_of;
use iamapi_core::request::Defaults;
use iamapi_core::script::{self, Incoming};
use iamapi_core::vault::Redactor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;
use url::Url;

/// Fichiers demandés en tout par une page ouverte : au-delà, elle ne fait plus que déranger.
const MAX_FILES: usize = 200;
/// Redirections suivies pour un fichier : `unpkg` en fait une ou deux.
const MAX_MOVES: usize = 5;

pub(crate) struct Page {
    made: script::Page,
    space: Arc<Space>,
    defaults: Defaults,
    files: AtomicUsize,
    /// Refusée une fois, plus aucune question n'est posée jusqu'à la prochaine ouverture : une page en ouvrirait autant qu'elle veut.
    is_refused: Mutex<bool>,
}

impl Page {
    /// `None` : un script l'a retirée. `redactor` connaît aussi ce que l'échange a révélé.
    pub fn new(
        made: &script::Page,
        redactor: &Redactor,
        space: &Arc<Space>,
        defaults: &Defaults,
    ) -> Option<Self> {
        let show = |text: &str| redactor.redact(text).into_owned();
        (!made.template.is_empty()).then(|| Self {
            made: made.clone().shown(&show),
            space: Arc::clone(space),
            // Chaque saut est un autre serveur à accepter : voir `page_file`.
            defaults: Defaults {
                follow_redirects: false,
                ..defaults.clone()
            },
            files: AtomicUsize::new(0),
            is_refused: Mutex::default(),
        })
    }
}

impl Shell {
    /// Sa fenêtre la demande ensuite par [`Shell::served`].
    pub fn response_open_page(&self, response: ResponseId) -> Result<(), Failure> {
        let kept = self.kept(&response)?;
        let page = kept.page.get();
        let page = page.ok_or_else(|| Failure::internal("aucune page préparée"))?;
        if self.granted(&page.space)?.is_none() {
            return Err(Failure::ui("ui.scripts.page_forgotten"));
        }
        page.files.store(0, Ordering::Relaxed);
        *hold(&page.is_refused) = false;
        match self
            .host
            .preview(&response, &self.say("ui.scripts.page"), true)
        {
            true => Ok(()),
            false => Err(Failure::ui("ui.preview_refused")),
        }
    }

    pub(crate) fn page(&self, response: &ResponseId, from: &str) -> Option<Vec<u8>> {
        let kept = self.kept(response).ok()?;
        Some(kept.page.get()?.made.document(from).into_bytes())
    }

    /// Fichier que cette page demande. Bloquant : peut attendre l'utilisateur, puis le serveur.
    pub(crate) fn page_file(
        &self,
        response: &ResponseId,
        address: &str,
    ) -> Option<(&'static str, Vec<u8>)> {
        let kept = self.kept(response).ok()?;
        let page = kept.page.get()?;
        // Compté avant d'attendre : chaque demande tient un fil, et ceux de l'application sont les mêmes.
        if page.files.fetch_add(1, Ordering::Relaxed) >= MAX_FILES {
            return None;
        }
        let mut url = Url::parse(address).ok()?;
        for _ in 0..=MAX_MOVES {
            let answer = self.fetch(&kept, page, &url)?;
            if !(300..400).contains(&answer.status) {
                let is_good = (200..300).contains(&answer.status);
                let kind = kind_of(&answer)?;
                return is_good.then(|| (kind, answer.into_bytes()));
            }
            url = url.join(header(&answer, "location")?).ok()?;
        }
        None
    }

    fn fetch(&self, kept: &Kept, page: &Page, url: &Url) -> Option<Incoming> {
        let server = origin_of(url.as_str())?;
        // Tiré d'un secret, il ne se montre ni ne se retient : on n'accepte pas ce qu'on ne voit pas.
        let is_seen = kept.redactor.redact(&server) == *server;
        let is_web = matches!(url.scheme(), "http" | "https");
        // L'accord des scripts retiré, leur page ne va plus rien chercher.
        let is_granted = matches!(self.granted(&page.space), Ok(Some(_)));
        if !is_web || !is_seen || !is_granted || !self.accepts(page, &server) {
            return None;
        }
        let request = script::Outgoing {
            method: "GET".to_owned(),
            url: url.to_string(),
            headers: Vec::new(),
            body: None,
            is_base64: false,
            timeout: None,
        };
        let resolved = request.resolve(&page.defaults).ok()?;
        let client = self.client().ok()?;
        let sent = Incoming::send(&client, &resolved, None, &|_| {});
        Handle::current().block_on(sent).ok()
    }

    /// Ce poste se demande aussi, à la différence d'un envoi de script : une page peut montrer ce qu'un serveur a écrit, balises comprises.
    fn accepts(&self, page: &Page, server: &str) -> bool {
        // Tenu pendant la question : les autres fichiers de cette page attendent sa réponse.
        let mut is_refused = hold(&page.is_refused);
        let inside = self.ready(&page.space);
        let is_known =
            inside.is_ok_and(|one| accepted(&one.choices.allowed_script_servers, server));
        if is_known || *is_refused {
            return is_known;
        }
        let question = "ui.scripts.page_question";
        let agreed = self.agree_script_server(&page.space, question, server);
        // La question a ramené la fenêtre de l'application devant : sans cela, la page s'ouvrirait cachée.
        self.host.raise_page();
        *is_refused = !agreed.unwrap_or(false);
        !*is_refused
    }
}

fn header<'a>(answer: &'a Incoming, wanted: &str) -> Option<&'a str> {
    let mut headers = answer.headers.iter();
    let found = headers.find(|(name, _)| name.eq_ignore_ascii_case(wanted));
    found.map(|(_, value)| &**value)
}

/// Type à redonner à la webview. `None` : une page n'a rien à en faire.
fn kind_of(answer: &Incoming) -> Option<&'static str> {
    const KINDS: [&str; 16] = [
        "text/css",
        "text/javascript",
        "application/javascript",
        "application/x-javascript",
        "application/ecmascript",
        "image/png",
        "image/jpeg",
        "image/gif",
        "image/webp",
        "image/svg+xml",
        "image/x-icon",
        "font/woff",
        "font/woff2",
        "font/ttf",
        "application/font-woff",
        "application/font-woff2",
    ];
    let written = header(answer, "content-type")?.split(';').next()?.trim();
    let mut kinds = KINDS.into_iter();
    kinds.find(|kind| kind.eq_ignore_ascii_case(written))
}
