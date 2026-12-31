//! La requête telle que les scripts la voient et les modifications à résoudre avant envoi.
use super::*;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

impl Context {
    fn script_body(&self, http: &model::Http) -> (Vec<(String, String)>, Value) {
        let mut headers = Vec::new();
        let levels = std::iter::once(&self.collection.request.headers)
            .chain(self.folders.iter().map(|(_, f)| &f.request.headers))
            .chain([&http.headers]);
        let mut seen = BTreeSet::new();
        for level in levels.rev() {
            for entry in model::active(level).collect::<Vec<_>>().into_iter().rev() {
                if seen.insert(entry.name.to_ascii_lowercase()) {
                    headers.push((entry.name.to_string(), entry.value.to_string()));
                }
            }
        }
        headers.reverse();
        let (body, content_type) = match http.body.selected() {
            Some(model::Body::Raw { kind, data }) => (
                Value::String(data.to_string()),
                Some(request::raw_type(*kind)),
            ),
            Some(model::Body::Form(fields)) => {
                let rows = model::active(fields).map(|field| {
                    serde_json::json!({"name":field.name.to_string(),"value":field.value.to_string()})
                });
                (
                    Value::Array(rows.collect()),
                    Some("application/x-www-form-urlencoded"),
                )
            }
            _ => (Value::Null, None),
        };
        if let Some(value) = content_type
            && !headers
                .iter()
                .any(|(n, _)| n.eq_ignore_ascii_case("content-type"))
        {
            headers.push(("Content-Type".into(), value.into()));
        }
        (headers, body)
    }
    pub(super) fn script_request(
        &self,
        file: &RelPath,
        mode: script::ExecutionMode,
    ) -> Result<script::Request> {
        let Details::Http(http) = &self.request.details else {
            return Err(restricted());
        };
        let (headers, body) = self.script_body(http);
        let mut names = BTreeSet::new();
        Ok(script::Request {
            tags: self
                .request
                .info
                .tags
                .iter()
                .map(|tag| tag.to_string())
                .collect(),
            auth_mode: request::effective_auth(&self.chain(), http)
                .and_then(|(auth, _)| auth.known_type())
                .map(str::to_owned),
            execution_mode: mode,
            raw_response: false,
            assertion_results: Vec::new(),
            iteration_data: None,
            name: self
                .request
                .info
                .name
                .as_deref()
                .unwrap_or_else(|| stem(file))
                .to_owned(),
            url: http.url.as_deref().unwrap_or_default().into(),
            method: http.method.as_deref().unwrap_or("GET").into(),
            path_params: http
                .params
                .iter()
                .filter(|p| {
                    p.kind == Some(model::ParamKind::Path)
                        && names.insert(p.name.to_string())
                        && !p.disabled
                })
                .map(|p| (p.name.to_string(), p.value.to_string()))
                .collect(),
            timeout: match self.request.settings.timeout {
                Some(Setting::Value(n)) => Some(u64::from(n)),
                _ => None,
            },
            headers,
            body,
        })
    }
}

/// Morceaux d'un même texte à garder à la lettre, au plus : chacun devient une variable.
const MAX_PIECES: usize = 1024;

/// Noms des `{{…}}` que l'auteur de la collection a écrits : dans les textes que lisent les scripts, ou dans les scripts.
#[derive(Default)]
pub(super) struct Authored(BTreeSet<String>);

impl Authored {
    pub fn new(job: &Job, scripts: &[Script]) -> Self {
        let mut authored = Self::default();
        let request = &job.request;
        vars::placeholders(&request.body, &mut |name| authored.insert(name));
        let rows = request.headers.iter().chain(&request.path_params);
        let templates = job.variables.iter().filter_map(|one| match &one.value {
            Content::Template(text, _) => Some(text),
            _ => None,
        });
        let texts = rows.map(|(_, value)| value).chain([&request.url]);
        let texts = texts
            .chain(templates)
            .chain(scripts.iter().map(|one| &one.code));
        texts.for_each(|text| authored.add(text));
        authored
    }

    pub fn add(&mut self, text: &str) {
        let mut rest = text;
        while let Some((_, name, after)) = vars::next_placeholder(rest) {
            self.insert(name);
            rest = after;
        }
    }

    fn insert(&mut self, name: &str) {
        if !self.0.contains(name) {
            self.0.insert(name.to_owned());
        }
    }

    /// Texte rendu par un script. Les `{{…}}` de l'auteur, relus ou écrits par son script, se remplaceront ; tout autre reste à la
    /// lettre, car il peut venir d'un serveur.
    fn text(&self, scopes: &mut Scopes, text: &str) -> Result<model::Text> {
        let (mut kept, mut piece, mut rest) = (String::new(), String::new(), text);
        let mut pieces = 0;
        let mut close = |kept: &mut String, piece: &mut String| {
            if vars::next_placeholder(piece).is_none() {
                kept.push_str(piece);
            } else if pieces == MAX_PIECES {
                return Err(restricted());
            } else {
                pieces += 1;
                kept.push_str(&literal(scopes, piece)?);
            }
            piece.clear();
            Ok(())
        };
        while let Some((before, name, after)) = vars::next_placeholder(rest) {
            let whole = &rest[..rest.len() - after.len()];
            if self.0.contains(name) {
                piece.push_str(before);
                close(&mut kept, &mut piece)?;
                kept.push_str(&whole[before.len()..]);
            } else {
                piece.push_str(whole);
            }
            rest = after;
        }
        piece.push_str(rest);
        close(&mut kept, &mut piece)?;
        Ok(kept.into())
    }
}

/// Nom d'une variable nouvelle qui vaut ce texte, jamais relu comme gabarit.
fn literal(scopes: &mut Scopes, text: &str) -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| restricted())?;
    let name = uuid::Uuid::from_bytes(bytes).to_string();
    let placeholder = format!("{{{{{name}}}}}");
    scopes.add(
        Origin::Runtime,
        vec![Var {
            name,
            value: VarValue::Literal(text.into()),
        }],
    );
    Ok(placeholder)
}

pub(super) fn modify(
    context: &mut Context,
    request: &mut script::Request,
    changes: script::Changes,
    authored: &Authored,
) -> Result<()> {
    request.raw_response |= changes.raw_response;
    request.iteration_data = changes.iteration_data;
    let is_moved = changes.url.is_some() || changes.method.is_some();
    context
        .touched
        .places
        .extend(is_moved.then_some(Place::Address));
    let has_body = changes.body.is_some() || changes.bytes.is_some();
    context
        .touched
        .places
        .extend(has_body.then_some(Place::Body));
    headers(context, request, changes.headers, authored)?;
    let Details::Http(http) = &mut context.request.details else {
        return Err(restricted());
    };
    let settings = &mut context.request.settings;
    if let Some(method) = changes.method {
        let method = method.to_ascii_uppercase();
        if matches!(method.as_str(), "TRACE" | "TRACK" | "CONNECT") {
            return Err(Error::new(Code::ScriptMethod, [("method", method)]));
        }
        http.method = Some(method.clone().into());
        request.method = method;
    }
    if let Some(url) = changes.url {
        http.url = Some(authored.text(&mut context.scopes, &url)?);
        request.url = url;
    }
    if let Some(body) = changes.body {
        set_body(http, &mut context.scopes, &body, authored)?;
        request.body = body;
        context.touched.bytes = None;
    }
    if let Some(bytes) = changes.bytes {
        let bytes = STANDARD.decode(bytes).map_err(|_| restricted())?;
        set_bytes(http, &mut context.scopes, request, &bytes, authored)?;
        context.touched.bytes = Some(bytes);
    }
    // Un serveur peut lire l'un et l'autre : le temps qu'on l'attend, et combien de ses redirections sont suivies.
    context.touched.is_chosen |= changes.timeout.is_some() || changes.max_redirects.is_some();
    if let Some(n) = changes.timeout {
        request.timeout = Some(n);
        settings.timeout = Some(Setting::Value(n.try_into().map_err(|_| restricted())?));
    }
    if let Some(n) = changes.max_redirects {
        settings.max_redirects = Some(Setting::Value(n));
    }
    Ok(())
}

fn headers(
    context: &mut Context,
    request: &mut script::Request,
    headers: Vec<(String, Option<String>)>,
    authored: &Authored,
) -> Result<()> {
    let Details::Http(http) = &mut context.request.details else {
        return Err(restricted());
    };
    let settings = &mut context.request.settings;
    for (name, value) in headers {
        if name.contains("{{") {
            return Err(restricted());
        }
        let matches = |n: &str| n.trim().eq_ignore_ascii_case(name.trim());
        context.touched.places.insert(Place::Headers);
        context
            .touched
            .headers
            .insert(name.trim().to_ascii_lowercase());
        request.headers.retain(|(n, _)| !matches(n));
        http.headers.retain(|e| !matches(&e.name));
        context
            .collection
            .request
            .headers
            .retain(|e| !matches(&e.name));
        for (_, folder) in &mut context.folders {
            folder.request.headers.retain(|e| !matches(&e.name));
        }
        if let Some(value) = value {
            http.headers.push(model::Entry {
                name: name.clone().into(),
                value: authored.text(&mut context.scopes, &value)?,
                ..Default::default()
            });
            request.headers.push((name, value));
        } else {
            settings.omit_headers.push(name.into());
        }
    }
    Ok(())
}

/// Un texte de même longueur en tient lieu, jusqu'à ce que tout soit calculé.
fn set_bytes(
    http: &mut model::Http,
    scopes: &mut Scopes,
    request: &mut script::Request,
    bytes: &[u8],
    authored: &Authored,
) -> Result<()> {
    let is_type = |name: &str| name.eq_ignore_ascii_case("content-type");
    if !request.headers.iter().any(|(name, _)| is_type(name)) {
        http.headers.push(model::Entry {
            name: "Content-Type".into(),
            value: "application/octet-stream".into(),
            ..Default::default()
        });
    }
    // Ce qu'en lira le script suivant.
    request.body = String::from_utf8_lossy(bytes).into();
    let same_length = Value::String("x".repeat(bytes.len()));
    set_body(http, scopes, &same_length, authored)
}

fn set_body(
    http: &mut model::Http,
    scopes: &mut Scopes,
    body: &Value,
    authored: &Authored,
) -> Result<()> {
    http.body = if body.is_null() {
        Default::default()
    } else if let (Some(model::Body::Form(_)), Value::Array(fields)) = (http.body.selected(), body)
    {
        let mut rows = Vec::new();
        for entry in fields {
            let field = |key: &str| {
                entry
                    .get(key)
                    .and_then(Value::as_str)
                    .ok_or_else(restricted)
            };
            rows.push(model::Entry {
                name: authored.text(scopes, field("name")?)?,
                value: authored.text(scopes, field("value")?)?,
                ..Default::default()
            });
        }
        model::Selectable::One(model::Body::Form(rows))
    } else {
        let text = body
            .as_str()
            .map_or_else(|| body.to_string(), str::to_owned);
        let kind = match http.body.selected() {
            Some(model::Body::Raw { kind, .. }) => *kind,
            _ if body.is_string() => model::RawKind::Text,
            _ => model::RawKind::Json,
        };
        model::Selectable::One(model::Body::Raw {
            kind,
            data: authored.text(scopes, &text)?,
        })
    };
    Ok(())
}
