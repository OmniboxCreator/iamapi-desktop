//! Un script dans un moteur neuf. Seul endroit du programme qui évalue du JavaScript (D-SAFE-02).
//!
//! L'enfant ne surveille pas l'heure : une fonction native de QuickJS peut ne jamais rendre la main, le parent seul peut donc
//! garantir l'arrêt, en le tuant.

use super::super::MAX_MESSAGE;
use super::super::place::lines;
use super::super::wire::{Done, FromChild, Reply, Task, Thrown, ThrownKind};
use super::Link;
use super::bridge::{Bridge, Rejections};
use super::library::{Libraries, PRELUDE};
use super::natives;
use rquickjs::context::EvalOptions;
use rquickjs::promise::PromiseState;
use rquickjs::{
    CatchResultExt, CaughtError, Coerced, Context, Ctx, Function, Object, Promise, Result, Runtime,
    Value,
};
use std::rc::Rc;

/// Mémoire et pile de JavaScript. Lire en JSON le plus grand corps accepté en demande la moitié. Ce que Rust garde pour le script n'y est pas
/// compté : la limite du processus s'en charge, voir `limits`.
const MEMORY: usize = 256 << 20;
const STACK: usize = 1 << 20;

/// Le témoin de `vendor/rquickjs-sys` : sans nos correctifs, `core` ne compile pas.
const _: u32 = rquickjs::qjs::IAMAPI_PATCHES;

/// Début de l'enveloppe d'un script. Elle tient sur sa première ligne : les numéros des suivantes restent justes.
pub(in super::super) const SCRIPT_HEAD: &str = "(async()=>{";
pub(in super::super) const MODULE_HEAD: &str =
    "(function(exports,require,module,__filename,__dirname){";

pub(super) fn run(run: u32, task: Task, link: &Rc<Link>, libraries: &Rc<Libraries>) {
    let bridge = Rc::new(Bridge::new(run, task, Rc::clone(link)));
    // Seul un moteur sans mémoire ne démarre pas.
    let done = evaluate(&bridge, libraries).unwrap_or_else(|_| failed(ThrownKind::Memory));
    if !link.tell(run, &FromChild::Done(Box::new(done))) {
        let done = Box::new(failed(ThrownKind::TooLarge));
        link.tell(run, &FromChild::Done(done));
    }
}

/// Moteur neuf, avec ses limites.
pub(super) fn runtime() -> Result<Runtime> {
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(MEMORY);
    runtime.set_max_stack_size(STACK);
    Ok(runtime)
}

fn failed(kind: ThrownKind) -> Done {
    Done {
        failure: Some(limit(kind)),
        ..Done::default()
    }
}

fn evaluate(bridge: &Rc<Bridge>, libraries: &Rc<Libraries>) -> Result<Done> {
    let runtime = runtime()?;
    let rejections = Rc::new(Rejections::default());
    let tracked = Rc::clone(&rejections);
    runtime.set_host_promise_rejection_tracker(Some(Box::new(
        move |ctx, promise, reason, known| {
            tracked.track(&ctx, promise, &reason, known);
        },
    )));
    let context = Context::full(&runtime)?;
    Ok(context.with(|ctx| {
        let mut done = Done::default();
        let script = play(&ctx, bridge, libraries, &mut done);
        // Avant la fin du moteur, à qui ces promesses appartiennent.
        done.rejections = rejections.take(&ctx, script);
        tell_starved(&mut done);
        if bridge.has_refused_test.get() {
            done.failure.get_or_insert(limit(ThrownKind::Tests));
        }
        done.variables = bridge.changes();
        done.locale = bridge.locale.take();
        done
    }))
}

/// Rend la promesse du script, si le moteur a su le lire.
fn play<'js>(
    ctx: &Ctx<'js>,
    bridge: &Rc<Bridge>,
    libraries: &Rc<Libraries>,
    done: &mut Done,
) -> Option<Value<'js>> {
    let installed = install(ctx, bridge, libraries);
    let (settle, finish) = match caught(ctx, installed) {
        Ok(installed) => installed,
        Err(failure) => {
            done.failure = Some(failure);
            return None;
        }
    };
    let source = wrapped(SCRIPT_HEAD, &bridge.task.code, "})()");
    let script = ctx.eval_with_options::<Promise, _>(source, options(&bridge.task.file));
    let (script, failure) = match caught(ctx, script) {
        Ok(script) => {
            let failure = end(ctx, bridge, &settle, &script).err();
            (Some(script.into_value()), failure)
        }
        Err(failure) => (None, Some(failure)),
    };
    // Même après une erreur : ce qui a été changé avant elle le reste.
    let left = caught(ctx, finish.call::<_, String>(()));
    let left = left
        .and_then(|left| serde_json::from_str(&left).map_err(|_| limit(ThrownKind::Unreadable)));
    // Un script peut saboter ce dont le prélude se sert encore ; il n'y perd que ses propres changements.
    let lost = left.map(|left| done.left = left).err();
    done.failure = failure.or(lost);
    script
}

fn install<'js>(
    ctx: &Ctx<'js>,
    bridge: &Rc<Bridge>,
    libraries: &Rc<Libraries>,
) -> Result<(Function<'js>, Function<'js>)> {
    let install: Function = libraries.load(ctx, PRELUDE)?;
    let installed: Object = install.call((natives::all(ctx, bridge, libraries)?,))?;
    Ok((installed.get("settle")?, installed.get("finish")?))
}

/// Mène le script et tout ce qu'il a lancé à leur fin, comme Bruno : un envoi sans `await` se finit aussi. En échec, il n'attend plus que
/// ses tests : l'erreur se dit tout de suite.
fn end<'js>(
    ctx: &Ctx<'js>,
    bridge: &Bridge,
    settle: &Function<'js>,
    script: &Promise<'js>,
) -> std::result::Result<(), Thrown> {
    loop {
        if let Err(error) = ctx.drain_jobs() {
            let error = error.into_value(ctx).map(|value| ctx.throw(value));
            return caught(ctx, Err(error.unwrap_or_else(|error| error)));
        }
        if script.state() == PromiseState::Rejected && !bridge.has_running_tests() {
            break;
        }
        let Some((id, reply)) = bridge.next() else {
            break;
        };
        let settled = match reply {
            None => settle.call::<_, ()>((id,)),
            Some(Reply::Response(response)) => {
                let json = serde_json::to_string(&response).unwrap_or_default();
                settle.call::<_, ()>((id, json))
            }
            Some(Reply::Skipped) => settle.call::<_, ()>((id, "null")),
            Some(Reply::Refused { code, text }) => settle.call::<_, ()>((id, text, code)),
            // Attendus ailleurs, voir `Bridge::ask` et `pac`.
            Some(Reply::Module { .. } | Reply::Cookies(_) | Reply::Kept | Reply::Addresses(_)) => {
                Ok(())
            }
        };
        caught(ctx, settled)?;
    }
    match script.result::<Value>() {
        Some(result) => caught(ctx, result).map(drop),
        None => Err(limit(ThrownKind::Stalled)),
    }
}

/// Sans plus de quoi créer une erreur, QuickJS lève `null`, ou perd la suite d'une promesse, que le script attend alors sans fin.
///
/// shortcut: un script qui écrit `throw null` est dit à court de mémoire, à lever si QuickJS-NG distingue un jour les deux.
fn tell_starved(done: &mut Done) {
    let is_starved = |one: &Thrown| matches!(one.kind, ThrownKind::Null | ThrownKind::Memory);
    let is_lost = done.rejections.iter().any(is_starved);
    let failure = done.failure.as_ref();
    if failure.is_some_and(|one| is_starved(one) || is_lost && one.kind == ThrownKind::Stalled) {
        done.failure = Some(limit(ThrownKind::Memory));
        // Leurs échos n'apprennent rien de plus.
        done.rejections.retain(|one| !is_starved(one));
    }
}

/// Un code dans son enveloppe.
pub(super) fn wrapped(head: &str, code: &str, tail: &str) -> String {
    let lines: Vec<_> = lines(code).collect();
    format!("{head}{}\n{tail}", lines.join("\n"))
}

/// Code en mode non strict, comme dans Bruno.
pub(super) fn options(file: &str) -> EvalOptions {
    let mut options = EvalOptions::default();
    options.strict = false;
    options.filename = Some(file.to_owned());
    options
}

pub(super) fn limit(kind: ThrownKind) -> Thrown {
    Thrown {
        kind,
        name: String::new(),
        message: String::new(),
        stack: String::new(),
    }
}

pub(super) fn caught<T>(ctx: &Ctx<'_>, result: Result<T>) -> std::result::Result<T, Thrown> {
    result.catch(ctx).map_err(|error| match error {
        CaughtError::Exception(exception) => thrown(exception.as_value()),
        CaughtError::Value(value) => thrown(&value),
        // Défaut de conversion entre Rust et JavaScript.
        CaughtError::Error(error) => Thrown {
            message: error.to_string(),
            ..limit(ThrownKind::Exception)
        },
    })
}

/// Ce qui a été levé : une erreur, ou n'importe quelle valeur. La lire peut exécuter du code du script, qui peut échouer à son tour.
pub(super) fn thrown(value: &Value<'_>) -> Thrown {
    let ctx = value.ctx();
    let text = |value: Result<Coerced<String>>| match value {
        Ok(Coerced(text)) if text.len() <= MAX_MESSAGE => text,
        Ok(_) => "…".to_owned(),
        Err(_) => {
            ctx.catch();
            String::new()
        }
    };
    // Celles de chai n'en sont pas pour QuickJS : elles n'ont que le prototype d'une erreur.
    let has_stack = |value: &Object| value.contains_key("stack").unwrap_or_default();
    let error = value.as_object();
    let error = error.filter(|error| error.is_error() || has_stack(error));
    let Some(error) = error else {
        let kind = match value.is_null() {
            true => ThrownKind::Null,
            false => ThrownKind::Exception,
        };
        return Thrown {
            message: text(value.get()),
            ..limit(kind)
        };
    };
    let (name, message) = (text(error.get("name")), text(error.get("message")));
    let kind = match (&*name, &*message) {
        // Même les lire demande de la mémoire : il peut ne rien en rester.
        ("InternalError", "out of memory" | "") => ThrownKind::Memory,
        ("RangeError" | "InternalError", message) if message.contains("call stack size") => {
            ThrownKind::Stack
        }
        _ => ThrownKind::Exception,
    };
    let stack = text(error.get("stack"));
    Thrown {
        kind,
        name,
        message,
        stack,
    }
}
