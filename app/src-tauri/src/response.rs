//! Lire une réponse : ses vues, sa copie, son enregistrement, ses en-têtes, son image et son aperçu (docs/06, sections 5
//! et 10). Ce qui les garde est dans [`crate::kept`].

use crate::api::*;
use crate::kept::{Form, Kept};
use crate::sandbox;
use crate::shell::{Shell, hold};
use iamapi_core::convert;
use iamapi_core::files;
use iamapi_core::request::header_text;
use iamapi_core::store::file_stem;
use iamapi_core::view::{self, BodyKind, image_type};
use percent_encoding::percent_decode_str;
use std::fs::{self, File};
use std::io::Read;
use tauri::Url;

/// Octets et balises d'une page que l'aperçu accepte. WebKit prend jusqu'à 3,5 Ko par balise et 0,7 Ko par ligne ou par mot :
/// 100 000 lignes de tableau, 3,3 Mo, lui coûtaient 1 Go. Mesuré : 0,5 Go au plus à ces limites, contre 0,13 pour une page vide.
// shortcut: un style peut faire coûter plus cher chaque balise, et rien ne plafonne ce processus ; s'il épuise la mémoire,
// c'est lui que le système arrête, pas l'application. À lever si `wry` donne un jour accès à cette limite.
const MAX_PAGE: u64 = 1 << 20;
const MAX_TAGS: usize = 50_000;
/// Octets où se reconnaît un fichier.
const START: u64 = 512;

/// Vue que lit l'aperçu, et l'adresse de sa page : le texte reçu, masqué.
const PAGE: Form = Form {
    format: view::ResponseFormat::Raw,
    reveal: false,
    columns: None,
};

/// Extensions gardées telles que l'adresse les écrit, la première à défaut. Aucune ne s'exécute d'un double clic.
fn extensions(kind: BodyKind, start: &[u8]) -> &'static [&'static str] {
    match (image_type(start), kind) {
        (Some("image/png"), _) => &["png"],
        (Some("image/jpeg"), _) => &["jpg", "jpeg"],
        (Some("image/gif"), _) => &["gif"],
        (Some("image/webp"), _) => &["webp"],
        (_, BodyKind::Json) => &["json", "geojson"],
        (_, BodyKind::Xml) => &["xml", "svg", "xsd", "wsdl"],
        (_, BodyKind::Html) => &["html", "htm"],
        (_, BodyKind::Text | BodyKind::Empty) => {
            &["txt", "csv", "tsv", "md", "log", "yml", "yaml", "ndjson"]
        }
        _ if start.starts_with(b"%PDF") => &["pdf"],
        _ if start.starts_with(b"PK\x03\x04") => &["zip", "docx", "xlsx", "pptx", "odt", "ods"],
        _ if start.starts_with(b"\x1f\x8b") => &["gz", "tgz"],
        _ => &["bin", "mp3", "mp4", "tar", "7z"],
    }
}

impl Shell {
    pub fn body_format(&self, text: String, kind: BodySyntax) -> Result<String, Failure> {
        Ok(convert::format(&text, kind.0)?)
    }

    // ---- Vues

    pub fn response_view(
        &self,
        response: ResponseId,
        format: ResponseFormat,
        reveal: bool,
        columns: usize,
    ) -> Result<ResponseView, Failure> {
        let form = match self.kept(&response)?.kind {
            BodyKind::Json | BodyKind::Xml => format.into(),
            // Rien à mettre en forme : une seule vue suffit.
            _ => view::ResponseFormat::Raw,
        };
        let form = Form {
            format: form,
            reveal,
            columns: Some(columns.clamp(40, 400)),
        };
        let shown = self.shown(&response, form)?;
        let summary = shown.read(|view| Ok(view.summary()))?;
        Ok(ResponseView {
            id: shown.id.clone(),
            format: summary.format.into(),
            failure: summary.failure.map(Failure::from),
            rows: summary.rows,
            whole: summary.whole,
            masked: summary.masked,
        })
    }

    pub fn response_rows(
        &self,
        view: ViewId,
        from: usize,
        count: usize,
    ) -> Result<Vec<Row>, Failure> {
        let rows = self.view(&view)?.read(|view| view.rows(from, count))?;
        Ok(rows.into_iter().map(Row::from).collect())
    }

    pub fn response_fold(&self, view: ViewId, row: usize) -> Result<usize, Failure> {
        self.view(&view)?.read(|view| view.fold(row))
    }

    /// Le texte entier se lit hors du verrou de la vue : défiler pendant ce temps n'attend pas. Une recherche arrivée après, ou
    /// une vue retirée, arrête celle-ci : `ui.cancelled`. Celle d'après n'est pas toujours la dernière demandée : l'écran, qui
    /// le sait, redemande alors la sienne.
    pub fn response_search(
        &self,
        view: ViewId,
        query: String,
        index: i64,
    ) -> Result<Option<Match>, Failure> {
        let shown = self.view(&view)?;
        let stop = shown.new_search();
        let found = match shown.read(|view| view.searching(&query))? {
            Some(searching) => Some(searching.run(&stop)?),
            None => None,
        };
        let found = shown.read(|view| {
            if let Some(found) = found {
                view.remember(found);
            }
            view.search(&query, index)
        })?;
        Ok(found.map(Match::from))
    }

    pub fn response_copy(&self, view: ViewId, range: Option<Passage>) -> Result<(), Failure> {
        let shown = self.view(&view)?;
        let range = range.map(|Passage { from, to }| (from.into(), to.into()));
        let text = shown.read(|view| view.copy(range))?;
        let text = text.ok_or_else(|| Failure::ui("ui.view_too_large"))?;
        // Démasquée, elle peut porter un secret que seul cet envoi connaît.
        self.clipboard_write(text, shown.form.reveal)
    }

    // ---- Corps et en-têtes

    /// Les octets du serveur, quelle que soit la vue affichée.
    pub fn response_save(&self, response: ResponseId) -> Result<bool, Failure> {
        let kept = self.kept(&response)?;
        let name = self.file_name(&kept);
        let title = self.say("ui.response.save");
        let Some(path) = self.host.save_as(&title, &name) else {
            return Ok(false);
        };
        let _saving = hold(&self.held.saving);
        files::save_received(kept.body(), &path).map_err(|error| {
            self.log(&format!("réponse pas enregistrée : {:?}", error.kind()));
            Failure::ui("ui.response_unsaved")
        })?;
        Ok(true)
    }

    /// Dernier élément du chemin, ramené à ce qu'un système accepte comme nom, avec l'extension de ce qui a été reçu.
    fn file_name(&self, kept: &Kept) -> String {
        let mut start = Vec::new();
        // Illisible, l'enregistrement le dira.
        let _ = File::open(kept.body()).map(|body| body.take(START).read_to_end(&mut start));
        let extensions = extensions(kept.kind, &start);
        let written = kept
            .exchange
            .hops
            .last()
            .map(|hop| hop.request.url.as_str());
        let written = written.and_then(last_segment).unwrap_or_default();
        // Un jeton dans le chemin ne doit pas finir dans un nom de fichier.
        let is_secret = kept.redactor.redact(&written) != written;
        let (stem, extension) = match written.rsplit_once('.') {
            _ if is_secret => ("", extensions[0]),
            Some((stem, written)) if is_extension(written) => {
                let written = written.to_ascii_lowercase();
                let known = extensions.iter().find(|known| **known == written);
                (stem, *known.unwrap_or(&extensions[0]))
            }
            _ => (&*written, extensions[0]),
        };
        let stem = match file_stem(stem) {
            stem if stem == "_" => self.say("ui.response.label"),
            stem => stem,
        };
        format!("{stem}.{extension}")
    }

    pub fn response_reveal_headers(&self, response: ResponseId) -> Result<Vec<Header>, Failure> {
        let kept = self.kept(&response)?;
        let headers = kept.exchange.response.head.headers.iter();
        let headers = headers.map(|(name, value)| Header {
            name: name.clone(),
            value: header_text(value),
            masked: false,
            origin: None,
        });
        Ok(headers.collect())
    }

    /// « Derniers envois » : l'onglet de ce document la montre, à la place de sa dernière réponse.
    pub fn response_reopen(&self, response: ResponseId, doc: DocId) -> Result<(), Failure> {
        self.reopen_response(&response, &doc);
        Ok(())
    }

    pub fn response_clear(&self, response: ResponseId) -> Result<(), Failure> {
        self.drop_response(&response);
        Ok(())
    }

    // ---- Schéma `response:`

    /// La page est prête avant que la fenêtre s'ouvre : elle la demande par [`Shell::served`].
    pub fn response_open_html(&self, response: ResponseId) -> Result<(), Failure> {
        let kept = self.kept(&response)?;
        // Un SVG arrive ici comme du XML.
        if !matches!(kept.kind, BodyKind::Html | BodyKind::Xml) {
            return Err(Failure::internal("aperçu d'une réponse sans page"));
        }
        let too_large = || Failure::ui("ui.view_too_large");
        // Le corps d'abord : sa vue ne se construit pas pour rien.
        if kept.exchange.response.body.size > MAX_PAGE {
            return Err(too_large());
        }
        let shown = self.shown(&response, PAGE)?;
        // Illisible, la fenêtre le montrera.
        let page = shown.read(|view| Ok(fs::read(view.path()).unwrap_or_default()))?;
        let tags = page.iter().filter(|byte| **byte == b'<').count();
        if page.len() as u64 > MAX_PAGE || tags > MAX_TAGS {
            return Err(too_large());
        }
        match self
            .host
            .preview(&response, &self.say("ui.preview.title"), false)
        {
            true => Ok(()),
            false => Err(Failure::ui("ui.preview_refused")),
        }
    }

    /// Ce que ce chemin rend à cette webview : son type, puis son contenu. Chacune n'a que les siens.
    pub fn served(&self, webview: &str, path: &str) -> Option<(&'static str, Vec<u8>)> {
        // `convertFileSrc` encode aussi la barre.
        let path = percent_decode_str(path).decode_utf8().ok()?;
        let (what, id) = path.strip_prefix('/')?.split_once('/')?;
        if webview == sandbox::MADE {
            return self.served_to_page(what, id);
        }
        let response = ResponseId(id.to_owned());
        match (webview, what) {
            ("main", "image") => {
                let kept = self.kept(&response).ok()?;
                let image = (kept.kind == BodyKind::Image).then(|| fs::read(kept.body()))?;
                let image = image.ok()?;
                Some((image_type(&image)?, image))
            }
            ("preview", "html") => {
                let shown = self.shown(&response, PAGE).ok()?;
                let page = shown.read(|view| Ok(view.path().to_owned())).ok()?;
                Some(("text/html; charset=utf-8", fs::read(page).ok()?))
            }
            _ => None,
        }
    }

    fn served_to_page(&self, what: &str, rest: &str) -> Option<(&'static str, Vec<u8>)> {
        match what {
            "page" => {
                let response = ResponseId(rest.to_owned());
                let page = self.page(&response, &format!("{}/", sandbox::address("from", rest)))?;
                Some(("text/html; charset=utf-8", page))
            }
            "from" => {
                let (id, address) = rest.split_once('/')?;
                self.page_file(&ResponseId(id.to_owned()), address)
            }
            _ => None,
        }
    }
}

fn last_segment(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let last = url.path_segments()?.rfind(|segment| !segment.is_empty())?;
    Some(percent_decode_str(last).decode_utf8_lossy().into_owned())
}

/// `v1.2` n'en a pas.
fn is_extension(text: &str) -> bool {
    let is_short = (1..=6).contains(&text.len());
    is_short
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && text.bytes().any(|byte| byte.is_ascii_alphabetic())
}
