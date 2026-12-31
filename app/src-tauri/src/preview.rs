//! La requête telle qu'elle partirait, sans contacter personne, et les réglages dont elle hérite.

use crate::agreements::shown_proxy;
use crate::api::*;
use crate::collections::{MANIFEST, Space, still};
use crate::reading::{Cited, Outgoing, Part, Reading, Subject};
use crate::secrets::{employed_at, lines, scope_of, text_of};
use crate::shell::Shell;
use crate::shown::{self, MASK, origin};
use iamapi_core::convert::{Syntax, check};
use iamapi_core::cookies::SiteContext;
use iamapi_core::model::{
    Body, Details, Folder, OpenCollection, RawKind, Request, Setting, Settings as FileSettings,
};
use iamapi_core::net::{self, Planned};
use iamapi_core::request::{self, HeaderOrigin, Proxy, Resolved};
use iamapi_core::run::{self, Context, Source};
use iamapi_core::store::RelPath as StorePath;
use iamapi_core::vars::{self, Document};
use iamapi_core::vault::Redactor;
use url::Url;

impl Shell {
    pub fn request_preview(
        &self,
        doc: DocId,
        revision: u32,
        environment: Option<RelPath>,
        answers: Vec<(String, String)>,
    ) -> Result<Preview, Failure> {
        let space = self.place(&doc)?;
        let cited = Cited {
            revision: Some(revision),
            environment: Some(environment),
            answers,
            called: None,
        };
        let outgoing = self.outgoing(&space, &doc, &cited, Part::Whole)?;
        let Outgoing {
            subject, prepared, ..
        } = &outgoing;
        let resolved = &prepared.resolved;
        refuse_lost(&resolved.missing)?;
        let redactor = prepared.redactor();
        let (proxy, proxy_by_script) = proxy(&outgoing, &redactor)?;
        let mut missing: Vec<_> = resolved
            .missing
            .iter()
            .map(|missing| Missing {
                name: missing.name.clone(),
                secret: missing.secret,
                origin: missing.origin.as_ref().map(|at| origin(at, subject)),
                elsewhere: Vec::new(),
                used_in: missing.used_in.iter().map(|&place| place.into()).collect(),
            })
            .collect();
        if !missing.is_empty() {
            self.look_elsewhere(&space, &doc, subject, &mut missing);
        }
        Ok(Preview {
            method: resolved.method.clone(),
            address: address(resolved, &redactor),
            headers: headers(resolved, subject, &space, &redactor),
            body_size: resolved.body.len(),
            body_failure: body_failure(subject, &outgoing.context),
            auth: resolved.auth.as_ref().map(|auth| AppliedAuth {
                kind: auth.kind.to_owned(),
                origin: origin(&auth.origin, subject),
            }),
            proxy,
            proxy_by_script,
            missing,
            writes: outgoing.writes(outgoing.held(&space).as_ref(), &redactor),
            verify_tls: subject.unchecked(&resolved.url).is_none(),
            ignored: prepared.ignored.iter().map(|&one| one.into()).collect(),
        })
    }

    /// Nomme, pour chaque variable qui manque, les autres environnements où elle a une valeur. Chacun d'eux, comme le coffre, ne se lit
    /// qu'une fois, quel qu'en soit le nombre.
    fn look_elsewhere(
        &self,
        space: &Space,
        doc: &DocId,
        subject: &Subject,
        missing: &mut [Missing],
    ) {
        let _unmoved = still(&space.moving);
        let reading = Reading::new(self, space, doc);
        let environments = space.lock().environments.clone();
        let shown = subject.environment.as_ref().map(|shown| &shown.path);
        for other in environments
            .iter()
            .filter(|other| Some(&other.path) != shown)
        {
            let Ok(path) = StorePath::new(&other.path.0) else {
                continue;
            };
            let Ok(Some(file)) = reading.document(&path) else {
                continue;
            };
            let lines = lines(DocKind::Environment, &file);
            let scope = scope_of(DocKind::Environment, &path);
            let has_value = |name: &str| {
                let line = employed_at(lines, name).map(|at| &lines[at]);
                line.is_some_and(|line| match iamapi_core::sensitive::is_secret(line) {
                    true => matches!(reading.secret(&scope, name), Ok(Some(_))),
                    false => !text_of(&line["value"]).is_empty(),
                })
            };
            for one in missing.iter_mut().filter(|one| has_value(&one.name)) {
                one.elsewhere.push(other.name.clone());
            }
        }
    }

    /// Ce que donnent les niveaux au-dessus de ce document, du plus proche au plus lointain, puis l'application.
    pub fn settings_inherited(&self, doc: DocId) -> Result<InheritedSettings, Failure> {
        let space = self.place(&doc)?;
        let subject = {
            let _unmoved = still(&space.moving);
            self.case(&space, &doc, &Cited::default(), Part::Parents)?.0
        };
        let levels = self.levels(&space, &doc, &subject)?;
        let own = self.settings();
        let number = |field: fn(&FileSettings) -> Option<Setting<u32>>, usual| {
            let (value, origin) = nearest(&levels, field, usual);
            InheritedNumber { value, origin }
        };
        let switch = |field: fn(&FileSettings) -> Option<Setting<bool>>, usual| {
            let (value, origin) = nearest(&levels, field, usual);
            InheritedSwitch { value, origin }
        };
        let omitted = levels.iter().flat_map(|(origin, settings)| {
            let names = settings.omit_headers.iter();
            names.map(|name| OmittedHeader {
                name: name.trim().to_owned(),
                origin: origin.clone(),
            })
        });
        Ok(InheritedSettings {
            timeout: number(|level| level.timeout, own.timeout_ms),
            follow_redirects: switch(|level| level.follow_redirects, own.follow_redirects),
            max_redirects: number(|level| level.max_redirects, own.max_redirects),
            encode_url: switch(|level| level.encode_url, true),
            forward_authorization_header: switch(|level| level.forward_authorization_header, false),
            omit_headers: omitted.collect(),
        })
    }

    /// Un parent illisible ne dit rien ici : l'aperçu le nomme.
    fn levels(
        &self,
        space: &Space,
        doc: &DocId,
        subject: &Subject,
    ) -> Result<Vec<(Origin, FileSettings)>, Failure> {
        let _unmoved = still(&space.moving);
        let reading = Reading::new(self, space, doc);
        let mut levels = Vec::new();
        if !matches!(subject.kind, DocKind::Request | DocKind::Folder) {
            return Ok(levels);
        }
        let mut path = subject.path.clone().unwrap_or_default().parent();
        while !path.as_str().is_empty() {
            let parent = path.parent();
            if let Ok(Some(file)) = reading.document(&path.join("folder.yml")?) {
                let folder = Folder::from_value(&file).value;
                let name = path.name().to_owned();
                let at = vars::Origin::Folder(Document { name, path });
                levels.extend(
                    folder
                        .request
                        .settings
                        .http
                        .map(|own| (origin(&at, subject), own)),
                );
            }
            path = parent;
        }
        if let Ok(Some(file)) = reading.document(&StorePath::new(MANIFEST)?) {
            let collection = OpenCollection::from_value(&file).value;
            let at = origin(&vars::Origin::Collection, subject);
            levels.extend(collection.request.settings.http.map(|own| (at, own)));
        }
        Ok(levels)
    }
}

/// Valeur du niveau le plus proche qui en donne une, et ce niveau ; sinon, celle de l'application.
fn nearest<T>(
    levels: &[(Origin, FileSettings)],
    field: impl Fn(&FileSettings) -> Option<Setting<T>>,
    usual: T,
) -> (T, Option<Origin>) {
    let mut levels = levels.iter();
    let found = levels.find_map(|(origin, settings)| match field(settings)? {
        Setting::Value(value) => Some((value, Some(origin.clone()))),
        Setting::Inherit => None,
    });
    found.unwrap_or((usual, None))
}

/// Un repère tient la place d'une valeur que plus rien ne connaît : elle est à ressaisir. Ce n'est pas une variable.
pub fn refuse_lost(missing: &[request::Missing]) -> Result<(), Failure> {
    let mut names = missing.iter().map(|missing| missing.name.as_str());
    match names.find_map(|name| name.strip_prefix("$masked:")) {
        Some(pointer) => Err(Failure::ui("ui.secret_lost").on(pointer)),
        None => Ok(()),
    }
}

/// Adresse réelle, masquée. C'est elle que l'utilisateur confirme avant d'écrire dans un environnement protégé.
pub fn address(resolved: &Resolved, redactor: &Redactor) -> String {
    redactor.redact(&resolved.url).into_owned()
}

/// En-têtes de la première étape, celui du bocal compris.
fn headers(
    resolved: &Resolved,
    subject: &Subject,
    space: &Space,
    redactor: &Redactor,
) -> Vec<Header> {
    let shown = |header: &request::Header| {
        let mut shown = shown::header(header, subject, redactor);
        let is_signed = resolved.signing.is_some() || resolved.login.is_some();
        let is_due = resolved.grant.is_some() || is_signed;
        if is_due && header.origin == HeaderOrigin::Auth {
            // Le jeton se demande à l'envoi, la signature et la réponse au défi s'y calculent : l'en-tête n'en porte que le préfixe.
            let prefix = redactor.redact(&header.value);
            shown.value = format!("{prefix} {MASK}").trim().to_owned();
            shown.masked = true;
        }
        shown
    };
    let mut headers: Vec<_> = resolved.headers.iter().map(shown).collect();
    let is_written = |header: &Header| header.name.eq_ignore_ascii_case("Cookie");
    if !headers.iter().any(is_written)
        && let Ok(url) = Url::parse(&resolved.url)
    {
        let context = SiteContext::new(true, &resolved.method);
        let kept = space.jar.header(&url, context);
        headers.extend(kept.map(|header| shown::header(&header, subject, redactor)));
    }
    headers
}

/// Proxy qui recevrait la requête. Tant que l'adresse n'est pas complète, celui que la collection écrit. Second, vrai : un script le choisira
/// à l'envoi.
fn proxy(outgoing: &Outgoing, redactor: &Redactor) -> Result<(Option<ProxyUse>, bool), Failure> {
    let resolved = &outgoing.prepared.resolved;
    let is_whole = resolved.missing.is_empty() && !resolved.url.is_empty();
    let found = match (net::proxy_for(resolved), &resolved.proxy) {
        (Ok(Planned::ByScript), _) => return Ok((None, true)),
        (Ok(Planned::Through(proxy)), _) => Some(proxy),
        (Ok(Planned::Direct), _) => None,
        (Err(error), _) if is_whole => return Err(error.into()),
        (Err(_), Proxy::Manual(proxy)) => Some(proxy.clone()),
        (Err(_), _) => None,
    };
    let shown = found.map(|proxy| {
        let name = shown_proxy(&proxy);
        ProxyUse {
            address: redactor.redact(&name).into_owned(),
            from_collection: outgoing.is_collection_proxy,
            allowed: !outgoing.is_collection_proxy
                || outgoing.subject.allowed_proxies.contains(&name),
        }
    });
    Ok((shown, false))
}

/// Contrôlé tel qu'écrit : une position après remplacement ne désignerait rien à l'écran.
fn body_failure(subject: &Subject, context: &Context) -> Option<Failure> {
    let request = Request::from_value(&subject.value).value;
    let Details::Http(http) = &request.details else {
        return None;
    };
    let Body::Raw { kind, data } = http.body.selected()? else {
        return None;
    };
    let syntax = match kind {
        RawKind::Json => Syntax::Json,
        RawKind::Xml => Syntax::Xml,
        RawKind::Text | RawKind::Sparql => return None,
    };
    if data.trim().is_empty() {
        return None;
    }
    let checked = check(data, syntax, |placeholder| context.value(placeholder));
    checked.err().map(Failure::from)
}

impl From<vars::Place> for Place {
    fn from(place: vars::Place) -> Self {
        match place {
            vars::Place::Address => Self::Address,
            vars::Place::Headers => Self::Headers,
            vars::Place::Auth => Self::Auth,
            vars::Place::Body => Self::Body,
        }
    }
}

impl From<run::Ignored> for Ignored {
    fn from(ignored: run::Ignored) -> Self {
        match ignored {
            run::Ignored::Scripts => Self::Scripts,
            run::Ignored::Assertions => Self::Assertions,
            run::Ignored::Actions => Self::Actions,
            run::Ignored::ExternalSecrets => Self::ExternalSecrets,
        }
    }
}
