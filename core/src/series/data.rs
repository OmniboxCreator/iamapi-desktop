//! Fichier de données d'une série : une ligne, une itération.
//!
//! CSV de la RFC 4180, plus strict que Bruno 4.4.0 : rien n'est deviné. Une ligne trop courte, une colonne sans nom ou un guillemet mal
//! placé arrête tout avant le premier envoi, en citant sa ligne. Les blancs autour d'une valeur en font partie, comme le veut la RFC ; ceux
//! d'un nom de colonne sont retirés, aucun `{{…}}` ne pourrait les citer.
//!
//! Aucune erreur ne montre le contenu : ces fichiers portent souvent des mots de passe.

use super::{MAX_ITERATIONS, Row};
use crate::error::{Code, Error, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_MIB: u64 = 16;
/// À égalité dans l'en-tête, le premier.
const SEPARATORS: [char; 3] = [',', ';', '\t'];

/// Lit un `.csv` ou un `.json`. Un fichier sans aucune ligne est refusé : la série jouerait sans données, et passerait.
pub fn read_data(path: &Path) -> Result<Vec<Row>> {
    let extension = path.extension().unwrap_or_default().to_ascii_lowercase();
    let read = match extension.to_str() {
        Some("csv") => csv,
        Some("json") => json,
        _ => return Err(Error::new(Code::SeriesDataKind, [])),
    };
    let bytes = load(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|error| {
        let before = String::from_utf8_lossy(&bytes[..error.valid_up_to()]);
        Error::new(Code::SeriesDataEncoding, [at(1 + breaks(&before))])
    })?;
    let rows = read(text.strip_prefix('\u{feff}').unwrap_or(text))?;
    match rows.is_empty() {
        true => Err(Error::new(Code::SeriesDataEmpty, [])),
        false => Ok(rows),
    }
}

fn load(path: &Path) -> Result<Vec<u8>> {
    let unreadable = |error| Error::new(Code::SeriesDataRead, []).caused_by(error);
    let max = MAX_MIB << 20;
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(unreadable)?;
    let size = file.take(max + 1).read_to_end(&mut bytes);
    if size.map_err(unreadable)? as u64 > max {
        let params = [("mib", MAX_MIB.to_string())];
        return Err(Error::new(Code::SeriesDataTooLarge, params));
    }
    Ok(bytes)
}

fn json(text: &str) -> Result<Vec<Row>> {
    let value = crate::json::read(text).map_err(|error| {
        let column = ("column", error.column().to_string());
        Error::new(Code::SeriesDataSyntax, [at(error.line()), column])
    })?;
    let Value::Array(items) = value else {
        return Err(Error::new(Code::SeriesDataList, []));
    };
    if items.len() > MAX_ITERATIONS {
        return Err(too_many());
    }
    let rows = items
        .into_iter()
        .enumerate()
        .map(|(rank, item)| match item {
            Value::Object(row) => Ok(row),
            _ => {
                let params = [("rank", (rank + 1).to_string())];
                Err(Error::new(Code::SeriesDataItem, params))
            }
        });
    rows.collect()
}

fn csv(text: &str) -> Result<Vec<Row>> {
    let mut lines = Lines {
        rest: text,
        line: 1,
        separator: separator(text),
    };
    let Some(header) = lines.next()? else {
        return Ok(Vec::new());
    };
    let columns = columns(&header)?;
    let mut rows = Vec::new();
    let mut end = lines.line;
    while let Some(Line { start, values }) = lines.next()? {
        // Avec une seule colonne, une valeur vide s'écrirait pareil : on ne devine pas.
        if columns.len() == 1 && start != end {
            return Err(Error::new(Code::SeriesDataBlank, [at(end)]));
        }
        end = lines.line;
        if values.len() != columns.len() {
            let found = ("found", values.len().to_string());
            let expected = ("expected", columns.len().to_string());
            return Err(Error::new(
                Code::SeriesDataColumns,
                [at(start), found, expected],
            ));
        }
        if rows.len() == MAX_ITERATIONS {
            return Err(too_many());
        }
        let values = values.into_iter().map(Value::String);
        rows.push(columns.iter().cloned().zip(values).collect());
    }
    Ok(rows)
}

/// Celui qui revient le plus dans l'en-tête, hors guillemets.
fn separator(text: &str) -> char {
    let mut counts = SEPARATORS.map(|separator| (separator, 0));
    let mut is_quoted = false;
    for one in text.trim_start_matches(['\r', '\n']).chars() {
        match one {
            '"' => is_quoted = !is_quoted,
            '\r' | '\n' if !is_quoted => break,
            _ if is_quoted => {}
            _ => counts
                .iter_mut()
                .filter(|(separator, _)| *separator == one)
                .for_each(|(_, count)| *count += 1),
        }
    }
    let [first, others @ ..] = counts;
    let most = others.into_iter().fold(
        first,
        |most, other| {
            if other.1 > most.1 { other } else { most }
        },
    );
    most.0
}

/// Une colonne se cite par son rang : sans ligne d'en-tête, son nom serait une valeur.
fn columns(header: &Line) -> Result<Vec<String>> {
    let names = header.values.iter().map(|name| name.trim().to_owned());
    let names: Vec<_> = names.collect();
    let mut known = HashSet::new();
    for (rank, name) in names.iter().enumerate() {
        let params = [at(header.start), ("column", (rank + 1).to_string())];
        if name.is_empty() {
            return Err(Error::new(Code::SeriesDataUnnamed, params));
        }
        if !known.insert(name) {
            return Err(Error::new(Code::SeriesDataTwice, params));
        }
    }
    Ok(names)
}

struct Lines<'a> {
    rest: &'a str,
    /// Dans le fichier, à partir de 1. Une valeur entre guillemets peut en prendre plusieurs.
    line: usize,
    separator: char,
}

struct Line {
    /// Sa première ligne dans le fichier.
    start: usize,
    values: Vec<String>,
}

impl Lines<'_> {
    /// Saute les lignes vides.
    fn next(&mut self) -> Result<Option<Line>> {
        while self.end_of_line() {}
        if self.rest.is_empty() {
            return Ok(None);
        }
        let start = self.line;
        let mut values = vec![self.value()?];
        while let Some(rest) = self.rest.strip_prefix(self.separator) {
            self.rest = rest;
            values.push(self.value()?);
        }
        // Du texte après un guillemet fermant.
        if !self.rest.is_empty() && !self.end_of_line() {
            return Err(self.misquoted());
        }
        Ok(Some(Line { start, values }))
    }

    fn value(&mut self) -> Result<String> {
        let Some(mut rest) = self.rest.strip_prefix('"') else {
            let end = self.rest.find([self.separator, '\r', '\n']);
            let (value, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
            if value.contains('"') {
                return Err(self.misquoted());
            }
            self.rest = rest;
            return Ok(value.to_owned());
        };
        let mut value = String::new();
        loop {
            // Jamais fermé : la ligne citée est celle où il s'ouvre.
            let (text, after) = rest.split_once('"').ok_or_else(|| self.misquoted())?;
            value.push_str(text);
            let Some(after) = after.strip_prefix('"') else {
                self.line += breaks(&value);
                self.rest = after;
                return Ok(value);
            };
            value.push('"');
            rest = after;
        }
    }

    fn end_of_line(&mut self) -> bool {
        let ends = ["\r\n", "\n", "\r"];
        let rest = ends.iter().find_map(|end| self.rest.strip_prefix(end));
        self.line += usize::from(rest.is_some());
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn misquoted(&self) -> Error {
        Error::new(Code::SeriesDataQuote, [at(self.line)])
    }
}

/// Fins de ligne de Windows, d'Unix et des anciens Mac.
fn breaks(text: &str) -> usize {
    text.matches(['\r', '\n']).count() - text.matches("\r\n").count()
}

fn at(line: usize) -> (&'static str, String) {
    ("line", line.to_string())
}

fn too_many() -> Error {
    Error::new(
        Code::SeriesDataTooMany,
        [("max", MAX_ITERATIONS.to_string())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Passe par un vrai fichier : extension, octets et limites comptent.
    fn read(name: &str, bytes: impl AsRef<[u8]>) -> Result<Vec<Row>> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        read_data(&path)
    }

    fn rows(name: &str, bytes: impl AsRef<[u8]>) -> Value {
        json!(read(name, bytes).unwrap())
    }

    /// Code et paramètres, tels que l'erreur les écrit.
    fn refusal(name: &str, bytes: impl AsRef<[u8]>) -> String {
        read(name, bytes).unwrap_err().to_string()
    }

    #[test]
    fn a_csv_line_is_an_iteration_and_its_values_are_texts() {
        let expected = json!([{ "nom": "Ada", "age": "007" }, { "nom": "Été", "age": "" }]);
        for text in [
            "nom,age\nAda,007\nÉté,\n",
            "nom;age\r\nAda;007\r\nÉté;\r\n",
            "nom\tage\rAda\t007\rÉté\t",
            "\u{feff}nom,age\nAda,007\nÉté,",
            "\n\nnom,age\n\r\n\nAda,007\n\nÉté,\n\n",
            "\"nom\",\"age\"\n\"Ada\",\"007\"\n\"Été\",\"\"",
        ] {
            assert_eq!(rows("d.csv", text), expected, "{text:?}");
        }
        assert_eq!(rows("D.CSV", "a\n1"), json!([{ "a": "1" }]));
        let blanks = json!([{ "a": "1" }, { "a": "" }]);
        assert_eq!(rows("d.csv", "\na\n1\n\"\"\n\n\n"), blanks);
    }

    #[test]
    fn a_quoted_value_keeps_separators_quotes_and_line_breaks() {
        let text = "a,b\n\"un, \"\"deux\"\"\r\ntrois\",\"\"\"\"\n";
        let expected = json!([{ "a": "un, \"deux\"\r\ntrois", "b": "\"" }]);
        assert_eq!(rows("d.csv", text), expected);
    }

    #[test]
    fn the_separator_is_the_one_of_the_header_outside_quotes() {
        let cases = [
            ("\"a;b;c\",d\n1,2", json!([{ "a;b;c": "1", "d": "2" }])),
            (
                "a;b, en euros;c\n1,5;2;3",
                json!([{ "a": "1,5", "b, en euros": "2", "c": "3" }]),
            ),
            ("a\n1;2", json!([{ "a": "1;2" }])),
        ];
        for (text, expected) in cases {
            assert_eq!(rows("d.csv", text), expected, "{text:?}");
        }
    }

    #[test]
    fn blanks_belong_to_a_value_but_not_to_a_column_name() {
        assert_eq!(
            rows("d.csv", "a, b \n 1 , 2"),
            json!([{ "a": " 1 ", "b": " 2" }])
        );
    }

    #[test]
    fn a_malformed_csv_is_refused_with_its_line() {
        for (text, expected) in [
            (
                "a,b\n1,2\n3",
                "series.data_columns expected=2 found=1 line=3",
            ),
            (
                "a,b\n1,2,3\n",
                "series.data_columns expected=2 found=3 line=2",
            ),
            // La ligne d'avant en prend trois dans le fichier.
            (
                "a,b\n\"x\ny\r\nz\",2\n\n3",
                "series.data_columns expected=2 found=1 line=6",
            ),
            ("a,,b\n1,2,3", "series.data_unnamed column=2 line=1"),
            ("\n a,\" \"\n1,2", "series.data_unnamed column=2 line=2"),
            ("a,b, a\n1,2,3", "series.data_twice column=3 line=1"),
            ("a,b\n1,\"2\n3,4\n", "series.data_quote line=2"),
            ("a,b\n1,\"2\"x\n", "series.data_quote line=2"),
            ("a,b\n1,2\"\n", "series.data_quote line=2"),
            ("a\n\"1\n2\"\n\r\n3\n", "series.data_blank line=4"),
            ("a\n\n1", "series.data_blank line=2"),
        ] {
            assert_eq!(refusal("d.csv", text), expected, "{text:?}");
        }
    }

    #[test]
    fn a_text_that_is_not_utf_8_is_refused_with_its_line() {
        for name in ["d.csv", "d.json"] {
            let latin = refusal(name, b"a,b\r\n1,2\r\nR\xE9mi,3\r\n");
            assert_eq!(latin, "series.data_encoding line=3");
        }
        let excel = refusal("d.csv", b"\xFF\xFEa\0\n\0");
        assert_eq!(excel, "series.data_encoding line=1");
    }

    #[test]
    fn a_json_list_keeps_its_types() {
        let text = r#"[{"a": 1, "b": true, "c": null, "d": {"e": [1.5, "x"]}}, {}]"#;
        let expected: Value = serde_json::from_str(text).unwrap();
        assert_eq!(rows("d.json", text), expected);
        assert_eq!(rows("d.json", format!("\u{feff}{text}")), expected);
        // Tauri donne un sens à cette clé, voir `json.rs`.
        let private = "$serde_json::private::RawValue";
        let read = rows("d.json", format!(r#"[{{"{private}": "1"}}]"#));
        assert_eq!(read[0].as_object().unwrap()[private], "1");
    }

    #[test]
    fn a_json_that_is_not_a_list_of_objects_is_refused() {
        for (text, expected) in [
            (r#"{"a": 1}"#, "series.data_list"),
            (r#"[{"a": 1}, 2]"#, "series.data_item rank=2"),
            ("[{\n \"a\" 1}]", "series.data_syntax column=6 line=2"),
        ] {
            assert_eq!(refusal("d.json", text), expected, "{text}");
        }
    }

    #[test]
    fn a_file_without_any_row_is_refused() {
        for (name, text) in [
            ("d.csv", ""),
            ("d.csv", "\u{feff}\r\n\n"),
            ("d.csv", "a,b\n\n"),
            ("d.json", "[]"),
        ] {
            assert_eq!(refusal(name, text), "series.data_empty", "{name} {text:?}");
        }
    }

    #[test]
    fn limits_are_told() {
        let lines = |count| "1\n".repeat(count);
        let most = read("d.csv", format!("a\n{}", lines(MAX_ITERATIONS)));
        assert_eq!(most.unwrap().len(), MAX_ITERATIONS);
        let refused = "series.data_too_many max=10000";
        let csv = format!("a\n{}", lines(MAX_ITERATIONS + 1));
        assert_eq!(refusal("d.csv", csv), refused);
        let json = format!("[{}{{}}]", "{},".repeat(MAX_ITERATIONS));
        assert_eq!(refusal("d.json", json), refused);

        let max = usize::try_from(MAX_MIB << 20).unwrap();
        let text = |size: usize| format!("a\n{}", "x".repeat(size - 2));
        assert_eq!(read("d.csv", text(max)).unwrap().len(), 1);
        let refused = "series.data_too_large mib=16";
        assert_eq!(refusal("d.csv", text(max + 1)), refused);
    }

    #[test]
    fn only_a_readable_csv_or_json_is_read() {
        for name in ["d.txt", "csv", ".json"] {
            assert_eq!(refusal(name, "a\n1"), "series.data_kind", "{name}");
        }
        let folder = tempfile::tempdir().unwrap();
        let missing = read_data(&folder.path().join("d.csv")).unwrap_err();
        assert_eq!(missing.code, Code::SeriesDataRead);
    }
}
