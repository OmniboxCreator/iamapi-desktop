//! Réponse, extractions et tests. Chaque étape reçoit seulement les données de la précédente.
use super::*;

impl Hooks {
    /// Lit le corps seulement si nécessaire. Un remplacement par res.setBody reste
    /// interne aux scripts et ne modifie jamais la réponse sur disque.
    pub async fn after(
        &mut self,
        resolved: &Resolved,
        exchange: &Exchange,
        elapsed: Duration,
        mut runner: script::Runner,
        mut report: impl FnMut(&Outcome),
    ) -> Result<bool> {
        if self.after.is_empty() {
            return Ok(true);
        }
        self.response(resolved, exchange, elapsed)?;
        self.job.secrets.extend_from_slice(&resolved.secrets);
        self.job.secrets.extend(exchange.cookies());
        let request = &mut self.job.request;
        request.url.clone_from(&resolved.url);
        request.method.clone_from(&resolved.method);
        request.headers = resolved
            .headers
            .iter()
            .map(|h| (h.name.clone(), h.value.clone()))
            .collect();
        request.body = match &resolved.body {
            request::Body::Bytes(bytes) if bytes.len() <= script::MAX_BODY => {
                String::from_utf8_lossy(bytes).into_owned().into()
            }
            _ => Value::Null,
        };
        let mut success = true;
        for stage in std::mem::take(&mut self.after) {
            let (outcome, extracted) = self.play(&mut runner, stage).await?;
            report(&outcome);
            success &= !failed(&outcome);
            if outcome.failure.is_some() {
                break;
            }
            self.apply(outcome, extracted)?;
        }
        Ok(success)
    }

    fn response(
        &mut self,
        resolved: &Resolved,
        exchange: &Exchange,
        elapsed: Duration,
    ) -> Result<()> {
        let head = &exchange.response.head;
        let size = exchange.response.body.size;
        let body = if size > script::MAX_BODY as u64 {
            String::new()
        } else {
            script::Incoming::read(resolved, exchange)?.body
        };
        let url = exchange
            .hops
            .last()
            .map_or_else(|| resolved.url.clone(), |hop| hop.request.url.clone());
        let head_size = head.version.len()
            + head.reason.len()
            + 9
            + head
                .headers
                .iter()
                .map(|(n, v)| n.len() + v.len() + 4)
                .sum::<usize>();
        self.job.response = Some(script::Response {
            status: head.status,
            reason: head.reason.clone(),
            url,
            headers: head
                .headers
                .iter()
                .map(|(n, v)| (n.clone(), request::header_text(v)))
                .collect(),
            body,
            body_size: size,
            head_size: head_size as u64,
            duration: elapsed.as_millis().try_into().unwrap_or(u64::MAX),
        });
        Ok(())
    }

    async fn play(
        &mut self,
        runner: &mut script::Runner,
        stage: Stage,
    ) -> Result<(Outcome, Vec<(Scope, String)>)> {
        let count = self.job.variables.len();
        let mut extracted = Vec::new();
        self.job.script = match stage {
            Stage::User(script) => script,
            Stage::Rows(script, rows, targets) => {
                extracted = targets;
                self.job.variables.push(Variable {
                    scope: Scope::Runtime,
                    name: "$iamapi_rows".into(),
                    value: Content::Literal(
                        serde_json::json!({"extract":!extracted.is_empty(),"rows":rows}),
                    ),
                });
                script
            }
        };
        let mut outcome = runner.run(&self.job, &Offline).await?;
        if self.job.variables.len() != count {
            if extracted.is_empty()
                && let Content::Literal(data) = &self.job.variables[count].value
                && let Some(rows) = data["rows"].as_array()
            {
                self.job.request.assertion_results = rows
                    .iter()
                    .zip(&outcome.tests)
                    .map(|(row, test)| {
                        serde_json::json!({
                            "lhsExpr": row[0], "operator": row[1], "rhsExpr": row[2],
                            "status": if test.failure.is_none() { "pass" } else { "fail" },
                            "error": test.failure.as_ref().map(|failure| &failure.message)
                        })
                    })
                    .collect();
            }
            // Le programme interne ne correspond à aucune ligne du document.
            for failure in outcome
                .failure
                .iter_mut()
                .chain(outcome.tests.iter_mut().filter_map(|t| t.failure.as_mut()))
            {
                failure.trace.clear();
                failure.excerpt.clear();
            }
        }
        self.job.variables.truncate(count);
        Ok((outcome, extracted))
    }

    fn apply(&mut self, outcome: Outcome, extracted: Vec<(Scope, String)>) -> Result<()> {
        self.protect(outcome.protected)?;
        self.job.request.iteration_data = outcome.request.iteration_data;
        if !extracted.is_empty() {
            let Some(Value::Array(values)) = outcome.body else {
                return Err(restricted());
            };
            if values.len() != extracted.len() {
                return Err(restricted());
            }
            for ((scope, name), value) in extracted.into_iter().zip(values) {
                self.update(script::Change {
                    scope,
                    name,
                    value: Some(value),
                    secret: false,
                });
            }
            return Ok(());
        }
        for change in outcome.variables {
            if change.secret {
                return Err(restricted());
            }
            self.update(change);
        }
        if let (Some(value), Some(response)) = (outcome.body, &mut self.job.response) {
            self.job.request.raw_response = false;
            response.body = value.to_string();
            response.body_size = response.body.len() as u64;
        }
        Ok(())
    }
}
