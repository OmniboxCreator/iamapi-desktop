//! Tête de la réponse HTTP/1.1, telle que reçue. hyper en écarte des lignes sans le dire : la comparer
//! à ce qu'il rend permet de les signaler.

use http::{HeaderMap, HeaderName};
use std::collections::{HashMap, VecDeque};

#[derive(Default)]
pub(super) struct ReceivedHead {
    bytes: Vec<u8>,
    is_complete: bool,
}

impl ReceivedHead {
    /// À appeler à chaque lecture. Ce qui suit la tête n'est pas gardé ; hyper borne la tête elle-même.
    pub fn push(&mut self, read: &[u8]) {
        if self.is_complete {
            return;
        }
        // La ligne vide peut être à cheval sur deux lectures.
        let mut from = self.bytes.len().saturating_sub(2);
        self.bytes.extend_from_slice(read);
        while let Some(end) = end_of_head(&self.bytes, from) {
            if !is_provisional(&self.bytes) {
                self.bytes.truncate(end);
                self.is_complete = true;
                return;
            }
            self.bytes.drain(..end);
            from = 0;
        }
    }

    /// Le serveur a répondu à une requête en clair par une alerte TLS.
    pub fn is_tls_alert(&self) -> bool {
        self.bytes.starts_with(&[0x15, 3])
    }

    /// Noms de `kept`, dans son ordre, tels que le serveur les a écrits.
    pub fn names(&self, kept: &HeaderMap) -> Vec<String> {
        let mut written: HashMap<String, VecDeque<&str>> = HashMap::new();
        for line in self.bytes.split(|&byte| byte == b'\n').skip(1) {
            let name = line.split(|&byte| byte == b':').next().unwrap_or_default();
            // Une suite de ligne commence par un blanc : ce n'est pas un nom.
            if let Ok(name) = std::str::from_utf8(name.trim_ascii_end()) {
                let same = written.entry(name.to_ascii_lowercase()).or_default();
                same.push_back(name);
            }
        }
        let name = |name: &HeaderName| {
            let found = written.get_mut(name.as_str());
            let found = found.and_then(VecDeque::pop_front);
            found.unwrap_or(name.as_str()).to_owned()
        };
        kept.iter().map(|(name, _)| name).map(name).collect()
    }

    /// Lignes absentes de `kept`, les en-têtes rendus par hyper.
    pub fn discarded(&self, kept: &HeaderMap) -> Vec<Vec<u8>> {
        let mut lines: Vec<Vec<u8>> = Vec::new();
        for line in self.bytes.split(|&byte| byte == b'\n').skip(1) {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            match lines.last_mut() {
                // Suite de la valeur précédente (RFC 9112, section 5.2).
                Some(previous) if line.starts_with(b" ") || line.starts_with(b"\t") => {
                    previous.extend(line);
                }
                _ => lines.push(line.to_vec()),
            }
        }
        lines.retain(|line| !line.is_empty() && !is_kept(line, kept));
        lines
    }
}

/// Position qui suit la première ligne vide. Comme hyper, accepte `\n` sans `\r`.
fn end_of_head(bytes: &[u8], from: usize) -> Option<usize> {
    (from..bytes.len()).find_map(|at| match bytes[at..] {
        [b'\n', b'\n', ..] => Some(at + 2),
        [b'\n', b'\r', b'\n', ..] => Some(at + 3),
        _ => None,
    })
}

/// 100, 103 : la vraie réponse suit. 101 est la réponse.
fn is_provisional(head: &[u8]) -> bool {
    let mut words = head.split(|&byte| byte == b' ');
    let status = words.nth(1).unwrap_or_default();
    status.starts_with(b"1") && !status.starts_with(b"101")
}

fn is_kept(line: &[u8], kept: &HeaderMap) -> bool {
    let Some(colon) = line.iter().position(|&byte| byte == b':') else {
        return false;
    };
    let is_readable = |&byte: &u8| byte == b'\t' || !byte.is_ascii_control();
    let name = HeaderName::from_bytes(line[..colon].trim_ascii_end());
    line[colon..].iter().all(is_readable) && name.is_ok_and(|name| kept.contains_key(name))
}
