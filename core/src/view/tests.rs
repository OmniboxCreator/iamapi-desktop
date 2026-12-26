use super::*;
use crate::vault::Secret;
use std::ops::{Deref, DerefMut};
use tempfile::TempDir;

mod folding;
mod kinds;
mod measures;
mod reading;
mod searching;

/// Une vue et le dossier où elle est écrite.
struct Shown {
    view: View,
    folder: TempDir,
}

impl Deref for Shown {
    type Target = View;
    fn deref(&self) -> &View {
        &self.view
    }
}

impl DerefMut for Shown {
    fn deref_mut(&mut self) -> &mut View {
        &mut self.view
    }
}

impl Shown {
    fn all(&mut self) -> Vec<Row> {
        self.rows(0, usize::MAX).unwrap()
    }

    fn texts(&mut self) -> Vec<String> {
        self.all().into_iter().map(|row| row.text).collect()
    }

    fn text(&mut self) -> String {
        self.copy(None).unwrap().unwrap()
    }
}

/// `kind` et format d'une vue ; largeur de 40.
const JSON: (BodyKind, ResponseFormat) = (BodyKind::Json, ResponseFormat::Pretty);
const XML: (BodyKind, ResponseFormat) = (BodyKind::Xml, ResponseFormat::Pretty);
const RAW: (BodyKind, ResponseFormat) = (BodyKind::Text, ResponseFormat::Raw);

fn show(body: impl AsRef<[u8]>, how: (BodyKind, ResponseFormat)) -> Shown {
    show_as(body, None, how, None)
}

fn masked(body: impl AsRef<[u8]>, how: (BodyKind, ResponseFormat), secrets: &[&str]) -> Shown {
    show_as(body, None, how, Some(&redactor(secrets)))
}

fn redactor(secrets: &[&str]) -> Redactor {
    let secrets: Vec<_> = secrets.iter().map(|text| Secret::new(*text)).collect();
    Redactor::new(&secrets)
}

fn show_as(
    body: impl AsRef<[u8]>,
    content_type: Option<&str>,
    (kind, format): (BodyKind, ResponseFormat),
    redactor: Option<&Redactor>,
) -> Shown {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("corps");
    std::fs::write(&path, body).unwrap();
    let wanted = Wanted {
        body: &path,
        content_type,
        kind,
        format,
        columns: 40,
        redactor,
        folder: folder.path(),
    };
    let view = View::build(&wanted, &AtomicBool::new(false)).unwrap();
    Shown { view, folder }
}

fn place(row: usize, start: usize) -> RowPlace {
    RowPlace { row, start }
}

fn to_json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap()
}

/// Mêmes noms que `types.ts` : l'interface lit ces objets tels quels.
#[test]
fn the_types_sent_to_the_interface_have_its_names() {
    let row = Row {
        text: "{".to_owned(),
        line: 1,
        fold: Some(Fold::Closed { lines: 3 }),
    };
    assert_eq!(
        to_json(&row),
        r#"{"text":"{","line":1,"fold":{"type":"closed","lines":3}}"#
    );
    assert_eq!(to_json(&Fold::Open), r#"{"type":"open"}"#);
    assert_eq!(
        to_json(&[ResponseFormat::Pretty, ResponseFormat::Raw]),
        r#"["pretty","raw"]"#
    );
    let kinds = [
        BodyKind::Empty,
        BodyKind::Json,
        BodyKind::Xml,
        BodyKind::Html,
        BodyKind::Text,
        BodyKind::Image,
        BodyKind::Binary,
    ];
    assert_eq!(
        to_json(&kinds),
        r#"["empty","json","xml","html","text","image","binary"]"#
    );
    let found = show("abc", RAW).search("b", 0).unwrap().unwrap();
    assert_eq!(
        to_json(&found),
        r#"{"index":0,"total":1,"capped":false,"row":0,"start":1,"length":1,"rows":1}"#
    );
    let read: RowPlace = serde_json::from_str(r#"{"row":2,"start":5}"#).unwrap();
    assert_eq!(read, place(2, 5));
}
