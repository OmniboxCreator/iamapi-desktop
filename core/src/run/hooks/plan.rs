//! Ordre des niveaux et des phases, figé avant tout envoi.
use super::*;

struct Level<'a> {
    origin: script::Origin,
    path: RelPath,
    scripts: &'a [model::Script],
    actions: &'a [model::Action],
}

impl Context {
    fn levels(&self, file: &RelPath) -> Result<Vec<Level<'_>>> {
        let mut levels = vec![Level {
            origin: script::Origin::Collection,
            path: RelPath::new("opencollection.yml")?,
            scripts: &self.collection.request.scripts,
            actions: &self.collection.request.actions,
        }];
        for (dir, folder) in &self.folders {
            levels.push(Level {
                origin: script::Origin::Folder,
                path: dir.path.join("folder.yml")?,
                scripts: &folder.request.scripts,
                actions: &folder.request.actions,
            });
        }
        levels.push(Level {
            origin: script::Origin::Request,
            path: file.clone(),
            scripts: &self.request.runtime.scripts,
            actions: &self.request.runtime.actions,
        });
        Ok(levels)
    }

    pub(super) fn stages(&self, file: &RelPath) -> Result<(Vec<Script>, Vec<Stage>)> {
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut tests = Vec::new();
        for Level {
            origin,
            path,
            scripts,
            actions,
        } in self.levels(file)?
        {
            let mut response = Vec::new();
            let mut checks = Vec::new();
            for one in model::active(scripts).filter(|s| !s.code.trim().is_empty()) {
                let stage = match one.kind {
                    Some(ScriptType::BeforeRequest) => &mut before,
                    Some(ScriptType::AfterResponse) => &mut response,
                    Some(ScriptType::Tests) => &mut checks,
                    _ => return Err(restricted()),
                };
                stage.push(Script {
                    origin,
                    file: path.clone(),
                    code: one.code.to_string(),
                });
            }
            let mut response: Vec<_> = response.into_iter().map(Stage::User).collect();
            if let Some(stage) = self.actions(origin, path, actions)? {
                response.push(stage);
            }
            after.push(response);
            tests.push(checks);
        }
        if !self.sequential()? {
            after.reverse();
            tests.reverse();
        }
        let mut after: Vec<_> = after.into_iter().flatten().collect();
        if let Some(stage) = self.assertions(file) {
            after.push(stage);
        }
        after.extend(tests.into_iter().flatten().map(Stage::User));
        Ok((before, after))
    }

    fn sequential(&self) -> Result<bool> {
        match self
            .collection
            .extensions
            .get("bruno")
            .and_then(|b| b.pointer("/scripts/flow"))
            .map(|v| v.as_str().unwrap_or_default())
        {
            Some("sequential") => Ok(true),
            None | Some("sandwich") => Ok(false),
            _ => Err(restricted()),
        }
    }

    fn actions(
        &self,
        origin: script::Origin,
        path: RelPath,
        actions: &[model::Action],
    ) -> Result<Option<Stage>> {
        let mut rows = Vec::new();
        let mut targets = Vec::new();
        for action in model::active(actions) {
            let model::Action::SetVariable(action) = action else {
                return Err(restricted());
            };
            if action.phase != Some(model::ActionPhase::AfterResponse)
                || action.selector.method != Some(model::SelectorMethod::Jsonq)
            {
                return Err(restricted());
            }
            let name = action.variable.name.to_string();
            if !script::valid_name(&name) || self.declaration(&name).is_secret {
                return Err(restricted());
            }
            let scope = match action.variable.scope {
                Some(model::ActionScope::Runtime) => Scope::Runtime,
                Some(model::ActionScope::Collection) => Scope::Collection,
                Some(model::ActionScope::Request) => Scope::Request,
                Some(model::ActionScope::Environment) => Scope::Environment,
                Some(model::ActionScope::Folder) => Scope::Folder,
                None => return Err(restricted()),
            };
            rows.push(Value::String(action.selector.expression.to_string()));
            targets.push((scope, name));
        }
        Ok((!rows.is_empty()).then(|| {
            Stage::Rows(
                Script {
                    origin,
                    file: path,
                    code: include_str!("../assertions.js").into(),
                },
                rows,
                targets,
            )
        }))
    }

    fn assertions(&self, file: &RelPath) -> Option<Stage> {
        let rows: Vec<_> = model::active(&self.request.runtime.assertions)
            .map(|row| {
                let description = row.description.as_ref().map(|d| d.content.to_string());
                serde_json::json!([
                    row.expression.to_string(),
                    row.operator.to_string(),
                    row.value.as_deref(),
                    description
                ])
            })
            .collect();
        if !rows.is_empty() {
            let script = Script {
                origin: script::Origin::Request,
                file: file.clone(),
                code: include_str!("../assertions.js").into(),
            };
            Some(Stage::Rows(script, rows, Vec::new()))
        } else {
            None
        }
    }
}
