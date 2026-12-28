//! La requête telle que les scripts la voient et les modifications à résoudre avant envoi.
use super::*;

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

// Un texte produit par un script ne doit jamais être relu comme un gabarit.
fn literal(scopes: &mut Scopes, text: &str) -> Result<model::Text> {
    if !text.contains("{{") {
        return Ok(text.into());
    }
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
    Ok(placeholder.into())
}

pub(super) fn modify(
    context: &mut Context,
    request: &mut script::Request,
    changes: script::Changes,
) -> Result<()> {
    request.raw_response |= changes.raw_response;
    request.iteration_data = changes.iteration_data;
    headers(context, request, changes.headers)?;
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
        http.url = Some(literal(&mut context.scopes, &url)?);
        request.url = url;
    }
    if let Some(body) = changes.body {
        set_body(http, &mut context.scopes, &body)?;
        request.body = body;
    }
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
                value: literal(&mut context.scopes, &value)?,
                ..Default::default()
            });
            request.headers.push((name, value));
        } else {
            settings.omit_headers.push(name.into());
        }
    }
    Ok(())
}

fn set_body(http: &mut model::Http, scopes: &mut Scopes, body: &Value) -> Result<()> {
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
                name: literal(scopes, field("name")?)?,
                value: literal(scopes, field("value")?)?,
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
            _ => model::RawKind::Text,
        };
        model::Selectable::One(model::Body::Raw {
            kind,
            data: literal(scopes, &text)?,
        })
    };
    Ok(())
}
