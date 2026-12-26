//! Fonctions Rust remises au prélude, et à lui seul. Aucune ne panique : tout échec devient une exception. Un script choisit leurs
//! arguments à travers le prélude : les types de leurs paramètres sont le premier contrôle.

use super::super::report::too_large;
use super::super::{Level, Outgoing, Scope, cited, json, relay};
use super::bridge::Bridge;
use super::engine::{MODULE_HEAD, options, thrown, wrapped};
use super::library::Libraries;
use super::variables::absent;
use crate::error::{Code, Error};
use rquickjs::function::{IntoJsFunc, Opt};
use rquickjs::{Ctx, Exception, Function, Object, Result, Value};
use serde::de::DeserializeOwned;
use serde_json::json;
use std::rc::Rc;

pub(super) fn all<'js>(
    ctx: &Ctx<'js>,
    bridge: &Rc<Bridge>,
    libraries: &Rc<Libraries>,
) -> Result<Object<'js>> {
    let native = Object::new(ctx.clone())?;
    set_reports(&native, bridge)?;
    set_variables(&native, bridge)?;
    set_waits(&native, bridge)?;
    set_code(&native, bridge, libraries)?;
    Ok(native)
}

fn set<'js, P>(
    native: &Object<'js>,
    name: &str,
    function: impl IntoJsFunc<'js, P> + 'js,
) -> Result<()> {
    native.set(name, Function::new(native.ctx().clone(), function)?)
}

/// Texte JSON venu du prélude, lu, ou trop imbriqué par exemple.
fn valid<T>(ctx: &Ctx<'_>, read: serde_json::Result<T>) -> Result<T> {
    read.map_err(|_| Exception::throw_type(ctx, "invalid value"))
}

fn named<T: DeserializeOwned>(ctx: &Ctx<'_>, name: String) -> Result<T> {
    let named = serde_json::from_value(json!(name));
    named.map_err(|_| Exception::throw_type(ctx, "invalid name"))
}

fn set_reports<'js>(native: &Object<'js>, bridge: &Rc<Bridge>) -> Result<()> {
    let own = Rc::clone(bridge);
    set(
        native,
        "log",
        move |ctx: Ctx<'js>, level: String, text: String| {
            named::<Level>(&ctx, level).map(|level| own.log(level, text))
        },
    )?;
    let own = Rc::clone(bridge);
    set(native, "testStart", move |ctx: Ctx<'js>, name: String| {
        own.begin_test(&ctx, name)
    })?;
    let own = Rc::clone(bridge);
    set(
        native,
        "testEnd",
        move |rank: usize, error: Opt<Value<'js>>| {
            own.end_test(rank, error.0.as_ref().map(thrown));
        },
    )?;
    let own = Rc::clone(bridge);
    set(native, "absent", move |ctx: Ctx<'js>, name: String| {
        Err::<(), _>(own.refuse(&ctx, &absent(&name)))
    })?;
    let own = Rc::clone(bridge);
    set(native, "tooLarge", move |ctx: Ctx<'js>| {
        Err::<(), _>(own.refuse(&ctx, &relay::too_large()))
    })?;
    let own = Rc::clone(bridge);
    set(native, "locale", move |name: String| {
        own.locale.borrow_mut().get_or_insert(name);
    })
}

fn set_variables<'js>(native: &Object<'js>, bridge: &Rc<Bridge>) -> Result<()> {
    let own = Rc::clone(bridge);
    set(
        native,
        "has",
        move |ctx: Ctx<'js>, scope: String, name: String| {
            Ok::<_, rquickjs::Error>(own.variables().has(named(&ctx, scope)?, &name))
        },
    )?;
    let own = Rc::clone(bridge);
    set(
        native,
        "read",
        move |ctx: Ctx<'js>, scope: String, name: String| {
            let value = own.variables().read(named(&ctx, scope)?, &name);
            let value = value.map_err(|error| own.refuse(&ctx, &error))?;
            Ok::<_, rquickjs::Error>(value.map(|value| value.to_string()))
        },
    )?;
    let own = Rc::clone(bridge);
    set(
        native,
        "write",
        move |ctx: Ctx<'js>, scope: String, name: String, text: String| {
            let value = valid(&ctx, json::read(&text))?;
            let written = own.variables().write(named(&ctx, scope)?, &name, value);
            written.map_err(|error| own.refuse(&ctx, &error))
        },
    )?;
    let own = Rc::clone(bridge);
    set(
        native,
        "remove",
        move |ctx: Ctx<'js>, scope: String, name: String| {
            named::<Scope>(&ctx, scope).map(|scope| own.variables().remove(scope, &name))
        },
    )?;
    let own = Rc::clone(bridge);
    set(native, "clear", move |ctx: Ctx<'js>, scope: String| {
        named::<Scope>(&ctx, scope).map(|scope| own.variables().clear(scope))
    })?;
    let own = Rc::clone(bridge);
    set(native, "all", move |ctx: Ctx<'js>, scope: String| {
        named::<Scope>(&ctx, scope).map(|scope| own.variables().all(scope).to_string())
    })?;
    let own = Rc::clone(bridge);
    set(native, "interpolate", move |ctx: Ctx<'js>, text: String| {
        let rendered = own.variables().render(&text);
        rendered.map_err(|error| own.refuse(&ctx, &error))
    })
}

fn set_waits<'js>(native: &Object<'js>, bridge: &Rc<Bridge>) -> Result<()> {
    let own = Rc::clone(bridge);
    set(native, "sleep", move |ctx: Ctx<'js>, ms: f64| {
        own.sleep(&ctx, ms)
    })?;
    let own = Rc::clone(bridge);
    set(native, "cancel", move |id: u32| own.cancel(id))?;
    let own = Rc::clone(bridge);
    set(native, "send", move |ctx: Ctx<'js>, request: String| {
        let request: Outgoing = valid(&ctx, serde_json::from_str(&request))?;
        own.send(&ctx, request)
    })
}

fn set_code<'js>(
    native: &Object<'js>,
    bridge: &Rc<Bridge>,
    libraries: &Rc<Libraries>,
) -> Result<()> {
    let own = Rc::clone(bridge);
    set(native, "input", move |ctx: Ctx<'js>| {
        let input = serde_json::to_string(&own.task.input);
        input.map_err(|_| own.refuse(&ctx, &too_large()))
    })?;
    let own = Rc::clone(bridge);
    set(
        native,
        "module",
        move |ctx: Ctx<'js>, from: String, name: String| {
            let (path, text) = own.module(&ctx, from, name)?;
            Ok::<_, rquickjs::Error>(json!({ "path": path, "text": text }).to_string())
        },
    )?;
    let (own, libraries) = (Rc::clone(bridge), Rc::clone(libraries));
    set(native, "library", move |ctx: Ctx<'js>, name: String| {
        let library = libraries.find::<Value>(&ctx, &name);
        library.unwrap_or_else(|| {
            let name = ("name", cited(&name));
            Err(own.refuse(&ctx, &Error::new(Code::ScriptLibrary, [name])))
        })
    })?;
    set(
        native,
        "compile",
        move |ctx: Ctx<'js>, path: String, text: String| {
            let source = wrapped(MODULE_HEAD, &text, "})");
            ctx.eval_with_options::<Function, _>(source, options(&path))
        },
    )
}
