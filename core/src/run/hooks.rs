//! Scripts d'un envoi explicite. Les mutations restent dans cette exécution.
//! Aucun accès direct au coffre ni envoi secondaire. Les destinataires de la requête
//! modifiée sont contrôlés par le chemin habituel, après les scripts d'avant.

use super::*;
use crate::i18n::Lang;
use crate::model::{self, Details, ScriptType, Setting, VariableContent};
use crate::script::{self, Content, Job, Outcome, Scope, Script, Variable};
use crate::vars::VarValue;
use std::time::Duration;

mod incoming;
mod outgoing;
mod plan;

use outgoing::modify;

pub(super) struct Inputs {
    path: Option<RelPath>,
    environment: Option<Document>,
    pub(super) variables: Vec<Variable>,
}

impl Inputs {
    pub fn new(target: &Target) -> Self {
        Self {
            path: target.path.cloned(),
            environment: target.environment.map(|path| Document {
                name: stem(path).to_owned(),
                path: path.clone(),
            }),
            variables: Vec::new(),
        }
    }

    pub fn runtime(&mut self, name: &str, value: &VarValue, kind: Option<ValueType>) {
        let value = match value {
            VarValue::Template(text) => Content::Template(text.text(), kind),
            VarValue::Literal(one) => Content::Literal(one.clone()),
            _ => Content::Missing,
        };
        self.variables.push(Variable {
            scope: Scope::Runtime,
            name: name.to_owned(),
            value,
        });
    }

    pub fn declare(&mut self, origin: &Origin, variables: &[model::Variable]) {
        let scope = match origin {
            Origin::Collection => Scope::Collection,
            Origin::Folder(_) => Scope::Folder,
            Origin::Request => Scope::Request,
            Origin::Environment(_) => Scope::Environment,
            Origin::Global => Scope::Global,
            Origin::Runtime => Scope::Runtime,
        };
        for var in model::active(variables) {
            let value = match &var.content {
                VariableContent::Secret(_) => Content::Missing,
                VariableContent::Value(v) => v.selected().map_or_else(
                    || Content::Template(String::new(), None),
                    |v| Content::Template(v.data.to_string(), v.kind),
                ),
            };
            self.variables.push(Variable {
                scope,
                name: var.name.to_string(),
                value,
            });
        }
    }
}

/// Un moteur par phase de l’envoi. Chaque script reçoit un contexte JavaScript neuf.
pub struct Hooks {
    before: Vec<Script>,
    after: Vec<Stage>,
    job: Job,
    changed_runtime: BTreeSet<String>,
    environment: Option<Document>,
}

enum Stage {
    User(Script),
    Rows(Script, Vec<Value>, Vec<(Scope, String)>),
}

fn restricted() -> Error {
    Error::new(Code::ScriptRestricted, [])
}

struct Offline;
impl script::Host for Offline {
    async fn send(&self, _: script::Outgoing) -> Result<script::Incoming> {
        Err(restricted())
    }
}

impl Context {
    /// Valeurs de la même session, toujours littérales. Ne jamais masquer une nouvelle déclaration secrète.
    pub fn restore_runtime(&mut self, values: &HashMap<String, Value>) {
        for (name, value) in values {
            if self.declaration(name).is_secret || self.externals.contains_key(name) {
                continue;
            }
            let value = VarValue::Literal(value.clone());
            if let Some(inputs) = &mut self.inputs {
                inputs.runtime(name, &value, None);
            }
            let var = Var {
                name: name.clone(),
                value,
            };
            if let Some(placing) = &mut self.placing {
                placing.add(Origin::Runtime, vec![var.clone()]);
            }
            self.scopes.add(Origin::Runtime, vec![var]);
        }
    }

    /// Scripts locaux, sans autoriser la lecture de coffres externes.
    pub fn load_local_scripts(source: &dyn Source, target: &Target) -> Result<Self> {
        load::load(source, target, false, true)
    }

    /// Comme load_with_external, en conservant les variables de chaque portée pour les scripts.
    pub fn load_scripted(source: &dyn Source, target: &Target) -> Result<Self> {
        load::load(source, target, true, true)
    }

    /// Extrait une fois les scripts et vérifications à exécuter pour cette requête.
    pub fn hooks(&mut self, lang: Lang) -> Result<Option<Hooks>> {
        self.hooks_with_mode(lang, script::ExecutionMode::Cli)
    }

    /// Indique aux scripts comment la requête est lancée.
    pub fn hooks_with_mode(
        &mut self,
        lang: Lang,
        mode: script::ExecutionMode,
    ) -> Result<Option<Hooks>> {
        if let Some(error) = &self.defect {
            return Err(error.clone());
        }
        if !self.ignored.contains(&Ignored::Scripts)
            && !self.ignored.contains(&Ignored::Assertions)
            && !self.ignored.contains(&Ignored::Actions)
        {
            return Ok(None);
        }
        let inputs = self.inputs.take().ok_or_else(restricted)?;
        let file = match inputs.path {
            Some(path) => path,
            None => RelPath::new("request.yml")?,
        };
        let (before, after) = self.stages(&file)?;
        let mut variables = inputs.variables;
        for one in &mut variables {
            if self.declaration(&one.name).is_secret {
                one.value = Content::Missing;
            }
        }
        for name in self.externals.keys() {
            variables.push(Variable {
                scope: Scope::Environment,
                name: name.clone(),
                value: Content::Missing,
            });
        }
        let job = self.initial_job(file, lang, mode, variables, inputs.environment.as_ref())?;
        self.ignored.remove(&Ignored::Scripts);
        self.ignored.remove(&Ignored::Assertions);
        self.ignored.remove(&Ignored::Actions);
        Ok(Some(Hooks {
            job,
            changed_runtime: BTreeSet::new(),
            before,
            after,
            environment: inputs.environment,
        }))
    }

    fn initial_job(
        &self,
        file: RelPath,
        lang: Lang,
        mode: script::ExecutionMode,
        variables: Vec<Variable>,
        environment: Option<&Document>,
    ) -> Result<Job> {
        Ok(Job {
            request: self.script_request(&file, mode)?,
            collection: self
                .collection
                .info
                .name
                .as_deref()
                .unwrap_or_default()
                .into(),
            environment: environment.map(|one| one.name.clone()),
            variables,
            root: None,
            response: None,
            secrets: Vec::new(),
            timeout: script::DEFAULT_TIMEOUT,
            lang,
            script: Script {
                origin: script::Origin::Request,
                file,
                code: String::new(),
            },
        })
    }
}

impl Hooks {
    fn protect(&mut self, secrets: Option<Vec<Secret>>) -> Result<()> {
        let secrets = request::distinct(secrets.ok_or_else(restricted)?);
        if secrets.iter().map(|one| one.expose().len()).sum::<usize>() > script::MAX_BODY {
            return Err(restricted());
        }
        self.job.secrets = secrets;
        Ok(())
    }

    /// Seules les écritures de cet envoi réussi sont rejouées sur l’état courant de la session.
    pub fn save_runtime(&self, values: &mut HashMap<String, Value>, redactor: &Redactor) -> bool {
        if self.changed_runtime.is_empty() {
            return true;
        }
        let mut next = values.clone();
        next.retain(|name, _| !self.changed_runtime.contains(name));
        let mut size: usize = next
            .iter()
            .map(|(key, value)| key.len() + value.to_string().len())
            .sum();
        let credentials = Redactor::new(&self.job.secrets);
        let hidden = |s: &str| redactor.redact(s) != s || credentials.redact(s) != s;
        for var in &self.job.variables {
            let name = &var.name;
            if var.scope != Scope::Runtime || !self.changed_runtime.contains(name) {
                continue;
            }
            let Content::Literal(value) = &var.value else {
                continue;
            };
            if script::valid_name(name)
                && !name.starts_with("process.env.")
                && !crate::convert::is_telling(name)
                && !hidden(name)
                && !script::sensitive(value, &hidden)
            {
                size += name.len() + value.to_string().len();
                if size > 1 << 20 || next.len() >= 1024 {
                    return false;
                }
                next.insert(name.clone(), value.clone());
            }
        }
        *values = next;
        true
    }

    /// Permission explicite de la session, limitée au dossier de la collection.
    pub fn allow_modules(&mut self, root: &std::path::Path) {
        self.job.root = Some(root.to_owned());
    }

    /// Arrêt avant tout contact si un script ou un test échoue.
    pub async fn before(
        &mut self,
        context: &mut Context,
        mut runner: script::Runner,
        mut report: impl FnMut(&Outcome),
    ) -> Result<bool> {
        for script in std::mem::take(&mut self.before) {
            self.job.script = script;
            self.job.secrets.extend(request::credentials(
                self.job
                    .request
                    .headers
                    .iter()
                    .map(|(n, v)| (n.as_str(), v.as_str())),
            ));
            let mut spent = vars::Spent::default();
            for (name, value) in &self.job.request.headers {
                if !value.contains("{{") {
                    continue;
                }
                let rendered = context.scopes.render_within(value, &mut spent)?;
                self.job
                    .secrets
                    .extend(request::credentials(std::iter::once((
                        name.as_str(),
                        rendered.text.as_str(),
                    ))));
            }
            self.job.secrets = request::distinct(std::mem::take(&mut self.job.secrets));
            let outcome = runner.run(&self.job, &Offline).await?;
            report(&outcome);
            if failed(&outcome) {
                return Ok(false);
            }
            if outcome.request.skip_request {
                return Err(Error::new(Code::ScriptSkipped, []));
            }
            self.protect(outcome.protected)?;
            modify(context, &mut self.job.request, outcome.request)?;
            let mut changed = BTreeSet::new();
            for change in outcome.variables {
                if change.secret
                    || context.declaration(&change.name).is_secret
                    || change.name.starts_with(vars::EXTERNAL)
                {
                    return Err(restricted());
                }
                changed.insert(change.name.clone());
                self.update(change);
            }
            self.sync(context, &changed)?;
        }
        Ok(true)
    }

    fn sync(&self, context: &mut Context, changed: &BTreeSet<String>) -> Result<()> {
        // Une suppression peut révéler une variable de même nom d'une portée plus faible.
        for name in changed {
            context.scopes.forget(name);
        }
        for var in self
            .job
            .variables
            .iter()
            .filter(|v| changed.contains(&v.name))
        {
            let origin = match var.scope {
                Scope::Runtime => Origin::Runtime,
                Scope::Request => Origin::Request,
                Scope::Collection => Origin::Collection,
                Scope::Global => Origin::Global,
                Scope::Folder => Origin::Folder(
                    context
                        .folders
                        .last()
                        .map(|(d, _)| d.clone())
                        .unwrap_or_else(empty_document),
                ),
                Scope::Environment => {
                    Origin::Environment(self.environment.clone().unwrap_or_else(empty_document))
                }
            };
            let value = match &var.value {
                Content::Literal(v) => VarValue::Literal(v.clone()),
                Content::Template(text, kind) => VarValue::Template(vars::typed(*kind, text)),
                _ => return Err(restricted()),
            };
            context.scopes.add(
                origin,
                vec![Var {
                    name: var.name.clone(),
                    value,
                }],
            );
        }
        Ok(())
    }

    fn update(&mut self, change: script::Change) {
        if change.scope == Scope::Runtime {
            self.changed_runtime.insert(change.name.clone());
        }
        let script::Change {
            scope, name, value, ..
        } = change;
        self.job
            .variables
            .retain(|v| v.scope != scope || v.name != name);
        if let Some(value) = value {
            self.job.variables.push(Variable {
                scope,
                name,
                value: Content::Literal(value),
            });
        }
    }
}

fn failed(outcome: &Outcome) -> bool {
    outcome.failure.is_some()
        || !outcome.rejections.is_empty()
        || outcome.tests.iter().any(|test| test.failure.is_some())
}

fn empty_document() -> Document {
    Document {
        name: String::new(),
        path: RelPath::default(),
    }
}
