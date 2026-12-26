//! Passages sensibles d'un texte : mots de passe d'une adresse, valeurs dont le nom parle.

use super::is_telling;
use crate::convert::postman::without_names;
use crate::sensitive;
use std::ops::Range;

/// Remplace chaque passage sensible d'un texte, ou d'une adresse. `None` : il n'y en a pas.
pub(super) fn replace(
    text: &str,
    is_address: bool,
    mut by: impl FnMut(&str, &str) -> String,
) -> Option<String> {
    let mut found = Vec::new();
    // La ponctuation d'un nom de variable ne coupe rien.
    let mask = without_names(text);
    accounts(&mask, is_address, &mut found);
    match is_address {
        true => address_pairs(&mask, &mut found),
        false => {
            pairs(&mask, &mut found);
            parts(&mask, &mut found);
        }
    }
    quoted_pairs(&mask, &mut found);
    // Vide, ou la suite de `==` : une comparaison, la fin d'un base64.
    found.retain(|(range, _)| mask[range.clone()].bytes().any(|byte| byte != b'='));
    // Le plus long d'abord : un passage peut en contenir un autre.
    found.sort_by_key(|(range, _)| (range.start, usize::MAX - range.end));
    let mut replaced = String::new();
    let mut from = 0;
    for (range, hint) in &found {
        // Ce qui dépasse d'un passage déjà pris est caché aussi.
        let start = range.start.max(from);
        if start < range.end {
            replaced.push_str(&text[from..start]);
            replaced.push_str(&by(hint, &text[start..range.end]));
            from = range.end;
        }
    }
    (!found.is_empty()).then(|| replaced + &text[from..])
}

/// Passage sensible, et de quoi nommer sa variable.
type Passage<'t> = (Range<usize>, &'t str);

fn is_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '\\' | '`')
}

/// Mot de passe de `schéma://nom:mot@hôte`. Seul, le nom est souvent un jeton, sur le web : `ssh://git@…` n'en porte pas.
fn accounts<'t>(text: &'t str, is_address: bool, found: &mut Vec<Passage<'t>>) {
    for (at, _) in text.match_indices("://") {
        let is_scheme = |byte: &u8| byte.is_ascii_alphanumeric() || b"+-.".contains(byte);
        let scheme = text.as_bytes()[..at].iter().rev();
        let scheme = at - scheme.take_while(|byte| is_scheme(byte)).count();
        let mut web = ["http", "https"].iter();
        let is_web = web.any(|known| text[scheme..at].eq_ignore_ascii_case(known));
        let start = at + "://".len();
        let rest = &text[start..];
        let end = rest.find(|c| matches!(c, '/' | '?' | '#') || !is_address && is_end(c));
        let mut authority = &rest[..end.unwrap_or(rest.len())];
        if text[..scheme].ends_with('=') {
            // La valeur d'un paramètre s'arrête au suivant, où un courriel a aussi son `@`.
            authority = &authority[..form_end(authority)];
        }
        let Some(account) = authority.rfind('@') else {
            continue;
        };
        found.push(match authority[..account].find(':') {
            Some(colon) if colon + 1 < account => (start + colon + 1..start + account, "password"),
            _ if !is_web => continue,
            colon => (start..start + colon.unwrap_or(account), "token"),
        });
    }
}

/// Fin d'une valeur de formulaire : le premier `&nom=`, ou la fin de la ligne. Un `&` seul peut être dans un mot de passe.
fn form_end(text: &str) -> usize {
    let mut from = 0;
    while let Some(at) = text[from..].find(['&', '\n', '\r']).map(|at| from + at) {
        from = at + 1;
        if !text[at..].starts_with('&') || starts_a_pair(&text[from..]) {
            return at;
        }
    }
    text.len()
}

fn starts_a_pair(text: &str) -> bool {
    let end = text.find(|c: char| matches!(c, '=' | '&') || c.is_whitespace());
    end.is_some_and(|end| text[end..].starts_with('='))
}

/// Ce qui peut précéder `nom=valeur` dans une adresse. Les trois derniers viennent de son début, dont le mot de passe passerait
/// sinon dans le nom de la variable.
const BEFORE_NAME: [char; 7] = ['?', '&', ';', '#', '/', ':', '@'];

/// Au-delà, ce qui précède un `=` n'est pas un nom.
const MAX_WRITTEN_NAME: usize = 100;

/// `nom=valeur` dans une adresse. Un outil la montre telle qu'on l'a écrite : des blancs peuvent être dans le nom et la valeur.
fn address_pairs<'t>(text: &'t str, found: &mut Vec<Passage<'t>>) {
    let mut from = 0;
    // Fin du dernier passage. Ce qu'il contient est déjà pris : le relire prendrait un temps au carré de sa longueur.
    let mut taken = 0;
    for (at, _) in text.match_indices('=') {
        if at < taken {
            continue;
        }
        let near = text[from..at].trim_end_matches(is_blank);
        let name = match near.contains(BEFORE_NAME) {
            true => near.rsplit(BEFORE_NAME).next(),
            // On est dans la valeur d'un autre.
            false => near.rsplit(char::is_whitespace).next(),
        };
        let name = name.unwrap_or_default();
        let before = text[..from + near.len() - name.len()].chars().next_back();
        from = at + 1;
        let is_key = name == "key" && matches!(before, Some('?' | '&'));
        if name.len() > MAX_WRITTEN_NAME || !(is_key || is_telling(name)) {
            continue;
        }
        let rest = &text[from..];
        let end = match before {
            // `;nom=valeur` est dans le chemin.
            Some(';') => rest.find(['/', '?', ';', '#']),
            _ => rest.find(['&', '#']),
        };
        taken = from + end.unwrap_or(rest.len());
        found.push((from..taken, name));
    }
}

/// Blanc d'une ligne.
fn is_blank(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\n' | '\r')
}

/// `nom=valeur` dans un texte quelconque ; `nom: valeur` aussi, entre guillemets ou après `Bearer`. Une ligne qui commence par
/// `nom=` est un formulaire ou un réglage : la valeur va jusqu'au couple suivant ou à la fin de la ligne.
fn pairs<'t>(text: &'t str, found: &mut Vec<Passage<'t>>) {
    let mut from = 0;
    // Voir `address_pairs`.
    let mut taken = 0;
    let mut is_form = false;
    for (at, sign) in text.match_indices(['=', ':']) {
        if at < taken {
            continue;
        }
        let near = &text[from..at];
        let line = near.rfind(['\n', '\r']).map(|end| end + 1);
        if let Some(line) = line.or((from == 0).then_some(0)) {
            let is_other = |c| is_end(c) || matches!(c, '/' | '?' | '{' | '(');
            is_form = sign == "=" && !near[line..].trim_matches(is_blank).contains(is_other);
        }
        from = at + 1;
        let Some((name, is_query)) = written_name(near) else {
            continue;
        };
        let rest = text[from..].trim_start_matches(is_blank);
        let is_value = match sign {
            "=" => is_form || is_query || !rest.starts_with('='),
            _ => opening(rest) > 0 || after_word(rest).is_some(),
        };
        if is_value {
            let start = text.len() - rest.len();
            let value = value(rest, is_form, is_query);
            taken = start + value.end;
            found.push((start + value.start..taken, name));
        }
    }
}

/// Nom qui parle à la fin de `text`, guillemets retirés. Et s'il est dans les paramètres d'une adresse.
fn written_name(text: &str) -> Option<(&str, bool)> {
    let text = text.trim_end_matches(|c| is_blank(c) || matches!(c, '"' | '\'' | '`' | '\\'));
    let is_in_name = |c: char| c.is_alphanumeric() || "_-.[]%\0".contains(c);
    let (before, mut name) = text.split_at(text.trim_end_matches(is_in_name).len());
    let mut is_query = ["?", "&", "&amp;"]
        .iter()
        .any(|sign| before.ends_with(sign));
    if before.ends_with('\\') {
        // `\nnom` ou `\u0026nom`, dans un JSON.
        let after_sign = name.strip_prefix("u0026");
        is_query |= after_sign.is_some();
        let after_line = name
            .strip_prefix(['n', 'r', 't'])
            .filter(|name| is_telling(name));
        name = after_sign.or(after_line).unwrap_or(name);
    }
    let is_key = name == "key" && is_query;
    (name.len() <= MAX_WRITTEN_NAME && (is_key || is_telling(name))).then_some((name, is_query))
}

/// Début du jeton de `Bearer abc`.
fn after_word(text: &str) -> Option<usize> {
    let (word, rest) = text.split_at(text.find(|c: char| !c.is_ascii_alphabetic())?);
    let token = rest.trim_start_matches(is_blank);
    (sensitive::is_scheme(word) && token.len() < rest.len()).then(|| text.len() - token.len())
}

/// Place de la valeur au début de `text`, sans les guillemets qui l'entourent. `is_query` : dans les paramètres d'une adresse,
/// qu'un `#` termine.
fn value(text: &str, is_form: bool, is_query: bool) -> Range<usize> {
    let start = opening(text);
    let mark = &text[..start];
    if let Some(length) = text[start..].find(mark).filter(|_| start > 0) {
        let end = start + length;
        let after = text[end + start..].trim_start_matches(is_blank);
        let is_alone = after.is_empty() || after.starts_with(['&', '\n', '\r']);
        if is_alone || !is_form && !text[start..end].contains('\n') {
            return start..end;
        }
    }
    if is_form {
        return 0..text[..form_end(text)].trim_end_matches(is_blank).len();
    }
    start..start + word_end(&text[start..], is_query)
}

/// Longueur du guillemet qui ouvre une valeur, `\"` si le texte est lui-même entre guillemets. 0 : il n'y en a pas, ou c'est la
/// fin d'un texte (`"?nom=" + valeur`).
///
/// shortcut: une valeur entre guillemets qui commence par un signe de `is_closing` n'est donc pas vue ailleurs que dans un JSON.
/// F-SEC-04 (phase 3) examinera les valeurs.
fn opening(text: &str) -> usize {
    let mark = text.strip_prefix('\\').unwrap_or(text);
    let Some(value) = mark.strip_prefix(['"', '\'', '`']) else {
        return 0;
    };
    let is_closing = ['+', '.', ',', ')', ':', ';', ']', '}', '>'];
    match value.trim_start().starts_with(is_closing) {
        true => 0,
        false => text.len() - value.len(),
    }
}

/// Fin d'une valeur au milieu d'une ligne.
fn word_end(text: &str, is_query: bool) -> usize {
    let from = after_word(text).unwrap_or_default();
    let is_end = |(at, c): &(usize, char)| {
        let next = || &text[from + at + 1..];
        match c {
            // `\n` ou `\"`, dans un JSON.
            '\\' => next().starts_with(['n', 'r', 't', 'u', '"', '\'', '`']),
            '&' => is_query || starts_a_pair(next()),
            '#' => is_query,
            c => *c == ';' || is_end(*c),
        }
    };
    let end = text[from..].char_indices().find(is_end);
    let end = end.map_or(text.len(), |(at, _)| from + at);
    // Ponctuation de la phrase.
    text[..end].trim_end_matches([',', '.', ')']).len()
}

/// `"nom": "valeur"` ou `"nom": 123`, comme en JSON. La valeur garde ses échappements.
fn quoted_pairs<'t>(text: &'t str, found: &mut Vec<Passage<'t>>) {
    let bytes = text.as_bytes();
    let blanks = |from: usize| {
        let rest = bytes[from..].iter();
        from + rest.take_while(|byte| byte.is_ascii_whitespace()).count()
    };
    let mut name: Option<Range<usize>> = None;
    let mut at = 0;
    while let Some(open) = memchr::memchr(b'"', &bytes[at..]).map(|open| at + open) {
        let Some(end) = end_of_string(bytes, open + 1) else {
            return;
        };
        let string = open + 1..end;
        let is_value = name.take().filter(|name| is_telling(&text[name.clone()]));
        if let Some(name) = is_value {
            found.push((string.clone(), &text[name]));
        }
        at = end + 1;
        let colon = blanks(at);
        if bytes.get(colon) == Some(&b':') {
            let value = blanks(colon + 1);
            let first = bytes.get(value).copied().unwrap_or_default();
            if (first.is_ascii_digit() || first == b'-') && is_telling(&text[string.clone()]) {
                let is_part = |byte: &u8| byte.is_ascii_digit() || b"+-.eE".contains(byte);
                let number = bytes[value..].iter();
                let end = value + number.take_while(|byte| is_part(byte)).count();
                found.push((value..end, &text[string.clone()]));
            }
            at = value;
            name = (first == b'"').then_some(string);
        }
    }
}

/// Champs d'un corps `multipart/form-data`, tel qu'un navigateur le copie : `name="nom"` dans les en-têtes d'une partie, puis une
/// ligne vide et la valeur, jusqu'à la ligne qui sépare les parties. Une clé PEM en a d'autres, qui commencent aussi par `--`.
fn parts<'t>(text: &'t str, found: &mut Vec<Passage<'t>>) {
    let (mut mark, mut name) = (None, None);
    let mut at = 0;
    while at < text.len() {
        let end = text[at..].find('\n').map_or(text.len(), |end| at + end + 1);
        let line = text[at..end].trim_end();
        at = end;
        if line.starts_with("--") {
            (mark, name) = (Some(line), None);
        } else if !line.is_empty() {
            name = name.or_else(|| part_name(line).filter(|_| mark.is_some()));
        } else if let (Some(mark), Some(name)) = (mark.take(), name.take()) {
            let value = &text[at..];
            let next = value.find(&format!("\n{mark}")).unwrap_or(value.len());
            if is_telling(name) {
                let value = value[..next].trim_end_matches('\r');
                found.push((at..at + value.len(), name));
            }
            at += next;
        }
    }
}

/// Nom du champ, dans `Content-Disposition: form-data; name="nom"`, ou `name*=UTF-8''nom` d'un autre outil qu'un navigateur. Des deux,
/// celui qui parle.
fn part_name(line: &str) -> Option<&str> {
    let (header, value) = line.split_once(':')?;
    let is_own = header.eq_ignore_ascii_case("content-disposition");
    let attributes = value.split(';').map(str::trim).filter(|_| is_own);
    let attributes = attributes.filter_map(|one| one.split_once('='));
    let mut names = attributes.filter_map(|(key, name)| match key {
        key if key.eq_ignore_ascii_case("name") => Some(name.trim_matches('"')),
        key if key.eq_ignore_ascii_case("name*") => name.rsplit('\'').next(),
        _ => None,
    });
    let first = names.next()?;
    Some(names.find(|name| is_telling(name)).unwrap_or(first))
}

fn end_of_string(bytes: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        at += memchr::memchr2(b'"', b'\\', bytes.get(at..)?)?;
        if bytes[at] == b'"' {
            return Some(at);
        }
        at += 2;
    }
}
