//! Noms que le script déclare, et profondeur de ses fonctions. Une passe chacun : un script hostile ne coûte pas plus cher.

use super::tokens::{Kind, Token};
use std::collections::HashSet;

/// Mots suivis de `(…) {` sans être une fonction.
const BLOCKS: [&str; 5] = ["if", "for", "while", "switch", "with"];

/// Noms déclarés n'importe où : variables, fonctions, paramètres, et affectations sans déclaration. Large exprès : un nom de trop
/// ne change que l'écriture, un nom de moins changerait le sens.
pub(super) fn declared<'s>(tokens: &[Token<'s>]) -> HashSet<&'s str> {
    let mut found = HashSet::new();
    for (at, token) in tokens.iter().enumerate() {
        let next = tokens.get(at + 1);
        let before = at.checked_sub(1).map(|at| &tokens[at]);
        if token.kind == Kind::Word {
            let is_generator = at > 1 && tokens[at - 1].is("*") && tokens[at - 2].is("function");
            let is_property = before.is_some_and(|one| one.is(".") || one.is("?."));
            let is_named =
                before.is_some_and(|one| one.is("function") || one.is("class")) || is_generator;
            let is_assigned = next.is_some_and(|one| one.is("=") || one.is("=>"));
            if !is_property && (is_named || is_assigned) {
                found.insert(token.text);
            }
            if !is_property && ["const", "let", "var"].contains(&token.text) {
                variables(tokens, at + 1, &mut found);
            }
        }
        if token.is("(")
            && token
                .pair
                .is_some_and(|close| has_parameters(tokens, at, close))
        {
            words(tokens, at, &mut found);
        }
    }
    found
}

/// `a, { b: c } = d, e`, jusqu'à la fin de l'instruction.
fn variables<'s>(tokens: &[Token<'s>], start: usize, found: &mut HashSet<&'s str>) {
    let mut is_name = true;
    let mut at = start;
    while let Some(token) = tokens.get(at) {
        let is_end = token.is_first && !is_name && !token.is(",") && !token.is("=") && at > start;
        if token.is(";")
            || token.is("of")
            || token.is("in")
            || is_end && !continues(&tokens[at - 1])
        {
            return;
        }
        if token.is(")") || token.is("}") || token.is("]") {
            return;
        }
        if is_name {
            match token.pair.filter(|close| *close > at) {
                Some(_) => words(tokens, at, found),
                None => drop(found.insert(token.text)),
            }
        }
        is_name = token.is(",");
        at = token.pair.filter(|pair| *pair > at).unwrap_or(at) + 1;
    }
}

/// La ligne suivante prolonge-t-elle celle-ci ?
fn continues(last: &Token) -> bool {
    last.kind == Kind::Mark && ![")", "]", "}", "++", "--"].contains(&last.text)
}

fn words<'s>(tokens: &[Token<'s>], open: usize, found: &mut HashSet<&'s str>) {
    let close = tokens[open].pair.unwrap_or(open);
    let inner = tokens[open..close]
        .iter()
        .filter(|one| one.kind == Kind::Word);
    found.extend(inner.map(|one| one.text));
}

/// `(a, b) =>`, `function (a) {`, `catch (e) {`.
fn has_parameters(tokens: &[Token], open: usize, close: usize) -> bool {
    match tokens.get(close + 1) {
        Some(next) if next.is("=>") => true,
        Some(next) if next.is("{") => !is_block(tokens, open),
        _ => false,
    }
}

fn is_block(tokens: &[Token], open: usize) -> bool {
    open.checked_sub(1)
        .is_some_and(|at| BLOCKS.iter().any(|word| tokens[at].is(word)))
}

/// Nombre de fonctions autour de chaque élément.
pub(super) fn depths(tokens: &[Token]) -> Vec<u32> {
    let mut depth = 0;
    let mut found = Vec::with_capacity(tokens.len());
    for (at, token) in tokens.iter().enumerate() {
        if token.is("{") && is_function(tokens, at) {
            depth += 1;
        }
        found.push(depth);
        if token.is("}") && token.pair.is_some_and(|open| is_function(tokens, open)) {
            depth -= 1;
        }
    }
    found
}

fn is_function(tokens: &[Token], open: usize) -> bool {
    let Some(before) = open.checked_sub(1).map(|at| &tokens[at]) else {
        return false;
    };
    let is_catch = |at: usize| tokens[at].is("catch");
    before.is("=>")
        || before.is(")")
            && before.pair.is_some_and(|open| {
                !is_block(tokens, open) && !open.checked_sub(1).is_some_and(is_catch)
            })
}
