//! Valeurs sensibles écrites dans un script. Seules ses chaînes et ses commentaires sont regardés : `token = pm.response…` est du
//! code, pas un secret.
//!
//! Comme dans [`crate::convert::import::hide`], le nom décide. S'y ajoutent les clés données à une fonction de signature, et ce qui
//! se reconnaît seul : un jeton JWT, une clé privée, `Bearer` ou `Basic` suivi d'une valeur. Une clé sous un nom banal n'est pas vue.

use super::tokens::{self, Kind, Source, Token};
use crate::convert::import::hide::{Hider, is_plain, is_telling};
use crate::sensitive::is_scheme;
use std::ops::Range;

/// Éléments relus avant une chaîne pour trouver son nom.
const MAX_BACK: usize = 24;
/// Une valeur plus courte est trop banale pour se reconnaître sans son nom.
const MIN_LENGTH: usize = 8;

#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Une chaîne, entre ses guillemets.
    Text,
    Template,
    /// Une clé d'objet : aucun appel ne peut la remplacer.
    Key,
    Comment,
}

struct Literal {
    range: Range<usize>,
    hint: Option<String>,
    place: Place,
}

pub(super) struct Hidden {
    pub code: String,
    /// Le script lit au coffre chaque valeur qui y est partie : il marche comme avant.
    pub is_whole: bool,
}

/// `code`, où chaque valeur sensible est devenue une variable secrète. `None` : il n'y en a pas.
pub(super) fn hide(code: &str, source: &Source, hider: &mut Hider) -> Option<Hidden> {
    let mut literals = Vec::new();
    collect(source, 0, &mut literals);
    for comment in &source.comments {
        in_comment(code, comment, &mut literals);
    }
    literals.sort_by_key(|one| one.range.start);
    let texts: Vec<_> = literals
        .iter()
        .map(|one| (one.hint.clone(), &code[one.range.clone()]))
        .collect();
    let hidden = hider.literals(&texts);
    if hidden.iter().all(Option::is_none) {
        return None;
    }
    let hidden: Vec<_> = literals
        .iter()
        .zip(hidden)
        .filter_map(|(one, text)| Some((one, text?)))
        .collect();
    // Un `{{nom}}` déjà là serait remplacé avec le nôtre, et le coffre a reçu les échappements tels qu'écrits.
    let is_readable = |one: &Literal| match one.place {
        Place::Comment => true,
        Place::Key => false,
        _ => !code[one.range.clone()].contains(['\\', '{']),
    };
    let is_whole = hidden.iter().all(|(one, _)| is_readable(one));
    let mut out = String::new();
    let mut at = 0;
    for (one, text) in hidden {
        let mut range = one.range.clone();
        let mut text = text;
        if is_whole && one.place == Place::Text {
            range = range.start - 1..range.end + 1;
            let quote = &code[range.start..range.start + 1];
            text = format!("bru.interpolate({quote}{text}{quote})");
        } else if is_whole && one.place == Place::Template {
            text = text
                .replace("{{", "${bru.interpolate('{{")
                .replace("}}", "}}')}");
        }
        out.push_str(&code[at..range.start]);
        out.push_str(&text);
        at = range.end;
    }
    let code = out + &code[at..];
    Some(Hidden { code, is_whole })
}

/// `offset` : place de ces éléments dans le script.
fn collect(source: &Source, offset: usize, found: &mut Vec<Literal>) {
    let tokens = &source.tokens;
    let is = |at: usize, marks: &[&str]| {
        let one = tokens.get(at);
        one.is_some_and(|one| marks.iter().any(|mark| one.is(mark)))
    };
    for (at, token) in tokens.iter().enumerate() {
        let (before, after) = match token.kind {
            Kind::Text => (1, 1),
            Kind::Template => (1, if token.text.ends_with("${") { 2 } else { 1 }),
            _ => continue,
        };
        let range = token.start + before..token.end() - after;
        let text = &token.text[before..token.text.len() - after];
        let is_key = is(at + 1, &[":"]) && is(at.wrapping_sub(1), &["{", ","]);
        found.push(Literal {
            hint: hint(tokens, at).or_else(|| alone(text)),
            range: range.start + offset..range.end + offset,
            place: match token.kind {
                Kind::Template => Place::Template,
                _ if is_key => Place::Key,
                _ => Place::Text,
            },
        });
    }
}

/// Du code mis en commentaire se lit comme du code ; une phrase, mot à mot.
fn in_comment(code: &str, comment: &Range<usize>, found: &mut Vec<Literal>) {
    let text = &code[comment.clone()];
    let inner = text[2..].strip_suffix("*/").unwrap_or(&text[2..]);
    let start = comment.start + 2;
    if let Some(source) = tokens::read(inner) {
        let known = found.len();
        collect(&source, start, found);
        let new = found[known..].iter_mut();
        new.for_each(|one| one.place = Place::Comment);
    }
    for word in inner.split_whitespace() {
        let place = start + (word.as_ptr() as usize - inner.as_ptr() as usize);
        let (name, value) = word.split_once(['=', ':']).unwrap_or(("", word));
        let is_value = value.len() >= MIN_LENGTH
            && !value.contains(['"', '\'', '`', '(', '{'])
            && !is_plain(value);
        let hint = match is_telling(name) && is_value {
            true => Some(name.to_owned()),
            false => alone(value),
        };
        if hint.is_some() {
            let range = place + word.len() - value.len()..place + word.len();
            if !found
                .iter()
                .any(|one| one.range.start < range.end && range.start < one.range.end)
            {
                let place = Place::Comment;
                found.push(Literal { range, hint, place });
            }
        }
    }
}

/// Ce qui se reconnaît sans nom.
fn alone(text: &str) -> Option<String> {
    if text.contains("PRIVATE KEY-----") {
        return Some("private_key".into());
    }
    let is_long = |word: &str| {
        word.len() >= MIN_LENGTH && !word.contains(char::is_whitespace) && !word.contains("{{")
    };
    let is_jwt = text.starts_with("eyJ") && text.matches('.').count() == 2 && is_long(text);
    let is_credential = text
        .split_once(' ')
        .is_some_and(|(scheme, rest)| is_scheme(scheme) && is_long(rest));
    (is_jwt || is_credential).then(|| "token".into())
}

/// Nom sous lequel cette chaîne est écrite, s'il parle.
fn hint(tokens: &[Token], at: usize) -> Option<String> {
    let before = |back: usize| at.checked_sub(back).map(|at| &tokens[at]);
    let last = before(1)?;
    let name = match last.text {
        "=" | ":" => named(tokens, at - 1),
        "," => return argument(tokens, at),
        "(" => return only_argument(tokens, at),
        "==" | "===" | "!=" | "!==" => before(2).filter(|_| is_unusual(&tokens[at])).and_then(told),
        "||" | "??" | "+" => assigned(tokens, at),
        _ => None,
    };
    name.filter(|name| is_telling(name)).map(str::to_owned)
}

fn told<'t>(token: &'t Token) -> Option<&'t str> {
    match token.kind {
        Kind::Word => Some(token.text),
        _ => token.plain(),
    }
}

/// Ni `"undefined"`, ni `"string"` : une comparaison à un mot ordinaire n'est pas un secret.
fn is_unusual(token: &Token) -> bool {
    let text = token.text.trim_matches(['"', '\'', '`']);
    text.len() >= MIN_LENGTH && !is_plain(text)
}

/// Nom à gauche de ce `=` ou de ce `:`. Pour `{ key: 'X', value: '…' }`, c'est `X`.
fn named<'t>(tokens: &'t [Token], sign: usize) -> Option<&'t str> {
    let last = &tokens[sign.checked_sub(1)?];
    if last.is("]") {
        return tokens[last.pair?..sign].get(1).and_then(told);
    }
    let name = told(last)?;
    if name != "value" {
        return Some(name);
    }
    let start = sign.saturating_sub(MAX_BACK);
    let near = &tokens[start..tokens.len().min(sign + MAX_BACK)];
    let sibling = near.windows(3).enumerate().find(|(rank, three)| {
        let (from, to) = (start + *rank, sign);
        let between = &tokens[from.min(to)..from.max(to)];
        (three[0].is("key") || three[0].is("name"))
            && three[1].is(":")
            && !between.iter().any(|one| one.is("{") || one.is("}"))
    });
    sibling.and_then(|(_, three)| three[2].plain())
}

/// `const token = x || '…'`, sans entrer dans un appel.
fn assigned<'t>(tokens: &'t [Token], at: usize) -> Option<&'t str> {
    let start = at.saturating_sub(MAX_BACK);
    for rank in (start..at).rev() {
        match tokens[rank].text {
            "=" | ":" => return named(tokens, rank),
            "(" | "{" | "[" | "," | ";" => return None,
            _ => {}
        }
    }
    None
}

/// `set('token', '…')`, `HmacSHA256(texte, '…')`.
fn argument(tokens: &[Token], at: usize) -> Option<String> {
    let first = &tokens[at.checked_sub(2)?];
    if first.kind == Kind::Text && tokens[at.checked_sub(3)?].is("(") {
        // `HmacSHA256('texte', '…')` : ce premier texte ne nomme rien, la fonction si.
        if let Some(name) = first.plain().filter(|name| is_telling(name)) {
            return Some(name.to_owned());
        }
    }
    let mut rank = at - 1;
    for _ in 0..MAX_BACK {
        rank = rank.checked_sub(1)?;
        let one = &tokens[rank];
        if one.is("(") {
            let called = tokens.get(rank.checked_sub(1)?)?.text;
            let signs = called.starts_with("Hmac")
                || ["encrypt", "decrypt", "sign", "verify"].contains(&called);
            return signs.then(|| "secret_key".to_owned());
        }
        rank = one.pair.filter(|pair| *pair < rank).unwrap_or(rank);
    }
    None
}

/// `btoa('nom:mot de passe')`, et `expect(x.token).to.equal('…')`.
fn only_argument(tokens: &[Token], at: usize) -> Option<String> {
    let called = tokens.get(at.checked_sub(2)?)?.text;
    if ["btoa", "parse", "from"].contains(&called) {
        let is_account = tokens[at].plain()?.split_once(':');
        let is_account = is_account.is_some_and(|(name, word)| {
            !name.contains(['{', '/', ' ']) && !word.is_empty() && !word.starts_with("//")
        });
        return is_account.then(|| "account".to_owned());
    }
    let compares = [
        "equal", "equals", "eql", "eq", "include", "contain", "contains",
    ]
    .contains(&called);
    if !compares || !is_unusual(&tokens[at]) {
        return None;
    }
    let near = tokens[at.saturating_sub(MAX_BACK)..at].iter().rev();
    let told = near
        .take_while(|one| !one.is(";") && !one.is("{") && !one.is("}"))
        .filter_map(told)
        .find(|name| is_telling(name));
    told.map(str::to_owned)
}
