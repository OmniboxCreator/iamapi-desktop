//! Script de configuration du proxy (PAC). Il ne voit que ses fonctions habituelles, dans `js/pac.js` : ni `bru`, ni `require`, ni envoi. Le
//! parent résout les noms pour lui.
//!
//! Contrairement aux autres scripts, il reste chargé d'une question à la suivante, comme dans un navigateur : en lire 500 Kio à chaque
//! envoi se sentirait. Ce qu'il garde d'une adresse, il l'a reçu, et ne peut le dire qu'au résolveur de noms.

use super::super::chooser::{MAX_ANSWER, MAX_NAME};
use super::super::wire::{Answer, FromChild, Question, Reply, Thrown, ThrownKind};
use super::Link;
use super::engine::{caught, limit, options, runtime};
use super::library::{Libraries, PAC};
use rquickjs::function::IntoJsFunc;
use rquickjs::{Coerced, Context, Ctx, Function, Object, Result, Value};
use std::cell::{Cell, RefCell};
use std::net::{IpAddr, Ipv4Addr};
use std::rc::Rc;
use url::Host;

/// Nom du script dans une pile d'appels.
const FILE: &str = "proxy.pac";
/// La fonction du script. Windows et Chromium préfèrent la première quand il les a toutes deux. Lue ainsi, elle se trouve aussi si le
/// script la déclare par `const`.
const FINDER: &str =
    "typeof FindProxyForURLEx === 'function' ? FindProxyForURLEx : FindProxyForURL";

/// Script chargé, prêt pour l'adresse suivante.
pub(super) struct Loaded {
    context: Context,
    names: Rc<Names>,
}

/// Ce que le script apprend du réseau.
struct Names {
    link: Rc<Link>,
    run: Cell<u32>,
    last: Cell<u32>,
    own: RefCell<Vec<IpAddr>>,
}

pub(super) fn answer(
    run: u32,
    question: Question,
    link: &Rc<Link>,
    libraries: &Libraries,
    kept: &mut Option<Loaded>,
) {
    let answer = choose(run, question, link, libraries, kept);
    let answer = answer.and_then(|answer| match answer.len() <= MAX_ANSWER {
        true => Ok(answer),
        false => Err(limit(ThrownKind::TooLarge)),
    });
    let is_loaded = kept.is_some();
    link.tell(run, &FromChild::Chosen { answer, is_loaded });
}

fn choose(
    run: u32,
    question: Question,
    link: &Rc<Link>,
    libraries: &Libraries,
    kept: &mut Option<Loaded>,
) -> std::result::Result<String, Thrown> {
    let Question {
        script,
        url,
        host,
        own,
    } = question;
    if let Some(script) = script {
        // L'ancien d'abord : deux moteurs prendraient deux fois la mémoire.
        *kept = None;
        let names = Names {
            link: Rc::clone(link),
            run: Cell::new(run),
            last: Cell::default(),
            own: RefCell::new(own.clone()),
        };
        *kept = Some(load(&script, Rc::new(names), libraries)?);
    }
    let Some(Loaded { context, names }) = kept else {
        return Err(limit(ThrownKind::Unreadable));
    };
    names.run.set(run);
    names.own.replace(own);
    context.with(|ctx| {
        let found = ctx.eval::<Function, _>(FINDER);
        let answer = found.and_then(|find| find.call::<_, Value>((url, host)));
        let answer = caught(&ctx, answer)?;
        // Sans `return`, la fonction n'a pas d'avis.
        if answer.is_null() || answer.is_undefined() {
            return Ok(String::new());
        }
        caught(&ctx, answer.get::<Coerced<String>>()).map(|text| text.0)
    })
}

fn load(
    script: &str,
    names: Rc<Names>,
    libraries: &Libraries,
) -> std::result::Result<Loaded, Thrown> {
    // Seul un moteur sans mémoire ne démarre pas.
    let context = runtime().and_then(|runtime| Context::full(&runtime));
    let context = context.map_err(|_| limit(ThrownKind::Memory))?;
    context.with(|ctx| {
        caught(&ctx, install(&ctx, &names, libraries))?;
        let loaded = ctx.eval_with_options::<Value, _>(script, options(FILE));
        caught(&ctx, loaded).map(drop)
    })?;
    Ok(Loaded { context, names })
}

fn install<'js>(ctx: &Ctx<'js>, names: &Rc<Names>, libraries: &Libraries) -> Result<()> {
    let native = Object::new(ctx.clone())?;
    let own = Rc::clone(names);
    set(
        &native,
        "resolve",
        move |name: Coerced<String>, is_both: bool| texts(&own.resolve(&name.0), is_both),
    )?;
    let own = Rc::clone(names);
    set(&native, "own", move |is_both: bool| {
        texts(&own.own.borrow(), is_both)
    })?;
    let own = Rc::clone(names);
    set(
        &native,
        "isMasked",
        move |host: Coerced<String>, network: Coerced<String>, mask: Coerced<String>| {
            own.is_masked(&host.0, &network.0, &mask.0)
        },
    )?;
    set(
        &native,
        "isInside",
        |address: Coerced<String>, network: Coerced<String>| is_inside(&address.0, &network.0),
    )?;
    set(
        &native,
        "isLike",
        |text: Coerced<String>, pattern: Coerced<String>| is_like(&text.0, &pattern.0),
    )?;
    set(&native, "sorted", |list: Coerced<String>| sorted(&list.0))?;
    let install: Function = libraries.load(ctx, PAC)?;
    install.call((native,))
}

fn set<'js, P>(
    native: &Object<'js>,
    name: &str,
    function: impl IntoJsFunc<'js, P> + 'js,
) -> Result<()> {
    native.set(name, Function::new(native.ctx().clone(), function)?)
}

/// Seules les fonctions « Ex » montrent l'IPv6 : les autres datent d'avant, et leurs scripts comparent des masques IPv4.
fn texts(addresses: &[IpAddr], is_both: bool) -> Vec<String> {
    let shown = addresses.iter().filter(|one| is_both || one.is_ipv4());
    shown.map(ToString::to_string).collect()
}

impl Names {
    /// Attend le parent sans rendre la main au script. Vide : nom inconnu.
    fn resolve(&self, name: &str) -> Vec<IpAddr> {
        if let Ok(literal) = name.parse() {
            return vec![literal];
        }
        if name.is_empty() || name.len() > MAX_NAME {
            return Vec::new();
        }
        let id = self.last.get() + 1;
        self.last.set(id);
        let name = name.to_owned();
        self.link
            .tell(self.run.get(), &FromChild::Lookup { id, name });
        match self.link.answer(self.run.get(), id) {
            Some(Answer {
                reply: Reply::Addresses(found),
                ..
            }) => found,
            _ => Vec::new(),
        }
    }

    fn is_masked(&self, host: &str, network: &str, mask: &str) -> bool {
        let (Some(network), Some(mask)) = (written(network), written(mask)) else {
            return false;
        };
        let found = self.resolve(host).into_iter().find_map(|one| match one {
            IpAddr::V4(address) => Some(address),
            IpAddr::V6(_) => None,
        });
        found.is_some_and(|address| address & mask == network & mask)
    }
}

/// Réseau ou masque, lu comme par Windows : un zéro en tête annonce de l'octal, et le dernier nombre remplit la fin. `255.255.255.000` et
/// `255.0.0` sont donc des masques. Les URL suivent la même règle, au point final près.
fn written(text: &str) -> Option<Ipv4Addr> {
    match Host::parse(text) {
        Ok(Host::Ipv4(address)) if !text.ends_with('.') => Some(address),
        _ => None,
    }
}

/// `198.95.249.79` dans `198.95.0.0/16`, ou de même en IPv6.
fn is_inside(address: &str, network: &str) -> bool {
    let Some((network, length)) = network.split_once('/') else {
        return false;
    };
    let (Ok(address), Ok(network), Ok(length)) = (
        address.parse::<IpAddr>(),
        network.parse::<IpAddr>(),
        length.parse::<u32>(),
    ) else {
        return false;
    };
    let width = if network.is_ipv4() { 32 } else { 128 };
    address.is_ipv4() == network.is_ipv4()
        && length <= width
        // Décaler de toute la largeur n'est pas défini : `/0` contient tout.
        && (bits(address) ^ bits(network)).checked_shr(width - length).unwrap_or_default() == 0
}

fn bits(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(address) => address.to_bits().into(),
        IpAddr::V6(address) => address.to_bits(),
    }
}

/// Liste séparée par des `;`, IPv6 d'abord, chaque famille par ordre croissant. `None` : l'une n'est pas une adresse.
fn sorted(list: &str) -> Option<String> {
    let addresses = list
        .split(';')
        .map(|one| one.trim().parse::<IpAddr>())
        .collect::<std::result::Result<Vec<_>, _>>();
    let mut addresses = addresses.ok()?;
    addresses.sort_by_key(|one| (one.is_ipv4(), *one));
    Some(texts(&addresses, true).join(";"))
}

/// `*` : n'importe quel texte. `?` : un caractère. Reprendre au dernier `*` suffit : un motif hostile ne coûte que le produit des longueurs.
fn is_like(text: &str, pattern: &str) -> bool {
    let (text, pattern) = (text.as_bytes(), pattern.as_bytes());
    let (mut at, mut wanted, mut star) = (0, 0, None);
    while at < text.len() {
        match pattern.get(wanted) {
            Some(b'*') => {
                star = Some((wanted, at));
                wanted += 1;
            }
            Some(&one) if one == b'?' || one == text[at] => (at, wanted) = (at + 1, wanted + 1),
            _ => {
                let Some((back, from)) = star else {
                    return false;
                };
                star = Some((back, from + 1));
                (at, wanted) = (from + 1, back + 1);
            }
        }
    }
    pattern[wanted..].iter().all(|&one| one == b'*')
}
