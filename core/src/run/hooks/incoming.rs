//! Réponse, extractions et tests. Chaque étape reçoit seulement les données de la précédente.
use super::*;

/// Une vérification telle que `bru.getAssertionResults()` la rend, comme dans Bruno.
fn assertion_result(row: &Value, test: &script::Test) -> Value {
    let [expression, operator, operand] = [0, 1, 2].map(|at| row[at].as_str().unwrap_or_default());
    let failure = test.failure.as_ref();
    let error = failure.map(|one| {
        let named = one.message.split_once("Error: ");
        named.map_or(&*one.message, |(_, message)| message)
    });
    serde_json::json!({
        "lhsExpr": expression, "operator": operator, "rhsOperand": operand,
        "rhsExpr": format!("{operator} {operand}").trim_end(),
        "status": if failure.is_none() { "pass" } else { "fail" },
        "error": error
    })
}

impl Hooks {
    /// Lit le corps seulement si nécessaire. Un remplacement par res.setBody reste
    /// interne aux scripts et ne modifie jamais la réponse sur disque.
    pub async fn after<C: Consent>(
        &mut self,
        (resolved, exchange, elapsed): (&Resolved, &Exchange, Duration),
        mut runner: script::Runner,
        outside: &Outside<'_, C>,
        mut report: impl FnMut(&Outcome),
    ) -> Result<bool> {
        if self.after.is_empty() {
            return Ok(true);
        }
        self.response(resolved, exchange, elapsed)?;
        self.sent(resolved, exchange);
        self.publish(outside);
        let mut success = true;
        for stage in std::mem::take(&mut self.after) {
            let origin = stage.origin();
            let (outcome, extracted) = self.play(&mut runner, stage, outside).await?;
            self.loaded(&outcome.modules);
            report(&outcome);
            let has_failed = outcome.failure.is_some();
            success &= !outcome.has_failed();
            if has_failed && !extracted.is_empty() {
                continue;
            }
            // La réponse est là : ce refus se dit, il ne la fait pas perdre.
            if let Err(error) = self.apply(outcome, extracted) {
                report(&Outcome::refused(origin, error));
                return Ok(false);
            }
            self.publish(outside);
        }
        Ok(success)
    }

    /// La requête telle qu'elle est partie, avec les secrets qu'elle porte : une clé du `.env` par exemple, lue après les scripts d'avant.
    fn sent(&mut self, resolved: &Resolved, exchange: &Exchange) {
        let auth = resolved.auth.as_ref();
        // Partis ou reçus, les scripts lisent ces cookies dans les en-têtes.
        let cookies = exchange.cookies();
        self.saw_secret |= resolved.has_secret
            || auth.is_some_and(|one| one.kind == "oauth2")
            || !cookies.is_empty()
            || exchange.hops.iter().any(net::is_private);
        for found in [&resolved.secrets, &cookies] {
            self.known.extend_from_slice(found);
            self.job.secrets.extend_from_slice(found);
        }
        let request = &mut self.job.request;
        request.url.clone_from(&resolved.url);
        request.method.clone_from(&resolved.method);
        let headers = resolved.headers.iter();
        request.headers = headers.map(|h| (h.name.clone(), h.value.clone())).collect();
        request.body = match &resolved.body {
            request::Body::Bytes(bytes) if bytes.len() <= script::MAX_BODY => {
                String::from_utf8_lossy(bytes).into_owned().into()
            }
            _ => Value::Null,
        };
    }

    fn response(
        &mut self,
        resolved: &Resolved,
        exchange: &Exchange,
        elapsed: Duration,
    ) -> Result<()> {
        let head = &exchange.response.head;
        let size = exchange.response.body.size;
        let script::Incoming { body, bytes, .. } = match size > script::MAX_BODY as u64 {
            true => script::Incoming::default(),
            false => script::Incoming::read(resolved, exchange)?,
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
                .names
                .iter()
                .zip(&head.headers)
                .map(|(name, (_, value))| (name.clone(), request::header_text(value)))
                .collect(),
            body,
            bytes,
            body_size: size,
            head_size: head_size as u64,
            duration: elapsed.as_millis().try_into().unwrap_or(u64::MAX),
        });
        Ok(())
    }

    async fn play<C: Consent>(
        &mut self,
        runner: &mut script::Runner,
        stage: Stage,
        outside: &Outside<'_, C>,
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
        self.give_data(outside);
        let network = self.network(outside);
        let mut outcome = runner.run(&self.job, &network).await?;
        let learned = network.calls.into_learned();
        self.heed(&outcome, outside);
        if self.job.variables.len() != count {
            if extracted.is_empty()
                && let Content::Literal(data) = &self.job.variables[count].value
                && let Some(rows) = data["rows"].as_array()
            {
                self.job.request.assertion_results = rows
                    .iter()
                    .zip(&outcome.tests)
                    .map(|(row, test)| assertion_result(row, test))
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
        self.learn(learned, outside);
        Ok((outcome, extracted))
    }

    fn apply(&mut self, outcome: Outcome, extracted: Vec<(Scope, String)>) -> Result<()> {
        self.protect(outcome.protected)?;
        if !extracted.is_empty() {
            let Some(Value::Array(values)) = outcome.body else {
                return Err(restricted());
            };
            if values.len() != extracted.len() {
                return Err(restricted());
            }
            let known = script::secret_names(&self.job.variables);
            let changes = extracted.into_iter().zip(values);
            let changes = changes.map(|((scope, name), value)| script::Change {
                scope,
                secret: known.has(&name),
                name,
                value: Some(value),
            });
            let changes = changes.collect();
            self.write(changes);
            return Ok(());
        }
        self.write(outcome.variables);
        if let (Some(value), Some(response)) = (outcome.body, &mut self.job.response) {
            self.job.request.raw_response = false;
            // Un texte tel quel, sauf s'il se relirait comme du JSON.
            response.body = match value {
                Value::String(text) if crate::json::read(&text).is_err() => text,
                value => value.to_string(),
            };
            response.bytes = None;
            response.body_size = response.body.len() as u64;
        }
        Ok(())
    }
}
