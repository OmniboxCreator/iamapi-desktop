//! Bilan au format JUnit : une suite par itération, un cas par test, un cas par requête sans test.
//!
//! Écrit d'après ce que lisent Jenkins (`junit-10.xsd` de son extension xUnit), GitLab et Azure DevOps :
//!
//! - GitLab confond deux cas de même suite, classe et nom, et n'en garde qu'un : ceux d'une requête rejouée sont numérotés. D'un échec, il ne
//!   montre que le texte de l'élément, les deux autres surtout l'attribut `message` : le texte est aux deux endroits.
//! - Azure DevOps jette un cas sans nom, même en échec : un test sans nom prend celui de sa requête.
//! - Jenkins fond deux suites de même nom, et ses anciennes versions jetaient la seconde : chacune a le sien. Il range par paquets, séparés par
//!   des points : `dossier/requête.yml` devient `dossier.requête`.
//! - Aucun ne connaît nos arrêts : une série interrompue, refusée ou vide a son propre cas, en erreur. Sans lui, elle passerait pour réussie.

use super::*;
use std::collections::HashMap;
use std::time::Duration;
use time::OffsetDateTime;

pub fn junit(report: &Report, lang: Lang) -> String {
    let played = report.entries.chunk_by(|a, b| a.iteration == b.iteration);
    let played = played.map(|entries| {
        let name = match report.iterations {
            0 | 1 => report.name.clone(),
            _ => format!("{} #{}", report.name, entries[0].iteration + 1),
        };
        let cases = entries.iter().flat_map(|entry| cases(entry, lang));
        Suite::new(name, cases.collect())
    });
    let unfinished = unfinished(report, lang).map(|case| {
        let failure = say(lang, "report.failure");
        Suite::new(format!("{} ({failure})", report.name), vec![case])
    });
    let unlisted = unlisted(report, lang).map(|why| {
        let not_run = say(lang, "report.not_run");
        let case = Case::whole(report, (SKIPPED, why));
        Suite::new(format!("{} ({not_run})", report.name), vec![case])
    });
    let suites = unfinished.into_iter().chain(played).chain(unlisted);
    let suites: Vec<_> = suites.collect();

    let total = |kind| suites.iter().map(|suite| suite.count(kind)).sum::<usize>();
    let tests: usize = suites.iter().map(|suite| suite.cases.len()).sum();
    let written: String = suites.iter().map(|suite| suite.written(report)).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <testsuites name=\"{}\" tests=\"{tests}\" failures=\"{}\" errors=\"{}\" time=\"{}\">\n{written}</testsuites>\n",
        attribute(&report.name),
        total(FAILURE),
        total(ERROR),
        seconds(report.duration),
    )
}

const FAILURE: &str = "failure";
const ERROR: &str = "error";
const SKIPPED: &str = "skipped";

struct Case {
    class: String,
    name: String,
    time: Duration,
    /// Élément qui le dit, et son texte.
    problem: Option<(&'static str, String)>,
    output: String,
}

struct Suite {
    name: String,
    cases: Vec<Case>,
}

/// Ce qu'aucune requête en échec ne dit déjà.
fn unfinished(report: &Report, lang: Lang) -> Option<Case> {
    let is_cut = matches!(report.stop, Some(Stop::Refused(_) | Stop::Cancelled));
    let is_told = report.has_passed() || report.count(Outcome::Failed) > 0;
    (is_cut || !is_told).then(|| Case::whole(report, (ERROR, reasons(report, lang).join(" "))))
}

/// La durée d'une requête et sa trace ne figurent qu'une fois : sur son premier cas, et sur le premier qui a un problème.
fn cases(entry: &Entry, lang: Lang) -> Vec<Case> {
    let request = [&entry.name, &entry.path]
        .into_iter()
        .find(|name| !name.trim().is_empty());
    let request = request.unwrap_or(&entry.path);
    let place = entry.path.strip_suffix(".yml").unwrap_or(&entry.path);
    let case = |name: &String, problem| Case {
        class: place.replace('/', "."),
        name: match name.trim() {
            "" => request.clone(),
            _ => name.clone(),
        },
        time: Duration::ZERO,
        problem,
        output: String::new(),
    };
    let kind = match entry.outcome {
        Outcome::Skipped | Outcome::NotRun => SKIPPED,
        Outcome::Passed | Outcome::Failed => ERROR,
    };
    let own = problem(entry, lang).map(|why| (kind, why));
    let own = (own.is_some() || entry.checks.is_empty()).then(|| case(request, own));
    let checks = entry.checks.iter().map(|check| {
        let failure = check.failure.clone().map(|why| (FAILURE, why));
        case(&check.name, failure)
    });
    let mut cases: Vec<_> = own.into_iter().chain(checks).collect();
    let is_problem = |case: &Case| case.problem.is_some();
    let shown = cases.iter().position(is_problem).unwrap_or_default();
    cases[0].time = entry.duration;
    cases[shown].output = trace(entry, lang);
    cases
}

/// Requête et réponse, comme `curl -v` les montre.
fn trace(entry: &Entry, lang: Lang) -> String {
    if entry.address.is_empty() {
        return String::new();
    }
    let mut lines = vec![format!("{} {}", entry.method, entry.address)];
    if let Some(status) = entry.status {
        lines.push(format!("HTTP {status}, {} ms", entry.duration.as_millis()));
    }
    if entry.is_unchecked() {
        lines.push(say(lang, "report.unchecked_why"));
    }
    if let Some(details) = &entry.details {
        let sent = (">", &details.sent_headers, &details.sent_body);
        for (mark, headers, body) in [sent, ("<", &details.headers, &details.body)] {
            lines.push(String::new());
            let headers = headers.iter();
            lines.extend(headers.map(|(name, value)| format!("{mark} {name}: {value}")));
            let body = body.iter().filter(|body| !body.is_empty());
            lines.extend(body.flat_map(|body| [String::new(), body.clone()]));
        }
        if let Some(lack) = lack(details) {
            lines.extend([String::new(), say(lang, lack)]);
        }
    }
    lines.join("\n")
}

impl Suite {
    fn new(name: String, mut cases: Vec<Case>) -> Self {
        let mut known: HashMap<_, usize> = HashMap::new();
        for case in &mut cases {
            let own = (case.class.clone(), case.name.clone());
            let mut rank = known.get(&own).copied().unwrap_or_default();
            // « a (2) » peut aussi être le nom qu'un script a donné.
            while known.contains_key(&(case.class.clone(), case.name.clone())) {
                rank += 1;
                case.name = format!("{} ({rank})", own.1);
            }
            known.insert((case.class.clone(), case.name.clone()), 1);
            known.insert(own, rank.max(1));
        }
        Self { name, cases }
    }

    fn count(&self, kind: &str) -> usize {
        let problems = self.cases.iter().filter_map(|case| case.problem.as_ref());
        problems.filter(|(one, _)| *one == kind).count()
    }

    fn written(&self, report: &Report) -> String {
        let started = OffsetDateTime::from(report.started_at);
        let (hour, minute, second) = started.to_hms();
        let environment = report.environment.as_ref().map(|name| {
            let name = attribute(name);
            format!("<properties><property name=\"environment\" value=\"{name}\"/></properties>\n")
        });
        let cases: String = self.cases.iter().map(Case::written).collect();
        format!(
            "<testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" errors=\"{}\" skipped=\"{}\" time=\"{}\" \
             timestamp=\"{}T{hour:02}:{minute:02}:{second:02}\">\n{}{cases}</testsuite>\n",
            attribute(&self.name),
            self.cases.len(),
            self.count(FAILURE),
            self.count(ERROR),
            self.count(SKIPPED),
            seconds(self.cases.iter().map(|case| case.time).sum()),
            started.date(),
            environment.unwrap_or_default(),
        )
    }
}

impl Case {
    /// De la série entière, et non d'une de ses requêtes.
    fn whole(report: &Report, problem: (&'static str, String)) -> Self {
        Self {
            class: report.name.clone(),
            name: report.name.clone(),
            time: Duration::ZERO,
            problem: Some(problem),
            output: String::new(),
        }
    }

    fn written(&self) -> String {
        let problem = self.problem.as_ref().map(|(kind, why)| {
            let (message, why) = (attribute(why), escaped(why));
            format!("<{kind} message=\"{message}\">{why}</{kind}>")
        });
        let output = (!self.output.is_empty())
            .then(|| format!("<system-out>{}</system-out>", escaped(&self.output)));
        format!(
            "<testcase classname=\"{}\" name=\"{}\" time=\"{}\">{}{}</testcase>\n",
            attribute(&self.class),
            attribute(&self.name),
            seconds(self.time),
            problem.unwrap_or_default(),
            output.unwrap_or_default(),
        )
    }
}

/// XML change en espaces les retours à la ligne d'un attribut.
fn attribute(text: &str) -> String {
    escaped(text).replace('\n', "&#10;").replace('\t', "&#9;")
}

fn seconds(duration: Duration) -> String {
    format!("{:.3}", duration.as_secs_f64())
}
