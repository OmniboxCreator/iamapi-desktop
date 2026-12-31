//! Table des appels de Postman, d'après `postman-sandbox` 6.9 et `chai-postman` 2.0. Aucun contexte ici : voir [`super::calls`].

use super::tokens::Kind;

const LISTS: [&str; 12] = [
    "all", "count", "each", "filter", "find", "has", "idx", "indexOf", "map", "one", "reduce",
    "toObject",
];
/// Fonctions de `pm.request.url.query`, voir `query.js`.
const QUERY: [&str; 26] = [
    "add",
    "all",
    "append",
    "assimilate",
    "clear",
    "count",
    "each",
    "filter",
    "find",
    "get",
    "has",
    "idx",
    "indexOf",
    "insert",
    "insertAfter",
    "map",
    "one",
    "populate",
    "prepend",
    "reduce",
    "remove",
    "repopulate",
    "toJSON",
    "toObject",
    "toString",
    "upsert",
];
/// Le corps reçu, tel quel : `res.getBody()` rend un objet quand c'est du JSON. Voir `text.js`.
pub(super) const TEXT: &str = "pmText()";

/// Comment remplacer un appel.
pub(super) enum Rule {
    /// Remplace un nom.
    Name(String),
    /// Remplace un nom qui doit être appelé. Ses arguments restent.
    Call(String),
    /// Remplace un appel sans argument.
    Whole(String),
    /// Met les arguments, un au moins, entre deux textes.
    Around(String, String),
}

/// `.status(…)` : un nombre est le code, un texte la raison. D'une variable, on ne sait pas.
pub(super) fn status(key: &str, argument: Kind, to: &str) -> Option<Rule> {
    let (subject, verb) = match argument {
        _ if key != "status" => return None,
        Kind::Number => ("res.getStatus()", "equal"),
        Kind::Text | Kind::Template => ("res.getStatusText()", "equal"),
        _ => ("[res.getStatus(), res.getStatusText()]", "include"),
    };
    Some(around(subject, to, verb))
}

fn around(subject: &str, to: &str, verb: &str) -> Rule {
    Rule::Around(format!("expect({subject}).{to}.{verb}("), ")".into())
}

/// Vérification du corps. `argument` : premier élément entre les parenthèses, s'il y en a.
pub(super) fn body_check(
    key: &str,
    argument: Option<(Kind, &str)>,
    to: &str,
    is_negated: bool,
) -> Option<Rule> {
    // « A un corps » se dit « n'est pas vide », et « est du JSON », « se lit sans erreur ».
    let opposite = if is_negated { "to" } else { "to.not" };
    Some(match (key, argument) {
        ("withBody", None) => Rule::Name(format!("expect({TEXT}).{opposite}.equal('')")),
        ("body", Some((_, ")"))) => Rule::Whole(format!("expect({TEXT}).{opposite}.equal('')")),
        ("body", Some((Kind::Text | Kind::Template, _))) => around(TEXT, to, "equal"),
        ("body", Some((Kind::Regex, _))) => around(TEXT, to, "match"),
        ("body", Some((Kind::Mark, "{"))) => around("pmJson()", to, "deep.equal"),
        ("json", None) => Rule::Name(format!("expect(() => pmJson()).{opposite}.throw()")),
        ("jsonBody", Some((_, ")"))) => {
            Rule::Whole(format!("expect(() => pmJson()).{opposite}.throw()"))
        }
        // Un corps qui n'est pas du JSON n'a pas cette valeur non plus.
        ("jsonBody", Some(_)) if is_negated => Rule::Call(format!(
            "expect((() => {{ try {{ return pmJson(); }} catch {{ return undefined; }} }})()).{to}.have.jsonBody"
        )),
        ("jsonBody" | "jsonSchema", Some(_)) => {
            Rule::Call(format!("expect(pmJson()).{to}.have.{key}"))
        }
        _ => return None,
    })
}

/// Vérification du code de réponse derrière `pm.response.to.be`.
pub(super) fn status_check(key: &str) -> Option<&'static str> {
    Some(match key {
        "info" => "be.within(100, 199)",
        "success" => "be.within(200, 299)",
        "redirection" => "be.within(300, 399)",
        "clientError" => "be.within(400, 499)",
        "serverError" => "be.within(500, 599)",
        "error" => "be.within(400, 599)",
        "ok" => "equal(200)",
        "accepted" => "equal(202)",
        "withoutContent" => "equal(204)",
        "badRequest" => "equal(400)",
        "unauthorized" | "unauthorised" => "equal(401)",
        "forbidden" => "equal(403)",
        "notFound" => "equal(404)",
        "notAcceptable" => "equal(406)",
        "rateLimited" => "equal(429)",
        _ => return None,
    })
}

/// Règles sans contexte, et le nombre de noms que chacune remplace.
pub(super) fn rule(names: &[&str], is_after: bool) -> Option<(usize, Rule)> {
    let name = |text: &str| Rule::Name(text.into());
    let call = |text: &str| Rule::Call(text.into());
    let whole = |text: &str| Rule::Whole(text.into());
    Some(match names {
        ["environment", "name", ..] => (2, name("bru.getEnvName()")),
        ["environment", method, ..] => (2, variable("EnvVar", method)?),
        ["collectionVariables", method, ..] => (2, variable("CollectionVar", method)?),
        ["globals", method, ..] => (2, variable("GlobalEnvVar", method)?),
        ["variables", "toObject", ..] => (
            2,
            whole(
                "({ ...bru.getAllGlobalEnvVars(), ...bru.getAllCollectionVars(), ...bru.getAllEnvVars(), \
                 ...bru.runner.iterationData.get(), ...bru.getAllVars() })",
            ),
        ),
        ["variables", method, ..] => (2, variable("Var", method)?),
        ["iterationData", "get" | "has" | "unset", ..] => {
            (2, call(&format!("bru.runner.iterationData.{}", names[1])))
        }
        ["iterationData", "toObject" | "toJSON", ..] => {
            (2, whole("bru.runner.iterationData.get()"))
        }
        ["info", "requestName", ..] => (2, name("req.getName()")),
        ["info", "iteration", ..] => (2, name("(bru.runner.iterationIndex ?? 0)")),
        ["info", "iterationCount", ..] => (2, name("(bru.runner.totalIterations ?? 1)")),
        ["execution", "setNextRequest"] => (2, call("bru.runner.setNextRequest")),
        ["execution", "skipRequest"] if !is_after => (2, whole("bru.runner.skipRequest()")),
        ["request", ..] => return request(names, is_after),
        ["vault"] | ["vault", "get" | "set" | "unset", ..] => (1, name("pmVault()")),
        ["visualizer"] | ["visualizer", "set" | "clear"] => (1, name("pmVisualizer")),
        ["cookies", "jar", ..] => (2, whole("pmCookieJar()")),
        ["cookies", method, ..] => (2, cookies(method)?),
        ["response", ..] if !is_after => return None,
        ["response", "code", ..] => (2, name("res.getStatus()")),
        ["response", "status", ..] => (2, name("res.getStatusText()")),
        ["response", "reason", ..] => (2, whole("res.getStatusText()")),
        ["response", "responseTime", ..] => (2, name("res.getResponseTime()")),
        ["response", "responseSize", ..] => (2, name("res.getSize().body")),
        ["response", "size", ..] => (2, whole("res.getSize()")),
        ["response", "text", ..] => (2, whole(TEXT)),
        ["response", "headers", method, ..] => (3, received_headers(method)?),
        _ => return None,
    })
}

/// Règles de `pm.request`.
fn request(names: &[&str], is_after: bool) -> Option<(usize, Rule)> {
    let name = |text: &str| Rule::Name(text.into());
    let call = |text: &str| Rule::Call(text.into());
    let whole = |text: &str| Rule::Whole(text.into());
    Some(match names {
        ["request", "method", ..] => (2, name("req.getMethod()")),
        ["request", "url"] => (2, name("req.getUrl()")),
        ["request", "url", "query"] => (3, name("pmQuery()")),
        ["request", "url", "query", method, ..] if QUERY.contains(method) => (3, name("pmQuery()")),
        ["request", "url", "addQueryParams"] => (3, call("pmQuery().populate")),
        ["request", "url", "removeQueryParams"] => (3, call("pmQuery().drop")),
        ["request", "addQueryParams"] => (2, call("pmQuery().populate")),
        ["request", "removeQueryParams"] => (2, call("pmQuery().drop")),
        ["request", "url", method, ..] => (3, whole(address(method)?)),
        ["request", "body", "raw", ..] => (3, name("req.getBody({ raw: true })")),
        ["request", "headers", method] => (3, sent_headers(method, is_after)?),
        _ => return None,
    })
}

fn sent_headers(method: &str, is_after: bool) -> Option<Rule> {
    Some(Rule::Call(match method {
        "get" => "req.getHeader".into(),
        "remove" if !is_after => "req.deleteHeader".into(),
        "add" | "upsert" => format!("req.headerList.{method}"),
        _ if LISTS.contains(&method) => format!("req.headerList.{method}"),
        _ => return None,
    }))
}

/// `get` dépend du nom demandé : voir [`super::calls`].
fn received_headers(method: &str) -> Option<Rule> {
    Some(match method {
        "has" | "indexOf" | "toObject" => Rule::Call(format!("res.headerList.{method}")),
        "all" => Rule::Whole("pmHeaders()".into()),
        "count" => Rule::Whole("pmHeaders().length".into()),
        "one" => Rule::Call("pmHeaders".into()),
        "idx" => Rule::Call("pmHeaders().at".into()),
        "each" => Rule::Call("pmHeaders().forEach".into()),
        "filter" | "find" | "map" | "reduce" => Rule::Call(format!("pmHeaders().{method}")),
        _ => return None,
    })
}

/// Un cookie de Postman a son nom sous `name`, celui de Bruno sous `key` : voir `cookies.js`.
fn cookies(method: &str) -> Option<Rule> {
    Some(match method {
        "get" | "has" | "toObject" => Rule::Call(format!("bru.cookies.{method}")),
        "all" => Rule::Whole("pmCookies()".into()),
        "count" => Rule::Whole("pmCookies().length".into()),
        "one" => Rule::Call("pmCookies".into()),
        "idx" => Rule::Call("pmCookies().at".into()),
        "each" => Rule::Call("pmCookies().forEach".into()),
        "filter" | "find" | "map" | "reduce" => Rule::Call(format!("pmCookies().{method}")),
        _ => return None,
    })
}

fn address(method: &str) -> Option<&'static str> {
    Some(match method {
        "toString" => "req.getUrl()",
        "getHost" => "req.getHost().replace(/:\\d+$/, '')",
        "getPath" => "req.getPath()",
        "getQueryString" => "req.getQueryString()",
        _ => return None,
    })
}

fn variable(scope: &str, method: &str) -> Option<Rule> {
    Some(match method {
        "get" | "set" => Rule::Call(format!("bru.{method}{scope}")),
        "unset" => Rule::Call(format!("bru.delete{scope}")),
        "has" => Rule::Around(format!("(bru.get{scope}("), ") !== undefined)".into()),
        "clear" => Rule::Whole(format!("bru.deleteAll{scope}s()")),
        "toObject" | "toJSON" => Rule::Whole(format!("bru.getAll{scope}s()")),
        "replaceIn" => Rule::Call("bru.interpolate".into()),
        _ => return None,
    })
}
