//! Appels de Postman et leur équivalent pour Bruno et IamApi.
//!
//! Seul l'appel change : le reste du script est gardé au caractère près. Faits établis d'après le code public de Postman
//! (`postman-sandbox` 6.9, `chai-postman` 2.0), relus le 29 décembre 2026. Un appel sans équivalent exact est rendu dans
//! [`Translation::unknown`], jamais approché.

use super::names::{declared, depths};
use super::rules::{Rule, TEXT, body_check, rule, status, status_check};
use super::tokens::{Kind, Source, Token};
use super::vault;
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

/// Appels sans équivalent cités au plus.
const MAX_CITED: usize = 8;

/// Ce que le script trouve sous `require`, chez Postman comme ici.
const LIBRARIES: [&str; 13] = [
    "ajv",
    "atob",
    "btoa",
    "buffer",
    "chai",
    "cheerio",
    "crypto-js",
    "lodash",
    "moment",
    "tv4",
    "url",
    "uuid",
    "xml2js",
];
/// Variables que Postman donne sans `require`.
const GIVEN: [(&str, &str); 4] = [
    ("CryptoJS", "crypto-js"),
    ("_", "lodash"),
    ("cheerio", "cheerio"),
    ("tv4", "tv4"),
];
/// Fonctions ajoutées en tête du script, quand aucun appel de `bru` ne fait la même chose. Chacune ne cite que celles d'avant elle.
const HELPERS: [(&str, &str); 14] = [
    ("pmHeaders", include_str!("headers.js")),
    (
        "pmHeader",
        "const pmHeader = (name) => pmHeaders(name)?.value;",
    ),
    ("pmText", include_str!("text.js")),
    (
        "pmJson",
        "const pmJson = (...options) => JSON.parse(pmText(), ...options);",
    ),
    ("pmVariable", include_str!("variable.js")),
    ("pmResponse", include_str!("response.js")),
    ("pmSendRequest", include_str!("send.js")),
    ("pmRunRequest", include_str!("run.js")),
    ("pmDone", include_str!("done.js")),
    ("pmQuery", include_str!("query.js")),
    ("pmCookies", include_str!("cookies.js")),
    ("pmCookieJar", include_str!("jar.js")),
    ("pmVault", include_str!("vault.js")),
    ("pmVisualizer", include_str!("visualizer.js")),
];

/// Mots de chai qui ne changent rien au sens.
const FILLERS: [&str; 7] = ["to", "be", "have", "has", "is", "and", "that"];

pub(super) struct Translation {
    pub code: String,
    /// Tels qu'écrits, sans aucune valeur. Vide : tout est traduit.
    pub unknown: Vec<String>,
    /// Secrets nommés à `pm.vault`, sous leur nouveau nom. `None` parmi eux : un nom calculé.
    pub vault: BTreeSet<Option<String>>,
}

/// `racine.a["b"].c`
struct Chain<'s> {
    names: Vec<&'s str>,
    /// Rang du dernier élément de chaque nom, racine comprise.
    ends: Vec<usize>,
}

pub(super) struct Translator<'s> {
    code: &'s str,
    tokens: &'s [Token<'s>],
    is_after: bool,
    request_id: Option<&'s str>,
    declared: HashSet<&'s str>,
    depths: Vec<u32>,
    edits: Vec<(Range<usize>, String)>,
    /// Le script emploie l'ancien objet `tests`.
    has_tests: bool,
    libraries: BTreeSet<(&'static str, &'static str)>,
    unknown: Vec<String>,
    vault: BTreeSet<Option<String>>,
}

/// Longueur du texte entre guillemets ou apostrophes, du commentaire ou du signe `/` qui commence ici.
fn quoted(text: &str) -> Option<usize> {
    let quote = text.chars().next().filter(|c| !c.is_ascii_alphabetic())?;
    if quote == '/' {
        let line = text.find('\n').unwrap_or(text.len());
        return Some(if text.starts_with("//") { line } else { 1 });
    }
    let mut is_escaped = false;
    let end = text[1..].find(|c| {
        let is_end = c == quote && !is_escaped;
        is_escaped = c == '\\' && !is_escaped;
        is_end
    });
    Some(end.map_or(text.len(), |end| end + 2))
}

impl<'s> Translator<'s> {
    pub fn new(
        code: &'s str,
        source: &'s Source<'s>,
        is_after: bool,
        request_id: Option<&'s str>,
    ) -> Self {
        Self {
            code,
            tokens: &source.tokens,
            is_after,
            request_id,
            declared: declared(&source.tokens),
            depths: depths(&source.tokens),
            edits: Vec::new(),
            has_tests: false,
            libraries: BTreeSet::new(),
            unknown: Vec::new(),
            vault: BTreeSet::new(),
        }
    }

    pub fn run(mut self) -> Translation {
        let mut at = 0;
        while at < self.tokens.len() {
            at = self.word(at).max(at + 1);
        }
        Translation {
            code: self.write(),
            unknown: self.unknown,
            vault: self.vault,
        }
    }

    fn write(&mut self) -> String {
        let mut code = String::new();
        for (name, library) in &self.libraries {
            code.push_str(&format!("const {name} = require('{library}');\n"));
        }
        for helper in self.helpers() {
            code.push_str(&self.global(helper.trim_end()));
            code.push('\n');
        }
        self.edits.sort_by_key(|(range, _)| range.start);
        let mut at = 0;
        for (range, text) in &self.edits {
            code.push_str(&self.code[at..range.start]);
            code.push_str(&self.global(text));
            at = range.end;
        }
        code.push_str(&self.code[at..]);
        if self.has_tests {
            let last = "\nfor (const name of Object.keys(tests)) test(name, () => expect(Boolean(tests[name])).to.equal(true));";
            code.push_str(&self.global(last));
        }
        code
    }

    /// Celles que le script traduit appelle, et celles qu'elles appellent.
    fn helpers(&self) -> Vec<&'static str> {
        let names = |text: &str, helper: &str| {
            let mut places = text.match_indices(helper);
            places.any(|(at, _)| !text[at + helper.len()..].starts_with(super::tokens::is_word))
        };
        let mut found: Vec<&'static str> = Vec::new();
        for (name, code) in HELPERS.iter().rev() {
            let mut edits = self.edits.iter();
            if edits.any(|(_, text)| names(text, name)) || found.iter().any(|one| names(one, name))
            {
                found.push(code);
            }
        }
        if self.has_tests {
            found.insert(0, "const tests = {};");
        }
        found.reverse();
        found
    }

    /// `const res = pm.response.json()` est courant : notre `res` se lit alors sous son nom complet. Ni les textes ni les commentaires,
    /// qui sont parfois à l'utilisateur, ne changent.
    fn global(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) =
            rest.find(|c: char| c.is_ascii_alphabetic() || ['"', '\'', '/'].contains(&c))
        {
            if let Some(length) = quoted(&rest[start..]) {
                out.push_str(&rest[..start + length]);
                rest = &rest[start + length..];
                continue;
            }
            let word = &rest[start..];
            let word = &word[..word
                .find(|c| !super::tokens::is_word(c))
                .unwrap_or(word.len())];
            let is_ours = ["bru", "expect", "req", "res", "test"].contains(&word);
            out.push_str(&rest[..start]);
            if is_ours && !out.ends_with('.') && self.declared.contains(word) {
                out.push_str("globalThis.");
            }
            out.push_str(word);
            rest = &rest[start + word.len()..];
        }
        out + rest
    }

    fn is(&self, at: usize, text: &str) -> bool {
        self.tokens.get(at).is_some_and(|one| one.is(text))
    }

    fn before(&self, at: usize) -> Option<&Token<'s>> {
        self.tokens.get(at.checked_sub(1)?)
    }

    /// `x.pm`, ou `{ pm: … }`.
    fn is_property(&self, at: usize) -> bool {
        let is_after = |marks: [&str; 2]| {
            self.before(at)
                .is_some_and(|one| marks.iter().any(|mark| one.is(mark)))
        };
        is_after([".", "?."]) || is_after(["{", ","]) && self.is(at + 1, ":")
    }

    /// Traite le mot de ce rang. Rend celui où reprendre.
    fn word(&mut self, at: usize) -> usize {
        let token = &self.tokens[at];
        if token.kind != Kind::Word || self.is_property(at) {
            return at;
        }
        let word = token.text;
        if word == "require" {
            self.require(at, at);
            return at;
        }
        if word == "pm" || word == "postman" {
            let chain = self.chain(at);
            if self.declared.contains(word) {
                return self.refuse(word, &chain, 0);
            }
            return if word == "pm" {
                self.pm(at, &chain)
            } else {
                self.postman(at, &chain)
            };
        }
        if self.declared.contains(word) {
            return at;
        }
        if let Some(given) = GIVEN.iter().find(|(name, _)| *name == word) {
            self.libraries.insert(*given);
            return at;
        }
        self.legacy(at, word)
    }

    fn chain(&self, root: usize) -> Chain<'s> {
        let mut chain = Chain {
            names: Vec::new(),
            ends: vec![root],
        };
        let mut at = root + 1;
        loop {
            let (name, end) = if self.is(at, ".") || self.is(at, "?.") {
                let name = self.tokens.get(at + 1).filter(|one| one.kind == Kind::Word);
                (name.map(|one| one.text), at + 1)
            } else if self.is(at, "[") && self.is(at + 2, "]") {
                let tokens: &'s [Token<'s>] = self.tokens;
                (tokens.get(at + 1).and_then(Token::plain), at + 2)
            } else {
                (None, at)
            };
            let Some(name) = name else {
                return chain;
            };
            chain.names.push(name);
            chain.ends.push(end);
            at = end + 1;
        }
    }

    /// Note un appel sans équivalent : `count` noms de plus que la racine, sans ceux écrits entre crochets, qui sont des données.
    fn refuse(&mut self, root: &str, chain: &Chain, count: usize) -> usize {
        let mut name = root.to_owned();
        for (one, end) in chain.names.iter().zip(&chain.ends[1..]).take(count) {
            if self.tokens[*end].kind != Kind::Word {
                break;
            }
            name = format!("{name}.{one}");
        }
        if !self.unknown.contains(&name) && self.unknown.len() < MAX_CITED {
            self.unknown.push(name);
        }
        0
    }

    fn edit(&mut self, range: Range<usize>, text: impl Into<String>) {
        self.edits.push((range, text.into()));
    }

    /// Applique `rule` aux `used` premiers noms. Faux si l'écriture ne s'y prête pas.
    fn apply(&mut self, chain: &Chain, used: usize, rule: Rule) -> bool {
        let (first, last) = (chain.ends[0], chain.ends[used]);
        let start = self.tokens[first].start;
        let end = self.tokens[last].end();
        let open = Some(last + 1).filter(|at| self.is(*at, "("));
        let call = open.and_then(|open| Some((open, self.tokens[open].pair?)));
        match (rule, call) {
            (Rule::Name(text), None) => {
                let assigns = self.tokens.get(last + 1).is_some_and(|one| {
                    let is_comparison =
                        ["==", "===", "!=", "!==", "<=", ">=", "=>"].contains(&one.text);
                    one.kind == Kind::Mark
                        && !is_comparison
                        && (one.text.ends_with('=') || matches!(one.text, "++" | "--"))
                });
                if assigns {
                    return false;
                }
                self.edit(start..end, text);
            }
            (Rule::Call(text), Some(_)) => self.edit(start..end, text),
            (Rule::Whole(text), Some((open, close))) if close == open + 1 => {
                self.edit(start..self.tokens[close].end(), text);
            }
            (Rule::Around(before, after), Some((open, close))) if close > open + 1 => {
                self.edit(start..self.tokens[open].end(), before);
                self.edit(self.tokens[close].start..self.tokens[close].end(), after);
            }
            _ => return false,
        }
        true
    }

    fn pm(&mut self, at: usize, chain: &Chain<'s>) -> usize {
        let done = match chain.names.as_slice() {
            ["test"] => self.test(chain),
            ["expect", ..] => return self.expect(at, chain),
            ["sendRequest"] => {
                let wait = if self.is_statement(at) && self.depths[at] == 0 {
                    "await "
                } else {
                    ""
                };
                self.apply(chain, 1, Rule::Call(format!("{wait}pmSendRequest")))
            }
            ["require"] => {
                self.require(at, chain.ends[1]);
                return at;
            }
            // Traduit, mais signalé : l'export de Postman ne dit pas de quelle requête est cet identifiant.
            ["execution", "runRequest"] => {
                self.refuse("pm", chain, 3);
                self.apply(chain, 2, Rule::Call("pmRunRequest".into()))
            }
            ["response", "to" | "not", ..] => self.assertion(chain, &chain.names[1..], 1),
            ["response", "headers", "get"] if self.is_after => {
                let rule = self.received(chain, 3);
                self.apply(chain, 3, rule)
            }
            names if self.assign(at, chain, names) => true,
            names => {
                if names.first() == Some(&"vault") {
                    self.vault.insert(self.vaulted(chain));
                }
                let found = self
                    .contextual(names)
                    .or_else(|| rule(names, self.is_after));
                found.is_some_and(|(used, rule)| self.apply(chain, used, rule))
            }
        };
        if done {
            at
        } else {
            self.refuse("pm", chain, 3)
        }
    }

    /// Variable du secret que nomme `pm.vault.get('x')`, si son nom est écrit là.
    fn vaulted(&self, chain: &Chain) -> Option<String> {
        let open = chain.ends[2.min(chain.names.len())] + 1;
        let is_whole = self.is(open, "(") && (self.is(open + 2, ")") || self.is(open + 2, ","));
        let name = self.tokens.get(open + 1).filter(|_| is_whole)?.plain()?;
        Some(vault::variable(name))
    }

    /// Règles qui dépendent du script ou de la requête.
    fn contextual(&self, names: &[&str]) -> Option<(usize, Rule)> {
        Some(match names {
            ["response", "json", ..] if self.is_after => (2, Rule::Call("pmJson".into())),
            ["variables", "get", ..] => (2, Rule::Call("pmVariable".into())),
            ["variables", "has", ..] => (
                2,
                Rule::Around("(pmVariable(".into(), ") !== undefined)".into()),
            ),
            ["info", "requestId"] => (2, Rule::Name(Value::from(self.request_id?).to_string())),
            ["info", "eventName"] => {
                let name = if self.is_after {
                    "'test'"
                } else {
                    "'prerequest'"
                };
                (2, Rule::Name(name.into()))
            }
            _ => return None,
        })
    }

    /// Une instruction commence-t-elle ici ? Alors on peut attendre l'envoi, ce que Bruno demande.
    fn is_statement(&self, at: usize) -> bool {
        let Some(last) = self.before(at) else {
            return true;
        };
        match last.kind {
            Kind::Mark => {
                [";", "{", "}"].contains(&last.text)
                    || last.text == ":" && self.is_case(at - 1)
                    || [")", "]"].contains(&last.text) && self.tokens[at].is_first
            }
            Kind::Word => {
                self.tokens[at].is_first
                    && !["return", "await", "void", "typeof"].contains(&last.text)
            }
            _ => self.tokens[at].is_first,
        }
    }

    /// Ces deux points finissent-ils un `case …:` ou un `default:` ?
    fn is_case(&self, colon: usize) -> bool {
        let mut at = colon;
        while let Some(last) = self.before(at) {
            if last.is("case") || last.is("default") {
                return true;
            }
            if ["?", "{", "}", ";", ",", ":"]
                .iter()
                .any(|mark| last.is(mark))
            {
                return false;
            }
            at = last.pair.unwrap_or(at - 1).min(at - 1);
        }
        false
    }

    /// `pm.request.url = valeur` : la fin de l'instruction devient l'argument. Faux si cette valeur sert aussi ailleurs.
    fn assign(&mut self, at: usize, chain: &Chain, names: &[&str]) -> bool {
        let (setter, getter) = match names {
            ["request", "url"] => ("req.setUrl(", "req.getUrl()"),
            ["request", "method"] => ("req.setMethod(", "req.getMethod()"),
            ["request", "body", "raw"] => ("req.setBody(", "req.getBody({ raw: true })"),
            _ => return false,
        };
        let equals = chain.ends[names.len()] + 1;
        let follows = |mark| self.is(at.wrapping_sub(1), mark);
        let is_alone = self.is_statement(at) || follows(")") || follows("else");
        let is_added = self.is(equals, "+=");
        if self.is_after || !is_alone || !is_added && !self.is(equals, "=") {
            return false;
        }
        let mut end = equals + 1;
        while end < self.tokens.len() && !self.ends_value(end) {
            // Un morceau de gabarit ferme l'un et ouvre le suivant.
            while let Some(pair) = self.tokens[end].pair.filter(|pair| *pair > end) {
                end = pair;
            }
            end += 1;
        }
        if end == equals + 1 {
            return false;
        }
        let (before, after) = match is_added {
            true => (format!("{setter}{getter} + ("), "))"),
            false => (setter.to_owned(), ")"),
        };
        let value = self.tokens[equals + 1].start;
        self.edit(self.tokens[at].start..value, before);
        let close = self.tokens[end - 1].end();
        self.edit(close..close, after);
        true
    }

    /// Ce jeton n'est plus dans la valeur : un signe qui la finit, ou le début d'une autre instruction, sans `;` avant elle.
    fn ends_value(&self, at: usize) -> bool {
        let (last, one) = (&self.tokens[at - 1], &self.tokens[at]);
        let is_complete = last.kind != Kind::Mark || [")", "]", "}"].contains(&last.text);
        match one.kind {
            Kind::Mark => {
                [";", ",", ")", "]", "}"].contains(&one.text)
                    || one.is_first && is_complete && ["++", "--", "!", "~"].contains(&one.text)
            }
            Kind::Word => {
                one.is_first && self.is_statement(at) && !["in", "instanceof"].contains(&one.text)
            }
            Kind::Text | Kind::Number => one.is_first && is_complete,
            Kind::Template | Kind::Regex => false,
        }
    }

    /// Valeur d'un en-tête reçu, nommé par le premier argument. `res.getHeader` donne les cookies en liste, Postman le dernier.
    fn received(&self, chain: &Chain, used: usize) -> Rule {
        let name = self.tokens.get(chain.ends[used] + 2);
        match name.and_then(Token::plain) {
            Some(name) if !name.eq_ignore_ascii_case("set-cookie") => {
                Rule::Call("res.getHeader".into())
            }
            _ => Rule::Call("pmHeader".into()),
        }
    }

    /// `pm.test(nom, fonction)`. Une fonction à paramètre attend `done` ; d'une fonction nommée ou rendue par une autre, on ne le sait qu'à
    /// l'exécution.
    fn test(&mut self, chain: &Chain) -> bool {
        let Some(open) = Some(chain.ends[1] + 1).filter(|at| self.is(*at, "(")) else {
            return false;
        };
        let arguments = self.arguments(open);
        let [_, body] = arguments.as_slice() else {
            return false;
        };
        let done = self.apply(chain, 1, Rule::Call("test".into()));
        if done && !self.takes_nothing(body.start) {
            let (start, end) = (body.start, body.end - 1);
            let (start, end) = (self.tokens[start].start, self.tokens[end].end());
            self.edit(start..start, "pmDone(");
            self.edit(end..end, ")");
        }
        done
    }

    /// Une fonction écrite ici, sans paramètre.
    fn takes_nothing(&self, start: usize) -> bool {
        let mut at = start + usize::from(self.is(start, "async"));
        let is_function = self.is(at, "function");
        if is_function {
            at += 1;
            at += usize::from(self.is(at, "*"));
            at += usize::from(!self.is(at, "("));
        }
        let has_none = self.is(at, "(") && self.is(at + 1, ")");
        has_none && (is_function || self.is(at + 2, "=>"))
    }

    /// `pm.expect(pm.response).to…` a les mêmes assertions que `pm.response.to…`.
    fn expect(&mut self, at: usize, chain: &Chain<'s>) -> usize {
        let open = chain.ends[1] + 1;
        let is_response = chain.names.len() == 1
            && ["(", "pm", ".", "response", ")"]
                .iter()
                .zip(open..)
                .all(|(text, at)| self.is(at, text));
        if !is_response {
            let done = matches!(chain.names.as_slice(), ["expect"] | ["expect", "fail"]);
            if done {
                self.edit(
                    self.tokens[at].start..self.tokens[chain.ends[1]].end(),
                    "expect",
                );
                return at;
            }
            return self.refuse("pm", chain, 3);
        }
        let mut rest = self.chain(open + 4);
        rest.ends[0] = at;
        let names = rest.names.clone();
        if !self.assertion(&rest, &names, 0) {
            self.refuse("pm", chain, 1);
        }
        open + 5
    }

    /// `names` : de `to` à la fin. `skipped` : noms de la chaîne avant eux.
    fn assertion(&mut self, chain: &Chain, names: &[&str], skipped: usize) -> bool {
        let is_key = |name: &&str| *name != "not" && !FILLERS.contains(name);
        let Some(rank) = names.iter().position(is_key).filter(|_| self.is_after) else {
            return false;
        };
        let negations = names[..rank].iter().filter(|name| **name == "not").count();
        let is_negated = negations % 2 == 1;
        let to = if is_negated { "to.not" } else { "to" };
        let (key, used) = (names[rank], skipped + rank + 1);
        if key == "responseTime" {
            let subject = Rule::Name(format!("expect(res.getResponseTime()).{to}"));
            return self.apply(chain, used, subject);
        }
        if rank + 1 != names.len() {
            return false;
        }
        if let Some(check) = status_check(key) {
            let check = Rule::Name(format!("expect(res.getStatus()).{to}.{check}"));
            return self.apply(chain, used, check);
        }
        let open = chain.ends[used] + 1;
        let argument = self.tokens.get(open + 1).filter(|_| self.is(open, "("));
        if key == "header" && argument.is_some() {
            return self.has_header(chain, used, to);
        }
        let argument = argument.map(|one| (one.kind, one.text));
        let Some(rule) =
            body_check(key, argument, to, is_negated).or_else(|| status(key, argument?.0, to))
        else {
            return false;
        };
        self.apply(chain, used, rule)
    }

    /// `.header(nom)` ou `.header(nom, valeur)`.
    fn has_header(&mut self, chain: &Chain, used: usize, to: &str) -> bool {
        let open = chain.ends[used] + 1;
        let Rule::Call(getter) = self.received(chain, used) else {
            return false;
        };
        let before = format!("expect({getter}(");
        match self.arguments(open).as_slice() {
            [_] => {
                let rule = Rule::Around(before, format!(")).{to}.exist"));
                self.apply(chain, used, rule)
            }
            [name, value] => {
                let between = self.tokens[name.end - 1].end()..self.tokens[value.start].start;
                let done = self.apply(chain, used, Rule::Around(before, ")".into()));
                if done {
                    self.edit(between, format!(")).{to}.equal("));
                }
                done
            }
            _ => false,
        }
    }

    /// Éléments séparés par des virgules entre ce signe et celui qui le ferme.
    fn arguments(&self, open: usize) -> Vec<Range<usize>> {
        let close = self.tokens[open].pair.unwrap_or(open);
        let mut found = Vec::new();
        let (mut start, mut at) = (open + 1, open + 1);
        while at < close {
            if self.tokens[at].is(",") {
                found.push(start..at);
                start = at + 1;
            }
            // Un morceau de gabarit ferme l'un et ouvre le suivant.
            at = self.tokens[at]
                .pair
                .filter(|pair| *pair > at)
                .unwrap_or(at + 1)
                .max(at + 1);
        }
        if start < close {
            found.push(start..close);
        }
        found
    }

    /// `require('x')`, ou `pm.require('npm:x@1')`. `name` : rang du mot appelé.
    fn require(&mut self, at: usize, name: usize) {
        let (open, library) = (name + 1, name + 2);
        let is_pm = at != name;
        let written = self
            .tokens
            .get(library)
            .filter(|_| self.is(open, "(") && self.is(library + 1, ")"));
        let known = written.and_then(Token::plain).and_then(|written| {
            let bare = written
                .strip_prefix("npm:")
                .filter(|_| is_pm)
                .unwrap_or(written);
            let bare = bare
                .rfind('@')
                .filter(|at| is_pm && *at > 0)
                .map_or(bare, |at| &bare[..at]);
            LIBRARIES.iter().find(|one| **one == bare)
        });
        match known {
            Some(library) if is_pm => {
                let range = self.tokens[at].start..self.tokens[open + 2].end();
                self.edit(range, format!("require('{library}')"));
            }
            Some(_) => {}
            None => {
                let chain = Chain {
                    names: Vec::new(),
                    ends: vec![at],
                };
                self.refuse(if is_pm { "pm.require" } else { "require" }, &chain, 0);
            }
        }
    }

    /// `postman.setEnvironmentVariable(…)`, l'ancienne écriture.
    fn postman(&mut self, at: usize, chain: &Chain) -> usize {
        let name = match chain.names.first().copied().unwrap_or_default() {
            "setEnvironmentVariable" => "bru.setEnvVar",
            "getEnvironmentVariable" => "bru.getEnvVar",
            "clearEnvironmentVariable" => "bru.deleteEnvVar",
            "clearEnvironmentVariables" => "bru.deleteAllEnvVars",
            "setGlobalVariable" => "bru.setGlobalEnvVar",
            "getGlobalVariable" => "bru.getGlobalEnvVar",
            "clearGlobalVariable" => "bru.deleteGlobalEnvVar",
            "clearGlobalVariables" => "bru.deleteAllGlobalEnvVars",
            "getResponseHeader" if self.is_after => {
                let rule = self.received(chain, 1);
                return match self.apply(chain, 1, rule) {
                    true => at,
                    false => self.refuse("postman", chain, 1),
                };
            }
            "setNextRequest" => "bru.runner.setNextRequest",
            "getResponseCookie" if self.is_after => "pmCookies",
            _ => return self.refuse("postman", chain, 1),
        };
        match self.apply(chain, 1, Rule::Call(name.into())) {
            true => at,
            false => self.refuse("postman", chain, 1),
        }
    }

    /// Variables que Postman donnait sans `pm`. Déclarées par le script, elles sont à lui.
    fn legacy(&mut self, at: usize, word: &str) -> usize {
        let chain = self.chain(at);
        let getter = |name: &str, key: &str| Rule::Name(format!("{name}({})", Value::from(key)));
        let (used, rule) = match (word, chain.names.as_slice()) {
            ("tests", _) => {
                self.has_tests = true;
                return at;
            }
            ("responseBody", ["has", ..]) if self.is_after => {
                (1, Rule::Call(format!("{TEXT}.includes")))
            }
            ("responseBody", _) if self.is_after => (0, Rule::Name(TEXT.into())),
            ("responseTime", _) if self.is_after => (0, Rule::Name("res.getResponseTime()".into())),
            ("responseCode", ["code", ..]) if self.is_after => {
                (1, Rule::Name("res.getStatus()".into()))
            }
            ("responseCode", ["name", ..]) if self.is_after => {
                (1, Rule::Name("res.getStatusText()".into()))
            }
            // Sans crochets, la suite pourrait être `responseHeaders.hasOwnProperty`.
            ("responseHeaders", [name, rest @ ..])
                if self.is_after && (rest.is_empty() || self.is(chain.ends[1], "]")) =>
            {
                let is_cookie = name.eq_ignore_ascii_case("set-cookie");
                let read = ["res.getHeader", "pmHeader"][usize::from(is_cookie)];
                (1, getter(read, name))
            }
            // Une liste ordinaire, ici comme chez Postman ; ses fonctions à lui (`one`, `each`…) sont refusées plus bas.
            ("responseCookies", [] | ["length" | "forEach" | "map" | "filter" | "find", ..])
                if self.is_after =>
            {
                (0, Rule::Name("pmCookies()".into()))
            }
            ("environment", [name, ..]) => (1, getter("bru.getEnvVar", name)),
            ("globals", [name, ..]) => (1, getter("bru.getGlobalEnvVar", name)),
            ("data", [name, ..]) => (1, getter("bru.runner.iterationData.get", name)),
            ("request", ["url", ..]) => (1, Rule::Name("req.getUrl()".into())),
            ("request", ["method", ..]) => (1, Rule::Name("req.getMethod()".into())),
            ("request", ["name", ..]) => (1, Rule::Name("req.getName()".into())),
            ("iteration", []) => (0, Rule::Name("(bru.runner.iterationIndex ?? 0)".into())),
            (
                "responseBody" | "responseTime" | "responseCode" | "responseHeaders"
                | "responseCookies" | "environment" | "globals" | "data" | "request" | "iteration"
                | "xml2Json",
                _,
            ) => return self.refuse(word, &chain, 1),
            _ => return at,
        };
        match self.apply(&chain, used, rule) {
            true => at,
            false => self.refuse(word, &chain, 1),
        }
    }
}
